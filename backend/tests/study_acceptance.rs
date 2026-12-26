/*
[PT-BR]: Testes sintéticos de aceitação da fatia de estudos do Svitlo (notas, cartões, fila do dia, revisões FSRS-like, busca e IA desabilitada por padrão).
[EN-GB]: Synthetic acceptance tests for the Svitlo study slice (notes, cards, today's queue, FSRS-like reviews, search, and disabled-by-default AI).
[AI-CTX]:
@llm-context: Integration test suite at backend/tests/study_acceptance.rs.
@llm-invariant: Uses strictly synthetic fixtures; zero personal, client, or work data.
@llm-workflow: Verifies both InMemoryStudyStore and live PostgreSQL PgStudyStore with identical assertions.
*/

use std::sync::Arc;

use async_trait::async_trait;
use axum::body::Body;
use axum::http::{Request, StatusCode};
use chrono::NaiveDate;
use http_body_util::BodyExt;
use serde_json::{json, Value};
use sqlx::postgres::PgPoolOptions;
use tower::ServiceExt;
use uuid::Uuid;

use tenorio_zorya_backend::ai::local_noop::LocalDeterministicProvider;
use tenorio_zorya_backend::ai::{AiError, AiProvider, AiRequest, AiResponse};
use tenorio_zorya_backend::booking::store::InMemoryBookingStore;
use tenorio_zorya_backend::finance::store::InMemoryFinanceStore;
use tenorio_zorya_backend::jobs::store::InMemoryJobStore;
use tenorio_zorya_backend::routes::{build_router, AppState};
use tenorio_zorya_backend::store::postgres::PgGalleryStore;
use tenorio_zorya_backend::store::InMemoryGalleryStore;
use tenorio_zorya_backend::study::models::{
    RecordReviewResponse, ReviewQueueResponse, SearchResponse, StudyCard, StudyNote, StudyReview,
};
use tenorio_zorya_backend::study::postgres::PgStudyStore;
use tenorio_zorya_backend::study::store::InMemoryStudyStore;

struct MockStudyAiProvider;

#[async_trait]
impl AiProvider for MockStudyAiProvider {
    fn name(&self) -> &str {
        "mock-study"
    }

    async fn complete(&self, req: AiRequest) -> Result<AiResponse, AiError> {
        Ok(AiResponse {
            provider: self.name().to_string(),
            model: "synthetic-study-v1".to_string(),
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

async fn run_svitlo_study_assertions(app: &axum::Router) {
    // 1. Validate note guards (empty title/body -> 400)
    let (status, _) = send_json(
        app,
        "POST",
        "/api/v1/study/notes",
        Some(json!({
            "title": "   ",
            "body": "Valid synthetic body"
        })),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);

    // 2. Create synthetic notes
    let (status, rust_note_val) = send_json(
        app,
        "POST",
        "/api/v1/study/notes",
        Some(json!({
            "title": "Rust Ownership Basics",
            "body": "Every value in Rust has a single owner at a time.",
            "tags": ["Rust", "Memory", "rust"]
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    let rust_note: StudyNote = serde_json::from_value(rust_note_val).expect("rust note json");
    assert_eq!(rust_note.tags, vec!["rust", "memory"]);

    let (status, pg_note_val) = send_json(
        app,
        "POST",
        "/api/v1/study/notes",
        Some(json!({
            "title": "PostgreSQL B-Tree Indexing",
            "body": "Indexes speed up equality and range lookups on sorted keys.",
            "tags": ["postgres", "database"]
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    let pg_note: StudyNote = serde_json::from_value(pg_note_val).expect("pg note json");

    let (status, notes_val) = send_json(app, "GET", "/api/v1/study/notes", None).await;
    assert_eq!(status, StatusCode::OK);
    let notes: Vec<StudyNote> = serde_json::from_value(notes_val).expect("notes list");
    assert_eq!(notes.len(), 2);

    let (status, fetched_note_val) = send_json(
        app,
        "GET",
        &format!("/api/v1/study/notes/{}", rust_note.note_id),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let fetched_note: StudyNote = serde_json::from_value(fetched_note_val).expect("fetched note");
    assert_eq!(fetched_note.note_id, rust_note.note_id);

    // 3. Validate card guards (empty front -> 400, missing note_id -> 404)
    let (status, _) = send_json(
        app,
        "POST",
        "/api/v1/study/cards",
        Some(json!({
            "front": "",
            "back": "Valid answer"
        })),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);

    let (status, _) = send_json(
        app,
        "POST",
        "/api/v1/study/cards",
        Some(json!({
            "note_id": Uuid::new_v4(),
            "front": "Missing note card",
            "back": "Should fail with 404"
        })),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);

    // 4. Create synthetic cards: overdue, due today, and future
    let (status, overdue_val) = send_json(
        app,
        "POST",
        "/api/v1/study/cards",
        Some(json!({
            "note_id": rust_note.note_id,
            "front": "What happens when an owner goes out of scope in Rust?",
            "back": "The value is dropped automatically.",
            "tags": ["rust", "ownership"],
            "due_on": "2026-04-08"
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    let overdue_card: StudyCard = serde_json::from_value(overdue_val).expect("overdue card");

    let (status, due_today_val) = send_json(
        app,
        "POST",
        "/api/v1/study/cards",
        Some(json!({
            "note_id": pg_note.note_id,
            "front": "Which index type is default in PostgreSQL?",
            "back": "B-Tree.",
            "tags": ["postgres", "indexing"],
            "due_on": "2026-04-10"
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    let due_today_card: StudyCard = serde_json::from_value(due_today_val).expect("due today card");

    let (status, future_val) = send_json(
        app,
        "POST",
        "/api/v1/study/cards",
        Some(json!({
            "front": "What is spaced repetition?",
            "back": "Reviewing material at expanding intervals.",
            "tags": ["learning"],
            "due_on": "2026-04-20"
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    let future_card: StudyCard = serde_json::from_value(future_val).expect("future card");

    // 5. Filter cards by note_id
    let (status, filtered_cards_val) = send_json(
        app,
        "GET",
        &format!("/api/v1/study/cards?note_id={}", rust_note.note_id),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let filtered_cards: Vec<StudyCard> =
        serde_json::from_value(filtered_cards_val).expect("filtered cards");
    assert_eq!(filtered_cards.len(), 1);
    assert_eq!(filtered_cards[0].card_id, overdue_card.card_id);

    // 6. Verify today's review queue (2026-04-10)
    let (status, queue_val) =
        send_json(app, "GET", "/api/v1/study/queue?date=2026-04-10", None).await;
    assert_eq!(status, StatusCode::OK);
    let queue: ReviewQueueResponse = serde_json::from_value(queue_val).expect("queue json");
    assert_eq!(queue.as_of, NaiveDate::from_ymd_opt(2026, 4, 10).unwrap());
    assert_eq!(queue.due_count, 2);
    assert_eq!(queue.cards[0].card_id, overdue_card.card_id);
    assert_eq!(queue.cards[1].card_id, due_today_card.card_id);
    assert!(!queue.cards.iter().any(|c| c.card_id == future_card.card_id));

    // 7. Record consecutive correct reviews on overdue_card
    let (status, r1_val) = send_json(
        app,
        "POST",
        &format!("/api/v1/study/cards/{}/reviews", overdue_card.card_id),
        Some(json!({
            "outcome": "correct",
            "reviewed_on": "2026-04-10"
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    let r1: RecordReviewResponse = serde_json::from_value(r1_val).expect("review 1");
    assert_eq!(r1.review.next_interval_days, 1);
    assert_eq!(
        r1.review.next_due_on,
        NaiveDate::from_ymd_opt(2026, 4, 11).unwrap()
    );
    assert_eq!(r1.card.reps, 1);
    assert!(r1.review.explanation.contains("correct (rep #1)"));

    let (status, r2_val) = send_json(
        app,
        "POST",
        &format!("/api/v1/study/cards/{}/reviews", overdue_card.card_id),
        Some(json!({
            "outcome": "correct",
            "reviewed_on": "2026-04-11"
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    let r2: RecordReviewResponse = serde_json::from_value(r2_val).expect("review 2");
    assert!(r2.review.next_interval_days >= 2);
    assert_eq!(r2.card.reps, 2);
    assert!(r2.card.stability_days > r1.card.stability_days);
    assert!(r2.card.difficulty < r1.card.difficulty);

    // Card should no longer be in the 2026-04-10 queue
    let (status, queue_after_val) =
        send_json(app, "GET", "/api/v1/study/queue?date=2026-04-10", None).await;
    assert_eq!(status, StatusCode::OK);
    let queue_after: ReviewQueueResponse =
        serde_json::from_value(queue_after_val).expect("queue after");
    assert_eq!(queue_after.due_count, 1);
    assert_eq!(queue_after.cards[0].card_id, due_today_card.card_id);

    // 8. Record incorrect review on due_today_card
    let (status, lapse_val) = send_json(
        app,
        "POST",
        &format!("/api/v1/study/cards/{}/reviews", due_today_card.card_id),
        Some(json!({
            "outcome": "incorrect",
            "reviewed_on": "2026-04-10"
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    let lapse: RecordReviewResponse = serde_json::from_value(lapse_val).expect("lapse review");
    assert_eq!(lapse.card.reps, 0);
    assert_eq!(lapse.card.lapses, 1);
    assert_eq!(lapse.review.next_interval_days, 1);
    assert_eq!(
        lapse.review.next_due_on,
        NaiveDate::from_ymd_opt(2026, 4, 11).unwrap()
    );
    assert!(lapse.card.difficulty > 5.0);
    assert!(lapse.review.explanation.contains("incorrect (lapse #1)"));

    // 9. Verify review history endpoint
    let (status, history_val) = send_json(
        app,
        "GET",
        &format!("/api/v1/study/cards/{}/reviews", overdue_card.card_id),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let history: Vec<StudyReview> = serde_json::from_value(history_val).expect("review history");
    assert_eq!(history.len(), 2);

    // 10. Search API checks (400 when empty, text query, tag query, combined query)
    let (status, _) = send_json(app, "GET", "/api/v1/study/search", None).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);

    let (status, search_q_val) =
        send_json(app, "GET", "/api/v1/study/search?q=ownership", None).await;
    assert_eq!(status, StatusCode::OK);
    let search_q: SearchResponse = serde_json::from_value(search_q_val).expect("search q");
    assert_eq!(search_q.notes.len(), 1);
    assert_eq!(search_q.cards.len(), 1);

    let (status, search_tag_val) =
        send_json(app, "GET", "/api/v1/study/search?tag=postgres", None).await;
    assert_eq!(status, StatusCode::OK);
    let search_tag: SearchResponse = serde_json::from_value(search_tag_val).expect("search tag");
    assert_eq!(search_tag.notes.len(), 1);
    assert_eq!(search_tag.cards.len(), 1);

    let (status, search_both_val) =
        send_json(app, "GET", "/api/v1/study/search?q=dropped&tag=rust", None).await;
    assert_eq!(status, StatusCode::OK);
    let search_both: SearchResponse = serde_json::from_value(search_both_val).expect("search both");
    assert_eq!(search_both.notes.len(), 0);
    assert_eq!(search_both.cards.len(), 1);
}

#[tokio::test]
async fn in_memory_svitlo_study_flow() {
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
    run_svitlo_study_assertions(&app).await;
}

#[tokio::test]
async fn svitlo_study_ai_suggestions_gate_and_pluggability() {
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
        "/api/v1/study/ai/suggestions",
        Some(json!({ "topic": "rust ownership" })),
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
        "/api/v1/study/ai/suggestions",
        Some(json!({ "topic": "rust ownership", "max_cards": 2 })),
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
        ai: Arc::new(MockStudyAiProvider),
        auth: test_auth_store().await,
        auth_config: tenorio_zorya_backend::auth::models::AuthConfig::default(),
        login_limiter: tenorio_zorya_backend::auth::middleware::LoginRateLimiter::new(),
        ai_enabled: true,
    });
    let (status, body) = send_json(
        &custom_app,
        "POST",
        "/api/v1/study/ai/suggestions",
        Some(json!({ "topic": "postgresql b-tree", "max_cards": 3 })),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["provider"], "mock-study");
    assert!(body["suggestion"]
        .as_str()
        .unwrap_or_default()
        .contains("postgresql b-tree"));
}

#[tokio::test]
async fn postgres_svitlo_study_flow() {
    let Ok(database_url) = std::env::var("DATABASE_URL") else {
        eprintln!("SKIP: postgres_svitlo_study_flow (DATABASE_URL not set)");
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
        "TRUNCATE TABLE study_syntheses, study_reviews, study_cards, study_notes, study_notebooks",
    )
    .execute(&pool)
    .await
    .expect("truncate study tables");

    let app = build_router(AppState {
        store: Arc::new(gallery_store),
        booking: Arc::new(InMemoryBookingStore::new()),
        public_booking: Arc::new(
            tenorio_zorya_backend::public_booking::service::PublicBookingService::default_disabled(
            ),
        ),
        catalog: Arc::new(tenorio_zorya_backend::catalog::store::InMemoryCatalogStore::new()),
        catalog_config: tenorio_zorya_backend::catalog::models::CatalogConfig::default(),
        jobs: Arc::new(InMemoryJobStore::new()),
        finance: Arc::new(InMemoryFinanceStore::new()),
        study: Arc::new(PgStudyStore::new(pool)),
        ai: Arc::new(LocalDeterministicProvider),
        auth: test_auth_store().await,
        auth_config: tenorio_zorya_backend::auth::models::AuthConfig::default(),
        login_limiter: tenorio_zorya_backend::auth::middleware::LoginRateLimiter::new(),
        ai_enabled: false,
    });
    run_svitlo_study_assertions(&app).await;
}

const TEST_VIEWER_TOKEN: &str = "fedcba9876543210fedcba9876543210fedcba9876543210fedcba9876543210";

async fn test_auth_store_with_viewer() -> Arc<dyn tenorio_zorya_backend::auth::store::AuthStore> {
    let store = tenorio_zorya_backend::auth::store::InMemoryAuthStore::new();
    let member = <tenorio_zorya_backend::auth::store::InMemoryAuthStore as tenorio_zorya_backend::auth::store::AuthStore>::create_user(
        &store,
        "syn-study-member",
        "$argon2id$v=19$m=19456,t=2,p=1$YWFhYWFhYWFhYWFhYWFhYQ$AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA",
        tenorio_zorya_backend::auth::models::Role::Member,
    )
    .await
    .expect("seed member");
    let viewer = <tenorio_zorya_backend::auth::store::InMemoryAuthStore as tenorio_zorya_backend::auth::store::AuthStore>::create_user(
        &store,
        "syn-study-viewer",
        "$argon2id$v=19$m=19456,t=2,p=1$YWFhYWFhYWFhYWFhYWFhYQ$AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA",
        tenorio_zorya_backend::auth::models::Role::Viewer,
    )
    .await
    .expect("seed viewer");
    let expires_at = chrono::Utc::now() + chrono::Duration::hours(1);
    <tenorio_zorya_backend::auth::store::InMemoryAuthStore as tenorio_zorya_backend::auth::store::AuthStore>::create_session(
        &store,
        member.user_id,
        &tenorio_zorya_backend::auth::password::hash_session_token(TEST_SESSION_TOKEN),
        expires_at,
    )
    .await
    .expect("member session");
    <tenorio_zorya_backend::auth::store::InMemoryAuthStore as tenorio_zorya_backend::auth::store::AuthStore>::create_session(
        &store,
        viewer.user_id,
        &tenorio_zorya_backend::auth::password::hash_session_token(TEST_VIEWER_TOKEN),
        expires_at,
    )
    .await
    .expect("viewer session");
    Arc::new(store)
}

async fn send_json_with_token(
    app: &axum::Router,
    method: &str,
    uri: &str,
    token: Option<&str>,
    payload: Option<Value>,
) -> (StatusCode, Value) {
    let mut builder = Request::builder()
        .method(method)
        .uri(uri)
        .header("x-requested-with", "tenorio-test");
    if let Some(t) = token {
        builder = builder.header("cookie", format!("tenorio_session={t}"));
    }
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
    let json: Value = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
    (status, json)
}

#[tokio::test]
async fn svitlo_notebooks_consent_local_synthesis_and_rbac() {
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
        auth: test_auth_store_with_viewer().await,
        auth_config: tenorio_zorya_backend::auth::models::AuthConfig::default(),
        login_limiter: tenorio_zorya_backend::auth::middleware::LoginRateLimiter::new(),
        ai_enabled: false,
    });

    // Unauthenticated access returns 401
    let (st, _) = send_json_with_token(&app, "GET", "/api/v1/study/notebooks", None, None).await;
    assert_eq!(st, StatusCode::UNAUTHORIZED);

    // Reject empty source.reference, personal data, and inconsistent origin/consent
    for invalid_payload in [
        json!({
            "title": "Bad Ref",
            "source": { "origin": "author_original", "reference": "   " },
            "consent_status": "self_authored",
            "consent_scope": "local_synthesis_allowed"
        }),
        json!({
            "title": "Personal Data Blocked",
            "source": { "origin": "author_original", "reference": "synthetic://personal" },
            "consent_status": "self_authored",
            "consent_scope": "local_synthesis_allowed",
            "contains_personal_data": true
        }),
        json!({
            "title": "Origin Mismatch",
            "source": { "origin": "explicit_third_party_consent", "reference": "synthetic://third-party" },
            "consent_status": "self_authored",
            "consent_scope": "local_synthesis_allowed"
        }),
    ] {
        let (st, _) = send_json_with_token(
            &app,
            "POST",
            "/api/v1/study/notebooks",
            Some(TEST_SESSION_TOKEN),
            Some(invalid_payload),
        )
        .await;
        assert_eq!(st, StatusCode::BAD_REQUEST);
    }

    // Create notebook with pending_verification consent -> synthesis blocked (403)
    let (st, pending_nb) = send_json_with_token(
        &app,
        "POST",
        "/api/v1/study/notebooks",
        Some(TEST_SESSION_TOKEN),
        Some(json!({
            "title": "Synthetic Cryptography Notes",
            "description": "Local study notes without personal data",
            "source": {
                "origin": "explicit_third_party_consent",
                "reference": "synthetic://consent/crypto-01",
                "license": "CC-BY-4.0"
            },
            "consent_status": "pending_verification",
            "consent_scope": "local_study_only",
            "tags": ["Security", "Auth"]
        })),
    )
    .await;
    assert_eq!(st, StatusCode::CREATED);
    let notebook_id = pending_nb["notebook_id"].as_str().expect("notebook_id");

    // Viewer can read notebooks but cannot mutate or synthesize
    let (st, _) = send_json_with_token(
        &app,
        "GET",
        "/api/v1/study/notebooks",
        Some(TEST_VIEWER_TOKEN),
        None,
    )
    .await;
    assert_eq!(st, StatusCode::OK);

    let (st, _) = send_json_with_token(
        &app,
        "POST",
        &format!("/api/v1/study/notebooks/{notebook_id}/synthesize"),
        Some(TEST_VIEWER_TOKEN),
        Some(json!({})),
    )
    .await;
    assert_eq!(st, StatusCode::FORBIDDEN);

    // Add note linked to notebook
    let (st, note_val) = send_json_with_token(
        &app,
        "POST",
        "/api/v1/study/notes",
        Some(TEST_SESSION_TOKEN),
        Some(json!({
            "notebook_id": notebook_id,
            "source_reference": "synthetic://consent/crypto-01#sec-1",
            "title": "Opaque Sessions",
            "body": "Opaque random session tokens are stored only as SHA-256 hashes. Revocation invalidates access immediately.",
            "tags": ["security", "sessions"]
        })),
    )
    .await;
    assert_eq!(st, StatusCode::CREATED);
    let note_id = note_val["note_id"].as_str().expect("note_id");

    // Synthesis blocked while consent is pending_verification
    let (st, _) = send_json_with_token(
        &app,
        "POST",
        &format!("/api/v1/study/notebooks/{notebook_id}/synthesize"),
        Some(TEST_SESSION_TOKEN),
        Some(json!({ "focus_query": "revocation" })),
    )
    .await;
    assert_eq!(st, StatusCode::FORBIDDEN);

    // Record explicit consent but scope local_study_only -> still blocked (403)
    let (st, _) = send_json_with_token(
        &app,
        "POST",
        &format!("/api/v1/study/notebooks/{notebook_id}/consent"),
        Some(TEST_SESSION_TOKEN),
        Some(json!({
            "status": "explicit_consent_recorded",
            "scope": "local_study_only",
            "contains_personal_data": false
        })),
    )
    .await;
    assert_eq!(st, StatusCode::OK);

    let (st, _) = send_json_with_token(
        &app,
        "POST",
        &format!("/api/v1/study/notebooks/{notebook_id}/synthesize"),
        Some(TEST_SESSION_TOKEN),
        Some(json!({})),
    )
    .await;
    assert_eq!(st, StatusCode::FORBIDDEN);

    // Grant local_synthesis_allowed -> local deterministic synthesis succeeds even while ai_enabled == false
    let (st, _) = send_json_with_token(
        &app,
        "POST",
        &format!("/api/v1/study/notebooks/{notebook_id}/consent"),
        Some(TEST_SESSION_TOKEN),
        Some(json!({
            "status": "explicit_consent_recorded",
            "scope": "local_synthesis_allowed",
            "contains_personal_data": false
        })),
    )
    .await;
    assert_eq!(st, StatusCode::OK);

    let (st, snapshot) = send_json_with_token(
        &app,
        "POST",
        &format!("/api/v1/study/notebooks/{notebook_id}/synthesize"),
        Some(TEST_SESSION_TOKEN),
        Some(json!({ "focus_query": "revocation", "max_highlights": 3, "max_card_drafts": 2 })),
    )
    .await;
    assert_eq!(st, StatusCode::CREATED);
    assert_eq!(snapshot["provenance"]["uses_external_ai"], false);
    assert_eq!(
        snapshot["provenance"]["engine"],
        "svitlo-local-deterministic-v1"
    );
    assert_eq!(
        snapshot["highlights"][0]["source_reference"],
        "synthetic://consent/crypto-01#sec-1"
    );
    assert_eq!(snapshot["coverage"]["note_count"], 1);
    assert_eq!(snapshot["card_drafts"][0]["source_note_id"], note_id);

    // Viewer can read stored synthesis snapshots
    let (st, list_body) = send_json_with_token(
        &app,
        "GET",
        &format!("/api/v1/study/notebooks/{notebook_id}/syntheses"),
        Some(TEST_VIEWER_TOKEN),
        None,
    )
    .await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(list_body.as_array().expect("syntheses array").len(), 1);

    // Revoke consent -> blocks new synthesis, reading syntheses, and adding notes
    let (st, _) = send_json_with_token(
        &app,
        "POST",
        &format!("/api/v1/study/notebooks/{notebook_id}/consent"),
        Some(TEST_SESSION_TOKEN),
        Some(json!({
            "status": "revoked",
            "scope": "local_study_only",
            "contains_personal_data": false
        })),
    )
    .await;
    assert_eq!(st, StatusCode::OK);

    let (st, _) = send_json_with_token(
        &app,
        "POST",
        &format!("/api/v1/study/notebooks/{notebook_id}/synthesize"),
        Some(TEST_SESSION_TOKEN),
        Some(json!({})),
    )
    .await;
    assert_eq!(st, StatusCode::FORBIDDEN);

    let (st, _) = send_json_with_token(
        &app,
        "GET",
        &format!("/api/v1/study/notebooks/{notebook_id}/syntheses"),
        Some(TEST_SESSION_TOKEN),
        None,
    )
    .await;
    assert_eq!(st, StatusCode::FORBIDDEN);

    let (st, _) = send_json_with_token(
        &app,
        "POST",
        "/api/v1/study/notes",
        Some(TEST_SESSION_TOKEN),
        Some(json!({
            "notebook_id": notebook_id,
            "title": "Blocked After Revocation",
            "body": "Must not be accepted."
        })),
    )
    .await;
    assert_eq!(st, StatusCode::FORBIDDEN);

    // External AI suggestions remain disabled by default (403)
    let (st, _) = send_json_with_token(
        &app,
        "POST",
        "/api/v1/study/ai/suggestions",
        Some(TEST_SESSION_TOKEN),
        Some(json!({ "note_id": note_id })),
    )
    .await;
    assert_eq!(st, StatusCode::FORBIDDEN);

    // Even when AI_ASSIST_ENABLED=true, revoked notebook note is blocked (403)
    let ai_app = build_router(AppState {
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
        ai: Arc::new(MockStudyAiProvider),
        auth: test_auth_store_with_viewer().await,
        auth_config: tenorio_zorya_backend::auth::models::AuthConfig::default(),
        login_limiter: tenorio_zorya_backend::auth::middleware::LoginRateLimiter::new(),
        ai_enabled: true,
    });
    let (st, revoked_nb) = send_json_with_token(
        &ai_app,
        "POST",
        "/api/v1/study/notebooks",
        Some(TEST_SESSION_TOKEN),
        Some(json!({
            "title": "Soon Revoked",
            "source": { "origin": "author_original", "reference": "synthetic://nb/rev" },
            "consent_status": "self_authored",
            "consent_scope": "local_synthesis_allowed"
        })),
    )
    .await;
    assert_eq!(st, StatusCode::CREATED);
    let rev_nb_id = revoked_nb["notebook_id"].as_str().expect("rev nb id");
    let (st, rev_note) = send_json_with_token(
        &ai_app,
        "POST",
        "/api/v1/study/notes",
        Some(TEST_SESSION_TOKEN),
        Some(json!({
            "notebook_id": rev_nb_id,
            "title": "Test Note",
            "body": "Body text."
        })),
    )
    .await;
    assert_eq!(st, StatusCode::CREATED);
    let rev_note_id = rev_note["note_id"].as_str().expect("rev note id");
    let (st, _) = send_json_with_token(
        &ai_app,
        "POST",
        &format!("/api/v1/study/notebooks/{rev_nb_id}/consent"),
        Some(TEST_SESSION_TOKEN),
        Some(json!({
            "status": "revoked",
            "scope": "local_study_only",
            "contains_personal_data": false
        })),
    )
    .await;
    assert_eq!(st, StatusCode::OK);
    let (st, _) = send_json_with_token(
        &ai_app,
        "POST",
        "/api/v1/study/ai/suggestions",
        Some(TEST_SESSION_TOKEN),
        Some(json!({ "note_id": rev_note_id })),
    )
    .await;
    assert_eq!(st, StatusCode::FORBIDDEN);
}
