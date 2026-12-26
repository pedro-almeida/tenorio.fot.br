/*
[PT-BR]: Rotas HTTP Axum protegidas do Svitanok (/api/v1/jobs) e rotas isoladas Mriya2 (/api/svitanok) com sessão própria por cookie, Argon2id, fila, entregas, garantias e lotes idempotentes.
[EN-GB]: Protected Axum HTTP routes for Svitanok (/api/v1/jobs) and isolated Mriya2 routes (/api/svitanok) with dedicated cookie session, Argon2id auth, job queue, deliveries, warranties, and idempotent batches.
[AI-CTX]:
@llm-context: Svitanok job HTTP routing at backend/src/jobs/routes.rs.
@llm-invariant: Protected /api/v1/jobs routes enforce authenticated session + explicit RBAC; isolated /api/svitanok routes use dedicated svitanok_session cookie with Argon2id verification and never accept tenorio_session (zero SSO, zero shared session); AI suggestions stay 403 Forbidden unless AI_ASSIST_ENABLED=true.
@llm-security: Enforces Cache-Control: no-store, CSRF X-Requested-With on writes, SHA-256 idempotency key checks, and PII-free synthetic payloads.
*/

use std::collections::HashMap;
use std::sync::Arc;

use axum::extract::{Extension, Path, Query, State};
use axum::http::{header, HeaderMap, HeaderName, HeaderValue, Method, StatusCode};
use axum::routing::{get, post};
use axum::{Json, Router};
use chrono::{DateTime, Duration, Utc};
use serde::{Deserialize, Serialize};
use tokio::sync::{OnceCell, RwLock};
use uuid::Uuid;

use crate::ai::AiRequest;
use crate::auth::middleware::{authorize_jobs_role, LoginRateLimiter, CSRF_HEADER_NAME};
use crate::auth::models::{AuthenticatedSession, Role};
use crate::auth::password::{
    generate_session_token, hash_password, hash_session_token, verify_password,
};
use crate::error::ApiError;
use crate::jobs::models::{
    BatchCommandRecord, CreateJobRequest, DeliveryChannel, DeliveryStatus, ExecuteBatchRequest,
    JobAiSuggestionRequest, JobAiSuggestionResponse, JobDeliveryMutationResponse,
    JobDeliveryRecord, JobQueueResponse, JobState, JobWarrantyEvent, JobWarrantyMutationResponse,
    ListJobsQuery, PhotographyJob, RecordDeliveryRequest, TransitionJobRequest,
    UpdateWarrantyRequest, WarrantyAction,
};
use crate::jobs::store::{
    normalize_optional_gallery_id, validate_idempotency_key, InMemoryJobStore, JobStore,
};
use crate::routes::AppState;

pub const SVITANOK_SESSION_COOKIE_NAME: &str = "svitanok_session";
const IDEMPOTENCY_KEY_HEADER: &str = "idempotency-key";
const DUMMY_ARGON2ID_HASH: &str = "$argon2id$v=19$m=19456,t=2,p=1$YWFhYWFhYWFhYWFhYWFhYQ$AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA";
const SVITANOK_NOTICE_PTBR: &str = "Workspace Svitanok isolado com dados sintéticos para fila, entregas, garantias e lotes idempotentes. Sem SSO, sem sessão compartilhada e sem pagamentos reais.";

#[derive(Default, Deserialize)]
struct ListBatchesQuery {
    #[serde(default)]
    limit: Option<usize>,
}

fn require_jobs_read(session: &AuthenticatedSession) -> Result<(), ApiError> {
    if !session.user.active {
        return Err(ApiError::Unauthorized(
            "authentication required".to_string(),
        ));
    }
    authorize_jobs_role(session.user.role, &Method::GET)
}

fn require_jobs_write(session: &AuthenticatedSession) -> Result<(), ApiError> {
    if !session.user.active {
        return Err(ApiError::Unauthorized(
            "authentication required".to_string(),
        ));
    }
    authorize_jobs_role(session.user.role, &Method::POST)
}

fn resolve_idempotency_key(
    headers: &HeaderMap,
    body_key: Option<&str>,
) -> Result<String, ApiError> {
    let header_key = headers
        .get(IDEMPOTENCY_KEY_HEADER)
        .and_then(|v| v.to_str().ok())
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let body_trimmed = body_key.map(str::trim).filter(|s| !s.is_empty());

    match (header_key, body_trimmed) {
        (Some(hk), Some(bk)) if hk != bk => Err(ApiError::BadRequest(
            "Idempotency-Key header and body idempotency_key must match".to_string(),
        )),
        (Some(hk), _) => validate_idempotency_key(hk),
        (None, Some(bk)) => validate_idempotency_key(bk),
        (None, None) => Err(ApiError::BadRequest(
            "idempotency_key is required via Idempotency-Key header or request body".to_string(),
        )),
    }
}

pub fn job_routes() -> Router<AppState> {
    Router::new()
        .route("/api/v1/jobs", post(create_job).get(list_jobs))
        .route("/api/v1/jobs/queue", get(get_job_queue))
        .route(
            "/api/v1/jobs/batches",
            post(execute_batch).get(list_batches),
        )
        .route("/api/v1/jobs/ai/suggestions", post(ai_suggestions))
        .route("/api/v1/jobs/{job_id}", get(get_job))
        .route("/api/v1/jobs/{job_id}/transition", post(transition_job))
        .route("/api/v1/jobs/{job_id}/cancel", post(cancel_job))
        .route(
            "/api/v1/jobs/{job_id}/deliveries",
            post(record_delivery).get(list_deliveries),
        )
        .route(
            "/api/v1/jobs/{job_id}/warranties",
            post(update_warranty).get(list_warranties),
        )
}

async fn create_job(
    State(state): State<AppState>,
    Extension(session): Extension<AuthenticatedSession>,
    Json(mut req): Json<CreateJobRequest>,
) -> Result<(StatusCode, Json<PhotographyJob>), ApiError> {
    require_jobs_write(&session)?;

    if let Some(reservation_id) = req.reservation_id {
        if state
            .booking
            .get_reservation(reservation_id)
            .await?
            .is_none()
        {
            return Err(ApiError::NotFound(format!(
                "linked booking reservation '{reservation_id}' not found"
            )));
        }
    }

    req.gallery_id = normalize_optional_gallery_id(req.gallery_id)?;
    if let Some(gallery_id) = &req.gallery_id {
        if state.store.get_gallery(gallery_id).await?.is_none() {
            return Err(ApiError::NotFound(format!(
                "linked gallery '{gallery_id}' not found"
            )));
        }
    }

    let job = state.jobs.create_job(req).await?;
    Ok((StatusCode::CREATED, Json(job)))
}

async fn get_job(
    State(state): State<AppState>,
    Extension(session): Extension<AuthenticatedSession>,
    Path(job_id): Path<Uuid>,
) -> Result<Json<PhotographyJob>, ApiError> {
    require_jobs_read(&session)?;
    let job = state
        .jobs
        .get_job(job_id)
        .await?
        .ok_or_else(|| ApiError::NotFound(format!("job '{job_id}' not found")))?;
    Ok(Json(job))
}

async fn transition_job(
    State(state): State<AppState>,
    Extension(session): Extension<AuthenticatedSession>,
    Path(job_id): Path<Uuid>,
    Json(mut req): Json<TransitionJobRequest>,
) -> Result<Json<PhotographyJob>, ApiError> {
    require_jobs_write(&session)?;
    req.gallery_id = normalize_optional_gallery_id(req.gallery_id)?;
    if let Some(gallery_id) = &req.gallery_id {
        if state.store.get_gallery(gallery_id).await?.is_none() {
            return Err(ApiError::NotFound(format!(
                "linked gallery '{gallery_id}' not found"
            )));
        }
    }

    let job = state.jobs.transition_job(job_id, req).await?;
    Ok(Json(job))
}

async fn cancel_job(
    State(state): State<AppState>,
    Extension(session): Extension<AuthenticatedSession>,
    Path(job_id): Path<Uuid>,
) -> Result<Json<PhotographyJob>, ApiError> {
    require_jobs_write(&session)?;
    let job = state
        .jobs
        .transition_job(
            job_id,
            TransitionJobRequest {
                target_state: JobState::Cancelled,
                gallery_id: None,
                notes: None,
            },
        )
        .await?;
    Ok(Json(job))
}

async fn list_jobs(
    State(state): State<AppState>,
    Extension(session): Extension<AuthenticatedSession>,
    Query(query): Query<ListJobsQuery>,
) -> Result<Json<Vec<PhotographyJob>>, ApiError> {
    require_jobs_read(&session)?;
    let jobs = state.jobs.list_jobs(query).await?;
    Ok(Json(jobs))
}

async fn get_job_queue(
    State(state): State<AppState>,
    Extension(session): Extension<AuthenticatedSession>,
) -> Result<Json<JobQueueResponse>, ApiError> {
    require_jobs_read(&session)?;
    let queue = state.jobs.get_job_queue().await?;
    Ok(Json(queue))
}

async fn record_delivery(
    State(state): State<AppState>,
    Extension(session): Extension<AuthenticatedSession>,
    Path(job_id): Path<Uuid>,
    Json(req): Json<RecordDeliveryRequest>,
) -> Result<(StatusCode, Json<JobDeliveryMutationResponse>), ApiError> {
    require_jobs_write(&session)?;
    let resp = state
        .jobs
        .record_delivery(job_id, req, Some(session.user.user_id))
        .await?;
    Ok((StatusCode::CREATED, Json(resp)))
}

async fn list_deliveries(
    State(state): State<AppState>,
    Extension(session): Extension<AuthenticatedSession>,
    Path(job_id): Path<Uuid>,
) -> Result<Json<Vec<JobDeliveryRecord>>, ApiError> {
    require_jobs_read(&session)?;
    let deliveries = state.jobs.list_deliveries(job_id).await?;
    Ok(Json(deliveries))
}

async fn update_warranty(
    State(state): State<AppState>,
    Extension(session): Extension<AuthenticatedSession>,
    Path(job_id): Path<Uuid>,
    Json(req): Json<UpdateWarrantyRequest>,
) -> Result<(StatusCode, Json<JobWarrantyMutationResponse>), ApiError> {
    require_jobs_write(&session)?;
    let resp = state
        .jobs
        .update_warranty(job_id, req, Some(session.user.user_id))
        .await?;
    Ok((StatusCode::CREATED, Json(resp)))
}

async fn list_warranties(
    State(state): State<AppState>,
    Extension(session): Extension<AuthenticatedSession>,
    Path(job_id): Path<Uuid>,
) -> Result<Json<Vec<JobWarrantyEvent>>, ApiError> {
    require_jobs_read(&session)?;
    let events = state.jobs.list_warranties(job_id).await?;
    Ok(Json(events))
}

async fn execute_batch(
    State(state): State<AppState>,
    Extension(session): Extension<AuthenticatedSession>,
    headers: HeaderMap,
    Json(mut req): Json<ExecuteBatchRequest>,
) -> Result<(StatusCode, Json<BatchCommandRecord>), ApiError> {
    require_jobs_write(&session)?;
    let idempotency_key = resolve_idempotency_key(&headers, req.idempotency_key.as_deref())?;
    req.gallery_id = normalize_optional_gallery_id(req.gallery_id)?;
    if let Some(gallery_id) = &req.gallery_id {
        if state.store.get_gallery(gallery_id).await?.is_none() {
            return Err(ApiError::NotFound(format!(
                "linked gallery '{gallery_id}' not found"
            )));
        }
    }

    let record = state
        .jobs
        .execute_batch(&idempotency_key, req, Some(session.user.user_id))
        .await?;
    let status = if record.idempotent_replay {
        StatusCode::OK
    } else {
        StatusCode::CREATED
    };
    Ok((status, Json(record)))
}

async fn list_batches(
    State(state): State<AppState>,
    Extension(session): Extension<AuthenticatedSession>,
    Query(query): Query<ListBatchesQuery>,
) -> Result<Json<Vec<BatchCommandRecord>>, ApiError> {
    require_jobs_read(&session)?;
    let records = state.jobs.list_batches(query.limit.unwrap_or(20)).await?;
    Ok(Json(records))
}

async fn ai_suggestions(
    State(state): State<AppState>,
    Extension(session): Extension<AuthenticatedSession>,
    Json(req): Json<JobAiSuggestionRequest>,
) -> Result<Json<JobAiSuggestionResponse>, ApiError> {
    require_jobs_write(&session)?;
    if !state.ai_enabled {
        return Err(ApiError::Forbidden(
            "AI suggestions are disabled by default; set AI_ASSIST_ENABLED=true to enable"
                .to_string(),
        ));
    }

    let goal = req
        .goal
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);

    let job_context = if let Some(job_id) = req.job_id {
        let job = state
            .jobs
            .get_job(job_id)
            .await?
            .ok_or_else(|| ApiError::NotFound(format!("job '{job_id}' not found")))?;
        Some(format!(
            "job={} state={} delivery={} warranty={} has_reservation={} has_gallery={}",
            job.job_code,
            job.state.as_str(),
            job.delivery_status.as_str(),
            job.warranty_status.as_str(),
            job.reservation_id.is_some(),
            job.gallery_id.is_some()
        ))
    } else {
        None
    };

    if job_context.is_none() && req.state.is_none() && goal.is_none() {
        return Err(ApiError::BadRequest(
            "provide at least one of 'job_id', 'state', or 'goal'".to_string(),
        ));
    }

    let mut prompt = "Svitanok photography job workflow suggestion:".to_string();
    if let Some(ctx) = job_context {
        prompt.push(' ');
        prompt.push_str(&ctx);
    }
    if let Some(st) = req.state {
        prompt.push_str(&format!(" state={}", st.as_str()));
    }
    if let Some(g) = goal {
        prompt.push_str(&format!(" goal={g}"));
    }

    let resp = state
        .ai
        .complete(AiRequest {
            prompt,
            max_tokens: Some(256),
        })
        .await
        .map_err(|e| ApiError::AiProvider(e.to_string()))?;

    Ok(Json(JobAiSuggestionResponse {
        provider: resp.provider,
        model: resp.model,
        suggestion: resp.output,
    }))
}

// ============================================================================
// Mriya2 Isolated Svitanok Workspace (/api/svitanok/*)
// - Dedicated HttpOnly cookie: svitanok_session (Path=/api/svitanok)
// - Dedicated Argon2id operator credentials (zero SSO, zero shared session)
// - Synthetic-only seeded dataset, Cache-Control: no-store
// ============================================================================

#[derive(Debug, Clone)]
pub struct SvitanokOperatorAccount {
    pub operator_id: Uuid,
    pub username: String,
    pub password_hash: String,
    pub role: Role,
    pub active: bool,
}

#[derive(Debug, Clone)]
struct SvitanokSessionRecord {
    session_id: Uuid,
    operator_id: Uuid,
    expires_at: DateTime<Utc>,
    revoked_at: Option<DateTime<Utc>>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SvitanokOperatorPublic {
    pub operator_id: Uuid,
    pub username: String,
    pub role: Role,
    pub scope: &'static str,
}

#[derive(Debug, Deserialize)]
struct SvitanokLoginRequest {
    username: String,
    password: String,
}

#[derive(Debug, Serialize)]
struct SvitanokAuthResponse {
    operator: SvitanokOperatorPublic,
    isolated_session: bool,
    cookie_name: &'static str,
    notice_ptbr: &'static str,
}

#[derive(Debug, Serialize)]
struct SvitanokLogoutResponse {
    status: &'static str,
}

#[derive(Clone)]
struct SvitanokIsolatedState {
    store: Arc<InMemoryJobStore>,
    seeded: Arc<OnceCell<()>>,
    operators: Arc<RwLock<HashMap<String, SvitanokOperatorAccount>>>,
    sessions: Arc<RwLock<HashMap<String, SvitanokSessionRecord>>>,
    limiter: LoginRateLimiter,
    cookie_secure: bool,
}

impl SvitanokIsolatedState {
    fn new(accounts: Vec<SvitanokOperatorAccount>, cookie_secure: bool) -> Self {
        let mut map = HashMap::new();
        for acc in accounts {
            map.insert(acc.username.to_ascii_lowercase(), acc);
        }
        Self {
            store: Arc::new(InMemoryJobStore::new()),
            seeded: Arc::new(OnceCell::new()),
            operators: Arc::new(RwLock::new(map)),
            sessions: Arc::new(RwLock::new(HashMap::new())),
            limiter: LoginRateLimiter::new(),
            cookie_secure,
        }
    }

    async fn ensure_seeded(&self) -> Result<(), ApiError> {
        self.seeded
            .get_or_try_init(|| async {
                let now = Utc::now();
                let j1 = self
                    .store
                    .create_job(CreateJobRequest {
                        job_code: "syn-svt-001".to_string(),
                        title: "Ensaio sintético editorial A".to_string(),
                        notes: Some("Fila prioritária sintética para triagem".to_string()),
                        scheduled_at: now - Duration::days(2),
                        priority: Some(1),
                        due_at: Some(now - Duration::hours(4)),
                        delivery_channel: Some(DeliveryChannel::GalleryLink),
                        warranty_days: Some(30),
                        reservation_id: None,
                        gallery_id: None,
                    })
                    .await?;
                let _ = self
                    .store
                    .transition_job(
                        j1.job_id,
                        TransitionJobRequest {
                            target_state: JobState::Photographed,
                            gallery_id: None,
                            notes: None,
                        },
                    )
                    .await?;

                let j2 = self
                    .store
                    .create_job(CreateJobRequest {
                        job_code: "syn-svt-002".to_string(),
                        title: "Retrato sintético estúdio B".to_string(),
                        notes: Some("Pacote pronto para conferência de entrega".to_string()),
                        scheduled_at: now - Duration::days(1),
                        priority: Some(2),
                        due_at: Some(now + Duration::hours(18)),
                        delivery_channel: Some(DeliveryChannel::DownloadArchive),
                        warranty_days: Some(45),
                        reservation_id: None,
                        gallery_id: None,
                    })
                    .await?;
                let _ = self
                    .store
                    .transition_job(
                        j2.job_id,
                        TransitionJobRequest {
                            target_state: JobState::Photographed,
                            gallery_id: None,
                            notes: None,
                        },
                    )
                    .await?;
                let _ = self
                    .store
                    .transition_job(
                        j2.job_id,
                        TransitionJobRequest {
                            target_state: JobState::SelectionSent,
                            gallery_id: None,
                            notes: None,
                        },
                    )
                    .await?;
                let _ = self
                    .store
                    .record_delivery(
                        j2.job_id,
                        RecordDeliveryRequest {
                            channel: Some(DeliveryChannel::DownloadArchive),
                            status: DeliveryStatus::Ready,
                            asset_count: Some(36),
                            delivery_reference: Some("syn-pack-svt-002-v1".to_string()),
                            notes: Some("Arquivo sintético conferido".to_string()),
                        },
                        None,
                    )
                    .await?;

                let j3 = self
                    .store
                    .create_job(CreateJobRequest {
                        job_code: "syn-svt-003".to_string(),
                        title: "Sessão sintética externa C".to_string(),
                        notes: Some("Entregue com garantia ativa sintética".to_string()),
                        scheduled_at: now - Duration::days(5),
                        priority: Some(3),
                        due_at: Some(now - Duration::days(2)),
                        delivery_channel: Some(DeliveryChannel::GalleryLink),
                        warranty_days: Some(30),
                        reservation_id: None,
                        gallery_id: None,
                    })
                    .await?;
                for target in [
                    JobState::Photographed,
                    JobState::SelectionSent,
                    JobState::ClientChose,
                    JobState::Delivered,
                ] {
                    let _ = self
                        .store
                        .transition_job(
                            j3.job_id,
                            TransitionJobRequest {
                                target_state: target,
                                gallery_id: None,
                                notes: None,
                            },
                        )
                        .await?;
                }
                let _ = self
                    .store
                    .record_delivery(
                        j3.job_id,
                        RecordDeliveryRequest {
                            channel: Some(DeliveryChannel::GalleryLink),
                            status: DeliveryStatus::Delivered,
                            asset_count: Some(48),
                            delivery_reference: Some("syn-gal-svt-003-v1".to_string()),
                            notes: Some("Entrega sintética finalizada".to_string()),
                        },
                        None,
                    )
                    .await?;
                let _ = self
                    .store
                    .update_warranty(
                        j3.job_id,
                        UpdateWarrantyRequest {
                            action: WarrantyAction::OpenClaim,
                            reason: Some(
                                "Solicitação sintética de reexportação em alta".to_string(),
                            ),
                            resolution: None,
                            extend_days: None,
                        },
                        None,
                    )
                    .await?;

                let _ = self
                    .store
                    .create_job(CreateJobRequest {
                        job_code: "syn-svt-004".to_string(),
                        title: "Agenda sintética estúdio D".to_string(),
                        notes: Some("Aguardando sessão agendada".to_string()),
                        scheduled_at: now + Duration::days(1),
                        priority: Some(4),
                        due_at: Some(now + Duration::days(4)),
                        delivery_channel: Some(DeliveryChannel::ManualHandoff),
                        warranty_days: Some(30),
                        reservation_id: None,
                        gallery_id: None,
                    })
                    .await?;

                Ok::<(), ApiError>(())
            })
            .await
            .map(|_| ())
    }
}

fn svitanok_headers() -> HeaderMap {
    let mut headers = HeaderMap::new();
    headers.insert(
        header::CACHE_CONTROL,
        HeaderValue::from_static("no-store, max-age=0"),
    );
    headers.insert(
        HeaderName::from_static("x-svitanok-scope"),
        HeaderValue::from_static("isolated-synthetic"),
    );
    headers
}

fn extract_svitanok_cookie(headers: &HeaderMap) -> Option<String> {
    let cookie_header = headers.get(header::COOKIE)?.to_str().ok()?;
    for part in cookie_header.split(';') {
        let trimmed = part.trim();
        if let Some((name, value)) = trimmed.split_once('=') {
            if name.trim() == SVITANOK_SESSION_COOKIE_NAME {
                let token = value.trim();
                if !token.is_empty() {
                    return Some(token.to_string());
                }
            }
        }
    }
    None
}

fn build_svitanok_cookie(token: &str, max_age_secs: i64, secure: bool) -> HeaderValue {
    let secure_attr = if secure { "; Secure" } else { "" };
    let value = format!(
        "{SVITANOK_SESSION_COOKIE_NAME}={token}; HttpOnly; SameSite=Lax; Path=/api/svitanok; Max-Age={max_age_secs}{secure_attr}"
    );
    HeaderValue::from_str(&value).unwrap_or_else(|_| {
        HeaderValue::from_static("svitanok_session=; HttpOnly; Path=/api/svitanok; Max-Age=0")
    })
}

fn require_csrf_header(headers: &HeaderMap) -> Result<(), ApiError> {
    let present = headers
        .get(CSRF_HEADER_NAME)
        .and_then(|v| v.to_str().ok())
        .map(|v| !v.trim().is_empty())
        .unwrap_or(false);
    if !present {
        return Err(ApiError::Forbidden(
            "missing required X-Requested-With header".to_string(),
        ));
    }
    Ok(())
}

async fn authenticate_svitanok_request(
    state: &SvitanokIsolatedState,
    headers: &HeaderMap,
    method: &Method,
) -> Result<(SvitanokOperatorAccount, String), ApiError> {
    let raw_token = extract_svitanok_cookie(headers).ok_or_else(|| {
        ApiError::Unauthorized(
            "svitanok scoped session required (shared sessions are rejected)".to_string(),
        )
    })?;
    let token_hash = hash_session_token(&raw_token);
    let now = Utc::now();

    let operator_id = {
        let sessions = state.sessions.read().await;
        let rec = sessions.get(&token_hash).ok_or_else(|| {
            ApiError::Unauthorized("invalid or expired svitanok session".to_string())
        })?;
        if rec.revoked_at.is_some() || rec.expires_at <= now {
            return Err(ApiError::Unauthorized(
                "invalid or expired svitanok session".to_string(),
            ));
        }
        rec.operator_id
    };

    let operator = {
        let operators = state.operators.read().await;
        operators
            .values()
            .find(|op| op.operator_id == operator_id && op.active)
            .cloned()
            .ok_or_else(|| ApiError::Unauthorized("svitanok operator inactive".to_string()))?
    };

    if !matches!(*method, Method::GET | Method::HEAD | Method::OPTIONS) {
        require_csrf_header(headers)?;
    }
    authorize_jobs_role(operator.role, method)?;

    Ok((operator, token_hash))
}

fn default_svitanok_operators() -> Vec<SvitanokOperatorAccount> {
    let ops_user = std::env::var("SVITANOK_OPERATOR_USERNAME")
        .ok()
        .map(|v| v.trim().to_string())
        .filter(|v| !v.is_empty())
        .unwrap_or_else(|| "syn-svitanok-ops".to_string());
    let ops_pass = std::env::var("SVITANOK_OPERATOR_PASSWORD")
        .ok()
        .map(|v| v.trim().to_string())
        .filter(|v| v.chars().count() >= 12)
        .unwrap_or_else(|| "syn-svitanok-ops-2026".to_string());
    let viewer_pass = std::env::var("SVITANOK_VIEWER_PASSWORD")
        .ok()
        .map(|v| v.trim().to_string())
        .filter(|v| v.chars().count() >= 12)
        .unwrap_or_else(|| "syn-svitanok-view-2026".to_string());

    let ops_hash = hash_password(&ops_pass).unwrap_or_else(|_| DUMMY_ARGON2ID_HASH.to_string());
    let viewer_hash =
        hash_password(&viewer_pass).unwrap_or_else(|_| DUMMY_ARGON2ID_HASH.to_string());

    vec![
        SvitanokOperatorAccount {
            operator_id: Uuid::new_v4(),
            username: ops_user,
            password_hash: ops_hash,
            role: Role::Member,
            active: true,
        },
        SvitanokOperatorAccount {
            operator_id: Uuid::new_v4(),
            username: "syn-svitanok-viewer".to_string(),
            password_hash: viewer_hash,
            role: Role::Viewer,
            active: true,
        },
    ]
}

pub fn svitanok_isolated_routes() -> Router {
    let secure = std::env::var("AUTH_COOKIE_SECURE")
        .map(|v| matches!(v.trim().to_ascii_lowercase().as_str(), "true" | "1"))
        .unwrap_or(false);
    svitanok_isolated_routes_with_accounts(default_svitanok_operators(), secure)
}

pub fn svitanok_isolated_routes_with_accounts(
    accounts: Vec<SvitanokOperatorAccount>,
    cookie_secure: bool,
) -> Router {
    let state = SvitanokIsolatedState::new(accounts, cookie_secure);
    Router::new()
        .route("/api/svitanok/auth/login", post(svitanok_login))
        .route("/api/svitanok/auth/me", get(svitanok_me))
        .route("/api/svitanok/auth/logout", post(svitanok_logout))
        .route("/api/svitanok/queue", get(svitanok_get_queue))
        .route(
            "/api/svitanok/jobs",
            get(svitanok_list_jobs).post(svitanok_create_job),
        )
        .route(
            "/api/svitanok/jobs/{job_id}/transition",
            post(svitanok_transition_job),
        )
        .route(
            "/api/svitanok/jobs/{job_id}/deliveries",
            post(svitanok_record_delivery).get(svitanok_list_deliveries),
        )
        .route(
            "/api/svitanok/jobs/{job_id}/warranties",
            post(svitanok_update_warranty).get(svitanok_list_warranties),
        )
        .route(
            "/api/svitanok/batches",
            post(svitanok_execute_batch).get(svitanok_list_batches),
        )
        .with_state(state)
}

async fn svitanok_login(
    State(state): State<SvitanokIsolatedState>,
    Json(req): Json<SvitanokLoginRequest>,
) -> Result<(HeaderMap, Json<SvitanokAuthResponse>), ApiError> {
    let username = req.username.trim().to_ascii_lowercase();
    let now = Utc::now();
    state.limiter.check_locked(&username, now)?;

    let account = {
        let operators = state.operators.read().await;
        operators.get(&username).cloned()
    };

    let Some(op) = account else {
        let _ = verify_password(&req.password, DUMMY_ARGON2ID_HASH);
        state.limiter.record_failure(&username, now, 5, 300);
        return Err(ApiError::Unauthorized("invalid credentials".to_string()));
    };

    let valid = op.active && verify_password(&req.password, &op.password_hash);
    if !valid {
        state.limiter.record_failure(&username, now, 5, 300);
        return Err(ApiError::Unauthorized("invalid credentials".to_string()));
    }

    state.limiter.clear(&username);
    state.ensure_seeded().await?;

    let (raw_token, token_hash) = generate_session_token();
    let ttl_secs: i64 = 8 * 3600;
    let rec = SvitanokSessionRecord {
        session_id: Uuid::new_v4(),
        operator_id: op.operator_id,
        expires_at: now + Duration::seconds(ttl_secs),
        revoked_at: None,
    };
    state.sessions.write().await.insert(token_hash, rec);

    let mut headers = svitanok_headers();
    headers.insert(
        header::SET_COOKIE,
        build_svitanok_cookie(&raw_token, ttl_secs, state.cookie_secure),
    );

    Ok((
        headers,
        Json(SvitanokAuthResponse {
            operator: SvitanokOperatorPublic {
                operator_id: op.operator_id,
                username: op.username,
                role: op.role,
                scope: "svitanok",
            },
            isolated_session: true,
            cookie_name: SVITANOK_SESSION_COOKIE_NAME,
            notice_ptbr: SVITANOK_NOTICE_PTBR,
        }),
    ))
}

async fn svitanok_me(
    State(state): State<SvitanokIsolatedState>,
    headers: HeaderMap,
) -> Result<(HeaderMap, Json<SvitanokAuthResponse>), ApiError> {
    let (op, _) = authenticate_svitanok_request(&state, &headers, &Method::GET).await?;
    Ok((
        svitanok_headers(),
        Json(SvitanokAuthResponse {
            operator: SvitanokOperatorPublic {
                operator_id: op.operator_id,
                username: op.username,
                role: op.role,
                scope: "svitanok",
            },
            isolated_session: true,
            cookie_name: SVITANOK_SESSION_COOKIE_NAME,
            notice_ptbr: SVITANOK_NOTICE_PTBR,
        }),
    ))
}

async fn svitanok_logout(
    State(state): State<SvitanokIsolatedState>,
    headers: HeaderMap,
) -> Result<(HeaderMap, Json<SvitanokLogoutResponse>), ApiError> {
    let (_, token_hash) = authenticate_svitanok_request(&state, &headers, &Method::GET).await?;
    require_csrf_header(&headers)?;
    if let Some(rec) = state.sessions.write().await.get_mut(&token_hash) {
        let _ = rec.session_id;
        rec.revoked_at = Some(Utc::now());
    }
    let mut resp_headers = svitanok_headers();
    resp_headers.insert(
        header::SET_COOKIE,
        build_svitanok_cookie("", 0, state.cookie_secure),
    );
    Ok((
        resp_headers,
        Json(SvitanokLogoutResponse {
            status: "logged_out",
        }),
    ))
}

async fn svitanok_get_queue(
    State(state): State<SvitanokIsolatedState>,
    headers: HeaderMap,
) -> Result<(HeaderMap, Json<JobQueueResponse>), ApiError> {
    let _ = authenticate_svitanok_request(&state, &headers, &Method::GET).await?;
    state.ensure_seeded().await?;
    let queue = state.store.get_job_queue().await?;
    Ok((svitanok_headers(), Json(queue)))
}

async fn svitanok_list_jobs(
    State(state): State<SvitanokIsolatedState>,
    headers: HeaderMap,
    Query(query): Query<ListJobsQuery>,
) -> Result<(HeaderMap, Json<Vec<PhotographyJob>>), ApiError> {
    let _ = authenticate_svitanok_request(&state, &headers, &Method::GET).await?;
    state.ensure_seeded().await?;
    let jobs = state.store.list_jobs(query).await?;
    Ok((svitanok_headers(), Json(jobs)))
}

async fn svitanok_create_job(
    State(state): State<SvitanokIsolatedState>,
    headers: HeaderMap,
    Json(req): Json<CreateJobRequest>,
) -> Result<(StatusCode, HeaderMap, Json<PhotographyJob>), ApiError> {
    let _ = authenticate_svitanok_request(&state, &headers, &Method::POST).await?;
    state.ensure_seeded().await?;
    let job = state.store.create_job(req).await?;
    Ok((StatusCode::CREATED, svitanok_headers(), Json(job)))
}

async fn svitanok_transition_job(
    State(state): State<SvitanokIsolatedState>,
    headers: HeaderMap,
    Path(job_id): Path<Uuid>,
    Json(req): Json<TransitionJobRequest>,
) -> Result<(HeaderMap, Json<PhotographyJob>), ApiError> {
    let _ = authenticate_svitanok_request(&state, &headers, &Method::POST).await?;
    state.ensure_seeded().await?;
    let job = state.store.transition_job(job_id, req).await?;
    Ok((svitanok_headers(), Json(job)))
}

async fn svitanok_record_delivery(
    State(state): State<SvitanokIsolatedState>,
    headers: HeaderMap,
    Path(job_id): Path<Uuid>,
    Json(req): Json<RecordDeliveryRequest>,
) -> Result<(StatusCode, HeaderMap, Json<JobDeliveryMutationResponse>), ApiError> {
    let (op, _) = authenticate_svitanok_request(&state, &headers, &Method::POST).await?;
    state.ensure_seeded().await?;
    let resp = state
        .store
        .record_delivery(job_id, req, Some(op.operator_id))
        .await?;
    Ok((StatusCode::CREATED, svitanok_headers(), Json(resp)))
}

async fn svitanok_list_deliveries(
    State(state): State<SvitanokIsolatedState>,
    headers: HeaderMap,
    Path(job_id): Path<Uuid>,
) -> Result<(HeaderMap, Json<Vec<JobDeliveryRecord>>), ApiError> {
    let _ = authenticate_svitanok_request(&state, &headers, &Method::GET).await?;
    state.ensure_seeded().await?;
    let list = state.store.list_deliveries(job_id).await?;
    Ok((svitanok_headers(), Json(list)))
}

async fn svitanok_update_warranty(
    State(state): State<SvitanokIsolatedState>,
    headers: HeaderMap,
    Path(job_id): Path<Uuid>,
    Json(req): Json<UpdateWarrantyRequest>,
) -> Result<(StatusCode, HeaderMap, Json<JobWarrantyMutationResponse>), ApiError> {
    let (op, _) = authenticate_svitanok_request(&state, &headers, &Method::POST).await?;
    state.ensure_seeded().await?;
    let resp = state
        .store
        .update_warranty(job_id, req, Some(op.operator_id))
        .await?;
    Ok((StatusCode::CREATED, svitanok_headers(), Json(resp)))
}

async fn svitanok_list_warranties(
    State(state): State<SvitanokIsolatedState>,
    headers: HeaderMap,
    Path(job_id): Path<Uuid>,
) -> Result<(HeaderMap, Json<Vec<JobWarrantyEvent>>), ApiError> {
    let _ = authenticate_svitanok_request(&state, &headers, &Method::GET).await?;
    state.ensure_seeded().await?;
    let list = state.store.list_warranties(job_id).await?;
    Ok((svitanok_headers(), Json(list)))
}

async fn svitanok_execute_batch(
    State(state): State<SvitanokIsolatedState>,
    headers: HeaderMap,
    Json(req): Json<ExecuteBatchRequest>,
) -> Result<(StatusCode, HeaderMap, Json<BatchCommandRecord>), ApiError> {
    let (op, _) = authenticate_svitanok_request(&state, &headers, &Method::POST).await?;
    state.ensure_seeded().await?;
    let idempotency_key = resolve_idempotency_key(&headers, req.idempotency_key.as_deref())?;
    let record = state
        .store
        .execute_batch(&idempotency_key, req, Some(op.operator_id))
        .await?;
    let status = if record.idempotent_replay {
        StatusCode::OK
    } else {
        StatusCode::CREATED
    };
    Ok((status, svitanok_headers(), Json(record)))
}

async fn svitanok_list_batches(
    State(state): State<SvitanokIsolatedState>,
    headers: HeaderMap,
    Query(query): Query<ListBatchesQuery>,
) -> Result<(HeaderMap, Json<Vec<BatchCommandRecord>>), ApiError> {
    let _ = authenticate_svitanok_request(&state, &headers, &Method::GET).await?;
    state.ensure_seeded().await?;
    let list = state.store.list_batches(query.limit.unwrap_or(20)).await?;
    Ok((svitanok_headers(), Json(list)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::auth::models::UserPublic;

    #[test]
    fn explicit_jobs_role_helpers_enforce_active_and_rbac() {
        let now = Utc::now();
        let make_session = |role: Role, active: bool| AuthenticatedSession {
            session_id: Uuid::new_v4(),
            user: UserPublic {
                user_id: Uuid::new_v4(),
                username: "syn-jobs-user".to_string(),
                role,
                active,
                second_factor_enabled: false,
                created_at: now,
                updated_at: now,
            },
            second_factor_verified: false,
        };

        assert!(require_jobs_read(&make_session(Role::Viewer, true)).is_ok());
        assert!(matches!(
            require_jobs_write(&make_session(Role::Viewer, true)),
            Err(ApiError::Forbidden(_))
        ));
        assert!(require_jobs_write(&make_session(Role::Member, true)).is_ok());
        assert!(require_jobs_write(&make_session(Role::Owner, true)).is_ok());
        assert!(matches!(
            require_jobs_read(&make_session(Role::Owner, false)),
            Err(ApiError::Unauthorized(_))
        ));
    }

    #[test]
    fn resolve_idempotency_key_accepts_header_or_body_and_rejects_mismatch() {
        let mut headers = HeaderMap::new();
        headers.insert(IDEMPOTENCY_KEY_HEADER, HeaderValue::from_static("syn-k-1"));
        assert_eq!(
            resolve_idempotency_key(&headers, None).expect("header key"),
            "syn-k-1"
        );
        assert_eq!(
            resolve_idempotency_key(&headers, Some("syn-k-1")).expect("matching"),
            "syn-k-1"
        );
        assert!(matches!(
            resolve_idempotency_key(&headers, Some("syn-k-2")),
            Err(ApiError::BadRequest(_))
        ));
        assert!(matches!(
            resolve_idempotency_key(&HeaderMap::new(), None),
            Err(ApiError::BadRequest(_))
        ));
    }
}
