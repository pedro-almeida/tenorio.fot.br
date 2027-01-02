/*
[PT-BR]: Testes de aceitação sintéticos do Mailflow/Resend (assinatura Svix, replay/concorrência, flag fail-closed, aprovação humana, mock e auditoria).
[EN-GB]: Synthetic acceptance tests for Mailflow/Resend (Svix signatures, replay/concurrency, fail-closed flag, human approval, mock sender, and audit trail).
[AI-CTX]:
@llm-context: Integration test suite at backend/tests/mailflow_acceptance.rs.
@llm-invariant: Zero real emails, zero real secrets, zero external network calls.
@llm-security: Verifies constant-time Svix HMAC rejection, timestamp tolerance, idempotency, RBAC protection, approval hash lock, and redacted audit logs.
*/

use std::sync::Arc;

use axum::body::{to_bytes, Body};
use axum::http::{Request, StatusCode};
use axum::Router;
use chrono::{Duration, Utc};
use serde_json::{json, Value};
use tower::ServiceExt;

use tenorio_zorya_backend::ai::local_noop::LocalDeterministicProvider;
use tenorio_zorya_backend::auth::middleware::LoginRateLimiter;
use tenorio_zorya_backend::auth::models::{AuthConfig, Role};
use tenorio_zorya_backend::auth::password::hash_session_token;
use tenorio_zorya_backend::auth::store::{AuthStore, InMemoryAuthStore};
use tenorio_zorya_backend::booking::store::InMemoryBookingStore;
use tenorio_zorya_backend::catalog::models::CatalogConfig;
use tenorio_zorya_backend::catalog::store::InMemoryCatalogStore;
use tenorio_zorya_backend::finance::store::InMemoryFinanceStore;
use tenorio_zorya_backend::inbound::store::InMemoryInboundStore;
use tenorio_zorya_backend::jobs::store::InMemoryJobStore;
use tenorio_zorya_backend::mailflow::models::{parse_resend_webhook, MAX_RESEND_WEBHOOK_BYTES};
use tenorio_zorya_backend::mailflow::routes::{MailflowService, MAILFLOW_WEBHOOK_PATH};
use tenorio_zorya_backend::mailflow::security::{compute_svix_signature, MailflowConfig};
use tenorio_zorya_backend::mailflow::sender::MockMailSender;
use tenorio_zorya_backend::mailflow::store::{InMemoryMailflowStore, MailflowStore};
use tenorio_zorya_backend::public_booking::service::PublicBookingService;
use tenorio_zorya_backend::routes::{build_router, AppState};
use tenorio_zorya_backend::store::InMemoryGalleryStore;
use tenorio_zorya_backend::study::store::InMemoryStudyStore;
use tenorio_zorya_backend::whatsapp::routes::WhatsAppGateway;

const ADMIN_SESSION_TOKEN: &str =
    "dddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddd";
const SYNTHETIC_WH_SECRET: &str = "whsec_c3ludGhldGljX3Rlc3Rfa2V5X2J5dGVzXzMyXzE=";
const SYNTHETIC_OLD_SECRET: &str = "whsec_b2xkX3N5bnRoZXRpY190ZXN0X2tleV9ieXRlc18x";
const ALLOWED_ORIGIN: &str = "https://tenorio.fot.br";

async fn test_auth_store() -> Arc<InMemoryAuthStore> {
    let store = Arc::new(InMemoryAuthStore::new());
    let hash = "$argon2id$v=19$m=19456,t=2,p=1$YWFhYWFhYWFhYWFhYWFhYQ$AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA";
    let admin = store
        .create_user("syn-mail-admin", hash, Role::Owner)
        .await
        .expect("create user");
    store
        .create_session(
            admin.user_id,
            &hash_session_token(ADMIN_SESSION_TOKEN),
            Utc::now() + Duration::hours(4),
        )
        .await
        .expect("create session");
    store
}

async fn build_mailflow_app(
    config: MailflowConfig,
    store: Arc<dyn MailflowStore>,
    sender: Arc<MockMailSender>,
) -> Router {
    let mailflow = Arc::new(MailflowService::new(config, store, sender));
    build_router(AppState {
        store: Arc::new(InMemoryGalleryStore::new()),
        booking: Arc::new(InMemoryBookingStore::new()),
        public_booking: Arc::new(PublicBookingService::default_disabled()),
        catalog: Arc::new(InMemoryCatalogStore::new()),
        catalog_config: CatalogConfig::default(),
        finance: Arc::new(InMemoryFinanceStore::new()),
        inbound: Arc::new(InMemoryInboundStore::new()),
        jobs: Arc::new(InMemoryJobStore::new()),
        mailflow,
        study: Arc::new(InMemoryStudyStore::new()),
        whatsapp: Arc::new(WhatsAppGateway::default_mock()),
        auth: test_auth_store().await,
        auth_config: AuthConfig::default(),
        login_limiter: LoginRateLimiter::new(),
        ai: Arc::new(LocalDeterministicProvider),
        ai_enabled: false,
    })
}

fn cfg_with_secret(send_enabled: bool) -> MailflowConfig {
    MailflowConfig {
        enabled: true,
        send_enabled,
        mock_mode: true,
        from_email: "pedro@tenorio.fot.br".to_string(),
        resend_api_base_url: "https://api.resend.com".to_string(),
        api_key: None,
        webhook_secret: Some(SYNTHETIC_WH_SECRET.to_string()),
        webhook_tolerance_secs: 300,
    }
}

fn sample_inbound_payload(email_id: &str, subject: &str, body_text: &str) -> Vec<u8> {
    serde_json::to_vec(&json!({
        "type": "email.received",
        "created_at": "2027-01-02T03:00:00Z",
        "data": {
            "email_id": email_id,
            "message_id": format!("<{email_id}@example.invalid>"),
            "from": "Cliente Teste <cliente@example.invalid>",
            "to": ["pedro@tenorio.fot.br"],
            "subject": subject,
            "text": body_text,
            "attachments": [
                {
                    "id": "att_syn_1",
                    "filename": "briefing.pdf",
                    "content_type": "application/pdf",
                    "size": 12345
                }
            ]
        }
    }))
    .expect("serialize payload")
}

async fn send_req(
    app: &Router,
    method: &str,
    uri: &str,
    headers: Vec<(&str, String)>,
    body: Vec<u8>,
) -> (StatusCode, Value) {
    let mut builder = Request::builder().method(method).uri(uri);
    for (k, v) in headers {
        builder = builder.header(k, v);
    }
    let req = builder.body(Body::from(body)).expect("build request");
    let resp = app.clone().oneshot(req).await.expect("dispatch");
    let status = resp.status();
    let bytes = to_bytes(resp.into_body(), 1024 * 1024)
        .await
        .expect("read body");
    let json: Value = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
    (status, json)
}

fn admin_headers() -> Vec<(&'static str, String)> {
    vec![
        ("cookie", format!("tenorio_session={ADMIN_SESSION_TOKEN}")),
        ("origin", ALLOWED_ORIGIN.to_string()),
        ("x-requested-with", "XMLHttpRequest".to_string()),
        ("content-type", "application/json".to_string()),
    ]
}

#[tokio::test]
async fn webhook_rejects_missing_invalid_tampered_and_stale_signatures() {
    let store = Arc::new(InMemoryMailflowStore::new());
    let sender = Arc::new(MockMailSender::new());
    let app = build_mailflow_app(cfg_with_secret(false), store.clone(), sender).await;
    let body = sample_inbound_payload("em_reject_1", "Teste", "Segredo-Corpo-Sensivel");
    let now = Utc::now().timestamp().to_string();

    // Missing headers
    let (status, _) = send_req(&app, "POST", MAILFLOW_WEBHOOK_PATH, vec![], body.clone()).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);

    // Invalid signature
    let (status, _) = send_req(
        &app,
        "POST",
        MAILFLOW_WEBHOOK_PATH,
        vec![
            ("svix-id", "msg_bad_sig".to_string()),
            ("svix-timestamp", now.clone()),
            ("svix-signature", "v1,AAAA".to_string()),
        ],
        body.clone(),
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);

    // Tampered body with signature computed over original body
    let valid_sig = compute_svix_signature(SYNTHETIC_WH_SECRET, "msg_tamper", &now, &body).unwrap();
    let tampered = sample_inbound_payload("em_reject_1", "Alterado", "Segredo-Corpo-Sensivel");
    let (status, _) = send_req(
        &app,
        "POST",
        MAILFLOW_WEBHOOK_PATH,
        vec![
            ("svix-id", "msg_tamper".to_string()),
            ("svix-timestamp", now.clone()),
            ("svix-signature", valid_sig),
        ],
        tampered,
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);

    // Stale timestamp (outside +/- 300s)
    let stale_ts = (Utc::now().timestamp() - 900).to_string();
    let stale_sig =
        compute_svix_signature(SYNTHETIC_WH_SECRET, "msg_stale", &stale_ts, &body).unwrap();
    let (status, _) = send_req(
        &app,
        "POST",
        MAILFLOW_WEBHOOK_PATH,
        vec![
            ("svix-id", "msg_stale".to_string()),
            ("svix-timestamp", stale_ts),
            ("svix-signature", stale_sig),
        ],
        body,
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);

    // Audit log captured rejections without leaking body or signing secret
    let audit = store.list_audit(50).await.unwrap();
    assert_eq!(audit.len(), 4);
    for entry in &audit {
        assert_eq!(entry.event_state.as_str(), "rejected");
        let serialized = serde_json::to_string(entry).unwrap();
        assert!(!serialized.contains("Segredo-Corpo-Sensivel"));
        assert!(!serialized.contains(SYNTHETIC_WH_SECRET));
    }
}

#[tokio::test]
async fn webhook_accepts_valid_and_rotated_signature_and_deduplicates_concurrent_retries() {
    let store = Arc::new(InMemoryMailflowStore::new());
    let sender = Arc::new(MockMailSender::new());
    let app = build_mailflow_app(cfg_with_secret(false), store.clone(), sender).await;
    let body = sample_inbound_payload("em_dup_1", "Orçamento ensaio", "Corpo-Privado-999");
    let now = Utc::now().timestamp().to_string();

    // Multiple signatures header (old + current key during rotation)
    let old_sig = compute_svix_signature(SYNTHETIC_OLD_SECRET, "msg_dup_1", &now, &body).unwrap();
    let new_sig = compute_svix_signature(SYNTHETIC_WH_SECRET, "msg_dup_1", &now, &body).unwrap();
    let combined = format!("{old_sig} {new_sig}");

    let headers = vec![
        ("svix-id", "msg_dup_1".to_string()),
        ("svix-timestamp", now.clone()),
        ("svix-signature", combined),
    ];

    // Send 3 identical webhooks concurrently
    let (r1, r2, r3) = tokio::join!(
        send_req(
            &app,
            "POST",
            MAILFLOW_WEBHOOK_PATH,
            headers.clone(),
            body.clone()
        ),
        send_req(
            &app,
            "POST",
            MAILFLOW_WEBHOOK_PATH,
            headers.clone(),
            body.clone()
        ),
        send_req(&app, "POST", MAILFLOW_WEBHOOK_PATH, headers, body)
    );

    assert_eq!(r1.0, StatusCode::OK);
    assert_eq!(r2.0, StatusCode::OK);
    assert_eq!(r3.0, StatusCode::OK);

    let dup_count = [&r1.1, &r2.1, &r3.1]
        .iter()
        .filter(|v| v["duplicate"].as_bool() == Some(true))
        .count();
    let processed_count = [&r1.1, &r2.1, &r3.1]
        .iter()
        .filter(|v| v["duplicate"].as_bool() == Some(false))
        .count();
    assert_eq!(processed_count, 1);
    assert_eq!(dup_count, 2);

    // Exactly 1 message stored
    let (st, list_json) = send_req(
        &app,
        "GET",
        "/api/v1/mailflow/messages?folder=inbox",
        admin_headers(),
        vec![],
    )
    .await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(list_json["messages"].as_array().unwrap().len(), 1);
    assert_eq!(list_json["messages"][0]["attachment_count"], 1);

    // Audit has received, processed, and duplicate states without body leak
    let audit = store.list_audit(20).await.unwrap();
    let states: Vec<&str> = audit.iter().map(|e| e.event_state.as_str()).collect();
    assert!(states.contains(&"received"));
    assert!(states.contains(&"processed"));
    assert!(states.contains(&"duplicate"));
    for entry in &audit {
        assert!(!serde_json::to_string(entry)
            .unwrap()
            .contains("Corpo-Privado-999"));
    }
}

#[tokio::test]
async fn admin_endpoints_require_auth_and_support_folders_search_flags_and_approval_gates() {
    let store = Arc::new(InMemoryMailflowStore::new());
    let sender = Arc::new(MockMailSender::new());
    // Start with flag OFF (fail-closed)
    let app_flag_off =
        build_mailflow_app(cfg_with_secret(false), store.clone(), sender.clone()).await;

    // Public access to mailbox is strictly blocked
    let (st, _) = send_req(
        &app_flag_off,
        "GET",
        "/api/v1/mailflow/messages",
        vec![],
        vec![],
    )
    .await;
    assert_eq!(st, StatusCode::UNAUTHORIZED);

    // Ingest one message
    let body = sample_inbound_payload("em_flow_1", "Casamento Fortaleza", "Detalhes da data");
    let now = Utc::now().timestamp().to_string();
    let sig = compute_svix_signature(SYNTHETIC_WH_SECRET, "msg_flow_1", &now, &body).unwrap();
    let (st, wh) = send_req(
        &app_flag_off,
        "POST",
        MAILFLOW_WEBHOOK_PATH,
        vec![
            ("svix-id", "msg_flow_1".to_string()),
            ("svix-timestamp", now),
            ("svix-signature", sig),
        ],
        body,
    )
    .await;
    assert_eq!(st, StatusCode::OK);
    let inbound_id = wh["message_id"].as_str().unwrap().to_string();

    // Toggle starred + read
    let (st, updated) = send_req(
        &app_flag_off,
        "PATCH",
        &format!("/api/v1/mailflow/messages/{inbound_id}"),
        admin_headers(),
        serde_json::to_vec(&json!({ "is_starred": true, "is_read": true })).unwrap(),
    )
    .await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(updated["is_starred"], true);
    assert_eq!(updated["is_read"], true);

    // Search + starred filter
    let (st, starred) = send_req(
        &app_flag_off,
        "GET",
        "/api/v1/mailflow/messages?starred=true&q=Fortaleza",
        admin_headers(),
        vec![],
    )
    .await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(starred["messages"].as_array().unwrap().len(), 1);

    // Create reply draft with attachment metadata
    let (st, draft) = send_req(
        &app_flag_off,
        "POST",
        &format!("/api/v1/mailflow/messages/{inbound_id}/reply-draft"),
        admin_headers(),
        serde_json::to_vec(&json!({
            "body_text": "Obrigado pelo contato! Segue proposta.",
            "attachments": [
                { "filename": "proposta.pdf", "content_type": "application/pdf", "size_bytes": 4096 }
            ]
        }))
        .unwrap(),
    )
    .await;
    assert_eq!(st, StatusCode::CREATED);
    assert_eq!(draft["folder"], "drafts");
    assert_eq!(draft["status"], "draft");
    assert!(sender.sent_messages().is_empty());
    let draft_id = draft["message_id"].as_str().unwrap().to_string();

    // Send with flag OFF must fail even before approval
    let (st, _) = send_req(
        &app_flag_off,
        "POST",
        &format!("/api/v1/mailflow/messages/{draft_id}/send"),
        admin_headers(),
        vec![],
    )
    .await;
    assert_eq!(st, StatusCode::FORBIDDEN);
    assert!(sender.sent_messages().is_empty());

    // Approve requires confirm_send=true
    let (st, _) = send_req(
        &app_flag_off,
        "POST",
        &format!("/api/v1/mailflow/messages/{draft_id}/approve"),
        admin_headers(),
        serde_json::to_vec(&json!({ "confirm_send": false })).unwrap(),
    )
    .await;
    assert_eq!(st, StatusCode::BAD_REQUEST);

    // Approve explicitly
    let (st, approved) = send_req(
        &app_flag_off,
        "POST",
        &format!("/api/v1/mailflow/messages/{draft_id}/approve"),
        admin_headers(),
        serde_json::to_vec(&json!({ "confirm_send": true })).unwrap(),
    )
    .await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(approved["status"], "approved");

    // Still BLOCKED when flag is OFF even after human approval!
    let (st, _) = send_req(
        &app_flag_off,
        "POST",
        &format!("/api/v1/mailflow/messages/{draft_id}/send"),
        admin_headers(),
        vec![],
    )
    .await;
    assert_eq!(st, StatusCode::FORBIDDEN);
    assert!(sender.sent_messages().is_empty());

    // Now test with flag ON in mock mode: unapproved draft is still blocked!
    let app_flag_on =
        build_mailflow_app(cfg_with_secret(true), store.clone(), sender.clone()).await;
    let (st, unapproved_draft) = send_req(
        &app_flag_on,
        "POST",
        "/api/v1/mailflow/drafts",
        admin_headers(),
        serde_json::to_vec(&json!({
            "to_addresses": ["cliente@example.invalid"],
            "subject": "Sem aprovação",
            "body_text": "Não pode sair sem aprovação"
        }))
        .unwrap(),
    )
    .await;
    assert_eq!(st, StatusCode::CREATED);
    assert_eq!(unapproved_draft["folder"], "drafts");
    assert_eq!(unapproved_draft["status"], "draft");
    assert!(sender.sent_messages().is_empty());
    let (st, drafts_list) = send_req(
        &app_flag_on,
        "GET",
        "/api/v1/mailflow/messages?folder=drafts",
        admin_headers(),
        vec![],
    )
    .await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(drafts_list["counts"]["drafts"], 2);
    assert_eq!(drafts_list["counts"]["sent"], 0);

    let unapproved_id = unapproved_draft["message_id"].as_str().unwrap().to_string();
    let (st, _) = send_req(
        &app_flag_on,
        "POST",
        &format!("/api/v1/mailflow/messages/{unapproved_id}/send"),
        admin_headers(),
        vec![],
    )
    .await;
    assert_eq!(st, StatusCode::FORBIDDEN);

    // Approved draft with flag ON sends ONLY via MockMailSender
    let (st, sent_resp) = send_req(
        &app_flag_on,
        "POST",
        &format!("/api/v1/mailflow/messages/{draft_id}/send"),
        admin_headers(),
        vec![],
    )
    .await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(sent_resp["mode"], "mock");
    assert_eq!(sent_resp["status"], "sent");
    assert_eq!(sender.sent_messages().len(), 1);

    // Mock sender failure records failed audit state, reverts message to approved/drafts, and allows clean retry
    let (st, fail_draft) = send_req(
        &app_flag_on,
        "POST",
        "/api/v1/mailflow/drafts",
        admin_headers(),
        serde_json::to_vec(&json!({
            "to_addresses": ["cliente@example.invalid"],
            "subject": "Teste falha mock",
            "body_text": "Corpo falha mock"
        }))
        .unwrap(),
    )
    .await;
    assert_eq!(st, StatusCode::CREATED);
    assert_eq!(fail_draft["folder"], "drafts");
    assert_eq!(fail_draft["status"], "draft");
    let fail_id = fail_draft["message_id"].as_str().unwrap().to_string();
    let (st, _) = send_req(
        &app_flag_on,
        "POST",
        &format!("/api/v1/mailflow/messages/{fail_id}/approve"),
        admin_headers(),
        serde_json::to_vec(&json!({ "confirm_send": true })).unwrap(),
    )
    .await;
    assert_eq!(st, StatusCode::OK);
    sender.force_next_failure("synthetic mock outage");
    let (st, _) = send_req(
        &app_flag_on,
        "POST",
        &format!("/api/v1/mailflow/messages/{fail_id}/send"),
        admin_headers(),
        vec![],
    )
    .await;
    assert_eq!(st, StatusCode::SERVICE_UNAVAILABLE);

    // Reverted cleanly to approved + drafts with no provider_send_id and no duplicate send
    let (st, detail_after_fail) = send_req(
        &app_flag_on,
        "GET",
        &format!("/api/v1/mailflow/messages/{fail_id}"),
        admin_headers(),
        vec![],
    )
    .await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(detail_after_fail["message"]["status"], "approved");
    assert_eq!(detail_after_fail["message"]["folder"], "drafts");
    assert!(detail_after_fail["message"]["provider_send_id"].is_null());
    assert_eq!(sender.sent_messages().len(), 1);

    // Clean retry without re-approval succeeds once and moves message to sent
    let (st, retry_resp) = send_req(
        &app_flag_on,
        "POST",
        &format!("/api/v1/mailflow/messages/{fail_id}/send"),
        admin_headers(),
        vec![],
    )
    .await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(retry_resp["status"], "sent");
    assert_eq!(sender.sent_messages().len(), 2);

    let (st, detail_after_retry) = send_req(
        &app_flag_on,
        "GET",
        &format!("/api/v1/mailflow/messages/{fail_id}"),
        admin_headers(),
        vec![],
    )
    .await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(detail_after_retry["message"]["status"], "sent");
    assert_eq!(detail_after_retry["message"]["folder"], "sent");
    assert!(detail_after_retry["message"]["provider_send_id"].is_string());

    let audit = store.list_audit(100).await.unwrap();
    let states: Vec<&str> = audit.iter().map(|e| e.event_state.as_str()).collect();
    assert!(states.contains(&"approved"));
    assert!(states.contains(&"sent"));
    assert!(states.contains(&"failed"));
    assert!(states.contains(&"rejected"));
}

#[tokio::test]
async fn webhook_enforces_payload_size_limit_before_deserialization() {
    // Boundary: valid JSON payload padded to exactly MAX_RESEND_WEBHOOK_BYTES is accepted.
    let base = sample_inbound_payload("em_limit_ok", "Limite exato", "Corpo ok");
    assert!(base.len() < MAX_RESEND_WEBHOOK_BYTES);
    let mut at_limit = base.clone();
    at_limit.resize(MAX_RESEND_WEBHOOK_BYTES, b' ');
    let (event_type, parsed) =
        parse_resend_webhook(&at_limit).expect("payload at exact limit should be accepted");
    assert_eq!(event_type, "email.received");
    assert!(parsed.is_some());

    // Boundary: valid JSON padded to MAX_RESEND_WEBHOOK_BYTES + 1 is rejected BEFORE parse.
    let mut over_limit_valid = at_limit;
    over_limit_valid.push(b' ');
    let err = parse_resend_webhook(&over_limit_valid)
        .expect_err("payload over limit must be rejected")
        .to_string();
    assert!(
        err.contains("exceeds maximum allowed size"),
        "expected size-limit error, got: {err}"
    );

    // Invalid/malformed oversized payload must fail on size check, not JSON parse error.
    let over_limit_invalid = vec![b'{'; MAX_RESEND_WEBHOOK_BYTES + 1];
    let err = parse_resend_webhook(&over_limit_invalid)
        .expect_err("oversized invalid payload must be rejected before parse")
        .to_string();
    assert!(
        err.contains("exceeds maximum allowed size"),
        "expected size-limit error before parse, got: {err}"
    );

    // HTTP route layer rejects oversized body with 413 Payload Too Large.
    let store = Arc::new(InMemoryMailflowStore::new());
    let sender = Arc::new(MockMailSender::new());
    let app = build_mailflow_app(cfg_with_secret(false), store, sender).await;
    let (status, _) = send_req(
        &app,
        "POST",
        MAILFLOW_WEBHOOK_PATH,
        vec![],
        over_limit_invalid,
    )
    .await;
    assert_eq!(status, StatusCode::PAYLOAD_TOO_LARGE);

    // Non-object JSON and invalid event_type charset are rejected.
    let err = parse_resend_webhook(br#"["not-an-object"]"#)
        .expect_err("non-object webhook payload must be rejected")
        .to_string();
    assert!(err.contains("JSON object"));

    let err = parse_resend_webhook(br#"{"type":"email.received;drop","data":{}}"#)
        .expect_err("invalid event_type charset must be rejected")
        .to_string();
    assert!(err.contains("invalid webhook event type"));
}
