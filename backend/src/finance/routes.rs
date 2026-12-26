/*
[PT-BR]: Rotas HTTP Axum para contas, categorias, transações, orçamentos mensais, relatório mensal e sugestões de IA desabilitadas por padrão.
[EN-GB]: Axum HTTP routes for Hedla accounts, categories, transactions, monthly budgets, monthly report, and disabled-by-default AI suggestions.
[AI-CTX]:
@llm-context: Hedla finance HTTP routing at backend/src/finance/routes.rs.
@llm-invariant: All monetary payloads use integer cents; AI suggestions endpoint returns 403 Forbidden unless AI_ASSIST_ENABLED=true.
@llm-security: Uses strictly typed JSON payloads and sanitized error responses.
*/

use std::sync::Arc;

use axum::extract::{Query, State};
use axum::http::StatusCode;
use axum::routing::{get, post};
use axum::{Json, Router};
use chrono::{Datelike, NaiveDate, Utc};
use serde::Deserialize;
use tokio::sync::OnceCell;

use crate::ai::AiRequest;
use crate::error::ApiError;
use crate::finance::models::{
    Account, AccountType, Category, CategoryKind, CreateAccountRequest, CreateCategoryRequest,
    CreateHedlaPreviewTransactionRequest, CreateTransactionRequest, FinanceAiSuggestionRequest,
    FinanceAiSuggestionResponse, HedlaPreviewOverviewResponse, HedlaPreviewTransactionResponse,
    MonthlyBudget, MonthlyReport, Transaction, TransactionFilter, UpsertBudgetRequest,
};
use crate::finance::store::{FinanceStore, InMemoryFinanceStore};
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

const HEDLA_PREVIEW_NOTICE_PTBR: &str =
    "Prévia financeira com dados fictícios de teste em centavos inteiros. Sem pagamentos, transferências, bancos reais ou exposição de registros privados.";
const MAX_PREVIEW_DESCRIPTION_LEN: usize = 120;

#[derive(Clone)]
struct HedlaPreviewState {
    store: Arc<InMemoryFinanceStore>,
    seeded: Arc<OnceCell<()>>,
}

#[derive(Default, Deserialize)]
struct OptionalMonthQuery {
    #[serde(default)]
    month: Option<String>,
}

impl HedlaPreviewState {
    fn new() -> Self {
        Self {
            store: Arc::new(InMemoryFinanceStore::new()),
            seeded: Arc::new(OnceCell::new()),
        }
    }

    async fn ensure_seeded(&self) -> Result<(), ApiError> {
        self.seeded
            .get_or_try_init(|| async {
                let now = Utc::now().date_naive();
                let month = now.format("%Y-%m").to_string();
                let day1 = NaiveDate::from_ymd_opt(now.year(), now.month(), 1)
                    .ok_or_else(|| ApiError::Internal("invalid seed date".to_string()))?;
                let day5 = NaiveDate::from_ymd_opt(now.year(), now.month(), 5)
                    .ok_or_else(|| ApiError::Internal("invalid seed date".to_string()))?;

                let caixa = self
                    .store
                    .create_account(CreateAccountRequest {
                        name: "Conta Teste Caixa".to_string(),
                        account_type: AccountType::Cash,
                        currency: Some("BRL".to_string()),
                        initial_balance_cents: 150_000,
                    })
                    .await?;
                let estudio = self
                    .store
                    .create_account(CreateAccountRequest {
                        name: "Conta Teste Estúdio".to_string(),
                        account_type: AccountType::Checking,
                        currency: Some("BRL".to_string()),
                        initial_balance_cents: 320_000,
                    })
                    .await?;

                let rec = self
                    .store
                    .create_category(CreateCategoryRequest {
                        name: "Receita Teste Sessões".to_string(),
                        kind: CategoryKind::Income,
                    })
                    .await?;
                let equip = self
                    .store
                    .create_category(CreateCategoryRequest {
                        name: "Despesa Teste Equipamentos".to_string(),
                        kind: CategoryKind::Expense,
                    })
                    .await?;
                let op = self
                    .store
                    .create_category(CreateCategoryRequest {
                        name: "Despesa Teste Operação".to_string(),
                        kind: CategoryKind::Expense,
                    })
                    .await?;

                self.store
                    .upsert_budget(UpsertBudgetRequest {
                        month: month.clone(),
                        category_id: equip.category_id,
                        limit_cents: 120_000,
                    })
                    .await?;
                self.store
                    .upsert_budget(UpsertBudgetRequest {
                        month,
                        category_id: op.category_id,
                        limit_cents: 80_000,
                    })
                    .await?;

                self.store
                    .create_transaction(CreateTransactionRequest {
                        account_id: estudio.account_id,
                        category_id: rec.category_id,
                        amount_cents: 250_000,
                        occurred_on: day1,
                        description: Some("Lançamento teste receita 01".to_string()),
                    })
                    .await?;
                self.store
                    .create_transaction(CreateTransactionRequest {
                        account_id: estudio.account_id,
                        category_id: equip.category_id,
                        amount_cents: 45_000,
                        occurred_on: day5,
                        description: Some("Lançamento teste manutenção 01".to_string()),
                    })
                    .await?;
                self.store
                    .create_transaction(CreateTransactionRequest {
                        account_id: caixa.account_id,
                        category_id: op.category_id,
                        amount_cents: 30_000,
                        occurred_on: day5,
                        description: Some("Lançamento teste insumos 01".to_string()),
                    })
                    .await?;

                Ok::<(), ApiError>(())
            })
            .await
            .map(|_| ())
    }
}

pub fn hedla_preview_routes() -> Router {
    let preview_state = HedlaPreviewState::new();
    Router::new()
        .route("/api/hedla/overview", get(get_hedla_preview_overview))
        .route(
            "/api/hedla/transactions",
            post(create_hedla_preview_transaction),
        )
        .with_state(preview_state)
}

async fn get_hedla_preview_overview(
    State(preview): State<HedlaPreviewState>,
    Query(query): Query<OptionalMonthQuery>,
) -> Result<Json<HedlaPreviewOverviewResponse>, ApiError> {
    preview.ensure_seeded().await?;
    let month = query
        .month
        .map(|m| m.trim().to_string())
        .filter(|m| !m.is_empty())
        .unwrap_or_else(|| Utc::now().format("%Y-%m").to_string());

    let report = preview.store.get_monthly_report(&month).await?;
    let accounts = preview.store.list_accounts().await?;
    let categories = preview.store.list_categories().await?;
    let transactions = preview
        .store
        .list_transactions(TransactionFilter {
            month: Some(month.clone()),
            account_id: None,
            category_id: None,
        })
        .await?;

    Ok(Json(HedlaPreviewOverviewResponse {
        test_only: true,
        gates_off: true,
        month,
        notice_ptbr: HEDLA_PREVIEW_NOTICE_PTBR,
        accounts,
        categories,
        transactions,
        report,
    }))
}

async fn create_hedla_preview_transaction(
    State(preview): State<HedlaPreviewState>,
    Json(req): Json<CreateHedlaPreviewTransactionRequest>,
) -> Result<(StatusCode, Json<HedlaPreviewTransactionResponse>), ApiError> {
    preview.ensure_seeded().await?;
    let desc = req.description.map(|d| d.trim().to_string());
    if let Some(ref d) = desc {
        if d.chars().count() > MAX_PREVIEW_DESCRIPTION_LEN {
            return Err(ApiError::BadRequest(format!(
                "description must be at most {MAX_PREVIEW_DESCRIPTION_LEN} characters"
            )));
        }
    }
    let transaction = preview
        .store
        .create_transaction(CreateTransactionRequest {
            account_id: req.account_id,
            category_id: req.category_id,
            amount_cents: req.amount_cents,
            occurred_on: req.occurred_on,
            description: desc,
        })
        .await?;

    Ok((
        StatusCode::CREATED,
        Json(HedlaPreviewTransactionResponse {
            test_only: true,
            gates_off: true,
            notice_ptbr: HEDLA_PREVIEW_NOTICE_PTBR,
            transaction,
        }),
    ))
}
