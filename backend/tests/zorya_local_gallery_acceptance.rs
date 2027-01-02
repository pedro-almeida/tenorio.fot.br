/*
[PT-BR]: Testes de aceitação do Zorya como galeria local e fila de edição: registros sintéticos de mídia, tokens revogáveis com papéis guest/editor, downloads, liberações de impressão e aprovação humana explícita de publicação (auto_publish sempre OFF).
[EN-GB]: Acceptance tests for Zorya local gallery and editing queue: synthetic media records, revocable guest/editor gallery tokens, download and print-release records, and explicit human publication approval (auto_publish always OFF).
[AI-CTX]:
@llm-context: Integration acceptance tests at backend/tests/zorya_local_gallery_acceptance.rs.
@llm-invariant: Uses strictly synthetic/opaque fixtures (zero real client data, zero external network calls, zero auto-publish).
@llm-security: Verifies scoped guest/editor token RBAC, token revocation, print-release gating, and owner-only explicit human publication approval.
*/

use std::sync::Arc;

use axum::body::Body;
use axum::http::{header, Method, Request, StatusCode};
use http_body_util::BodyExt;
use serde_json::{json, Value};
use tenorio_zorya_backend::ai::local_noop::LocalDeterministicProvider;
use tenorio_zorya_backend::auth::middleware::LoginRateLimiter;
use tenorio_zorya_backend::auth::models::AuthConfig;
use tenorio_zorya_backend::auth::store::InMemoryAuthStore;
use tenorio_zorya_backend::booking::store::InMemoryBookingStore;
use tenorio_zorya_backend::catalog::models::CatalogConfig;
use tenorio_zorya_backend::catalog::store::InMemoryCatalogStore;
use tenorio_zorya_backend::finance::store::InMemoryFinanceStore;
use tenorio_zorya_backend::jobs::store::InMemoryJobStore;
use tenorio_zorya_backend::public_booking::service::PublicBookingService;
use tenorio_zorya_backend::routes::{build_router, AppState};
use tenorio_zorya_backend::store::InMemoryGalleryStore;
use tenorio_zorya_backend::study::store::InMemoryStudyStore;
use tower::ServiceExt;

const TEST_BOOTSTRAP_TOKEN: &str = "syn-zorya-bootstrap-token-2026";
const TEST_OWNER_PASS: &str = "SynOwnerPass!2026";
const TEST_MEMBER_PASS: &str = "SynMemberPass!2026";

fn build_test_app() -> axum::Router {
    let store = Arc::new(InMemoryGalleryStore::new());
    let booking = Arc::new(InMemoryBookingStore::new());
    let catalog = Arc::new(InMemoryCatalogStore::new());
    let finance = Arc::new(InMemoryFinanceStore::new());
    let jobs = Arc::new(InMemoryJobStore::new());
    let study = Arc::new(InMemoryStudyStore::new());
    let auth = Arc::new(InMemoryAuthStore::new());
    let public_booking = Arc::new(PublicBookingService::default_disabled());

    let auth_config = AuthConfig {
        bootstrap_token: Some(TEST_BOOTSTRAP_TOKEN.to_string()),
        ..AuthConfig::default()
    };

    build_router(AppState {
        store,
        booking,
        public_booking,
        catalog,
        catalog_config: CatalogConfig::default(),
        finance,
        inbound: Arc::new(tenorio_zorya_backend::inbound::store::InMemoryInboundStore::new()),
        jobs,
        study,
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

async fn send_json(
    app: &axum::Router,
    method: Method,
    uri: &str,
    cookie: Option<&str>,
    gallery_token: Option<&str>,
    body: Option<Value>,
) -> (StatusCode, Option<String>, Value) {
    let mut builder = Request::builder().method(method.clone()).uri(uri);
    if let Some(c) = cookie {
        builder = builder.header(header::COOKIE, c);
        if !matches!(method, Method::GET | Method::HEAD | Method::OPTIONS) {
            builder = builder.header("x-requested-with", "XMLHttpRequest");
        }
    }
    if let Some(tok) = gallery_token {
        builder = builder.header("x-gallery-token", tok);
    }
    builder = builder
        .header(header::ORIGIN, "https://tenorio.fot.br")
        .header("sec-fetch-site", "same-origin");
    let req = if let Some(json_body) = body {
        builder
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(json_body.to_string()))
            .expect("valid request")
    } else {
        builder.body(Body::empty()).expect("valid request")
    };

    let response = app.clone().oneshot(req).await.expect("router response");
    let status = response.status();
    let set_cookie = response
        .headers()
        .get(header::SET_COOKIE)
        .and_then(|v| v.to_str().ok())
        .map(|s| s.split(';').next().unwrap_or(s).to_string());
    let bytes = response
        .into_body()
        .collect()
        .await
        .expect("body bytes")
        .to_bytes();
    let json_val: Value = if bytes.is_empty() {
        Value::Null
    } else {
        serde_json::from_slice(&bytes)
            .unwrap_or_else(|_| json!({ "raw": String::from_utf8_lossy(&bytes) }))
    };
    (status, set_cookie, json_val)
}

async fn bootstrap_and_login_owner(app: &axum::Router) -> String {
    let (status, _, _) = send_json(
        app,
        Method::POST,
        "/api/v1/auth/bootstrap",
        None,
        None,
        Some(json!({
            "setup_token": TEST_BOOTSTRAP_TOKEN,
            "username": "owner_syn",
            "password": TEST_OWNER_PASS
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);

    let (status, cookie, _) = send_json(
        app,
        Method::POST,
        "/api/v1/auth/login",
        None,
        None,
        Some(json!({
            "username": "owner_syn",
            "password": TEST_OWNER_PASS
        })),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    cookie.expect("owner session cookie")
}

async fn create_and_login_member(app: &axum::Router, owner_cookie: &str) -> String {
    let (status, _, _) = send_json(
        app,
        Method::POST,
        "/api/v1/users",
        Some(owner_cookie),
        None,
        Some(json!({
            "username": "member_syn",
            "password": TEST_MEMBER_PASS,
            "role": "member"
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);

    let (status, cookie, _) = send_json(
        app,
        Method::POST,
        "/api/v1/auth/login",
        None,
        None,
        Some(json!({
            "username": "member_syn",
            "password": TEST_MEMBER_PASS
        })),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    cookie.expect("member session cookie")
}

#[tokio::test]
async fn zorya_local_gallery_editing_queue_scoped_tokens_print_release_and_human_approval() {
    let app = build_test_app();
    let owner_cookie = bootstrap_and_login_owner(&app).await;
    let member_cookie = create_and_login_member(&app, &owner_cookie).await;

    // 1. Create synthetic gallery
    let (status, _, _) = send_json(
        &app,
        Method::POST,
        "/api/v1/galleries",
        Some(&owner_cookie),
        None,
        Some(json!({
            "gallery_id": "zorya-syn-01",
            "title": "Ensaio Sintético Local 01",
            "package_limit": 2,
            "items": [
                { "item_id": "frame-01", "filename": "SYN_0001.webp", "label": "Frame 01" },
                { "item_id": "frame-02", "filename": "SYN_0002.webp", "label": "Frame 02" }
            ]
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);

    // 2. Issue scoped guest and editor revocable gallery tokens
    let (status, _, guest_tok_resp) = send_json(
        &app,
        Method::POST,
        "/api/v1/galleries/zorya-syn-01/tokens",
        Some(&owner_cookie),
        None,
        Some(json!({ "role": "guest", "label": "client-proof-guest", "expires_in_hours": 24 })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    assert_eq!(guest_tok_resp["role"], "guest");
    let guest_token = guest_tok_resp["token"].as_str().unwrap().to_string();
    let guest_token_id = guest_tok_resp["token_id"].as_str().unwrap().to_string();

    let (status, _, editor_tok_resp) = send_json(
        &app,
        Method::POST,
        "/api/v1/galleries/zorya-syn-01/tokens",
        Some(&owner_cookie),
        None,
        Some(json!({ "role": "editor", "label": "retoucher-queue", "expires_in_hours": 24 })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    assert_eq!(editor_tok_resp["role"], "editor");
    let editor_token = editor_tok_resp["token"].as_str().unwrap().to_string();
    let editor_token_id = editor_tok_resp["token_id"].as_str().unwrap().to_string();

    // 3. Guest cannot create synthetic media (403); Editor can (201)
    let media_payload = json!({
        "item_id": "frame-01",
        "synthetic_ref": "syn://zorya/zorya-syn-01/SYN_0001.webp",
        "filename": "SYN_0001.webp",
        "mime_type": "image/webp",
        "width_px": 2048,
        "height_px": 1365,
        "checksum_sha256": "a".repeat(64),
        "watermark_profile": "proof_grid",
        "assigned_editor": "editor-syn-01"
    });
    let (status, _, _) = send_json(
        &app,
        Method::POST,
        "/api/v1/galleries/zorya-syn-01/media",
        None,
        Some(&guest_token),
        Some(media_payload.clone()),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);

    let (status, _, media_resp) = send_json(
        &app,
        Method::POST,
        "/api/v1/galleries/zorya-syn-01/media",
        None,
        Some(&editor_token),
        Some(media_payload),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    assert_eq!(media_resp["edit_status"], "queued");
    let media_id = media_resp["media_id"].as_str().unwrap().to_string();

    // 4. Editing queue: Guest cannot mutate (403); Editor can advance to ready_for_review (200)
    //    but Editor cannot approve directly (403); Staff Owner can approve (200).
    let (status, _, _) = send_json(
        &app,
        Method::PATCH,
        &format!("/api/v1/galleries/zorya-syn-01/media/{media_id}/queue"),
        None,
        Some(&guest_token),
        Some(json!({ "edit_status": "in_progress" })),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);

    let (status, _, q_resp) = send_json(
        &app,
        Method::PATCH,
        &format!("/api/v1/galleries/zorya-syn-01/media/{media_id}/queue"),
        None,
        Some(&editor_token),
        Some(json!({ "edit_status": "ready_for_review", "editor_notes": "Color grade complete" })),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(q_resp["edit_status"], "ready_for_review");

    let (status, _, _) = send_json(
        &app,
        Method::PATCH,
        &format!("/api/v1/galleries/zorya-syn-01/media/{media_id}/queue"),
        None,
        Some(&editor_token),
        Some(json!({ "edit_status": "approved" })),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);

    let (status, _, q_approved) = send_json(
        &app,
        Method::PATCH,
        &format!("/api/v1/galleries/zorya-syn-01/media/{media_id}/queue"),
        Some(&owner_cookie),
        None,
        Some(json!({ "edit_status": "approved" })),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(q_approved["edit_status"], "approved");

    // 5. Downloads & Print Releases:
    //    Guest can record web_proof download (201), blocked from high_res_local without print release (403).
    let (status, _, dl_proof) = send_json(
        &app,
        Method::POST,
        "/api/v1/galleries/zorya-syn-01/downloads",
        None,
        Some(&guest_token),
        Some(json!({ "media_id": media_id, "format": "web_proof" })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    assert_eq!(dl_proof["actor_role"], "guest");

    let (status, _, _) = send_json(
        &app,
        Method::POST,
        "/api/v1/galleries/zorya-syn-01/downloads",
        None,
        Some(&guest_token),
        Some(json!({ "media_id": media_id, "format": "high_res_local" })),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);

    // Issue print release as owner
    let (status, _, pr_resp) = send_json(
        &app,
        Method::POST,
        "/api/v1/galleries/zorya-syn-01/print-releases",
        Some(&owner_cookie),
        None,
        Some(json!({
            "recipient_ref": "client-syn-001",
            "allowed_media_ids": [media_id],
            "max_print_size": "30x45cm",
            "personal_use_only": true
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    let release_id = pr_resp["release_id"].as_str().unwrap().to_string();

    // Now guest can download high_res_local
    let (status, _, _) = send_json(
        &app,
        Method::POST,
        "/api/v1/galleries/zorya-syn-01/downloads",
        None,
        Some(&guest_token),
        Some(json!({ "media_id": media_id, "format": "high_res_local" })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);

    // Revoke print release -> guest blocked again
    let (status, _, pr_revoked) = send_json(
        &app,
        Method::POST,
        &format!("/api/v1/galleries/zorya-syn-01/print-releases/{release_id}/revoke"),
        Some(&owner_cookie),
        None,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert!(pr_revoked["revoked_at"].is_string());

    let (status, _, _) = send_json(
        &app,
        Method::POST,
        "/api/v1/galleries/zorya-syn-01/downloads",
        None,
        Some(&guest_token),
        Some(json!({ "media_id": media_id, "format": "high_res_local" })),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);

    // 6. Explicit human approval before any publication (auto_publish permanently OFF)
    let (status, _, _) = send_json(
        &app,
        Method::POST,
        "/api/v1/galleries/zorya-syn-01/publication-approvals",
        None,
        Some(&editor_token),
        Some(json!({ "media_ids": [media_id], "auto_publish": true })),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);

    let (status, _, pub_req) = send_json(
        &app,
        Method::POST,
        "/api/v1/galleries/zorya-syn-01/publication-approvals",
        None,
        Some(&editor_token),
        Some(json!({ "media_ids": [media_id] })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    assert_eq!(pub_req["status"], "pending_human_approval");
    assert_eq!(pub_req["auto_publish"], false);
    let approval_id = pub_req["approval_id"].as_str().unwrap().to_string();

    // Member cannot decide human publication approval (403)
    let (status, _, _) = send_json(
        &app,
        Method::POST,
        &format!("/api/v1/galleries/zorya-syn-01/publication-approvals/{approval_id}/decide"),
        Some(&member_cookie),
        None,
        Some(json!({
            "approve": true,
            "explicit_human_confirmation": true,
            "human_decision_note": "Member attempt"
        })),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);

    // Owner without explicit_human_confirmation=true rejected (400)
    let (status, _, _) = send_json(
        &app,
        Method::POST,
        &format!("/api/v1/galleries/zorya-syn-01/publication-approvals/{approval_id}/decide"),
        Some(&owner_cookie),
        None,
        Some(json!({
            "approve": true,
            "explicit_human_confirmation": false,
            "human_decision_note": "Missing confirmation"
        })),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);

    // Owner approves explicitly -> approved_for_manual_publish, auto_publish STILL false
    let (status, _, pub_decided) = send_json(
        &app,
        Method::POST,
        &format!("/api/v1/galleries/zorya-syn-01/publication-approvals/{approval_id}/decide"),
        Some(&owner_cookie),
        None,
        Some(json!({
            "approve": true,
            "explicit_human_confirmation": true,
            "human_decision_note": "Approved for manual publication only"
        })),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(pub_decided["status"], "approved_for_manual_publish");
    assert_eq!(pub_decided["auto_publish"], false);
    assert_eq!(pub_decided["explicit_human_confirmation"], true);

    // 7. Revoke guest and editor tokens -> both immediately return 401
    let (status, _, _) = send_json(
        &app,
        Method::POST,
        &format!("/api/v1/galleries/zorya-syn-01/tokens/{guest_token_id}/revoke"),
        Some(&owner_cookie),
        None,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);

    let (status, _, _) = send_json(
        &app,
        Method::POST,
        &format!("/api/v1/galleries/zorya-syn-01/tokens/{editor_token_id}/revoke"),
        Some(&owner_cookie),
        None,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);

    let (status, _, _) = send_json(
        &app,
        Method::GET,
        "/api/v1/galleries/zorya-syn-01/media",
        None,
        Some(&guest_token),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);

    let (status, _, _) = send_json(
        &app,
        Method::GET,
        "/api/v1/galleries/zorya-syn-01/media",
        None,
        Some(&editor_token),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
}
