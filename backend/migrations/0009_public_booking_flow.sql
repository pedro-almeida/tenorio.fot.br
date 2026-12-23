-- [PT-BR]: Migração PostgreSQL do fluxo público de reserva com bloqueio temporário, consentimento explícito de imagem, validação de menor/responsável, idempotência e deduplicação de webhooks.
-- [EN-GB]: PostgreSQL migration for the public booking flow with temporary holds, explicit image-use consent, minor/guardian enforcement, idempotency keys, and webhook deduplication.
-- [AI-CTX]:
-- @llm-context: SQLx migration at backend/migrations/0009_public_booking_flow.sql (paired rollback at backend/sql/rollback/0009_public_booking_flow.down.sql).
-- @llm-invariant: Stores server-computed integer-cent pricing, separate timestamped image_use_consent ('yes'|'no'), mandatory guardian fields for minors, unique idempotency_key/order_nsu, and unique (provider, dedup_key) webhook events.
-- @llm-security: Enforces strict CHECK constraints, partial slot-hold index, and redacted SHA-256 webhook event storage without raw PII or secret persistence.

CREATE TABLE IF NOT EXISTS public_bookings (
    booking_id UUID PRIMARY KEY,
    idempotency_key TEXT NOT NULL UNIQUE CHECK (char_length(trim(idempotency_key)) > 0),
    order_nsu TEXT NOT NULL UNIQUE CHECK (char_length(trim(order_nsu)) > 0),

    -- Slot & temporary hold window
    slot_start_at TIMESTAMPTZ NOT NULL,
    slot_end_at TIMESTAMPTZ NOT NULL,
    slot_city TEXT NOT NULL CHECK (char_length(trim(slot_city)) > 0),
    service_kind TEXT NOT NULL CHECK (char_length(trim(service_kind)) > 0),
    notes TEXT NOT NULL DEFAULT '',
    hold_expires_at TIMESTAMPTZ NOT NULL,

    -- Server-authoritative catalog & 50% card-base deposit snapshot (integer cents)
    package_code TEXT NOT NULL CHECK (package_code IN ('essencial', 'completo', 'premium')),
    catalog_version BIGINT NOT NULL CHECK (catalog_version >= 1),
    treated_photos INTEGER NOT NULL CHECK (treated_photos > 0),
    catalog_pix_cents BIGINT NOT NULL CHECK (catalog_pix_cents > 0),
    catalog_card_cents BIGINT NOT NULL CHECK (catalog_card_cents > 0),
    extra_photo_cents BIGINT NOT NULL CHECK (extra_photo_cents > 0),
    expected_deposit_cents BIGINT NOT NULL CHECK (expected_deposit_cents > 0),
    pix_discount_bps INTEGER NULL CHECK (pix_discount_bps IS NULL OR (pix_discount_bps > 0 AND pix_discount_bps < 10000)),
    deposit_invoice_amount_cents BIGINT NULL CHECK (deposit_invoice_amount_cents IS NULL OR deposit_invoice_amount_cents > 0),
    deposit_paid_cents BIGINT NULL CHECK (deposit_paid_cents IS NULL OR deposit_paid_cents > 0),
    deposit_installments INTEGER NULL CHECK (deposit_installments IS NULL OR deposit_installments >= 1),
    deposit_capture_method TEXT NULL CHECK (deposit_capture_method IS NULL OR deposit_capture_method IN ('pix', 'credit_card', 'unknown')),

    -- State machine columns
    booking_status TEXT NOT NULL CHECK (
        booking_status IN (
            'draft',
            'pending_signature',
            'awaiting_deposit',
            'confirmed',
            'expired',
            'canceled',
            'manual_review'
        )
    ),
    contract_status TEXT NOT NULL CHECK (
        contract_status IN (
            'not_created',
            'pending',
            'signed',
            'refused',
            'expired',
            'error'
        )
    ),
    payment_status TEXT NOT NULL CHECK (
        payment_status IN (
            'not_created',
            'pending',
            'paid',
            'refunded',
            'canceled',
            'expired',
            'failed'
        )
    ),
    manual_review_reason TEXT NULL,

    -- Protected client & minor/guardian fields (never logged, never returned unmasked)
    client_name TEXT NOT NULL CHECK (char_length(trim(client_name)) > 0),
    client_cpf TEXT NOT NULL CHECK (char_length(client_cpf) = 11),
    client_email TEXT NOT NULL CHECK (char_length(trim(client_email)) > 0),
    client_phone TEXT NOT NULL CHECK (char_length(trim(client_phone)) > 0),
    client_birth_date DATE NOT NULL,
    is_minor BOOLEAN NOT NULL,
    guardian_name TEXT NULL,
    guardian_cpf TEXT NULL,
    guardian_email TEXT NULL,
    guardian_phone TEXT NULL,
    guardian_relationship TEXT NULL,

    -- Separate explicit consents with independent timestamps
    terms_accepted BOOLEAN NOT NULL CHECK (terms_accepted = TRUE),
    terms_accepted_at TIMESTAMPTZ NOT NULL,
    terms_version TEXT NOT NULL CHECK (char_length(trim(terms_version)) > 0),
    image_use_consent TEXT NOT NULL CHECK (image_use_consent IN ('yes', 'no')),
    image_use_consent_at TIMESTAMPTZ NOT NULL,

    -- External provider references
    autentique_document_id TEXT NULL,
    autentique_signature_url TEXT NULL,
    contract_signed_at TIMESTAMPTZ NULL,
    infinitepay_slug TEXT NULL,
    infinitepay_transaction_nsu TEXT NULL,
    infinitepay_checkout_url TEXT NULL,
    infinitepay_receipt_url TEXT NULL,
    payment_verified_at TIMESTAMPTZ NULL,

    -- Lifecycle timestamps
    confirmed_at TIMESTAMPTZ NULL,
    expired_at TIMESTAMPTZ NULL,
    canceled_at TIMESTAMPTZ NULL,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),

    CHECK (slot_start_at < slot_end_at),
    CHECK (
        (booking_status <> 'confirmed')
        OR (contract_status = 'signed' AND payment_status = 'paid')
    ),
    CHECK (
        (is_minor = FALSE)
        OR (
            guardian_name IS NOT NULL AND char_length(trim(guardian_name)) > 0
            AND guardian_cpf IS NOT NULL AND char_length(guardian_cpf) = 11
            AND guardian_relationship IS NOT NULL AND char_length(trim(guardian_relationship)) > 0
            AND (
                (guardian_email IS NOT NULL AND char_length(trim(guardian_email)) > 0)
                OR (guardian_phone IS NOT NULL AND char_length(trim(guardian_phone)) > 0)
            )
        )
    )
);

CREATE UNIQUE INDEX IF NOT EXISTS idx_public_bookings_active_slot_start
    ON public_bookings (slot_start_at)
    WHERE booking_status IN ('draft', 'pending_signature', 'awaiting_deposit', 'confirmed', 'manual_review');

CREATE INDEX IF NOT EXISTS idx_public_bookings_active_slot_window
    ON public_bookings (slot_start_at, slot_end_at)
    WHERE booking_status IN ('draft', 'pending_signature', 'awaiting_deposit', 'confirmed', 'manual_review');

CREATE INDEX IF NOT EXISTS idx_public_bookings_hold_expires_at
    ON public_bookings (hold_expires_at ASC)
    WHERE booking_status IN ('draft', 'pending_signature', 'awaiting_deposit');

CREATE UNIQUE INDEX IF NOT EXISTS idx_public_bookings_autentique_doc
    ON public_bookings (autentique_document_id)
    WHERE autentique_document_id IS NOT NULL;

CREATE TABLE IF NOT EXISTS idempotency_keys (
    scope TEXT NOT NULL CHECK (scope IN ('booking_create', 'contract_create', 'checkout_create')),
    idempotency_key TEXT NOT NULL CHECK (char_length(trim(idempotency_key)) > 0),
    booking_id UUID NOT NULL REFERENCES public_bookings(booking_id) ON DELETE CASCADE,
    request_fingerprint TEXT NOT NULL CHECK (char_length(trim(request_fingerprint)) > 0),
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    PRIMARY KEY (scope, idempotency_key)
);

CREATE INDEX IF NOT EXISTS idx_idempotency_keys_booking_id
    ON idempotency_keys (booking_id);

CREATE TABLE IF NOT EXISTS webhook_events (
    event_id UUID PRIMARY KEY,
    provider TEXT NOT NULL CHECK (provider IN ('autentique', 'infinitepay')),
    dedup_key TEXT NOT NULL CHECK (char_length(trim(dedup_key)) > 0),
    booking_id UUID NULL REFERENCES public_bookings(booking_id) ON DELETE SET NULL,
    event_kind TEXT NOT NULL CHECK (char_length(trim(event_kind)) > 0),
    payload_sha256 TEXT NOT NULL CHECK (char_length(payload_sha256) = 64),
    outcome TEXT NOT NULL CHECK (char_length(trim(outcome)) > 0),
    received_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    UNIQUE (provider, dedup_key)
);

CREATE INDEX IF NOT EXISTS idx_webhook_events_booking_id
    ON webhook_events (booking_id, received_at DESC);
