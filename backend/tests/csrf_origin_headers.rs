/*
[PT-BR]: Testes unitários e de contrato para o middleware global CSRF/Origin, cabeçalhos de segurança e limites de corpo.
[EN-GB]: Unit and contract tests for global CSRF/Origin middleware, security headers, and body size limits.
[AI-CTX]:
@llm-context: Security middleware test suite at backend/tests/csrf_origin_headers.rs.
@llm-invariant: Verifies 403 deny-by-default for invalid/missing Origin/Referer/Sec-Fetch-Site, exact origin matching, webhook exceptions, and required HTTP security headers.
@llm-security: Covers login/logout Origin enforcement, prefix bypass, null Origin, http downgrade, cross-site Sec-Fetch-Site, and body size guards.
*/

use std::collections::HashSet;

use axum::body::Body;
use axum::http::{header, HeaderMap, HeaderValue, Method, Request, StatusCode};
use axum::middleware;
use axum::routing::{get, post};
use axum::Router;
use tower::ServiceExt;

use tenorio_zorya_backend::public_booking::providers::autentique::parse_autentique_webhook_json;
use tenorio_zorya_backend::public_booking::providers::infinitepay::parse_infinitepay_webhook_json;
use tenorio_zorya_backend::security::{
    apply_security_headers_for_path, csrf_origin_guard, extract_origin_from_referer,
    normalize_exact_origin, validate_mutation_origin_and_csrf, DEFAULT_ALLOWED_ORIGIN,
    PERMISSIONS_POLICY_VALUE,
};
use tenorio_zorya_backend::whatsapp::models::parse_cloud_api_webhook;

fn default_allowed() -> HashSet<String> {
    let mut s = HashSet::new();
    s.insert(DEFAULT_ALLOWED_ORIGIN.to_string());
    s
}

#[test]
fn normalize_exact_origin_rejects_wildcards_null_and_paths() {
    assert_eq!(
        normalize_exact_origin("https://tenorio.fot.br").as_deref(),
        Some("https://tenorio.fot.br")
    );
    assert_eq!(normalize_exact_origin("null"), None);
    assert_eq!(normalize_exact_origin("*"), None);
    assert_eq!(normalize_exact_origin("https://*.tenorio.fot.br"), None);
    assert_eq!(
        normalize_exact_origin("https://tenorio.fot.br/painel"),
        None
    );
    assert_eq!(
        normalize_exact_origin("https://tenorio.fot.br?foo=bar"),
        None
    );
}

#[test]
fn extract_origin_from_referer_parses_exact_scheme_host_port() {
    assert_eq!(
        extract_origin_from_referer("https://tenorio.fot.br/painel/login").as_deref(),
        Some("https://tenorio.fot.br")
    );
    assert_eq!(
        extract_origin_from_referer("https://tenorio.fot.br.evil.example/login").as_deref(),
        Some("https://tenorio.fot.br.evil.example")
    );
    assert_eq!(extract_origin_from_referer("null"), None);
}

#[test]
fn validate_mutation_blocks_all_csrf_bypass_vectors() {
    let allowed = default_allowed();

    // 1. Missing Origin and Referer => 403
    let empty = HeaderMap::new();
    assert!(validate_mutation_origin_and_csrf(
        &Method::POST,
        "/api/v1/auth/login",
        &empty,
        &allowed
    )
    .is_err());
    assert!(validate_mutation_origin_and_csrf(
        &Method::POST,
        "/api/v1/auth/logout",
        &empty,
        &allowed
    )
    .is_err());

    // 2. External Origin => 403
    let mut external = HeaderMap::new();
    external.insert(
        header::ORIGIN,
        HeaderValue::from_static("https://evil.example"),
    );
    assert!(validate_mutation_origin_and_csrf(
        &Method::POST,
        "/api/v1/auth/login",
        &external,
        &allowed
    )
    .is_err());

    // 3. Prefix bypass => 403
    let mut prefix = HeaderMap::new();
    prefix.insert(
        header::ORIGIN,
        HeaderValue::from_static("https://tenorio.fot.br.evil.example"),
    );
    assert!(validate_mutation_origin_and_csrf(
        &Method::POST,
        "/api/v1/galleries",
        &prefix,
        &allowed
    )
    .is_err());

    // 4. Origin: null => 403
    let mut null_origin = HeaderMap::new();
    null_origin.insert(header::ORIGIN, HeaderValue::from_static("null"));
    assert!(validate_mutation_origin_and_csrf(
        &Method::POST,
        "/api/v1/auth/login",
        &null_origin,
        &allowed
    )
    .is_err());

    // 5. HTTP downgrade => 403
    let mut downgrade = HeaderMap::new();
    downgrade.insert(
        header::ORIGIN,
        HeaderValue::from_static("http://tenorio.fot.br"),
    );
    assert!(validate_mutation_origin_and_csrf(
        &Method::POST,
        "/api/v1/auth/login",
        &downgrade,
        &allowed
    )
    .is_err());

    // 6. Sec-Fetch-Site: cross-site even with valid Origin => 403
    let mut cross_site = HeaderMap::new();
    cross_site.insert(
        header::ORIGIN,
        HeaderValue::from_static("https://tenorio.fot.br"),
    );
    cross_site.insert("sec-fetch-site", HeaderValue::from_static("cross-site"));
    assert!(validate_mutation_origin_and_csrf(
        &Method::POST,
        "/api/v1/auth/login",
        &cross_site,
        &allowed
    )
    .is_err());

    // 7. Sec-Fetch-Site: same-site even with valid Origin => 403
    let mut same_site = HeaderMap::new();
    same_site.insert(
        header::ORIGIN,
        HeaderValue::from_static("https://tenorio.fot.br"),
    );
    same_site.insert("sec-fetch-site", HeaderValue::from_static("same-site"));
    assert!(validate_mutation_origin_and_csrf(
        &Method::POST,
        "/api/v1/auth/login",
        &same_site,
        &allowed
    )
    .is_err());

    // 8. External Referer when Origin is absent => 403
    let mut ext_ref = HeaderMap::new();
    ext_ref.insert(
        header::REFERER,
        HeaderValue::from_static("https://evil.example/form"),
    );
    assert!(validate_mutation_origin_and_csrf(
        &Method::POST,
        "/api/v1/auth/logout",
        &ext_ref,
        &allowed
    )
    .is_err());

    // 9. Positive: authorized Origin + same-origin + application/json
    let mut ok = HeaderMap::new();
    ok.insert(
        header::ORIGIN,
        HeaderValue::from_static("https://tenorio.fot.br"),
    );
    ok.insert("sec-fetch-site", HeaderValue::from_static("same-origin"));
    ok.insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("application/json"),
    );
    assert!(
        validate_mutation_origin_and_csrf(&Method::POST, "/api/v1/auth/login", &ok, &allowed)
            .is_ok()
    );

    // 10. Positive: authorized Referer when Origin absent
    let mut ok_ref = HeaderMap::new();
    ok_ref.insert(
        header::REFERER,
        HeaderValue::from_static("https://tenorio.fot.br/painel"),
    );
    assert!(validate_mutation_origin_and_csrf(
        &Method::POST,
        "/api/v1/auth/logout",
        &ok_ref,
        &allowed
    )
    .is_ok());

    // 11. Closed webhook exceptions pass CSRF guard (handled by gate + HMAC in handler)
    assert!(validate_mutation_origin_and_csrf(
        &Method::POST,
        "/api/booking/webhooks/autentique",
        &empty,
        &allowed
    )
    .is_ok());
    assert!(validate_mutation_origin_and_csrf(
        &Method::POST,
        "/api/booking/webhooks/infinitepay",
        &empty,
        &allowed
    )
    .is_ok());
    assert!(validate_mutation_origin_and_csrf(
        &Method::POST,
        "/api/v1/whatsapp/webhook",
        &empty,
        &allowed
    )
    .is_ok());
}

#[tokio::test]
async fn middleware_enforces_origin_and_allows_get() {
    let app = Router::new()
        .route("/api/v1/auth/login", post(|| async { StatusCode::OK }))
        .route("/api/v1/auth/me", get(|| async { StatusCode::OK }))
        .layer(middleware::from_fn(csrf_origin_guard));

    // GET normal passes
    let res = app
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::GET)
                .uri("/api/v1/auth/me")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);

    // POST without Origin/Referer => 403
    let res = app
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/v1/auth/login")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::FORBIDDEN);

    // POST with authorized Origin + same-origin + JSON => 200
    let res = app
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/v1/auth/login")
                .header(header::ORIGIN, "https://tenorio.fot.br")
                .header("sec-fetch-site", "same-origin")
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from("{}"))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
}

#[test]
fn security_headers_applied_on_api_and_panel() {
    let mut headers = HeaderMap::new();
    apply_security_headers_for_path("/api/v1/vault/items", &mut headers);

    assert_eq!(
        headers
            .get(header::CACHE_CONTROL)
            .and_then(|v| v.to_str().ok()),
        Some("no-store")
    );
    assert_eq!(
        headers
            .get("permissions-policy")
            .and_then(|v| v.to_str().ok()),
        Some(PERMISSIONS_POLICY_VALUE)
    );
    assert_eq!(
        headers
            .get(header::X_CONTENT_TYPE_OPTIONS)
            .and_then(|v| v.to_str().ok()),
        Some("nosniff")
    );
    assert_eq!(
        headers
            .get(header::REFERRER_POLICY)
            .and_then(|v| v.to_str().ok()),
        Some("no-referrer")
    );
    assert_eq!(
        headers
            .get(header::X_FRAME_OPTIONS)
            .and_then(|v| v.to_str().ok()),
        Some("DENY")
    );
    assert_eq!(
        headers.get("x-robots-tag").and_then(|v| v.to_str().ok()),
        Some("noindex, nofollow")
    );
}

#[test]
fn webhook_parsers_reject_oversized_bodies() {
    let oversized_ip = vec![b' '; 64 * 1024 + 1];
    assert!(parse_infinitepay_webhook_json(&oversized_ip).is_err());

    let oversized_au = vec![b' '; 256 * 1024 + 1];
    assert!(parse_autentique_webhook_json(&oversized_au).is_err());

    let oversized_wa = vec![b' '; 512 * 1024 + 1];
    assert!(parse_cloud_api_webhook(&oversized_wa).is_err());
}

const SYNTHETIC_SECRET_64: &str =
    "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";

fn webhook_test_path(secret: &str) -> String {
    format!("/api/booking/webhooks/autentique-test/{secret}")
}

fn csrf_test_app() -> Router {
    Router::new()
        .route(
            "/api/booking/webhooks/autentique-test/{secret}",
            post(|| async { StatusCode::OK }).put(|| async { StatusCode::OK }),
        )
        .route(
            "/api/booking/webhooks/autentique-test/{secret}/",
            post(|| async { StatusCode::OK }),
        )
        .route(
            "/api/booking/webhooks/autentique-test/{secret}/extra",
            post(|| async { StatusCode::OK }),
        )
        .route(
            "/api/booking/webhooks/autentique-test-lookalike/{secret}",
            post(|| async { StatusCode::OK }),
        )
        .route(
            "/api/booking/webhooks/autentique",
            post(|| async { StatusCode::OK }),
        )
        .route(
            "/api/booking/webhooks/infinitepay",
            post(|| async { StatusCode::OK }),
        )
        .route(
            "/api/v1/whatsapp/webhook",
            post(|| async { StatusCode::OK }),
        )
        .route("/api/v1/auth/login", post(|| async { StatusCode::OK }))
        .layer(middleware::from_fn(csrf_origin_guard))
}

#[tokio::test]
async fn webhook_test_case1_valid_64_lower_hex_without_origin_or_referer_passes_csrf() {
    let res = csrf_test_app()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri(webhook_test_path(SYNTHETIC_SECRET_64))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
}

#[tokio::test]
async fn webhook_test_case2_foreign_origin_returns_403() {
    let res = csrf_test_app()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri(webhook_test_path(SYNTHETIC_SECRET_64))
                .header(header::ORIGIN, "https://evil.example")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::FORBIDDEN);
}

#[tokio::test]
async fn webhook_test_case3_allowlisted_origin_passes_csrf() {
    let res = csrf_test_app()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri(webhook_test_path(SYNTHETIC_SECRET_64))
                .header(header::ORIGIN, DEFAULT_ALLOWED_ORIGIN)
                .header("sec-fetch-site", "same-origin")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
}

#[test]
fn webhook_test_case4_foreign_referer_without_origin_matches_existing_webhook_behavior() {
    let allowed = default_allowed();
    let mut foreign_ref = HeaderMap::new();
    foreign_ref.insert(
        header::REFERER,
        HeaderValue::from_static("https://evil.example/from"),
    );
    let existing = validate_mutation_origin_and_csrf(
        &Method::POST,
        "/api/booking/webhooks/autentique",
        &foreign_ref,
        &allowed,
    );
    let test_ep = validate_mutation_origin_and_csrf(
        &Method::POST,
        &webhook_test_path(SYNTHETIC_SECRET_64),
        &foreign_ref,
        &allowed,
    );
    // Existing webhook exceptions bypass Referer when Origin is absent.
    assert!(existing.is_ok());
    assert!(test_ep.is_ok());
}

#[tokio::test]
async fn webhook_test_case5_non_post_mutable_method_without_origin_returns_403() {
    let res = csrf_test_app()
        .oneshot(
            Request::builder()
                .method(Method::PUT)
                .uri(webhook_test_path(SYNTHETIC_SECRET_64))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::FORBIDDEN);
}

#[tokio::test]
async fn webhook_test_case6_63_hex_secret_without_origin_returns_403() {
    let secret_63 = &SYNTHETIC_SECRET_64[..63];
    let res = csrf_test_app()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri(webhook_test_path(secret_63))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::FORBIDDEN);
}

#[tokio::test]
async fn webhook_test_case7_65_hex_secret_without_origin_returns_403() {
    let secret_65 = format!("{SYNTHETIC_SECRET_64}a");
    let res = csrf_test_app()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri(webhook_test_path(&secret_65))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::FORBIDDEN);
}

#[tokio::test]
async fn webhook_test_case8_uppercase_or_non_hex_secret_without_origin_returns_403() {
    let upper = SYNTHETIC_SECRET_64.to_ascii_uppercase();
    let non_hex = format!("{}g", &SYNTHETIC_SECRET_64[..63]);
    for (idx, bad) in [upper.as_str(), non_hex.as_str()].into_iter().enumerate() {
        let res = csrf_test_app()
            .oneshot(
                Request::builder()
                    .method(Method::POST)
                    .uri(webhook_test_path(bad))
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::FORBIDDEN, "case index {idx}");
    }
}

#[tokio::test]
async fn webhook_test_case9_trailing_slash_extra_segment_or_lookalike_path_returns_403() {
    let bad_paths = [
        format!("{}/", webhook_test_path(SYNTHETIC_SECRET_64)),
        format!("{}/extra", webhook_test_path(SYNTHETIC_SECRET_64)),
        format!("/api/booking/webhooks/autentique-test-lookalike/{SYNTHETIC_SECRET_64}"),
    ];
    for (idx, path) in bad_paths.iter().enumerate() {
        let res = csrf_test_app()
            .oneshot(
                Request::builder()
                    .method(Method::POST)
                    .uri(path)
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::FORBIDDEN, "case index {idx}");
    }
}

#[tokio::test]
async fn webhook_test_case10_existing_webhook_exceptions_and_normal_post_regression() {
    let app = csrf_test_app();
    for (idx, path) in [
        "/api/booking/webhooks/autentique",
        "/api/booking/webhooks/infinitepay",
        "/api/v1/whatsapp/webhook",
    ]
    .into_iter()
    .enumerate()
    {
        // Without Origin/Referer => passes CSRF (200)
        let ok_res = app
            .clone()
            .oneshot(
                Request::builder()
                    .method(Method::POST)
                    .uri(path)
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(ok_res.status(), StatusCode::OK, "case index {idx}");

        // With foreign Origin => 403
        let deny_res = app
            .clone()
            .oneshot(
                Request::builder()
                    .method(Method::POST)
                    .uri(path)
                    .header(header::ORIGIN, "https://evil.example")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(deny_res.status(), StatusCode::FORBIDDEN, "case index {idx}");
    }

    // Normal POST route without Origin/Referer => 403
    let normal_res = app
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/v1/auth/login")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(normal_res.status(), StatusCode::FORBIDDEN);
}
