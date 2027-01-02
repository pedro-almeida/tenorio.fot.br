<!--
[PT-BR]: Contrato isolado e offline de fallback para caixa pedro inexistente (issue #178), sem DNS nem e-mail real.
[EN-GB]: Isolated offline mailbox-fallback contract for missing pedro mailbox (issue #178), with zero DNS or real email.
[AI-CTX]:
@llm-context: Documentation for scripts/mailbox-fallback.mjs and scripts/test-mailbox-fallback.mjs addressing issue #178.
@llm-invariant: Zero DNS changes, zero real email sending, zero secrets/PII in logs; kept isolated from PR #186 (issue #183).
@llm-governance: Conservative fail-closed defaults with explicit contingency_required state when both primary and fallback fail.
-->

# Mailbox Fallback Contract (`#178`)

Standalone, offline-testable fallback contract for when the `pedro` mailbox does not exist or cannot be reached.

- **Module:** `scripts/mailbox-fallback.mjs`
- **Offline tests:** `scripts/test-mailbox-fallback.mjs`
- **Scope:** zero DNS changes, zero real e-mail sending, zero external network calls, zero credentials.

## Contract Summary

- **Inputs (`request`):** `mailbox` (valid local-part or e-mail address, no control chars), `messageId`, `idempotencyKey`, optional `subject`/`body` (passed only to injected handlers; never logged).
- **Outputs:** `{ status, route, attempts, fallbackReason, deduplicated, persistedId, errorCode }`.
- **Triggers:**
  - `MAILBOX_NOT_FOUND` (explicit code, HTTP `404`, or SMTP `550`): skips retry and invokes `fallbackDeliver`.
  - `PROVIDER_TIMEOUT` / `PROVIDER_ERROR`: retries primary up to `maxRetries` (default `1`, capped at `3`), bounded by `timeoutMs` (default `250`, capped at `30000`), then invokes `fallbackDeliver`.
  - `INVALID_INPUT`: fails closed with `status: 'rejected'`, zero provider calls, and nothing written to the idempotency store.
- **Contingency (no silent loss):** if both primary and fallback fail, returns `status: 'contingency_required'` with `errorCode: 'CONTINGENCY_REQUIRED'` and does not cache the failure as delivered.
- **Idempotency:** duplicate `idempotencyKey` replays the previously persisted safe result with `deduplicated: true`.
- **Redaction:** structured log entries contain only `timestamp`, `event`, `messageId`, masked `mailboxHint`, `route`, `attempts`, `reason`, and `errorCode`.

## Relationship with PR #186 & Deploy

PR #186 (`feat/issue-183-resend-mailflow`) implements the full Resend/Mailflow inbox behind feature flags (`MAILFLOW_ENABLED=false`, `MAILFLOW_SEND_ENABLED=false`, `MAILFLOW_MOCK_MODE=true`). This PR stays strictly isolated (no shared files edited) and does not perform any DNS cutover or deploy.

## Verification

```bash
node scripts/test-mailbox-fallback.mjs
node scripts/check-consent.mjs
```
