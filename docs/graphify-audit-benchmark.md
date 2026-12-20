<!--
[PT-BR]: Auditoria de segurança e procedência (Fase 0) e benchmark sintético isolado (Fase 1) do Graphify (Graphify-Labs/graphify, graphifyy==0.9.132) em pedro-almeida/tenorio.fot.br, registrando o veredito de DESCARTE.
[EN-GB]: Phase 0 security/provenance audit and Phase 1 isolated synthetic benchmark of Graphify (Graphify-Labs/graphify, graphifyy==0.9.132) in pedro-almeida/tenorio.fot.br, recording the DISCARD verdict.
[AI-CTX]:
@llm-context: Documentation-only audit and benchmark record at docs/graphify-audit-benchmark.md.
@llm-invariant: Zero invented token or quota figures; all chars/4 estimates explicitly labeled as proxies; zero installed dependencies or generated graph artefacts retained in the repo; no personal/client/work data.
@llm-security: Records pinned origin, SHA-256 hashes, lookalikes distinguished, telemetry/network/credential audit, disallowed hook/global-install paths, and isolated cleanup verification.
-->

# Graphify Audit & Isolated Synthetic Benchmark

- **Date:** 2026-12-20
- **Branch:** `docs/graphify-audit-benchmark`
- **Phase 0 Audit Verdict:** **PASS (conditional on isolated pinned CLI-only execution)**
- **Phase 1 Benchmark & Final Verdict:** **DISCARD — not installed, not kept, no graph artefacts committed**
- **Scope:** Quiet single-agent mode (no Swarm, no Teamwork, no Obsidian, no MCP, no third-party hooks, no global installs). Reversa is not installed and not used (see [reversa-audit.md](reversa-audit.md)).

---

## 1. Phase 0 — Security & Provenance Audit (Read-Only, Pre-Install)

| Field | Verified Value |
| --- | --- |
| Official Repository | `https://github.com/Graphify-Labs/graphify` (`safishamsi/graphify` redirects here) |
| Maintainer / Org | `Graphify-Labs` (original author: Safi Shamsi) |
| Stars / Forks / Default Branch | 163,178 stars / 15,780 forks / `v8` |
| Pinned Release & Commit | Tag `v0.9.132`, commit `2229fd5871a460d383406b889fe3ba1f7108a418` (`2026-12-20`) |
| Official PyPI Package | `graphifyy==0.9.132` (double `y`) |
| Wheel SHA-256 | `118465ee4112d4565f29d615279d7f500b53bf1b0a8f3fcea2d8dd9680bf6a18` (`graphifyy-0.9.132-py3-none-any.whl`) |
| Sdist SHA-256 | `1304573a47b6e46387098bb136cb23436d7a437beb57c09d9862b97e046dd45f` (`graphifyy-0.9.132.tar.gz`) |
| License | `Apache-2.0` (`LICENSE`, `NOTICE`; `LICENSE-MIT` retained for pre-relicensing contributions) |

### Lookalikes Distinguished
- **PyPI `graphify` (single `y`):** HTTP `404` — not the official package.
- **PyPI `anytechie-graphify` (`0.4.41`):** third-party fork/repackaging.
- **GitHub mirrors/forks:** `HelixDB/graphify-v8`, `KunojiLym/graphifyy-skills`, `matt-riley/agent-skills`, `rdeepak-711/claude-code-skills`, `skills-hub.ai`.

### Telemetry, Network, Credentials & Write Scope
- **Telemetry:** None found in core CLI. `graphify/querylog.py` explicitly maintains a no-telemetry posture and is off by default (`GRAPHIFY_QUERY_LOG_ENABLE`).
- **Network:** Core AST commands (`update`, `query`, `def`, `callers`, `callees`, `outline`, `importers`, `god-nodes`) make zero outbound network calls. Outbound HTTP occurs only if explicitly invoking `graphify add <url>` (`graphify/ingest.py`, SSRF-guarded in `graphify/security.py`) or optional LLM semantic extraction (`graphify/llm.py`). `install.py` and `__main__.py` print a static `https://app.graphify.com/signup?...` URL in help/install output only.
- **Credentials:** Core AST build/query requires zero API keys or credentials.
- **Disallowed paths (never run):**
  - `graphify install` / `graphify antigravity install` writes to `~/.gemini/config/skills/graphify/SKILL.md`, `~/.cache/graphify/skill-locks/`, `.agents/rules/graphify.md`, and `.agents/workflows/graphify.md`.
  - `graphify hook install` writes `.git/hooks/*`.
  - `graphify/skill-agents.md` Step 1 contains an unpinned `uv tool install --upgrade graphifyy` / `pip install graphifyy` snippet.

Because Graphify runs standalone as a local deterministic tree-sitter AST CLI when installed pinned in an isolated `/tmp` virtualenv with `GRAPHIFY_NO_AUTO_REFRESH=1` and `GRAPHIFY_OUT=/tmp/graphify-bench-out`, Phase 0 returned **PASS (conditional)**.

---

## 2. Pre-Stated Keep / Discard Criterion (Fixed Before Running Phase 1)

**KEEP** (minimal documented pinned CLI-only integration, no Obsidian/MCP/hooks) **only if ALL** of the following hold on the 5-question synthetic codebase task:
1. **Correctness:** Graphify arm scores equal or higher than baseline against the fixed 5-item answer key.
2. **Context/token-proxy savings:** Total output bytes (and `ceil(chars/4)` token proxy) are **>= 30% lower** than baseline (`rg`), AND query-phase wall-clock time is `<= 2x` baseline (one-time build time reported separately).
3. **Safety & tests:** Zero writes outside `/tmp/graphify-bench-*`, and all existing checks pass.

Otherwise **DISCARD**, remove `/tmp/graphify-bench-*`, leave zero dependencies or graph artefacts in the repo, and open a docs-only PR.

---

## 3. Phase 1 — Isolated Synthetic Benchmark Method & Measurements

### Tasks (Synthetic Codebase Navigation, No Personal/Client/Work Data)
1. **Q1:** Where is `SITE_CONFIG` defined and which function(s) construct the `wa.me` quote URL in `assets/js/main.js`?
2. **Q2:** Which Rust backend route/handler validates or creates gallery access tokens (`X-Gallery-Token`) and which frontend file/function sends that header?
3. **Q3:** Where is BRL currency parsed into integer cents in `assets/js/dashboard.js` and which Rust module handles `finance` routes?
4. **Q4:** What are the core symbols/functions in `backend/src/study/scheduler.rs` and where is it called/wired in `backend/src/study/`?
5. **Q5:** Which files reference `consent-registry.json` or `consent-registry.js`, and which script enforces the consent gate?

### Isolated Build (Graphify `0.9.132`, AST-Only)
- Installed into `/tmp/graphify-bench-venv` (31 packages, zero optional LLM/MCP/Obsidian extras).
- Built with `GRAPHIFY_NO_AUTO_REFRESH=1 GRAPHIFY_OUT=/tmp/graphify-bench-out graphify update .`.
  - Note: `update` does not accept `--no-viz` (exit 2); ran without `--no-viz`.
- Result: `nodes=1176`, `edges=3252`, `communities=50`; `graph.json` = `1,320,974` bytes, `GRAPH_REPORT.md` = `15,669` bytes, `graph.html` = `1,291,205` bytes.
- Verified **zero writes** to `~/.gemini`, `~/.claude`, `~/.graphify`, `~/.cache/graphify`, `.git/hooks`, `.agents/`, or the repo working tree.

### Before / After Measurements

| Question | Baseline `rg` (cmds / lines / bytes / token proxy* / ms / key) | Graphify `0.9.132` AST (cmds / lines / bytes / token proxy* / ms / key) |
| --- | --- | --- |
| **Q1** | 1 / 55 / 3,334 / 833 / 26.74 ms / PASS | 2 / 15 / 627 / 157 / 505.22 ms / FAIL (missed `SITE_CONFIG` & `wa.me` literal) |
| **Q2** | 1 / 38 / 2,870 / 718 / 16.65 ms / PASS | 1 / 34 / 3,543 / 885 / 622.03 ms / FAIL (BFS truncated 107/136 nodes at `--budget 1000`) |
| **Q3** | 2 / 23 / 1,304 / 325 / 15.83 ms / PASS† | 2 / 81 / 3,902 / 976 / 511.02 ms / PASS |
| **Q4** | 1 / 39 / 2,915 / 729 / 11.95 ms / PASS | 2 / 15 / 839 / 210 / 472.51 ms / PASS |
| **Q5** | 1 / 6 / 133 / 34 / 14.25 ms / PASS | 1 / 38 / 3,446 / 861 / 545.98 ms / PASS |
| **TOTAL** | **6 / 161 / 10,556 / 2,638 / 85.43 ms / 5/5†** | **8 / 183 / 12,357 / 3,088 / 2,656.76 ms / 3/5** |

\* **Token proxy:** `ceil(chars / 4)`. Live model API token counts and per-run Gemini quota deltas are **not exposed** by this tooling environment and are therefore not invented. Reported pre-run quota (user-provided): weekly 73% remaining, 5-hour 97%.  
† The baseline harness script flagged Q3 as `False` only because single-file `rg` omitted the filename prefix for `backend/src/finance/routes.rs`; the route output was returned directly from that file.

### Comparison Against Pre-Stated Criterion
1. **Correctness:** **3/5 vs 5/5** — **FAIL** (AST-only graph misses string literals like `wa.me` / `X-Gallery-Token` and truncated BFS results).
2. **Token proxy & bytes:** **3,088 vs 2,638** (`+17.1%` **more** tokens/bytes, not `-30%`) — **FAIL**. Adding `rg` fallback for Q1 and Q2 would increase Graphify+fallback cost further.
3. **Query wall-clock time:** **2,656.76 ms vs 85.43 ms** (`31.1x` slower, vs `<= 2x`) — **FAIL** (excluding one-time build time).
4. **Safety & cleanup:** **PASS** — zero out-of-scope writes; `/tmp/graphify-bench-venv`, `/tmp/graphify-bench-out`, and `/tmp/graphify-bench-run` removed.

---

## 4. Limitations & Final Verdict

- **Limitations:** `tenorio.fot.br` is a compact repo (~8,195 LOC of HTML/CSS/JS/scripts plus a small Rust backend). Graphify's own documentation notes that small repos fit easily in fast text search and that semantic/multi-modal savings apply mainly to much larger document-heavy corpora. Live LLM token/quota counters are not exposed by the tooling, so only byte/char proxies (`ceil(chars/4)`) and wall-clock time were measured.
- **Final Verdict: DISCARD.** Do not install Graphify in `tenorio.fot.br`, do not add hooks/Obsidian/MCP, and do not commit generated graph artefacts. Continue using targeted `rg` searches and direct file slices.
