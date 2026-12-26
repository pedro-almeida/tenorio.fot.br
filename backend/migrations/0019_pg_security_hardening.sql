-- [PT-BR]: Migração aditiva PostgreSQL endurecendo índices, restrições de integridade e idempotência para Mistse, Hedla e módulos compartilhados (preserva checksums 0001–0018).
-- [EN-GB]: Additive PostgreSQL migration hardening indexes, integrity constraints, and idempotency guarantees across Mistse, Hedla, and shared modules (preserves SQLx checksums 0001–0018).
-- [AI-CTX]:
-- @llm-context: Additive SQLx migration at backend/migrations/0019_pg_security_hardening.sql (paired rollback at backend/sql/rollback/0019_pg_security_hardening.down.sql).
-- @llm-invariant: Strictly additive and reversible; zero mutation of migrations 0001–0018; zero PII, secrets, or destructive data rewrites.
-- @llm-security: Enforces non-blank control-char-free fields, unique Mistse availability windows, cancellation timestamp coherence, bounded outbox retry counters, and query-path indexes.

-- 1. Mistse booking hardening (0004_mistse_booking.sql)
CREATE UNIQUE INDEX IF NOT EXISTS uq_booking_windows_resource_weekday_range
    ON booking_availability_windows (resource_id, weekday, start_time, end_time);

CREATE INDEX IF NOT EXISTS idx_booking_reservations_holder_start
    ON booking_reservations (holder_id, start_at DESC);

DO $$
BEGIN
    IF NOT EXISTS (
        SELECT 1 FROM pg_constraint WHERE conname = 'booking_resources_name_nonblank_check'
    ) THEN
        ALTER TABLE booking_resources
            ADD CONSTRAINT booking_resources_name_nonblank_check
            CHECK (char_length(btrim(name)) BETWEEN 1 AND 120 AND name !~ '[[:cntrl:]]')
            NOT VALID;
    END IF;
    IF NOT EXISTS (
        SELECT 1 FROM pg_constraint WHERE conname = 'booking_resources_capacity_upper_check'
    ) THEN
        ALTER TABLE booking_resources
            ADD CONSTRAINT booking_resources_capacity_upper_check
            CHECK (capacity BETWEEN 1 AND 10000)
            NOT VALID;
    END IF;
    IF NOT EXISTS (
        SELECT 1 FROM pg_constraint WHERE conname = 'booking_reservations_holder_nonblank_check'
    ) THEN
        ALTER TABLE booking_reservations
            ADD CONSTRAINT booking_reservations_holder_nonblank_check
            CHECK (char_length(btrim(holder_id)) BETWEEN 1 AND 120 AND holder_id !~ '[[:cntrl:]]')
            NOT VALID;
    END IF;
    IF NOT EXISTS (
        SELECT 1 FROM pg_constraint WHERE conname = 'booking_reservations_title_nonblank_check'
    ) THEN
        ALTER TABLE booking_reservations
            ADD CONSTRAINT booking_reservations_title_nonblank_check
            CHECK (char_length(btrim(title)) BETWEEN 1 AND 160 AND title !~ '[[:cntrl:]]')
            NOT VALID;
    END IF;
    IF NOT EXISTS (
        SELECT 1 FROM pg_constraint WHERE conname = 'booking_reservations_cancelled_at_check'
    ) THEN
        ALTER TABLE booking_reservations
            ADD CONSTRAINT booking_reservations_cancelled_at_check
            CHECK (
                (status = 'active' AND cancelled_at IS NULL)
                OR (status = 'cancelled' AND cancelled_at IS NOT NULL)
            )
            NOT VALID;
    END IF;
END $$;

-- 2. Hedla finance query/report index hardening (0002 / 0013)
CREATE INDEX IF NOT EXISTS idx_finance_transactions_account_occurred_status
    ON finance_transactions (account_id, occurred_on DESC, reconciliation_status);

CREATE INDEX IF NOT EXISTS idx_finance_monthly_budgets_category_month
    ON finance_monthly_budgets (category_id, month DESC);

-- 3. Public booking & webhook lookup hardening (0009 / 0010)
CREATE INDEX IF NOT EXISTS idx_public_bookings_status_updated
    ON public_bookings (booking_status, updated_at DESC);

CREATE INDEX IF NOT EXISTS idx_webhook_events_received_at
    ON webhook_events (received_at DESC);

-- 4. Shared WhatsApp queue & webhook idempotency hardening (0018)
CREATE INDEX IF NOT EXISTS idx_whatsapp_outbox_retryable
    ON whatsapp_outbox (created_at ASC)
    WHERE status IN ('queued', 'failed');

CREATE INDEX IF NOT EXISTS idx_whatsapp_webhook_events_received
    ON whatsapp_webhook_events (received_at DESC);

DO $$
BEGIN
    IF NOT EXISTS (
        SELECT 1 FROM pg_constraint WHERE conname = 'whatsapp_outbox_attempts_bounds_check'
    ) THEN
        ALTER TABLE whatsapp_outbox
            ADD CONSTRAINT whatsapp_outbox_attempts_bounds_check
            CHECK (attempts >= 0 AND max_attempts BETWEEN 1 AND 10)
            NOT VALID;
    END IF;
    IF NOT EXISTS (
        SELECT 1 FROM pg_constraint WHERE conname = 'whatsapp_webhook_events_key_nonblank_check'
    ) THEN
        ALTER TABLE whatsapp_webhook_events
            ADD CONSTRAINT whatsapp_webhook_events_key_nonblank_check
            CHECK (char_length(btrim(event_key)) BETWEEN 1 AND 256)
            NOT VALID;
    END IF;
END $$;
