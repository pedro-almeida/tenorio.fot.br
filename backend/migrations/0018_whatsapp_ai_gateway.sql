-- [PT-BR]: Migração PostgreSQL do gateway WhatsApp IA (modo mock) com conversas, mensagens, eventos de webhook, rascunhos de IA, outbox e auditoria.
-- [EN-GB]: PostgreSQL migration for the WhatsApp AI gateway (mock mode) with conversations, messages, webhook events, AI drafts, outbox, and audit trail.
-- [AI-CTX]:
-- @llm-context: Migration 0018 at backend/migrations/0018_whatsapp_ai_gateway.sql.
-- @llm-invariant: Enforces idempotency via UNIQUE(wamid), UNIQUE(event_key), UNIQUE(trigger_message_id), and UNIQUE(draft_id); zero real PII in schema defaults.
-- @llm-security: Stores hashed/masked identifiers for logs and binds outbound destination strictly to stored conversation records.

CREATE TABLE IF NOT EXISTS whatsapp_conversations (
    conversation_id UUID PRIMARY KEY,
    wa_id_hash TEXT NOT NULL UNIQUE,
    wa_id_masked TEXT NOT NULL,
    wa_id_target TEXT NOT NULL,
    phone_number_id TEXT NOT NULL,
    waba_id TEXT NOT NULL,
    opt_in_status TEXT NOT NULL DEFAULT 'unknown'
        CHECK (opt_in_status IN ('unknown', 'opted_in', 'opted_out')),
    human_handoff BOOLEAN NOT NULL DEFAULT FALSE,
    last_inbound_at TIMESTAMPTZ,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

CREATE INDEX IF NOT EXISTS idx_whatsapp_conversations_updated
    ON whatsapp_conversations (updated_at DESC);

CREATE TABLE IF NOT EXISTS whatsapp_messages (
    message_id UUID PRIMARY KEY,
    conversation_id UUID NOT NULL REFERENCES whatsapp_conversations(conversation_id) ON DELETE CASCADE,
    wamid TEXT NOT NULL UNIQUE,
    direction TEXT NOT NULL CHECK (direction IN ('inbound', 'outbound')),
    message_type TEXT NOT NULL,
    body_text TEXT NOT NULL DEFAULT '',
    metadata_json JSONB NOT NULL DEFAULT '{}'::jsonb,
    status TEXT NOT NULL DEFAULT 'received'
        CHECK (status IN ('received', 'queued', 'sent', 'delivered', 'read', 'failed')),
    provider_timestamp TIMESTAMPTZ NOT NULL,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

CREATE INDEX IF NOT EXISTS idx_whatsapp_messages_conversation_created
    ON whatsapp_messages (conversation_id, created_at ASC);

CREATE TABLE IF NOT EXISTS whatsapp_webhook_events (
    event_id UUID PRIMARY KEY,
    event_key TEXT NOT NULL UNIQUE,
    event_kind TEXT NOT NULL CHECK (event_kind IN ('message', 'status', 'ignored')),
    wamid TEXT,
    status_value TEXT,
    received_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

CREATE TABLE IF NOT EXISTS whatsapp_ai_drafts (
    draft_id UUID PRIMARY KEY,
    conversation_id UUID NOT NULL REFERENCES whatsapp_conversations(conversation_id) ON DELETE CASCADE,
    trigger_message_id UUID NOT NULL UNIQUE REFERENCES whatsapp_messages(message_id) ON DELETE CASCADE,
    intent TEXT NOT NULL,
    handoff_recommended BOOLEAN NOT NULL DEFAULT FALSE,
    draft_text TEXT NOT NULL,
    status TEXT NOT NULL DEFAULT 'pending_approval'
        CHECK (status IN ('pending_approval', 'approved', 'rejected', 'superseded')),
    reviewed_by TEXT,
    reviewed_at TIMESTAMPTZ,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

CREATE INDEX IF NOT EXISTS idx_whatsapp_ai_drafts_conversation
    ON whatsapp_ai_drafts (conversation_id, created_at DESC);

CREATE TABLE IF NOT EXISTS whatsapp_outbox (
    outbox_id UUID PRIMARY KEY,
    conversation_id UUID NOT NULL REFERENCES whatsapp_conversations(conversation_id) ON DELETE CASCADE,
    draft_id UUID NOT NULL UNIQUE REFERENCES whatsapp_ai_drafts(draft_id) ON DELETE CASCADE,
    payload_kind TEXT NOT NULL CHECK (payload_kind IN ('text', 'template')),
    template_name TEXT,
    payload_json JSONB NOT NULL,
    status TEXT NOT NULL DEFAULT 'queued'
        CHECK (status IN ('queued', 'sent_mock', 'failed', 'dead_letter')),
    attempts INT NOT NULL DEFAULT 0,
    max_attempts INT NOT NULL DEFAULT 3,
    last_error_code TEXT,
    last_error_class TEXT,
    provider_message_id TEXT,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

CREATE INDEX IF NOT EXISTS idx_whatsapp_outbox_status
    ON whatsapp_outbox (status, created_at ASC);

CREATE TABLE IF NOT EXISTS whatsapp_audit_log (
    audit_id UUID PRIMARY KEY,
    conversation_id UUID REFERENCES whatsapp_conversations(conversation_id) ON DELETE SET NULL,
    actor TEXT NOT NULL,
    action TEXT NOT NULL,
    details_json JSONB NOT NULL DEFAULT '{}'::jsonb,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

CREATE INDEX IF NOT EXISTS idx_whatsapp_audit_conversation
    ON whatsapp_audit_log (conversation_id, created_at DESC);
