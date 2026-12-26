/*
[PT-BR]: Rotas HTTP Axum protegidas do Hedla Finance (/api/v1/finance) com verificação explícita de papel/sessão e rotas de prévia isoladas (/api/hedla) com dados sintéticos.
[EN-GB]: Protected Axum HTTP routes for Hedla Finance (/api/v1/finance) with explicit session/role checks and isolated synthetic preview routes (/api/hedla).
[AI-CTX]:
@llm-context: Hedla finance HTTP routing at backend/src/finance/routes.rs.
@llm-invariant: Protected finance routes require authenticated revocable session + explicit RBAC; preview routes are physically isolated from AppState/PostgreSQL and never expose real financial data; AI suggestions stay disabled by default.
@llm-security: Enforces Cache-Control: no-store, X-Hedla-Preview: synthetic-only, PII guards, bounded preview writes, and strictly typed JSON payloads.
*/

use std::sync::Arc;

use axum::extract::{Extension, Path, Query, State};
use axum::http::{header, HeaderMap, HeaderName, HeaderValue, Method, StatusCode};
use axum::routing::{get, patch, post};
use axum::{Json, Router};
use chrono::{Datelike, NaiveDate, Utc};
use serde::Deserialize;
use tokio::sync::OnceCell;
use uuid::Uuid;

use crate::ai::AiRequest;
use crate::auth::middleware::authorize_finance_role;
use crate::auth::models::AuthenticatedSession;
use crate::error::ApiError;
use crate::finance::models::{
    Account, AccountReconciliation, AccountType, Category, CategoryKind, CreateAccountRequest,
    CreateCategoryRequest, CreateHedlaPreviewTransactionRequest, CreateTransactionRequest,
    FinanceAiSuggestionRequest, FinanceAiSuggestionResponse, HedlaPreviewOverviewResponse,
    HedlaPreviewTransactionResponse, MonthlyBudget, MonthlyReport, ReconcileAccountRequest,
    Transaction, TransactionFilter, UpdateEntryReconciliationRequest, UpsertBudgetRequest,
};
use crate::finance::store::{
    normalize_transaction_description, FinanceStore, InMemoryFinanceStore,
};
use crate::routes::AppState;

const HEDLA_PREVIEW_NOTICE_PTBR: &str =
    "Prévia financeira com dados fictícios de teste em centavos inteiros. Sem pagamentos, transferências, bancos reais ou exposição de registros privados.";
const MAX_PREVIEW_DESCRIPTION_LEN: usize = 120;
const MAX_PREVIEW_TRANSACTIONS: usize = 64;

#[derive(Deserialize)]
struct MonthQuery {
    month: String,
}

#[derive(Default, Deserialize)]
struct OptionalMonthQuery {
    #[serde(default)]
    month: Option<String>,
}

fn require_finance_read(session: &AuthenticatedSession) -> Result<(), ApiError> {
    if !session.user.active {
        return Err(ApiError::Unauthorized(
            "authentication required".to_string(),
        ));
    }
    authorize_finance_role(session.user.role, &Method::GET)
}

fn require_finance_write(session: &AuthenticatedSession) -> Result<(), ApiError> {
    if !session.user.active {
        return Err(ApiError::Unauthorized(
            "authentication required".to_string(),
        ));
    }
    authorize_finance_role(session.user.role, &Method::POST)
}

pub fn finance_routes() -> Router<AppState> {
    Router::new()
        .route(
            "/api/v1/finance/accounts",
            post(create_account).get(list_accounts),
        )
        .route(
            "/api/v1/finance/accounts/{account_id}/reconciliations",
            post(reconcile_account).get(list_account_reconciliations),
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
            "/api/v1/finance/transactions/{transaction_id}/reconciliation",
            patch(update_entry_reconciliation),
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
    Extension(session): Extension<AuthenticatedSession>,
    Json(req): Json<CreateAccountRequest>,
) -> Result<(StatusCode, Json<Account>), ApiError> {
    require_finance_write(&session)?;
    let account = state.finance.create_account(req).await?;
    Ok((StatusCode::CREATED, Json(account)))
}

async fn list_accounts(
    State(state): State<AppState>,
    Extension(session): Extension<AuthenticatedSession>,
) -> Result<Json<Vec<Account>>, ApiError> {
    require_finance_read(&session)?;
    let accounts = state.finance.list_accounts().await?;
    Ok(Json(accounts))
}

async fn create_category(
    State(state): State<AppState>,
    Extension(session): Extension<AuthenticatedSession>,
    Json(req): Json<CreateCategoryRequest>,
) -> Result<(StatusCode, Json<Category>), ApiError> {
    require_finance_write(&session)?;
    let category = state.finance.create_category(req).await?;
    Ok((StatusCode::CREATED, Json(category)))
}

async fn list_categories(
    State(state): State<AppState>,
    Extension(session): Extension<AuthenticatedSession>,
) -> Result<Json<Vec<Category>>, ApiError> {
    require_finance_read(&session)?;
    let categories = state.finance.list_categories().await?;
    Ok(Json(categories))
}

async fn create_transaction(
    State(state): State<AppState>,
    Extension(session): Extension<AuthenticatedSession>,
    Json(req): Json<CreateTransactionRequest>,
) -> Result<(StatusCode, Json<Transaction>), ApiError> {
    require_finance_write(&session)?;
    let tx = state.finance.create_transaction(req).await?;
    Ok((StatusCode::CREATED, Json(tx)))
}

async fn list_transactions(
    State(state): State<AppState>,
    Extension(session): Extension<AuthenticatedSession>,
    Query(filter): Query<TransactionFilter>,
) -> Result<Json<Vec<Transaction>>, ApiError> {
    require_finance_read(&session)?;
    let items = state.finance.list_transactions(filter).await?;
    Ok(Json(items))
}

async fn update_entry_reconciliation(
    State(state): State<AppState>,
    Extension(session): Extension<AuthenticatedSession>,
    Path(transaction_id): Path<Uuid>,
    Json(req): Json<UpdateEntryReconciliationRequest>,
) -> Result<Json<Transaction>, ApiError> {
    require_finance_write(&session)?;
    let updated = state
        .finance
        .update_entry_reconciliation(transaction_id, req.status)
        .await?;
    Ok(Json(updated))
}

async fn reconcile_account(
    State(state): State<AppState>,
    Extension(session): Extension<AuthenticatedSession>,
    Path(account_id): Path<Uuid>,
    Json(req): Json<ReconcileAccountRequest>,
) -> Result<(StatusCode, Json<AccountReconciliation>), ApiError> {
    require_finance_write(&session)?;
    let reconciliation = state
        .finance
        .reconcile_account(account_id, req, Some(session.user.user_id))
        .await?;
    Ok((StatusCode::CREATED, Json(reconciliation)))
}

async fn list_account_reconciliations(
    State(state): State<AppState>,
    Extension(session): Extension<AuthenticatedSession>,
    Path(account_id): Path<Uuid>,
) -> Result<Json<Vec<AccountReconciliation>>, ApiError> {
    require_finance_read(&session)?;
    let items = state
        .finance
        .list_account_reconciliations(account_id)
        .await?;
    Ok(Json(items))
}

async fn upsert_budget(
    State(state): State<AppState>,
    Extension(session): Extension<AuthenticatedSession>,
    Json(req): Json<UpsertBudgetRequest>,
) -> Result<(StatusCode, Json<MonthlyBudget>), ApiError> {
    require_finance_write(&session)?;
    let budget = state.finance.upsert_budget(req).await?;
    Ok((StatusCode::CREATED, Json(budget)))
}

async fn list_budgets(
    State(state): State<AppState>,
    Extension(session): Extension<AuthenticatedSession>,
    Query(query): Query<MonthQuery>,
) -> Result<Json<Vec<MonthlyBudget>>, ApiError> {
    require_finance_read(&session)?;
    let items = state.finance.list_budgets(&query.month).await?;
    Ok(Json(items))
}

async fn get_monthly_report(
    State(state): State<AppState>,
    Extension(session): Extension<AuthenticatedSession>,
    Query(query): Query<MonthQuery>,
) -> Result<Json<MonthlyReport>, ApiError> {
    require_finance_read(&session)?;
    let report = state.finance.get_monthly_report(&query.month).await?;
    Ok(Json(report))
}

async fn ai_suggestions(
    State(state): State<AppState>,
    Extension(session): Extension<AuthenticatedSession>,
    Json(req): Json<FinanceAiSuggestionRequest>,
) -> Result<Json<FinanceAiSuggestionResponse>, ApiError> {
    require_finance_write(&session)?;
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

#[derive(Clone)]
struct HedlaPreviewState {
    store: Arc<InMemoryFinanceStore>,
    seeded: Arc<OnceCell<()>>,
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

fn preview_response_headers() -> HeaderMap {
    let mut headers = HeaderMap::new();
    headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    headers.insert(
        HeaderName::from_static("x-hedla-preview"),
        HeaderValue::from_static("synthetic-only"),
    );
    headers
}

fn contains_possible_pii(text: &str) -> bool {
    if text.contains('@') {
        return true;
    }
    let mut span_digits: usize = 0;
    for ch in text.chars() {
        if ch.is_ascii_digit() {
            span_digits += 1;
            if span_digits >= 11 {
                return true;
            }
        } else if !matches!(ch, '.' | '-' | '/' | '(' | ')') {
            span_digits = 0;
        }
    }
    false
}

pub fn hedla_preview_routes() -> Router {
    let preview_state = HedlaPreviewState::new();
    Router::new()
        .route("/api/hedla/overview", get(get_hedla_preview_overview))
        .route("/api/hedla/preview", get(get_hedla_preview_overview))
        .route(
            "/api/hedla/transactions",
            post(create_hedla_preview_transaction),
        )
        .with_state(preview_state)
}

async fn get_hedla_preview_overview(
    State(preview): State<HedlaPreviewState>,
    Query(query): Query<OptionalMonthQuery>,
) -> Result<(HeaderMap, Json<HedlaPreviewOverviewResponse>), ApiError> {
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

    Ok((
        preview_response_headers(),
        Json(HedlaPreviewOverviewResponse {
            test_only: true,
            gates_off: true,
            month,
            notice_ptbr: HEDLA_PREVIEW_NOTICE_PTBR.to_string(),
            accounts,
            categories,
            transactions,
            report,
        }),
    ))
}

async fn create_hedla_preview_transaction(
    State(preview): State<HedlaPreviewState>,
    Json(req): Json<CreateHedlaPreviewTransactionRequest>,
) -> Result<(StatusCode, HeaderMap, Json<HedlaPreviewTransactionResponse>), ApiError> {
    preview.ensure_seeded().await?;

    let existing_count = preview
        .store
        .list_transactions(TransactionFilter::default())
        .await?
        .len();
    if existing_count >= MAX_PREVIEW_TRANSACTIONS {
        return Err(ApiError::Conflict(format!(
            "preview transaction limit ({MAX_PREVIEW_TRANSACTIONS}) reached"
        )));
    }

    let desc =
        normalize_transaction_description(req.description.as_deref(), MAX_PREVIEW_DESCRIPTION_LEN)?;
    if contains_possible_pii(&desc) {
        return Err(ApiError::BadRequest(
            "preview description must use synthetic text without e-mail or document numbers"
                .to_string(),
        ));
    }

    let transaction = preview
        .store
        .create_transaction(CreateTransactionRequest {
            account_id: req.account_id,
            category_id: req.category_id,
            amount_cents: req.amount_cents,
            occurred_on: req.occurred_on,
            description: Some(desc),
        })
        .await?;

    Ok((
        StatusCode::CREATED,
        preview_response_headers(),
        Json(HedlaPreviewTransactionResponse {
            test_only: true,
            gates_off: true,
            notice_ptbr: HEDLA_PREVIEW_NOTICE_PTBR.to_string(),
            transaction,
        }),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::auth::models::{Role, UserPublic};

    #[test]
    fn preview_pii_guard_rejects_emails_and_document_numbers() {
        assert!(!contains_possible_pii("Lançamento teste receita 01"));
        assert!(!contains_possible_pii("Ref 2026-04-10 lote 02"));
        assert!(contains_possible_pii("contato@exemplo.com"));
        assert!(contains_possible_pii("CPF 123.456.789-01"));
        assert!(contains_possible_pii("12345678901"));
        assert!(contains_possible_pii("12.345.678/0001-99"));
    }

    #[test]
    fn explicit_finance_role_helpers_enforce_active_and_rbac() {
        let now = Utc::now();
        let make_session = |role: Role, active: bool| AuthenticatedSession {
            session_id: Uuid::new_v4(),
            user: UserPublic {
                user_id: Uuid::new_v4(),
                username: "syn-user".to_string(),
                role,
                active,
                second_factor_enabled: false,
                created_at: now,
                updated_at: now,
            },
            second_factor_verified: false,
        };

        assert!(require_finance_read(&make_session(Role::Viewer, true)).is_ok());
        assert!(matches!(
            require_finance_write(&make_session(Role::Viewer, true)),
            Err(ApiError::Forbidden(_))
        ));
        assert!(require_finance_write(&make_session(Role::Member, true)).is_ok());
        assert!(require_finance_write(&make_session(Role::Owner, true)).is_ok());
        assert!(matches!(
            require_finance_read(&make_session(Role::Owner, false)),
            Err(ApiError::Unauthorized(_))
        ));
    }
}
