/*
[PT-BR]: Testes de integração da confirmação ativa na API do Autentique via polling adaptativo (issue #134), usando apenas dados sintéticos.
[EN-GB]: Integration tests for active Autentique API confirmation via adaptive polling (issue #134), using synthetic data only.
[AI-CTX]:
@llm-context: Integration test suite at backend/tests/autentique_adaptive_polling.rs verifying issue #134 acceptance criteria.
@llm-invariant: Zero live network calls, zero real secrets/PII; verifies 5/30/120 min intervals, error backoff, batch=5, 1 in-flight, webhook non-authoritative wake-up, default-OFF gate, idempotency, and redacted logs.
@llm-security: Confirms no booking/contract state transition happens on webhook payload alone, partial signature, inconclusive response, or API error/timeout.
*/

use std::sync::{Arc, Mutex};

use axum::http::{header, HeaderMap, HeaderValue};
use chrono::{DateTime, Duration, NaiveDate, TimeZone, Utc};
use serde_json::json;

use tenorio_zorya_backend::public_booking::autentique_polling::{
    adaptive_base_interval_secs, compute_next_interval_secs, AdaptivePollScheduler,
    AUTENTIQUE_POLL_MAX_BATCH_SIZE, POLL_INTERVAL_INTERMEDIATE_SECS, POLL_INTERVAL_OLD_SECS,
    POLL_INTERVAL_RECENT_SECS,
};
use tenorio_zorya_backend::public_booking::models::{
    BookingStatus, ContractStatus, CreateBookingHoldRequest, ImageUseConsent, PublicBookingConfig,
};
use tenorio_zorya_backend::public_booking::providers::autentique::parse_autentique_contract_check;
use tenorio_zorya_backend::public_booking::providers::mocks::{
    MockPaymentProvider, MockSignatureProvider,
};
use tenorio_zorya_backend::public_booking::providers::{
    hmac_sha256, ContractCheckOutput, ContractCheckStatus, ProviderError,
};
use tenorio_zorya_backend::public_booking::redaction::{BookingLogger, CapturedBookingLogSink};
use tenorio_zorya_backend::public_booking::service::PublicBookingService;
use tenorio_zorya_backend::public_booking::store::{
    InMemoryPublicBookingStore, PublicBookingStore,
};

const FAKE_SECRET: &str = "fake-autentique-webhook-secret-134-not-real";
const FAKE_API_KEY: &str = "fake-autentique-api-key-134-not-real";
const FAKE_CPF: &str = "12345678909";
const FAKE_EMAIL: &str = "cliente.sintetico@example.invalid";
const FAKE_PHONE: &str = "81999990000";

#[derive(Clone)]
struct ManualClock(Arc<Mutex<DateTime<Utc>>>);

impl ManualClock {
    fn new(start: DateTime<Utc>) -> Self {
        Self(Arc::new(Mutex::new(start)))
    }

    fn now(&self) -> DateTime<Utc> {
        *self.0.lock().unwrap()
    }

    fn advance(&self, delta: Duration) {
        *self.0.lock().unwrap() += delta;
    }
}

fn polling_config(polling_enabled: bool) -> PublicBookingConfig {
    PublicBookingConfig {
        booking_public_enabled: true,
        autentique_enabled: true,
        autentique_polling_enabled: polling_enabled,
        autentique_sandbox: true,
        autentique_api_url: "https://sandbox.example.invalid/graphql".to_string(),
        autentique_api_key: Some(FAKE_API_KEY.to_string()),
        autentique_webhook_secret: Some(FAKE_SECRET.to_string()),
        ..Default::default()
    }
}

fn make_service(
    config: PublicBookingConfig,
    start: DateTime<Utc>,
) -> (
    Arc<PublicBookingService>,
    Arc<InMemoryPublicBookingStore>,
    Arc<MockSignatureProvider>,
    CapturedBookingLogSink,
    ManualClock,
) {
    let store = Arc::new(InMemoryPublicBookingStore::new());
    let sig = Arc::new(MockSignatureProvider::new(FAKE_SECRET));
    let pay = Arc::new(MockPaymentProvider::new());
    let logs = CapturedBookingLogSink::new();
    let logger = BookingLogger::new(Arc::new(logs.clone()), config.configured_secrets());
    let clock = ManualClock::new(start);
    let clock_clone = clock.clone();
    let service = Arc::new(
        PublicBookingService::new(config, store.clone(), sig.clone(), pay, logger)
            .with_clock(Arc::new(move || clock_clone.now())),
    );
    (service, store, sig, logs, clock)
}

async fn create_pending_contract(
    service: &PublicBookingService,
    store: &InMemoryPublicBookingStore,
    idx: usize,
    slot_day: u32,
) -> (uuid::Uuid, String) {
    let slot_start = Utc
        .with_ymd_and_hms(2027, 6, slot_day, 10, 0, 0)
        .single()
        .unwrap();
    let catalog = tenorio_zorya_backend::catalog::store::InMemoryCatalogStore::new();
    let req: CreateBookingHoldRequest = serde_json::from_value(json!({
        "idempotency_key": format!("idem-134-hold-{idx}"),
        "package_code": "essencial",
        "service_kind": "Ensaio Individual",
        "city": "Recife",
        "slot_start_at": slot_start,
        "client_name": format!("Cliente Sintetico {idx}"),
        "client_cpf": FAKE_CPF,
        "client_email": FAKE_EMAIL,
        "client_phone": FAKE_PHONE,
        "client_birth_date": NaiveDate::from_ymd_opt(1995, 5, 10).unwrap(),
        "terms_accepted": true,
        "image_use_consent": ImageUseConsent::No,
    }))
    .expect("valid hold request JSON");
    let (_status, created) = service
        .create_hold(&catalog, req, None)
        .await
        .expect("create hold");
    let idem_contract = format!("idem-134-contract-{idx}");
    service
        .create_contract(created.booking_id, Some(&idem_contract))
        .await
        .expect("create contract");
    let record = store
        .get_booking(created.booking_id)
        .await
        .unwrap()
        .unwrap();
    let doc_id = record.autentique_document_id.unwrap();
    (created.booking_id, doc_id)
}

fn signed_webhook(body: &str) -> (HeaderMap, Vec<u8>) {
    let raw = body.as_bytes().to_vec();
    let sig = hex::encode(hmac_sha256(FAKE_SECRET.as_bytes(), &raw));
    let mut headers = HeaderMap::new();
    headers.insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("application/json; charset=utf-8"),
    );
    headers.insert(
        "x-autentique-signature",
        HeaderValue::from_str(&sig).unwrap(),
    );
    (headers, raw)
}

fn assert_no_pii_or_secret(haystack: &str) {
    assert!(!haystack.contains(FAKE_SECRET), "leaked webhook secret");
    assert!(!haystack.contains(FAKE_API_KEY), "leaked API key");
    assert!(!haystack.contains(FAKE_CPF), "leaked CPF");
    assert!(!haystack.contains(FAKE_EMAIL), "leaked email");
    assert!(!haystack.contains(FAKE_PHONE), "leaked phone");
}

#[test]
fn adaptive_schedule_and_graphql_parser_cover_all_states() {
    let anchor = Utc.with_ymd_and_hms(2026, 12, 31, 10, 0, 0).unwrap();
    assert_eq!(
        adaptive_base_interval_secs(anchor, anchor),
        POLL_INTERVAL_RECENT_SECS
    );
    assert_eq!(
        adaptive_base_interval_secs(anchor, anchor + Duration::minutes(45)),
        POLL_INTERVAL_INTERMEDIATE_SECS
    );
    assert_eq!(
        adaptive_base_interval_secs(anchor, anchor + Duration::hours(5)),
        POLL_INTERVAL_OLD_SECS
    );
    assert_eq!(
        compute_next_interval_secs(anchor, anchor, 10),
        POLL_INTERVAL_OLD_SECS
    );

    let mut scheduler = AdaptivePollScheduler::new();
    let id = uuid::Uuid::new_v4();
    assert!(scheduler.is_due(id, anchor));
    let i1 = scheduler.record_pending(id, anchor, anchor);
    assert_eq!(i1, 5 * 60);
    assert!(!scheduler.is_due(id, anchor + Duration::minutes(4)));
    assert!(scheduler.is_due(id, anchor + Duration::minutes(5)));

    let i2 = scheduler.record_pending(id, anchor, anchor + Duration::minutes(35));
    assert_eq!(i2, 30 * 60);

    let i3 = scheduler.record_pending(id, anchor, anchor + Duration::hours(4));
    assert_eq!(i3, 120 * 60);

    // GraphQL response parser invariants
    let full = json!({
        "data": {
            "document": {
                "signatures": [
                    { "public_id": "s1", "signed": { "created_at": "2026-12-31T10:00:00Z" }, "rejected": null },
                    { "public_id": "s2", "signed": { "created_at": "2026-12-31T10:01:00Z" }, "rejected": null }
                ]
            }
        }
    });
    assert_eq!(
        parse_autentique_contract_check(&full).unwrap(),
        ContractCheckOutput {
            status: ContractCheckStatus::FullySigned,
            signer_count: 2,
            signed_count: 2,
            rejected_count: 0,
            signature_url: None,
            signature_link_error: None,
        }
    );

    let partial = json!({
        "data": {
            "document": {
                "signatures": [
                    { "public_id": "s1", "signed": { "created_at": "2026-12-31T10:00:00Z" }, "rejected": null },
                    { "public_id": "s2", "signed": null, "rejected": null }
                ]
            }
        }
    });
    assert_eq!(
        parse_autentique_contract_check(&partial).unwrap().status,
        ContractCheckStatus::Pending
    );

    let rejected = json!({
        "data": {
            "document": {
                "signatures": [
                    { "public_id": "s1", "signed": null, "rejected": { "created_at": "2026-12-31T10:02:00Z" } }
                ]
            }
        }
    });
    assert_eq!(
        parse_autentique_contract_check(&rejected).unwrap().status,
        ContractCheckStatus::Refused
    );

    let empty = json!({ "data": { "document": { "signatures": [] } } });
    assert_eq!(
        parse_autentique_contract_check(&empty).unwrap().status,
        ContractCheckStatus::Inconclusive
    );

    let gql_err = json!({ "errors": [{ "message": "upstream failure" }] });
    assert!(matches!(
        parse_autentique_contract_check(&gql_err),
        Err(ProviderError::Upstream(_))
    ));
}

#[tokio::test]
async fn gate_false_disables_polling_and_prevents_unverified_webhook_transition() {
    let start = Utc.with_ymd_and_hms(2026, 12, 31, 10, 0, 0).unwrap();
    let cfg = polling_config(false);
    assert!(!PublicBookingConfig::default().autentique_polling_enabled);
    let (service, store, sig, logs, _clock) = make_service(cfg, start);
    let (booking_id, doc_id) = create_pending_contract(&service, &store, 1, 10).await;

    // Even if API mock would return FullySigned, gate=false makes zero API calls.
    sig.set_contract_check_status(&doc_id, ContractCheckStatus::FullySigned);

    let report = service.run_autentique_poll_cycle().await.unwrap();
    assert!(report.disabled);
    assert_eq!(report.checked_count, 0);
    assert_eq!(sig.check_call_count(), 0);

    // Valid HMAC webhook does NOT call API and does NOT transition state when gate is false.
    let body = json!({
        "id": "evt-gate-off-1",
        "event": "document.finished",
        "document_id": doc_id
    })
    .to_string();
    let (headers, raw) = signed_webhook(&body);
    let ack = service
        .ingest_autentique_webhook(&headers, &raw)
        .await
        .unwrap();
    assert!(ack.received);
    assert!(!ack.duplicate);
    assert_eq!(ack.booking_status, Some(BookingStatus::PendingSignature));
    assert_eq!(sig.check_call_count(), 0);

    let after = store.get_booking(booking_id).await.unwrap().unwrap();
    assert_eq!(after.contract_status, ContractStatus::Pending);
    assert_eq!(after.booking_status, BookingStatus::PendingSignature);
    assert_no_pii_or_secret(&logs.joined());
}

#[tokio::test]
async fn webhook_never_transitions_without_api_confirmation_and_handles_partial_inconclusive_error()
{
    let start = Utc.with_ymd_and_hms(2026, 12, 31, 10, 0, 0).unwrap();
    let (service, store, sig, logs, clock) = make_service(polling_config(true), start);
    let (booking_id, doc_id) = create_pending_contract(&service, &store, 2, 11).await;

    // 1. Webhook says finished, but API returns partial signature (Pending) -> NO transition.
    sig.set_contract_check_output(
        &doc_id,
        ContractCheckOutput {
            status: ContractCheckStatus::Pending,
            signer_count: 2,
            signed_count: 1,
            rejected_count: 0,
            signature_url: None,
            signature_link_error: None,
        },
    );
    let body1 = json!({
        "id": "evt-partial-1",
        "event": "document.finished",
        "document_id": doc_id
    })
    .to_string();
    let (h1, r1) = signed_webhook(&body1);
    let ack1 = service.ingest_autentique_webhook(&h1, &r1).await.unwrap();
    assert_eq!(ack1.booking_status, Some(BookingStatus::PendingSignature));
    assert_eq!(sig.check_call_count(), 1);
    let rec = store.get_booking(booking_id).await.unwrap().unwrap();
    assert_eq!(rec.contract_status, ContractStatus::Pending);
    assert_eq!(
        service.autentique_next_poll_at(booking_id).await,
        Some(start + Duration::minutes(5))
    );

    // Replaying exact same webhook is idempotent and does not re-query API.
    let ack_dup = service.ingest_autentique_webhook(&h1, &r1).await.unwrap();
    assert!(ack_dup.duplicate);
    assert_eq!(sig.check_call_count(), 1);

    // 2. API returns Inconclusive on next poll -> NO transition + backoff.
    clock.advance(Duration::minutes(5));
    sig.set_contract_check_status(&doc_id, ContractCheckStatus::Inconclusive);
    let rep_inc = service.run_autentique_poll_cycle().await.unwrap();
    assert_eq!(rep_inc.checked_count, 1);
    assert_eq!(rep_inc.inconclusive_count, 1);
    assert_eq!(rep_inc.transitioned_count, 0);
    assert_eq!(
        store
            .get_booking(booking_id)
            .await
            .unwrap()
            .unwrap()
            .contract_status,
        ContractStatus::Pending
    );

    // 3. API returns error/timeout -> NO transition + exponential backoff (10 min).
    let t_err = clock.now() + Duration::minutes(5);
    clock.advance(Duration::minutes(5));
    sig.set_contract_check_error(&doc_id, "timeout contacting Autentique");
    let rep_err = service.run_autentique_poll_cycle().await.unwrap();
    assert_eq!(rep_err.checked_count, 1);
    assert_eq!(rep_err.error_count, 1);
    assert_eq!(rep_err.transitioned_count, 0);
    assert_eq!(
        service.autentique_next_poll_at(booking_id).await,
        Some(t_err + Duration::minutes(10))
    );

    // 4. API finally confirms FullySigned -> transitions to awaiting_deposit / signed.
    clock.advance(Duration::minutes(10));
    sig.set_contract_check_status(&doc_id, ContractCheckStatus::FullySigned);
    let rep_ok = service.run_autentique_poll_cycle().await.unwrap();
    assert_eq!(rep_ok.checked_count, 1);
    assert_eq!(rep_ok.transitioned_count, 1);
    let final_rec = store.get_booking(booking_id).await.unwrap().unwrap();
    assert_eq!(final_rec.contract_status, ContractStatus::Signed);
    assert_eq!(final_rec.booking_status, BookingStatus::AwaitingDeposit);

    // 5. Idempotency: subsequent poll cycle finds 0 pending contracts; late webhook does not regress.
    let rep_after = service.run_autentique_poll_cycle().await.unwrap();
    assert_eq!(rep_after.candidates_found, 0);
    assert_eq!(rep_after.checked_count, 0);

    let late_body = json!({
        "id": "evt-late-pending",
        "event": "signature.viewed",
        "document_id": doc_id
    })
    .to_string();
    let (h_late, r_late) = signed_webhook(&late_body);
    let ack_late = service
        .ingest_autentique_webhook(&h_late, &r_late)
        .await
        .unwrap();
    assert_eq!(
        ack_late.booking_status,
        Some(BookingStatus::AwaitingDeposit)
    );
    assert_eq!(
        store
            .get_booking(booking_id)
            .await
            .unwrap()
            .unwrap()
            .contract_status,
        ContractStatus::Signed
    );
    assert_no_pii_or_secret(&logs.joined());
}

#[tokio::test]
async fn batch_limit_is_5_and_max_in_flight_is_1() {
    let start = Utc.with_ymd_and_hms(2026, 12, 31, 10, 0, 0).unwrap();
    let (service, store, sig, logs, _clock) = make_service(polling_config(true), start);

    for idx in 0..7 {
        let (_id, doc_id) =
            create_pending_contract(&service, &store, 10 + idx, 12 + idx as u32).await;
        sig.set_contract_check_status(&doc_id, ContractCheckStatus::Pending);
    }

    sig.set_check_delay_ms(30);

    let svc1 = Arc::clone(&service);
    let svc2 = Arc::clone(&service);
    let (r1, r2) = tokio::join!(
        svc1.run_autentique_poll_cycle(),
        svc2.run_autentique_poll_cycle()
    );
    let rep1 = r1.unwrap();
    let rep2 = r2.unwrap();

    assert_eq!(AUTENTIQUE_POLL_MAX_BATCH_SIZE, 5);
    assert_eq!(sig.max_in_flight_checks(), 1);
    assert!(rep1.skipped_in_flight || rep2.skipped_in_flight);
    let active = if rep1.skipped_in_flight { rep2 } else { rep1 };
    assert_eq!(active.candidates_found, 7);
    assert_eq!(active.checked_count, 5);

    // Second cycle immediately checks only the remaining 2 due contracts (first 5 wait 5 min).
    sig.set_check_delay_ms(0);
    let rep3 = service.run_autentique_poll_cycle().await.unwrap();
    assert_eq!(rep3.candidates_found, 7);
    assert_eq!(rep3.checked_count, 2);
    assert_eq!(sig.check_call_count(), 7);
    assert_no_pii_or_secret(&logs.joined());
}

#[tokio::test]
async fn poll_backfills_missing_signature_url_without_overwriting_existing() {
    let start = Utc.with_ymd_and_hms(2026, 12, 31, 10, 0, 0).unwrap();
    let (service, store, sig, logs, clock) = make_service(polling_config(true), start);

    // 1. Existing booking with signature_url present must NOT be overwritten.
    let (booking_with_url, doc_with_url) = create_pending_contract(&service, &store, 3, 14).await;
    let original_url = store
        .get_booking(booking_with_url)
        .await
        .unwrap()
        .unwrap()
        .autentique_signature_url
        .expect("mock contract creates signature_url");
    sig.set_contract_check_output(
        &doc_with_url,
        ContractCheckOutput {
            status: ContractCheckStatus::Pending,
            signer_count: 1,
            signed_count: 0,
            rejected_count: 0,
            signature_url: Some("https://assina.ae/SHOULD_NOT_OVERWRITE".to_string()),
            signature_link_error: None,
        },
    );

    // 2. Booking whose signature_url is missing MUST be backfilled by the poll cycle.
    let slot_start = Utc
        .with_ymd_and_hms(2027, 6, 15, 10, 0, 0)
        .single()
        .unwrap();
    let catalog = tenorio_zorya_backend::catalog::store::InMemoryCatalogStore::new();
    let req_missing: CreateBookingHoldRequest = serde_json::from_value(json!({
        "idempotency_key": "idem-134-hold-backfill-missing",
        "package_code": "essencial",
        "service_kind": "Ensaio Individual",
        "city": "Recife",
        "slot_start_at": slot_start,
        "client_name": "Cliente Sintetico Backfill",
        "client_cpf": FAKE_CPF,
        "client_email": FAKE_EMAIL,
        "client_phone": FAKE_PHONE,
        "client_birth_date": NaiveDate::from_ymd_opt(1995, 5, 10).unwrap(),
        "terms_accepted": true,
        "image_use_consent": ImageUseConsent::No,
    }))
    .expect("valid hold request JSON");
    let (_status, created_missing) = service
        .create_hold(&catalog, req_missing, None)
        .await
        .expect("create hold");
    let doc_missing = "doc-missing-sig-url".to_string();
    store
        .complete_contract_creation(
            created_missing.booking_id,
            None,
            "contract:backfill",
            &doc_missing,
            None,
            start,
        )
        .await
        .unwrap();
    assert!(store
        .get_booking(created_missing.booking_id)
        .await
        .unwrap()
        .unwrap()
        .autentique_signature_url
        .is_none());

    sig.set_contract_check_output(
        &doc_missing,
        ContractCheckOutput {
            status: ContractCheckStatus::Pending,
            signer_count: 1,
            signed_count: 0,
            rejected_count: 0,
            signature_url: Some("https://assina.ae/BACKFILLED_LINK".to_string()),
            signature_link_error: None,
        },
    );

    let rep = service.run_autentique_poll_cycle().await.unwrap();
    assert_eq!(rep.checked_count, 2);
    assert_eq!(rep.signature_link_backfill_error_count, 0);

    let after_existing = store
        .get_booking(booking_with_url)
        .await
        .unwrap()
        .unwrap()
        .autentique_signature_url;
    assert_eq!(after_existing.as_deref(), Some(original_url.as_str()));

    let after_missing = store
        .get_booking(created_missing.booking_id)
        .await
        .unwrap()
        .unwrap()
        .autentique_signature_url;
    assert_eq!(
        after_missing.as_deref(),
        Some("https://assina.ae/BACKFILLED_LINK")
    );

    clock.advance(Duration::minutes(10));
    assert_no_pii_or_secret(&logs.joined());
}

#[tokio::test]
async fn poll_surfaces_signature_link_backfill_errors_without_dropping_pending_contract() {
    use tenorio_zorya_backend::public_booking::providers::SignatureLinkFallbackError;

    let start = Utc.with_ymd_and_hms(2026, 12, 31, 12, 0, 0).unwrap();
    let (service, store, sig, logs, _clock) = make_service(polling_config(true), start);

    let slot_start = Utc
        .with_ymd_and_hms(2027, 6, 20, 10, 0, 0)
        .single()
        .unwrap();
    let catalog = tenorio_zorya_backend::catalog::store::InMemoryCatalogStore::new();
    let req: CreateBookingHoldRequest = serde_json::from_value(json!({
        "idempotency_key": "idem-134-hold-backfill-error",
        "package_code": "essencial",
        "service_kind": "Ensaio Individual",
        "city": "Recife",
        "slot_start_at": slot_start,
        "client_name": "Cliente Sintetico Backfill Erro",
        "client_cpf": FAKE_CPF,
        "client_email": FAKE_EMAIL,
        "client_phone": FAKE_PHONE,
        "client_birth_date": NaiveDate::from_ymd_opt(1995, 5, 10).unwrap(),
        "terms_accepted": true,
        "image_use_consent": ImageUseConsent::No,
    }))
    .expect("valid hold request JSON");
    let (_status, created) = service
        .create_hold(&catalog, req, None)
        .await
        .expect("create hold");

    let doc_id = "doc-backfill-err".to_string();
    store
        .complete_contract_creation(
            created.booking_id,
            None,
            "contract:backfill-error",
            &doc_id,
            None,
            start,
        )
        .await
        .unwrap();

    sig.set_contract_check_output(
        &doc_id,
        ContractCheckOutput {
            status: ContractCheckStatus::Pending,
            signer_count: 1,
            signed_count: 0,
            rejected_count: 0,
            signature_url: None,
            signature_link_error: Some(SignatureLinkFallbackError::GraphQlErrors),
        },
    );

    let rep = service.run_autentique_poll_cycle().await.unwrap();
    assert_eq!(rep.checked_count, 1);
    assert_eq!(rep.pending_count, 1);
    assert_eq!(rep.error_count, 0);
    assert_eq!(rep.signature_link_backfill_error_count, 1);

    // Pending contract must remain intact (not dropped)
    let after = store
        .get_booking(created.booking_id)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(after.contract_status, ContractStatus::Pending);
    assert_eq!(
        after.autentique_document_id.as_deref(),
        Some(doc_id.as_str())
    );
    assert_eq!(after.autentique_signature_url, None);

    let joined_logs = logs.joined();
    assert!(joined_logs.contains("event=autentique_signature_link_backfill_failed"));
    assert!(joined_logs
        .contains("operation=check_contract_status outcome=error error_category=graphql_errors"));
    assert!(joined_logs.contains("signature_link_backfill_errors=1"));
    assert_no_pii_or_secret(&joined_logs);
}
