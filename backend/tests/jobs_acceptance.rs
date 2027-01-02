/*
[PT-BR]: Testes sintéticos de aceitação da fatia Svitanok (registro de trabalhos, vínculos Mistse/Zorya, fluxo feliz, transições inválidas, cancelamento, listagem por estado/período e IA desabilitada por padrão).
[EN-GB]: Synthetic acceptance tests for the Svitanok slice (job registry, Mistse/Zorya links, happy path, invalid transitions, cancellation, listing by state/period, and disabled-by-default AI).
[AI-CTX]:
@llm-context: Integration test suite at backend/tests/jobs_acceptance.rs.
@llm-invariant: Uses strictly synthetic identifiers; zero payments, zero photo files, zero personal/client/work data.
@llm-workflow: Verifies both InMemoryJobStore and live PostgreSQL PgJobStore with identical assertions.
*/

use std::sync::Arc;

use async_trait::async_trait;
use axum::body::Body;
use axum::http::{Request, StatusCode};
use http_body_util::BodyExt;
use serde_json::{json, Value};
use sqlx::postgres::PgPoolOptions;
use tower::ServiceExt;
use uuid::Uuid;

use tenorio_zorya_backend::ai::local_noop::LocalDeterministicProvider;
use tenorio_zorya_backend::ai::{AiError, AiProvider, AiRequest, AiResponse};
use tenorio_zorya_backend::booking::models::{BookableResource, Reservation};
use tenorio_zorya_backend::booking::postgres::PgBookingStore;
use tenorio_zorya_backend::booking::store::InMemoryBookingStore;
use tenorio_zorya_backend::finance::store::InMemoryFinanceStore;
use tenorio_zorya_backend::jobs::models::{JobState, PhotographyJob};
use tenorio_zorya_backend::jobs::postgres::PgJobStore;
use tenorio_zorya_backend::jobs::store::InMemoryJobStore;
use tenorio_zorya_backend::routes::{build_router, AppState};
use tenorio_zorya_backend::store::postgres::PgGalleryStore;
use tenorio_zorya_backend::store::InMemoryGalleryStore;
use tenorio_zorya_backend::study::store::InMemoryStudyStore;

struct MockJobsAiProvider;

#[async_trait]
impl AiProvider for MockJobsAiProvider {
    fn name(&self) -> &str {
        "mock-jobs"
    }

    async fn complete(&self, req: AiRequest) -> Result<AiResponse, AiError> {
        Ok(AiResponse {
            provider: self.name().to_string(),
            model: "synthetic-jobs-v1".to_string(),
            output: format!("suggestion:{}", req.prompt),
        })
    }
}

const TEST_SESSION_TOKEN: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";

async fn test_auth_store() -> Arc<dyn tenorio_zorya_backend::auth::store::AuthStore> {
    let store = tenorio_zorya_backend::auth::store::InMemoryAuthStore::new();
    let user = <tenorio_zorya_backend::auth::store::InMemoryAuthStore as tenorio_zorya_backend::auth::store::AuthStore>::create_user(
        &store,
        "syn-test-member",
        "$argon2id$v=19$m=19456,t=2,p=1$YWFhYWFhYWFhYWFhYWFhYQ$AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA",
        tenorio_zorya_backend::auth::models::Role::Member,
    )
    .await
    .expect("seed synthetic test user");
    let token_hash = tenorio_zorya_backend::auth::password::hash_session_token(TEST_SESSION_TOKEN);
    let expires_at = chrono::Utc::now() + chrono::Duration::hours(1);
    <tenorio_zorya_backend::auth::store::InMemoryAuthStore as tenorio_zorya_backend::auth::store::AuthStore>::create_session(
        &store,
        user.user_id,
        &token_hash,
        expires_at,
    )
    .await
    .expect("seed synthetic test session");
    Arc::new(store)
}

async fn send_json(
    app: &axum::Router,
    method: &str,
    uri: &str,
    payload: Option<Value>,
) -> (StatusCode, Value) {
    let builder = Request::builder()
        .method(method)
        .uri(uri)
        .header("cookie", format!("tenorio_session={TEST_SESSION_TOKEN}"))
        .header("x-requested-with", "tenorio-test")
        .header("origin", "https://tenorio.fot.br")
        .header("sec-fetch-site", "same-origin");
    let request = match payload {
        Some(body) => builder
            .header("content-type", "application/json")
            .body(Body::from(body.to_string()))
            .expect("request build"),
        None => builder.body(Body::empty()).expect("request build"),
    };
    let response = app.clone().oneshot(request).await.expect("router oneshot");
    let status = response.status();
    let bytes = response
        .into_body()
        .collect()
        .await
        .expect("collect body")
        .to_bytes();
    let json: Value = serde_json::from_slice(&bytes).expect("valid json body");
    (status, json)
}

async fn seed_reservation(app: &axum::Router) -> Reservation {
    let (status, resource_val) = send_json(
        app,
        "POST",
        "/api/v1/booking/resources",
        Some(json!({
            "name": "Synthetic Studio Svitanok",
            "resource_kind": "studio",
            "capacity": 2
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    let resource: BookableResource = serde_json::from_value(resource_val).expect("resource");

    let (status, _) = send_json(
        app,
        "POST",
        &format!(
            "/api/v1/booking/resources/{}/availability",
            resource.resource_id
        ),
        Some(json!({
            "weekday": 1,
            "start_time": "09:00:00",
            "end_time": "18:00:00"
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);

    let (status, reservation_val) = send_json(
        app,
        "POST",
        "/api/v1/booking/reservations",
        Some(json!({
            "resource_id": resource.resource_id,
            "holder_id": "syn-holder-001",
            "title": "Synthetic Shoot Slot",
            "start_at": "2026-12-21T10:00:00Z",
            "end_at": "2026-12-21T12:00:00Z"
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    serde_json::from_value(reservation_val).expect("reservation")
}

async fn seed_gallery(app: &axum::Router, gallery_id: &str) {
    let (status, _) = send_json(
        app,
        "POST",
        "/api/v1/galleries",
        Some(json!({
            "gallery_id": gallery_id,
            "title": "Synthetic Svitanok Gallery",
            "package_limit": 2,
            "items": [
                { "item_id": "syn-img-01", "filename": "syn_01.webp" },
                { "item_id": "syn-img-02", "filename": "syn_02.webp" }
            ]
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
}

async fn run_svitanok_jobs_assertions(app: &axum::Router) {
    // 1. Input validation
    let (status, _) = send_json(
        app,
        "POST",
        "/api/v1/jobs",
        Some(json!({
            "job_code": "   ",
            "title": "Synthetic Job",
            "scheduled_at": "2026-12-21T10:00:00Z"
        })),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);

    let (status, _) = send_json(
        app,
        "POST",
        "/api/v1/jobs",
        Some(json!({
            "job_code": "syn-job-empty-title",
            "title": "  ",
            "scheduled_at": "2026-12-21T10:00:00Z"
        })),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);

    // 2. Reject unknown linked reservation or gallery
    let unknown_reservation_id = Uuid::new_v4();
    let (status, body) = send_json(
        app,
        "POST",
        "/api/v1/jobs",
        Some(json!({
            "job_code": "syn-job-bad-res",
            "title": "Synthetic Job Bad Reservation",
            "scheduled_at": "2026-12-21T10:00:00Z",
            "reservation_id": unknown_reservation_id
        })),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert!(body["error"]
        .as_str()
        .unwrap_or_default()
        .contains("reservation"));

    let (status, body) = send_json(
        app,
        "POST",
        "/api/v1/jobs",
        Some(json!({
            "job_code": "syn-job-bad-gal",
            "title": "Synthetic Job Bad Gallery",
            "scheduled_at": "2026-12-21T10:00:00Z",
            "gallery_id": "syn-gallery-missing"
        })),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert!(body["error"]
        .as_str()
        .unwrap_or_default()
        .contains("gallery"));

    // 3. Seed valid Mistse reservation and Zorya gallery
    let reservation = seed_reservation(app).await;
    let gallery_id = "syn-gallery-svitanok-001";
    seed_gallery(app, gallery_id).await;

    // 4. Create happy-path job linked to Mistse reservation (gallery attached later on selection_sent)
    let (status, job_val) = send_json(
        app,
        "POST",
        "/api/v1/jobs",
        Some(json!({
            "job_code": "syn-job-001",
            "title": "Synthetic Session 001",
            "notes": "initial synthetic note",
            "scheduled_at": "2026-12-21T10:00:00Z",
            "reservation_id": reservation.reservation_id
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    let job: PhotographyJob = serde_json::from_value(job_val).expect("job");
    assert_eq!(job.state, JobState::Scheduled);
    assert_eq!(job.reservation_id, Some(reservation.reservation_id));
    assert_eq!(job.gallery_id, None);

    // Duplicate job_code rejected with 409 Conflict
    let (status, _) = send_json(
        app,
        "POST",
        "/api/v1/jobs",
        Some(json!({
            "job_code": "syn-job-001",
            "title": "Duplicate Synthetic Job",
            "scheduled_at": "2026-12-21T14:00:00Z"
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT);

    // Invalid jump: scheduled -> delivered and scheduled -> selection_sent
    for invalid_target in ["delivered", "selection_sent", "client_chose", "scheduled"] {
        let (status, _) = send_json(
            app,
            "POST",
            &format!("/api/v1/jobs/{}/transition", job.job_id),
            Some(json!({ "target_state": invalid_target })),
        )
        .await;
        assert_eq!(
            status,
            StatusCode::CONFLICT,
            "expected 409 for scheduled -> {invalid_target}"
        );
    }

    // Happy path step 1: scheduled -> photographed
    let (status, job_val) = send_json(
        app,
        "POST",
        &format!("/api/v1/jobs/{}/transition", job.job_id),
        Some(json!({ "target_state": "photographed" })),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let job: PhotographyJob = serde_json::from_value(job_val).expect("job");
    assert_eq!(job.state, JobState::Photographed);
    assert!(job.photographed_at.is_some());

    // Invalid jump from photographed -> delivered
    let (status, _) = send_json(
        app,
        "POST",
        &format!("/api/v1/jobs/{}/transition", job.job_id),
        Some(json!({ "target_state": "delivered" })),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT);

    // Reject unknown gallery when transitioning to selection_sent
    let (status, _) = send_json(
        app,
        "POST",
        &format!("/api/v1/jobs/{}/transition", job.job_id),
        Some(json!({
            "target_state": "selection_sent",
            "gallery_id": "syn-gallery-unknown"
        })),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);

    // Happy path step 2: photographed -> selection_sent (attach valid Zorya gallery)
    let (status, job_val) = send_json(
        app,
        "POST",
        &format!("/api/v1/jobs/{}/transition", job.job_id),
        Some(json!({
            "target_state": "selection_sent",
            "gallery_id": gallery_id
        })),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let job: PhotographyJob = serde_json::from_value(job_val).expect("job");
    assert_eq!(job.state, JobState::SelectionSent);
    assert_eq!(job.gallery_id.as_deref(), Some(gallery_id));
    assert!(job.selection_sent_at.is_some());

    // Happy path step 3: selection_sent -> client_chose
    let (status, job_val) = send_json(
        app,
        "POST",
        &format!("/api/v1/jobs/{}/transition", job.job_id),
        Some(json!({ "target_state": "client_chose" })),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let job: PhotographyJob = serde_json::from_value(job_val).expect("job");
    assert_eq!(job.state, JobState::ClientChose);
    assert!(job.client_chose_at.is_some());

    // Happy path step 4: client_chose -> delivered
    let (status, job_val) = send_json(
        app,
        "POST",
        &format!("/api/v1/jobs/{}/transition", job.job_id),
        Some(json!({ "target_state": "delivered" })),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let job: PhotographyJob = serde_json::from_value(job_val).expect("job");
    assert_eq!(job.state, JobState::Delivered);
    assert!(job.delivered_at.is_some());

    // Fetch single job confirms both linked identifiers
    let (status, fetched_val) =
        send_json(app, "GET", &format!("/api/v1/jobs/{}", job.job_id), None).await;
    assert_eq!(status, StatusCode::OK);
    let fetched: PhotographyJob = serde_json::from_value(fetched_val).expect("fetched job");
    assert_eq!(fetched.reservation_id, Some(reservation.reservation_id));
    assert_eq!(fetched.gallery_id.as_deref(), Some(gallery_id));
    assert_eq!(fetched.state, JobState::Delivered);

    // Any transition out of delivered (including cancel) is rejected with 409 Conflict
    let (status, _) = send_json(
        app,
        "POST",
        &format!("/api/v1/jobs/{}/cancel", job.job_id),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT);
    let (status, _) = send_json(
        app,
        "POST",
        &format!("/api/v1/jobs/{}/transition", job.job_id),
        Some(json!({ "target_state": "photographed" })),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT);

    // 5. Cancellation flow from non-final state
    let (status, cancel_job_val) = send_json(
        app,
        "POST",
        "/api/v1/jobs",
        Some(json!({
            "job_code": "syn-job-002",
            "title": "Synthetic Cancelled Session",
            "scheduled_at": "2026-12-22T15:00:00Z"
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    let cancel_job: PhotographyJob = serde_json::from_value(cancel_job_val).expect("cancel job");

    let (status, cancelled_val) = send_json(
        app,
        "POST",
        &format!("/api/v1/jobs/{}/cancel", cancel_job.job_id),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let cancelled: PhotographyJob = serde_json::from_value(cancelled_val).expect("cancelled");
    assert_eq!(cancelled.state, JobState::Cancelled);
    assert!(cancelled.cancelled_at.is_some());

    // Double cancel and transition out of cancelled rejected with 409 Conflict
    let (status, _) = send_json(
        app,
        "POST",
        &format!("/api/v1/jobs/{}/cancel", cancel_job.job_id),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT);
    let (status, _) = send_json(
        app,
        "POST",
        &format!("/api/v1/jobs/{}/transition", cancel_job.job_id),
        Some(json!({ "target_state": "photographed" })),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT);

    // 6. Create one more scheduled job for listing filters
    let (status, scheduled_val) = send_json(
        app,
        "POST",
        "/api/v1/jobs",
        Some(json!({
            "job_code": "syn-job-003",
            "title": "Synthetic Scheduled Session",
            "scheduled_at": "2026-12-25T11:00:00Z"
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    let scheduled: PhotographyJob = serde_json::from_value(scheduled_val).expect("scheduled");

    // List by state
    let (status, delivered_list) =
        send_json(app, "GET", "/api/v1/jobs?state=delivered", None).await;
    assert_eq!(status, StatusCode::OK);
    let delivered_jobs: Vec<PhotographyJob> =
        serde_json::from_value(delivered_list).expect("delivered list");
    assert_eq!(delivered_jobs.len(), 1);
    assert_eq!(delivered_jobs[0].job_id, job.job_id);

    let (status, cancelled_list) =
        send_json(app, "GET", "/api/v1/jobs?state=cancelled", None).await;
    assert_eq!(status, StatusCode::OK);
    let cancelled_jobs: Vec<PhotographyJob> =
        serde_json::from_value(cancelled_list).expect("cancelled list");
    assert_eq!(cancelled_jobs.len(), 1);
    assert_eq!(cancelled_jobs[0].job_id, cancel_job.job_id);

    // List by date
    let (status, date_list) = send_json(app, "GET", "/api/v1/jobs?date=2026-12-25", None).await;
    assert_eq!(status, StatusCode::OK);
    let date_jobs: Vec<PhotographyJob> = serde_json::from_value(date_list).expect("date list");
    assert_eq!(date_jobs.len(), 1);
    assert_eq!(date_jobs[0].job_id, scheduled.job_id);

    // List by period (from/to)
    let (status, period_list) = send_json(
        app,
        "GET",
        "/api/v1/jobs?from=2026-12-21T00:00:00Z&to=2026-12-22T23:59:59Z",
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let period_jobs: Vec<PhotographyJob> =
        serde_json::from_value(period_list).expect("period list");
    assert_eq!(period_jobs.len(), 2);

    // Invalid period query rejected with 400 Bad Request
    let (status, _) = send_json(
        app,
        "GET",
        "/api/v1/jobs?date=2026-12-21&from=2026-12-21T00:00:00Z",
        None,
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);

    // 7. Job queue prioritization, versioned deliveries, warranties, and idempotent batch commands
    let (status, urgent_val) = send_json(
        app,
        "POST",
        "/api/v1/jobs",
        Some(json!({
            "job_code": "syn-job-004-urgent",
            "title": "Synthetic Urgent Queue Job",
            "scheduled_at": "2026-12-26T10:00:00Z",
            "priority": 1,
            "due_at": "2026-12-20T10:00:00Z",
            "delivery_channel": "download_archive",
            "warranty_days": 45
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    let urgent_job: PhotographyJob = serde_json::from_value(urgent_val).expect("urgent job");
    assert_eq!(urgent_job.priority, 1);
    assert_eq!(urgent_job.warranty_days, 45);

    let (status, queue_val) = send_json(app, "GET", "/api/v1/jobs/queue", None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(queue_val["total_active"], 2);
    assert!(queue_val["overdue_count"].as_u64().unwrap_or(0) >= 1);
    assert_eq!(
        queue_val["items"][0]["job_id"].as_str(),
        Some(urgent_job.job_id.to_string().as_str())
    );

    // PII in delivery reference is rejected with 400 Bad Request
    let (status, _) = send_json(
        app,
        "POST",
        &format!("/api/v1/jobs/{}/deliveries", urgent_job.job_id),
        Some(json!({
            "status": "ready",
            "delivery_reference": "cliente@exemplo.com"
        })),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);

    // Record versioned deliveries v1 (ready) -> v2 (delivered, auto-activates warranty)
    let (status, del1) = send_json(
        app,
        "POST",
        &format!("/api/v1/jobs/{}/deliveries", urgent_job.job_id),
        Some(json!({
            "channel": "download_archive",
            "status": "ready",
            "asset_count": 32,
            "delivery_reference": "syn-archive-004-v1",
            "notes": "Synthetic archive prepared"
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    assert_eq!(del1["delivery"]["version"], 1);
    assert_eq!(del1["job"]["delivery_status"], "ready");

    let (status, del2) = send_json(
        app,
        "POST",
        &format!("/api/v1/jobs/{}/deliveries", urgent_job.job_id),
        Some(json!({
            "status": "delivered",
            "asset_count": 32,
            "delivery_reference": "syn-archive-004-v2"
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    assert_eq!(del2["delivery"]["version"], 2);
    assert_eq!(del2["job"]["delivery_status"], "delivered");
    assert_eq!(del2["job"]["warranty_status"], "active");

    let (status, del_list) = send_json(
        app,
        "GET",
        &format!("/api/v1/jobs/{}/deliveries", urgent_job.job_id),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(del_list.as_array().map(Vec::len), Some(2));
    assert_eq!(del_list[0]["version"], 2);

    // Delivery on cancelled job is rejected with 409 Conflict
    let (status, _) = send_json(
        app,
        "POST",
        &format!("/api/v1/jobs/{}/deliveries", cancel_job.job_id),
        Some(json!({ "status": "ready" })),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT);

    // Warranty lifecycle: open_claim -> resolve_claim -> extend
    let (status, w_claim) = send_json(
        app,
        "POST",
        &format!("/api/v1/jobs/{}/warranties", urgent_job.job_id),
        Some(json!({
            "action": "open_claim",
            "reason": "Synthetic re-export verification"
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    assert_eq!(w_claim["job"]["warranty_status"], "claim_open");

    let (status, w_resolved) = send_json(
        app,
        "POST",
        &format!("/api/v1/jobs/{}/warranties", urgent_job.job_id),
        Some(json!({
            "action": "resolve_claim",
            "resolution": "Synthetic package re-verified"
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    assert_eq!(w_resolved["job"]["warranty_status"], "resolved");

    let (status, w_ext) = send_json(
        app,
        "POST",
        &format!("/api/v1/jobs/{}/warranties", urgent_job.job_id),
        Some(json!({
            "action": "extend",
            "extend_days": 15,
            "reason": "Synthetic courtesy extension"
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    assert!(w_ext["job"]["warranty_expires_at"].is_string());

    let (status, w_list) = send_json(
        app,
        "GET",
        &format!("/api/v1/jobs/{}/warranties", urgent_job.job_id),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(w_list.as_array().map(Vec::len), Some(4));

    // Idempotent batch command: first execution (201), exact replay (200), payload mismatch (409)
    let batch_payload = json!({
        "idempotency_key": "syn-batch-key-001",
        "action": "transition_state",
        "job_ids": [urgent_job.job_id, scheduled.job_id, cancel_job.job_id],
        "target_state": "photographed",
        "notes": "Synthetic batch shoot completion"
    });
    let (status, batch1) = send_json(
        app,
        "POST",
        "/api/v1/jobs/batches",
        Some(batch_payload.clone()),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    assert_eq!(batch1["idempotent_replay"], false);
    assert_eq!(batch1["total_count"], 3);
    assert_eq!(batch1["succeeded_count"], 2);
    assert_eq!(batch1["failed_count"], 1);

    let (status, batch_replay) =
        send_json(app, "POST", "/api/v1/jobs/batches", Some(batch_payload)).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(batch_replay["idempotent_replay"], true);
    assert_eq!(batch_replay["batch_id"], batch1["batch_id"]);
    assert_eq!(batch_replay["succeeded_count"], 2);

    let (status, _) = send_json(
        app,
        "POST",
        "/api/v1/jobs/batches",
        Some(json!({
            "idempotency_key": "syn-batch-key-001",
            "action": "transition_state",
            "job_ids": [urgent_job.job_id],
            "target_state": "selection_sent"
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT);

    let (status, batches_list) = send_json(app, "GET", "/api/v1/jobs/batches?limit=5", None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(batches_list.as_array().map(Vec::len), Some(1));
}

#[tokio::test]
async fn in_memory_svitanok_jobs_flow() {
    let app = build_router(AppState {
        store: Arc::new(InMemoryGalleryStore::new()),
        booking: Arc::new(InMemoryBookingStore::new()),
        public_booking: Arc::new(
            tenorio_zorya_backend::public_booking::service::PublicBookingService::default_disabled(
            ),
        ),
        catalog: Arc::new(tenorio_zorya_backend::catalog::store::InMemoryCatalogStore::new()),
        catalog_config: tenorio_zorya_backend::catalog::models::CatalogConfig::default(),
        jobs: Arc::new(InMemoryJobStore::new()),
        finance: Arc::new(InMemoryFinanceStore::new()),
        inbound: Arc::new(tenorio_zorya_backend::inbound::store::InMemoryInboundStore::new()),
        study: Arc::new(InMemoryStudyStore::new()),
        whatsapp: Arc::new(
            tenorio_zorya_backend::whatsapp::routes::WhatsAppGateway::default_mock(),
        ),
        mailflow: Arc::new(
            tenorio_zorya_backend::mailflow::routes::MailflowService::default_mock(),
        ),
        ai: Arc::new(LocalDeterministicProvider),
        auth: test_auth_store().await,
        auth_config: tenorio_zorya_backend::auth::models::AuthConfig::default(),
        login_limiter: tenorio_zorya_backend::auth::middleware::LoginRateLimiter::new(),
        ai_enabled: false,
    });
    run_svitanok_jobs_assertions(&app).await;
}

#[tokio::test]
async fn svitanok_scoped_auth_session_isolation_and_rbac() {
    use tenorio_zorya_backend::auth::models::Role;
    use tenorio_zorya_backend::auth::password::hash_password;
    use tenorio_zorya_backend::jobs::routes::{
        svitanok_isolated_routes_with_accounts, SvitanokOperatorAccount,
    };

    let ops_pass = "syn-svitanok-ops-pass-2026";
    let viewer_pass = "syn-svitanok-view-pass-2026";
    let isolated = svitanok_isolated_routes_with_accounts(
        vec![
            SvitanokOperatorAccount {
                operator_id: Uuid::new_v4(),
                username: "syn-ops".to_string(),
                password_hash: hash_password(ops_pass).expect("argon2id ops hash"),
                role: Role::Member,
                active: true,
            },
            SvitanokOperatorAccount {
                operator_id: Uuid::new_v4(),
                username: "syn-viewer".to_string(),
                password_hash: hash_password(viewer_pass).expect("argon2id viewer hash"),
                role: Role::Viewer,
                active: true,
            },
        ],
        false,
    );

    let full_app = build_router(AppState {
        store: Arc::new(InMemoryGalleryStore::new()),
        booking: Arc::new(InMemoryBookingStore::new()),
        public_booking: Arc::new(
            tenorio_zorya_backend::public_booking::service::PublicBookingService::default_disabled(
            ),
        ),
        catalog: Arc::new(tenorio_zorya_backend::catalog::store::InMemoryCatalogStore::new()),
        catalog_config: tenorio_zorya_backend::catalog::models::CatalogConfig::default(),
        jobs: Arc::new(InMemoryJobStore::new()),
        finance: Arc::new(InMemoryFinanceStore::new()),
        inbound: Arc::new(tenorio_zorya_backend::inbound::store::InMemoryInboundStore::new()),
        study: Arc::new(InMemoryStudyStore::new()),
        whatsapp: Arc::new(
            tenorio_zorya_backend::whatsapp::routes::WhatsAppGateway::default_mock(),
        ),
        mailflow: Arc::new(
            tenorio_zorya_backend::mailflow::routes::MailflowService::default_mock(),
        ),
        ai: Arc::new(LocalDeterministicProvider),
        auth: test_auth_store().await,
        auth_config: tenorio_zorya_backend::auth::models::AuthConfig::default(),
        login_limiter: tenorio_zorya_backend::auth::middleware::LoginRateLimiter::new(),
        ai_enabled: false,
    });

    // 1. Shared tenorio_session is REJECTED on /api/svitanok/* (zero SSO / zero shared session)
    let req_shared = Request::builder()
        .method("GET")
        .uri("/api/svitanok/queue")
        .header("cookie", format!("tenorio_session={TEST_SESSION_TOKEN}"))
        .body(Body::empty())
        .expect("req");
    let resp_shared = isolated.clone().oneshot(req_shared).await.expect("oneshot");
    assert_eq!(resp_shared.status(), StatusCode::UNAUTHORIZED);

    // 2. Login via Argon2id on /api/svitanok/auth/login -> issues isolated svitanok_session cookie
    let login_req = Request::builder()
        .method("POST")
        .uri("/api/svitanok/auth/login")
        .header("content-type", "application/json")
        .body(Body::from(
            json!({ "username": "syn-ops", "password": ops_pass }).to_string(),
        ))
        .expect("login req");
    let login_resp = isolated.clone().oneshot(login_req).await.expect("login");
    assert_eq!(login_resp.status(), StatusCode::OK);
    assert_eq!(
        login_resp
            .headers()
            .get("x-svitanok-scope")
            .and_then(|v| v.to_str().ok()),
        Some("isolated-synthetic")
    );
    assert_eq!(
        login_resp
            .headers()
            .get("cache-control")
            .and_then(|v| v.to_str().ok()),
        Some("no-store, max-age=0")
    );
    let set_cookie = login_resp
        .headers()
        .get("set-cookie")
        .and_then(|v| v.to_str().ok())
        .expect("svitanok_session cookie")
        .to_string();
    assert!(set_cookie.starts_with("svitanok_session="));
    assert!(set_cookie.contains("HttpOnly"));
    assert!(set_cookie.contains("Path=/api/svitanok"));
    let svt_cookie_pair = set_cookie
        .split(';')
        .next()
        .expect("cookie pair")
        .to_string();

    // 3. Isolated svitanok_session is REJECTED on /api/v1/jobs (reverse isolation)
    let req_cross = Request::builder()
        .method("GET")
        .uri("/api/v1/jobs")
        .header("cookie", &svt_cookie_pair)
        .body(Body::empty())
        .expect("cross req");
    let resp_cross = full_app.clone().oneshot(req_cross).await.expect("cross");
    assert_eq!(resp_cross.status(), StatusCode::UNAUTHORIZED);

    // 4. Write without X-Requested-With CSRF header is rejected with 403 Forbidden
    let req_no_csrf = Request::builder()
        .method("POST")
        .uri("/api/svitanok/jobs")
        .header("cookie", &svt_cookie_pair)
        .header("content-type", "application/json")
        .body(Body::from(
            json!({
                "job_code": "syn-svt-nocsrf",
                "title": "No CSRF",
                "scheduled_at": "2026-12-26T12:00:00Z"
            })
            .to_string(),
        ))
        .expect("no csrf req");
    let resp_no_csrf = isolated.clone().oneshot(req_no_csrf).await.expect("nocsrf");
    assert_eq!(resp_no_csrf.status(), StatusCode::FORBIDDEN);

    // 5. Read seeded synthetic queue & run idempotent batch replay via /api/svitanok/batches
    let req_queue = Request::builder()
        .method("GET")
        .uri("/api/svitanok/queue")
        .header("cookie", &svt_cookie_pair)
        .body(Body::empty())
        .expect("queue req");
    let resp_queue = isolated.clone().oneshot(req_queue).await.expect("queue");
    assert_eq!(resp_queue.status(), StatusCode::OK);
    let q_bytes = resp_queue
        .into_body()
        .collect()
        .await
        .expect("bytes")
        .to_bytes();
    let q_json: Value = serde_json::from_slice(&q_bytes).expect("queue json");
    assert!(q_json["total_active"].as_u64().unwrap_or(0) >= 3);
    let first_job_id = q_json["items"][0]["job_id"]
        .as_str()
        .expect("seeded job id")
        .to_string();

    let batch_body = json!({
        "action": "update_delivery",
        "job_ids": [first_job_id],
        "delivery_status": "ready",
        "delivery_reference": "syn-iso-pkg-01"
    })
    .to_string();
    let req_b1 = Request::builder()
        .method("POST")
        .uri("/api/svitanok/batches")
        .header("cookie", &svt_cookie_pair)
        .header("x-requested-with", "svitanok-ui")
        .header("idempotency-key", "syn-iso-batch-001")
        .header("content-type", "application/json")
        .body(Body::from(batch_body.clone()))
        .expect("b1");
    let resp_b1 = isolated.clone().oneshot(req_b1).await.expect("b1");
    assert_eq!(resp_b1.status(), StatusCode::CREATED);

    let req_b2 = Request::builder()
        .method("POST")
        .uri("/api/svitanok/batches")
        .header("cookie", &svt_cookie_pair)
        .header("x-requested-with", "svitanok-ui")
        .header("idempotency-key", "syn-iso-batch-001")
        .header("content-type", "application/json")
        .body(Body::from(batch_body))
        .expect("b2");
    let resp_b2 = isolated.clone().oneshot(req_b2).await.expect("b2");
    assert_eq!(resp_b2.status(), StatusCode::OK);

    // 6. Viewer login: reads allowed, writes forbidden
    let viewer_login = Request::builder()
        .method("POST")
        .uri("/api/svitanok/auth/login")
        .header("content-type", "application/json")
        .body(Body::from(
            json!({ "username": "syn-viewer", "password": viewer_pass }).to_string(),
        ))
        .expect("viewer login");
    let viewer_resp = isolated
        .clone()
        .oneshot(viewer_login)
        .await
        .expect("viewer");
    assert_eq!(viewer_resp.status(), StatusCode::OK);
    let viewer_cookie = viewer_resp
        .headers()
        .get("set-cookie")
        .and_then(|v| v.to_str().ok())
        .expect("viewer cookie")
        .split(';')
        .next()
        .expect("pair")
        .to_string();

    let viewer_write = Request::builder()
        .method("POST")
        .uri("/api/svitanok/jobs")
        .header("cookie", &viewer_cookie)
        .header("x-requested-with", "svitanok-ui")
        .header("content-type", "application/json")
        .body(Body::from(
            json!({
                "job_code": "syn-viewer-blocked",
                "title": "Viewer Write Blocked",
                "scheduled_at": "2026-12-26T12:00:00Z"
            })
            .to_string(),
        ))
        .expect("viewer write");
    let viewer_write_resp = isolated
        .clone()
        .oneshot(viewer_write)
        .await
        .expect("viewer write");
    assert_eq!(viewer_write_resp.status(), StatusCode::FORBIDDEN);

    // 7. Logout revokes svitanok_session server-side
    let logout_req = Request::builder()
        .method("POST")
        .uri("/api/svitanok/auth/logout")
        .header("cookie", &svt_cookie_pair)
        .header("x-requested-with", "svitanok-ui")
        .body(Body::empty())
        .expect("logout");
    let logout_resp = isolated.clone().oneshot(logout_req).await.expect("logout");
    assert_eq!(logout_resp.status(), StatusCode::OK);

    let after_logout = Request::builder()
        .method("GET")
        .uri("/api/svitanok/auth/me")
        .header("cookie", &svt_cookie_pair)
        .body(Body::empty())
        .expect("me after logout");
    let after_logout_resp = isolated
        .clone()
        .oneshot(after_logout)
        .await
        .expect("after logout");
    assert_eq!(after_logout_resp.status(), StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn svitanok_ai_suggestions_gate() {
    let disabled_app = build_router(AppState {
        store: Arc::new(InMemoryGalleryStore::new()),
        booking: Arc::new(InMemoryBookingStore::new()),
        public_booking: Arc::new(
            tenorio_zorya_backend::public_booking::service::PublicBookingService::default_disabled(
            ),
        ),
        catalog: Arc::new(tenorio_zorya_backend::catalog::store::InMemoryCatalogStore::new()),
        catalog_config: tenorio_zorya_backend::catalog::models::CatalogConfig::default(),
        jobs: Arc::new(InMemoryJobStore::new()),
        finance: Arc::new(InMemoryFinanceStore::new()),
        inbound: Arc::new(tenorio_zorya_backend::inbound::store::InMemoryInboundStore::new()),
        study: Arc::new(InMemoryStudyStore::new()),
        whatsapp: Arc::new(
            tenorio_zorya_backend::whatsapp::routes::WhatsAppGateway::default_mock(),
        ),
        mailflow: Arc::new(
            tenorio_zorya_backend::mailflow::routes::MailflowService::default_mock(),
        ),
        ai: Arc::new(LocalDeterministicProvider),
        auth: test_auth_store().await,
        auth_config: tenorio_zorya_backend::auth::models::AuthConfig::default(),
        login_limiter: tenorio_zorya_backend::auth::middleware::LoginRateLimiter::new(),
        ai_enabled: false,
    });
    let (status, body) = send_json(
        &disabled_app,
        "POST",
        "/api/v1/jobs/ai/suggestions",
        Some(json!({ "goal": "summarize open shoots" })),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert!(body["error"]
        .as_str()
        .unwrap_or_default()
        .contains("disabled"));

    let local_app = build_router(AppState {
        store: Arc::new(InMemoryGalleryStore::new()),
        booking: Arc::new(InMemoryBookingStore::new()),
        public_booking: Arc::new(
            tenorio_zorya_backend::public_booking::service::PublicBookingService::default_disabled(
            ),
        ),
        catalog: Arc::new(tenorio_zorya_backend::catalog::store::InMemoryCatalogStore::new()),
        catalog_config: tenorio_zorya_backend::catalog::models::CatalogConfig::default(),
        jobs: Arc::new(InMemoryJobStore::new()),
        finance: Arc::new(InMemoryFinanceStore::new()),
        inbound: Arc::new(tenorio_zorya_backend::inbound::store::InMemoryInboundStore::new()),
        study: Arc::new(InMemoryStudyStore::new()),
        whatsapp: Arc::new(
            tenorio_zorya_backend::whatsapp::routes::WhatsAppGateway::default_mock(),
        ),
        mailflow: Arc::new(
            tenorio_zorya_backend::mailflow::routes::MailflowService::default_mock(),
        ),
        ai: Arc::new(LocalDeterministicProvider),
        auth: test_auth_store().await,
        auth_config: tenorio_zorya_backend::auth::models::AuthConfig::default(),
        login_limiter: tenorio_zorya_backend::auth::middleware::LoginRateLimiter::new(),
        ai_enabled: true,
    });
    let (status, body) = send_json(
        &local_app,
        "POST",
        "/api/v1/jobs/ai/suggestions",
        Some(json!({ "state": "selection_sent", "goal": "draft reminder checklist" })),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["provider"], "local");

    let custom_app = build_router(AppState {
        store: Arc::new(InMemoryGalleryStore::new()),
        booking: Arc::new(InMemoryBookingStore::new()),
        public_booking: Arc::new(
            tenorio_zorya_backend::public_booking::service::PublicBookingService::default_disabled(
            ),
        ),
        catalog: Arc::new(tenorio_zorya_backend::catalog::store::InMemoryCatalogStore::new()),
        catalog_config: tenorio_zorya_backend::catalog::models::CatalogConfig::default(),
        jobs: Arc::new(InMemoryJobStore::new()),
        finance: Arc::new(InMemoryFinanceStore::new()),
        inbound: Arc::new(tenorio_zorya_backend::inbound::store::InMemoryInboundStore::new()),
        study: Arc::new(InMemoryStudyStore::new()),
        whatsapp: Arc::new(
            tenorio_zorya_backend::whatsapp::routes::WhatsAppGateway::default_mock(),
        ),
        mailflow: Arc::new(
            tenorio_zorya_backend::mailflow::routes::MailflowService::default_mock(),
        ),
        ai: Arc::new(MockJobsAiProvider),
        auth: test_auth_store().await,
        auth_config: tenorio_zorya_backend::auth::models::AuthConfig::default(),
        login_limiter: tenorio_zorya_backend::auth::middleware::LoginRateLimiter::new(),
        ai_enabled: true,
    });
    let (status, body) = send_json(
        &custom_app,
        "POST",
        "/api/v1/jobs/ai/suggestions",
        Some(json!({ "goal": "prioritize delivery queue" })),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["provider"], "mock-jobs");
    assert!(body["suggestion"]
        .as_str()
        .unwrap_or_default()
        .contains("prioritize delivery queue"));
}

#[tokio::test]
async fn postgres_svitanok_jobs_flow() {
    let Ok(database_url) = std::env::var("DATABASE_URL") else {
        eprintln!("SKIP: postgres_svitanok_jobs_flow (DATABASE_URL not set)");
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
        "TRUNCATE TABLE svitanok_batch_commands, svitanok_job_warranties, svitanok_job_deliveries, photography_jobs, booking_reservations, booking_availability_windows, booking_resources, galleries CASCADE",
    )
    .execute(&pool)
    .await
    .expect("truncate svitanok tables");

    let app = build_router(AppState {
        store: Arc::new(gallery_store),
        booking: Arc::new(PgBookingStore::new(pool.clone())),
        public_booking: Arc::new(
            tenorio_zorya_backend::public_booking::service::PublicBookingService::default_disabled(
            ),
        ),
        catalog: Arc::new(tenorio_zorya_backend::catalog::store::InMemoryCatalogStore::new()),
        catalog_config: tenorio_zorya_backend::catalog::models::CatalogConfig::default(),
        jobs: Arc::new(PgJobStore::new(pool)),
        finance: Arc::new(InMemoryFinanceStore::new()),
        inbound: Arc::new(tenorio_zorya_backend::inbound::store::InMemoryInboundStore::new()),
        study: Arc::new(InMemoryStudyStore::new()),
        whatsapp: Arc::new(
            tenorio_zorya_backend::whatsapp::routes::WhatsAppGateway::default_mock(),
        ),
        mailflow: Arc::new(
            tenorio_zorya_backend::mailflow::routes::MailflowService::default_mock(),
        ),
        ai: Arc::new(LocalDeterministicProvider),
        auth: test_auth_store().await,
        auth_config: tenorio_zorya_backend::auth::models::AuthConfig::default(),
        login_limiter: tenorio_zorya_backend::auth::middleware::LoginRateLimiter::new(),
        ai_enabled: false,
    });
    run_svitanok_jobs_assertions(&app).await;
}
