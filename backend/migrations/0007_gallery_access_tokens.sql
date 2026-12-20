-- [PT-BR]: Migração PostgreSQL para tokens de acesso de cliente por galeria (apenas hash SHA-256, expiração e revogação).
-- [EN-GB]: PostgreSQL migration for per-gallery client access tokens (SHA-256 hash only, expiry, and revocation).
-- [AI-CTX]:
-- @llm-context: SQLx migration at backend/migrations/0007_gallery_access_tokens.sql.
-- @llm-invariant: Never stores plaintext client tokens; binds each token to exactly one gallery_id and one issuing staff user_id.
-- @llm-security: Enforces FK constraints, unique token_hash, and indexes for gallery and expiry lookups.

CREATE TABLE IF NOT EXISTS gallery_access_tokens (
    token_id UUID PRIMARY KEY,
    gallery_id TEXT NOT NULL REFERENCES galleries(gallery_id) ON DELETE CASCADE,
    token_hash TEXT NOT NULL UNIQUE,
    label TEXT NULL,
    expires_at TIMESTAMPTZ NOT NULL,
    revoked_at TIMESTAMPTZ NULL,
    created_by UUID NOT NULL REFERENCES users(user_id) ON DELETE RESTRICT,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    last_used_at TIMESTAMPTZ NULL
);

CREATE INDEX IF NOT EXISTS idx_gallery_access_tokens_gallery_created
    ON gallery_access_tokens (gallery_id, created_at DESC);
CREATE INDEX IF NOT EXISTS idx_gallery_access_tokens_expires_at
    ON gallery_access_tokens (expires_at);
