<!--
[PT-BR]: Runbook e agenda proposta (ainda não aprovada) para testes controlados da integração InfinitePay sem cobrança real, mantendo os gates desligados fora da janela.
[EN-GB]: Runbook and proposed (not yet approved) schedule for controlled InfinitePay integration testing without real charges, keeping payment gates OFF outside the window.
[AI-CTX]:
@llm-context: Controlled test schedule and operational runbook at docs/runbooks/infinitepay-controlled-tests.md for issue #136.
@llm-invariant: InfinitePay has NO sandbox, NO API link cancellation, NO API refund, and NO webhook signature header; INFINITEPAY_ENABLED and INFINITEPAY_TEST_LINK_ENABLED MUST remain false by default and outside any explicitly approved window.
@llm-governance: Real test window date/time is NOT approved in this task; execution against live credentials requires explicit prior approval from Pedro and immanuel-kant review.
-->

# Runbook — InfinitePay Controlled Test Schedule & Gate Discipline (`#136`)

- **Issue:** `#136` (`chore(infinitepay): definir agenda e testes controlados`)
- **Status:** Draft schedule ready for Pedro's approval — **NO real test date/time is approved yet**
- **Current Gate State:**
  - `INFINITEPAY_ENABLED=false` (default OFF in `.env.example` and `PublicBookingConfig::default()`)
  - `INFINITEPAY_TEST_LINK_ENABLED=false` (default OFF in `.env.example` and `is_infinitepay_test_link_enabled()`)
  - `BOOKING_PUBLIC_ENABLED=false` (default OFF)

> [!IMPORTANT]
> **No real date or time window has been approved in this task.** Do **not** activate `INFINITEPAY_ENABLED` or `INFINITEPAY_TEST_LINK_ENABLED` in production, staging, or any versioned configuration file. Every live execution depends on subsequent explicit human approval by **Pedro**.

## 1. Confirmed Provider Constraints (from repository)

From [`backend/src/public_booking/providers/infinitepay.rs`](../../backend/src/public_booking/providers/infinitepay.rs):

1. **No sandbox environment:** Every `POST /links` call with live credentials creates a real checkout link.
2. **No API link cancellation:** Created links cannot be canceled via API. When `X-Api-Key` is configured, the adapter enforces `options.single_payment = true` and `options.valid_until = hold_expires_at` so links expire automatically.
3. **No API refund endpoint:** Refunds must be executed manually in the InfinitePay App or Web account.
4. **No cryptographic webhook signature:** Webhook payloads are **never** trusted on their own. State confirmation **always** requires an active `POST /payment_check` returning `success == true`, `paid == true`, matching `order_nsu`, and `amount_cents` / `paid_amount_cents` ≥ server-calculated minimum deposit.
5. **Restricted test-link endpoint (`POST /api/v1/admin/vault/infinitepay/test-link`):** Separate from `INFINITEPAY_ENABLED`, gated by `INFINITEPAY_TEST_LINK_ENABLED=false`, owner-only role, CSRF token, fixed amount `100` cents (`R$ 1,00`), fixed description `"Teste Tenório Fotografias"`, 60-second cooldown, and Vault-first credential resolution.

## 2. Proposed Controlled Test Window (Pending Pedro's Approval)

| Field | Value |
| :--- | :--- |
| **Window Date / Time (America/Fortaleza)** | **TBD — Pending explicit approval by Pedro** |
| **Max Duration** | Suggested: 30 minutes (operator stays online continuously) |
| **Environment** | Local/controlled operator session against `api-admin` only — **public booking (`BOOKING_PUBLIC_ENABLED`) stays `false`** |
| **Allowed Flow in Phase 1 (Zero Charge)** | Deterministic mock/offline tests only (runnable anytime, no approval needed to run locally) |
| **Allowed Flow in Phase 2 (Optional Live Link, Requires Approval)** | Single owner-only `POST /api/v1/admin/vault/infinitepay/test-link` (`R$ 1,00` fixed) with `INFINITEPAY_ENABLED=false` — **no payment required** unless Pedro explicitly approves a controlled real-value check |
| **Primary Approver** | **Pedro** (`pedro-almeida`) — sole owner authorized to approve date/time and temporary gate flip |
| **Review Gate** | `immanuel-kant` blocking review before any merge, deploy, or external activation |

## 3. Pre-conditions (Before Opening Any Window)

- [ ] Explicit written approval from **Pedro** specifying exact start/end date and time (`America/Fortaleza`), operator, and scope (link generation only vs. controlled `R$ 1,00` check).
- [ ] All deterministic mock tests green locally (see Section 6).
- [ ] Vault/environment configuration verified without printing secret values (`INFINITEPAY_HANDLE` required for `/payment_check`; `INFINITEPAY_API_KEY` optional for basic handle-only links, required for `options.single_payment`, `options.valid_until`, Pix discount, and assured installments).
- [ ] Open `TODO(verify-doc)` items in `backend/src/public_booking/providers/infinitepay.rs` acknowledged:
  - `webhook_url` vs. `webhook: { url, events }` acceptance for `refunded`/`canceled` events.
  - `options.discounts.pix` rounding/centavo rule for fractional values (e.g. `9.09`).
  - Exact `POST /links` response field names (`url` vs. `checkout_url`, `slug` vs. `invoice_slug`).
  - Exact webhook event discriminator field (`event` vs. `status` vs. `type`).
- [ ] Confirm `BOOKING_PUBLIC_ENABLED=false` and `INFINITEPAY_ENABLED=false` remain OFF during any standalone test-link check.
- [ ] Confirm rollback steps (Section 5) are ready and operator has direct access to stop/reset the gate and, if needed, access the InfinitePay App/Web account for manual refund.

## 4. Checklist — Before / During / After

### Before
- [ ] Confirm current branch/commit matches the reviewed version (`immanuel-kant` approved).
- [ ] Confirm baseline env state has `INFINITEPAY_ENABLED=false`, `INFINITEPAY_TEST_LINK_ENABLED=false`, `BOOKING_PUBLIC_ENABLED=false`.
- [ ] Record window start timestamp (`UTC` and `America/Fortaleza`) outside git (never commit secrets, real handles, or personal data).

### During
- [ ] Enable **only** the approved gate for the duration of the window (`INFINITEPAY_TEST_LINK_ENABLED=true` for standalone `R$ 1,00` test-link; keep `INFINITEPAY_ENABLED=false`).
- [ ] Verify owner-only auth and CSRF protection are active.
- [ ] Observe **confirmation-before-state**: no booking may transition to `confirmed` from a webhook payload alone without active `POST /payment_check` returning `success: true`, `paid: true`, matching `order_nsu`, and valid amount.
- [ ] Capture only redacted/non-PII evidence (HTTP status codes, `duplicate` boolean, `booking_status`, redacted audit action strings). Never log or commit `X-Api-Key`, handles, CPFs, emails, phones, or raw customer payloads.
- [ ] If any unexpected response, HTTP 5xx, `order_nsu` mismatch, underpayment alert, or secret leak risk occurs, **abort immediately** (Section 5).

### After (Mandatory Closeout)
- [ ] Immediately restore `INFINITEPAY_TEST_LINK_ENABLED=false` and verify `INFINITEPAY_ENABLED=false` and `BOOKING_PUBLIC_ENABLED=false`.
- [ ] Confirm fail-closed behavior after closeout (`403 Forbidden` on test-link endpoint when `INFINITEPAY_TEST_LINK_ENABLED=false`; `503 Service Unavailable` on booking checkout and webhook endpoints when `INFINITEPAY_ENABLED=false`).
- [ ] Run count-only log check (`grep -cE` returning `0`) ensuring no handle, API key, or PII leaked into logs.
- [ ] Record closeout timestamp and result summary in issue `#136` (redacted, no secrets or real link URLs if sensitive).
- [ ] If a real `R$ 1,00` payment was ever explicitly approved and completed, execute manual refund in the InfinitePay App/Web if applicable and record confirmation status only.

## 5. Go / No-Go Criteria & Rollback

### Go Criteria (to open an approved window)
- Pedro's explicit approval with date/time window is recorded.
- All automated mock tests in Section 6 pass locally.
- `INFINITEPAY_ENABLED=false` and `BOOKING_PUBLIC_ENABLED=false` remain OFF unless separately approved.
- Operator can immediately execute rollback.

### No-Go / Abort Triggers
- Missing or expired Pedro approval window.
- Any failing deterministic mock test.
- Unresolved credential decryption error in Vault (`decrypt_failed:DECRYPT_ERROR`).
- Unexpected `order_nsu` mismatch, underpayment, or unverified state transition.
- Any suspected exposure of handle, `X-Api-Key`, or customer PII in logs or responses.

### Abort / Rollback Procedure
1. Immediately set `INFINITEPAY_ENABLED=false` and `INFINITEPAY_TEST_LINK_ENABLED=false` (and keep `BOOKING_PUBLIC_ENABLED=false`) in the runtime environment.
2. Restart only the affected service if it caches env vars at boot (note: `INFINITEPAY_TEST_LINK_ENABLED` is read dynamically on each request).
3. Verify endpoints fail closed (`503` on `/api/booking/holds/{id}/checkout` and `/api/booking/webhooks/infinitepay`; `403` on `/api/v1/admin/vault/infinitepay/test-link`).
4. Note: InfinitePay has **no API link cancellation** — any live link already created remains valid only until `options.valid_until` (if created with `X-Api-Key`).
5. Note: InfinitePay has **no API refund endpoint** — any real payment requires manual refund via InfinitePay App/Web.
6. Run count-only grep on logs to confirm `0` occurrences of secrets or PII.

## 6. Gate-OFF Rule & Deterministic Mock Verification

**Rule:** Both `INFINITEPAY_ENABLED` and `INFINITEPAY_TEST_LINK_ENABLED` **must remain `false`** by default and outside any explicitly approved window.

Deterministic offline test commands (zero real network calls, zero real charges, zero real credentials):

```bash
cd backend
cargo test --test infinitepay_test_link_acceptance
cargo test --test public_booking_acceptance
```

What these suites prove:
- **Gate OFF (`INFINITEPAY_ENABLED=false`):** `InfinitePayAdapter` returns `ProviderError::Disabled` for both `create_deposit_checkout` and `check_payment`; HTTP routes return `503 Service Unavailable` with `0` provider calls.
- **Test-link Gate OFF / unset (`INFINITEPAY_TEST_LINK_ENABLED` unset or `false`):** `create_infinitepay_test_link` rejects with `403 Forbidden` and `0` provider calls.
- **Confirmation before state change:** Spoofed InfinitePay webhook with `paid: true` while `/payment_check` returns `paid: false` leaves booking at `awaiting_deposit`.
- **Failure / refusal:** `/payment_check` returning `success: false, paid: false` leaves booking at `awaiting_deposit`.
- **`order_nsu` mismatch:** `/payment_check` returning `paid: true` with a mismatched `order_nsu` is refused and leaves booking at `awaiting_deposit`.
- **Simulated success & fee pass-through:** Signed contract + active `/payment_check` with `paid: true`, matching `order_nsu`, and valid amount (`paid_amount >= expected_deposit`) transitions to `confirmed`.
- **Idempotency / replay:** Duplicate webhook returns `200 OK`, `duplicate: true`, makes `0` extra `/payment_check` calls, and preserves `confirmed` state.
- **Reversal / refund:** Refunded event confirmed via `/payment_check` transitions confirmed booking to `manual_review` with redacted alert log.
- **Credential isolation & zero leaks:** Vault-first resolution fails closed on decrypt error without falling back to env; errors and JSON responses never leak handle or API key.
