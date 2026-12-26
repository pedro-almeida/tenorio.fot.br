-- [PT-BR]: Migração incremental do Svitlo para Acervo (fontes sintéticas, chunks com página/timestamp e hash SHA-256, consentimento explícito para IA/nuvem), Diálogo com citações verificáveis e Bancada (quizzes e registros de jobs de áudio de estudo).
-- [EN-GB]: Forward migration for Svitlo Acervo (synthetic sources, page/timestamped SHA-256 chunks, explicit AI/cloud consent), Diálogo with verifiable citations, and Bancada (quizzes and study-audio job records).
-- [AI-CTX]:
-- @llm-context: SQLx migration at backend/migrations/0015_svitlo_acervo_dialogo_bancada.sql.
-- @llm-invariant: Preserves prior migration checksums; forbids personal data in sources; enforces explicit consent fields and SHA-256 hashes for verifiable citations.
-- @llm-security: Enforces CHECK constraints for source kinds, consent scopes/statuses, non-negative page/timestamp bounds, and FK cascades.

CREATE TABLE IF NOT EXISTS study_sources (
    source_id UUID PRIMARY KEY,
    notebook_id UUID NOT NULL REFERENCES study_notebooks(notebook_id) ON DELETE CASCADE,
    title TEXT NOT NULL CHECK (char_length(trim(title)) > 0),
    source_kind TEXT NOT NULL CHECK (
        source_kind IN ('text', 'markdown', 'transcript', 'pdf_extract', 'audio_transcript')
    ),
    origin TEXT NOT NULL CHECK (
        origin IN (
            'author_original',
            'public_domain',
            'open_license',
            'explicit_third_party_consent'
        )
    ),
    reference TEXT NOT NULL CHECK (char_length(trim(reference)) > 0),
    license TEXT NULL,
    content TEXT NOT NULL CHECK (char_length(trim(content)) > 0),
    content_hash TEXT NOT NULL CHECK (char_length(content_hash) = 64),
    consent_status TEXT NOT NULL CHECK (
        consent_status IN (
            'self_authored',
            'explicit_consent_recorded',
            'pending_verification',
            'revoked'
        )
    ),
    consent_scope TEXT NOT NULL CHECK (
        consent_scope IN (
            'local_study_only',
            'local_synthesis_allowed',
            'ai_cloud_allowed'
        )
    ),
    ai_cloud_consent_explicit BOOLEAN NOT NULL DEFAULT FALSE,
    contains_personal_data BOOLEAN NOT NULL DEFAULT FALSE CHECK (contains_personal_data = FALSE),
    consent_recorded_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

CREATE INDEX IF NOT EXISTS idx_study_sources_notebook_created
    ON study_sources (notebook_id, created_at DESC);

CREATE TABLE IF NOT EXISTS study_source_chunks (
    chunk_id UUID PRIMARY KEY,
    source_id UUID NOT NULL REFERENCES study_sources(source_id) ON DELETE CASCADE,
    notebook_id UUID NOT NULL REFERENCES study_notebooks(notebook_id) ON DELETE CASCADE,
    chunk_index INTEGER NOT NULL CHECK (chunk_index >= 0),
    content TEXT NOT NULL CHECK (char_length(trim(content)) > 0),
    page_number INTEGER NULL CHECK (page_number IS NULL OR page_number >= 1),
    timestamp_ms BIGINT NULL CHECK (timestamp_ms IS NULL OR timestamp_ms >= 0),
    content_hash TEXT NOT NULL CHECK (char_length(content_hash) = 64),
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    UNIQUE (source_id, chunk_index)
);

CREATE INDEX IF NOT EXISTS idx_study_source_chunks_notebook
    ON study_source_chunks (notebook_id, source_id, chunk_index ASC);

CREATE TABLE IF NOT EXISTS study_dialog_turns (
    turn_id UUID PRIMARY KEY,
    notebook_id UUID NOT NULL REFERENCES study_notebooks(notebook_id) ON DELETE CASCADE,
    question TEXT NOT NULL CHECK (char_length(trim(question)) > 0),
    answer TEXT NOT NULL CHECK (char_length(trim(answer)) > 0),
    citations JSONB NOT NULL,
    mode TEXT NOT NULL CHECK (mode IN ('local_grounded', 'ai_cloud_assisted')),
    uses_external_ai BOOLEAN NOT NULL DEFAULT FALSE,
    engine TEXT NOT NULL,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

CREATE INDEX IF NOT EXISTS idx_study_dialog_turns_notebook_created
    ON study_dialog_turns (notebook_id, created_at DESC);

CREATE TABLE IF NOT EXISTS study_quizzes (
    quiz_id UUID PRIMARY KEY,
    notebook_id UUID NOT NULL REFERENCES study_notebooks(notebook_id) ON DELETE CASCADE,
    title TEXT NOT NULL CHECK (char_length(trim(title)) > 0),
    questions JSONB NOT NULL,
    last_score INTEGER NULL CHECK (last_score IS NULL OR last_score >= 0),
    last_total INTEGER NULL CHECK (last_total IS NULL OR last_total >= 1),
    attempts_count INTEGER NOT NULL DEFAULT 0 CHECK (attempts_count >= 0),
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

CREATE INDEX IF NOT EXISTS idx_study_quizzes_notebook_created
    ON study_quizzes (notebook_id, created_at DESC);

CREATE TABLE IF NOT EXISTS study_audio_jobs (
    audio_job_id UUID PRIMARY KEY,
    notebook_id UUID NOT NULL REFERENCES study_notebooks(notebook_id) ON DELETE CASCADE,
    title TEXT NOT NULL CHECK (char_length(trim(title)) > 0),
    format TEXT NOT NULL CHECK (format IN ('briefing', 'dialogue_duo', 'flashcard_drill')),
    language TEXT NOT NULL DEFAULT 'pt-BR',
    status TEXT NOT NULL CHECK (status IN ('queued', 'script_ready', 'completed', 'cancelled')),
    script_text TEXT NOT NULL CHECK (char_length(trim(script_text)) > 0),
    citations JSONB NOT NULL,
    estimated_duration_secs INTEGER NOT NULL CHECK (estimated_duration_secs >= 1),
    uses_external_ai BOOLEAN NOT NULL DEFAULT FALSE CHECK (uses_external_ai = FALSE),
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

CREATE INDEX IF NOT EXISTS idx_study_audio_jobs_notebook_created
    ON study_audio_jobs (notebook_id, created_at DESC);
