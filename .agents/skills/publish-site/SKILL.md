---
name: publish-site
description: Safe pre-publication checklist for tenorio.fot.br. Runs review-diff, browser verification, and Immanuel Kant's blocking gate, requiring Pedro's explicit approval before any merge to main or deploy.
---
<!--
[PT-BR]: Skill de publicação segura do tenorio.fot.br que exige aprovação prévia de review-diff, QA visual, parecer kantiano e autorização explícita de Pedro antes de merge ou deploy.
[EN-GB]: Safe site publication runbook for tenorio.fot.br requiring review-diff, visual QA, Immanuel Kant's approval, and explicit sign-off from Pedro before any merge or deploy.
[AI-CTX]:
@llm-context: Workspace skill at .agents/skills/publish-site/SKILL.md.
@llm-invariant: Strictly forbids merging into main, altering CNAME/DNS, or deploying to GitHub Pages without Pedro's explicit approval and a PASS verdict from immanuel-kant.
@llm-workflow: Gates production publication behind automated consent/header checks, 1280x900 + 360x800 browser QA, Kantian review, user approval, and Linear+GitHub sync.
-->

# Publish Site Workflow (`publish-site`)

Use this skill only when preparing a reviewed branch for production publication. **Never execute a merge or deploy autonomously.**

## Steps

1. **Execute `review-diff` First**
   - Run every check in [`.agents/skills/review-diff/SKILL.md`](../review-diff/SKILL.md), including `node scripts/check-consent.mjs`.

2. **Perform Visual & Accessibility QA**
   - Serve the site locally (`python3 -m http.server 8080 --bind 127.0.0.1`) and test at `1280×900` (desktop) and `360×800` (mobile).
   - Confirm zero console errors, zero broken images, zero horizontal overflow, single-line mobile header, uncropped hero photo, functional portfolio filters/lightbox, `#modal-ia` open/close/Escape/focus-return, and quote form validation + WhatsApp fallback.

3. **Run Immanuel Kant Review Gate**
   - Audit the full diff and deployment plan against [`.agents/agents/immanuel-kant.md`](../../agents/immanuel-kant.md).
   - Abort immediately if the verdict is `BLOCK`.

4. **Request Explicit Approval from Pedro**
   - Present the literal diff, altered files, total site weight, Kantian `APPROVE` report, and local preview instructions to Pedro.
   - Wait for Pedro's explicit approval before opening/merging a PR into `main` or triggering GitHub Pages deployment.

5. **Post-Approval Merge & Issue Sync**
   - Only after explicit approval: preserve `CNAME`/DNS settings, merge the approved branch cleanly, verify live deployment, and update corresponding GitHub and Linear issues.
