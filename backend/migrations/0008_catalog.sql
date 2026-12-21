-- [PT-BR]: Migração PostgreSQL para o catálogo público como fonte única (perfil, áreas de atendimento, serviços, pacotes/itens em centavos inteiros e trilha de auditoria).
-- [EN-GB]: PostgreSQL migration for the public catalog as single source of truth (profile, service areas, services, integer-cent packages/items, and audit history).
-- [AI-CTX]:
-- @llm-context: SQLx migration at backend/migrations/0008_catalog.sql.
-- @llm-invariant: Stores all prices strictly as positive BIGINT integer cents; seeds only approved public catalog data idempotently without overwriting owner edits; zero private or client fields.
-- @llm-security: Enforces table checks, unique stable item IDs, monotonic profile version, and audit foreign-key reference to users(user_id).

CREATE TABLE IF NOT EXISTS catalog_profile (
    profile_id SMALLINT PRIMARY KEY DEFAULT 1 CHECK (profile_id = 1),
    brand TEXT NOT NULL CHECK (char_length(trim(brand)) > 0),
    commercial_phone TEXT NOT NULL CHECK (char_length(trim(commercial_phone)) > 0),
    site TEXT NOT NULL CHECK (char_length(trim(site)) > 0),
    instagram TEXT NOT NULL CHECK (char_length(trim(instagram)) > 0),
    hours TEXT NOT NULL CHECK (char_length(trim(hours)) > 0),
    description TEXT NOT NULL CHECK (char_length(trim(description)) > 0),
    version BIGINT NOT NULL DEFAULT 1 CHECK (version >= 1),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

CREATE TABLE IF NOT EXISTS catalog_service_areas (
    area_name TEXT PRIMARY KEY CHECK (char_length(trim(area_name)) > 0),
    sort_order INTEGER NOT NULL CHECK (sort_order >= 0)
);

CREATE INDEX IF NOT EXISTS idx_catalog_service_areas_sort
    ON catalog_service_areas (sort_order ASC, area_name ASC);

CREATE TABLE IF NOT EXISTS catalog_services (
    service_name TEXT PRIMARY KEY CHECK (char_length(trim(service_name)) > 0),
    sort_order INTEGER NOT NULL CHECK (sort_order >= 0)
);

CREATE INDEX IF NOT EXISTS idx_catalog_services_sort
    ON catalog_services (sort_order ASC, service_name ASC);

CREATE TABLE IF NOT EXISTS catalog_items (
    item_id TEXT PRIMARY KEY CHECK (char_length(trim(item_id)) > 0),
    kind TEXT NOT NULL CHECK (kind IN ('package', 'extra_photo')),
    name TEXT NOT NULL CHECK (char_length(trim(name)) > 0),
    treated_photos INTEGER NOT NULL CHECK (treated_photos >= 0),
    pix_price_cents BIGINT NOT NULL CHECK (pix_price_cents > 0),
    card_price_cents BIGINT NULL CHECK (card_price_cents IS NULL OR card_price_cents > 0),
    sort_order INTEGER NOT NULL CHECK (sort_order >= 0),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    CHECK (
        (kind = 'package' AND card_price_cents IS NOT NULL)
        OR (kind = 'extra_photo' AND card_price_cents IS NULL)
    )
);

CREATE INDEX IF NOT EXISTS idx_catalog_items_sort
    ON catalog_items (sort_order ASC, item_id ASC);

CREATE TABLE IF NOT EXISTS catalog_audit_log (
    audit_id UUID PRIMARY KEY,
    actor_user_id UUID NOT NULL REFERENCES users(user_id) ON DELETE RESTRICT,
    actor_username TEXT NOT NULL CHECK (char_length(trim(actor_username)) > 0),
    target TEXT NOT NULL CHECK (char_length(trim(target)) > 0),
    old_value TEXT NOT NULL,
    new_value TEXT NOT NULL,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

CREATE INDEX IF NOT EXISTS idx_catalog_audit_log_created_at
    ON catalog_audit_log (created_at DESC);

-- Idempotent seed of approved public catalog data.
-- Rule: never duplicate rows and never overwrite an owner edit made after initial seed.
INSERT INTO catalog_profile (
    profile_id,
    brand,
    commercial_phone,
    site,
    instagram,
    hours,
    description,
    version,
    updated_at
)
VALUES (
    1,
    'Tenório Fotografias',
    '(88) 98126-0225',
    'https://tenorio.fot.br/',
    '@tenorio.fot.br',
    'Segunda a sábado, 08:00-20:00, com agendamento. Domingo fechado.',
    'Tenório Fotografias, de Pedro Tenório, fotógrafo no Cariri. Retratos profissionais, formatura, gestante, família, fotografia corporativa e eventos, com direção simples de postura, expressão e luz para quem não sabe posar. Atendimento em Juazeiro do Norte, Crato e Barbalha, com agendamento de segunda a sábado. Preço aberto antes de fechar e nenhuma foto vai para o portfólio sem autorização. O que o olho esquece, a luz guarda.',
    1,
    NOW()
)
ON CONFLICT (profile_id) DO NOTHING;

DO $$
BEGIN
    IF NOT EXISTS (SELECT 1 FROM catalog_service_areas) THEN
        INSERT INTO catalog_service_areas (area_name, sort_order) VALUES
            ('Juazeiro do Norte', 1),
            ('Crato', 2),
            ('Barbalha', 3)
        ON CONFLICT (area_name) DO NOTHING;
    END IF;
END $$;

DO $$
BEGIN
    IF NOT EXISTS (SELECT 1 FROM catalog_services) THEN
        INSERT INTO catalog_services (service_name, sort_order) VALUES
            ('Retrato profissional', 1),
            ('Fotografia de formatura', 2),
            ('Ensaio gestante e família', 3),
            ('Fotografia corporativa', 4),
            ('Fotografia de eventos', 5)
        ON CONFLICT (service_name) DO NOTHING;
    END IF;
END $$;

INSERT INTO catalog_items (
    item_id,
    kind,
    name,
    treated_photos,
    pix_price_cents,
    card_price_cents,
    sort_order,
    updated_at
)
VALUES
    ('pacote-essencial', 'package', 'Essencial', 20, 29990, 32990, 1, NOW()),
    ('pacote-completo', 'package', 'Completo', 35, 39990, 43990, 2, NOW()),
    ('pacote-premium', 'package', 'Premium', 50, 49990, 54990, 3, NOW()),
    ('foto-extra-tratada', 'extra_photo', 'Foto extra tratada', 1, 1000, NULL, 4, NOW())
ON CONFLICT (item_id) DO NOTHING;
