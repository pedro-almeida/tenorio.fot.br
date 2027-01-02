/*
[PT-BR]: Trait de persistência e implementação em memória segura para concorrência do Mailflow.
[EN-GB]: Mailflow storage trait and concurrency-safe in-memory implementation.
[AI-CTX]:
@llm-context: Storage abstraction and in-memory adapter at backend/src/mailflow/store.rs.
@llm-invariant: Atomic webhook deduplication by svix_id and event_key across retries and concurrent requests.
@llm-security: Audit entries never store message bodies or secrets.
*/

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use async_trait::async_trait;
use chrono::Utc;
use tokio::sync::Mutex;
use uuid::Uuid;

use crate::error::ApiError;
use crate::mailflow::models::{
    AuditEventState, MailAttachmentRecord, MailAuditEntry, MailDirection, MailFolder,
    MailListQuery, MailMessageDetailResponse, MailMessageRecord, MailStatus, MailflowCounts,
    ParsedInboundAttachment, ParsedInboundEmail, UpdateMailMessageRequest,
};

#[derive(Debug, Clone)]
pub struct IngestWebhookResult {
    pub is_duplicate: bool,
    pub message_id: Option<Uuid>,
}

#[derive(Debug, Clone)]
pub struct CreateDraftInput {
    pub from_address: String,
    pub to_addresses: Vec<String>,
    pub cc_addresses: Vec<String>,
    pub bcc_addresses: Vec<String>,
    pub subject: String,
    pub body_text: String,
    pub in_reply_to: Option<String>,
    pub thread_key: Option<String>,
    pub attachments: Vec<ParsedInboundAttachment>,
    pub actor: String,
}

#[derive(Debug, Clone)]
pub struct AppendAuditInput {
    pub message_id: Option<Uuid>,
    pub svix_id: Option<String>,
    pub actor: String,
    pub event_state: AuditEventState,
    pub reason_code: Option<String>,
    pub details_json: serde_json::Value,
}

#[async_trait]
pub trait MailflowStore: Send + Sync {
    async fn ingest_webhook_event(
        &self,
        svix_id: &str,
        event_key: &str,
        event_type: &str,
        inbound: Option<&ParsedInboundEmail>,
    ) -> Result<IngestWebhookResult, ApiError>;

    async fn append_audit(&self, input: AppendAuditInput) -> Result<MailAuditEntry, ApiError>;

    async fn list_messages(
        &self,
        query: &MailListQuery,
    ) -> Result<(Vec<MailMessageRecord>, MailflowCounts), ApiError>;

    async fn get_message_detail(
        &self,
        message_id: Uuid,
    ) -> Result<Option<MailMessageDetailResponse>, ApiError>;

    async fn update_message(
        &self,
        message_id: Uuid,
        patch: &UpdateMailMessageRequest,
        actor: &str,
    ) -> Result<Option<MailMessageRecord>, ApiError>;

    async fn create_draft(&self, input: CreateDraftInput) -> Result<MailMessageRecord, ApiError>;

    async fn approve_message(
        &self,
        message_id: Uuid,
        actor: &str,
        approval_hash: &str,
        approval_note: Option<&str>,
    ) -> Result<Option<MailMessageRecord>, ApiError>;

    async fn claim_message_for_send(
        &self,
        message_id: Uuid,
    ) -> Result<Option<MailMessageRecord>, ApiError>;

    async fn mark_message_sent(
        &self,
        message_id: Uuid,
        provider_send_id: &str,
        mode: &str,
        actor: &str,
    ) -> Result<Option<MailMessageRecord>, ApiError>;

    async fn mark_message_failed(
        &self,
        message_id: Uuid,
        reason_code: &str,
        actor: &str,
    ) -> Result<Option<MailMessageRecord>, ApiError>;

    async fn list_audit(&self, limit: i64) -> Result<Vec<MailAuditEntry>, ApiError>;

    async fn compute_counts(&self) -> Result<MailflowCounts, ApiError>;
}

#[derive(Default)]
struct InMemoryState {
    messages: HashMap<Uuid, MailMessageRecord>,
    attachments: HashMap<Uuid, Vec<MailAttachmentRecord>>,
    seen_svix_ids: HashSet<String>,
    seen_event_keys: HashSet<String>,
    seen_provider_email_ids: HashSet<String>,
    audit: Vec<MailAuditEntry>,
}

impl InMemoryState {
    fn counts(&self) -> MailflowCounts {
        let mut counts = MailflowCounts {
            inbox: 0,
            unread: 0,
            starred: 0,
            drafts: 0,
            sent: 0,
            archive: 0,
            spam: 0,
            trash: 0,
        };
        for m in self.messages.values() {
            match m.folder {
                MailFolder::Inbox => counts.inbox += 1,
                MailFolder::Drafts => counts.drafts += 1,
                MailFolder::Sent => counts.sent += 1,
                MailFolder::Archive => counts.archive += 1,
                MailFolder::Spam => counts.spam += 1,
                MailFolder::Trash => counts.trash += 1,
            }
            if !m.is_read && m.folder != MailFolder::Trash {
                counts.unread += 1;
            }
            if m.is_starred && m.folder != MailFolder::Trash {
                counts.starred += 1;
            }
        }
        counts
    }

    fn push_audit(&mut self, input: AppendAuditInput) -> MailAuditEntry {
        let entry = MailAuditEntry {
            audit_id: Uuid::new_v4(),
            message_id: input.message_id,
            svix_id: input.svix_id,
            actor: input.actor,
            event_state: input.event_state,
            reason_code: input.reason_code,
            details_json: input.details_json,
            created_at: Utc::now(),
        };
        self.audit.push(entry.clone());
        entry
    }
}

#[derive(Clone, Default)]
pub struct InMemoryMailflowStore {
    inner: Arc<Mutex<InMemoryState>>,
}

impl InMemoryMailflowStore {
    pub fn new() -> Self {
        Self::default()
    }
}

#[async_trait]
impl MailflowStore for InMemoryMailflowStore {
    async fn ingest_webhook_event(
        &self,
        svix_id: &str,
        event_key: &str,
        event_type: &str,
        inbound: Option<&ParsedInboundEmail>,
    ) -> Result<IngestWebhookResult, ApiError> {
        let mut st = self.inner.lock().await;
        let is_dup = st.seen_svix_ids.contains(svix_id)
            || st.seen_event_keys.contains(event_key)
            || inbound
                .and_then(|e| e.provider_email_id.as_deref())
                .is_some_and(|pid| st.seen_provider_email_ids.contains(pid));

        if is_dup {
            st.push_audit(AppendAuditInput {
                message_id: None,
                svix_id: Some(svix_id.to_string()),
                actor: "resend_webhook".to_string(),
                event_state: AuditEventState::Duplicate,
                reason_code: Some("duplicate_webhook_event".to_string()),
                details_json: serde_json::json!({ "event_type": event_type }),
            });
            return Ok(IngestWebhookResult {
                is_duplicate: true,
                message_id: None,
            });
        }

        st.seen_svix_ids.insert(svix_id.to_string());
        st.seen_event_keys.insert(event_key.to_string());

        st.push_audit(AppendAuditInput {
            message_id: None,
            svix_id: Some(svix_id.to_string()),
            actor: "resend_webhook".to_string(),
            event_state: AuditEventState::Received,
            reason_code: None,
            details_json: serde_json::json!({ "event_type": event_type }),
        });

        let Some(email) = inbound else {
            st.push_audit(AppendAuditInput {
                message_id: None,
                svix_id: Some(svix_id.to_string()),
                actor: "resend_webhook".to_string(),
                event_state: AuditEventState::Processed,
                reason_code: Some("non_inbound_event_ignored".to_string()),
                details_json: serde_json::json!({ "event_type": event_type }),
            });
            return Ok(IngestWebhookResult {
                is_duplicate: false,
                message_id: None,
            });
        };

        if let Some(pid) = email.provider_email_id.as_deref() {
            st.seen_provider_email_ids.insert(pid.to_string());
        }

        let now = Utc::now();
        let message_id = Uuid::new_v4();
        let thread_key = email
            .rfc_message_id
            .clone()
            .or_else(|| email.provider_email_id.clone())
            .unwrap_or_else(|| message_id.to_string());

        let mut att_records = Vec::with_capacity(email.attachments.len());
        for att in &email.attachments {
            att_records.push(MailAttachmentRecord {
                attachment_id: Uuid::new_v4(),
                message_id,
                direction: MailDirection::Inbound,
                filename: att.filename.clone(),
                content_type: att.content_type.clone(),
                size_bytes: att.size_bytes,
                provider_attachment_id: att.provider_attachment_id.clone(),
                content_base64: att.content_base64.clone(),
                created_at: now,
            });
        }

        let record = MailMessageRecord {
            message_id,
            direction: MailDirection::Inbound,
            folder: MailFolder::Inbox,
            status: MailStatus::Processed,
            is_read: false,
            is_starred: false,
            from_address: email.from_address.clone(),
            to_addresses: email.to_addresses.clone(),
            cc_addresses: email.cc_addresses.clone(),
            bcc_addresses: email.bcc_addresses.clone(),
            reply_to_address: email.reply_to_address.clone(),
            subject: email.subject.clone(),
            body_text: email.body_text.clone(),
            body_html: email.body_html.clone(),
            provider_email_id: email.provider_email_id.clone(),
            rfc_message_id: email.rfc_message_id.clone(),
            in_reply_to: None,
            thread_key: Some(thread_key),
            approved_by: None,
            approved_at: None,
            approval_hash: None,
            provider_send_id: None,
            attachment_count: att_records.len(),
            created_at: email.received_at,
            updated_at: now,
        };

        let att_count = att_records.len();
        st.messages.insert(message_id, record);
        if !att_records.is_empty() {
            st.attachments.insert(message_id, att_records);
        }

        st.push_audit(AppendAuditInput {
            message_id: Some(message_id),
            svix_id: Some(svix_id.to_string()),
            actor: "resend_webhook".to_string(),
            event_state: AuditEventState::Processed,
            reason_code: None,
            details_json: serde_json::json!({
                "event_type": event_type,
                "attachment_count": att_count,
            }),
        });

        Ok(IngestWebhookResult {
            is_duplicate: false,
            message_id: Some(message_id),
        })
    }

    async fn append_audit(&self, input: AppendAuditInput) -> Result<MailAuditEntry, ApiError> {
        let mut st = self.inner.lock().await;
        Ok(st.push_audit(input))
    }

    async fn list_messages(
        &self,
        query: &MailListQuery,
    ) -> Result<(Vec<MailMessageRecord>, MailflowCounts), ApiError> {
        let st = self.inner.lock().await;
        let counts = st.counts();
        let needle = query
            .q
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(|s| s.to_ascii_lowercase());
        let folder_filter = query
            .folder
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty() && *s != "all")
            .map(MailFolder::from_db);
        let limit = query.limit.unwrap_or(50).clamp(1, 200) as usize;

        let mut items: Vec<MailMessageRecord> = st
            .messages
            .values()
            .filter(|m| {
                if let Some(f) = folder_filter {
                    if m.folder != f {
                        return false;
                    }
                }
                if query.unread == Some(true) && (m.is_read || m.folder == MailFolder::Trash) {
                    return false;
                }
                if query.starred == Some(true) && (!m.is_starred || m.folder == MailFolder::Trash) {
                    return false;
                }
                if let Some(ref q) = needle {
                    let hay = format!(
                        "{} {} {} {}",
                        m.from_address,
                        m.to_addresses.join(" "),
                        m.subject,
                        m.body_text
                    )
                    .to_ascii_lowercase();
                    if !hay.contains(q) {
                        return false;
                    }
                }
                true
            })
            .cloned()
            .collect();

        items.sort_by_key(|a| std::cmp::Reverse(a.created_at));
        items.truncate(limit);
        Ok((items, counts))
    }

    async fn get_message_detail(
        &self,
        message_id: Uuid,
    ) -> Result<Option<MailMessageDetailResponse>, ApiError> {
        let st = self.inner.lock().await;
        let Some(message) = st.messages.get(&message_id).cloned() else {
            return Ok(None);
        };
        let attachments = st.attachments.get(&message_id).cloned().unwrap_or_default();
        let mut audit_trail: Vec<MailAuditEntry> = st
            .audit
            .iter()
            .filter(|e| e.message_id == Some(message_id))
            .cloned()
            .collect();
        audit_trail.sort_by_key(|a| std::cmp::Reverse(a.created_at));

        Ok(Some(MailMessageDetailResponse {
            message,
            attachments,
            audit_trail,
        }))
    }

    async fn update_message(
        &self,
        message_id: Uuid,
        patch: &UpdateMailMessageRequest,
        actor: &str,
    ) -> Result<Option<MailMessageRecord>, ApiError> {
        let mut st = self.inner.lock().await;
        let Some(msg) = st.messages.get_mut(&message_id) else {
            return Ok(None);
        };
        if let Some(r) = patch.is_read {
            msg.is_read = r;
        }
        if let Some(s) = patch.is_starred {
            msg.is_starred = s;
        }
        if let Some(f) = patch.folder {
            msg.folder = f;
        }
        msg.updated_at = Utc::now();
        let updated = msg.clone();

        st.push_audit(AppendAuditInput {
            message_id: Some(message_id),
            svix_id: None,
            actor: actor.to_string(),
            event_state: AuditEventState::Updated,
            reason_code: None,
            details_json: serde_json::json!({
                "folder": updated.folder.as_str(),
                "is_read": updated.is_read,
                "is_starred": updated.is_starred,
            }),
        });

        Ok(Some(updated))
    }

    async fn create_draft(&self, input: CreateDraftInput) -> Result<MailMessageRecord, ApiError> {
        let mut st = self.inner.lock().await;
        let now = Utc::now();
        let message_id = Uuid::new_v4();
        let mut att_records = Vec::with_capacity(input.attachments.len());
        for att in input.attachments {
            att_records.push(MailAttachmentRecord {
                attachment_id: Uuid::new_v4(),
                message_id,
                direction: MailDirection::Outbound,
                filename: att.filename,
                content_type: att.content_type,
                size_bytes: att.size_bytes,
                provider_attachment_id: None,
                content_base64: att.content_base64,
                created_at: now,
            });
        }

        let record = MailMessageRecord {
            message_id,
            direction: MailDirection::Outbound,
            folder: MailFolder::Drafts,
            status: MailStatus::Draft,
            is_read: true,
            is_starred: false,
            from_address: input.from_address,
            to_addresses: input.to_addresses,
            cc_addresses: input.cc_addresses,
            bcc_addresses: input.bcc_addresses,
            reply_to_address: None,
            subject: input.subject,
            body_text: input.body_text,
            body_html: None,
            provider_email_id: None,
            rfc_message_id: None,
            in_reply_to: input.in_reply_to,
            thread_key: input.thread_key,
            approved_by: None,
            approved_at: None,
            approval_hash: None,
            provider_send_id: None,
            attachment_count: att_records.len(),
            created_at: now,
            updated_at: now,
        };
        let att_count = att_records.len();
        st.messages.insert(message_id, record.clone());
        if !att_records.is_empty() {
            st.attachments.insert(message_id, att_records);
        }

        st.push_audit(AppendAuditInput {
            message_id: Some(message_id),
            svix_id: None,
            actor: input.actor,
            event_state: AuditEventState::DraftCreated,
            reason_code: None,
            details_json: serde_json::json!({ "attachment_count": att_count }),
        });

        Ok(record)
    }

    async fn approve_message(
        &self,
        message_id: Uuid,
        actor: &str,
        approval_hash: &str,
        approval_note: Option<&str>,
    ) -> Result<Option<MailMessageRecord>, ApiError> {
        let mut st = self.inner.lock().await;
        let Some(msg) = st.messages.get_mut(&message_id) else {
            return Ok(None);
        };
        if msg.direction != MailDirection::Outbound || msg.status == MailStatus::Sent {
            return Ok(None);
        }
        let now = Utc::now();
        msg.status = MailStatus::Approved;
        msg.approved_by = Some(actor.to_string());
        msg.approved_at = Some(now);
        msg.approval_hash = Some(approval_hash.to_string());
        msg.updated_at = now;
        let updated = msg.clone();

        st.push_audit(AppendAuditInput {
            message_id: Some(message_id),
            svix_id: None,
            actor: actor.to_string(),
            event_state: AuditEventState::Approved,
            reason_code: None,
            details_json: serde_json::json!({
                "approval_hash_prefix": &approval_hash[..approval_hash.len().min(12)],
                "has_note": approval_note.is_some_and(|s| !s.trim().is_empty()),
            }),
        });

        Ok(Some(updated))
    }

    async fn claim_message_for_send(
        &self,
        message_id: Uuid,
    ) -> Result<Option<MailMessageRecord>, ApiError> {
        let mut st = self.inner.lock().await;
        let Some(msg) = st.messages.get_mut(&message_id) else {
            return Ok(None);
        };
        if msg.direction != MailDirection::Outbound || msg.status != MailStatus::Approved {
            return Ok(None);
        }
        msg.status = MailStatus::Sent;
        msg.folder = MailFolder::Sent;
        msg.updated_at = Utc::now();
        Ok(Some(msg.clone()))
    }

    async fn mark_message_sent(
        &self,
        message_id: Uuid,
        provider_send_id: &str,
        mode: &str,
        actor: &str,
    ) -> Result<Option<MailMessageRecord>, ApiError> {
        let mut st = self.inner.lock().await;
        let Some(msg) = st.messages.get_mut(&message_id) else {
            return Ok(None);
        };
        msg.status = MailStatus::Sent;
        msg.folder = MailFolder::Sent;
        msg.provider_send_id = Some(provider_send_id.to_string());
        msg.updated_at = Utc::now();
        let updated = msg.clone();

        st.push_audit(AppendAuditInput {
            message_id: Some(message_id),
            svix_id: None,
            actor: actor.to_string(),
            event_state: AuditEventState::Sent,
            reason_code: None,
            details_json: serde_json::json!({
                "mode": mode,
                "provider_send_id": provider_send_id,
            }),
        });

        Ok(Some(updated))
    }

    async fn mark_message_failed(
        &self,
        message_id: Uuid,
        reason_code: &str,
        actor: &str,
    ) -> Result<Option<MailMessageRecord>, ApiError> {
        let mut st = self.inner.lock().await;
        let Some(msg) = st.messages.get_mut(&message_id) else {
            return Ok(None);
        };
        if msg.direction != MailDirection::Outbound || msg.provider_send_id.is_some() {
            return Ok(None);
        }
        msg.status = MailStatus::Approved;
        msg.folder = MailFolder::Drafts;
        msg.updated_at = Utc::now();
        let updated = msg.clone();

        st.push_audit(AppendAuditInput {
            message_id: Some(message_id),
            svix_id: None,
            actor: actor.to_string(),
            event_state: AuditEventState::Failed,
            reason_code: Some(reason_code.to_string()),
            details_json: serde_json::json!({}),
        });

        Ok(Some(updated))
    }

    async fn list_audit(&self, limit: i64) -> Result<Vec<MailAuditEntry>, ApiError> {
        let st = self.inner.lock().await;
        let take = limit.clamp(1, 200) as usize;
        let mut entries = st.audit.clone();
        entries.sort_by_key(|a| std::cmp::Reverse(a.created_at));
        entries.truncate(take);
        Ok(entries)
    }

    async fn compute_counts(&self) -> Result<MailflowCounts, ApiError> {
        let st = self.inner.lock().await;
        Ok(st.counts())
    }
}
