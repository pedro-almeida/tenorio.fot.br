<!--
[PT-BR]: Runbook conciso de contratos de webhook da WhatsApp Cloud API (verificação GET, HMAC SHA-256, janela de 24h/templates e payloads sintéticos isolados).
[EN-GB]: Concise WhatsApp Cloud API webhook contract runbook (GET verification, X-Hub-Signature-256 HMAC SHA-256 validation, 24h window/template rules, and synthetic-only payloads).
[AI-CTX]:
@llm-context: Isolated webhook contract runbook for Tenório Fotografia / Mriya2 architecture (Rust + PostgreSQL, no Docker, no SSO, no cross-system DB reads).
@llm-invariant: Synthetic-only fixtures; zero real phone numbers, zero literal personal data, zero secrets in git, zero live WhatsApp API calls.
@llm-security: Enforces constant-time verify_token and X-Hub-Signature-256 HMAC SHA-256 verification over raw bytes before payload processing.
-->

# Runbook — WhatsApp Cloud API Webhook Contracts

## 1. Scope & Mriya2 Boundaries

- **Architecture:** Isolated Rust + PostgreSQL service only. No Docker, no SSO, no shared sessions, no cross-system DB reads. Any operator authentication uses Argon2id.
- **Safety Locks:** Default-OFF / documentation and synthetic contract phase only. Zero live Meta/WhatsApp API calls, zero real phone numbers, zero literal personal data, zero secrets committed to git, zero outbound sends or prospecting.
- **Fixtures & Tests:** Synthetic-only contract fixtures live in [`docs/fixtures/whatsapp-webhook-contracts.json`](../fixtures/whatsapp-webhook-contracts.json) and are validated by [`scripts/test-whatsapp-webhook-contracts.mjs`](../../scripts/test-whatsapp-webhook-contracts.mjs).

---

## 2. `GET` Webhook Verification Handshake

Meta verifies the webhook endpoint with a `GET` request carrying three query parameters:

| Parameter | Expected Value | Failure Status |
| --- | --- | --- |
| `hub.mode` | Exact string `subscribe` | `403 Forbidden` (or `400 Bad Request` if missing) |
| `hub.verify_token` | Must match `WHATSAPP_VERIFY_TOKEN` (env-only) via constant-time comparison | `403 Forbidden` |
| `hub.challenge` | Non-empty opaque challenge string echoed verbatim as `text/plain` | `400 Bad Request` if missing |

**Rules:**
1. Never log `hub.verify_token` or `WHATSAPP_VERIFY_TOKEN`.
2. Return HTTP `200 OK` with the raw `hub.challenge` body only when both `hub.mode === "subscribe"` and the constant-time token check succeed.

---

## 3. `POST` `X-Hub-Signature-256` HMAC SHA-256 Validation

Every inbound `POST` webhook delivery from Meta includes the `X-Hub-Signature-256` header in the format `sha256=<lowercase_hex_digest>`.

**Validation order (mandatory before JSON parsing or DB writes):**
1. Read the **exact raw request body bytes** (do not re-serialize parsed JSON).
2. Confirm `X-Hub-Signature-256` is present, starts with `sha256=`, and contains a 64-character hex digest.
3. Compute `HMAC-SHA256(key = WHATSAPP_APP_SECRET, message = raw_body_bytes)` where `WHATSAPP_APP_SECRET` is loaded exclusively from environment variables.
4. Compare the expected digest and received digest using a **constant-time** comparison (`timingSafeEqual` / `subtle::ConstantTimeEq`).
5. Reject missing, malformed, or mismatched signatures with HTTP `401 Unauthorized` (or `403 Forbidden`) and zero side effects.
6. Acknowledge valid payloads quickly with HTTP `200 OK` and enforce idempotency on `messages[].id` / `statuses[].id`.

---

## 4. 24-Hour Customer Service Window & Template Rules

- **Inbound-initiated 24h window:** A free-form session reply is permitted **only** within 24 hours (`<= 86,400` seconds) of the customer's last inbound message timestamp.
- **Outside the 24h window (`> 86,400` seconds):** Free-form messages are prohibited. Only pre-approved Meta message templates may be sent, and only with documented customer opt-in.
- **No cold prospecting:** Unsolicited outbound messages are forbidden. All outbound dispatch remains disabled/locked in this phase.

---

## 5. Synthetic-Only Mock Payloads

All contract fixtures in [`docs/fixtures/whatsapp-webhook-contracts.json`](../fixtures/whatsapp-webhook-contracts.json) use strictly synthetic identifiers:
- Synthetic WABA / phone number IDs (`waba_synthetic_0001`, `phone_id_synthetic_0001`).
- Synthetic E.164-like dummy numbers (`5500900000001`, `5500900000002` — reserved `00` area code, never real numbers).
- Synthetic message/status IDs (`wamid.SYNTHETIC_INBOUND_0001`, `wamid.SYNTHETIC_STATUS_0001`).
- Synthetic test-only HMAC secret (`synthetic_test_app_secret_not_real`) used solely inside unit tests.

---

## 6. Implemented Mock-Mode Backend (`feat/whatsapp_ai_gateway_mock`)

- **Migration:** `backend/migrations/0018_whatsapp_ai_gateway.sql` (`whatsapp_conversations`, `whatsapp_messages`, `whatsapp_webhook_events`, `whatsapp_ai_drafts`, `whatsapp_outbox`, `whatsapp_audit_log`).
- **Public Webhook Routes:** `GET` and `POST /api/v1/whatsapp/webhook` (constant-time `hub.verify_token` and raw-body `X-Hub-Signature-256` HMAC-SHA256).
- **Authenticated Admin Routes (session + CSRF + RBAC):**
  - `GET /api/v1/whatsapp/conversations`
  - `GET /api/v1/whatsapp/conversations/{conversation_id}`
  - `PATCH /api/v1/whatsapp/conversations/{conversation_id}/opt-in`
  - `POST /api/v1/whatsapp/drafts/{draft_id}/decide`
  - `POST /api/v1/whatsapp/drafts/{draft_id}/enqueue`
  - `POST /api/v1/whatsapp/outbox/process`
- **Safety Locks Active:** `WHATSAPP_MOCK_MODE=true`, `WHATSAPP_LIVE_SEND_ENABLED=false`, `WHATSAPP_ALLOW_UNSIGNED_WEBHOOK_MOCK=false`. AI generates `pending_approval` drafts only using the local deterministic provider and never auto-sends.

## 7. Remaining Human Gates Before Live Production

1. Meta Developer App creation and Business verification.
2. Dedicated WhatsApp Business Account (WABA) and phone number registration.
3. Production `WHATSAPP_VERIFY_TOKEN`, `WHATSAPP_APP_SECRET`, and system-user `WHATSAPP_ACCESS_TOKEN` provisioned exclusively in server environment variables.
4. Meta-approved message templates (`pt_BR`) for outside-24h follow-ups.
5. Explicit customer opt-in workflow and Pedro's explicit approval before enabling `WHATSAPP_LIVE_SEND_ENABLED=true` or deploying.

## 8. Fast Verification Commands

```bash
node scripts/check-consent.mjs
node --test scripts/test-whatsapp-webhook-contracts.mjs
cargo test --manifest-path backend/Cargo.toml --test whatsapp_acceptance
```
