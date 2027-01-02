/*
[PT-BR]: Testes sintéticos de aceitação da fatia financeira do Hedla (contas, categorias, transações, conciliação, RBAC/revogação de sessão, prévia isolada, invariantes em centavos e restrições PostgreSQL).
[EN-GB]: Synthetic acceptance tests for the Hedla finance slice (accounts, categories, transactions, reconciliation, RBAC/session revocation, isolated preview, integer-cent invariants, and PostgreSQL constraints).
[AI-CTX]:
@llm-context: Integration test suite at backend/tests/finance_acceptance.rs.
@llm-invariant: Uses strictly synthetic fixtures and integer cents (i64); zero personal, client, or work data; all external provider gates stay false.
@llm-workflow: Verifies InMemoryFinanceStore, PgFinanceStore, PgAuthStore session revocation, preview isolation, and native PostgreSQL constraints.
*/

use std::sync::Arc;

use async_trait::async_trait;
use axum::body::Body;
use axum::http::{header, HeaderMap, Request, StatusCode};
use chrono::{Duration, NaiveDate, Utc};
use http_body_util::BodyExt;
use serde_json::{json, Value};
use sqlx::postgres::PgPoolOptions;
use tower::ServiceExt;
use uuid::Uuid;

use tenorio_zorya_backend::ai::local_noop::LocalDeterministicProvider;
use tenorio_zorya_backend::ai::{AiError, AiProvider, AiRequest, AiResponse};
use tenorio_zorya_backend::auth::middleware::LoginRateLimiter;
use tenorio_zorya_backend::auth::models::{AuthConfig, Role};
use tenorio_zorya_backend::auth::password::{hash_password, hash_session_token};
use tenorio_zorya_backend::auth::postgres::PgAuthStore;
use tenorio_zorya_backend::auth::store::{AuthStore, InMemoryAuthStore};
use tenorio_zorya_backend::booking::store::InMemoryBookingStore;
use tenorio_zorya_backend::finance::models::{
    Account, AccountReconciliation, Category, MonthlyBudget, MonthlyReport, ReconciliationStatus,
    Transaction,
};
use tenorio_zorya_backend::finance::postgres::PgFinanceStore;
use tenorio_zorya_backend::finance::store::{
    FinanceStore, InMemoryFinanceStore, MAX_TRANSACTION_AMOUNT_CENTS,
};
use tenorio_zorya_backend::jobs::store::InMemoryJobStore;
use tenorio_zorya_backend::models::{GalleryItem, UpsertGalleryRequest};
use tenorio_zorya_backend::public_booking::models::PublicBookingConfig;
use tenorio_zorya_backend::routes::{build_router, AppState};
use tenorio_zorya_backend::store::postgres::PgGalleryStore;
use tenorio_zorya_backend::store::{GalleryStore, InMemoryGalleryStore};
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
const SYN_TEST_PASSWORD: &str = "SynFinancePass!2026";
const DUMMY_HASH: &str = "$argon2id$v=19$m=19456,t=2,p=1$YWFhYWFhYWFhYWFhYWFhYQ$AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA";

fn build_finance_app(
    finance: Arc<dyn FinanceStore>,
    auth: Arc<dyn AuthStore>,
    ai: Arc<dyn AiProvider>,
    ai_enabled: bool,
) -> axum::Router {
    build_router(AppState {
        store: Arc::new(InMemoryGalleryStore::new()),
        booking: Arc::new(InMemoryBookingStore::new()),
        public_booking: Arc::new(
            tenorio_zorya_backend::public_booking::service::PublicBookingService::default_disabled(
            ),
        ),
        catalog: Arc::new(tenorio_zorya_backend::catalog::store::InMemoryCatalogStore::new()),
        catalog_config: tenorio_zorya_backend::catalog::models::CatalogConfig::default(),
        jobs: Arc::new(InMemoryJobStore::new()),
        finance,
        inbound: Arc::new(tenorio_zorya_backend::inbound::store::InMemoryInboundStore::new()),
        study: Arc::new(InMemoryStudyStore::new()),
        whatsapp: Arc::new(
            tenorio_zorya_backend::whatsapp::routes::WhatsAppGateway::default_mock(),
        ),
        mailflow: Arc::new(
            tenorio_zorya_backend::mailflow::routes::MailflowService::default_mock(),
        ),
        ai,
        auth,
        auth_config: AuthConfig::default(),
        login_limiter: LoginRateLimiter::new(),
        ai_enabled,
    })
}

async fn test_auth_store() -> Arc<dyn AuthStore> {
    let store = InMemoryAuthStore::new();
    let user = store
        .create_user("syn-test-member", DUMMY_HASH, Role::Member)
        .await
        .expect("seed synthetic test user");
    let token_hash = hash_session_token(TEST_SESSION_TOKEN);
    let expires_at = Utc::now() + Duration::hours(1);
    store
        .create_session(user.user_id, &token_hash, expires_at)
        .await
        .expect("seed synthetic test session");
    Arc::new(store)
}

async fn send_raw(
    app: &axum::Router,
    method: &str,
    uri: &str,
    cookie: Option<&str>,
    csrf: bool,
    gallery_token: Option<&str>,
    raw_body: Option<String>,
) -> (StatusCode, HeaderMap, Value) {
    let mut builder = Request::builder().method(method).uri(uri);
    if let Some(c) = cookie {
        builder = builder.header(header::COOKIE, c);
    }
    if csrf {
        builder = builder.header("x-requested-with", "tenorio-test");
    }
    if let Some(tok) = gallery_token {
        builder = builder.header("x-gallery-token", tok);
    }
    builder = builder
        .header(header::ORIGIN, "https://tenorio.fot.br")
        .header("sec-fetch-site", "same-origin");
    let request = match raw_body {
        Some(body) => builder
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(body))
            .expect("request build"),
        None => builder.body(Body::empty()).expect("request build"),
    };
    let response = app.clone().oneshot(request).await.expect("router oneshot");
    let status = response.status();
    let headers = response.headers().clone();
    let bytes = response
        .into_body()
        .collect()
        .await
        .expect("collect body")
        .to_bytes();
    let json: Value = if bytes.is_empty() {
        Value::Null
    } else {
        serde_json::from_slice(&bytes).unwrap_or(Value::Null)
    };
    (status, headers, json)
}

async fn send_json(
    app: &axum::Router,
    method: &str,
    uri: &str,
    payload: Option<Value>,
) -> (StatusCode, Value) {
    let cookie = format!("tenorio_session={TEST_SESSION_TOKEN}");
    let (status, _, json) = send_raw(
        app,
        method,
        uri,
        Some(&cookie),
        true,
        None,
        payload.map(|v| v.to_string()),
    )
    .await;
    (status, json)
}

fn cookie_pair_from_headers(headers: &HeaderMap) -> String {
    let raw = headers
        .get(header::SET_COOKIE)
        .expect("set-cookie header")
        .to_str()
        .expect("utf8 cookie");
    raw.split(';').next().expect("cookie pair").to_string()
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
    assert_eq!(account.reconciled_balance_cents, 0);
    assert!(account.last_reconciled_on.is_none());

    // Reject unknown fields and out-of-bounds initial balance on account creation
    let (status, _) = send_json(
        app,
        "POST",
        "/api/v1/finance/accounts",
        Some(json!({
            "name": "Unknown Field Account",
            "account_type": "checking",
            "extra_field": true
        })),
    )
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);

    let (status, _) = send_json(
        app,
        "POST",
        "/api/v1/finance/accounts",
        Some(json!({
            "name": "Overflow Initial Balance",
            "account_type": "checking",
            "initial_balance_cents": MAX_TRANSACTION_AMOUNT_CENTS + 1
        })),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);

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

    // 3. Validate transaction guards (zero/negative/overflow -> 400, float -> 422, missing FK -> 404)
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
            "account_id": account.account_id,
            "category_id": groceries_cat.category_id,
            "amount_cents": MAX_TRANSACTION_AMOUNT_CENTS + 1,
            "occurred_on": "2026-04-05",
            "description": "overflow amount"
        })),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);

    // Floating-point JSON amount must be rejected by integer deserialization (422)
    let cookie = format!("tenorio_session={TEST_SESSION_TOKEN}");
    let (status, _, _) = send_raw(
        app,
        "POST",
        "/api/v1/finance/transactions",
        Some(&cookie),
        true,
        None,
        Some(format!(
            r#"{{"account_id":"{}","category_id":"{}","amount_cents":12.34,"occurred_on":"2026-04-05"}}"#,
            account.account_id, groceries_cat.category_id
        )),
    )
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);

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
    let (status, march_tx_val) = send_json(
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
    let march_tx: Transaction = serde_json::from_value(march_tx_val).expect("march tx");
    assert_eq!(
        march_tx.reconciliation_status,
        ReconciliationStatus::Pending
    );

    // 5. Create 2026-04 transactions (+150_000 income, -45_000 groceries, -15_000 utilities)
    let (status, april_inc_val) = send_json(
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
    let april_inc: Transaction = serde_json::from_value(april_inc_val).expect("april inc");

    let (status, april_groc_val) = send_json(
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
    let april_groc: Transaction = serde_json::from_value(april_groc_val).expect("april groc");

    let (status, april_util_val) = send_json(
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
    let april_util: Transaction = serde_json::from_value(april_util_val).expect("april util");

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
    assert_eq!(acct_summary.cleared_balance_cents, 100_000);
    assert_eq!(acct_summary.pending_net_cents, 110_000);
    assert_eq!(acct_summary.unreconciled_count, 4);
    assert_eq!(
        acct_summary.cleared_balance_cents + acct_summary.pending_net_cents,
        acct_summary.ending_balance_cents
    );

    // 8. Ledger reconciliation workflow (identical across InMemoryFinanceStore and PgFinanceStore)
    // Direct PATCH to 'reconciled' must be rejected (400)
    let (status, _) = send_json(
        app,
        "PATCH",
        &format!(
            "/api/v1/finance/transactions/{}/reconciliation",
            march_tx.transaction_id
        ),
        Some(json!({ "status": "reconciled" })),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);

    // Clear March income (+20_000), April income (+150_000), and April groceries (-45_000); keep April utilities (-15_000) pending.
    for tx_id in [
        march_tx.transaction_id,
        april_inc.transaction_id,
        april_groc.transaction_id,
    ] {
        let (status, cleared_val) = send_json(
            app,
            "PATCH",
            &format!("/api/v1/finance/transactions/{tx_id}/reconciliation"),
            Some(json!({ "status": "cleared" })),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        let cleared: Transaction = serde_json::from_value(cleared_val).expect("cleared tx");
        assert_eq!(cleared.reconciliation_status, ReconciliationStatus::Cleared);
        assert!(cleared.cleared_at.is_some());
        assert!(cleared.reconciled_at.is_none());
    }

    // Cleared balance = 100_000 + 20_000 + 150_000 - 45_000 = 225_000; pending net = -15_000; ending = 210_000
    let (status, report_cleared_val) = send_json(
        app,
        "GET",
        "/api/v1/finance/reports/monthly?month=2026-04",
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let report_cleared: MonthlyReport =
        serde_json::from_value(report_cleared_val).expect("report after clearing");
    let acct_after_clear = &report_cleared.by_account[0];
    assert_eq!(acct_after_clear.cleared_balance_cents, 225_000);
    assert_eq!(acct_after_clear.pending_net_cents, -15_000);
    assert_eq!(
        acct_after_clear.cleared_balance_cents + acct_after_clear.pending_net_cents,
        acct_after_clear.ending_balance_cents
    );
    assert_eq!(acct_after_clear.unreconciled_count, 4);

    // Reconcile with wrong statement_balance_cents -> 409 Conflict (entries remain cleared)
    let (status, _) = send_json(
        app,
        "POST",
        &format!(
            "/api/v1/finance/accounts/{}/reconciliations",
            account.account_id
        ),
        Some(json!({
            "statement_date": "2026-04-12",
            "statement_balance_cents": 224_999
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT);

    // Reconcile through 2026-04-12 with exact centavo balance 225_000 -> 201 Created
    let (status, rec_val) = send_json(
        app,
        "POST",
        &format!(
            "/api/v1/finance/accounts/{}/reconciliations",
            account.account_id
        ),
        Some(json!({
            "statement_date": "2026-04-12",
            "statement_balance_cents": 225_000
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    let rec: AccountReconciliation = serde_json::from_value(rec_val).expect("reconciliation");
    assert_eq!(rec.statement_balance_cents, 225_000);
    assert_eq!(rec.cleared_balance_cents, 225_000);
    assert_eq!(rec.reconciled_entries_count, 3);
    assert!(rec.reconciled_by.is_some());

    // Verify account reconciliation state and history list
    let (status, accounts_after_val) =
        send_json(app, "GET", "/api/v1/finance/accounts", None).await;
    assert_eq!(status, StatusCode::OK);
    let accounts_after: Vec<Account> =
        serde_json::from_value(accounts_after_val).expect("accounts after rec");
    assert_eq!(accounts_after[0].reconciled_balance_cents, 225_000);
    assert_eq!(
        accounts_after[0].last_reconciled_on,
        NaiveDate::from_ymd_opt(2026, 4, 12)
    );
    assert!(accounts_after[0].last_reconciled_at.is_some());

    let (status, recs_val) = send_json(
        app,
        "GET",
        &format!(
            "/api/v1/finance/accounts/{}/reconciliations",
            account.account_id
        ),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let recs: Vec<AccountReconciliation> = serde_json::from_value(recs_val).expect("recs list");
    assert_eq!(recs.len(), 1);
    assert_eq!(recs[0].reconciliation_id, rec.reconciliation_id);

    // Report now reflects reconciled_balance_cents = 225_000 and unreconciled_count = 1 (April utilities on 2026-04-15)
    let (status, report_rec_val) = send_json(
        app,
        "GET",
        "/api/v1/finance/reports/monthly?month=2026-04",
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let report_rec: MonthlyReport =
        serde_json::from_value(report_rec_val).expect("report after reconciliation");
    let acct_after_rec = &report_rec.by_account[0];
    assert_eq!(acct_after_rec.reconciled_balance_cents, 225_000);
    assert_eq!(acct_after_rec.cleared_balance_cents, 225_000);
    assert_eq!(acct_after_rec.pending_net_cents, -15_000);
    assert_eq!(acct_after_rec.ending_balance_cents, 210_000);
    assert_eq!(acct_after_rec.unreconciled_count, 1);

    // Immutable reconciled entry cannot be un-cleared (409)
    let (status, _) = send_json(
        app,
        "PATCH",
        &format!(
            "/api/v1/finance/transactions/{}/reconciliation",
            april_groc.transaction_id
        ),
        Some(json!({ "status": "pending" })),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT);

    // Re-reconciling on or before last_reconciled_on (2026-04-12) is rejected (409)
    let (status, _) = send_json(
        app,
        "POST",
        &format!(
            "/api/v1/finance/accounts/{}/reconciliations",
            account.account_id
        ),
        Some(json!({
            "statement_date": "2026-04-12",
            "statement_balance_cents": 225_000
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT);

    // Backdated entry on or before closed period 2026-04-12 is rejected (409)
    let (status, _) = send_json(
        app,
        "POST",
        "/api/v1/finance/transactions",
        Some(json!({
            "account_id": account.account_id,
            "category_id": groceries_cat.category_id,
            "amount_cents": 500,
            "occurred_on": "2026-04-12",
            "description": "backdated closed period"
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT);

    // Entry in open period (> 2026-04-12) succeeds and April utilities (2026-04-15) can be cleared
    let (status, _) = send_json(
        app,
        "PATCH",
        &format!(
            "/api/v1/finance/transactions/{}/reconciliation",
            april_util.transaction_id
        ),
        Some(json!({ "status": "cleared" })),
    )
    .await;
    assert_eq!(status, StatusCode::OK);

    let (status, _) = send_json(
        app,
        "POST",
        "/api/v1/finance/transactions",
        Some(json!({
            "account_id": account.account_id,
            "category_id": income_cat.category_id,
            "amount_cents": 5_000,
            "occurred_on": "2026-04-20",
            "description": "open period synthetic income"
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
}

async fn run_auth_rbac_and_revocation_assertions(
    app: &axum::Router,
    auth_store: &dyn AuthStore,
    prefix: &str,
) {
    let pw_hash = hash_password(SYN_TEST_PASSWORD).expect("hash synthetic password");
    let owner_name = format!("{prefix}-owner");
    let member_name = format!("{prefix}-member");
    let viewer_name = format!("{prefix}-viewer");

    let owner = auth_store
        .create_user(&owner_name, &pw_hash, Role::Owner)
        .await
        .expect("create owner");
    let member = auth_store
        .create_user(&member_name, &pw_hash, Role::Member)
        .await
        .expect("create member");
    let _viewer = auth_store
        .create_user(&viewer_name, &pw_hash, Role::Viewer)
        .await
        .expect("create viewer");

    // Seed a valid scoped client gallery token to verify it cannot access /api/v1/finance.
    let raw_gallery_token = format!("syn-gallery-tok-{}", Uuid::new_v4());
    let gallery_token_hash = hash_session_token(&raw_gallery_token);
    auth_store
        .create_gallery_token(
            "syn-gallery-finance-isolation",
            &gallery_token_hash,
            tenorio_zorya_backend::auth::models::GalleryTokenRole::Guest,
            Some("synthetic"),
            Utc::now() + Duration::hours(24),
            owner.user_id,
        )
        .await
        .expect("create gallery token");

    let login_user = |username: String| {
        let app_clone = app.clone();
        async move {
            let (st, headers, _) = send_raw(
                &app_clone,
                "POST",
                "/api/v1/auth/login",
                None,
                false,
                None,
                Some(json!({ "username": username, "password": SYN_TEST_PASSWORD }).to_string()),
            )
            .await;
            assert_eq!(st, StatusCode::OK, "login failed for {username}");
            cookie_pair_from_headers(&headers)
        }
    };

    let owner_cookie = login_user(owner_name).await;
    let member_cookie = login_user(member_name).await;
    let viewer_cookie = login_user(viewer_name).await;

    // Seed one account, category, and transaction as owner to exercise reconciliation paths.
    let (st, _, acct_val) = send_raw(
        app,
        "POST",
        "/api/v1/finance/accounts",
        Some(&owner_cookie),
        true,
        None,
        Some(json!({ "name": "Auth RBAC Account", "account_type": "checking" }).to_string()),
    )
    .await;
    assert_eq!(st, StatusCode::CREATED);
    let acct_id = acct_val["account_id"].as_str().expect("account_id");

    let (st, _, cat_val) = send_raw(
        app,
        "POST",
        "/api/v1/finance/categories",
        Some(&owner_cookie),
        true,
        None,
        Some(json!({ "name": "Auth RBAC Expense", "kind": "expense" }).to_string()),
    )
    .await;
    assert_eq!(st, StatusCode::CREATED);
    let cat_id = cat_val["category_id"].as_str().expect("category_id");

    let (st, _, tx_val) = send_raw(
        app,
        "POST",
        "/api/v1/finance/transactions",
        Some(&member_cookie),
        true,
        None,
        Some(
            json!({
                "account_id": acct_id,
                "category_id": cat_id,
                "amount_cents": 2_500,
                "occurred_on": "2026-04-10"
            })
            .to_string(),
        ),
    )
    .await;
    assert_eq!(st, StatusCode::CREATED);
    let tx_id = tx_val["transaction_id"].as_str().expect("tx_id");

    // 1. Unauthenticated requests -> 401 on every protected finance route.
    let recon_tx_path = format!("/api/v1/finance/transactions/{tx_id}/reconciliation");
    let recon_acct_path = format!("/api/v1/finance/accounts/{acct_id}/reconciliations");
    for (method, path) in [
        ("GET", "/api/v1/finance/accounts"),
        ("POST", "/api/v1/finance/accounts"),
        ("GET", "/api/v1/finance/categories"),
        ("POST", "/api/v1/finance/categories"),
        ("GET", "/api/v1/finance/transactions"),
        ("POST", "/api/v1/finance/transactions"),
        ("GET", "/api/v1/finance/budgets?month=2026-04"),
        ("POST", "/api/v1/finance/budgets"),
        ("GET", "/api/v1/finance/reports/monthly?month=2026-04"),
        ("PATCH", recon_tx_path.as_str()),
        ("POST", recon_acct_path.as_str()),
        ("GET", recon_acct_path.as_str()),
        ("POST", "/api/v1/finance/ai/suggestions"),
    ] {
        let (st, _, _) = send_raw(app, method, path, None, true, None, None).await;
        assert_eq!(
            st,
            StatusCode::UNAUTHORIZED,
            "expected 401 unauthenticated for {method} {path}"
        );
    }

    // 2. Scoped gallery token must be rejected with 401 on protected finance routes.
    let (st, _, _) = send_raw(
        app,
        "GET",
        "/api/v1/finance/accounts",
        None,
        false,
        Some(&raw_gallery_token),
        None,
    )
    .await;
    assert_eq!(st, StatusCode::UNAUTHORIZED);

    // 3. Missing CSRF header (X-Requested-With) on finance writes -> 403 Forbidden.
    for (method, path, body) in [
        (
            "POST",
            "/api/v1/finance/accounts",
            json!({ "name": "No CSRF", "account_type": "cash" }),
        ),
        (
            "PUT",
            "/api/v1/finance/budgets",
            json!({ "month": "2026-04", "category_id": cat_id, "limit_cents": 10_000 }),
        ),
        (
            "PATCH",
            recon_tx_path.as_str(),
            json!({ "status": "cleared" }),
        ),
    ] {
        let (st, _, _) = send_raw(
            app,
            method,
            path,
            Some(&owner_cookie),
            false,
            None,
            Some(body.to_string()),
        )
        .await;
        assert_eq!(
            st,
            StatusCode::FORBIDDEN,
            "expected 403 missing CSRF for {method} {path}"
        );
    }

    // 4. Viewer role: 200 on all finance reads, 403 on all finance writes.
    for path in [
        "/api/v1/finance/accounts",
        "/api/v1/finance/categories",
        "/api/v1/finance/transactions",
        "/api/v1/finance/budgets?month=2026-04",
        "/api/v1/finance/reports/monthly?month=2026-04",
        recon_acct_path.as_str(),
    ] {
        let (st, _, _) = send_raw(app, "GET", path, Some(&viewer_cookie), false, None, None).await;
        assert_eq!(st, StatusCode::OK, "expected viewer 200 on GET {path}");
    }

    for (method, path, body) in [
        (
            "POST",
            "/api/v1/finance/accounts",
            json!({ "name": "Viewer Denied", "account_type": "cash" }),
        ),
        (
            "POST",
            "/api/v1/finance/categories",
            json!({ "name": "Viewer Denied", "kind": "expense" }),
        ),
        (
            "POST",
            "/api/v1/finance/transactions",
            json!({
                "account_id": acct_id,
                "category_id": cat_id,
                "amount_cents": 500,
                "occurred_on": "2026-04-11"
            }),
        ),
        (
            "POST",
            "/api/v1/finance/budgets",
            json!({ "month": "2026-04", "category_id": cat_id, "limit_cents": 5_000 }),
        ),
        (
            "PUT",
            "/api/v1/finance/budgets",
            json!({ "month": "2026-04", "category_id": cat_id, "limit_cents": 5_000 }),
        ),
        (
            "PATCH",
            recon_tx_path.as_str(),
            json!({ "status": "cleared" }),
        ),
        (
            "POST",
            recon_acct_path.as_str(),
            json!({ "statement_date": "2026-04-12", "statement_balance_cents": 0 }),
        ),
        (
            "POST",
            "/api/v1/finance/ai/suggestions",
            json!({ "month": "2026-04" }),
        ),
    ] {
        let (st, _, _) = send_raw(
            app,
            method,
            path,
            Some(&viewer_cookie),
            true,
            None,
            Some(body.to_string()),
        )
        .await;
        assert_eq!(
            st,
            StatusCode::FORBIDDEN,
            "expected viewer 403 on {method} {path}"
        );
    }

    // 5. Session revocation via logout immediately blocks finance reads and writes (401).
    let (st, _, _) = send_raw(
        app,
        "POST",
        "/api/v1/auth/logout",
        Some(&member_cookie),
        true,
        None,
        None,
    )
    .await;
    assert_eq!(st, StatusCode::OK);

    let (st, _, _) = send_raw(
        app,
        "GET",
        "/api/v1/finance/accounts",
        Some(&member_cookie),
        false,
        None,
        None,
    )
    .await;
    assert_eq!(st, StatusCode::UNAUTHORIZED);

    let (st, _, _) = send_raw(
        app,
        "POST",
        "/api/v1/finance/transactions",
        Some(&member_cookie),
        true,
        None,
        Some(
            json!({
                "account_id": acct_id,
                "category_id": cat_id,
                "amount_cents": 100,
                "occurred_on": "2026-04-12"
            })
            .to_string(),
        ),
    )
    .await;
    assert_eq!(st, StatusCode::UNAUTHORIZED);

    // 6. Session revocation via deactivate_user immediately blocks replayed session cookie (401).
    let fresh_member_cookie = login_user(format!("{prefix}-member")).await;
    let (st, _, _) = send_raw(
        app,
        "GET",
        "/api/v1/finance/accounts",
        Some(&fresh_member_cookie),
        false,
        None,
        None,
    )
    .await;
    assert_eq!(st, StatusCode::OK);

    let (st, _, _) = send_raw(
        app,
        "POST",
        &format!("/api/v1/users/{}/deactivate", member.user_id),
        Some(&owner_cookie),
        true,
        None,
        None,
    )
    .await;
    assert_eq!(st, StatusCode::OK);

    let (st, _, _) = send_raw(
        app,
        "GET",
        "/api/v1/finance/accounts",
        Some(&fresh_member_cookie),
        false,
        None,
        None,
    )
    .await;
    assert_eq!(st, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn in_memory_hedla_finance_flow() {
    let app = build_finance_app(
        Arc::new(InMemoryFinanceStore::new()),
        test_auth_store().await,
        Arc::new(LocalDeterministicProvider),
        false,
    );
    run_hedla_finance_assertions(&app).await;
}

#[tokio::test]
async fn hedla_finance_auth_rbac_and_session_revocation() {
    let auth = Arc::new(InMemoryAuthStore::new());
    let app = build_finance_app(
        Arc::new(InMemoryFinanceStore::new()),
        auth.clone(),
        Arc::new(LocalDeterministicProvider),
        false,
    );
    run_auth_rbac_and_revocation_assertions(&app, auth.as_ref(), "syn-mem-fin").await;
}

#[tokio::test]
async fn hedla_preview_isolation_integer_cents_validation_and_report_update() {
    let app = build_finance_app(
        Arc::new(InMemoryFinanceStore::new()),
        test_auth_store().await,
        Arc::new(LocalDeterministicProvider),
        false,
    );

    // Seed a real/private account into protected /api/v1/finance to prove strict physical isolation.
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

    // Confirm all backend provider gates default to false.
    let pb_cfg = PublicBookingConfig::default();
    assert!(!pb_cfg.booking_public_enabled);
    assert!(!pb_cfg.autentique_enabled);
    assert!(!pb_cfg.infinitepay_enabled);
    assert!(!pb_cfg.google_calendar_enabled);
    assert!(!pb_cfg.expiration_sweep_enabled);
    assert!(!pb_cfg.delivery_email_enabled);

    // Both /api/hedla/overview and /api/hedla/preview return isolated synthetic-only responses with no-store headers.
    for preview_path in ["/api/hedla/overview", "/api/hedla/preview"] {
        let (st, headers, overview) =
            send_raw(&app, "GET", preview_path, None, false, None, None).await;
        assert_eq!(st, StatusCode::OK);
        assert_eq!(
            headers
                .get(header::CACHE_CONTROL)
                .and_then(|v| v.to_str().ok()),
            Some("no-store")
        );
        assert_eq!(
            headers.get("x-hedla-preview").and_then(|v| v.to_str().ok()),
            Some("synthetic-only")
        );
        assert_eq!(overview["test_only"], true);
        assert_eq!(overview["gates_off"], true);
        assert!(
            !overview.to_string().contains("PRIVATE_DO_NOT_LEAK"),
            "preview route {preview_path} must never leak real /api/v1/finance records"
        );
    }

    let (_, _, overview) =
        send_raw(&app, "GET", "/api/hedla/overview", None, false, None, None).await;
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

    // Reject zero, negative, MAX+1, and i64::MAX amounts (400).
    for bad_amount in [0, -500, MAX_TRANSACTION_AMOUNT_CENTS + 1, i64::MAX] {
        let (st, _, _) = send_raw(
            &app,
            "POST",
            "/api/hedla/transactions",
            None,
            false,
            None,
            Some(
                json!({
                    "account_id": account_id,
                    "category_id": equip_cat_id,
                    "amount_cents": bad_amount,
                    "occurred_on": tx_date,
                    "description": "invalid amount"
                })
                .to_string(),
            ),
        )
        .await;
        assert_eq!(st, StatusCode::BAD_REQUEST);
    }

    // Reject float JSON amount (422) and unknown/PII fields (422).
    let (st, _, _) = send_raw(
        &app,
        "POST",
        "/api/hedla/transactions",
        None,
        false,
        None,
        Some(format!(
            r#"{{"account_id":"{account_id}","category_id":"{equip_cat_id}","amount_cents":12.34,"occurred_on":"{tx_date}"}}"#
        )),
    )
    .await;
    assert_eq!(st, StatusCode::UNPROCESSABLE_ENTITY);

    let (st, _, _) = send_raw(
        &app,
        "POST",
        "/api/hedla/transactions",
        None,
        false,
        None,
        Some(
            json!({
                "account_id": account_id,
                "category_id": equip_cat_id,
                "amount_cents": 1_000,
                "occurred_on": tx_date,
                "cpf": "00000000000"
            })
            .to_string(),
        ),
    )
    .await;
    assert_eq!(st, StatusCode::UNPROCESSABLE_ENTITY);

    // Reject synthetic PII patterns inside preview description (400).
    for bad_desc in ["cliente@exemplo.com", "CPF 123.456.789-01"] {
        let (st, _, _) = send_raw(
            &app,
            "POST",
            "/api/hedla/transactions",
            None,
            false,
            None,
            Some(
                json!({
                    "account_id": account_id,
                    "category_id": equip_cat_id,
                    "amount_cents": 1_000,
                    "occurred_on": tx_date,
                    "description": bad_desc
                })
                .to_string(),
            ),
        )
        .await;
        assert_eq!(st, StatusCode::BAD_REQUEST);
    }

    // Reject nonexistent reference (404).
    let (st, _, _) = send_raw(
        &app,
        "POST",
        "/api/hedla/transactions",
        None,
        false,
        None,
        Some(
            json!({
                "account_id": Uuid::new_v4(),
                "category_id": equip_cat_id,
                "amount_cents": 1_000,
                "occurred_on": tx_date,
                "description": "missing account"
            })
            .to_string(),
        ),
    )
    .await;
    assert_eq!(st, StatusCode::NOT_FOUND);

    // Add valid synthetic expense (100_000 cents = R$ 1.000,00) into Equipamentos (budget 120_000, spent 45_000).
    let (st, headers, created) = send_raw(
        &app,
        "POST",
        "/api/hedla/transactions",
        None,
        false,
        None,
        Some(
            json!({
                "account_id": account_id,
                "category_id": equip_cat_id,
                "amount_cents": 100_000,
                "occurred_on": tx_date,
                "description": "PREVIEW_ONLY_MARKER"
            })
            .to_string(),
        ),
    )
    .await;
    assert_eq!(st, StatusCode::CREATED);
    assert_eq!(
        headers
            .get(header::CACHE_CONTROL)
            .and_then(|v| v.to_str().ok()),
        Some("no-store")
    );
    assert_eq!(created["test_only"], true);
    assert_eq!(created["gates_off"], true);
    assert_eq!(created["transaction"]["amount_cents"], 100_000);

    // Verify preview recalculation and confirm preview writes NEVER leak into protected /api/v1/finance.
    let (st, _, after) =
        send_raw(&app, "GET", "/api/hedla/overview", None, false, None, None).await;
    assert_eq!(st, StatusCode::OK);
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

    let (st, protected_txs) = send_json(&app, "GET", "/api/v1/finance/transactions", None).await;
    assert_eq!(st, StatusCode::OK);
    assert!(
        !protected_txs.to_string().contains("PREVIEW_ONLY_MARKER"),
        "preview writes must never leak into protected /api/v1/finance store"
    );
}

#[tokio::test]
async fn hedla_finance_ai_suggestions_gate_and_pluggability() {
    let disabled_app = build_finance_app(
        Arc::new(InMemoryFinanceStore::new()),
        test_auth_store().await,
        Arc::new(LocalDeterministicProvider),
        false,
    );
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

    let local_app = build_finance_app(
        Arc::new(InMemoryFinanceStore::new()),
        test_auth_store().await,
        Arc::new(LocalDeterministicProvider),
        true,
    );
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

    let custom_app = build_finance_app(
        Arc::new(InMemoryFinanceStore::new()),
        test_auth_store().await,
        Arc::new(MockFinanceAiProvider),
        true,
    );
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
    gallery_store
        .upsert_gallery(UpsertGalleryRequest {
            gallery_id: "syn-gallery-finance-isolation".to_string(),
            title: "Synthetic Gallery Isolation Fixture".to_string(),
            package_limit: 5,
            items: vec![GalleryItem {
                item_id: "syn-01".to_string(),
                filename: "syn-01.webp".to_string(),
                label: Some("Synthetic 01".to_string()),
            }],
        })
        .await
        .expect("seed synthetic gallery fixture");

    sqlx::query(
        "TRUNCATE TABLE finance_transactions, finance_account_reconciliations, finance_monthly_budgets, finance_categories, finance_accounts",
    )
    .execute(&pool)
    .await
    .expect("truncate finance tables");

    let pg_finance = Arc::new(PgFinanceStore::new(pool.clone()));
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
        finance: pg_finance.clone(),
        inbound: Arc::new(tenorio_zorya_backend::inbound::store::InMemoryInboundStore::new()),
        study: Arc::new(InMemoryStudyStore::new()),
        whatsapp: Arc::new(
            tenorio_zorya_backend::whatsapp::routes::WhatsAppGateway::default_mock(),
        ),
        mailflow: Arc::new(
            tenorio_zorya_backend::mailflow::routes::MailflowService::default_mock(),
        ),
        ai: Arc::new(LocalDeterministicProvider),
        auth: test_auth_store().await,
        auth_config: AuthConfig::default(),
        login_limiter: LoginRateLimiter::new(),
        ai_enabled: false,
    });
    run_hedla_finance_assertions(&app).await;

    // Verify PostgreSQL-backed AuthStore RBAC + session revocation with PgFinanceStore.
    let pg_auth = Arc::new(PgAuthStore::new(pool.clone()));
    let pg_auth_app = build_finance_app(
        pg_finance.clone(),
        pg_auth.clone(),
        Arc::new(LocalDeterministicProvider),
        false,
    );
    let prefix = format!("syn-pg-fin-{}", &Uuid::new_v4().simple().to_string()[..8]);
    run_auth_rbac_and_revocation_assertions(&pg_auth_app, pg_auth.as_ref(), &prefix).await;

    // Direct PostgreSQL constraint assertions (migration 0013 hardening).
    // 1. Blank and control-character account names rejected.
    assert!(sqlx::query(
        "INSERT INTO finance_accounts (account_id, name, account_type, currency, initial_balance_cents) VALUES ($1, '   ', 'cash', 'BRL', 0)"
    )
    .bind(Uuid::new_v4())
    .execute(&pool)
    .await
    .is_err());

    assert!(sqlx::query(
        "INSERT INTO finance_accounts (account_id, name, account_type, currency, initial_balance_cents) VALUES ($1, E'Bad\\nName', 'cash', 'BRL', 0)"
    )
    .bind(Uuid::new_v4())
    .execute(&pool)
    .await
    .is_err());

    // 2. Lowercase currency rejected.
    assert!(sqlx::query(
        "INSERT INTO finance_accounts (account_id, name, account_type, currency, initial_balance_cents) VALUES ($1, 'Lower Currency', 'cash', 'brl', 0)"
    )
    .bind(Uuid::new_v4())
    .execute(&pool)
    .await
    .is_err());

    // 3. Out-of-bounds initial balance rejected.
    assert!(sqlx::query(
        "INSERT INTO finance_accounts (account_id, name, account_type, currency, initial_balance_cents) VALUES ($1, 'Overflow Balance', 'cash', 'BRL', $2)"
    )
    .bind(Uuid::new_v4())
    .bind(MAX_TRANSACTION_AMOUNT_CENTS + 1)
    .execute(&pool)
    .await
    .is_err());

    // 4. Contradictory account reconciliation state rejected (last_reconciled_on IS NULL with non-zero reconciled_balance_cents).
    assert!(sqlx::query(
        "INSERT INTO finance_accounts (account_id, name, account_type, currency, initial_balance_cents, reconciled_balance_cents, last_reconciled_on, last_reconciled_at) VALUES ($1, 'Bad Recon State', 'cash', 'BRL', 0, 500, NULL, NULL)"
    )
    .bind(Uuid::new_v4())
    .execute(&pool)
    .await
    .is_err());

    // Fetch existing synthetic account & categories for FK constraint checks.
    let valid_acct_id: Uuid = sqlx::query_scalar("SELECT account_id FROM finance_accounts LIMIT 1")
        .fetch_one(&pool)
        .await
        .expect("existing account");
    let income_cat_id: Uuid = sqlx::query_scalar(
        "SELECT category_id FROM finance_categories WHERE kind = 'income' LIMIT 1",
    )
    .fetch_one(&pool)
    .await
    .expect("existing income category");
    let expense_cat_id: Uuid = sqlx::query_scalar(
        "SELECT category_id FROM finance_categories WHERE kind = 'expense' LIMIT 1",
    )
    .fetch_one(&pool)
    .await
    .expect("existing expense category");

    // 5. Out-of-bounds entry amount rejected.
    assert!(sqlx::query(
        "INSERT INTO finance_transactions (transaction_id, account_id, category_id, entry_kind, amount_cents, occurred_on, description) VALUES ($1, $2, $3, 'expense', $4, '2026-05-01', 'overflow')"
    )
    .bind(Uuid::new_v4())
    .bind(valid_acct_id)
    .bind(expense_cat_id)
    .bind(MAX_TRANSACTION_AMOUNT_CENTS + 1)
    .execute(&pool)
    .await
    .is_err());

    // 6. Mismatched (category_id, entry_kind) composite FK rejected.
    assert!(sqlx::query(
        "INSERT INTO finance_transactions (transaction_id, account_id, category_id, entry_kind, amount_cents, occurred_on, description) VALUES ($1, $2, $3, 'income', 1000, '2026-05-01', 'wrong kind')"
    )
    .bind(Uuid::new_v4())
    .bind(valid_acct_id)
    .bind(expense_cat_id)
    .execute(&pool)
    .await
    .is_err());

    // 7. Mutating finance_categories.kind when transactions exist rejected by ON UPDATE RESTRICT composite FK.
    assert!(
        sqlx::query("UPDATE finance_categories SET kind = 'income' WHERE category_id = $1")
            .bind(expense_cat_id)
            .execute(&pool)
            .await
            .is_err()
    );

    // 8. Contradictory entry reconciliation timestamps/FKs rejected.
    assert!(sqlx::query(
        "INSERT INTO finance_transactions (transaction_id, account_id, category_id, entry_kind, amount_cents, occurred_on, description, reconciliation_status, cleared_at) VALUES ($1, $2, $3, 'expense', 1000, '2026-05-02', 'cleared no ts', 'cleared', NULL)"
    )
    .bind(Uuid::new_v4())
    .bind(valid_acct_id)
    .bind(expense_cat_id)
    .execute(&pool)
    .await
    .is_err());

    assert!(sqlx::query(
        "INSERT INTO finance_transactions (transaction_id, account_id, category_id, entry_kind, amount_cents, occurred_on, description, reconciliation_status, cleared_at, reconciled_at, reconciliation_id) VALUES ($1, $2, $3, 'expense', 1000, '2026-05-02', 'reconciled no fk', 'reconciled', NOW(), NOW(), NULL)"
    )
    .bind(Uuid::new_v4())
    .bind(valid_acct_id)
    .bind(expense_cat_id)
    .execute(&pool)
    .await
    .is_err());

    // 9. Non-zero discrepancy in finance_account_reconciliations rejected.
    assert!(sqlx::query(
        "INSERT INTO finance_account_reconciliations (reconciliation_id, account_id, statement_date, statement_balance_cents, cleared_balance_cents, reconciled_entries_count) VALUES ($1, $2, '2026-05-31', 1000, 999, 0)"
    )
    .bind(Uuid::new_v4())
    .bind(valid_acct_id)
    .execute(&pool)
    .await
    .is_err());

    // 10. Income category in finance_monthly_budgets rejected by composite FK + expense-only CHECK.
    assert!(sqlx::query(
        "INSERT INTO finance_monthly_budgets (budget_id, month, category_id, category_kind, limit_cents) VALUES ($1, '2026-05', $2, 'expense', 5000)"
    )
    .bind(Uuid::new_v4())
    .bind(income_cat_id)
    .execute(&pool)
    .await
    .is_err());
}
