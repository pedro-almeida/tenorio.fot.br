<!--
[PT-BR]: Roteiro operacional passo a passo da primeira reserva real (sem transação executada), com verificações, pontos de parada, critérios de confirmação, cancelamento e suporte.
[EN-GB]: Step-by-step operational runbook for the first real booking (zero transactions executed), with verification checks, stop points, confirmation, cancellation, and support criteria.
[AI-CTX]:
@llm-context: Operational runbook at docs/runbooks/first-real-booking-runbook.md for issue #181 (second wave).
@llm-invariant: Zero real transactions, zero real PII/financial data, zero secrets; all public booking feature flags remain false by default until explicit approval by Pedro.
@llm-governance: Execution against live providers requires explicit prior approval from Pedro, approved window, and immanuel-kant review; no DNS or deploy actions covered here.
-->

# Runbook — First Real Booking (No Transaction Executed) (`#181`)

- **Issue:** `#181` (`docs(reserva): roteiro da primeira reserva real sem transação (segunda onda)`)
- **Context:** Aligned with [`docs/specs/public-booking-flow.spec.md`](../specs/public-booking-flow.spec.md) and [`docs/runbooks/infinitepay-controlled-tests.md`](infinitepay-controlled-tests.md).
- **Status:** Draft operational runbook for review — **zero real bookings or payments executed**
- **Current Gate State (all default OFF):**
  - `BOOKING_PUBLIC_ENABLED=false`
  - `AUTENTIQUE_ENABLED=false`
  - `INFINITEPAY_ENABLED=false`
  - `GOOGLE_CALENDAR_ENABLED=false`
  - `EXPIRATION_SWEEP_ENABLED=false`

> [!IMPORTANT]
> This document contains **no real personal data, no real financial data, no real credentials, and no executed transactions**. It is a reviewable procedure with mandatory stop points before any live activation.

## 1. Pre-conditions (Stop Point 0 — Do Not Proceed Without All Items)

- [ ] Explicit written approval from **Pedro** specifying the exact date/time window (`America/Fortaleza`), operator, and scope.
- [ ] `immanuel-kant` review approved for the exact commit/branch running the service.
- [ ] Vault/environment secrets configured out-of-band (never pasted in chat, logs, or git).
- [ ] All default-OFF gates verified before the window opens:
  - `BOOKING_PUBLIC_ENABLED=false`
  - `AUTENTIQUE_ENABLED=false`
  - `INFINITEPAY_ENABLED=false`
  - `GOOGLE_CALENDAR_ENABLED=false`
  - `EXPIRATION_SWEEP_ENABLED=false`
- [ ] Deterministic offline acceptance tests pass locally or in CI (Section 6).
- [ ] Operator has direct access to:
  1. Disable the feature flags and restart the service if needed.
  2. The **Autentique** dashboard (to inspect/void a contract manually if needed).
  3. The **InfinitePay** App/Web account (remember: **no API link cancellation** and **no API refund**).
  4. The **"Fotografias"** Google Calendar (to inspect for slot conflicts).

## 2. Step-by-Step Procedure & Mandatory Stop Points

All example values below are **synthetic placeholders** (no real client data).

### Step 1 — Verify Config & Availability (Read-Only)
1. Call `GET /api/booking/config` and confirm:
   - Returns `200 OK` with expected non-secret feature booleans and server-authoritative package/deposit cents (`16495`, `24995`, or `32995` cents for 50% card-base deposit).
2. With `BOOKING_PUBLIC_ENABLED=true` (only inside the approved window), call `GET /api/booking/availability?from=<ISO>&to=<ISO>`.
   - Verify it returns **only** `free` / `occupied` slot status — no event titles, summaries, attendees, or descriptions.
- **Stop Point 1:** If prices do not match the catalog or any private calendar detail appears in the response, **abort immediately** and restore gates to `false`.

### Step 2 — Create Temporary Hold
1. Submit `POST /api/booking/holds` with synthetic/approved test booking payload:
   - Valid `client_birth_date` (if `< 18` years, mandatory `guardian` metadata must be present).
   - Explicit `image_use_consent` (`yes` or `no`, never pre-selected by default).
   - Explicit `terms_accepted: true` with `terms_version`.
   - Confirm any tampered client monetary field is ignored by the server.
2. Verify `GET /api/booking/holds/{booking_id}` returns `200 OK`, PII-free status (`draft`), server pricing snapshot, and `hold_expires_at`.
- **Stop Point 2:** If a minor booking is accepted without guardian fields, or if a tampered client price is honored, **abort immediately**.

### Step 3 — Generate Contract (Autentique)
1. Only with `AUTENTIQUE_ENABLED=true`, call `POST /api/booking/holds/{booking_id}/contract`.
2. Confirm:
   - `booking_status` transitions to `pending_signature`.
   - `contract_status` is `pending` and `signature_url` is present.
   - If `is_minor == true`, the legal guardian is listed as a required signer (`SIGN`).
3. Confirm signature via webhook or polling until `contract_status == signed` and `booking_status == awaiting_deposit` (with `hold_expires_at` extended by `HOLD_DEPOSIT_TTL_HOURS`).
- **Stop Point 3:** Do **not** proceed to deposit checkout until `contract_status == signed` is persisted on the server.

### Step 4 — Generate 50% Card-Base Deposit Checkout (InfinitePay)
1. Only with `INFINITEPAY_ENABLED=true`, call `POST /api/booking/holds/{booking_id}/checkout`.
2. Confirm:
   - `items[0].price` equals 50% of the **card** package price (`16495`, `24995`, or `32995` cents), never the Pix price.
   - `order_nsu` matches the booking record.
   - If `X-Api-Key` is configured, `options.single_payment = true` and `options.valid_until = hold_expires_at`.
- **Stop Point 4 (Before Any Real Payment):** Stop and confirm with Pedro whether this window authorizes a real payment or link-generation check only. Never execute a real charge without explicit approval.

### Step 5 — Verify Payment & Confirm Booking
1. When payment is completed (in an explicitly approved real-value check), never trust the webhook body alone.
2. Confirm the backend performs an active `POST /payment_check` returning:
   - `success == true`
   - `paid == true`
   - matching `order_nsu`
   - `amount >= min_expected_amount_cents` (note: credit card installment pass-through may make `paid_amount > amount`).
3. Confirm pre-confirmation Google Calendar `"Fotografias"` re-check succeeds (if `GOOGLE_CALENDAR_ENABLED=true`).
4. Verify `booking_status == confirmed` and `confirmed_at` is set.
5. Verify replay idempotency: a duplicate webhook returns `200 OK`, `duplicate: true`, makes `0` extra `/payment_check` calls, and keeps `confirmed`.

### Step 6 — Mandatory Closeout (After Window)
1. Restore all temporary gates to `false` (unless Pedro explicitly approves ongoing operation).
2. Verify fail-closed behavior (`503 Service Unavailable` when gates are `false`).
3. Run count-only log check (`grep -cE` returning `0`) confirming zero secrets, handles, CPFs, emails, phones, or raw webhook payloads leaked into logs.
4. Record redacted summary (timestamps, HTTP statuses, final `booking_status`) on the tracking issue — never commit PII or real link URLs.

## 3. Confirmation Criteria

A booking is considered **confirmed** **only** when **all** of the following hold simultaneously:
- `contract_status == signed` (verified from Autentique).
- `payment_status == paid` (verified via active `POST /payment_check`, never webhook alone).
- `order_nsu` matches and `amount >= min_expected_amount_cents`.
- `hold_expires_at` has not elapsed at confirmation time.
- When `GOOGLE_CALENDAR_ENABLED=true`, the immediate pre-confirmation `"Fotografias"` availability re-check passes and the idempotent event is created.

## 4. Cancellation, Expiration & Manual Review Criteria

| Scenario | Resulting State | Slot Effect | Required Action |
| :--- | :--- | :--- | :--- |
| Contract refused before payment | `canceled` | Released | Notify client via official support channel; no refund needed. |
| Hold TTL expires before signature or payment | `expired` | Released | Client must start a new hold to re-book. |
| Paid **before** contract signature | `manual_review` (sticky) | Held | Do **not** auto-confirm. Review manually; either collect signature or refund manually via InfinitePay App/Web. |
| Paid **after** hold expiry | `manual_review` (sticky) | Held if free / flagged | Check calendar manually; confirm manually or refund manually via InfinitePay App/Web. |
| Calendar conflict at confirmation time | `manual_review` (sticky) | Held | Resolve double-booking manually with client before creating event. |
| Refunded or canceled payment after `confirmed` | `manual_review` (sticky) | Held | Verify in InfinitePay App/Web and decide whether to cancel booking and release slot. |
| Contract refused after `confirmed` | `manual_review` (sticky) | Held | Contact client and resolve contract/refund manually. |

> [!WARNING]
> InfinitePay has **no API link cancellation** and **no API refund endpoint**. Any real refund must be executed manually in the InfinitePay App/Web account.

## 5. Support & Escalation Procedure

1. **Client-facing channel:** Official WhatsApp channel configured in `SITE_CONFIG` (`assets/js/main.js`) — do **not** publish a personal e-mail.
2. **Minimum info to request from client for support:**
   - First name and booking date/time (`America/Fortaleza`).
   - Last 4 digits or truncated `booking_id` / `order_nsu` (never request full card numbers, CVV, or passwords).
3. **Escalation triggers (assign directly to Pedro):**
   - Any booking in sticky `manual_review`.
   - Any request for cancellation or refund of a paid deposit.
   - Any suspected duplicate charge, `order_nsu` mismatch, or underpayment.
   - Any suspected PII or secret exposure in logs or responses.
4. **Incident logging rule:** Record only redacted metadata (timestamp, HTTP status, `booking_status`, `duplicate` boolean, redacted error code).

## 6. Offline Validation (Zero Network, Zero Real Transactions)

Run from `backend/`:

```bash
cargo test --test public_booking_acceptance
cargo test --test infinitepay_test_link_acceptance
```

And from the repository root:

```bash
node scripts/check-consent.mjs
```
