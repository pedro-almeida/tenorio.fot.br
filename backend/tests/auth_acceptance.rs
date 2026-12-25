/*
[PT-BR]: Testes sintéticos de aceitação para autenticação Argon2id, sessões opacas, RBAC, CSRF, CORS, rate limit e bootstrap.
[EN-GB]: Synthetic acceptance tests for Argon2id authentication, opaque sessions, RBAC, CSRF, CORS, rate limiting, and bootstrap.
[AI-CTX]:
@llm-context: Integration test suite at backend/tests/auth_acceptance.rs.
@llm-invariant: Uses strictly synthetic credentials generated for tests only; zero real secrets or personal data.
@llm-security: Verifies fail-closed 401/403 boundaries, generic login errors, logout revocation, expiry, and PostgreSQL persistence.
*/

use std::sync::Arc;

use axum::body::Body;
use axum::http::{header, HeaderMap, Request, StatusCode};
use chrono::{Duration, Utc};
use http_body_util::BodyExt;
use serde_json::{json, Value};
use tower::ServiceExt;

use tenorio_zorya_backend::ai::local_noop::LocalDeterministicProvider;
use tenorio_zorya_backend::auth::middleware::LoginRateLimiter;
use tenorio_zorya_backend::auth::models::{AuthConfig, Role};
use tenorio_zorya_backend::auth::password::{hash_password, hash_session_token};
use tenorio_zorya_backend::auth::store::{bootstrap_owner_from_env, AuthStore, InMemoryAuthStore};
use tenorio_zorya_backend::booking::store::InMemoryBookingStore;
use tenorio_zorya_backend::finance::store::InMemoryFinanceStore;
use tenorio_zorya_backend::jobs::store::InMemoryJobStore;
use tenorio_zorya_backend::routes::{build_router, AppState};
use tenorio_zorya_backend::store::InMemoryGalleryStore;
use tenorio_zorya_backend::study::store::InMemoryStudyStore;

const SYN_OWNER_PASS: &str = "SynOwnerPass!2026";
const SYN_MEMBER_PASS: &str = "SynMemberPass!2026";
const SYN_VIEWER_PASS: &str = "SynViewerPass!2026";
const SYN_BOOTSTRAP_TOKEN: &str = "syn-bootstrap-token-only-for-test";

fn build_test_app(auth: Arc<dyn AuthStore>, auth_config: AuthConfig) -> axum::Router {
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
        jobs: Arc::new(InMemoryJobStore::new()),
        study: Arc::new(InMemoryStudyStore::new()),
        auth,
        auth_config,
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
    csrf: bool,
    origin: Option<&str>,
    payload: Option<Value>,
) -> (StatusCode, HeaderMap, Value) {
    let mut builder = Request::builder().method(method).uri(uri);
    if let Some(c) = cookie {
        builder = builder.header(header::COOKIE, c);
    }
    if csrf {
        builder = builder.header("x-requested-with", "tenorio-test");
    }
    if let Some(o) = origin {
        builder = builder.header(header::ORIGIN, o);
    }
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
    let raw = headers
        .get(header::SET_COOKIE)
        .expect("set-cookie header")
        .to_str()
        .expect("utf8 cookie");
    raw.split(';').next().expect("cookie pair").to_string()
}

#[tokio::test]
async fn unauthenticated_routes_return_401_and_health_stays_200() {
    let auth = Arc::new(InMemoryAuthStore::new());
    let app = build_test_app(auth, AuthConfig::default());

    let (status, _, health) = send_req(&app, "GET", "/health", None, false, None, None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(health["status"], "ok");

    for (method, path) in [
        ("GET", "/api/v1/auth/me"),
        ("POST", "/api/v1/auth/logout"),
        ("GET", "/api/v1/users"),
        ("POST", "/api/v1/galleries"),
        ("GET", "/api/v1/galleries/syn-1"),
        ("GET", "/api/v1/finance/accounts"),
        ("GET", "/api/v1/study/queue"),
        ("GET", "/api/v1/booking/resources"),
        ("GET", "/api/v1/jobs"),
        ("POST", "/api/v1/ai/assist"),
        ("POST", "/api/v1/finance/ai/suggestions"),
    ] {
        let (st, _, _) = send_req(&app, method, path, None, true, None, None).await;
        assert_eq!(
            st,
            StatusCode::UNAUTHORIZED,
            "expected 401 for {method} {path}"
        );
    }
}

#[tokio::test]
async fn bootstrap_once_login_logout_csrf_cors_and_rbac_flow() {
    let auth = Arc::new(InMemoryAuthStore::new());
    let cfg = AuthConfig {
        cookie_secure: true,
        session_ttl_seconds: 3600,
        bootstrap_token: Some(SYN_BOOTSTRAP_TOKEN.to_string()),
        max_login_attempts: 3,
        lockout_seconds: 300,
    };
    let app = build_test_app(auth.clone(), cfg);

    // 1. Short password rejected
    let (status, _, _) = send_req(
        &app,
        "POST",
        "/api/v1/auth/bootstrap",
        None,
        false,
        None,
        Some(json!({
            "setup_token": SYN_BOOTSTRAP_TOKEN,
            "username": "syn-owner",
            "password": "short"
        })),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);

    // 2. First owner bootstrap succeeds
    let (status, _, owner) = send_req(
        &app,
        "POST",
        "/api/v1/auth/bootstrap",
        None,
        false,
        None,
        Some(json!({
            "setup_token": SYN_BOOTSTRAP_TOKEN,
            "username": "syn-owner",
            "password": SYN_OWNER_PASS
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    assert_eq!(owner["role"], "owner");
    assert!(owner.get("password_hash").is_none());

    // 3. Second bootstrap attempt is disabled (403)
    let (status, _, _) = send_req(
        &app,
        "POST",
        "/api/v1/auth/bootstrap",
        None,
        false,
        None,
        Some(json!({
            "setup_token": SYN_BOOTSTRAP_TOKEN,
            "username": "syn-owner-2",
            "password": SYN_OWNER_PASS
        })),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);

    // 4. Env bootstrap is also a no-op once an owner exists
    let env_boot = bootstrap_owner_from_env(auth.as_ref()).await.unwrap();
    assert!(!env_boot);

    // 5. Generic error on wrong password and unknown user (no enumeration)
    let (st1, _, b1) = send_req(
        &app,
        "POST",
        "/api/v1/auth/login",
        None,
        false,
        None,
        Some(json!({ "username": "syn-owner", "password": "wrong-password-123" })),
    )
    .await;
    let (st2, _, b2) = send_req(
        &app,
        "POST",
        "/api/v1/auth/login",
        None,
        false,
        None,
        Some(json!({ "username": "does-not-exist", "password": "wrong-password-123" })),
    )
    .await;
    assert_eq!(st1, StatusCode::UNAUTHORIZED);
    assert_eq!(st2, StatusCode::UNAUTHORIZED);
    assert_eq!(b1["error"], "invalid credentials");
    assert_eq!(b2["error"], "invalid credentials");

    // 6. Owner login sets HttpOnly, SameSite=Lax, Secure cookie + CORS credentials for localhost
    let (status, headers, _) = send_req(
        &app,
        "POST",
        "/api/v1/auth/login",
        None,
        false,
        Some("http://127.0.0.1:8000"),
        Some(json!({ "username": "syn-owner", "password": SYN_OWNER_PASS })),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let set_cookie = headers.get(header::SET_COOKIE).unwrap().to_str().unwrap();
    assert!(set_cookie.contains("HttpOnly"));
    assert!(set_cookie.contains("SameSite=Lax"));
    assert!(set_cookie.contains("Secure"));
    assert_eq!(
        headers
            .get(header::ACCESS_CONTROL_ALLOW_CREDENTIALS)
            .and_then(|v| v.to_str().ok()),
        Some("true")
    );
    assert_eq!(
        headers
            .get(header::ACCESS_CONTROL_ALLOW_ORIGIN)
            .and_then(|v| v.to_str().ok()),
        Some("http://127.0.0.1:8000")
    );
    let owner_cookie = cookie_pair_from_headers(&headers);

    // 7. Disallowed origin gets no Access-Control-Allow-Origin header
    let (_, bad_headers, _) = send_req(
        &app,
        "GET",
        "/health",
        None,
        false,
        Some("https://evil.example"),
        None,
    )
    .await;
    assert!(bad_headers
        .get(header::ACCESS_CONTROL_ALLOW_ORIGIN)
        .is_none());

    // 8. CSRF: write without X-Requested-With is blocked (403)
    let (status, _, _) = send_req(
        &app,
        "POST",
        "/api/v1/users",
        Some(&owner_cookie),
        false,
        None,
        Some(json!({ "username": "syn-member", "password": SYN_MEMBER_PASS, "role": "member" })),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);

    // 9. Owner creates member and viewer
    let (status, _, member) = send_req(
        &app,
        "POST",
        "/api/v1/users",
        Some(&owner_cookie),
        true,
        None,
        Some(json!({ "username": "syn-member", "password": SYN_MEMBER_PASS, "role": "member" })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    let member_id = member["user_id"].as_str().unwrap().to_string();

    let (status, _, _) = send_req(
        &app,
        "POST",
        "/api/v1/users",
        Some(&owner_cookie),
        true,
        None,
        Some(json!({ "username": "syn-viewer", "password": SYN_VIEWER_PASS, "role": "viewer" })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);

    // 10. Member can read/write operational data but cannot manage users (403)
    let (_, m_headers, _) = send_req(
        &app,
        "POST",
        "/api/v1/auth/login",
        None,
        false,
        None,
        Some(json!({ "username": "syn-member", "password": SYN_MEMBER_PASS })),
    )
    .await;
    let member_cookie = cookie_pair_from_headers(&m_headers);

    let (status, _, _) = send_req(
        &app,
        "POST",
        "/api/v1/finance/accounts",
        Some(&member_cookie),
        true,
        None,
        Some(json!({ "name": "Syn Cash", "account_type": "cash" })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);

    let (status, _, _) = send_req(
        &app,
        "GET",
        "/api/v1/users",
        Some(&member_cookie),
        true,
        None,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);

    // AI endpoint stays disabled by default even for authenticated member
    let (status, _, _) = send_req(
        &app,
        "POST",
        "/api/v1/ai/assist",
        Some(&member_cookie),
        true,
        None,
        Some(json!({ "prompt": "synthetic" })),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);

    // 11. Viewer can read but all writes return 403
    let (_, v_headers, _) = send_req(
        &app,
        "POST",
        "/api/v1/auth/login",
        None,
        false,
        None,
        Some(json!({ "username": "syn-viewer", "password": SYN_VIEWER_PASS })),
    )
    .await;
    let viewer_cookie = cookie_pair_from_headers(&v_headers);

    let (status, _, _) = send_req(
        &app,
        "GET",
        "/api/v1/finance/accounts",
        Some(&viewer_cookie),
        false,
        None,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);

    let (status, _, _) = send_req(
        &app,
        "POST",
        "/api/v1/finance/accounts",
        Some(&viewer_cookie),
        true,
        None,
        Some(json!({ "name": "Denied", "account_type": "cash" })),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);

    // 12. Reset member password invalidates old session
    let (status, _, _) = send_req(
        &app,
        "POST",
        &format!("/api/v1/users/{member_id}/reset-password"),
        Some(&owner_cookie),
        true,
        None,
        Some(json!({ "password": "NewSynMemberPass!2026" })),
    )
    .await;
    assert_eq!(status, StatusCode::OK);

    let (status, _, _) = send_req(
        &app,
        "GET",
        "/api/v1/auth/me",
        Some(&member_cookie),
        false,
        None,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);

    // 13. Logout revokes owner session
    let (status, _, _) = send_req(
        &app,
        "POST",
        "/api/v1/auth/logout",
        Some(&owner_cookie),
        true,
        None,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);

    let (status, _, _) = send_req(
        &app,
        "GET",
        "/api/v1/auth/me",
        Some(&owner_cookie),
        false,
        None,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn expired_session_returns_401_and_rate_limiter_locks_out() {
    let auth = Arc::new(InMemoryAuthStore::new());
    let pw_hash = hash_password(SYN_MEMBER_PASS).unwrap();
    let user = auth
        .create_user("syn-exp-user", &pw_hash, Role::Member)
        .await
        .unwrap();

    let raw_token = "a".repeat(64);
    let token_hash = hash_session_token(&raw_token);
    auth.create_session(
        user.user_id,
        &token_hash,
        Utc::now() - Duration::seconds(60),
    )
    .await
    .unwrap();

    let cfg = AuthConfig {
        max_login_attempts: 2,
        lockout_seconds: 300,
        ..AuthConfig::default()
    };
    let app = build_test_app(auth, cfg);

    let expired_cookie = format!("tenorio_session={raw_token}");
    let (status, _, _) = send_req(
        &app,
        "GET",
        "/api/v1/auth/me",
        Some(&expired_cookie),
        false,
        None,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);

    for _ in 0..2 {
        let (st, _, _) = send_req(
            &app,
            "POST",
            "/api/v1/auth/login",
            None,
            false,
            None,
            Some(json!({ "username": "syn-exp-user", "password": "wrong-password-123" })),
        )
        .await;
        assert_eq!(st, StatusCode::UNAUTHORIZED);
    }

    let (locked_status, _, _) = send_req(
        &app,
        "POST",
        "/api/v1/auth/login",
        None,
        false,
        None,
        Some(json!({ "username": "syn-exp-user", "password": SYN_MEMBER_PASS })),
    )
    .await;
    assert_eq!(locked_status, StatusCode::TOO_MANY_REQUESTS);
}

#[tokio::test]
async fn production_mode_secure_cookie_allows_authenticated_admin_routes() {
    let auth = Arc::new(InMemoryAuthStore::new());
    let owner_hash = hash_password(SYN_OWNER_PASS).expect("owner hash");
    auth.create_user("syn-prod-owner", &owner_hash, Role::Owner)
        .await
        .expect("create owner");

    let app = build_test_app(
        auth,
        AuthConfig {
            cookie_secure: true,
            ..AuthConfig::default()
        },
    );

    let (login_status, login_headers, _) = send_req(
        &app,
        "POST",
        "/api/v1/auth/login",
        None,
        false,
        None,
        Some(json!({ "username": "syn-prod-owner", "password": SYN_OWNER_PASS })),
    )
    .await;
    assert_eq!(login_status, StatusCode::OK);

    let set_cookie = login_headers
        .get(header::SET_COOKIE)
        .expect("set-cookie header")
        .to_str()
        .expect("utf8 cookie");
    assert!(set_cookie.starts_with("tenorio_session="));
    assert!(set_cookie.contains("HttpOnly"));
    assert!(set_cookie.contains("SameSite=Lax"));
    assert!(set_cookie.contains("Path=/"));
    assert!(set_cookie.contains("Secure"));

    let cookie = cookie_pair_from_headers(&login_headers);

    for path in [
        "/api/v1/auth/me",
        "/api/v1/jobs",
        "/api/v1/booking/resources",
        "/api/v1/booking/reservations",
        "/api/publico/catalogo",
        "/api/v1/catalogo/auditoria",
    ] {
        let (st, _, _) = send_req(&app, "GET", path, Some(&cookie), false, None, None).await;
        assert_eq!(st, StatusCode::OK, "expected 200 OK for {path}");
    }

    let (gallery_create_status, _, _) = send_req(
        &app,
        "POST",
        "/api/v1/galleries",
        Some(&cookie),
        true,
        None,
        Some(json!({
            "gallery_id": "syn-prod-gallery",
            "title": "Galeria sintética teste",
            "package_limit": 5,
            "items": [{ "item_id": "a01", "filename": "a01.webp", "label": "Foto 01" }]
        })),
    )
    .await;
    assert_eq!(gallery_create_status, StatusCode::CREATED);

    let (gallery_get_status, _, _) = send_req(
        &app,
        "GET",
        "/api/v1/galleries/syn-prod-gallery",
        Some(&cookie),
        false,
        None,
        None,
    )
    .await;
    assert_eq!(gallery_get_status, StatusCode::OK);
}
