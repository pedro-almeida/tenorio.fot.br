/*
[PT-BR]: Trait WhatsAppStore e implementação em memória para conversas, mensagens, eventos idempotentes, rascunhos de IA, outbox e auditoria.
[EN-GB]: WhatsAppStore trait and in-memory implementation for conversations, messages, idempotent events, AI drafts, outbox, and audit trail.
[AI-CTX]:
@llm-context: Storage abstraction and in-memory store at backend/src/whatsapp/store.rs.
@llm-invariant: Strict idempotency by wamid, event_key, trigger_message_id, and draft_id; monotonic status transitions.
@llm-security: Stores hashed/masked wa_id for display and keeps wa_id_target server-side only.
*/

use std::collections::{HashMap, HashSet};
use std::sync::RwLock;

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use serde_json::Value;
use uuid::Uuid;

use crate::error::ApiError;
use crate::whatsapp::models::{
    DraftStatus, MessageDirection, MessageStatus, OptInStatus, OutboxPayloadKind, OutboxStatus,
    ParsedInboundMessage, ParsedStatusUpdate, WhatsAppAiDraft, WhatsAppAuditEntry,
    WhatsAppConversation, WhatsAppMessage, WhatsAppOutboxItem,
};
use crate::whatsapp::security::{hash_wa_id, mask_wa_id};

#[derive(Debug, Clone)]
pub struct IngestMessageOutcome {
    pub conversation: WhatsAppConversation,
    pub message: WhatsAppMessage,
    pub is_duplicate: bool,
}

#[derive(Debug, Clone)]
pub struct CreateDraftInput {
    pub conversation_id: Uuid,
    pub trigger_message_id: Uuid,
    pub intent: String,
    pub handoff_recommended: bool,
    pub draft_text: String,
}

#[derive(Debug, Clone)]
pub struct EnqueueOutboxInput {
    pub conversation_id: Uuid,
    pub draft_id: Uuid,
    pub payload_kind: OutboxPayloadKind,
    pub template_name: Option<String>,
    pub payload_json: Value,
    pub max_attempts: i32,
}

#[async_trait]
pub trait WhatsAppStore: Send + Sync {
    async fn ingest_inbound_message(
        &self,
        parsed: &ParsedInboundMessage,
    ) -> Result<IngestMessageOutcome, ApiError>;

    async fn apply_status_update(&self, update: &ParsedStatusUpdate) -> Result<bool, ApiError>;

    async fn set_conversation_opt_in(
        &self,
        conversation_id: Uuid,
        opt_in_status: OptInStatus,
    ) -> Result<WhatsAppConversation, ApiError>;

    async fn set_conversation_handoff(
        &self,
        conversation_id: Uuid,
        handoff: bool,
    ) -> Result<WhatsAppConversation, ApiError>;

    async fn create_draft_if_absent(
        &self,
        input: CreateDraftInput,
    ) -> Result<(WhatsAppAiDraft, bool), ApiError>;

    async fn list_conversations(&self) -> Result<Vec<WhatsAppConversation>, ApiError>;

    async fn get_conversation(
        &self,
        conversation_id: Uuid,
    ) -> Result<Option<WhatsAppConversation>, ApiError>;

    async fn list_messages(&self, conversation_id: Uuid) -> Result<Vec<WhatsAppMessage>, ApiError>;

    async fn list_drafts(&self, conversation_id: Uuid) -> Result<Vec<WhatsAppAiDraft>, ApiError>;

    async fn get_draft(&self, draft_id: Uuid) -> Result<Option<WhatsAppAiDraft>, ApiError>;

    async fn decide_draft(
        &self,
        draft_id: Uuid,
        status: DraftStatus,
        edited_text: Option<String>,
        actor: &str,
    ) -> Result<WhatsAppAiDraft, ApiError>;

    async fn enqueue_outbox_idempotent(
        &self,
        input: EnqueueOutboxInput,
    ) -> Result<(WhatsAppOutboxItem, bool), ApiError>;

    async fn list_outbox_for_conversation(
        &self,
        conversation_id: Uuid,
    ) -> Result<Vec<WhatsAppOutboxItem>, ApiError>;

    async fn list_retryable_outbox(&self) -> Result<Vec<WhatsAppOutboxItem>, ApiError>;

    async fn mark_outbox_sent_mock(
        &self,
        outbox_id: Uuid,
        provider_message_id: &str,
    ) -> Result<WhatsAppOutboxItem, ApiError>;

    async fn mark_outbox_failed(
        &self,
        outbox_id: Uuid,
        dead_letter: bool,
        error_code: &str,
        error_class: &str,
    ) -> Result<WhatsAppOutboxItem, ApiError>;

    async fn record_outbound_message(
        &self,
        conversation_id: Uuid,
        wamid: &str,
        message_type: &str,
        body_text: &str,
        metadata_json: Value,
    ) -> Result<WhatsAppMessage, ApiError>;

    async fn append_audit(
        &self,
        conversation_id: Option<Uuid>,
        actor: &str,
        action: &str,
        details_json: Value,
    ) -> Result<WhatsAppAuditEntry, ApiError>;

    async fn list_audit(&self, conversation_id: Uuid) -> Result<Vec<WhatsAppAuditEntry>, ApiError>;
}

#[derive(Default)]
struct InMemoryData {
    conversations: HashMap<Uuid, WhatsAppConversation>,
    conv_by_hash: HashMap<String, Uuid>,
    messages: HashMap<Uuid, WhatsAppMessage>,
    msg_by_wamid: HashMap<String, Uuid>,
    event_keys: HashSet<String>,
    drafts: HashMap<Uuid, WhatsAppAiDraft>,
    draft_by_trigger_msg: HashMap<Uuid, Uuid>,
    outbox: HashMap<Uuid, WhatsAppOutboxItem>,
    outbox_by_draft: HashMap<Uuid, Uuid>,
    audit: Vec<WhatsAppAuditEntry>,
}

#[derive(Default)]
pub struct InMemoryWhatsAppStore {
    data: RwLock<InMemoryData>,
}

impl InMemoryWhatsAppStore {
    pub fn new() -> Self {
        Self::default()
    }
}

#[async_trait]
impl WhatsAppStore for InMemoryWhatsAppStore {
    async fn ingest_inbound_message(
        &self,
        parsed: &ParsedInboundMessage,
    ) -> Result<IngestMessageOutcome, ApiError> {
        let mut data = self.data.write().expect("whatsapp store lock");
        let now = Utc::now();

        if let Some(existing_msg_id) = data.msg_by_wamid.get(&parsed.wamid).copied() {
            let message = data.messages.get(&existing_msg_id).cloned().unwrap();
            let conversation = data
                .conversations
                .get(&message.conversation_id)
                .cloned()
                .unwrap();
            return Ok(IngestMessageOutcome {
                conversation,
                message,
                is_duplicate: true,
            });
        }

        let wa_hash = hash_wa_id(&parsed.from_wa_id);
        let conv_id = if let Some(id) = data.conv_by_hash.get(&wa_hash).copied() {
            if let Some(conv) = data.conversations.get_mut(&id) {
                let newer_ts = match conv.last_inbound_at {
                    Some(prev) => prev.max(parsed.provider_timestamp),
                    None => parsed.provider_timestamp,
                };
                conv.last_inbound_at = Some(newer_ts);
                conv.updated_at = now;
            }
            id
        } else {
            let id = Uuid::new_v4();
            let conv = WhatsAppConversation {
                conversation_id: id,
                wa_id_hash: wa_hash.clone(),
                wa_id_masked: mask_wa_id(&parsed.from_wa_id),
                wa_id_target: parsed.from_wa_id.clone(),
                phone_number_id: parsed.phone_number_id.clone(),
                waba_id: parsed.waba_id.clone(),
                opt_in_status: OptInStatus::Unknown,
                human_handoff: false,
                last_inbound_at: Some(parsed.provider_timestamp),
                created_at: now,
                updated_at: now,
            };
            data.conv_by_hash.insert(wa_hash, id);
            data.conversations.insert(id, conv);
            id
        };

        let msg_id = Uuid::new_v4();
        let msg = WhatsAppMessage {
            message_id: msg_id,
            conversation_id: conv_id,
            wamid: parsed.wamid.clone(),
            direction: MessageDirection::Inbound,
            message_type: parsed.message_type.clone(),
            body_text: parsed.body_text.clone(),
            metadata_json: parsed.metadata_json.clone(),
            status: MessageStatus::Received,
            provider_timestamp: parsed.provider_timestamp,
            created_at: now,
        };
        data.msg_by_wamid.insert(parsed.wamid.clone(), msg_id);
        data.messages.insert(msg_id, msg.clone());
        data.event_keys.insert(format!("msg:{}", parsed.wamid));

        let conversation = data.conversations.get(&conv_id).cloned().unwrap();
        Ok(IngestMessageOutcome {
            conversation,
            message: msg,
            is_duplicate: false,
        })
    }

    async fn apply_status_update(&self, update: &ParsedStatusUpdate) -> Result<bool, ApiError> {
        let mut data = self.data.write().expect("whatsapp store lock");
        let event_key = format!(
            "status:{}:{}:{}",
            update.wamid,
            update.status.as_str(),
            update.provider_timestamp.timestamp()
        );
        if !data.event_keys.insert(event_key) {
            return Ok(false);
        }

        let Some(msg_id) = data.msg_by_wamid.get(&update.wamid).copied() else {
            return Ok(false);
        };
        let Some(msg) = data.messages.get_mut(&msg_id) else {
            return Ok(false);
        };
        if !msg.status.can_transition_to(update.status) {
            return Ok(false);
        }
        msg.status = update.status;
        Ok(true)
    }

    async fn set_conversation_opt_in(
        &self,
        conversation_id: Uuid,
        opt_in_status: OptInStatus,
    ) -> Result<WhatsAppConversation, ApiError> {
        let mut data = self.data.write().expect("whatsapp store lock");
        let conv = data
            .conversations
            .get_mut(&conversation_id)
            .ok_or_else(|| ApiError::NotFound("whatsapp conversation not found".to_string()))?;
        conv.opt_in_status = opt_in_status;
        conv.updated_at = Utc::now();
        Ok(conv.clone())
    }

    async fn set_conversation_handoff(
        &self,
        conversation_id: Uuid,
        handoff: bool,
    ) -> Result<WhatsAppConversation, ApiError> {
        let mut data = self.data.write().expect("whatsapp store lock");
        let conv = data
            .conversations
            .get_mut(&conversation_id)
            .ok_or_else(|| ApiError::NotFound("whatsapp conversation not found".to_string()))?;
        conv.human_handoff = handoff;
        conv.updated_at = Utc::now();
        Ok(conv.clone())
    }

    async fn create_draft_if_absent(
        &self,
        input: CreateDraftInput,
    ) -> Result<(WhatsAppAiDraft, bool), ApiError> {
        let mut data = self.data.write().expect("whatsapp store lock");
        if let Some(existing_id) = data
            .draft_by_trigger_msg
            .get(&input.trigger_message_id)
            .copied()
        {
            let draft = data.drafts.get(&existing_id).cloned().unwrap();
            return Ok((draft, false));
        }

        let now = Utc::now();
        let draft_id = Uuid::new_v4();
        let draft = WhatsAppAiDraft {
            draft_id,
            conversation_id: input.conversation_id,
            trigger_message_id: input.trigger_message_id,
            intent: input.intent,
            handoff_recommended: input.handoff_recommended,
            draft_text: input.draft_text,
            status: DraftStatus::PendingApproval,
            reviewed_by: None,
            reviewed_at: None,
            created_at: now,
            updated_at: now,
        };
        data.draft_by_trigger_msg
            .insert(input.trigger_message_id, draft_id);
        data.drafts.insert(draft_id, draft.clone());
        Ok((draft, true))
    }

    async fn list_conversations(&self) -> Result<Vec<WhatsAppConversation>, ApiError> {
        let data = self.data.read().expect("whatsapp store lock");
        let mut items: Vec<WhatsAppConversation> = data.conversations.values().cloned().collect();
        items.sort_by_key(|a| std::cmp::Reverse(a.updated_at));
        Ok(items)
    }

    async fn get_conversation(
        &self,
        conversation_id: Uuid,
    ) -> Result<Option<WhatsAppConversation>, ApiError> {
        let data = self.data.read().expect("whatsapp store lock");
        Ok(data.conversations.get(&conversation_id).cloned())
    }

    async fn list_messages(&self, conversation_id: Uuid) -> Result<Vec<WhatsAppMessage>, ApiError> {
        let data = self.data.read().expect("whatsapp store lock");
        let mut items: Vec<WhatsAppMessage> = data
            .messages
            .values()
            .filter(|m| m.conversation_id == conversation_id)
            .cloned()
            .collect();
        items.sort_by_key(|a| a.created_at);
        Ok(items)
    }

    async fn list_drafts(&self, conversation_id: Uuid) -> Result<Vec<WhatsAppAiDraft>, ApiError> {
        let data = self.data.read().expect("whatsapp store lock");
        let mut items: Vec<WhatsAppAiDraft> = data
            .drafts
            .values()
            .filter(|d| d.conversation_id == conversation_id)
            .cloned()
            .collect();
        items.sort_by_key(|a| std::cmp::Reverse(a.created_at));
        Ok(items)
    }

    async fn get_draft(&self, draft_id: Uuid) -> Result<Option<WhatsAppAiDraft>, ApiError> {
        let data = self.data.read().expect("whatsapp store lock");
        Ok(data.drafts.get(&draft_id).cloned())
    }

    async fn decide_draft(
        &self,
        draft_id: Uuid,
        status: DraftStatus,
        edited_text: Option<String>,
        actor: &str,
    ) -> Result<WhatsAppAiDraft, ApiError> {
        let mut data = self.data.write().expect("whatsapp store lock");
        let draft = data
            .drafts
            .get_mut(&draft_id)
            .ok_or_else(|| ApiError::NotFound("whatsapp ai draft not found".to_string()))?;
        if draft.status != DraftStatus::PendingApproval {
            return Err(ApiError::Conflict(
                "draft has already been decided".to_string(),
            ));
        }
        if let Some(text) = edited_text {
            let trimmed = text.trim();
            if trimmed.is_empty() {
                return Err(ApiError::BadRequest(
                    "edited_text must not be empty".to_string(),
                ));
            }
            draft.draft_text = trimmed.to_string();
        }
        let now = Utc::now();
        draft.status = status;
        draft.reviewed_by = Some(actor.to_string());
        draft.reviewed_at = Some(now);
        draft.updated_at = now;
        Ok(draft.clone())
    }

    async fn enqueue_outbox_idempotent(
        &self,
        input: EnqueueOutboxInput,
    ) -> Result<(WhatsAppOutboxItem, bool), ApiError> {
        let mut data = self.data.write().expect("whatsapp store lock");
        if let Some(existing_id) = data.outbox_by_draft.get(&input.draft_id).copied() {
            let item = data.outbox.get(&existing_id).cloned().unwrap();
            return Ok((item, false));
        }
        let now = Utc::now();
        let outbox_id = Uuid::new_v4();
        let item = WhatsAppOutboxItem {
            outbox_id,
            conversation_id: input.conversation_id,
            draft_id: input.draft_id,
            payload_kind: input.payload_kind,
            template_name: input.template_name,
            payload_json: input.payload_json,
            status: OutboxStatus::Queued,
            attempts: 0,
            max_attempts: input.max_attempts,
            last_error_code: None,
            last_error_class: None,
            provider_message_id: None,
            created_at: now,
            updated_at: now,
        };
        data.outbox_by_draft.insert(input.draft_id, outbox_id);
        data.outbox.insert(outbox_id, item.clone());
        Ok((item, true))
    }

    async fn list_outbox_for_conversation(
        &self,
        conversation_id: Uuid,
    ) -> Result<Vec<WhatsAppOutboxItem>, ApiError> {
        let data = self.data.read().expect("whatsapp store lock");
        let mut items: Vec<WhatsAppOutboxItem> = data
            .outbox
            .values()
            .filter(|o| o.conversation_id == conversation_id)
            .cloned()
            .collect();
        items.sort_by_key(|a| a.created_at);
        Ok(items)
    }

    async fn list_retryable_outbox(&self) -> Result<Vec<WhatsAppOutboxItem>, ApiError> {
        let data = self.data.read().expect("whatsapp store lock");
        let mut items: Vec<WhatsAppOutboxItem> = data
            .outbox
            .values()
            .filter(|o| {
                matches!(o.status, OutboxStatus::Queued | OutboxStatus::Failed)
                    && o.attempts < o.max_attempts
            })
            .cloned()
            .collect();
        items.sort_by_key(|a| a.created_at);
        Ok(items)
    }

    async fn mark_outbox_sent_mock(
        &self,
        outbox_id: Uuid,
        provider_message_id: &str,
    ) -> Result<WhatsAppOutboxItem, ApiError> {
        let mut data = self.data.write().expect("whatsapp store lock");
        let item = data
            .outbox
            .get_mut(&outbox_id)
            .ok_or_else(|| ApiError::NotFound("outbox item not found".to_string()))?;
        item.attempts += 1;
        item.status = OutboxStatus::SentMock;
        item.provider_message_id = Some(provider_message_id.to_string());
        item.last_error_code = None;
        item.last_error_class = None;
        item.updated_at = Utc::now();
        Ok(item.clone())
    }

    async fn mark_outbox_failed(
        &self,
        outbox_id: Uuid,
        dead_letter: bool,
        error_code: &str,
        error_class: &str,
    ) -> Result<WhatsAppOutboxItem, ApiError> {
        let mut data = self.data.write().expect("whatsapp store lock");
        let item = data
            .outbox
            .get_mut(&outbox_id)
            .ok_or_else(|| ApiError::NotFound("outbox item not found".to_string()))?;
        item.attempts += 1;
        item.status = if dead_letter || item.attempts >= item.max_attempts {
            OutboxStatus::DeadLetter
        } else {
            OutboxStatus::Failed
        };
        item.last_error_code = Some(error_code.to_string());
        item.last_error_class = Some(error_class.to_string());
        item.updated_at = Utc::now();
        Ok(item.clone())
    }

    async fn record_outbound_message(
        &self,
        conversation_id: Uuid,
        wamid: &str,
        message_type: &str,
        body_text: &str,
        metadata_json: Value,
    ) -> Result<WhatsAppMessage, ApiError> {
        let mut data = self.data.write().expect("whatsapp store lock");
        let now: DateTime<Utc> = Utc::now();
        let msg_id = Uuid::new_v4();
        let msg = WhatsAppMessage {
            message_id: msg_id,
            conversation_id,
            wamid: wamid.to_string(),
            direction: MessageDirection::Outbound,
            message_type: message_type.to_string(),
            body_text: body_text.to_string(),
            metadata_json,
            status: MessageStatus::Sent,
            provider_timestamp: now,
            created_at: now,
        };
        data.msg_by_wamid.insert(wamid.to_string(), msg_id);
        data.messages.insert(msg_id, msg.clone());
        Ok(msg)
    }

    async fn append_audit(
        &self,
        conversation_id: Option<Uuid>,
        actor: &str,
        action: &str,
        details_json: Value,
    ) -> Result<WhatsAppAuditEntry, ApiError> {
        let mut data = self.data.write().expect("whatsapp store lock");
        let entry = WhatsAppAuditEntry {
            audit_id: Uuid::new_v4(),
            conversation_id,
            actor: actor.to_string(),
            action: action.to_string(),
            details_json,
            created_at: Utc::now(),
        };
        data.audit.push(entry.clone());
        Ok(entry)
    }

    async fn list_audit(&self, conversation_id: Uuid) -> Result<Vec<WhatsAppAuditEntry>, ApiError> {
        let data = self.data.read().expect("whatsapp store lock");
        let mut items: Vec<WhatsAppAuditEntry> = data
            .audit
            .iter()
            .filter(|a| a.conversation_id == Some(conversation_id))
            .cloned()
            .collect();
        items.sort_by_key(|a| std::cmp::Reverse(a.created_at));
        Ok(items)
    }
}
