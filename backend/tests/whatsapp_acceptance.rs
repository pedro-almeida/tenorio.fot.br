/*
[PT-BR]: Testes sintéticos de aceitação do gateway WhatsApp IA em modo mock (in-memory e PostgreSQL).
[EN-GB]: Synthetic acceptance tests for the WhatsApp AI gateway in mock mode (in-memory and PostgreSQL).
[AI-CTX]:
@llm-context: Acceptance test suite at backend/tests/whatsapp_acceptance.rs.
@llm-invariant: Strictly synthetic dummy numbers (5500900000xxx), zero real secrets, zero live Meta/OpenAI network calls.
@llm-security: Verifies GET verification, raw-body HMAC-SHA256, idempotency, monotonic statuses, opt-out halt, 24h window, template rules, error retries, admin auth, and secret/PII redaction.
*/

use std::sync::Arc;

use axum::body::Body;
use axum::http::{header, Request, StatusCode};
use axum::Router;
use chrono::{Duration, Utc};
use http_body_util::BodyExt;
use serde_json::{json, Value};
use sqlx::postgres::PgPoolOptions;
use tower::ServiceExt;

use tenorio_zorya_backend::ai::local_noop::LocalDeterministicProvider;
use tenorio_zorya_backend::auth::middleware::{
    LoginRateLimiter, CSRF_HEADER_NAME, SESSION_COOKIE_NAME,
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
use tenorio_zorya_backend::store::postgres::PgGalleryStore;
use tenorio_zorya_backend::store::InMemoryGalleryStore;
use tenorio_zorya_backend::study::store::InMemoryStudyStore;
use tenorio_zorya_backend::whatsapp::models::{
    ConversationDetailResponse, DraftStatus, MessageStatus, OptInStatus, OutboxProcessResponse,
    OutboxStatus, WebhookIngestResponse, WhatsAppAiDraft, WhatsAppConversation, WhatsAppOutboxItem,
};
use tenorio_zorya_backend::whatsapp::postgres::PgWhatsAppStore;
use tenorio_zorya_backend::whatsapp::routes::{WhatsAppGateway, WHATSAPP_WEBHOOK_PATH};
use tenorio_zorya_backend::whatsapp::security::{compute_hub_signature_256, WhatsAppConfig};
use tenorio_zorya_backend::whatsapp::sender::{
    classify_meta_error_code, CloudApiWhatsAppClient, MetaErrorClass, MockWhatsAppSender,
    SendFailure, WhatsAppSender,
};
use tenorio_zorya_backend::whatsapp::store::{InMemoryWhatsAppStore, WhatsAppStore};

const ADMIN_SESSION_TOKEN: &str =
    "cccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccc";
const SYNTHETIC_VERIFY_TOKEN: &str = "synthetic_verify_token_only";
const SYNTHETIC_APP_SECRET: &str = "synthetic_test_app_secret_not_real";
const SYNTHETIC_WA_ID_A: &str = "5500900000011";
const SYNTHETIC_WA_ID_B: &str = "5500900000012";
const SYNTHETIC_WA_ID_OLD: &str = "5500900000013";

async fn test_auth_store() -> Arc<InMemoryAuthStore> {
    let store = Arc::new(InMemoryAuthStore::new());
    let hash = "$argon2id$v=19$m=19456,t=2,p=1$YWFhYWFhYWFhYWFhYWFhYQ$AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA";
    let admin = store
        .create_user("syn-wa-admin", hash, Role::Owner)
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

fn synthetic_config(allow_unsigned_mock: bool) -> WhatsAppConfig {
    WhatsAppConfig {
        enabled: true,
        phase2_enabled: false,
        mock_mode: true,
        live_send_enabled: false,
        allow_unsigned_webhook_mock: allow_unsigned_mock,
        verify_token: Some(SYNTHETIC_VERIFY_TOKEN.to_string()),
        app_secret: Some(SYNTHETIC_APP_SECRET.to_string()),
        access_token: None,
        phone_number_id: "phone_id_synthetic_0001".to_string(),
        waba_id: "waba_synthetic_0001".to_string(),
        graph_api_version: "v21.0".to_string(),
        graph_api_base_url: "https://graph.facebook.com".to_string(),
        max_outbox_attempts: 3,
    }
}

async fn build_test_app(
    config: WhatsAppConfig,
    store: Arc<dyn WhatsAppStore>,
    sender: Arc<MockWhatsAppSender>,
) -> Router {
    let gateway = Arc::new(WhatsAppGateway::new(config, store, sender));
    build_router(AppState {
        store: Arc::new(InMemoryGalleryStore::new()),
        booking: Arc::new(InMemoryBookingStore::new()),
        public_booking: Arc::new(PublicBookingService::default_disabled()),
        catalog: Arc::new(InMemoryCatalogStore::new()),
        catalog_config: CatalogConfig::default(),
        finance: Arc::new(InMemoryFinanceStore::new()),
        inbound: Arc::new(InMemoryInboundStore::new()),
        jobs: Arc::new(InMemoryJobStore::new()),
        study: Arc::new(InMemoryStudyStore::new()),
        whatsapp: gateway,
        auth: test_auth_store().await,
        auth_config: AuthConfig::default(),
        login_limiter: LoginRateLimiter::new(),
        ai: Arc::new(LocalDeterministicProvider),
        ai_enabled: true,
    })
}

async fn send_raw(
    app: &Router,
    method: &str,
    uri: &str,
    headers: Vec<(&str, &str)>,
    body: Vec<u8>,
) -> (StatusCode, String) {
    let mut builder = Request::builder().method(method).uri(uri);
    for (k, v) in headers {
        builder = builder.header(k, v);
    }
    let req = builder.body(Body::from(body)).expect("build request");
    let resp = app.clone().oneshot(req).await.expect("oneshot");
    let status = resp.status();
    let bytes = resp
        .into_body()
        .collect()
        .await
        .expect("collect body")
        .to_bytes();
    (status, String::from_utf8_lossy(&bytes).to_string())
}

async fn send_admin_json(
    app: &Router,
    method: &str,
    uri: &str,
    with_auth: bool,
    with_csrf: bool,
    payload: Option<Value>,
) -> (StatusCode, Value) {
    let mut builder = Request::builder().method(method).uri(uri);
    if with_auth {
        builder = builder.header(
            header::COOKIE,
            format!("{SESSION_COOKIE_NAME}={ADMIN_SESSION_TOKEN}"),
        );
    }
    if with_csrf {
        builder = builder.header(CSRF_HEADER_NAME, "1");
    }
    builder = builder
        .header(header::ORIGIN, "https://tenorio.fot.br")
        .header("sec-fetch-site", "same-origin");
    let body = if let Some(val) = payload {
        builder = builder.header(header::CONTENT_TYPE, "application/json");
        Body::from(val.to_string())
    } else {
        Body::empty()
    };
    let req = builder.body(body).expect("build admin req");
    let resp = app.clone().oneshot(req).await.expect("oneshot");
    let status = resp.status();
    let bytes = resp
        .into_body()
        .collect()
        .await
        .expect("collect body")
        .to_bytes();
    let val = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
    (status, val)
}

fn signed_webhook_payload(value: Value) -> (Vec<u8>, String) {
    let raw = serde_json::to_vec(&value).expect("serialize webhook");
    let sig = compute_hub_signature_256(SYNTHETIC_APP_SECRET, &raw);
    (raw, sig)
}

fn make_message_webhook(messages: Vec<Value>) -> Value {
    json!({
        "object": "whatsapp_business_account",
        "entry": [{
            "id": "waba_synthetic_0001",
            "changes": [{
                "field": "messages",
                "value": {
                    "messaging_product": "whatsapp",
                    "metadata": {
                        "display_phone_number": "5500900000001",
                        "phone_number_id": "phone_id_synthetic_0001"
                    },
                    "messages": messages
                }
            }]
        }]
    })
}

fn make_status_webhook(wamid: &str, status: &str, ts: i64) -> Value {
    json!({
        "object": "whatsapp_business_account",
        "entry": [{
            "id": "waba_synthetic_0001",
            "changes": [{
                "field": "messages",
                "value": {
                    "messaging_product": "whatsapp",
                    "metadata": {
                        "display_phone_number": "5500900000001",
                        "phone_number_id": "phone_id_synthetic_0001"
                    },
                    "statuses": [{
                        "id": wamid,
                        "status": status,
                        "timestamp": ts.to_string(),
                        "recipient_id": SYNTHETIC_WA_ID_A
                    }]
                }
            }]
        }]
    })
}

async fn run_full_whatsapp_gateway_assertions(
    store: Arc<dyn WhatsAppStore>,
    sender: Arc<MockWhatsAppSender>,
) {
    // 0. Config Debug redaction & CloudApiWhatsAppClient default-OFF guard
    let cfg = synthetic_config(false);
    let debug_str = format!("{cfg:?}");
    assert!(!debug_str.contains(SYNTHETIC_VERIFY_TOKEN));
    assert!(!debug_str.contains(SYNTHETIC_APP_SECRET));
    assert!(debug_str.contains("[REDACTED]"));

    let disabled_client = CloudApiWhatsAppClient::from_config(cfg.clone());
    assert!(!disabled_client.is_live_enabled());
    let disabled_err = disabled_client
        .send_payload(&json!({"type": "text"}))
        .await
        .expect_err("live send must fail closed when disabled");
    assert_eq!(disabled_err.class, MetaErrorClass::Disabled);
    assert_eq!(classify_meta_error_code(130429), MetaErrorClass::RateLimit);
    assert_eq!(
        classify_meta_error_code(131047),
        MetaErrorClass::Outside24hWindow
    );

    let app = build_test_app(cfg, Arc::clone(&store), Arc::clone(&sender)).await;

    // 1. GET Webhook verification: valid, invalid token, invalid mode, missing params
    let (status, body) = send_raw(
        &app,
        "GET",
        &format!(
            "{WHATSAPP_WEBHOOK_PATH}?hub.mode=subscribe&hub.verify_token={SYNTHETIC_VERIFY_TOKEN}&hub.challenge=9876543210_syn"
        ),
        vec![],
        vec![],
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body, "9876543210_syn");

    let (status, _) = send_raw(
        &app,
        "GET",
        &format!(
            "{WHATSAPP_WEBHOOK_PATH}?hub.mode=subscribe&hub.verify_token=wrong_token&hub.challenge=123"
        ),
        vec![],
        vec![],
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);

    let (status, _) = send_raw(
        &app,
        "GET",
        &format!(
            "{WHATSAPP_WEBHOOK_PATH}?hub.mode=unsubscribe&hub.verify_token={SYNTHETIC_VERIFY_TOKEN}&hub.challenge=123"
        ),
        vec![],
        vec![],
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);

    let (status, _) = send_raw(
        &app,
        "GET",
        &format!("{WHATSAPP_WEBHOOK_PATH}?hub.mode=subscribe"),
        vec![],
        vec![],
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);

    // 2. POST Signature validation: missing, invalid, raw-body tamper rejected with 401
    let now_ts = Utc::now().timestamp();
    let first_msg = make_message_webhook(vec![json!({
        "from": SYNTHETIC_WA_ID_A,
        "id": "wamid.SYN_TEXT_0001",
        "timestamp": now_ts.to_string(),
        "type": "text",
        "text": { "body": "Ola, quero saber o preco do ensaio fotografico." }
    })]);
    let (raw_body, valid_sig) = signed_webhook_payload(first_msg);

    let (status, _) = send_raw(
        &app,
        "POST",
        WHATSAPP_WEBHOOK_PATH,
        vec![("content-type", "application/json")],
        raw_body.clone(),
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);

    let (status, _) = send_raw(
        &app,
        "POST",
        WHATSAPP_WEBHOOK_PATH,
        vec![
            ("content-type", "application/json"),
            (
                "x-hub-signature-256",
                "sha256=0000000000000000000000000000000000000000000000000000000000000000",
            ),
        ],
        raw_body.clone(),
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);

    // Raw body tampered by 1 trailing space must fail HMAC verification
    let mut tampered = raw_body.clone();
    tampered.push(b' ');
    let (status, _) = send_raw(
        &app,
        "POST",
        WHATSAPP_WEBHOOK_PATH,
        vec![
            ("content-type", "application/json"),
            ("x-hub-signature-256", &valid_sig),
        ],
        tampered,
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);

    // 3. Valid signed POST ingests message & creates pending_approval draft (zero auto-send)
    let (status, body) = send_raw(
        &app,
        "POST",
        WHATSAPP_WEBHOOK_PATH,
        vec![
            ("content-type", "application/json"),
            ("x-hub-signature-256", &valid_sig),
        ],
        raw_body.clone(),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let ingest: WebhookIngestResponse = serde_json::from_str(&body).expect("decode ingest");
    assert_eq!(ingest.processed_messages, 1);
    assert_eq!(ingest.drafts_created, 1);
    assert!(sender.sent_messages().is_empty(), "AI must never auto-send");

    // 4. Duplicate webhook replay is idempotent (0 new messages, 0 new drafts)
    let (status, body) = send_raw(
        &app,
        "POST",
        WHATSAPP_WEBHOOK_PATH,
        vec![
            ("content-type", "application/json"),
            ("x-hub-signature-256", &valid_sig),
        ],
        raw_body,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let dup_ingest: WebhookIngestResponse = serde_json::from_str(&body).expect("decode dup");
    assert_eq!(dup_ingest.processed_messages, 0);
    assert_eq!(dup_ingest.duplicate_messages, 1);
    assert_eq!(dup_ingest.drafts_created, 0);

    // 5. All supported message types + unknown type ignored with 200 OK
    let multi_types = make_message_webhook(vec![
        json!({ "from": SYNTHETIC_WA_ID_A, "id": "wamid.SYN_IMG_001", "timestamp": now_ts.to_string(), "type": "image", "image": { "id": "media_img_1", "mime_type": "image/jpeg", "caption": "Foto ref" } }),
        json!({ "from": SYNTHETIC_WA_ID_A, "id": "wamid.SYN_AUD_001", "timestamp": now_ts.to_string(), "type": "audio", "audio": { "id": "media_aud_1", "voice": true } }),
        json!({ "from": SYNTHETIC_WA_ID_A, "id": "wamid.SYN_DOC_001", "timestamp": now_ts.to_string(), "type": "document", "document": { "id": "media_doc_1", "filename": "roteiro.pdf" } }),
        json!({ "from": SYNTHETIC_WA_ID_A, "id": "wamid.SYN_LOC_001", "timestamp": now_ts.to_string(), "type": "location", "location": { "latitude": -3.73, "longitude": -38.52, "name": "Parque" } }),
        json!({ "from": SYNTHETIC_WA_ID_A, "id": "wamid.SYN_CNT_001", "timestamp": now_ts.to_string(), "type": "contacts", "contacts": [{ "name": { "formatted_name": "Contato Sintetico" } }] }),
        json!({ "from": SYNTHETIC_WA_ID_A, "id": "wamid.SYN_INT_BTN", "timestamp": now_ts.to_string(), "type": "interactive", "interactive": { "type": "button_reply", "button_reply": { "id": "btn_1", "title": "Quero agendar" } } }),
        json!({ "from": SYNTHETIC_WA_ID_A, "id": "wamid.SYN_INT_LST", "timestamp": now_ts.to_string(), "type": "interactive", "interactive": { "type": "list_reply", "list_reply": { "id": "lst_1", "title": "Retrato" } } }),
        json!({ "from": SYNTHETIC_WA_ID_A, "id": "wamid.SYN_BTN_001", "timestamp": now_ts.to_string(), "type": "button", "button": { "text": "Confirmar", "payload": "confirm_yes" } }),
        json!({ "from": SYNTHETIC_WA_ID_A, "id": "wamid.SYN_UNK_001", "timestamp": now_ts.to_string(), "type": "sticker_unknown_future" }),
    ]);
    let (raw_multi, sig_multi) = signed_webhook_payload(multi_types);
    let (status, body) = send_raw(
        &app,
        "POST",
        WHATSAPP_WEBHOOK_PATH,
        vec![
            ("content-type", "application/json"),
            ("x-hub-signature-256", &sig_multi),
        ],
        raw_multi,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let multi_res: WebhookIngestResponse = serde_json::from_str(&body).expect("decode multi");
    assert_eq!(multi_res.processed_messages, 8);
    assert_eq!(multi_res.ignored_events, 1);

    // 6. Malformed JSON returns controlled 400 Bad Request
    let malformed = b"{not valid json".to_vec();
    let sig_mal = compute_hub_signature_256(SYNTHETIC_APP_SECRET, &malformed);
    let (status, _) = send_raw(
        &app,
        "POST",
        WHATSAPP_WEBHOOK_PATH,
        vec![
            ("content-type", "application/json"),
            ("x-hub-signature-256", &sig_mal),
        ],
        malformed,
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);

    // 7. Admin auth guard (401 without session, 403 without CSRF on mutations)
    let (status, _) = send_admin_json(
        &app,
        "GET",
        "/api/v1/whatsapp/conversations",
        false,
        false,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);

    let (status, list_val) = send_admin_json(
        &app,
        "GET",
        "/api/v1/whatsapp/conversations",
        true,
        false,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    // Ensure raw wa_id_target is NEVER serialized in admin responses
    assert!(!list_val.to_string().contains(SYNTHETIC_WA_ID_A));
    let convs: Vec<WhatsAppConversation> = serde_json::from_value(list_val).expect("decode convs");
    assert_eq!(convs.len(), 1);
    let conv_a = &convs[0];
    assert_eq!(conv_a.wa_id_masked, "***0011");

    // Get conversation detail
    let (status, detail_val) = send_admin_json(
        &app,
        "GET",
        &format!("/api/v1/whatsapp/conversations/{}", conv_a.conversation_id),
        true,
        false,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let detail: ConversationDetailResponse =
        serde_json::from_value(detail_val).expect("decode detail");
    assert!(detail.within_24h_window);
    assert!(!detail.drafts.is_empty());
    let draft = detail
        .drafts
        .iter()
        .find(|d| d.intent == "pricing_inquiry")
        .expect("pricing draft");
    assert_eq!(draft.status, DraftStatus::PendingApproval);

    // Enqueueing unapproved draft must fail with 409 Conflict
    let (status, _) = send_admin_json(
        &app,
        "POST",
        &format!("/api/v1/whatsapp/drafts/{}/enqueue", draft.draft_id),
        true,
        true,
        Some(json!({})),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT);

    // Approve draft with edited text (CSRF required)
    let (status, _) = send_admin_json(
        &app,
        "POST",
        &format!("/api/v1/whatsapp/drafts/{}/decide", draft.draft_id),
        true,
        false,
        Some(json!({ "decision": "approve" })),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);

    let (status, decided_val) = send_admin_json(
        &app,
        "POST",
        &format!("/api/v1/whatsapp/drafts/{}/decide", draft.draft_id),
        true,
        true,
        Some(json!({
            "decision": "approve",
            "edited_text": "Ola! Nossos ensaios possuem valores visiveis no site oficial."
        })),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let decided: WhatsAppAiDraft = serde_json::from_value(decided_val).expect("decode decided");
    assert_eq!(decided.status, DraftStatus::Approved);
    assert_eq!(decided.reviewed_by.as_deref(), Some("syn-wa-admin"));

    // Enqueue approved draft (idempotent: first 201, second 200 with same outbox_id)
    let (status, outbox_val) = send_admin_json(
        &app,
        "POST",
        &format!("/api/v1/whatsapp/drafts/{}/enqueue", draft.draft_id),
        true,
        true,
        Some(json!({})),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    let outbox_item: WhatsAppOutboxItem =
        serde_json::from_value(outbox_val).expect("decode outbox");
    assert_eq!(outbox_item.status, OutboxStatus::Queued);
    assert_eq!(
        outbox_item.payload_json["to"].as_str(),
        Some(SYNTHETIC_WA_ID_A)
    );

    let (status, outbox_dup_val) = send_admin_json(
        &app,
        "POST",
        &format!("/api/v1/whatsapp/drafts/{}/enqueue", draft.draft_id),
        true,
        true,
        Some(json!({})),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let outbox_dup: WhatsAppOutboxItem =
        serde_json::from_value(outbox_dup_val).expect("decode outbox dup");
    assert_eq!(outbox_dup.outbox_id, outbox_item.outbox_id);

    // 8. Outbox retry on transient Meta rate-limit (130429), then success on next attempt
    sender.inject_failure(SendFailure::from_meta_code(130429, "rate limit"));
    let (status, proc1_val) = send_admin_json(
        &app,
        "POST",
        "/api/v1/whatsapp/outbox/process",
        true,
        true,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let proc1: OutboxProcessResponse = serde_json::from_value(proc1_val).expect("decode proc1");
    assert_eq!(proc1.retried_failed, 1);
    assert_eq!(proc1.sent_mock, 0);

    let (status, proc2_val) = send_admin_json(
        &app,
        "POST",
        "/api/v1/whatsapp/outbox/process",
        true,
        true,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let proc2: OutboxProcessResponse = serde_json::from_value(proc2_val).expect("decode proc2");
    assert_eq!(proc2.sent_mock, 1);
    let dispatched = sender.sent_messages();
    assert_eq!(dispatched.len(), 1);
    let out_wamid = dispatched[0].provider_message_id.clone();

    // 9. Status monotonicity: delivered -> read -> out-of-order delivered (ignored!)
    for (st, ts, expected_applied) in [
        ("delivered", now_ts + 10, 1usize),
        ("read", now_ts + 20, 1usize),
        ("delivered", now_ts + 30, 0usize),
        ("sent", now_ts + 40, 0usize),
    ] {
        let (raw_st, sig_st) = signed_webhook_payload(make_status_webhook(&out_wamid, st, ts));
        let (status, body) = send_raw(
            &app,
            "POST",
            WHATSAPP_WEBHOOK_PATH,
            vec![
                ("content-type", "application/json"),
                ("x-hub-signature-256", &sig_st),
            ],
            raw_st,
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        let res: WebhookIngestResponse = serde_json::from_str(&body).expect("decode status");
        assert_eq!(res.processed_statuses, expected_applied);
    }
    let msgs = store
        .list_messages(conv_a.conversation_id)
        .await
        .expect("list msgs");
    let out_msg = msgs
        .iter()
        .find(|m| m.wamid == out_wamid)
        .expect("outbound msg");
    assert_eq!(out_msg.status, MessageStatus::Read);

    // 10. Opt-out stops AI draft generation immediately
    let opt_out_wh = make_message_webhook(vec![json!({
        "from": SYNTHETIC_WA_ID_B,
        "id": "wamid.SYN_OPTOUT_001",
        "timestamp": now_ts.to_string(),
        "type": "text",
        "text": { "body": "SAIR" }
    })]);
    let (raw_oo, sig_oo) = signed_webhook_payload(opt_out_wh);
    let (status, body) = send_raw(
        &app,
        "POST",
        WHATSAPP_WEBHOOK_PATH,
        vec![
            ("content-type", "application/json"),
            ("x-hub-signature-256", &sig_oo),
        ],
        raw_oo,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let oo_res: WebhookIngestResponse = serde_json::from_str(&body).expect("decode opt-out");
    assert_eq!(oo_res.processed_messages, 1);
    assert_eq!(oo_res.drafts_created, 0);

    // 11. Outside 24h window: free-form text forbidden, approved template allowed only with opt-in
    let old_ts = (Utc::now() - Duration::hours(26)).timestamp();
    let old_wh = make_message_webhook(vec![json!({
        "from": SYNTHETIC_WA_ID_OLD,
        "id": "wamid.SYN_OLD_001",
        "timestamp": old_ts.to_string(),
        "type": "text",
        "text": { "body": "Quero falar sobre agenda" }
    })]);
    let (raw_old, sig_old) = signed_webhook_payload(old_wh);
    let (status, _) = send_raw(
        &app,
        "POST",
        WHATSAPP_WEBHOOK_PATH,
        vec![
            ("content-type", "application/json"),
            ("x-hub-signature-256", &sig_old),
        ],
        raw_old,
    )
    .await;
    assert_eq!(status, StatusCode::OK);

    let all_convs = store.list_conversations().await.expect("list convs");
    let conv_old = all_convs
        .iter()
        .find(|c| c.wa_id_masked == "***0013")
        .expect("old conv");
    let old_drafts = store
        .list_drafts(conv_old.conversation_id)
        .await
        .expect("old drafts");
    let old_draft = &old_drafts[0];

    // Approve old draft
    let (status, _) = send_admin_json(
        &app,
        "POST",
        &format!("/api/v1/whatsapp/drafts/{}/decide", old_draft.draft_id),
        true,
        true,
        Some(json!({ "decision": "approve" })),
    )
    .await;
    assert_eq!(status, StatusCode::OK);

    // Free-form text outside 24h -> 403 Forbidden
    let (status, _) = send_admin_json(
        &app,
        "POST",
        &format!("/api/v1/whatsapp/drafts/{}/enqueue", old_draft.draft_id),
        true,
        true,
        Some(json!({})),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);

    // Template without opt-in -> 403 Forbidden
    let (status, _) = send_admin_json(
        &app,
        "POST",
        &format!("/api/v1/whatsapp/drafts/{}/enqueue", old_draft.draft_id),
        true,
        true,
        Some(json!({ "template_name": "tenorio_retorno_aprovado" })),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);

    // Record explicit opt-in -> template enqueue succeeds (201)
    let (status, _) = send_admin_json(
        &app,
        "PATCH",
        &format!(
            "/api/v1/whatsapp/conversations/{}/opt-in",
            conv_old.conversation_id
        ),
        true,
        true,
        Some(json!({ "opt_in_status": OptInStatus::OptedIn })),
    )
    .await;
    assert_eq!(status, StatusCode::OK);

    let (status, tpl_outbox_val) = send_admin_json(
        &app,
        "POST",
        &format!("/api/v1/whatsapp/drafts/{}/enqueue", old_draft.draft_id),
        true,
        true,
        Some(json!({
            "template_name": "tenorio_retorno_aprovado",
            "template_language": "pt_BR",
            "template_params": ["Cliente Sintetico"]
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    let tpl_outbox: WhatsAppOutboxItem =
        serde_json::from_value(tpl_outbox_val).expect("decode tpl outbox");
    assert_eq!(tpl_outbox.payload_json["type"].as_str(), Some("template"));
}

#[tokio::test]
async fn whatsapp_gateway_in_memory_acceptance() {
    let store = Arc::new(InMemoryWhatsAppStore::new());
    let sender = Arc::new(MockWhatsAppSender::new());
    run_full_whatsapp_gateway_assertions(store, sender).await;
}

#[tokio::test]
async fn whatsapp_gateway_unsigned_mock_bypass_requires_explicit_flag() {
    let store = Arc::new(InMemoryWhatsAppStore::new());
    let sender = Arc::new(MockWhatsAppSender::new());
    let app = build_test_app(synthetic_config(true), store, sender).await;

    let now_ts = Utc::now().timestamp();
    let wh = make_message_webhook(vec![json!({
        "from": SYNTHETIC_WA_ID_A,
        "id": "wamid.SYN_BYPASS_001",
        "timestamp": now_ts.to_string(),
        "type": "text",
        "text": { "body": "Teste bypass mock explicito" }
    })]);
    let raw = serde_json::to_vec(&wh).expect("serialize");
    let (status, _) = send_raw(
        &app,
        "POST",
        WHATSAPP_WEBHOOK_PATH,
        vec![("content-type", "application/json")],
        raw,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
}

#[tokio::test]
async fn whatsapp_gateway_absent_secret_fails_closed_without_bypass() {
    let store = Arc::new(InMemoryWhatsAppStore::new());
    let sender = Arc::new(MockWhatsAppSender::new());
    let mut cfg = synthetic_config(false);
    cfg.app_secret = None;
    let app = build_test_app(cfg, store.clone(), sender).await;

    let now_ts = Utc::now().timestamp();
    let wh = make_message_webhook(vec![json!({
        "from": SYNTHETIC_WA_ID_A,
        "id": "wamid.SYN_FAIL_CLOSED_001",
        "timestamp": now_ts.to_string(),
        "type": "text",
        "text": { "body": "Unsigned webhook must fail closed" }
    })]);
    let raw = serde_json::to_vec(&wh).expect("serialize");
    let (status, _) = send_raw(
        &app,
        "POST",
        WHATSAPP_WEBHOOK_PATH,
        vec![("content-type", "application/json")],
        raw,
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    let conversations = store
        .list_conversations()
        .await
        .expect("list conversations");
    assert!(
        conversations.is_empty(),
        "unsigned webhook must not be processed"
    );
}

#[tokio::test]
async fn whatsapp_gateway_postgres_when_database_url_set() {
    let Ok(database_url) = std::env::var("DATABASE_URL") else {
        eprintln!("SKIP: whatsapp_gateway_postgres_when_database_url_set (DATABASE_URL not set)");
        return;
    };
    let pool = PgPoolOptions::new()
        .max_connections(3)
        .connect(&database_url)
        .await
        .expect("connect to postgres");
    let gallery_store = PgGalleryStore::new(pool.clone());
    gallery_store.migrate().await.expect("run migrations");

    sqlx::query(
        "TRUNCATE TABLE whatsapp_audit_log, whatsapp_outbox, whatsapp_ai_drafts, whatsapp_webhook_events, whatsapp_messages, whatsapp_conversations CASCADE",
    )
    .execute(&pool)
    .await
    .expect("truncate whatsapp tables");

    let store = Arc::new(PgWhatsAppStore::new(pool));
    let sender = Arc::new(MockWhatsAppSender::new());
    run_full_whatsapp_gateway_assertions(store, sender).await;
}

fn make_call_webhook(calls: Vec<Value>) -> Value {
    json!({
        "object": "whatsapp_business_account",
        "entry": [{
            "id": "waba_synthetic_0001",
            "changes": [{
                "field": "calls",
                "value": {
                    "messaging_product": "whatsapp",
                    "metadata": {
                        "display_phone_number": "5500900000001",
                        "phone_number_id": "phone_id_synthetic_0001"
                    },
                    "calls": calls
                }
            }]
        }]
    })
}

fn assert_no_callback_suggestion(draft_text: &str) {
    let lower = draft_text.to_lowercase();
    for forbidden in [
        "ligar de volta",
        "retorno por telefone",
        "retornar a ligação",
        "retornar a ligacao",
        "agendar uma ligação",
        "agendar uma ligacao",
        "te ligo",
        "posso ligar",
    ] {
        assert!(
            !lower.contains(forbidden),
            "deflection draft must not suggest a phone call (found '{forbidden}'): {draft_text}"
        );
    }
}

#[tokio::test]
async fn phase1_audio_and_call_create_text_only_deflection_drafts() {
    let store: Arc<dyn WhatsAppStore> = Arc::new(InMemoryWhatsAppStore::new());
    let sender = Arc::new(MockWhatsAppSender::new());
    let app = build_test_app(
        synthetic_config(false),
        Arc::clone(&store),
        Arc::clone(&sender),
    )
    .await;
    let now_ts = Utc::now().timestamp();

    // 1. Inbound audio message
    let audio_wh = make_message_webhook(vec![json!({
        "from": SYNTHETIC_WA_ID_A,
        "id": "wamid.SYN_PHASE1_AUDIO_001",
        "timestamp": now_ts.to_string(),
        "type": "audio",
        "audio": { "id": "media_aud_syn_1", "voice": true }
    })]);
    let (raw_audio, sig_audio) = signed_webhook_payload(audio_wh);
    let (status, _) = send_raw(
        &app,
        "POST",
        WHATSAPP_WEBHOOK_PATH,
        vec![
            ("content-type", "application/json"),
            ("x-hub-signature-256", &sig_audio),
        ],
        raw_audio,
    )
    .await;
    assert_eq!(status, StatusCode::OK);

    // 2. Inbound call event (field=calls)
    let call_wh = make_call_webhook(vec![json!({
        "id": "wacid.SYN_PHASE1_CALL_001",
        "from": SYNTHETIC_WA_ID_B,
        "timestamp": now_ts.to_string(),
        "event": "connect",
        "direction": "USER_INITIATED"
    })]);
    let (raw_call, sig_call) = signed_webhook_payload(call_wh);
    let (status, body) = send_raw(
        &app,
        "POST",
        WHATSAPP_WEBHOOK_PATH,
        vec![
            ("content-type", "application/json"),
            ("x-hub-signature-256", &sig_call),
        ],
        raw_call,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let call_ingest: WebhookIngestResponse =
        serde_json::from_str(&body).expect("decode call ingest");
    assert_eq!(call_ingest.processed_messages, 1);
    assert_eq!(call_ingest.drafts_created, 1);

    let convs = store.list_conversations().await.expect("list convs");
    let conv_audio = convs
        .iter()
        .find(|c| c.wa_id_masked == "***0011")
        .expect("audio conv");
    let audio_draft = store
        .list_drafts(conv_audio.conversation_id)
        .await
        .expect("audio drafts")
        .into_iter()
        .next()
        .expect("audio draft");
    assert_eq!(audio_draft.intent, "audio_deflection");
    assert_eq!(audio_draft.status, DraftStatus::PendingApproval);
    assert!(audio_draft.draft_text.contains("assistente automatizado"));
    assert!(audio_draft.draft_text.contains("não sou o Pedro"));
    assert!(audio_draft.draft_text.contains("texto"));
    assert_no_callback_suggestion(&audio_draft.draft_text);

    let conv_call = convs
        .iter()
        .find(|c| c.wa_id_masked == "***0012")
        .expect("call conv");
    let call_draft = store
        .list_drafts(conv_call.conversation_id)
        .await
        .expect("call drafts")
        .into_iter()
        .next()
        .expect("call draft");
    assert_eq!(call_draft.intent, "call_deflection");
    assert_eq!(call_draft.status, DraftStatus::PendingApproval);
    assert!(call_draft.draft_text.contains("assistente automatizado"));
    assert!(call_draft.draft_text.contains("não sou o Pedro"));
    assert!(call_draft.draft_text.contains("texto"));
    assert_no_callback_suggestion(&call_draft.draft_text);

    // Zero outbound sends in shadow mode
    assert!(sender.sent_messages().is_empty());
}

#[tokio::test]
async fn phase1_catalog_pricing_inquiry_references_canonical_catalog_without_confirming() {
    let store: Arc<dyn WhatsAppStore> = Arc::new(InMemoryWhatsAppStore::new());
    let sender = Arc::new(MockWhatsAppSender::new());
    let app = build_test_app(
        synthetic_config(false),
        Arc::clone(&store),
        Arc::clone(&sender),
    )
    .await;
    let now_ts = Utc::now().timestamp();

    let pricing_wh = make_message_webhook(vec![json!({
        "from": SYNTHETIC_WA_ID_A,
        "id": "wamid.SYN_PHASE1_CATALOG_001",
        "timestamp": now_ts.to_string(),
        "type": "text",
        "text": { "body": "Quais sao os pacotes e precos do ensaio?" }
    })]);
    let (raw, sig) = signed_webhook_payload(pricing_wh);
    let (status, _) = send_raw(
        &app,
        "POST",
        WHATSAPP_WEBHOOK_PATH,
        vec![
            ("content-type", "application/json"),
            ("x-hub-signature-256", &sig),
        ],
        raw,
    )
    .await;
    assert_eq!(status, StatusCode::OK);

    let convs = store.list_conversations().await.expect("list convs");
    let conv = &convs[0];
    let drafts = store
        .list_drafts(conv.conversation_id)
        .await
        .expect("list drafts");
    let draft = &drafts[0];

    assert_eq!(draft.intent, "pricing_inquiry");
    assert_eq!(draft.status, DraftStatus::PendingApproval);
    assert!(draft.draft_text.contains("assistente automatizado"));
    assert!(draft.draft_text.contains("não sou o Pedro"));
    // Canonical seed catalog items and prices from CatalogSnapshot::approved_seed
    assert!(draft.draft_text.contains("Essencial"));
    assert!(draft.draft_text.contains("R$ 299,90"));
    assert!(draft.draft_text.contains("R$ 329,90"));
    assert!(draft.draft_text.contains("Completo"));
    assert!(draft.draft_text.contains("R$ 449,90"));
    assert!(draft.draft_text.contains("Premium"));
    assert!(draft.draft_text.contains("R$ 599,90"));
    assert!(draft.draft_text.contains("Foto extra tratada"));
    // Explicit non-confirmation disclaimer
    assert!(draft
        .draft_text
        .contains("não confirma datas, descontos, reservas, contratos nem pagamentos"));

    let audit = store
        .list_audit(conv.conversation_id)
        .await
        .expect("list audit");
    let created_audit = audit
        .iter()
        .find(|e| e.action == "draft_created_pending_approval")
        .expect("draft audit");
    assert_eq!(
        created_audit.details_json["catalog_source"].as_str(),
        Some("catalog_store:get_public_catalog")
    );
    assert_eq!(
        created_audit.details_json["catalog_version"].as_i64(),
        Some(1)
    );
    assert!(sender.sent_messages().is_empty());
}

#[tokio::test]
async fn phase1_sender_hard_blocks_on_recipient_or_text_hash_mismatch() {
    use tenorio_zorya_backend::whatsapp::models::{build_text_message_payload, OutboxPayloadKind};
    use tenorio_zorya_backend::whatsapp::security::{compute_approval_hash, verify_approval_hash};
    use tenorio_zorya_backend::whatsapp::store::EnqueueOutboxInput;

    // Direct 1-char sensitivity check on the deterministic hash lock
    let base_text = "Olá! Sou um assistente automatizado da Tenório Fotografias.";
    let h = compute_approval_hash(SYNTHETIC_WA_ID_A, base_text);
    assert!(verify_approval_hash(SYNTHETIC_WA_ID_A, base_text, &h));
    assert!(!verify_approval_hash(
        "5500900000010", // 1 digit changed
        base_text,
        &h
    ));
    assert!(!verify_approval_hash(
        SYNTHETIC_WA_ID_A,
        "Olá! Sou um assistente automatizado da Tenório Fotografias!", // 1 char changed
        &h
    ));

    // Case A: tampered message text (single character difference)
    {
        let store: Arc<dyn WhatsAppStore> = Arc::new(InMemoryWhatsAppStore::new());
        let sender = Arc::new(MockWhatsAppSender::new());
        let app = build_test_app(
            synthetic_config(false),
            Arc::clone(&store),
            Arc::clone(&sender),
        )
        .await;
        let now_ts = Utc::now().timestamp();

        let wh = make_message_webhook(vec![json!({
            "from": SYNTHETIC_WA_ID_A,
            "id": "wamid.SYN_LOCK_TEXT_001",
            "timestamp": now_ts.to_string(),
            "type": "text",
            "text": { "body": "Oi" }
        })]);
        let (raw, sig) = signed_webhook_payload(wh);
        let (status, _) = send_raw(
            &app,
            "POST",
            WHATSAPP_WEBHOOK_PATH,
            vec![
                ("content-type", "application/json"),
                ("x-hub-signature-256", &sig),
            ],
            raw,
        )
        .await;
        assert_eq!(status, StatusCode::OK);

        let conv = store.list_conversations().await.expect("convs").remove(0);
        let draft = store
            .list_drafts(conv.conversation_id)
            .await
            .expect("drafts")
            .remove(0);

        let approved_text = "Mensagem aprovada exatamente assim.";
        let (status, _) = send_admin_json(
            &app,
            "POST",
            &format!("/api/v1/whatsapp/drafts/{}/decide", draft.draft_id),
            true,
            true,
            Some(json!({ "decision": "approve", "edited_text": approved_text })),
        )
        .await;
        assert_eq!(status, StatusCode::OK);

        // Tamper by 1 character ('!' instead of '.') directly in outbox payload
        let tampered_payload =
            build_text_message_payload(SYNTHETIC_WA_ID_A, "Mensagem aprovada exatamente assim!");
        let (item, _) = store
            .enqueue_outbox_idempotent(EnqueueOutboxInput {
                conversation_id: conv.conversation_id,
                draft_id: draft.draft_id,
                payload_kind: OutboxPayloadKind::Text,
                template_name: None,
                payload_json: tampered_payload,
                max_attempts: 3,
            })
            .await
            .expect("enqueue tampered");

        let (status, proc_val) = send_admin_json(
            &app,
            "POST",
            "/api/v1/whatsapp/outbox/process",
            true,
            true,
            None,
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        let proc_res: OutboxProcessResponse =
            serde_json::from_value(proc_val).expect("decode proc");
        assert_eq!(proc_res.sent_mock, 0);
        assert_eq!(proc_res.dead_lettered, 1);
        assert!(
            sender.sent_messages().is_empty(),
            "sender must never be invoked when text hash mismatches"
        );
        let outbox = store
            .list_outbox_for_conversation(conv.conversation_id)
            .await
            .expect("list outbox");
        assert_eq!(outbox[0].outbox_id, item.outbox_id);
        assert_eq!(outbox[0].status, OutboxStatus::DeadLetter);
        assert_eq!(
            outbox[0].last_error_code.as_deref(),
            Some("APPROVAL_HASH_MISMATCH")
        );
    }

    // Case B: tampered recipient (single digit difference)
    {
        let store: Arc<dyn WhatsAppStore> = Arc::new(InMemoryWhatsAppStore::new());
        let sender = Arc::new(MockWhatsAppSender::new());
        let app = build_test_app(
            synthetic_config(false),
            Arc::clone(&store),
            Arc::clone(&sender),
        )
        .await;
        let now_ts = Utc::now().timestamp();

        let wh = make_message_webhook(vec![json!({
            "from": SYNTHETIC_WA_ID_A,
            "id": "wamid.SYN_LOCK_RECIP_001",
            "timestamp": now_ts.to_string(),
            "type": "text",
            "text": { "body": "Oi" }
        })]);
        let (raw, sig) = signed_webhook_payload(wh);
        let (status, _) = send_raw(
            &app,
            "POST",
            WHATSAPP_WEBHOOK_PATH,
            vec![
                ("content-type", "application/json"),
                ("x-hub-signature-256", &sig),
            ],
            raw,
        )
        .await;
        assert_eq!(status, StatusCode::OK);

        let conv = store.list_conversations().await.expect("convs").remove(0);
        let draft = store
            .list_drafts(conv.conversation_id)
            .await
            .expect("drafts")
            .remove(0);

        let approved_text = "Mensagem aprovada para destinatario exato.";
        let (status, _) = send_admin_json(
            &app,
            "POST",
            &format!("/api/v1/whatsapp/drafts/{}/decide", draft.draft_id),
            true,
            true,
            Some(json!({ "decision": "approve", "edited_text": approved_text })),
        )
        .await;
        assert_eq!(status, StatusCode::OK);

        let tampered_payload = build_text_message_payload("5500900000010", approved_text);
        store
            .enqueue_outbox_idempotent(EnqueueOutboxInput {
                conversation_id: conv.conversation_id,
                draft_id: draft.draft_id,
                payload_kind: OutboxPayloadKind::Text,
                template_name: None,
                payload_json: tampered_payload,
                max_attempts: 3,
            })
            .await
            .expect("enqueue tampered recipient");

        let (status, proc_val) = send_admin_json(
            &app,
            "POST",
            "/api/v1/whatsapp/outbox/process",
            true,
            true,
            None,
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        let proc_res: OutboxProcessResponse =
            serde_json::from_value(proc_val).expect("decode proc");
        assert_eq!(proc_res.sent_mock, 0);
        assert_eq!(proc_res.dead_lettered, 1);
        assert!(
            sender.sent_messages().is_empty(),
            "sender must never be invoked when recipient mismatches"
        );
        let outbox = store
            .list_outbox_for_conversation(conv.conversation_id)
            .await
            .expect("list outbox");
        assert_eq!(outbox[0].status, OutboxStatus::DeadLetter);
        assert_eq!(
            outbox[0].last_error_code.as_deref(),
            Some("APPROVAL_RECIPIENT_MISMATCH")
        );
    }
}

#[tokio::test]
async fn phase1_send_gates_remain_locked_by_default() {
    let cfg = WhatsAppConfig::default();
    assert!(!cfg.enabled, "WHATSAPP_ENABLED must default to false");
    assert!(cfg.mock_mode, "WHATSAPP_MOCK_MODE must default to true");
    assert!(
        !cfg.live_send_enabled,
        "WHATSAPP_LIVE_SEND_ENABLED must default to false"
    );
    assert!(
        !cfg.phase2_enabled,
        "WHATSAPP_PHASE2_ENABLED must default to false"
    );
    assert!(
        !cfg.phase2_gate_open(),
        "phase2_gate_open must remain false by default"
    );

    let client = CloudApiWhatsAppClient::from_config(cfg);
    assert!(!client.is_live_enabled());
    let err = client
        .send_payload(&json!({"type": "text"}))
        .await
        .expect_err("live send must never fire with default gates");
    assert_eq!(err.class, MetaErrorClass::Disabled);
}
