-- [PT-BR]: Migração PostgreSQL para fila local de entrada (inbound) e prontidão de piloto Tenório com leads sintéticos, detecção de duplicidade, pipeline novo->qualificado->piloto->proposta e checklist de onboarding de piloto.
-- [EN-GB]: PostgreSQL migration for Tenório local inbound lead capture and pilot readiness with synthetic leads, duplicate detection, novo->qualificado->piloto->proposta pipeline, and pilot onboarding checklist.
-- [AI-CTX]:
-- @llm-context: SQLx migration at backend/migrations/0017_tenorio_inbound_leads.sql.
-- @llm-invariant: Stores strictly synthetic lead identifiers and metadata (zero literal PII, zero email/phone/CPF, zero external sends); enforces status pipeline and dedup_key uniqueness at DB level.
-- @llm-security: Enforces CHECK constraints on source, interest, budget_band, status, and explicit consent_flag before qualification.

CREATE TABLE IF NOT EXISTS tenorio_inbound_leads (
    lead_id UUID PRIMARY KEY,
    synthetic_ref TEXT NOT NULL,
    source TEXT NOT NULL
        CHECK (source IN ('site_direto', 'instagram_organico', 'indicacao_local', 'portfolio_qr', 'demo_local')),
    interest TEXT NOT NULL
        CHECK (interest IN ('ensaio_essencial', 'ensaio_completo', 'ensaio_premium', 'piloto_zorya', 'piloto_svitanok', 'piloto_combinado')),
    budget_band TEXT NOT NULL
        CHECK (budget_band IN ('ate_350', 'entre_350_500', 'entre_500_800', 'acima_800', 'piloto_sob_consulta')),
    date_window TEXT NOT NULL,
    consent_flag BOOLEAN NOT NULL DEFAULT FALSE,
    consent_recorded_at TIMESTAMPTZ NULL,
    status TEXT NOT NULL DEFAULT 'novo'
        CHECK (status IN ('novo', 'qualificado', 'piloto', 'proposta')),
    dedup_key TEXT NOT NULL,
    notes TEXT NOT NULL DEFAULT '',
    pilot_checklist JSONB NOT NULL DEFAULT '{}'::jsonb,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    CONSTRAINT chk_tenorio_inbound_consent_for_qualified
        CHECK (status = 'novo' OR consent_flag = TRUE)
);

CREATE UNIQUE INDEX IF NOT EXISTS uq_tenorio_inbound_leads_dedup_key
    ON tenorio_inbound_leads (dedup_key);

CREATE INDEX IF NOT EXISTS idx_tenorio_inbound_leads_status_created
    ON tenorio_inbound_leads (status, created_at DESC);

CREATE INDEX IF NOT EXISTS idx_tenorio_inbound_leads_ref_interest
    ON tenorio_inbound_leads (LOWER(synthetic_ref), interest);
