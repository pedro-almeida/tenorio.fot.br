/*
[PT-BR]: Testes sintéticos de aceitação da fila local de entrada (inbound) e prontidão de piloto Tenório (captura, anti-PII, detecção de duplicidade, pipeline novo->qualificado->piloto->proposta, checklist e RBAC).
[EN-GB]: Synthetic acceptance tests for Tenório local inbound lead capture and pilot readiness (capture, anti-PII, duplicate detection, novo->qualificado->piloto->proposta pipeline, checklist, and RBAC).
[AI-CTX]:
@llm-context: Integration test suite at backend/tests/inbound_acceptance.rs.
@llm-invariant: Strictly synthetic records only; zero real contact data, zero outbound messaging, zero payments, zero analytics trackers.
@llm-workflow: Verifies both InMemoryInboundStore and live PostgreSQL PgInboundStore with identical HTTP assertions.
*/

use std::sync::Arc;

use axum::body::Body;
use axum::http::{Request, StatusCode};
use http_body_util::BodyExt;
use serde_json::{json, Value};
use sqlx::postgres::PgPoolOptions;
use tower::ServiceExt;
use uuid::Uuid;

use tenorio_zorya_backend::ai::local_noop::LocalDeterministicProvider;
use tenorio_zorya_backend::auth::middleware::LoginRateLimiter;
use tenorio_zorya_backend::auth::models::{AuthConfig, Role};
use tenorio_zorya_backend::auth::password::hash_session_token;
use tenorio_zorya_backend::auth::store::{AuthStore, InMemoryAuthStore};
use tenorio_zorya_backend::booking::store::InMemoryBookingStore;
use tenorio_zorya_backend::catalog::models::CatalogConfig;
use tenorio_zorya_backend::catalog::store::InMemoryCatalogStore;
use tenorio_zorya_backend::finance::store::InMemoryFinanceStore;
use tenorio_zorya_backend::inbound::models::{
    BudgetBand, DuplicateCheckResponse, InboundLead, InboundQueueResponse, LeadInterest,
    LeadSource, LeadStatus,
};
use tenorio_zorya_backend::inbound::postgres::PgInboundStore;
use tenorio_zorya_backend::inbound::store::{InMemoryInboundStore, InboundStore};
use tenorio_zorya_backend::jobs::store::InMemoryJobStore;
use tenorio_zorya_backend::public_booking::service::PublicBookingService;
use tenorio_zorya_backend::routes::{build_router, AppState};
use tenorio_zorya_backend::store::postgres::PgGalleryStore;
use tenorio_zorya_backend::store::InMemoryGalleryStore;
use tenorio_zorya_backend::study::store::InMemoryStudyStore;

const MEMBER_SESSION_TOKEN: &str =
    "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
const VIEWER_SESSION_TOKEN: &str =
    "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";

async fn seed_auth_store() -> Arc<dyn AuthStore> {
    let store = InMemoryAuthStore::new();
    let hash = "$argon2id$v=19$m=19456,t=2,p=1$YWFhYWFhYWFhYWFhYWFhYQ$AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA";
    let member = store
        .create_user("syn-inbound-member", hash, Role::Member)
        .await
        .expect("seed member");
    let viewer = store
        .create_user("syn-inbound-viewer", hash, Role::Viewer)
        .await
        .expect("seed viewer");

    let expires_at = chrono::Utc::now() + chrono::Duration::hours(1);
    store
        .create_session(
            member.user_id,
            &hash_session_token(MEMBER_SESSION_TOKEN),
            expires_at,
        )
        .await
        .expect("seed member session");
    store
        .create_session(
            viewer.user_id,
            &hash_session_token(VIEWER_SESSION_TOKEN),
            expires_at,
        )
        .await
        .expect("seed viewer session");
    Arc::new(store)
}

async fn build_test_app(inbound: Arc<dyn InboundStore>) -> axum::Router {
    build_router(AppState {
        store: Arc::new(InMemoryGalleryStore::new()),
        booking: Arc::new(InMemoryBookingStore::new()),
        public_booking: Arc::new(PublicBookingService::default_disabled()),
        catalog: Arc::new(InMemoryCatalogStore::new()),
        catalog_config: CatalogConfig::default(),
        finance: Arc::new(InMemoryFinanceStore::new()),
        inbound,
        jobs: Arc::new(InMemoryJobStore::new()),
        study: Arc::new(InMemoryStudyStore::new()),
        whatsapp: Arc::new(
            tenorio_zorya_backend::whatsapp::routes::WhatsAppGateway::default_mock(),
        ),
        mailflow: Arc::new(
            tenorio_zorya_backend::mailflow::routes::MailflowService::default_mock(),
        ),
        auth: seed_auth_store().await,
        auth_config: AuthConfig::default(),
        login_limiter: LoginRateLimiter::new(),
        ai: Arc::new(LocalDeterministicProvider),
        ai_enabled: false,
    })
}

async fn send_req(
    app: &axum::Router,
    method: &str,
    uri: &str,
    token: Option<&str>,
    with_csrf: bool,
    payload: Option<Value>,
) -> (StatusCode, Value) {
    let mut builder = Request::builder().method(method).uri(uri);
    if let Some(tok) = token {
        builder = builder.header("cookie", format!("tenorio_session={tok}"));
    }
    if with_csrf {
        builder = builder.header("x-requested-with", "tenorio-inbound-test");
    }
    builder = builder
        .header("origin", "https://tenorio.fot.br")
        .header("sec-fetch-site", "same-origin");
    let req = match payload {
        Some(body) => builder
            .header("content-type", "application/json")
            .body(Body::from(body.to_string()))
            .expect("build json request"),
        None => builder.body(Body::empty()).expect("build empty request"),
    };
    let resp = app.clone().oneshot(req).await.expect("oneshot");
    let status = resp.status();
    let bytes = resp
        .into_body()
        .collect()
        .await
        .expect("collect body")
        .to_bytes();
    let json: Value = if bytes.is_empty() {
        Value::Null
    } else {
        serde_json::from_slice(&bytes)
            .unwrap_or_else(|_| Value::String(String::from_utf8_lossy(&bytes).into_owned()))
    };
    (status, json)
}

async fn run_inbound_assertions(app: &axum::Router) {
    // 1. Auth, CSRF, and RBAC isolation checks
    let (status, _) = send_req(app, "GET", "/api/v1/inbound/leads", None, false, None).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);

    let (status, _) = send_req(
        app,
        "POST",
        "/api/v1/inbound/leads",
        Some(MEMBER_SESSION_TOKEN),
        false,
        Some(json!({
            "synthetic_ref": "syn-csrf-001",
            "source": "site_direto",
            "interest": "ensaio_essencial",
            "budget_band": "ate_350",
            "date_window": "2027-02-01..2027-02-10",
            "consent_flag": false
        })),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);

    let (status, _) = send_req(
        app,
        "POST",
        "/api/v1/inbound/leads",
        Some(VIEWER_SESSION_TOKEN),
        true,
        Some(json!({
            "synthetic_ref": "syn-viewer-001",
            "source": "site_direto",
            "interest": "ensaio_essencial",
            "budget_band": "ate_350",
            "date_window": "2027-02-01..2027-02-10",
            "consent_flag": false
        })),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);

    // 2. Reject literal contact data (email, phone, CPF, WhatsApp link)
    for bad_note in [
        "enviar para pessoa@exemplo.com",
        "telefone +55 88 99999-0000",
        "cpf 123.456.789-01",
        "link wa.me/5588999990000",
    ] {
        let (status, _) = send_req(
            app,
            "POST",
            "/api/v1/inbound/leads",
            Some(MEMBER_SESSION_TOKEN),
            true,
            Some(json!({
                "synthetic_ref": "syn-pii-guard",
                "source": "site_direto",
                "interest": "ensaio_completo",
                "budget_band": "entre_350_500",
                "date_window": "2027-02-01..2027-02-14",
                "consent_flag": true,
                "notes": bad_note
            })),
        )
        .await;
        assert_eq!(
            status,
            StatusCode::BAD_REQUEST,
            "failed to reject: {bad_note}"
        );
    }

    // 3. Create synthetic lead with consent_flag = false
    let ref_a = format!("syn-lead-{}", &Uuid::new_v4().simple().to_string()[..6]);
    let (status, created_json) = send_req(
        app,
        "POST",
        "/api/v1/inbound/leads",
        Some(MEMBER_SESSION_TOKEN),
        true,
        Some(json!({
            "synthetic_ref": ref_a,
            "source": "demo_local",
            "interest": "piloto_combinado",
            "budget_band": "piloto_sob_consulta",
            "date_window": "2027-03-01..2027-03-14",
            "consent_flag": false,
            "notes": "Lead sintetico inicial para piloto de 14 dias"
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    let lead_a: InboundLead = serde_json::from_value(created_json).expect("decode lead_a");
    assert_eq!(lead_a.source, LeadSource::DemoLocal);
    assert_eq!(lead_a.interest, LeadInterest::PilotoCombinado);
    assert_eq!(lead_a.budget_band, BudgetBand::PilotoSobConsulta);
    assert_eq!(lead_a.status, LeadStatus::Novo);
    assert_eq!(lead_a.next_allowed_status, Some(LeadStatus::Qualificado));
    assert!(!lead_a.consent_flag);
    assert!(lead_a.possible_duplicate_ids.is_empty());

    // 4. Exact duplicate detection via check-duplicate and POST 409 Conflict
    let (status, dup_json) = send_req(
        app,
        "POST",
        "/api/v1/inbound/leads/check-duplicate",
        Some(MEMBER_SESSION_TOKEN),
        true,
        Some(json!({
            "synthetic_ref": ref_a.to_ascii_uppercase(),
            "interest": "piloto_combinado",
            "date_window": " 2027-03-01..2027-03-14 "
        })),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let dup_report: DuplicateCheckResponse =
        serde_json::from_value(dup_json).expect("decode dup report");
    assert!(dup_report.is_exact_duplicate);
    assert_eq!(dup_report.exact_match_id, Some(lead_a.lead_id));

    let (status, _) = send_req(
        app,
        "POST",
        "/api/v1/inbound/leads",
        Some(MEMBER_SESSION_TOKEN),
        true,
        Some(json!({
            "synthetic_ref": ref_a.to_ascii_uppercase(),
            "source": "site_direto",
            "interest": "piloto_combinado",
            "budget_band": "piloto_sob_consulta",
            "date_window": "2027-03-01..2027-03-14",
            "consent_flag": true
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT);

    // 5. Near-duplicate (same synthetic_ref + interest, different date_window) surfaces in possible_duplicate_ids
    let (status, near_json) = send_req(
        app,
        "POST",
        "/api/v1/inbound/leads",
        Some(MEMBER_SESSION_TOKEN),
        true,
        Some(json!({
            "synthetic_ref": ref_a,
            "source": "instagram_organico",
            "interest": "piloto_combinado",
            "budget_band": "piloto_sob_consulta",
            "date_window": "2027-04-01..2027-04-14",
            "consent_flag": true
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    let lead_b: InboundLead = serde_json::from_value(near_json).expect("decode lead_b");
    assert_eq!(lead_b.possible_duplicate_ids, vec![lead_a.lead_id]);

    // 6. Pipeline enforcement: blocked without consent_flag, then novo -> qualificado -> piloto -> proposta
    let (status, _) = send_req(
        app,
        "PATCH",
        &format!("/api/v1/inbound/leads/{}/status", lead_a.lead_id),
        Some(MEMBER_SESSION_TOKEN),
        true,
        Some(json!({ "target_status": "qualificado" })),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT);

    // Record explicit consent
    let (status, consented_json) = send_req(
        app,
        "PATCH",
        &format!("/api/v1/inbound/leads/{}/consent", lead_a.lead_id),
        Some(MEMBER_SESSION_TOKEN),
        true,
        Some(json!({ "consent_flag": true })),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let lead_a: InboundLead = serde_json::from_value(consented_json).expect("decode consented");
    assert!(lead_a.consent_flag);
    assert!(lead_a.consent_recorded_at.is_some());

    // Invalid jump novo -> piloto is rejected
    let (status, _) = send_req(
        app,
        "PATCH",
        &format!("/api/v1/inbound/leads/{}/status", lead_a.lead_id),
        Some(MEMBER_SESSION_TOKEN),
        true,
        Some(json!({ "target_status": "piloto" })),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT);

    // Valid linear progression: novo -> qualificado -> piloto -> proposta
    for expected in [
        LeadStatus::Qualificado,
        LeadStatus::Piloto,
        LeadStatus::Proposta,
    ] {
        let (status, next_json) = send_req(
            app,
            "PATCH",
            &format!("/api/v1/inbound/leads/{}/status", lead_a.lead_id),
            Some(MEMBER_SESSION_TOKEN),
            true,
            Some(json!({ "target_status": expected })),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        let updated: InboundLead = serde_json::from_value(next_json).expect("decode transition");
        assert_eq!(updated.status, expected);
    }

    // 7. Update pilot onboarding checklist and confirm readiness
    let (status, checklist_json) = send_req(
        app,
        "PATCH",
        &format!("/api/v1/inbound/leads/{}/pilot-checklist", lead_a.lead_id),
        Some(MEMBER_SESSION_TOKEN),
        true,
        Some(json!({
            "checklist": {
                "synthetic_scope_confirmed": true,
                "catalog_prices_reviewed": true,
                "local_demo_completed": true,
                "gallery_flow_validated": true,
                "success_criteria_agreed": true,
                "manual_handoff_ready": true
            }
        })),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let ready_lead: InboundLead = serde_json::from_value(checklist_json).expect("decode checklist");
    assert_eq!(ready_lead.pilot_checklist_completed, 6);
    assert_eq!(ready_lead.pilot_checklist_total, 6);
    assert!(ready_lead.pilot_ready);

    // 8. Operator queue view (Viewer read-only access allowed) + status filter
    let (status, queue_json) = send_req(
        app,
        "GET",
        "/api/v1/inbound/leads?status=proposta",
        Some(VIEWER_SESSION_TOKEN),
        false,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let queue: InboundQueueResponse = serde_json::from_value(queue_json).expect("decode queue");
    assert!(queue.counts.proposta >= 1);
    assert!(queue.counts.novo >= 1);
    assert!(queue
        .leads
        .iter()
        .any(|item| item.lead_id == lead_a.lead_id));
    assert!(queue
        .leads
        .iter()
        .all(|item| item.status == LeadStatus::Proposta));
}

#[tokio::test]
async fn inbound_acceptance_in_memory() {
    let app = build_test_app(Arc::new(InMemoryInboundStore::new())).await;
    run_inbound_assertions(&app).await;
}

#[tokio::test]
async fn inbound_acceptance_postgres_when_database_url_set() {
    let Ok(database_url) = std::env::var("DATABASE_URL") else {
        return;
    };
    let pool = PgPoolOptions::new()
        .max_connections(5)
        .connect(&database_url)
        .await
        .expect("connect postgres");
    let gallery_store = PgGalleryStore::new(pool.clone());
    gallery_store.migrate().await.expect("run migrations");
    let app = build_test_app(Arc::new(PgInboundStore::new(pool))).await;
    run_inbound_assertions(&app).await;
}
