/*
[PT-BR]: Testes sintéticos de aceitação para o fluxo Zorya Photo (selections.json), PostgreSQL real e camada de IA agnóstica.
[EN-GB]: Synthetic acceptance tests for the Zorya Photo (selections.json) flow, live PostgreSQL, and provider-agnostic AI layer.
[AI-CTX]:
@llm-context: Integration test suite at backend/tests/acceptance.rs.
@llm-invariant: Uses strictly synthetic IDs and mock secrets; zero client photos, zero PII, zero real API keys.
@llm-workflow: Verifies gallery upload, selection submission, selections.json output, secret redaction, and PostgreSQL persistence.
*/

use std::sync::Arc;

use async_trait::async_trait;
use axum::body::Body;
use axum::http::{Request, StatusCode};
use http_body_util::BodyExt;
use serde_json::{json, Value};
use sqlx::postgres::PgPoolOptions;
use tower::ServiceExt;

use tenorio_zorya_backend::ai::local_noop::LocalDeterministicProvider;
use tenorio_zorya_backend::ai::{
    ai_enabled_from_env, resolve_secret, AiError, AiProvider, AiRequest, AiResponse, SecretSource,
    SecretValue,
};
use tenorio_zorya_backend::booking::store::InMemoryBookingStore;
use tenorio_zorya_backend::finance::postgres::PgFinanceStore;
use tenorio_zorya_backend::finance::store::InMemoryFinanceStore;
use tenorio_zorya_backend::jobs::store::InMemoryJobStore;
use tenorio_zorya_backend::models::{GalleryMetadata, SelectionRecord, SelectionsDocument};
use tenorio_zorya_backend::routes::{build_router, AppState};
use tenorio_zorya_backend::store::postgres::PgGalleryStore;
use tenorio_zorya_backend::store::InMemoryGalleryStore;
use tenorio_zorya_backend::study::store::InMemoryStudyStore;

struct MockCustomProvider;

#[async_trait]
impl AiProvider for MockCustomProvider {
    fn name(&self) -> &str {
        "mock-custom"
    }

    async fn complete(&self, req: AiRequest) -> Result<AiResponse, AiError> {
        Ok(AiResponse {
            provider: self.name().to_string(),
            model: "synthetic-model".to_string(),
            output: format!("mocked:{}", req.prompt),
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

async fn run_zorya_flow_assertions(app: &axum::Router, gallery_id: &str) {
    let (status, health) = send_json(app, "GET", "/health", None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(health["status"], "ok");

    let (status, _) = send_json(app, "GET", &format!("/api/v1/galleries/{gallery_id}"), None).await;
    assert_eq!(status, StatusCode::NOT_FOUND);

    let (status, _) = send_json(
        app,
        "GET",
        &format!("/api/v1/galleries/{gallery_id}/selections.json"),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);

    let (status, created_gallery) = send_json(
        app,
        "POST",
        "/api/v1/galleries",
        Some(json!({
            "gallery_id": gallery_id,
            "title": "Synthetic Gallery",
            "package_limit": 2,
            "items": [
                { "item_id": "img-001", "filename": "IMG_0001.webp", "label": "frame-1" },
                { "item_id": "img-002", "filename": "IMG_0002.webp", "label": "frame-2" },
                { "item_id": "img-003", "filename": "IMG_0003.webp" }
            ]
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    let gallery: GalleryMetadata = serde_json::from_value(created_gallery).expect("gallery json");
    assert_eq!(gallery.gallery_id, gallery_id);
    assert_eq!(gallery.items.len(), 3);

    let (status, fetched_gallery_val) =
        send_json(app, "GET", &format!("/api/v1/galleries/{gallery_id}"), None).await;
    assert_eq!(status, StatusCode::OK);
    let fetched_gallery: GalleryMetadata =
        serde_json::from_value(fetched_gallery_val).expect("fetched gallery json");
    assert_eq!(fetched_gallery.gallery_id, gallery_id);
    assert_eq!(fetched_gallery.items.len(), 3);

    let (status, initial_doc_val) = send_json(
        app,
        "GET",
        &format!("/api/v1/galleries/{gallery_id}/selections.json"),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let initial_doc: SelectionsDocument =
        serde_json::from_value(initial_doc_val).expect("initial selections.json");
    assert_eq!(initial_doc.schema_version, "1.0");
    assert!(initial_doc.latest_selection.is_none());
    assert!(initial_doc.history.is_empty());

    let (status, invalid_err) = send_json(
        app,
        "POST",
        &format!("/api/v1/galleries/{gallery_id}/selections"),
        Some(json!({
            "client_ref": "synthetic-client-01",
            "selected_ids": ["img-001", "img-999"]
        })),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert!(invalid_err["error"]
        .as_str()
        .unwrap_or_default()
        .contains("unknown item_id"));

    let (status, selection_val) = send_json(
        app,
        "POST",
        &format!("/api/v1/galleries/{gallery_id}/selections"),
        Some(json!({
            "client_ref": "synthetic-client-01",
            "selected_ids": ["img-001", "img-002", "img-001", "img-003"],
            "notes": "synthetic note"
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    let record: SelectionRecord = serde_json::from_value(selection_val).expect("selection record");
    assert_eq!(record.selected_ids, vec!["img-001", "img-002", "img-003"]);
    assert_eq!(record.selected_count, 3);
    assert_eq!(record.extra_count, 1);

    let (status, doc_val) = send_json(
        app,
        "GET",
        &format!("/api/v1/galleries/{gallery_id}/selections.json"),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let doc: SelectionsDocument = serde_json::from_value(doc_val).expect("selections.json");
    assert_eq!(doc.history.len(), 1);
    assert_eq!(
        doc.latest_selection
            .as_ref()
            .expect("latest selection")
            .selection_id,
        record.selection_id
    );
}

#[tokio::test]
async fn in_memory_zorya_selections_flow() {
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
        auth_config: tenorio_zorya_backend::auth::models::AuthConfig::default(),
        login_limiter: tenorio_zorya_backend::auth::middleware::LoginRateLimiter::new(),
        ai_enabled: false,
    });
    run_zorya_flow_assertions(&app, "syn-gallery-001").await;
}

#[tokio::test]
async fn ai_assist_is_disabled_by_default() {
    std::env::remove_var("AI_ASSIST_ENABLED");
    assert!(!ai_enabled_from_env());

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
        auth_config: tenorio_zorya_backend::auth::models::AuthConfig::default(),
        login_limiter: tenorio_zorya_backend::auth::middleware::LoginRateLimiter::new(),
        ai_enabled: false,
    });

    let (status, health) = send_json(&app, "GET", "/health", None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(health["ai_enabled"], false);

    let (status, body) = send_json(
        &app,
        "POST",
        "/api/v1/ai/assist",
        Some(json!({ "prompt": "should be blocked when disabled" })),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert!(body["error"]
        .as_str()
        .unwrap_or_default()
        .contains("disabled"));
}

#[tokio::test]
async fn cors_allows_localhost_preflight_and_headers() {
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
        auth_config: tenorio_zorya_backend::auth::models::AuthConfig::default(),
        login_limiter: tenorio_zorya_backend::auth::middleware::LoginRateLimiter::new(),
        ai_enabled: false,
    });

    let req = Request::builder()
        .method("OPTIONS")
        .uri("/api/v1/galleries/syn-gallery-001")
        .header("origin", "https://tenorio.fot.br")
        .body(Body::empty())
        .expect("preflight request");
    let response = app.oneshot(req).await.expect("router oneshot");
    assert_eq!(response.status(), StatusCode::NO_CONTENT);
    assert_eq!(
        response
            .headers()
            .get("access-control-allow-origin")
            .and_then(|v| v.to_str().ok()),
        Some("https://tenorio.fot.br")
    );
}

#[tokio::test]
async fn ai_layer_is_pluggable_and_vendor_neutral() {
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
        auth_config: tenorio_zorya_backend::auth::models::AuthConfig::default(),
        login_limiter: tenorio_zorya_backend::auth::middleware::LoginRateLimiter::new(),
        ai_enabled: true,
    });
    let (status, body) = send_json(
        &local_app,
        "POST",
        "/api/v1/ai/assist",
        Some(json!({ "prompt": "summarize synthetic selection" })),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["provider"], "local");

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
        inbound: Arc::new(tenorio_zorya_backend::inbound::store::InMemoryInboundStore::new()),
        study: Arc::new(InMemoryStudyStore::new()),
        whatsapp: Arc::new(
            tenorio_zorya_backend::whatsapp::routes::WhatsAppGateway::default_mock(),
        ),
        mailflow: Arc::new(
            tenorio_zorya_backend::mailflow::routes::MailflowService::default_mock(),
        ),
        ai: Arc::new(MockCustomProvider),
        auth: test_auth_store().await,
        auth_config: tenorio_zorya_backend::auth::models::AuthConfig::default(),
        login_limiter: tenorio_zorya_backend::auth::middleware::LoginRateLimiter::new(),
        ai_enabled: true,
    });
    let (status, body) = send_json(
        &custom_app,
        "POST",
        "/api/v1/ai/assist",
        Some(json!({ "prompt": "ping" })),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["provider"], "mock-custom");
    assert_eq!(body["output"], "mocked:ping");
}

#[test]
fn secret_resolution_supports_env_and_local_vault_with_redaction() {
    let redacted = format!("{:?}", SecretValue::new("synthetic-placeholder-value"));
    assert_eq!(redacted, "[REDACTED]");

    let env_name = "TENORIO_SYNTHETIC_TEST_KEY";
    std::env::set_var(env_name, "synthetic-env-value");
    let resolved = resolve_secret(&SecretSource::EnvVar(env_name.to_string()))
        .expect("env secret")
        .expect("some secret");
    assert_eq!(resolved.expose(), "synthetic-env-value");
    std::env::remove_var(env_name);

    let vault_path = std::env::temp_dir().join("tenorio_synthetic_test.vault");
    std::fs::write(&vault_path, "SYN_KEY=synthetic-vault-value\n").expect("write vault");
    let vault_secret = resolve_secret(&SecretSource::LocalVaultFile {
        path: vault_path.clone(),
        key: "SYN_KEY".to_string(),
    })
    .expect("vault secret")
    .expect("some vault secret");
    assert_eq!(vault_secret.expose(), "synthetic-vault-value");
    let _ = std::fs::remove_file(vault_path);
}

#[tokio::test]
async fn postgres_zorya_selections_flow() {
    let Ok(database_url) = std::env::var("DATABASE_URL") else {
        eprintln!("SKIP: postgres_zorya_selections_flow (DATABASE_URL not set)");
        return;
    };
    let pool = PgPoolOptions::new()
        .max_connections(3)
        .connect(&database_url)
        .await
        .expect("connect to postgres");
    let store = PgGalleryStore::new(pool.clone());
    store.migrate().await.expect("run migrations");

    let gallery_id = format!("syn-pg-{}", uuid::Uuid::new_v4());
    let app = build_router(AppState {
        store: Arc::new(store),
        booking: Arc::new(InMemoryBookingStore::new()),
        public_booking: Arc::new(
            tenorio_zorya_backend::public_booking::service::PublicBookingService::default_disabled(
            ),
        ),
        catalog: Arc::new(tenorio_zorya_backend::catalog::store::InMemoryCatalogStore::new()),
        catalog_config: tenorio_zorya_backend::catalog::models::CatalogConfig::default(),
        jobs: Arc::new(InMemoryJobStore::new()),
        finance: Arc::new(PgFinanceStore::new(pool)),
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
        auth_config: tenorio_zorya_backend::auth::models::AuthConfig::default(),
        login_limiter: tenorio_zorya_backend::auth::middleware::LoginRateLimiter::new(),
        ai_enabled: false,
    });
    run_zorya_flow_assertions(&app, &gallery_id).await;
}
