-- [PT-BR]: Migração PostgreSQL para galeria local Zorya: papel escopado em tokens (guest/editor), registros sintéticos de mídia e fila de edição, downloads, liberações de impressão e aprovação humana explícita de publicação (auto_publish sempre FALSE).
-- [EN-GB]: PostgreSQL migration for Zorya local gallery: scoped token roles (guest/editor), synthetic media records and editing queue, download records, print releases, and explicit human publication approval (auto_publish always FALSE).
-- [AI-CTX]:
-- @llm-context: SQLx migration at backend/migrations/0016_zorya_local_gallery_queue.sql.
-- @llm-invariant: Stores strictly synthetic/opaque metadata references (zero image blobs, zero EXIF, zero literal PII) and enforces auto_publish = FALSE at DB level.
-- @llm-security: Enforces CHECK constraints on token_role, edit_status, download format, and explicit human publication approval.

ALTER TABLE gallery_access_tokens
    ADD COLUMN IF NOT EXISTS token_role TEXT NOT NULL DEFAULT 'guest'
    CHECK (token_role IN ('guest', 'editor'));

CREATE TABLE IF NOT EXISTS zorya_media_records (
    media_id UUID PRIMARY KEY,
    gallery_id TEXT NOT NULL REFERENCES galleries(gallery_id) ON DELETE CASCADE,
    item_id TEXT NOT NULL,
    synthetic_ref TEXT NOT NULL,
    filename TEXT NOT NULL,
    mime_type TEXT NOT NULL,
    width_px INTEGER NOT NULL CHECK (width_px > 0),
    height_px INTEGER NOT NULL CHECK (height_px > 0),
    checksum_sha256 TEXT NOT NULL,
    watermark_profile TEXT NOT NULL DEFAULT 'proof_grid',
    edit_status TEXT NOT NULL DEFAULT 'queued'
        CHECK (edit_status IN ('queued', 'in_progress', 'ready_for_review', 'approved', 'rejected')),
    editor_notes TEXT NULL,
    assigned_editor TEXT NULL,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    UNIQUE (gallery_id, item_id)
);

CREATE INDEX IF NOT EXISTS idx_zorya_media_gallery_status
    ON zorya_media_records (gallery_id, edit_status, created_at DESC);

CREATE TABLE IF NOT EXISTS zorya_download_records (
    download_id UUID PRIMARY KEY,
    gallery_id TEXT NOT NULL REFERENCES galleries(gallery_id) ON DELETE CASCADE,
    media_id UUID NOT NULL REFERENCES zorya_media_records(media_id) ON DELETE CASCADE,
    actor_role TEXT NOT NULL CHECK (actor_role IN ('owner', 'member', 'viewer', 'editor', 'guest')),
    actor_ref TEXT NOT NULL,
    format TEXT NOT NULL CHECK (format IN ('web_proof', 'high_res_local', 'print_master')),
    recorded_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

CREATE INDEX IF NOT EXISTS idx_zorya_downloads_gallery_recorded
    ON zorya_download_records (gallery_id, recorded_at DESC);

CREATE TABLE IF NOT EXISTS zorya_print_releases (
    release_id UUID PRIMARY KEY,
    gallery_id TEXT NOT NULL REFERENCES galleries(gallery_id) ON DELETE CASCADE,
    recipient_ref TEXT NOT NULL,
    allowed_media_ids JSONB NOT NULL,
    max_print_size TEXT NOT NULL,
    personal_use_only BOOLEAN NOT NULL DEFAULT TRUE,
    issued_by TEXT NOT NULL,
    issued_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    revoked_at TIMESTAMPTZ NULL
);

CREATE INDEX IF NOT EXISTS idx_zorya_print_releases_gallery_issued
    ON zorya_print_releases (gallery_id, issued_at DESC);

CREATE TABLE IF NOT EXISTS zorya_publication_approvals (
    approval_id UUID PRIMARY KEY,
    gallery_id TEXT NOT NULL REFERENCES galleries(gallery_id) ON DELETE CASCADE,
    media_ids JSONB NOT NULL,
    status TEXT NOT NULL DEFAULT 'pending_human_approval'
        CHECK (status IN ('pending_human_approval', 'approved_for_manual_publish', 'rejected')),
    auto_publish BOOLEAN NOT NULL DEFAULT FALSE CHECK (auto_publish = FALSE),
    requested_by TEXT NOT NULL,
    requested_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    decided_by TEXT NULL,
    decided_at TIMESTAMPTZ NULL,
    human_decision_note TEXT NULL,
    explicit_human_confirmation BOOLEAN NOT NULL DEFAULT FALSE
);

CREATE INDEX IF NOT EXISTS idx_zorya_pub_approvals_gallery_requested
    ON zorya_publication_approvals (gallery_id, requested_at DESC);
