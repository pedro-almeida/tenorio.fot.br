<!--
[PT-BR]: Contexto operacional consolidado para agentes em tenorio.fot.br e índice da arquitetura Mriya2 (sistemas isolados, fila de hoje, regras LGPD/consentimento, rollback e plano comercial local).
[EN-GB]: Consolidated agent orientation context for tenorio.fot.br and index to the Mriya2 architecture record (isolated systems, today's merged queue, consent/LGPD rules, rollback, and local demo revenue plan).
[AI-CTX]:
@llm-context: Agent orientation summary at docs/AGENT_CONTEXT.md read at session start alongside AGENTS.md and docs/MRIYA2_ARCHITECTURE.md.
@llm-invariant: Isolated Mriya2 systems only (no SSO, no shared session, Argon2id, Rust + PostgreSQL, no Docker); all external gates default-OFF; zero secrets or literal personal data in git or logs.
@llm-governance: Indexes closed architecture decisions, today's merged queue on main (c47398f2f33c2544c3b035bb4f4d04cd8bddeede), verification commands, and Pedro-gated revenue next steps.
-->

# Agent Context (`tenorio.fot.br` — Mriya2)

> **Full Architecture Record:** See [`docs/MRIYA2_ARCHITECTURE.md`](MRIYA2_ARCHITECTURE.md) for the complete Mriya2 system-by-system specification (Tenório, Mistse, Hedla, Svitlo, Svitanok, Zorya, Mozok, Noor, and Espectro), Svitlo Acervo/Diálogo/Bancada details, LGPD/consent rules, rollback procedures, and the sellable local demo package plan.

## 1. Non-Negotiable Mriya2 & Repository Invariants

- **Strict System Isolation:** Every Mriya2 system operates with its own boundary, database/schema boundary, routes, and authentication/session store. **No SSO** and **no shared session** across systems.
- **Stack & Auth Standard:** **Rust + PostgreSQL** (`axum 0.8` + `sqlx 0.8`), **Argon2id** wherever passwords exist, SHA-256 hashed session cookies, CSRF (`X-Requested-With`), scoped resource tokens, and **no Docker**.
- **Static Public Frontend (`/`):** Zero-build HTML5 + CSS3 + vanilla ES6+ JS (`index.html`, `galeria.html`, `painel.html`, `svitanok.html`, `svitlo.html`, `linktree.html`, `privacidade.html`, `termos.html`, `404.html`), pure black-and-white **Modelo B** IDV, local `Chakra Petch` fonts, Fibonacci spacing (`3..89px`), consent-gated 11-photo portfolio (`A01`, `A03–A12`; `A02` excluded), and client-side `#form-orcamento` fallback.
- **Default-OFF External Gates (`.env.example`):**
  - `BOOKING_PUBLIC_ENABLED=false`
  - `AUTENTIQUE_ENABLED=false` (`AUTENTIQUE_SANDBOX=true`)
  - `INFINITEPAY_ENABLED=false` (no sandbox, no API link cancellation, no API refund)
  - `GOOGLE_CALENDAR_ENABLED=false`
  - `EXPIRATION_SWEEP_ENABLED=false`
  - `CORPORATE_LINKTREE_ENABLED=false`
- **Privacy & Governance:** Zero secrets, zero literal personal data (CPFs, phones, e-mails, unauthorized client names) in git or logs. All external spends, publications, deploys, merges to `main`, and outbound communications require **Pedro's explicit approval** and `immanuel-kant` deontological review.

## 2. System Map (Quick Reference)

| System | Primary Role | Frontend / Entrypoint | Backend Module & Migrations |
| :--- | :--- | :--- | :--- |
| **Tenório** | Public static portfolio, catalog & default-OFF public booking | `index.html`, `privacidade.html`, `termos.html`, `linktree.html`, `404.html` | `catalog`, `public_booking` (`0008`–`0011`) |
| **Mistse** | Internal resource/window reservations & availability holds | `painel.html` (Mistse tab) | `booking` (`0004`, `0009`–`0010`) |
| **Hedla** | Integer-cent finance ledger, reconciliation & finance RBAC | `painel.html` (Hedla preview/tab) | `finance` (`0002`, `0013`) |
| **Svitlo** | Isolated study suite: **Acervo**, **Diálogo** (verifiable citations), **Bancada** | `svitlo.html` | `study`, `auth` (`0003`, `0012`, `0015`) |
| **Svitanok** | Photography job queue, deliveries, warranties & idempotent batches | `svitanok.html` | `jobs` (`0005`, `0014`) |
| **Zorya** | Local client gallery, editing queue, scoped tokens & print releases | `galeria.html`, `painel.html` (Zorya) | `store` (`0001`, `0007`, `0016`) |
| **Mozok** | Trilingual context headers, Graphify local knowledge graph & AI governance | `AGENTS.md`, `docs/graphify-local.md`, `scripts/graphify-local.sh` | Governance/local tooling (no shared app session) |
| **Noor** | Reserved isolated Mriya2 boundary (not active in this repo) | None active | None active (isolated by design) |
| **Espectro** | Remote Streamable HTTP MCP boundary (`mcp.espectroipe.com.br`) | `.agents/mcp_config.json` | Env-only `${ESPECTROIPE_MCP_TOKEN}` (no app DB/session) |

## 3. Today's Merged Queue Status (`main` Head)

- **Current `main` head:** `c47398f2f33c2544c3b035bb4f4d04cd8bddeede`
- **Merged Fronts (1–5):**
  1. **Hedla** (`feat/hedla_preview_routes_auth`): `38317f87c0819ddb13f4ed09aa352f67ac96705d` -> `main` `db4fb8c8e29b729867139315b5e456acacb6e5e7`
  2. **Svitanok** (`feat/svitanok_trabalhos_utilizavel`): `4422aeeedeb89a05fd7ad71aec9f052f668ad581` -> `main` `798b5ce57057841f11bf32a2b892be728df8ea5e`
  3. **Svitlo** (`feat/svitlo_estudos_utilizavel`): `9bf627fe0c23511f52da2af5538274437b1a3c0f` -> `main` `bf1e32a49af54e4a3333046f83e3ef5db926e883`
  4. **Zorya** (`feat/zorya_galeria_local`): `f85213dc11dce0859cad975173ac9cb2e00ca8bb` -> `main` `2ee4d70b5803945a271cfe57e0a81dc7351fae66`
  5. **A11y / Security Suite** (`chore/a11y_seguranca_suite`): `2c99a866577babbefb639dd73f220bf7bae84ce1` -> `main` `c47398f2f33c2544c3b035bb4f4d04cd8bddeede`
- **Closing Front (this branch):** `docs/mriya2_agent_context` (documentation-only; isolated branch, not merged into `main`).

## 4. Mandatory Verification Commands

```bash
node scripts/check-consent.mjs
node scripts/test-rollback-0012-0016.mjs
node scripts/test-client-gallery.mjs
node scripts/test-dashboard.mjs
node scripts/test-site-catalog.mjs
node scripts/test-public-booking.mjs
node scripts/test-svitanok-ui.mjs
node scripts/test-svitlo-ui.mjs
node scripts/test-graphify-local.mjs
(cd backend && cargo fmt --all -- --check && cargo clippy --all-targets -- -D warnings && cargo test --all-targets)
```

## 5. Rollback & Launch References

- **Migrations `0012`–`0016` Rollback Runbook:** [`docs/runbooks/rollback-migrations-0012-0016.md`](runbooks/rollback-migrations-0012-0016.md) (strict reverse order `0016 -> 0015 -> 0014 -> 0013 -> 0012`, verified by `node scripts/test-rollback-0012-0016.mjs`).
- **Public Booking Specification:** [`docs/specs/public-booking-flow.spec.md`](specs/public-booking-flow.spec.md).
- **Autentique Final Webhook Decision (ADR 0001, `#133`):** [`docs/decisions/0001-autentique-final-webhook-endpoint.md`](decisions/0001-autentique-final-webhook-endpoint.md) (all gates remain `false`).
- **Autentique Active API Confirmation & Adaptive Polling (ADR 0002, `#134`):** [`docs/decisions/0002-autentique-adaptive-polling-confirmation.md`](decisions/0002-autentique-adaptive-polling-confirmation.md) (`AUTENTIQUE_POLLING_ENABLED=false` by default).
- **Google Calendar OAuth Vault vs. Service Account Decision (ADR 0003, `#177`):** [`docs/decisions/0003-google-calendar-oauth-vault-vs-service-account.md`](decisions/0003-google-calendar-oauth-vault-vs-service-account.md) (`GOOGLE_CALENDAR_ENABLED=false` by default; vault-stored OAuth 2.0 selected).
- **Launch Checklist:** [`docs/checklist-lancamento.md`](checklist-lancamento.md).
- **Sellable Local Demo & Revenue Plan:** [`docs/MRIYA2_ARCHITECTURE.md#8-sellable-local-demo-package-plan--revenue-next-steps`](MRIYA2_ARCHITECTURE.md#8-sellable-local-demo-package-plan--revenue-next-steps).
