-- [PT-BR]: Script de rollback reversível da migração 0017 (fila local de entrada e prontidão de piloto Tenório).
-- [EN-GB]: Reversible rollback script for migration 0017 (Tenório local inbound leads and pilot readiness).
-- [AI-CTX]:
-- @llm-context: Manual rollback SQL at backend/sql/rollback/0017_tenorio_inbound_leads.down.sql paired with backend/migrations/0017_tenorio_inbound_leads.sql.
-- @llm-invariant: Drops only 0017 Tenório inbound indexes and table; never touches catalog, auth, booking, finance, jobs, study, or gallery tables.
-- @llm-security: Reversible schema rollback without affecting other isolated Mriya2 domains.

DROP INDEX IF EXISTS idx_tenorio_inbound_leads_ref_interest;
DROP INDEX IF EXISTS idx_tenorio_inbound_leads_status_created;
DROP INDEX IF EXISTS uq_tenorio_inbound_leads_dedup_key;
DROP TABLE IF EXISTS tenorio_inbound_leads;
