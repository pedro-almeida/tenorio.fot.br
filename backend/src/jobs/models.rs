/*
[PT-BR]: Modelos de dados para fila de trabalhos fotográficos, entregas, garantias, comandos em lote idempotentes e sugestões de IA desabilitadas por padrão no Svitanok.
[EN-GB]: Data models for Svitanok photography job queue, deliveries, warranties, idempotent batch commands, and disabled-by-default AI suggestions.
[AI-CTX]:
@llm-context: Svitanok job domain models at backend/src/jobs/models.rs.
@llm-invariant: Enforces explicit workflow states (scheduled -> photographed -> selection_sent -> client_chose -> delivered, plus cancelled from non-final states), bounded priority, delivery/warranty state enums, and idempotent batch schemas; zero payments, zero photo files, zero personal/client/work data.
@llm-workflow: Defines request/response JSON contracts for /api/v1/jobs and isolated /api/svitanok API slices.
*/

use std::collections::BTreeMap;

use chrono::{DateTime, NaiveDate, Utc};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

pub const DEFAULT_JOB_PRIORITY: i16 = 3;
pub const MIN_JOB_PRIORITY: i16 = 1;
pub const MAX_JOB_PRIORITY: i16 = 5;
pub const DEFAULT_WARRANTY_DAYS: i32 = 30;
pub const MAX_WARRANTY_DAYS: i32 = 3650;
pub const MAX_BATCH_JOB_IDS: usize = 50;
pub const MAX_DELIVERY_ASSET_COUNT: i32 = 100_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum JobState {
    Scheduled,
    Photographed,
    SelectionSent,
    ClientChose,
    Delivered,
    Cancelled,
}

impl JobState {
    pub fn as_str(&self) -> &'static str {
        match self {
            JobState::Scheduled => "scheduled",
            JobState::Photographed => "photographed",
            JobState::SelectionSent => "selection_sent",
            JobState::ClientChose => "client_chose",
            JobState::Delivered => "delivered",
            JobState::Cancelled => "cancelled",
        }
    }

    pub fn from_str_checked(value: &str) -> Result<Self, String> {
        match value {
            "scheduled" => Ok(JobState::Scheduled),
            "photographed" => Ok(JobState::Photographed),
            "selection_sent" => Ok(JobState::SelectionSent),
            "client_chose" => Ok(JobState::ClientChose),
            "delivered" => Ok(JobState::Delivered),
            "cancelled" => Ok(JobState::Cancelled),
            other => Err(format!("unsupported job state: {other}")),
        }
    }

    pub fn is_final(&self) -> bool {
        matches!(self, JobState::Delivered | JobState::Cancelled)
    }

    pub fn can_transition_to(&self, next: JobState) -> bool {
        matches!(
            (self, next),
            (JobState::Scheduled, JobState::Photographed)
                | (JobState::Photographed, JobState::SelectionSent)
                | (JobState::SelectionSent, JobState::ClientChose)
                | (JobState::ClientChose, JobState::Delivered)
                | (JobState::Scheduled, JobState::Cancelled)
                | (JobState::Photographed, JobState::Cancelled)
                | (JobState::SelectionSent, JobState::Cancelled)
                | (JobState::ClientChose, JobState::Cancelled)
        )
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum DeliveryChannel {
    #[default]
    GalleryLink,
    DownloadArchive,
    PhysicalMedia,
    ManualHandoff,
}

impl DeliveryChannel {
    pub fn as_str(&self) -> &'static str {
        match self {
            DeliveryChannel::GalleryLink => "gallery_link",
            DeliveryChannel::DownloadArchive => "download_archive",
            DeliveryChannel::PhysicalMedia => "physical_media",
            DeliveryChannel::ManualHandoff => "manual_handoff",
        }
    }

    pub fn from_str_checked(value: &str) -> Result<Self, String> {
        match value {
            "gallery_link" => Ok(DeliveryChannel::GalleryLink),
            "download_archive" => Ok(DeliveryChannel::DownloadArchive),
            "physical_media" => Ok(DeliveryChannel::PhysicalMedia),
            "manual_handoff" => Ok(DeliveryChannel::ManualHandoff),
            other => Err(format!("unsupported delivery channel: {other}")),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum DeliveryStatus {
    #[default]
    Pending,
    Preparing,
    Ready,
    Delivered,
    Reopened,
}

impl DeliveryStatus {
    pub fn as_str(&self) -> &'static str {
        match self {
            DeliveryStatus::Pending => "pending",
            DeliveryStatus::Preparing => "preparing",
            DeliveryStatus::Ready => "ready",
            DeliveryStatus::Delivered => "delivered",
            DeliveryStatus::Reopened => "reopened",
        }
    }

    pub fn from_str_checked(value: &str) -> Result<Self, String> {
        match value {
            "pending" => Ok(DeliveryStatus::Pending),
            "preparing" => Ok(DeliveryStatus::Preparing),
            "ready" => Ok(DeliveryStatus::Ready),
            "delivered" => Ok(DeliveryStatus::Delivered),
            "reopened" => Ok(DeliveryStatus::Reopened),
            other => Err(format!("unsupported delivery status: {other}")),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum WarrantyStatus {
    #[default]
    None,
    Active,
    ClaimOpen,
    Resolved,
    Expired,
}

impl WarrantyStatus {
    pub fn as_str(&self) -> &'static str {
        match self {
            WarrantyStatus::None => "none",
            WarrantyStatus::Active => "active",
            WarrantyStatus::ClaimOpen => "claim_open",
            WarrantyStatus::Resolved => "resolved",
            WarrantyStatus::Expired => "expired",
        }
    }

    pub fn from_str_checked(value: &str) -> Result<Self, String> {
        match value {
            "none" => Ok(WarrantyStatus::None),
            "active" => Ok(WarrantyStatus::Active),
            "claim_open" => Ok(WarrantyStatus::ClaimOpen),
            "resolved" => Ok(WarrantyStatus::Resolved),
            "expired" => Ok(WarrantyStatus::Expired),
            other => Err(format!("unsupported warranty status: {other}")),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WarrantyEventKind {
    Activated,
    ClaimOpened,
    ClaimResolved,
    Extended,
    Expired,
}

impl WarrantyEventKind {
    pub fn as_str(&self) -> &'static str {
        match self {
            WarrantyEventKind::Activated => "activated",
            WarrantyEventKind::ClaimOpened => "claim_opened",
            WarrantyEventKind::ClaimResolved => "claim_resolved",
            WarrantyEventKind::Extended => "extended",
            WarrantyEventKind::Expired => "expired",
        }
    }

    pub fn from_str_checked(value: &str) -> Result<Self, String> {
        match value {
            "activated" => Ok(WarrantyEventKind::Activated),
            "claim_opened" => Ok(WarrantyEventKind::ClaimOpened),
            "claim_resolved" => Ok(WarrantyEventKind::ClaimResolved),
            "extended" => Ok(WarrantyEventKind::Extended),
            "expired" => Ok(WarrantyEventKind::Expired),
            other => Err(format!("unsupported warranty event kind: {other}")),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WarrantyAction {
    Activate,
    OpenClaim,
    ResolveClaim,
    Extend,
    Expire,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BatchCommandAction {
    TransitionState,
    UpdateDelivery,
    ActivateWarranty,
    OpenWarrantyClaim,
    ResolveWarrantyClaim,
}

impl BatchCommandAction {
    pub fn as_str(&self) -> &'static str {
        match self {
            BatchCommandAction::TransitionState => "transition_state",
            BatchCommandAction::UpdateDelivery => "update_delivery",
            BatchCommandAction::ActivateWarranty => "activate_warranty",
            BatchCommandAction::OpenWarrantyClaim => "open_warranty_claim",
            BatchCommandAction::ResolveWarrantyClaim => "resolve_warranty_claim",
        }
    }

    pub fn from_str_checked(value: &str) -> Result<Self, String> {
        match value {
            "transition_state" => Ok(BatchCommandAction::TransitionState),
            "update_delivery" => Ok(BatchCommandAction::UpdateDelivery),
            "activate_warranty" => Ok(BatchCommandAction::ActivateWarranty),
            "open_warranty_claim" => Ok(BatchCommandAction::OpenWarrantyClaim),
            "resolve_warranty_claim" => Ok(BatchCommandAction::ResolveWarrantyClaim),
            other => Err(format!("unsupported batch action: {other}")),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PhotographyJob {
    pub job_id: Uuid,
    pub job_code: String,
    pub title: String,
    pub notes: String,
    pub state: JobState,
    pub priority: i16,
    pub due_at: Option<DateTime<Utc>>,
    pub scheduled_at: DateTime<Utc>,
    pub reservation_id: Option<Uuid>,
    pub gallery_id: Option<String>,
    pub delivery_channel: DeliveryChannel,
    pub delivery_status: DeliveryStatus,
    pub delivery_reference: String,
    pub delivery_updated_at: Option<DateTime<Utc>>,
    pub warranty_status: WarrantyStatus,
    pub warranty_days: i32,
    pub warranty_expires_at: Option<DateTime<Utc>>,
    pub warranty_notes: String,
    pub photographed_at: Option<DateTime<Utc>>,
    pub selection_sent_at: Option<DateTime<Utc>>,
    pub client_chose_at: Option<DateTime<Utc>>,
    pub delivered_at: Option<DateTime<Utc>>,
    pub cancelled_at: Option<DateTime<Utc>>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct CreateJobRequest {
    pub job_code: String,
    pub title: String,
    #[serde(default)]
    pub notes: Option<String>,
    pub scheduled_at: DateTime<Utc>,
    #[serde(default)]
    pub priority: Option<i16>,
    #[serde(default)]
    pub due_at: Option<DateTime<Utc>>,
    #[serde(default)]
    pub delivery_channel: Option<DeliveryChannel>,
    #[serde(default)]
    pub warranty_days: Option<i32>,
    #[serde(default)]
    pub reservation_id: Option<Uuid>,
    #[serde(default)]
    pub gallery_id: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct TransitionJobRequest {
    pub target_state: JobState,
    #[serde(default)]
    pub gallery_id: Option<String>,
    #[serde(default)]
    pub notes: Option<String>,
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct ListJobsQuery {
    #[serde(default)]
    pub state: Option<JobState>,
    #[serde(default)]
    pub delivery_status: Option<DeliveryStatus>,
    #[serde(default)]
    pub warranty_status: Option<WarrantyStatus>,
    #[serde(default)]
    pub priority: Option<i16>,
    #[serde(default)]
    pub queue_only: Option<bool>,
    #[serde(default)]
    pub date: Option<NaiveDate>,
    #[serde(default)]
    pub from: Option<DateTime<Utc>>,
    #[serde(default)]
    pub to: Option<DateTime<Utc>>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct JobQueueResponse {
    pub total_active: usize,
    pub overdue_count: usize,
    pub ready_for_delivery_count: usize,
    pub open_warranty_claims_count: usize,
    pub by_state: BTreeMap<String, usize>,
    pub items: Vec<PhotographyJob>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct JobDeliveryRecord {
    pub delivery_id: Uuid,
    pub job_id: Uuid,
    pub version: i32,
    pub channel: DeliveryChannel,
    pub status: DeliveryStatus,
    pub asset_count: i32,
    pub delivery_reference: String,
    pub notes: String,
    pub recorded_by: Option<Uuid>,
    pub created_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct RecordDeliveryRequest {
    #[serde(default)]
    pub channel: Option<DeliveryChannel>,
    pub status: DeliveryStatus,
    #[serde(default)]
    pub asset_count: Option<i32>,
    #[serde(default)]
    pub delivery_reference: Option<String>,
    #[serde(default)]
    pub notes: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct JobDeliveryMutationResponse {
    pub job: PhotographyJob,
    pub delivery: JobDeliveryRecord,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct JobWarrantyEvent {
    pub warranty_event_id: Uuid,
    pub job_id: Uuid,
    pub event_kind: WarrantyEventKind,
    pub reason: String,
    pub resolution: String,
    pub expires_at: Option<DateTime<Utc>>,
    pub recorded_by: Option<Uuid>,
    pub created_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct UpdateWarrantyRequest {
    pub action: WarrantyAction,
    #[serde(default)]
    pub reason: Option<String>,
    #[serde(default)]
    pub resolution: Option<String>,
    #[serde(default)]
    pub extend_days: Option<i32>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct JobWarrantyMutationResponse {
    pub job: PhotographyJob,
    pub event: JobWarrantyEvent,
}

#[derive(Debug, Clone, Deserialize)]
pub struct ExecuteBatchRequest {
    #[serde(default)]
    pub idempotency_key: Option<String>,
    pub action: BatchCommandAction,
    pub job_ids: Vec<Uuid>,
    #[serde(default)]
    pub target_state: Option<JobState>,
    #[serde(default)]
    pub gallery_id: Option<String>,
    #[serde(default)]
    pub delivery_channel: Option<DeliveryChannel>,
    #[serde(default)]
    pub delivery_status: Option<DeliveryStatus>,
    #[serde(default)]
    pub delivery_reference: Option<String>,
    #[serde(default)]
    pub asset_count: Option<i32>,
    #[serde(default)]
    pub reason: Option<String>,
    #[serde(default)]
    pub resolution: Option<String>,
    #[serde(default)]
    pub notes: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BatchItemOutcome {
    pub job_id: Uuid,
    pub ok: bool,
    pub status: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub state: Option<JobState>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub delivery_status: Option<DeliveryStatus>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub warranty_status: Option<WarrantyStatus>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BatchCommandRecord {
    pub batch_id: Uuid,
    pub idempotency_key: String,
    pub action: BatchCommandAction,
    pub request_hash: String,
    pub actor_id: Option<Uuid>,
    pub total_count: usize,
    pub succeeded_count: usize,
    pub failed_count: usize,
    pub idempotent_replay: bool,
    pub results: Vec<BatchItemOutcome>,
    pub created_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct JobAiSuggestionRequest {
    #[serde(default)]
    pub job_id: Option<Uuid>,
    #[serde(default)]
    pub state: Option<JobState>,
    #[serde(default)]
    pub goal: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct JobAiSuggestionResponse {
    pub provider: String,
    pub model: String,
    pub suggestion: String,
}
