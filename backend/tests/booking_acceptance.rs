/*
[PT-BR]: Testes sintéticos de aceitação da fatia de reservas do Mistse (recursos, janelas de disponibilidade, conflitos, encaixes adjacentes, cancelamento, listagem e IA desabilitada por padrão).
[EN-GB]: Synthetic acceptance tests for the Mistse booking slice (resources, availability windows, conflicts, adjacent slots, cancellation, listing, and disabled-by-default AI).
[AI-CTX]:
@llm-context: Integration test suite at backend/tests/booking_acceptance.rs.
@llm-invariant: Uses strictly synthetic fixtures and holder identifiers; zero payments, zero personal, client, or work data.
@llm-workflow: Verifies both InMemoryBookingStore and live PostgreSQL PgBookingStore with identical assertions.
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
use tenorio_zorya_backend::booking::models::{
    AvailabilityWindow, BookableResource, Reservation, ReservationStatus, ResourceKind,
};
use tenorio_zorya_backend::booking::postgres::PgBookingStore;
use tenorio_zorya_backend::booking::store::InMemoryBookingStore;
use tenorio_zorya_backend::finance::store::InMemoryFinanceStore;
use tenorio_zorya_backend::jobs::store::InMemoryJobStore;
use tenorio_zorya_backend::routes::{build_router, AppState};
use tenorio_zorya_backend::store::postgres::PgGalleryStore;
use tenorio_zorya_backend::store::InMemoryGalleryStore;
use tenorio_zorya_backend::study::store::InMemoryStudyStore;

struct MockBookingAiProvider;

#[async_trait]
impl AiProvider for MockBookingAiProvider {
    fn name(&self) -> &str {
        "mock-booking"
    }

    async fn complete(&self, req: AiRequest) -> Result<AiResponse, AiError> {
        Ok(AiResponse {
            provider: self.name().to_string(),
            model: "synthetic-booking-v1".to_string(),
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

async fn run_mistse_booking_assertions(app: &axum::Router) {
    // 1. Validate resource input guards
    let (status, _) = send_json(
        app,
        "POST",
        "/api/v1/booking/resources",
        Some(json!({
            "name": "   ",
            "resource_kind": "studio"
        })),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);

    let (status, _) = send_json(
        app,
        "POST",
        "/api/v1/booking/resources",
        Some(json!({
            "name": "Synthetic Zero Capacity",
            "resource_kind": "room",
            "capacity": 0
        })),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);

    // 2. Create synthetic resources (studio, room, equipment)
    let (status, studio_val) = send_json(
        app,
        "POST",
        "/api/v1/booking/resources",
        Some(json!({
            "name": "Synthetic Studio A",
            "resource_kind": "studio",
            "description": "Generic daylight space for synthetic tests",
            "capacity": 4
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    let studio: BookableResource = serde_json::from_value(studio_val).expect("studio json");
    assert_eq!(studio.resource_kind, ResourceKind::Studio);
    assert_eq!(studio.capacity, 4);
    assert!(studio.active);

    let (status, room_val) = send_json(
        app,
        "POST",
        "/api/v1/booking/resources",
        Some(json!({
            "name": "Synthetic Room B",
            "resource_kind": "room"
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    let room: BookableResource = serde_json::from_value(room_val).expect("room json");
    assert_eq!(room.resource_kind, ResourceKind::Room);

    let (status, equipment_val) = send_json(
        app,
        "POST",
        "/api/v1/booking/resources",
        Some(json!({
            "name": "Synthetic Tripod Kit",
            "resource_kind": "equipment"
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    let equipment: BookableResource =
        serde_json::from_value(equipment_val).expect("equipment json");
    assert_eq!(equipment.resource_kind, ResourceKind::Equipment);

    let (status, resources_val) = send_json(app, "GET", "/api/v1/booking/resources", None).await;
    assert_eq!(status, StatusCode::OK);
    let resources: Vec<BookableResource> =
        serde_json::from_value(resources_val).expect("resources list");
    assert_eq!(resources.len(), 3);

    // 3. Unknown resource -> 404
    let unknown_id = Uuid::new_v4();
    let (status, _) = send_json(
        app,
        "GET",
        &format!("/api/v1/booking/resources/{unknown_id}"),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);

    // 4. Availability window validation and setup (2026-12-21 is Monday -> ISO weekday 1)
    let (status, _) = send_json(
        app,
        "POST",
        &format!(
            "/api/v1/booking/resources/{}/availability",
            studio.resource_id
        ),
        Some(json!({
            "weekday": 8,
            "start_time": "09:00:00",
            "end_time": "18:00:00"
        })),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);

    let (status, _) = send_json(
        app,
        "POST",
        &format!(
            "/api/v1/booking/resources/{}/availability",
            studio.resource_id
        ),
        Some(json!({
            "weekday": 1,
            "start_time": "18:00:00",
            "end_time": "09:00:00"
        })),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);

    let (status, win_val) = send_json(
        app,
        "POST",
        &format!(
            "/api/v1/booking/resources/{}/availability",
            studio.resource_id
        ),
        Some(json!({
            "weekday": 1,
            "start_time": "09:00:00",
            "end_time": "18:00:00"
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    let win: AvailabilityWindow = serde_json::from_value(win_val).expect("window json");
    assert_eq!(win.weekday, 1);

    let (status, windows_val) = send_json(
        app,
        "GET",
        &format!(
            "/api/v1/booking/resources/{}/availability",
            studio.resource_id
        ),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let windows: Vec<AvailabilityWindow> =
        serde_json::from_value(windows_val).expect("windows list");
    assert_eq!(windows.len(), 1);

    // 5. Reject booking outside availability window and invalid time range
    let (status, _) = send_json(
        app,
        "POST",
        "/api/v1/booking/reservations",
        Some(json!({
            "resource_id": studio.resource_id,
            "holder_id": "syn-holder-001",
            "title": "Inverted Slot",
            "start_at": "2026-12-21T12:00:00Z",
            "end_at": "2026-12-21T10:00:00Z"
        })),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);

    let (status, outside_err) = send_json(
        app,
        "POST",
        "/api/v1/booking/reservations",
        Some(json!({
            "resource_id": studio.resource_id,
            "holder_id": "syn-holder-001",
            "title": "Early Slot",
            "start_at": "2026-12-21T07:00:00Z",
            "end_at": "2026-12-21T09:00:00Z"
        })),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert!(outside_err["error"]
        .as_str()
        .unwrap_or_default()
        .contains("outside"));

    // 6. Create base active reservation: 10:00-12:00 UTC on Monday 2026-12-21
    let (status, r1_val) = send_json(
        app,
        "POST",
        "/api/v1/booking/reservations",
        Some(json!({
            "resource_id": studio.resource_id,
            "holder_id": "syn-holder-001",
            "title": "Synthetic Session 1",
            "notes": "Synthetic notes only",
            "start_at": "2026-12-21T10:00:00Z",
            "end_at": "2026-12-21T12:00:00Z"
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    let r1: Reservation = serde_json::from_value(r1_val).expect("reservation 1 json");
    assert_eq!(r1.status, ReservationStatus::Active);

    // 7. Reject overlapping reservations on the same resource (409 Conflict)
    let overlapping_slots = [
        ("2026-12-21T10:00:00Z", "2026-12-21T12:00:00Z"), // exact overlap
        ("2026-12-21T09:30:00Z", "2026-12-21T10:30:00Z"), // partial start overlap
        ("2026-12-21T11:30:00Z", "2026-12-21T12:30:00Z"), // partial end overlap
        ("2026-12-21T10:30:00Z", "2026-12-21T11:30:00Z"), // contained inside
        ("2026-12-21T09:00:00Z", "2026-12-21T13:00:00Z"), // enclosing
    ];
    for (start_at, end_at) in overlapping_slots {
        let (status, err_body) = send_json(
            app,
            "POST",
            "/api/v1/booking/reservations",
            Some(json!({
                "resource_id": studio.resource_id,
                "holder_id": "syn-holder-002",
                "title": "Conflicting Slot",
                "start_at": start_at,
                "end_at": end_at
            })),
        )
        .await;
        assert_eq!(
            status,
            StatusCode::CONFLICT,
            "expected conflict for {start_at}..{end_at}"
        );
        assert!(err_body["error"]
            .as_str()
            .unwrap_or_default()
            .contains("conflicts"));
    }

    // 8. Accept adjacent slots where end == start (both before and after)
    let (status, r_after_val) = send_json(
        app,
        "POST",
        "/api/v1/booking/reservations",
        Some(json!({
            "resource_id": studio.resource_id,
            "holder_id": "syn-holder-002",
            "title": "Adjacent After",
            "start_at": "2026-12-21T12:00:00Z",
            "end_at": "2026-12-21T14:00:00Z"
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    let r_after: Reservation = serde_json::from_value(r_after_val).expect("adjacent after json");

    let (status, r_before_val) = send_json(
        app,
        "POST",
        "/api/v1/booking/reservations",
        Some(json!({
            "resource_id": studio.resource_id,
            "holder_id": "syn-holder-003",
            "title": "Adjacent Before",
            "start_at": "2026-12-21T09:00:00Z",
            "end_at": "2026-12-21T10:00:00Z"
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    let r_before: Reservation = serde_json::from_value(r_before_val).expect("adjacent before json");

    // 9. Accept same time slot on a different resource
    let (status, r_other_val) = send_json(
        app,
        "POST",
        "/api/v1/booking/reservations",
        Some(json!({
            "resource_id": room.resource_id,
            "holder_id": "syn-holder-004",
            "title": "Parallel Room Booking",
            "start_at": "2026-12-21T10:00:00Z",
            "end_at": "2026-12-21T12:00:00Z"
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    let r_other: Reservation = serde_json::from_value(r_other_val).expect("room booking json");
    assert_eq!(r_other.resource_id, room.resource_id);

    // 10. Listing by day, period, and per resource
    let (status, _) = send_json(
        app,
        "GET",
        "/api/v1/booking/reservations?date=2026-12-21&from=2026-12-21T00:00:00Z",
        None,
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);

    let (status, day_list_val) = send_json(
        app,
        "GET",
        "/api/v1/booking/reservations?date=2026-12-21",
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let day_list: Vec<Reservation> = serde_json::from_value(day_list_val).expect("day list");
    assert_eq!(day_list.len(), 4);

    let (status, period_val) = send_json(
        app,
        "GET",
        "/api/v1/booking/reservations?from=2026-12-21T11:00:00Z&to=2026-12-21T13:00:00Z",
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let period_list: Vec<Reservation> = serde_json::from_value(period_val).expect("period list");
    assert_eq!(period_list.len(), 3); // r1, r_other, r_after

    let (status, studio_list_val) = send_json(
        app,
        "GET",
        &format!(
            "/api/v1/booking/resources/{}/reservations?date=2026-12-21",
            studio.resource_id
        ),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let studio_list: Vec<Reservation> =
        serde_json::from_value(studio_list_val).expect("studio list");
    assert_eq!(studio_list.len(), 3);
    assert_eq!(studio_list[0].reservation_id, r_before.reservation_id);
    assert_eq!(studio_list[1].reservation_id, r1.reservation_id);
    assert_eq!(studio_list[2].reservation_id, r_after.reservation_id);

    // 11. Cancel reservation, reject double-cancel, verify default list excludes cancelled, and re-book freed slot
    let (status, cancelled_val) = send_json(
        app,
        "POST",
        &format!("/api/v1/booking/reservations/{}/cancel", r1.reservation_id),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let cancelled: Reservation = serde_json::from_value(cancelled_val).expect("cancelled json");
    assert_eq!(cancelled.status, ReservationStatus::Cancelled);
    assert!(cancelled.cancelled_at.is_some());

    let (status, _) = send_json(
        app,
        "POST",
        &format!("/api/v1/booking/reservations/{}/cancel", r1.reservation_id),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT);

    let (status, active_only_val) = send_json(
        app,
        "GET",
        &format!(
            "/api/v1/booking/reservations?resource_id={}&date=2026-12-21",
            studio.resource_id
        ),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let active_only: Vec<Reservation> =
        serde_json::from_value(active_only_val).expect("active only list");
    assert_eq!(active_only.len(), 2);

    let (status, with_cancelled_val) = send_json(
        app,
        "GET",
        &format!(
            "/api/v1/booking/reservations?resource_id={}&date=2026-12-21&include_cancelled=true",
            studio.resource_id
        ),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let with_cancelled: Vec<Reservation> =
        serde_json::from_value(with_cancelled_val).expect("with cancelled list");
    assert_eq!(with_cancelled.len(), 3);

    // Re-book the freed 10:00-12:00 slot on the same studio
    let (status, rebooked_val) = send_json(
        app,
        "POST",
        "/api/v1/booking/reservations",
        Some(json!({
            "resource_id": studio.resource_id,
            "holder_id": "syn-holder-005",
            "title": "Rebooked Slot",
            "start_at": "2026-12-21T10:00:00Z",
            "end_at": "2026-12-21T12:00:00Z"
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    let rebooked: Reservation = serde_json::from_value(rebooked_val).expect("rebooked json");
    assert_eq!(rebooked.status, ReservationStatus::Active);
    assert_ne!(rebooked.reservation_id, r1.reservation_id);

    // 12. Resource/reservation direct lookups, 404 guards, multi-window gaps, and cross-midnight UTC rejection
    let (status, studio_fetched_val) = send_json(
        app,
        "GET",
        &format!("/api/v1/booking/resources/{}", studio.resource_id),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let studio_fetched: BookableResource =
        serde_json::from_value(studio_fetched_val).expect("studio fetched json");
    assert_eq!(studio_fetched.resource_id, studio.resource_id);

    let (status, res_fetched_val) = send_json(
        app,
        "GET",
        &format!("/api/v1/booking/reservations/{}", rebooked.reservation_id),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let res_fetched: Reservation =
        serde_json::from_value(res_fetched_val).expect("reservation fetched json");
    assert_eq!(res_fetched.reservation_id, rebooked.reservation_id);

    let (status, _) = send_json(
        app,
        "GET",
        &format!("/api/v1/booking/reservations/{unknown_id}"),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);

    let (status, _) = send_json(
        app,
        "POST",
        &format!("/api/v1/booking/reservations/{unknown_id}/cancel"),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);

    let (status, _) = send_json(
        app,
        "GET",
        &format!("/api/v1/booking/resources/{unknown_id}/reservations"),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);

    let (status, _) = send_json(
        app,
        "POST",
        "/api/v1/booking/reservations",
        Some(json!({
            "resource_id": unknown_id,
            "holder_id": "syn-holder-unknown",
            "title": "Unknown Resource Slot",
            "start_at": "2026-12-21T10:00:00Z",
            "end_at": "2026-12-21T11:00:00Z"
        })),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);

    let (status, _) = send_json(
        app,
        "POST",
        "/api/v1/booking/reservations",
        Some(json!({
            "resource_id": studio.resource_id,
            "holder_id": "   ",
            "title": "Blank Holder",
            "start_at": "2026-12-21T14:00:00Z",
            "end_at": "2026-12-21T15:00:00Z"
        })),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);

    // Cross-midnight UTC reservation rejected when availability windows exist
    let (status, _) = send_json(
        app,
        "POST",
        "/api/v1/booking/reservations",
        Some(json!({
            "resource_id": studio.resource_id,
            "holder_id": "syn-holder-midnight",
            "title": "Cross Midnight Slot",
            "start_at": "2026-12-21T17:00:00Z",
            "end_at": "2026-12-22T01:00:00Z"
        })),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);

    // Invalid from >= to query window rejected
    let (status, _) = send_json(
        app,
        "GET",
        "/api/v1/booking/reservations?from=2026-12-21T14:00:00Z&to=2026-12-21T14:00:00Z",
        None,
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);

    // Multiple availability windows on Tuesday (weekday 2: 2026-12-22) with midday gap
    let (status, _) = send_json(
        app,
        "POST",
        &format!(
            "/api/v1/booking/resources/{}/availability",
            equipment.resource_id
        ),
        Some(json!({
            "weekday": 2,
            "start_time": "08:00:00",
            "end_time": "12:00:00"
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);

    let (status, _) = send_json(
        app,
        "POST",
        &format!(
            "/api/v1/booking/resources/{}/availability",
            equipment.resource_id
        ),
        Some(json!({
            "weekday": 2,
            "start_time": "14:00:00",
            "end_time": "18:00:00"
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);

    // Slot spanning gap 11:30-14:30 must be rejected
    let (status, _) = send_json(
        app,
        "POST",
        "/api/v1/booking/reservations",
        Some(json!({
            "resource_id": equipment.resource_id,
            "holder_id": "syn-holder-gap",
            "title": "Gap Crossing",
            "start_at": "2026-12-22T11:30:00Z",
            "end_at": "2026-12-22T14:30:00Z"
        })),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);

    // Slot inside second window 15:00-17:00 must succeed
    let (status, _) = send_json(
        app,
        "POST",
        "/api/v1/booking/reservations",
        Some(json!({
            "resource_id": equipment.resource_id,
            "holder_id": "syn-holder-afternoon",
            "title": "Afternoon Window Slot",
            "start_at": "2026-12-22T15:00:00Z",
            "end_at": "2026-12-22T17:00:00Z"
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
}

#[tokio::test]
async fn in_memory_mistse_booking_flow() {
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
    run_mistse_booking_assertions(&app).await;
}

#[tokio::test]
async fn mistse_booking_ai_suggestions_gate_and_pluggability() {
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
        "/api/v1/booking/ai/suggestions",
        Some(json!({ "goal": "find open morning slots" })),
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
        "/api/v1/booking/ai/suggestions",
        Some(json!({ "goal": "balance studio load", "date": "2026-12-21" })),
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
        ai: Arc::new(MockBookingAiProvider),
        auth: test_auth_store().await,
        auth_config: tenorio_zorya_backend::auth::models::AuthConfig::default(),
        login_limiter: tenorio_zorya_backend::auth::middleware::LoginRateLimiter::new(),
        ai_enabled: true,
    });
    let (status, body) = send_json(
        &custom_app,
        "POST",
        "/api/v1/booking/ai/suggestions",
        Some(json!({ "goal": "optimize afternoon turnaround" })),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["provider"], "mock-booking");
    assert!(body["suggestion"]
        .as_str()
        .unwrap_or_default()
        .contains("optimize afternoon turnaround"));
}

static PG_BOOKING_TEST_LOCK: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

#[tokio::test]
async fn postgres_mistse_booking_flow() {
    let Ok(database_url) = std::env::var("DATABASE_URL") else {
        eprintln!("SKIP: postgres_mistse_booking_flow (DATABASE_URL not set)");
        return;
    };
    let _pg_guard = PG_BOOKING_TEST_LOCK.lock().await;
    let pool = PgPoolOptions::new()
        .max_connections(3)
        .connect(&database_url)
        .await
        .expect("connect to postgres");
    let gallery_store = PgGalleryStore::new(pool.clone());
    gallery_store.migrate().await.expect("run migrations");

    sqlx::query(
        "TRUNCATE TABLE booking_reservations, booking_availability_windows, booking_resources CASCADE",
    )
    .execute(&pool)
    .await
    .expect("truncate booking tables");

    let app = build_router(AppState {
        store: Arc::new(gallery_store),
        booking: Arc::new(PgBookingStore::new(pool)),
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
    run_mistse_booking_assertions(&app).await;
}

#[tokio::test]
async fn postgres_mistse_booking_constraints_and_concurrency() {
    let Ok(database_url) = std::env::var("DATABASE_URL") else {
        eprintln!(
            "SKIP: postgres_mistse_booking_constraints_and_concurrency (DATABASE_URL not set)"
        );
        return;
    };
    let _pg_guard = PG_BOOKING_TEST_LOCK.lock().await;
    let pool = PgPoolOptions::new()
        .max_connections(8)
        .connect(&database_url)
        .await
        .expect("connect to postgres");
    let gallery_store = PgGalleryStore::new(pool.clone());
    gallery_store.migrate().await.expect("run migrations");

    // Verify 0004_mistse_booking.sql partial index exists
    let has_active_idx: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM pg_indexes WHERE indexname = 'idx_booking_reservations_active_resource_time')",
    )
    .fetch_one(&pool)
    .await
    .expect("check 0004 partial index");
    assert!(has_active_idx);

    sqlx::query(
        "TRUNCATE TABLE booking_reservations, booking_availability_windows, booking_resources CASCADE",
    )
    .execute(&pool)
    .await
    .expect("truncate booking tables");

    let app = build_router(AppState {
        store: Arc::new(gallery_store),
        booking: Arc::new(PgBookingStore::new(pool.clone())),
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

    let (status, studio_val) = send_json(
        &app,
        "POST",
        "/api/v1/booking/resources",
        Some(json!({
            "name": "Synthetic Concurrent Studio",
            "resource_kind": "studio",
            "capacity": 2
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    let studio: BookableResource = serde_json::from_value(studio_val).expect("studio json");

    // Fire 5 concurrent overlapping reservations; FOR UPDATE must guarantee exactly 1 CREATED and 4 CONFLICT
    let mut handles = Vec::new();
    for idx in 0..5 {
        let app_clone = app.clone();
        let resource_id = studio.resource_id;
        handles.push(tokio::spawn(async move {
            let (st, _) = send_json(
                &app_clone,
                "POST",
                "/api/v1/booking/reservations",
                Some(json!({
                    "resource_id": resource_id,
                    "holder_id": format!("syn-concurrent-{idx}"),
                    "title": format!("Concurrent Slot {idx}"),
                    "start_at": "2026-12-23T14:00:00Z",
                    "end_at": "2026-12-23T16:00:00Z"
                })),
            )
            .await;
            st
        }));
    }
    let mut created_count = 0usize;
    let mut conflict_count = 0usize;
    for handle in handles {
        match handle.await.expect("join concurrent booking") {
            StatusCode::CREATED => created_count += 1,
            StatusCode::CONFLICT => conflict_count += 1,
            other => panic!("unexpected concurrent status: {other}"),
        }
    }
    assert_eq!(created_count, 1);
    assert_eq!(conflict_count, 4);

    // Deactivating the resource in PostgreSQL must block new reservations with 409 Conflict
    sqlx::query("UPDATE booking_resources SET active = FALSE WHERE resource_id = $1")
        .bind(studio.resource_id)
        .execute(&pool)
        .await
        .expect("deactivate synthetic resource");

    let (status, inactive_err) = send_json(
        &app,
        "POST",
        "/api/v1/booking/reservations",
        Some(json!({
            "resource_id": studio.resource_id,
            "holder_id": "syn-holder-inactive",
            "title": "Inactive Studio Attempt",
            "start_at": "2026-12-24T10:00:00Z",
            "end_at": "2026-12-24T12:00:00Z"
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert!(inactive_err["error"]
        .as_str()
        .unwrap_or_default()
        .contains("inactive"));
}
