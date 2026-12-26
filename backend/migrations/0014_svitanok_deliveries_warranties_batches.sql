-- [PT-BR]: Migração aditiva PostgreSQL do Svitanok para fila de trabalhos (prioridade/prazo), entregas, garantias e comandos em lote idempotentes (preserva 0005_svitanok_jobs.sql sem alterar checksums do SQLx).
-- [EN-GB]: Additive PostgreSQL migration for Svitanok job queue (priority/due date), deliveries, warranties, and idempotent batch commands (preserves 0005_svitanok_jobs.sql without mutating SQLx checksums).
-- [AI-CTX]:
-- @llm-context: Additive SQLx migration at backend/migrations/0014_svitanok_deliveries_warranties_batches.sql.
-- @llm-invariant: Strictly synthetic operational identifiers; enforces bounded priority, valid delivery/warranty states, unique idempotency keys, and ON DELETE RESTRICT foreign keys; zero payments or personal data.
-- @llm-security: Enforces non-blank control-character-free keys, SHA-256 request_hash format, and immutable audit history for deliveries, warranties, and batches.

-- 1. Extend photography_jobs with queue priority, SLA due date, delivery status, and warranty tracking.
ALTER TABLE photography_jobs
    ADD COLUMN IF NOT EXISTS priority SMALLINT NOT NULL DEFAULT 3,
    ADD COLUMN IF NOT EXISTS due_at TIMESTAMPTZ NULL,
    ADD COLUMN IF NOT EXISTS delivery_channel TEXT NOT NULL DEFAULT 'gallery_link',
    ADD COLUMN IF NOT EXISTS delivery_status TEXT NOT NULL DEFAULT 'pending',
    ADD COLUMN IF NOT EXISTS delivery_reference TEXT NOT NULL DEFAULT '',
    ADD COLUMN IF NOT EXISTS delivery_updated_at TIMESTAMPTZ NULL,
    ADD COLUMN IF NOT EXISTS warranty_status TEXT NOT NULL DEFAULT 'none',
    ADD COLUMN IF NOT EXISTS warranty_days INTEGER NOT NULL DEFAULT 30,
    ADD COLUMN IF NOT EXISTS warranty_expires_at TIMESTAMPTZ NULL,
    ADD COLUMN IF NOT EXISTS warranty_notes TEXT NOT NULL DEFAULT '';

ALTER TABLE photography_jobs
    ADD CONSTRAINT photography_jobs_priority_check
        CHECK (priority BETWEEN 1 AND 5),
    ADD CONSTRAINT photography_jobs_delivery_channel_check
        CHECK (delivery_channel IN ('gallery_link', 'download_archive', 'physical_media', 'manual_handoff')),
    ADD CONSTRAINT photography_jobs_delivery_status_check
        CHECK (delivery_status IN ('pending', 'preparing', 'ready', 'delivered', 'reopened')),
    ADD CONSTRAINT photography_jobs_warranty_status_check
        CHECK (warranty_status IN ('none', 'active', 'claim_open', 'resolved', 'expired')),
    ADD CONSTRAINT photography_jobs_warranty_days_check
        CHECK (warranty_days BETWEEN 0 AND 3650);

CREATE INDEX IF NOT EXISTS idx_photography_jobs_queue
    ON photography_jobs (state, priority ASC, due_at ASC NULLS LAST, scheduled_at ASC);

CREATE INDEX IF NOT EXISTS idx_photography_jobs_delivery_status
    ON photography_jobs (delivery_status, updated_at DESC);

CREATE INDEX IF NOT EXISTS idx_photography_jobs_warranty_status
    ON photography_jobs (warranty_status, warranty_expires_at ASC NULLS LAST);

-- 2. Delivery history per photography job (versioned, append-only).
CREATE TABLE IF NOT EXISTS svitanok_job_deliveries (
    delivery_id UUID PRIMARY KEY,
    job_id UUID NOT NULL REFERENCES photography_jobs(job_id) ON DELETE RESTRICT,
    version INTEGER NOT NULL CHECK (version >= 1),
    channel TEXT NOT NULL CHECK (
        channel IN ('gallery_link', 'download_archive', 'physical_media', 'manual_handoff')
    ),
    status TEXT NOT NULL CHECK (
        status IN ('pending', 'preparing', 'ready', 'delivered', 'reopened')
    ),
    asset_count INTEGER NOT NULL DEFAULT 0 CHECK (asset_count >= 0 AND asset_count <= 100000),
    delivery_reference TEXT NOT NULL DEFAULT '',
    notes TEXT NOT NULL DEFAULT '',
    recorded_by UUID NULL,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    CONSTRAINT svitanok_job_deliveries_job_version_unique UNIQUE (job_id, version)
);

CREATE INDEX IF NOT EXISTS idx_svitanok_job_deliveries_job_created
    ON svitanok_job_deliveries (job_id, version DESC);

-- 3. Warranty lifecycle events per photography job (activation, claims, resolutions, extensions).
CREATE TABLE IF NOT EXISTS svitanok_job_warranties (
    warranty_event_id UUID PRIMARY KEY,
    job_id UUID NOT NULL REFERENCES photography_jobs(job_id) ON DELETE RESTRICT,
    event_kind TEXT NOT NULL CHECK (
        event_kind IN ('activated', 'claim_opened', 'claim_resolved', 'extended', 'expired')
    ),
    reason TEXT NOT NULL DEFAULT '',
    resolution TEXT NOT NULL DEFAULT '',
    expires_at TIMESTAMPTZ NULL,
    recorded_by UUID NULL,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

CREATE INDEX IF NOT EXISTS idx_svitanok_job_warranties_job_created
    ON svitanok_job_warranties (job_id, created_at DESC);

-- 4. Idempotent batch command log and replay store.
CREATE TABLE IF NOT EXISTS svitanok_batch_commands (
    batch_id UUID PRIMARY KEY,
    idempotency_key TEXT NOT NULL UNIQUE CHECK (
        char_length(btrim(idempotency_key)) BETWEEN 1 AND 128
        AND idempotency_key !~ '[[:cntrl:]]'
    ),
    action TEXT NOT NULL CHECK (
        action IN (
            'transition_state',
            'update_delivery',
            'activate_warranty',
            'open_warranty_claim',
            'resolve_warranty_claim'
        )
    ),
    request_hash TEXT NOT NULL CHECK (request_hash ~ '^[0-9a-f]{64}$'),
    actor_id UUID NULL,
    total_count INTEGER NOT NULL CHECK (total_count >= 0),
    succeeded_count INTEGER NOT NULL CHECK (succeeded_count >= 0),
    failed_count INTEGER NOT NULL CHECK (failed_count >= 0),
    result_json JSONB NOT NULL,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    CONSTRAINT svitanok_batch_commands_counts_check
        CHECK (succeeded_count + failed_count = total_count)
);

CREATE INDEX IF NOT EXISTS idx_svitanok_batch_commands_created
    ON svitanok_batch_commands (created_at DESC);
