-- [PT-BR]: Migração aditiva para o cofre administrativo de integrações com criptografia de envelope AEAD e auditoria sem segredos.
-- [EN-GB]: Additive migration for the owner-only admin integrations vault with AEAD envelope encryption and secret-free audit log.
-- [AI-CTX]:
-- @llm-context: SQL schema at backend/migrations/0017_integrations_vault.sql for Front 4.
-- @llm-invariant: Stores ciphertext only (per-integration wrapped_dek, unique nonces, bound AAD, key_version); zero plaintext secrets and zero client PII.
-- @llm-security: Audit table intentionally omits any value/payload column that could leak secret material.

CREATE TABLE IF NOT EXISTS integrations_vault_entries (
    integration TEXT NOT NULL CHECK (
        integration IN (
            'infinitepay',
            'whatsapp_meta',
            'autentique',
            'google_calendar',
            'postpone',
            'ai'
        )
    ),
    field_name TEXT NOT NULL,
    key_version INTEGER NOT NULL CHECK (key_version >= 1),
    wrapped_dek BYTEA NOT NULL,
    dek_nonce BYTEA NOT NULL,
    ciphertext BYTEA NOT NULL,
    value_nonce BYTEA NOT NULL,
    aad TEXT NOT NULL,
    last4 TEXT CHECK (last4 IS NULL OR char_length(last4) <= 4),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    updated_by TEXT NOT NULL,
    PRIMARY KEY (integration, field_name)
);

CREATE TABLE IF NOT EXISTS integrations_vault_audit (
    id UUID PRIMARY KEY,
    integration TEXT NOT NULL,
    field_name TEXT NOT NULL,
    action TEXT NOT NULL CHECK (action IN ('upsert', 'rotate', 'delete', 'test_read_only')),
    actor_id TEXT NOT NULL,
    key_version INTEGER,
    status TEXT NOT NULL,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

CREATE INDEX IF NOT EXISTS idx_integrations_vault_audit_created_at
    ON integrations_vault_audit (created_at DESC);
