-- [PT-BR]: Pedidos de reserva, consentimento, contrato Autentique, sinal InfinitePay de 50 por cento e eventos idempotentes.
-- [EN-GB]: Booking orders, consent, Autentique contract, 50 percent InfinitePay deposit and idempotent events.
-- [AI-CTX]:
-- @llm-context: Migration 0009 for client orders, contracts and payments.
-- @llm-invariant: Deposit is half of catalog total; confirmation requires signed contract and server-confirmed payment.
-- @llm-security: No secrets in schema or seed; CPF is never written to logs by application code.

CREATE TABLE IF NOT EXISTS client_orders (
    order_id UUID PRIMARY KEY,
    status TEXT NOT NULL CHECK (status IN (
        'aguardando_assinatura','assinado_aguardando_sinal','confirmado','expirado',
        'cancelado_antes_do_sinal','pagamento_falhou','assinatura_expirada'
    )),
    package_id TEXT NOT NULL,
    package_name TEXT NOT NULL,
    payment_method TEXT NOT NULL CHECK (payment_method IN ('pix','card')),
    total_cents BIGINT NOT NULL CHECK (total_cents > 0),
    deposit_cents BIGINT NOT NULL CHECK (deposit_cents > 0),
    remaining_cents BIGINT NOT NULL CHECK (remaining_cents >= 0),
    desired_date DATE NOT NULL,
    desired_time TEXT NOT NULL,
    city TEXT NOT NULL,
    session_type TEXT NOT NULL,
    client_full_name TEXT NOT NULL,
    client_cpf TEXT NOT NULL,
    client_email TEXT NOT NULL,
    client_phone TEXT NOT NULL,
    image_authorization BOOLEAN NOT NULL,
    contract_hash TEXT NOT NULL,
    autentique_document_id TEXT UNIQUE,
    signature_link TEXT,
    status_token_hash TEXT NOT NULL,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    CHECK (deposit_cents + remaining_cents = total_cents)
);

CREATE TABLE IF NOT EXISTS client_order_participants (
    participant_id UUID PRIMARY KEY,
    order_id UUID NOT NULL REFERENCES client_orders(order_id) ON DELETE CASCADE,
    full_name TEXT NOT NULL,
    is_adult BOOLEAN NOT NULL,
    image_authorization BOOLEAN NOT NULL
);

CREATE TABLE IF NOT EXISTS client_order_events (
    event_id TEXT PRIMARY KEY,
    order_id UUID REFERENCES client_orders(order_id) ON DELETE SET NULL,
    provider TEXT NOT NULL CHECK (provider IN ('autentique','infinitepay')),
    event_type TEXT NOT NULL,
    processed_at TIMESTAMPTZ NOT NULL DEFAULT now()
);

CREATE INDEX IF NOT EXISTS client_orders_status_date_idx
    ON client_orders (status, desired_date);
