/*
[PT-BR]: Implementação PostgreSQL (sqlx) do WhatsAppStore com idempotência real por wamid/event_key/draft_id e trilha de auditoria.
[EN-GB]: PostgreSQL (sqlx) implementation of WhatsAppStore with strict wamid/event_key/draft_id idempotency and audit trail.
[AI-CTX]:
@llm-context: PostgreSQL persistence at backend/src/whatsapp/postgres.rs.
@llm-invariant: Uses ON CONFLICT DO NOTHING and monotonic status checks for safe idempotent webhook and outbox processing.
@llm-security: Parameterized SQL queries only; zero raw PII in logs.
*/

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use serde_json::Value;
use sqlx::{PgPool, Row};
use uuid::Uuid;

use crate::error::ApiError;
use crate::whatsapp::models::{
    DraftStatus, MessageDirection, MessageStatus, OptInStatus, OutboxPayloadKind, OutboxStatus,
    ParsedInboundMessage, ParsedStatusUpdate, WhatsAppAiDraft, WhatsAppAuditEntry,
    WhatsAppConversation, WhatsAppMessage, WhatsAppOutboxItem,
};
use crate::whatsapp::security::{hash_wa_id, mask_wa_id};
use crate::whatsapp::store::{
    CreateDraftInput, EnqueueOutboxInput, IngestMessageOutcome, WhatsAppStore,
};

#[derive(Clone)]
pub struct PgWhatsAppStore {
    pool: PgPool,
}

impl PgWhatsAppStore {
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }
}

fn map_conversation(row: &sqlx::postgres::PgRow) -> WhatsAppConversation {
    WhatsAppConversation {
        conversation_id: row.get("conversation_id"),
        wa_id_hash: row.get("wa_id_hash"),
        wa_id_masked: row.get("wa_id_masked"),
        wa_id_target: row.get("wa_id_target"),
        phone_number_id: row.get("phone_number_id"),
        waba_id: row.get("waba_id"),
        opt_in_status: OptInStatus::parse(row.get::<String, _>("opt_in_status").as_str()),
        human_handoff: row.get("human_handoff"),
        last_inbound_at: row.get("last_inbound_at"),
        created_at: row.get("created_at"),
        updated_at: row.get("updated_at"),
    }
}

fn map_message(row: &sqlx::postgres::PgRow) -> WhatsAppMessage {
    WhatsAppMessage {
        message_id: row.get("message_id"),
        conversation_id: row.get("conversation_id"),
        wamid: row.get("wamid"),
        direction: MessageDirection::parse(row.get::<String, _>("direction").as_str()),
        message_type: row.get("message_type"),
        body_text: row.get("body_text"),
        metadata_json: row.get("metadata_json"),
        status: MessageStatus::parse(row.get::<String, _>("status").as_str())
            .unwrap_or(MessageStatus::Received),
        provider_timestamp: row.get("provider_timestamp"),
        created_at: row.get("created_at"),
    }
}

fn map_draft(row: &sqlx::postgres::PgRow) -> WhatsAppAiDraft {
    WhatsAppAiDraft {
        draft_id: row.get("draft_id"),
        conversation_id: row.get("conversation_id"),
        trigger_message_id: row.get("trigger_message_id"),
        intent: row.get("intent"),
        handoff_recommended: row.get("handoff_recommended"),
        draft_text: row.get("draft_text"),
        status: DraftStatus::parse(row.get::<String, _>("status").as_str()),
        reviewed_by: row.get("reviewed_by"),
        reviewed_at: row.get("reviewed_at"),
        created_at: row.get("created_at"),
        updated_at: row.get("updated_at"),
    }
}

fn map_outbox(row: &sqlx::postgres::PgRow) -> WhatsAppOutboxItem {
    WhatsAppOutboxItem {
        outbox_id: row.get("outbox_id"),
        conversation_id: row.get("conversation_id"),
        draft_id: row.get("draft_id"),
        payload_kind: OutboxPayloadKind::parse(row.get::<String, _>("payload_kind").as_str()),
        template_name: row.get("template_name"),
        payload_json: row.get("payload_json"),
        status: OutboxStatus::parse(row.get::<String, _>("status").as_str()),
        attempts: row.get("attempts"),
        max_attempts: row.get("max_attempts"),
        last_error_code: row.get("last_error_code"),
        last_error_class: row.get("last_error_class"),
        provider_message_id: row.get("provider_message_id"),
        created_at: row.get("created_at"),
        updated_at: row.get("updated_at"),
    }
}

#[async_trait]
impl WhatsAppStore for PgWhatsAppStore {
    async fn ingest_inbound_message(
        &self,
        parsed: &ParsedInboundMessage,
    ) -> Result<IngestMessageOutcome, ApiError> {
        let mut tx = self.pool.begin().await?;

        let existing_msg = sqlx::query("SELECT * FROM whatsapp_messages WHERE wamid = $1")
            .bind(&parsed.wamid)
            .fetch_optional(&mut *tx)
            .await?;

        if let Some(msg_row) = existing_msg {
            let message = map_message(&msg_row);
            let conv_row =
                sqlx::query("SELECT * FROM whatsapp_conversations WHERE conversation_id = $1")
                    .bind(message.conversation_id)
                    .fetch_one(&mut *tx)
                    .await?;
            tx.commit().await?;
            return Ok(IngestMessageOutcome {
                conversation: map_conversation(&conv_row),
                message,
                is_duplicate: true,
            });
        }

        let wa_hash = hash_wa_id(&parsed.from_wa_id);
        let wa_masked = mask_wa_id(&parsed.from_wa_id);
        let new_conv_id = Uuid::new_v4();
        let now = Utc::now();

        let conv_row = sqlx::query(
            r#"
            INSERT INTO whatsapp_conversations (
                conversation_id, wa_id_hash, wa_id_masked, wa_id_target,
                phone_number_id, waba_id, opt_in_status, human_handoff,
                last_inbound_at, created_at, updated_at
            )
            VALUES ($1, $2, $3, $4, $5, $6, 'unknown', FALSE, $7, $8, $8)
            ON CONFLICT (wa_id_hash) DO UPDATE SET
                last_inbound_at = GREATEST(COALESCE(whatsapp_conversations.last_inbound_at, EXCLUDED.last_inbound_at), EXCLUDED.last_inbound_at),
                updated_at = EXCLUDED.updated_at
            RETURNING *
            "#,
        )
        .bind(new_conv_id)
        .bind(&wa_hash)
        .bind(&wa_masked)
        .bind(&parsed.from_wa_id)
        .bind(&parsed.phone_number_id)
        .bind(&parsed.waba_id)
        .bind(parsed.provider_timestamp)
        .bind(now)
        .fetch_one(&mut *tx)
        .await?;
        let conversation = map_conversation(&conv_row);

        let new_msg_id = Uuid::new_v4();
        let inserted = sqlx::query(
            r#"
            INSERT INTO whatsapp_messages (
                message_id, conversation_id, wamid, direction, message_type,
                body_text, metadata_json, status, provider_timestamp, created_at
            )
            VALUES ($1, $2, $3, 'inbound', $4, $5, $6, 'received', $7, $8)
            ON CONFLICT (wamid) DO NOTHING
            RETURNING *
            "#,
        )
        .bind(new_msg_id)
        .bind(conversation.conversation_id)
        .bind(&parsed.wamid)
        .bind(&parsed.message_type)
        .bind(&parsed.body_text)
        .bind(&parsed.metadata_json)
        .bind(parsed.provider_timestamp)
        .bind(now)
        .fetch_optional(&mut *tx)
        .await?;

        let (message, is_duplicate) = match inserted {
            Some(row) => {
                sqlx::query(
                    r#"
                    INSERT INTO whatsapp_webhook_events (event_id, event_key, event_kind, wamid, received_at)
                    VALUES ($1, $2, 'message', $3, $4)
                    ON CONFLICT (event_key) DO NOTHING
                    "#,
                )
                .bind(Uuid::new_v4())
                .bind(format!("msg:{}", parsed.wamid))
                .bind(&parsed.wamid)
                .bind(now)
                .execute(&mut *tx)
                .await?;
                (map_message(&row), false)
            }
            None => {
                let row = sqlx::query("SELECT * FROM whatsapp_messages WHERE wamid = $1")
                    .bind(&parsed.wamid)
                    .fetch_one(&mut *tx)
                    .await?;
                (map_message(&row), true)
            }
        };

        tx.commit().await?;
        Ok(IngestMessageOutcome {
            conversation,
            message,
            is_duplicate,
        })
    }

    async fn apply_status_update(&self, update: &ParsedStatusUpdate) -> Result<bool, ApiError> {
        let mut tx = self.pool.begin().await?;
        let event_key = format!(
            "status:{}:{}:{}",
            update.wamid,
            update.status.as_str(),
            update.provider_timestamp.timestamp()
        );
        let res = sqlx::query(
            r#"
            INSERT INTO whatsapp_webhook_events (event_id, event_key, event_kind, wamid, status_value, received_at)
            VALUES ($1, $2, 'status', $3, $4, NOW())
            ON CONFLICT (event_key) DO NOTHING
            "#,
        )
        .bind(Uuid::new_v4())
        .bind(&event_key)
        .bind(&update.wamid)
        .bind(update.status.as_str())
        .execute(&mut *tx)
        .await?;
        if res.rows_affected() == 0 {
            tx.commit().await?;
            return Ok(false);
        }

        let row = sqlx::query("SELECT status FROM whatsapp_messages WHERE wamid = $1 FOR UPDATE")
            .bind(&update.wamid)
            .fetch_optional(&mut *tx)
            .await?;
        let Some(row) = row else {
            tx.commit().await?;
            return Ok(false);
        };
        let current = MessageStatus::parse(row.get::<String, _>("status").as_str())
            .unwrap_or(MessageStatus::Received);
        if !current.can_transition_to(update.status) {
            tx.commit().await?;
            return Ok(false);
        }

        sqlx::query("UPDATE whatsapp_messages SET status = $1 WHERE wamid = $2")
            .bind(update.status.as_str())
            .bind(&update.wamid)
            .execute(&mut *tx)
            .await?;
        tx.commit().await?;
        Ok(true)
    }

    async fn set_conversation_opt_in(
        &self,
        conversation_id: Uuid,
        opt_in_status: OptInStatus,
    ) -> Result<WhatsAppConversation, ApiError> {
        let row = sqlx::query(
            r#"
            UPDATE whatsapp_conversations
            SET opt_in_status = $1, updated_at = NOW()
            WHERE conversation_id = $2
            RETURNING *
            "#,
        )
        .bind(opt_in_status.as_str())
        .bind(conversation_id)
        .fetch_optional(&self.pool)
        .await?
        .ok_or_else(|| ApiError::NotFound("whatsapp conversation not found".to_string()))?;
        Ok(map_conversation(&row))
    }

    async fn set_conversation_handoff(
        &self,
        conversation_id: Uuid,
        handoff: bool,
    ) -> Result<WhatsAppConversation, ApiError> {
        let row = sqlx::query(
            r#"
            UPDATE whatsapp_conversations
            SET human_handoff = $1, updated_at = NOW()
            WHERE conversation_id = $2
            RETURNING *
            "#,
        )
        .bind(handoff)
        .bind(conversation_id)
        .fetch_optional(&self.pool)
        .await?
        .ok_or_else(|| ApiError::NotFound("whatsapp conversation not found".to_string()))?;
        Ok(map_conversation(&row))
    }

    async fn create_draft_if_absent(
        &self,
        input: CreateDraftInput,
    ) -> Result<(WhatsAppAiDraft, bool), ApiError> {
        let draft_id = Uuid::new_v4();
        let inserted = sqlx::query(
            r#"
            INSERT INTO whatsapp_ai_drafts (
                draft_id, conversation_id, trigger_message_id, intent,
                handoff_recommended, draft_text, status, created_at, updated_at
            )
            VALUES ($1, $2, $3, $4, $5, $6, 'pending_approval', NOW(), NOW())
            ON CONFLICT (trigger_message_id) DO NOTHING
            RETURNING *
            "#,
        )
        .bind(draft_id)
        .bind(input.conversation_id)
        .bind(input.trigger_message_id)
        .bind(&input.intent)
        .bind(input.handoff_recommended)
        .bind(&input.draft_text)
        .fetch_optional(&self.pool)
        .await?;

        if let Some(row) = inserted {
            return Ok((map_draft(&row), true));
        }

        let existing =
            sqlx::query("SELECT * FROM whatsapp_ai_drafts WHERE trigger_message_id = $1")
                .bind(input.trigger_message_id)
                .fetch_one(&self.pool)
                .await?;
        Ok((map_draft(&existing), false))
    }

    async fn list_conversations(&self) -> Result<Vec<WhatsAppConversation>, ApiError> {
        let rows = sqlx::query("SELECT * FROM whatsapp_conversations ORDER BY updated_at DESC")
            .fetch_all(&self.pool)
            .await?;
        Ok(rows.iter().map(map_conversation).collect())
    }

    async fn get_conversation(
        &self,
        conversation_id: Uuid,
    ) -> Result<Option<WhatsAppConversation>, ApiError> {
        let row = sqlx::query("SELECT * FROM whatsapp_conversations WHERE conversation_id = $1")
            .bind(conversation_id)
            .fetch_optional(&self.pool)
            .await?;
        Ok(row.as_ref().map(map_conversation))
    }

    async fn list_messages(&self, conversation_id: Uuid) -> Result<Vec<WhatsAppMessage>, ApiError> {
        let rows = sqlx::query(
            "SELECT * FROM whatsapp_messages WHERE conversation_id = $1 ORDER BY created_at ASC",
        )
        .bind(conversation_id)
        .fetch_all(&self.pool)
        .await?;
        Ok(rows.iter().map(map_message).collect())
    }

    async fn list_drafts(&self, conversation_id: Uuid) -> Result<Vec<WhatsAppAiDraft>, ApiError> {
        let rows = sqlx::query(
            "SELECT * FROM whatsapp_ai_drafts WHERE conversation_id = $1 ORDER BY created_at DESC",
        )
        .bind(conversation_id)
        .fetch_all(&self.pool)
        .await?;
        Ok(rows.iter().map(map_draft).collect())
    }

    async fn get_draft(&self, draft_id: Uuid) -> Result<Option<WhatsAppAiDraft>, ApiError> {
        let row = sqlx::query("SELECT * FROM whatsapp_ai_drafts WHERE draft_id = $1")
            .bind(draft_id)
            .fetch_optional(&self.pool)
            .await?;
        Ok(row.as_ref().map(map_draft))
    }

    async fn decide_draft(
        &self,
        draft_id: Uuid,
        status: DraftStatus,
        edited_text: Option<String>,
        actor: &str,
    ) -> Result<WhatsAppAiDraft, ApiError> {
        let mut tx = self.pool.begin().await?;
        let existing_row =
            sqlx::query("SELECT * FROM whatsapp_ai_drafts WHERE draft_id = $1 FOR UPDATE")
                .bind(draft_id)
                .fetch_optional(&mut *tx)
                .await?
                .ok_or_else(|| ApiError::NotFound("whatsapp ai draft not found".to_string()))?;
        let existing = map_draft(&existing_row);
        if existing.status != DraftStatus::PendingApproval {
            return Err(ApiError::Conflict(
                "draft has already been decided".to_string(),
            ));
        }
        let next_text = match edited_text {
            Some(t) => {
                let trimmed = t.trim();
                if trimmed.is_empty() {
                    return Err(ApiError::BadRequest(
                        "edited_text must not be empty".to_string(),
                    ));
                }
                trimmed.to_string()
            }
            None => existing.draft_text,
        };
        let row = sqlx::query(
            r#"
            UPDATE whatsapp_ai_drafts
            SET status = $1, draft_text = $2, reviewed_by = $3, reviewed_at = NOW(), updated_at = NOW()
            WHERE draft_id = $4 AND status = 'pending_approval'
            RETURNING *
            "#,
        )
        .bind(status.as_str())
        .bind(&next_text)
        .bind(actor)
        .bind(draft_id)
        .fetch_one(&mut *tx)
        .await?;
        let updated = map_draft(&row);
        tx.commit().await?;
        Ok(updated)
    }

    async fn enqueue_outbox_idempotent(
        &self,
        input: EnqueueOutboxInput,
    ) -> Result<(WhatsAppOutboxItem, bool), ApiError> {
        let outbox_id = Uuid::new_v4();
        let inserted = sqlx::query(
            r#"
            INSERT INTO whatsapp_outbox (
                outbox_id, conversation_id, draft_id, payload_kind, template_name,
                payload_json, status, attempts, max_attempts, created_at, updated_at
            )
            VALUES ($1, $2, $3, $4, $5, $6, 'queued', 0, $7, NOW(), NOW())
            ON CONFLICT (draft_id) DO NOTHING
            RETURNING *
            "#,
        )
        .bind(outbox_id)
        .bind(input.conversation_id)
        .bind(input.draft_id)
        .bind(input.payload_kind.as_str())
        .bind(&input.template_name)
        .bind(&input.payload_json)
        .bind(input.max_attempts.clamp(1, 10))
        .fetch_optional(&self.pool)
        .await?;

        if let Some(row) = inserted {
            return Ok((map_outbox(&row), true));
        }
        let existing = sqlx::query("SELECT * FROM whatsapp_outbox WHERE draft_id = $1")
            .bind(input.draft_id)
            .fetch_one(&self.pool)
            .await?;
        Ok((map_outbox(&existing), false))
    }

    async fn list_outbox_for_conversation(
        &self,
        conversation_id: Uuid,
    ) -> Result<Vec<WhatsAppOutboxItem>, ApiError> {
        let rows = sqlx::query(
            "SELECT * FROM whatsapp_outbox WHERE conversation_id = $1 ORDER BY created_at ASC",
        )
        .bind(conversation_id)
        .fetch_all(&self.pool)
        .await?;
        Ok(rows.iter().map(map_outbox).collect())
    }

    async fn list_retryable_outbox(&self) -> Result<Vec<WhatsAppOutboxItem>, ApiError> {
        let rows = sqlx::query(
            r#"
            SELECT * FROM whatsapp_outbox
            WHERE status IN ('queued', 'failed') AND attempts < max_attempts
            ORDER BY created_at ASC
            LIMIT 100
            "#,
        )
        .fetch_all(&self.pool)
        .await?;
        Ok(rows.iter().map(map_outbox).collect())
    }

    async fn mark_outbox_sent_mock(
        &self,
        outbox_id: Uuid,
        provider_message_id: &str,
    ) -> Result<WhatsAppOutboxItem, ApiError> {
        let row = sqlx::query(
            r#"
            UPDATE whatsapp_outbox
            SET attempts = attempts + 1, status = 'sent_mock', provider_message_id = $1,
                last_error_code = NULL, last_error_class = NULL, updated_at = NOW()
            WHERE outbox_id = $2
            RETURNING *
            "#,
        )
        .bind(provider_message_id)
        .bind(outbox_id)
        .fetch_optional(&self.pool)
        .await?
        .ok_or_else(|| ApiError::NotFound("outbox item not found".to_string()))?;
        Ok(map_outbox(&row))
    }

    async fn mark_outbox_failed(
        &self,
        outbox_id: Uuid,
        dead_letter: bool,
        error_code: &str,
        error_class: &str,
    ) -> Result<WhatsAppOutboxItem, ApiError> {
        let row = sqlx::query(
            r#"
            UPDATE whatsapp_outbox
            SET attempts = attempts + 1,
                status = CASE WHEN $1 OR (attempts + 1) >= max_attempts THEN 'dead_letter' ELSE 'failed' END,
                last_error_code = $2,
                last_error_class = $3,
                updated_at = NOW()
            WHERE outbox_id = $4
            RETURNING *
            "#,
        )
        .bind(dead_letter)
        .bind(error_code)
        .bind(error_class)
        .bind(outbox_id)
        .fetch_optional(&self.pool)
        .await?
        .ok_or_else(|| ApiError::NotFound("outbox item not found".to_string()))?;
        Ok(map_outbox(&row))
    }

    async fn record_outbound_message(
        &self,
        conversation_id: Uuid,
        wamid: &str,
        message_type: &str,
        body_text: &str,
        metadata_json: Value,
    ) -> Result<WhatsAppMessage, ApiError> {
        let msg_id = Uuid::new_v4();
        let now: DateTime<Utc> = Utc::now();
        let inserted = sqlx::query(
            r#"
            INSERT INTO whatsapp_messages (
                message_id, conversation_id, wamid, direction, message_type,
                body_text, metadata_json, status, provider_timestamp, created_at
            )
            VALUES ($1, $2, $3, 'outbound', $4, $5, $6, 'sent', $7, $7)
            ON CONFLICT (wamid) DO NOTHING
            RETURNING *
            "#,
        )
        .bind(msg_id)
        .bind(conversation_id)
        .bind(wamid)
        .bind(message_type)
        .bind(body_text)
        .bind(metadata_json)
        .bind(now)
        .fetch_optional(&self.pool)
        .await?;

        if let Some(row) = inserted {
            return Ok(map_message(&row));
        }
        let existing = sqlx::query("SELECT * FROM whatsapp_messages WHERE wamid = $1")
            .bind(wamid)
            .fetch_one(&self.pool)
            .await?;
        Ok(map_message(&existing))
    }

    async fn append_audit(
        &self,
        conversation_id: Option<Uuid>,
        actor: &str,
        action: &str,
        details_json: Value,
    ) -> Result<WhatsAppAuditEntry, ApiError> {
        let audit_id = Uuid::new_v4();
        let row = sqlx::query(
            r#"
            INSERT INTO whatsapp_audit_log (audit_id, conversation_id, actor, action, details_json, created_at)
            VALUES ($1, $2, $3, $4, $5, NOW())
            RETURNING *
            "#,
        )
        .bind(audit_id)
        .bind(conversation_id)
        .bind(actor)
        .bind(action)
        .bind(details_json)
        .fetch_one(&self.pool)
        .await?;
        Ok(WhatsAppAuditEntry {
            audit_id: row.get("audit_id"),
            conversation_id: row.get("conversation_id"),
            actor: row.get("actor"),
            action: row.get("action"),
            details_json: row.get("details_json"),
            created_at: row.get("created_at"),
        })
    }

    async fn list_audit(&self, conversation_id: Uuid) -> Result<Vec<WhatsAppAuditEntry>, ApiError> {
        let rows = sqlx::query(
            "SELECT * FROM whatsapp_audit_log WHERE conversation_id = $1 ORDER BY created_at DESC",
        )
        .bind(conversation_id)
        .fetch_all(&self.pool)
        .await?;
        Ok(rows
            .iter()
            .map(|row| WhatsAppAuditEntry {
                audit_id: row.get("audit_id"),
                conversation_id: row.get("conversation_id"),
                actor: row.get("actor"),
                action: row.get("action"),
                details_json: row.get("details_json"),
                created_at: row.get("created_at"),
            })
            .collect())
    }
}
