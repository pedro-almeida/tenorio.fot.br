/*
[PT-BR]: Modelos de dados em centavos inteiros para contas, categorias, transações, orçamentos mensais, relatório mensal e sugestões de IA do Hedla.
[EN-GB]: Integer-cent data models for Hedla accounts, categories, transactions, monthly budgets, monthly report, and AI suggestions.
[AI-CTX]:
@llm-context: Hedla finance domain models at backend/src/finance/models.rs.
@llm-invariant: All monetary fields are strictly i64 integer cents; never use floating-point numbers for money.
@llm-workflow: Defines request/response JSON contracts for the /api/v1/finance API slice.
*/

use chrono::{DateTime, NaiveDate, Utc};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AccountType {
    Checking,
    Savings,
    Cash,
    Credit,
    Other,
}

impl AccountType {
    pub fn as_str(&self) -> &'static str {
        match self {
            AccountType::Checking => "checking",
            AccountType::Savings => "savings",
            AccountType::Cash => "cash",
            AccountType::Credit => "credit",
            AccountType::Other => "other",
        }
    }

    pub fn from_str_checked(value: &str) -> Result<Self, String> {
        match value {
            "checking" => Ok(AccountType::Checking),
            "savings" => Ok(AccountType::Savings),
            "cash" => Ok(AccountType::Cash),
            "credit" => Ok(AccountType::Credit),
            "other" => Ok(AccountType::Other),
            other => Err(format!("unsupported account_type: {other}")),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CategoryKind {
    Income,
    Expense,
}

impl CategoryKind {
    pub fn as_str(&self) -> &'static str {
        match self {
            CategoryKind::Income => "income",
            CategoryKind::Expense => "expense",
        }
    }

    pub fn from_str_checked(value: &str) -> Result<Self, String> {
        match value {
            "income" => Ok(CategoryKind::Income),
            "expense" => Ok(CategoryKind::Expense),
            other => Err(format!("unsupported category kind: {other}")),
        }
    }
}

#[derive(Debug, Clone, Deserialize)]
pub struct CreateAccountRequest {
    pub name: String,
    pub account_type: AccountType,
    #[serde(default)]
    pub currency: Option<String>,
    #[serde(default)]
    pub initial_balance_cents: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Account {
    pub account_id: Uuid,
    pub name: String,
    pub account_type: AccountType,
    pub currency: String,
    pub initial_balance_cents: i64,
    pub created_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct CreateCategoryRequest {
    pub name: String,
    pub kind: CategoryKind,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Category {
    pub category_id: Uuid,
    pub name: String,
    pub kind: CategoryKind,
    pub created_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct CreateTransactionRequest {
    pub account_id: Uuid,
    pub category_id: Uuid,
    pub amount_cents: i64,
    pub occurred_on: NaiveDate,
    #[serde(default)]
    pub description: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Transaction {
    pub transaction_id: Uuid,
    pub account_id: Uuid,
    pub category_id: Uuid,
    pub category_kind: CategoryKind,
    pub amount_cents: i64,
    pub occurred_on: NaiveDate,
    pub description: String,
    pub created_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct TransactionFilter {
    pub month: Option<String>,
    pub account_id: Option<Uuid>,
    pub category_id: Option<Uuid>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct UpsertBudgetRequest {
    pub month: String,
    pub category_id: Uuid,
    pub limit_cents: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MonthlyBudget {
    pub budget_id: Uuid,
    pub month: String,
    pub category_id: Uuid,
    pub limit_cents: i64,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CategoryMonthlySummary {
    pub category_id: Uuid,
    pub category_name: String,
    pub kind: CategoryKind,
    pub total_cents: i64,
    pub budget_limit_cents: Option<i64>,
    pub budget_remaining_cents: Option<i64>,
    pub over_budget: bool,
    pub transaction_count: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AccountMonthlySummary {
    pub account_id: Uuid,
    pub account_name: String,
    pub account_type: AccountType,
    pub currency: String,
    pub initial_balance_cents: i64,
    pub month_income_cents: i64,
    pub month_expense_cents: i64,
    pub month_net_cents: i64,
    pub ending_balance_cents: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MonthlyReport {
    pub month: String,
    pub total_income_cents: i64,
    pub total_expense_cents: i64,
    pub net_cents: i64,
    pub total_budget_limit_cents: i64,
    pub total_budget_spent_cents: i64,
    pub total_budget_remaining_cents: i64,
    pub by_category: Vec<CategoryMonthlySummary>,
    pub by_account: Vec<AccountMonthlySummary>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct FinanceAiSuggestionRequest {
    pub month: String,
    #[serde(default)]
    pub focus: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FinanceAiSuggestionResponse {
    pub month: String,
    pub provider: String,
    pub model: String,
    pub suggestion: String,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CreateHedlaPreviewTransactionRequest {
    pub account_id: Uuid,
    pub category_id: Uuid,
    pub amount_cents: i64,
    pub occurred_on: NaiveDate,
    #[serde(default)]
    pub description: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HedlaPreviewOverviewResponse {
    pub test_only: bool,
    pub gates_off: bool,
    pub month: String,
    pub notice_ptbr: &'static str,
    pub accounts: Vec<Account>,
    pub categories: Vec<Category>,
    pub transactions: Vec<Transaction>,
    pub report: MonthlyReport,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HedlaPreviewTransactionResponse {
    pub test_only: bool,
    pub gates_off: bool,
    pub notice_ptbr: &'static str,
    pub transaction: Transaction,
}
