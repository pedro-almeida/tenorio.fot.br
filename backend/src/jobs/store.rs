/*
[PT-BR]: Contrato de armazenamento JobStore, validadores de fila/entrega/garantia/lote idempotente e implementação em memória do módulo Svitanok.
[EN-GB]: JobStore storage trait, queue/delivery/warranty/idempotent-batch validators, and in-memory adapter for the Svitanok module.
[AI-CTX]:
@llm-context: Job storage abstraction at backend/src/jobs/store.rs.
@llm-invariant: Keeps InMemoryJobStore and PgJobStore semantically identical; enforces strict state transitions, PII-free synthetic strings, and deterministic SHA-256 idempotency for batch commands.
@llm-workflow: Supports job queue triage, versioned deliveries, warranty lifecycle events, and idempotent batch execution.
*/

use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::Arc;

use async_trait::async_trait;
use chrono::{DateTime, Duration, NaiveDate, Utc};
use sha2::{Digest, Sha256};
use tokio::sync::RwLock;
use uuid::Uuid;

use crate::error::ApiError;
use crate::jobs::models::{
    BatchCommandAction, BatchCommandRecord, BatchItemOutcome, CreateJobRequest, DeliveryStatus,
    ExecuteBatchRequest, JobDeliveryMutationResponse, JobDeliveryRecord, JobQueueResponse,
    JobState, JobWarrantyEvent, JobWarrantyMutationResponse, ListJobsQuery, PhotographyJob,
    RecordDeliveryRequest, TransitionJobRequest, UpdateWarrantyRequest, WarrantyAction,
    WarrantyEventKind, WarrantyStatus, DEFAULT_JOB_PRIORITY, DEFAULT_WARRANTY_DAYS,
    MAX_BATCH_JOB_IDS, MAX_DELIVERY_ASSET_COUNT, MAX_JOB_PRIORITY, MAX_WARRANTY_DAYS,
    MIN_JOB_PRIORITY,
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
    async fn get_job_queue(&self) -> Result<JobQueueResponse, ApiError>;
    async fn record_delivery(
        &self,
        job_id: Uuid,
        req: RecordDeliveryRequest,
        actor_id: Option<Uuid>,
    ) -> Result<JobDeliveryMutationResponse, ApiError>;
    async fn list_deliveries(&self, job_id: Uuid) -> Result<Vec<JobDeliveryRecord>, ApiError>;
    async fn update_warranty(
        &self,
        job_id: Uuid,
        req: UpdateWarrantyRequest,
        actor_id: Option<Uuid>,
    ) -> Result<JobWarrantyMutationResponse, ApiError>;
    async fn list_warranties(&self, job_id: Uuid) -> Result<Vec<JobWarrantyEvent>, ApiError>;
    async fn execute_batch(
        &self,
        idempotency_key: &str,
        req: ExecuteBatchRequest,
        actor_id: Option<Uuid>,
    ) -> Result<BatchCommandRecord, ApiError>;
    async fn list_batches(&self, limit: usize) -> Result<Vec<BatchCommandRecord>, ApiError>;
}

pub fn normalize_non_empty(value: &str, field: &str) -> Result<String, ApiError> {
    let trimmed = value.trim();
    if trimmed.is_empty() {
        return Err(ApiError::BadRequest(format!("{field} must not be empty")));
    }
    if trimmed.chars().any(|c| c.is_control()) {
        return Err(ApiError::BadRequest(format!(
            "{field} must not contain control characters"
        )));
    }
    Ok(trimmed.to_string())
}

pub fn normalize_optional_text(
    value: Option<String>,
    field: &str,
    max_len: usize,
) -> Result<String, ApiError> {
    let trimmed = value.unwrap_or_default().trim().to_string();
    if trimmed.chars().count() > max_len {
        return Err(ApiError::BadRequest(format!(
            "{field} must be at most {max_len} characters"
        )));
    }
    if trimmed.chars().any(|c| c.is_control()) {
        return Err(ApiError::BadRequest(format!(
            "{field} must not contain control characters"
        )));
    }
    if contains_possible_pii(&trimmed) {
        return Err(ApiError::BadRequest(format!(
            "{field} must use synthetic text without e-mail or document numbers"
        )));
    }
    Ok(trimmed)
}

pub fn contains_possible_pii(text: &str) -> bool {
    if text.contains('@') {
        return true;
    }
    let digits_only: String = text.chars().filter(|c| c.is_ascii_digit()).collect();
    if digits_only.len() >= 11 {
        let mut consecutive_digits = 0usize;
        for ch in text.chars() {
            if ch.is_ascii_digit() {
                consecutive_digits += 1;
                if consecutive_digits >= 11 {
                    return true;
                }
            } else {
                consecutive_digits = 0;
            }
        }
        // Formatted CPF (000.000.000-00) or CNPJ (00.000.000/0000-00)
        if text.contains('.') && (text.contains('-') || text.contains('/')) {
            return true;
        }
    }
    false
}

pub fn validate_priority(priority: Option<i16>) -> Result<i16, ApiError> {
    let value = priority.unwrap_or(DEFAULT_JOB_PRIORITY);
    if !(MIN_JOB_PRIORITY..=MAX_JOB_PRIORITY).contains(&value) {
        return Err(ApiError::BadRequest(format!(
            "priority must be between {MIN_JOB_PRIORITY} and {MAX_JOB_PRIORITY}"
        )));
    }
    Ok(value)
}

pub fn validate_warranty_days(days: Option<i32>) -> Result<i32, ApiError> {
    let value = days.unwrap_or(DEFAULT_WARRANTY_DAYS);
    if !(0..=MAX_WARRANTY_DAYS).contains(&value) {
        return Err(ApiError::BadRequest(format!(
            "warranty_days must be between 0 and {MAX_WARRANTY_DAYS}"
        )));
    }
    Ok(value)
}

pub fn validate_asset_count(count: Option<i32>) -> Result<i32, ApiError> {
    let value = count.unwrap_or(0);
    if !(0..=MAX_DELIVERY_ASSET_COUNT).contains(&value) {
        return Err(ApiError::BadRequest(format!(
            "asset_count must be between 0 and {MAX_DELIVERY_ASSET_COUNT}"
        )));
    }
    Ok(value)
}

pub fn validate_idempotency_key(raw: &str) -> Result<String, ApiError> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.chars().count() > 128 {
        return Err(ApiError::BadRequest(
            "idempotency_key must be between 1 and 128 characters".to_string(),
        ));
    }
    if trimmed.chars().any(|c| c.is_control()) {
        return Err(ApiError::BadRequest(
            "idempotency_key must not contain control characters".to_string(),
        ));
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
            if trimmed.chars().any(|c| c.is_control()) {
                return Err(ApiError::BadRequest(
                    "gallery_id must not contain control characters".to_string(),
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

pub fn validate_batch_request(req: &ExecuteBatchRequest) -> Result<(), ApiError> {
    if req.job_ids.is_empty() {
        return Err(ApiError::BadRequest(
            "job_ids must contain at least one job_id".to_string(),
        ));
    }
    if req.job_ids.len() > MAX_BATCH_JOB_IDS {
        return Err(ApiError::BadRequest(format!(
            "job_ids must contain at most {MAX_BATCH_JOB_IDS} items"
        )));
    }
    let mut seen = HashSet::with_capacity(req.job_ids.len());
    for id in &req.job_ids {
        if !seen.insert(*id) {
            return Err(ApiError::BadRequest(format!(
                "duplicate job_id '{id}' in batch request"
            )));
        }
    }

    match req.action {
        BatchCommandAction::TransitionState => {
            let target = req.target_state.ok_or_else(|| {
                ApiError::BadRequest(
                    "target_state is required for transition_state batch action".to_string(),
                )
            })?;
            if target == JobState::Cancelled && req.gallery_id.is_some() {
                return Err(ApiError::BadRequest(
                    "cannot attach gallery_id when cancelling jobs".to_string(),
                ));
            }
        }
        BatchCommandAction::UpdateDelivery => {
            if req.delivery_status.is_none() {
                return Err(ApiError::BadRequest(
                    "delivery_status is required for update_delivery batch action".to_string(),
                ));
            }
            let _ = validate_asset_count(req.asset_count)?;
        }
        BatchCommandAction::ActivateWarranty => {}
        BatchCommandAction::OpenWarrantyClaim => {
            let reason = normalize_optional_text(req.reason.clone(), "reason", 240)?;
            if reason.is_empty() {
                return Err(ApiError::BadRequest(
                    "reason is required for open_warranty_claim batch action".to_string(),
                ));
            }
        }
        BatchCommandAction::ResolveWarrantyClaim => {
            let resolution = normalize_optional_text(req.resolution.clone(), "resolution", 240)?;
            if resolution.is_empty() {
                return Err(ApiError::BadRequest(
                    "resolution is required for resolve_warranty_claim batch action".to_string(),
                ));
            }
        }
    }

    let _ = normalize_optional_text(req.delivery_reference.clone(), "delivery_reference", 160)?;
    let _ = normalize_optional_text(req.notes.clone(), "notes", 240)?;
    let _ = normalize_optional_gallery_id(req.gallery_id.clone())?;
    Ok(())
}

pub fn compute_batch_request_hash(req: &ExecuteBatchRequest) -> String {
    let canonical = serde_json::json!({
        "action": req.action.as_str(),
        "job_ids": req.job_ids,
        "target_state": req.target_state.map(|s| s.as_str()),
        "gallery_id": req.gallery_id.as_deref().map(str::trim),
        "delivery_channel": req.delivery_channel.map(|c| c.as_str()),
        "delivery_status": req.delivery_status.map(|s| s.as_str()),
        "delivery_reference": req.delivery_reference.as_deref().map(str::trim),
        "asset_count": req.asset_count,
        "reason": req.reason.as_deref().map(str::trim),
        "resolution": req.resolution.as_deref().map(str::trim),
        "notes": req.notes.as_deref().map(str::trim),
    });
    let mut hasher = Sha256::new();
    hasher.update(canonical.to_string().as_bytes());
    hex::encode(hasher.finalize())
}

pub fn build_job_queue_response(
    all_jobs: &[PhotographyJob],
    now: DateTime<Utc>,
) -> JobQueueResponse {
    let mut by_state: BTreeMap<String, usize> = BTreeMap::new();
    let mut active_items: Vec<PhotographyJob> = Vec::new();
    let mut overdue_count = 0usize;
    let mut ready_for_delivery_count = 0usize;
    let mut open_warranty_claims_count = 0usize;

    for job in all_jobs {
        *by_state.entry(job.state.as_str().to_string()).or_insert(0) += 1;
        if job.warranty_status == WarrantyStatus::ClaimOpen {
            open_warranty_claims_count += 1;
        }
        if job.delivery_status == DeliveryStatus::Ready && job.state != JobState::Cancelled {
            ready_for_delivery_count += 1;
        }
        if !job.state.is_final() {
            if let Some(due_at) = job.due_at {
                if due_at < now {
                    overdue_count += 1;
                }
            }
            active_items.push(job.clone());
        }
    }

    sort_queue_jobs(&mut active_items);

    JobQueueResponse {
        total_active: active_items.len(),
        overdue_count,
        ready_for_delivery_count,
        open_warranty_claims_count,
        by_state,
        items: active_items,
    }
}

pub fn sort_queue_jobs(jobs: &mut [PhotographyJob]) {
    jobs.sort_by(|a, b| {
        a.priority
            .cmp(&b.priority)
            .then_with(|| match (a.due_at, b.due_at) {
                (Some(da), Some(db)) => da.cmp(&db),
                (Some(_), None) => std::cmp::Ordering::Less,
                (None, Some(_)) => std::cmp::Ordering::Greater,
                (None, None) => std::cmp::Ordering::Equal,
            })
            .then_with(|| a.scheduled_at.cmp(&b.scheduled_at))
            .then_with(|| a.created_at.cmp(&b.created_at))
    });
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

pub struct ComputedWarrantyMutation {
    pub next_status: WarrantyStatus,
    pub next_expires_at: Option<DateTime<Utc>>,
    pub next_notes: String,
    pub event_kind: WarrantyEventKind,
    pub reason: String,
    pub resolution: String,
}

pub fn compute_warranty_mutation(
    job: &PhotographyJob,
    req: &UpdateWarrantyRequest,
    now: DateTime<Utc>,
) -> Result<ComputedWarrantyMutation, ApiError> {
    if job.state == JobState::Cancelled {
        return Err(ApiError::Conflict(
            "cannot manage warranty on a cancelled job".to_string(),
        ));
    }

    let reason = normalize_optional_text(req.reason.clone(), "reason", 240)?;
    let resolution = normalize_optional_text(req.resolution.clone(), "resolution", 240)?;

    match req.action {
        WarrantyAction::Activate => {
            if job.state != JobState::Delivered && job.delivery_status != DeliveryStatus::Delivered
            {
                return Err(ApiError::Conflict(
                    "warranty can only be activated after job or delivery is marked delivered"
                        .to_string(),
                ));
            }
            if job.warranty_status == WarrantyStatus::ClaimOpen {
                return Err(ApiError::Conflict(
                    "warranty already has an open claim".to_string(),
                ));
            }
            let days = req.extend_days.unwrap_or(job.warranty_days);
            let validated_days = validate_warranty_days(Some(days))?;
            if validated_days <= 0 {
                return Err(ApiError::BadRequest(
                    "warranty activation requires positive warranty days".to_string(),
                ));
            }
            let expires_at = Some(now + Duration::days(i64::from(validated_days)));
            let next_notes = if reason.is_empty() {
                job.warranty_notes.clone()
            } else {
                reason.clone()
            };
            Ok(ComputedWarrantyMutation {
                next_status: WarrantyStatus::Active,
                next_expires_at: expires_at,
                next_notes,
                event_kind: WarrantyEventKind::Activated,
                reason,
                resolution: String::new(),
            })
        }
        WarrantyAction::OpenClaim => {
            if !matches!(
                job.warranty_status,
                WarrantyStatus::Active | WarrantyStatus::Resolved
            ) {
                return Err(ApiError::Conflict(format!(
                    "cannot open warranty claim from warranty status '{}'",
                    job.warranty_status.as_str()
                )));
            }
            if let Some(exp) = job.warranty_expires_at {
                if exp < now {
                    return Err(ApiError::Conflict(
                        "warranty period has expired; extend warranty before opening a claim"
                            .to_string(),
                    ));
                }
            }
            if reason.is_empty() {
                return Err(ApiError::BadRequest(
                    "reason is required to open a warranty claim".to_string(),
                ));
            }
            Ok(ComputedWarrantyMutation {
                next_status: WarrantyStatus::ClaimOpen,
                next_expires_at: job.warranty_expires_at,
                next_notes: reason.clone(),
                event_kind: WarrantyEventKind::ClaimOpened,
                reason,
                resolution: String::new(),
            })
        }
        WarrantyAction::ResolveClaim => {
            if job.warranty_status != WarrantyStatus::ClaimOpen {
                return Err(ApiError::Conflict(format!(
                    "cannot resolve warranty claim from warranty status '{}'",
                    job.warranty_status.as_str()
                )));
            }
            if resolution.is_empty() {
                return Err(ApiError::BadRequest(
                    "resolution is required to resolve a warranty claim".to_string(),
                ));
            }
            Ok(ComputedWarrantyMutation {
                next_status: WarrantyStatus::Resolved,
                next_expires_at: job.warranty_expires_at,
                next_notes: resolution.clone(),
                event_kind: WarrantyEventKind::ClaimResolved,
                reason,
                resolution,
            })
        }
        WarrantyAction::Extend => {
            let extend_days = req.extend_days.ok_or_else(|| {
                ApiError::BadRequest("extend_days is required for warranty extension".to_string())
            })?;
            if !(1..=365).contains(&extend_days) {
                return Err(ApiError::BadRequest(
                    "extend_days must be between 1 and 365".to_string(),
                ));
            }
            if job.warranty_status == WarrantyStatus::None {
                return Err(ApiError::Conflict(
                    "activate warranty before extending it".to_string(),
                ));
            }
            let base = job
                .warranty_expires_at
                .map(|existing| if existing > now { existing } else { now })
                .unwrap_or(now);
            let next_expires_at = Some(base + Duration::days(i64::from(extend_days)));
            let next_status = if job.warranty_status == WarrantyStatus::Expired {
                WarrantyStatus::Active
            } else {
                job.warranty_status
            };
            let next_notes = if reason.is_empty() {
                job.warranty_notes.clone()
            } else {
                reason.clone()
            };
            Ok(ComputedWarrantyMutation {
                next_status,
                next_expires_at,
                next_notes,
                event_kind: WarrantyEventKind::Extended,
                reason,
                resolution,
            })
        }
        WarrantyAction::Expire => {
            if job.warranty_status == WarrantyStatus::None {
                return Err(ApiError::Conflict(
                    "cannot expire a job with no warranty".to_string(),
                ));
            }
            Ok(ComputedWarrantyMutation {
                next_status: WarrantyStatus::Expired,
                next_expires_at: Some(now),
                next_notes: if reason.is_empty() {
                    job.warranty_notes.clone()
                } else {
                    reason.clone()
                },
                event_kind: WarrantyEventKind::Expired,
                reason,
                resolution,
            })
        }
    }
}

#[derive(Default)]
struct InMemoryState {
    jobs: HashMap<Uuid, PhotographyJob>,
    deliveries: HashMap<Uuid, Vec<JobDeliveryRecord>>,
    warranties: HashMap<Uuid, Vec<JobWarrantyEvent>>,
    batches_by_key: HashMap<String, BatchCommandRecord>,
    batches_order: Vec<String>,
}

#[derive(Default, Clone)]
pub struct InMemoryJobStore {
    inner: Arc<RwLock<InMemoryState>>,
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

        let mut state = self.inner.write().await;
        if state.jobs.values().any(|job| job.job_code == job_code) {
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
            priority,
            due_at: req.due_at,
            scheduled_at: req.scheduled_at,
            reservation_id: req.reservation_id,
            gallery_id,
            delivery_channel,
            delivery_status: DeliveryStatus::Pending,
            delivery_reference: String::new(),
            delivery_updated_at: None,
            warranty_status: WarrantyStatus::None,
            warranty_days,
            warranty_expires_at: None,
            warranty_notes: String::new(),
            photographed_at: None,
            selection_sent_at: None,
            client_chose_at: None,
            delivered_at: None,
            cancelled_at: None,
            created_at: now,
            updated_at: now,
        };
        state.jobs.insert(job.job_id, job.clone());
        Ok(job)
    }

    async fn get_job(&self, job_id: Uuid) -> Result<Option<PhotographyJob>, ApiError> {
        let state = self.inner.read().await;
        Ok(state.jobs.get(&job_id).cloned())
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
        let next_notes = match req.notes {
            Some(n) => Some(normalize_optional_text(Some(n), "notes", 500)?),
            None => None,
        };

        let mut state = self.inner.write().await;
        let now = Utc::now();
        let mut auto_activated_warranty: Option<JobWarrantyEvent> = None;

        let updated_job = {
            let job = state
                .jobs
                .get_mut(&job_id)
                .ok_or_else(|| ApiError::NotFound(format!("job '{job_id}' not found")))?;

            validate_transition(job.state, req.target_state)?;

            job.state = req.target_state;
            match req.target_state {
                JobState::Photographed => job.photographed_at = Some(now),
                JobState::SelectionSent => job.selection_sent_at = Some(now),
                JobState::ClientChose => job.client_chose_at = Some(now),
                JobState::Delivered => {
                    job.delivered_at = Some(now);
                    if job.delivery_status != DeliveryStatus::Delivered {
                        job.delivery_status = DeliveryStatus::Delivered;
                        job.delivery_updated_at = Some(now);
                    }
                    if job.warranty_status == WarrantyStatus::None && job.warranty_days > 0 {
                        let expires_at = Some(now + Duration::days(i64::from(job.warranty_days)));
                        job.warranty_status = WarrantyStatus::Active;
                        job.warranty_expires_at = expires_at;
                        auto_activated_warranty = Some(JobWarrantyEvent {
                            warranty_event_id: Uuid::new_v4(),
                            job_id,
                            event_kind: WarrantyEventKind::Activated,
                            reason: "automatic activation on job delivery".to_string(),
                            resolution: String::new(),
                            expires_at,
                            recorded_by: None,
                            created_at: now,
                        });
                    }
                }
                JobState::Cancelled => job.cancelled_at = Some(now),
                JobState::Scheduled => {}
            }
            if let Some(gid) = gallery_id {
                job.gallery_id = Some(gid);
            }
            if let Some(notes) = next_notes {
                job.notes = notes;
            }
            job.updated_at = now;
            job.clone()
        };

        if let Some(evt) = auto_activated_warranty {
            state.warranties.entry(job_id).or_default().push(evt);
        }

        Ok(updated_job)
    }

    async fn list_jobs(&self, query: ListJobsQuery) -> Result<Vec<PhotographyJob>, ApiError> {
        let (from, to, upper_exclusive) = resolve_list_window(query.date, query.from, query.to)?;
        if let Some(p) = query.priority {
            let _ = validate_priority(Some(p))?;
        }
        let state = self.inner.read().await;
        let queue_only = query.queue_only.unwrap_or(false);
        let mut jobs: Vec<PhotographyJob> = state
            .jobs
            .values()
            .filter(|job| {
                if queue_only && job.state.is_final() {
                    return false;
                }
                if let Some(st) = query.state {
                    if job.state != st {
                        return false;
                    }
                }
                if let Some(ds) = query.delivery_status {
                    if job.delivery_status != ds {
                        return false;
                    }
                }
                if let Some(ws) = query.warranty_status {
                    if job.warranty_status != ws {
                        return false;
                    }
                }
                if let Some(p) = query.priority {
                    if job.priority != p {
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

        if queue_only {
            sort_queue_jobs(&mut jobs);
        } else {
            jobs.sort_by(|a, b| {
                b.scheduled_at
                    .cmp(&a.scheduled_at)
                    .then_with(|| b.created_at.cmp(&a.created_at))
            });
        }
        Ok(jobs)
    }

    async fn get_job_queue(&self) -> Result<JobQueueResponse, ApiError> {
        let state = self.inner.read().await;
        let all_jobs: Vec<PhotographyJob> = state.jobs.values().cloned().collect();
        Ok(build_job_queue_response(&all_jobs, Utc::now()))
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

        let mut state = self.inner.write().await;
        let current_version = state
            .deliveries
            .get(&job_id)
            .map(|list| list.len() as i32)
            .unwrap_or(0);
        let now = Utc::now();
        let mut auto_warranty_event: Option<JobWarrantyEvent> = None;

        let (updated_job, channel) = {
            let job = state
                .jobs
                .get_mut(&job_id)
                .ok_or_else(|| ApiError::NotFound(format!("job '{job_id}' not found")))?;

            if job.state == JobState::Cancelled {
                return Err(ApiError::Conflict(
                    "cannot record delivery for a cancelled job".to_string(),
                ));
            }

            let channel = req.channel.unwrap_or(job.delivery_channel);
            job.delivery_channel = channel;
            job.delivery_status = req.status;
            if !delivery_reference.is_empty() {
                job.delivery_reference = delivery_reference.clone();
            }
            job.delivery_updated_at = Some(now);
            job.updated_at = now;

            if req.status == DeliveryStatus::Delivered
                && job.warranty_status == WarrantyStatus::None
                && job.warranty_days > 0
            {
                let expires_at = Some(now + Duration::days(i64::from(job.warranty_days)));
                job.warranty_status = WarrantyStatus::Active;
                job.warranty_expires_at = expires_at;
                auto_warranty_event = Some(JobWarrantyEvent {
                    warranty_event_id: Uuid::new_v4(),
                    job_id,
                    event_kind: WarrantyEventKind::Activated,
                    reason: "automatic activation on delivery completion".to_string(),
                    resolution: String::new(),
                    expires_at,
                    recorded_by: actor_id,
                    created_at: now,
                });
            }

            (job.clone(), channel)
        };

        let delivery = JobDeliveryRecord {
            delivery_id: Uuid::new_v4(),
            job_id,
            version: current_version + 1,
            channel,
            status: req.status,
            asset_count,
            delivery_reference,
            notes,
            recorded_by: actor_id,
            created_at: now,
        };
        state
            .deliveries
            .entry(job_id)
            .or_default()
            .push(delivery.clone());

        if let Some(evt) = auto_warranty_event {
            state.warranties.entry(job_id).or_default().push(evt);
        }

        Ok(JobDeliveryMutationResponse {
            job: updated_job,
            delivery,
        })
    }

    async fn list_deliveries(&self, job_id: Uuid) -> Result<Vec<JobDeliveryRecord>, ApiError> {
        let state = self.inner.read().await;
        if !state.jobs.contains_key(&job_id) {
            return Err(ApiError::NotFound(format!("job '{job_id}' not found")));
        }
        let mut list = state.deliveries.get(&job_id).cloned().unwrap_or_default();
        list.sort_by_key(|a| std::cmp::Reverse(a.version));
        Ok(list)
    }

    async fn update_warranty(
        &self,
        job_id: Uuid,
        req: UpdateWarrantyRequest,
        actor_id: Option<Uuid>,
    ) -> Result<JobWarrantyMutationResponse, ApiError> {
        let mut state = self.inner.write().await;
        let now = Utc::now();

        let (updated_job, event) = {
            let job = state
                .jobs
                .get_mut(&job_id)
                .ok_or_else(|| ApiError::NotFound(format!("job '{job_id}' not found")))?;

            let mutation = compute_warranty_mutation(job, &req, now)?;
            job.warranty_status = mutation.next_status;
            job.warranty_expires_at = mutation.next_expires_at;
            job.warranty_notes = mutation.next_notes;
            job.updated_at = now;

            let event = JobWarrantyEvent {
                warranty_event_id: Uuid::new_v4(),
                job_id,
                event_kind: mutation.event_kind,
                reason: mutation.reason,
                resolution: mutation.resolution,
                expires_at: mutation.next_expires_at,
                recorded_by: actor_id,
                created_at: now,
            };
            (job.clone(), event)
        };

        state
            .warranties
            .entry(job_id)
            .or_default()
            .push(event.clone());

        Ok(JobWarrantyMutationResponse {
            job: updated_job,
            event,
        })
    }

    async fn list_warranties(&self, job_id: Uuid) -> Result<Vec<JobWarrantyEvent>, ApiError> {
        let state = self.inner.read().await;
        if !state.jobs.contains_key(&job_id) {
            return Err(ApiError::NotFound(format!("job '{job_id}' not found")));
        }
        let mut list = state.warranties.get(&job_id).cloned().unwrap_or_default();
        list.sort_by_key(|a| std::cmp::Reverse(a.created_at));
        Ok(list)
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

        {
            let state = self.inner.read().await;
            if let Some(existing) = state.batches_by_key.get(&key) {
                if existing.request_hash != request_hash {
                    return Err(ApiError::Conflict(
                        "idempotency_key already used with a different batch payload".to_string(),
                    ));
                }
                let mut replayed = existing.clone();
                replayed.idempotent_replay = true;
                return Ok(replayed);
            }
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

        let record = BatchCommandRecord {
            batch_id: Uuid::new_v4(),
            idempotency_key: key.clone(),
            action: req.action,
            request_hash,
            actor_id,
            total_count: results.len(),
            succeeded_count,
            failed_count,
            idempotent_replay: false,
            results,
            created_at: Utc::now(),
        };

        let mut state = self.inner.write().await;
        if let Some(existing) = state.batches_by_key.get(&key) {
            if existing.request_hash != record.request_hash {
                return Err(ApiError::Conflict(
                    "idempotency_key already used with a different batch payload".to_string(),
                ));
            }
            let mut replayed = existing.clone();
            replayed.idempotent_replay = true;
            return Ok(replayed);
        }
        state.batches_by_key.insert(key.clone(), record.clone());
        state.batches_order.push(key);
        Ok(record)
    }

    async fn list_batches(&self, limit: usize) -> Result<Vec<BatchCommandRecord>, ApiError> {
        let state = self.inner.read().await;
        let max_items = limit.clamp(1, 100);
        let records = state
            .batches_order
            .iter()
            .rev()
            .take(max_items)
            .filter_map(|key| state.batches_by_key.get(key).cloned())
            .collect();
        Ok(records)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::jobs::models::DeliveryChannel;

    #[test]
    fn pii_guard_blocks_emails_and_document_numbers_but_allows_synthetic_refs() {
        assert!(!contains_possible_pii("syn-ref-2026-12-26-v1"));
        assert!(!contains_possible_pii("Lote sintético entrega 01"));
        assert!(contains_possible_pii("cliente@exemplo.com"));
        assert!(contains_possible_pii("CPF 123.456.789-01"));
        assert!(contains_possible_pii("12345678901"));
        assert!(contains_possible_pii("12.345.678/0001-99"));
    }

    #[test]
    fn batch_request_hash_is_deterministic_and_sensitive_to_changes() {
        let id = Uuid::new_v4();
        let req_a = ExecuteBatchRequest {
            idempotency_key: Some("syn-key-1".to_string()),
            action: BatchCommandAction::UpdateDelivery,
            job_ids: vec![id],
            target_state: None,
            gallery_id: None,
            delivery_channel: Some(DeliveryChannel::DownloadArchive),
            delivery_status: Some(DeliveryStatus::Ready),
            delivery_reference: Some("  syn-pkg-01  ".to_string()),
            asset_count: Some(25),
            reason: None,
            resolution: None,
            notes: None,
        };
        let req_b = ExecuteBatchRequest {
            idempotency_key: Some("syn-key-other".to_string()),
            delivery_reference: Some("syn-pkg-01".to_string()),
            ..req_a.clone()
        };
        let req_c = ExecuteBatchRequest {
            asset_count: Some(26),
            ..req_a.clone()
        };

        assert_eq!(
            compute_batch_request_hash(&req_a),
            compute_batch_request_hash(&req_b)
        );
        assert_ne!(
            compute_batch_request_hash(&req_a),
            compute_batch_request_hash(&req_c)
        );
    }

    #[tokio::test]
    async fn queue_orders_by_priority_then_due_at_and_tracks_deliveries_warranties_batches() {
        let store = InMemoryJobStore::new();
        let now = Utc::now();

        let low = store
            .create_job(CreateJobRequest {
                job_code: "syn-q-low".to_string(),
                title: "Low Priority".to_string(),
                notes: None,
                scheduled_at: now,
                priority: Some(5),
                due_at: Some(now + Duration::hours(2)),
                delivery_channel: None,
                warranty_days: Some(15),
                reservation_id: None,
                gallery_id: None,
            })
            .await
            .expect("create low");

        let urgent = store
            .create_job(CreateJobRequest {
                job_code: "syn-q-urgent".to_string(),
                title: "Urgent Overdue".to_string(),
                notes: None,
                scheduled_at: now,
                priority: Some(1),
                due_at: Some(now - Duration::hours(1)),
                delivery_channel: Some(DeliveryChannel::DownloadArchive),
                warranty_days: Some(30),
                reservation_id: None,
                gallery_id: None,
            })
            .await
            .expect("create urgent");

        let queue = store.get_job_queue().await.expect("queue");
        assert_eq!(queue.total_active, 2);
        assert_eq!(queue.overdue_count, 1);
        assert_eq!(queue.items[0].job_id, urgent.job_id);
        assert_eq!(queue.items[1].job_id, low.job_id);

        // Delivery completion auto-activates warranty.
        let del = store
            .record_delivery(
                urgent.job_id,
                RecordDeliveryRequest {
                    channel: Some(DeliveryChannel::DownloadArchive),
                    status: DeliveryStatus::Delivered,
                    asset_count: Some(40),
                    delivery_reference: Some("syn-zip-001".to_string()),
                    notes: Some("synthetic delivery ready".to_string()),
                },
                None,
            )
            .await
            .expect("record delivery");
        assert_eq!(del.delivery.version, 1);
        assert_eq!(del.job.warranty_status, WarrantyStatus::Active);

        // Open and resolve warranty claim.
        let claim = store
            .update_warranty(
                urgent.job_id,
                UpdateWarrantyRequest {
                    action: WarrantyAction::OpenClaim,
                    reason: Some("synthetic re-export check".to_string()),
                    resolution: None,
                    extend_days: None,
                },
                None,
            )
            .await
            .expect("open claim");
        assert_eq!(claim.job.warranty_status, WarrantyStatus::ClaimOpen);

        let resolved = store
            .update_warranty(
                urgent.job_id,
                UpdateWarrantyRequest {
                    action: WarrantyAction::ResolveClaim,
                    reason: None,
                    resolution: Some("synthetic replacement verified".to_string()),
                    extend_days: None,
                },
                None,
            )
            .await
            .expect("resolve claim");
        assert_eq!(resolved.job.warranty_status, WarrantyStatus::Resolved);

        // Idempotent batch execution + replay + conflict on different payload.
        let batch_req = ExecuteBatchRequest {
            idempotency_key: Some("syn-batch-unit-1".to_string()),
            action: BatchCommandAction::TransitionState,
            job_ids: vec![urgent.job_id, low.job_id],
            target_state: Some(JobState::Photographed),
            gallery_id: None,
            delivery_channel: None,
            delivery_status: None,
            delivery_reference: None,
            asset_count: None,
            reason: None,
            resolution: None,
            notes: None,
        };
        let first = store
            .execute_batch("syn-batch-unit-1", batch_req.clone(), None)
            .await
            .expect("first batch");
        assert!(!first.idempotent_replay);
        assert_eq!(first.succeeded_count, 2);

        let replay = store
            .execute_batch("syn-batch-unit-1", batch_req, None)
            .await
            .expect("replay batch");
        assert!(replay.idempotent_replay);
        assert_eq!(replay.batch_id, first.batch_id);

        let conflict = store
            .execute_batch(
                "syn-batch-unit-1",
                ExecuteBatchRequest {
                    idempotency_key: Some("syn-batch-unit-1".to_string()),
                    action: BatchCommandAction::TransitionState,
                    job_ids: vec![urgent.job_id],
                    target_state: Some(JobState::SelectionSent),
                    gallery_id: None,
                    delivery_channel: None,
                    delivery_status: None,
                    delivery_reference: None,
                    asset_count: None,
                    reason: None,
                    resolution: None,
                    notes: None,
                },
                None,
            )
            .await;
        assert!(matches!(conflict, Err(ApiError::Conflict(_))));
    }
}
