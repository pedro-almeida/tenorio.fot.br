<!--
[PT-BR]: Auditoria de segurança e procedência (Fase 0), benchmark sintético pequeno anterior (PR #17, DESCARTE) e reavaliação em contexto amplo (54 arquivos / 583.831 bytes / 15.319 linhas) do Graphify (Graphify-Labs/graphify, graphifyy==0.9.132) em pedro-almeida/tenorio.fot.br, registrando o veredito atualizado de MANTER (CLI local isolado, sem Obsidian/MCP/hooks).
[EN-GB]: Phase 0 security/provenance audit, prior small-context synthetic benchmark (PR #17, DISCARD), and large-context A/B re-evaluation (54 files / 583,831 bytes / 15,319 lines) of Graphify (Graphify-Labs/graphify, graphifyy==0.9.132) in pedro-almeida/tenorio.fot.br, recording the updated KEEP verdict (isolated local CLI only, no Obsidian/MCP/hooks).
[AI-CTX]:
@llm-context: Documentation-only audit and benchmark record at docs/graphify-audit-benchmark.md.
@llm-invariant: Zero invented token or quota figures; all chars/4 estimates explicitly labeled as proxies; zero generated graph artefacts committed; no personal/client/work data.
@llm-security: Records origin correction (not Google), pinned SHA-256 hashes, telemetry/network/credential audit, disallowed hook/global-install paths, and isolated /tmp cleanup verification.
-->

# Graphify Audit & Large-Context A/B Benchmark

- **Date:** 2026-12-20
- **Branch:** `chore/graphify-large-context-benchmark`
- **Origin Correction:** `Graphify-Labs/graphify` (`graphifyy`) is **NOT a Google product** and is unrelated to the Google Knowledge Graph API. It is an open-source local AST/CLI knowledge-graph tool maintained by `Graphify-Labs` (original author: Safi Shamsi). Notion remains the human source of truth.
- **Phase 0 Audit Re-Verification:** **PASS (conditional on isolated pinned CLI-only execution)**
- **Large-Context Benchmark Verdict:** **KEEP — minimal documented pinned CLI-only helper (`scripts/graphify-local.sh`), no Obsidian, no MCP, no hooks, no committed graph artefacts**
- **Prior Small-Context Benchmark (PR #17):** `44,000` bytes / `1,240` lines (5 targeted `rg` vs AST questions) returned `DISCARD` (`0%` reduction / `+17.1%` proxy overhead, `3/5` vs `5/5`). That test was too small to evaluate Graphify's intended large-context repeated-session use case.
- **Scope:** Quiet single-agent mode (no Swarm, no Teamwork, no Obsidian, no MCP, no third-party hooks, no global installs). Reversa is not installed and not used (see [reversa-audit.md](reversa-audit.md)).

---

## 1. Phase 0 — Pre-Install Security & Provenance Re-Verification (Read-Only)

| Field | Re-Verified Value (`2026-12-20`) |
| --- | --- |
| Official Repository | `https://github.com/Graphify-Labs/graphify` (`safishamsi/graphify` redirects here) |
| Maintainer / Org | `Graphify-Labs` (original author: Safi Shamsi) — **NOT Google** |
| Stars / Forks / Default Branch | `163,180` stars / `15,780` forks / `v8` |
| Pinned Release & Commit | Tag `v0.9.132`, commit `2229fd5871a460d383406b889fe3ba1f7108a418` (`2026-12-20`) |
| Official PyPI Package | `graphifyy==0.9.132` (double `y`; `0.9.14` also exists in PyPI release history) |
| Wheel SHA-256 | `118465ee4112d4565f29d615279d7f500b53bf1b0a8f3fcea2d8dd9680bf6a18` (`graphifyy-0.9.132-py3-none-any.whl`) |
| Sdist SHA-256 | `1304573a47b6e46387098bb136cb23436d7a437beb57c09d9862b97e046dd45f` (`graphifyy-0.9.132.tar.gz`) |
| License | **`Apache-2.0`** on live `v0.9.132` (`LICENSE`, `NOTICE`; `LICENSE-MIT` retained for pre-relicensing contributions). Earlier research notes referenced `0.9.14` (`MIT`). |

### Telemetry, Network, Credentials & Disallowed Paths
- **Telemetry:** None found in core CLI (`graphify/querylog.py` is off by default).
- **Network:** Core AST commands (`update`, `query`, `def`, `callers`, `callees`, `outline`, `importers`, `god-nodes`) make zero outbound network calls. Outbound HTTP occurs only if explicitly invoking `graphify add <url>` or optional LLM semantic extraction (`graphify/llm.py`).
- **Credentials:** Core AST build/query requires zero API keys or credentials.
- **Disallowed paths (never run):** `graphify install`, `graphify antigravity install`, `graphify hook install`, unpinned `SKILL.md` auto-install, Obsidian export, and MCP integration.

---

## 2. Pre-Stated Objective Keep / Discard Gate (Fixed Before Running)

**KEEP** (minimal documented pinned CLI-only integration, no Obsidian/MCP/hooks, trilingual Mozok comments in any code) **only if ALL** of the following hold:
1. **Phase 0 re-verification:** PASS.
2. **Correctness:** Treatment (Graphify, or Graphify + targeted `rg` fallback whose bytes/lines/ms are fully counted) achieves **equal or better correctness** than Baseline (`8/8`).
3. **Net context/proxy reduction after amortisation:** Over a realistic **5-session horizon** (40 cross-module architecture questions, amortising 1 initial graph build + 4 incremental updates and session orientation cost such as `GRAPH_REPORT.md` if read), net measured context bytes (and `ceil(chars/4)` token proxy, explicitly labeled as a proxy) are **>= 20% lower** than Baseline direct reading.
4. **Safety & tests:** Zero writes outside `/tmp/graphify-large-bench-*`, zero personal/client/work data, and all 3 required Node test/gate scripts pass.

Otherwise **DISCARD**, remove `/tmp/graphify-large-bench-*`, leave zero installed dependencies or committed graph artefacts, and open a docs-only PR.

---

## 3. Large Synthetic Corpus & Fixed 8-Question Answer Key

- **Corpus size (code + docs + scripts):** **54 files, 583,831 bytes, 15,319 lines** (~13.3x larger than the prior 44,000-byte / 1,240-line test in PR #17).
  - Includes `backend/src/**/*.rs` (auth, booking, finance, jobs, study, ai, store, routes, main), `assets/js/*.js` (`dashboard.js`, `client-gallery.js`, `consent-registry.js`, `main.js`), `painel.html`, `galeria.html`, `index.html`, `docs/*.md`, `AGENTS.md`, `README.md`, and `scripts/*.mjs`.
- **Isolated build (`graphifyy==0.9.132` AST-only in `/tmp/graphify-large-bench-venv`):**
  - Initial build: `T_build = 4,699.54 ms` (`1,189 nodes, 3,266 edges, 46 communities`).
  - Incremental update (unchanged): `T_update = 1,560.11 ms`.
  - Outputs in `/tmp/graphify-large-bench-out`: `graph.json` (`1,330,691 bytes`), `graph.html` (`1,302,002 bytes`), `GRAPH_REPORT.md` (`16,069 bytes` / `4,005` token proxy), `manifest.json` (`16,308 bytes`).

### Fixed Cross-Module Questions (Q1–Q8)
- **Q1 (Auth + Router + Middleware):** `require_auth_and_rbac`, `AuthStore`, `InMemoryAuthStore`, `PgAuthStore`, `hash_session_token`.
- **Q2 (Gallery Token Flow, Backend → Frontend):** `require_staff_or_gallery_token`, `GalleryStore`, `InMemoryGalleryStore`, `PgGalleryStore`, `X-Gallery-Token`.
- **Q3 (Finance + Dashboard):** `finance_routes`, `InMemoryFinanceStore`, `PgFinanceStore`, `parseBrlToCents`, `/api/v1/finance/`.
- **Q4 (Study + Scheduler + AI):** `study_routes`, `InMemoryStudyStore`, `PgStudyStore`, `schedule_review`, `AiProvider`.
- **Q5 (Booking Overlap Validation + Docs):** `booking_routes`, `InMemoryBookingStore`, `PgBookingStore`, `validate_reservation_range`, `check_within_availability_windows`, `slots_overlap`.
- **Q6 (Jobs State Machine + AI Providers):** `job_routes`, `InMemoryJobStore`, `PgJobStore`, `validate_transition`, `normalize_optional_gallery_id`, `LocalDeterministicProvider`, `OpenAiCompatibleProvider`.
- **Q7 (AppState Bootstrap & Wiring):** `bootstrap_owner_from_env`, `build_provider_from_env`, `AppState`, all 6 `Pg*Store` structs.
- **Q8 (Consent Gate & Test Suite):** `consent-registry`, `check-consent`, `test-client-gallery`, `test-dashboard`.

---

## 4. Before / After Measurements (Per-Question & Total)

| Question | Baseline Direct Read (files / lines / bytes / token proxy* / ms / key) | Graphify `0.9.132` AST-only (lines / bytes / token proxy* / ms / key) | Graphify + `rg` Fallback (extra bytes / token proxy* / ms / key) |
| --- | --- | --- | --- |
| **Q1** | 5 / 1,570 / 52,785 / 13,193 / 0.61 ms / PASS | 54 / 5,078 / 1,269 / 577.46 ms / PASS | 0 / 0 / 0.00 ms / PASS |
| **Q2** | 5 / 1,581 / 56,766 / 14,176 / 0.43 ms / PASS | 52 / 5,031 / 1,257 / 541.95 ms / FAIL (`X-Gallery-Token`) | +1,490 / +372 / +11.75 ms / PASS |
| **Q3** | 4 / 3,363 / 126,331 / 31,549 / 1.01 ms / PASS | 52 / 5,085 / 1,271 / 546.01 ms / FAIL (`/api/v1/finance/`) | +1,068 / +266 / +11.23 ms / PASS |
| **Q4** | 5 / 1,498 / 51,259 / 12,811 / 0.45 ms / PASS | 58 / 5,097 / 1,274 / 532.81 ms / PASS | 0 / 0 / 0.00 ms / PASS |
| **Q5** | 4 / 1,151 / 45,592 / 11,390 / 0.35 ms / PASS | 51 / 5,191 / 1,297 / 568.44 ms / PASS | 0 / 0 / 0.00 ms / PASS |
| **Q6** | 5 / 841 / 28,044 / 7,007 / 0.31 ms / PASS | 63 / 5,181 / 1,295 / 562.84 ms / PASS | 0 / 0 / 0.00 ms / PASS |
| **Q7** | 2 / 410 / 14,290 / 3,571 / 0.15 ms / PASS | 56 / 5,155 / 1,288 / 596.04 ms / PASS | 0 / 0 / 0.00 ms / PASS |
| **Q8** | 4 / 1,936 / 80,885 / 20,154 / 0.45 ms / PASS | 52 / 5,070 / 1,267 / 550.76 ms / PASS | 0 / 0 / 0.00 ms / PASS |
| **TOTAL (per-q sum)** | **34 / 12,350 / 455,952 / 113,851 / 3.76 ms / 8/8** | **438 / 40,888 / 10,218 / 4,476.31 ms / 6/8** | **453 lines / 43,446 B / 10,856 / 4,499.29 ms / 8/8** |
| **TOTAL (dedup session)** | **32 unique / 11,765 / 436,005 / 108,856 / 3.76 ms / 8/8** | — | — |

\* **Token proxy:** `ceil(chars / 4)`. Live model API token counts and per-run Gemini quota deltas are **not exposed** by this tooling environment and are therefore not invented. Reported pre-run quota (user-provided): weekly 73% remaining, 5-hour 95%.

---

## 5. Amortisation & Break-Even Analysis (vs Deduplicated Baseline Session)

| Horizon | Baseline Dedup Session (bytes / token proxy*) | Graphify + `rg`, no `GRAPH_REPORT.md` | Graphify + `rg`, with `GRAPH_REPORT.md` per session | Wall-Clock (Graphify incl. build/update vs local read) |
| --- | --- | --- | --- | --- |
| **1 session (8 q)** | 436,005 B / 108,856 tok | 43,446 B (**-90.0%**) | 59,515 B (**-86.3%**) | 9,199 ms vs 3.8 ms |
| **5 sessions (40 q)** | 2,180,025 B / 544,280 tok | 217,230 B (**-90.0%**) | 297,575 B (**-86.3%**) | 33,436 ms vs 18.8 ms |
| **10 sessions (80 q)** | 4,360,050 B / 1,088,560 tok | 434,460 B (**-90.0%**) | 595,150 B (**-86.3%**) | 63,733 ms vs 37.6 ms |

- **Context/proxy break-even:** **1 session** — even reading `GRAPH_REPORT.md` (`16,069 B`) every session, Graphify + `rg` (`59,515 B`) reduces context by **86.3%** immediately vs reading the 32 unique files (`436,005 B`).
- **Wall-clock break-even:** **Never** against raw local disk reads (`4.5 s` query + `1.6 s` update per session vs `3.8 ms` local read). However, for LLM-backed sessions this local CLI latency is secondary to token/context reduction.

---

## 6. Comparison Against Pre-Stated Gate, Limitations & Verdict

1. **Phase 0 re-verification:** **PASS**.
2. **Correctness:** **PASS** (`8/8` with targeted `rg` fallback for the 2 string literals missed by AST-only indexing vs `8/8` baseline).
3. **Net reduction (5-session horizon):** **PASS** (`-86.3%` with `GRAPH_REPORT.md`, `-90.0%` without; threshold was `>= 20%`).
4. **Safety & cleanup:** **PASS** — zero out-of-scope writes; `/tmp/graphify-large-bench-*` removed.

- **Limitations:**
  - AST-only Graphify misses raw string literals (e.g., HTTP header `X-Gallery-Token`, route string `/api/v1/finance/`), so pairing it with targeted `rg` is required for `8/8` accuracy.
  - `7 .sql` files were skipped because optional `tree_sitter_sql` is not installed.
  - Baseline compares against reading full source files required to verify cross-module chains; a human/agent using smart `rg` slices alone could read less than full files.
  - Live LLM token/quota counters are not exposed by the tooling, so only byte/char proxies (`ceil(chars/4)`) were measured.
- **Final Verdict: KEEP (minimal documented pinned CLI-only integration).** Added `scripts/graphify-local.sh` (pinned `graphifyy==0.9.132`, `/tmp` venv/output, `GRAPHIFY_NO_AUTO_REFRESH=1`, no Obsidian, no MCP, no hooks, no committed graph artefacts). See [graphify-local.md](graphify-local.md) for daily usage, the graph-first + literal fallback search workflow, artefact hygiene, and keep criteria for future re-tests.

