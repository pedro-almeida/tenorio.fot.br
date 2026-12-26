-- [PT-BR]: Script de reversão da migração 0014_svitanok_deliveries_warranties_batches.sql.
-- [EN-GB]: Rollback script for migration 0014_svitanok_deliveries_warranties_batches.sql.
-- [AI-CTX]:
-- @llm-context: Rollback SQL script at backend/sql/rollback/0014_svitanok_deliveries_warranties_batches.down.sql.
-- @llm-invariant: Reverts additive Svitanok tables, indexes, constraints, and columns without altering base 0005_svitanok_jobs.sql.
-- @llm-security: Safe idempotent DROP IF EXISTS statements for non-destructive rollback testing.

DROP INDEX IF EXISTS idx_svitanok_batch_commands_created;
DROP TABLE IF EXISTS svitanok_batch_commands;

DROP INDEX IF EXISTS idx_svitanok_job_warranties_job_created;
DROP TABLE IF EXISTS svitanok_job_warranties;

DROP INDEX IF EXISTS idx_svitanok_job_deliveries_job_created;
DROP TABLE IF EXISTS svitanok_job_deliveries;

DROP INDEX IF EXISTS idx_photography_jobs_warranty_status;
DROP INDEX IF EXISTS idx_photography_jobs_delivery_status;
DROP INDEX IF EXISTS idx_photography_jobs_queue;

ALTER TABLE photography_jobs
    DROP CONSTRAINT IF EXISTS photography_jobs_warranty_days_check,
    DROP CONSTRAINT IF EXISTS photography_jobs_warranty_status_check,
    DROP CONSTRAINT IF EXISTS photography_jobs_delivery_status_check,
    DROP CONSTRAINT IF EXISTS photography_jobs_delivery_channel_check,
    DROP CONSTRAINT IF EXISTS photography_jobs_priority_check;

ALTER TABLE photography_jobs
    DROP COLUMN IF EXISTS warranty_notes,
    DROP COLUMN IF EXISTS warranty_expires_at,
    DROP COLUMN IF EXISTS warranty_days,
    DROP COLUMN IF EXISTS warranty_status,
    DROP COLUMN IF EXISTS delivery_updated_at,
    DROP COLUMN IF EXISTS delivery_reference,
    DROP COLUMN IF EXISTS delivery_status,
    DROP COLUMN IF EXISTS delivery_channel,
    DROP COLUMN IF EXISTS due_at,
    DROP COLUMN IF EXISTS priority;
