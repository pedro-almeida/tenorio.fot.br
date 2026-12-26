/*
[PT-BR]: Implementação PostgreSQL (SQLx) do FinanceStore para contas, categorias, transações, conciliação de extrato, orçamentos mensais e relatório mensal do Hedla.
[EN-GB]: PostgreSQL (SQLx) implementation of FinanceStore for Hedla accounts, categories, transactions, statement reconciliation, monthly budgets, and monthly reports.
[AI-CTX]:
@llm-context: PostgreSQL finance store adapter at backend/src/finance/postgres.rs.
@llm-invariant: Uses parameterized runtime queries, SELECT ... FOR UPDATE account locking, checked BIGINT integer-cent arithmetic, and composite FK alignment with migration 0013; zero compile-time DB requirement.
@llm-security: Maps unique-violation errors cleanly to HTTP 409 without leaking SQL details.
*/

use async_trait::async_trait;
use chrono::{DateTime, NaiveDate, Utc};
use sqlx::{PgPool, Postgres, QueryBuilder, Row};
use uuid::Uuid;

use crate::error::ApiError;
use crate::finance::models::{
    Account, AccountReconciliation, AccountType, Category, CategoryKind, CreateAccountRequest,
    CreateCategoryRequest, CreateTransactionRequest, MonthlyBudget, MonthlyReport,
    ReconcileAccountRequest, ReconciliationStatus, Transaction, TransactionFilter,
    UpsertBudgetRequest,
};
use crate::finance::store::{
    checked_ledger_add, normalize_account_request, normalize_category_name,
    normalize_transaction_description, parse_year_month, signed_entry_cents,
    try_build_monthly_report, validate_budget_limit, validate_statement_balance,
    validate_transaction_amount, FinanceStore, MAX_TRANSACTION_DESCRIPTION_LEN,
};

#[derive(Clone)]
pub struct PgFinanceStore {
    pool: PgPool,
}

impl PgFinanceStore {
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }
}

fn is_unique_violation(err: &sqlx::Error) -> bool {
    match err {
        sqlx::Error::Database(db_err) => db_err.code().as_deref() == Some("23505"),
        _ => false,
    }
}

fn map_account_row(row: &sqlx::postgres::PgRow) -> Result<Account, ApiError> {
    let raw_type: String = row.try_get("account_type")?;
    let account_type = AccountType::from_str_checked(&raw_type).map_err(ApiError::Internal)?;
    Ok(Account {
        account_id: row.try_get("account_id")?,
        name: row.try_get("name")?,
        account_type,
        currency: row.try_get("currency")?,
        initial_balance_cents: row.try_get("initial_balance_cents")?,
        reconciled_balance_cents: row.try_get("reconciled_balance_cents")?,
        last_reconciled_on: row.try_get("last_reconciled_on")?,
        last_reconciled_at: row.try_get("last_reconciled_at")?,
        created_at: row.try_get("created_at")?,
    })
}

fn map_category_row(row: &sqlx::postgres::PgRow) -> Result<Category, ApiError> {
    let raw_kind: String = row.try_get("kind")?;
    let kind = CategoryKind::from_str_checked(&raw_kind).map_err(ApiError::Internal)?;
    Ok(Category {
        category_id: row.try_get("category_id")?,
        name: row.try_get("name")?,
        kind,
        created_at: row.try_get("created_at")?,
    })
}

fn map_transaction_row(row: &sqlx::postgres::PgRow) -> Result<Transaction, ApiError> {
    let raw_kind: String = row.try_get("category_kind")?;
    let category_kind = CategoryKind::from_str_checked(&raw_kind).map_err(ApiError::Internal)?;
    let raw_status: String = row.try_get("reconciliation_status")?;
    let reconciliation_status =
        ReconciliationStatus::from_str_checked(&raw_status).map_err(ApiError::Internal)?;
    Ok(Transaction {
        transaction_id: row.try_get("transaction_id")?,
        account_id: row.try_get("account_id")?,
        category_id: row.try_get("category_id")?,
        category_kind,
        amount_cents: row.try_get("amount_cents")?,
        occurred_on: row.try_get("occurred_on")?,
        description: row.try_get("description")?,
        reconciliation_status,
        cleared_at: row.try_get("cleared_at")?,
        reconciled_at: row.try_get("reconciled_at")?,
        reconciliation_id: row.try_get("reconciliation_id")?,
        created_at: row.try_get("created_at")?,
    })
}

fn map_budget_row(row: &sqlx::postgres::PgRow) -> Result<MonthlyBudget, ApiError> {
    Ok(MonthlyBudget {
        budget_id: row.try_get("budget_id")?,
        month: row.try_get("month")?,
        category_id: row.try_get("category_id")?,
        limit_cents: row.try_get("limit_cents")?,
        created_at: row.try_get("created_at")?,
        updated_at: row.try_get("updated_at")?,
    })
}

fn map_reconciliation_row(row: &sqlx::postgres::PgRow) -> Result<AccountReconciliation, ApiError> {
    Ok(AccountReconciliation {
        reconciliation_id: row.try_get("reconciliation_id")?,
        account_id: row.try_get("account_id")?,
        statement_date: row.try_get("statement_date")?,
        statement_balance_cents: row.try_get("statement_balance_cents")?,
        cleared_balance_cents: row.try_get("cleared_balance_cents")?,
        reconciled_entries_count: row.try_get("reconciled_entries_count")?,
        reconciled_by: row.try_get("reconciled_by")?,
        created_at: row.try_get("created_at")?,
    })
}

#[async_trait]
impl FinanceStore for PgFinanceStore {
    async fn create_account(&self, req: CreateAccountRequest) -> Result<Account, ApiError> {
        let (name, currency) = normalize_account_request(&req)?;
        let account_id = Uuid::new_v4();
        let now = Utc::now();
        let row = sqlx::query(
            r#"
            INSERT INTO finance_accounts (
                account_id, name, account_type, currency, initial_balance_cents,
                reconciled_balance_cents, last_reconciled_on, last_reconciled_at, created_at
            )
            VALUES ($1, $2, $3, $4, $5, 0, NULL, NULL, $6)
            RETURNING account_id, name, account_type, currency, initial_balance_cents,
                      reconciled_balance_cents, last_reconciled_on, last_reconciled_at, created_at
            "#,
        )
        .bind(account_id)
        .bind(&name)
        .bind(req.account_type.as_str())
        .bind(&currency)
        .bind(req.initial_balance_cents)
        .bind(now)
        .fetch_one(&self.pool)
        .await?;
        map_account_row(&row)
    }

    async fn list_accounts(&self) -> Result<Vec<Account>, ApiError> {
        let rows = sqlx::query(
            r#"
            SELECT account_id, name, account_type, currency, initial_balance_cents,
                   reconciled_balance_cents, last_reconciled_on, last_reconciled_at, created_at
            FROM finance_accounts
            ORDER BY name ASC, account_id ASC
            "#,
        )
        .fetch_all(&self.pool)
        .await?;
        rows.iter().map(map_account_row).collect()
    }

    async fn create_category(&self, req: CreateCategoryRequest) -> Result<Category, ApiError> {
        let name = normalize_category_name(&req.name)?;
        let category_id = Uuid::new_v4();
        let now = Utc::now();
        let result = sqlx::query(
            r#"
            INSERT INTO finance_categories (category_id, name, kind, created_at)
            VALUES ($1, $2, $3, $4)
            RETURNING category_id, name, kind, created_at
            "#,
        )
        .bind(category_id)
        .bind(&name)
        .bind(req.kind.as_str())
        .bind(now)
        .fetch_one(&self.pool)
        .await;

        match result {
            Ok(row) => map_category_row(&row),
            Err(err) if is_unique_violation(&err) => Err(ApiError::Conflict(format!(
                "category '{name}' ({}) already exists",
                req.kind.as_str()
            ))),
            Err(err) => Err(ApiError::Database(err)),
        }
    }

    async fn list_categories(&self) -> Result<Vec<Category>, ApiError> {
        let rows = sqlx::query(
            r#"
            SELECT category_id, name, kind, created_at
            FROM finance_categories
            ORDER BY kind ASC, name ASC, category_id ASC
            "#,
        )
        .fetch_all(&self.pool)
        .await?;
        rows.iter().map(map_category_row).collect()
    }

    async fn create_transaction(
        &self,
        req: CreateTransactionRequest,
    ) -> Result<Transaction, ApiError> {
        validate_transaction_amount(req.amount_cents)?;
        let description = normalize_transaction_description(
            req.description.as_deref(),
            MAX_TRANSACTION_DESCRIPTION_LEN,
        )?;

        let mut db_tx = self.pool.begin().await?;

        let account_row = sqlx::query(
            "SELECT initial_balance_cents, last_reconciled_on FROM finance_accounts WHERE account_id = $1 FOR UPDATE",
        )
        .bind(req.account_id)
        .fetch_optional(&mut *db_tx)
        .await?
        .ok_or_else(|| ApiError::NotFound(format!("account '{}' not found", req.account_id)))?;

        let initial_balance_cents: i64 = account_row.try_get("initial_balance_cents")?;
        let last_reconciled_on: Option<NaiveDate> = account_row.try_get("last_reconciled_on")?;
        if let Some(closed_through) = last_reconciled_on {
            if req.occurred_on <= closed_through {
                return Err(ApiError::Conflict(format!(
                    "cannot post entry on {} into reconciled period closed through {}",
                    req.occurred_on, closed_through
                )));
            }
        }

        let category_row =
            sqlx::query("SELECT kind FROM finance_categories WHERE category_id = $1")
                .bind(req.category_id)
                .fetch_optional(&mut *db_tx)
                .await?
                .ok_or_else(|| {
                    ApiError::NotFound(format!("category '{}' not found", req.category_id))
                })?;
        let raw_kind: String = category_row.try_get("kind")?;
        let category_kind =
            CategoryKind::from_str_checked(&raw_kind).map_err(ApiError::Internal)?;

        let current_net: i64 = sqlx::query_scalar(
            r#"
            SELECT COALESCE(
                SUM(CASE WHEN entry_kind = 'income' THEN amount_cents ELSE -amount_cents END),
                0
            )::BIGINT
            FROM finance_transactions
            WHERE account_id = $1
            "#,
        )
        .bind(req.account_id)
        .fetch_one(&mut *db_tx)
        .await?;

        let running_balance = checked_ledger_add(initial_balance_cents, current_net)?;
        let new_delta = signed_entry_cents(category_kind, req.amount_cents)?;
        let _ = checked_ledger_add(running_balance, new_delta)?;

        let transaction_id = Uuid::new_v4();
        let now = Utc::now();
        let row = sqlx::query(
            r#"
            INSERT INTO finance_transactions (
                transaction_id, account_id, category_id, entry_kind, amount_cents,
                occurred_on, description, reconciliation_status, cleared_at,
                reconciled_at, reconciliation_id, created_at
            )
            VALUES ($1, $2, $3, $4, $5, $6, $7, 'pending', NULL, NULL, NULL, $8)
            RETURNING transaction_id, account_id, category_id, entry_kind AS category_kind,
                      amount_cents, occurred_on, description, reconciliation_status,
                      cleared_at, reconciled_at, reconciliation_id, created_at
            "#,
        )
        .bind(transaction_id)
        .bind(req.account_id)
        .bind(req.category_id)
        .bind(category_kind.as_str())
        .bind(req.amount_cents)
        .bind(req.occurred_on)
        .bind(&description)
        .bind(now)
        .fetch_one(&mut *db_tx)
        .await?;

        db_tx.commit().await?;
        map_transaction_row(&row)
    }

    async fn list_transactions(
        &self,
        filter: TransactionFilter,
    ) -> Result<Vec<Transaction>, ApiError> {
        let date_range: Option<(NaiveDate, NaiveDate)> = match filter.month.as_deref() {
            Some(m) => Some(parse_year_month(m)?),
            None => None,
        };

        let mut qb: QueryBuilder<Postgres> = QueryBuilder::new(
            "SELECT t.transaction_id, t.account_id, t.category_id, t.entry_kind AS category_kind, \
             t.amount_cents, t.occurred_on, t.description, t.reconciliation_status, \
             t.cleared_at, t.reconciled_at, t.reconciliation_id, t.created_at \
             FROM finance_transactions t \
             WHERE 1=1",
        );

        if let Some((start, end_exclusive)) = date_range {
            qb.push(" AND t.occurred_on >= ");
            qb.push_bind(start);
            qb.push(" AND t.occurred_on < ");
            qb.push_bind(end_exclusive);
        }
        if let Some(account_id) = filter.account_id {
            qb.push(" AND t.account_id = ");
            qb.push_bind(account_id);
        }
        if let Some(category_id) = filter.category_id {
            qb.push(" AND t.category_id = ");
            qb.push_bind(category_id);
        }
        qb.push(" ORDER BY t.occurred_on DESC, t.created_at DESC");

        let rows = qb.build().fetch_all(&self.pool).await?;
        rows.iter().map(map_transaction_row).collect()
    }

    async fn update_entry_reconciliation(
        &self,
        transaction_id: Uuid,
        target: ReconciliationStatus,
    ) -> Result<Transaction, ApiError> {
        if target == ReconciliationStatus::Reconciled {
            return Err(ApiError::BadRequest(
                "entries can only reach reconciled status via account statement reconciliation"
                    .to_string(),
            ));
        }

        let mut db_tx = self.pool.begin().await?;

        // Lookup account_id first so we always lock finance_accounts BEFORE finance_transactions,
        // matching create_transaction and reconcile_account and preventing AB-BA deadlocks.
        let target_account_id: Uuid = sqlx::query_scalar(
            "SELECT account_id FROM finance_transactions WHERE transaction_id = $1",
        )
        .bind(transaction_id)
        .fetch_optional(&mut *db_tx)
        .await?
        .ok_or_else(|| ApiError::NotFound(format!("transaction '{transaction_id}' not found")))?;

        let acct_row = sqlx::query(
            "SELECT last_reconciled_on FROM finance_accounts WHERE account_id = $1 FOR UPDATE",
        )
        .bind(target_account_id)
        .fetch_one(&mut *db_tx)
        .await?;
        let last_reconciled_on: Option<NaiveDate> = acct_row.try_get("last_reconciled_on")?;

        let existing = sqlx::query(
            r#"
            SELECT occurred_on, reconciliation_status, cleared_at
            FROM finance_transactions
            WHERE transaction_id = $1
            FOR UPDATE
            "#,
        )
        .bind(transaction_id)
        .fetch_optional(&mut *db_tx)
        .await?
        .ok_or_else(|| ApiError::NotFound(format!("transaction '{transaction_id}' not found")))?;

        let occurred_on: NaiveDate = existing.try_get("occurred_on")?;
        let raw_status: String = existing.try_get("reconciliation_status")?;
        let current_status =
            ReconciliationStatus::from_str_checked(&raw_status).map_err(ApiError::Internal)?;
        let existing_cleared_at: Option<DateTime<Utc>> = existing.try_get("cleared_at")?;

        if current_status == ReconciliationStatus::Reconciled {
            return Err(ApiError::Conflict(
                "reconciled ledger entry is immutable".to_string(),
            ));
        }

        if let Some(closed_through) = last_reconciled_on {
            if occurred_on <= closed_through {
                return Err(ApiError::Conflict(format!(
                    "cannot modify entry on {occurred_on} in reconciled period closed through {closed_through}"
                )));
            }
        }

        let new_cleared_at: Option<DateTime<Utc>> = match target {
            ReconciliationStatus::Cleared => Some(existing_cleared_at.unwrap_or_else(Utc::now)),
            ReconciliationStatus::Pending => None,
            ReconciliationStatus::Reconciled => unreachable!(),
        };

        let updated = sqlx::query(
            r#"
            UPDATE finance_transactions
            SET reconciliation_status = $2, cleared_at = $3
            WHERE transaction_id = $1
            RETURNING transaction_id, account_id, category_id, entry_kind AS category_kind,
                      amount_cents, occurred_on, description, reconciliation_status,
                      cleared_at, reconciled_at, reconciliation_id, created_at
            "#,
        )
        .bind(transaction_id)
        .bind(target.as_str())
        .bind(new_cleared_at)
        .fetch_one(&mut *db_tx)
        .await?;

        db_tx.commit().await?;
        map_transaction_row(&updated)
    }

    async fn reconcile_account(
        &self,
        account_id: Uuid,
        req: ReconcileAccountRequest,
        reconciled_by: Option<Uuid>,
    ) -> Result<AccountReconciliation, ApiError> {
        validate_statement_balance(req.statement_balance_cents)?;

        let mut db_tx = self.pool.begin().await?;

        let account_row = sqlx::query(
            "SELECT initial_balance_cents, last_reconciled_on FROM finance_accounts WHERE account_id = $1 FOR UPDATE",
        )
        .bind(account_id)
        .fetch_optional(&mut *db_tx)
        .await?
        .ok_or_else(|| ApiError::NotFound(format!("account '{account_id}' not found")))?;

        let initial_balance_cents: i64 = account_row.try_get("initial_balance_cents")?;
        let last_reconciled_on: Option<NaiveDate> = account_row.try_get("last_reconciled_on")?;
        if let Some(prev_date) = last_reconciled_on {
            if req.statement_date <= prev_date {
                return Err(ApiError::Conflict(format!(
                    "statement_date {} must be strictly after last reconciled date {}",
                    req.statement_date, prev_date
                )));
            }
        }

        let cleared_net: i64 = sqlx::query_scalar(
            r#"
            SELECT COALESCE(
                SUM(CASE WHEN entry_kind = 'income' THEN amount_cents ELSE -amount_cents END),
                0
            )::BIGINT
            FROM finance_transactions
            WHERE account_id = $1
              AND occurred_on <= $2
              AND reconciliation_status IN ('cleared', 'reconciled')
            "#,
        )
        .bind(account_id)
        .bind(req.statement_date)
        .fetch_one(&mut *db_tx)
        .await?;

        let cleared_balance_cents = checked_ledger_add(initial_balance_cents, cleared_net)?;
        if req.statement_balance_cents != cleared_balance_cents {
            let discrepancy =
                i128::from(req.statement_balance_cents) - i128::from(cleared_balance_cents);
            return Err(ApiError::Conflict(format!(
                "statement balance mismatch: cleared ledger balance is {cleared_balance_cents} cents, statement is {} cents (discrepancy {discrepancy} cents)",
                req.statement_balance_cents
            )));
        }

        let reconciled_entries_count: i64 = sqlx::query_scalar(
            r#"
            SELECT COUNT(*)::BIGINT
            FROM finance_transactions
            WHERE account_id = $1
              AND occurred_on <= $2
              AND reconciliation_status = 'cleared'
            "#,
        )
        .bind(account_id)
        .bind(req.statement_date)
        .fetch_one(&mut *db_tx)
        .await?;

        let reconciliation_id = Uuid::new_v4();
        let now = Utc::now();

        let rec_row = sqlx::query(
            r#"
            INSERT INTO finance_account_reconciliations (
                reconciliation_id, account_id, statement_date, statement_balance_cents,
                cleared_balance_cents, reconciled_entries_count, reconciled_by, created_at
            )
            VALUES ($1, $2, $3, $4, $5, $6, $7, $8)
            RETURNING reconciliation_id, account_id, statement_date, statement_balance_cents,
                      cleared_balance_cents, reconciled_entries_count, reconciled_by, created_at
            "#,
        )
        .bind(reconciliation_id)
        .bind(account_id)
        .bind(req.statement_date)
        .bind(req.statement_balance_cents)
        .bind(cleared_balance_cents)
        .bind(reconciled_entries_count)
        .bind(reconciled_by)
        .bind(now)
        .fetch_one(&mut *db_tx)
        .await
        .map_err(|err| {
            if is_unique_violation(&err) {
                ApiError::Conflict(format!(
                    "reconciliation checkpoint for account '{account_id}' on {} already exists",
                    req.statement_date
                ))
            } else {
                ApiError::Database(err)
            }
        })?;

        sqlx::query(
            r#"
            UPDATE finance_transactions
            SET reconciliation_status = 'reconciled',
                cleared_at = COALESCE(cleared_at, $3),
                reconciled_at = $3,
                reconciliation_id = $4
            WHERE account_id = $1
              AND occurred_on <= $2
              AND reconciliation_status = 'cleared'
            "#,
        )
        .bind(account_id)
        .bind(req.statement_date)
        .bind(now)
        .bind(reconciliation_id)
        .execute(&mut *db_tx)
        .await?;

        sqlx::query(
            r#"
            UPDATE finance_accounts
            SET reconciled_balance_cents = $2,
                last_reconciled_on = $3,
                last_reconciled_at = $4
            WHERE account_id = $1
            "#,
        )
        .bind(account_id)
        .bind(cleared_balance_cents)
        .bind(req.statement_date)
        .bind(now)
        .execute(&mut *db_tx)
        .await?;

        db_tx.commit().await?;
        map_reconciliation_row(&rec_row)
    }

    async fn list_account_reconciliations(
        &self,
        account_id: Uuid,
    ) -> Result<Vec<AccountReconciliation>, ApiError> {
        let account_exists = sqlx::query("SELECT 1 FROM finance_accounts WHERE account_id = $1")
            .bind(account_id)
            .fetch_optional(&self.pool)
            .await?;
        if account_exists.is_none() {
            return Err(ApiError::NotFound(format!(
                "account '{account_id}' not found"
            )));
        }
        let rows = sqlx::query(
            r#"
            SELECT reconciliation_id, account_id, statement_date, statement_balance_cents,
                   cleared_balance_cents, reconciled_entries_count, reconciled_by, created_at
            FROM finance_account_reconciliations
            WHERE account_id = $1
            ORDER BY statement_date DESC, created_at DESC
            "#,
        )
        .bind(account_id)
        .fetch_all(&self.pool)
        .await?;
        rows.iter().map(map_reconciliation_row).collect()
    }

    async fn upsert_budget(&self, req: UpsertBudgetRequest) -> Result<MonthlyBudget, ApiError> {
        let _ = parse_year_month(&req.month)?;
        validate_budget_limit(req.limit_cents)?;

        let mut db_tx = self.pool.begin().await?;
        let category_row =
            sqlx::query("SELECT kind FROM finance_categories WHERE category_id = $1 FOR SHARE")
                .bind(req.category_id)
                .fetch_optional(&mut *db_tx)
                .await?
                .ok_or_else(|| {
                    ApiError::NotFound(format!("category '{}' not found", req.category_id))
                })?;
        let raw_kind: String = category_row.try_get("kind")?;
        let kind = CategoryKind::from_str_checked(&raw_kind).map_err(ApiError::Internal)?;
        if kind != CategoryKind::Expense {
            return Err(ApiError::BadRequest(
                "monthly budgets apply only to expense categories".to_string(),
            ));
        }

        let budget_id = Uuid::new_v4();
        let now = Utc::now();
        let row = sqlx::query(
            r#"
            INSERT INTO finance_monthly_budgets (
                budget_id, month, category_id, category_kind, limit_cents, created_at, updated_at
            )
            VALUES ($1, $2, $3, 'expense', $4, $5, $5)
            ON CONFLICT (month, category_id) DO UPDATE SET
                limit_cents = EXCLUDED.limit_cents,
                updated_at = EXCLUDED.updated_at
            RETURNING budget_id, month, category_id, limit_cents, created_at, updated_at
            "#,
        )
        .bind(budget_id)
        .bind(&req.month)
        .bind(req.category_id)
        .bind(req.limit_cents)
        .bind(now)
        .fetch_one(&mut *db_tx)
        .await?;
        let budget = map_budget_row(&row)?;
        db_tx.commit().await?;
        Ok(budget)
    }

    async fn list_budgets(&self, month: &str) -> Result<Vec<MonthlyBudget>, ApiError> {
        let _ = parse_year_month(month)?;
        let rows = sqlx::query(
            r#"
            SELECT budget_id, month, category_id, limit_cents, created_at, updated_at
            FROM finance_monthly_budgets
            WHERE month = $1
            ORDER BY category_id ASC
            "#,
        )
        .bind(month)
        .fetch_all(&self.pool)
        .await?;
        rows.iter().map(map_budget_row).collect()
    }

    async fn get_monthly_report(&self, month: &str) -> Result<MonthlyReport, ApiError> {
        let (start, end_exclusive) = parse_year_month(month)?;
        // Run all four report queries inside a single REPEATABLE READ READ ONLY snapshot
        // so concurrent ledger entries or reconciliations cannot tear the conservation balance.
        let mut db_tx = self
            .pool
            .begin_with("BEGIN ISOLATION LEVEL REPEATABLE READ READ ONLY")
            .await?;

        let acct_rows = sqlx::query(
            r#"
            SELECT account_id, name, account_type, currency, initial_balance_cents,
                   reconciled_balance_cents, last_reconciled_on, last_reconciled_at, created_at
            FROM finance_accounts
            ORDER BY name ASC, account_id ASC
            "#,
        )
        .fetch_all(&mut *db_tx)
        .await?;
        let accounts: Vec<Account> = acct_rows
            .iter()
            .map(map_account_row)
            .collect::<Result<_, _>>()?;

        let cat_rows = sqlx::query(
            r#"
            SELECT category_id, name, kind, created_at
            FROM finance_categories
            ORDER BY kind ASC, name ASC, category_id ASC
            "#,
        )
        .fetch_all(&mut *db_tx)
        .await?;
        let categories: Vec<Category> = cat_rows
            .iter()
            .map(map_category_row)
            .collect::<Result<_, _>>()?;

        let budget_rows = sqlx::query(
            r#"
            SELECT budget_id, month, category_id, limit_cents, created_at, updated_at
            FROM finance_monthly_budgets
            WHERE month = $1
            ORDER BY category_id ASC
            "#,
        )
        .bind(month)
        .fetch_all(&mut *db_tx)
        .await?;
        let budgets: Vec<MonthlyBudget> = budget_rows
            .iter()
            .map(map_budget_row)
            .collect::<Result<_, _>>()?;

        let tx_rows = sqlx::query(
            r#"
            SELECT t.transaction_id, t.account_id, t.category_id, t.entry_kind AS category_kind,
                   t.amount_cents, t.occurred_on, t.description, t.reconciliation_status,
                   t.cleared_at, t.reconciled_at, t.reconciliation_id, t.created_at
            FROM finance_transactions t
            WHERE t.occurred_on < $1
            ORDER BY t.occurred_on DESC, t.created_at DESC
            "#,
        )
        .bind(end_exclusive)
        .fetch_all(&mut *db_tx)
        .await?;
        let transactions: Vec<Transaction> = tx_rows
            .iter()
            .map(map_transaction_row)
            .collect::<Result<_, _>>()?;

        db_tx.commit().await?;

        try_build_monthly_report(
            month,
            start,
            end_exclusive,
            &accounts,
            &categories,
            &transactions,
            &budgets,
        )
    }
}
