/*
[PT-BR]: Contrato de armazenamento BookingStore, validação compartilhada e implementação em memória do módulo de reservas do Mistse.
[EN-GB]: BookingStore storage trait, shared validation helpers, and in-memory adapter for the Mistse booking module.
[AI-CTX]:
@llm-context: Booking storage abstraction at backend/src/booking/store.rs.
@llm-invariant: Keeps InMemoryBookingStore and PgBookingStore semantically identical; enforces start < end, overlap rejection, and adjacent end==start acceptance.
@llm-workflow: Supports resources, weekday availability windows, conflict-checked reservations, cancellation, and day/period/resource listing.
*/

use std::collections::HashMap;
use std::sync::Arc;

use async_trait::async_trait;
use chrono::{DateTime, Datelike, Duration, NaiveTime, Utc};
use tokio::sync::RwLock;
use uuid::Uuid;

use crate::booking::models::{
    AvailabilityWindow, BookableResource, CreateAvailabilityWindowRequest,
    CreateReservationRequest, CreateResourceRequest, ListReservationsQuery, Reservation,
    ReservationStatus,
};
use crate::error::ApiError;

#[async_trait]
pub trait BookingStore: Send + Sync {
    async fn create_resource(
        &self,
        req: CreateResourceRequest,
    ) -> Result<BookableResource, ApiError>;
    async fn list_resources(&self) -> Result<Vec<BookableResource>, ApiError>;
    async fn get_resource(&self, resource_id: Uuid) -> Result<Option<BookableResource>, ApiError>;

    async fn add_availability_window(
        &self,
        resource_id: Uuid,
        req: CreateAvailabilityWindowRequest,
    ) -> Result<AvailabilityWindow, ApiError>;
    async fn list_availability_windows(
        &self,
        resource_id: Uuid,
    ) -> Result<Vec<AvailabilityWindow>, ApiError>;

    async fn create_reservation(
        &self,
        req: CreateReservationRequest,
    ) -> Result<Reservation, ApiError>;
    async fn get_reservation(&self, reservation_id: Uuid) -> Result<Option<Reservation>, ApiError>;
    async fn cancel_reservation(&self, reservation_id: Uuid) -> Result<Reservation, ApiError>;
    async fn list_reservations(
        &self,
        query: ListReservationsQuery,
    ) -> Result<Vec<Reservation>, ApiError>;
}

pub fn normalize_non_empty(value: &str, field: &str) -> Result<String, ApiError> {
    let trimmed = value.trim();
    if trimmed.is_empty() {
        return Err(ApiError::BadRequest(format!("{field} must not be empty")));
    }
    Ok(trimmed.to_string())
}

pub fn normalize_non_empty_bounded(
    value: &str,
    field: &str,
    max_chars: usize,
) -> Result<String, ApiError> {
    let trimmed = normalize_non_empty(value, field)?;
    if trimmed.chars().count() > max_chars {
        return Err(ApiError::BadRequest(format!(
            "{field} must be at most {max_chars} characters"
        )));
    }
    Ok(trimmed)
}

pub fn validate_capacity(capacity: Option<i32>) -> Result<i32, ApiError> {
    let value = capacity.unwrap_or(1);
    if value < 1 {
        return Err(ApiError::BadRequest(
            "resource capacity must be at least 1".to_string(),
        ));
    }
    Ok(value)
}

pub fn validate_availability_window(
    weekday: u8,
    start_time: NaiveTime,
    end_time: NaiveTime,
) -> Result<(), ApiError> {
    if !(1..=7).contains(&weekday) {
        return Err(ApiError::BadRequest(
            "weekday must be between 1 (Monday) and 7 (Sunday)".to_string(),
        ));
    }
    if start_time >= end_time {
        return Err(ApiError::BadRequest(
            "availability window start_time must be before end_time".to_string(),
        ));
    }
    Ok(())
}

pub fn validate_reservation_range(
    start_at: DateTime<Utc>,
    end_at: DateTime<Utc>,
) -> Result<(), ApiError> {
    if start_at >= end_at {
        return Err(ApiError::BadRequest(
            "reservation start_at must be before end_at".to_string(),
        ));
    }
    Ok(())
}

/// Returns true when two half-open intervals `[a_start, a_end)` and `[b_start, b_end)` overlap.
/// Adjacent intervals where `a_end == b_start` or `b_end == a_start` do NOT overlap.
pub fn slots_overlap(
    a_start: DateTime<Utc>,
    a_end: DateTime<Utc>,
    b_start: DateTime<Utc>,
    b_end: DateTime<Utc>,
) -> bool {
    a_start < b_end && a_end > b_start
}

pub fn check_within_availability_windows(
    windows: &[AvailabilityWindow],
    start_at: DateTime<Utc>,
    end_at: DateTime<Utc>,
) -> Result<(), ApiError> {
    if windows.is_empty() {
        return Ok(());
    }
    if start_at.date_naive() != end_at.date_naive() {
        return Err(ApiError::BadRequest(
            "reservation must start and end on the same UTC date to match availability windows"
                .to_string(),
        ));
    }
    let weekday = start_at.weekday().number_from_monday() as u8;
    let start_time = start_at.time();
    let end_time = end_at.time();
    let covered = windows
        .iter()
        .any(|w| w.weekday == weekday && w.start_time <= start_time && end_time <= w.end_time);
    if !covered {
        return Err(ApiError::BadRequest(format!(
            "requested slot {start_time}-{end_time} (weekday {weekday}) is outside configured availability windows"
        )));
    }
    Ok(())
}

pub type ResolvedListWindow = (Option<DateTime<Utc>>, Option<DateTime<Utc>>, bool);

pub fn resolve_list_window(query: &ListReservationsQuery) -> Result<ResolvedListWindow, ApiError> {
    if query.date.is_some() && (query.from.is_some() || query.to.is_some()) {
        return Err(ApiError::BadRequest(
            "provide either 'date' or 'from'/'to' query parameters, not both".to_string(),
        ));
    }
    let (from, to) = if let Some(date) = query.date {
        let start = date
            .and_hms_opt(0, 0, 0)
            .ok_or_else(|| ApiError::BadRequest("invalid date".to_string()))?
            .and_utc();
        let next_day = date
            .checked_add_signed(Duration::days(1))
            .ok_or_else(|| ApiError::BadRequest("date out of range".to_string()))?;
        let end = next_day
            .and_hms_opt(0, 0, 0)
            .ok_or_else(|| ApiError::BadRequest("invalid date".to_string()))?
            .and_utc();
        (Some(start), Some(end))
    } else {
        if let (Some(f), Some(t)) = (query.from, query.to) {
            if f >= t {
                return Err(ApiError::BadRequest(
                    "query parameter 'from' must be before 'to'".to_string(),
                ));
            }
        }
        (query.from, query.to)
    };
    let include_cancelled = query.include_cancelled.unwrap_or(false);
    Ok((from, to, include_cancelled))
}

#[derive(Default)]
struct MemoryState {
    resources: HashMap<Uuid, BookableResource>,
    windows: HashMap<Uuid, AvailabilityWindow>,
    reservations: HashMap<Uuid, Reservation>,
}

#[derive(Clone, Default)]
pub struct InMemoryBookingStore {
    inner: Arc<RwLock<MemoryState>>,
}

impl InMemoryBookingStore {
    pub fn new() -> Self {
        Self::default()
    }
}

#[async_trait]
impl BookingStore for InMemoryBookingStore {
    async fn create_resource(
        &self,
        req: CreateResourceRequest,
    ) -> Result<BookableResource, ApiError> {
        let name = normalize_non_empty(&req.name, "resource name")?;
        let description = req.description.unwrap_or_default().trim().to_string();
        let capacity = validate_capacity(req.capacity)?;
        let now = Utc::now();
        let resource = BookableResource {
            resource_id: Uuid::new_v4(),
            name,
            resource_kind: req.resource_kind,
            description,
            capacity,
            active: true,
            created_at: now,
            updated_at: now,
        };
        self.inner
            .write()
            .await
            .resources
            .insert(resource.resource_id, resource.clone());
        Ok(resource)
    }

    async fn list_resources(&self) -> Result<Vec<BookableResource>, ApiError> {
        let state = self.inner.read().await;
        let mut resources: Vec<BookableResource> = state.resources.values().cloned().collect();
        resources.sort_by(|a, b| {
            b.created_at
                .cmp(&a.created_at)
                .then_with(|| a.resource_id.cmp(&b.resource_id))
        });
        Ok(resources)
    }

    async fn get_resource(&self, resource_id: Uuid) -> Result<Option<BookableResource>, ApiError> {
        Ok(self.inner.read().await.resources.get(&resource_id).cloned())
    }

    async fn add_availability_window(
        &self,
        resource_id: Uuid,
        req: CreateAvailabilityWindowRequest,
    ) -> Result<AvailabilityWindow, ApiError> {
        validate_availability_window(req.weekday, req.start_time, req.end_time)?;
        let mut state = self.inner.write().await;
        if !state.resources.contains_key(&resource_id) {
            return Err(ApiError::NotFound(format!(
                "booking resource '{resource_id}' not found"
            )));
        }
        let window = AvailabilityWindow {
            window_id: Uuid::new_v4(),
            resource_id,
            weekday: req.weekday,
            start_time: req.start_time,
            end_time: req.end_time,
            created_at: Utc::now(),
        };
        state.windows.insert(window.window_id, window.clone());
        Ok(window)
    }

    async fn list_availability_windows(
        &self,
        resource_id: Uuid,
    ) -> Result<Vec<AvailabilityWindow>, ApiError> {
        let state = self.inner.read().await;
        if !state.resources.contains_key(&resource_id) {
            return Err(ApiError::NotFound(format!(
                "booking resource '{resource_id}' not found"
            )));
        }
        let mut windows: Vec<AvailabilityWindow> = state
            .windows
            .values()
            .filter(|w| w.resource_id == resource_id)
            .cloned()
            .collect();
        windows.sort_by(|a, b| {
            a.weekday
                .cmp(&b.weekday)
                .then_with(|| a.start_time.cmp(&b.start_time))
                .then_with(|| a.window_id.cmp(&b.window_id))
        });
        Ok(windows)
    }

    async fn create_reservation(
        &self,
        req: CreateReservationRequest,
    ) -> Result<Reservation, ApiError> {
        let holder_id = normalize_non_empty(&req.holder_id, "holder_id")?;
        let title = normalize_non_empty(&req.title, "reservation title")?;
        let notes = req.notes.unwrap_or_default().trim().to_string();
        validate_reservation_range(req.start_at, req.end_at)?;

        let mut state = self.inner.write().await;
        let resource = state.resources.get(&req.resource_id).ok_or_else(|| {
            ApiError::NotFound(format!("booking resource '{}' not found", req.resource_id))
        })?;
        if !resource.active {
            return Err(ApiError::Conflict(format!(
                "booking resource '{}' is inactive",
                req.resource_id
            )));
        }

        let windows: Vec<AvailabilityWindow> = state
            .windows
            .values()
            .filter(|w| w.resource_id == req.resource_id)
            .cloned()
            .collect();
        check_within_availability_windows(&windows, req.start_at, req.end_at)?;

        let has_conflict = state.reservations.values().any(|existing| {
            existing.resource_id == req.resource_id
                && existing.status == ReservationStatus::Active
                && slots_overlap(req.start_at, req.end_at, existing.start_at, existing.end_at)
        });
        if has_conflict {
            return Err(ApiError::Conflict(format!(
                "time slot {start} to {end} conflicts with an active reservation on resource '{resource_id}'",
                start = req.start_at.to_rfc3339(),
                end = req.end_at.to_rfc3339(),
                resource_id = req.resource_id,
            )));
        }

        let now = Utc::now();
        let reservation = Reservation {
            reservation_id: Uuid::new_v4(),
            resource_id: req.resource_id,
            holder_id,
            title,
            notes,
            start_at: req.start_at,
            end_at: req.end_at,
            status: ReservationStatus::Active,
            cancelled_at: None,
            created_at: now,
            updated_at: now,
        };
        state
            .reservations
            .insert(reservation.reservation_id, reservation.clone());
        Ok(reservation)
    }

    async fn get_reservation(&self, reservation_id: Uuid) -> Result<Option<Reservation>, ApiError> {
        Ok(self
            .inner
            .read()
            .await
            .reservations
            .get(&reservation_id)
            .cloned())
    }

    async fn cancel_reservation(&self, reservation_id: Uuid) -> Result<Reservation, ApiError> {
        let mut state = self.inner.write().await;
        let reservation = state.reservations.get_mut(&reservation_id).ok_or_else(|| {
            ApiError::NotFound(format!("reservation '{reservation_id}' not found"))
        })?;
        if reservation.status == ReservationStatus::Cancelled {
            return Err(ApiError::Conflict(format!(
                "reservation '{reservation_id}' is already cancelled"
            )));
        }
        let now = Utc::now();
        reservation.status = ReservationStatus::Cancelled;
        reservation.cancelled_at = Some(now);
        reservation.updated_at = now;
        Ok(reservation.clone())
    }

    async fn list_reservations(
        &self,
        query: ListReservationsQuery,
    ) -> Result<Vec<Reservation>, ApiError> {
        let (from, to, include_cancelled) = resolve_list_window(&query)?;
        let state = self.inner.read().await;
        let mut reservations: Vec<Reservation> = state
            .reservations
            .values()
            .filter(|r| {
                if let Some(resource_id) = query.resource_id {
                    if r.resource_id != resource_id {
                        return false;
                    }
                }
                if !include_cancelled && r.status != ReservationStatus::Active {
                    return false;
                }
                if let Some(f) = from {
                    if r.end_at <= f {
                        return false;
                    }
                }
                if let Some(t) = to {
                    if r.start_at >= t {
                        return false;
                    }
                }
                true
            })
            .cloned()
            .collect();
        reservations.sort_by(|a, b| {
            a.start_at
                .cmp(&b.start_at)
                .then_with(|| a.end_at.cmp(&b.end_at))
                .then_with(|| a.reservation_id.cmp(&b.reservation_id))
        });
        Ok(reservations)
    }
}
