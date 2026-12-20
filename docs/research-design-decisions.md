<!--
[PT-BR]: Registro documental de decisões de pesquisa e arquitetura (Svitlo em VPS leve + Colab plugável + processamento federado, CPU Google fora do Colab, ferramenta "graph" de economia de tokens e modelo mensal de créditos do Colab), marcando explicitamente itens não confirmados e próximos passos.
[EN-GB]: Documentation-only record of settled research and design decisions (Svitlo on a light VPS + pluggable Colab + federated processing, Google CPU outside Colab, Google "graph" token-saving tool, and Colab monthly-credit model), explicitly marking unconfirmed items and exact next steps.
[AI-CTX]:
@llm-context: Research and design decision log at docs/research-design-decisions.md.
@llm-invariant: Zero invented balances, prices, metrics, accounts, e-mails, or quality claims; zero personal/client/work data; Reversa is not installed or used.
@llm-governance: Records open confirmations and exact next steps before any implementation, spend, or client-photo processing.
-->

# Research & Design Decisions

This document is a **documentation-only** record of settled research and design decisions for `pedro-almeida/tenorio.fot.br` and related tooling. It introduces no new tools or code, makes **no** invented balance, price, metric, account, or quality claims, and uses **no** personal, client, or work data.

Unconfirmed items are marked explicitly with their exact next step. **Reversa is not installed and not executed** (see [reversa-audit.md](reversa-audit.md)).

---

## 1. Highest Practical Potential: Svitlo on a Light VPS + Pluggable Colab + Federated Processing

This architecture builds on the merged authentication foundation (`RBAC`, `Argon2id`, hashed sessions, `CSRF`, and `localhost` CORS).

- **Light VPS:** holds authentication, job queue, synthetic metadata, state/history, and result aggregation.
- **Colab (pluggable):** opt-in per batch using the person's own account/key, with credits measured before and after within the monthly-credit model summarised in Section 4 (small batches, priority queue, fixed reserve, stop before exceeding).
- **Federated processing:** permitted only for non-sensitive tasks with explicit consent and minimal data.
- **AI layer:** provider-agnostic or local.

### Not Confirmed (Open Confirmations)

- VPS queue concurrency ceiling.
- Exact consent-acceptance format.

### Exact Next Step

Confirm the **VPS queue concurrency ceiling** and the **exact consent-acceptance format** before any implementation begins.

---

## 2. Google CPU Outside Colab for Heavy Zorya Denoise

- **Status:** **NOT CONFIRMED** — not found in Pedro's pre-selected catalog as checked (*"não consta no catálogo conferido"*).
- Real Google-ecosystem candidates exist (for example, Google Cloud compute, Batch, or Vertex-class services), but **none** is asserted to be the Instagram save.
- **Limits & privacy:**
  - Transfer latency when uploading/downloading large image files.
  - Original-image egress risk.
  - Client photos are allowed only with exact authorisation and clear consent.

### Exact Next Step

Pedro shows the **Instagram save** (screenshot or link) before any implementation.

---

## 3. Graph Context Tooling for Antigravity (Origin Correction)

- **Origin Correction:** **Graphify (`Graphify-Labs/graphify`, package `graphifyy`) is NOT a Google product** and is unrelated to the Google Knowledge Graph API. It is an open-source local AST/CLI knowledge-graph tool maintained by `Graphify-Labs`. **Notion remains the human source of truth**; no Obsidian and no MCP are enabled.
- **How token saving is measured honestly** (before/after on equivalent synthetic tasks):
  - Bytes, lines, and `ceil(chars/4)` token proxy (explicitly labeled as a proxy; live model API token counts and quota deltas are not exposed by this tooling).
  - Correctness against a fixed answer key.
  - Wall-clock time including initial graph build and incremental updates.

### Evaluated Candidate: Graphify (`Graphify-Labs/graphify`, `graphifyy==0.9.132`)

- **Audit (Phase 0, re-verified `2026-12-20`):** **PASS (conditional on isolated pinned CLI-only execution)** — `Apache-2.0` on live `v0.9.132` (earlier research notes referenced `0.9.14` / `MIT`), zero telemetry in core AST CLI, zero credentials required; global installers/hooks, Obsidian, MCP, and unpinned `SKILL.md` auto-install remain disallowed.
- **Prior Small-Context Test (PR #17, `44,000` bytes / `1,240` lines):** `DISCARD` (`3/5` vs `5/5`, `+17.1%` proxy overhead) — too small to test Graphify's intended repeated-session large-context use case.
- **Large-Context A/B Benchmark (54 files, `583,831` bytes, `15,319` lines, 8 cross-module questions Q1–Q8):** **KEEP** — see [graphify-audit-benchmark.md](graphify-audit-benchmark.md) for full measurements.
  - Correctness: `8/8` (Graphify + targeted `rg` fallback for 2 string literals missed by AST-only `6/8`) vs `8/8` (baseline direct reads).
  - Context/token proxy (5-session horizon, 40 questions): `297,575 B` (incl. `GRAPH_REPORT.md` per session) vs `2,180,025 B` deduplicated baseline (**-86.3%**, or **-90.0%** without `GRAPH_REPORT.md`), exceeding the `>= 20%` pre-stated gate.
  - Break-even: **1 session** on context proxy; never on raw local disk wall-clock time (`4.5 s` query + `1.6 s` update vs `3.8 ms` local read).
- **Verdict:** **KEEP (minimal documented pinned CLI-only helper)** — added `scripts/graphify-local.sh` writing only to `/tmp` with `GRAPHIFY_NO_AUTO_REFRESH=1`, zero Obsidian/MCP/hooks, and zero committed graph artefacts.

---

## 4. Colab Monthly-Credit Model Summary

- Measure the **real balance** in the Colab account before and after each small batch.
- Derive empirical cost per photo from a **pilot batch only** (no invented price or balance figures).
- Operate with a **priority queue**, an operational ceiling strictly below the real checked balance, and a **fixed reserve** (stop before exceeding).
- Keep **local processing** for selection, preview, and sensitive data.
- Make **no** Lightroom-equal quality promise without a real test on Pedro's own non-client photos.

### Not Confirmed (Missing Before Running Anything)

- Exact current Colab balance and renewal date.
- Runtime billing rule at time of use.
- Authorised batch scope and consent.

### Exact Next Step

Confirm the **current Colab balance**, **renewal date**, **runtime billing rule at time of use**, and **authorised non-client pilot batch scope/consent** before running any pilot batch.
