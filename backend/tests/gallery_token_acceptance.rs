/*
[PT-BR]: Testes sintéticos de aceitação para tokens de acesso de cliente por galeria (hash, expiração, revogação e escopo restrito).
[EN-GB]: Synthetic acceptance tests for per-gallery client access tokens (hash-only storage, expiry, revocation, and narrow scope).
[AI-CTX]:
@llm-context: Integration test suite at backend/tests/gallery_token_acceptance.rs.
@llm-invariant: Uses strictly synthetic credentials and tokens inside tests; zero real secrets or personal data.
@llm-security: Verifies 401/403 isolation, cross-gallery denial, non-gallery route denial, CSRF preservation, and hash-only persistence.
*/

use std::sync::Arc;

use axum::body::Body;
use axum::http::{header, HeaderMap, Request, StatusCode};
use chrono::{Duration, Utc};
use http_body_util::BodyExt;
use serde_json::{json, Value};
use tower::ServiceExt;

use tenorio_zorya_backend::ai::local_noop::LocalDeterministicProvider;
use tenorio_zorya_backend::auth::middleware::{LoginRateLimiter, GALLERY_TOKEN_HEADER_NAME};
use tenorio_zorya_backend::auth::models::{AuthConfig, Role};
use tenorio_zorya_backend::auth::password::{hash_password, hash_session_token};
use tenorio_zorya_backend::auth::store::{AuthStore, InMemoryAuthStore};
use tenorio_zorya_backend::booking::store::InMemoryBookingStore;
use tenorio_zorya_backend::finance::store::InMemoryFinanceStore;
use tenorio_zorya_backend::jobs::store::InMemoryJobStore;
use tenorio_zorya_backend::routes::{build_router, AppState};
use tenorio_zorya_backend::store::InMemoryGalleryStore;
use tenorio_zorya_backend::study::store::InMemoryStudyStore;

const SYN_OWNER_PASS: &str = "SynOwnerPass!2026";
const SYN_MEMBER_PASS: &str = "SynMemberPass!2026";
const SYN_VIEWER_PASS: &str = "SynViewerPass!2026";

fn build_test_app(auth: Arc<dyn AuthStore>) -> axum::Router {
    build_router(AppState {
        store: Arc::new(InMemoryGalleryStore::new()),
        booking: Arc::new(InMemoryBookingStore::new()),
        public_booking: Arc::new(
            tenorio_zorya_backend::public_booking::service::PublicBookingService::default_disabled(
            ),
        ),
        catalog: Arc::new(tenorio_zorya_backend::catalog::store::InMemoryCatalogStore::new()),
        catalog_config: tenorio_zorya_backend::catalog::models::CatalogConfig::default(),
        finance: Arc::new(InMemoryFinanceStore::new()),
        inbound: Arc::new(tenorio_zorya_backend::inbound::store::InMemoryInboundStore::new()),
        jobs: Arc::new(InMemoryJobStore::new()),
        study: Arc::new(InMemoryStudyStore::new()),
        whatsapp: Arc::new(
            tenorio_zorya_backend::whatsapp::routes::WhatsAppGateway::default_mock(),
        ),
        mailflow: Arc::new(
            tenorio_zorya_backend::mailflow::routes::MailflowService::default_mock(),
        ),
        auth,
        auth_config: AuthConfig::default(),
        login_limiter: LoginRateLimiter::new(),
        ai: Arc::new(LocalDeterministicProvider),
        ai_enabled: false,
    })
}

async fn send_req(
    app: &axum::Router,
    method: &str,
    uri: &str,
    cookie: Option<&str>,
    gallery_token: Option<&str>,
    csrf: bool,
    payload: Option<Value>,
) -> (StatusCode, HeaderMap, Value) {
    let mut builder = Request::builder().method(method).uri(uri);
    if let Some(c) = cookie {
        builder = builder.header(header::COOKIE, c);
    }
    if let Some(tok) = gallery_token {
        builder = builder.header(GALLERY_TOKEN_HEADER_NAME, tok);
    }
    if csrf {
        builder = builder.header("x-requested-with", "tenorio-test");
    }
    builder = builder
        .header(header::ORIGIN, "https://tenorio.fot.br")
        .header("sec-fetch-site", "same-origin");
    let request = match payload {
        Some(body) => builder
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(body.to_string()))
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

fn cookie_pair_from_headers(headers: &HeaderMap) -> String {
    headers
        .get(header::SET_COOKIE)
        .expect("set-cookie header")
        .to_str()
        .expect("utf8 cookie")
        .split(';')
        .next()
        .expect("cookie pair")
        .to_string()
}

async fn seed_staff_and_galleries(
    app: &axum::Router,
    auth: &Arc<dyn AuthStore>,
) -> (String, String, String, uuid::Uuid) {
    let owner = auth
        .create_user(
            "syn-owner",
            &hash_password(SYN_OWNER_PASS).expect("hash owner"),
            Role::Owner,
        )
        .await
        .expect("create owner");
    auth.create_user(
        "syn-member",
        &hash_password(SYN_MEMBER_PASS).expect("hash member"),
        Role::Member,
    )
    .await
    .expect("create member");
    auth.create_user(
        "syn-viewer",
        &hash_password(SYN_VIEWER_PASS).expect("hash viewer"),
        Role::Viewer,
    )
    .await
    .expect("create viewer");

    let (_, owner_hdr, _) = send_req(
        app,
        "POST",
        "/api/v1/auth/login",
        None,
        None,
        false,
        Some(json!({"username": "syn-owner", "password": SYN_OWNER_PASS})),
    )
    .await;
    let (_, member_hdr, _) = send_req(
        app,
        "POST",
        "/api/v1/auth/login",
        None,
        None,
        false,
        Some(json!({"username": "syn-member", "password": SYN_MEMBER_PASS})),
    )
    .await;
    let (_, viewer_hdr, _) = send_req(
        app,
        "POST",
        "/api/v1/auth/login",
        None,
        None,
        false,
        Some(json!({"username": "syn-viewer", "password": SYN_VIEWER_PASS})),
    )
    .await;

    let owner_cookie = cookie_pair_from_headers(&owner_hdr);
    let member_cookie = cookie_pair_from_headers(&member_hdr);
    let viewer_cookie = cookie_pair_from_headers(&viewer_hdr);

    for gid in ["syn-g-alpha", "syn-g-beta"] {
        let (st, _, _) = send_req(
            app,
            "POST",
            "/api/v1/galleries",
            Some(&owner_cookie),
            None,
            true,
            Some(json!({
                "gallery_id": gid,
                "title": format!("Synthetic {gid}"),
                "package_limit": 1,
                "items": [
                    {"item_id": "item-1", "filename": "SYN_1.webp"},
                    {"item_id": "item-2", "filename": "SYN_2.webp"}
                ]
            })),
        )
        .await;
        assert_eq!(st, StatusCode::CREATED);
    }

    (owner_cookie, member_cookie, viewer_cookie, owner.user_id)
}

#[tokio::test]
async fn gallery_token_issuance_scope_revocation_and_hash_only_storage() {
    let auth: Arc<dyn AuthStore> = Arc::new(InMemoryAuthStore::new());
    let app = build_test_app(auth.clone());
    let (owner_cookie, member_cookie, viewer_cookie, _owner_id) =
        seed_staff_and_galleries(&app, &auth).await;

    // Unauthenticated cannot issue, list, or access client gallery routes
    for (method, path) in [
        ("POST", "/api/v1/galleries/syn-g-alpha/tokens"),
        ("GET", "/api/v1/galleries/syn-g-alpha/tokens"),
        ("GET", "/api/v1/galleries/syn-g-alpha"),
        ("GET", "/api/v1/galleries/syn-g-alpha/selections.json"),
        ("POST", "/api/v1/galleries/syn-g-alpha/selections"),
    ] {
        let (st, _, _) = send_req(&app, method, path, None, None, false, None).await;
        assert_eq!(st, StatusCode::UNAUTHORIZED, "{method} {path}");
    }

    // Viewer cannot issue token (403)
    let (st, _, _) = send_req(
        &app,
        "POST",
        "/api/v1/galleries/syn-g-alpha/tokens",
        Some(&viewer_cookie),
        None,
        true,
        Some(json!({"expires_in_hours": 24, "label": "viewer-attempt"})),
    )
    .await;
    assert_eq!(st, StatusCode::FORBIDDEN);

    // Member can issue a scoped token for syn-g-alpha
    let (st, _, issued) = send_req(
        &app,
        "POST",
        "/api/v1/galleries/syn-g-alpha/tokens",
        Some(&member_cookie),
        None,
        true,
        Some(json!({"expires_in_hours": 48, "label": "syn-client-link"})),
    )
    .await;
    assert_eq!(st, StatusCode::CREATED);
    assert_eq!(issued["header_name"], "X-Gallery-Token");
    let raw_token = issued["token"].as_str().expect("plaintext token once");
    let token_id = issued["token_id"].as_str().expect("token_id");

    // Plaintext token is NOT stored; only its SHA-256 hash is persisted
    assert!(auth
        .find_gallery_token_by_hash(raw_token)
        .await
        .expect("lookup raw")
        .is_none());
    let stored = auth
        .find_gallery_token_by_hash(&hash_session_token(raw_token))
        .await
        .expect("lookup hash")
        .expect("stored record");
    assert_ne!(stored.token_hash, raw_token);

    // List endpoint never exposes plaintext token or token_hash
    let (st, _, list_json) = send_req(
        &app,
        "GET",
        "/api/v1/galleries/syn-g-alpha/tokens",
        Some(&owner_cookie),
        None,
        false,
        None,
    )
    .await;
    assert_eq!(st, StatusCode::OK);
    let list_str = list_json.to_string();
    assert!(!list_str.contains(raw_token));
    assert!(!list_str.contains(&stored.token_hash));

    // Valid token views its own gallery and submits selection (no cookie, no CSRF needed)
    let (st, headers, gallery) = send_req(
        &app,
        "GET",
        "/api/v1/galleries/syn-g-alpha",
        None,
        Some(raw_token),
        false,
        None,
    )
    .await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(gallery["gallery_id"], "syn-g-alpha");
    assert!(headers.get(header::SET_COOKIE).is_none());

    let (st, headers, sel) = send_req(
        &app,
        "POST",
        "/api/v1/galleries/syn-g-alpha/selections",
        None,
        Some(raw_token),
        false,
        Some(json!({"client_ref": "syn-c-1", "selected_ids": ["item-1", "item-2"]})),
    )
    .await;
    assert_eq!(st, StatusCode::CREATED);
    assert_eq!(sel["selected_count"], 2);
    assert_eq!(sel["extra_count"], 1);
    assert!(headers.get(header::SET_COOKIE).is_none());

    let (st, _, doc) = send_req(
        &app,
        "GET",
        "/api/v1/galleries/syn-g-alpha/selections.json",
        None,
        Some(raw_token),
        false,
        None,
    )
    .await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(doc["history"].as_array().expect("history").len(), 1);

    // Cross-gallery token is rejected (403)
    for (method, path) in [
        ("GET", "/api/v1/galleries/syn-g-beta"),
        ("GET", "/api/v1/galleries/syn-g-beta/selections.json"),
        ("POST", "/api/v1/galleries/syn-g-beta/selections"),
    ] {
        let payload = if method == "POST" {
            Some(json!({"client_ref": "syn-c-1", "selected_ids": ["item-1"]}))
        } else {
            None
        };
        let (st, _, _) = send_req(&app, method, path, None, Some(raw_token), false, payload).await;
        assert_eq!(st, StatusCode::FORBIDDEN, "cross-gallery {method} {path}");
    }

    // Valid gallery token cannot reach any non-gallery route (401)
    for (method, path) in [
        ("GET", "/api/v1/auth/me"),
        ("GET", "/api/v1/users"),
        ("POST", "/api/v1/galleries"),
        ("GET", "/api/v1/galleries/syn-g-alpha/tokens"),
        ("POST", "/api/v1/galleries/syn-g-alpha/tokens"),
        ("GET", "/api/v1/finance/accounts"),
        ("GET", "/api/v1/study/queue"),
        ("GET", "/api/v1/booking/resources"),
        ("GET", "/api/v1/jobs"),
        ("POST", "/api/v1/ai/assist"),
    ] {
        let (st, _, _) = send_req(&app, method, path, None, Some(raw_token), false, None).await;
        assert_eq!(st, StatusCode::UNAUTHORIZED, "non-gallery {method} {path}");
    }

    // Viewer cannot revoke token (403)
    let revoke_path = format!("/api/v1/galleries/syn-g-alpha/tokens/{token_id}/revoke");
    let (st, _, _) = send_req(
        &app,
        "POST",
        &revoke_path,
        Some(&viewer_cookie),
        None,
        true,
        None,
    )
    .await;
    assert_eq!(st, StatusCode::FORBIDDEN);

    // Owner revokes token -> subsequent use returns 401
    let (st, _, _) = send_req(
        &app,
        "POST",
        &revoke_path,
        Some(&owner_cookie),
        None,
        true,
        None,
    )
    .await;
    assert_eq!(st, StatusCode::OK);

    let (st, _, _) = send_req(
        &app,
        "GET",
        "/api/v1/galleries/syn-g-alpha",
        None,
        Some(raw_token),
        false,
        None,
    )
    .await;
    assert_eq!(st, StatusCode::UNAUTHORIZED);

    // Staff session access still works unchanged and still enforces CSRF on cookie writes
    let (st, _, _) = send_req(
        &app,
        "GET",
        "/api/v1/galleries/syn-g-alpha",
        Some(&viewer_cookie),
        None,
        false,
        None,
    )
    .await;
    assert_eq!(st, StatusCode::OK);

    let (st, _, _) = send_req(
        &app,
        "POST",
        "/api/v1/galleries/syn-g-alpha/selections",
        Some(&owner_cookie),
        None,
        false,
        Some(json!({"client_ref": "staff", "selected_ids": ["item-1"]})),
    )
    .await;
    assert_eq!(st, StatusCode::FORBIDDEN);
}

#[tokio::test]
async fn expired_and_malformed_gallery_tokens_return_401_and_cors_allows_header() {
    let auth: Arc<dyn AuthStore> = Arc::new(InMemoryAuthStore::new());
    let app = build_test_app(auth.clone());
    let (_owner_cookie, _member_cookie, _viewer_cookie, owner_id) =
        seed_staff_and_galleries(&app, &auth).await;

    // Insert an already-expired synthetic token directly
    let expired_raw = "syn-expired-gallery-token-only-for-test";
    auth.create_gallery_token(
        "syn-g-alpha",
        &hash_session_token(expired_raw),
        tenorio_zorya_backend::auth::models::GalleryTokenRole::Guest,
        Some("expired"),
        Utc::now() - Duration::minutes(5),
        owner_id,
    )
    .await
    .expect("create expired");

    for bad_token in [expired_raw, "", "   ", "unknown-synthetic-token"] {
        let (st, _, body) = send_req(
            &app,
            "GET",
            "/api/v1/galleries/syn-g-alpha",
            None,
            Some(bad_token),
            false,
            None,
        )
        .await;
        assert_eq!(st, StatusCode::UNAUTHORIZED);
        assert_eq!(body["error"], "invalid or expired gallery token");
    }

    // CORS preflight allows x-gallery-token on localhost origin
    let preflight = Request::builder()
        .method("OPTIONS")
        .uri("/api/v1/galleries/syn-g-alpha")
        .header(header::ORIGIN, "https://tenorio.fot.br")
        .header(header::ACCESS_CONTROL_REQUEST_METHOD, "GET")
        .header(header::ACCESS_CONTROL_REQUEST_HEADERS, "x-gallery-token")
        .body(Body::empty())
        .expect("preflight");
    let resp = app.oneshot(preflight).await.expect("oneshot");
    assert_eq!(resp.status(), StatusCode::NO_CONTENT);
    let allow_headers = resp
        .headers()
        .get(header::ACCESS_CONTROL_ALLOW_HEADERS)
        .expect("allow headers")
        .to_str()
        .expect("utf8");
    assert!(allow_headers.contains("x-gallery-token"));
}
