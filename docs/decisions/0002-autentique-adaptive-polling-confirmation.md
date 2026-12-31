<!--
[PT-BR]: ADR 0002 registrando a confirmação ativa na API do Autentique via polling adaptativo (5/30/120 min, lote 5, 1 in-flight), webhook não autoritativo e gate default false.
[EN-GB]: ADR 0002 recording active Autentique API confirmation via adaptive polling (5/30/120 min, batch 5, 1 in-flight), non-authoritative webhook wake-ups, and default-OFF gate.
[AI-CTX]:
@llm-context: Architecture Decision Record at docs/decisions/0002-autentique-adaptive-polling-confirmation.md for issue #134.
@llm-invariant: AUTENTIQUE_POLLING_ENABLED and AUTENTIQUE_ENABLED default to false; zero booking state transitions occur from a webhook payload alone; logs omit PII, tokens, and raw payloads.
@llm-governance: Builds on ADR 0001 (#133); documents confirmed repository design and explicit trade-offs (in-memory scheduler state resets on restart, env var naming alignment).
-->

# ADR 0002 — Active Autentique API Confirmation via Adaptive Polling (`#134`)

- **Status:** Proposed / Ready for Pedro review (**gates remain `false`**)
- **Date:** 2026-12-31
- **Issue:** `Closes #134` (`feat(autentique): conectar confirmação na API antes de mudar estado`)
- **Related:** ADR `0001` (`#133`, hardened official webhook endpoint), `backend/src/public_booking/autentique_polling.rs`, `backend/src/public_booking/providers/autentique.rs`, `backend/src/public_booking/service.rs`

## 1. Context

After ADR `0001` (`#133`), `POST /api/booking/webhooks/autentique` enforced strict HMAC-SHA256 verification, `Content-Type`, 64 KiB body limit, and replay deduplication — **but still transitioned booking/contract state directly from the webhook payload**. Issue `#134` establishes the same active-confirmation rule already used for InfinitePay (`/payment_check`): webhooks may only wake up verification, and no contract/booking state transition may occur without authoritative confirmation from the Autentique GraphQL API.

## 2. Decision

1. **Authoritative active API confirmation (`SignatureProvider::check_contract_status`):**
   - `AutentiqueAdapter` implements `check_contract_status` querying `document(id) { id signatures { public_id signed_at rejected_at } }` over the existing `AUTENTIQUE_API_URL` with the existing `AUTENTIQUE_API_KEY` (no new secrets).
   - Parsing (`parse_autentique_contract_check`) enforces the same invariant as `AutentiqueClient::document_is_fully_signed` (`!signatures.is_empty()`, every signer has non-null `signed_at`, and none has non-null `rejected_at`).
   - Only `FullySigned`, `Refused`, or `Expired` returned by the API may transition `contract_status` / `booking_status`.
   - `Pending` (including partial multi-signer signatures), `Inconclusive` (missing/empty `signatures`), HTTP errors, GraphQL errors, and timeouts **never** change state.

2. **Webhook as non-authoritative wake-up trigger:**
   - All PR `#141` / ADR `0001` hardening guards remain intact.
   - `ingest_autentique_webhook` never transitions state from the webhook payload alone, regardless of flag state.
   - When `AUTENTIQUE_POLLING_ENABLED=true`, a valid webhook for a known pending booking accelerates that booking in the scheduler (`schedule_immediate`) and runs a single non-blocking API verification if the `1 in-flight` permit is free.
   - If the API still reports `Pending`, `Inconclusive`, or an error (e.g., eventual consistency), the booking stays unchanged, the event is recorded for idempotency (`deferred_*`), and adaptive polling retries on schedule.

3. **Adaptive polling policy (5 / 30 / 120 min, batch 5, 1 in-flight):**
   - Pure policy in `backend/src/public_booking/autentique_polling.rs`:
     - Age `< 30 min`: **5 min** (`300s`).
     - Age `30 min .. < 4 h`: **30 min** (`1800s`).
     - Age `>= 4 h`: **120 min** (`7200s`).
     - On API error, timeout, or inconclusive response: exponential backoff `min(120 min, max(base_interval, 5 min * 2^(consecutive_errors - 1)))`, preventing tight retry loops.
   - **Max batch size:** `5` pending contracts per cycle (`AUTENTIQUE_POLL_MAX_BATCH_SIZE = 5`), selected oldest `next_check_at` first.
   - **Max concurrency:** strictly `1` in-flight verification at a time (`AUTENTIQUE_POLL_MAX_IN_FLIGHT = 1`), enforced via `tokio::sync::Semaphore` with `try_acquire()` across both polling cycles and webhook-triggered checks.

4. **Default-OFF gate (`AUTENTIQUE_POLLING_ENABLED=false`):**
   - Added `autentique_polling_enabled: bool` (default `false`) to `PublicBookingConfig`, read from `AUTENTIQUE_POLLING_ENABLED`, and documented in `.env.example`.
   - `main.rs` spawns the 60-second scheduler tick only when **both** `AUTENTIQUE_ENABLED=true` and `AUTENTIQUE_POLLING_ENABLED=true`.
   - When `AUTENTIQUE_POLLING_ENABLED=false`, `run_autentique_poll_cycle` returns immediately with `disabled=true` (zero DB/API calls) and webhooks record `deferred_unverified_gate_off` without calling the API or changing state.

5. **Idempotency and log hygiene:**
   - Polling transitions use deterministic `dedup_key = "poll:{document_id}:{target_status}"` persisted in `webhook_events` (`UNIQUE (provider, dedup_key)`).
   - Existing `apply_signature_webhook_fields` refuses to regress `signed` back to `pending`/`expired`.
   - Audit logs emit only event tags, `booking_id`, counts (`signer_count`, `signed_count`, `rejected_count`), and `next_interval_secs` — zero tokens, raw payloads, or PII.

## 3. Known Limitations & Trade-offs

- **In-memory scheduler state:** `AdaptivePollScheduler` stores `first_seen_at`, `next_check_at`, and `consecutive_errors` in memory to avoid a schema migration in this slice. On process restart, pending bookings remain discoverable via `list_pending_contract_bookings` and fall back to `created_at` as their age anchor, so old contracts still map immediately to the 30 min / 120 min tiers.
- **Env var alignment note:** `PublicBookingConfig` / `AutentiqueAdapter` read `AUTENTIQUE_API_KEY`, while the standalone `AutentiqueClient::from_env()` in `backend/src/autentique.rs` reads `AUTENTIQUE_TOKEN`. Aligning those names and verifying live Autentique v2 GraphQL fields remains outside this PR.

## 4. Rollback

1. Set `AUTENTIQUE_POLLING_ENABLED=false` (and keep `AUTENTIQUE_ENABLED=false`) in server env; polling loop is not spawned and webhooks perform zero outbound API calls or state transitions.
2. If merged and code rollback is required, revert the merge commit on `main` only with Pedro's explicit approval (`git revert -m 1 <merge-commit-sha>`).
