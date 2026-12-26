/*
[PT-BR]: Contrato de armazenamento FinanceStore, validação compartilhada, cálculo de relatório mensal em centavos e implementação em memória.
[EN-GB]: FinanceStore storage trait, shared validation helpers, integer-cent monthly report builder, and in-memory implementation.
[AI-CTX]:
@llm-context: Finance storage abstraction at backend/src/finance/store.rs.
@llm-invariant: Uses strictly i64 integer cents; enforces valid YYYY-MM months, non-empty names, positive transaction amounts, and expense-only budgets.
@llm-workflow: Keeps InMemoryFinanceStore and PgFinanceStore semantically identical for acceptance testing.
*/

use std::collections::{BTreeSet, HashMap};
use std::sync::Arc;

use async_trait::async_trait;
use chrono::{NaiveDate, Utc};
use tokio::sync::RwLock;
use uuid::Uuid;

use crate::error::ApiError;
use crate::finance::models::{
    Account, AccountMonthlySummary, Category, CategoryKind, CategoryMonthlySummary,
    CreateAccountRequest, CreateCategoryRequest, CreateTransactionRequest, MonthlyBudget,
    MonthlyReport, Transaction, TransactionFilter, UpsertBudgetRequest,
};

#[async_trait]
pub trait FinanceStore: Send + Sync {
    async fn create_account(&self, req: CreateAccountRequest) -> Result<Account, ApiError>;
    async fn list_accounts(&self) -> Result<Vec<Account>, ApiError>;

    async fn create_category(&self, req: CreateCategoryRequest) -> Result<Category, ApiError>;
    async fn list_categories(&self) -> Result<Vec<Category>, ApiError>;

    async fn create_transaction(
        &self,
        req: CreateTransactionRequest,
    ) -> Result<Transaction, ApiError>;
    async fn list_transactions(
        &self,
        filter: TransactionFilter,
    ) -> Result<Vec<Transaction>, ApiError>;

    async fn upsert_budget(&self, req: UpsertBudgetRequest) -> Result<MonthlyBudget, ApiError>;
    async fn list_budgets(&self, month: &str) -> Result<Vec<MonthlyBudget>, ApiError>;

    async fn get_monthly_report(&self, month: &str) -> Result<MonthlyReport, ApiError>;
}

pub fn normalize_account_request(req: &CreateAccountRequest) -> Result<(String, String), ApiError> {
    let name = req.name.trim();
    if name.is_empty() {
        return Err(ApiError::BadRequest(
            "account name must not be empty".to_string(),
        ));
    }
    let currency = req
        .currency
        .as_deref()
        .unwrap_or("BRL")
        .trim()
        .to_ascii_uppercase();
    if currency.len() != 3 || !currency.bytes().all(|b| b.is_ascii_uppercase()) {
        return Err(ApiError::BadRequest(
            "currency must be a 3-letter ASCII code (e.g. BRL)".to_string(),
        ));
    }
    Ok((name.to_string(), currency))
}

pub fn normalize_category_name(name: &str) -> Result<String, ApiError> {
    let trimmed = name.trim();
    if trimmed.is_empty() {
        return Err(ApiError::BadRequest(
            "category name must not be empty".to_string(),
        ));
    }
    Ok(trimmed.to_string())
}

pub const MAX_TRANSACTION_AMOUNT_CENTS: i64 = 100_000_000_000;

pub fn validate_transaction_amount(amount_cents: i64) -> Result<(), ApiError> {
    if amount_cents <= 0 {
        return Err(ApiError::BadRequest(
            "amount_cents must be greater than zero".to_string(),
        ));
    }
    if amount_cents > MAX_TRANSACTION_AMOUNT_CENTS {
        return Err(ApiError::BadRequest(
            "amount_cents exceeds maximum allowed limit".to_string(),
        ));
    }
    Ok(())
}

pub fn validate_budget_limit(limit_cents: i64) -> Result<(), ApiError> {
    if limit_cents < 0 {
        return Err(ApiError::BadRequest(
            "limit_cents must be non-negative".to_string(),
        ));
    }
    if limit_cents > MAX_TRANSACTION_AMOUNT_CENTS {
        return Err(ApiError::BadRequest(
            "limit_cents exceeds maximum allowed limit".to_string(),
        ));
    }
    Ok(())
}

pub fn parse_year_month(month: &str) -> Result<(NaiveDate, NaiveDate), ApiError> {
    let bytes = month.as_bytes();
    if bytes.len() != 7 || bytes[4] != b'-' {
        return Err(ApiError::BadRequest(
            "month must use YYYY-MM format".to_string(),
        ));
    }
    let year: i32 = month[0..4]
        .parse()
        .map_err(|_| ApiError::BadRequest("month must use YYYY-MM format".to_string()))?;
    let month_num: u32 = month[5..7]
        .parse()
        .map_err(|_| ApiError::BadRequest("month must use YYYY-MM format".to_string()))?;
    if !(1..=12).contains(&month_num) {
        return Err(ApiError::BadRequest(
            "month must be between 01 and 12".to_string(),
        ));
    }
    let start = NaiveDate::from_ymd_opt(year, month_num, 1)
        .ok_or_else(|| ApiError::BadRequest("invalid year-month".to_string()))?;
    let (next_year, next_month) = if month_num == 12 {
        (year + 1, 1)
    } else {
        (year, month_num + 1)
    };
    let end_exclusive = NaiveDate::from_ymd_opt(next_year, next_month, 1)
        .ok_or_else(|| ApiError::BadRequest("invalid year-month".to_string()))?;
    Ok((start, end_exclusive))
}

pub fn build_monthly_report(
    month: &str,
    start: NaiveDate,
    end_exclusive: NaiveDate,
    accounts: &[Account],
    categories: &[Category],
    transactions: &[Transaction],
    budgets: &[MonthlyBudget],
) -> MonthlyReport {
    let category_map: HashMap<Uuid, &Category> =
        categories.iter().map(|c| (c.category_id, c)).collect();
    let budget_map: HashMap<Uuid, i64> = budgets
        .iter()
        .filter(|b| b.month == month)
        .map(|b| (b.category_id, b.limit_cents))
        .collect();

    let mut total_income_cents: i64 = 0;
    let mut total_expense_cents: i64 = 0;
    let mut cat_totals: HashMap<Uuid, (i64, i64)> = HashMap::new();
    let mut acct_month: HashMap<Uuid, (i64, i64)> = HashMap::new();
    let mut acct_cumulative_net: HashMap<Uuid, i64> = HashMap::new();

    for tx in transactions {
        if tx.occurred_on < end_exclusive {
            let signed = match tx.category_kind {
                CategoryKind::Income => tx.amount_cents,
                CategoryKind::Expense => -tx.amount_cents,
            };
            *acct_cumulative_net.entry(tx.account_id).or_insert(0) = acct_cumulative_net
                .get(&tx.account_id)
                .copied()
                .unwrap_or(0)
                .saturating_add(signed);
        }
        if tx.occurred_on >= start && tx.occurred_on < end_exclusive {
            let entry = cat_totals.entry(tx.category_id).or_insert((0, 0));
            entry.0 = entry.0.saturating_add(tx.amount_cents);
            entry.1 = entry.1.saturating_add(1);

            let acct_entry = acct_month.entry(tx.account_id).or_insert((0, 0));
            match tx.category_kind {
                CategoryKind::Income => {
                    total_income_cents = total_income_cents.saturating_add(tx.amount_cents);
                    acct_entry.0 = acct_entry.0.saturating_add(tx.amount_cents);
                }
                CategoryKind::Expense => {
                    total_expense_cents = total_expense_cents.saturating_add(tx.amount_cents);
                    acct_entry.1 = acct_entry.1.saturating_add(tx.amount_cents);
                }
            }
        }
    }

    let mut included_categories: BTreeSet<Uuid> = BTreeSet::new();
    included_categories.extend(cat_totals.keys().copied());
    included_categories.extend(budget_map.keys().copied());

    let mut by_category: Vec<CategoryMonthlySummary> = included_categories
        .into_iter()
        .filter_map(|cat_id| {
            let cat = category_map.get(&cat_id)?;
            let (total_cents, transaction_count) =
                cat_totals.get(&cat_id).copied().unwrap_or((0, 0));
            let budget_limit_cents = budget_map.get(&cat_id).copied();
            let budget_remaining_cents =
                budget_limit_cents.map(|limit| limit.saturating_sub(total_cents));
            let over_budget = budget_limit_cents
                .map(|limit| total_cents > limit)
                .unwrap_or(false);
            Some(CategoryMonthlySummary {
                category_id: cat.category_id,
                category_name: cat.name.clone(),
                kind: cat.kind,
                total_cents,
                budget_limit_cents,
                budget_remaining_cents,
                over_budget,
                transaction_count,
            })
        })
        .collect();
    by_category.sort_by(|a, b| {
        a.kind
            .cmp(&b.kind)
            .then_with(|| a.category_name.cmp(&b.category_name))
            .then_with(|| a.category_id.cmp(&b.category_id))
    });

    let mut total_budget_limit_cents: i64 = 0;
    let mut total_budget_spent_cents: i64 = 0;
    for item in &by_category {
        if let Some(limit) = item.budget_limit_cents {
            total_budget_limit_cents = total_budget_limit_cents.saturating_add(limit);
            total_budget_spent_cents = total_budget_spent_cents.saturating_add(item.total_cents);
        }
    }
    let total_budget_remaining_cents =
        total_budget_limit_cents.saturating_sub(total_budget_spent_cents);

    let mut by_account: Vec<AccountMonthlySummary> = accounts
        .iter()
        .map(|acct| {
            let (month_income_cents, month_expense_cents) =
                acct_month.get(&acct.account_id).copied().unwrap_or((0, 0));
            let month_net_cents = month_income_cents.saturating_sub(month_expense_cents);
            let cumulative_net = acct_cumulative_net
                .get(&acct.account_id)
                .copied()
                .unwrap_or(0);
            AccountMonthlySummary {
                account_id: acct.account_id,
                account_name: acct.name.clone(),
                account_type: acct.account_type,
                currency: acct.currency.clone(),
                initial_balance_cents: acct.initial_balance_cents,
                month_income_cents,
                month_expense_cents,
                month_net_cents,
                ending_balance_cents: acct.initial_balance_cents.saturating_add(cumulative_net),
            }
        })
        .collect();
    by_account.sort_by(|a, b| {
        a.account_name
            .cmp(&b.account_name)
            .then_with(|| a.account_id.cmp(&b.account_id))
    });

    MonthlyReport {
        month: month.to_string(),
        total_income_cents,
        total_expense_cents,
        net_cents: total_income_cents - total_expense_cents,
        total_budget_limit_cents,
        total_budget_spent_cents,
        total_budget_remaining_cents,
        by_category,
        by_account,
    }
}

#[derive(Default, Clone)]
pub struct InMemoryFinanceStore {
    inner: Arc<RwLock<InMemoryFinanceState>>,
}

#[derive(Default)]
struct InMemoryFinanceState {
    accounts: HashMap<Uuid, Account>,
    categories: HashMap<Uuid, Category>,
    transactions: Vec<Transaction>,
    budgets: HashMap<(String, Uuid), MonthlyBudget>,
}

impl InMemoryFinanceStore {
    pub fn new() -> Self {
        Self::default()
    }
}

#[async_trait]
impl FinanceStore for InMemoryFinanceStore {
    async fn create_account(&self, req: CreateAccountRequest) -> Result<Account, ApiError> {
        let (name, currency) = normalize_account_request(&req)?;
        let account = Account {
            account_id: Uuid::new_v4(),
            name,
            account_type: req.account_type,
            currency,
            initial_balance_cents: req.initial_balance_cents,
            created_at: Utc::now(),
        };
        let mut state = self.inner.write().await;
        state.accounts.insert(account.account_id, account.clone());
        Ok(account)
    }

    async fn list_accounts(&self) -> Result<Vec<Account>, ApiError> {
        let state = self.inner.read().await;
        let mut items: Vec<Account> = state.accounts.values().cloned().collect();
        items.sort_by(|a, b| {
            a.name
                .cmp(&b.name)
                .then_with(|| a.account_id.cmp(&b.account_id))
        });
        Ok(items)
    }

    async fn create_category(&self, req: CreateCategoryRequest) -> Result<Category, ApiError> {
        let name = normalize_category_name(&req.name)?;
        let mut state = self.inner.write().await;
        let duplicate = state
            .categories
            .values()
            .any(|c| c.name == name && c.kind == req.kind);
        if duplicate {
            return Err(ApiError::Conflict(format!(
                "category '{name}' ({}) already exists",
                req.kind.as_str()
            )));
        }
        let category = Category {
            category_id: Uuid::new_v4(),
            name,
            kind: req.kind,
            created_at: Utc::now(),
        };
        state
            .categories
            .insert(category.category_id, category.clone());
        Ok(category)
    }

    async fn list_categories(&self) -> Result<Vec<Category>, ApiError> {
        let state = self.inner.read().await;
        let mut items: Vec<Category> = state.categories.values().cloned().collect();
        items.sort_by(|a, b| {
            a.kind
                .cmp(&b.kind)
                .then_with(|| a.name.cmp(&b.name))
                .then_with(|| a.category_id.cmp(&b.category_id))
        });
        Ok(items)
    }

    async fn create_transaction(
        &self,
        req: CreateTransactionRequest,
    ) -> Result<Transaction, ApiError> {
        validate_transaction_amount(req.amount_cents)?;
        let mut state = self.inner.write().await;
        if !state.accounts.contains_key(&req.account_id) {
            return Err(ApiError::NotFound(format!(
                "account '{}' not found",
                req.account_id
            )));
        }
        let category = state.categories.get(&req.category_id).ok_or_else(|| {
            ApiError::NotFound(format!("category '{}' not found", req.category_id))
        })?;
        let tx = Transaction {
            transaction_id: Uuid::new_v4(),
            account_id: req.account_id,
            category_id: req.category_id,
            category_kind: category.kind,
            amount_cents: req.amount_cents,
            occurred_on: req.occurred_on,
            description: req.description.unwrap_or_default().trim().to_string(),
            created_at: Utc::now(),
        };
        state.transactions.push(tx.clone());
        Ok(tx)
    }

    async fn list_transactions(
        &self,
        filter: TransactionFilter,
    ) -> Result<Vec<Transaction>, ApiError> {
        let date_range = match filter.month.as_deref() {
            Some(m) => Some(parse_year_month(m)?),
            None => None,
        };
        let state = self.inner.read().await;
        let mut items: Vec<Transaction> = state
            .transactions
            .iter()
            .filter(|tx| {
                if let Some((start, end)) = date_range {
                    if tx.occurred_on < start || tx.occurred_on >= end {
                        return false;
                    }
                }
                if let Some(account_id) = filter.account_id {
                    if tx.account_id != account_id {
                        return false;
                    }
                }
                if let Some(category_id) = filter.category_id {
                    if tx.category_id != category_id {
                        return false;
                    }
                }
                true
            })
            .cloned()
            .collect();
        items.sort_by(|a, b| {
            b.occurred_on
                .cmp(&a.occurred_on)
                .then_with(|| b.created_at.cmp(&a.created_at))
        });
        Ok(items)
    }

    async fn upsert_budget(&self, req: UpsertBudgetRequest) -> Result<MonthlyBudget, ApiError> {
        let _ = parse_year_month(&req.month)?;
        validate_budget_limit(req.limit_cents)?;
        let mut state = self.inner.write().await;
        let category = state.categories.get(&req.category_id).ok_or_else(|| {
            ApiError::NotFound(format!("category '{}' not found", req.category_id))
        })?;
        if category.kind != CategoryKind::Expense {
            return Err(ApiError::BadRequest(
                "monthly budgets apply only to expense categories".to_string(),
            ));
        }
        let now = Utc::now();
        let key = (req.month.clone(), req.category_id);
        let entry = state.budgets.entry(key).or_insert_with(|| MonthlyBudget {
            budget_id: Uuid::new_v4(),
            month: req.month,
            category_id: req.category_id,
            limit_cents: req.limit_cents,
            created_at: now,
            updated_at: now,
        });
        entry.limit_cents = req.limit_cents;
        entry.updated_at = now;
        Ok(entry.clone())
    }

    async fn list_budgets(&self, month: &str) -> Result<Vec<MonthlyBudget>, ApiError> {
        let _ = parse_year_month(month)?;
        let state = self.inner.read().await;
        let mut items: Vec<MonthlyBudget> = state
            .budgets
            .values()
            .filter(|b| b.month == month)
            .cloned()
            .collect();
        items.sort_by_key(|a| a.category_id);
        Ok(items)
    }

    async fn get_monthly_report(&self, month: &str) -> Result<MonthlyReport, ApiError> {
        let (start, end_exclusive) = parse_year_month(month)?;
        let state = self.inner.read().await;
        let accounts: Vec<Account> = state.accounts.values().cloned().collect();
        let categories: Vec<Category> = state.categories.values().cloned().collect();
        let budgets: Vec<MonthlyBudget> = state
            .budgets
            .values()
            .filter(|b| b.month == month)
            .cloned()
            .collect();
        Ok(build_monthly_report(
            month,
            start,
            end_exclusive,
            &accounts,
            &categories,
            &state.transactions,
            &budgets,
        ))
    }
}
