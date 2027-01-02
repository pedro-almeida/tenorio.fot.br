<!--
[PT-BR]: ADR 0003 registrando a decisão de usar OAuth 2.0 armazenado no cofre AEAD administrativo (em vez de service account) para o Google Calendar ("Fotografias"), mantendo GOOGLE_CALENDAR_ENABLED=false.
[EN-GB]: ADR 0003 recording the decision to use owner-only AEAD vault-stored OAuth 2.0 (instead of a service account) for Google Calendar ("Fotografias"), keeping GOOGLE_CALENDAR_ENABLED=false.
[AI-CTX]:
@llm-context: Architecture Decision Record at docs/decisions/0003-google-calendar-oauth-vault-vs-service-account.md for issue #177.
@llm-invariant: GOOGLE_CALENDAR_ENABLED remains false by default in every environment; zero real credentials, tokens, network calls, or live Google Calendar access.
@llm-security: Documents least-privilege OAuth scopes, vault AEAD envelope protection, rotation/revocation runbook, and deprecation of GOOGLE_CALENDAR_SERVICE_ACCOUNT_JSON.
-->

# ADR 0003 — Google Calendar Auth: Vault-Stored OAuth 2.0 vs. Service Account (`#177`)

- **Status:** Proposed / Ready for Pedro review (**flag remains `GOOGLE_CALENDAR_ENABLED=false`**)
- **Date:** 2027-01-02
- **Issue:** `Refs #177` (`chore(calendar): decidir OAuth no cofre versus service account com flag false`)
- **Related:** `docs/admin-integrations-vault.md` (AEAD envelope vault), `docs/specs/public-booking-flow.spec.md` (Calendar `"Fotografias"` contract), `backend/src/public_booking/providers/calendar.rs`

## 1. Decision

**Adopt OAuth 2.0 (Authorization Code + offline `refresh_token`) stored in the existing owner-only AEAD Integrations Vault as the primary authentication architecture for Google Calendar (`"Fotografias"`), and treat `GOOGLE_CALENDAR_SERVICE_ACCOUNT_JSON` as deprecated / non-primary.**

**No feature flag is enabled by this decision.** `GOOGLE_CALENDAR_ENABLED` remains `false` by default in every environment. No real credentials are provisioned, and no live HTTP calls to Google OAuth or Google Calendar APIs are added or executed.

## 2. Why This Decision Was Needed (Repository Baseline Mismatch)

Inspection of the repository revealed a divergence between two subsystems:

1. **Admin Integrations Vault (`docs/admin-integrations-vault.md`, `backend/src/vault/models.rs`, `infra/tailnet/admin/dashboard.js`, `scripts/test-vault.mjs`):** Already defines `google_calendar` with the three OAuth 2.0 fields `client_id`, `client_secret`, and `refresh_token` inside the 6-integration / 12-field owner-only AEAD vault.
2. **Public Booking Calendar Adapter (`.env.example`, `backend/src/public_booking/models.rs`, `backend/src/public_booking/providers/calendar.rs`):** Currently carries a legacy `GOOGLE_CALENDAR_SERVICE_ACCOUNT_JSON` field and `TODO(verify-doc)` comments referencing JWT assertion exchange.

This ADR aligns the long-term direction with the existing AEAD vault contract and records why vault-stored OAuth 2.0 is preferred over a service account for this single-owner photography studio.

## 3. Comparison Matrix

| Criterion | Vault-Stored OAuth 2.0 (**Selected**) | Service Account JSON Key | Plain `.env` OAuth 2.0 |
| :--- | :--- | :--- | :--- |
| **Security at rest** | Encrypted with AES-256-GCM AEAD envelope (random per-field DEK, unique 12-byte nonces, AAD bound to `google_calendar:<field>:<key_version>`, zeroized buffers, KEK only in `VAULT_KEK_V{n}`). Zero plaintext in DB dumps or UI. | Typically stored as a long-lived static RSA-2048 private key JSON file or env var. Higher blast radius if leaked via backup, env dump, or process inspection. | Plaintext secret in server `.env`; no per-field encryption, audit log, or rotation history. |
| **Least privilege** | User grants only narrow scopes (`calendar.freebusy` for read-only; `calendar.events` for confirmed events). No GCP IAM role grants or cross-identity calendar ACL sharing with a robot account. | Requires sharing `"Fotografias"` with an external `*.iam.gserviceaccount.com` principal and granting `Make changes to events`; often restricted by `constraints/iam.disableServiceAccountKeyCreation`. | Same OAuth scopes as vault option, but weaker secret boundary. |
| **Rotation & revocation** | Instant user-controlled revocation in Google Account Security ("Third-party apps with account access"). Short-lived access tokens (~1h, memory-only) minted on demand. Field rotation via owner-only tailnet vault (`PUT /api/v1/admin/vault/...`) + KEK versioning (`VAULT_KEK_V{n}`). | Requires GCP IAM key creation, ACL updates, manual JSON replacement, and deleting old key IDs; not visible in standard personal Google Account third-party app controls. | Requires SSH/server edit and restart; no built-in audit trail. |
| **Operations** | Reuses existing owner-only tailnet vault UI (`#secao-vault`), `integrations_vault_audit` (PII/secret-free), and separated DB/KEK backup runbook. Zero new infra. | Requires maintaining a separate GCP IAM lifecycle outside the existing vault. | Bypasses the vault UI already built for the owner. |
| **Main risks** | (1) OAuth consent screen left in **Testing** mode expires `refresh_token` after **7 days**. (2) Loss/compromise of `VAULT_KEK_V{n}`. (3) Scope creep if broad `calendar` scope is requested. | (1) Static key theft grants persistent headless access until manually deleted in GCP. (2) Org policy blocks key creation. (3) Diverges from existing vault schema. | (1) Plaintext exposure on disk/env snapshots. (2) No audit log. |

## 4. Least-Privilege OAuth Scope Plan

When (and only when) live integration is separately approved and built, the adapter MUST restrict OAuth scopes to an explicit allowlist:

- **Read-only availability phase:** `https://www.googleapis.com/auth/calendar.freebusy`
- **Confirmed event creation phase (only after `signed + paid`):** `https://www.googleapis.com/auth/calendar.events` (restricted operationally to the configured `"Fotografias"` `GOOGLE_CALENDAR_ID`)
- **Explicitly rejected scopes:** `https://www.googleapis.com/auth/calendar` (full read/write including ACLs/settings/deletion of calendars) and any non-Calendar Google scope (Drive, Gmail, Contacts, etc.).

`backend/src/public_booking/providers/calendar.rs` now encodes these exact constants and an inert `is_allowed_calendar_oauth_scope()` guard tested offline.

## 5. Rotation & Revocation Plan

### Normal Secret Rotation
1. Generate/rotate OAuth credentials in Google Cloud Console (manual owner action).
2. Store the updated `client_id`, `client_secret`, or `refresh_token` in the owner-only tailnet vault (`#secao-vault`), which writes a new AEAD envelope with fresh random nonces and records a secret-free entry in `integrations_vault_audit`.
3. Keep `GOOGLE_CALENDAR_ENABLED=false` until read-only verification succeeds with Pedro's approval.

### KEK Rotation
1. Follow `docs/admin-integrations-vault.md` using a new `VAULT_KEK_V{n+1}` stored separately from PostgreSQL backups.
2. Re-wrap existing vault entries and update `VAULT_ACTIVE_KEY_VERSION`.

### Emergency Revocation
1. Set `GOOGLE_CALENDAR_ENABLED=false` immediately (fail-closed; `GoogleCalendarAdapter` returns `ProviderError::Disabled`).
2. Revoke the app grant in Google Account Security ("Third-party apps with account access").
3. Delete or overwrite `refresh_token` and `client_secret` in the owner-only vault.
4. Confirm zero tokens or secrets appear in logs using count-only checks (`grep -cE`).

## 6. Confirmed Repo Facts vs. Pending Manual/External Steps

### Confirmed in Repository
- `GOOGLE_CALENDAR_ENABLED` defaults to `false` in `.env.example`, `PublicBookingConfig::default()`, and `GoogleCalendarAdapter::disabled()`.
- Existing AEAD vault (`backend/src/vault/*`, `infra/tailnet/admin/dashboard.js`, `scripts/test-vault.mjs`) already models `google_calendar` as `client_id`, `client_secret`, and `refresh_token`.
- `GoogleCalendarAdapter` performs zero live HTTP calls and fails closed (`ProviderError::Disabled` when off; `ProviderError::Misconfigured` when incomplete or inactive).
- `Debug` implementations redact `google_calendar_id` and credential fields; `BusyWindow::internal_event_id` is marked `#[serde(skip_serializing)]`.

### Pending Manual / External Steps (OUT OF SCOPE for `#177`)
- Creating/verifying the Google Cloud project and OAuth 2.0 client (Desktop/Web) with the least-privilege scopes above.
- Deciding and verifying OAuth consent screen mode (**Production** vs. **Workspace Internal** vs. accepting 7-day expiry in **Testing**).
- Entering real `client_id`, `client_secret`, and `refresh_token` into the private tailnet vault (never in git, chat, issues, or logs).
- Implementing the live token exchange (`https://oauth2.googleapis.com/token`) and Google Calendar v3 HTTP transport (`freeBusy.query` / `events.insert`) in a separate approved PR with isolated mock-server tests.
- Explicitly approving `GOOGLE_CALENDAR_ENABLED=true` in production.

## 7. Rollback

1. Ensure `GOOGLE_CALENDAR_ENABLED=false` (default state; immediate fail-closed behavior with zero side effects).
2. Revert this documentation/foundation commit if needed; no database migration, DNS record, Nginx config, or external system state is modified by this ADR.
