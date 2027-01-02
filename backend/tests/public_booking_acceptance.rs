/*
[PT-BR]: Suíte completa de testes sintéticos do fluxo público de reserva cobrindo preços no servidor, consentimento explícito SIM/NÃO, menor/responsável, flags default-OFF, idempotência, segurança de webhooks, fora de ordem, varredura de expiração, redaction de logs e reversibilidade PostgreSQL.
[EN-GB]: Comprehensive synthetic acceptance test suite for the public booking flow covering server pricing, explicit SIM/NÃO consent, minor/guardian enforcement, default-OFF gates, idempotency, webhook security, out-of-order replays, expiration sweeps, log redaction, and PostgreSQL migration reversibility.
[AI-CTX]:
@llm-context: Integration test suite at backend/tests/public_booking_acceptance.rs.
@llm-invariant: Zero real charges, zero real people, zero real CPFs or credentials; runs full assertions against both InMemoryPublicBookingStore and live PostgreSQL PgPublicBookingStore.
@llm-security: Asserts constant-time HMAC rejection, active payment_check requirement, tampered client price resistance, and zero PII/secret leakage in captured logs.
*/

use std::sync::{Arc, Mutex};

use axum::body::Body;
use axum::http::{Method, Request, StatusCode};
use chrono::{DateTime, Duration, TimeZone, Utc};
use http_body_util::BodyExt;
use serde_json::{json, Value};
use sqlx::postgres::PgPoolOptions;
use tower::ServiceExt;

use tenorio_zorya_backend::ai::local_noop::LocalDeterministicProvider;
use tenorio_zorya_backend::auth::middleware::LoginRateLimiter;
use tenorio_zorya_backend::auth::models::AuthConfig;
use tenorio_zorya_backend::auth::store::InMemoryAuthStore;
use tenorio_zorya_backend::booking::store::InMemoryBookingStore;
use tenorio_zorya_backend::catalog::models::CatalogConfig;
use tenorio_zorya_backend::catalog::store::InMemoryCatalogStore;
use tenorio_zorya_backend::finance::store::InMemoryFinanceStore;
use tenorio_zorya_backend::jobs::store::InMemoryJobStore;
use tenorio_zorya_backend::public_booking::models::{
    DepositCaptureMethod, PackageCode, PublicBookingConfig,
};
use tenorio_zorya_backend::public_booking::postgres::PgPublicBookingStore;
use tenorio_zorya_backend::public_booking::providers::calendar::MockCalendarProvider;
use tenorio_zorya_backend::public_booking::providers::infinitepay::InfinitePayAdapter;
use tenorio_zorya_backend::public_booking::providers::mocks::{
    MockPaymentProvider, MockSignatureProvider,
};
use tenorio_zorya_backend::public_booking::providers::{
    hmac_sha256, CheckoutLinkRequest, ContractCheckStatus, PaymentCheckOutput, SignerRole,
};
use tenorio_zorya_backend::public_booking::redaction::{BookingLogger, CapturedBookingLogSink};
use tenorio_zorya_backend::public_booking::service::PublicBookingService;
use tenorio_zorya_backend::public_booking::store::{
    InMemoryPublicBookingStore, PublicBookingStore,
};
use tenorio_zorya_backend::routes::{build_router, AppState};
use tenorio_zorya_backend::store::postgres::PgGalleryStore;
use tenorio_zorya_backend::store::InMemoryGalleryStore;
use tenorio_zorya_backend::study::store::InMemoryStudyStore;

const SYN_WEBHOOK_SECRET: &str = "syn-test-autentique-hmac-secret-7722";
const SYN_AUTENTIQUE_API_KEY: &str = "syn-test-autentique-api-key-9911";
const SYN_INFINITEPAY_API_KEY: &str = "inchk_syn_test_infinitepay_key_5533";

#[derive(Clone)]
struct ManualClock {
    now: Arc<Mutex<DateTime<Utc>>>,
}

impl ManualClock {
    fn new(initial: DateTime<Utc>) -> Self {
        Self {
            now: Arc::new(Mutex::new(initial)),
        }
    }

    fn advance(&self, delta: Duration) {
        let mut guard = self.now.lock().expect("clock lock");
        *guard += delta;
    }

    fn current(&self) -> DateTime<Utc> {
        *self.now.lock().expect("clock lock")
    }

    fn as_fn(&self) -> Arc<dyn Fn() -> DateTime<Utc> + Send + Sync> {
        let cloned = self.clone();
        Arc::new(move || cloned.current())
    }
}

struct TestHarness {
    app: axum::Router,
    service: Arc<PublicBookingService>,
    sig_mock: Arc<MockSignatureProvider>,
    pay_mock: Arc<MockPaymentProvider>,
    logs: CapturedBookingLogSink,
    clock: ManualClock,
}

fn enabled_test_config(pix_discount_bps: Option<i32>) -> PublicBookingConfig {
    PublicBookingConfig {
        booking_public_enabled: true,
        autentique_enabled: true,
        autentique_polling_enabled: true,
        autentique_sandbox: true,
        autentique_api_url: "https://sandbox.example.invalid/graphql".to_string(),
        autentique_api_key: Some(SYN_AUTENTIQUE_API_KEY.to_string()),
        autentique_webhook_secret: Some(SYN_WEBHOOK_SECRET.to_string()),
        infinitepay_enabled: true,
        infinitepay_api_base_url: "https://checkout.example.invalid".to_string(),
        infinitepay_handle: Some("syn_tenorio_handle".to_string()),
        infinitepay_api_key: Some(SYN_INFINITEPAY_API_KEY.to_string()),
        infinitepay_pix_discount_bps: pix_discount_bps,
        infinitepay_assured_installments: 0,
        google_calendar_enabled: false,
        google_calendar_api_base_url: "https://calendar.example.invalid/calendar/v3".to_string(),
        google_calendar_id: None,
        google_calendar_name: "Fotografias".to_string(),
        google_calendar_timezone: "America/Fortaleza".to_string(),
        google_calendar_service_account_json: None,
        public_base_url: "https://tenorio.example.invalid".to_string(),
        hold_signature_ttl_hours: 24,
        hold_deposit_ttl_hours: 24,
        expiration_sweep_enabled: false,
        delivery_email_enabled: false,
    }
}

fn build_harness(config: PublicBookingConfig, store: Arc<dyn PublicBookingStore>) -> TestHarness {
    let initial = Utc
        .with_ymd_and_hms(2026, 12, 23, 12, 0, 0)
        .single()
        .expect("valid fixed timestamp");
    let clock = ManualClock::new(initial);
    let sig_mock = Arc::new(MockSignatureProvider::new(SYN_WEBHOOK_SECRET));
    let pay_mock = Arc::new(MockPaymentProvider::new());
    let logs = CapturedBookingLogSink::new();
    let logger = BookingLogger::new(Arc::new(logs.clone()), config.configured_secrets());
    let service = Arc::new(
        PublicBookingService::new(config, store, sig_mock.clone(), pay_mock.clone(), logger)
            .with_clock(clock.as_fn()),
    );
    let app = build_router(AppState {
        store: Arc::new(InMemoryGalleryStore::new()),
        booking: Arc::new(InMemoryBookingStore::new()),
        public_booking: service.clone(),
        catalog: Arc::new(InMemoryCatalogStore::new()),
        catalog_config: CatalogConfig::default(),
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
        auth: Arc::new(InMemoryAuthStore::new()),
        auth_config: AuthConfig::default(),
        login_limiter: LoginRateLimiter::new(),
        ai: Arc::new(LocalDeterministicProvider),
        ai_enabled: false,
    });
    TestHarness {
        app,
        service,
        sig_mock,
        pay_mock,
        logs,
        clock,
    }
}

async fn send_req(
    app: &axum::Router,
    method: Method,
    uri: &str,
    headers: &[(&str, &str)],
    raw_body: Option<String>,
) -> (StatusCode, Value) {
    let mut builder = Request::builder()
        .method(method)
        .uri(uri)
        .header("origin", "https://tenorio.fot.br")
        .header("sec-fetch-site", "same-origin");
    for (k, v) in headers {
        builder = builder.header(*k, *v);
    }
    let req = match raw_body {
        Some(b) => builder
            .header("content-type", "application/json")
            .body(Body::from(b))
            .expect("build request with body"),
        None => builder.body(Body::empty()).expect("build empty request"),
    };
    let resp = app.clone().oneshot(req).await.expect("oneshot request");
    let status = resp.status();
    let bytes = resp
        .into_body()
        .collect()
        .await
        .expect("collect body")
        .to_bytes();
    let parsed = serde_json::from_slice::<Value>(&bytes).unwrap_or_else(|_| json!({}));
    (status, parsed)
}

fn sign_autentique_body(raw_body: &str) -> String {
    let mac = hmac_sha256(SYN_WEBHOOK_SECRET.as_bytes(), raw_body.as_bytes());
    format!("sha256={}", hex::encode(mac))
}

fn adult_hold_payload(idem_key: &str, package_code: &str, slot_iso: &str, consent: &str) -> Value {
    json!({
        "idempotency_key": idem_key,
        "package_code": package_code,
        "service_kind": "Retrato profissional",
        "city": "Juazeiro do Norte",
        "slot_start_at": slot_iso,
        "client_name": "Cliente Sintético Adulto",
        "client_cpf": "000.111.222-33",
        "client_email": "adulto.sintetico@example.invalid",
        "client_phone": "(88) 99900-1122",
        "client_birth_date": "1998-05-14",
        "terms_accepted": true,
        "image_use_consent": consent
    })
}

/// 4. Mandatory Test: All feature flags default to OFF (`503` safe response when disabled, zero external calls).
#[tokio::test]
async fn all_feature_flags_default_to_off_with_zero_external_calls() {
    let default_cfg = PublicBookingConfig::default();
    assert!(!default_cfg.booking_public_enabled);
    assert!(!default_cfg.autentique_enabled);
    assert!(!default_cfg.infinitepay_enabled);
    assert!(!default_cfg.expiration_sweep_enabled);

    let harness = build_harness(default_cfg, Arc::new(InMemoryPublicBookingStore::new()));

    // Public config endpoint returns non-secret booleans = false and authoritative package cents.
    let (cfg_status, cfg_body) =
        send_req(&harness.app, Method::GET, "/api/booking/config", &[], None).await;
    assert_eq!(cfg_status, StatusCode::OK);
    assert_eq!(cfg_body["booking_public_enabled"], false);
    assert_eq!(cfg_body["autentique_enabled"], false);
    assert_eq!(cfg_body["infinitepay_enabled"], false);
    assert!(cfg_body.get("autentique_api_key").is_none());
    assert!(cfg_body.get("infinitepay_api_key").is_none());

    // All action and webhook endpoints fail closed (503) with zero provider calls.
    let payload = adult_hold_payload("idem-off-1", "essencial", "2027-01-15T14:00:00Z", "SIM");
    let (hold_status, _) = send_req(
        &harness.app,
        Method::POST,
        "/api/booking/holds",
        &[],
        Some(payload.to_string()),
    )
    .await;
    assert_eq!(hold_status, StatusCode::SERVICE_UNAVAILABLE);

    let dummy_id = "00000000-0000-0000-0000-000000000001";
    for (method, path) in [
        (Method::GET, format!("/api/booking/holds/{dummy_id}")),
        (
            Method::POST,
            format!("/api/booking/holds/{dummy_id}/contract"),
        ),
        (
            Method::POST,
            format!("/api/booking/holds/{dummy_id}/checkout"),
        ),
        (Method::POST, "/api/booking/webhooks/autentique".to_string()),
        (
            Method::POST,
            "/api/booking/webhooks/infinitepay".to_string(),
        ),
    ] {
        let (st, _) = send_req(&harness.app, method, &path, &[], Some("{}".to_string())).await;
        assert_eq!(
            st,
            StatusCode::SERVICE_UNAVAILABLE,
            "expected 503 on {path}"
        );
    }

    assert_eq!(harness.sig_mock.create_call_count(), 0);
    assert_eq!(harness.pay_mock.create_call_count(), 0);
    assert_eq!(harness.pay_mock.check_call_count(), 0);
}

/// 1. Mandatory Test: Server-side pricing calculation ignores tampered client prices/amounts/discounts
///    and enforces 50% CARD deposit rule on InfinitePay payload.
#[tokio::test]
async fn server_pricing_ignores_tampered_client_amounts_and_uses_50_percent_card_deposit() {
    let harness = build_harness(
        enabled_test_config(Some(909)), // 9.09% Pix discount configured
        Arc::new(InMemoryPublicBookingStore::new()),
    );

    let cases = [
        (
            "essencial",
            29_990i64,
            32_990i64,
            16_495i64,
            "2027-01-10T10:00:00Z",
        ),
        (
            "completo",
            44_990i64,
            49_990i64,
            24_995i64,
            "2027-01-11T10:00:00Z",
        ),
        (
            "premium",
            59_990i64,
            65_990i64,
            32_995i64,
            "2027-01-12T10:00:00Z",
        ),
    ];

    for (code, expected_pix, expected_card, expected_deposit, slot) in cases {
        let mut tampered = adult_hold_payload(&format!("idem-price-{code}"), code, slot, "NÃO");
        tampered["price"] = json!(1);
        tampered["price_cents"] = json!(100);
        tampered["pix_price_cents"] = json!(100);
        tampered["card_price_cents"] = json!(100);
        tampered["deposit_cents"] = json!(50);
        tampered["amount"] = json!(50);
        tampered["amount_cents"] = json!(50);
        tampered["discount"] = json!(99);
        tampered["discount_percent"] = json!(99.9);

        let (status, body) = send_req(
            &harness.app,
            Method::POST,
            "/api/booking/holds",
            &[],
            Some(tampered.to_string()),
        )
        .await;
        assert_eq!(status, StatusCode::CREATED);
        assert_eq!(body["catalog_pix_cents"], expected_pix);
        assert_eq!(body["catalog_card_cents"], expected_card);
        assert_eq!(body["expected_deposit_cents"], expected_deposit);
        assert_eq!(body["extra_photo_cents"], 1_000);

        let booking_id = body["booking_id"].as_str().expect("booking_id");
        let (chk_status, _) = send_req(
            &harness.app,
            Method::POST,
            &format!("/api/booking/holds/{booking_id}/checkout"),
            &[],
            Some("{}".to_string()),
        )
        .await;
        assert_eq!(chk_status, StatusCode::OK);
    }

    // Verify every checkout link sent to PaymentProvider used exact 50% CARD cents (never Pix cents).
    let checkouts = harness.pay_mock.recorded_checkouts();
    assert_eq!(checkouts.len(), 3);
    assert_eq!(checkouts[0].deposit_amount_cents, 16_495);
    assert_eq!(checkouts[1].deposit_amount_cents, 24_995);
    assert_eq!(checkouts[2].deposit_amount_cents, 32_995);

    // Also verify InfinitePayAdapter JSON body builder sets single_payment=true, valid_until, and options.discounts.pix.
    let adapter = InfinitePayAdapter::from_config(harness.service.config()).expect("build adapter");
    let built_json = adapter
        .build_links_payload(&CheckoutLinkRequest {
            booking_id: checkouts[0].booking_id,
            order_nsu: checkouts[0].order_nsu.clone(),
            item_description: "Synthetic Deposit".to_string(),
            deposit_amount_cents: checkouts[0].deposit_amount_cents,
            hold_expires_at: checkouts[0].hold_expires_at,
            redirect_url: checkouts[0].redirect_url.clone(),
            webhook_url: checkouts[0].webhook_url.clone(),
            pix_discount_bps: Some(909),
            assured_installments: 0,
            customer_name: "Cliente Sintético".to_string(),
            customer_email: "adulto.sintetico@example.invalid".to_string(),
            customer_phone: "88999001122".to_string(),
        })
        .expect("build links JSON");
    assert_eq!(built_json["items"][0]["price"], 16_495);
    assert_eq!(built_json["options"]["single_payment"], true);
    assert_eq!(
        built_json["options"]["valid_until"],
        checkouts[0].hold_expires_at.to_rfc3339()
    );
    assert_eq!(built_json["options"]["discounts"]["pix"], 9.09);
    let _ = PackageCode::Essencial;
}

/// 2. Mandatory Test: Image-use consent rejects missing/unset/invalid value and persists SIM/NÃO separately with timestamp.
#[tokio::test]
async fn image_use_consent_rejects_missing_and_persists_sim_nao_separately_with_timestamp() {
    let harness = build_harness(
        enabled_test_config(None),
        Arc::new(InMemoryPublicBookingStore::new()),
    );

    // Missing field
    let mut missing = adult_hold_payload(
        "idem-consent-missing",
        "essencial",
        "2027-01-20T10:00:00Z",
        "SIM",
    );
    missing.as_object_mut().unwrap().remove("image_use_consent");
    let (st_missing, _) = send_req(
        &harness.app,
        Method::POST,
        "/api/booking/holds",
        &[],
        Some(missing.to_string()),
    )
    .await;
    assert_eq!(st_missing, StatusCode::BAD_REQUEST);

    // Explicit null
    let mut null_consent = adult_hold_payload(
        "idem-consent-null",
        "essencial",
        "2027-01-20T10:00:00Z",
        "SIM",
    );
    null_consent["image_use_consent"] = Value::Null;
    let (st_null, _) = send_req(
        &harness.app,
        Method::POST,
        "/api/booking/holds",
        &[],
        Some(null_consent.to_string()),
    )
    .await;
    assert_eq!(st_null, StatusCode::BAD_REQUEST);

    // Invalid boolean or empty string (must be explicit SIM/yes or NÃO/no)
    for bad in [json!(""), json!("talvez"), json!(true)] {
        let mut invalid = adult_hold_payload(
            "idem-consent-bad",
            "essencial",
            "2027-01-20T10:00:00Z",
            "SIM",
        );
        invalid["image_use_consent"] = bad;
        let (st_bad, _) = send_req(
            &harness.app,
            Method::POST,
            "/api/booking/holds",
            &[],
            Some(invalid.to_string()),
        )
        .await;
        assert!(
            st_bad == StatusCode::BAD_REQUEST || st_bad == StatusCode::UNPROCESSABLE_ENTITY,
            "unexpected status {st_bad} for invalid consent"
        );
    }

    // Explicit SIM -> persisted as "yes" with independent timestamp alongside terms_accepted
    let sim_payload = adult_hold_payload(
        "idem-consent-sim",
        "essencial",
        "2027-01-21T10:00:00Z",
        "SIM",
    );
    let (st_sim, body_sim) = send_req(
        &harness.app,
        Method::POST,
        "/api/booking/holds",
        &[],
        Some(sim_payload.to_string()),
    )
    .await;
    assert_eq!(st_sim, StatusCode::CREATED);
    assert_eq!(body_sim["image_use_consent"], "yes");
    assert!(body_sim["image_use_consent_at"].as_str().is_some());
    assert_eq!(body_sim["terms_accepted"], true);
    assert!(body_sim["terms_accepted_at"].as_str().is_some());

    // Explicit NÃO -> persisted as "no" with independent timestamp
    let nao_payload = adult_hold_payload(
        "idem-consent-nao",
        "completo",
        "2027-01-22T10:00:00Z",
        "NÃO",
    );
    let (st_nao, body_nao) = send_req(
        &harness.app,
        Method::POST,
        "/api/booking/holds",
        &[],
        Some(nao_payload.to_string()),
    )
    .await;
    assert_eq!(st_nao, StatusCode::CREATED);
    assert_eq!(body_nao["image_use_consent"], "no");
    assert!(body_nao["image_use_consent_at"].as_str().is_some());
}

/// 3. Mandatory Test: Minor booking (< 18 on server clock) rejects missing guardian and includes guardian signer when valid.
#[tokio::test]
async fn minor_booking_requires_legal_guardian_and_includes_guardian_contract_signer() {
    let harness = build_harness(
        enabled_test_config(None),
        Arc::new(InMemoryPublicBookingStore::new()),
    );

    // Server clock is 2026-12-23 -> birth date 2010-06-15 is 16 years old (< 18).
    let mut minor_no_guardian = adult_hold_payload(
        "idem-minor-missing",
        "completo",
        "2027-02-01T14:00:00Z",
        "NÃO",
    );
    minor_no_guardian["client_birth_date"] = json!("2010-06-15");
    let (st_reject, body_reject) = send_req(
        &harness.app,
        Method::POST,
        "/api/booking/holds",
        &[],
        Some(minor_no_guardian.to_string()),
    )
    .await;
    assert_eq!(st_reject, StatusCode::BAD_REQUEST);
    assert!(body_reject["error"]
        .as_str()
        .unwrap_or("")
        .contains("guardian"));

    // Reject when guardian shares the minor's own CPF or lacks contact info.
    let mut minor_same_cpf = minor_no_guardian.clone();
    minor_same_cpf["idempotency_key"] = json!("idem-minor-same-cpf");
    minor_same_cpf["guardian"] = json!({
        "name": "Responsável Sintético",
        "cpf": "000.111.222-33",
        "email": "guardiao.sintetico@example.invalid",
        "relationship": "mãe"
    });
    let (st_same_cpf, _) = send_req(
        &harness.app,
        Method::POST,
        "/api/booking/holds",
        &[],
        Some(minor_same_cpf.to_string()),
    )
    .await;
    assert_eq!(st_same_cpf, StatusCode::BAD_REQUEST);

    // Valid minor + synthetic legal guardian -> succeeds and includes LegalGuardian in contract signers.
    let mut minor_valid = minor_no_guardian;
    minor_valid["idempotency_key"] = json!("idem-minor-valid");
    minor_valid["guardian"] = json!({
        "name": "Responsável Sintético",
        "cpf": "444.555.666-77",
        "email": "guardiao.sintetico@example.invalid",
        "phone": "88988112233",
        "relationship": "mãe"
    });
    let (st_ok, body_ok) = send_req(
        &harness.app,
        Method::POST,
        "/api/booking/holds",
        &[],
        Some(minor_valid.to_string()),
    )
    .await;
    assert_eq!(st_ok, StatusCode::CREATED);
    assert_eq!(body_ok["is_minor"], true);
    assert_eq!(body_ok["guardian_required_and_recorded"], true);
    // Ensure public response never leaks client or guardian CPF!
    let serialized_resp = body_ok.to_string();
    assert!(!serialized_resp.contains("44455566677"));
    assert!(!serialized_resp.contains("00011122233"));

    let booking_id = body_ok["booking_id"].as_str().expect("booking_id");
    let (st_contract, contract_resp) = send_req(
        &harness.app,
        Method::POST,
        &format!("/api/booking/holds/{booking_id}/contract"),
        &[],
        Some("{}".to_string()),
    )
    .await;
    assert_eq!(st_contract, StatusCode::OK);
    assert_eq!(contract_resp["booking_status"], "pending_signature");

    let recorded = harness.sig_mock.recorded_requests();
    assert_eq!(recorded.len(), 1);
    assert!(recorded[0].is_minor);
    assert!(
        recorded[0].signers.iter().any(
            |s| s.role == SignerRole::LegalGuardian && s.relationship.as_deref() == Some("mãe")
        ),
        "expected LegalGuardian signer in contract request"
    );
}

/// Core reusable test runner covering Mandatory Tests 5, 6, 7, 8, and 9 against ANY `PublicBookingStore`
/// (executed against both `InMemoryPublicBookingStore` and live PostgreSQL `PgPublicBookingStore`).
async fn run_full_state_machine_and_security_suite(store: Arc<dyn PublicBookingStore>) {
    let harness = build_harness(enabled_test_config(None), store);

    // --- 5. Idempotency: duplicate booking/contract/checkout returns existing record with 1 provider call ---
    let hold_payload =
        adult_hold_payload("idem-flow-001", "essencial", "2027-03-01T14:00:00Z", "SIM");
    let (st1, b1) = send_req(
        &harness.app,
        Method::POST,
        "/api/booking/holds",
        &[("idempotency-key", "idem-flow-001")],
        Some(hold_payload.to_string()),
    )
    .await;
    assert_eq!(st1, StatusCode::CREATED);
    let booking_id = b1["booking_id"].as_str().unwrap().to_string();
    let order_nsu = b1["order_nsu"].as_str().unwrap().to_string();

    // Exact duplicate hold creation -> 200 OK with same booking_id and order_nsu
    let (st2, b2) = send_req(
        &harness.app,
        Method::POST,
        "/api/booking/holds",
        &[("idempotency-key", "idem-flow-001")],
        Some(hold_payload.to_string()),
    )
    .await;
    assert_eq!(st2, StatusCode::OK);
    assert_eq!(b2["booking_id"], booking_id);
    assert_eq!(b2["order_nsu"], order_nsu);

    // Same idempotency_key with mutated package -> 409 Conflict
    let mut mutated_same_idem = hold_payload.clone();
    mutated_same_idem["package_code"] = json!("premium");
    let (st_conflict, _) = send_req(
        &harness.app,
        Method::POST,
        "/api/booking/holds",
        &[],
        Some(mutated_same_idem.to_string()),
    )
    .await;
    assert_eq!(st_conflict, StatusCode::CONFLICT);

    // Duplicate contract creation -> single SignatureProvider call
    for _ in 0..2 {
        let (st_c, bc) = send_req(
            &harness.app,
            Method::POST,
            &format!("/api/booking/holds/{booking_id}/contract"),
            &[("idempotency-key", "idem-contract-001")],
            Some(json!({ "idempotency_key": "idem-contract-001" }).to_string()),
        )
        .await;
        assert_eq!(st_c, StatusCode::OK);
        assert_eq!(bc["booking_status"], "pending_signature");
    }
    assert_eq!(harness.sig_mock.create_call_count(), 1);

    // Duplicate checkout creation -> single PaymentProvider call
    for _ in 0..2 {
        let (st_p, bp) = send_req(
            &harness.app,
            Method::POST,
            &format!("/api/booking/holds/{booking_id}/checkout"),
            &[("idempotency-key", "idem-checkout-001")],
            Some(json!({ "idempotency_key": "idem-checkout-001" }).to_string()),
        )
        .await;
        assert_eq!(st_p, StatusCode::OK);
        assert_eq!(bp["payment_status"], "pending");
    }
    assert_eq!(harness.pay_mock.create_call_count(), 1);

    let stored = harness
        .service
        .store()
        .get_booking(booking_id.parse().unwrap())
        .await
        .unwrap()
        .unwrap();
    let doc_id = stored.autentique_document_id.clone().unwrap();
    let slug = stored.infinitepay_slug.clone().unwrap();

    // --- 6a. Webhook security: Autentique rejects missing and invalid HMAC signature ---
    let signed_wh_body = json!({
        "id": "aut-evt-001",
        "event": "document.finished",
        "document_id": doc_id
    })
    .to_string();

    let (st_no_hmac, _) = send_req(
        &harness.app,
        Method::POST,
        "/api/booking/webhooks/autentique",
        &[],
        Some(signed_wh_body.clone()),
    )
    .await;
    assert_eq!(st_no_hmac, StatusCode::UNAUTHORIZED);

    let (st_bad_hmac, _) = send_req(
        &harness.app,
        Method::POST,
        "/api/booking/webhooks/autentique",
        &[(
            "x-autentique-signature",
            "sha256=0000000000000000000000000000000000000000000000000000000000000000",
        )],
        Some(signed_wh_body.clone()),
    )
    .await;
    assert_eq!(st_bad_hmac, StatusCode::UNAUTHORIZED);

    // Valid HMAC wakes active API check; transitions pending_signature -> awaiting_deposit once confirmed
    harness
        .sig_mock
        .set_contract_check_status(&doc_id, ContractCheckStatus::FullySigned);
    let valid_sig = sign_autentique_body(&signed_wh_body);
    let (st_good_hmac, wh_ack1) = send_req(
        &harness.app,
        Method::POST,
        "/api/booking/webhooks/autentique",
        &[("x-autentique-signature", &valid_sig)],
        Some(signed_wh_body.clone()),
    )
    .await;
    assert_eq!(st_good_hmac, StatusCode::OK);
    assert_eq!(wh_ack1["duplicate"], false);
    assert_eq!(wh_ack1["booking_status"], "awaiting_deposit");

    // Duplicate Autentique webhook -> 200 OK, duplicate=true, single transition
    let (st_dup_aut, wh_ack_dup) = send_req(
        &harness.app,
        Method::POST,
        "/api/booking/webhooks/autentique",
        &[("x-autentique-signature", &valid_sig)],
        Some(signed_wh_body),
    )
    .await;
    assert_eq!(st_dup_aut, StatusCode::OK);
    assert_eq!(wh_ack_dup["duplicate"], true);
    assert_eq!(wh_ack_dup["booking_status"], "awaiting_deposit");

    // --- 6b. InfinitePay webhook alone does NOT confirm when payment_check returns paid: false ---
    let spoofed_inf_wh = json!({
        "invoice_slug": slug,
        "order_nsu": order_nsu,
        "transaction_nsu": "syn-tx-unpaid-001",
        "paid": true,
        "amount": 16_495,
        "paid_amount": 16_495,
        "capture_method": "pix"
    })
    .to_string();
    let (st_spoof, spoof_ack) = send_req(
        &harness.app,
        Method::POST,
        "/api/booking/webhooks/infinitepay",
        &[],
        Some(spoofed_inf_wh),
    )
    .await;
    assert_eq!(st_spoof, StatusCode::OK);
    assert_eq!(spoof_ack["booking_status"], "awaiting_deposit");

    // --- 7. signed then paid + paid_amount > amount (installment fee pass-through) -> confirmed ---
    harness.pay_mock.set_payment_check_response(
        &order_nsu,
        "syn-tx-card-001",
        &slug,
        PaymentCheckOutput {
            success: true,
            paid: true,
            order_nsu: Some(order_nsu.clone()),
            amount_cents: 16_495,
            paid_amount_cents: 18_140, // installment fee pass-through > amount
            installments: Some(6),
            capture_method: DepositCaptureMethod::CreditCard,
            receipt_url: Some("https://receipt.example.invalid/r-001".to_string()),
        },
    );

    let real_inf_wh = json!({
        "invoice_slug": slug,
        "order_nsu": order_nsu,
        "transaction_nsu": "syn-tx-card-001",
        "amount": 16_495,
        "paid_amount": 18_140,
        "installments": 6,
        "capture_method": "credit_card",
        "receipt_url": "https://receipt.example.invalid/r-001"
    })
    .to_string();
    let check_calls_before = harness.pay_mock.check_call_count();
    let (st_paid, paid_ack) = send_req(
        &harness.app,
        Method::POST,
        "/api/booking/webhooks/infinitepay",
        &[],
        Some(real_inf_wh.clone()),
    )
    .await;
    assert_eq!(st_paid, StatusCode::OK);
    assert_eq!(paid_ack["duplicate"], false);
    assert_eq!(paid_ack["booking_status"], "confirmed");
    assert_eq!(harness.pay_mock.check_call_count(), check_calls_before + 1);

    // Duplicate InfinitePay webhook -> 200 OK, duplicate=true, zero extra payment_check calls, no regression
    let (st_paid_dup, paid_dup_ack) = send_req(
        &harness.app,
        Method::POST,
        "/api/booking/webhooks/infinitepay",
        &[],
        Some(real_inf_wh),
    )
    .await;
    assert_eq!(st_paid_dup, StatusCode::OK);
    assert_eq!(paid_dup_ack["duplicate"], true);
    assert_eq!(paid_dup_ack["booking_status"], "confirmed");
    assert_eq!(harness.pay_mock.check_call_count(), check_calls_before + 1);

    // Verify exact deposit_paid_cents and deposit_capture_method were persisted
    let (_, confirmed_view) = send_req(
        &harness.app,
        Method::GET,
        &format!("/api/booking/holds/{booking_id}"),
        &[],
        None,
    )
    .await;
    assert_eq!(confirmed_view["booking_status"], "confirmed");
    assert_eq!(confirmed_view["deposit_paid_cents"], 18_140);
    assert_eq!(confirmed_view["deposit_capture_method"], "credit_card");

    // --- 7b. Out-of-order: `paid` before `signed` -> `manual_review` (NEVER `confirmed`) ---
    let ooo_payload = adult_hold_payload("idem-ooo-002", "completo", "2027-03-02T14:00:00Z", "NÃO");
    let (_, ooo_hold) = send_req(
        &harness.app,
        Method::POST,
        "/api/booking/holds",
        &[],
        Some(ooo_payload.to_string()),
    )
    .await;
    let ooo_id = ooo_hold["booking_id"].as_str().unwrap().to_string();
    let ooo_nsu = ooo_hold["order_nsu"].as_str().unwrap().to_string();

    send_req(
        &harness.app,
        Method::POST,
        &format!("/api/booking/holds/{ooo_id}/contract"),
        &[],
        Some("{}".to_string()),
    )
    .await;
    send_req(
        &harness.app,
        Method::POST,
        &format!("/api/booking/holds/{ooo_id}/checkout"),
        &[],
        Some("{}".to_string()),
    )
    .await;

    let ooo_rec = harness
        .service
        .store()
        .get_booking(ooo_id.parse().unwrap())
        .await
        .unwrap()
        .unwrap();
    let ooo_doc = ooo_rec.autentique_document_id.unwrap();
    let ooo_slug = ooo_rec.infinitepay_slug.unwrap();

    harness.pay_mock.set_payment_check_response(
        &ooo_nsu,
        "syn-tx-ooo-002",
        &ooo_slug,
        PaymentCheckOutput {
            success: true,
            paid: true,
            order_nsu: Some(ooo_nsu.clone()),
            amount_cents: 24_995,
            paid_amount_cents: 24_995,
            installments: Some(1),
            capture_method: DepositCaptureMethod::Pix,
            receipt_url: None,
        },
    );

    let ooo_pay_wh = json!({
        "invoice_slug": ooo_slug,
        "order_nsu": ooo_nsu,
        "transaction_nsu": "syn-tx-ooo-002"
    })
    .to_string();
    let (_, ooo_pay_ack) = send_req(
        &harness.app,
        Method::POST,
        "/api/booking/webhooks/infinitepay",
        &[],
        Some(ooo_pay_wh),
    )
    .await;
    assert_eq!(ooo_pay_ack["booking_status"], "manual_review");

    // Even if Autentique API confirms signed late after manual_review, sticky manual_review never auto-confirms!
    harness
        .sig_mock
        .set_contract_check_status(&ooo_doc, ContractCheckStatus::FullySigned);
    let late_sign_body = json!({
        "id": "aut-evt-ooo-late",
        "event": "document.finished",
        "document_id": ooo_doc
    })
    .to_string();
    let late_sig = sign_autentique_body(&late_sign_body);
    let (_, late_sign_ack) = send_req(
        &harness.app,
        Method::POST,
        "/api/booking/webhooks/autentique",
        &[("x-autentique-signature", &late_sig)],
        Some(late_sign_body),
    )
    .await;
    assert_eq!(late_sign_ack["booking_status"], "manual_review");

    // --- 8. Expiration sweep releases unpaid/unsigned (and signed+unpaid) holds without releasing confirmed ---
    let exp_slot = "2027-03-05T10:00:00Z";
    let exp_payload = adult_hold_payload("idem-exp-003", "premium", exp_slot, "NÃO");
    let (st_exp_create, exp_hold) = send_req(
        &harness.app,
        Method::POST,
        "/api/booking/holds",
        &[],
        Some(exp_payload.to_string()),
    )
    .await;
    assert_eq!(st_exp_create, StatusCode::CREATED);
    let exp_id = exp_hold["booking_id"].as_str().unwrap().to_string();
    let exp_nsu = exp_hold["order_nsu"].as_str().unwrap().to_string();

    // Sign contract on exp_id so it is `awaiting_deposit` (`contract_status = signed`, unpaid)
    send_req(
        &harness.app,
        Method::POST,
        &format!("/api/booking/holds/{exp_id}/contract"),
        &[],
        Some("{}".to_string()),
    )
    .await;
    send_req(
        &harness.app,
        Method::POST,
        &format!("/api/booking/holds/{exp_id}/checkout"),
        &[],
        Some("{}".to_string()),
    )
    .await;
    let exp_rec_before = harness
        .service
        .store()
        .get_booking(exp_id.parse().unwrap())
        .await
        .unwrap()
        .unwrap();
    let exp_doc = exp_rec_before.autentique_document_id.unwrap();
    let exp_slug = exp_rec_before.infinitepay_slug.unwrap();

    harness
        .sig_mock
        .set_contract_check_status(&exp_doc, ContractCheckStatus::FullySigned);
    let exp_sign_body = json!({
        "id": "aut-evt-exp-sign",
        "event": "document.finished",
        "document_id": exp_doc
    })
    .to_string();
    let exp_sig = sign_autentique_body(&exp_sign_body);
    send_req(
        &harness.app,
        Method::POST,
        "/api/booking/webhooks/autentique",
        &[("x-autentique-signature", &exp_sig)],
        Some(exp_sign_body),
    )
    .await;

    // Before sweep, overlapping booking on `exp_slot` is blocked (409 Conflict).
    let competing_before =
        adult_hold_payload("idem-competing-before", "essencial", exp_slot, "NÃO");
    let (st_comp_before, _) = send_req(
        &harness.app,
        Method::POST,
        "/api/booking/holds",
        &[],
        Some(competing_before.to_string()),
    )
    .await;
    assert_eq!(st_comp_before, StatusCode::CONFLICT);

    // Advance clock 30 hours past deposit TTL and run expiration sweep.
    harness.clock.advance(Duration::hours(30));
    let sweep_report = harness
        .service
        .run_expiration_sweep()
        .await
        .expect("run expiration sweep");
    assert_eq!(sweep_report.expired_count, 1);
    assert_eq!(sweep_report.expired_booking_ids[0].to_string(), exp_id);

    // Expired hold moved to `expired` while preserving `contract_status == "signed"`!
    let (_, exp_after_view) = send_req(
        &harness.app,
        Method::GET,
        &format!("/api/booking/holds/{exp_id}"),
        &[],
        None,
    )
    .await;
    assert_eq!(exp_after_view["booking_status"], "expired");
    assert_eq!(exp_after_view["contract_status"], "signed");

    // Confirmed booking (`booking_id` on 2027-03-01T14:00:00Z) was NOT expired and still blocks its slot!
    let (_, confirmed_after_sweep) = send_req(
        &harness.app,
        Method::GET,
        &format!("/api/booking/holds/{booking_id}"),
        &[],
        None,
    )
    .await;
    assert_eq!(confirmed_after_sweep["booking_status"], "confirmed");
    let conflict_on_confirmed = adult_hold_payload(
        "idem-conflict-confirmed",
        "essencial",
        "2027-03-01T14:00:00Z",
        "SIM",
    );
    let (st_conf_slot, _) = send_req(
        &harness.app,
        Method::POST,
        "/api/booking/holds",
        &[],
        Some(conflict_on_confirmed.to_string()),
    )
    .await;
    assert_eq!(st_conf_slot, StatusCode::CONFLICT);

    // Meanwhile `exp_slot` WAS released and accepts a new hold!
    let competing_after = adult_hold_payload("idem-competing-after", "essencial", exp_slot, "NÃO");
    let (st_comp_after, _) = send_req(
        &harness.app,
        Method::POST,
        "/api/booking/holds",
        &[],
        Some(competing_after.to_string()),
    )
    .await;
    assert_eq!(st_comp_after, StatusCode::CREATED);

    // --- 7c. Payment arriving AFTER `expired` -> moves to `manual_review` ---
    harness.pay_mock.set_payment_check_response(
        &exp_nsu,
        "syn-tx-late-after-exp",
        &exp_slug,
        PaymentCheckOutput {
            success: true,
            paid: true,
            order_nsu: Some(exp_nsu.clone()),
            amount_cents: 32_995,
            paid_amount_cents: 32_995,
            installments: Some(1),
            capture_method: DepositCaptureMethod::Pix,
            receipt_url: None,
        },
    );
    let late_pay_wh = json!({
        "invoice_slug": exp_slug,
        "order_nsu": exp_nsu,
        "transaction_nsu": "syn-tx-late-after-exp"
    })
    .to_string();
    let (st_late_pay, late_pay_ack) = send_req(
        &harness.app,
        Method::POST,
        "/api/booking/webhooks/infinitepay",
        &[],
        Some(late_pay_wh),
    )
    .await;
    assert_eq!(st_late_pay, StatusCode::OK);
    assert_eq!(late_pay_ack["booking_status"], "manual_review");

    // --- 7d. Refunded payment on `confirmed` booking -> moves to `manual_review` and logs redacted alert ---
    harness.pay_mock.set_payment_check_response(
        &order_nsu,
        "syn-tx-card-001",
        &slug,
        PaymentCheckOutput {
            success: true,
            paid: false,
            order_nsu: Some(order_nsu.clone()),
            amount_cents: 16_495,
            paid_amount_cents: 0,
            installments: None,
            capture_method: DepositCaptureMethod::CreditCard,
            receipt_url: None,
        },
    );
    let refund_wh = json!({
        "event": "refunded",
        "invoice_slug": slug,
        "order_nsu": order_nsu,
        "transaction_nsu": "syn-tx-card-001"
    })
    .to_string();
    let (_, refund_ack) = send_req(
        &harness.app,
        Method::POST,
        "/api/booking/webhooks/infinitepay",
        &[],
        Some(refund_wh),
    )
    .await;
    assert_eq!(refund_ack["booking_status"], "manual_review");

    // --- 9. Log-redaction assertions: logs are emitted, zero CPFs/emails/phones/secrets appear ---
    let all_logs = format!("{}\n{:?}", harness.logs.joined(), harness.service.config());
    assert!(
        all_logs.contains("booking_hold_created") && all_logs.contains("ALERT"),
        "expected operational and alert log lines to be captured"
    );
    for forbidden in [
        "000.111.222-33",
        "00011122233",
        "adulto.sintetico@example.invalid",
        "88999001122",
        "99900-1122",
        SYN_WEBHOOK_SECRET,
        SYN_AUTENTIQUE_API_KEY,
        SYN_INFINITEPAY_API_KEY,
    ] {
        assert!(
            !all_logs.contains(forbidden),
            "sensitive token '{forbidden}' leaked into logs or Debug output"
        );
    }
}

#[tokio::test]
async fn in_memory_full_public_booking_lifecycle_and_log_redaction() {
    run_full_state_machine_and_security_suite(Arc::new(InMemoryPublicBookingStore::new())).await;
}

/// 9b. Dedicated log-redaction test explicitly exercising minor/guardian CPFs, provider errors, and secret scrubbing.
#[tokio::test]
async fn log_redaction_scrubs_minor_guardian_cpfs_contacts_and_provider_secrets() {
    let harness = build_harness(
        enabled_test_config(None),
        Arc::new(InMemoryPublicBookingStore::new()),
    );

    let mut minor_req = adult_hold_payload(
        "idem-redact-minor",
        "essencial",
        "2027-04-10T15:00:00Z",
        "NÃO",
    );
    minor_req["client_cpf"] = json!("123.456.789-01");
    minor_req["client_email"] = json!("menor.sintetico@example.invalid");
    minor_req["client_phone"] = json!("+55 88 99123-4567");
    minor_req["client_birth_date"] = json!("2012-08-20");
    minor_req["price_cents"] = json!(1); // trigger warning log
    minor_req["guardian"] = json!({
        "name": "Guardião Sintético",
        "cpf": "987.654.321-09",
        "email": "guardiao.privado@example.invalid",
        "phone": "(88) 98765-4321",
        "relationship": "pai"
    });

    let (st, created) = send_req(
        &harness.app,
        Method::POST,
        "/api/booking/holds",
        &[],
        Some(minor_req.to_string()),
    )
    .await;
    assert_eq!(st, StatusCode::CREATED);
    let booking_id = created["booking_id"].as_str().unwrap();

    // Force a provider failure and inspect logs + Debug output of stored record.
    harness.sig_mock.set_fail_next_create(true);
    let (st_err, _) = send_req(
        &harness.app,
        Method::POST,
        &format!("/api/booking/holds/{booking_id}/contract"),
        &[],
        Some("{}".to_string()),
    )
    .await;
    assert_eq!(st_err, StatusCode::SERVICE_UNAVAILABLE);

    let rec = harness
        .service
        .store()
        .get_booking(booking_id.parse().unwrap())
        .await
        .unwrap()
        .unwrap();
    let combined = format!(
        "{}\n{:?}\n{:?}",
        harness.logs.joined(),
        rec,
        harness.service.config()
    );

    for secret_or_pii in [
        "123.456.789-01",
        "12345678901",
        "987.654.321-09",
        "98765432109",
        "menor.sintetico@example.invalid",
        "guardiao.privado@example.invalid",
        "99123-4567",
        "88991234567",
        "98765-4321",
        "88987654321",
        SYN_WEBHOOK_SECRET,
        SYN_AUTENTIQUE_API_KEY,
        SYN_INFINITEPAY_API_KEY,
    ] {
        assert!(
            !combined.contains(secret_or_pii),
            "PII or secret '{secret_or_pii}' leaked in captured logs or Debug formatting"
        );
    }
}

#[test]
fn redaction_scrubs_spaced_phones_cpfs_pem_keys_headers_and_json_emails_while_preserving_uuids() {
    use tenorio_zorya_backend::public_booking::redaction::redact_sensitive_text;

    let sample_uuid = "550e8400-e29b-41d4-a716-446655440000";
    let configured = vec![
        "syn-google-calendar-secret-id@group.calendar.google.com".to_string(),
        SYN_WEBHOOK_SECRET.to_string(),
    ];

    let raw = format!(
        "booking_id={sample_uuid} date=2026-12-23 ts=2026-12-23T12:00:00Z deposit_cents=16495 paid_cents=18140 \
         phone1=+55 88 99123-4567 phone2=+55 88 9 9123 4567 phone3=(88) 99900-1122 \
         cpf1=123 456 789 01 cpf2=123.456.789-01 cpf3=12345678901 \
         client_email=adulto.sintetico@example.invalid json={{\"email\":\"guardiao@example.invalid\",\"ok\":true}} \
         Authorization: Bearer syn-bearer-secret-token X-Api-Key: syn-raw-api-key \
         x-autentique-signature: sha256=deadbeef0123456789 x-hub-signature-256: sha256=cafebabe99887766 \
         inchk_live_syn_token_999 cal=syn-google-calendar-secret-id@group.calendar.google.com \
         {{\"private_key_id\":\"syn-pk-id-42\",\"private_key\":\"-----BEGIN PRIVATE KEY-----\\nMIIEvQIBADANBgkqhkiG9w0BAQEF\\n-----END PRIVATE KEY-----\\n\"}} \
         -----BEGIN RSA PRIVATE KEY-----\nSUPERSECRETKEYBODYLINE1\nSUPERSECRETKEYBODYLINE2\n-----END RSA PRIVATE KEY-----"
    );

    let scrubbed = redact_sensitive_text(&raw, &configured);

    // Non-sensitive operational metadata stays readable
    assert!(scrubbed.contains(sample_uuid));
    assert!(scrubbed.contains("date=2026-12-23"));
    assert!(scrubbed.contains("ts=2026-12-23T12:00:00Z"));
    assert!(scrubbed.contains("deposit_cents=16495"));
    assert!(scrubbed.contains("paid_cents=18140"));
    assert!(scrubbed.contains("client_email=[REDACTED_EMAIL]"));
    assert!(scrubbed.contains("\"email\":\"[REDACTED_EMAIL]\""));
    assert!(scrubbed.contains("\"ok\":true"));

    // Zero PII or secrets survive
    for forbidden in [
        "99123-4567",
        "9 9123 4567",
        "(88) 99900-1122",
        "99900-1122",
        "123 456 789 01",
        "123.456.789-01",
        "12345678901",
        "adulto.sintetico@example.invalid",
        "guardiao@example.invalid",
        "syn-bearer-secret-token",
        "syn-raw-api-key",
        "deadbeef0123456789",
        "cafebabe99887766",
        "inchk_live_syn_token_999",
        "syn-google-calendar-secret-id",
        "syn-pk-id-42",
        "MIIEvQIBADANBgkqhkiG9w0BAQEF",
        "SUPERSECRETKEYBODYLINE1",
        "SUPERSECRETKEYBODYLINE2",
    ] {
        assert!(
            !scrubbed.contains(forbidden),
            "sensitive token '{forbidden}' leaked after redaction: {scrubbed}"
        );
    }
}

async fn run_google_calendar_suite(store: Arc<dyn PublicBookingStore>) {
    use tenorio_zorya_backend::public_booking::models::CalendarSyncStatus;

    let mut cfg = enabled_test_config(None);
    cfg.google_calendar_enabled = true;
    cfg.google_calendar_id = Some("syn-fotografias-calendar-id".to_string());
    cfg.google_calendar_service_account_json = Some("syn-service-account-secret-json".to_string());

    let cal_mock = Arc::new(MockCalendarProvider::new(true));
    cal_mock.add_busy_window(
        Utc.with_ymd_and_hms(2027, 4, 10, 14, 0, 0)
            .single()
            .unwrap(),
        Utc.with_ymd_and_hms(2027, 4, 10, 16, 0, 0)
            .single()
            .unwrap(),
        Some("private-client-shoot-secret-id"),
    );

    let initial = Utc
        .with_ymd_and_hms(2026, 12, 23, 12, 0, 0)
        .single()
        .unwrap();
    let clock = ManualClock::new(initial);
    let sig_mock = Arc::new(MockSignatureProvider::new(SYN_WEBHOOK_SECRET));
    let pay_mock = Arc::new(MockPaymentProvider::new());
    let logs = CapturedBookingLogSink::new();
    let logger = BookingLogger::new(Arc::new(logs.clone()), cfg.configured_secrets());
    let service = Arc::new(
        PublicBookingService::new(cfg, store, sig_mock.clone(), pay_mock.clone(), logger)
            .with_calendar_provider(cal_mock.clone())
            .with_clock(clock.as_fn()),
    );
    let app = build_router(AppState {
        store: Arc::new(InMemoryGalleryStore::new()),
        booking: Arc::new(InMemoryBookingStore::new()),
        public_booking: service.clone(),
        catalog: Arc::new(InMemoryCatalogStore::new()),
        catalog_config: CatalogConfig::default(),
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
        auth: Arc::new(InMemoryAuthStore::new()),
        auth_config: AuthConfig::default(),
        login_limiter: LoginRateLimiter::new(),
        ai: Arc::new(LocalDeterministicProvider),
        ai_enabled: false,
    });

    // 1. Free slot returns available=true, status="free"
    let (st_free, body_free) = send_req(
        &app,
        Method::GET,
        "/api/booking/availability?slot_start_at=2027-04-10T10:00:00Z",
        &[],
        None,
    )
    .await;
    assert_eq!(st_free, StatusCode::OK);
    assert_eq!(body_free["available"], true);
    assert_eq!(body_free["status"], "free");

    // 2. Occupied and overlapping slots return occupied and leak ZERO event details
    let (st_occ, body_occ) = send_req(
        &app,
        Method::GET,
        "/api/booking/availability?slot_start_at=2027-04-10T15:00:00Z",
        &[],
        None,
    )
    .await;
    assert_eq!(st_occ, StatusCode::OK);
    assert_eq!(body_occ["available"], false);
    assert_eq!(body_occ["status"], "occupied");
    assert!(!body_occ
        .to_string()
        .contains("private-client-shoot-secret-id"));

    // 3. Hold creation on Calendar-occupied slot is blocked with 409 Conflict
    let blocked_payload = adult_hold_payload(
        "idem-cal-blocked",
        "essencial",
        "2027-04-10T15:00:00Z",
        "NÃO",
    );
    let (st_blocked, _) = send_req(
        &app,
        Method::POST,
        "/api/booking/holds",
        &[],
        Some(blocked_payload.to_string()),
    )
    .await;
    assert_eq!(st_blocked, StatusCode::CONFLICT);
    assert_eq!(cal_mock.created_event_count(), 0);

    // 4. Happy path: hold -> contract -> signed -> paid => Calendar event created ONLY after signed+paid, idempotent on replay
    let ok_payload = adult_hold_payload("idem-cal-ok", "essencial", "2027-04-11T14:00:00Z", "SIM");
    let (st_hold, hold) = send_req(
        &app,
        Method::POST,
        "/api/booking/holds",
        &[],
        Some(ok_payload.to_string()),
    )
    .await;
    assert_eq!(st_hold, StatusCode::CREATED);
    let booking_id = hold["booking_id"].as_str().unwrap().to_string();
    let order_nsu = hold["order_nsu"].as_str().unwrap().to_string();

    send_req(
        &app,
        Method::POST,
        &format!("/api/booking/holds/{booking_id}/contract"),
        &[],
        Some("{}".to_string()),
    )
    .await;
    send_req(
        &app,
        Method::POST,
        &format!("/api/booking/holds/{booking_id}/checkout"),
        &[],
        Some("{}".to_string()),
    )
    .await;
    assert_eq!(cal_mock.created_event_count(), 0);

    let rec = service
        .store()
        .get_booking(booking_id.parse().unwrap())
        .await
        .unwrap()
        .unwrap();
    let doc_id = rec.autentique_document_id.unwrap();
    let slug = rec.infinitepay_slug.unwrap();

    sig_mock.set_contract_check_status(&doc_id, ContractCheckStatus::FullySigned);
    let sign_body =
        json!({"id": "aut-evt-cal-ok", "event": "document.finished", "document_id": doc_id})
            .to_string();
    let sig = sign_autentique_body(&sign_body);
    send_req(
        &app,
        Method::POST,
        "/api/booking/webhooks/autentique",
        &[("x-autentique-signature", &sig)],
        Some(sign_body),
    )
    .await;
    // Signed but unpaid -> still ZERO Calendar events!
    assert_eq!(cal_mock.created_event_count(), 0);

    pay_mock.set_payment_check_response(
        &order_nsu,
        "syn-tx-cal-ok",
        &slug,
        PaymentCheckOutput {
            success: true,
            paid: true,
            order_nsu: Some(order_nsu.clone()),
            amount_cents: 16_495,
            paid_amount_cents: 16_495,
            installments: Some(1),
            capture_method: DepositCaptureMethod::Pix,
            receipt_url: None,
        },
    );
    let pay_wh =
        json!({"invoice_slug": slug, "order_nsu": order_nsu, "transaction_nsu": "syn-tx-cal-ok"})
            .to_string();
    let (st_pay, pay_ack) = send_req(
        &app,
        Method::POST,
        "/api/booking/webhooks/infinitepay",
        &[],
        Some(pay_wh.clone()),
    )
    .await;
    assert_eq!(st_pay, StatusCode::OK);
    assert_eq!(pay_ack["booking_status"], "confirmed");
    assert_eq!(cal_mock.created_event_count(), 1);

    let synced_rec = service
        .store()
        .get_booking(booking_id.parse().unwrap())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(synced_rec.calendar_sync_status, CalendarSyncStatus::Synced);
    assert!(synced_rec.google_calendar_event_id.is_some());
    assert!(synced_rec.calendar_synced_at.is_some());

    // Duplicate webhook replay creates ZERO duplicate Calendar events
    let (st_dup, dup_ack) = send_req(
        &app,
        Method::POST,
        "/api/booking/webhooks/infinitepay",
        &[],
        Some(pay_wh),
    )
    .await;
    assert_eq!(st_dup, StatusCode::OK);
    assert_eq!(dup_ack["duplicate"], true);
    assert_eq!(cal_mock.created_event_count(), 1);

    // 5. Race condition: slot becomes occupied before final confirmation -> moves to manual_review, never double-books
    let race_payload =
        adult_hold_payload("idem-cal-race", "completo", "2027-04-12T14:00:00Z", "NÃO");
    let (st_race_hold, race_hold) = send_req(
        &app,
        Method::POST,
        "/api/booking/holds",
        &[],
        Some(race_payload.to_string()),
    )
    .await;
    assert_eq!(st_race_hold, StatusCode::CREATED);
    let race_id = race_hold["booking_id"].as_str().unwrap().to_string();
    let race_nsu = race_hold["order_nsu"].as_str().unwrap().to_string();

    send_req(
        &app,
        Method::POST,
        &format!("/api/booking/holds/{race_id}/contract"),
        &[],
        Some("{}".to_string()),
    )
    .await;
    send_req(
        &app,
        Method::POST,
        &format!("/api/booking/holds/{race_id}/checkout"),
        &[],
        Some("{}".to_string()),
    )
    .await;
    let race_rec = service
        .store()
        .get_booking(race_id.parse().unwrap())
        .await
        .unwrap()
        .unwrap();
    let race_doc = race_rec.autentique_document_id.unwrap();
    let race_slug = race_rec.infinitepay_slug.unwrap();

    // Inject concurrent external Calendar event right before confirmation re-check
    cal_mock.add_busy_window(
        Utc.with_ymd_and_hms(2027, 4, 12, 14, 30, 0)
            .single()
            .unwrap(),
        Utc.with_ymd_and_hms(2027, 4, 12, 16, 30, 0)
            .single()
            .unwrap(),
        Some("external-race-conflict-event"),
    );

    sig_mock.set_contract_check_status(&race_doc, ContractCheckStatus::FullySigned);
    let race_sign =
        json!({"id": "aut-evt-cal-race", "event": "document.finished", "document_id": race_doc})
            .to_string();
    let race_sig = sign_autentique_body(&race_sign);
    send_req(
        &app,
        Method::POST,
        "/api/booking/webhooks/autentique",
        &[("x-autentique-signature", &race_sig)],
        Some(race_sign),
    )
    .await;

    pay_mock.set_payment_check_response(
        &race_nsu,
        "syn-tx-cal-race",
        &race_slug,
        PaymentCheckOutput {
            success: true,
            paid: true,
            order_nsu: Some(race_nsu.clone()),
            amount_cents: 24_995,
            paid_amount_cents: 24_995,
            installments: Some(1),
            capture_method: DepositCaptureMethod::Pix,
            receipt_url: None,
        },
    );
    let race_pay_wh = json!({"invoice_slug": race_slug, "order_nsu": race_nsu, "transaction_nsu": "syn-tx-cal-race"}).to_string();
    let (st_race_pay, race_ack) = send_req(
        &app,
        Method::POST,
        "/api/booking/webhooks/infinitepay",
        &[],
        Some(race_pay_wh),
    )
    .await;
    assert_eq!(st_race_pay, StatusCode::OK);
    assert_eq!(race_ack["booking_status"], "manual_review");
    // Still only 1 event created (from the non-conflicting booking); race booking did NOT double-book!
    assert_eq!(cal_mock.created_event_count(), 1);

    let race_after = service
        .store()
        .get_booking(race_id.parse().unwrap())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(
        race_after.calendar_sync_status,
        CalendarSyncStatus::ConflictManualReview
    );

    // 6. Calendar event creation failure persists CalendarSyncStatus::Error and emits redacted warning
    let err_payload =
        adult_hold_payload("idem-cal-err", "essencial", "2027-04-13T14:00:00Z", "NÃO");
    let (st_err_hold, err_hold) = send_req(
        &app,
        Method::POST,
        "/api/booking/holds",
        &[],
        Some(err_payload.to_string()),
    )
    .await;
    assert_eq!(st_err_hold, StatusCode::CREATED);
    let err_id = err_hold["booking_id"].as_str().unwrap().to_string();
    let err_nsu = err_hold["order_nsu"].as_str().unwrap().to_string();

    send_req(
        &app,
        Method::POST,
        &format!("/api/booking/holds/{err_id}/contract"),
        &[],
        Some("{}".to_string()),
    )
    .await;
    send_req(
        &app,
        Method::POST,
        &format!("/api/booking/holds/{err_id}/checkout"),
        &[],
        Some("{}".to_string()),
    )
    .await;
    let err_rec = service
        .store()
        .get_booking(err_id.parse().unwrap())
        .await
        .unwrap()
        .unwrap();
    let err_doc = err_rec.autentique_document_id.unwrap();
    let err_slug = err_rec.infinitepay_slug.unwrap();

    sig_mock.set_contract_check_status(&err_doc, ContractCheckStatus::FullySigned);
    let err_sign =
        json!({"id": "aut-evt-cal-err", "event": "document.finished", "document_id": err_doc})
            .to_string();
    let err_sig = sign_autentique_body(&err_sign);
    send_req(
        &app,
        Method::POST,
        "/api/booking/webhooks/autentique",
        &[("x-autentique-signature", &err_sig)],
        Some(err_sign),
    )
    .await;

    cal_mock.set_fail_next_create(true);
    pay_mock.set_payment_check_response(
        &err_nsu,
        "syn-tx-cal-err",
        &err_slug,
        PaymentCheckOutput {
            success: true,
            paid: true,
            order_nsu: Some(err_nsu.clone()),
            amount_cents: 16_495,
            paid_amount_cents: 16_495,
            installments: Some(1),
            capture_method: DepositCaptureMethod::Pix,
            receipt_url: None,
        },
    );
    let err_pay_wh =
        json!({"invoice_slug": err_slug, "order_nsu": err_nsu, "transaction_nsu": "syn-tx-cal-err"})
            .to_string();
    let (st_err_pay, _) = send_req(
        &app,
        Method::POST,
        "/api/booking/webhooks/infinitepay",
        &[],
        Some(err_pay_wh),
    )
    .await;
    assert_eq!(st_err_pay, StatusCode::SERVICE_UNAVAILABLE);

    let err_after = service
        .store()
        .get_booking(err_id.parse().unwrap())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(err_after.calendar_sync_status, CalendarSyncStatus::Error);
    assert!(err_after.google_calendar_event_id.is_none());

    let captured = logs.joined();
    assert!(captured.contains("calendar_slot_conflict_on_confirm"));
    assert!(captured.contains("google_calendar_sync_error"));
    assert!(!captured.contains("syn-fotografias-calendar-id"));
    assert!(!captured.contains("syn-service-account-secret-json"));
    assert!(!captured.contains("external-race-conflict-event"));
}

#[tokio::test]
async fn t10_google_calendar_availability_privacy_race_and_idempotency() {
    run_google_calendar_suite(Arc::new(InMemoryPublicBookingStore::new())).await;
}

#[tokio::test]
async fn postgres_reversible_migration_and_full_public_booking_lifecycle() {
    let Ok(database_url) = std::env::var("DATABASE_URL") else {
        eprintln!("skipping postgres_reversible_migration_and_full_public_booking_lifecycle: DATABASE_URL not set");
        return;
    };

    let pool = PgPoolOptions::new()
        .max_connections(4)
        .connect(&database_url)
        .await
        .expect("connect to PostgreSQL");

    let gallery_store = PgGalleryStore::new(pool.clone());
    gallery_store
        .migrate()
        .await
        .expect("run forward migrations");

    sqlx::query("TRUNCATE TABLE webhook_events, idempotency_keys, public_bookings CASCADE")
        .execute(&pool)
        .await
        .expect("truncate public booking tables");
    sqlx::query(
        "TRUNCATE TABLE booking_reservations, booking_availability_windows, booking_resources CASCADE",
    )
    .execute(&pool)
    .await
    .expect("truncate 0004 booking tables");

    // Seed a synthetic 0004 Mistse resource to prove 0009/0010 rollbacks NEVER disturb 0004 tables.
    let mistse_resource_id = uuid::Uuid::new_v4();
    sqlx::query(
        "INSERT INTO booking_resources (resource_id, name, resource_kind, description, capacity, active)
         VALUES ($1, 'Synthetic Rollback Canary Studio', 'studio', '0004 preservation canary', 2, TRUE)",
    )
    .bind(mistse_resource_id)
    .execute(&pool)
    .await
    .expect("seed 0004 canary row");

    // Run full Google Calendar lifecycle on PgPublicBookingStore first so 0010 rows & scopes exist!
    let pg_store = Arc::new(PgPublicBookingStore::new(pool.clone()));
    run_google_calendar_suite(pg_store.clone()).await;

    let pre_down_bookings: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM public_bookings")
        .fetch_one(&pool)
        .await
        .expect("count public_bookings before 0010 down");
    let pre_down_cal_idem: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM idempotency_keys WHERE scope = 'calendar_event_create'",
    )
    .fetch_one(&pool)
    .await
    .expect("count calendar_event_create idempotency keys");
    assert!(pre_down_bookings >= 3);
    assert_eq!(pre_down_cal_idem, 1);

    // 1. Verify 0010 DOWN rollback preserves core bookings, drops calendar columns/index/constraint, and is idempotent!
    let down_0010 = include_str!("../sql/rollback/0010_public_booking_calendar.down.sql");
    let down_0009 = include_str!("../sql/rollback/0009_public_booking_flow.down.sql");
    let up_0009 = include_str!("../migrations/0009_public_booking_flow.sql");
    let up_0010 = include_str!("../migrations/0010_public_booking_calendar.sql");

    sqlx::raw_sql(down_0010)
        .execute(&pool)
        .await
        .expect("execute 0010 down rollback SQL");

    let post_down_0010_bookings: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM public_bookings")
        .fetch_one(&pool)
        .await
        .expect("count public_bookings after 0010 down");
    assert_eq!(
        post_down_0010_bookings, pre_down_bookings,
        "0010 rollback must preserve core public_bookings rows"
    );

    let cal_cols_left: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM information_schema.columns
         WHERE table_name = 'public_bookings'
           AND column_name IN ('google_calendar_event_id', 'calendar_sync_status', 'calendar_synced_at')",
    )
    .fetch_one(&pool)
    .await
    .expect("verify 0010 columns removed");
    assert_eq!(cal_cols_left, 0);

    let cal_idx_exists: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM pg_indexes WHERE indexname = 'idx_public_bookings_calendar_event_id')",
    )
    .fetch_one(&pool)
    .await
    .expect("verify 0010 index removed");
    assert!(!cal_idx_exists);

    let cal_constraint_exists: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM pg_constraint WHERE conname = 'public_bookings_calendar_sync_status_check')",
    )
    .fetch_one(&pool)
    .await
    .expect("verify 0010 check constraint removed");
    assert!(!cal_constraint_exists);

    let cal_idem_left: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM idempotency_keys WHERE scope = 'calendar_event_create'",
    )
    .fetch_one(&pool)
    .await
    .expect("verify calendar_event_create rows deleted");
    assert_eq!(cal_idem_left, 0);

    // Restored 0009 scope check must reject 'calendar_event_create'
    let any_booking_id: uuid::Uuid =
        sqlx::query_scalar("SELECT booking_id FROM public_bookings LIMIT 1")
            .fetch_one(&pool)
            .await
            .expect("fetch surviving booking_id");
    let scope_reject = sqlx::query(
        "INSERT INTO idempotency_keys (scope, idempotency_key, booking_id, request_fingerprint)
         VALUES ('calendar_event_create', 'syn-rejected-after-down', $1, 'fp')",
    )
    .bind(any_booking_id)
    .execute(&pool)
    .await;
    assert!(
        scope_reject.is_err(),
        "restored 0009 idempotency_keys_scope_check must reject calendar_event_create"
    );

    // Re-running 0010 DOWN must be idempotent
    sqlx::raw_sql(down_0010)
        .execute(&pool)
        .await
        .expect("re-execute 0010 down rollback SQL idempotently");

    // 2. Verify 0009 DOWN drops all 0009 tables/indexes cleanly while leaving 0004 Mistse tables intact, and is idempotent!
    sqlx::raw_sql(down_0009)
        .execute(&pool)
        .await
        .expect("execute 0009 down rollback SQL");

    let public_booking_tables_left: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM information_schema.tables
         WHERE table_schema = 'public'
           AND table_name IN ('public_bookings', 'idempotency_keys', 'webhook_events')",
    )
    .fetch_one(&pool)
    .await
    .expect("verify 0009 tables removed");
    assert_eq!(public_booking_tables_left, 0);

    let public_booking_indexes_left: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM pg_indexes
         WHERE indexname IN (
             'idx_public_bookings_active_slot_start',
             'idx_public_bookings_active_slot_window',
             'idx_public_bookings_hold_expires_at',
             'idx_public_bookings_autentique_doc',
             'idx_idempotency_keys_booking_id',
             'idx_webhook_events_booking_id',
             'idx_public_bookings_calendar_event_id'
         )",
    )
    .fetch_one(&pool)
    .await
    .expect("verify 0009/0010 indexes removed");
    assert_eq!(public_booking_indexes_left, 0);

    // 0004 Mistse canary row must remain untouched
    let mistse_canary_exists: bool =
        sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM booking_resources WHERE resource_id = $1)")
            .bind(mistse_resource_id)
            .fetch_one(&pool)
            .await
            .expect("verify 0004 canary survived 0009/0010 rollbacks");
    assert!(mistse_canary_exists);

    // Re-running 0009 DOWN must be idempotent
    sqlx::raw_sql(down_0009)
        .execute(&pool)
        .await
        .expect("re-execute 0009 down rollback SQL idempotently");

    // 3. Re-apply 0009 + 0010 UP and run full state-machine & security lifecycle on PgPublicBookingStore
    sqlx::raw_sql(up_0009)
        .execute(&pool)
        .await
        .expect("re-apply 0009 forward migration SQL");
    sqlx::raw_sql(up_0010)
        .execute(&pool)
        .await
        .expect("re-apply 0010 forward migration SQL");

    sqlx::query("TRUNCATE TABLE webhook_events, idempotency_keys, public_bookings CASCADE")
        .execute(&pool)
        .await
        .expect("truncate public booking tables");

    run_full_state_machine_and_security_suite(pg_store).await;
}

#[tokio::test]
async fn infinitepay_webhook_requires_active_payment_check_and_handles_refusal_mismatch_and_replay()
{
    let store = Arc::new(InMemoryPublicBookingStore::new());
    let harness = build_harness(enabled_test_config(None), store.clone());

    // 1. Create hold -> contract -> sign contract -> create deposit checkout
    let hold_payload = adult_hold_payload(
        "idem-inf-136-001",
        "essencial",
        "2027-04-10T14:00:00Z",
        "SIM",
    );
    let (st_hold, hold_body) = send_req(
        &harness.app,
        Method::POST,
        "/api/booking/holds",
        &[("idempotency-key", "idem-inf-136-001")],
        Some(hold_payload.to_string()),
    )
    .await;
    assert_eq!(st_hold, StatusCode::CREATED);
    let booking_id = uuid::Uuid::parse_str(hold_body["booking_id"].as_str().unwrap()).unwrap();
    let order_nsu = hold_body["order_nsu"].as_str().unwrap().to_string();

    let (st_ct, _) = send_req(
        &harness.app,
        Method::POST,
        &format!("/api/booking/holds/{booking_id}/contract"),
        &[("idempotency-key", "idem-inf-136-ct")],
        Some(json!({ "idempotency_key": "idem-inf-136-ct" }).to_string()),
    )
    .await;
    assert_eq!(st_ct, StatusCode::OK);

    let rec_ct = store.get_booking(booking_id).await.unwrap().unwrap();
    let doc_id = rec_ct.autentique_document_id.unwrap();
    harness
        .sig_mock
        .set_contract_check_status(&doc_id, ContractCheckStatus::FullySigned);
    let aut_wh = json!({
        "id": "syn-aut-evt-136-001",
        "event": "document.finished",
        "document_id": doc_id
    })
    .to_string();
    let aut_sig = sign_autentique_body(&aut_wh);
    let (st_aut, _) = send_req(
        &harness.app,
        Method::POST,
        "/api/booking/webhooks/autentique",
        &[("x-autentique-signature", &aut_sig)],
        Some(aut_wh),
    )
    .await;
    assert_eq!(st_aut, StatusCode::OK);

    let (st_co, _) = send_req(
        &harness.app,
        Method::POST,
        &format!("/api/booking/holds/{booking_id}/checkout"),
        &[("idempotency-key", "idem-inf-136-co")],
        Some(json!({ "idempotency_key": "idem-inf-136-co" }).to_string()),
    )
    .await;
    assert_eq!(st_co, StatusCode::OK);
    let rec_co = store.get_booking(booking_id).await.unwrap().unwrap();
    let slug = rec_co.infinitepay_slug.unwrap();

    // 2. Simulated refusal/failure (`success: false, paid: false`) -> state stays awaiting_deposit
    harness.pay_mock.set_payment_check_response(
        &order_nsu,
        "syn-tx-136-refused",
        &slug,
        PaymentCheckOutput {
            success: false,
            paid: false,
            order_nsu: Some(order_nsu.clone()),
            amount_cents: 0,
            paid_amount_cents: 0,
            installments: None,
            capture_method: DepositCaptureMethod::Unknown,
            receipt_url: None,
        },
    );
    let refused_wh = json!({
        "event": "payment_failed",
        "invoice_slug": slug,
        "order_nsu": order_nsu,
        "transaction_nsu": "syn-tx-136-refused",
        "paid": true
    })
    .to_string();
    let (st_ref, ref_ack) = send_req(
        &harness.app,
        Method::POST,
        "/api/booking/webhooks/infinitepay",
        &[],
        Some(refused_wh),
    )
    .await;
    assert_eq!(st_ref, StatusCode::OK);
    assert_eq!(ref_ack["booking_status"], "awaiting_deposit");

    // 3. Mismatched order_nsu from /payment_check -> refused, state stays awaiting_deposit
    harness.pay_mock.set_payment_check_response(
        &order_nsu,
        "syn-tx-136-mismatch",
        &slug,
        PaymentCheckOutput {
            success: true,
            paid: true,
            order_nsu: Some("WRONG-ORDER-NSU".to_string()),
            amount_cents: 16_495,
            paid_amount_cents: 16_495,
            installments: Some(1),
            capture_method: DepositCaptureMethod::Pix,
            receipt_url: None,
        },
    );
    let mismatch_wh = json!({
        "invoice_slug": slug,
        "order_nsu": order_nsu,
        "transaction_nsu": "syn-tx-136-mismatch"
    })
    .to_string();
    let (st_mm, mm_ack) = send_req(
        &harness.app,
        Method::POST,
        "/api/booking/webhooks/infinitepay",
        &[],
        Some(mismatch_wh),
    )
    .await;
    assert_eq!(st_mm, StatusCode::OK);
    assert_eq!(mm_ack["booking_status"], "awaiting_deposit");

    // 4. Simulated success verified by /payment_check -> transitions to confirmed
    harness.pay_mock.set_payment_check_response(
        &order_nsu,
        "syn-tx-136-ok",
        &slug,
        PaymentCheckOutput {
            success: true,
            paid: true,
            order_nsu: Some(order_nsu.clone()),
            amount_cents: 16_495,
            paid_amount_cents: 16_495,
            installments: Some(1),
            capture_method: DepositCaptureMethod::Pix,
            receipt_url: Some("https://receipt.example.invalid/syn-136".to_string()),
        },
    );
    let ok_wh = json!({
        "invoice_slug": slug,
        "order_nsu": order_nsu,
        "transaction_nsu": "syn-tx-136-ok"
    })
    .to_string();
    let checks_before = harness.pay_mock.check_call_count();
    let (st_ok, ok_ack) = send_req(
        &harness.app,
        Method::POST,
        "/api/booking/webhooks/infinitepay",
        &[],
        Some(ok_wh.clone()),
    )
    .await;
    assert_eq!(st_ok, StatusCode::OK);
    assert_eq!(ok_ack["duplicate"], false);
    assert_eq!(ok_ack["booking_status"], "confirmed");
    assert_eq!(harness.pay_mock.check_call_count(), checks_before + 1);

    // 5. Duplicate replay -> 200 OK, duplicate=true, zero extra /payment_check calls
    let (st_dup, dup_ack) = send_req(
        &harness.app,
        Method::POST,
        "/api/booking/webhooks/infinitepay",
        &[],
        Some(ok_wh),
    )
    .await;
    assert_eq!(st_dup, StatusCode::OK);
    assert_eq!(dup_ack["duplicate"], true);
    assert_eq!(dup_ack["booking_status"], "confirmed");
    assert_eq!(harness.pay_mock.check_call_count(), checks_before + 1);
}
