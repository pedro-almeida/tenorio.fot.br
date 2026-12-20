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

## 3. Google "Graph" Token-Saving Tool for Antigravity

- **Status:** **NOT CONFIRMED** — no official Google tool with that confirmed name/purpose was found in the checked catalog. No product name is invented here.
- **How token saving would be measured honestly** (before/after on equivalent synthetic tasks):
  - Tokens in/out when exposed.
  - 5-hour and weekly quota delta per commit/PR.
  - `clippy` and test failure rate.
- **Risk:** aggressive context or graph cuts can break dependencies.

### Exact Next Step

Pedro confirms the **exact term** he saw before any evaluation or adoption.

### Evaluated Candidate: Graphify (`Graphify-Labs/graphify`, `graphifyy==0.9.132`)

- **Audit (Phase 0):** **PASS (conditional on isolated pinned CLI-only execution)** — `Apache-2.0`, zero telemetry in core AST CLI, zero credentials required; global installers/hooks and unpinned `SKILL.md` auto-install are disallowed.
- **Benchmark (Phase 1, 5-question synthetic codebase task, no Obsidian/MCP/hooks):** **DISCARD** — see [graphify-audit-benchmark.md](graphify-audit-benchmark.md) for full measurements.
  - Correctness: `3/5` (Graphify AST-only) vs `5/5` (baseline `rg`).
  - Output token proxy (`ceil(chars/4)`): `3,088` vs `2,638` (`+17.1%` larger, failing the `>= 30%` reduction criterion).
  - Query wall-clock time: `2,656.76 ms` vs `85.43 ms` (`31.1x` slower, failing the `<= 2x` criterion).
- **Verdict:** **DISCARD** — no dependency installed, no graph artefacts committed, continue using targeted `rg` and direct file slices.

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
