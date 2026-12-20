/*
[PT-BR]: Implementação PostgreSQL (SQLx) do FinanceStore para contas, categorias, transações, orçamentos mensais e relatório mensal do Hedla.
[EN-GB]: PostgreSQL (SQLx) implementation of FinanceStore for Hedla accounts, categories, transactions, monthly budgets, and monthly reports.
[AI-CTX]:
@llm-context: PostgreSQL finance store adapter at backend/src/finance/postgres.rs.
@llm-invariant: Uses parameterized runtime queries and BIGINT integer cents; zero compile-time DB requirement.
@llm-security: Maps unique-violation errors cleanly to HTTP 409 without leaking SQL details.
*/

use async_trait::async_trait;
use chrono::{NaiveDate, Utc};
use sqlx::{PgPool, Postgres, QueryBuilder, Row};
use uuid::Uuid;

use crate::error::ApiError;
use crate::finance::models::{
    Account, AccountType, Category, CategoryKind, CreateAccountRequest, CreateCategoryRequest,
    CreateTransactionRequest, MonthlyBudget, MonthlyReport, Transaction, TransactionFilter,
    UpsertBudgetRequest,
};
use crate::finance::store::{
    build_monthly_report, normalize_account_request, normalize_category_name, parse_year_month,
    validate_budget_limit, validate_transaction_amount, FinanceStore,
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
    Ok(Transaction {
        transaction_id: row.try_get("transaction_id")?,
        account_id: row.try_get("account_id")?,
        category_id: row.try_get("category_id")?,
        category_kind,
        amount_cents: row.try_get("amount_cents")?,
        occurred_on: row.try_get("occurred_on")?,
        description: row.try_get("description")?,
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

#[async_trait]
impl FinanceStore for PgFinanceStore {
    async fn create_account(&self, req: CreateAccountRequest) -> Result<Account, ApiError> {
        let (name, currency) = normalize_account_request(&req)?;
        let account_id = Uuid::new_v4();
        let now = Utc::now();
        let row = sqlx::query(
            r#"
            INSERT INTO finance_accounts (
                account_id, name, account_type, currency, initial_balance_cents, created_at
            )
            VALUES ($1, $2, $3, $4, $5, $6)
            RETURNING account_id, name, account_type, currency, initial_balance_cents, created_at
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
            SELECT account_id, name, account_type, currency, initial_balance_cents, created_at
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

        let account_exists = sqlx::query("SELECT 1 FROM finance_accounts WHERE account_id = $1")
            .bind(req.account_id)
            .fetch_optional(&self.pool)
            .await?;
        if account_exists.is_none() {
            return Err(ApiError::NotFound(format!(
                "account '{}' not found",
                req.account_id
            )));
        }

        let category_row =
            sqlx::query("SELECT kind FROM finance_categories WHERE category_id = $1")
                .bind(req.category_id)
                .fetch_optional(&self.pool)
                .await?
                .ok_or_else(|| {
                    ApiError::NotFound(format!("category '{}' not found", req.category_id))
                })?;
        let raw_kind: String = category_row.try_get("kind")?;
        let category_kind =
            CategoryKind::from_str_checked(&raw_kind).map_err(ApiError::Internal)?;

        let transaction_id = Uuid::new_v4();
        let description = req.description.unwrap_or_default().trim().to_string();
        let now = Utc::now();
        let row = sqlx::query(
            r#"
            INSERT INTO finance_transactions (
                transaction_id, account_id, category_id, amount_cents, occurred_on, description, created_at
            )
            VALUES ($1, $2, $3, $4, $5, $6, $7)
            RETURNING transaction_id, account_id, category_id, amount_cents, occurred_on, description, created_at
            "#,
        )
        .bind(transaction_id)
        .bind(req.account_id)
        .bind(req.category_id)
        .bind(req.amount_cents)
        .bind(req.occurred_on)
        .bind(&description)
        .bind(now)
        .fetch_one(&self.pool)
        .await?;

        Ok(Transaction {
            transaction_id: row.try_get("transaction_id")?,
            account_id: row.try_get("account_id")?,
            category_id: row.try_get("category_id")?,
            category_kind,
            amount_cents: row.try_get("amount_cents")?,
            occurred_on: row.try_get("occurred_on")?,
            description: row.try_get("description")?,
            created_at: row.try_get("created_at")?,
        })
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
            "SELECT t.transaction_id, t.account_id, t.category_id, c.kind AS category_kind, \
             t.amount_cents, t.occurred_on, t.description, t.created_at \
             FROM finance_transactions t \
             JOIN finance_categories c ON c.category_id = t.category_id \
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

    async fn upsert_budget(&self, req: UpsertBudgetRequest) -> Result<MonthlyBudget, ApiError> {
        let _ = parse_year_month(&req.month)?;
        validate_budget_limit(req.limit_cents)?;

        let category_row =
            sqlx::query("SELECT kind FROM finance_categories WHERE category_id = $1")
                .bind(req.category_id)
                .fetch_optional(&self.pool)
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
                budget_id, month, category_id, limit_cents, created_at, updated_at
            )
            VALUES ($1, $2, $3, $4, $5, $5)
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
        .fetch_one(&self.pool)
        .await?;
        map_budget_row(&row)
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
        let accounts = self.list_accounts().await?;
        let categories = self.list_categories().await?;
        let budgets = self.list_budgets(month).await?;

        let tx_rows = sqlx::query(
            r#"
            SELECT t.transaction_id, t.account_id, t.category_id, c.kind AS category_kind,
                   t.amount_cents, t.occurred_on, t.description, t.created_at
            FROM finance_transactions t
            JOIN finance_categories c ON c.category_id = t.category_id
            WHERE t.occurred_on < $1
            ORDER BY t.occurred_on DESC, t.created_at DESC
            "#,
        )
        .bind(end_exclusive)
        .fetch_all(&self.pool)
        .await?;
        let transactions: Vec<Transaction> = tx_rows
            .iter()
            .map(map_transaction_row)
            .collect::<Result<_, _>>()?;

        Ok(build_monthly_report(
            month,
            start,
            end_exclusive,
            &accounts,
            &categories,
            &transactions,
            &budgets,
        ))
    }
}
