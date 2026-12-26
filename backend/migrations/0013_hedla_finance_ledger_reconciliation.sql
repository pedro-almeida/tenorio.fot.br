-- [PT-BR]: Migração aditiva PostgreSQL do Hedla Finance endurecendo invariantes do livro-razão em centavos inteiros, direção imutável de lançamentos, orçamentos exclusivos de despesa e estado de conciliação (preserva 0002_hedla_finance.sql e 0005_svitanok_jobs.sql sem alterar versões aplicadas no SQLx).
-- [EN-GB]: Additive PostgreSQL migration for Hedla Finance hardening integer-cent ledger invariants, immutable entry direction, expense-only budgets, and reconciliation state (preserves applied 0002_hedla_finance.sql and 0005_svitanok_jobs.sql without mutating SQLx checksums).
-- [AI-CTX]:
-- @llm-context: Additive SQLx migration at backend/migrations/0013_hedla_finance_ledger_reconciliation.sql (aligned with base 0002_hedla_finance.sql; version 0005 is already occupied by 0005_svitanok_jobs.sql and version 0012 is reserved by sibling Svitlo branch).
-- @llm-invariant: Strictly BIGINT integer cents within explicit bounds, composite foreign keys locking entry_kind and expense-only budgets, zero-discrepancy reconciliation checkpoints, and zero personal or real financial data.
-- @llm-security: Enforces non-blank control-character-free identifiers, uppercase ISO-4217 currency codes, ON DELETE RESTRICT ledger preservation, and strict reconciliation state transitions at the PostgreSQL layer.

-- 1. Harden finance_accounts constraints and add reconciliation checkpoint state.
ALTER TABLE finance_accounts
    ADD COLUMN IF NOT EXISTS reconciled_balance_cents BIGINT NOT NULL DEFAULT 0,
    ADD COLUMN IF NOT EXISTS last_reconciled_on DATE NULL,
    ADD COLUMN IF NOT EXISTS last_reconciled_at TIMESTAMPTZ NULL;

ALTER TABLE finance_accounts
    ADD CONSTRAINT finance_accounts_name_nonblank_check
        CHECK (char_length(btrim(name)) >= 1 AND char_length(name) <= 120 AND name !~ '[[:cntrl:]]'),
    ADD CONSTRAINT finance_accounts_currency_iso_upper_check
        CHECK (currency ~ '^[A-Z]{3}$'),
    ADD CONSTRAINT finance_accounts_initial_balance_bounds_check
        CHECK (initial_balance_cents BETWEEN -100000000000 AND 100000000000),
    ADD CONSTRAINT finance_accounts_reconciled_balance_bounds_check
        CHECK (reconciled_balance_cents BETWEEN -200000000000 AND 200000000000),
    ADD CONSTRAINT finance_accounts_reconciliation_state_check
        CHECK (
            (last_reconciled_on IS NULL AND last_reconciled_at IS NULL AND reconciled_balance_cents = 0)
            OR (last_reconciled_on IS NOT NULL AND last_reconciled_at IS NOT NULL)
        );

-- 2. Harden finance_categories constraints and expose (category_id, kind) for composite FKs.
ALTER TABLE finance_categories
    ADD CONSTRAINT finance_categories_name_nonblank_check
        CHECK (char_length(btrim(name)) >= 1 AND char_length(name) <= 120 AND name !~ '[[:cntrl:]]'),
    ADD CONSTRAINT finance_categories_id_kind_unique
        UNIQUE (category_id, kind);

-- 3. Immutable account statement reconciliation checkpoints.
CREATE TABLE IF NOT EXISTS finance_account_reconciliations (
    reconciliation_id UUID PRIMARY KEY,
    account_id UUID NOT NULL REFERENCES finance_accounts(account_id) ON DELETE RESTRICT,
    statement_date DATE NOT NULL,
    statement_balance_cents BIGINT NOT NULL
        CHECK (statement_balance_cents BETWEEN -200000000000 AND 200000000000),
    cleared_balance_cents BIGINT NOT NULL
        CHECK (cleared_balance_cents BETWEEN -200000000000 AND 200000000000),
    reconciled_entries_count BIGINT NOT NULL CHECK (reconciled_entries_count >= 0),
    reconciled_by UUID NULL,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    CONSTRAINT finance_account_reconciliations_zero_discrepancy_check
        CHECK (statement_balance_cents = cleared_balance_cents),
    CONSTRAINT finance_account_reconciliations_account_date_unique
        UNIQUE (account_id, statement_date)
);

CREATE INDEX IF NOT EXISTS idx_finance_account_reconciliations_account_date
    ON finance_account_reconciliations (account_id, statement_date DESC);

-- 4. Harden finance_transactions (ledger entries) direction and reconciliation state invariants.
ALTER TABLE finance_transactions
    ADD COLUMN IF NOT EXISTS entry_kind TEXT NULL,
    ADD COLUMN IF NOT EXISTS reconciliation_status TEXT NOT NULL DEFAULT 'pending',
    ADD COLUMN IF NOT EXISTS cleared_at TIMESTAMPTZ NULL,
    ADD COLUMN IF NOT EXISTS reconciled_at TIMESTAMPTZ NULL,
    ADD COLUMN IF NOT EXISTS reconciliation_id UUID NULL
        REFERENCES finance_account_reconciliations(reconciliation_id) ON DELETE RESTRICT;

UPDATE finance_transactions t
SET entry_kind = c.kind
FROM finance_categories c
WHERE c.category_id = t.category_id
  AND t.entry_kind IS NULL;

ALTER TABLE finance_transactions
    ALTER COLUMN entry_kind SET NOT NULL;

ALTER TABLE finance_transactions
    ADD CONSTRAINT finance_transactions_entry_kind_check
        CHECK (entry_kind IN ('income', 'expense')),
    ADD CONSTRAINT finance_transactions_category_kind_fk
        FOREIGN KEY (category_id, entry_kind)
        REFERENCES finance_categories (category_id, kind)
        ON UPDATE RESTRICT
        ON DELETE RESTRICT,
    ADD CONSTRAINT finance_transactions_amount_upper_bound_check
        CHECK (amount_cents > 0 AND amount_cents <= 100000000000),
    ADD CONSTRAINT finance_transactions_description_check
        CHECK (char_length(description) <= 500 AND description !~ '[[:cntrl:]]'),
    ADD CONSTRAINT finance_transactions_reconciliation_status_check
        CHECK (reconciliation_status IN ('pending', 'cleared', 'reconciled')),
    ADD CONSTRAINT finance_transactions_reconciliation_invariants_check
        CHECK (
            (reconciliation_status = 'pending' AND cleared_at IS NULL AND reconciled_at IS NULL AND reconciliation_id IS NULL)
            OR (reconciliation_status = 'cleared' AND cleared_at IS NOT NULL AND reconciled_at IS NULL AND reconciliation_id IS NULL)
            OR (reconciliation_status = 'reconciled' AND cleared_at IS NOT NULL AND reconciled_at IS NOT NULL AND reconciliation_id IS NOT NULL)
        );

CREATE INDEX IF NOT EXISTS idx_finance_transactions_account_recon_occurred
    ON finance_transactions (account_id, reconciliation_status, occurred_on DESC);

-- 5. Enforce expense-only budgets and centavo upper bounds directly in PostgreSQL.
DELETE FROM finance_monthly_budgets b
USING finance_categories c
WHERE c.category_id = b.category_id
  AND c.kind <> 'expense';

ALTER TABLE finance_monthly_budgets
    ADD COLUMN IF NOT EXISTS category_kind TEXT NOT NULL DEFAULT 'expense';

ALTER TABLE finance_monthly_budgets
    ADD CONSTRAINT finance_monthly_budgets_expense_only_check
        CHECK (category_kind = 'expense'),
    ADD CONSTRAINT finance_monthly_budgets_category_kind_fk
        FOREIGN KEY (category_id, category_kind)
        REFERENCES finance_categories (category_id, kind)
        ON UPDATE RESTRICT
        ON DELETE CASCADE,
    ADD CONSTRAINT finance_monthly_budgets_limit_bounds_check
        CHECK (limit_cents >= 0 AND limit_cents <= 100000000000);
