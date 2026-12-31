<!--
[PT-BR]: ADR 0001 registrando a decisão final de consolidar o webhook oficial endurecido da Autentique no api-admin, mantendo polling como fallback e todos os gates desligados.
[EN-GB]: ADR 0001 recording the final decision to consolidate the hardened official Autentique webhook in api-admin, keeping polling as fallback and all gates disabled.
[AI-CTX]:
@llm-context: Architecture Decision Record at docs/decisions/0001-autentique-final-webhook-endpoint.md for issue #133.
@llm-invariant: AUTENTIQUE_ENABLED remains false by default; zero real secrets, hosts, or unverified provider claims; polling remains the fallback and test endpoint is retired.
@llm-governance: Separates confirmed repository facts from pending Pedro/live confirmations (account plan, live secret provisioning, live HMAC/payload verification, issues #132/#134/#135).
-->

# ADR 0001 — Final Autentique Webhook Endpoint Consolidation (`#133`)

- **Status:** Proposed / Ready for Pedro review (**gates remain `false`**)
- **Date:** 2026-12-31
- **Issue:** `Refs #133` (`feat(autentique): decidir e consolidar o endpoint final`)
- **Depends on / Related:** `#126` (strict raw-hex HMAC header), `#129`/`#130`/`#131` (temporary test endpoint proven, rolled back, and retired), `#132` (minimal public-edge Nginx persistence), `#134` (active API confirmation before state transition — untouched), `#135` (legal review — untouched)

## 1. Decision

**Adopt the hardened official webhook endpoint `POST /api/booking/webhooks/autentique` on the `api-admin` backend as the single final Autentique webhook path**, with the existing Autentique GraphQL document query (`AutentiqueClient::document_is_fully_signed` in `backend/src/autentique.rs`, to be wired as active confirmation in `#134`) retained as the **fallback/confirmation mechanism**.

Options considered:
1. **Official hardened HMAC webhook in `api-admin` + polling/query fallback (Selected):** Lowest latency for signature notifications, enforces constant-time raw-body HMAC-SHA256, keeps polling/active API query as fallback so webhooks alone never become a single point of failure.
2. **Pure polling only:** Avoids exposing a webhook route, but adds delay and unnecessary API calls. Kept as fallback only.
3. **Manual panel-only tracking:** Does not scale for automated public booking state transitions. Rejected as primary path.
4. **Temporary test endpoint (`POST /api/booking/webhooks/autentique-test/{secret}`):** Retired and removed following `#131` closure on 2026-12-30.

**No feature gate is enabled by this decision.** `AUTENTIQUE_ENABLED` remains `false` by default until Pedro confirms the pending items below and explicitly approves enabling it.

## 2. Hardening Enforced on `POST /api/booking/webhooks/autentique`

- **Fail-closed default-OFF gate:** `PublicBookingConfig::default().autentique_enabled` is `false`; requests fail closed with `503 Service Unavailable` and zero side effects.
- **Method & CSRF boundary:** Route accepts `POST` only (`405` otherwise); `security.rs` exempts only exact `POST /api/booking/webhooks/autentique` (alongside existing InfinitePay/WhatsApp paths) from browser Origin/CSRF requirements and rejects foreign `Origin` headers. The former `autentique-test` prefix exception is removed.
- **Strict `Content-Type`:** Accepts `application/json` (optional `; charset=utf-8`, case-insensitive) only; rejects others with generic `400 Bad Request` (`"invalid webhook content type"`).
- **Body size limit:** Enforces `MAX_AUTENTIQUE_WEBHOOK_BYTES` (64 KiB = 65536 bytes) both at the Axum route (`DefaultBodyLimit::max`) and before HMAC calculation inside `ingest_autentique_webhook`.
- **Single strict HMAC-SHA256 header:** Reads raw request bytes before JSON parsing, rejects duplicate `x-autentique-signature` headers, rejects `sha256=` prefixes and alias headers (`x-hub-signature-256`, `x-webhook-signature`), and compares the 64-char hex digest in constant time (`subtle::ConstantTimeEq`).
- **Generic errors & secret hygiene:** Missing/unset `AUTENTIQUE_WEBHOOK_SECRET` returns generic `503` (`"webhook authentication is unavailable"`) without exposing environment variable names. Malformed/non-object JSON returns generic `400` (`"invalid webhook payload"`) without exposing schema details. Invalid/missing/duplicate signatures return generic `401` (`"invalid webhook signature"`).
- **Idempotency & replay safety:** Existing `dedup_key` (`event.id` or `"{document_id}:{event_kind}:{payload_sha256}"`) enforced via `UNIQUE (provider, dedup_key)` in `webhook_events`; duplicates return `200 OK` with `duplicate: true` and do not regress state or re-trigger Calendar sync.
- **Redacted logs:** `PublicBookingConfig` `Debug` output redacts `autentique_webhook_secret`; `redaction.rs` redacts `x-autentique-signature`; webhook logs omit secrets, raw bodies, and PII.

## 3. Confirmed Repository Facts vs. Pending Owner Confirmations

### Confirmed in repository
- Issue `#131` closed: test proven and rollback completed on 2026-12-30 (`AUTENTIQUE_WEBHOOK_TEST_ENABLED=false`, test endpoint removed from live, test secret cleared, official code preserved, generic `404`, grep `0`).
- `.env.example` and `PublicBookingConfig::default()` keep `AUTENTIQUE_ENABLED=false` and `BOOKING_PUBLIC_ENABLED=false`.
- `AUTENTIQUE_WEBHOOK_SECRET` is loaded strictly from server env via `read_non_placeholder_env("AUTENTIQUE_WEBHOOK_SECRET")` (`backend/src/public_booking/models.rs`); `docs/admin-integrations-vault.md` lists `autentique` among the 6 vault integrations.
- `AUTENTIQUE_SANDBOX` defaults to `true` in `PublicBookingConfig::default()` (`backend/src/public_booking/models.rs`), whereas the standalone `AutentiqueClient::from_env()` (`backend/src/autentique.rs`) defaults `AUTENTIQUE_SANDBOX` to `false` when unset.
- Strict `x-autentique-signature` raw 64-hex HMAC verification is implemented in `backend/src/public_booking/providers/autentique.rs` (PR `#126`).
- Minimal public-edge Nginx template (`infra/nginx/public-edge-minimal.conf.template`, issue `#132`) keeps `proxy_pass` commented/disabled pending live config validation.

### Pending confirmation by Pedro (NOT confirmed in repo)
- **Autentique plan:** Confirm whether the active Autentique subscription/plan includes production webhooks, API quota, and sandbox access.
- **Live webhook secret provisioning:** Confirm where the official `AUTENTIQUE_WEBHOOK_SECRET` will be provisioned on the VPS (env file vs. integrations vault) — never commit or expose the value.
- **Live HMAC header & encoding (`TODO(verify-doc)` #1):** Confirm in real Autentique v2 deliveries whether the header is exactly `x-autentique-signature` carrying a raw 64-hex digest with no `sha256=` prefix.
- **Live webhook payload shape (`TODO(verify-doc)` #4):** Confirm exact JSON paths for `event.id`, `event.type`, `document_id`, and multi-signer completion semantics (client + legal guardian for minors).
- **Live `AUTENTIQUE_SANDBOX` alignment:** Decide whether standalone `AutentiqueClient::from_env()` should stay default `false` or be aligned with `PublicBookingConfig` (`true`) before any live call.
- **Issue `#132`:** Complete live Nginx validation before exposing `/api/booking/webhooks/autentique` through the public edge.
- **Issue `#134`:** Wire active API confirmation (`document_is_fully_signed`) before allowing any booking state transition from a webhook event.
- **Issue `#135`:** Complete legal review and owner approval of the public notice before launch.

## 4. Rollback

1. Ensure `AUTENTIQUE_ENABLED=false` (and `BOOKING_PUBLIC_ENABLED=false`) in server env; endpoint immediately fails closed with `503 Service Unavailable`.
2. If merged and rollback is required, revert the merge commit on `main` only with Pedro's explicit approval (`git revert -m 1 <merge-commit-sha>`).
3. If an Nginx route for `/api/booking/webhooks/autentique` was ever enabled, comment/remove it, run `sudo nginx -t`, and reload Nginx only if `nginx -t` passes (`docs/runbooks/nginx-public-edge-persist.md`).
4. Verify no secret or signature value appears in logs using count-only grep (`grep -cE`) returning `0`.
