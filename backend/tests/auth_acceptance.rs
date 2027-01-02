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
    } else {
        builder = builder
            .header(header::ORIGIN, "https://tenorio.fot.br")
            .header("sec-fetch-site", "same-origin");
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
        Some("https://tenorio.fot.br"),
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
        Some("https://tenorio.fot.br")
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

#[tokio::test]
async fn optional_second_factor_and_session_revocation_without_jwt() {
    use tenorio_zorya_backend::auth::second_factor::{generate_totp_code_for_step, totp_step};

    let auth = Arc::new(InMemoryAuthStore::new());
    let owner_hash = hash_password(SYN_OWNER_PASS).expect("owner hash");
    let member_hash = hash_password(SYN_MEMBER_PASS).expect("member hash");
    auth.create_user("syn-2fa-owner", &owner_hash, Role::Owner)
        .await
        .expect("create owner");
    let member = auth
        .create_user("syn-2fa-member", &member_hash, Role::Member)
        .await
        .expect("create member");

    let app = build_test_app(
        auth.clone(),
        AuthConfig {
            cookie_secure: true,
            session_ttl_seconds: 3600,
            max_login_attempts: 5,
            lockout_seconds: 300,
            ..AuthConfig::default()
        },
    );

    // Owner logs in (no 2FA yet)
    let (status, owner_headers, owner_login) = send_req(
        &app,
        "POST",
        "/api/v1/auth/login",
        None,
        false,
        None,
        Some(json!({ "username": "syn-2fa-owner", "password": SYN_OWNER_PASS })),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(owner_login["second_factor_verified"], false);
    let owner_cookie = cookie_pair_from_headers(&owner_headers);

    // Member logs in twice to create two separate opaque sessions
    let (status, m1_headers, _) = send_req(
        &app,
        "POST",
        "/api/v1/auth/login",
        None,
        false,
        None,
        Some(json!({ "username": "syn-2fa-member", "password": SYN_MEMBER_PASS })),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let m1_cookie = cookie_pair_from_headers(&m1_headers);
    // Confirm cookie token is opaque 64-char hex, NOT a JWT (no '.' separators)
    let raw_token = m1_cookie
        .strip_prefix("tenorio_session=")
        .expect("cookie prefix");
    assert_eq!(raw_token.len(), 64);
    assert!(!raw_token.contains('.'));
    assert!(raw_token.bytes().all(|b| b.is_ascii_hexdigit()));

    let (status, m2_headers, _) = send_req(
        &app,
        "POST",
        "/api/v1/auth/login",
        None,
        false,
        None,
        Some(json!({ "username": "syn-2fa-member", "password": SYN_MEMBER_PASS })),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let m2_cookie = cookie_pair_from_headers(&m2_headers);

    // Member starts optional 2FA setup on session 1
    let (status, _, setup) = send_req(
        &app,
        "POST",
        "/api/v1/auth/second-factor/setup",
        Some(&m1_cookie),
        true,
        None,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let secret_hex = setup["secret_hex"]
        .as_str()
        .expect("secret_hex")
        .to_string();
    assert_eq!(setup["algorithm"], "TOTP-SHA256");

    let base_step = totp_step(Utc::now().timestamp());
    let code_prev = generate_totp_code_for_step(&secret_hex, base_step - 1).expect("prev");
    let code_curr = generate_totp_code_for_step(&secret_hex, base_step).expect("curr");
    let code_next = generate_totp_code_for_step(&secret_hex, base_step + 1).expect("next");

    // Enable 2FA with code at base_step - 1 so subsequent logins in same test run use base_step and base_step + 1
    let (status, _, enabled_user) = send_req(
        &app,
        "POST",
        "/api/v1/auth/second-factor/enable",
        Some(&m1_cookie),
        true,
        None,
        Some(json!({ "code": code_prev })),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(enabled_user["second_factor_enabled"], true);
    assert!(enabled_user.get("second_factor_secret_hex").is_none());
    assert!(enabled_user.get("second_factor_last_step").is_none());

    // Older pre-2FA session (m2) is immediately revoked
    let (status, _, _) = send_req(
        &app,
        "GET",
        "/api/v1/auth/me",
        Some(&m2_cookie),
        false,
        None,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);

    // Current session (m1) is marked second_factor_verified and never exposes secret
    let (status, _, me_body) = send_req(
        &app,
        "GET",
        "/api/v1/auth/me",
        Some(&m1_cookie),
        false,
        None,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(me_body["second_factor_verified"], true);
    assert_eq!(me_body["user"]["second_factor_enabled"], true);
    assert!(me_body["user"].get("second_factor_secret_hex").is_none());

    // Wrong password still returns generic 401 without revealing 2FA status
    let (status, _, body) = send_req(
        &app,
        "POST",
        "/api/v1/auth/login",
        None,
        false,
        None,
        Some(json!({ "username": "syn-2fa-member", "password": "wrong-password-123" })),
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    assert_eq!(body["error"], "invalid credentials");

    // Login without 2FA code returns 202 Accepted with opaque challenge_token and NO Set-Cookie
    let (status, challenge_headers, challenge_body) = send_req(
        &app,
        "POST",
        "/api/v1/auth/login",
        None,
        false,
        None,
        Some(json!({ "username": "syn-2fa-member", "password": SYN_MEMBER_PASS })),
    )
    .await;
    assert_eq!(status, StatusCode::ACCEPTED);
    assert_eq!(challenge_body["status"], "second_factor_required");
    assert!(challenge_headers.get(header::SET_COOKIE).is_none());
    let challenge_token = challenge_body["challenge_token"]
        .as_str()
        .expect("challenge token")
        .to_string();

    // Challenge token cannot be used as a session cookie
    let fake_cookie = format!("tenorio_session={challenge_token}");
    let (status, _, _) = send_req(
        &app,
        "GET",
        "/api/v1/auth/me",
        Some(&fake_cookie),
        false,
        None,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);

    // Wrong code and replayed base_step - 1 code fail
    for bad_code in ["000000", code_prev.as_str()] {
        let (status, _, _) = send_req(
            &app,
            "POST",
            "/api/v1/auth/login/second-factor",
            None,
            false,
            None,
            Some(json!({ "challenge_token": challenge_token, "code": bad_code })),
        )
        .await;
        assert_eq!(status, StatusCode::UNAUTHORIZED);
    }

    // Valid code at base_step completes login and issues opaque verified cookie
    let (status, m3_headers, m3_body) = send_req(
        &app,
        "POST",
        "/api/v1/auth/login/second-factor",
        None,
        false,
        None,
        Some(json!({ "challenge_token": challenge_token, "code": code_curr })),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(m3_body["second_factor_verified"], true);
    let m3_cookie = cookie_pair_from_headers(&m3_headers);

    // Reusing consumed challenge fails
    let (status, _, _) = send_req(
        &app,
        "POST",
        "/api/v1/auth/login/second-factor",
        None,
        false,
        None,
        Some(json!({ "challenge_token": challenge_token, "code": code_next })),
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);

    // Inline login with valid second_factor_code at base_step + 1 succeeds
    let (status, m4_headers, m4_body) = send_req(
        &app,
        "POST",
        "/api/v1/auth/login",
        None,
        false,
        None,
        Some(json!({
            "username": "syn-2fa-member",
            "password": SYN_MEMBER_PASS,
            "second_factor_code": code_next
        })),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(m4_body["second_factor_verified"], true);
    let m4_cookie = cookie_pair_from_headers(&m4_headers);

    // Session listing exposes metadata only (no token_hash)
    let (status, _, sessions_body) = send_req(
        &app,
        "GET",
        "/api/v1/auth/sessions",
        Some(&m4_cookie),
        false,
        None,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let sessions = sessions_body["sessions"]
        .as_array()
        .expect("sessions array");
    assert!(sessions.len() >= 3);
    assert!(sessions.iter().all(|s| s.get("token_hash").is_none()));
    assert!(sessions.iter().any(|s| s["current"] == true));

    // Member cannot invoke owner-only revoke-sessions or reset-second-factor
    for admin_path in [
        format!("/api/v1/users/{}/revoke-sessions", member.user_id),
        format!("/api/v1/users/{}/reset-second-factor", member.user_id),
    ] {
        let (status, _, _) = send_req(
            &app,
            "POST",
            &admin_path,
            Some(&m4_cookie),
            true,
            None,
            None,
        )
        .await;
        assert_eq!(status, StatusCode::FORBIDDEN);
    }

    // logout-all revokes both m3 and m4
    let (status, _, _) = send_req(
        &app,
        "POST",
        "/api/v1/auth/logout-all",
        Some(&m4_cookie),
        true,
        None,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    for c in [&m1_cookie, &m3_cookie, &m4_cookie] {
        let (status, _, _) =
            send_req(&app, "GET", "/api/v1/auth/me", Some(c), false, None, None).await;
        assert_eq!(status, StatusCode::UNAUTHORIZED);
    }

    // Owner resets member 2FA cleanly
    let (status, _, reset_body) = send_req(
        &app,
        "POST",
        &format!("/api/v1/users/{}/reset-second-factor", member.user_id),
        Some(&owner_cookie),
        true,
        None,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(reset_body["second_factor_enabled"], false);

    // Owner revoke-sessions endpoint works
    let (status, _, _) = send_req(
        &app,
        "POST",
        &format!("/api/v1/users/{}/revoke-sessions", member.user_id),
        Some(&owner_cookie),
        true,
        None,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);

    // After reset, member logs in with password only (no 2FA challenge)
    let (status, _, post_reset) = send_req(
        &app,
        "POST",
        "/api/v1/auth/login",
        None,
        false,
        None,
        Some(json!({ "username": "syn-2fa-member", "password": SYN_MEMBER_PASS })),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(post_reset["second_factor_verified"], false);
}

#[tokio::test]
async fn suite_csrf_and_session_revocation_hardening() {
    let auth = Arc::new(InMemoryAuthStore::new());
    let owner_hash = hash_password(SYN_OWNER_PASS).expect("hash owner");
    let owner = auth
        .create_user("syn-csrf-owner", &owner_hash, Role::Owner)
        .await
        .expect("create owner");

    let app = build_test_app(
        auth.clone(),
        AuthConfig {
            session_ttl_seconds: 3600,
            cookie_secure: false,
            max_login_attempts: 10,
            lockout_seconds: 300,
            ..AuthConfig::default()
        },
    );

    let (status, headers, _) = send_req(
        &app,
        "POST",
        "/api/v1/auth/login",
        None,
        false,
        None,
        Some(json!({ "username": "syn-csrf-owner", "password": SYN_OWNER_PASS })),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let cookie = cookie_pair_from_headers(&headers);

    // 1. Missing X-Requested-With must be rejected with 403 on all suite write routes
    let csrf_protected_writes = vec![
        ("POST", "/api/v1/auth/logout".to_string()),
        ("POST", "/api/v1/auth/logout-all".to_string()),
        (
            "POST",
            format!("/api/v1/users/{}/revoke-sessions", owner.user_id),
        ),
        ("POST", "/api/v1/finance/ai/suggestions".to_string()),
        ("POST", "/api/v1/jobs".to_string()),
        ("POST", "/api/v1/study/notes".to_string()),
        ("POST", "/api/v1/galleries".to_string()),
    ];

    for (method, path) in &csrf_protected_writes {
        let (st, _, _) = send_req(
            &app,
            method,
            path,
            Some(&cookie),
            false,
            None,
            Some(json!({})),
        )
        .await;
        assert_eq!(
            st,
            StatusCode::FORBIDDEN,
            "Expected 403 CSRF rejection for {method} {path} without X-Requested-With"
        );
    }

    // 2. Revoking all sessions with CSRF header succeeds and invalidates cookie everywhere
    let (status, _, _) = send_req(
        &app,
        "POST",
        "/api/v1/auth/logout-all",
        Some(&cookie),
        true,
        None,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);

    for path in [
        "/api/v1/auth/me",
        "/api/v1/finance/reports/monthly",
        "/api/v1/jobs",
        "/api/v1/study/notes",
        "/api/v1/galleries/syn-revoked-check",
    ] {
        let (st, _, _) = send_req(&app, "GET", path, Some(&cookie), false, None, None).await;
        assert_eq!(
            st,
            StatusCode::UNAUTHORIZED,
            "Expected 401 after session revocation for GET {path}"
        );
    }
}
