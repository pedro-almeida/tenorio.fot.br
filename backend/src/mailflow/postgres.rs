/*
[PT-BR]: Persistência PostgreSQL (sqlx) para o Mailflow/Resend com deduplicação transacional de webhooks e auditoria redatada.
[EN-GB]: PostgreSQL (sqlx) persistence for Mailflow/Resend with transactional webhook deduplication and redacted audit logging.
[AI-CTX]:
@llm-context: PostgreSQL store at backend/src/mailflow/postgres.rs backed by migration 0022_mailflow_email_inbox.sql.
@llm-invariant: Uses ON CONFLICT DO NOTHING on svix_id/event_key for race-free idempotency under retries and concurrency.
@llm-security: Parameterized SQL queries only; never inserts message bodies or secrets into mailflow_audit_log.
*/

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use sqlx::{PgPool, Row};
use uuid::Uuid;

use crate::error::ApiError;
use crate::mailflow::models::{
    AuditEventState, MailAttachmentRecord, MailAuditEntry, MailDirection, MailFolder,
    MailListQuery, MailMessageDetailResponse, MailMessageRecord, MailStatus, MailflowCounts,
    ParsedInboundEmail, UpdateMailMessageRequest,
};
use crate::mailflow::store::{
    AppendAuditInput, CreateDraftInput, IngestWebhookResult, MailflowStore,
};

#[derive(Clone)]
pub struct PgMailflowStore {
    pool: PgPool,
}

impl PgMailflowStore {
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }
}

fn decode_string_vec(val: serde_json::Value) -> Vec<String> {
    val.as_array()
        .map(|items| {
            items
                .iter()
                .filter_map(|v| v.as_str().map(str::to_string))
                .collect()
        })
        .unwrap_or_default()
}

fn decode_message_row(row: &sqlx::postgres::PgRow) -> Result<MailMessageRecord, sqlx::Error> {
    Ok(MailMessageRecord {
        message_id: row.try_get("message_id")?,
        direction: MailDirection::from_db(row.try_get::<String, _>("direction")?.as_str()),
        folder: MailFolder::from_db(row.try_get::<String, _>("folder")?.as_str()),
        status: MailStatus::from_db(row.try_get::<String, _>("status")?.as_str()),
        is_read: row.try_get("is_read")?,
        is_starred: row.try_get("is_starred")?,
        from_address: row.try_get("from_address")?,
        to_addresses: decode_string_vec(row.try_get("to_addresses")?),
        cc_addresses: decode_string_vec(row.try_get("cc_addresses")?),
        bcc_addresses: decode_string_vec(row.try_get("bcc_addresses")?),
        reply_to_address: row.try_get("reply_to_address")?,
        subject: row.try_get("subject")?,
        body_text: row.try_get("body_text")?,
        body_html: row.try_get("body_html")?,
        provider_email_id: row.try_get("provider_email_id")?,
        rfc_message_id: row.try_get("rfc_message_id")?,
        in_reply_to: row.try_get("in_reply_to")?,
        thread_key: row.try_get("thread_key")?,
        approved_by: row.try_get("approved_by")?,
        approved_at: row.try_get("approved_at")?,
        approval_hash: row.try_get("approval_hash")?,
        provider_send_id: row.try_get("provider_send_id")?,
        attachment_count: row
            .try_get::<i64, _>("attachment_count")
            .unwrap_or(0)
            .max(0) as usize,
        created_at: row.try_get("created_at")?,
        updated_at: row.try_get("updated_at")?,
    })
}

fn decode_audit_row(row: &sqlx::postgres::PgRow) -> Result<MailAuditEntry, sqlx::Error> {
    Ok(MailAuditEntry {
        audit_id: row.try_get("audit_id")?,
        message_id: row.try_get("message_id")?,
        svix_id: row.try_get("svix_id")?,
        actor: row.try_get("actor")?,
        event_state: AuditEventState::from_db(row.try_get::<String, _>("event_state")?.as_str()),
        reason_code: row.try_get("reason_code")?,
        details_json: row.try_get("details_json")?,
        created_at: row.try_get("created_at")?,
    })
}

#[async_trait]
impl MailflowStore for PgMailflowStore {
    async fn ingest_webhook_event(
        &self,
        svix_id: &str,
        event_key: &str,
        event_type: &str,
        inbound: Option<&ParsedInboundEmail>,
    ) -> Result<IngestWebhookResult, ApiError> {
        let mut tx = self.pool.begin().await?;

        let inserted = sqlx::query(
            r#"
            INSERT INTO mailflow_webhook_events (event_id, svix_id, event_key, event_type, provider_email_id, outcome)
            VALUES ($1, $2, $3, $4, $5, 'received')
            ON CONFLICT DO NOTHING
            RETURNING event_id
            "#,
        )
        .bind(Uuid::new_v4())
        .bind(svix_id)
        .bind(event_key)
        .bind(event_type)
        .bind(inbound.and_then(|e| e.provider_email_id.as_deref()))
        .fetch_optional(&mut *tx)
        .await?;

        if inserted.is_none() {
            sqlx::query(
                r#"
                INSERT INTO mailflow_audit_log (audit_id, svix_id, actor, event_state, reason_code, details_json)
                VALUES ($1, $2, 'resend_webhook', 'duplicate', 'duplicate_webhook_event', $3)
                "#,
            )
            .bind(Uuid::new_v4())
            .bind(svix_id)
            .bind(serde_json::json!({ "event_type": event_type }))
            .execute(&mut *tx)
            .await?;
            tx.commit().await?;
            return Ok(IngestWebhookResult {
                is_duplicate: true,
                message_id: None,
            });
        }

        sqlx::query(
            r#"
            INSERT INTO mailflow_audit_log (audit_id, svix_id, actor, event_state, details_json)
            VALUES ($1, $2, 'resend_webhook', 'received', $3)
            "#,
        )
        .bind(Uuid::new_v4())
        .bind(svix_id)
        .bind(serde_json::json!({ "event_type": event_type }))
        .execute(&mut *tx)
        .await?;

        let Some(email) = inbound else {
            sqlx::query(
                "UPDATE mailflow_webhook_events SET outcome = 'processed' WHERE svix_id = $1",
            )
            .bind(svix_id)
            .execute(&mut *tx)
            .await?;
            sqlx::query(
                r#"
                INSERT INTO mailflow_audit_log (audit_id, svix_id, actor, event_state, reason_code, details_json)
                VALUES ($1, $2, 'resend_webhook', 'processed', 'non_inbound_event_ignored', $3)
                "#,
            )
            .bind(Uuid::new_v4())
            .bind(svix_id)
            .bind(serde_json::json!({ "event_type": event_type }))
            .execute(&mut *tx)
            .await?;
            tx.commit().await?;
            return Ok(IngestWebhookResult {
                is_duplicate: false,
                message_id: None,
            });
        };

        let message_id = Uuid::new_v4();
        let thread_key = email
            .rfc_message_id
            .clone()
            .or_else(|| email.provider_email_id.clone())
            .unwrap_or_else(|| message_id.to_string());

        let msg_inserted = sqlx::query(
            r#"
            INSERT INTO mailflow_messages (
                message_id, direction, folder, status, is_read, is_starred,
                from_address, to_addresses, cc_addresses, bcc_addresses, reply_to_address,
                subject, body_text, body_html, provider_email_id, rfc_message_id, thread_key,
                created_at, updated_at
            )
            VALUES ($1, 'inbound', 'inbox', 'processed', FALSE, FALSE,
                    $2, $3, $4, $5, $6,
                    $7, $8, $9, $10, $11, $12,
                    $13, NOW())
            ON CONFLICT (provider_email_id) WHERE provider_email_id IS NOT NULL DO NOTHING
            RETURNING message_id
            "#,
        )
        .bind(message_id)
        .bind(&email.from_address)
        .bind(serde_json::json!(email.to_addresses))
        .bind(serde_json::json!(email.cc_addresses))
        .bind(serde_json::json!(email.bcc_addresses))
        .bind(&email.reply_to_address)
        .bind(&email.subject)
        .bind(&email.body_text)
        .bind(&email.body_html)
        .bind(&email.provider_email_id)
        .bind(&email.rfc_message_id)
        .bind(&thread_key)
        .bind(email.received_at)
        .fetch_optional(&mut *tx)
        .await?;

        if msg_inserted.is_none() {
            sqlx::query(
                "UPDATE mailflow_webhook_events SET outcome = 'duplicate' WHERE svix_id = $1",
            )
            .bind(svix_id)
            .execute(&mut *tx)
            .await?;
            sqlx::query(
                r#"
                INSERT INTO mailflow_audit_log (audit_id, svix_id, actor, event_state, reason_code, details_json)
                VALUES ($1, $2, 'resend_webhook', 'duplicate', 'duplicate_provider_email_id', $3)
                "#,
            )
            .bind(Uuid::new_v4())
            .bind(svix_id)
            .bind(serde_json::json!({ "event_type": event_type }))
            .execute(&mut *tx)
            .await?;
            tx.commit().await?;
            return Ok(IngestWebhookResult {
                is_duplicate: true,
                message_id: None,
            });
        }

        for att in &email.attachments {
            sqlx::query(
                r#"
                INSERT INTO mailflow_attachments (
                    attachment_id, message_id, direction, filename, content_type,
                    size_bytes, provider_attachment_id, content_base64
                )
                VALUES ($1, $2, 'inbound', $3, $4, $5, $6, $7)
                "#,
            )
            .bind(Uuid::new_v4())
            .bind(message_id)
            .bind(&att.filename)
            .bind(&att.content_type)
            .bind(att.size_bytes)
            .bind(&att.provider_attachment_id)
            .bind(&att.content_base64)
            .execute(&mut *tx)
            .await?;
        }

        sqlx::query("UPDATE mailflow_webhook_events SET outcome = 'processed' WHERE svix_id = $1")
            .bind(svix_id)
            .execute(&mut *tx)
            .await?;
        sqlx::query(
            r#"
            INSERT INTO mailflow_audit_log (audit_id, message_id, svix_id, actor, event_state, details_json)
            VALUES ($1, $2, $3, 'resend_webhook', 'processed', $4)
            "#,
        )
        .bind(Uuid::new_v4())
        .bind(message_id)
        .bind(svix_id)
        .bind(serde_json::json!({
            "event_type": event_type,
            "attachment_count": email.attachments.len(),
        }))
        .execute(&mut *tx)
        .await?;

        tx.commit().await?;
        Ok(IngestWebhookResult {
            is_duplicate: false,
            message_id: Some(message_id),
        })
    }

    async fn append_audit(&self, input: AppendAuditInput) -> Result<MailAuditEntry, ApiError> {
        let audit_id = Uuid::new_v4();
        let created_at = Utc::now();
        sqlx::query(
            r#"
            INSERT INTO mailflow_audit_log (audit_id, message_id, svix_id, actor, event_state, reason_code, details_json, created_at)
            VALUES ($1, $2, $3, $4, $5, $6, $7, $8)
            "#,
        )
        .bind(audit_id)
        .bind(input.message_id)
        .bind(&input.svix_id)
        .bind(&input.actor)
        .bind(input.event_state.as_str())
        .bind(&input.reason_code)
        .bind(&input.details_json)
        .bind(created_at)
        .execute(&self.pool)
        .await?;

        Ok(MailAuditEntry {
            audit_id,
            message_id: input.message_id,
            svix_id: input.svix_id,
            actor: input.actor,
            event_state: input.event_state,
            reason_code: input.reason_code,
            details_json: input.details_json,
            created_at,
        })
    }

    async fn list_messages(
        &self,
        query: &MailListQuery,
    ) -> Result<(Vec<MailMessageRecord>, MailflowCounts), ApiError> {
        let counts = self.compute_counts().await?;
        let limit = query.limit.unwrap_or(50).clamp(1, 200);
        let folder = query
            .folder
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty() && *s != "all")
            .map(|s| MailFolder::from_db(s).as_str().to_string());
        let search_pattern = query
            .q
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(|s| format!("%{s}%"));

        let rows = sqlx::query(
            r#"
            SELECT m.*,
                   (SELECT COUNT(*) FROM mailflow_attachments a WHERE a.message_id = m.message_id) AS attachment_count
            FROM mailflow_messages m
            WHERE ($1::TEXT IS NULL OR m.folder = $1)
              AND ($2::BOOL IS NOT TRUE OR (m.is_read = FALSE AND m.folder <> 'trash'))
              AND ($3::BOOL IS NOT TRUE OR (m.is_starred = TRUE AND m.folder <> 'trash'))
              AND ($4::TEXT IS NULL OR m.subject ILIKE $4 OR m.from_address ILIKE $4 OR m.body_text ILIKE $4)
            ORDER BY m.created_at DESC
            LIMIT $5
            "#,
        )
        .bind(folder)
        .bind(query.unread)
        .bind(query.starred)
        .bind(search_pattern)
        .bind(limit)
        .fetch_all(&self.pool)
        .await?;

        let mut messages = Vec::with_capacity(rows.len());
        for row in &rows {
            messages.push(decode_message_row(row)?);
        }
        Ok((messages, counts))
    }

    async fn get_message_detail(
        &self,
        message_id: Uuid,
    ) -> Result<Option<MailMessageDetailResponse>, ApiError> {
        let row = sqlx::query(
            r#"
            SELECT m.*,
                   (SELECT COUNT(*) FROM mailflow_attachments a WHERE a.message_id = m.message_id) AS attachment_count
            FROM mailflow_messages m
            WHERE m.message_id = $1
            "#,
        )
        .bind(message_id)
        .fetch_optional(&self.pool)
        .await?;

        let Some(row) = row else {
            return Ok(None);
        };
        let message = decode_message_row(&row)?;

        let att_rows = sqlx::query(
            r#"
            SELECT attachment_id, message_id, direction, filename, content_type,
                   size_bytes, provider_attachment_id, content_base64, created_at
            FROM mailflow_attachments
            WHERE message_id = $1
            ORDER BY created_at ASC
            "#,
        )
        .bind(message_id)
        .fetch_all(&self.pool)
        .await?;

        let mut attachments = Vec::with_capacity(att_rows.len());
        for r in &att_rows {
            let created_at: DateTime<Utc> = r.try_get("created_at")?;
            attachments.push(MailAttachmentRecord {
                attachment_id: r.try_get("attachment_id")?,
                message_id: r.try_get("message_id")?,
                direction: MailDirection::from_db(r.try_get::<String, _>("direction")?.as_str()),
                filename: r.try_get("filename")?,
                content_type: r.try_get("content_type")?,
                size_bytes: r.try_get("size_bytes")?,
                provider_attachment_id: r.try_get("provider_attachment_id")?,
                content_base64: r.try_get("content_base64")?,
                created_at,
            });
        }

        let audit_rows = sqlx::query(
            r#"
            SELECT audit_id, message_id, svix_id, actor, event_state, reason_code, details_json, created_at
            FROM mailflow_audit_log
            WHERE message_id = $1
            ORDER BY created_at DESC
            LIMIT 100
            "#,
        )
        .bind(message_id)
        .fetch_all(&self.pool)
        .await?;
        let mut audit_trail = Vec::with_capacity(audit_rows.len());
        for r in &audit_rows {
            audit_trail.push(decode_audit_row(r)?);
        }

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
        let folder = patch.folder.map(|f| f.as_str().to_string());
        let row = sqlx::query(
            r#"
            UPDATE mailflow_messages
            SET is_read = COALESCE($2, is_read),
                is_starred = COALESCE($3, is_starred),
                folder = COALESCE($4, folder),
                updated_at = NOW()
            WHERE message_id = $1
            RETURNING *,
                      (SELECT COUNT(*) FROM mailflow_attachments a WHERE a.message_id = mailflow_messages.message_id) AS attachment_count
            "#,
        )
        .bind(message_id)
        .bind(patch.is_read)
        .bind(patch.is_starred)
        .bind(folder)
        .fetch_optional(&self.pool)
        .await?;

        let Some(row) = row else {
            return Ok(None);
        };
        let updated = decode_message_row(&row)?;
        let _ = self
            .append_audit(AppendAuditInput {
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
            })
            .await;

        Ok(Some(updated))
    }

    async fn create_draft(&self, input: CreateDraftInput) -> Result<MailMessageRecord, ApiError> {
        let mut tx = self.pool.begin().await?;
        let message_id = Uuid::new_v4();
        let row = sqlx::query(
            r#"
            INSERT INTO mailflow_messages (
                message_id, direction, folder, status, is_read, is_starred,
                from_address, to_addresses, cc_addresses, bcc_addresses,
                subject, body_text, in_reply_to, thread_key
            )
            VALUES ($1, 'outbound', 'drafts', 'draft', TRUE, FALSE,
                    $2, $3, $4, $5, $6, $7, $8, $9)
            RETURNING *, 0::BIGINT AS attachment_count
            "#,
        )
        .bind(message_id)
        .bind(&input.from_address)
        .bind(serde_json::json!(input.to_addresses))
        .bind(serde_json::json!(input.cc_addresses))
        .bind(serde_json::json!(input.bcc_addresses))
        .bind(&input.subject)
        .bind(&input.body_text)
        .bind(&input.in_reply_to)
        .bind(&input.thread_key)
        .fetch_one(&mut *tx)
        .await?;

        let att_count = input.attachments.len();
        for att in input.attachments {
            sqlx::query(
                r#"
                INSERT INTO mailflow_attachments (
                    attachment_id, message_id, direction, filename, content_type,
                    size_bytes, content_base64
                )
                VALUES ($1, $2, 'outbound', $3, $4, $5, $6)
                "#,
            )
            .bind(Uuid::new_v4())
            .bind(message_id)
            .bind(&att.filename)
            .bind(&att.content_type)
            .bind(att.size_bytes)
            .bind(&att.content_base64)
            .execute(&mut *tx)
            .await?;
        }

        sqlx::query(
            r#"
            INSERT INTO mailflow_audit_log (audit_id, message_id, actor, event_state, details_json)
            VALUES ($1, $2, $3, 'draft_created', $4)
            "#,
        )
        .bind(Uuid::new_v4())
        .bind(message_id)
        .bind(&input.actor)
        .bind(serde_json::json!({ "attachment_count": att_count }))
        .execute(&mut *tx)
        .await?;

        tx.commit().await?;
        let mut msg = decode_message_row(&row)?;
        msg.attachment_count = att_count;
        Ok(msg)
    }

    async fn approve_message(
        &self,
        message_id: Uuid,
        actor: &str,
        approval_hash: &str,
        approval_note: Option<&str>,
    ) -> Result<Option<MailMessageRecord>, ApiError> {
        let row = sqlx::query(
            r#"
            UPDATE mailflow_messages
            SET status = 'approved',
                approved_by = $2,
                approved_at = NOW(),
                approval_hash = $3,
                updated_at = NOW()
            WHERE message_id = $1
              AND direction = 'outbound'
              AND status <> 'sent'
            RETURNING *,
                      (SELECT COUNT(*) FROM mailflow_attachments a WHERE a.message_id = mailflow_messages.message_id) AS attachment_count
            "#,
        )
        .bind(message_id)
        .bind(actor)
        .bind(approval_hash)
        .fetch_optional(&self.pool)
        .await?;

        let Some(row) = row else {
            return Ok(None);
        };
        let updated = decode_message_row(&row)?;
        let _ = self
            .append_audit(AppendAuditInput {
                message_id: Some(message_id),
                svix_id: None,
                actor: actor.to_string(),
                event_state: AuditEventState::Approved,
                reason_code: None,
                details_json: serde_json::json!({
                    "approval_hash_prefix": &approval_hash[..approval_hash.len().min(12)],
                    "has_note": approval_note.is_some_and(|s| !s.trim().is_empty()),
                }),
            })
            .await;
        Ok(Some(updated))
    }

    async fn claim_message_for_send(
        &self,
        message_id: Uuid,
    ) -> Result<Option<MailMessageRecord>, ApiError> {
        let row = sqlx::query(
            r#"
            UPDATE mailflow_messages
            SET status = 'sent',
                folder = 'sent',
                updated_at = NOW()
            WHERE message_id = $1
              AND direction = 'outbound'
              AND status = 'approved'
            RETURNING *,
                      (SELECT COUNT(*) FROM mailflow_attachments a WHERE a.message_id = mailflow_messages.message_id) AS attachment_count
            "#,
        )
        .bind(message_id)
        .fetch_optional(&self.pool)
        .await?;

        let Some(row) = row else {
            return Ok(None);
        };
        Ok(Some(decode_message_row(&row)?))
    }

    async fn mark_message_sent(
        &self,
        message_id: Uuid,
        provider_send_id: &str,
        mode: &str,
        actor: &str,
    ) -> Result<Option<MailMessageRecord>, ApiError> {
        let row = sqlx::query(
            r#"
            UPDATE mailflow_messages
            SET status = 'sent',
                folder = 'sent',
                provider_send_id = $2,
                updated_at = NOW()
            WHERE message_id = $1
            RETURNING *,
                      (SELECT COUNT(*) FROM mailflow_attachments a WHERE a.message_id = mailflow_messages.message_id) AS attachment_count
            "#,
        )
        .bind(message_id)
        .bind(provider_send_id)
        .fetch_optional(&self.pool)
        .await?;

        let Some(row) = row else {
            return Ok(None);
        };
        let updated = decode_message_row(&row)?;
        let _ = self
            .append_audit(AppendAuditInput {
                message_id: Some(message_id),
                svix_id: None,
                actor: actor.to_string(),
                event_state: AuditEventState::Sent,
                reason_code: None,
                details_json: serde_json::json!({
                    "mode": mode,
                    "provider_send_id": provider_send_id,
                }),
            })
            .await;
        Ok(Some(updated))
    }

    async fn mark_message_failed(
        &self,
        message_id: Uuid,
        reason_code: &str,
        actor: &str,
    ) -> Result<Option<MailMessageRecord>, ApiError> {
        let row = sqlx::query(
            r#"
            UPDATE mailflow_messages
            SET status = 'approved',
                folder = 'drafts',
                updated_at = NOW()
            WHERE message_id = $1
              AND direction = 'outbound'
              AND provider_send_id IS NULL
            RETURNING *,
                      (SELECT COUNT(*) FROM mailflow_attachments a WHERE a.message_id = mailflow_messages.message_id) AS attachment_count
            "#,
        )
        .bind(message_id)
        .fetch_optional(&self.pool)
        .await?;

        let Some(row) = row else {
            return Ok(None);
        };
        let updated = decode_message_row(&row)?;
        let _ = self
            .append_audit(AppendAuditInput {
                message_id: Some(message_id),
                svix_id: None,
                actor: actor.to_string(),
                event_state: AuditEventState::Failed,
                reason_code: Some(reason_code.to_string()),
                details_json: serde_json::json!({}),
            })
            .await;
        Ok(Some(updated))
    }

    async fn list_audit(&self, limit: i64) -> Result<Vec<MailAuditEntry>, ApiError> {
        let take = limit.clamp(1, 200);
        let rows = sqlx::query(
            r#"
            SELECT audit_id, message_id, svix_id, actor, event_state, reason_code, details_json, created_at
            FROM mailflow_audit_log
            ORDER BY created_at DESC
            LIMIT $1
            "#,
        )
        .bind(take)
        .fetch_all(&self.pool)
        .await?;
        let mut entries = Vec::with_capacity(rows.len());
        for r in &rows {
            entries.push(decode_audit_row(r)?);
        }
        Ok(entries)
    }

    async fn compute_counts(&self) -> Result<MailflowCounts, ApiError> {
        let row = sqlx::query(
            r#"
            SELECT
                COUNT(*) FILTER (WHERE folder = 'inbox') AS inbox,
                COUNT(*) FILTER (WHERE is_read = FALSE AND folder <> 'trash') AS unread,
                COUNT(*) FILTER (WHERE is_starred = TRUE AND folder <> 'trash') AS starred,
                COUNT(*) FILTER (WHERE folder = 'drafts') AS drafts,
                COUNT(*) FILTER (WHERE folder = 'sent') AS sent,
                COUNT(*) FILTER (WHERE folder = 'archive') AS archive,
                COUNT(*) FILTER (WHERE folder = 'spam') AS spam,
                COUNT(*) FILTER (WHERE folder = 'trash') AS trash
            FROM mailflow_messages
            "#,
        )
        .fetch_one(&self.pool)
        .await?;

        Ok(MailflowCounts {
            inbox: row.try_get::<i64, _>("inbox").unwrap_or(0).max(0) as usize,
            unread: row.try_get::<i64, _>("unread").unwrap_or(0).max(0) as usize,
            starred: row.try_get::<i64, _>("starred").unwrap_or(0).max(0) as usize,
            drafts: row.try_get::<i64, _>("drafts").unwrap_or(0).max(0) as usize,
            sent: row.try_get::<i64, _>("sent").unwrap_or(0).max(0) as usize,
            archive: row.try_get::<i64, _>("archive").unwrap_or(0).max(0) as usize,
            spam: row.try_get::<i64, _>("spam").unwrap_or(0).max(0) as usize,
            trash: row.try_get::<i64, _>("trash").unwrap_or(0).max(0) as usize,
        })
    }
}
