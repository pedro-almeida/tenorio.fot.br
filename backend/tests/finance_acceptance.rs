/*
[PT-BR]: Testes sintéticos de aceitação da fatia financeira do Hedla (contas, categorias, transações, orçamentos, relatório mensal em centavos e IA desabilitada por padrão).
[EN-GB]: Synthetic acceptance tests for the Hedla finance slice (accounts, categories, transactions, monthly budgets, integer-cent report, and disabled-by-default AI).
[AI-CTX]:
@llm-context: Integration test suite at backend/tests/finance_acceptance.rs.
@llm-invariant: Uses strictly synthetic fixtures and integer cents (i64); zero personal, client, or work data.
@llm-workflow: Verifies both InMemoryFinanceStore and live PostgreSQL PgFinanceStore with identical assertions.
*/

use std::sync::Arc;

use async_trait::async_trait;
use axum::body::Body;
use axum::http::{Request, StatusCode};
use http_body_util::BodyExt;
use serde_json::{json, Value};
use sqlx::postgres::PgPoolOptions;
use tower::ServiceExt;
use uuid::Uuid;

use tenorio_zorya_backend::ai::local_noop::LocalDeterministicProvider;
use tenorio_zorya_backend::ai::{AiError, AiProvider, AiRequest, AiResponse};
use tenorio_zorya_backend::booking::store::InMemoryBookingStore;
use tenorio_zorya_backend::finance::models::{
    Account, Category, MonthlyBudget, MonthlyReport, Transaction,
};
use tenorio_zorya_backend::finance::postgres::PgFinanceStore;
use tenorio_zorya_backend::finance::store::InMemoryFinanceStore;
use tenorio_zorya_backend::jobs::store::InMemoryJobStore;
use tenorio_zorya_backend::routes::{build_router, AppState};
use tenorio_zorya_backend::store::postgres::PgGalleryStore;
use tenorio_zorya_backend::store::InMemoryGalleryStore;
use tenorio_zorya_backend::study::store::InMemoryStudyStore;

struct MockFinanceAiProvider;

#[async_trait]
impl AiProvider for MockFinanceAiProvider {
    fn name(&self) -> &str {
        "mock-finance"
    }

    async fn complete(&self, req: AiRequest) -> Result<AiResponse, AiError> {
        Ok(AiResponse {
            provider: self.name().to_string(),
            model: "synthetic-finance-v1".to_string(),
            output: format!("suggestion:{}", req.prompt),
        })
    }
}

const TEST_SESSION_TOKEN: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";

async fn test_auth_store() -> Arc<dyn tenorio_zorya_backend::auth::store::AuthStore> {
    let store = tenorio_zorya_backend::auth::store::InMemoryAuthStore::new();
    let user = <tenorio_zorya_backend::auth::store::InMemoryAuthStore as tenorio_zorya_backend::auth::store::AuthStore>::create_user(
        &store,
        "syn-test-member",
        "$argon2id$v=19$m=19456,t=2,p=1$YWFhYWFhYWFhYWFhYWFhYQ$AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA",
        tenorio_zorya_backend::auth::models::Role::Member,
    )
    .await
    .expect("seed synthetic test user");
    let token_hash = tenorio_zorya_backend::auth::password::hash_session_token(TEST_SESSION_TOKEN);
    let expires_at = chrono::Utc::now() + chrono::Duration::hours(1);
    <tenorio_zorya_backend::auth::store::InMemoryAuthStore as tenorio_zorya_backend::auth::store::AuthStore>::create_session(
        &store,
        user.user_id,
        &token_hash,
        expires_at,
    )
    .await
    .expect("seed synthetic test session");
    Arc::new(store)
}

async fn send_json(
    app: &axum::Router,
    method: &str,
    uri: &str,
    payload: Option<Value>,
) -> (StatusCode, Value) {
    let builder = Request::builder()
        .method(method)
        .uri(uri)
        .header("cookie", format!("tenorio_session={TEST_SESSION_TOKEN}"))
        .header("x-requested-with", "tenorio-test");
    let request = match payload {
        Some(body) => builder
            .header("content-type", "application/json")
            .body(Body::from(body.to_string()))
            .expect("request build"),
        None => builder.body(Body::empty()).expect("request build"),
    };
    let response = app.clone().oneshot(request).await.expect("router oneshot");
    let status = response.status();
    let bytes = response
        .into_body()
        .collect()
        .await
        .expect("collect body")
        .to_bytes();
    let json: Value = serde_json::from_slice(&bytes).expect("valid json body");
    (status, json)
}

async fn run_hedla_finance_assertions(app: &axum::Router) {
    // 1. Create synthetic account (initial balance: 100_000 cents = R$ 1,000.00)
    let (status, acct_val) = send_json(
        app,
        "POST",
        "/api/v1/finance/accounts",
        Some(json!({
            "name": "Synthetic Checking",
            "account_type": "checking",
            "currency": "brl",
            "initial_balance_cents": 100_000
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    let account: Account = serde_json::from_value(acct_val).expect("account json");
    assert_eq!(account.currency, "BRL");
    assert_eq!(account.initial_balance_cents, 100_000);

    let (status, accounts_val) = send_json(app, "GET", "/api/v1/finance/accounts", None).await;
    assert_eq!(status, StatusCode::OK);
    let accounts: Vec<Account> = serde_json::from_value(accounts_val).expect("accounts list");
    assert_eq!(accounts.len(), 1);

    // 2. Create synthetic categories and verify duplicate conflict (409)
    let (status, inc_cat_val) = send_json(
        app,
        "POST",
        "/api/v1/finance/categories",
        Some(json!({
            "name": "Synthetic Studio Income",
            "kind": "income"
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    let income_cat: Category = serde_json::from_value(inc_cat_val).expect("income category");

    let (status, _) = send_json(
        app,
        "POST",
        "/api/v1/finance/categories",
        Some(json!({
            "name": "Synthetic Studio Income",
            "kind": "income"
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT);

    let (status, groc_cat_val) = send_json(
        app,
        "POST",
        "/api/v1/finance/categories",
        Some(json!({
            "name": "Synthetic Groceries",
            "kind": "expense"
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    let groceries_cat: Category = serde_json::from_value(groc_cat_val).expect("groceries category");

    let (status, util_cat_val) = send_json(
        app,
        "POST",
        "/api/v1/finance/categories",
        Some(json!({
            "name": "Synthetic Utilities",
            "kind": "expense"
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    let utilities_cat: Category = serde_json::from_value(util_cat_val).expect("utilities category");

    let (status, cats_val) = send_json(app, "GET", "/api/v1/finance/categories", None).await;
    assert_eq!(status, StatusCode::OK);
    let categories: Vec<Category> = serde_json::from_value(cats_val).expect("categories list");
    assert_eq!(categories.len(), 3);

    // 3. Validate transaction guards (zero cents -> 400, missing FK -> 404)
    let (status, _) = send_json(
        app,
        "POST",
        "/api/v1/finance/transactions",
        Some(json!({
            "account_id": account.account_id,
            "category_id": groceries_cat.category_id,
            "amount_cents": 0,
            "occurred_on": "2026-04-05",
            "description": "invalid zero amount"
        })),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);

    let (status, _) = send_json(
        app,
        "POST",
        "/api/v1/finance/transactions",
        Some(json!({
            "account_id": Uuid::new_v4(),
            "category_id": groceries_cat.category_id,
            "amount_cents": 1000,
            "occurred_on": "2026-04-05",
            "description": "missing account"
        })),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);

    // 4. Create prior-month carry-forward transaction (2026-03: +20_000 cents)
    let (status, _) = send_json(
        app,
        "POST",
        "/api/v1/finance/transactions",
        Some(json!({
            "account_id": account.account_id,
            "category_id": income_cat.category_id,
            "amount_cents": 20_000,
            "occurred_on": "2026-03-20",
            "description": "synthetic march income"
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);

    // 5. Create 2026-04 transactions (+150_000 income, -45_000 groceries, -15_000 utilities)
    let (status, _) = send_json(
        app,
        "POST",
        "/api/v1/finance/transactions",
        Some(json!({
            "account_id": account.account_id,
            "category_id": income_cat.category_id,
            "amount_cents": 150_000,
            "occurred_on": "2026-04-02",
            "description": "synthetic april invoice"
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);

    let (status, _) = send_json(
        app,
        "POST",
        "/api/v1/finance/transactions",
        Some(json!({
            "account_id": account.account_id,
            "category_id": groceries_cat.category_id,
            "amount_cents": 45_000,
            "occurred_on": "2026-04-10",
            "description": "synthetic market run"
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);

    let (status, _) = send_json(
        app,
        "POST",
        "/api/v1/finance/transactions",
        Some(json!({
            "account_id": account.account_id,
            "category_id": utilities_cat.category_id,
            "amount_cents": 15_000,
            "occurred_on": "2026-04-15",
            "description": "synthetic utility bill"
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);

    let (status, april_txs_val) = send_json(
        app,
        "GET",
        "/api/v1/finance/transactions?month=2026-04",
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let april_txs: Vec<Transaction> = serde_json::from_value(april_txs_val).expect("txs list");
    assert_eq!(april_txs.len(), 3);

    // 6. Monthly budgets: reject income category (400), create expense budgets, upsert update via PUT
    let (status, _) = send_json(
        app,
        "POST",
        "/api/v1/finance/budgets",
        Some(json!({
            "month": "2026-04",
            "category_id": income_cat.category_id,
            "limit_cents": 100_000
        })),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);

    let (status, _) = send_json(
        app,
        "POST",
        "/api/v1/finance/budgets",
        Some(json!({
            "month": "2026-04",
            "category_id": groceries_cat.category_id,
            "limit_cents": 50_000
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);

    // Update groceries budget down to 40_000 so 45_000 spend is over_budget = true
    let (status, updated_budget_val) = send_json(
        app,
        "PUT",
        "/api/v1/finance/budgets",
        Some(json!({
            "month": "2026-04",
            "category_id": groceries_cat.category_id,
            "limit_cents": 40_000
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    let updated_budget: MonthlyBudget =
        serde_json::from_value(updated_budget_val).expect("updated budget");
    assert_eq!(updated_budget.limit_cents, 40_000);

    let (status, _) = send_json(
        app,
        "POST",
        "/api/v1/finance/budgets",
        Some(json!({
            "month": "2026-04",
            "category_id": utilities_cat.category_id,
            "limit_cents": 20_000
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);

    let (status, budgets_val) =
        send_json(app, "GET", "/api/v1/finance/budgets?month=2026-04", None).await;
    assert_eq!(status, StatusCode::OK);
    let budgets: Vec<MonthlyBudget> = serde_json::from_value(budgets_val).expect("budgets list");
    assert_eq!(budgets.len(), 2);

    // 7. Monthly report assertions (exact integer cents)
    let (status, report_val) = send_json(
        app,
        "GET",
        "/api/v1/finance/reports/monthly?month=2026-04",
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let report: MonthlyReport = serde_json::from_value(report_val).expect("monthly report");
    assert_eq!(report.month, "2026-04");
    assert_eq!(report.total_income_cents, 150_000);
    assert_eq!(report.total_expense_cents, 60_000);
    assert_eq!(report.net_cents, 90_000);
    assert_eq!(report.total_budget_limit_cents, 60_000);
    assert_eq!(report.total_budget_spent_cents, 60_000);
    assert_eq!(report.total_budget_remaining_cents, 0);

    let groceries_summary = report
        .by_category
        .iter()
        .find(|c| c.category_id == groceries_cat.category_id)
        .expect("groceries summary");
    assert_eq!(groceries_summary.total_cents, 45_000);
    assert_eq!(groceries_summary.budget_limit_cents, Some(40_000));
    assert_eq!(groceries_summary.budget_remaining_cents, Some(-5_000));
    assert!(groceries_summary.over_budget);

    let utilities_summary = report
        .by_category
        .iter()
        .find(|c| c.category_id == utilities_cat.category_id)
        .expect("utilities summary");
    assert_eq!(utilities_summary.total_cents, 15_000);
    assert_eq!(utilities_summary.budget_limit_cents, Some(20_000));
    assert_eq!(utilities_summary.budget_remaining_cents, Some(5_000));
    assert!(!utilities_summary.over_budget);

    // Ending balance = 100_000 (initial) + 20_000 (March) + 90_000 (April net) = 210_000
    assert_eq!(report.by_account.len(), 1);
    let acct_summary = &report.by_account[0];
    assert_eq!(acct_summary.month_income_cents, 150_000);
    assert_eq!(acct_summary.month_expense_cents, 60_000);
    assert_eq!(acct_summary.month_net_cents, 90_000);
    assert_eq!(acct_summary.ending_balance_cents, 210_000);
}

#[tokio::test]
async fn in_memory_hedla_finance_flow() {
    let app = build_router(AppState {
        store: Arc::new(InMemoryGalleryStore::new()),
        booking: Arc::new(InMemoryBookingStore::new()),
        public_booking: Arc::new(
            tenorio_zorya_backend::public_booking::service::PublicBookingService::default_disabled(
            ),
        ),
        catalog: Arc::new(tenorio_zorya_backend::catalog::store::InMemoryCatalogStore::new()),
        catalog_config: tenorio_zorya_backend::catalog::models::CatalogConfig::default(),
        jobs: Arc::new(InMemoryJobStore::new()),
        finance: Arc::new(InMemoryFinanceStore::new()),
        study: Arc::new(InMemoryStudyStore::new()),
        ai: Arc::new(LocalDeterministicProvider),
        auth: test_auth_store().await,
        auth_config: tenorio_zorya_backend::auth::models::AuthConfig::default(),
        login_limiter: tenorio_zorya_backend::auth::middleware::LoginRateLimiter::new(),
        ai_enabled: false,
    });
    run_hedla_finance_assertions(&app).await;
}

#[tokio::test]
async fn hedla_finance_ai_suggestions_gate_and_pluggability() {
    let disabled_app = build_router(AppState {
        store: Arc::new(InMemoryGalleryStore::new()),
        booking: Arc::new(InMemoryBookingStore::new()),
        public_booking: Arc::new(
            tenorio_zorya_backend::public_booking::service::PublicBookingService::default_disabled(
            ),
        ),
        catalog: Arc::new(tenorio_zorya_backend::catalog::store::InMemoryCatalogStore::new()),
        catalog_config: tenorio_zorya_backend::catalog::models::CatalogConfig::default(),
        jobs: Arc::new(InMemoryJobStore::new()),
        finance: Arc::new(InMemoryFinanceStore::new()),
        study: Arc::new(InMemoryStudyStore::new()),
        ai: Arc::new(LocalDeterministicProvider),
        auth: test_auth_store().await,
        auth_config: tenorio_zorya_backend::auth::models::AuthConfig::default(),
        login_limiter: tenorio_zorya_backend::auth::middleware::LoginRateLimiter::new(),
        ai_enabled: false,
    });
    let (status, body) = send_json(
        &disabled_app,
        "POST",
        "/api/v1/finance/ai/suggestions",
        Some(json!({ "month": "2026-04" })),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert!(body["error"]
        .as_str()
        .unwrap_or_default()
        .contains("disabled"));

    let local_app = build_router(AppState {
        store: Arc::new(InMemoryGalleryStore::new()),
        booking: Arc::new(InMemoryBookingStore::new()),
        public_booking: Arc::new(
            tenorio_zorya_backend::public_booking::service::PublicBookingService::default_disabled(
            ),
        ),
        catalog: Arc::new(tenorio_zorya_backend::catalog::store::InMemoryCatalogStore::new()),
        catalog_config: tenorio_zorya_backend::catalog::models::CatalogConfig::default(),
        jobs: Arc::new(InMemoryJobStore::new()),
        finance: Arc::new(InMemoryFinanceStore::new()),
        study: Arc::new(InMemoryStudyStore::new()),
        ai: Arc::new(LocalDeterministicProvider),
        auth: test_auth_store().await,
        auth_config: tenorio_zorya_backend::auth::models::AuthConfig::default(),
        login_limiter: tenorio_zorya_backend::auth::middleware::LoginRateLimiter::new(),
        ai_enabled: true,
    });
    let (status, body) = send_json(
        &local_app,
        "POST",
        "/api/v1/finance/ai/suggestions",
        Some(json!({ "month": "2026-04", "focus": "groceries" })),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["provider"], "local");
    assert_eq!(body["month"], "2026-04");

    let custom_app = build_router(AppState {
        store: Arc::new(InMemoryGalleryStore::new()),
        booking: Arc::new(InMemoryBookingStore::new()),
        public_booking: Arc::new(
            tenorio_zorya_backend::public_booking::service::PublicBookingService::default_disabled(
            ),
        ),
        catalog: Arc::new(tenorio_zorya_backend::catalog::store::InMemoryCatalogStore::new()),
        catalog_config: tenorio_zorya_backend::catalog::models::CatalogConfig::default(),
        jobs: Arc::new(InMemoryJobStore::new()),
        finance: Arc::new(InMemoryFinanceStore::new()),
        study: Arc::new(InMemoryStudyStore::new()),
        ai: Arc::new(MockFinanceAiProvider),
        auth: test_auth_store().await,
        auth_config: tenorio_zorya_backend::auth::models::AuthConfig::default(),
        login_limiter: tenorio_zorya_backend::auth::middleware::LoginRateLimiter::new(),
        ai_enabled: true,
    });
    let (status, body) = send_json(
        &custom_app,
        "POST",
        "/api/v1/finance/ai/suggestions",
        Some(json!({ "month": "2026-04" })),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["provider"], "mock-finance");
    assert!(body["suggestion"]
        .as_str()
        .unwrap_or_default()
        .contains("income_cents=0"));
}

#[tokio::test]
async fn postgres_hedla_finance_flow() {
    let Ok(database_url) = std::env::var("DATABASE_URL") else {
        eprintln!("SKIP: postgres_hedla_finance_flow (DATABASE_URL not set)");
        return;
    };
    let pool = PgPoolOptions::new()
        .max_connections(3)
        .connect(&database_url)
        .await
        .expect("connect to postgres");
    let gallery_store = PgGalleryStore::new(pool.clone());
    gallery_store.migrate().await.expect("run migrations");

    sqlx::query(
        "TRUNCATE TABLE finance_transactions, finance_monthly_budgets, finance_categories, finance_accounts",
    )
    .execute(&pool)
    .await
    .expect("truncate finance tables");

    let app = build_router(AppState {
        store: Arc::new(gallery_store),
        booking: Arc::new(InMemoryBookingStore::new()),
        public_booking: Arc::new(
            tenorio_zorya_backend::public_booking::service::PublicBookingService::default_disabled(
            ),
        ),
        catalog: Arc::new(tenorio_zorya_backend::catalog::store::InMemoryCatalogStore::new()),
        catalog_config: tenorio_zorya_backend::catalog::models::CatalogConfig::default(),
        jobs: Arc::new(InMemoryJobStore::new()),
        finance: Arc::new(PgFinanceStore::new(pool)),
        study: Arc::new(InMemoryStudyStore::new()),
        ai: Arc::new(LocalDeterministicProvider),
        auth: test_auth_store().await,
        auth_config: tenorio_zorya_backend::auth::models::AuthConfig::default(),
        login_limiter: tenorio_zorya_backend::auth::middleware::LoginRateLimiter::new(),
        ai_enabled: false,
    });
    run_hedla_finance_assertions(&app).await;
}

#[tokio::test]
async fn hedla_preview_isolation_integer_cents_validation_and_report_update() {
    let app = build_router(AppState {
        store: Arc::new(InMemoryGalleryStore::new()),
        booking: Arc::new(InMemoryBookingStore::new()),
        public_booking: Arc::new(
            tenorio_zorya_backend::public_booking::service::PublicBookingService::default_disabled(
            ),
        ),
        catalog: Arc::new(tenorio_zorya_backend::catalog::store::InMemoryCatalogStore::new()),
        catalog_config: tenorio_zorya_backend::catalog::models::CatalogConfig::default(),
        jobs: Arc::new(InMemoryJobStore::new()),
        finance: Arc::new(InMemoryFinanceStore::new()),
        study: Arc::new(InMemoryStudyStore::new()),
        ai: Arc::new(LocalDeterministicProvider),
        auth: test_auth_store().await,
        auth_config: tenorio_zorya_backend::auth::models::AuthConfig::default(),
        login_limiter: tenorio_zorya_backend::auth::middleware::LoginRateLimiter::new(),
        ai_enabled: false,
    });

    // Seed a real/private account into /api/v1/finance/* to prove isolation.
    let (status, _) = send_json(
        &app,
        "POST",
        "/api/v1/finance/accounts",
        Some(json!({
            "name": "PRIVATE_DO_NOT_LEAK",
            "account_type": "checking",
            "currency": "BRL",
            "initial_balance_cents": 999_999
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);

    // Confirm backend provider gates all default to false.
    let pb_cfg = tenorio_zorya_backend::public_booking::models::PublicBookingConfig::default();
    assert!(!pb_cfg.booking_public_enabled);
    assert!(!pb_cfg.autentique_enabled);
    assert!(!pb_cfg.infinitepay_enabled);
    assert!(!pb_cfg.google_calendar_enabled);
    assert!(!pb_cfg.expiration_sweep_enabled);
    assert!(!pb_cfg.delivery_email_enabled);

    // Fetch isolated preview overview (no auth required because it is strictly test-only).
    let req = Request::builder()
        .method("GET")
        .uri("/api/hedla/overview")
        .body(Body::empty())
        .expect("build overview req");
    let resp = app.clone().oneshot(req).await.expect("overview oneshot");
    assert_eq!(resp.status(), StatusCode::OK);
    let bytes = resp.into_body().collect().await.expect("body").to_bytes();
    let overview: Value = serde_json::from_slice(&bytes).expect("overview json");
    assert_eq!(overview["test_only"], true);
    assert_eq!(overview["gates_off"], true);

    let overview_str = overview.to_string();
    assert!(
        !overview_str.contains("PRIVATE_DO_NOT_LEAK"),
        "preview route must never leak real /api/v1/finance records"
    );

    let accounts = overview["accounts"].as_array().expect("accounts array");
    let categories = overview["categories"].as_array().expect("categories array");
    assert_eq!(accounts.len(), 2);
    assert_eq!(categories.len(), 3);
    assert_eq!(overview["report"]["total_income_cents"], 250_000);
    assert_eq!(overview["report"]["total_expense_cents"], 75_000);
    assert_eq!(overview["report"]["net_cents"], 175_000);

    let account_id = accounts[0]["account_id"].as_str().expect("account_id");
    let equip_cat_id = categories
        .iter()
        .find(|c| c["name"] == "Despesa Teste Equipamentos")
        .and_then(|c| c["category_id"].as_str())
        .expect("equip category");
    let month = overview["month"].as_str().expect("month");
    let tx_date = format!("{month}-10");

    // Helper for unauthenticated POST to /api/hedla/transactions.
    let post_preview = |body: Value| {
        let app_clone = app.clone();
        async move {
            let req = Request::builder()
                .method("POST")
                .uri("/api/hedla/transactions")
                .header("content-type", "application/json")
                .body(Body::from(body.to_string()))
                .expect("build tx req");
            let resp = app_clone.oneshot(req).await.expect("tx oneshot");
            let status = resp.status();
            let bytes = resp.into_body().collect().await.expect("body").to_bytes();
            (status, bytes)
        }
    };

    // Reject zero, negative, and overflow amounts.
    let (status, _) = post_preview(json!({
        "account_id": account_id,
        "category_id": equip_cat_id,
        "amount_cents": 0,
        "occurred_on": tx_date,
        "description": "zero"
    }))
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);

    let (status, _) = post_preview(json!({
        "account_id": account_id,
        "category_id": equip_cat_id,
        "amount_cents": -500,
        "occurred_on": tx_date,
        "description": "negative"
    }))
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);

    let (status, _) = post_preview(json!({
        "account_id": account_id,
        "category_id": equip_cat_id,
        "amount_cents": i64::MAX,
        "occurred_on": tx_date,
        "description": "overflow"
    }))
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);

    // Reject unknown / PII / client-total fields (deny_unknown_fields -> 422).
    let (status, _) = post_preview(json!({
        "account_id": account_id,
        "category_id": equip_cat_id,
        "amount_cents": 1000,
        "occurred_on": tx_date,
        "description": "pii attempt",
        "cpf": "00000000000"
    }))
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);

    let (status, _) = post_preview(json!({
        "account_id": account_id,
        "category_id": equip_cat_id,
        "amount_cents": 1000,
        "occurred_on": tx_date,
        "description": "client total attempt",
        "total_cents": 999
    }))
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);

    // Reject nonexistent references (404).
    let (status, _) = post_preview(json!({
        "account_id": Uuid::new_v4(),
        "category_id": equip_cat_id,
        "amount_cents": 1000,
        "occurred_on": tx_date,
        "description": "missing account"
    }))
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);

    // Add valid expense (100_000 cents = R$ 1.000,00) into Equipamentos (budget 120_000, spent 45_000).
    let (status, created_bytes) = post_preview(json!({
        "account_id": account_id,
        "category_id": equip_cat_id,
        "amount_cents": 100_000,
        "occurred_on": tx_date,
        "description": "Lançamento teste lente"
    }))
    .await;
    assert_eq!(status, StatusCode::CREATED);
    let created: Value = serde_json::from_slice(&created_bytes).expect("created json");
    assert_eq!(created["test_only"], true);
    assert_eq!(created["gates_off"], true);
    assert_eq!(created["transaction"]["amount_cents"], 100_000);

    // Verify server-authoritative overview recalculation.
    let req = Request::builder()
        .method("GET")
        .uri("/api/hedla/overview")
        .body(Body::empty())
        .expect("build overview req 2");
    let resp = app.clone().oneshot(req).await.expect("overview oneshot 2");
    assert_eq!(resp.status(), StatusCode::OK);
    let bytes = resp.into_body().collect().await.expect("body 2").to_bytes();
    let after: Value = serde_json::from_slice(&bytes).expect("after json");
    assert_eq!(after["transactions"].as_array().expect("tx array").len(), 4);
    assert_eq!(after["report"]["total_income_cents"], 250_000);
    assert_eq!(after["report"]["total_expense_cents"], 175_000);
    assert_eq!(after["report"]["net_cents"], 75_000);

    let equip_summary = after["report"]["by_category"]
        .as_array()
        .expect("by_category")
        .iter()
        .find(|c| c["category_id"] == equip_cat_id)
        .expect("equip summary");
    assert_eq!(equip_summary["total_cents"], 145_000);
    assert_eq!(equip_summary["budget_remaining_cents"], -25_000);
    assert_eq!(equip_summary["over_budget"], true);
}
