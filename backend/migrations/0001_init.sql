-- [PT-BR]: Migração inicial PostgreSQL para metadados de galerias e seleções no fluxo Zorya Photo (sem fotos ou dados pessoais).
-- [EN-GB]: Initial PostgreSQL migration for gallery metadata and selections in the Zorya Photo flow (no photos or personal data).
-- [AI-CTX]:
-- @llm-context: SQLx migration at backend/migrations/0001_init.sql.
-- @llm-invariant: Stores only gallery/selection metadata; never stores image blobs, EXIF, or personal client data.
-- @llm-security: Uses strict constraints (non-negative limits/counts and FK cascade).

CREATE TABLE IF NOT EXISTS galleries (
    gallery_id TEXT PRIMARY KEY,
    title TEXT NOT NULL,
    package_limit INTEGER NOT NULL CHECK (package_limit >= 0),
    items JSONB NOT NULL,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

CREATE TABLE IF NOT EXISTS selections (
    selection_id UUID PRIMARY KEY,
    gallery_id TEXT NOT NULL REFERENCES galleries(gallery_id) ON DELETE CASCADE,
    client_ref TEXT NOT NULL,
    selected_ids JSONB NOT NULL,
    selected_count INTEGER NOT NULL CHECK (selected_count >= 0),
    extra_count INTEGER NOT NULL CHECK (extra_count >= 0),
    notes TEXT,
    submitted_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

CREATE INDEX IF NOT EXISTS idx_selections_gallery_submitted
    ON selections (gallery_id, submitted_at DESC);
