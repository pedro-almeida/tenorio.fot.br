/*
[PT-BR]: Rotas HTTP Axum para contas, categorias, transações, orçamentos mensais, relatório mensal e sugestões de IA desabilitadas por padrão.
[EN-GB]: Axum HTTP routes for Hedla accounts, categories, transactions, monthly budgets, monthly report, and disabled-by-default AI suggestions.
[AI-CTX]:
@llm-context: Hedla finance HTTP routing at backend/src/finance/routes.rs.
@llm-invariant: All monetary payloads use integer cents; AI suggestions endpoint returns 403 Forbidden unless AI_ASSIST_ENABLED=true.
@llm-security: Uses strictly typed JSON payloads and sanitized error responses.
*/

use axum::extract::{Query, State};
use axum::http::StatusCode;
use axum::routing::{get, post};
use axum::{Json, Router};
use serde::Deserialize;

use crate::ai::AiRequest;
use crate::error::ApiError;
use crate::finance::models::{
    Account, Category, CreateAccountRequest, CreateCategoryRequest, CreateTransactionRequest,
    FinanceAiSuggestionRequest, FinanceAiSuggestionResponse, MonthlyBudget, MonthlyReport,
    Transaction, TransactionFilter, UpsertBudgetRequest,
};
use crate::routes::AppState;

#[derive(Deserialize)]
struct MonthQuery {
    month: String,
}

pub fn finance_routes() -> Router<AppState> {
    Router::new()
        .route(
            "/api/v1/finance/accounts",
            post(create_account).get(list_accounts),
        )
        .route(
            "/api/v1/finance/categories",
            post(create_category).get(list_categories),
        )
        .route(
            "/api/v1/finance/transactions",
            post(create_transaction).get(list_transactions),
        )
        .route(
            "/api/v1/finance/budgets",
            post(upsert_budget).put(upsert_budget).get(list_budgets),
        )
        .route("/api/v1/finance/reports/monthly", get(get_monthly_report))
        .route("/api/v1/finance/ai/suggestions", post(ai_suggestions))
}

async fn create_account(
    State(state): State<AppState>,
    Json(req): Json<CreateAccountRequest>,
) -> Result<(StatusCode, Json<Account>), ApiError> {
    let account = state.finance.create_account(req).await?;
    Ok((StatusCode::CREATED, Json(account)))
}

async fn list_accounts(State(state): State<AppState>) -> Result<Json<Vec<Account>>, ApiError> {
    let accounts = state.finance.list_accounts().await?;
    Ok(Json(accounts))
}

async fn create_category(
    State(state): State<AppState>,
    Json(req): Json<CreateCategoryRequest>,
) -> Result<(StatusCode, Json<Category>), ApiError> {
    let category = state.finance.create_category(req).await?;
    Ok((StatusCode::CREATED, Json(category)))
}

async fn list_categories(State(state): State<AppState>) -> Result<Json<Vec<Category>>, ApiError> {
    let categories = state.finance.list_categories().await?;
    Ok(Json(categories))
}

async fn create_transaction(
    State(state): State<AppState>,
    Json(req): Json<CreateTransactionRequest>,
) -> Result<(StatusCode, Json<Transaction>), ApiError> {
    let tx = state.finance.create_transaction(req).await?;
    Ok((StatusCode::CREATED, Json(tx)))
}

async fn list_transactions(
    State(state): State<AppState>,
    Query(filter): Query<TransactionFilter>,
) -> Result<Json<Vec<Transaction>>, ApiError> {
    let items = state.finance.list_transactions(filter).await?;
    Ok(Json(items))
}

async fn upsert_budget(
    State(state): State<AppState>,
    Json(req): Json<UpsertBudgetRequest>,
) -> Result<(StatusCode, Json<MonthlyBudget>), ApiError> {
    let budget = state.finance.upsert_budget(req).await?;
    Ok((StatusCode::CREATED, Json(budget)))
}

async fn list_budgets(
    State(state): State<AppState>,
    Query(query): Query<MonthQuery>,
) -> Result<Json<Vec<MonthlyBudget>>, ApiError> {
    let items = state.finance.list_budgets(&query.month).await?;
    Ok(Json(items))
}

async fn get_monthly_report(
    State(state): State<AppState>,
    Query(query): Query<MonthQuery>,
) -> Result<Json<MonthlyReport>, ApiError> {
    let report = state.finance.get_monthly_report(&query.month).await?;
    Ok(Json(report))
}

async fn ai_suggestions(
    State(state): State<AppState>,
    Json(req): Json<FinanceAiSuggestionRequest>,
) -> Result<Json<FinanceAiSuggestionResponse>, ApiError> {
    if !state.ai_enabled {
        return Err(ApiError::Forbidden(
            "AI suggestions are disabled by default; set AI_ASSIST_ENABLED=true to enable"
                .to_string(),
        ));
    }
    let report = state.finance.get_monthly_report(&req.month).await?;
    let focus_suffix = req
        .focus
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|f| format!(" Focus: {f}."))
        .unwrap_or_default();
    let prompt = format!(
        "Hedla monthly summary for {month}: income_cents={income}, expense_cents={expense}, \
         net_cents={net}, budget_limit_cents={budget_limit}, budget_spent_cents={budget_spent}, \
         budget_remaining_cents={budget_remaining}.{focus}",
        month = report.month,
        income = report.total_income_cents,
        expense = report.total_expense_cents,
        net = report.net_cents,
        budget_limit = report.total_budget_limit_cents,
        budget_spent = report.total_budget_spent_cents,
        budget_remaining = report.total_budget_remaining_cents,
        focus = focus_suffix,
    );
    let resp = state
        .ai
        .complete(AiRequest {
            prompt,
            max_tokens: Some(256),
        })
        .await
        .map_err(|e| ApiError::AiProvider(e.to_string()))?;

    Ok(Json(FinanceAiSuggestionResponse {
        month: report.month,
        provider: resp.provider,
        model: resp.model,
        suggestion: resp.output,
    }))
}
