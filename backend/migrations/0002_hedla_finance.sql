-- [PT-BR]: Migração PostgreSQL da primeira fatia financeira do Hedla (contas, categorias, transações e orçamentos mensais em centavos inteiros).
-- [EN-GB]: PostgreSQL migration for the first Hedla finance slice (accounts, categories, transactions, and monthly budgets in integer cents).
-- [AI-CTX]:
-- @llm-context: SQLx migration at backend/migrations/0002_hedla_finance.sql.
-- @llm-invariant: All monetary amounts are stored strictly as BIGINT integer cents; zero personal, client, or work data.
-- @llm-security: Enforces strict CHECK constraints, foreign keys, unique category/budget constraints, and query indexes.

CREATE TABLE IF NOT EXISTS finance_accounts (
    account_id UUID PRIMARY KEY,
    name TEXT NOT NULL,
    account_type TEXT NOT NULL CHECK (account_type IN ('checking', 'savings', 'cash', 'credit', 'other')),
    currency TEXT NOT NULL DEFAULT 'BRL' CHECK (char_length(currency) = 3),
    initial_balance_cents BIGINT NOT NULL DEFAULT 0,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

CREATE TABLE IF NOT EXISTS finance_categories (
    category_id UUID PRIMARY KEY,
    name TEXT NOT NULL,
    kind TEXT NOT NULL CHECK (kind IN ('income', 'expense')),
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    UNIQUE (name, kind)
);

CREATE TABLE IF NOT EXISTS finance_transactions (
    transaction_id UUID PRIMARY KEY,
    account_id UUID NOT NULL REFERENCES finance_accounts(account_id) ON DELETE RESTRICT,
    category_id UUID NOT NULL REFERENCES finance_categories(category_id) ON DELETE RESTRICT,
    amount_cents BIGINT NOT NULL CHECK (amount_cents > 0),
    occurred_on DATE NOT NULL,
    description TEXT NOT NULL DEFAULT '',
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

CREATE INDEX IF NOT EXISTS idx_finance_transactions_occurred_on
    ON finance_transactions (occurred_on DESC);

CREATE INDEX IF NOT EXISTS idx_finance_transactions_account_occurred
    ON finance_transactions (account_id, occurred_on DESC);

CREATE INDEX IF NOT EXISTS idx_finance_transactions_category_occurred
    ON finance_transactions (category_id, occurred_on DESC);

CREATE TABLE IF NOT EXISTS finance_monthly_budgets (
    budget_id UUID PRIMARY KEY,
    month TEXT NOT NULL CHECK (month ~ '^[0-9]{4}-(0[1-9]|1[0-2])$'),
    category_id UUID NOT NULL REFERENCES finance_categories(category_id) ON DELETE CASCADE,
    limit_cents BIGINT NOT NULL CHECK (limit_cents >= 0),
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    UNIQUE (month, category_id)
);
