/*
[PT-BR]: Contrato de armazenamento FinanceStore, validação em centavos inteiros, invariantes de livro-razão, conciliação de extrato e implementação em memória.
[EN-GB]: FinanceStore storage trait, integer-cent validation, ledger invariants, statement reconciliation, and in-memory implementation.
[AI-CTX]:
@llm-context: Finance storage abstraction at backend/src/finance/store.rs.
@llm-invariant: Uses strictly i64 integer cents with checked arithmetic and explicit bounds; enforces valid YYYY-MM months, non-empty names, positive transaction amounts, expense-only budgets, closed-period protection, and zero-discrepancy reconciliation.
@llm-workflow: Keeps InMemoryFinanceStore and PgFinanceStore semantically identical for unit and acceptance testing.
*/

use std::collections::{BTreeSet, HashMap};
use std::sync::Arc;

use async_trait::async_trait;
use chrono::{NaiveDate, Utc};
use tokio::sync::RwLock;
use uuid::Uuid;

use crate::error::ApiError;
use crate::finance::models::{
    Account, AccountMonthlySummary, AccountReconciliation, Category, CategoryKind,
    CategoryMonthlySummary, CreateAccountRequest, CreateCategoryRequest, CreateTransactionRequest,
    MonthlyBudget, MonthlyReport, ReconcileAccountRequest, ReconciliationStatus, Transaction,
    TransactionFilter, UpsertBudgetRequest,
};

pub const MAX_TRANSACTION_AMOUNT_CENTS: i64 = 100_000_000_000;
pub const MAX_ACCOUNT_INITIAL_BALANCE_CENTS: i64 = 100_000_000_000;
pub const MAX_LEDGER_BALANCE_CENTS: i64 = 200_000_000_000;
pub const MAX_FINANCE_NAME_LEN: usize = 120;
pub const MAX_TRANSACTION_DESCRIPTION_LEN: usize = 500;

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

    async fn update_entry_reconciliation(
        &self,
        transaction_id: Uuid,
        target: ReconciliationStatus,
    ) -> Result<Transaction, ApiError>;

    async fn reconcile_account(
        &self,
        account_id: Uuid,
        req: ReconcileAccountRequest,
        reconciled_by: Option<Uuid>,
    ) -> Result<AccountReconciliation, ApiError>;

    async fn list_account_reconciliations(
        &self,
        account_id: Uuid,
    ) -> Result<Vec<AccountReconciliation>, ApiError>;

    async fn upsert_budget(&self, req: UpsertBudgetRequest) -> Result<MonthlyBudget, ApiError>;
    async fn list_budgets(&self, month: &str) -> Result<Vec<MonthlyBudget>, ApiError>;

    async fn get_monthly_report(&self, month: &str) -> Result<MonthlyReport, ApiError>;
}

fn contains_control_chars(value: &str) -> bool {
    value.chars().any(char::is_control)
}

pub fn normalize_account_request(req: &CreateAccountRequest) -> Result<(String, String), ApiError> {
    let name = req.name.trim();
    if name.is_empty() {
        return Err(ApiError::BadRequest(
            "account name must not be empty".to_string(),
        ));
    }
    if name.chars().count() > MAX_FINANCE_NAME_LEN {
        return Err(ApiError::BadRequest(format!(
            "account name must be at most {MAX_FINANCE_NAME_LEN} characters"
        )));
    }
    if contains_control_chars(name) {
        return Err(ApiError::BadRequest(
            "account name must not contain control characters".to_string(),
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
    if !(-MAX_ACCOUNT_INITIAL_BALANCE_CENTS..=MAX_ACCOUNT_INITIAL_BALANCE_CENTS)
        .contains(&req.initial_balance_cents)
    {
        return Err(ApiError::BadRequest(
            "initial_balance_cents exceeds allowed ledger bounds".to_string(),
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
    if trimmed.chars().count() > MAX_FINANCE_NAME_LEN {
        return Err(ApiError::BadRequest(format!(
            "category name must be at most {MAX_FINANCE_NAME_LEN} characters"
        )));
    }
    if contains_control_chars(trimmed) {
        return Err(ApiError::BadRequest(
            "category name must not contain control characters".to_string(),
        ));
    }
    Ok(trimmed.to_string())
}

pub fn normalize_transaction_description(
    raw: Option<&str>,
    max_len: usize,
) -> Result<String, ApiError> {
    let trimmed = raw.unwrap_or_default().trim();
    if trimmed.chars().count() > max_len {
        return Err(ApiError::BadRequest(format!(
            "description must be at most {max_len} characters"
        )));
    }
    if contains_control_chars(trimmed) {
        return Err(ApiError::BadRequest(
            "description must not contain control characters".to_string(),
        ));
    }
    Ok(trimmed.to_string())
}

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

pub fn validate_statement_balance(statement_balance_cents: i64) -> Result<(), ApiError> {
    if !(-MAX_LEDGER_BALANCE_CENTS..=MAX_LEDGER_BALANCE_CENTS).contains(&statement_balance_cents) {
        return Err(ApiError::BadRequest(
            "statement_balance_cents exceeds allowed ledger bounds".to_string(),
        ));
    }
    Ok(())
}

pub fn checked_ledger_add(current: i64, delta: i64) -> Result<i64, ApiError> {
    let next = current
        .checked_add(delta)
        .ok_or_else(|| ApiError::BadRequest("ledger integer overflow detected".to_string()))?;
    if !(-MAX_LEDGER_BALANCE_CENTS..=MAX_LEDGER_BALANCE_CENTS).contains(&next) {
        return Err(ApiError::BadRequest(
            "ledger balance exceeds allowed bounds".to_string(),
        ));
    }
    Ok(next)
}

pub fn checked_ledger_sub(a: i64, b: i64) -> Result<i64, ApiError> {
    let next = a
        .checked_sub(b)
        .ok_or_else(|| ApiError::BadRequest("ledger integer overflow detected".to_string()))?;
    if !(-MAX_LEDGER_BALANCE_CENTS..=MAX_LEDGER_BALANCE_CENTS).contains(&next) {
        return Err(ApiError::BadRequest(
            "ledger balance exceeds allowed bounds".to_string(),
        ));
    }
    Ok(next)
}

pub fn signed_entry_cents(kind: CategoryKind, amount_cents: i64) -> Result<i64, ApiError> {
    validate_transaction_amount(amount_cents)?;
    match kind {
        CategoryKind::Income => Ok(amount_cents),
        CategoryKind::Expense => amount_cents
            .checked_neg()
            .ok_or_else(|| ApiError::BadRequest("ledger integer overflow detected".to_string())),
    }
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

#[derive(Default)]
struct AccountLedgerAccum {
    cumulative_net: i64,
    cleared_net: i64,
    reconciled_net: i64,
    pending_net: i64,
    unreconciled_count: i64,
}

pub fn try_build_monthly_report(
    month: &str,
    start: NaiveDate,
    end_exclusive: NaiveDate,
    accounts: &[Account],
    categories: &[Category],
    transactions: &[Transaction],
    budgets: &[MonthlyBudget],
) -> Result<MonthlyReport, ApiError> {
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
    let mut acct_ledger: HashMap<Uuid, AccountLedgerAccum> = HashMap::new();

    for tx in transactions {
        if tx.occurred_on < end_exclusive {
            let signed = signed_entry_cents(tx.category_kind, tx.amount_cents)?;
            let acc = acct_ledger.entry(tx.account_id).or_default();
            acc.cumulative_net = checked_ledger_add(acc.cumulative_net, signed)?;
            match tx.reconciliation_status {
                ReconciliationStatus::Reconciled => {
                    acc.cleared_net = checked_ledger_add(acc.cleared_net, signed)?;
                    acc.reconciled_net = checked_ledger_add(acc.reconciled_net, signed)?;
                }
                ReconciliationStatus::Cleared => {
                    acc.cleared_net = checked_ledger_add(acc.cleared_net, signed)?;
                    acc.unreconciled_count = acc.unreconciled_count.saturating_add(1);
                }
                ReconciliationStatus::Pending => {
                    acc.pending_net = checked_ledger_add(acc.pending_net, signed)?;
                    acc.unreconciled_count = acc.unreconciled_count.saturating_add(1);
                }
            }
        }
        if tx.occurred_on >= start && tx.occurred_on < end_exclusive {
            let entry = cat_totals.entry(tx.category_id).or_insert((0, 0));
            entry.0 = checked_ledger_add(entry.0, tx.amount_cents)?;
            entry.1 = entry.1.saturating_add(1);

            let acct_entry = acct_month.entry(tx.account_id).or_insert((0, 0));
            match tx.category_kind {
                CategoryKind::Income => {
                    total_income_cents = checked_ledger_add(total_income_cents, tx.amount_cents)?;
                    acct_entry.0 = checked_ledger_add(acct_entry.0, tx.amount_cents)?;
                }
                CategoryKind::Expense => {
                    total_expense_cents = checked_ledger_add(total_expense_cents, tx.amount_cents)?;
                    acct_entry.1 = checked_ledger_add(acct_entry.1, tx.amount_cents)?;
                }
            }
        }
    }

    let mut included_categories: BTreeSet<Uuid> = BTreeSet::new();
    included_categories.extend(cat_totals.keys().copied());
    included_categories.extend(budget_map.keys().copied());

    let mut by_category: Vec<CategoryMonthlySummary> =
        Vec::with_capacity(included_categories.len());
    for cat_id in included_categories {
        let Some(cat) = category_map.get(&cat_id) else {
            continue;
        };
        let (total_cents, transaction_count) = cat_totals.get(&cat_id).copied().unwrap_or((0, 0));
        let budget_limit_cents = budget_map.get(&cat_id).copied();
        let budget_remaining_cents = match budget_limit_cents {
            Some(limit) => Some(checked_ledger_sub(limit, total_cents)?),
            None => None,
        };
        let over_budget = budget_limit_cents
            .map(|limit| total_cents > limit)
            .unwrap_or(false);
        by_category.push(CategoryMonthlySummary {
            category_id: cat.category_id,
            category_name: cat.name.clone(),
            kind: cat.kind,
            total_cents,
            budget_limit_cents,
            budget_remaining_cents,
            over_budget,
            transaction_count,
        });
    }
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
            total_budget_limit_cents = checked_ledger_add(total_budget_limit_cents, limit)?;
            total_budget_spent_cents =
                checked_ledger_add(total_budget_spent_cents, item.total_cents)?;
        }
    }
    let total_budget_remaining_cents =
        checked_ledger_sub(total_budget_limit_cents, total_budget_spent_cents)?;

    let mut by_account: Vec<AccountMonthlySummary> = Vec::with_capacity(accounts.len());
    for acct in accounts {
        let (month_income_cents, month_expense_cents) =
            acct_month.get(&acct.account_id).copied().unwrap_or((0, 0));
        let month_net_cents = checked_ledger_sub(month_income_cents, month_expense_cents)?;
        let default_acc = AccountLedgerAccum::default();
        let acc = acct_ledger.get(&acct.account_id).unwrap_or(&default_acc);

        let ending_balance_cents =
            checked_ledger_add(acct.initial_balance_cents, acc.cumulative_net)?;
        let cleared_balance_cents =
            checked_ledger_add(acct.initial_balance_cents, acc.cleared_net)?;
        let reconciled_balance_cents = if acct.last_reconciled_on.is_some() {
            checked_ledger_add(acct.initial_balance_cents, acc.reconciled_net)?
        } else {
            0
        };
        let pending_net_cents = acc.pending_net;

        // Conservation invariant: cleared_balance_cents + pending_net_cents == ending_balance_cents.
        if checked_ledger_add(cleared_balance_cents, pending_net_cents)? != ending_balance_cents {
            return Err(ApiError::Internal(
                "account ledger conservation invariant violated".to_string(),
            ));
        }

        by_account.push(AccountMonthlySummary {
            account_id: acct.account_id,
            account_name: acct.name.clone(),
            account_type: acct.account_type,
            currency: acct.currency.clone(),
            initial_balance_cents: acct.initial_balance_cents,
            month_income_cents,
            month_expense_cents,
            month_net_cents,
            ending_balance_cents,
            cleared_balance_cents,
            reconciled_balance_cents,
            pending_net_cents,
            unreconciled_count: acc.unreconciled_count,
        });
    }
    by_account.sort_by(|a, b| {
        a.account_name
            .cmp(&b.account_name)
            .then_with(|| a.account_id.cmp(&b.account_id))
    });

    Ok(MonthlyReport {
        month: month.to_string(),
        total_income_cents,
        total_expense_cents,
        net_cents: checked_ledger_sub(total_income_cents, total_expense_cents)?,
        total_budget_limit_cents,
        total_budget_spent_cents,
        total_budget_remaining_cents,
        by_category,
        by_account,
    })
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
    reconciliations: Vec<AccountReconciliation>,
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
            reconciled_balance_cents: 0,
            last_reconciled_on: None,
            last_reconciled_at: None,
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
        let description = normalize_transaction_description(
            req.description.as_deref(),
            MAX_TRANSACTION_DESCRIPTION_LEN,
        )?;
        let mut state = self.inner.write().await;
        let account = state
            .accounts
            .get(&req.account_id)
            .ok_or_else(|| ApiError::NotFound(format!("account '{}' not found", req.account_id)))?;
        if let Some(last_reconciled_on) = account.last_reconciled_on {
            if req.occurred_on <= last_reconciled_on {
                return Err(ApiError::Conflict(format!(
                    "cannot post entry on {} into reconciled period closed through {}",
                    req.occurred_on, last_reconciled_on
                )));
            }
        }
        let category = state.categories.get(&req.category_id).ok_or_else(|| {
            ApiError::NotFound(format!("category '{}' not found", req.category_id))
        })?;
        let category_kind = category.kind;

        // Verify cumulative account book balance stays within checked ledger bounds.
        let mut running_balance = account.initial_balance_cents;
        for existing in state
            .transactions
            .iter()
            .filter(|t| t.account_id == req.account_id)
        {
            let delta = signed_entry_cents(existing.category_kind, existing.amount_cents)?;
            running_balance = checked_ledger_add(running_balance, delta)?;
        }
        let new_delta = signed_entry_cents(category_kind, req.amount_cents)?;
        let _ = checked_ledger_add(running_balance, new_delta)?;

        let tx = Transaction {
            transaction_id: Uuid::new_v4(),
            account_id: req.account_id,
            category_id: req.category_id,
            category_kind,
            amount_cents: req.amount_cents,
            occurred_on: req.occurred_on,
            description,
            reconciliation_status: ReconciliationStatus::Pending,
            cleared_at: None,
            reconciled_at: None,
            reconciliation_id: None,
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

        let mut state = self.inner.write().await;
        let tx_idx = state
            .transactions
            .iter()
            .position(|t| t.transaction_id == transaction_id)
            .ok_or_else(|| {
                ApiError::NotFound(format!("transaction '{transaction_id}' not found"))
            })?;

        let (account_id, occurred_on, current_status) = {
            let tx = &state.transactions[tx_idx];
            (tx.account_id, tx.occurred_on, tx.reconciliation_status)
        };

        if current_status == ReconciliationStatus::Reconciled {
            return Err(ApiError::Conflict(
                "reconciled ledger entry is immutable".to_string(),
            ));
        }

        if let Some(account) = state.accounts.get(&account_id) {
            if let Some(last_reconciled_on) = account.last_reconciled_on {
                if occurred_on <= last_reconciled_on {
                    return Err(ApiError::Conflict(format!(
                        "cannot modify entry on {occurred_on} in reconciled period closed through {last_reconciled_on}"
                    )));
                }
            }
        }

        let now = Utc::now();
        let tx = &mut state.transactions[tx_idx];
        tx.reconciliation_status = target;
        tx.cleared_at = match target {
            ReconciliationStatus::Cleared => Some(tx.cleared_at.unwrap_or(now)),
            ReconciliationStatus::Pending => None,
            ReconciliationStatus::Reconciled => unreachable!(),
        };
        Ok(tx.clone())
    }

    async fn reconcile_account(
        &self,
        account_id: Uuid,
        req: ReconcileAccountRequest,
        reconciled_by: Option<Uuid>,
    ) -> Result<AccountReconciliation, ApiError> {
        validate_statement_balance(req.statement_balance_cents)?;
        let mut state = self.inner.write().await;
        let (initial_balance_cents, last_reconciled_on) = {
            let account = state
                .accounts
                .get(&account_id)
                .ok_or_else(|| ApiError::NotFound(format!("account '{account_id}' not found")))?;
            (account.initial_balance_cents, account.last_reconciled_on)
        };

        if let Some(prev_date) = last_reconciled_on {
            if req.statement_date <= prev_date {
                return Err(ApiError::Conflict(format!(
                    "statement_date {} must be strictly after last reconciled date {}",
                    req.statement_date, prev_date
                )));
            }
        }

        let mut cleared_balance_cents = initial_balance_cents;
        for tx in state
            .transactions
            .iter()
            .filter(|t| t.account_id == account_id && t.occurred_on <= req.statement_date)
        {
            if matches!(
                tx.reconciliation_status,
                ReconciliationStatus::Cleared | ReconciliationStatus::Reconciled
            ) {
                let delta = signed_entry_cents(tx.category_kind, tx.amount_cents)?;
                cleared_balance_cents = checked_ledger_add(cleared_balance_cents, delta)?;
            }
        }

        if req.statement_balance_cents != cleared_balance_cents {
            let discrepancy =
                i128::from(req.statement_balance_cents) - i128::from(cleared_balance_cents);
            return Err(ApiError::Conflict(format!(
                "statement balance mismatch: cleared ledger balance is {cleared_balance_cents} cents, statement is {} cents (discrepancy {discrepancy} cents)",
                req.statement_balance_cents
            )));
        }

        let reconciliation_id = Uuid::new_v4();
        let now = Utc::now();
        let mut reconciled_entries_count: i64 = 0;

        for tx in state
            .transactions
            .iter_mut()
            .filter(|t| t.account_id == account_id && t.occurred_on <= req.statement_date)
        {
            if tx.reconciliation_status == ReconciliationStatus::Cleared {
                tx.reconciliation_status = ReconciliationStatus::Reconciled;
                if tx.cleared_at.is_none() {
                    tx.cleared_at = Some(now);
                }
                tx.reconciled_at = Some(now);
                tx.reconciliation_id = Some(reconciliation_id);
                reconciled_entries_count = reconciled_entries_count.saturating_add(1);
            }
        }

        if let Some(account) = state.accounts.get_mut(&account_id) {
            account.reconciled_balance_cents = cleared_balance_cents;
            account.last_reconciled_on = Some(req.statement_date);
            account.last_reconciled_at = Some(now);
        }

        let reconciliation = AccountReconciliation {
            reconciliation_id,
            account_id,
            statement_date: req.statement_date,
            statement_balance_cents: req.statement_balance_cents,
            cleared_balance_cents,
            reconciled_entries_count,
            reconciled_by,
            created_at: now,
        };
        state.reconciliations.push(reconciliation.clone());
        Ok(reconciliation)
    }

    async fn list_account_reconciliations(
        &self,
        account_id: Uuid,
    ) -> Result<Vec<AccountReconciliation>, ApiError> {
        let state = self.inner.read().await;
        if !state.accounts.contains_key(&account_id) {
            return Err(ApiError::NotFound(format!(
                "account '{account_id}' not found"
            )));
        }
        let mut items: Vec<AccountReconciliation> = state
            .reconciliations
            .iter()
            .filter(|r| r.account_id == account_id)
            .cloned()
            .collect();
        items.sort_by(|a, b| {
            b.statement_date
                .cmp(&a.statement_date)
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
        try_build_monthly_report(
            month,
            start,
            end_exclusive,
            &accounts,
            &categories,
            &state.transactions,
            &budgets,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::finance::models::AccountType;

    #[test]
    fn centavo_bounds_and_checked_arithmetic_reject_overflow() {
        assert!(validate_transaction_amount(1).is_ok());
        assert!(validate_transaction_amount(MAX_TRANSACTION_AMOUNT_CENTS).is_ok());
        assert!(matches!(
            validate_transaction_amount(0),
            Err(ApiError::BadRequest(_))
        ));
        assert!(matches!(
            validate_transaction_amount(-1),
            Err(ApiError::BadRequest(_))
        ));
        assert!(matches!(
            validate_transaction_amount(MAX_TRANSACTION_AMOUNT_CENTS + 1),
            Err(ApiError::BadRequest(_))
        ));

        assert!(validate_budget_limit(0).is_ok());
        assert!(validate_budget_limit(MAX_TRANSACTION_AMOUNT_CENTS).is_ok());
        assert!(matches!(
            validate_budget_limit(-1),
            Err(ApiError::BadRequest(_))
        ));
        assert!(matches!(
            validate_budget_limit(MAX_TRANSACTION_AMOUNT_CENTS + 1),
            Err(ApiError::BadRequest(_))
        ));

        assert_eq!(checked_ledger_add(100_000, -45_000).unwrap(), 55_000);
        assert!(matches!(
            checked_ledger_add(MAX_LEDGER_BALANCE_CENTS, 1),
            Err(ApiError::BadRequest(_))
        ));
        assert!(matches!(
            checked_ledger_add(i64::MAX, 1),
            Err(ApiError::BadRequest(_))
        ));
        assert!(matches!(
            checked_ledger_sub(-MAX_LEDGER_BALANCE_CENTS, 1),
            Err(ApiError::BadRequest(_))
        ));
    }

    #[test]
    fn normalization_rejects_blank_oversized_and_control_chars() {
        let valid = CreateAccountRequest {
            name: "  Syn Account  ".to_string(),
            account_type: AccountType::Checking,
            currency: Some("brl".to_string()),
            initial_balance_cents: 50_000,
        };
        assert_eq!(
            normalize_account_request(&valid).unwrap(),
            ("Syn Account".to_string(), "BRL".to_string())
        );

        let control_name = CreateAccountRequest {
            name: "Syn\nBad".to_string(),
            account_type: AccountType::Cash,
            currency: None,
            initial_balance_cents: 0,
        };
        assert!(matches!(
            normalize_account_request(&control_name),
            Err(ApiError::BadRequest(_))
        ));

        let bad_balance = CreateAccountRequest {
            name: "Syn Overflow".to_string(),
            account_type: AccountType::Cash,
            currency: None,
            initial_balance_cents: MAX_ACCOUNT_INITIAL_BALANCE_CENTS + 1,
        };
        assert!(matches!(
            normalize_account_request(&bad_balance),
            Err(ApiError::BadRequest(_))
        ));

        assert!(matches!(
            normalize_category_name("Cat\tInvalid"),
            Err(ApiError::BadRequest(_))
        ));
        assert!(matches!(
            normalize_transaction_description(Some("line1\r\nline2"), 120),
            Err(ApiError::BadRequest(_))
        ));
        assert!(matches!(
            normalize_transaction_description(Some(&"a".repeat(121)), 120),
            Err(ApiError::BadRequest(_))
        ));
    }

    #[tokio::test]
    async fn reconciliation_state_machine_and_conservation_invariant() {
        let store = InMemoryFinanceStore::new();
        let account = store
            .create_account(CreateAccountRequest {
                name: "Syn Recon Account".to_string(),
                account_type: AccountType::Checking,
                currency: Some("BRL".to_string()),
                initial_balance_cents: 100_000,
            })
            .await
            .unwrap();
        let income_cat = store
            .create_category(CreateCategoryRequest {
                name: "Syn Income".to_string(),
                kind: CategoryKind::Income,
            })
            .await
            .unwrap();
        let expense_cat = store
            .create_category(CreateCategoryRequest {
                name: "Syn Expense".to_string(),
                kind: CategoryKind::Expense,
            })
            .await
            .unwrap();

        let tx_inc = store
            .create_transaction(CreateTransactionRequest {
                account_id: account.account_id,
                category_id: income_cat.category_id,
                amount_cents: 50_000,
                occurred_on: NaiveDate::from_ymd_opt(2026, 4, 5).unwrap(),
                description: Some("syn cleared income".to_string()),
            })
            .await
            .unwrap();
        let tx_exp_pending = store
            .create_transaction(CreateTransactionRequest {
                account_id: account.account_id,
                category_id: expense_cat.category_id,
                amount_cents: 12_500,
                occurred_on: NaiveDate::from_ymd_opt(2026, 4, 10).unwrap(),
                description: Some("syn pending expense".to_string()),
            })
            .await
            .unwrap();

        // Direct transition to Reconciled is forbidden (400).
        assert!(matches!(
            store
                .update_entry_reconciliation(
                    tx_inc.transaction_id,
                    ReconciliationStatus::Reconciled
                )
                .await,
            Err(ApiError::BadRequest(_))
        ));

        // Clear the income entry; leave the expense entry pending.
        let cleared = store
            .update_entry_reconciliation(tx_inc.transaction_id, ReconciliationStatus::Cleared)
            .await
            .unwrap();
        assert_eq!(cleared.reconciliation_status, ReconciliationStatus::Cleared);
        assert!(cleared.cleared_at.is_some());

        let report_before = store.get_monthly_report("2026-04").await.unwrap();
        let summary_before = &report_before.by_account[0];
        assert_eq!(summary_before.ending_balance_cents, 137_500);
        assert_eq!(summary_before.cleared_balance_cents, 150_000);
        assert_eq!(summary_before.pending_net_cents, -12_500);
        assert_eq!(
            summary_before.cleared_balance_cents + summary_before.pending_net_cents,
            summary_before.ending_balance_cents
        );
        assert_eq!(summary_before.unreconciled_count, 2);

        // Wrong statement balance fails with 409 and does not seal entries.
        let mismatch = store
            .reconcile_account(
                account.account_id,
                ReconcileAccountRequest {
                    statement_date: NaiveDate::from_ymd_opt(2026, 4, 15).unwrap(),
                    statement_balance_cents: 149_999,
                },
                None,
            )
            .await;
        assert!(matches!(mismatch, Err(ApiError::Conflict(_))));

        // Exact centavo statement balance seals the cleared entry.
        let rec = store
            .reconcile_account(
                account.account_id,
                ReconcileAccountRequest {
                    statement_date: NaiveDate::from_ymd_opt(2026, 4, 15).unwrap(),
                    statement_balance_cents: 150_000,
                },
                None,
            )
            .await
            .unwrap();
        assert_eq!(rec.reconciled_entries_count, 1);
        assert_eq!(rec.cleared_balance_cents, 150_000);

        // Reconciled entry is immutable; backdated entry into closed period is rejected (409).
        assert!(matches!(
            store
                .update_entry_reconciliation(tx_inc.transaction_id, ReconciliationStatus::Pending)
                .await,
            Err(ApiError::Conflict(_))
        ));
        assert!(matches!(
            store
                .update_entry_reconciliation(
                    tx_exp_pending.transaction_id,
                    ReconciliationStatus::Cleared
                )
                .await,
            Err(ApiError::Conflict(_))
        ));
        assert!(matches!(
            store
                .create_transaction(CreateTransactionRequest {
                    account_id: account.account_id,
                    category_id: income_cat.category_id,
                    amount_cents: 100,
                    occurred_on: NaiveDate::from_ymd_opt(2026, 4, 15).unwrap(),
                    description: Some("backdated".to_string()),
                })
                .await,
            Err(ApiError::Conflict(_))
        ));
    }
}
