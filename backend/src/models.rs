/*
[PT-BR]: Modelos de dados para upload de metadados de galeria, envio de seleção e retorno compatível com selections.json (Zorya Photo).
[EN-GB]: Data models for gallery metadata upload, selection submission, and Zorya Photo selections.json response format.
[AI-CTX]:
@llm-context: Domain models at backend/src/models.rs.
@llm-invariant: Contains strictly synthetic/opaque metadata references (no image binaries, no personal data).
@llm-workflow: Mirrors Zorya Photo gallery/selections.json contract with schema_version 1.0.
*/

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

pub const SELECTIONS_SCHEMA_VERSION: &str = "1.0";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GalleryItem {
    pub item_id: String,
    pub filename: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct UpsertGalleryRequest {
    pub gallery_id: String,
    pub title: String,
    pub package_limit: i32,
    pub items: Vec<GalleryItem>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GalleryMetadata {
    pub gallery_id: String,
    pub title: String,
    pub package_limit: i32,
    pub items: Vec<GalleryItem>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct SubmitSelectionRequest {
    pub client_ref: String,
    pub selected_ids: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub notes: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SelectionRecord {
    pub selection_id: Uuid,
    pub gallery_id: String,
    pub client_ref: String,
    pub selected_ids: Vec<String>,
    pub selected_count: i32,
    pub extra_count: i32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub notes: Option<String>,
    pub submitted_at: DateTime<Utc>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SelectionsDocument {
    pub schema_version: String,
    pub gallery_id: String,
    pub title: String,
    pub package_limit: i32,
    pub latest_selection: Option<SelectionRecord>,
    pub history: Vec<SelectionRecord>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum EditQueueStatus {
    #[default]
    Queued,
    InProgress,
    ReadyForReview,
    Approved,
    Rejected,
}

impl EditQueueStatus {
    pub fn as_str(&self) -> &'static str {
        match self {
            EditQueueStatus::Queued => "queued",
            EditQueueStatus::InProgress => "in_progress",
            EditQueueStatus::ReadyForReview => "ready_for_review",
            EditQueueStatus::Approved => "approved",
            EditQueueStatus::Rejected => "rejected",
        }
    }

    pub fn parse(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "queued" => Some(EditQueueStatus::Queued),
            "in_progress" => Some(EditQueueStatus::InProgress),
            "ready_for_review" => Some(EditQueueStatus::ReadyForReview),
            "approved" => Some(EditQueueStatus::Approved),
            "rejected" => Some(EditQueueStatus::Rejected),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Deserialize)]
pub struct CreateSyntheticMediaRequest {
    pub item_id: String,
    pub synthetic_ref: String,
    pub filename: String,
    pub mime_type: String,
    pub width_px: i32,
    pub height_px: i32,
    pub checksum_sha256: String,
    #[serde(default)]
    pub watermark_profile: Option<String>,
    #[serde(default)]
    pub assigned_editor: Option<String>,
    #[serde(default)]
    pub editor_notes: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SyntheticMediaRecord {
    pub media_id: Uuid,
    pub gallery_id: String,
    pub item_id: String,
    pub synthetic_ref: String,
    pub filename: String,
    pub mime_type: String,
    pub width_px: i32,
    pub height_px: i32,
    pub checksum_sha256: String,
    pub watermark_profile: String,
    pub edit_status: EditQueueStatus,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub editor_notes: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub assigned_editor: Option<String>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct UpdateEditQueueRequest {
    pub edit_status: EditQueueStatus,
    #[serde(default)]
    pub editor_notes: Option<String>,
    #[serde(default)]
    pub assigned_editor: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DownloadFormat {
    WebProof,
    HighResLocal,
    PrintMaster,
}

impl DownloadFormat {
    pub fn as_str(&self) -> &'static str {
        match self {
            DownloadFormat::WebProof => "web_proof",
            DownloadFormat::HighResLocal => "high_res_local",
            DownloadFormat::PrintMaster => "print_master",
        }
    }

    pub fn parse(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "web_proof" => Some(DownloadFormat::WebProof),
            "high_res_local" => Some(DownloadFormat::HighResLocal),
            "print_master" => Some(DownloadFormat::PrintMaster),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Deserialize)]
pub struct RecordDownloadRequest {
    pub media_id: Uuid,
    pub format: DownloadFormat,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DownloadRecord {
    pub download_id: Uuid,
    pub gallery_id: String,
    pub media_id: Uuid,
    pub actor_role: String,
    pub actor_ref: String,
    pub format: DownloadFormat,
    pub recorded_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct CreatePrintReleaseRequest {
    pub recipient_ref: String,
    pub allowed_media_ids: Vec<Uuid>,
    pub max_print_size: String,
    #[serde(default = "default_true")]
    pub personal_use_only: bool,
}

fn default_true() -> bool {
    true
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PrintReleaseRecord {
    pub release_id: Uuid,
    pub gallery_id: String,
    pub recipient_ref: String,
    pub allowed_media_ids: Vec<Uuid>,
    pub max_print_size: String,
    pub personal_use_only: bool,
    pub issued_by: String,
    pub issued_at: DateTime<Utc>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub revoked_at: Option<DateTime<Utc>>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum PublicationApprovalStatus {
    #[default]
    PendingHumanApproval,
    ApprovedForManualPublish,
    Rejected,
}

impl PublicationApprovalStatus {
    pub fn as_str(&self) -> &'static str {
        match self {
            PublicationApprovalStatus::PendingHumanApproval => "pending_human_approval",
            PublicationApprovalStatus::ApprovedForManualPublish => "approved_for_manual_publish",
            PublicationApprovalStatus::Rejected => "rejected",
        }
    }

    pub fn parse(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "pending_human_approval" => Some(PublicationApprovalStatus::PendingHumanApproval),
            "approved_for_manual_publish" => {
                Some(PublicationApprovalStatus::ApprovedForManualPublish)
            }
            "rejected" => Some(PublicationApprovalStatus::Rejected),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Deserialize)]
pub struct RequestPublicationApprovalRequest {
    pub media_ids: Vec<Uuid>,
    #[serde(default)]
    pub auto_publish: Option<bool>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct DecidePublicationApprovalRequest {
    pub approve: bool,
    pub explicit_human_confirmation: bool,
    pub human_decision_note: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PublicationApprovalRecord {
    pub approval_id: Uuid,
    pub gallery_id: String,
    pub media_ids: Vec<Uuid>,
    pub status: PublicationApprovalStatus,
    pub auto_publish: bool,
    pub requested_by: String,
    pub requested_at: DateTime<Utc>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub decided_by: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub decided_at: Option<DateTime<Utc>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub human_decision_note: Option<String>,
    pub explicit_human_confirmation: bool,
}
