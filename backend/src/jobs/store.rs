/*
[PT-BR]: Contrato de armazenamento JobStore, validação compartilhada de transições e implementação em memória do módulo Svitanok.
[EN-GB]: JobStore storage trait, shared transition validation helpers, and in-memory adapter for the Svitanok module.
[AI-CTX]:
@llm-context: Job storage abstraction at backend/src/jobs/store.rs.
@llm-invariant: Keeps InMemoryJobStore and PgJobStore semantically identical; rejects duplicate job_code and invalid state transitions with 409 Conflict.
@llm-workflow: Supports creating jobs, fetching by ID, strict workflow transitions with optional gallery linking, and filtering by state/period.
*/

use std::collections::HashMap;
use std::sync::Arc;

use async_trait::async_trait;
use chrono::{DateTime, Duration, NaiveDate, Utc};
use tokio::sync::RwLock;
use uuid::Uuid;

use crate::error::ApiError;
use crate::jobs::models::{
    CreateJobRequest, JobState, ListJobsQuery, PhotographyJob, TransitionJobRequest,
};

#[async_trait]
pub trait JobStore: Send + Sync {
    async fn create_job(&self, req: CreateJobRequest) -> Result<PhotographyJob, ApiError>;
    async fn get_job(&self, job_id: Uuid) -> Result<Option<PhotographyJob>, ApiError>;
    async fn transition_job(
        &self,
        job_id: Uuid,
        req: TransitionJobRequest,
    ) -> Result<PhotographyJob, ApiError>;
    async fn list_jobs(&self, query: ListJobsQuery) -> Result<Vec<PhotographyJob>, ApiError>;
}

pub fn normalize_non_empty(value: &str, field: &str) -> Result<String, ApiError> {
    let trimmed = value.trim();
    if trimmed.is_empty() {
        return Err(ApiError::BadRequest(format!("{field} must not be empty")));
    }
    Ok(trimmed.to_string())
}

pub fn normalize_optional_gallery_id(
    gallery_id: Option<String>,
) -> Result<Option<String>, ApiError> {
    match gallery_id {
        None => Ok(None),
        Some(raw) => {
            let trimmed = raw.trim();
            if trimmed.is_empty() {
                return Err(ApiError::BadRequest(
                    "gallery_id must not be empty when provided".to_string(),
                ));
            }
            Ok(Some(trimmed.to_string()))
        }
    }
}

pub fn validate_transition(current: JobState, target: JobState) -> Result<(), ApiError> {
    if current.is_final() {
        return Err(ApiError::Conflict(format!(
            "cannot transition job out of final state '{}'",
            current.as_str()
        )));
    }
    if !current.can_transition_to(target) {
        return Err(ApiError::Conflict(format!(
            "invalid job state transition from '{}' to '{}'",
            current.as_str(),
            target.as_str()
        )));
    }
    Ok(())
}

pub type ListWindow = (Option<DateTime<Utc>>, Option<DateTime<Utc>>, bool);

/// Resolves list query filters into `(from, to, upper_exclusive)`.
pub fn resolve_list_window(
    date: Option<NaiveDate>,
    from: Option<DateTime<Utc>>,
    to: Option<DateTime<Utc>>,
) -> Result<ListWindow, ApiError> {
    if date.is_some() && (from.is_some() || to.is_some()) {
        return Err(ApiError::BadRequest(
            "cannot combine 'date' filter with 'from'/'to' filters".to_string(),
        ));
    }
    if let Some(d) = date {
        let start = d
            .and_hms_opt(0, 0, 0)
            .ok_or_else(|| ApiError::BadRequest("invalid date filter".to_string()))?
            .and_utc();
        let end = start + Duration::days(1);
        return Ok((Some(start), Some(end), true));
    }
    if let (Some(f), Some(t)) = (from, to) {
        if f > t {
            return Err(ApiError::BadRequest(
                "'from' timestamp must not be after 'to'".to_string(),
            ));
        }
    }
    Ok((from, to, false))
}

#[derive(Default, Clone)]
pub struct InMemoryJobStore {
    inner: Arc<RwLock<HashMap<Uuid, PhotographyJob>>>,
}

impl InMemoryJobStore {
    pub fn new() -> Self {
        Self::default()
    }
}

#[async_trait]
impl JobStore for InMemoryJobStore {
    async fn create_job(&self, req: CreateJobRequest) -> Result<PhotographyJob, ApiError> {
        let job_code = normalize_non_empty(&req.job_code, "job_code")?;
        let title = normalize_non_empty(&req.title, "title")?;
        let notes = req.notes.unwrap_or_default().trim().to_string();
        let gallery_id = normalize_optional_gallery_id(req.gallery_id)?;

        let mut map = self.inner.write().await;
        if map.values().any(|job| job.job_code == job_code) {
            return Err(ApiError::Conflict(format!(
                "job_code '{job_code}' already exists"
            )));
        }

        let now = Utc::now();
        let job = PhotographyJob {
            job_id: Uuid::new_v4(),
            job_code,
            title,
            notes,
            state: JobState::Scheduled,
            scheduled_at: req.scheduled_at,
            reservation_id: req.reservation_id,
            gallery_id,
            photographed_at: None,
            selection_sent_at: None,
            client_chose_at: None,
            delivered_at: None,
            cancelled_at: None,
            created_at: now,
            updated_at: now,
        };
        map.insert(job.job_id, job.clone());
        Ok(job)
    }

    async fn get_job(&self, job_id: Uuid) -> Result<Option<PhotographyJob>, ApiError> {
        let map = self.inner.read().await;
        Ok(map.get(&job_id).cloned())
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

        let mut map = self.inner.write().await;
        let job = map
            .get_mut(&job_id)
            .ok_or_else(|| ApiError::NotFound(format!("job '{job_id}' not found")))?;

        validate_transition(job.state, req.target_state)?;

        let now = Utc::now();
        job.state = req.target_state;
        match req.target_state {
            JobState::Photographed => job.photographed_at = Some(now),
            JobState::SelectionSent => job.selection_sent_at = Some(now),
            JobState::ClientChose => job.client_chose_at = Some(now),
            JobState::Delivered => job.delivered_at = Some(now),
            JobState::Cancelled => job.cancelled_at = Some(now),
            JobState::Scheduled => {}
        }
        if let Some(gid) = gallery_id {
            job.gallery_id = Some(gid);
        }
        if let Some(notes) = req.notes {
            job.notes = notes.trim().to_string();
        }
        job.updated_at = now;
        Ok(job.clone())
    }

    async fn list_jobs(&self, query: ListJobsQuery) -> Result<Vec<PhotographyJob>, ApiError> {
        let (from, to, upper_exclusive) = resolve_list_window(query.date, query.from, query.to)?;
        let map = self.inner.read().await;
        let mut jobs: Vec<PhotographyJob> = map
            .values()
            .filter(|job| {
                if let Some(state) = query.state {
                    if job.state != state {
                        return false;
                    }
                }
                if let Some(f) = from {
                    if job.scheduled_at < f {
                        return false;
                    }
                }
                if let Some(t) = to {
                    if upper_exclusive {
                        if job.scheduled_at >= t {
                            return false;
                        }
                    } else if job.scheduled_at > t {
                        return false;
                    }
                }
                true
            })
            .cloned()
            .collect();
        jobs.sort_by(|a, b| {
            b.scheduled_at
                .cmp(&a.scheduled_at)
                .then_with(|| b.created_at.cmp(&a.created_at))
        });
        Ok(jobs)
    }
}
