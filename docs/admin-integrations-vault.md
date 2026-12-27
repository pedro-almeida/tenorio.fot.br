<!--
[PT-BR]: Documentação de segurança, criptografia de envelope AEAD e backup/recuperação separados do cofre administrativo de integrações.
[EN-GB]: Security architecture, AEAD envelope encryption, and separated DB/master-key backup and recovery documentation for the owner-only admin integrations vault.
[AI-CTX]:
@llm-context: Design and runbook at docs/admin-integrations-vault.md for Front 4 (feat/admin-integrations-vault).
@llm-invariant: Owner-only private tailnet; KEK only from server env; zero secret values in logs, HTTP responses, SDK errors, UI, or git; all send/write gates OFF.
@llm-security: Specifies per-integration DEK, unique nonce, AAD bound to integration/field/key_version, key rotation, CSRF, step-up reauthentication, rate limiting, strict CSP, and separated backup/recovery.
-->

# Front 4 — Owner-Only Admin Integrations Vault

## 1. Scope & Access Boundaries

- **Owner-only & private tailnet:** Vault routes (`/api/v1/admin/vault/*`) and `#secao-vault` in `painel.html` are restricted to the `owner` role behind the private tailnet boundary (reverse proxy/firewall + server-side session & RBAC).
- **Supported integrations (6):**
  1. `infinitepay` (InfinitePay)
  2. `whatsapp_meta` (WhatsApp / Meta)
  3. `autentique` (Autentique)
  4. `google_calendar` (Google Calendar)
  5. `postpone` (Postpone)
  6. `ai` (AI provider)
- **Write-only UI & redacted API:** Password inputs use `type="password"` with `autocomplete="new-password"` and are cleared immediately after submission. API and UI return only `CONFIGURED` / `MISSING` and at most the last 4 characters when safe — never the secret value.
- **Zero spend / zero sends / gates OFF:** Connection tests (`POST /api/v1/admin/vault/test-read-only`) are strictly read-only probes with zero spend, zero sends, and zero charges. All send/write gates stay OFF and human approval remains mandatory.

## 2. AEAD Envelope Encryption Contract

- **Per-integration DEK:** Each integration/field entry uses a randomly generated Data Encryption Key (DEK).
- **KEK from server environment only:** The Key Encryption Key (KEK) is loaded exclusively from server environment variables (`VAULT_KEK_V{n}`, active version `VAULT_ACTIVE_KEY_VERSION`). Never stored in PostgreSQL, UI, logs, or git.
- **Unique nonce:** Both DEK wrapping (`dek_nonce`) and secret encryption (`value_nonce`) require a fresh, cryptographically random unique nonce per write/rotation.
- **Bound AAD:** Associated Data (`aad`) is deterministically bound to `<integration>:<field_name>:<key_version>` to prevent cross-field or cross-integration ciphertext substitution.
- **Key rotation:** `key_version` tracks the KEK version used to wrap the DEK, enabling staged re-wrapping without downtime.
- **Zeroization:** Plaintext secret buffers and DEKs must be zeroized in memory after encryption/decryption completes.

## 3. Hardening Controls

- **CSRF protection:** All mutating vault endpoints (`PUT`, `DELETE`, `POST`) require a valid `X-CSRF-Token` matching the authenticated session.
- **Owner session (tailnet) & CSRF (no step-up on vault routes):** Insert, rotate, and delete actions require an authenticated owner session (tailnet) and CSRF protection (`X-CSRF-Token` / `X-Requested-With`, SameSite/Origin); step-up reauthentication is removed from vault routes only.
- **Rate limiting:** Vault mutations and read-only probes are rate-limited per owner session.
- **Strict CSP:** Admin routes serving `#secao-vault` enforce a strict Content Security Policy (`default-src 'self'; script-src 'self'; frame-ancestors 'none'`).
- **PII- & secret-free audit log:** `integrations_vault_audit` records only `integration`, `field_name`, `action`, `actor_id`, `key_version`, `status`, and `created_at` — zero secret values.

## 4. Separated Database & Master-Key Backup / Recovery

**Never store the PostgreSQL backup and the KEK master key in the same location, archive, or secret manager.**

### Database Backup (ciphertext only)
1. Take an encrypted PostgreSQL dump (`pg_dump`) of `integrations_vault_entries` and `integrations_vault_audit`.
2. Store the dump in the designated backup storage with restricted owner access.
3. Verify the dump contains only ciphertext (`wrapped_dek`, `ciphertext`) and zero plaintext keys.

### Master-Key (KEK) Backup
1. Store `VAULT_KEK_V{n}` and `VAULT_ACTIVE_KEY_VERSION` **separately** in an offline/hardware-backed or distinct secret store controlled solely by Pedro.
2. Never commit KEKs to git, `.env` files, or DB backups.

### Recovery Procedure
1. Restore the PostgreSQL backup into an isolated target database.
2. Inject the matching `VAULT_KEK_V{n}` version from the separate master-key store into the server environment.
3. Confirm `GET /api/v1/admin/vault/status` returns `CONFIGURED` / `MISSING` (zero secret values).
4. Run read-only connection checks only after Pedro verifies the environment and keeps all send/write gates OFF.

## 5. Rollback Plan

1. **Before merge:** discard or switch off branch `feat/admin-integrations-vault` (`git checkout main`).
2. **After merge:** revert the merge commit on `main` (`git revert -m 1 <merge-commit-sha>`) only with Pedro's explicit approval.
3. If `0020_integrations_vault.sql` was applied in an isolated environment, run `backend/sql/rollback/0020_integrations_vault.down.sql` (drops ciphertext-only vault tables; zero impact on existing photography/booking tables).
