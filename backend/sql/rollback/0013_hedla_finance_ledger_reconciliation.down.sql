-- [PT-BR]: Script de reversão da migration 0013 do Hedla Finance (remove restrições, colunas de conciliação e tabela de checkpoints restaurando o esquema pós-0011).
-- [EN-GB]: Rollback script for Hedla Finance migration 0013 (drops added constraints, reconciliation columns, and checkpoints table restoring post-0011 schema).
-- [AI-CTX]:
-- @llm-context: Reversible rollback script at backend/sql/rollback/0013_hedla_finance_ledger_reconciliation.down.sql.
-- @llm-invariant: Restores schema cleanly to post-0011 state in dependency order without dropping base finance_accounts, finance_categories, finance_transactions, or finance_monthly_budgets tables.
-- @llm-security: Drops composite foreign keys and checkpoints cleanly without leaving orphaned constraints.

-- 1. Revert finance_monthly_budgets additions.
ALTER TABLE finance_monthly_budgets
    DROP CONSTRAINT IF EXISTS finance_monthly_budgets_limit_bounds_check,
    DROP CONSTRAINT IF EXISTS finance_monthly_budgets_category_kind_fk,
    DROP CONSTRAINT IF EXISTS finance_monthly_budgets_expense_only_check;

ALTER TABLE finance_monthly_budgets
    DROP COLUMN IF EXISTS category_kind;

-- 2. Revert finance_transactions additions.
DROP INDEX IF EXISTS idx_finance_transactions_account_recon_occurred;

ALTER TABLE finance_transactions
    DROP CONSTRAINT IF EXISTS finance_transactions_reconciliation_invariants_check,
    DROP CONSTRAINT IF EXISTS finance_transactions_reconciliation_status_check,
    DROP CONSTRAINT IF EXISTS finance_transactions_description_check,
    DROP CONSTRAINT IF EXISTS finance_transactions_amount_upper_bound_check,
    DROP CONSTRAINT IF EXISTS finance_transactions_category_kind_fk,
    DROP CONSTRAINT IF EXISTS finance_transactions_entry_kind_check;

ALTER TABLE finance_transactions
    DROP COLUMN IF EXISTS reconciliation_id,
    DROP COLUMN IF EXISTS reconciled_at,
    DROP COLUMN IF EXISTS cleared_at,
    DROP COLUMN IF EXISTS reconciliation_status,
    DROP COLUMN IF EXISTS entry_kind;

-- 3. Drop reconciliation checkpoints table.
DROP INDEX IF EXISTS idx_finance_account_reconciliations_account_date;
DROP TABLE IF EXISTS finance_account_reconciliations;

-- 4. Revert finance_categories constraints.
ALTER TABLE finance_categories
    DROP CONSTRAINT IF EXISTS finance_categories_id_kind_unique,
    DROP CONSTRAINT IF EXISTS finance_categories_name_nonblank_check;

-- 5. Revert finance_accounts constraints and columns.
ALTER TABLE finance_accounts
    DROP CONSTRAINT IF EXISTS finance_accounts_reconciliation_state_check,
    DROP CONSTRAINT IF EXISTS finance_accounts_reconciled_balance_bounds_check,
    DROP CONSTRAINT IF EXISTS finance_accounts_initial_balance_bounds_check,
    DROP CONSTRAINT IF EXISTS finance_accounts_currency_iso_upper_check,
    DROP CONSTRAINT IF EXISTS finance_accounts_name_nonblank_check;

ALTER TABLE finance_accounts
    DROP COLUMN IF EXISTS last_reconciled_at,
    DROP COLUMN IF EXISTS last_reconciled_on,
    DROP COLUMN IF EXISTS reconciled_balance_cents;
