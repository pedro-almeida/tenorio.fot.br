-- [PT-BR]: Script SQL de reversão (down) da migração 0009_public_booking_flow.sql em ordem inversa de dependência.
-- [EN-GB]: Reversible rollback (down) SQL script for migration 0009_public_booking_flow.sql in reverse dependency order.
-- [AI-CTX]:
-- @llm-context: Rollback migration at backend/sql/rollback/0009_public_booking_flow.down.sql (kept outside backend/migrations/ so sqlx simple migration directory scan stays conflict-free).
-- @llm-invariant: Cleanly drops webhook_events, idempotency_keys, and public_bookings plus associated indexes without touching prior migrations 0001-0008.
-- @llm-workflow: Exercised in PostgreSQL acceptance tests (UP -> DOWN -> UP) to verify full migration reversibility.

DROP INDEX IF EXISTS idx_webhook_events_booking_id;
DROP TABLE IF EXISTS webhook_events;

DROP INDEX IF EXISTS idx_idempotency_keys_booking_id;
DROP TABLE IF EXISTS idempotency_keys;

DROP INDEX IF EXISTS idx_public_bookings_autentique_doc;
DROP INDEX IF EXISTS idx_public_bookings_hold_expires_at;
DROP INDEX IF EXISTS idx_public_bookings_active_slot_window;
DROP INDEX IF EXISTS idx_public_bookings_active_slot_start;
DROP TABLE IF EXISTS public_bookings;
