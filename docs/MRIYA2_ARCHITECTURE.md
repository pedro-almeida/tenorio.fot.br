<!--
[PT-BR]: Registro arquitetural completo do ecossistema Mriya2 (Tenório, Mistse, Hedla, Svitlo, Svitanok, Zorya, Mozok, Noor e Espectro), cobrindo fronteiras, bancos, rotas, autenticação, Svitlo Acervo/Diálogo/Bancada, LGPD, rollback, fila de hoje e plano comercial local.
[EN-GB]: Complete Mriya2 architecture record covering Tenório, Mistse, Hedla, Svitlo, Svitanok, Zorya, Mozok, Noor, and Espectro: boundaries, databases, routes, isolated auth/sessions/roles, APIs/events, prohibitions, Svitlo Acervo/Diálogo/Bancada, LGPD/consent, rollback, today's queue status, and sellable local demo revenue plan.
[AI-CTX]:
@llm-context: Authoritative Mriya2 architecture record at docs/MRIYA2_ARCHITECTURE.md for Pedro Tenório systems.
@llm-invariant: Isolated systems only, no SSO, no shared session, Argon2id where passwords exist, Rust + PostgreSQL, no Docker, zero secrets or literal personal data, all external gates default-OFF.
@llm-governance: Enforces Kantian deontology review, LGPD/contract-only consent, reversible PostgreSQL migrations, and Pedro's explicit approval before any spend, publish, deploy, or external send.
-->

# Mriya2 Architecture Record

## 1. Foundational Mriya2 Rules

All nine systems in the Mriya2 ecosystem obey six non-negotiable architectural laws:

1. **Isolated Systems Only:** Each system owns its domain boundary, routes, data ownership, and failure domain. Cross-system coupling is prohibited except through explicit, versioned, auditable contracts.
2. **No SSO:** There is no Single Sign-On identity provider spanning systems.
3. **No Shared Session:** Session cookies, tokens, and CSRF states are strictly scoped to their owning system and never reused across systems.
4. **Argon2id Where Passwords Exist:** Every password-authenticated system hashes credentials exclusively with **Argon2id** and stores only hashed session tokens (SHA-256) with explicit revocation and lockout controls.
5. **Rust + PostgreSQL:** Server-side runtimes use **Rust** (`axum 0.8`, `sqlx 0.8`) backed by **PostgreSQL**, with dual `InMemory*` and `Pg*` stores for deterministic offline and database testing.
6. **No Docker:** Local development, testing, staging, and production run natively (Rust binaries + native PostgreSQL + static assets) with zero Docker dependency.

---

## 2. System-by-System Architecture Matrix

### 2.1 Tenório (`tenorio.fot.br` — Public Site, Catalog & Default-OFF Public Booking)
- **Boundary:** Public-facing photography showcase, single-source-of-truth service catalog, and default-OFF public booking hold flow.
- **Database:** PostgreSQL tables from `0008_catalog.sql`, `0009_public_booking_flow.sql`, `0010_public_booking_calendar.sql`, `0011_catalog_pricing_update.sql` (strictly isolated from internal finance/study/job tables).
- **Routes:**
  - Static UI: `/index.html`, `/privacidade.html`, `/termos.html`, `/linktree.html`, `/404.html`.
  - Public read-only API: `GET /api/publico/catalogo`, `GET /api/publico/catalogo-meta.csv`.
  - Default-OFF Public Booking API: `/api/publico/reservas/*` (gated by `BOOKING_PUBLIC_ENABLED=false`).
  - Owner catalog management: `/api/v1/catalogo/*`.
- **Own Auth / Session / Roles:** Public routes require no auth; owner catalog writes require Tenório staff `owner` role (Argon2id + SHA-256 cookie + `X-Requested-With` CSRF).
- **APIs / Events:** Server-authoritative integer-cent pricing (`Essencial`, `Completo`, `Premium`, extra photo); isolated `SignatureProvider` (`AutentiqueAdapter`), `PaymentProvider` (`InfinitePayAdapter`), and `CalendarProvider` (`GoogleCalendarAdapter` for `"Fotografias"`), all default-OFF.
- **Prohibitions:** No public e-mail or hardcoded personal phone in static HTML/JS; no client-supplied price/discount authority; no automatic confirmation without signed contract + active `POST /payment_check` + calendar re-check; no unconsented photos.

### 2.2 Mistse (Internal Resource & Window Booking)
- **Boundary:** Internal scheduling of photography windows, studio/equipment slots, and availability holds.
- **Database:** PostgreSQL tables from `0004_mistse_booking.sql` (and availability integration points in `0009`–`0010` when explicitly enabled).
- **Routes:** `/painel.html` (Mistse workspace view) and `/api/v1/mistse/*` (or booking slice endpoints under `backend/src/booking/`).
- **Own Auth / Session / Roles:** Isolated staff session (`owner`, `member`, `viewer`), Argon2id passwords, SHA-256 session cookie, CSRF header.
- **APIs / Events:** Slot creation, conflict-checked reservation holds, cancellation, and availability summaries (public exposure restricted strictly to binary free/occupied when enabled).
- **Prohibitions:** Never expose private event titles, client identities, or other calendar details; never share session tokens with external systems.

### 2.3 Hedla (Finance Ledger & Reconciliation)
- **Boundary:** Integer-cent financial ledger, revenue/expense entries, reconciliation workflows, and preview route isolation.
- **Database:** PostgreSQL tables from `0002_hedla_finance.sql` and `0013_hedla_finance_ledger_reconciliation.sql` (enforcing PostgreSQL integrity constraints and ledger invariants).
- **Routes:** Isolated Hedla preview/operator routes and `/api/v1/hedla/*` (`backend/src/finance/`).
- **Own Auth / Session / Roles:** Dedicated finance RBAC (`owner` / authorized finance operator roles), Argon2id, SHA-256 session cookie, CSRF protection, explicit session revocation.
- **APIs / Events:** Append-safe integer-cent ledger entries, reconciliation state transitions, and financial summaries.
- **Prohibitions:** No floating-point currency math; no unauthenticated preview leaks; no automatic payment execution or bank API writes without explicit human approval.

### 2.4 Svitlo (Isolated Study Suite — Acervo, Diálogo, Bancada)
- **Boundary:** Personal and client-ready study environment with strict source provenance, verifiable citations, and isolated UI.
- **Database:** PostgreSQL tables from `0003_svitlo_study.sql`, `0012_svitlo_auth_security_and_synthesis.sql`, and `0015_svitlo_acervo_dialogo_bancada.sql`.
- **Routes:** Dedicated static UI `/svitlo.html` and Svitlo API endpoints under `backend/src/study/`.
- **Own Auth / Session / Roles:** Isolated Svitlo auth with Argon2id, SHA-256 session cookies, CSRF (`X-Requested-With`), login lockout, and second-factor challenge support (`auth_second_factor_challenges` from `0012`).
- **APIs / Events:** Source ingestion with explicit consent, chunk indexing, citation-grounded Q&A turns, spaced-review cards, quizzes, notebooks, syntheses, and audio job tracking.
- **Prohibitions:** No uncited/hallucinated claims presented as source fact; no ingestion of sources without explicit source consent; no shared session with Tenório, Hedla, Svitanok, or Zorya.

### 2.5 Svitanok (Photography Job Workflow, Deliveries & Warranties)
- **Boundary:** End-to-end operational job queue for photography engagements, delivery tracking, warranty windows, and idempotent batch operations.
- **Database:** PostgreSQL tables from `0005_svitanok_jobs.sql` and `0014_svitanok_deliveries_warranties_batches.sql`.
- **Routes:** Dedicated operator UI `/svitanok.html` and Svitanok API endpoints under `backend/src/jobs/`.
- **Own Auth / Session / Roles:** Scoped operator authentication (Argon2id + SHA-256 session + CSRF), strictly isolated from client gallery tokens and other Mriya2 sessions.
- **APIs / Events:** Job lifecycle transitions, delivery records, warranty tracking, and idempotent batch processing keys.
- **Prohibitions:** No non-idempotent batch mutations; no unauthenticated job status modification; no automated outbound client notifications without Pedro's approval.

### 2.6 Zorya (Local Gallery, Editing Queue & Print Releases)
- **Boundary:** Local-first client photo selection gallery, editing queue, `selections.json` export, print release tracking, and human-gated publication approval.
- **Database:** PostgreSQL tables from `0001_init.sql`, `0007_gallery_access_tokens.sql`, and `0016_zorya_local_gallery_queue.sql`.
- **Routes:** Client UI `/galeria.html`, operator management in `/painel.html`, and Zorya API endpoints under `backend/src/store/` and `backend/src/routes.rs`.
- **Own Auth / Session / Roles:**
  - Clients: Scoped, revocable `X-Gallery-Token` bound strictly to a single gallery (no staff session, no password required).
  - Operators: Isolated staff RBAC (`owner`, `member`, `viewer`) with Argon2id + SHA-256 session cookie + CSRF.
- **APIs / Events:** Gallery listing, client selection submission, editing queue state, print release issuance, and explicit human publication approval gate.
- **Prohibitions:** Never auto-publish client photos to the public portfolio; never allow cross-gallery token traversal; never leak EXIF metadata or unconsented imagery.

### 2.7 Mozok (AI Context Governance & Local Knowledge Graph)
- **Boundary:** Repository-level AI governance, trilingual Mozok file headers (`[PT-BR]`, `[EN-GB]`, `[AI-CTX]`), Kantian deontology review (`.agents/agents/immanuel-kant.md`), and local Graphify knowledge graph tooling (`scripts/graphify-local.sh`, `docs/graphify-local.md`).
- **Database:** Local filesystem artifacts only (no production PostgreSQL tables, no user PII store).
- **Routes:** None (local CLI / governance files only).
- **Own Auth / Session / Roles:** None (local developer/agent governance boundary).
- **APIs / Events:** Local verification scripts (`scripts/check-consent.mjs`, `scripts/test-graphify-local.mjs`).
- **Prohibitions:** Never bypass `immanuel-kant` review before merge/deploy/send; never commit secrets or personal data into context files or graph artifacts.

### 2.8 Noor (Reserved Isolated Mriya2 Boundary)
- **Boundary:** Reserved isolated Mriya2 system boundary for future standalone client/partner workflows outside the current `tenorio.fot.br` static/backend surface.
- **Database:** Must provision its own dedicated PostgreSQL database/schema when instantiated (zero shared tables with Tenório, Mistse, Hedla, Svitlo, Svitanok, or Zorya).
- **Routes:** None active in this repository.
- **Own Auth / Session / Roles:** Must implement its own isolated Argon2id + SHA-256 session store and RBAC when built. **No SSO, no shared session.**
- **APIs / Events:** None active; future integration must use explicit, versioned, opt-in contracts.
- **Prohibitions:** No premature activation, no shared cookies/sessions with any existing Mriya2 system, no undocumented endpoints.

### 2.9 Espectro (`espectroipe.com.br` — Remote MCP Infrastructure Boundary)
- **Boundary:** Remote Streamable HTTP MCP server (`https://mcp.espectroipe.com.br/mcp`) configured in `.agents/mcp_config.json` for tooling integration.
- **Database:** External to `tenorio.fot.br` (zero direct access to Tenório/Mriya2 local PostgreSQL instances).
- **Routes:** `https://mcp.espectroipe.com.br/mcp`.
- **Own Auth / Session / Roles:** Bearer token injected exclusively via environment variable `${ESPECTROIPE_MCP_TOKEN}`.
- **APIs / Events:** Streamable HTTP MCP tool calls only.
- **Prohibitions:** Never commit tokens to git; never send client PII, CPFs, or unauthorized photos over MCP; never share Mriya2 web sessions with Espectro.

---

## 3. Svitlo Deep Dive: Acervo, Diálogo, and Bancada

Implemented in `0015_svitlo_acervo_dialogo_bancada.sql`, `backend/src/study/`, and `svitlo.html`:

1. **Acervo (Source Repository):**
   - Manages user-provided study sources (`study_sources`) and indexed text chunks (`study_source_chunks`).
   - Enforces **explicit source consent** before ingestion/indexing; unconsented materials are rejected.
2. **Diálogo (Citation-Grounded Dialogue):**
   - Stores structured study Q&A turns (`study_dialog_turns`).
   - Every substantive answer links to **verifiable citations** referencing specific `study_source_chunks` in the user's Acervo.
3. **Bancada (Active Study Workbench):**
   - Provides spaced-review queues, quizzes (`study_quizzes`), notebooks (`study_notebooks`), syntheses (`study_syntheses`), and audio study job tracking (`study_audio_jobs`).
   - Operates entirely within Svitlo's isolated UI (`svitlo.html`) and isolated auth/session boundary.

---

## 4. Consent & LGPD Rules

1. **Public Portfolio Photo Consent (`scripts/check-consent.mjs`):**
   - Only the 11 Pedro-authorized photos (`A01`, `A03–A12`; `A02` explicitly excluded) may appear in the public portfolio, tracked in `assets/data/consent-registry.json` and `assets/js/consent-registry.js`.
   - Strict exclusion list (minors, Dayane Holanda, Rafaela, Arthur Marques, Marcus Vasconcelos, Pre-Wedding, unauthorized Carla Luiza/Magda/Agna) is enforced automatically.
   - EXIF metadata must be stripped from all published imagery.
2. **Public Booking & Image-Use Consent:**
   - `image_use_consent` requires an explicit, unchecked `SIM` (`yes`) or `NÃO` (`no`) selection, timestamped separately from `terms_accepted`.
   - Clients `< 18` years old on the server clock require complete legal guardian metadata and guardian co-signature.
3. **Svitlo Source Consent:**
   - Every source added to Svitlo Acervo requires explicit user consent recorded prior to chunking or dialogue use.
4. **Data Minimization & Zero PII in Logs/Git:**
   - No literal CPFs, personal phone numbers, personal e-mails, raw webhook payloads, or secrets may ever appear in git history, documentation, or runtime logs.
   - All security headers (`X-Content-Type-Options: nosniff`, `Referrer-Policy: no-referrer`, `X-Frame-Options: DENY`) and CSRF/session revocation controls remain active.

---

## 5. Rollback Architecture

- **Suite Migrations `0012`–`0016`:**
  - Governed by [`docs/runbooks/rollback-migrations-0012-0016.md`](runbooks/rollback-migrations-0012-0016.md).
  - Must execute in strict reverse order (`0016 -> 0015 -> 0014 -> 0013 -> 0012`) inside `--single-transaction` with `ON_ERROR_STOP=1` after a full `pg_dump --format=custom` backup, followed by cleaning `_sqlx_migrations` rows `12..16`.
  - Base schema `0001`–`0011` remains untouched.
  - Structurally verified by `node scripts/test-rollback-0012-0016.mjs`.
- **Public Booking Migrations `0009`–`0010`:**
  - Reversible `.down.sql` scripts are maintained in `backend/sql/rollback/`.
- **Frontend / Static Rollback:**
  - Pure static files on GitHub Pages (`main`); rollback is a standard `git revert` with Pedro's approval, without touching `CNAME` or DNS.

---

## 6. Today's Queue Status (Branch / Commit / Test Matrix)

- **Current `main` Head:** `c47398f2f33c2544c3b035bb4f4d04cd8bddeede`

| Front | Branch | Feature Commit | Merge Commit on `main` | Scope Summary |
| :--- | :--- | :--- | :--- | :--- |
| 1 — Hedla | `feat/hedla_preview_routes_auth` | `38317f87c0819ddb13f4ed09aa352f67ac96705d` | `db4fb8c8e29b729867139315b5e456acacb6e5e7` | Preview route isolation, finance RBAC, ledger invariants, PG constraints (`0013`) |
| 2 — Svitanok | `feat/svitanok_trabalhos_utilizavel` | `4422aeeedeb89a05fd7ad71aec9f052f668ad581` | `798b5ce57057841f11bf32a2b892be728df8ea5e` | Usable job queue, deliveries, warranties, idempotent batches, scoped auth, `svitanok.html` (`0014`) |
| 3 — Svitlo | `feat/svitlo_estudos_utilizavel` | `9bf627fe0c23511f52da2af5538274437b1a3c0f` | `bf1e32a49af54e4a3333046f83e3ef5db926e883` | Usable Acervo, Diálogo with verifiable citations, Bancada, explicit source consent, `svitlo.html` (`0015`) |
| 4 — Zorya | `feat/zorya_galeria_local` | `f85213dc11dce0859cad975173ac9cb2e00ca8bb` | `2ee4d70b5803945a271cfe57e0a81dc7351fae66` | Local gallery, editing queue, scoped tokens, print releases, human publication approval (`0016`) |
| 5 — A11y/Security | `chore/a11y_seguranca_suite` | `2c99a866577babbefb639dd73f220bf7bae84ce1` | `c47398f2f33c2544c3b035bb4f4d04cd8bddeede` | Landmarks, consent checks, CSRF/session revocation, `0012`–`0016` rollback runbook & test |
| 6 — Docs (Current) | `docs/mriya2_agent_context` | Isolated branch (unmerged) | Pending Pedro's review | `docs/AGENT_CONTEXT.md` + `docs/MRIYA2_ARCHITECTURE.md` |

---

## 7. Prohibitions & Operational Locks

- **No merge to `main`**, **no production deploy**, and **no `CNAME`/DNS edits** without Pedro's explicit approval.
- **No enabling real external gates** (`BOOKING_PUBLIC_ENABLED`, `AUTENTIQUE_ENABLED`, `INFINITEPAY_ENABLED`, `GOOGLE_CALENDAR_ENABLED`, `EXPIRATION_SWEEP_ENABLED`, `CORPORATE_LINKTREE_ENABLED`) without Pedro's explicit sign-off and legal/privacy review.
- **No real payments, no external communications, no secrets, no literal personal data.**
- **No Docker, no SSO, no shared sessions.**

---

## 8. Sellable Local Demo Package Plan & Revenue Next Steps

> **Approval Gate:** Every action below that involves **spending money, publishing publicly, enabling a live gate, or sending an external message/proposal** requires **Pedro's explicit approval** before execution.

### 8.1 Sellable Local Demo Package (Zero-Cloud, Native Rust + PostgreSQL)

All five operational modules can be demonstrated locally on Pedro's machine using synthetic demo data (zero real client PII) as a cohesive, privacy-first photography studio & knowledge suite:

| Module | Demo Entrypoint | Value Proposition for Prospects / Clients | Demo Mode Safeguards |
| :--- | :--- | :--- | :--- |
| **Tenório** | `index.html` + `/api/publico/catalogo` | Fast, accessible, pure B&W editorial portfolio with transparent Pix/card pricing and frictionless quote summary | Static + read-only catalog; all payment/contract gates OFF |
| **Zorya** | `galeria.html` + `painel.html` | Private client photo selection via scoped `X-Gallery-Token`, editing queue, print release tracking, human publication gate | Synthetic demo gallery + local files only |
| **Svitanok** | `svitanok.html` | End-to-end photography job board, delivery milestones, warranty tracking, and idempotent batch updates | Local synthetic jobs only |
| **Hedla** | `painel.html` (Hedla) | Integer-cent studio cashflow ledger and reconciliation with strict finance RBAC | Synthetic cent-accurate demo ledger |
| **Svitlo** | `svitlo.html` | Private, citation-grounded study workspace (**Acervo / Diálogo / Bancada**) with explicit source consent | Synthetic study sources only |

### 8.2 Prioritized Revenue Next Steps (Gated on Pedro's Approval)

1. **Immediate Zero-Cost Cashflow (Photography Services via `tenorio.fot.br`):**
   - **Action:** Pedro reviews and approves final legal/privacy copy (`privacidade.html`, `termos.html`), public commercial contact channel decision, and `docs/checklist-lancamento.md` items.
   - **Gate:** Pedro's explicit approval before publishing any contact update or sending any client outreach.
2. **Productized Local Studio Demo Pitch (Tenório + Zorya + Svitanok + Hedla):**
   - **Action:** Package a repeatable 10-minute local walkthrough script (synthetic data, native Rust + PostgreSQL, no Docker, no recurring SaaS lock-in) targeted at independent photographers and small creative studios.
   - **Gate:** Pedro's explicit approval before sharing demos externally, quoting prices, or incurring any marketing/hosting spend.
3. **Standalone Svitlo Pilot (Acervo / Diálogo / Bancada):**
   - **Action:** Offer Svitlo as an isolated, citation-verifiable local study/research workspace for students, researchers, or legal/technical professionals who require strict LGPD/source-consent guarantees.
   - **Gate:** Pedro's explicit approval before onboarding any pilot user, publishing pricing, or deploying beyond localhost.
4. **Controlled Activation of Public Booking (`BOOKING_PUBLIC_ENABLED`):**
   - **Action:** Only after legal review of contract templates, DPAs, and InfinitePay/Autentique terms, stage a controlled dry-run in sandbox (`AUTENTIQUE_SANDBOX=true`) before considering live deposits.
   - **Gate:** Pedro's explicit approval before enabling any live API key or payment link.
