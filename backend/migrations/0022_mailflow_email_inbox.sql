-- [PT-BR]: Migração PostgreSQL da caixa Mailflow/Resend (pedro@tenorio.fot.br) com mensagens, anexos, deduplicação de webhook e auditoria sem PII sensível.
-- [EN-GB]: PostgreSQL migration for the Mailflow/Resend inbox (pedro@tenorio.fot.br) with messages, attachments, webhook deduplication, and redacted audit trail.
-- [AI-CTX]:
-- @llm-context: Migration 0022 at backend/migrations/0022_mailflow_email_inbox.sql (paired rollback at backend/sql/rollback/0022_mailflow_email_inbox.down.sql).
-- @llm-invariant: Enforces atomic idempotency via UNIQUE(svix_id) and UNIQUE(event_key); zero secrets or plaintext tokens stored in database tables.
-- @llm-security: Audit trail stores only redacted state/actor/reason metadata (never message bodies or API keys).

CREATE TABLE IF NOT EXISTS mailflow_messages (
    message_id UUID PRIMARY KEY,
    direction TEXT NOT NULL CHECK (direction IN ('inbound', 'outbound')),
    folder TEXT NOT NULL DEFAULT 'inbox'
        CHECK (folder IN ('inbox', 'drafts', 'sent', 'archive', 'spam', 'trash')),
    status TEXT NOT NULL DEFAULT 'received'
        CHECK (status IN ('received', 'processed', 'draft', 'approved', 'sent', 'failed')),
    is_read BOOLEAN NOT NULL DEFAULT FALSE,
    is_starred BOOLEAN NOT NULL DEFAULT FALSE,
    from_address TEXT NOT NULL,
    to_addresses JSONB NOT NULL DEFAULT '[]'::jsonb,
    cc_addresses JSONB NOT NULL DEFAULT '[]'::jsonb,
    bcc_addresses JSONB NOT NULL DEFAULT '[]'::jsonb,
    reply_to_address TEXT,
    subject TEXT NOT NULL DEFAULT '',
    body_text TEXT NOT NULL DEFAULT '',
    body_html TEXT,
    provider_email_id TEXT,
    rfc_message_id TEXT,
    in_reply_to TEXT,
    thread_key TEXT,
    approved_by TEXT,
    approved_at TIMESTAMPTZ,
    approval_hash TEXT,
    provider_send_id TEXT,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

CREATE INDEX IF NOT EXISTS idx_mailflow_messages_folder_created
    ON mailflow_messages (folder, created_at DESC);

CREATE INDEX IF NOT EXISTS idx_mailflow_messages_unread
    ON mailflow_messages (is_read, created_at DESC)
    WHERE is_read = FALSE AND folder <> 'trash';

CREATE INDEX IF NOT EXISTS idx_mailflow_messages_starred
    ON mailflow_messages (is_starred, created_at DESC)
    WHERE is_starred = TRUE AND folder <> 'trash';

CREATE UNIQUE INDEX IF NOT EXISTS uq_mailflow_messages_provider_email_id
    ON mailflow_messages (provider_email_id)
    WHERE provider_email_id IS NOT NULL;

CREATE TABLE IF NOT EXISTS mailflow_attachments (
    attachment_id UUID PRIMARY KEY,
    message_id UUID NOT NULL REFERENCES mailflow_messages(message_id) ON DELETE CASCADE,
    direction TEXT NOT NULL CHECK (direction IN ('inbound', 'outbound')),
    filename TEXT NOT NULL CHECK (char_length(btrim(filename)) BETWEEN 1 AND 255),
    content_type TEXT NOT NULL CHECK (char_length(btrim(content_type)) BETWEEN 1 AND 128),
    size_bytes BIGINT NOT NULL CHECK (size_bytes >= 0 AND size_bytes <= 10485760),
    provider_attachment_id TEXT,
    content_base64 TEXT,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

CREATE INDEX IF NOT EXISTS idx_mailflow_attachments_message
    ON mailflow_attachments (message_id, created_at ASC);

CREATE TABLE IF NOT EXISTS mailflow_webhook_events (
    event_id UUID PRIMARY KEY,
    svix_id TEXT NOT NULL UNIQUE CHECK (char_length(btrim(svix_id)) BETWEEN 1 AND 256),
    event_key TEXT NOT NULL UNIQUE CHECK (char_length(btrim(event_key)) BETWEEN 1 AND 256),
    event_type TEXT NOT NULL CHECK (char_length(btrim(event_type)) BETWEEN 1 AND 128),
    provider_email_id TEXT,
    outcome TEXT NOT NULL
        CHECK (outcome IN ('received', 'processed', 'duplicate', 'rejected')),
    received_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

CREATE INDEX IF NOT EXISTS idx_mailflow_webhook_events_received
    ON mailflow_webhook_events (received_at DESC);

CREATE TABLE IF NOT EXISTS mailflow_audit_log (
    audit_id UUID PRIMARY KEY,
    message_id UUID REFERENCES mailflow_messages(message_id) ON DELETE SET NULL,
    svix_id TEXT,
    actor TEXT NOT NULL,
    event_state TEXT NOT NULL
        CHECK (event_state IN (
            'received',
            'processed',
            'duplicate',
            'rejected',
            'approved',
            'sent',
            'failed',
            'draft_created',
            'updated'
        )),
    reason_code TEXT,
    details_json JSONB NOT NULL DEFAULT '{}'::jsonb,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

CREATE INDEX IF NOT EXISTS idx_mailflow_audit_message_created
    ON mailflow_audit_log (message_id, created_at DESC);

CREATE INDEX IF NOT EXISTS idx_mailflow_audit_created
    ON mailflow_audit_log (created_at DESC);
