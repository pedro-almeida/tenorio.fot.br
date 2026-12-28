/*
[PT-BR]: Implementação PostgreSQL (SQLx) do JobStore para fila de trabalhos, entregas, garantias e comandos em lote idempotentes do Svitanok.
[EN-GB]: PostgreSQL (SQLx) implementation of JobStore for Svitanok photography job queue, deliveries, warranties, and idempotent batch commands.
[AI-CTX]:
@llm-context: PostgreSQL job store adapter at backend/src/jobs/postgres.rs.
@llm-invariant: Uses parameterized runtime queries and FOR UPDATE transactions to enforce strict state transitions, delivery versioning, warranty transitions, and idempotency-key replay; zero compile-time DB requirement.
@llm-security: Never leaks raw SQL or credentials in HTTP errors.
*/

use async_trait::async_trait;
use chrono::{Duration, Utc};
use sqlx::{PgPool, Postgres, QueryBuilder, Row};
use uuid::Uuid;

use crate::error::ApiError;
use crate::jobs::models::{
    BatchCommandAction, BatchCommandRecord, BatchItemOutcome, CreateJobRequest, DeliveryChannel,
    DeliveryStatus, ExecuteBatchRequest, JobDeliveryMutationResponse, JobDeliveryRecord,
    JobQueueResponse, JobState, JobWarrantyEvent, JobWarrantyMutationResponse, ListJobsQuery,
    PhotographyJob, RecordDeliveryRequest, TransitionJobRequest, UpdateWarrantyRequest,
    WarrantyAction, WarrantyEventKind, WarrantyStatus,
};
use crate::jobs::store::{
    build_job_queue_response, compute_batch_request_hash, compute_warranty_mutation,
    contains_possible_pii, normalize_non_empty, normalize_optional_gallery_id,
    normalize_optional_text, resolve_list_window, validate_asset_count, validate_batch_request,
    validate_idempotency_key, validate_priority, validate_transition, validate_warranty_days,
    JobStore,
};

macro_rules! job_select_columns {
    () => {
        r#"
    job_id, job_code, title, notes, state, priority, due_at, scheduled_at,
    reservation_id, gallery_id, delivery_channel, delivery_status,
    delivery_reference, delivery_updated_at, warranty_status, warranty_days,
    warranty_expires_at, warranty_notes, photographed_at, selection_sent_at,
    client_chose_at, delivered_at, cancelled_at, created_at, updated_at
"#
    };
}

#[derive(Clone)]
pub struct PgJobStore {
    pool: PgPool,
}

impl PgJobStore {
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }
}

fn map_job_row(row: &sqlx::postgres::PgRow) -> Result<PhotographyJob, ApiError> {
    let raw_state: String = row.try_get("state")?;
    let state = JobState::from_str_checked(&raw_state).map_err(ApiError::Internal)?;
    let raw_channel: String = row.try_get("delivery_channel")?;
    let delivery_channel =
        DeliveryChannel::from_str_checked(&raw_channel).map_err(ApiError::Internal)?;
    let raw_delivery_status: String = row.try_get("delivery_status")?;
    let delivery_status =
        DeliveryStatus::from_str_checked(&raw_delivery_status).map_err(ApiError::Internal)?;
    let raw_warranty_status: String = row.try_get("warranty_status")?;
    let warranty_status =
        WarrantyStatus::from_str_checked(&raw_warranty_status).map_err(ApiError::Internal)?;

    Ok(PhotographyJob {
        job_id: row.try_get("job_id")?,
        job_code: row.try_get("job_code")?,
        title: row.try_get("title")?,
        notes: row.try_get("notes")?,
        state,
        priority: row.try_get("priority")?,
        due_at: row.try_get("due_at")?,
        scheduled_at: row.try_get("scheduled_at")?,
        reservation_id: row.try_get("reservation_id")?,
        gallery_id: row.try_get("gallery_id")?,
        delivery_channel,
        delivery_status,
        delivery_reference: row.try_get("delivery_reference")?,
        delivery_updated_at: row.try_get("delivery_updated_at")?,
        warranty_status,
        warranty_days: row.try_get("warranty_days")?,
        warranty_expires_at: row.try_get("warranty_expires_at")?,
        warranty_notes: row.try_get("warranty_notes")?,
        photographed_at: row.try_get("photographed_at")?,
        selection_sent_at: row.try_get("selection_sent_at")?,
        client_chose_at: row.try_get("client_chose_at")?,
        delivered_at: row.try_get("delivered_at")?,
        cancelled_at: row.try_get("cancelled_at")?,
        created_at: row.try_get("created_at")?,
        updated_at: row.try_get("updated_at")?,
    })
}

fn map_delivery_row(row: &sqlx::postgres::PgRow) -> Result<JobDeliveryRecord, ApiError> {
    let raw_channel: String = row.try_get("channel")?;
    let channel = DeliveryChannel::from_str_checked(&raw_channel).map_err(ApiError::Internal)?;
    let raw_status: String = row.try_get("status")?;
    let status = DeliveryStatus::from_str_checked(&raw_status).map_err(ApiError::Internal)?;
    Ok(JobDeliveryRecord {
        delivery_id: row.try_get("delivery_id")?,
        job_id: row.try_get("job_id")?,
        version: row.try_get("version")?,
        channel,
        status,
        asset_count: row.try_get("asset_count")?,
        delivery_reference: row.try_get("delivery_reference")?,
        notes: row.try_get("notes")?,
        recorded_by: row.try_get("recorded_by")?,
        created_at: row.try_get("created_at")?,
    })
}

fn map_warranty_row(row: &sqlx::postgres::PgRow) -> Result<JobWarrantyEvent, ApiError> {
    let raw_kind: String = row.try_get("event_kind")?;
    let event_kind = WarrantyEventKind::from_str_checked(&raw_kind).map_err(ApiError::Internal)?;
    Ok(JobWarrantyEvent {
        warranty_event_id: row.try_get("warranty_event_id")?,
        job_id: row.try_get("job_id")?,
        event_kind,
        reason: row.try_get("reason")?,
        resolution: row.try_get("resolution")?,
        expires_at: row.try_get("expires_at")?,
        recorded_by: row.try_get("recorded_by")?,
        created_at: row.try_get("created_at")?,
    })
}

fn map_batch_row(
    row: &sqlx::postgres::PgRow,
    idempotent_replay: bool,
) -> Result<BatchCommandRecord, ApiError> {
    let raw_action: String = row.try_get("action")?;
    let action = BatchCommandAction::from_str_checked(&raw_action).map_err(ApiError::Internal)?;
    let result_json: serde_json::Value = row.try_get("result_json")?;
    let results: Vec<BatchItemOutcome> =
        serde_json::from_value(result_json).map_err(|e| ApiError::Internal(e.to_string()))?;
    let total_count: i32 = row.try_get("total_count")?;
    let succeeded_count: i32 = row.try_get("succeeded_count")?;
    let failed_count: i32 = row.try_get("failed_count")?;
    Ok(BatchCommandRecord {
        batch_id: row.try_get("batch_id")?,
        idempotency_key: row.try_get("idempotency_key")?,
        action,
        request_hash: row.try_get("request_hash")?,
        actor_id: row.try_get("actor_id")?,
        total_count: total_count.max(0) as usize,
        succeeded_count: succeeded_count.max(0) as usize,
        failed_count: failed_count.max(0) as usize,
        idempotent_replay,
        results,
        created_at: row.try_get("created_at")?,
    })
}

fn map_db_error(err: sqlx::Error) -> ApiError {
    if let sqlx::Error::Database(db_err) = &err {
        if let Some(code) = db_err.code() {
            if code == "23505" {
                return ApiError::Conflict("unique constraint violation".to_string());
            }
            if code == "23503" {
                return ApiError::NotFound("linked reservation or gallery not found".to_string());
            }
        }
    }
    ApiError::Database(err)
}

#[async_trait]
impl JobStore for PgJobStore {
    async fn create_job(&self, req: CreateJobRequest) -> Result<PhotographyJob, ApiError> {
        let job_code = normalize_non_empty(&req.job_code, "job_code")?;
        let title = normalize_non_empty(&req.title, "title")?;
        if contains_possible_pii(&job_code) || contains_possible_pii(&title) {
            return Err(ApiError::BadRequest(
                "job_code and title must use synthetic text without e-mail or document numbers"
                    .to_string(),
            ));
        }
        let notes = normalize_optional_text(req.notes, "notes", 500)?;
        let priority = validate_priority(req.priority)?;
        let warranty_days = validate_warranty_days(req.warranty_days)?;
        let delivery_channel = req.delivery_channel.unwrap_or_default();
        let gallery_id = normalize_optional_gallery_id(req.gallery_id)?;
        let job_id = Uuid::new_v4();
        let now = Utc::now();

        let sql = concat!(
            r#"
            INSERT INTO photography_jobs (
                job_id, job_code, title, notes, state, priority, due_at, scheduled_at,
                reservation_id, gallery_id, delivery_channel, delivery_status,
                warranty_status, warranty_days, created_at, updated_at
            )
            VALUES ($1, $2, $3, $4, 'scheduled', $5, $6, $7, $8, $9, $10, 'pending', 'none', $11, $12, $12)
            RETURNING "#,
            job_select_columns!(),
        );

        let row = sqlx::query(sql)
            .bind(job_id)
            .bind(&job_code)
            .bind(&title)
            .bind(&notes)
            .bind(priority)
            .bind(req.due_at)
            .bind(req.scheduled_at)
            .bind(req.reservation_id)
            .bind(&gallery_id)
            .bind(delivery_channel.as_str())
            .bind(warranty_days)
            .bind(now)
            .fetch_one(&self.pool)
            .await
            .map_err(map_db_error)?;

        map_job_row(&row)
    }

    async fn get_job(&self, job_id: Uuid) -> Result<Option<PhotographyJob>, ApiError> {
        let sql = concat!(
            "SELECT ",
            job_select_columns!(),
            " FROM photography_jobs WHERE job_id = $1"
        );
        let row = sqlx::query(sql)
            .bind(job_id)
            .fetch_optional(&self.pool)
            .await?;

        row.as_ref().map(map_job_row).transpose()
    }

    async fn transition_job(
        &self,
        job_id: Uuid,
        req: TransitionJobRequest,
    ) -> Result<PhotographyJob, ApiError> {
        let gallery_id = normalize_optional_gallery_id(req.gallery_id)?;
        if req.target_state == JobState::Cancelled && gallery_id.is_some() {
            return Err(ApiError::BadRequest(
                "cannot attach gallery_id when cancelling a job".to_string(),
            ));
        }
        let next_notes_opt = match req.notes {
            Some(n) => Some(normalize_optional_text(Some(n), "notes", 500)?),
            None => None,
        };

        let mut tx = self.pool.begin().await?;
        let lock_sql = concat!(
            "SELECT ",
            job_select_columns!(),
            " FROM photography_jobs WHERE job_id = $1 FOR UPDATE"
        );
        let current_row = sqlx::query(lock_sql)
            .bind(job_id)
            .fetch_optional(&mut *tx)
            .await?
            .ok_or_else(|| ApiError::NotFound(format!("job '{job_id}' not found")))?;

        let current_job = map_job_row(&current_row)?;
        validate_transition(current_job.state, req.target_state)?;

        let now = Utc::now();
        let photographed_at = if req.target_state == JobState::Photographed {
            Some(now)
        } else {
            current_job.photographed_at
        };
        let selection_sent_at = if req.target_state == JobState::SelectionSent {
            Some(now)
        } else {
            current_job.selection_sent_at
        };
        let client_chose_at = if req.target_state == JobState::ClientChose {
            Some(now)
        } else {
            current_job.client_chose_at
        };
        let delivered_at = if req.target_state == JobState::Delivered {
            Some(now)
        } else {
            current_job.delivered_at
        };
        let cancelled_at = if req.target_state == JobState::Cancelled {
            Some(now)
        } else {
            current_job.cancelled_at
        };
        let next_notes = next_notes_opt.unwrap_or(current_job.notes);

        let mut next_delivery_status = current_job.delivery_status;
        let mut next_delivery_updated_at = current_job.delivery_updated_at;
        let mut next_warranty_status = current_job.warranty_status;
        let mut next_warranty_expires_at = current_job.warranty_expires_at;
        let mut auto_activated = false;

        if req.target_state == JobState::Delivered {
            if next_delivery_status != DeliveryStatus::Delivered {
                next_delivery_status = DeliveryStatus::Delivered;
                next_delivery_updated_at = Some(now);
            }
            if next_warranty_status == WarrantyStatus::None && current_job.warranty_days > 0 {
                next_warranty_status = WarrantyStatus::Active;
                next_warranty_expires_at =
                    Some(now + Duration::days(i64::from(current_job.warranty_days)));
                auto_activated = true;
            }
        }

        let update_sql = concat!(
            r#"
            UPDATE photography_jobs
            SET
                state = $2,
                gallery_id = COALESCE($3, gallery_id),
                notes = $4,
                photographed_at = $5,
                selection_sent_at = $6,
                client_chose_at = $7,
                delivered_at = $8,
                cancelled_at = $9,
                delivery_status = $10,
                delivery_updated_at = $11,
                warranty_status = $12,
                warranty_expires_at = $13,
                updated_at = $14
            WHERE job_id = $1
            RETURNING "#,
            job_select_columns!(),
        );

        let updated_row = sqlx::query(update_sql)
            .bind(job_id)
            .bind(req.target_state.as_str())
            .bind(&gallery_id)
            .bind(&next_notes)
            .bind(photographed_at)
            .bind(selection_sent_at)
            .bind(client_chose_at)
            .bind(delivered_at)
            .bind(cancelled_at)
            .bind(next_delivery_status.as_str())
            .bind(next_delivery_updated_at)
            .bind(next_warranty_status.as_str())
            .bind(next_warranty_expires_at)
            .bind(now)
            .fetch_one(&mut *tx)
            .await
            .map_err(map_db_error)?;

        if auto_activated {
            sqlx::query(
                r#"
                INSERT INTO svitanok_job_warranties (
                    warranty_event_id, job_id, event_kind, reason, resolution,
                    expires_at, recorded_by, created_at
                )
                VALUES ($1, $2, 'activated', $3, '', $4, NULL, $5)
                "#,
            )
            .bind(Uuid::new_v4())
            .bind(job_id)
            .bind("automatic activation on job delivery")
            .bind(next_warranty_expires_at)
            .bind(now)
            .execute(&mut *tx)
            .await
            .map_err(map_db_error)?;
        }

        tx.commit().await?;
        map_job_row(&updated_row)
    }

    async fn list_jobs(&self, query: ListJobsQuery) -> Result<Vec<PhotographyJob>, ApiError> {
        let (from, to, upper_exclusive) = resolve_list_window(query.date, query.from, query.to)?;
        if let Some(p) = query.priority {
            let _ = validate_priority(Some(p))?;
        }
        let queue_only = query.queue_only.unwrap_or(false);
        let mut builder: QueryBuilder<Postgres> = QueryBuilder::new(concat!(
            "SELECT ",
            job_select_columns!(),
            " FROM photography_jobs WHERE TRUE"
        ));

        if queue_only {
            builder.push(" AND state NOT IN ('delivered', 'cancelled')");
        }
        if let Some(state) = query.state {
            builder.push(" AND state = ");
            builder.push_bind(state.as_str());
        }
        if let Some(ds) = query.delivery_status {
            builder.push(" AND delivery_status = ");
            builder.push_bind(ds.as_str());
        }
        if let Some(ws) = query.warranty_status {
            builder.push(" AND warranty_status = ");
            builder.push_bind(ws.as_str());
        }
        if let Some(p) = query.priority {
            builder.push(" AND priority = ");
            builder.push_bind(p);
        }
        if let Some(f) = from {
            builder.push(" AND scheduled_at >= ");
            builder.push_bind(f);
        }
        if let Some(t) = to {
            if upper_exclusive {
                builder.push(" AND scheduled_at < ");
            } else {
                builder.push(" AND scheduled_at <= ");
            }
            builder.push_bind(t);
        }
        if queue_only {
            builder.push(
                " ORDER BY priority ASC, due_at ASC NULLS LAST, scheduled_at ASC, created_at ASC",
            );
        } else {
            builder.push(" ORDER BY scheduled_at DESC, created_at DESC");
        }

        let rows = builder.build().fetch_all(&self.pool).await?;
        rows.iter().map(map_job_row).collect()
    }

    async fn get_job_queue(&self) -> Result<JobQueueResponse, ApiError> {
        let sql = concat!("SELECT ", job_select_columns!(), " FROM photography_jobs");
        let rows = sqlx::query(sql).fetch_all(&self.pool).await?;
        let jobs: Vec<PhotographyJob> = rows
            .iter()
            .map(map_job_row)
            .collect::<Result<Vec<_>, _>>()?;
        Ok(build_job_queue_response(&jobs, Utc::now()))
    }

    async fn record_delivery(
        &self,
        job_id: Uuid,
        req: RecordDeliveryRequest,
        actor_id: Option<Uuid>,
    ) -> Result<JobDeliveryMutationResponse, ApiError> {
        let asset_count = validate_asset_count(req.asset_count)?;
        let delivery_reference =
            normalize_optional_text(req.delivery_reference, "delivery_reference", 160)?;
        let notes = normalize_optional_text(req.notes, "notes", 240)?;

        let mut tx = self.pool.begin().await?;
        let lock_sql = concat!(
            "SELECT ",
            job_select_columns!(),
            " FROM photography_jobs WHERE job_id = $1 FOR UPDATE"
        );
        let current_row = sqlx::query(lock_sql)
            .bind(job_id)
            .fetch_optional(&mut *tx)
            .await?
            .ok_or_else(|| ApiError::NotFound(format!("job '{job_id}' not found")))?;
        let current_job = map_job_row(&current_row)?;

        if current_job.state == JobState::Cancelled {
            return Err(ApiError::Conflict(
                "cannot record delivery for a cancelled job".to_string(),
            ));
        }

        let next_version: i32 = sqlx::query_scalar(
            "SELECT COALESCE(MAX(version), 0) + 1 FROM svitanok_job_deliveries WHERE job_id = $1",
        )
        .bind(job_id)
        .fetch_one(&mut *tx)
        .await?;

        let now = Utc::now();
        let channel = req.channel.unwrap_or(current_job.delivery_channel);
        let stored_reference = if delivery_reference.is_empty() {
            current_job.delivery_reference.clone()
        } else {
            delivery_reference.clone()
        };

        let mut next_warranty_status = current_job.warranty_status;
        let mut next_warranty_expires_at = current_job.warranty_expires_at;
        let mut auto_activated = false;
        if req.status == DeliveryStatus::Delivered
            && next_warranty_status == WarrantyStatus::None
            && current_job.warranty_days > 0
        {
            next_warranty_status = WarrantyStatus::Active;
            next_warranty_expires_at =
                Some(now + Duration::days(i64::from(current_job.warranty_days)));
            auto_activated = true;
        }

        let delivery_row = sqlx::query(
            r#"
            INSERT INTO svitanok_job_deliveries (
                delivery_id, job_id, version, channel, status, asset_count,
                delivery_reference, notes, recorded_by, created_at
            )
            VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10)
            RETURNING
                delivery_id, job_id, version, channel, status, asset_count,
                delivery_reference, notes, recorded_by, created_at
            "#,
        )
        .bind(Uuid::new_v4())
        .bind(job_id)
        .bind(next_version)
        .bind(channel.as_str())
        .bind(req.status.as_str())
        .bind(asset_count)
        .bind(&delivery_reference)
        .bind(&notes)
        .bind(actor_id)
        .bind(now)
        .fetch_one(&mut *tx)
        .await
        .map_err(map_db_error)?;

        let update_sql = concat!(
            r#"
            UPDATE photography_jobs
            SET
                delivery_channel = $2,
                delivery_status = $3,
                delivery_reference = $4,
                delivery_updated_at = $5,
                warranty_status = $6,
                warranty_expires_at = $7,
                updated_at = $5
            WHERE job_id = $1
            RETURNING "#,
            job_select_columns!(),
        );
        let updated_job_row = sqlx::query(update_sql)
            .bind(job_id)
            .bind(channel.as_str())
            .bind(req.status.as_str())
            .bind(&stored_reference)
            .bind(now)
            .bind(next_warranty_status.as_str())
            .bind(next_warranty_expires_at)
            .fetch_one(&mut *tx)
            .await
            .map_err(map_db_error)?;

        if auto_activated {
            sqlx::query(
                r#"
                INSERT INTO svitanok_job_warranties (
                    warranty_event_id, job_id, event_kind, reason, resolution,
                    expires_at, recorded_by, created_at
                )
                VALUES ($1, $2, 'activated', $3, '', $4, $5, $6)
                "#,
            )
            .bind(Uuid::new_v4())
            .bind(job_id)
            .bind("automatic activation on delivery completion")
            .bind(next_warranty_expires_at)
            .bind(actor_id)
            .bind(now)
            .execute(&mut *tx)
            .await
            .map_err(map_db_error)?;
        }

        tx.commit().await?;
        Ok(JobDeliveryMutationResponse {
            job: map_job_row(&updated_job_row)?,
            delivery: map_delivery_row(&delivery_row)?,
        })
    }

    async fn list_deliveries(&self, job_id: Uuid) -> Result<Vec<JobDeliveryRecord>, ApiError> {
        let exists: bool =
            sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM photography_jobs WHERE job_id = $1)")
                .bind(job_id)
                .fetch_one(&self.pool)
                .await?;
        if !exists {
            return Err(ApiError::NotFound(format!("job '{job_id}' not found")));
        }

        let rows = sqlx::query(
            r#"
            SELECT
                delivery_id, job_id, version, channel, status, asset_count,
                delivery_reference, notes, recorded_by, created_at
            FROM svitanok_job_deliveries
            WHERE job_id = $1
            ORDER BY version DESC
            "#,
        )
        .bind(job_id)
        .fetch_all(&self.pool)
        .await?;

        rows.iter().map(map_delivery_row).collect()
    }

    async fn update_warranty(
        &self,
        job_id: Uuid,
        req: UpdateWarrantyRequest,
        actor_id: Option<Uuid>,
    ) -> Result<JobWarrantyMutationResponse, ApiError> {
        let mut tx = self.pool.begin().await?;
        let lock_sql = concat!(
            "SELECT ",
            job_select_columns!(),
            " FROM photography_jobs WHERE job_id = $1 FOR UPDATE"
        );
        let current_row = sqlx::query(lock_sql)
            .bind(job_id)
            .fetch_optional(&mut *tx)
            .await?
            .ok_or_else(|| ApiError::NotFound(format!("job '{job_id}' not found")))?;
        let current_job = map_job_row(&current_row)?;

        let now = Utc::now();
        let mutation = compute_warranty_mutation(&current_job, &req, now)?;

        let event_row = sqlx::query(
            r#"
            INSERT INTO svitanok_job_warranties (
                warranty_event_id, job_id, event_kind, reason, resolution,
                expires_at, recorded_by, created_at
            )
            VALUES ($1, $2, $3, $4, $5, $6, $7, $8)
            RETURNING
                warranty_event_id, job_id, event_kind, reason, resolution,
                expires_at, recorded_by, created_at
            "#,
        )
        .bind(Uuid::new_v4())
        .bind(job_id)
        .bind(mutation.event_kind.as_str())
        .bind(&mutation.reason)
        .bind(&mutation.resolution)
        .bind(mutation.next_expires_at)
        .bind(actor_id)
        .bind(now)
        .fetch_one(&mut *tx)
        .await
        .map_err(map_db_error)?;

        let update_sql = concat!(
            r#"
            UPDATE photography_jobs
            SET
                warranty_status = $2,
                warranty_expires_at = $3,
                warranty_notes = $4,
                updated_at = $5
            WHERE job_id = $1
            RETURNING "#,
            job_select_columns!(),
        );
        let updated_job_row = sqlx::query(update_sql)
            .bind(job_id)
            .bind(mutation.next_status.as_str())
            .bind(mutation.next_expires_at)
            .bind(&mutation.next_notes)
            .bind(now)
            .fetch_one(&mut *tx)
            .await
            .map_err(map_db_error)?;

        tx.commit().await?;
        Ok(JobWarrantyMutationResponse {
            job: map_job_row(&updated_job_row)?,
            event: map_warranty_row(&event_row)?,
        })
    }

    async fn list_warranties(&self, job_id: Uuid) -> Result<Vec<JobWarrantyEvent>, ApiError> {
        let exists: bool =
            sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM photography_jobs WHERE job_id = $1)")
                .bind(job_id)
                .fetch_one(&self.pool)
                .await?;
        if !exists {
            return Err(ApiError::NotFound(format!("job '{job_id}' not found")));
        }

        let rows = sqlx::query(
            r#"
            SELECT
                warranty_event_id, job_id, event_kind, reason, resolution,
                expires_at, recorded_by, created_at
            FROM svitanok_job_warranties
            WHERE job_id = $1
            ORDER BY created_at DESC
            "#,
        )
        .bind(job_id)
        .fetch_all(&self.pool)
        .await?;

        rows.iter().map(map_warranty_row).collect()
    }

    async fn execute_batch(
        &self,
        idempotency_key: &str,
        req: ExecuteBatchRequest,
        actor_id: Option<Uuid>,
    ) -> Result<BatchCommandRecord, ApiError> {
        let key = validate_idempotency_key(idempotency_key)?;
        validate_batch_request(&req)?;
        let request_hash = compute_batch_request_hash(&req);

        let existing_row = sqlx::query(
            r#"
            SELECT
                batch_id, idempotency_key, action, request_hash, actor_id,
                total_count, succeeded_count, failed_count, result_json, created_at
            FROM svitanok_batch_commands
            WHERE idempotency_key = $1
            "#,
        )
        .bind(&key)
        .fetch_optional(&self.pool)
        .await?;

        if let Some(row) = existing_row {
            let existing = map_batch_row(&row, true)?;
            if existing.request_hash != request_hash {
                return Err(ApiError::Conflict(
                    "idempotency_key already used with a different batch payload".to_string(),
                ));
            }
            return Ok(existing);
        }

        let mut results = Vec::with_capacity(req.job_ids.len());
        let mut succeeded_count = 0usize;
        let mut failed_count = 0usize;

        for &job_id in &req.job_ids {
            let item_result: Result<PhotographyJob, ApiError> = match req.action {
                BatchCommandAction::TransitionState => {
                    self.transition_job(
                        job_id,
                        TransitionJobRequest {
                            target_state: req.target_state.expect("validated target_state"),
                            gallery_id: req.gallery_id.clone(),
                            notes: req.notes.clone(),
                        },
                    )
                    .await
                }
                BatchCommandAction::UpdateDelivery => self
                    .record_delivery(
                        job_id,
                        RecordDeliveryRequest {
                            channel: req.delivery_channel,
                            status: req.delivery_status.expect("validated delivery_status"),
                            asset_count: req.asset_count,
                            delivery_reference: req.delivery_reference.clone(),
                            notes: req.notes.clone(),
                        },
                        actor_id,
                    )
                    .await
                    .map(|resp| resp.job),
                BatchCommandAction::ActivateWarranty => self
                    .update_warranty(
                        job_id,
                        UpdateWarrantyRequest {
                            action: WarrantyAction::Activate,
                            reason: req.reason.clone(),
                            resolution: None,
                            extend_days: None,
                        },
                        actor_id,
                    )
                    .await
                    .map(|resp| resp.job),
                BatchCommandAction::OpenWarrantyClaim => self
                    .update_warranty(
                        job_id,
                        UpdateWarrantyRequest {
                            action: WarrantyAction::OpenClaim,
                            reason: req.reason.clone(),
                            resolution: None,
                            extend_days: None,
                        },
                        actor_id,
                    )
                    .await
                    .map(|resp| resp.job),
                BatchCommandAction::ResolveWarrantyClaim => self
                    .update_warranty(
                        job_id,
                        UpdateWarrantyRequest {
                            action: WarrantyAction::ResolveClaim,
                            reason: req.reason.clone(),
                            resolution: req.resolution.clone(),
                            extend_days: None,
                        },
                        actor_id,
                    )
                    .await
                    .map(|resp| resp.job),
            };

            match item_result {
                Ok(job) => {
                    succeeded_count += 1;
                    results.push(BatchItemOutcome {
                        job_id,
                        ok: true,
                        status: "applied".to_string(),
                        error: None,
                        state: Some(job.state),
                        delivery_status: Some(job.delivery_status),
                        warranty_status: Some(job.warranty_status),
                    });
                }
                Err(err) => {
                    failed_count += 1;
                    results.push(BatchItemOutcome {
                        job_id,
                        ok: false,
                        status: "failed".to_string(),
                        error: Some(err.to_string()),
                        state: None,
                        delivery_status: None,
                        warranty_status: None,
                    });
                }
            }
        }

        let batch_id = Uuid::new_v4();
        let now = Utc::now();
        let result_json =
            serde_json::to_value(&results).map_err(|e| ApiError::Internal(e.to_string()))?;

        let insert_res = sqlx::query(
            r#"
            INSERT INTO svitanok_batch_commands (
                batch_id, idempotency_key, action, request_hash, actor_id,
                total_count, succeeded_count, failed_count, result_json, created_at
            )
            VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10)
            RETURNING
                batch_id, idempotency_key, action, request_hash, actor_id,
                total_count, succeeded_count, failed_count, result_json, created_at
            "#,
        )
        .bind(batch_id)
        .bind(&key)
        .bind(req.action.as_str())
        .bind(&request_hash)
        .bind(actor_id)
        .bind(results.len() as i32)
        .bind(succeeded_count as i32)
        .bind(failed_count as i32)
        .bind(&result_json)
        .bind(now)
        .fetch_one(&self.pool)
        .await;

        match insert_res {
            Ok(row) => map_batch_row(&row, false),
            Err(sqlx::Error::Database(db_err)) if db_err.code().as_deref() == Some("23505") => {
                let row = sqlx::query(
                    r#"
                    SELECT
                        batch_id, idempotency_key, action, request_hash, actor_id,
                        total_count, succeeded_count, failed_count, result_json, created_at
                    FROM svitanok_batch_commands
                    WHERE idempotency_key = $1
                    "#,
                )
                .bind(&key)
                .fetch_one(&self.pool)
                .await?;
                let existing = map_batch_row(&row, true)?;
                if existing.request_hash != request_hash {
                    return Err(ApiError::Conflict(
                        "idempotency_key already used with a different batch payload".to_string(),
                    ));
                }
                Ok(existing)
            }
            Err(err) => Err(map_db_error(err)),
        }
    }

    async fn list_batches(&self, limit: usize) -> Result<Vec<BatchCommandRecord>, ApiError> {
        let max_items = limit.clamp(1, 100) as i64;
        let rows = sqlx::query(
            r#"
            SELECT
                batch_id, idempotency_key, action, request_hash, actor_id,
                total_count, succeeded_count, failed_count, result_json, created_at
            FROM svitanok_batch_commands
            ORDER BY created_at DESC
            LIMIT $1
            "#,
        )
        .bind(max_items)
        .fetch_all(&self.pool)
        .await?;

        rows.iter().map(|row| map_batch_row(row, false)).collect()
    }
}
