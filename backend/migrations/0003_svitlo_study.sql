-- [PT-BR]: Migração PostgreSQL da primeira fatia de estudos do Svitlo (notas, cartões de revisão espaçada e histórico de revisões explicáveis).
-- [EN-GB]: PostgreSQL migration for the first Svitlo study slice (notes, spaced-review cards, and explainable review history).
-- [AI-CTX]:
-- @llm-context: SQLx migration at backend/migrations/0003_svitlo_study.sql.
-- @llm-invariant: Stores study notes, cards, and FSRS-like scheduling state with strict bounds; zero personal, client, or work data.
-- @llm-security: Enforces CHECK constraints, foreign keys, and query indexes for due-queue and note lookups.

CREATE TABLE IF NOT EXISTS study_notes (
    note_id UUID PRIMARY KEY,
    title TEXT NOT NULL,
    body TEXT NOT NULL,
    tags TEXT[] NOT NULL DEFAULT '{}',
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

CREATE INDEX IF NOT EXISTS idx_study_notes_created_at
    ON study_notes (created_at DESC);

CREATE TABLE IF NOT EXISTS study_cards (
    card_id UUID PRIMARY KEY,
    note_id UUID REFERENCES study_notes(note_id) ON DELETE SET NULL,
    front TEXT NOT NULL,
    back TEXT NOT NULL,
    tags TEXT[] NOT NULL DEFAULT '{}',
    stability_days DOUBLE PRECISION NOT NULL DEFAULT 1.0 CHECK (stability_days >= 1.0 AND stability_days <= 3650.0),
    difficulty DOUBLE PRECISION NOT NULL DEFAULT 5.0 CHECK (difficulty >= 1.0 AND difficulty <= 10.0),
    reps INTEGER NOT NULL DEFAULT 0 CHECK (reps >= 0),
    lapses INTEGER NOT NULL DEFAULT 0 CHECK (lapses >= 0),
    last_interval_days INTEGER NOT NULL DEFAULT 0 CHECK (last_interval_days >= 0),
    due_on DATE NOT NULL,
    last_reviewed_at TIMESTAMPTZ,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

CREATE INDEX IF NOT EXISTS idx_study_cards_due_on
    ON study_cards (due_on ASC, lapses DESC, created_at ASC);

CREATE INDEX IF NOT EXISTS idx_study_cards_note_id
    ON study_cards (note_id);

CREATE TABLE IF NOT EXISTS study_reviews (
    review_id UUID PRIMARY KEY,
    card_id UUID NOT NULL REFERENCES study_cards(card_id) ON DELETE CASCADE,
    outcome TEXT NOT NULL CHECK (outcome IN ('correct', 'incorrect')),
    reviewed_on DATE NOT NULL,
    previous_interval_days INTEGER NOT NULL CHECK (previous_interval_days >= 0),
    next_interval_days INTEGER NOT NULL CHECK (next_interval_days >= 1),
    next_due_on DATE NOT NULL,
    stability_days DOUBLE PRECISION NOT NULL CHECK (stability_days >= 1.0 AND stability_days <= 3650.0),
    difficulty DOUBLE PRECISION NOT NULL CHECK (difficulty >= 1.0 AND difficulty <= 10.0),
    explanation TEXT NOT NULL,
    reviewed_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

CREATE INDEX IF NOT EXISTS idx_study_reviews_card_reviewed
    ON study_reviews (card_id, reviewed_at DESC);
