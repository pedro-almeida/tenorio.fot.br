<!--
[PT-BR]: Roteiro cronometrado de demonstração local de 5 minutos e checklist sintético para o pacote Tenório/Hedla/Svitanok/Svitlo/Zorya (Mriya2), sem dados pessoais reais, sem Docker e com todos os portões externos desligados.
[EN-GB]: Timed 5-minute local demo script, synthetic seed fixtures, fallback playbook, closing pilot offer line, and synthetic demo checklist for the Tenório/Hedla/Svitanok/Svitlo/Zorya (Mriya2) package.
[AI-CTX]:
@llm-context: Local 5-minute sales/pilot demo guide at docs/demo-local-5min.md covering Tenório, Zorya, Svitanok, Hedla, and Svitlo.
@llm-invariant: Isolated systems only, no SSO, no shared session, Argon2id where passwords exist, Rust + PostgreSQL, no Docker, all external gates default-OFF, 100% synthetic data, zero secrets or literal personal data.
@llm-governance: Enforces Kantian deontology honesty (no fake live claims), LGPD/contract-only photo consent, and Pedro's explicit approval before any spend, publish, deploy, or external send.
-->

# 5-Minute Local Demo Script — Tenório / Hedla / Svitanok / Svitlo / Zorya

> **Scope & Safety Locks:** This document is a **local-only, synthetic-data** demonstration script. All external gates (`BOOKING_PUBLIC_ENABLED`, `AUTENTIQUE_ENABLED`, `INFINITEPAY_ENABLED`, `GOOGLE_CALENDAR_ENABLED`, `EXPIRATION_SWEEP_ENABLED`, `CORPORATE_LINKTREE_ENABLED`) remain **OFF**. No real payments, no real contracts, no external API calls, no Docker, no SSO, and no shared sessions across systems.

Related architecture and governance references:
- [`docs/MRIYA2_ARCHITECTURE.md`](MRIYA2_ARCHITECTURE.md)
- [`docs/AGENT_CONTEXT.md`](AGENT_CONTEXT.md)
- [`docs/painel-local.md`](painel-local.md)
- [`docs/checklist-lancamento.md`](checklist-lancamento.md)

---

## 1. Local Demo Architecture & Mriya2 Invariants

When presenting the package, state these architectural guarantees plainly (no exaggeration):

1. **Isolated Systems Only:** Tenório, Zorya, Svitanok, Hedla, and Svitlo each own their own domain boundary, routes, and data tables.
2. **No SSO & No Shared Session:** Logging into one operator module does **not** grant a session in another; client gallery access uses a revocable, single-gallery `X-Gallery-Token`.
3. **Argon2id Where Passwords Exist:** Every operator login hashes passwords with **Argon2id**, stores only SHA-256 hashed session tokens, and enforces `X-Requested-With` CSRF protection.
4. **Native Rust + PostgreSQL (No Docker):** Runs natively on localhost (`axum 0.8` + `sqlx 0.8` + native PostgreSQL + zero-build static HTML/CSS/JS).

---

## 2. Synthetic Seed Records (100% Fictional, Zero Real PII)

Use only synthetic fixtures during the demo. Never load real client names, real CPFs, real phone numbers, real e-mails, or unauthorized photographs.

| Module | Synthetic Entity / Record | Key Synthetic Fields | Notes |
| :--- | :--- | :--- | :--- |
| **Tenório** | Service Catalog (`GET /api/publico/catalogo`) | `Essencial`, `Completo`, `Premium`, `Foto extra` (integer cents, visible Pix & card prices) | Uses only the 11 Pedro-authorized portfolio photos (`A01`, `A03–A12`; `A02` excluded). |
| **Zorya** | Synthetic Gallery `gal-demo-001` | Client label: `Cliente Demo 01 (Fictício)`; 6 synthetic proof frames; scoped token: `DEMO-TOKEN-001` (local ephemeral) | Print release status: `pending_approval`; public portfolio publication gate: `blocked_until_human_approval`. |
| **Svitanok** | Synthetic Job `job-demo-101` | Title: `Ensaio Editorial Demo 01`; Stage: `editing -> delivery_ready`; Warranty: `30 days`; Batch key: `batch-demo-2026-01` | Demonstrates idempotent batch status update without outbound client messages. |
| **Hedla** | Synthetic Ledger Entries `led-demo-01..03` | `+120000` cents (`R$ 1.200,00` — Demo Signal), `-18500` cents (`R$ 185,00` — Demo Studio Prop), `+120000` cents (`R$ 1.200,00` — Demo Balance) | Integer-cent math only (`0` floating-point drift); reconciliation status transitions `pending -> reconciled`. |
| **Svitlo** | Synthetic Source `src-demo-01` | Title: `Manual de Iluminação Editorial (Texto Sintético)`; `source_consent: true`; 3 indexed chunks (`chk-1..3`) | Used in **Diálogo** to show verifiable chunk citations and in **Bancada** for 2 spaced-review cards. |

---

## 3. Timed 5-Minute Local Demo Script (Minute-by-Minute)

### 0:00 – 1:00 | Tenório — Public Portfolio & Transparent Catalog (`index.html`)

- **Goal:** Show speed, pure black-and-white Modelo B editorial clarity, consent-gated portfolio, and zero-friction quote summary.
- **Clicks:**
  1. Open `http://127.0.0.1:<STATIC_PORT>/index.html`.
  2. Scroll once through the uncropped hero (`hero-a01.webp`) and the consent-gated portfolio grid.
  3. Click the **Pacotes / Valores** section to show visible Pix and card pricing loaded from the catalog.
  4. Fill `#form-orcamento` with synthetic inputs (`Cliente Demo 01`, `Ensaio Editorial Demo`, date in next month) and click the quote summary button (do **not** send any external WhatsApp message).
- **Expected Screen:**
  - Crisp pure B&W layout (`Chakra Petch` local font, zero horizontal overflow, single-line header).
  - Transparent Pix/card prices rendered cleanly.
  - Client-side summary + copyable text generated locally with zero backend form submission.
- **Key Line:** *"O site público é 100% estático, rápido, acessível e sem dependência de plataforma cara; o cliente vê o preço real antes de chamar."*

### 1:00 – 2:00 | Zorya — Private Client Gallery & Editing Queue (`galeria.html` + `painel.html`)

- **Goal:** Show isolated client photo selection, editing queue, print release tracking, and the human publication gate.
- **Clicks:**
  1. Open `http://127.0.0.1:<STATIC_PORT>/galeria.html` in a separate tab.
  2. Enter the synthetic scoped gallery token (`DEMO-TOKEN-001`) for `gal-demo-001`.
  3. Select 2 synthetic proof frames and click **Salvar seleção**.
  4. Switch to `http://127.0.0.1:<STATIC_PORT>/painel.html` (Zorya view, authenticated with isolated operator Argon2id session) and refresh the editing queue.
  5. Point to the **Print Release** badge and the **Human Publication Approval** lock (explicitly OFF by default).
- **Expected Screen:**
  - Client view shows only `gal-demo-001` proofs (no access to any other gallery or staff panel).
  - Operator view displays the updated selection count, editing queue state, and blocked auto-publication status.
- **Key Line:** *"O cliente escolhe as fotos com um token exclusivo daquela galeria, sem criar conta; nada vai para o portfólio público sem aprovação humana explícita."*

### 2:00 – 3:00 | Svitanok — Job Workflow, Deliveries & Warranties (`svitanok.html`)

- **Goal:** Show operational control over photography jobs, delivery milestones, warranties, and idempotent batch updates.
- **Clicks:**
  1. Open `http://127.0.0.1:<STATIC_PORT>/svitanok.html` (isolated Svitanok operator session).
  2. Click synthetic job `job-demo-101` (`Ensaio Editorial Demo 01`).
  3. Advance the delivery milestone (`editing -> delivery_ready`) and inspect the 30-day warranty window.
  4. Trigger the idempotent batch action with key `batch-demo-2026-01` (and click a second time to show safe idempotency without duplicate mutation).
- **Expected Screen:**
  - Job board updates cleanly; delivery timestamp and warranty window are visible.
  - Re-running the same batch key returns a safe idempotent result with zero duplicate records.
- **Key Line:** *"Cada trabalho tem prazo, entrega, garantia e atualização em lote idempotente — sem planilha quebrada e sem envio automático indevido."*

### 3:00 – 4:00 | Hedla — Integer-Cent Finance Ledger & Reconciliation (`painel.html` — Hedla)

- **Goal:** Show exact integer-cent accounting, finance RBAC isolation, and reconciliation without floating-point errors.
- **Clicks:**
  1. Open the isolated Hedla finance view in `http://127.0.0.1:<STATIC_PORT>/painel.html` (dedicated finance RBAC session).
  2. Inspect the 3 synthetic ledger entries (`+120000`, `-18500`, `+120000` cents) and the exact net balance (`R$ 2.215,00`).
  3. Mark `led-demo-01` as **Reconciled** (`pending -> reconciled`).
- **Expected Screen:**
  - Exact cent-accurate totals (`R$ 2.215,00`), clear reconciliation status, and audit trail.
  - No bank API calls or live payment triggers.
- **Key Line:** *"O caixa roda em centavos inteiros no PostgreSQL, com controle de permissão próprio e conciliação auditável — sem erro de arredondamento."*

### 4:00 – 4:45 | Svitlo — Citation-Grounded Study Suite (`svitlo.html`)

- **Goal:** Show **Acervo** (explicit source consent), **Diálogo** (verifiable citations), and **Bancada** (active review workbench).
- **Clicks:**
  1. Open `http://127.0.0.1:<STATIC_PORT>/svitlo.html` (isolated Svitlo session).
  2. In **Acervo**, click `src-demo-01` (`Manual de Iluminação Editorial (Texto Sintético)`) and highlight the explicit `source_consent: true` indicator.
  3. In **Diálogo**, open the pre-seeded synthetic Q&A turn and click a citation badge (`chk-1`) to show exact source grounding.
  4. In **Bancada**, flip 1 spaced-review card to show active study workflow.
- **Expected Screen:**
  - Source consent badge visible in Acervo; citation links resolve directly to indexed chunks in Diálogo; Bancada card flips cleanly.
- **Key Line:** *"O Svitlo só ingere material com consentimento explícito e toda resposta aponta exatamente o trecho da fonte — sem chute."*

### 4:45 – 5:00 | Closing Pilot Offer Line (Pedro Speaks Verbatim)

> **pt-BR (fala pronta para o Pedro):**
> *"Tudo o que você viu roda localmente em Rust e PostgreSQL, sem Docker, sem mensalidade de plataforma e sem misturar sessão ou dados entre módulos. Se fizer sentido para a sua rotina, posso rodar um piloto local assistido de 14 dias com o seu catálogo e fluxo de galeria/trabalhos — sem compromisso de migração definitiva e só avançando se economizar tempo real no seu estúdio. Quer agendar 20 minutos para mapear o seu fluxo?"*

*(Note: Pedro only delivers this verbally in a live conversation when he explicitly chooses to; no automated outreach or unsolicited messaging is permitted.)*

---

## 4. Fallback Playbook (If a Local Service Is Down)

Never stall or improvise live claims if a local process is unavailable. Follow this exact fallback table:

| Failure Scenario | Immediate Detection | Fallback Action (Keep Demo Moving) |
| :--- | :--- | :--- |
| **Backend Rust API (`axum`) not running** | `GET /api/publico/catalogo` returns connection refused | Keep `index.html` open — static fallback pricing and `#form-orcamento` still work 100% offline. Explain that the public site degrades gracefully by design, then walk through [`docs/MRIYA2_ARCHITECTURE.md`](MRIYA2_ARCHITECTURE.md) for backend module boundaries. |
| **PostgreSQL service stopped** | Backend fails DB health check | Switch backend to deterministic `InMemory*` test/demo store if started in memory mode, or state transparently that local PostgreSQL is stopped and show the static UI layouts (`index.html`, `galeria.html`, `svitanok.html`, `svitlo.html`) without faking live writes. |
| **Single module tab fails (e.g., Svitlo or Hedla)** | HTTP 500 or empty state on one module | Highlight **Mriya2 system isolation** as a feature: one module failing does not break Tenório, Zorya, or Svitanok. Skip directly to the next module on the clock. |
| **Static HTTP server down** | Browser cannot reach `127.0.0.1:<STATIC_PORT>` | Restart local static server (e.g., `python3 -m http.server <STATIC_PORT>` in repo root) in <5 seconds; if still blocked, present the architecture summary from [`docs/MRIYA2_ARCHITECTURE.md`](MRIYA2_ARCHITECTURE.md). |

---

## 5. Synthetic Demo Checklist

### Pre-Demo (5 Minutes Before)
- [ ] Confirm you are on a clean local environment with **zero real client data** loaded.
- [ ] Verify all external gates in `.env` are `false`: `BOOKING_PUBLIC_ENABLED`, `AUTENTIQUE_ENABLED`, `INFINITEPAY_ENABLED`, `GOOGLE_CALENDAR_ENABLED`, `EXPIRATION_SWEEP_ENABLED`, `CORPORATE_LINKTREE_ENABLED`.
- [ ] Run `node scripts/check-consent.mjs` and confirm `PASS` (only the 11 authorized photos `A01`, `A03–A12`; `A02` excluded).
- [ ] Confirm native PostgreSQL + Rust backend (or offline static fallback) and local static server are reachable on `127.0.0.1` (no Docker).
- [ ] Pre-open 5 browser tabs in order: `index.html`, `galeria.html`, `svitanok.html`, `painel.html`, `svitlo.html`.
- [ ] Verify synthetic seed records (`gal-demo-001`, `job-demo-101`, `led-demo-01..03`, `src-demo-01`) are visible and contain zero literal personal data.

### During Demo (5 Minutes)
- [ ] Keep pace: 1 min Tenório, 1 min Zorya, 1 min Svitanok, 1 min Hedla, 45 s Svitlo, 15 s closing pilot offer line.
- [ ] Do **not** click any external WhatsApp send, payment link, or contract dispatch.
- [ ] Explicitly mention isolation (no SSO, no shared session, Argon2id, Rust + PostgreSQL, no Docker).

### Post-Demo (2 Minutes After)
- [ ] Revoke/clear any local demo operator sessions and ephemeral `DEMO-TOKEN-001`.
- [ ] Confirm no synthetic demo artifacts or secrets were written into tracked git files (`git status`).
- [ ] Record any prospect feedback offline in Pedro's private notes (never commit prospect PII to git).
