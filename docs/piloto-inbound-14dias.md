<!--
[PT-BR]: Guia operacional de conversão inbound local, checklist de onboarding de piloto, critérios objetivos de sucesso e plano de piloto de 14 dias do Tenório Fotografia sem ferramentas externas.
[EN-GB]: Operational guide for Tenório local inbound conversion, pilot onboarding checklist, objective success criteria, and 14-day local pilot plan Pedro can run without external tools.
[AI-CTX]:
@llm-context: Local inbound conversion and 14-day pilot readiness playbook at docs/piloto-inbound-14dias.md paired with backend/src/inbound/* and piloto-inbound.html.
@llm-invariant: Isolated systems only, no SSO, no shared session, Argon2id where passwords exist, Rust + PostgreSQL, no Docker, synthetic records only, zero real contact data, zero email/WhatsApp sending, zero analytics trackers.
@llm-governance: Enforces Kantian deontology (explicit unchecked consent, literal honesty, manual human handoff to Pedro, zero coercive urgency or dark patterns).
-->

# Tenório Inbound Conversion & 14-Day Local Pilot Plan

> **Scope & Safety Locks:** Local-only inbound qualification and pilot readiness workflow. Uses **synthetic records only** in code, tests, and local fixtures. Zero real contact data (emails, phone numbers, CPFs, and external messaging links are rejected by validation), zero automated email or WhatsApp sending, zero analytics trackers, zero payments, zero Docker, no SSO, and no shared sessions across Mriya2 systems.

Related local references:
- [`docs/demo-local-5min.md`](demo-local-5min.md) — 5-minute timed local demonstration script
- [`docs/MRIYA2_ARCHITECTURE.md`](MRIYA2_ARCHITECTURE.md) — Mriya2 system isolation boundaries
- [`docs/ofertas-rascunho/README.md`](ofertas-rascunho/README.md) — Unpublished `RASCUNHO` draft offers and test pricing hypotheses
- [`piloto-inbound.html`](../piloto-inbound.html) — Local `noindex` operator queue and checklist view

---

## 1. Synthetic Lead Schema & Qualification Pipeline

Every inbound record stored in `tenorio_inbound_leads` (`backend/migrations/0017_tenorio_inbound_leads.sql`) or handled in `piloto-inbound.html` uses strictly typed, non-PII fields:

| Field | Type / Allowed Values | Governance Rule |
| :--- | :--- | :--- |
| `synthetic_ref` | ASCII `[A-Za-z0-9_-]{1,64}` (e.g., `syn-lead-001`) | Synthetic identifier only; never real names, e-mails, phones, or CPFs. |
| `source` | `site_direto`, `instagram_organico`, `indicacao_local`, `portfolio_qr`, `demo_local` | Tracks channel without third-party analytics scripts or cookies. |
| `interest` | `ensaio_essencial`, `ensaio_completo`, `ensaio_premium`, `piloto_zorya`, `piloto_svitanok`, `piloto_combinado` | Maps directly to Tenório packages or local Mriya2 pilot scopes. |
| `budget_band` | `ate_350`, `entre_350_500`, `entre_500_800`, `acima_800`, `piloto_sob_consulta` | Transparent budget band; never hides Pix vs. card pricing. |
| `date_window` | Free text `1..64` chars (e.g., `2027-01-05..2027-01-19`) | Checked by anti-PII guard; zero real contact links or phone numbers. |
| `consent_flag` | `boolean` (default `false`, never pre-checked) | Must be explicitly `true` before leaving `novo`. |
| `status` | `novo -> qualificado -> piloto -> proposta` | Strictly linear state machine; skipping or reversing returns `409 Conflict`. |

### Duplicate Detection Rules
1. **Exact Duplicate Block (`409 Conflict`):** A deterministic SHA-256 `dedup_key` is computed from normalized `(synthetic_ref, interest, date_window)` (case-insensitive, collapsed whitespace). Attempting to create an identical lead is blocked cleanly with `409 Conflict` referencing the existing `lead_id`.
2. **Dry-Run Pre-Check:** Operators can run `POST /api/v1/inbound/leads/check-duplicate` (or click **Verificar duplicidade** in `piloto-inbound.html`) before submitting.
3. **Near-Duplicate Operator Warning:** Records sharing the same normalized `(synthetic_ref, interest)` with a different `date_window` are surfaced in `possible_duplicate_ids` in the operator queue so Pedro can review potential re-inquiries without silent data loss.

### Isolated Access & RBAC (Mriya2)
- All `/api/v1/inbound/*` endpoints sit behind Tenório's isolated operator session (Argon2id password hash + SHA-256 `HttpOnly` session cookie + `X-Requested-With` CSRF header).
- `Owner` and `Member` can read and mutate the inbound queue; `Viewer` is strictly read-only (`403 Forbidden` on `POST`/`PATCH`).

---

## 2. Pilot Onboarding Checklist (6 Mandatory Gates)

Before advancing a lead from `piloto` to `proposta`, Pedro verifies all 6 checklist criteria in `piloto-inbound.html` (persisted via `PATCH /api/v1/inbound/leads/{lead_id}/pilot-checklist`):

1. **`synthetic_scope_confirmed`** — Local isolated scope confirmed: native Rust + PostgreSQL, no Docker, no SSO, no shared sessions across modules.
2. **`catalog_prices_reviewed`** — Transparent Pix and card pricing reviewed with zero hidden fees, no artificial urgency, and no coercive countdowns.
3. **`local_demo_completed`** — Timed 5-minute local demo (`docs/demo-local-5min.md`) completed cleanly with synthetic fixtures.
4. **`gallery_flow_validated`** — Scoped per-gallery client token (`X-Gallery-Token`) and explicit human publication lock (`auto_publish = FALSE`) validated.
5. **`success_criteria_agreed`** — Objective 14-day pilot go/no-go criteria below reviewed and agreed literally.
6. **`manual_handoff_ready`** — Manual human handoff to Pedro confirmed (zero automated email, WhatsApp, or payment triggers).

---

## 3. Objective Pilot Success Criteria (Go / No-Go Thresholds)

Pedro evaluates the 14-day local pilot solely with local logs, database state, and offline notes — **zero external SaaS trackers or analytics**:

| Criterion | Target Threshold | Measurement Method (Local Only) |
| :--- | :--- | :--- |
| **Lead Triage Clarity** | 100% of test/pilot inquiries classified with `source`, `interest`, `budget_band`, `date_window`, and explicit `consent_flag` | Inspect `GET /api/v1/inbound/leads` queue summary counts |
| **Duplicate Prevention** | 0 duplicate active records for identical `(synthetic_ref, interest, date_window)` | Verified by `uq_tenorio_inbound_leads_dedup_key` and `check-duplicate` |
| **Consent Compliance** | 0 leads advanced past `novo` with `consent_flag = false` | Enforced at both Rust store and PostgreSQL `CHECK` constraint |
| **Demo Reliability** | 5-minute local demo completes end-to-end in `<= 5 min` with fallback ready | Timed locally using `docs/demo-local-5min.md` |
| **Operational Time Saved** | Measurable reduction in manual selection/status/ledger rework during the 14-day window (recorded honestly in Pedro's offline notes) | Pedro's manual time log (no fabricated metrics) |
| **Zero Unauthorized External Actions** | 0 automatic emails, 0 automatic WhatsApp sends, 0 auto-published photos, 0 real payment triggers | Verified via `.env` gates (`false`) + `node scripts/check-consent.mjs` |

**Decision Rule:**
- **GO (`piloto -> proposta`):** All 6 onboarding checklist items completed + all 6 success criteria satisfied honestly. Pedro prepares a manual proposal only after his explicit decision.
- **NO-GO / HOLD:** Any unresolved blocker, missing consent, or lack of real operational value ends the pilot cleanly with zero lock-in and zero pressure.

---

## 4. 14-Day Local Pilot Plan (Zero External Tools)

Pedro can execute this entire 14-day cadence using only the local repository, native Rust + PostgreSQL, a local static server (`python3 -m http.server`), and an offline notebook:

- **Days 1–2 — Environment & Consent Hygiene:**
  - Verify `.env` keeps all external gates `false`.
  - Run `node scripts/check-consent.mjs` and confirm `PASS`.
  - Start native PostgreSQL and `tenorio-zorya-backend` on `127.0.0.1:8080` (no Docker), plus local static server for `index.html` and `piloto-inbound.html`.
- **Days 3–4 — Inbound Capture & Duplicate Triage:**
  - Log incoming pilot inquiries using opaque synthetic references (`syn-lead-*`) in `piloto-inbound.html` (keep any real contact details strictly in Pedro's private offline notes, never in git or test fixtures).
  - Run duplicate checks before adding records and verify explicit `consent_flag` before advancing `novo -> qualificado`.
- **Days 5–7 — 5-Minute Local Demo & Onboarding Checklist:**
  - Run the timed 5-minute local demo (`docs/demo-local-5min.md`) for qualified pilot candidates.
  - Advance confirmed candidates `qualificado -> piloto` and check off onboarding items 1–4 as each capability is verified live on localhost.
- **Days 8–10 — Assisted Local Workflow Dry-Run:**
  - Walk through Zorya per-gallery selection tokens, Svitanok job/delivery/warranty states, and Hedla integer-cent reconciliation using synthetic fixtures mirroring the pilot studio's routine.
  - Record actual friction points and time saved in Pedro's offline notebook.
- **Days 11–12 — Success Criteria Review:**
  - Score every criterion in Section 3 honestly (no inflated numbers).
  - Complete onboarding items 5–6 (`success_criteria_agreed`, `manual_handoff_ready`).
- **Days 13–14 — Go/No-Go Decision & Manual Proposal Prep:**
  - For leads meeting all criteria, advance `piloto -> proposta` in the local operator queue.
  - Review unpublished pricing hypotheses in `docs/ofertas-rascunho/` offline; any real quote, contract, or communication happens manually only when Pedro explicitly approves.
