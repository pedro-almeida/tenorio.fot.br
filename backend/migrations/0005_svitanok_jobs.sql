-- [PT-BR]: Migração PostgreSQL da primeira fatia do Svitanok (registro de trabalhos fotográficos, vínculos opcionais com reservas Mistse e galerias Zorya e máquina de estados).
-- [EN-GB]: PostgreSQL migration for the first Svitanok slice (photography job registry, optional links to Mistse reservations and Zorya galleries, and state machine).
-- [AI-CTX]:
-- @llm-context: SQLx migration at backend/migrations/0005_svitanok_jobs.sql.
-- @llm-invariant: Stores synthetic job identifiers, state milestones, and optional FK links; zero payments, zero photo files, zero personal/client/work data.
-- @llm-security: Enforces CHECK constraints on valid workflow states, unique job_code, and ON DELETE RESTRICT foreign keys.

CREATE TABLE IF NOT EXISTS photography_jobs (
    job_id UUID PRIMARY KEY,
    job_code TEXT NOT NULL UNIQUE,
    title TEXT NOT NULL,
    notes TEXT NOT NULL DEFAULT '',
    state TEXT NOT NULL DEFAULT 'scheduled' CHECK (
        state IN (
            'scheduled',
            'photographed',
            'selection_sent',
            'client_chose',
            'delivered',
            'cancelled'
        )
    ),
    scheduled_at TIMESTAMPTZ NOT NULL,
    reservation_id UUID REFERENCES booking_reservations(reservation_id) ON DELETE RESTRICT,
    gallery_id TEXT REFERENCES galleries(gallery_id) ON DELETE RESTRICT,
    photographed_at TIMESTAMPTZ,
    selection_sent_at TIMESTAMPTZ,
    client_chose_at TIMESTAMPTZ,
    delivered_at TIMESTAMPTZ,
    cancelled_at TIMESTAMPTZ,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

CREATE INDEX IF NOT EXISTS idx_photography_jobs_state_scheduled
    ON photography_jobs (state, scheduled_at DESC);

CREATE INDEX IF NOT EXISTS idx_photography_jobs_scheduled_at
    ON photography_jobs (scheduled_at DESC);
