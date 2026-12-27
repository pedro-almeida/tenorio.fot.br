<!--
[PT-BR]: Nota controlada de backup e rollback para a Frente 1 (dados reais em modo sombra no painel administrativo).
[EN-GB]: Controlled backup and rollback note for Front 1 (real photography data in shadow mode in the admin panel).
[AI-CTX]:
@llm-context: Documents zero-migration scope, read-only shadow gates, and rollback procedure for feat/admin-real-data-shadow.
@llm-invariant: Zero database migrations, zero outbound send calls, all send/write gates OFF, human approval mandatory before merge/deploy.
@llm-governance: Must be kept aligned with AGENTS.md and reviewed before any merge or deploy to main.
-->

# Front 1 — Admin Panel Shadow Mode: Backup & Rollback Note

- **Branch:** `feat/admin-real-data-shadow`
- **Scope:** Read-only shadow display for **catalog**, **galleries**, **jobs**, **bookings**, and **social drafts** in `painel.html` and `assets/js/dashboard.js`.
- **Database Migrations:** **None.** Zero SQL migrations or schema changes are executed or required for Front 1.
- **Outbound Send / Write Gates:** **All OFF.**
  - `SHADOW_MODE_GATES.readOnly === true`
  - `SHADOW_MODE_GATES.humanApprovalRequired === true`
  - `SHADOW_MODE_GATES.outboundSendEnabled === false`
  - `SHADOW_MODE_GATES.whatsappSendEnabled === false`
  - `SHADOW_MODE_GATES.chargeSendEnabled === false`
  - `SHADOW_MODE_GATES.socialPublishEnabled === false`

## Pre-Merge / Pre-Deploy Backup Checklist

1. Confirm `git status` is clean on `feat/admin-real-data-shadow` and no secrets or literal client data are tracked.
2. Confirm baseline commit SHA on `main` before merging:
   ```bash
   git rev-parse main
   ```
3. Run synthetic verification before any merge:
   ```bash
   node scripts/test-dashboard.mjs
   ```

## Rollback Procedure

Because Front 1 introduces zero migrations and zero persisted state changes, rollback is purely a code revert:

1. **Before merge:** discard or switch off the isolated branch:
   ```bash
   git checkout main
   ```
2. **After merge:** revert the merge commit on `main` (only with Pedro's explicit authorization):
   ```bash
   git revert -m 1 <merge-commit-sha>
   ```
3. Verify `painel.html` and `assets/js/dashboard.js` return to baseline with `node scripts/test-dashboard.mjs`.
