<!--
[PT-BR]: Especificação técnica do fluxo público de reserva com bloqueio temporário, assinatura Autentique e sinal de 50% via InfinitePay (desativado por padrão).
[EN-GB]: Technical specification for the default-OFF public booking flow with temporary slot holds, Autentique contract signature, and InfinitePay 50% card-base deposit.
[AI-CTX]:
@llm-context: Spec-first architecture contract at docs/specs/public-booking-flow.spec.md for the public booking module.
@llm-invariant: All feature flags default to false; prices computed strictly on server in integer cents; confirmed requires signed contract AND active payment_check paid==true; zero secrets or PII in logs.
@llm-security: Enforces constant-time Autentique HMAC verification, active InfinitePay payment_check verification, SELECT FOR UPDATE transitions, and strict idempotency.
-->

# Public Booking Flow Specification (`tenorio.fot.br`)

## 1. Scope & Non-Negotiable Invariants

This specification defines the production-safe, **default-OFF** public booking slice in `pedro-almeida/tenorio.fot.br`:

`Public booking form (real Calendar + DB availability) -> Temporary Hold -> Autentique Contract (gated) -> InfinitePay 50% Deposit (gated) -> Active Verification + Calendar Re-check -> Confirmation & "Fotografias" Event`

1. **Default-OFF Gates**: `BOOKING_PUBLIC_ENABLED`, `AUTENTIQUE_ENABLED`, `INFINITEPAY_ENABLED`, `GOOGLE_CALENDAR_ENABLED`, and `EXPIRATION_SWEEP_ENABLED` all default to `false`. When disabled, booking action endpoints fail closed (`503 Service Unavailable`) with zero external network calls, and `index.html` preserves the existing client-side WhatsApp quote flow (`#form-orcamento`).
2. **Server-Authoritative Pricing**: Every package price and deposit amount is computed exclusively on the server in `i64` integer cents from the authoritative catalog (`CatalogStore` / server constants). Any monetary or discount field injected by a client payload is ignored and logged as a redacted warning.
3. **50% Card-Base Deposit Rule**: Because InfinitePay Checkout always keeps `credit_card` enabled on payment links, `items[0].price` sent to InfinitePay `/links` is **always** 50% of the **card** package price (`16495`, `21995`, or `27495` cents) — never the cheaper Pix price. Optional Pix discounting is delegated solely to `INFINITEPAY_PIX_DISCOUNT_PERCENT` (`options.discounts.pix`) when an API key is configured.
4. **Dual Confirmation + Calendar Race Rule**: A booking reaches `confirmed` **only** when `contract_status == signed` **and** `payment_status == paid` (verified via active `POST /payment_check`, never from an unverified webhook body alone) while the hold has not expired, **and** (when `GOOGLE_CALENDAR_ENABLED=true`) an immediate pre-confirmation availability re-check on agenda `"Fotografias"` succeeds before creating the idempotent calendar event. If the slot became occupied in the meantime, the booking transitions to sticky `manual_review` instead of double-booking.
5. **Explicit Image-Use Authorization**: `image_use_consent` is a required explicit choice (`yes` / `no`, corresponding to UI `SIM` / `NÃO` with **no** default pre-selection), persisted with its own `image_use_consent_at` timestamp separately from general contract/terms acceptance (`terms_accepted`, `terms_accepted_at`, `terms_version`).
6. **Minor Protection (`< 18` Years)**: Age is computed on the server from `client_birth_date`. Clients under 18 cannot book alone: `guardian` metadata (`name`, 11-digit `cpf`, `email` and/or `phone`, `relationship`) is mandatory, and the legal guardian is included as a required signer (`SIGN`) in the contract payload.
7. **Zero PII / Zero Secret Leakage**: CPFs, full e-mails, full phone numbers, birth dates, API keys, webhook secrets, Google service-account credentials, other calendar event details, and raw webhook payloads are never written to logs or `Debug` output and are never echoed back by public endpoints.

---

## 2. Server-Side Authoritative Catalog & Deposit Table

All amounts are positive `i64` integer cents (`BRL`):

| Package Code | Catalog `item_id` | Treated Photos | Pix Total (`cents`) | Card Total (`cents`) | 50% Base Deposit (`cents`) | Extra Photo (`cents`, post-shoot only) |
| --- | --- | ---: | ---: | ---: | ---: | ---: |
| `essencial` | `pacote-essencial` | `20` | `29990` | `32990` | `16495` | `1000` |
| `completo` | `pacote-completo` | `35` | `39990` | `43990` | `21995` | `1000` |
| `premium` | `pacote-premium` | `50` | `49990` | `54990` | `27495` | `1000` |

- `expected_deposit_cents = (catalog_card_cents + 1) / 2`.
- Extra photos (`1000` cents each) are snapshot on the booking record for post-shoot balance reconciliation and are **never** included in the initial 50% deposit link.
- During `payment_check`:
  - Require `paid == true` and matching `order_nsu`.
  - Do **not** require `paid_amount == amount` (installment fee pass-through on credit cards makes `paid_amount > amount`).
  - Require `amount >= min_expected_amount_cents`, where `min_expected_amount_cents` equals `expected_deposit_cents` (or the floor-discounted Pix deposit cents when `INFINITEPAY_PIX_DISCOUNT_PERCENT` is configured and `capture_method == "pix"`).
  - Persist `deposit_paid_cents` (`paid_amount`), `deposit_invoice_amount_cents` (`amount`), and `deposit_capture_method` (`pix` | `credit_card` | `unknown`).

---

## 3. State Machine & Transactional Derivation

### 3.1 Status Enumerations

- `booking_status`: `draft` | `pending_signature` | `awaiting_deposit` | `confirmed` | `expired` | `canceled` | `manual_review`
- `contract_status`: `not_created` | `pending` | `signed` | `refused` | `expired` | `error`
- `payment_status`: `not_created` | `pending` | `paid` | `refunded` | `canceled` | `expired` | `failed`
- `calendar_sync_status`: `not_created` | `synced` | `conflict_manual_review` | `error`

### 3.2 Slot-Holding vs. Slot-Releasing States

- **Holds slot** (blocks overlapping bookings on `[slot_start_at, slot_end_at)`): `draft`, `pending_signature`, `awaiting_deposit`, `confirmed`, `manual_review`.
- **Releases slot**: `expired`, `canceled`.

### 3.3 Deterministic Transition Table (`SELECT ... FOR UPDATE`)

All state mutations lock the booking row (`SELECT ... FOR UPDATE` in PostgreSQL; exclusive write lock in memory) before deriving `booking_status`:

| Previous `booking_status` | `contract_status` | `payment_status` | Past `hold_expires_at`? | Next `booking_status` | Side Effects |
| --- | --- | --- | --- | --- | --- |
| `confirmed` | any except `refused` | `paid` (or duplicate/pending) | any | `confirmed` | Idempotent no-op; never regresses |
| `confirmed` | any | `refunded` or `canceled` | any | `manual_review` | Holds slot; emits redacted alert log |
| `confirmed` | `refused` | any | any | `manual_review` | Holds slot; emits redacted alert log |
| `manual_review` | any | any | any | `manual_review` | Sticky until human review; never auto-confirms |
| `expired` or `canceled` | any | `paid` or `refunded` | any | `manual_review` | Late payment alert; holds slot if free or flags conflict |
| `expired` or `canceled` | any | not `paid`/`refunded` | any | unchanged (`expired`/`canceled`) | Slot remains released |
| `draft` / `pending_signature` / `awaiting_deposit` | `signed` | `paid` | `false` | `confirmed` *(or `manual_review` on Calendar conflict)* | Re-checks `"Fotografias"` availability; if free, creates idempotent Calendar event (when enabled) and sets `confirmed_at`; if occupied, transitions to `manual_review` with redacted alert |
| `draft` / `pending_signature` / `awaiting_deposit` | `signed` | `paid` | `true` | `manual_review` | Payment after hold expiry; emits redacted alert; no Calendar event created |
| `draft` / `pending_signature` / `awaiting_deposit` | NOT `signed` | `paid` or `refunded` | any | `manual_review` | Paid before signature; holds slot, alerts, never auto-confirms, no Calendar event created |
| `draft` / `pending_signature` / `awaiting_deposit` | `refused` | NOT `paid`/`refunded` | any | `canceled` | Sets `canceled_at`; releases slot |
| `draft` / `pending_signature` / `awaiting_deposit` | `signed` | NOT `paid` | `false` | `awaiting_deposit` | Extends `hold_expires_at` by `HOLD_DEPOSIT_TTL_HOURS` on first sign |
| `draft` / `pending_signature` / `awaiting_deposit` | `signed` | NOT `paid` | `true` | `expired` | Keeps `contract_status = signed`; sets `expired_at`; releases slot |
| `draft` / `pending_signature` | `pending` | NOT `paid` | `false` | `pending_signature` | Awaits signature |
| `draft` / `pending_signature` | `not_created` / `pending` / `expired` / `error` | NOT `paid` | `true` | `expired` | Sets `expired_at`; releases slot |
| `draft` | `not_created` / `error` | NOT `paid` | `false` | `draft` | Initial hold |

---

## 4. Database Schema & Reversibility

- Forward migrations:
  - `backend/migrations/0009_public_booking_flow.sql` (base tables, loaded by `sqlx::migrate!("./migrations")`).
  - `backend/migrations/0010_public_booking_calendar.sql` (planned in Increment 3: adds `google_calendar_event_id TEXT NULL`, `calendar_sync_status TEXT NOT NULL DEFAULT 'not_created'`, `calendar_synced_at TIMESTAMPTZ NULL`, unique partial index on `google_calendar_event_id`, and extends `idempotency_keys.scope` check constraint with `'calendar_event_create'`).
- Rollback scripts:
  - `backend/sql/rollback/0009_public_booking_flow.down.sql`
  - `backend/sql/rollback/0010_public_booking_calendar.down.sql` (planned in Increment 3; drops calendar columns/index and restores prior `idempotency_keys.scope` constraint).
- Tables:
  1. `public_bookings`:
     - Identifiers & idempotency: `booking_id UUID PRIMARY KEY`, `idempotency_key TEXT NOT NULL UNIQUE`, `order_nsu TEXT NOT NULL UNIQUE`.
     - Slot & TTL: `slot_start_at TIMESTAMPTZ NOT NULL`, `slot_end_at TIMESTAMPTZ NOT NULL`, `slot_city TEXT NOT NULL`, `service_kind TEXT NOT NULL`, `notes TEXT NOT NULL DEFAULT ''`, `hold_expires_at TIMESTAMPTZ NOT NULL`.
     - Server-computed pricing snapshot: `package_code TEXT NOT NULL`, `catalog_version BIGINT NOT NULL`, `treated_photos INTEGER NOT NULL`, `catalog_pix_cents BIGINT NOT NULL`, `catalog_card_cents BIGINT NOT NULL`, `extra_photo_cents BIGINT NOT NULL`, `expected_deposit_cents BIGINT NOT NULL`, `pix_discount_percent_bps INTEGER NULL`, `deposit_invoice_amount_cents BIGINT NULL`, `deposit_paid_cents BIGINT NULL`, `deposit_installments INTEGER NULL`, `deposit_capture_method TEXT NULL`.
     - Statuses: `booking_status TEXT NOT NULL`, `contract_status TEXT NOT NULL`, `payment_status TEXT NOT NULL`, `calendar_sync_status TEXT NOT NULL DEFAULT 'not_created'`, `manual_review_reason TEXT NULL`.
     - Client & minor/guardian fields (protected, never logged): `client_name TEXT NOT NULL`, `client_cpf TEXT NOT NULL`, `client_email TEXT NOT NULL`, `client_phone TEXT NOT NULL`, `client_birth_date DATE NOT NULL`, `is_minor BOOLEAN NOT NULL`, `guardian_name TEXT NULL`, `guardian_cpf TEXT NULL`, `guardian_email TEXT NULL`, `guardian_phone TEXT NULL`, `guardian_relationship TEXT NULL` (with `CHECK` enforcing guardian presence when `is_minor = TRUE`).
     - Consents: `terms_accepted BOOLEAN NOT NULL CHECK (terms_accepted = TRUE)`, `terms_accepted_at TIMESTAMPTZ NOT NULL`, `terms_version TEXT NOT NULL`, `image_use_consent TEXT NOT NULL CHECK (image_use_consent IN ('yes', 'no'))`, `image_use_consent_at TIMESTAMPTZ NOT NULL`.
     - External provider references: `autentique_document_id TEXT NULL`, `autentique_signature_url TEXT NULL`, `contract_signed_at TIMESTAMPTZ NULL`, `infinitepay_slug TEXT NULL`, `infinitepay_transaction_nsu TEXT NULL`, `infinitepay_checkout_url TEXT NULL`, `infinitepay_receipt_url TEXT NULL`, `payment_verified_at TIMESTAMPTZ NULL`, `google_calendar_event_id TEXT NULL`, `calendar_synced_at TIMESTAMPTZ NULL`.
     - Lifecycle timestamps: `confirmed_at TIMESTAMPTZ NULL`, `expired_at TIMESTAMPTZ NULL`, `canceled_at TIMESTAMPTZ NULL`, `created_at TIMESTAMPTZ NOT NULL`, `updated_at TIMESTAMPTZ NOT NULL`.
  2. `idempotency_keys`:
     - `PRIMARY KEY (scope, idempotency_key)` where `scope IN ('booking_create', 'contract_create', 'checkout_create', 'calendar_event_create')`.
     - `booking_id UUID NOT NULL REFERENCES public_bookings(booking_id) ON DELETE CASCADE`, `request_fingerprint TEXT NOT NULL`, `created_at TIMESTAMPTZ NOT NULL`.
  3. `webhook_events`:
     - `event_id UUID PRIMARY KEY`, `provider TEXT NOT NULL CHECK (provider IN ('autentique', 'infinitepay'))`, `dedup_key TEXT NOT NULL`, `booking_id UUID NULL REFERENCES public_bookings(booking_id) ON DELETE SET NULL`, `event_kind TEXT NOT NULL`, `payload_sha256 TEXT NOT NULL`, `outcome TEXT NOT NULL`, `received_at TIMESTAMPTZ NOT NULL`, `UNIQUE (provider, dedup_key)`.

---

## 5. HTTP Endpoint Contracts

| Method & Path | Gate Required | Purpose |
| --- | --- | --- |
| `GET /api/booking/config` | None (always `200 OK`) | Returns non-secret feature booleans (`booking_public_enabled`, `autentique_enabled`, `infinitepay_enabled`, `google_calendar_enabled`) and authoritative public package/deposit cents. |
| `GET /api/booking/availability` | `BOOKING_PUBLIC_ENABLED=true` | Queries real availability for a requested `[from, to)` window by merging local active DB holds with Google Calendar `"Fotografias"` busy windows (when `GOOGLE_CALENDAR_ENABLED=true`). Returns **only** `free` / `occupied` slot status — never event titles, summaries, attendees, or descriptions. |
| `POST /api/booking/holds` | `BOOKING_PUBLIC_ENABLED=true` | Validates age/guardian, explicit `image_use_consent`, terms, and real slot availability (both DB holds and `"Fotografias"` Calendar when enabled); ignores tampered client prices; creates temporary hold idempotently. |
| `GET /api/booking/holds/{booking_id}` | `BOOKING_PUBLIC_ENABLED=true` | Returns PII-free public booking status, server pricing summary, `hold_expires_at`, and active `signature_url` / `checkout_url` / `receipt_url`. |
| `POST /api/booking/holds/{booking_id}/contract` | `BOOKING_PUBLIC_ENABLED=true` & `AUTENTIQUE_ENABLED=true` | Idempotently creates contract via `SignatureProvider` (including legal guardian signer when `is_minor`), transitioning to `pending_signature`. |
| `POST /api/booking/holds/{booking_id}/checkout` | `BOOKING_PUBLIC_ENABLED=true` & `INFINITEPAY_ENABLED=true` | Idempotently creates InfinitePay 50% card-base deposit link (`single_payment=true`, `valid_until=hold_expires_at` when API key set). |
| `POST /api/booking/webhooks/autentique` | `AUTENTIQUE_ENABLED=true` | Verifies constant-time HMAC-SHA256 on raw request bytes (`401` on missing/invalid signature), deduplicates in `webhook_events`, updates `contract_status` under row lock, triggers Calendar re-check/event creation only if `signed + paid`, returns `200 OK`. |
| `POST /api/booking/webhooks/infinitepay` | `INFINITEPAY_ENABLED=true` | Never trusts webhook body for confirmation; performs active `payment_check` (`paid == true`, matching `order_nsu`, `amount >= min_expected`), deduplicates, updates state under row lock, triggers Calendar re-check/event creation only if `signed + paid`, returns `200 OK`. |

Expiration sweep entrypoints:
- Library method: `PublicBookingService::run_expiration_sweep(now)`.
- CLI one-shot hook: `tenorio-zorya-backend --sweep-expired-holds`.
- Background periodic loop in `main.rs` gated by `EXPIRATION_SWEEP_ENABLED=true` (default `false`).

---

## 6. Environment Variables (Placeholders Only)

| Variable | Default | Notes |
| --- | --- | --- |
| `BOOKING_PUBLIC_ENABLED` | `false` | Master public booking gate |
| `AUTENTIQUE_ENABLED` | `false` | Autentique contract creation & webhook gate |
| `AUTENTIQUE_SANDBOX` | `true` | Passes `sandbox: true` on GraphQL `createDocument` |
| `AUTENTIQUE_API_URL` | `https://api.autentique.com.br/v2/graphql` | Autentique v2 GraphQL endpoint |
| `AUTENTIQUE_API_KEY` | *(unset)* | Server-only Bearer token |
| `AUTENTIQUE_WEBHOOK_SECRET` | *(unset)* | Server-only HMAC webhook secret |
| `INFINITEPAY_ENABLED` | `false` | InfinitePay checkout link & webhook gate |
| `INFINITEPAY_API_BASE_URL` | `https://api.checkout.infinitepay.io` | Official Checkout Integrado API base URL |
| `INFINITEPAY_HANDLE` | *(unset)* | Merchant InfiniteTag without leading `$` |
| `INFINITEPAY_API_KEY` | *(unset)* | Server-only `X-Api-Key` (`inchk_...`) enabling `options` |
| `INFINITEPAY_PIX_DISCOUNT_PERCENT` | *(unset)* | Optional Pix percentage discount (`0 < pct < 100`) |
| `INFINITEPAY_ASSURED_INSTALLMENTS` | `0` | `0..=12` fee-absorbed installments (`0` passes installment fees to buyer) |
| `GOOGLE_CALENDAR_ENABLED` | `false` | Google Calendar `"Fotografias"` availability & event creation gate |
| `GOOGLE_CALENDAR_API_BASE_URL` | `https://www.googleapis.com/calendar/v3` | Google Calendar API v3 base URL |
| `GOOGLE_CALENDAR_ID` | *(unset)* | Server-only Calendar ID for agenda `"Fotografias"` |
| `GOOGLE_CALENDAR_NAME` | `Fotografias` | Logical target calendar label (non-secret) |
| `GOOGLE_CALENDAR_SERVICE_ACCOUNT_JSON` | *(unset)* | Server-only service account credentials JSON or file path (never logged/committed) |
| `GOOGLE_CALENDAR_TIMEZONE` | `America/Fortaleza` | Default IANA timezone for availability and event timestamps |
| `PUBLIC_BASE_URL` | `https://example.invalid` | Used to build `redirect_url` and `webhook_url` |
| `HOLD_SIGNATURE_TTL_HOURS` | `24` | Hold TTL while awaiting contract signature |
| `HOLD_DEPOSIT_TTL_HOURS` | `24` | Hold TTL after signature while awaiting 50% deposit |
| `EXPIRATION_SWEEP_ENABLED` | `false` | Optional periodic background expiration sweep loop |

Operational provider constraint note: **InfinitePay Checkout Integrado has no sandbox environment, no API endpoint to cancel an already-created link (links expire only via `options.valid_until` when `X-Api-Key` is set), and no API refund endpoint (refunds are manual via the InfinitePay App or Web Dashboard).**

---

## 7. Google Calendar ("Fotografias") Integration Contract

### 7.1 Isolated Trait & Adapters (`backend/src/public_booking/providers/calendar.rs`)

- Trait `CalendarProvider`:
  - `query_busy_windows(start_at, end_at) -> Result<Vec<BusyWindow>, ProviderError>`
  - `create_confirmed_event(req: CreateCalendarEventRequest) -> Result<CreateCalendarEventResponse, ProviderError>`
- Concrete adapters:
  - `GoogleCalendarAdapter`: strictly gated behind `GOOGLE_CALENDAR_ENABLED=true`. Fails closed if disabled or if `GOOGLE_CALENDAR_ID` / `GOOGLE_CALENDAR_SERVICE_ACCOUNT_JSON` are missing. Never runs live network calls in tests.
  - `MockCalendarProvider`: deterministic in-memory mock used in unit/acceptance tests, supporting programmable busy windows, injected race-condition conflicts on the second availability check, and idempotent event creation keyed by `booking_id`.

### 7.2 Availability, Overlap Blocking & Privacy

- **Before offering any slot (`GET /api/booking/availability`) and before creating a hold (`POST /api/booking/holds`)**:
  - Query busy windows on agenda `"Fotografias"` for the requested time window (when `GOOGLE_CALENDAR_ENABLED=true`) and merge with local slot-holding bookings (`draft`, `pending_signature`, `awaiting_deposit`, `confirmed`, `manual_review`).
  - A candidate slot `[slot_start_at, slot_end_at)` is **occupied** if **any** busy window or local hold overlaps it (`existing_start < slot_end_at && existing_end > slot_start_at`).
- **Strict Privacy**: Public availability responses expose **only** `{ slot_start_at, slot_end_at, available: bool }` (or `status: "free" | "occupied"`). Event summaries, descriptions, locations, organizer/attendee emails, and Google event IDs are **never** returned to public clients or written to logs.

### 7.3 Confirmation Gate, Race-Condition Handling & Idempotency

- **Event Creation Precondition**: Create an event on agenda `"Fotografias"` **only** when `contract_status == signed` **and** `payment_status == paid` (active `payment_check` verified) and the hold has not expired. Holds, unsigned contracts, and unpaid bookings never create calendar events.
- **Pre-Confirmation Race Re-Check**:
  1. When a booking reaches `(signed, paid)` inside the `SELECT ... FOR UPDATE` confirmation flow (and `GOOGLE_CALENDAR_ENABLED=true`), immediately re-query `"Fotografias"` availability for `[slot_start_at, slot_end_at)` (excluding the booking's own deterministic event ID if retrying).
  2. If **any other** event now overlaps `[slot_start_at, slot_end_at)`, **do not** create a conflicting event and **do not** set `booking_status = confirmed`. Instead, set `booking_status = manual_review`, `calendar_sync_status = conflict_manual_review`, record a redacted `manual_review_reason`, and emit a redacted `ALERT` log.
  3. If the slot is free, call `CalendarProvider::create_confirmed_event` and persist `google_calendar_event_id`, `calendar_sync_status = synced`, `calendar_synced_at`, and `booking_status = confirmed`.
- **Idempotency Keyed by `booking_id`**:
  - Event creation is keyed deterministically by `booking_id` (both in `idempotency_keys` under scope `'calendar_event_create'` and via a deterministic Google Calendar event ID derived from `booking_id`, e.g., `tenoriobooking<hex32_of_uuid>` using valid base32hex/hex lowercase characters).
  - If `google_calendar_event_id` is already persisted on `public_bookings`, retries return the existing event ID without calling Google Calendar again.
  - If Google Calendar returns `409 Conflict` for the deterministic event ID belonging to the same `booking_id`, treat as idempotent success and persist the deterministic ID rather than creating a duplicate event.
- **Event Payload Hygiene**: Calendar event body contains only booking reference ID, package code, city, service kind, and time bounds — never CPF, birth date, or webhook/payment secrets.

---

## 8. Items Marked `TODO(verify-doc)` Before Live Provider Activation

All `TODO(verify-doc)` markers MUST live strictly inside provider adapters (`backend/src/public_booking/providers/`):

1. **Autentique Webhook HMAC Header & Encoding** (`providers/autentique.rs`): Confirm exact HTTP signature header name (`X-Autentique-Signature` vs. `X-Hub-Signature-256`) and whether the hex HMAC-SHA256 digest carries a `sha256=` prefix in live Autentique v2 webhook deliveries.
2. **Autentique GraphQL `createDocument` Multipart & Signer CPF Fields** (`providers/autentique.rs`): Confirm exact `SignerInput` field names for CPF enforcement / delivery method (`email` vs. `phone`/`delivery_method`) and multipart HTML/PDF upload MIME expectations on `POST https://api.autentique.com.br/v2/graphql`.
3. **Autentique Signature URL Field** (`providers/autentique.rs`): Confirm whether `createDocument.signatures[].link.short_link` is populated immediately on document creation or requires a follow-up `createLinkToSignature` mutation depending on delivery mode.
4. **Autentique Webhook Event Payload Shape** (`providers/autentique.rs`): Confirm exact JSON paths for event ID, event type strings (`signature.accepted` / `document.finished` / `signature.rejected`), and multi-signer completion flag when both minor/client and legal guardian sign.
5. **InfinitePay `options.discounts.pix` Rounding Rule** (`providers/infinitepay.rs`): Confirm exact centavo rounding behavior (floor vs. half-up) and whether `/payment_check` reports `amount` pre-discount or post-discount when `options.discounts.pix` uses a fractional percentage such as `9.09`.
6. **InfinitePay `/links` Response & `webhook` Event Discriminator Fields** (`providers/infinitepay.rs`): Confirm exact JSON field names returned by `POST /links` (`url` vs. `checkout_url` + `slug`) and exact event discriminator field name in webhook notifications when subscribing via `webhook: { url, events: ["paid", "refunded", "canceled", "payment_failed"] }` vs. `webhook_url`.
7. **Google Calendar `freeBusy.query` & `events.insert` Live Fields** (`providers/calendar.rs`): Confirm exact `freeBusy.query` request/response timezone & error envelope (`calendars[id].busy` and `calendars[id].errors`), exact `events.insert` deterministic `id` validation rules (`[a-v0-9]{5,1024}`) + `409` conflict semantics, and OAuth2 service-account JWT assertion token exchange (`https://oauth2.googleapis.com/token`, scope `https://www.googleapis.com/auth/calendar`).

---

## 9. Increment 3 Audit Verification & Correction Checklist

| # | Audit Requirement | Target Implementation Files | Target Tests | Increment 3 Action |
| --- | --- | --- | --- | --- |
| 1 | Server-side price & 50% card-base deposit authority in integer cents; client totals ignored | `backend/src/public_booking/{models,service}.rs`, `assets/js/public-booking.js` | `backend/tests/public_booking_acceptance.rs` (T1), `scripts/test-public-booking.mjs` | Verify no client price/discount field can alter `expected_deposit_cents` |
| 2 | `confirmed` ONLY when `signed` AND active `payment_check` `paid == true` (+ Calendar re-check when enabled) | `backend/src/public_booking/{models,service,store,postgres}.rs` | `public_booking_acceptance.rs` (T6, T7, Calendar tests) | Verify transition table + wire Calendar pre-confirm re-check |
| 3 | Exact state transitions (`paid` without `signed` -> `manual_review`; `signed` without `paid` -> `awaiting_deposit` -> `expired`; payment after `expired`/`canceled` -> `manual_review`) | `backend/src/public_booking/{models,service,store,postgres}.rs` | `public_booking_acceptance.rs` (T7, T8) | Verify both InMemory and Postgres stores match spec §3.3 identically |
| 4 | Constant-time raw-body HMAC on Autentique; never trust InfinitePay webhook without active `payment_check` | `backend/src/public_booking/providers/{autentique,infinitepay}.rs`, `routes.rs`, `service.rs` | `public_booking_acceptance.rs` (T6) | Verify raw body bytes passed before JSON parse and constant-time compare |
| 5 | Idempotency (`booking_create`, `contract_create`, `checkout_create`, `calendar_event_create`), `UNIQUE (provider, dedup_key)`, `200 OK` on duplicate/out-of-order webhooks, no regression from `confirmed` except `refunded`/`canceled` -> `manual_review` | `backend/migrations/0009_*.sql`, `0010_*.sql`, `store.rs`, `postgres.rs`, `service.rs` | `public_booking_acceptance.rs` (T5, T7, Calendar idempotency test) | Add `'calendar_event_create'` scope and verify all 4 idempotency scopes |
| 6 | Explicit `SIM`/`NÃO` image-use consent, no default pre-selection, stored separately with timestamp | `index.html`, `assets/js/public-booking.js`, `models.rs`, `service.rs`, `0009_*.sql` | `public_booking_acceptance.rs` (T2), `scripts/test-public-booking.mjs` | Verify unchecked default in HTML/JS and server rejection of missing/null |
| 7 | Minor (`< 18`) requires legal guardian fields & guardian as mandatory contract signer | `index.html`, `assets/js/public-booking.js`, `models.rs`, `service.rs`, `providers/autentique.rs` | `public_booking_acceptance.rs` (T3), `scripts/test-public-booking.mjs` | Verify server-clock age check and guardian signer inclusion |
| 8 | Log redaction: zero CPF, full email/phone, secrets, or sensitive payloads in logs/Debug | `backend/src/public_booking/redaction.rs`, `service.rs`, `providers/*.rs` | `public_booking_acceptance.rs` (T9) | Verify Calendar credentials and event details are also redacted/never logged |
| 9 | Reversible migrations (`UP -> DOWN -> UP`) and `SELECT ... FOR UPDATE` transactions | `backend/migrations/{0009,0010}_*.sql`, `backend/sql/rollback/{0009,0010}_*.down.sql`, `postgres.rs` | `public_booking_acceptance.rs` (PG test) | Add reversible `0010` migration/rollback and verify `SELECT ... FOR UPDATE` on all transitions |
| 10 | `TODO(verify-doc)` strictly inside provider adapters only | `backend/src/public_booking/models.rs`, `providers/{autentique,infinitepay,calendar}.rs` | Static `rg` audit | Move `TODO(verify-doc)` comment out of `models.rs:153` into `providers/infinitepay.rs` |
| 11 | Google Calendar `"Fotografias"` availability, overlap blocking, privacy, default-OFF gate, race -> `manual_review`, idempotent event creation | `backend/src/public_booking/providers/calendar.rs`, `models.rs`, `service.rs`, `routes.rs`, `store.rs`, `postgres.rs` | New Calendar mock tests in `public_booking_acceptance.rs` | Implement `CalendarProvider`, `GoogleCalendarAdapter`, `MockCalendarProvider`, and `/api/booking/availability` |

