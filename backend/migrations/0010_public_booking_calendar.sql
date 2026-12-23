-- [PT-BR]: Adiciona colunas de sincronização do Google Calendar ("Fotografias") e escopo idempotente de criação de evento.
-- [EN-GB]: Adds Google Calendar ("Fotografias") sync columns and calendar_event_create idempotency scope.
-- [AI-CTX]:
-- @llm-context: Forward sqlx migration 0010_public_booking_calendar.sql for the public booking module.
-- @llm-invariant: Reversible via backend/sql/rollback/0010_public_booking_calendar.down.sql; google_calendar_event_id is unique when present; default status is not_created.
-- @llm-security: Stores only opaque event ID and sync status; never stores Google credentials or other calendar event details.

ALTER TABLE public_bookings
    ADD COLUMN IF NOT EXISTS google_calendar_event_id TEXT NULL,
    ADD COLUMN IF NOT EXISTS calendar_sync_status TEXT NOT NULL DEFAULT 'not_created',
    ADD COLUMN IF NOT EXISTS calendar_synced_at TIMESTAMPTZ NULL;

DO $$
BEGIN
    IF NOT EXISTS (
        SELECT 1
        FROM pg_constraint
        WHERE conname = 'public_bookings_calendar_sync_status_check'
    ) THEN
        ALTER TABLE public_bookings
            ADD CONSTRAINT public_bookings_calendar_sync_status_check
            CHECK (calendar_sync_status IN ('not_created', 'synced', 'conflict_manual_review', 'error'));
    END IF;
END $$;

CREATE UNIQUE INDEX IF NOT EXISTS idx_public_bookings_calendar_event_id
    ON public_bookings (google_calendar_event_id)
    WHERE google_calendar_event_id IS NOT NULL;

ALTER TABLE idempotency_keys
    DROP CONSTRAINT IF EXISTS idempotency_keys_scope_check;

ALTER TABLE idempotency_keys
    ADD CONSTRAINT idempotency_keys_scope_check
    CHECK (scope IN ('booking_create', 'contract_create', 'checkout_create', 'calendar_event_create'));
