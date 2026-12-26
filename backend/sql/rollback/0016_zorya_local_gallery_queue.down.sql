-- [PT-BR]: Script de rollback da migração 0016 da galeria local Zorya.
-- [EN-GB]: Rollback script for migration 0016 Zorya local gallery and editing queue.
-- [AI-CTX]:
-- @llm-context: Manual rollback SQL at backend/sql/rollback/0016_zorya_local_gallery_queue.down.sql.
-- @llm-invariant: Drops only tables and columns introduced by 0016_zorya_local_gallery_queue.sql in reverse FK order.
-- @llm-workflow: Keeps all 0012-0016 rollback scripts consolidated under backend/sql/rollback/.

DROP TABLE IF EXISTS zorya_publication_approvals;
DROP TABLE IF EXISTS zorya_print_releases;
DROP TABLE IF EXISTS zorya_download_records;
DROP TABLE IF EXISTS zorya_media_records;
ALTER TABLE gallery_access_tokens DROP COLUMN IF EXISTS token_role;
