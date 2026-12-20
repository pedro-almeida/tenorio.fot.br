/*
[PT-BR]: Implementação PostgreSQL (SQLx) do JobStore para trabalhos fotográficos do Svitanok com transições transacionais seguras.
[EN-GB]: PostgreSQL (SQLx) implementation of JobStore for Svitanok photography jobs with safe transactional transitions.
[AI-CTX]:
@llm-context: PostgreSQL job store adapter at backend/src/jobs/postgres.rs.
@llm-invariant: Uses parameterized runtime queries and FOR UPDATE transactions to enforce strict state transitions; zero compile-time DB requirement.
@llm-security: Never leaks raw SQL or credentials in HTTP errors.
*/

use async_trait::async_trait;
use chrono::Utc;
use sqlx::{PgPool, Postgres, QueryBuilder, Row};
use uuid::Uuid;

use crate::error::ApiError;
use crate::jobs::models::{
    CreateJobRequest, JobState, ListJobsQuery, PhotographyJob, TransitionJobRequest,
};
use crate::jobs::store::{
    normalize_non_empty, normalize_optional_gallery_id, resolve_list_window, validate_transition,
    JobStore,
};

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
    Ok(PhotographyJob {
        job_id: row.try_get("job_id")?,
        job_code: row.try_get("job_code")?,
        title: row.try_get("title")?,
        notes: row.try_get("notes")?,
        state,
        scheduled_at: row.try_get("scheduled_at")?,
        reservation_id: row.try_get("reservation_id")?,
        gallery_id: row.try_get("gallery_id")?,
        photographed_at: row.try_get("photographed_at")?,
        selection_sent_at: row.try_get("selection_sent_at")?,
        client_chose_at: row.try_get("client_chose_at")?,
        delivered_at: row.try_get("delivered_at")?,
        cancelled_at: row.try_get("cancelled_at")?,
        created_at: row.try_get("created_at")?,
        updated_at: row.try_get("updated_at")?,
    })
}

fn map_db_error(err: sqlx::Error) -> ApiError {
    if let sqlx::Error::Database(db_err) = &err {
        if let Some(code) = db_err.code() {
            if code == "23505" {
                return ApiError::Conflict("job_code already exists".to_string());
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
        let notes = req.notes.unwrap_or_default().trim().to_string();
        let gallery_id = normalize_optional_gallery_id(req.gallery_id)?;
        let job_id = Uuid::new_v4();
        let now = Utc::now();

        let row = sqlx::query(
            r#"
            INSERT INTO photography_jobs (
                job_id, job_code, title, notes, state, scheduled_at,
                reservation_id, gallery_id, created_at, updated_at
            )
            VALUES ($1, $2, $3, $4, 'scheduled', $5, $6, $7, $8, $8)
            RETURNING
                job_id, job_code, title, notes, state, scheduled_at,
                reservation_id, gallery_id, photographed_at, selection_sent_at,
                client_chose_at, delivered_at, cancelled_at, created_at, updated_at
            "#,
        )
        .bind(job_id)
        .bind(&job_code)
        .bind(&title)
        .bind(&notes)
        .bind(req.scheduled_at)
        .bind(req.reservation_id)
        .bind(&gallery_id)
        .bind(now)
        .fetch_one(&self.pool)
        .await
        .map_err(map_db_error)?;

        map_job_row(&row)
    }

    async fn get_job(&self, job_id: Uuid) -> Result<Option<PhotographyJob>, ApiError> {
        let row = sqlx::query(
            r#"
            SELECT
                job_id, job_code, title, notes, state, scheduled_at,
                reservation_id, gallery_id, photographed_at, selection_sent_at,
                client_chose_at, delivered_at, cancelled_at, created_at, updated_at
            FROM photography_jobs
            WHERE job_id = $1
            "#,
        )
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

        let mut tx = self.pool.begin().await?;
        let current_row = sqlx::query(
            r#"
            SELECT
                job_id, job_code, title, notes, state, scheduled_at,
                reservation_id, gallery_id, photographed_at, selection_sent_at,
                client_chose_at, delivered_at, cancelled_at, created_at, updated_at
            FROM photography_jobs
            WHERE job_id = $1
            FOR UPDATE
            "#,
        )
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
        let next_notes = req
            .notes
            .map(|n| n.trim().to_string())
            .unwrap_or(current_job.notes);

        let updated_row = sqlx::query(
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
                updated_at = $10
            WHERE job_id = $1
            RETURNING
                job_id, job_code, title, notes, state, scheduled_at,
                reservation_id, gallery_id, photographed_at, selection_sent_at,
                client_chose_at, delivered_at, cancelled_at, created_at, updated_at
            "#,
        )
        .bind(job_id)
        .bind(req.target_state.as_str())
        .bind(&gallery_id)
        .bind(&next_notes)
        .bind(photographed_at)
        .bind(selection_sent_at)
        .bind(client_chose_at)
        .bind(delivered_at)
        .bind(cancelled_at)
        .bind(now)
        .fetch_one(&mut *tx)
        .await
        .map_err(map_db_error)?;

        tx.commit().await?;
        map_job_row(&updated_row)
    }

    async fn list_jobs(&self, query: ListJobsQuery) -> Result<Vec<PhotographyJob>, ApiError> {
        let (from, to, upper_exclusive) = resolve_list_window(query.date, query.from, query.to)?;
        let mut builder: QueryBuilder<Postgres> = QueryBuilder::new(
            r#"
            SELECT
                job_id, job_code, title, notes, state, scheduled_at,
                reservation_id, gallery_id, photographed_at, selection_sent_at,
                client_chose_at, delivered_at, cancelled_at, created_at, updated_at
            FROM photography_jobs
            WHERE TRUE
            "#,
        );

        if let Some(state) = query.state {
            builder.push(" AND state = ");
            builder.push_bind(state.as_str());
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
        builder.push(" ORDER BY scheduled_at DESC, created_at DESC");

        let rows = builder.build().fetch_all(&self.pool).await?;
        rows.iter().map(map_job_row).collect()
    }
}
