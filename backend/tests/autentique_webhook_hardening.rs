/*
[PT-BR]: Testes de aceitação do endurecimento do webhook oficial da Autentique (issue #133) usando apenas segredo sintético.
[EN-GB]: Acceptance tests for the hardened official Autentique webhook endpoint (issue #133) using synthetic secrets only.
[AI-CTX]:
@llm-context: Integration test suite at backend/tests/autentique_webhook_hardening.rs exercising the real AutentiqueAdapter through build_router.
@llm-invariant: Uses fake secrets only; zero network calls; verifies default-OFF fail-closed gate, strict raw-hex HMAC, Content-Type/size/method limits, replay idempotency, generic errors, and zero secret leakage in responses/logs/Debug.
@llm-security: Confirms POST /api/booking/webhooks/autentique rejects missing, invalid, prefixed, aliased, and duplicate signatures before JSON parsing.
*/

use std::sync::Arc;

use axum::body::Body;
use axum::http::{header, Method, Request, StatusCode};
use http_body_util::BodyExt;
use serde_json::{json, Value};
use tower::ServiceExt;

use tenorio_zorya_backend::ai::local_noop::LocalDeterministicProvider;
use tenorio_zorya_backend::auth::middleware::LoginRateLimiter;
use tenorio_zorya_backend::auth::models::AuthConfig;
use tenorio_zorya_backend::auth::store::InMemoryAuthStore;
use tenorio_zorya_backend::booking::store::InMemoryBookingStore;
use tenorio_zorya_backend::catalog::models::CatalogConfig;
use tenorio_zorya_backend::catalog::store::InMemoryCatalogStore;
use tenorio_zorya_backend::finance::store::InMemoryFinanceStore;
use tenorio_zorya_backend::inbound::store::InMemoryInboundStore;
use tenorio_zorya_backend::jobs::store::InMemoryJobStore;
use tenorio_zorya_backend::public_booking::models::PublicBookingConfig;
use tenorio_zorya_backend::public_booking::providers::autentique::{
    AutentiqueAdapter, MAX_AUTENTIQUE_WEBHOOK_BYTES,
};
use tenorio_zorya_backend::public_booking::providers::hmac_sha256;
use tenorio_zorya_backend::public_booking::providers::mocks::MockPaymentProvider;
use tenorio_zorya_backend::public_booking::redaction::{BookingLogger, CapturedBookingLogSink};
use tenorio_zorya_backend::public_booking::service::PublicBookingService;
use tenorio_zorya_backend::public_booking::store::InMemoryPublicBookingStore;
use tenorio_zorya_backend::routes::{build_router, AppState};
use tenorio_zorya_backend::store::InMemoryGalleryStore;
use tenorio_zorya_backend::study::store::InMemoryStudyStore;
use tenorio_zorya_backend::whatsapp::routes::WhatsAppGateway;

const WEBHOOK_PATH: &str = "/api/booking/webhooks/autentique";
const FAKE_SECRET: &str = "fake-autentique-webhook-secret-133-not-real";
const SAMPLE_EVENT: &str =
    r#"{"event":{"id":"evt-syn-133","type":"document.finished"},"document_id":"doc-syn-133"}"#;

fn sign_raw_hex(body: &[u8]) -> String {
    hex::encode(hmac_sha256(FAKE_SECRET.as_bytes(), body))
}

fn build_app(config: PublicBookingConfig) -> (axum::Router, CapturedBookingLogSink) {
    let adapter =
        Arc::new(AutentiqueAdapter::from_config(&config).expect("build AutentiqueAdapter"));
    let pay_mock = Arc::new(MockPaymentProvider::new());
    let logs = CapturedBookingLogSink::new();
    let logger = BookingLogger::new(Arc::new(logs.clone()), config.configured_secrets());
    let service = Arc::new(PublicBookingService::new(
        config,
        Arc::new(InMemoryPublicBookingStore::new()),
        adapter,
        pay_mock,
        logger,
    ));
    let app = build_router(AppState {
        store: Arc::new(InMemoryGalleryStore::new()),
        booking: Arc::new(InMemoryBookingStore::new()),
        public_booking: service,
        catalog: Arc::new(InMemoryCatalogStore::new()),
        catalog_config: CatalogConfig::default(),
        finance: Arc::new(InMemoryFinanceStore::new()),
        inbound: Arc::new(InMemoryInboundStore::new()),
        jobs: Arc::new(InMemoryJobStore::new()),
        study: Arc::new(InMemoryStudyStore::new()),
        mailflow: Arc::new(
            tenorio_zorya_backend::mailflow::routes::MailflowService::default_mock(),
        ),
        whatsapp: Arc::new(WhatsAppGateway::default_mock()),
        auth: Arc::new(InMemoryAuthStore::new()),
        auth_config: AuthConfig::default(),
        login_limiter: LoginRateLimiter::new(),
        ai: Arc::new(LocalDeterministicProvider),
        ai_enabled: false,
    });
    (app, logs)
}

fn enabled_config(secret: Option<&str>) -> PublicBookingConfig {
    PublicBookingConfig {
        autentique_enabled: true,
        autentique_webhook_secret: secret.map(str::to_string),
        ..Default::default()
    }
}

async fn send(app: &axum::Router, req: Request<Body>) -> (StatusCode, String) {
    let resp = app.clone().oneshot(req).await.expect("oneshot request");
    let status = resp.status();
    let bytes = resp
        .into_body()
        .collect()
        .await
        .expect("collect response body")
        .to_bytes();
    (status, String::from_utf8_lossy(&bytes).into_owned())
}

fn post_json(body: &str, sig: Option<&str>) -> Request<Body> {
    let mut builder = Request::builder()
        .method(Method::POST)
        .uri(WEBHOOK_PATH)
        .header(header::CONTENT_TYPE, "application/json; charset=utf-8");
    if let Some(s) = sig {
        builder = builder.header("x-autentique-signature", s);
    }
    builder
        .body(Body::from(body.to_owned()))
        .expect("build webhook request")
}

fn assert_no_secret_leak(haystack: &str, sig: &str) {
    assert!(!haystack.contains(FAKE_SECRET), "leaked fake secret");
    assert!(!haystack.contains(sig), "leaked raw signature");
}

#[tokio::test]
async fn gate_off_fails_closed_even_with_valid_signature() {
    let mut cfg = PublicBookingConfig::default();
    assert!(!cfg.autentique_enabled);
    cfg.autentique_webhook_secret = Some(FAKE_SECRET.to_string());
    let (app, logs) = build_app(cfg.clone());
    let sig = sign_raw_hex(SAMPLE_EVENT.as_bytes());

    let (status, body) = send(&app, post_json(SAMPLE_EVENT, Some(&sig))).await;
    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE);
    assert_no_secret_leak(&body, &sig);
    assert_no_secret_leak(&format!("{cfg:?}"), &sig);
    assert_no_secret_leak(&logs.joined(), &sig);
}

#[tokio::test]
async fn unset_secret_returns_generic_503_without_env_var_name() {
    let (app, logs) = build_app(enabled_config(None));
    let sig = sign_raw_hex(SAMPLE_EVENT.as_bytes());

    let (status, body) = send(&app, post_json(SAMPLE_EVENT, Some(&sig))).await;
    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE);
    assert!(!body.contains("AUTENTIQUE_WEBHOOK_SECRET"));
    assert_no_secret_leak(&body, &sig);
    assert_no_secret_leak(&logs.joined(), &sig);
}

#[tokio::test]
async fn valid_signature_accepts_and_replay_is_idempotent_without_leaking_secret() {
    let (app, logs) = build_app(enabled_config(Some(FAKE_SECRET)));
    let sig = sign_raw_hex(SAMPLE_EVENT.as_bytes());

    let (st1, body1) = send(&app, post_json(SAMPLE_EVENT, Some(&sig))).await;
    assert_eq!(st1, StatusCode::OK);
    let j1: Value = serde_json::from_str(&body1).expect("json ack 1");
    assert_eq!(j1["received"], true);
    assert_eq!(j1["duplicate"], false);

    let (st2, body2) = send(&app, post_json(SAMPLE_EVENT, Some(&sig))).await;
    assert_eq!(st2, StatusCode::OK);
    let j2: Value = serde_json::from_str(&body2).expect("json ack 2");
    assert_eq!(j2["received"], true);
    assert_eq!(j2["duplicate"], true);

    assert_no_secret_leak(&body1, &sig);
    assert_no_secret_leak(&body2, &sig);
    assert_no_secret_leak(&logs.joined(), &sig);
}

#[tokio::test]
async fn missing_invalid_prefixed_aliased_or_duplicate_signatures_return_generic_401() {
    let (app, logs) = build_app(enabled_config(Some(FAKE_SECRET)));
    let valid_sig = sign_raw_hex(SAMPLE_EVENT.as_bytes());
    let prefixed = format!("sha256={valid_sig}");
    let wrong = "0".repeat(64);

    for bad_sig in [None, Some(wrong.as_str()), Some(prefixed.as_str())] {
        let (status, body) = send(&app, post_json(SAMPLE_EVENT, bad_sig)).await;
        assert_eq!(status, StatusCode::UNAUTHORIZED);
        assert_eq!(
            serde_json::from_str::<Value>(&body).expect("json err"),
            json!({"error": "invalid webhook signature"})
        );
        assert_no_secret_leak(&body, &valid_sig);
    }

    // Alias header must be rejected.
    let alias_req = Request::builder()
        .method(Method::POST)
        .uri(WEBHOOK_PATH)
        .header(header::CONTENT_TYPE, "application/json")
        .header("x-hub-signature-256", &valid_sig)
        .body(Body::from(SAMPLE_EVENT))
        .expect("build alias req");
    let (alias_status, alias_body) = send(&app, alias_req).await;
    assert_eq!(alias_status, StatusCode::UNAUTHORIZED);
    assert_no_secret_leak(&alias_body, &valid_sig);

    // Duplicate x-autentique-signature header must be rejected.
    let dup_req = Request::builder()
        .method(Method::POST)
        .uri(WEBHOOK_PATH)
        .header(header::CONTENT_TYPE, "application/json")
        .header("x-autentique-signature", &valid_sig)
        .header("x-autentique-signature", &valid_sig)
        .body(Body::from(SAMPLE_EVENT))
        .expect("build duplicate header req");
    let (dup_status, dup_body) = send(&app, dup_req).await;
    assert_eq!(dup_status, StatusCode::UNAUTHORIZED);
    assert_no_secret_leak(&dup_body, &valid_sig);
    assert_no_secret_leak(&logs.joined(), &valid_sig);
}

#[tokio::test]
async fn malformed_or_non_object_json_returns_generic_400() {
    let (app, logs) = build_app(enabled_config(Some(FAKE_SECRET)));
    for payload in [
        "{invalid",
        "[]",
        "\"str\"",
        "123",
        r#"{"event":"document.finished"}"#,
        r#"{"document_id":"doc-only"}"#,
    ] {
        let sig = sign_raw_hex(payload.as_bytes());
        let (status, body) = send(&app, post_json(payload, Some(&sig))).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "payload={payload}");
        assert_eq!(
            serde_json::from_str::<Value>(&body).expect("json err"),
            json!({"error": "invalid webhook payload"})
        );
        assert_no_secret_leak(&body, &sig);
        assert_no_secret_leak(&logs.joined(), &sig);
    }
}

#[tokio::test]
async fn rejects_unsupported_content_type_oversized_body_and_non_post_methods() {
    let (app, _) = build_app(enabled_config(Some(FAKE_SECRET)));
    let sig = sign_raw_hex(SAMPLE_EVENT.as_bytes());

    // Unsupported Content-Type
    for ct in [
        None,
        Some("text/plain"),
        Some("application/json; charset=latin1"),
    ] {
        let mut builder = Request::builder()
            .method(Method::POST)
            .uri(WEBHOOK_PATH)
            .header("x-autentique-signature", &sig);
        if let Some(v) = ct {
            builder = builder.header(header::CONTENT_TYPE, v);
        }
        let req = builder
            .body(Body::from(SAMPLE_EVENT))
            .expect("build ct req");
        let (status, body) = send(&app, req).await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
        assert_eq!(
            serde_json::from_str::<Value>(&body).expect("json err"),
            json!({"error": "invalid webhook content type"})
        );
    }

    // Oversized body (> 64 KiB (65537 bytes)) rejected by route DefaultBodyLimit
    let oversized = vec![b'a'; MAX_AUTENTIQUE_WEBHOOK_BYTES + 1];
    let over_req = Request::builder()
        .method(Method::POST)
        .uri(WEBHOOK_PATH)
        .header(header::CONTENT_TYPE, "application/json")
        .header("x-autentique-signature", &sig)
        .body(Body::from(oversized))
        .expect("build oversized req");
    let (over_status, _) = send(&app, over_req).await;
    assert_eq!(over_status, StatusCode::PAYLOAD_TOO_LARGE);

    // Non-POST methods rejected
    for method in [Method::GET, Method::PUT, Method::DELETE] {
        let req = Request::builder()
            .method(method)
            .uri(WEBHOOK_PATH)
            .header(header::ORIGIN, "https://tenorio.fot.br")
            .header("sec-fetch-site", "same-origin")
            .body(Body::empty())
            .expect("build method req");
        let (status, _) = send(&app, req).await;
        assert_eq!(status, StatusCode::METHOD_NOT_ALLOWED);
    }
}
/// Builds a valid event JSON payload of exactly `size` bytes by padding
/// an ignored `pad` field, so boundary sizes can be exercised.
fn sized_event(size: usize) -> String {
    let prefix = format!(
        r#"{{"event":{{"id":"evt-syn-{size}","type":"document.finished"}},"document_id":"doc-syn-{size}","pad":""#
    );
    let suffix = r#""}"#;
    assert!(size > prefix.len() + suffix.len());
    let pad = "a".repeat(size - prefix.len() - suffix.len());
    format!("{prefix}{pad}{suffix}")
}

#[tokio::test]
async fn body_limit_boundary_65535_65536_65537_without_content_length() {
    assert_eq!(MAX_AUTENTIQUE_WEBHOOK_BYTES, 65536);
    let (app, _) = build_app(enabled_config(Some(FAKE_SECRET)));
    for (size, expected) in [
        (65535, StatusCode::OK),
        (65536, StatusCode::OK),
        (65537, StatusCode::PAYLOAD_TOO_LARGE),
    ] {
        let payload = sized_event(size);
        assert_eq!(payload.len(), size);
        let sig = sign_raw_hex(payload.as_bytes());
        let req = post_json(&payload, Some(&sig));
        assert!(
            req.headers().get(header::CONTENT_LENGTH).is_none(),
            "size={size} must not send Content-Length"
        );
        let (status, _) = send(&app, req).await;
        assert_eq!(status, expected, "size={size}");
    }
}
