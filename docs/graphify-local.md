<!--
[PT-BR]: Guia operacional local para o uso isolado do Graphify (graphifyy==0.9.132) via CLI apenas em AST, com fluxo de busca literal de fallback, higiene de artefatos fora do Git e critérios de uso/reavaliação.
[EN-GB]: Local operational guide for isolated AST-only Graphify CLI usage (graphifyy==0.9.132), including exact-literal fallback search workflow, Git artefact hygiene, and use/re-test criteria.
[AI-CTX]:
@llm-context: Operational usage guide at docs/graphify-local.md for scripts/graphify-local.sh, linked from README.md and docs/graphify-audit-benchmark.md.
@llm-invariant: CLI-only isolated mode (pinned graphifyy==0.9.132, no Obsidian, no MCP, no hooks, no SKILL.md auto-install, no global install, no credentials, zero committed graph artefacts); origin is Graphify-Labs (not Google).
@llm-workflow: Defines graph-first + targeted literal search fallback workflow, update/clean lifecycle, when to use vs not use, and keep criteria for future re-tests.
-->

# Graphify Local CLI Guide (`tenorio.fot.br`)

- **Pinned Package:** `graphifyy==0.9.132` (`Apache-2.0`, official repo `https://github.com/Graphify-Labs/graphify`)
- **Origin Correction:** `Graphify-Labs/graphify` (`graphifyy`) is **NOT a Google product** and is unrelated to the Google Knowledge Graph API. It is an open-source local AST/CLI knowledge-graph tool maintained by `Graphify-Labs` (original author: Safi Shamsi). Notion remains the human source of truth.
- **Mode:** **Isolated CLI-only** via [`scripts/graphify-local.sh`](../scripts/graphify-local.sh) — no global installer, no Obsidian, no MCP, no hooks, no `SKILL.md` auto-install, no credentials, and zero committed graph artefacts.
- **Reversa:** Not installed and not used (see [`reversa-audit.md`](reversa-audit.md)).
- **Full Audit & Raw Measurements:** See [`graphify-audit-benchmark.md`](graphify-audit-benchmark.md).

---

## 1. When to Use vs When Not to Use

| Use Graphify (`scripts/graphify-local.sh`) | Do NOT Use Graphify |
| --- | --- |
| Large-context exploration spanning multiple modules/layers | Small tasks or quick one-off checks |
| Repeated cross-module architecture questions across sessions | Single-file edits |
| Onboarding into a large unfamiliar area of the codebase | Exact string literal lookups alone (headers, routes, config keys, env var names) |
| Tracing callers, callees, importers, and high-degree nodes | When raw local wall-clock time matters more than LLM context size |

---

## 2. Two-Step Workflow (Graph First, Fallback Search for Literals)

Because AST-only indexing misses raw string literals (e.g., HTTP header `X-Gallery-Token`, route string `/api/v1/finance/`), always combine **graph first** for cross-module architecture with **targeted exact-literal search** for strings, headers, routes, config keys, and environment variable names:

```bash
# 1. Build or refresh the isolated AST graph (no auto-refresh, /tmp output)
./scripts/graphify-local.sh build
# or:
./scripts/graphify-local.sh update

# 2. Query cross-module architecture via the AST graph
./scripts/graphify-local.sh query "AppState"
./scripts/graphify-local.sh def require_auth_and_rbac
./scripts/graphify-local.sh callers validate_transition
./scripts/graphify-local.sh outline backend/src/main.rs
./scripts/graphify-local.sh god-nodes

# 3. Targeted fallback search for exact string literals / config / env names
./scripts/graphify-local.sh search "X-Gallery-Token"
./scripts/graphify-local.sh search "/api/v1/finance/" assets/js/ backend/src/

# 4. Inspect isolated state or clean all artefacts when done
./scripts/graphify-local.sh status
./scripts/graphify-local.sh clean
```

`search` uses `rg --fixed-strings` (falling back to `grep -rnF` if `rg` is absent), requires zero Python/venv/network, and skips `.git/`, `backend/target/`, `graphify-out/`, `.graphify/`, and `.graphify-venv/`.

---

## 3. Artefact Hygiene & Safety Guardrails

- **Default isolated paths:**
  - `GRAPHIFY_VENV`: `/tmp/graphify-tenorio-venv`
  - `GRAPHIFY_OUT`: `/tmp/graphify-tenorio-out`
  - `GRAPHIFY_NO_AUTO_REFRESH=1` (always exported by the helper)
- **Git hygiene:** `.gitignore` ignores `graphify-out/`, `.graphify/`, `.graphify-venv/`, and `GRAPH_REPORT.md`. `scripts/graphify-local.sh` rejects any `GRAPHIFY_VENV` or `GRAPHIFY_OUT` pointing to `/`, `$HOME`, the repository root, `.git/`, or any non-gitignored path inside the repository.
- **Disallowed modes blocked in code:** `install`, `antigravity`, `hook`, `hooks`, `mcp`, `obsidian`, `skill`, `skills`, `serve`, `watch`, `add`, `llm`, `semantic`, `export`, `daemon`, `global`, and flags `--install`, `--hook`, `--hooks`, `--mcp`, `--obsidian`, `--skill`, `--global`, `--llm`, `--semantic`, `--auto-refresh`, `--export-obsidian`.
- **Credential clearing:** `OPENAI_API_KEY`, `ANTHROPIC_API_KEY`, `GEMINI_API_KEY`, `GOOGLE_API_KEY`, and `ESPECTROIPE_MCP_TOKEN` are unset before invoking Graphify.
- **Refresh lifecycle:** Run `./scripts/graphify-local.sh update` after significant structural changes as the codebase grows. Run `./scripts/graphify-local.sh clean` to delete the isolated venv and output directory completely.
- **CI note:** `node scripts/test-graphify-local.mjs` verifies the helper contract, exact pin, `.gitignore` hygiene, disallowed mode rejection, and `search` fallback locally and in CI with **zero downloads**.

---

## 4. Recorded Benchmark Summary

Token counts marked `proxy*` are `ceil(chars / 4)` proxies, not live API token counters.

| Benchmark | Corpus Size | Correctness | Context / Proxy\* Result | Wall-Clock Note | Verdict |
| --- | --- | --- | --- | --- | --- |
| **Small-context test (PR #17)** | `44,000 B` / `1,240` lines (5 q) | `3/5` vs `5/5` | `+17.1%` overhead (`0%` reduction) | Too small for amortisation | **DISCARD** |
| **Large-context A/B (PR #18)** | `54` files / `583,831 B` / `15,319` lines (8 q) | `6/8` AST-only → **`8/8`** with `rg` fallback vs `8/8` baseline | **`-90.0%`** without `GRAPH_REPORT.md` (`43,446 B` vs `436,005 B` dedup baseline); **`-86.3%`** with `GRAPH_REPORT.md` (`59,515 B` vs `436,005 B`) across 1, 5, and 10 sessions | `4,699.54 ms` build, `1,560.11 ms` update, `4,499.29 ms` query+`rg` vs `3.76 ms` local reads | **KEEP (CLI-only)** |

---

## 5. Keep Criterion for Future Re-Tests (As the Repo Grows)

Re-test periodically as the repository grows. Keep Graphify CLI-only **only if ALL** hold:
1. **Security & provenance:** Pinned version passes provenance/SHA-256 verification with zero telemetry, hooks, MCP, Obsidian, or credential requirements.
2. **Correctness:** Graphify + targeted literal fallback search (`rg`/`grep`) achieves equal or better correctness than baseline direct reads.
3. **Net context reduction:** Over a 5-session amortised horizon, net measured context bytes (and `ceil(chars / 4)` proxy) stay **>= 20% lower** than deduplicated baseline direct reads.
4. **Hygiene & CI:** Zero generated graph artefacts enter Git, zero out-of-scope writes occur, and all repository checks (`check-consent.mjs`, `test-client-gallery.mjs`, `test-dashboard.mjs`, `test-graphify-local.mjs`) stay green.
