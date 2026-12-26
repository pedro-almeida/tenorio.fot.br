-- [PT-BR]: Reversão da migração 0016 da galeria local Zorya.
-- [EN-GB]: Down migration for 0016 Zorya local gallery and editing queue.
-- [AI-CTX]:
-- @llm-context: SQLx down migration at backend/migrations/0016_zorya_local_gallery_queue.down.sql.
-- @llm-invariant: Drops only tables and columns introduced by 0016_zorya_local_gallery_queue.sql.
-- @llm-workflow: Reverses Zorya local gallery queue schema cleanly.

DROP TABLE IF EXISTS zorya_publication_approvals;
DROP TABLE IF EXISTS zorya_print_releases;
DROP TABLE IF EXISTS zorya_download_records;
DROP TABLE IF EXISTS zorya_media_records;
ALTER TABLE gallery_access_tokens DROP COLUMN IF EXISTS token_role;
