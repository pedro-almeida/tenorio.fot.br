<!--
[PT-BR]: Auditoria de licença, segurança, dependências e CSP do Mailflow antes da adaptação limpa (clean-room) ao admin Rust da Tenório Fotografia.
[EN-GB]: License, security, dependency, and CSP audit of Mailflow prior to clean-room adaptation into the Tenório Fotografia Rust admin.
[AI-CTX]:
@llm-context: Governance audit at docs/mailflow-audit.md for issue #183 (pedro@tenorio.fot.br via Resend).
@llm-invariant: Zero code, assets, or Next.js dependencies copied from Flowdesktech/mailflow; strict admin CSP preserved.
@llm-security: Documents copyright blocker (missing LICENSE) and clean-room implementation decision keeping zero new Cargo/npm dependencies.
-->

# Mailflow Audit — Issue #183 (`pedro@tenorio.fot.br`)

## 1. Repository & License Audit

- **Candidate inspected:** `Flowdesktech/mailflow` (public GitHub repository, last push `2026-08-24T06:13:00Z`, 5 stars, 0 open issues).
- **License status:** **`null` — NO `LICENSE` file in the repository root** (confirmed via GitHub API `repos/Flowdesktech/mailflow` and root directory listing).
- **Legal conclusion:** Without an explicit open-source license, default copyright law applies (*all rights reserved*). Copying or adapting source code or assets directly from `Flowdesktech/mailflow` is **not permitted**.
- **Decision adopted:** **100% clean-room implementation** directly inside the existing Rust (`axum` + `sqlx`) backend and vanilla HTML/CSS/JS tailnet admin panel (`infra/tailnet/admin/`), implementing only standard webmail workflows (inbox, unread, starred, sent, archive, spam, trash, search, reply, attachments, audit trail). Zero code or assets were copied from `Flowdesktech/mailflow`.

## 2. Security & Dependency Audit

The upstream `Flowdesktech/mailflow` `package.json` introduces a heavy Node.js/Next.js surface that conflicts with `tenorio.fot.br`'s minimal, zero-build, zero-Node-runtime stack:

| Aspect | `Flowdesktech/mailflow` | `tenorio.fot.br` Decision |
| --- | --- | --- |
| Framework | Next.js `16.3.2`, React `19.2.8` | Rejected — reuse existing `axum` + vanilla HTML/CSS/JS admin |
| Database / ORM | Prisma `^7.9.1` with `"postinstall": "prisma generate"` | Rejected — reuse existing `sqlx` + PostgreSQL migrations |
| Auth | `bcryptjs` `^3.0.3` + `jose` `^6.2.10` | Rejected — reuse existing `argon2` + `require_auth_and_rbac` |
| Resend SDK | `resend` `^6.22.0` (Node) | Rejected — use existing `reqwest` + pure Rust Svix HMAC-SHA256 verifier |
| New crates / packages | Full npm dependency tree | **Zero new Cargo crates and zero new npm packages** |

### Webhook & Supply-Chain Controls

- **Svix / Standard Webhooks signature verification:** Implemented directly using the repository's existing `sha2` (RFC 2104 HMAC-SHA256) and `subtle::ConstantTimeEq` primitives over exact raw request bytes (`{svix-id}.{svix-timestamp}.{raw_body}`).
- **Timestamp replay tolerance:** Rejects webhook timestamps outside `±300s` (configurable via `MAILFLOW_WEBHOOK_TOLERANCE_SECS`, bounded `30..=900s`).
- **Multiple signature rotation:** Accepts space-separated `v1,<base64>` entries so Resend 24h signing-secret rotation works without downtime.
- **Idempotency:** Enforced atomically by `UNIQUE(svix_id)` and `UNIQUE(event_key)` in PostgreSQL (and mutex-guarded sets in the in-memory store).
- **Redaction:** `Debug` implementations, error responses, and `mailflow_audit_log` never log API keys, webhook secrets, or message bodies.

## 3. Content-Security-Policy (CSP)

No relaxation of the existing admin CSP is required. All Mailflow endpoints and UI assets remain compatible with:

```http
Content-Security-Policy: default-src 'self'; script-src 'self'; frame-ancestors 'none'
```

Guarantees:
- **Zero inline scripts, zero inline event handlers, zero `eval`.**
- **Zero `innerHTML` / `outerHTML` / `insertAdjacentHTML`** — message content is rendered strictly as escaped text via `document.createElement` and `textContent`.
- **HTML e-mail bodies** are never injected into the DOM; only plain-text previews are rendered by default.
- **Zero external CDNs, fonts, trackers, or third-party scripts.**
- **Existing headers preserved:** `Cache-Control: no-store`, `X-Robots-Tag: noindex, nofollow`, `X-Content-Type-Options: nosniff`, `Referrer-Policy: no-referrer`, `X-Frame-Options: DENY`.

## 4. Vault Contract Decision

Existing CI tests (`scripts/test-vault.mjs` and `scripts/test-admin-mobile-checklist.mjs`) assert the exact 6-entry `VAULT_INTEGRATIONS` allowlist. To preserve all existing CI gates untouched, `resend` secrets are resolved strictly via environment variables injected at runtime from 1Password (`RESEND_API_KEY`, `RESEND_WEBHOOK_SECRET`), never committed or logged.
