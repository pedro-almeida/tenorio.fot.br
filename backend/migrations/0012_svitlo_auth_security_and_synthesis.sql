-- [PT-BR]: Migração incremental para segundo fator opcional (sem JWT), desafios de login de uso único, cadernos de estudo com origem/consentimento explícitos e síntese local determinística do Svitlo.
-- [EN-GB]: Forward migration for optional second factor (no JWT), single-use login challenges, study notebooks with explicit source/consent metadata, and Svitlo deterministic local synthesis snapshots.
-- [AI-CTX]:
-- @llm-context: SQLx migration at backend/migrations/0012_svitlo_auth_security_and_synthesis.sql.
-- @llm-invariant: Preserves checksums of 0003_svitlo_study.sql and 0006_auth_users_sessions.sql; forbids personal data in notebooks and external AI in local syntheses.
-- @llm-security: Enforces CHECK constraints for source origin, consent status/scope, hashed single-use challenges, and FK cascades.

ALTER TABLE users
    ADD COLUMN IF NOT EXISTS second_factor_enabled BOOLEAN NOT NULL DEFAULT FALSE,
    ADD COLUMN IF NOT EXISTS second_factor_secret_hex TEXT NULL,
    ADD COLUMN IF NOT EXISTS second_factor_last_step BIGINT NULL;

ALTER TABLE sessions
    ADD COLUMN IF NOT EXISTS second_factor_verified_at TIMESTAMPTZ NULL;

CREATE TABLE IF NOT EXISTS auth_second_factor_challenges (
    challenge_id UUID PRIMARY KEY,
    user_id UUID NOT NULL REFERENCES users(user_id) ON DELETE CASCADE,
    challenge_hash TEXT NOT NULL UNIQUE,
    expires_at TIMESTAMPTZ NOT NULL,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    consumed_at TIMESTAMPTZ NULL
);

CREATE INDEX IF NOT EXISTS idx_auth_2fa_challenges_user_id
    ON auth_second_factor_challenges (user_id);

CREATE INDEX IF NOT EXISTS idx_auth_2fa_challenges_expires_at
    ON auth_second_factor_challenges (expires_at);

CREATE TABLE IF NOT EXISTS study_notebooks (
    notebook_id UUID PRIMARY KEY,
    title TEXT NOT NULL CHECK (char_length(trim(title)) > 0),
    description TEXT NOT NULL DEFAULT '',
    source_origin TEXT NOT NULL CHECK (
        source_origin IN (
            'author_original',
            'public_domain',
            'open_license',
            'explicit_third_party_consent'
        )
    ),
    source_reference TEXT NOT NULL CHECK (char_length(trim(source_reference)) > 0),
    source_license TEXT NULL,
    consent_status TEXT NOT NULL CHECK (
        consent_status IN (
            'self_authored',
            'explicit_consent_recorded',
            'pending_verification',
            'revoked'
        )
    ),
    consent_scope TEXT NOT NULL CHECK (
        consent_scope IN (
            'local_study_only',
            'local_synthesis_allowed'
        )
    ),
    contains_personal_data BOOLEAN NOT NULL DEFAULT FALSE CHECK (contains_personal_data = FALSE),
    consent_recorded_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    tags TEXT[] NOT NULL DEFAULT '{}',
    created_by UUID NULL,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

CREATE INDEX IF NOT EXISTS idx_study_notebooks_created_at
    ON study_notebooks (created_at DESC);

ALTER TABLE study_notes
    ADD COLUMN IF NOT EXISTS notebook_id UUID NULL REFERENCES study_notebooks(notebook_id) ON DELETE SET NULL,
    ADD COLUMN IF NOT EXISTS source_reference TEXT NULL;

CREATE INDEX IF NOT EXISTS idx_study_notes_notebook_id
    ON study_notes (notebook_id);

CREATE TABLE IF NOT EXISTS study_syntheses (
    synthesis_id UUID PRIMARY KEY,
    notebook_id UUID NOT NULL REFERENCES study_notebooks(notebook_id) ON DELETE CASCADE,
    focus_query TEXT NULL,
    engine TEXT NOT NULL,
    uses_external_ai BOOLEAN NOT NULL DEFAULT FALSE CHECK (uses_external_ai = FALSE),
    payload JSONB NOT NULL,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

CREATE INDEX IF NOT EXISTS idx_study_syntheses_notebook_created
    ON study_syntheses (notebook_id, created_at DESC);
