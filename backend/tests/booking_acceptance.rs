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
        .header("x-requested-with", "tenorio-test");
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
        study: Arc::new(InMemoryStudyStore::new()),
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
        study: Arc::new(InMemoryStudyStore::new()),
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
        study: Arc::new(InMemoryStudyStore::new()),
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
        study: Arc::new(InMemoryStudyStore::new()),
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

#[tokio::test]
async fn postgres_mistse_booking_flow() {
    let Ok(database_url) = std::env::var("DATABASE_URL") else {
        eprintln!("SKIP: postgres_mistse_booking_flow (DATABASE_URL not set)");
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
        study: Arc::new(InMemoryStudyStore::new()),
        ai: Arc::new(LocalDeterministicProvider),
        auth: test_auth_store().await,
        auth_config: tenorio_zorya_backend::auth::models::AuthConfig::default(),
        login_limiter: tenorio_zorya_backend::auth::middleware::LoginRateLimiter::new(),
        ai_enabled: false,
    });
    run_mistse_booking_assertions(&app).await;
}

async fn send_public_json(
    app: &axum::Router,
    method: &str,
    uri: &str,
    payload: Option<Value>,
) -> (StatusCode, String, Value) {
    let builder = Request::builder().method(method).uri(uri);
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
    let raw = String::from_utf8(bytes.to_vec()).expect("utf8 body");
    let json: Value = serde_json::from_str(&raw).unwrap_or(Value::Null);
    (status, raw, json)
}

#[tokio::test]
async fn mistse_preview_slots_privacy_anti_overlap_and_test_hold_cancel() {
    let cfg = tenorio_zorya_backend::public_booking::models::PublicBookingConfig::default();
    assert!(!cfg.booking_public_enabled);
    assert!(!cfg.autentique_enabled);
    assert!(!cfg.infinitepay_enabled);
    assert!(!cfg.google_calendar_enabled);
    assert!(!cfg.expiration_sweep_enabled);
    assert!(!cfg.delivery_email_enabled);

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
        study: Arc::new(InMemoryStudyStore::new()),
        ai: Arc::new(LocalDeterministicProvider),
        auth: test_auth_store().await,
        auth_config: tenorio_zorya_backend::auth::models::AuthConfig::default(),
        login_limiter: tenorio_zorya_backend::auth::middleware::LoginRateLimiter::new(),
        ai_enabled: false,
    });

    // Seed resource + availability window (Monday = 1, 2026-12-28) via authenticated staff API.
    let (res_status, resource) = send_json(
        &app,
        "POST",
        "/api/v1/booking/resources",
        Some(json!({
            "name": "Estúdio Principal (Preview)",
            "resource_kind": "studio",
            "description": "Espaço para retratos",
            "capacity": 2
        })),
    )
    .await;
    assert_eq!(res_status, StatusCode::CREATED);
    let resource_id = resource["resource_id"].as_str().expect("resource_id");

    let (win_status, _) = send_json(
        &app,
        "POST",
        &format!("/api/v1/booking/resources/{resource_id}/availability"),
        Some(json!({
            "weekday": 1,
            "start_time": "09:00:00",
            "end_time": "12:00:00"
        })),
    )
    .await;
    assert_eq!(win_status, StatusCode::CREATED);

    // Seed an existing staff reservation with synthetic private markers that must NEVER leak.
    let secret_holder = "syn-other-customer-holder-01";
    let secret_title = "Ensaio Privado Outro Cliente";
    let secret_notes = "nota-privada-nao-expor";
    let (book_status, staff_booking) = send_json(
        &app,
        "POST",
        "/api/v1/booking/reservations",
        Some(json!({
            "resource_id": resource_id,
            "holder_id": secret_holder,
            "title": secret_title,
            "notes": secret_notes,
            "start_at": "2026-12-28T09:00:00Z",
            "end_at": "2026-12-28T10:00:00Z"
        })),
    )
    .await;
    assert_eq!(book_status, StatusCode::CREATED);
    let staff_reservation_id = staff_booking["reservation_id"]
        .as_str()
        .expect("reservation_id");

    // 1. Public list resources exposes active resources only.
    let (pub_res_status, _, pub_resources) =
        send_public_json(&app, "GET", "/api/mistse/resources", None).await;
    assert_eq!(pub_res_status, StatusCode::OK);
    assert_eq!(pub_resources.as_array().expect("array").len(), 1);
    assert_eq!(pub_resources[0]["resource_id"], resource_id);

    // 2. Public day slots returns free/occupied only with ZERO leakage of other customer's fields.
    let (slots_status, slots_raw, slots_json) = send_public_json(
        &app,
        "GET",
        &format!("/api/mistse/slots?resource_id={resource_id}&date=2026-12-28&slot_minutes=60"),
        None,
    )
    .await;
    assert_eq!(slots_status, StatusCode::OK);
    assert_eq!(slots_json["test_only"], true);
    assert_eq!(slots_json["gates_off"], true);
    assert!(!slots_raw.contains(secret_holder));
    assert!(!slots_raw.contains(secret_title));
    assert!(!slots_raw.contains(secret_notes));
    assert!(!slots_raw.contains(staff_reservation_id));
    let slots = slots_json["slots"].as_array().expect("slots array");
    assert_eq!(slots.len(), 3);
    assert_eq!(slots[0]["status"], "occupied");
    assert_eq!(slots[1]["status"], "free");
    assert_eq!(slots[2]["status"], "free");

    // 3. Unknown PII fields are strictly rejected.
    let (pii_status, _, _) = send_public_json(
        &app,
        "POST",
        "/api/mistse/test-holds",
        Some(json!({
            "resource_id": resource_id,
            "start_at": "2026-12-28T10:00:00Z",
            "end_at": "2026-12-28T11:00:00Z",
            "client_name": "Should Be Rejected"
        })),
    )
    .await;
    assert_eq!(pii_status, StatusCode::UNPROCESSABLE_ENTITY);

    // 4. Anti-overlap enforced on occupied slot (409 Conflict).
    let (overlap_status, _, _) = send_public_json(
        &app,
        "POST",
        "/api/mistse/test-holds",
        Some(json!({
            "resource_id": resource_id,
            "start_at": "2026-12-28T09:00:00Z",
            "end_at": "2026-12-28T10:00:00Z"
        })),
    )
    .await;
    assert_eq!(overlap_status, StatusCode::CONFLICT);

    // 5. Creating a test hold on a free slot succeeds with test_only=true and gates_off=true.
    let (hold_status, _, hold_json) = send_public_json(
        &app,
        "POST",
        "/api/mistse/test-holds",
        Some(json!({
            "resource_id": resource_id,
            "start_at": "2026-12-28T10:00:00Z",
            "end_at": "2026-12-28T11:00:00Z"
        })),
    )
    .await;
    assert_eq!(hold_status, StatusCode::CREATED);
    assert_eq!(hold_json["test_only"], true);
    assert_eq!(hold_json["real_booking_confirmed"], false);
    assert_eq!(hold_json["gates_off"], true);
    assert_eq!(hold_json["status"], "active");
    let hold_id = hold_json["hold_id"].as_str().expect("hold_id");

    // Slot 10:00-11:00 is now occupied.
    let (_, _, slots_after_hold) = send_public_json(
        &app,
        "GET",
        &format!("/api/mistse/slots?resource_id={resource_id}&date=2026-12-28&slot_minutes=60"),
        None,
    )
    .await;
    assert_eq!(slots_after_hold["slots"][1]["status"], "occupied");

    // 6. Public test-hold cancel cannot cancel non-test staff reservations (403 Forbidden).
    let (forbid_status, _, _) = send_public_json(
        &app,
        "POST",
        &format!("/api/mistse/test-holds/{staff_reservation_id}/cancel"),
        None,
    )
    .await;
    assert_eq!(forbid_status, StatusCode::FORBIDDEN);

    // 7. Cancelling the test hold frees the slot again.
    let (cancel_status, _, cancel_json) = send_public_json(
        &app,
        "POST",
        &format!("/api/mistse/test-holds/{hold_id}/cancel"),
        None,
    )
    .await;
    assert_eq!(cancel_status, StatusCode::OK);
    assert_eq!(cancel_json["status"], "cancelled");
    assert_eq!(cancel_json["test_only"], true);
    assert_eq!(cancel_json["gates_off"], true);

    let (_, _, slots_after_cancel) = send_public_json(
        &app,
        "GET",
        &format!("/api/mistse/slots?resource_id={resource_id}&date=2026-12-28&slot_minutes=60"),
        None,
    )
    .await;
    assert_eq!(slots_after_cancel["slots"][1]["status"], "free");
}
