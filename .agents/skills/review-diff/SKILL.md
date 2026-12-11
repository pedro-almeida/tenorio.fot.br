---
name: review-diff
description: Audits branch diffs against main for Modelo B compliance, photo contract consent, trilingual Mozok headers, zero secrets, accessibility, Linear+GitHub parity, and Immanuel Kant's deontological approval before merge or deploy.
---
<!--
[PT-BR]: Skill para auditoria completa de diffs antes de merge, deploy ou envio externo, incluindo revisão de consentimento, cabeçalhos Mozok, segurança e parecer de Immanuel Kant.
[EN-GB]: Skill for auditing branch diffs before merge, deploy, or external dispatch, verifying consent compliance, Mozok headers, security, and Immanuel Kant's deontological review.
[AI-CTX]:
@llm-context: Workspace skill at .agents/skills/review-diff/SKILL.md.
@llm-invariant: Must never approve a diff that violates photo contract consent, exposes secrets, omits Mozok headers, alters main/CNAME/DNS unprompted, or fails Kantian review.
@llm-workflow: Run automated checks, inspect git diff, execute Immanuel Kant checklist, check Linear+GitHub parity, and report diff, changed files, total weight, and preview instructions.
-->

# Review Diff Workflow (`review-diff`)

Use this skill whenever reviewing changes on a feature branch before proposing a merge, deploy, or external send.

## Steps

1. **Verify Branch & Protected Targets**
   - Confirm current working branch is a feature branch (e.g., `antigravity/site-modelo-b`), never `main`.
   - Confirm `main`, `CNAME`, and DNS configurations remain untouched (`git diff main -- CNAME` empty or unchanged).

2. **Inspect Diff & Changed Files**
   - Run `git status` and `git diff --stat main..HEAD` to list every modified, added, and deleted file.
   - Confirm all agent/governance files are in English and all site user-facing copy is in `pt-BR`.

3. **Run Automated Consent, Header & Security Verification**
   - Execute `node scripts/check-consent.mjs` and confirm exit code `0`.
   - Verify no API keys, bearer tokens, or credentials exist anywhere in the working tree or `.agents/mcp_config.json`.
   - Verify `.agents/agents/` contains **only** `immanuel-kant.md`.

4. **Check Modelo B, Pricing, Accessibility & AI Transparency**
   - Confirm pure black/white IDV, local `Chakra Petch`, transparent logo without square background, single-line mobile header at `360px`, uncropped hero photo, visible Pix/card pricing, `pt-BR` AI transparency modal (`#modal-ia`), and `serviço · cidade` captions.

5. **Run Immanuel Kant Deontological Gate**
   - Apply all rules and the 10-point checklist in [`.agents/agents/immanuel-kant.md`](../../agents/immanuel-kant.md).
   - If any item fails, stop with `BLOCK`, stating the violated principle, exact file, and literal reason.

6. **Check Linear + GitHub Parity & Report Metrics**
   - Verify any created GitHub issue is also recorded in Linear.
   - Compute exact changed files, diff summary, total web asset weight vs. repository weight, and clear local preview commands.
