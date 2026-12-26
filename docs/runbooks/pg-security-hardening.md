<!--
[PT-BR]: Runbook de endurecimento PostgreSQL e segurança para Mistse, Hedla e módulos compartilhados (pool, timeouts, transações, idempotência, erros sanitizados e migração 0019).
[EN-GB]: PostgreSQL and security hardening runbook for Mistse, Hedla, and shared backend modules (pooling, bounded timeouts, transactions, idempotency, non-leaking errors, and migration 0019).
[AI-CTX]:
@llm-context: Operational runbook at docs/runbooks/pg-security-hardening.md.
@llm-invariant: All external gates remain default-OFF; zero literal PII or secrets; migrations 0001–0018 checksums stay untouched; manual rollback paired for 0019.
@llm-security: Documents parameterized queries, bounded PostgreSQL session timeouts, deadlock-free lock ordering, SKIP LOCKED sweeps, and sanitized HTTP error responses.
-->

# PostgreSQL & Security Hardening Runbook (Mistse, Hedla & Shared Backend)

## 1. Scope

Hardens PostgreSQL persistence and security boundaries across:

- **Shared database layer:** [`backend/src/db.rs`](../../backend/src/db.rs), [`backend/src/main.rs`](../../backend/src/main.rs), [`backend/src/error.rs`](../../backend/src/error.rs)
- **Mistse Booking:** [`backend/src/booking/models.rs`](../../backend/src/booking/models.rs), [`backend/src/booking/store.rs`](../../backend/src/booking/store.rs), [`backend/src/booking/postgres.rs`](../../backend/src/booking/postgres.rs)
- **Hedla Finance:** [`backend/src/finance/postgres.rs`](../../backend/src/finance/postgres.rs)
- **Public Booking & Webhooks (default-OFF):** [`backend/src/public_booking/postgres.rs`](../../backend/src/public_booking/postgres.rs), [`backend/src/public_booking/store.rs`](../../backend/src/public_booking/store.rs), [`backend/src/public_booking/service.rs`](../../backend/src/public_booking/service.rs)
- **Shared Modules:** [`backend/src/whatsapp/postgres.rs`](../../backend/src/whatsapp/postgres.rs), [`backend/src/whatsapp/sender.rs`](../../backend/src/whatsapp/sender.rs), [`backend/src/inbound/postgres.rs`](../../backend/src/inbound/postgres.rs), [`backend/src/store/postgres.rs`](../../backend/src/store/postgres.rs), [`backend/src/ai/openai_compat.rs`](../../backend/src/ai/openai_compat.rs)
- **Additive Migration & Rollback:** [`backend/migrations/0019_pg_security_hardening.sql`](../../backend/migrations/0019_pg_security_hardening.sql) and [`backend/sql/rollback/0019_pg_security_hardening.down.sql`](../../backend/sql/rollback/0019_pg_security_hardening.down.sql)

All external gates remain **OFF** by default (`BOOKING_PUBLIC_ENABLED=false`, `AUTENTIQUE_ENABLED=false`, `INFINITEPAY_ENABLED=false`, `GOOGLE_CALENDAR_ENABLED=false`, `EXPIRATION_SWEEP_ENABLED=false`, `DELIVERY_EMAIL_ENABLED=false`, `POSTPONE_ENABLED=false`, `WHATSAPP_ENABLED=false`).

## 2. Hardened Connection Pool & Bounded Timeouts

Configured via `DbPoolConfig::from_env()` in `backend/src/db.rs` and wired into `backend/src/main.rs`. Every value is clamped to safe non-zero bounds so PostgreSQL timeouts can never be disabled by setting `0`:

| Env Variable | Default | Clamped Bounds | Purpose |
| :--- | ---: | :--- | :--- |
| `DB_MAX_CONNECTIONS` | `10` | `1..=50` | Bounds concurrent PG connections |
| `DB_MIN_CONNECTIONS` | `1` | `0..=max_connections` | Keeps minimal warm connection |
| `DB_ACQUIRE_TIMEOUT_MS` | `5000` | `50..=30000` | Prevents request pile-ups on pool exhaustion |
| `DB_IDLE_TIMEOUT_SECS` | `300` | `10..=3600` | Reclaims idle connections |
| `DB_MAX_LIFETIME_SECS` | `1800` | `max(60, idle)..=7200` | Periodic connection recycling |
| `DB_STATEMENT_TIMEOUT_MS` | `10000` | `25..=60000` | Cancels runaway SQL statements |
| `DB_LOCK_TIMEOUT_MS` | `3000` | `25..=min(30000, statement)` | Bounds wait time on row/table locks |
| `DB_IDLE_IN_TX_TIMEOUT_MS` | `10000` | `50..=60000` | Aborts abandoned open transactions |

Session timeouts and `application_name = 'tenorio-zorya-backend'` are applied via parameterized `set_config()` calls inside `after_connect`. Invalid `DATABASE_URL` values never echo credentials in returned errors.

Outbound HTTP clients (`OpenAiCompatibleProvider`, `CloudApiWhatsAppClient`) now enforce bounded `connect_timeout` (`5s`) and request `timeout` (`15s`).

## 3. Transactions, Lock Ordering & Idempotency

- **Hedla (`finance`):** `update_entry_reconciliation` now resolves `account_id` first and acquires `finance_accounts FOR UPDATE` **before** `finance_transactions FOR UPDATE`, matching `create_transaction` and `reconcile_account` to prevent AB-BA deadlocks. `upsert_budget` runs in a transaction with `FOR SHARE` on `finance_categories`. `get_monthly_report` executes inside `BEGIN ISOLATION LEVEL REPEATABLE READ READ ONLY` so concurrent writes cannot tear ledger conservation balances.
- **Mistse (`booking`):** Request DTOs enforce `#[serde(deny_unknown_fields)]`. Inputs enforce bounded lengths, control-character rejection, capacity bounds (`1..=10000`), and PII guards (emails / 11+ digit runs). `add_availability_window` locks the parent resource `FOR UPDATE` and rejects duplicates with `409 Conflict` (backed by unique index `uq_booking_windows_resource_weekday_range`).
- **Public Booking & Webhooks:** Control characters rejected on `notes`, `terms_version`, and optional `idempotency_key`. Duplicate idempotency/webhook replays read without acquiring unnecessary `FOR UPDATE` row locks. `sweep_expired_holds` uses `LIMIT 500 FOR UPDATE SKIP LOCKED` for safe multi-worker sweeps. Unique constraint races (`23505`) in `create_hold` map cleanly to `409 Conflict`.
- **WhatsApp Queue (`whatsapp`):** `ingest_inbound_message` and `apply_status_update` execute inside atomic transactions (`FOR UPDATE` on status transitions). `decide_draft` locks the draft `FOR UPDATE` and guards `WHERE status = 'pending_approval'`. `list_retryable_outbox` is bounded with `LIMIT 100`. `record_outbound_message` uses `ON CONFLICT (wamid) DO NOTHING` for idempotent retries. `enqueue_outbox_idempotent` clamps `max_attempts` to `1..=10`.
- **Inbound & Zorya:** `PgInboundStore::{transition_status, update_consent}` and `PgGalleryStore::decide_publication_approval` wrap read-check-write paths inside `FOR UPDATE` transactions to prevent TOCTOU races.

## 4. Non-Leaking Error Handling

`ApiError::IntoResponse` in `backend/src/error.rs` sanitizes server/upstream failures:

- `ApiError::Database(_)` -> HTTP `500`, `"database operation failed"`
- `ApiError::Internal(_)` -> HTTP `500`, `"internal server error"`
- `ApiError::AiProvider(_)` -> HTTP `502`, `"ai provider request failed"`

## 5. Migration `0019` & Manual Rollback

Migration `0019_pg_security_hardening.sql` is strictly additive and does not alter `0001`–`0018` SQLx checksums. New `CHECK` constraints use `NOT VALID` to avoid blocking existing rows during additive deployment; operators can validate them explicitly after verifying legacy rows if desired.

Manual rollback (after backup):

```bash
psql "$DATABASE_URL" -v ON_ERROR_STOP=1 --single-transaction -f backend/sql/rollback/0019_pg_security_hardening.down.sql
psql "$DATABASE_URL" -v ON_ERROR_STOP=1 -c "DELETE FROM _sqlx_migrations WHERE version = 19;"
```

## 6. Verification Commands

```bash
node scripts/check-consent.mjs
node scripts/test-rollback-0012-0016.mjs
(cd backend && cargo fmt --all -- --check && cargo clippy --all-targets -- -D warnings)
DATABASE_URL="postgres://<USER>@127.0.0.1:5432/<TEST_DB>" cargo test --manifest-path backend/Cargo.toml --all-targets
```
