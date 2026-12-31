/*
[PT-BR]: Modelos, parser robusto da WhatsApp Cloud API, janela de 24h, builders de payload e regras de monotonicidade de status.
[EN-GB]: Domain models, robust WhatsApp Cloud API webhook parser, 24h window enforcement, payload builders, and status monotonicity rules.
[AI-CTX]:
@llm-context: Domain models and webhook parser at backend/src/whatsapp/models.rs.
@llm-invariant: Zero panics on malformed or unknown payloads; outbound target always comes from stored conversation, never admin input.
@llm-workflow: Parses text, image, audio, document, location, contacts, interactive, button, and statuses; enforces 24h window and opt-in rules.
*/

use chrono::{DateTime, Duration, TimeZone, Utc};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use uuid::Uuid;

use crate::error::ApiError;

pub const CUSTOMER_SERVICE_WINDOW_SECS: i64 = 86_400;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OptInStatus {
    Unknown,
    OptedIn,
    OptedOut,
}

impl OptInStatus {
    pub fn as_str(&self) -> &'static str {
        match self {
            OptInStatus::Unknown => "unknown",
            OptInStatus::OptedIn => "opted_in",
            OptInStatus::OptedOut => "opted_out",
        }
    }

    pub fn parse(raw: &str) -> Self {
        match raw {
            "opted_in" => OptInStatus::OptedIn,
            "opted_out" => OptInStatus::OptedOut,
            _ => OptInStatus::Unknown,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MessageDirection {
    Inbound,
    Outbound,
}

impl MessageDirection {
    pub fn as_str(&self) -> &'static str {
        match self {
            MessageDirection::Inbound => "inbound",
            MessageDirection::Outbound => "outbound",
        }
    }

    pub fn parse(raw: &str) -> Self {
        match raw {
            "outbound" => MessageDirection::Outbound,
            _ => MessageDirection::Inbound,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MessageStatus {
    Received,
    Queued,
    Sent,
    Delivered,
    Read,
    Failed,
}

impl MessageStatus {
    pub fn as_str(&self) -> &'static str {
        match self {
            MessageStatus::Received => "received",
            MessageStatus::Queued => "queued",
            MessageStatus::Sent => "sent",
            MessageStatus::Delivered => "delivered",
            MessageStatus::Read => "read",
            MessageStatus::Failed => "failed",
        }
    }

    pub fn parse(raw: &str) -> Option<Self> {
        match raw {
            "received" => Some(MessageStatus::Received),
            "queued" => Some(MessageStatus::Queued),
            "sent" => Some(MessageStatus::Sent),
            "delivered" => Some(MessageStatus::Delivered),
            "read" => Some(MessageStatus::Read),
            "failed" => Some(MessageStatus::Failed),
            _ => None,
        }
    }

    /// Returns true if transitioning from `self` to `next` is monotonic and does not regress terminal states.
    pub fn can_transition_to(self, next: MessageStatus) -> bool {
        if self == next {
            return false;
        }
        match self {
            MessageStatus::Failed | MessageStatus::Read => false,
            MessageStatus::Delivered => matches!(next, MessageStatus::Read | MessageStatus::Failed),
            MessageStatus::Sent => matches!(
                next,
                MessageStatus::Delivered | MessageStatus::Read | MessageStatus::Failed
            ),
            MessageStatus::Queued | MessageStatus::Received => matches!(
                next,
                MessageStatus::Sent
                    | MessageStatus::Delivered
                    | MessageStatus::Read
                    | MessageStatus::Failed
            ),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DraftStatus {
    PendingApproval,
    Approved,
    Rejected,
    Superseded,
}

impl DraftStatus {
    pub fn as_str(&self) -> &'static str {
        match self {
            DraftStatus::PendingApproval => "pending_approval",
            DraftStatus::Approved => "approved",
            DraftStatus::Rejected => "rejected",
            DraftStatus::Superseded => "superseded",
        }
    }

    pub fn parse(raw: &str) -> Self {
        match raw {
            "approved" => DraftStatus::Approved,
            "rejected" => DraftStatus::Rejected,
            "superseded" => DraftStatus::Superseded,
            _ => DraftStatus::PendingApproval,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OutboxPayloadKind {
    Text,
    Template,
}

impl OutboxPayloadKind {
    pub fn as_str(&self) -> &'static str {
        match self {
            OutboxPayloadKind::Text => "text",
            OutboxPayloadKind::Template => "template",
        }
    }

    pub fn parse(raw: &str) -> Self {
        match raw {
            "template" => OutboxPayloadKind::Template,
            _ => OutboxPayloadKind::Text,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OutboxStatus {
    Queued,
    SentMock,
    Failed,
    DeadLetter,
}

impl OutboxStatus {
    pub fn as_str(&self) -> &'static str {
        match self {
            OutboxStatus::Queued => "queued",
            OutboxStatus::SentMock => "sent_mock",
            OutboxStatus::Failed => "failed",
            OutboxStatus::DeadLetter => "dead_letter",
        }
    }

    pub fn parse(raw: &str) -> Self {
        match raw {
            "sent_mock" => OutboxStatus::SentMock,
            "failed" => OutboxStatus::Failed,
            "dead_letter" => OutboxStatus::DeadLetter,
            _ => OutboxStatus::Queued,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WhatsAppConversation {
    pub conversation_id: Uuid,
    pub wa_id_hash: String,
    pub wa_id_masked: String,
    /// Stored server-side destination; omitted from public/admin JSON serialization.
    #[serde(default, skip_serializing)]
    pub wa_id_target: String,
    pub phone_number_id: String,
    pub waba_id: String,
    pub opt_in_status: OptInStatus,
    pub human_handoff: bool,
    pub last_inbound_at: Option<DateTime<Utc>>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

impl WhatsAppConversation {
    pub fn within_24h_window(&self, now: DateTime<Utc>) -> bool {
        match self.last_inbound_at {
            Some(last) => {
                let elapsed = now.signed_duration_since(last);
                elapsed >= Duration::zero() && elapsed.num_seconds() <= CUSTOMER_SERVICE_WINDOW_SECS
            }
            None => false,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WhatsAppMessage {
    pub message_id: Uuid,
    pub conversation_id: Uuid,
    pub wamid: String,
    pub direction: MessageDirection,
    pub message_type: String,
    pub body_text: String,
    pub metadata_json: Value,
    pub status: MessageStatus,
    pub provider_timestamp: DateTime<Utc>,
    pub created_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WhatsAppAiDraft {
    pub draft_id: Uuid,
    pub conversation_id: Uuid,
    pub trigger_message_id: Uuid,
    pub intent: String,
    pub handoff_recommended: bool,
    pub draft_text: String,
    pub status: DraftStatus,
    pub reviewed_by: Option<String>,
    pub reviewed_at: Option<DateTime<Utc>>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WhatsAppOutboxItem {
    pub outbox_id: Uuid,
    pub conversation_id: Uuid,
    pub draft_id: Uuid,
    pub payload_kind: OutboxPayloadKind,
    pub template_name: Option<String>,
    pub payload_json: Value,
    pub status: OutboxStatus,
    pub attempts: i32,
    pub max_attempts: i32,
    pub last_error_code: Option<String>,
    pub last_error_class: Option<String>,
    pub provider_message_id: Option<String>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WhatsAppAuditEntry {
    pub audit_id: Uuid,
    pub conversation_id: Option<Uuid>,
    pub actor: String,
    pub action: String,
    pub details_json: Value,
    pub created_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ConversationDetailResponse {
    pub conversation: WhatsAppConversation,
    pub within_24h_window: bool,
    pub messages: Vec<WhatsAppMessage>,
    pub drafts: Vec<WhatsAppAiDraft>,
    pub outbox: Vec<WhatsAppOutboxItem>,
    pub audit_log: Vec<WhatsAppAuditEntry>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WebhookIngestResponse {
    pub status: String,
    pub processed_messages: usize,
    pub duplicate_messages: usize,
    pub processed_statuses: usize,
    pub ignored_events: usize,
    pub drafts_created: usize,
}

#[derive(Debug, Clone, Deserialize)]
pub struct DecideDraftRequest {
    pub decision: String,
    #[serde(default)]
    pub edited_text: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct EnqueueDraftRequest {
    #[serde(default)]
    pub template_name: Option<String>,
    #[serde(default)]
    pub template_language: Option<String>,
    #[serde(default)]
    pub template_params: Vec<String>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct UpdateOptInRequest {
    pub opt_in_status: OptInStatus,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OutboxProcessResponse {
    pub processed: usize,
    pub sent_mock: usize,
    pub retried_failed: usize,
    pub dead_lettered: usize,
}

/// Parsed inbound message from WhatsApp Cloud API webhook.
#[derive(Debug, Clone)]
pub struct ParsedInboundMessage {
    pub waba_id: String,
    pub phone_number_id: String,
    pub from_wa_id: String,
    pub wamid: String,
    pub message_type: String,
    pub body_text: String,
    pub metadata_json: Value,
    pub provider_timestamp: DateTime<Utc>,
}

/// Parsed status receipt from WhatsApp Cloud API webhook.
#[derive(Debug, Clone)]
pub struct ParsedStatusUpdate {
    pub wamid: String,
    pub status: MessageStatus,
    pub recipient_wa_id: Option<String>,
    pub provider_timestamp: DateTime<Utc>,
    pub error_code: Option<String>,
}

#[derive(Debug, Default)]
pub struct ParsedWebhookBatch {
    pub messages: Vec<ParsedInboundMessage>,
    pub statuses: Vec<ParsedStatusUpdate>,
    pub ignored_events: usize,
}

fn parse_unix_timestamp(raw: Option<&str>) -> DateTime<Utc> {
    raw.and_then(|s| s.parse::<i64>().ok())
        .and_then(|secs| Utc.timestamp_opt(secs, 0).single())
        .unwrap_or_else(Utc::now)
}

/// Parses a raw WhatsApp Cloud API webhook JSON payload without panicking.
pub fn parse_cloud_api_webhook(raw_body: &[u8]) -> Result<ParsedWebhookBatch, ApiError> {
    const MAX_WHATSAPP_WEBHOOK_BYTES: usize = 512 * 1024;
    if raw_body.len() > MAX_WHATSAPP_WEBHOOK_BYTES {
        return Err(ApiError::BadRequest(
            "webhook payload exceeds maximum allowed size".to_string(),
        ));
    }
    let root: Value = serde_json::from_slice(raw_body)
        .map_err(|_| ApiError::BadRequest("malformed webhook JSON payload".to_string()))?;

    let obj = root
        .as_object()
        .ok_or_else(|| ApiError::BadRequest("webhook payload must be a JSON object".to_string()))?;

    let object_type = obj.get("object").and_then(Value::as_str).unwrap_or("");
    let Some(entries) = obj.get("entry").and_then(Value::as_array) else {
        return Err(ApiError::BadRequest(
            "webhook payload missing 'entry' array".to_string(),
        ));
    };

    let mut batch = ParsedWebhookBatch::default();

    if object_type != "whatsapp_business_account" {
        batch.ignored_events += 1;
        return Ok(batch);
    }

    for entry in entries {
        let waba_id = entry
            .get("id")
            .and_then(Value::as_str)
            .unwrap_or("waba_unknown")
            .to_string();
        let Some(changes) = entry.get("changes").and_then(Value::as_array) else {
            batch.ignored_events += 1;
            continue;
        };

        for change in changes {
            let field = change.get("field").and_then(Value::as_str).unwrap_or("");
            if field != "messages" && field != "calls" {
                batch.ignored_events += 1;
                continue;
            }
            let Some(value) = change.get("value").and_then(Value::as_object) else {
                batch.ignored_events += 1;
                continue;
            };

            let phone_number_id = value
                .get("metadata")
                .and_then(|m| m.get("phone_number_id"))
                .and_then(Value::as_str)
                .unwrap_or("phone_id_unknown")
                .to_string();

            let mut had_known = false;

            if field == "calls" {
                if let Some(calls) = value.get("calls").and_then(Value::as_array) {
                    had_known = true;
                    for call in calls {
                        match parse_single_call(&waba_id, &phone_number_id, call) {
                            Some(parsed) => batch.messages.push(parsed),
                            None => batch.ignored_events += 1,
                        }
                    }
                }
            } else {
                if let Some(messages) = value.get("messages").and_then(Value::as_array) {
                    had_known = true;
                    for msg in messages {
                        match parse_single_message(&waba_id, &phone_number_id, msg) {
                            Some(parsed) => batch.messages.push(parsed),
                            None => batch.ignored_events += 1,
                        }
                    }
                }

                if let Some(statuses) = value.get("statuses").and_then(Value::as_array) {
                    had_known = true;
                    for st in statuses {
                        match parse_single_status(st) {
                            Some(parsed) => batch.statuses.push(parsed),
                            None => batch.ignored_events += 1,
                        }
                    }
                }
            }

            if !had_known {
                batch.ignored_events += 1;
            }
        }
    }

    Ok(batch)
}

fn parse_single_message(
    waba_id: &str,
    phone_number_id: &str,
    msg: &Value,
) -> Option<ParsedInboundMessage> {
    let wamid = msg.get("id").and_then(Value::as_str)?.trim();
    let from = msg.get("from").and_then(Value::as_str)?.trim();
    let msg_type = msg.get("type").and_then(Value::as_str)?.trim();
    if wamid.is_empty() || from.is_empty() || msg_type.is_empty() {
        return None;
    }

    let ts = parse_unix_timestamp(msg.get("timestamp").and_then(Value::as_str));

    let (body_text, metadata_json) = match msg_type {
        "text" => {
            let body = msg
                .get("text")
                .and_then(|t| t.get("body"))
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            (body, json!({ "kind": "text" }))
        }
        "image" => {
            let caption = msg
                .get("image")
                .and_then(|i| i.get("caption"))
                .and_then(Value::as_str)
                .unwrap_or("[imagem recebida]")
                .to_string();
            let media_id = msg
                .get("image")
                .and_then(|i| i.get("id"))
                .and_then(Value::as_str)
                .unwrap_or("");
            let mime = msg
                .get("image")
                .and_then(|i| i.get("mime_type"))
                .and_then(Value::as_str)
                .unwrap_or("");
            (
                caption,
                json!({ "kind": "image", "media_id": media_id, "mime_type": mime }),
            )
        }
        "audio" => {
            let media_id = msg
                .get("audio")
                .and_then(|a| a.get("id"))
                .and_then(Value::as_str)
                .unwrap_or("");
            let voice = msg
                .get("audio")
                .and_then(|a| a.get("voice"))
                .and_then(Value::as_bool)
                .unwrap_or(false);
            (
                "[audio recebido]".to_string(),
                json!({ "kind": "audio", "media_id": media_id, "voice": voice }),
            )
        }
        "document" => {
            let filename = msg
                .get("document")
                .and_then(|d| d.get("filename"))
                .and_then(Value::as_str)
                .unwrap_or("documento");
            let caption = msg
                .get("document")
                .and_then(|d| d.get("caption"))
                .and_then(Value::as_str)
                .unwrap_or(filename)
                .to_string();
            let media_id = msg
                .get("document")
                .and_then(|d| d.get("id"))
                .and_then(Value::as_str)
                .unwrap_or("");
            (
                caption,
                json!({ "kind": "document", "media_id": media_id, "filename": filename }),
            )
        }
        "location" => {
            let lat = msg
                .get("location")
                .and_then(|l| l.get("latitude"))
                .and_then(Value::as_f64);
            let lng = msg
                .get("location")
                .and_then(|l| l.get("longitude"))
                .and_then(Value::as_f64);
            let name = msg
                .get("location")
                .and_then(|l| l.get("name"))
                .and_then(Value::as_str)
                .unwrap_or("localizacao");
            (
                format!("[localizacao: {name}]"),
                json!({ "kind": "location", "latitude": lat, "longitude": lng }),
            )
        }
        "contacts" => {
            let count = msg
                .get("contacts")
                .and_then(Value::as_array)
                .map(Vec::len)
                .unwrap_or(0);
            (
                format!("[contatos compartilhados: {count}]"),
                json!({ "kind": "contacts", "count": count }),
            )
        }
        "interactive" => {
            let interactive = msg.get("interactive");
            let sub_type = interactive
                .and_then(|i| i.get("type"))
                .and_then(Value::as_str)
                .unwrap_or("unknown");
            let (reply_id, reply_title) = match sub_type {
                "button_reply" => (
                    interactive
                        .and_then(|i| i.get("button_reply"))
                        .and_then(|b| b.get("id"))
                        .and_then(Value::as_str)
                        .unwrap_or(""),
                    interactive
                        .and_then(|i| i.get("button_reply"))
                        .and_then(|b| b.get("title"))
                        .and_then(Value::as_str)
                        .unwrap_or(""),
                ),
                "list_reply" => (
                    interactive
                        .and_then(|i| i.get("list_reply"))
                        .and_then(|b| b.get("id"))
                        .and_then(Value::as_str)
                        .unwrap_or(""),
                    interactive
                        .and_then(|i| i.get("list_reply"))
                        .and_then(|b| b.get("title"))
                        .and_then(Value::as_str)
                        .unwrap_or(""),
                ),
                _ => ("", ""),
            };
            (
                reply_title.to_string(),
                json!({ "kind": "interactive", "interactive_type": sub_type, "reply_id": reply_id }),
            )
        }
        "button" => {
            let text = msg
                .get("button")
                .and_then(|b| b.get("text"))
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            let payload = msg
                .get("button")
                .and_then(|b| b.get("payload"))
                .and_then(Value::as_str)
                .unwrap_or("");
            (text, json!({ "kind": "button", "payload": payload }))
        }
        "call" => {
            let event = msg
                .get("call")
                .and_then(|c| c.get("event"))
                .and_then(Value::as_str)
                .unwrap_or("connect");
            (
                "[chamada recebida]".to_string(),
                json!({ "kind": "call", "event": event }),
            )
        }
        // Unknown message types are ignored gracefully with 200 OK.
        _ => return None,
    };

    Some(ParsedInboundMessage {
        waba_id: waba_id.to_string(),
        phone_number_id: phone_number_id.to_string(),
        from_wa_id: from.to_string(),
        wamid: wamid.to_string(),
        message_type: msg_type.to_string(),
        body_text,
        metadata_json,
        provider_timestamp: ts,
    })
}

fn parse_single_call(
    waba_id: &str,
    phone_number_id: &str,
    call: &Value,
) -> Option<ParsedInboundMessage> {
    let call_id = call.get("id").and_then(Value::as_str)?.trim();
    let from = call.get("from").and_then(Value::as_str)?.trim();
    if call_id.is_empty() || from.is_empty() {
        return None;
    }
    let event = call
        .get("event")
        .and_then(Value::as_str)
        .unwrap_or("connect");
    let direction = call
        .get("direction")
        .and_then(Value::as_str)
        .unwrap_or("USER_INITIATED");
    let ts = parse_unix_timestamp(call.get("timestamp").and_then(Value::as_str));

    Some(ParsedInboundMessage {
        waba_id: waba_id.to_string(),
        phone_number_id: phone_number_id.to_string(),
        from_wa_id: from.to_string(),
        wamid: call_id.to_string(),
        message_type: "call".to_string(),
        body_text: "[chamada recebida]".to_string(),
        metadata_json: json!({
            "kind": "call",
            "event": event,
            "direction": direction
        }),
        provider_timestamp: ts,
    })
}

fn parse_single_status(st: &Value) -> Option<ParsedStatusUpdate> {
    let wamid = st.get("id").and_then(Value::as_str)?.trim();
    let status_raw = st.get("status").and_then(Value::as_str)?.trim();
    let status = MessageStatus::parse(status_raw)?;
    if wamid.is_empty() {
        return None;
    }
    let recipient_wa_id = st
        .get("recipient_id")
        .and_then(Value::as_str)
        .map(str::to_string);
    let ts = parse_unix_timestamp(st.get("timestamp").and_then(Value::as_str));
    let error_code = st
        .get("errors")
        .and_then(Value::as_array)
        .and_then(|arr| arr.first())
        .and_then(|e| e.get("code"))
        .and_then(|c| c.as_i64().map(|n| n.to_string()));

    Some(ParsedStatusUpdate {
        wamid: wamid.to_string(),
        status,
        recipient_wa_id,
        provider_timestamp: ts,
        error_code,
    })
}

/// Builds a WhatsApp Cloud API free-form text message payload.
pub fn build_text_message_payload(to_wa_id: &str, body_text: &str) -> Value {
    json!({
        "messaging_product": "whatsapp",
        "recipient_type": "individual",
        "to": to_wa_id,
        "type": "text",
        "text": {
            "preview_url": false,
            "body": body_text
        }
    })
}

/// Builds a WhatsApp Cloud API approved template message payload.
pub fn build_template_message_payload(
    to_wa_id: &str,
    template_name: &str,
    language_code: &str,
    body_params: &[String],
) -> Value {
    let mut template_obj = json!({
        "name": template_name,
        "language": {
            "code": language_code
        }
    });
    if !body_params.is_empty() {
        let params: Vec<Value> = body_params
            .iter()
            .map(|p| json!({ "type": "text", "text": p }))
            .collect();
        template_obj["components"] = json!([
            {
                "type": "body",
                "parameters": params
            }
        ]);
    }
    json!({
        "messaging_product": "whatsapp",
        "recipient_type": "individual",
        "to": to_wa_id,
        "type": "template",
        "template": template_obj
    })
}

/// Classifies inbound message intent and detects opt-out / opt-in / handoff signals.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InboundClassification {
    pub intent: &'static str,
    pub is_opt_out: bool,
    pub is_opt_in: bool,
    pub handoff_recommended: bool,
}

pub fn classify_inbound_message(message_type: &str, text: &str) -> InboundClassification {
    match message_type.trim().to_ascii_lowercase().as_str() {
        "audio" => InboundClassification {
            intent: "audio_deflection",
            is_opt_out: false,
            is_opt_in: false,
            handoff_recommended: false,
        },
        "call" => InboundClassification {
            intent: "call_deflection",
            is_opt_out: false,
            is_opt_in: false,
            handoff_recommended: false,
        },
        _ => classify_inbound_text(text),
    }
}

pub fn classify_inbound_text(text: &str) -> InboundClassification {
    let norm = text.trim().to_ascii_lowercase();
    if matches!(
        norm.as_str(),
        "sair" | "parar" | "stop" | "cancelar" | "descadastrar"
    ) || norm.contains("nao quero mais")
        || norm.contains("não quero mais")
        || norm.contains("parar mensagens")
    {
        return InboundClassification {
            intent: "opt_out",
            is_opt_out: true,
            is_opt_in: false,
            handoff_recommended: false,
        };
    }

    if norm.contains("autorizo")
        || norm.contains("aceito receber")
        || norm.contains("opt-in")
        || norm.contains("opt in")
    {
        return InboundClassification {
            intent: "opt_in",
            is_opt_out: false,
            is_opt_in: true,
            handoff_recommended: false,
        };
    }

    if norm.contains("humano")
        || norm.contains("atendente")
        || norm.contains("pedro")
        || norm.contains("reclamacao")
        || norm.contains("reclamação")
    {
        return InboundClassification {
            intent: "handoff_request",
            is_opt_out: false,
            is_opt_in: false,
            handoff_recommended: true,
        };
    }

    if norm.contains("preco")
        || norm.contains("preço")
        || norm.contains("valor")
        || norm.contains("pacote")
        || norm.contains("pacotes")
        || norm.contains("tabela")
        || norm.contains("orcamento")
        || norm.contains("orçamento")
    {
        return InboundClassification {
            intent: "pricing_inquiry",
            is_opt_out: false,
            is_opt_in: false,
            handoff_recommended: false,
        };
    }

    if norm.contains("agenda")
        || norm.contains("data")
        || norm.contains("horario")
        || norm.contains("horário")
        || norm.contains("ensaio")
    {
        return InboundClassification {
            intent: "booking_inquiry",
            is_opt_out: false,
            is_opt_in: false,
            handoff_recommended: false,
        };
    }

    InboundClassification {
        intent: "general_inquiry",
        is_opt_out: false,
        is_opt_in: false,
        handoff_recommended: false,
    }
}

/// Formats the canonical repository catalog into a pt-BR reference snippet without confirming
/// dates, discounts, bookings, contracts, or payments.
pub fn format_catalog_reference_ptbr(
    catalog: &crate::catalog::models::PublicCatalogResponse,
) -> String {
    let mut lines = Vec::with_capacity(catalog.packages.len() + 3);
    lines.push(format!(
        "Referência do catálogo oficial ({}, v{}):",
        catalog.site, catalog.version
    ));
    for pkg in &catalog.packages {
        lines.push(format!(
            "- {} ({} fotos tratadas): Pix {} | Cartão {}",
            pkg.name,
            pkg.treated_photos,
            crate::catalog::models::format_cents_brl_ptbr(pkg.pix_price_cents),
            crate::catalog::models::format_cents_brl_ptbr(pkg.card_price_cents)
        ));
    }
    lines.push(format!(
        "- {}: {} por unidade",
        catalog.extra_photo.name,
        crate::catalog::models::format_cents_brl_ptbr(catalog.extra_photo.price_cents)
    ));
    lines.push(
        "Importante: este assistente não confirma datas, descontos, reservas, contratos nem pagamentos."
            .to_string(),
    );
    lines.join("\n")
}

/// Builds a pt-BR pending-approval draft clearly identifying the automated assistant (never Pedro).
pub fn build_phase1_shadow_draft_text(
    classification: &InboundClassification,
    ai_output: &str,
    catalog_reference: Option<&str>,
) -> String {
    let identity = "Olá! Sou um assistente automatizado da Tenório Fotografias (não sou o Pedro).";
    match classification.intent {
        "audio_deflection" => format!(
            "{identity} Não consigo ouvir áudios por aqui. Pode enviar sua mensagem por texto, por favor? Assim deixo tudo organizado para revisão humana."
        ),
        "call_deflection" => format!(
            "{identity} Não atendo chamadas por aqui. Pode enviar sua mensagem por texto, por favor? Assim deixo tudo organizado para revisão humana."
        ),
        "pricing_inquiry" => {
            if let Some(catalog_ref) = catalog_reference {
                format!(
                    "{identity} Seguem os valores de referência solicitados para revisão humana antes do envio:\n{catalog_ref}"
                )
            } else {
                format!(
                    "{identity} Recebi sua dúvida sobre valores e pacotes. Não confirmo datas, descontos, reservas, contratos nem pagamentos; este rascunho aguarda revisão humana. ({ai_output})"
                )
            }
        }
        _ if classification.handoff_recommended => format!(
            "[HANDOFF HUMANO RECOMENDADO] {identity} Encaminhei sua mensagem para revisão humana do Pedro. ({ai_output})"
        ),
        _ => format!(
            "{identity} Intenção detectada: {}. Este rascunho aguarda revisão humana antes de qualquer envio. ({ai_output})",
            classification.intent
        ),
    }
}
