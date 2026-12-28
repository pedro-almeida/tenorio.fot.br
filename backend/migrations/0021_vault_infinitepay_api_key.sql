-- [PT-BR]: Garante que a chave da API InfinitePay no cofre nunca armazene prévia parcial (last4) em repouso.
-- [EN-GB]: Enforces at database level that the InfinitePay API key vault entry never stores a partial preview (last4) at rest.
-- [AI-CTX]:
-- @llm-context: Additive migration at backend/migrations/0021_vault_infinitepay_api_key.sql.
-- @llm-invariant: infinitepay.api_key is strictly write-only with last4 IS NULL; encrypted envelope columns remain unchanged.
-- @llm-security: Prevents accidental storage of secret previews for the InfinitePay X-Api-Key field.

UPDATE integrations_vault_entries
SET last4 = NULL
WHERE integration = 'infinitepay'
  AND field_name = 'api_key'
  AND last4 IS NOT NULL;

ALTER TABLE integrations_vault_entries
    ADD CONSTRAINT chk_vault_infinitepay_api_key_no_last4
    CHECK (NOT (integration = 'infinitepay' AND field_name = 'api_key' AND last4 IS NOT NULL));
