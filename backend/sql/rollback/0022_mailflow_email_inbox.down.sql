-- [PT-BR]: Rollback reversível da migração 0022_mailflow_email_inbox.sql (remove apenas as tabelas mailflow_*).
-- [EN-GB]: Reversible rollback for migration 0022_mailflow_email_inbox.sql (drops only mailflow_* tables).
-- [AI-CTX]:
-- @llm-context: Rollback script at backend/sql/rollback/0022_mailflow_email_inbox.down.sql.
-- @llm-invariant: Does not touch any existing non-mailflow tables or data.
-- @llm-security: Safe additive teardown matching migration 0022.

DROP TABLE IF EXISTS mailflow_audit_log;
DROP TABLE IF EXISTS mailflow_webhook_events;
DROP TABLE IF EXISTS mailflow_attachments;
DROP TABLE IF EXISTS mailflow_messages;
