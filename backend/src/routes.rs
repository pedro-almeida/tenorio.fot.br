/*
[PT-BR]: Rotas HTTP Axum para saúde, metadados de galeria, envio de seleção, retorno selections.json e assistente de IA plugável.
[EN-GB]: Axum HTTP routes for health check, gallery metadata, selection submission, selections.json output, and pluggable AI assist.
[AI-CTX]:
@llm-context: HTTP routing layer at backend/src/routes.rs.
@llm-invariant: Uses strictly typed JSON payloads and sanitized error responses.
@llm-workflow: Implements the minimal Zorya Photo gallery/selections.json API contract.
*/

use std::sync::Arc;

use axum::extract::{Extension, Path, Request, State};
use axum::http::{header, HeaderValue, Method, StatusCode};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, patch, post};
use axum::{Json, Router};
use chrono::{Duration, Utc};
use serde::Serialize;
use uuid::Uuid;

use crate::ai::{AiProvider, AiRequest, AiResponse};
use crate::auth::middleware::{
    require_auth_and_rbac, require_staff_or_gallery_token, LoginRateLimiter,
    GALLERY_TOKEN_HEADER_DISPLAY,
};
use crate::auth::models::{
    AuthConfig, AuthenticatedSession, GalleryTokenRole, GalleryTokenScope,
    GalleryTokensListResponse, IssueGalleryTokenRequest, IssueGalleryTokenResponse, Role,
    DEFAULT_GALLERY_TOKEN_TTL_HOURS, MAX_GALLERY_TOKEN_LABEL_LEN, MAX_GALLERY_TOKEN_TTL_HOURS,
    MIN_GALLERY_TOKEN_TTL_HOURS,
};
use crate::auth::password::generate_session_token;
use crate::auth::routes::{protected_auth_routes, public_auth_routes};
use crate::auth::store::AuthStore;
use crate::booking::routes::booking_routes;
use crate::booking::store::BookingStore;
use crate::catalog::models::CatalogConfig;
use crate::catalog::routes::{
    protected_catalog_routes, public_catalog_routes, PUBLIC_CATALOG_JSON_PATH,
    PUBLIC_CATALOG_META_CSV_PATH,
};
use crate::catalog::store::CatalogStore;
use crate::error::ApiError;
use crate::finance::routes::{finance_routes, hedla_preview_routes};
use crate::finance::store::FinanceStore;
use crate::inbound::routes::inbound_routes;
use crate::inbound::store::InboundStore;
use crate::jobs::routes::{job_routes, svitanok_isolated_routes};
use crate::jobs::store::JobStore;
use crate::models::{
    CreatePrintReleaseRequest, CreateSyntheticMediaRequest, DecidePublicationApprovalRequest,
    DownloadFormat, DownloadRecord, EditQueueStatus, GalleryMetadata, PrintReleaseRecord,
    PublicationApprovalRecord, RecordDownloadRequest, RequestPublicationApprovalRequest,
    SelectionRecord, SelectionsDocument, SubmitSelectionRequest, SyntheticMediaRecord,
    UpdateEditQueueRequest, UpsertGalleryRequest,
};
use crate::public_booking::routes::{public_booking_routes, PUBLIC_BOOKING_CONFIG_PATH};
use crate::public_booking::service::PublicBookingService;
use crate::store::GalleryStore;
use crate::study::routes::{study_routes, svitlo_isolated_routes};
use crate::study::store::StudyStore;
use crate::vault::routes::vault_routes_with_store;
use crate::vault::{vault_routes, VaultStore};
use crate::whatsapp::routes::{protected_whatsapp_routes, public_whatsapp_routes, WhatsAppGateway};

#[derive(Clone)]
pub struct AppState {
    pub store: Arc<dyn GalleryStore>,
    pub booking: Arc<dyn BookingStore>,
    pub public_booking: Arc<PublicBookingService>,
    pub catalog: Arc<dyn CatalogStore>,
    pub catalog_config: CatalogConfig,
    pub finance: Arc<dyn FinanceStore>,
    pub inbound: Arc<dyn InboundStore>,
    pub jobs: Arc<dyn JobStore>,
    pub study: Arc<dyn StudyStore>,
    pub whatsapp: Arc<WhatsAppGateway>,
    pub auth: Arc<dyn AuthStore>,
    pub auth_config: AuthConfig,
    pub login_limiter: LoginRateLimiter,
    pub ai: Arc<dyn AiProvider>,
    pub ai_enabled: bool,
}

#[derive(Serialize)]
struct HealthResponse {
    status: &'static str,
    ai_enabled: bool,
}

pub fn build_router(state: AppState) -> Router {
    build_router_inner(state, None)
}

pub fn build_router_with_vault(state: AppState, vault_store: Arc<dyn VaultStore>) -> Router {
    build_router_inner(state, Some(vault_store))
}

fn build_router_inner(state: AppState, vault_store: Option<Arc<dyn VaultStore>>) -> Router {
    let public_routes = Router::new()
        .route("/health", get(health))
        .merge(public_auth_routes())
        .merge(public_catalog_routes())
        .merge(public_booking_routes())
        .merge(public_whatsapp_routes())
        .layer(axum::extract::Extension(vault_store.clone()));

    let client_gallery_routes = Router::new()
        .route("/api/v1/galleries/{gallery_id}", get(get_gallery))
        .route(
            "/api/v1/galleries/{gallery_id}/selections.json",
            get(get_selections_json),
        )
        .route(
            "/api/v1/galleries/{gallery_id}/selections",
            post(submit_selection),
        )
        .route(
            "/api/v1/galleries/{gallery_id}/media",
            get(list_synthetic_media).post(create_synthetic_media),
        )
        .route(
            "/api/v1/galleries/{gallery_id}/media/{media_id}/queue",
            patch(update_edit_queue),
        )
        .route(
            "/api/v1/galleries/{gallery_id}/downloads",
            get(list_downloads).post(record_download),
        )
        .route(
            "/api/v1/galleries/{gallery_id}/print-releases",
            get(list_print_releases),
        )
        .route(
            "/api/v1/galleries/{gallery_id}/publication-approvals",
            get(list_publication_approvals).post(request_publication_approval),
        )
        .route_layer(middleware::from_fn_with_state(
            state.clone(),
            require_staff_or_gallery_token,
        ));

    let vault_router = match vault_store {
        Some(store) => vault_routes_with_store(store),
        None => vault_routes(),
    };

    let protected_routes = Router::new()
        .route("/api/v1/galleries", post(upsert_gallery))
        .route(
            "/api/v1/galleries/{gallery_id}/tokens",
            get(list_gallery_tokens).post(issue_gallery_token),
        )
        .route(
            "/api/v1/galleries/{gallery_id}/tokens/{token_id}/revoke",
            post(revoke_gallery_token),
        )
        .route(
            "/api/v1/galleries/{gallery_id}/print-releases",
            post(create_print_release),
        )
        .route(
            "/api/v1/galleries/{gallery_id}/print-releases/{release_id}/revoke",
            post(revoke_print_release),
        )
        .route(
            "/api/v1/galleries/{gallery_id}/publication-approvals/{approval_id}/decide",
            post(decide_publication_approval),
        )
        .route("/api/v1/ai/assist", post(ai_assist))
        .route("/api/v1/postpone/draft", post(postpone_draft_proxy))
        .merge(protected_auth_routes())
        .merge(protected_catalog_routes())
        .merge(booking_routes())
        .merge(finance_routes())
        .merge(inbound_routes())
        .merge(job_routes())
        .merge(study_routes())
        .merge(vault_router)
        .merge(protected_whatsapp_routes())
        .route_layer(middleware::from_fn_with_state(
            state.clone(),
            require_auth_and_rbac,
        ));

    public_routes
        .merge(client_gallery_routes)
        .merge(protected_routes)
        .with_state(state)
        .merge(hedla_preview_routes())
        .merge(svitanok_isolated_routes())
        .merge(svitlo_isolated_routes())
        .layer(middleware::from_fn(cors_layer))
}

fn is_public_catalog_path(path: &str) -> bool {
    path == PUBLIC_CATALOG_JSON_PATH
        || path == PUBLIC_CATALOG_META_CSV_PATH
        || path == PUBLIC_BOOKING_CONFIG_PATH
}

fn is_allowed_origin(origin: &str) -> bool {
    if origin == "*" {
        return false;
    }
    if let Ok(configured) = std::env::var("CORS_ALLOW_ORIGIN") {
        let trimmed = configured.trim();
        if !trimmed.is_empty() && trimmed != "*" && origin == trimmed {
            return true;
        }
    }
    origin.starts_with("http://127.0.0.1:")
        || origin == "http://127.0.0.1"
        || origin.starts_with("http://localhost:")
        || origin == "http://localhost"
}

fn apply_cors_headers(headers: &mut axum::http::HeaderMap, origin_value: &HeaderValue) {
    headers.insert(header::ACCESS_CONTROL_ALLOW_ORIGIN, origin_value.clone());
    headers.insert(
        header::ACCESS_CONTROL_ALLOW_CREDENTIALS,
        HeaderValue::from_static("true"),
    );
    headers.insert(header::VARY, HeaderValue::from_static("Origin"));
    headers.insert(
        header::ACCESS_CONTROL_ALLOW_METHODS,
        HeaderValue::from_static("GET, POST, PUT, PATCH, DELETE, OPTIONS"),
    );
    headers.insert(
        header::ACCESS_CONTROL_ALLOW_HEADERS,
        HeaderValue::from_static(
            "content-type, x-requested-with, x-gallery-token, idempotency-key",
        ),
    );
}

fn apply_public_catalog_cors_headers(headers: &mut axum::http::HeaderMap) {
    headers.insert(
        header::ACCESS_CONTROL_ALLOW_ORIGIN,
        HeaderValue::from_static("*"),
    );
    headers.insert(
        header::ACCESS_CONTROL_ALLOW_METHODS,
        HeaderValue::from_static("GET, OPTIONS"),
    );
}

fn apply_security_headers(headers: &mut axum::http::HeaderMap) {
    headers.insert(
        header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    );
    headers.insert(
        header::REFERRER_POLICY,
        HeaderValue::from_static("no-referrer"),
    );
    headers.insert(header::X_FRAME_OPTIONS, HeaderValue::from_static("DENY"));
}

async fn cors_layer(req: Request, next: Next) -> Response {
    let is_public_catalog = is_public_catalog_path(req.uri().path());
    if is_public_catalog {
        if req.method() == Method::OPTIONS {
            let mut response = StatusCode::NO_CONTENT.into_response();
            apply_public_catalog_cors_headers(response.headers_mut());
            apply_security_headers(response.headers_mut());
            return response;
        }
        let mut response = next.run(req).await;
        apply_public_catalog_cors_headers(response.headers_mut());
        apply_security_headers(response.headers_mut());
        return response;
    }

    let allowed_origin = req
        .headers()
        .get(header::ORIGIN)
        .and_then(|value| value.to_str().ok().map(|s| (s.to_string(), value.clone())))
        .and_then(|(s, value)| is_allowed_origin(&s).then_some(value));

    if req.method() == Method::OPTIONS {
        let mut response = StatusCode::NO_CONTENT.into_response();
        if let Some(origin_value) = allowed_origin {
            apply_cors_headers(response.headers_mut(), &origin_value);
        }
        apply_security_headers(response.headers_mut());
        return response;
    }

    let mut response = next.run(req).await;
    if let Some(origin_value) = allowed_origin {
        apply_cors_headers(response.headers_mut(), &origin_value);
    }
    apply_security_headers(response.headers_mut());
    response
}

async fn health(State(state): State<AppState>) -> Json<HealthResponse> {
    Json(HealthResponse {
        status: "ok",
        ai_enabled: state.ai_enabled,
    })
}

async fn upsert_gallery(
    State(state): State<AppState>,
    Json(req): Json<UpsertGalleryRequest>,
) -> Result<(StatusCode, Json<GalleryMetadata>), ApiError> {
    let saved = state.store.upsert_gallery(req).await?;
    Ok((StatusCode::CREATED, Json(saved)))
}

fn ensure_gallery_scope(
    scope: Option<&GalleryTokenScope>,
    gallery_id: &str,
) -> Result<(), ApiError> {
    if let Some(token_scope) = scope {
        if token_scope.gallery_id != gallery_id {
            return Err(ApiError::Forbidden(
                "gallery token is not authorized for this gallery".to_string(),
            ));
        }
    }
    Ok(())
}

async fn get_gallery(
    State(state): State<AppState>,
    Path(gallery_id): Path<String>,
    scope: Option<Extension<GalleryTokenScope>>,
) -> Result<Json<GalleryMetadata>, ApiError> {
    ensure_gallery_scope(scope.as_ref().map(|e| &e.0), &gallery_id)?;
    let gallery = state
        .store
        .get_gallery(&gallery_id)
        .await?
        .ok_or_else(|| ApiError::NotFound(format!("gallery '{gallery_id}' not found")))?;
    Ok(Json(gallery))
}

async fn get_selections_json(
    State(state): State<AppState>,
    Path(gallery_id): Path<String>,
    scope: Option<Extension<GalleryTokenScope>>,
) -> Result<Json<SelectionsDocument>, ApiError> {
    ensure_gallery_scope(scope.as_ref().map(|e| &e.0), &gallery_id)?;
    let doc = state
        .store
        .get_selections_document(&gallery_id)
        .await?
        .ok_or_else(|| ApiError::NotFound(format!("gallery '{gallery_id}' not found")))?;
    Ok(Json(doc))
}

async fn submit_selection(
    State(state): State<AppState>,
    Path(gallery_id): Path<String>,
    scope: Option<Extension<GalleryTokenScope>>,
    Json(req): Json<SubmitSelectionRequest>,
) -> Result<(StatusCode, Json<SelectionRecord>), ApiError> {
    ensure_gallery_scope(scope.as_ref().map(|e| &e.0), &gallery_id)?;
    let saved = state.store.submit_selection(&gallery_id, req).await?;
    Ok((StatusCode::CREATED, Json(saved)))
}

async fn issue_gallery_token(
    State(state): State<AppState>,
    Path(gallery_id): Path<String>,
    Extension(session): Extension<AuthenticatedSession>,
    Json(req): Json<IssueGalleryTokenRequest>,
) -> Result<(StatusCode, Json<IssueGalleryTokenResponse>), ApiError> {
    if state.store.get_gallery(&gallery_id).await?.is_none() {
        return Err(ApiError::NotFound(format!(
            "gallery '{gallery_id}' not found"
        )));
    }
    let ttl_hours = req
        .expires_in_hours
        .unwrap_or(DEFAULT_GALLERY_TOKEN_TTL_HOURS);
    if !(MIN_GALLERY_TOKEN_TTL_HOURS..=MAX_GALLERY_TOKEN_TTL_HOURS).contains(&ttl_hours) {
        return Err(ApiError::BadRequest(format!(
            "expires_in_hours must be between {MIN_GALLERY_TOKEN_TTL_HOURS} and {MAX_GALLERY_TOKEN_TTL_HOURS}"
        )));
    }
    let label = req
        .label
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);
    if let Some(ref l) = label {
        if l.chars().count() > MAX_GALLERY_TOKEN_LABEL_LEN {
            return Err(ApiError::BadRequest(format!(
                "label must be at most {MAX_GALLERY_TOKEN_LABEL_LEN} characters"
            )));
        }
    }

    let role = req.role.unwrap_or_default();
    let (raw_token, token_hash) = generate_session_token();
    let expires_at = Utc::now() + Duration::hours(ttl_hours);
    let record = state
        .auth
        .create_gallery_token(
            &gallery_id,
            &token_hash,
            role,
            label.as_deref(),
            expires_at,
            session.user.user_id,
        )
        .await?;

    Ok((
        StatusCode::CREATED,
        Json(IssueGalleryTokenResponse {
            token: raw_token,
            header_name: GALLERY_TOKEN_HEADER_DISPLAY,
            token_id: record.token_id,
            gallery_id: record.gallery_id,
            role: record.role,
            label: record.label,
            expires_at: record.expires_at,
            created_by: record.created_by,
            created_at: record.created_at,
        }),
    ))
}

async fn list_gallery_tokens(
    State(state): State<AppState>,
    Path(gallery_id): Path<String>,
) -> Result<Json<GalleryTokensListResponse>, ApiError> {
    if state.store.get_gallery(&gallery_id).await?.is_none() {
        return Err(ApiError::NotFound(format!(
            "gallery '{gallery_id}' not found"
        )));
    }
    let tokens = state.auth.list_gallery_tokens(&gallery_id).await?;
    Ok(Json(GalleryTokensListResponse { tokens }))
}

async fn revoke_gallery_token(
    State(state): State<AppState>,
    Path((gallery_id, token_id)): Path<(String, Uuid)>,
) -> Result<Json<crate::auth::models::GalleryAccessTokenMetadata>, ApiError> {
    let updated = state
        .auth
        .revoke_gallery_token(&gallery_id, token_id)
        .await?;
    Ok(Json(updated))
}

fn ensure_editor_or_staff_write(
    scope: Option<&GalleryTokenScope>,
    session: Option<&AuthenticatedSession>,
    gallery_id: &str,
) -> Result<(), ApiError> {
    ensure_gallery_scope(scope, gallery_id)?;
    if let Some(token_scope) = scope {
        if token_scope.role != GalleryTokenRole::Editor {
            return Err(ApiError::Forbidden(
                "editor token or staff session required for this operation".to_string(),
            ));
        }
        return Ok(());
    }
    if let Some(sess) = session {
        if sess.user.role == Role::Viewer {
            return Err(ApiError::Forbidden("viewer role is read-only".to_string()));
        }
        return Ok(());
    }
    Err(ApiError::Unauthorized(
        "authentication required".to_string(),
    ))
}

fn ensure_editor_or_staff_read(
    scope: Option<&GalleryTokenScope>,
    gallery_id: &str,
) -> Result<(), ApiError> {
    ensure_gallery_scope(scope, gallery_id)?;
    if let Some(token_scope) = scope {
        if token_scope.role != GalleryTokenRole::Editor {
            return Err(ApiError::Forbidden(
                "editor token or staff session required to view this resource".to_string(),
            ));
        }
    }
    Ok(())
}

fn resolve_actor_identity(
    scope: Option<&GalleryTokenScope>,
    session: Option<&AuthenticatedSession>,
) -> Result<(String, String), ApiError> {
    if let Some(token_scope) = scope {
        return Ok((
            token_scope.role.as_str().to_string(),
            format!("token:{}", token_scope.token_id),
        ));
    }
    if let Some(sess) = session {
        return Ok((
            sess.user.role.as_str().to_string(),
            format!("staff:{}", sess.user.username),
        ));
    }
    Err(ApiError::Unauthorized(
        "authentication required".to_string(),
    ))
}

async fn create_synthetic_media(
    State(state): State<AppState>,
    Path(gallery_id): Path<String>,
    scope: Option<Extension<GalleryTokenScope>>,
    session: Option<Extension<AuthenticatedSession>>,
    Json(req): Json<CreateSyntheticMediaRequest>,
) -> Result<(StatusCode, Json<SyntheticMediaRecord>), ApiError> {
    ensure_editor_or_staff_write(
        scope.as_ref().map(|e| &e.0),
        session.as_ref().map(|e| &e.0),
        &gallery_id,
    )?;
    let saved = state.store.create_synthetic_media(&gallery_id, req).await?;
    Ok((StatusCode::CREATED, Json(saved)))
}

async fn list_synthetic_media(
    State(state): State<AppState>,
    Path(gallery_id): Path<String>,
    scope: Option<Extension<GalleryTokenScope>>,
) -> Result<Json<Vec<SyntheticMediaRecord>>, ApiError> {
    ensure_gallery_scope(scope.as_ref().map(|e| &e.0), &gallery_id)?;
    let list = state.store.list_synthetic_media(&gallery_id).await?;
    Ok(Json(list))
}

async fn update_edit_queue(
    State(state): State<AppState>,
    Path((gallery_id, media_id)): Path<(String, Uuid)>,
    scope: Option<Extension<GalleryTokenScope>>,
    session: Option<Extension<AuthenticatedSession>>,
    Json(req): Json<UpdateEditQueueRequest>,
) -> Result<Json<SyntheticMediaRecord>, ApiError> {
    ensure_editor_or_staff_write(
        scope.as_ref().map(|e| &e.0),
        session.as_ref().map(|e| &e.0),
        &gallery_id,
    )?;
    if scope.is_some()
        && matches!(
            req.edit_status,
            EditQueueStatus::Approved | EditQueueStatus::Rejected
        )
    {
        return Err(ApiError::Forbidden(
            "editor tokens may advance queue to in_progress or ready_for_review; staff approval is required for approved/rejected".to_string(),
        ));
    }
    let updated = state
        .store
        .update_edit_queue(&gallery_id, media_id, req)
        .await?;
    Ok(Json(updated))
}

async fn record_download(
    State(state): State<AppState>,
    Path(gallery_id): Path<String>,
    scope: Option<Extension<GalleryTokenScope>>,
    session: Option<Extension<AuthenticatedSession>>,
    Json(req): Json<RecordDownloadRequest>,
) -> Result<(StatusCode, Json<DownloadRecord>), ApiError> {
    let scope_ref = scope.as_ref().map(|e| &e.0);
    let session_ref = session.as_ref().map(|e| &e.0);
    ensure_gallery_scope(scope_ref, &gallery_id)?;

    if let Some(token_scope) = scope_ref {
        if token_scope.role == GalleryTokenRole::Guest && req.format != DownloadFormat::WebProof {
            let releases = state.store.list_print_releases(&gallery_id).await?;
            let has_active_release = releases
                .iter()
                .any(|r| r.revoked_at.is_none() && r.allowed_media_ids.contains(&req.media_id));
            if !has_active_release {
                return Err(ApiError::Forbidden(
                    "guest tokens require an active print release for high_res_local or print_master downloads".to_string(),
                ));
            }
        }
    }

    let (actor_role, actor_ref) = resolve_actor_identity(scope_ref, session_ref)?;
    let record = state
        .store
        .record_download(&gallery_id, &actor_role, &actor_ref, req)
        .await?;
    Ok((StatusCode::CREATED, Json(record)))
}

async fn list_downloads(
    State(state): State<AppState>,
    Path(gallery_id): Path<String>,
    scope: Option<Extension<GalleryTokenScope>>,
) -> Result<Json<Vec<DownloadRecord>>, ApiError> {
    ensure_editor_or_staff_read(scope.as_ref().map(|e| &e.0), &gallery_id)?;
    let list = state.store.list_downloads(&gallery_id).await?;
    Ok(Json(list))
}

async fn create_print_release(
    State(state): State<AppState>,
    Path(gallery_id): Path<String>,
    Extension(session): Extension<AuthenticatedSession>,
    Json(req): Json<CreatePrintReleaseRequest>,
) -> Result<(StatusCode, Json<PrintReleaseRecord>), ApiError> {
    let issued_by = format!("staff:{}", session.user.username);
    let record = state
        .store
        .create_print_release(&gallery_id, &issued_by, req)
        .await?;
    Ok((StatusCode::CREATED, Json(record)))
}

async fn list_print_releases(
    State(state): State<AppState>,
    Path(gallery_id): Path<String>,
    scope: Option<Extension<GalleryTokenScope>>,
) -> Result<Json<Vec<PrintReleaseRecord>>, ApiError> {
    ensure_gallery_scope(scope.as_ref().map(|e| &e.0), &gallery_id)?;
    let list = state.store.list_print_releases(&gallery_id).await?;
    Ok(Json(list))
}

async fn revoke_print_release(
    State(state): State<AppState>,
    Path((gallery_id, release_id)): Path<(String, Uuid)>,
) -> Result<Json<PrintReleaseRecord>, ApiError> {
    let updated = state
        .store
        .revoke_print_release(&gallery_id, release_id)
        .await?;
    Ok(Json(updated))
}

async fn request_publication_approval(
    State(state): State<AppState>,
    Path(gallery_id): Path<String>,
    scope: Option<Extension<GalleryTokenScope>>,
    session: Option<Extension<AuthenticatedSession>>,
    Json(req): Json<RequestPublicationApprovalRequest>,
) -> Result<(StatusCode, Json<PublicationApprovalRecord>), ApiError> {
    let scope_ref = scope.as_ref().map(|e| &e.0);
    let session_ref = session.as_ref().map(|e| &e.0);
    ensure_editor_or_staff_write(scope_ref, session_ref, &gallery_id)?;
    let (_, actor_ref) = resolve_actor_identity(scope_ref, session_ref)?;
    let record = state
        .store
        .request_publication_approval(&gallery_id, &actor_ref, req)
        .await?;
    Ok((StatusCode::CREATED, Json(record)))
}

async fn list_publication_approvals(
    State(state): State<AppState>,
    Path(gallery_id): Path<String>,
    scope: Option<Extension<GalleryTokenScope>>,
) -> Result<Json<Vec<PublicationApprovalRecord>>, ApiError> {
    ensure_editor_or_staff_read(scope.as_ref().map(|e| &e.0), &gallery_id)?;
    let list = state.store.list_publication_approvals(&gallery_id).await?;
    Ok(Json(list))
}

async fn decide_publication_approval(
    State(state): State<AppState>,
    Path((gallery_id, approval_id)): Path<(String, Uuid)>,
    Extension(session): Extension<AuthenticatedSession>,
    Json(req): Json<DecidePublicationApprovalRequest>,
) -> Result<Json<PublicationApprovalRecord>, ApiError> {
    if session.user.role != Role::Owner {
        return Err(ApiError::Forbidden(
            "owner role required for explicit human publication approval".to_string(),
        ));
    }
    let decided_by = format!("staff:{}", session.user.username);
    let updated = state
        .store
        .decide_publication_approval(&gallery_id, approval_id, &decided_by, req)
        .await?;
    Ok(Json(updated))
}

async fn ai_assist(
    State(state): State<AppState>,
    Json(req): Json<AiRequest>,
) -> Result<Json<AiResponse>, ApiError> {
    if !state.ai_enabled {
        return Err(ApiError::Forbidden(
            "AI assistant is disabled by default; set AI_ASSIST_ENABLED=true to enable".to_string(),
        ));
    }
    let resp = state
        .ai
        .complete(req)
        .await
        .map_err(|e| ApiError::AiProvider(e.to_string()))?;
    Ok(Json(resp))
}

#[derive(serde::Deserialize)]
struct PostponeDraftRequest {
    account: String,
    #[serde(default)]
    #[allow(dead_code)]
    text: String,
}

#[derive(Serialize)]
struct PostponeDraftResponse {
    account: String,
    publish_mode: &'static str,
    auto_publish: bool,
    proxy_enabled: bool,
    fallback: bool,
    reason: &'static str,
}

async fn postpone_draft_proxy(
    Json(req): Json<PostponeDraftRequest>,
) -> Result<Json<PostponeDraftResponse>, ApiError> {
    let account = req.account.trim().to_ascii_lowercase();
    let allowed = matches!(
        account.as_str(),
        "@tenorio.fot.br" | "@espectroipe" | "@loading.psi" | "@inhain_pedro"
    );
    if !allowed {
        return Err(ApiError::BadRequest(
            "unsupported social account for postpone draft proxy".to_string(),
        ));
    }

    let enabled = std::env::var("POSTPONE_ENABLED")
        .map(|v| matches!(v.trim().to_ascii_lowercase().as_str(), "true" | "1"))
        .unwrap_or(false);
    let token_present = std::env::var("POSTPONE_API_TOKEN")
        .map(|v| !v.trim().is_empty() && !v.trim().starts_with("REPLACE_WITH_"))
        .unwrap_or(false);

    // Stubbed safely: never auto-publish, never expose token/headers, always degrade cleanly
    // to the manual-assisted draft queue while disabled or unconfigured.
    let reason = if !enabled {
        "postpone_disabled_by_default"
    } else if !token_present {
        "postpone_token_not_configured"
    } else {
        "postpone_manual_queue_stub_only"
    };

    Ok(Json(PostponeDraftResponse {
        account,
        publish_mode: "MANUAL_ASSISTED_QUEUE",
        auto_publish: false,
        proxy_enabled: false,
        fallback: true,
        reason,
    }))
}
