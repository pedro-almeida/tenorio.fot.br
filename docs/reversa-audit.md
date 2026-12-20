<!--
[PT-BR]: Relatório de auditoria somente leitura do Reversa (sandeco/reversa) registrando o ponto exato de parada antes de qualquer instalação ou execução.
[EN-GB]: Read-only audit report for Reversa (sandeco/reversa) documenting the exact stop point before any installation or execution.
[AI-CTX]:
@llm-context: Audit artifact at docs/reversa-audit.md documenting why Reversa was not installed or run in pedro-almeida/tenorio.fot.br.
@llm-invariant: Never fake Reversa usage; never install third-party plugins, hooks, or binaries that write out-of-scope or download unapproved executables.
@llm-security: Records verified source, license, outbound download behavior, hook writes, and missing target repository license.
-->

# Reversa Read-Only Audit Report

- **Date:** 2026-12-20
- **Decision:** **STOP — NOT INSTALLED, NOT EXECUTED**
- **Target Repository:** `pedro-almeida/tenorio.fot.br` (static frontend only; no PHP backend; no confirmed `LICENSE` file)

## 1. Source & License Verification

- **Repository:** `https://github.com/sandeco/reversa`
- **Owner:** `sandeco`
- **Version inspected:** `1.3.6` (`package.json`)
- **Stars / Activity:** 2,337 stars; `pushed_at`: `2026-12-20T12:25:57Z`
- **License:** MIT (`LICENSE` file present at repository root)
- **Bundled third-party component:** `agents/impeccable/` (`pbakaus/impeccable`, Apache License 2.0)

## 2. Telemetry & Credential Inspection

- Core CLI files inspected read-only (`bin/reversa.js`, `lib/commands/install.js`, `lib/installer/writer.js`, `lib/installer/bundled.js`).
- **Telemetry:** No telemetry endpoints or phone-home calls were found in the core CLI installer.
- **Credential access:** Core Reversa does not request, store, or transmit LLM API keys.

## 3. Exact Stop Points (Why Install / Run Was Blocked)

1. **Outbound binary download & out-of-scope writes (`agents/impeccable/scripts/impeccable`):**
   - Reversa bundles third-party `agents/impeccable/`. Its launcher script downloads an external platform binary via `curl`/`wget` from:
     `https://github.com/pbakaus/impeccable/releases/download/engine-v$version/impeccable-$os-$arch`
   - It writes outside the repository directory into `$HOME/.impeccable/bin/<version>/`.
2. **Third-party hooks & governance mutation (`lib/installer/writer.js`):**
   - `writer.js` installs third-party hook files (`.reversa/hooks/`, `.reversa/hooks.yml`).
   - It mutates `AGENTS.md`, `.agents/skills/`, and `.gitignore`, violating the run constraints (no unapproved third-party plugins, no third-party hooks).
3. **Missing target license & no legacy backend:**
   - `pedro-almeida/tenorio.fot.br` has no `LICENSE` file and contains only a static frontend (no legacy PHP backend to reverse-engineer).

## 4. Conclusion

Reversa was **not** installed, **not** executed, and **no** Reversa usage is claimed or simulated. Scope specification for the minimal Rust + PostgreSQL Zorya Photo `selections.json` backend slice proceeded strictly from the explicit requirements in the task prompt.
