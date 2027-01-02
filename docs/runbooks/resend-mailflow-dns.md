<!--
[PT-BR]: Runbook de DNS (MX, SPF, DKIM, DMARC), janela planejada, contingência HostGator e plano de rollback para pedro@tenorio.fot.br via Resend.
[EN-GB]: DNS runbook (MX, SPF, DKIM, DMARC), planned change window, HostGator contingency, and rollback plan for pedro@tenorio.fot.br via Resend.
[AI-CTX]:
@llm-context: Operational runbook at docs/runbooks/resend-mailflow-dns.md for issue #183.
@llm-invariant: Documentation only — NO DNS records are altered by this repository change; zero real API keys or secrets.
@llm-security: Requires explicit owner approval before any DNS modification or enabling MAILFLOW_SEND_ENABLED.
-->

# Resend Mailflow DNS & Rollback Plan (`pedro@tenorio.fot.br`)

> **Status:** DOCUMENTED ONLY — **no DNS changes have been applied.**
> **Contingency:** Keep **HostGator** mailbox active as fallback until both inbound (`email.received`) and outbound flows are validated in a planned maintenance window.

## 1. Secret References (1Password — zero values in repo)

Store the real values **only** in 1Password and inject them into the backend runtime environment:

| Env Var | 1Password Item Reference (placeholder) | Purpose |
| --- | --- | --- |
| `RESEND_API_KEY` | `op://Tenorio/Resend-Mailflow/api-key` | Sending/receiving API access (used only when `MAILFLOW_SEND_ENABLED=true` and `MAILFLOW_MOCK_MODE=false`) |
| `RESEND_WEBHOOK_SECRET` | `op://Tenorio/Resend-Mailflow/webhook-signing-secret` | Svix `whsec_...` secret for verifying `POST /api/v1/mailflow/webhook` |

Never paste, print, log, or commit the values of these variables.

## 2. DNS Records Plan (to be obtained from Resend Dashboard)

Before the change window, record a complete snapshot/export of the current HostGator DNS zone (`MX`, `TXT` SPF, `DKIM`, `DMARC`) and lower TTL to `300` seconds at least 24 hours before switching MX.

| Record Type | Host / Name | Value (Placeholder — copy exact value from Resend Dashboard) | TTL | Purpose |
| --- | --- | --- | --- | --- |
| `MX` | `@` (`tenorio.fot.br`) | `inbound-smtp.<REGION>.amazonaws.com` (exact value shown by Resend Receiving) | `300` (during cutover) | Route inbound mail for `pedro@tenorio.fot.br` to Resend Receiving |
| `TXT` (DKIM) | `resend._domainkey` | `p=<RESEND_DKIM_PUBLIC_KEY_FROM_DASHBOARD>` | `3600` | Cryptographic DKIM signing aligned with `tenorio.fot.br` |
| `MX` (Return-Path) | `send` | `feedback-smtp.<REGION>.amazonses.com` (priority `10`, exact value from Resend) | `3600` | Bounce/SPF return-path for Resend outbound |
| `TXT` (SPF on `send`) | `send` | `v=spf1 include:amazonses.com ~all` (or exact value from Resend) | `3600` | Authorizes Resend return-path subdomain |
| `TXT` (DMARC) | `_dmarc` | `v=DMARC1; p=none; rua=mailto:<DMARC_REPORT_ADDRESS>; fo=1` | `3600` | Start in monitoring (`p=none`); move to `quarantine`/`reject` only after a full passing cycle |

> **Notes:**
> - Ensure DNS records for `resend._domainkey` and `send` are **DNS-only** (not proxied if Cloudflare is used).
> - Do **not** remove existing HostGator `MX` backup/mailbox access until cutover verification completes.
> - Do **not** create duplicate `_dmarc` TXT records.

## 3. Planned Cutover Checklist

1. **Snapshot current DNS zone** (HostGator MX, root SPF, DKIM, DMARC) and confirm rollback values are saved offline.
2. **Verify domain in Resend** using `resend._domainkey`, `send` MX, and `send` SPF TXT (no impact on inbound HostGator mail yet).
3. **Publish DMARC `p=none`** and verify propagation (`dig TXT _dmarc.tenorio.fot.br`).
4. **Provision webhook in Resend** pointing to `https://<PUBLIC_WEBHOOK_HOST>/api/v1/mailflow/webhook` subscribed to `email.received`; save `whsec_...` into 1Password as `RESEND_WEBHOOK_SECRET`.
5. **Confirm backend flags** before MX switch:
   - `MAILFLOW_ENABLED=true`
   - `MAILFLOW_MOCK_MODE=true`
   - `MAILFLOW_SEND_ENABLED=false` (fail-closed)
6. **Switch inbound MX** during planned low-traffic window (TTL `300`).
7. **Smoke test inbound:** send external test email to `pedro@tenorio.fot.br`, confirm `200 OK` webhook signature verification, message appears in `/admin/` under `Caixa de entrada`, and `received` + `processed` audit events are recorded without leaking body/secrets.
8. **Optional outbound validation:** only after explicit owner sign-off, test sending with human approval required for every message.
9. **Raise TTL** back to `3600` after 48h of clean operation.

## 4. Rollback Plan

### A. Feature Flag Rollback (Immediate — seconds, zero DNS wait)

1. Set in server environment:
   ```dotenv
   MAILFLOW_SEND_ENABLED=false
   MAILFLOW_MOCK_MODE=true
   ```
2. Restart the `tenorio-zorya-backend` service.
3. Verify `GET /api/v1/mailflow/status` reports `send_enabled: false` and `mock_mode: true`.
4. Confirm any `POST /api/v1/mailflow/messages/{id}/send` request returns `403 Forbidden`.
5. To fully stop webhook ingestion as well, set `MAILFLOW_ENABLED=false` and pause the webhook in the Resend Dashboard.

### B. DNS Rollback (Inbound / Outbound cutover revert)

1. Restore the saved **HostGator `MX` records** at `@` (`tenorio.fot.br`) with TTL `300`.
2. Remove or revert the Resend inbound `MX` record so inbound mail flows back to HostGator immediately as DNS caches expire.
3. Keep `resend._domainkey` and `send` records disabled/removed only if decommissioning Resend sending permanently; leaving them inert does not route inbound mail.
4. Keep `_dmarc` at `p=none` during rollback to prevent accidental mail rejection.
5. Monitor DNS propagation (`dig MX tenorio.fot.br`) and confirm test email arrives in the HostGator mailbox.
6. Re-sync any messages that arrived during the cutover window from the Resend Dashboard / Mailflow PostgreSQL table (`mailflow_messages`).
