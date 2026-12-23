-- [PT-BR]: Script de reversão da migration 0010 (remove colunas e índice do Google Calendar e restaura restrição de escopo).
-- [EN-GB]: Rollback script for migration 0010 (drops Google Calendar columns/index and restores prior idempotency_keys scope check).
-- [AI-CTX]:
-- @llm-context: Reversible rollback script at backend/sql/rollback/0010_public_booking_calendar.down.sql.
-- @llm-invariant: Restores schema cleanly to post-0009 state without dropping core booking records.
-- @llm-security: Safe rollback leaving no orphaned calendar identifiers.

DELETE FROM idempotency_keys WHERE scope = 'calendar_event_create';

ALTER TABLE idempotency_keys
    DROP CONSTRAINT IF EXISTS idempotency_keys_scope_check;

ALTER TABLE idempotency_keys
    ADD CONSTRAINT idempotency_keys_scope_check
    CHECK (scope IN ('booking_create', 'contract_create', 'checkout_create'));

DROP INDEX IF EXISTS idx_public_bookings_calendar_event_id;

ALTER TABLE public_bookings
    DROP CONSTRAINT IF EXISTS public_bookings_calendar_sync_status_check;

ALTER TABLE public_bookings
    DROP COLUMN IF EXISTS calendar_synced_at,
    DROP COLUMN IF EXISTS calendar_sync_status,
    DROP COLUMN IF EXISTS google_calendar_event_id;
