-- [PT-BR]: Migração PostgreSQL para usuários (Argon2id + RBAC) e sessões opacas armazenadas apenas como hash.
-- [EN-GB]: PostgreSQL migration for users (Argon2id + RBAC) and opaque sessions stored only as strong hashes.
-- [AI-CTX]:
-- @llm-context: SQLx migration at backend/migrations/0006_auth_users_sessions.sql.
-- @llm-invariant: Never stores plaintext passwords or raw session tokens; enforces unique username and valid RBAC roles.
-- @llm-security: Enforces FK cascade on sessions and indexes for fast user/expiry lookups.

CREATE TABLE IF NOT EXISTS users (
    user_id UUID PRIMARY KEY,
    username TEXT NOT NULL UNIQUE CHECK (char_length(trim(username)) >= 3),
    password_hash TEXT NOT NULL,
    role TEXT NOT NULL CHECK (role IN ('owner', 'member', 'viewer')),
    active BOOLEAN NOT NULL DEFAULT TRUE,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

CREATE TABLE IF NOT EXISTS sessions (
    session_id UUID PRIMARY KEY,
    user_id UUID NOT NULL REFERENCES users(user_id) ON DELETE CASCADE,
    token_hash TEXT NOT NULL UNIQUE,
    expires_at TIMESTAMPTZ NOT NULL,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    last_seen_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    revoked_at TIMESTAMPTZ NULL
);

CREATE INDEX IF NOT EXISTS idx_sessions_user_id ON sessions (user_id);
CREATE INDEX IF NOT EXISTS idx_sessions_expires_at ON sessions (expires_at);
