-- [PT-BR]: Migração PostgreSQL da primeira fatia de reservas do Mistse (recursos, janelas de disponibilidade e reservas com detecção de conflito).
-- [EN-GB]: PostgreSQL migration for the first Mistse booking slice (resources, availability windows, and reservations with conflict detection).
-- [AI-CTX]:
-- @llm-context: SQLx migration at backend/migrations/0004_mistse_booking.sql.
-- @llm-invariant: Stores bookable resources, weekday availability windows, and synthetic-holder reservations; zero payments, zero personal/client/work data.
-- @llm-security: Enforces CHECK constraints, foreign keys, and partial indexes for active reservation overlap lookups.

CREATE TABLE IF NOT EXISTS booking_resources (
    resource_id UUID PRIMARY KEY,
    name TEXT NOT NULL,
    resource_kind TEXT NOT NULL CHECK (resource_kind IN ('room', 'studio', 'equipment')),
    description TEXT NOT NULL DEFAULT '',
    capacity INTEGER NOT NULL DEFAULT 1 CHECK (capacity >= 1),
    active BOOLEAN NOT NULL DEFAULT TRUE,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

CREATE INDEX IF NOT EXISTS idx_booking_resources_created_at
    ON booking_resources (created_at DESC);

CREATE TABLE IF NOT EXISTS booking_availability_windows (
    window_id UUID PRIMARY KEY,
    resource_id UUID NOT NULL REFERENCES booking_resources(resource_id) ON DELETE CASCADE,
    weekday SMALLINT NOT NULL CHECK (weekday >= 1 AND weekday <= 7),
    start_time TIME NOT NULL,
    end_time TIME NOT NULL,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    CHECK (start_time < end_time)
);

CREATE INDEX IF NOT EXISTS idx_booking_windows_resource_weekday
    ON booking_availability_windows (resource_id, weekday, start_time);

CREATE TABLE IF NOT EXISTS booking_reservations (
    reservation_id UUID PRIMARY KEY,
    resource_id UUID NOT NULL REFERENCES booking_resources(resource_id) ON DELETE CASCADE,
    holder_id TEXT NOT NULL,
    title TEXT NOT NULL,
    notes TEXT NOT NULL DEFAULT '',
    start_at TIMESTAMPTZ NOT NULL,
    end_at TIMESTAMPTZ NOT NULL,
    status TEXT NOT NULL DEFAULT 'active' CHECK (status IN ('active', 'cancelled')),
    cancelled_at TIMESTAMPTZ,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    CHECK (start_at < end_at)
);

CREATE INDEX IF NOT EXISTS idx_booking_reservations_active_resource_time
    ON booking_reservations (resource_id, start_at, end_at)
    WHERE status = 'active';

CREATE INDEX IF NOT EXISTS idx_booking_reservations_time
    ON booking_reservations (start_at, end_at);
