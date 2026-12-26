-- [PT-BR]: Script de rollback da migração 0012 (segundo fator opcional sem JWT, cadernos e sínteses locais do Svitlo).
-- [EN-GB]: Rollback script for migration 0012 (optional second factor without JWT, Svitlo notebooks, and local syntheses).
-- [AI-CTX]:
-- @llm-context: Manual rollback SQL at backend/sql/rollback/0012_svitlo_auth_security_and_synthesis.down.sql.
-- @llm-invariant: Reverses only tables, indexes, and columns introduced by 0012_svitlo_auth_security_and_synthesis.sql in reverse FK order.
-- @llm-security: Preserves base users, sessions, and study_notes tables from 0003 and 0006 untouched.

DROP INDEX IF EXISTS idx_study_syntheses_notebook_created;
DROP TABLE IF EXISTS study_syntheses;

DROP INDEX IF EXISTS idx_study_notes_notebook_id;
ALTER TABLE study_notes
    DROP COLUMN IF EXISTS source_reference,
    DROP COLUMN IF EXISTS notebook_id;

DROP INDEX IF EXISTS idx_study_notebooks_created_at;
DROP TABLE IF EXISTS study_notebooks;

DROP INDEX IF EXISTS idx_auth_2fa_challenges_expires_at;
DROP INDEX IF EXISTS idx_auth_2fa_challenges_user_id;
DROP TABLE IF EXISTS auth_second_factor_challenges;

ALTER TABLE sessions
    DROP COLUMN IF EXISTS second_factor_verified_at;

ALTER TABLE users
    DROP COLUMN IF EXISTS second_factor_last_step,
    DROP COLUMN IF EXISTS second_factor_secret_hex,
    DROP COLUMN IF EXISTS second_factor_enabled;
