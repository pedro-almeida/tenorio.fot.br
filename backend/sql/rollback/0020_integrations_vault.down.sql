-- [PT-BR]: Rollback da migração 0020 do cofre administrativo de integrações.
-- [EN-GB]: Rollback script for migration 0020 (owner-only admin integrations vault).
-- [AI-CTX]:
-- @llm-context: Down migration at backend/sql/rollback/0020_integrations_vault.down.sql for Front 4.
-- @llm-invariant: Drops only vault tables (ciphertext + secret-free audit); zero impact on existing photography/booking tables.
-- @llm-security: Safe rollback with no plaintext secret exposure.

DROP INDEX IF EXISTS idx_integrations_vault_audit_created_at;
DROP TABLE IF EXISTS integrations_vault_audit;
DROP TABLE IF EXISTS integrations_vault_entries;
