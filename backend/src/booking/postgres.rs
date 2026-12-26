/*
[PT-BR]: Implementação PostgreSQL (SQLx) do BookingStore para recursos, janelas de disponibilidade e reservas do Mistse com detecção transacional de conflitos.
[EN-GB]: PostgreSQL (SQLx) implementation of BookingStore for Mistse resources, availability windows, and reservations with transactional conflict detection.
[AI-CTX]:
@llm-context: PostgreSQL booking store adapter at backend/src/booking/postgres.rs.
@llm-invariant: Uses parameterized runtime queries and FOR UPDATE transactions to prevent overlapping active bookings; zero compile-time DB requirement.
@llm-security: Never leaks raw SQL or credentials in HTTP errors.
*/

use async_trait::async_trait;
use chrono::Utc;
use sqlx::{PgPool, Postgres, QueryBuilder, Row};
use uuid::Uuid;

use crate::booking::models::{
    AvailabilityWindow, BookableResource, CreateAvailabilityWindowRequest,
    CreateReservationRequest, CreateResourceRequest, ListReservationsQuery, Reservation,
    ReservationStatus, ResourceKind,
};
use crate::booking::store::{
    check_within_availability_windows, resolve_list_window, validate_availability_window,
    validate_reservation_inputs, validate_resource_inputs, BookingStore,
};
use crate::error::ApiError;

#[derive(Clone)]
pub struct PgBookingStore {
    pool: PgPool,
}

impl PgBookingStore {
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }
}

fn map_resource_row(row: &sqlx::postgres::PgRow) -> Result<BookableResource, ApiError> {
    let raw_kind: String = row.try_get("resource_kind")?;
    let resource_kind = ResourceKind::from_str_checked(&raw_kind).map_err(ApiError::Internal)?;
    Ok(BookableResource {
        resource_id: row.try_get("resource_id")?,
        name: row.try_get("name")?,
        resource_kind,
        description: row.try_get("description")?,
        capacity: row.try_get("capacity")?,
        active: row.try_get("active")?,
        created_at: row.try_get("created_at")?,
        updated_at: row.try_get("updated_at")?,
    })
}

fn map_window_row(row: &sqlx::postgres::PgRow) -> Result<AvailabilityWindow, ApiError> {
    let weekday: i16 = row.try_get("weekday")?;
    let weekday_u8 = u8::try_from(weekday)
        .map_err(|_| ApiError::Internal(format!("invalid weekday in database: {weekday}")))?;
    Ok(AvailabilityWindow {
        window_id: row.try_get("window_id")?,
        resource_id: row.try_get("resource_id")?,
        weekday: weekday_u8,
        start_time: row.try_get("start_time")?,
        end_time: row.try_get("end_time")?,
        created_at: row.try_get("created_at")?,
    })
}

fn map_reservation_row(row: &sqlx::postgres::PgRow) -> Result<Reservation, ApiError> {
    let raw_status: String = row.try_get("status")?;
    let status = ReservationStatus::from_str_checked(&raw_status).map_err(ApiError::Internal)?;
    Ok(Reservation {
        reservation_id: row.try_get("reservation_id")?,
        resource_id: row.try_get("resource_id")?,
        holder_id: row.try_get("holder_id")?,
        title: row.try_get("title")?,
        notes: row.try_get("notes")?,
        start_at: row.try_get("start_at")?,
        end_at: row.try_get("end_at")?,
        status,
        cancelled_at: row.try_get("cancelled_at")?,
        created_at: row.try_get("created_at")?,
        updated_at: row.try_get("updated_at")?,
    })
}

#[async_trait]
impl BookingStore for PgBookingStore {
    async fn create_resource(
        &self,
        req: CreateResourceRequest,
    ) -> Result<BookableResource, ApiError> {
        let (name, description, capacity) = validate_resource_inputs(&req)?;
        let resource_id = Uuid::new_v4();
        let now = Utc::now();

        let row = sqlx::query(
            r#"
            INSERT INTO booking_resources (
                resource_id, name, resource_kind, description, capacity, active, created_at, updated_at
            )
            VALUES ($1, $2, $3, $4, $5, TRUE, $6, $6)
            RETURNING resource_id, name, resource_kind, description, capacity, active, created_at, updated_at
            "#,
        )
        .bind(resource_id)
        .bind(&name)
        .bind(req.resource_kind.as_str())
        .bind(&description)
        .bind(capacity)
        .bind(now)
        .fetch_one(&self.pool)
        .await?;
        map_resource_row(&row)
    }

    async fn list_resources(&self) -> Result<Vec<BookableResource>, ApiError> {
        let rows = sqlx::query(
            r#"
            SELECT resource_id, name, resource_kind, description, capacity, active, created_at, updated_at
            FROM booking_resources
            ORDER BY created_at DESC, resource_id ASC
            "#,
        )
        .fetch_all(&self.pool)
        .await?;
        rows.iter().map(map_resource_row).collect()
    }

    async fn get_resource(&self, resource_id: Uuid) -> Result<Option<BookableResource>, ApiError> {
        let row = sqlx::query(
            r#"
            SELECT resource_id, name, resource_kind, description, capacity, active, created_at, updated_at
            FROM booking_resources
            WHERE resource_id = $1
            "#,
        )
        .bind(resource_id)
        .fetch_optional(&self.pool)
        .await?;
        row.as_ref().map(map_resource_row).transpose()
    }

    async fn add_availability_window(
        &self,
        resource_id: Uuid,
        req: CreateAvailabilityWindowRequest,
    ) -> Result<AvailabilityWindow, ApiError> {
        validate_availability_window(req.weekday, req.start_time, req.end_time)?;
        let mut tx = self.pool.begin().await?;
        let exists =
            sqlx::query("SELECT 1 FROM booking_resources WHERE resource_id = $1 FOR UPDATE")
                .bind(resource_id)
                .fetch_optional(&mut *tx)
                .await?;
        if exists.is_none() {
            return Err(ApiError::NotFound(format!(
                "booking resource '{resource_id}' not found"
            )));
        }

        let duplicate = sqlx::query(
            r#"
            SELECT 1
            FROM booking_availability_windows
            WHERE resource_id = $1
              AND weekday = $2
              AND start_time = $3
              AND end_time = $4
            LIMIT 1
            "#,
        )
        .bind(resource_id)
        .bind(i16::from(req.weekday))
        .bind(req.start_time)
        .bind(req.end_time)
        .fetch_optional(&mut *tx)
        .await?;
        if duplicate.is_some() {
            return Err(ApiError::Conflict(
                "duplicate availability window for resource and weekday".to_string(),
            ));
        }

        let window_id = Uuid::new_v4();
        let now = Utc::now();
        let row = sqlx::query(
            r#"
            INSERT INTO booking_availability_windows (
                window_id, resource_id, weekday, start_time, end_time, created_at
            )
            VALUES ($1, $2, $3, $4, $5, $6)
            RETURNING window_id, resource_id, weekday, start_time, end_time, created_at
            "#,
        )
        .bind(window_id)
        .bind(resource_id)
        .bind(i16::from(req.weekday))
        .bind(req.start_time)
        .bind(req.end_time)
        .bind(now)
        .fetch_one(&mut *tx)
        .await
        .map_err(|err| {
            if let sqlx::Error::Database(db_err) = &err {
                if db_err.code().as_deref() == Some("23505") {
                    return ApiError::Conflict(
                        "duplicate availability window for resource and weekday".to_string(),
                    );
                }
            }
            ApiError::Database(err)
        })?;
        let window = map_window_row(&row)?;
        tx.commit().await?;
        Ok(window)
    }

    async fn list_availability_windows(
        &self,
        resource_id: Uuid,
    ) -> Result<Vec<AvailabilityWindow>, ApiError> {
        let exists = sqlx::query("SELECT 1 FROM booking_resources WHERE resource_id = $1")
            .bind(resource_id)
            .fetch_optional(&self.pool)
            .await?;
        if exists.is_none() {
            return Err(ApiError::NotFound(format!(
                "booking resource '{resource_id}' not found"
            )));
        }

        let rows = sqlx::query(
            r#"
            SELECT window_id, resource_id, weekday, start_time, end_time, created_at
            FROM booking_availability_windows
            WHERE resource_id = $1
            ORDER BY weekday ASC, start_time ASC, window_id ASC
            "#,
        )
        .bind(resource_id)
        .fetch_all(&self.pool)
        .await?;
        rows.iter().map(map_window_row).collect()
    }

    async fn create_reservation(
        &self,
        req: CreateReservationRequest,
    ) -> Result<Reservation, ApiError> {
        let (holder_id, title, notes) = validate_reservation_inputs(&req)?;

        let mut tx = self.pool.begin().await?;
        let resource_row = sqlx::query(
            r#"
            SELECT resource_id, name, resource_kind, description, capacity, active, created_at, updated_at
            FROM booking_resources
            WHERE resource_id = $1
            FOR UPDATE
            "#,
        )
        .bind(req.resource_id)
        .fetch_optional(&mut *tx)
        .await?;
        let resource = match resource_row {
            Some(row) => map_resource_row(&row)?,
            None => {
                return Err(ApiError::NotFound(format!(
                    "booking resource '{}' not found",
                    req.resource_id
                )));
            }
        };
        if !resource.active {
            return Err(ApiError::Conflict(format!(
                "booking resource '{}' is inactive",
                req.resource_id
            )));
        }

        let window_rows = sqlx::query(
            r#"
            SELECT window_id, resource_id, weekday, start_time, end_time, created_at
            FROM booking_availability_windows
            WHERE resource_id = $1
            "#,
        )
        .bind(req.resource_id)
        .fetch_all(&mut *tx)
        .await?;
        let windows: Vec<AvailabilityWindow> = window_rows
            .iter()
            .map(map_window_row)
            .collect::<Result<_, _>>()?;
        check_within_availability_windows(&windows, req.start_at, req.end_at)?;

        let conflict = sqlx::query(
            r#"
            SELECT 1
            FROM booking_reservations
            WHERE resource_id = $1
              AND status = 'active'
              AND start_at < $3
              AND end_at > $2
            LIMIT 1
            "#,
        )
        .bind(req.resource_id)
        .bind(req.start_at)
        .bind(req.end_at)
        .fetch_optional(&mut *tx)
        .await?;
        if conflict.is_some() {
            return Err(ApiError::Conflict(format!(
                "time slot {start} to {end} conflicts with an active reservation on resource '{resource_id}'",
                start = req.start_at.to_rfc3339(),
                end = req.end_at.to_rfc3339(),
                resource_id = req.resource_id,
            )));
        }

        let reservation_id = Uuid::new_v4();
        let now = Utc::now();
        let row = sqlx::query(
            r#"
            INSERT INTO booking_reservations (
                reservation_id, resource_id, holder_id, title, notes,
                start_at, end_at, status, cancelled_at, created_at, updated_at
            )
            VALUES ($1, $2, $3, $4, $5, $6, $7, 'active', NULL, $8, $8)
            RETURNING
                reservation_id, resource_id, holder_id, title, notes,
                start_at, end_at, status, cancelled_at, created_at, updated_at
            "#,
        )
        .bind(reservation_id)
        .bind(req.resource_id)
        .bind(&holder_id)
        .bind(&title)
        .bind(&notes)
        .bind(req.start_at)
        .bind(req.end_at)
        .bind(now)
        .fetch_one(&mut *tx)
        .await?;
        let reservation = map_reservation_row(&row)?;
        tx.commit().await?;
        Ok(reservation)
    }

    async fn get_reservation(&self, reservation_id: Uuid) -> Result<Option<Reservation>, ApiError> {
        let row = sqlx::query(
            r#"
            SELECT
                reservation_id, resource_id, holder_id, title, notes,
                start_at, end_at, status, cancelled_at, created_at, updated_at
            FROM booking_reservations
            WHERE reservation_id = $1
            "#,
        )
        .bind(reservation_id)
        .fetch_optional(&self.pool)
        .await?;
        row.as_ref().map(map_reservation_row).transpose()
    }

    async fn cancel_reservation(&self, reservation_id: Uuid) -> Result<Reservation, ApiError> {
        let mut tx = self.pool.begin().await?;
        let existing_row = sqlx::query(
            r#"
            SELECT
                reservation_id, resource_id, holder_id, title, notes,
                start_at, end_at, status, cancelled_at, created_at, updated_at
            FROM booking_reservations
            WHERE reservation_id = $1
            FOR UPDATE
            "#,
        )
        .bind(reservation_id)
        .fetch_optional(&mut *tx)
        .await?;
        let existing = match existing_row {
            Some(row) => map_reservation_row(&row)?,
            None => {
                return Err(ApiError::NotFound(format!(
                    "reservation '{reservation_id}' not found"
                )));
            }
        };
        if existing.status == ReservationStatus::Cancelled {
            return Err(ApiError::Conflict(format!(
                "reservation '{reservation_id}' is already cancelled"
            )));
        }

        let now = Utc::now();
        let updated_row = sqlx::query(
            r#"
            UPDATE booking_reservations
            SET status = 'cancelled', cancelled_at = $2, updated_at = $2
            WHERE reservation_id = $1
            RETURNING
                reservation_id, resource_id, holder_id, title, notes,
                start_at, end_at, status, cancelled_at, created_at, updated_at
            "#,
        )
        .bind(reservation_id)
        .bind(now)
        .fetch_one(&mut *tx)
        .await?;
        let reservation = map_reservation_row(&updated_row)?;
        tx.commit().await?;
        Ok(reservation)
    }

    async fn list_reservations(
        &self,
        query: ListReservationsQuery,
    ) -> Result<Vec<Reservation>, ApiError> {
        let (from, to, include_cancelled) = resolve_list_window(&query)?;
        let mut qb: QueryBuilder<Postgres> = QueryBuilder::new(
            r#"
            SELECT
                reservation_id, resource_id, holder_id, title, notes,
                start_at, end_at, status, cancelled_at, created_at, updated_at
            FROM booking_reservations
            WHERE TRUE
            "#,
        );
        if let Some(resource_id) = query.resource_id {
            qb.push(" AND resource_id = ");
            qb.push_bind(resource_id);
        }
        if !include_cancelled {
            qb.push(" AND status = 'active'");
        }
        if let Some(f) = from {
            qb.push(" AND end_at > ");
            qb.push_bind(f);
        }
        if let Some(t) = to {
            qb.push(" AND start_at < ");
            qb.push_bind(t);
        }
        qb.push(" ORDER BY start_at ASC, end_at ASC, reservation_id ASC");
        let rows = qb.build().fetch_all(&self.pool).await?;
        rows.iter().map(map_reservation_row).collect()
    }
}
