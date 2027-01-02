/*
[PT-BR]: Modelos de dados, parser de webhook email.received do Resend e contratos HTTP do Mailflow.
[EN-GB]: Data models, Resend email.received webhook parser, and HTTP API contracts for Mailflow.
[AI-CTX]:
@llm-context: Domain models and DTOs at backend/src/mailflow/models.rs.
@llm-invariant: Strictly typed folders, statuses, and audit states; enforces attachment size and count limits.
@llm-security: Sanitizes/validates email addresses and never embeds secrets in serializable responses.
*/

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::error::ApiError;
use crate::mailflow::security::MAX_ATTACHMENT_BYTES;

pub const MAX_ATTACHMENTS_PER_MESSAGE: usize = 10;
pub const MAX_RESEND_WEBHOOK_BYTES: usize = 1024 * 1024; // 1 MiB

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MailFolder {
    Inbox,
    Drafts,
    Sent,
    Archive,
    Spam,
    Trash,
}

impl MailFolder {
    pub fn as_str(&self) -> &'static str {
        match self {
            MailFolder::Inbox => "inbox",
            MailFolder::Drafts => "drafts",
            MailFolder::Sent => "sent",
            MailFolder::Archive => "archive",
            MailFolder::Spam => "spam",
            MailFolder::Trash => "trash",
        }
    }

    pub fn from_db(value: &str) -> Self {
        match value {
            "drafts" => MailFolder::Drafts,
            "sent" => MailFolder::Sent,
            "archive" => MailFolder::Archive,
            "spam" => MailFolder::Spam,
            "trash" => MailFolder::Trash,
            _ => MailFolder::Inbox,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MailDirection {
    Inbound,
    Outbound,
}

impl MailDirection {
    pub fn as_str(&self) -> &'static str {
        match self {
            MailDirection::Inbound => "inbound",
            MailDirection::Outbound => "outbound",
        }
    }

    pub fn from_db(value: &str) -> Self {
        match value {
            "outbound" => MailDirection::Outbound,
            _ => MailDirection::Inbound,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MailStatus {
    Received,
    Processed,
    Draft,
    Approved,
    Sent,
    Failed,
}

impl MailStatus {
    pub fn as_str(&self) -> &'static str {
        match self {
            MailStatus::Received => "received",
            MailStatus::Processed => "processed",
            MailStatus::Draft => "draft",
            MailStatus::Approved => "approved",
            MailStatus::Sent => "sent",
            MailStatus::Failed => "failed",
        }
    }

    pub fn from_db(value: &str) -> Self {
        match value {
            "processed" => MailStatus::Processed,
            "draft" => MailStatus::Draft,
            "approved" => MailStatus::Approved,
            "sent" => MailStatus::Sent,
            "failed" => MailStatus::Failed,
            _ => MailStatus::Received,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AuditEventState {
    Received,
    Processed,
    Duplicate,
    Rejected,
    Approved,
    Sent,
    Failed,
    DraftCreated,
    Updated,
}

impl AuditEventState {
    pub fn as_str(&self) -> &'static str {
        match self {
            AuditEventState::Received => "received",
            AuditEventState::Processed => "processed",
            AuditEventState::Duplicate => "duplicate",
            AuditEventState::Rejected => "rejected",
            AuditEventState::Approved => "approved",
            AuditEventState::Sent => "sent",
            AuditEventState::Failed => "failed",
            AuditEventState::DraftCreated => "draft_created",
            AuditEventState::Updated => "updated",
        }
    }

    pub fn from_db(value: &str) -> Self {
        match value {
            "processed" => AuditEventState::Processed,
            "duplicate" => AuditEventState::Duplicate,
            "rejected" => AuditEventState::Rejected,
            "approved" => AuditEventState::Approved,
            "sent" => AuditEventState::Sent,
            "failed" => AuditEventState::Failed,
            "draft_created" => AuditEventState::DraftCreated,
            "updated" => AuditEventState::Updated,
            _ => AuditEventState::Received,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MailAttachmentRecord {
    pub attachment_id: Uuid,
    pub message_id: Uuid,
    pub direction: MailDirection,
    pub filename: String,
    pub content_type: String,
    pub size_bytes: i64,
    pub provider_attachment_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub content_base64: Option<String>,
    pub created_at: DateTime<Utc>,
}

impl MailAttachmentRecord {
    pub fn fingerprint(&self) -> String {
        use sha2::{Digest, Sha256};
        let content_hash = self
            .content_base64
            .as_deref()
            .map(|c| hex::encode(Sha256::digest(c.as_bytes())))
            .unwrap_or_else(|| "none".to_string());
        format!(
            "{}:{}:{}:{}",
            self.filename, self.content_type, self.size_bytes, content_hash
        )
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MailMessageRecord {
    pub message_id: Uuid,
    pub direction: MailDirection,
    pub folder: MailFolder,
    pub status: MailStatus,
    pub is_read: bool,
    pub is_starred: bool,
    pub from_address: String,
    pub to_addresses: Vec<String>,
    pub cc_addresses: Vec<String>,
    pub bcc_addresses: Vec<String>,
    pub reply_to_address: Option<String>,
    pub subject: String,
    pub body_text: String,
    pub body_html: Option<String>,
    pub provider_email_id: Option<String>,
    pub rfc_message_id: Option<String>,
    pub in_reply_to: Option<String>,
    pub thread_key: Option<String>,
    pub approved_by: Option<String>,
    pub approved_at: Option<DateTime<Utc>>,
    pub approval_hash: Option<String>,
    pub provider_send_id: Option<String>,
    pub attachment_count: usize,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MailAuditEntry {
    pub audit_id: Uuid,
    pub message_id: Option<Uuid>,
    pub svix_id: Option<String>,
    pub actor: String,
    pub event_state: AuditEventState,
    pub reason_code: Option<String>,
    pub details_json: serde_json::Value,
    pub created_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MailflowCounts {
    pub inbox: usize,
    pub unread: usize,
    pub starred: usize,
    pub drafts: usize,
    pub sent: usize,
    pub archive: usize,
    pub spam: usize,
    pub trash: usize,
}

#[derive(Debug, Clone, Serialize)]
pub struct MailflowStatusResponse {
    pub mailbox: String,
    pub enabled: bool,
    pub send_enabled: bool,
    pub mock_mode: bool,
    pub webhook_configured: bool,
    pub counts: MailflowCounts,
}

#[derive(Debug, Clone, Serialize)]
pub struct MailMessagesListResponse {
    pub messages: Vec<MailMessageRecord>,
    pub counts: MailflowCounts,
}

#[derive(Debug, Clone, Serialize)]
pub struct MailMessageDetailResponse {
    pub message: MailMessageRecord,
    pub attachments: Vec<MailAttachmentRecord>,
    pub audit_trail: Vec<MailAuditEntry>,
}

#[derive(Debug, Clone, Serialize)]
pub struct MailAuditListResponse {
    pub entries: Vec<MailAuditEntry>,
}

#[derive(Debug, Clone, Serialize)]
pub struct MailWebhookResponse {
    pub status: &'static str,
    pub event_type: String,
    pub svix_id: String,
    pub duplicate: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub message_id: Option<Uuid>,
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct MailListQuery {
    pub folder: Option<String>,
    pub unread: Option<bool>,
    pub starred: Option<bool>,
    pub q: Option<String>,
    pub limit: Option<i64>,
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct UpdateMailMessageRequest {
    pub is_read: Option<bool>,
    pub is_starred: Option<bool>,
    pub folder: Option<MailFolder>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct DraftAttachmentInput {
    pub filename: String,
    pub content_type: String,
    pub size_bytes: Option<i64>,
    pub content_base64: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct CreateDraftRequest {
    pub to_addresses: Vec<String>,
    #[serde(default)]
    pub cc_addresses: Vec<String>,
    #[serde(default)]
    pub bcc_addresses: Vec<String>,
    pub subject: String,
    pub body_text: String,
    #[serde(default)]
    pub attachments: Vec<DraftAttachmentInput>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct CreateReplyDraftRequest {
    pub body_text: String,
    pub subject: Option<String>,
    #[serde(default)]
    pub attachments: Vec<DraftAttachmentInput>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct ApproveMailRequest {
    pub confirm_send: bool,
    pub approval_note: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct SendMailResponse {
    pub message_id: Uuid,
    pub status: MailStatus,
    pub mode: &'static str,
    pub provider_send_id: String,
}

/// Raw Resend webhook envelope.
#[derive(Debug, Clone, Deserialize)]
pub struct ResendWebhookPayload {
    #[serde(rename = "type")]
    pub event_type: String,
    pub created_at: Option<String>,
    #[serde(default)]
    pub data: serde_json::Value,
}

#[derive(Debug, Clone)]
pub struct ParsedInboundAttachment {
    pub provider_attachment_id: Option<String>,
    pub filename: String,
    pub content_type: String,
    pub size_bytes: i64,
    pub content_base64: Option<String>,
}

#[derive(Debug, Clone)]
pub struct ParsedInboundEmail {
    pub event_type: String,
    pub provider_email_id: Option<String>,
    pub rfc_message_id: Option<String>,
    pub from_address: String,
    pub to_addresses: Vec<String>,
    pub cc_addresses: Vec<String>,
    pub bcc_addresses: Vec<String>,
    pub reply_to_address: Option<String>,
    pub subject: String,
    pub body_text: String,
    pub body_html: Option<String>,
    pub attachments: Vec<ParsedInboundAttachment>,
    pub received_at: DateTime<Utc>,
}

pub fn validate_attachment_inputs(
    inputs: &[DraftAttachmentInput],
) -> Result<Vec<ParsedInboundAttachment>, ApiError> {
    if inputs.len() > MAX_ATTACHMENTS_PER_MESSAGE {
        return Err(ApiError::BadRequest(format!(
            "maximum {MAX_ATTACHMENTS_PER_MESSAGE} attachments allowed"
        )));
    }
    let mut out = Vec::with_capacity(inputs.len());
    for item in inputs {
        let filename = item.filename.trim();
        if filename.is_empty()
            || filename.len() > 255
            || filename.contains('/')
            || filename.contains('\\')
        {
            return Err(ApiError::BadRequest(
                "invalid attachment filename".to_string(),
            ));
        }
        let content_type = item.content_type.trim();
        if content_type.is_empty() || content_type.len() > 128 {
            return Err(ApiError::BadRequest(
                "invalid attachment content_type".to_string(),
            ));
        }
        let mut decoded_len: Option<i64> = None;
        if let Some(ref b64) = item.content_base64 {
            let trimmed = b64.trim();
            if !trimmed.is_empty() {
                let bytes = crate::mailflow::security::base64_decode(trimmed).map_err(|_| {
                    ApiError::BadRequest("invalid attachment content_base64".to_string())
                })?;
                decoded_len = Some(bytes.len() as i64);
            }
        }
        let declared = item.size_bytes.unwrap_or(0);
        if declared < 0 {
            return Err(ApiError::BadRequest(
                "invalid attachment size_bytes".to_string(),
            ));
        }
        let size_bytes = decoded_len.map_or(declared, |actual| actual.max(declared));
        if !(0..=MAX_ATTACHMENT_BYTES).contains(&size_bytes) {
            return Err(ApiError::BadRequest(
                "attachment exceeds maximum allowed size".to_string(),
            ));
        }
        out.push(ParsedInboundAttachment {
            provider_attachment_id: None,
            filename: filename.to_string(),
            content_type: content_type.to_string(),
            size_bytes,
            content_base64: item.content_base64.clone(),
        });
    }
    Ok(out)
}

fn is_valid_email_addr(addr: &str) -> bool {
    if addr.is_empty()
        || addr.len() > 254
        || addr.chars().any(|c| c.is_control() || c.is_whitespace())
    {
        return false;
    }
    let Some((local, domain)) = addr.split_once('@') else {
        return false;
    };
    !local.is_empty()
        && !domain.is_empty()
        && !domain.contains('@')
        && domain.contains('.')
        && !domain.starts_with('.')
        && !domain.ends_with('.')
}

pub fn validate_email_list(addresses: &[String], field: &str) -> Result<Vec<String>, ApiError> {
    let mut cleaned = Vec::with_capacity(addresses.len());
    for addr in addresses {
        let trimmed = addr.trim();
        if trimmed.is_empty() {
            continue;
        }
        if !is_valid_email_addr(trimmed) {
            return Err(ApiError::BadRequest(format!(
                "invalid email address in {field}"
            )));
        }
        cleaned.push(trimmed.to_string());
    }
    Ok(cleaned)
}

fn json_string_array(value: Option<&serde_json::Value>) -> Vec<String> {
    match value {
        Some(serde_json::Value::Array(items)) => items
            .iter()
            .filter_map(|v| v.as_str().map(|s| s.trim().to_string()))
            .filter(|s| !s.is_empty())
            .collect(),
        Some(serde_json::Value::String(s)) if !s.trim().is_empty() => vec![s.trim().to_string()],
        _ => Vec::new(),
    }
}

/// Parses and validates a Resend webhook payload.
///
/// The HTTP route verifies the Svix HMAC signature before calling this parser;
/// payload size is enforced here before any JSON deserialization occurs.
pub fn parse_resend_webhook(
    raw_body: &[u8],
) -> Result<(String, Option<ParsedInboundEmail>), ApiError> {
    if raw_body.len() > MAX_RESEND_WEBHOOK_BYTES {
        return Err(ApiError::BadRequest(format!(
            "Resend webhook payload exceeds maximum allowed size ({MAX_RESEND_WEBHOOK_BYTES} bytes)"
        )));
    }
    let bounded = &raw_body[..raw_body.len().min(MAX_RESEND_WEBHOOK_BYTES)];
    let payload: serde_json::Value = serde_json::from_slice(bounded)
        .map_err(|_| ApiError::BadRequest("invalid Resend webhook JSON payload".to_string()))?;
    if !payload.is_object() {
        return Err(ApiError::BadRequest(
            "Resend webhook payload must be a JSON object".to_string(),
        ));
    }

    let event_type = payload
        .get("type")
        .and_then(serde_json::Value::as_str)
        .map(str::trim)
        .filter(|s| {
            !s.is_empty()
                && s.len() <= 128
                && s.bytes()
                    .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
        })
        .ok_or_else(|| ApiError::BadRequest("missing or invalid webhook event type".to_string()))?
        .to_string();

    if event_type != "email.received" {
        return Ok((event_type, None));
    }

    let data = payload
        .get("data")
        .filter(|v| v.is_object())
        .ok_or_else(|| ApiError::BadRequest("email.received missing data object".to_string()))?;
    let provider_email_id = data
        .get("email_id")
        .or_else(|| data.get("id"))
        .and_then(|v| v.as_str())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty() && s.len() <= 256);
    let rfc_message_id = data
        .get("message_id")
        .and_then(|v| v.as_str())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty() && s.len() <= 512);
    let from_address = data
        .get("from")
        .and_then(|v| v.as_str())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty() && s.len() <= 512)
        .ok_or_else(|| ApiError::BadRequest("email.received missing data.from".to_string()))?;
    let to_addresses = json_string_array(data.get("to"));
    if to_addresses.is_empty() {
        return Err(ApiError::BadRequest(
            "email.received missing data.to".to_string(),
        ));
    }
    let cc_addresses = json_string_array(data.get("cc"));
    let bcc_addresses = json_string_array(data.get("bcc"));
    let reply_to_address = json_string_array(data.get("reply_to")).into_iter().next();
    let subject: String = data
        .get("subject")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .chars()
        .take(1000)
        .collect();
    let body_text = data
        .get("text")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    let body_html = data
        .get("html")
        .and_then(|v| v.as_str())
        .map(|s| s.to_string())
        .filter(|s| !s.is_empty());

    let top_created_at = payload
        .get("created_at")
        .and_then(serde_json::Value::as_str);
    let received_at = data
        .get("created_at")
        .and_then(|v| v.as_str())
        .or(top_created_at)
        .and_then(|ts| DateTime::parse_from_rfc3339(ts).ok())
        .map(|dt| dt.with_timezone(&Utc))
        .unwrap_or_else(Utc::now);

    let mut attachments = Vec::new();
    if let Some(items) = data.get("attachments").and_then(|v| v.as_array()) {
        for item in items.iter().take(MAX_ATTACHMENTS_PER_MESSAGE) {
            let filename_raw = item
                .get("filename")
                .and_then(|v| v.as_str())
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .unwrap_or("attachment.bin");
            let filename_clean: String = filename_raw
                .chars()
                .filter(|c| *c != '/' && *c != '\\' && !c.is_control())
                .take(255)
                .collect();
            let filename = if filename_clean.trim().is_empty() {
                "attachment.bin".to_string()
            } else {
                filename_clean
            };
            let content_type_raw = item
                .get("content_type")
                .and_then(|v| v.as_str())
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .unwrap_or("application/octet-stream");
            let content_type_clean: String = content_type_raw
                .chars()
                .filter(|c| !c.is_control())
                .take(128)
                .collect();
            let content_type = if content_type_clean.trim().is_empty() {
                "application/octet-stream".to_string()
            } else {
                content_type_clean
            };
            let size_bytes = item
                .get("size")
                .and_then(|v| v.as_i64())
                .filter(|v| (0..=MAX_ATTACHMENT_BYTES).contains(v))
                .unwrap_or(0);
            let provider_attachment_id = item
                .get("id")
                .and_then(|v| v.as_str())
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty());
            attachments.push(ParsedInboundAttachment {
                provider_attachment_id,
                filename,
                content_type,
                size_bytes,
                content_base64: None,
            });
        }
    }

    Ok((
        event_type.clone(),
        Some(ParsedInboundEmail {
            event_type,
            provider_email_id,
            rfc_message_id,
            from_address,
            to_addresses,
            cc_addresses,
            bcc_addresses,
            reply_to_address,
            subject,
            body_text,
            body_html,
            attachments,
            received_at,
        }),
    ))
}
