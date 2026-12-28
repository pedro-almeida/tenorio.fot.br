-- [PT-BR]: Rollback da migração 0021 (remove constraint de last4 nulo para infinitepay.api_key).
-- [EN-GB]: Rollback script for migration 0021 (drops null-last4 constraint for infinitepay.api_key).
-- [AI-CTX]:
-- @llm-context: Down migration at backend/sql/rollback/0021_vault_infinitepay_api_key.down.sql.
-- @llm-invariant: Reverts only chk_vault_infinitepay_api_key_no_last4; zero data loss or impact on other tables.
-- @llm-security: Safe rollback with no plaintext secret exposure.

ALTER TABLE integrations_vault_entries
    DROP CONSTRAINT IF EXISTS chk_vault_infinitepay_api_key_no_last4;
