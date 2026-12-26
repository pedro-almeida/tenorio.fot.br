-- [PT-BR]: Script de rollback manual da migração 0019 de endurecimento PostgreSQL e segurança.
-- [EN-GB]: Manual rollback script for migration 0019 PostgreSQL and security hardening.
-- [AI-CTX]:
-- @llm-context: Manual rollback SQL at backend/sql/rollback/0019_pg_security_hardening.down.sql.
-- @llm-invariant: Drops only constraints and indexes introduced by 0019_pg_security_hardening.sql; never alters base tables or migrations 0001–0018.
-- @llm-security: Reversible schema rollback without data loss.

ALTER TABLE whatsapp_webhook_events
    DROP CONSTRAINT IF EXISTS whatsapp_webhook_events_key_nonblank_check;

ALTER TABLE whatsapp_outbox
    DROP CONSTRAINT IF EXISTS whatsapp_outbox_attempts_bounds_check;

DROP INDEX IF EXISTS idx_whatsapp_webhook_events_received;
DROP INDEX IF EXISTS idx_whatsapp_outbox_retryable;

DROP INDEX IF EXISTS idx_webhook_events_received_at;
DROP INDEX IF EXISTS idx_public_bookings_status_updated;

DROP INDEX IF EXISTS idx_finance_monthly_budgets_category_month;
DROP INDEX IF EXISTS idx_finance_transactions_account_occurred_status;

ALTER TABLE booking_reservations
    DROP CONSTRAINT IF EXISTS booking_reservations_cancelled_at_check,
    DROP CONSTRAINT IF EXISTS booking_reservations_title_nonblank_check,
    DROP CONSTRAINT IF EXISTS booking_reservations_holder_nonblank_check;

ALTER TABLE booking_resources
    DROP CONSTRAINT IF EXISTS booking_resources_capacity_upper_check,
    DROP CONSTRAINT IF EXISTS booking_resources_name_nonblank_check;

DROP INDEX IF EXISTS idx_booking_reservations_holder_start;
DROP INDEX IF EXISTS uq_booking_windows_resource_weekday_range;
