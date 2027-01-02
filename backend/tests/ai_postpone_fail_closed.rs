/*
[PT-BR]: Testes sintéticos garantindo que IA e Postpone permaneçam desligados por padrão e em falha fechada (fail-closed) sem rede.
[EN-GB]: Synthetic tests guaranteeing AI and Postpone remain disabled by default and fail-closed without network traffic.
[AI-CTX]:
@llm-context: Fail-closed offline integration tests for AI and Postpone at backend/tests/ai_postpone_fail_closed.rs (issue #179).
@llm-invariant: Zero real network calls, zero real credentials, and all flags remain false by default.
@llm-security: Verifies disabled defaults, missing-config/credential rejections, spy-guarded provider non-invocation, and token non-leakage.
*/

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

use async_trait::async_trait;
use axum::body::Body;
use axum::http::{Request, StatusCode};
use http_body_util::BodyExt;
use serde_json::{json, Value};
use tower::ServiceExt;

use tenorio_zorya_backend::ai::local_noop::LocalDeterministicProvider;
use tenorio_zorya_backend::ai::{
    ai_enabled_from_env, build_provider_from_env, AiError, AiProvider, AiRequest, AiResponse,
    SecretValue,
};
use tenorio_zorya_backend::auth::models::{AuthConfig, Role};
use tenorio_zorya_backend::auth::password::hash_session_token;
use tenorio_zorya_backend::auth::store::{AuthStore, InMemoryAuthStore};
use tenorio_zorya_backend::booking::store::InMemoryBookingStore;
use tenorio_zorya_backend::catalog::models::CatalogConfig;
use tenorio_zorya_backend::catalog::store::InMemoryCatalogStore;
use tenorio_zorya_backend::finance::store::InMemoryFinanceStore;
use tenorio_zorya_backend::inbound::store::InMemoryInboundStore;
use tenorio_zorya_backend::jobs::store::InMemoryJobStore;
use tenorio_zorya_backend::public_booking::service::PublicBookingService;
use tenorio_zorya_backend::routes::{build_router, AppState};
use tenorio_zorya_backend::store::InMemoryGalleryStore;
use tenorio_zorya_backend::study::store::InMemoryStudyStore;
use tenorio_zorya_backend::whatsapp::routes::WhatsAppGateway;

static ENV_LOCK: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

const TEST_SESSION_TOKEN: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";

struct SpyProvider {
    calls: Arc<AtomicUsize>,
}

#[async_trait]
impl AiProvider for SpyProvider {
    fn name(&self) -> &str {
        "spy-local"
    }

    async fn complete(&self, _req: AiRequest) -> Result<AiResponse, AiError> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        Ok(AiResponse {
            provider: self.name().to_string(),
            model: "spy-v1".to_string(),
            output: "should-never-be-called".to_string(),
        })
    }
}

async fn test_auth_store(role: Role) -> Arc<dyn AuthStore> {
    let store = InMemoryAuthStore::new();
    let user = store
        .create_user(
            "syn-fail-closed-member",
            "$argon2id$v=19$m=19456,t=2,p=1$YWFhYWFhYWFhYWFhYWFhYQ$AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA",
            role,
        )
        .await
        .expect("seed synthetic test user");
    let token_hash = hash_session_token(TEST_SESSION_TOKEN);
    let expires_at = chrono::Utc::now() + chrono::Duration::hours(1);
    store
        .create_session(user.user_id, &token_hash, expires_at)
        .await
        .expect("seed synthetic test session");
    Arc::new(store)
}

async fn build_app(ai: Arc<dyn AiProvider>, ai_enabled: bool, role: Role) -> axum::Router {
    build_router(AppState {
        store: Arc::new(InMemoryGalleryStore::new()),
        booking: Arc::new(InMemoryBookingStore::new()),
        public_booking: Arc::new(PublicBookingService::default_disabled()),
        catalog: Arc::new(InMemoryCatalogStore::new()),
        catalog_config: CatalogConfig::default(),
        jobs: Arc::new(InMemoryJobStore::new()),
        finance: Arc::new(InMemoryFinanceStore::new()),
        inbound: Arc::new(InMemoryInboundStore::new()),
        study: Arc::new(InMemoryStudyStore::new()),
        whatsapp: Arc::new(WhatsAppGateway::default_mock()),
        ai,
        auth: test_auth_store(role).await,
        auth_config: AuthConfig::default(),
        login_limiter: tenorio_zorya_backend::auth::middleware::LoginRateLimiter::new(),
        ai_enabled,
    })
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
        .header("x-requested-with", "tenorio-test")
        .header("origin", "https://tenorio.fot.br")
        .header("sec-fetch-site", "same-origin");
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

fn clear_ai_env() {
    for key in [
        "AI_ASSIST_ENABLED",
        "AI_PROVIDER",
        "AI_BASE_URL",
        "AI_MODEL",
        "AI_API_KEY_ENV",
        "AI_VAULT_FILE",
        "AI_VAULT_KEY",
    ] {
        std::env::remove_var(key);
    }
}

fn clear_postpone_env() {
    for key in [
        "POSTPONE_ENABLED",
        "POSTPONE_AUTO_PUBLISH",
        "POSTPONE_API_URL",
        "POSTPONE_API_TOKEN",
    ] {
        std::env::remove_var(key);
    }
}

#[test]
fn ai_flag_defaults_off_and_rejects_non_true_values() {
    let _guard = ENV_LOCK.blocking_lock();
    clear_ai_env();
    assert!(!ai_enabled_from_env());

    for raw in ["", "false", "0", "no", "yes", "on", "enabled", "invalid"] {
        std::env::set_var("AI_ASSIST_ENABLED", raw);
        assert!(
            !ai_enabled_from_env(),
            "AI_ASSIST_ENABLED={raw:?} must stay false"
        );
    }
    clear_ai_env();
}

#[tokio::test]
async fn ai_route_fails_closed_without_invoking_provider_when_disabled() {
    let calls = Arc::new(AtomicUsize::new(0));
    let app = build_app(
        Arc::new(SpyProvider {
            calls: calls.clone(),
        }),
        false,
        Role::Member,
    )
    .await;

    let (health_status, health) = send_json(&app, "GET", "/health", None).await;
    assert_eq!(health_status, StatusCode::OK);
    assert_eq!(health["ai_enabled"], false);

    let (status, body) = send_json(
        &app,
        "POST",
        "/api/v1/ai/assist",
        Some(json!({ "prompt": "synthetic fail-closed check" })),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert!(body["error"]
        .as_str()
        .unwrap_or_default()
        .contains("disabled"));
    assert_eq!(calls.load(Ordering::SeqCst), 0);
}

#[test]
fn ai_provider_builder_defaults_local_and_fails_closed_on_missing_config() {
    let _guard = ENV_LOCK.blocking_lock();
    clear_ai_env();

    // Unset AI_PROVIDER defaults to offline local provider.
    let provider = build_provider_from_env().expect("default local provider");
    assert_eq!(provider.name(), "local");

    // Unsupported provider fails closed.
    std::env::set_var("AI_PROVIDER", "unsupported-cloud");
    assert!(matches!(build_provider_from_env(), Err(AiError::Config(_))));

    // openai-compatible missing AI_BASE_URL fails closed.
    clear_ai_env();
    std::env::set_var("AI_PROVIDER", "openai-compatible");
    assert!(matches!(build_provider_from_env(), Err(AiError::Config(_))));

    // openai-compatible missing AI_MODEL fails closed.
    std::env::set_var("AI_BASE_URL", "http://127.0.0.1:1/v1");
    assert!(matches!(build_provider_from_env(), Err(AiError::Config(_))));

    // openai-compatible with missing env credential fails closed.
    std::env::set_var("AI_MODEL", "synthetic-local-model");
    std::env::set_var("AI_API_KEY_ENV", "TENORIO_MISSING_SYNTHETIC_KEY");
    std::env::remove_var("TENORIO_MISSING_SYNTHETIC_KEY");
    assert!(matches!(
        build_provider_from_env(),
        Err(AiError::MissingEnvVar(_))
    ));

    // openai-compatible with missing vault file fails closed.
    std::env::remove_var("AI_API_KEY_ENV");
    let missing_vault = std::env::temp_dir().join("tenorio_nonexistent_ai_vault_179.env");
    let _ = std::fs::remove_file(&missing_vault);
    std::env::set_var("AI_VAULT_FILE", &missing_vault);
    std::env::set_var("AI_VAULT_KEY", "SYN_AI_KEY");
    assert!(matches!(
        build_provider_from_env(),
        Err(AiError::VaultRead(_))
    ));

    // openai-compatible with vault file missing requested key fails closed.
    let fixture_vault = std::env::temp_dir().join("tenorio_fixture_ai_vault_179.env");
    std::fs::write(&fixture_vault, "OTHER_KEY=synthetic-only\n").expect("write fixture vault");
    std::env::set_var("AI_VAULT_FILE", &fixture_vault);
    assert!(matches!(
        build_provider_from_env(),
        Err(AiError::MissingVaultKey(_))
    ));
    let _ = std::fs::remove_file(&fixture_vault);

    // SecretValue redacts in Debug output.
    assert_eq!(
        format!("{:?}", SecretValue::new("synthetic-secret-value")),
        "[REDACTED]"
    );

    clear_ai_env();
}

#[tokio::test]
async fn postpone_draft_proxy_defaults_off_and_fails_closed_offline() {
    let _guard = ENV_LOCK.lock().await;
    clear_postpone_env();

    // Non-owner callers fail closed at auth middleware with 403.
    let member_app = build_app(Arc::new(LocalDeterministicProvider), false, Role::Member).await;
    let (member_status, _) = send_json(
        &member_app,
        "POST",
        "/api/v1/postpone/draft",
        Some(json!({ "account": "@tenorio.fot.br", "text": "synthetic draft" })),
    )
    .await;
    assert_eq!(member_status, StatusCode::FORBIDDEN);

    let app = build_app(Arc::new(LocalDeterministicProvider), false, Role::Owner).await;

    // Unsupported account fails closed with 400.
    let (bad_status, _) = send_json(
        &app,
        "POST",
        "/api/v1/postpone/draft",
        Some(json!({ "account": "@unauthorized", "text": "synthetic draft" })),
    )
    .await;
    assert_eq!(bad_status, StatusCode::BAD_REQUEST);

    // Default (unset env vars) stays disabled and falls back to manual queue.
    let (status, body) = send_json(
        &app,
        "POST",
        "/api/v1/postpone/draft",
        Some(json!({ "account": "@tenorio.fot.br", "text": "synthetic draft" })),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["publish_mode"], "MANUAL_ASSISTED_QUEUE");
    assert_eq!(body["auto_publish"], false);
    assert_eq!(body["proxy_enabled"], false);
    assert_eq!(body["fallback"], true);
    assert_eq!(body["reason"], "postpone_disabled_by_default");

    // Enabled flag without real token stays fail-closed in manual queue.
    std::env::set_var("POSTPONE_ENABLED", "true");
    std::env::set_var("POSTPONE_API_TOKEN", "REPLACE_WITH_POSTPONE_API_TOKEN");
    let (status, body) = send_json(
        &app,
        "POST",
        "/api/v1/postpone/draft",
        Some(json!({ "account": "@tenorio.fot.br", "text": "synthetic draft" })),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["publish_mode"], "MANUAL_ASSISTED_QUEUE");
    assert_eq!(body["auto_publish"], false);
    assert_eq!(body["proxy_enabled"], false);
    assert_eq!(body["fallback"], true);
    assert_eq!(body["reason"], "postpone_token_not_configured");

    // Enabled flag with synthetic token still stays stub-only with zero network egress and no leak.
    let synthetic_token = "syn-local-postpone-token-179";
    std::env::set_var("POSTPONE_API_TOKEN", synthetic_token);
    let (status, body) = send_json(
        &app,
        "POST",
        "/api/v1/postpone/draft",
        Some(json!({ "account": "@tenorio.fot.br", "text": "synthetic draft" })),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["publish_mode"], "MANUAL_ASSISTED_QUEUE");
    assert_eq!(body["auto_publish"], false);
    assert_eq!(body["proxy_enabled"], false);
    assert_eq!(body["fallback"], true);
    assert_eq!(body["reason"], "postpone_manual_queue_stub_only");
    assert!(!body.to_string().contains(synthetic_token));

    clear_postpone_env();
}
