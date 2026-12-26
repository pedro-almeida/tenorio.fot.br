-- [PT-BR]: Script de rollback da migração 0015 do Svitlo (Acervo, Diálogo e Bancada).
-- [EN-GB]: Rollback script for Svitlo migration 0015 (Acervo, Diálogo, and Bancada).
-- [AI-CTX]:
-- @llm-context: Manual rollback SQL at backend/sql/rollback/0015_svitlo_acervo_dialogo_bancada.down.sql.
-- @llm-invariant: Drops only tables introduced by 0015_svitlo_acervo_dialogo_bancada.sql in reverse FK order.
-- @llm-security: Preserves study_notebooks, study_notes, study_cards, study_reviews, and study_syntheses untouched.

DROP TABLE IF EXISTS study_audio_jobs;
DROP TABLE IF EXISTS study_quizzes;
DROP TABLE IF EXISTS study_dialog_turns;
DROP TABLE IF EXISTS study_source_chunks;
DROP TABLE IF EXISTS study_sources;
