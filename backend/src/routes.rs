/*
[PT-BR]: Rotas HTTP Axum para saúde, metadados de galeria, envio de seleção, retorno selections.json e assistente de IA plugável.
[EN-GB]: Axum HTTP routes for health check, gallery metadata, selection submission, selections.json output, and pluggable AI assist.
[AI-CTX]:
@llm-context: HTTP routing layer at backend/src/routes.rs.
@llm-invariant: Uses strictly typed JSON payloads and sanitized error responses.
@llm-workflow: Implements the minimal Zorya Photo gallery/selections.json API contract.
*/

use std::sync::Arc;

use axum::extract::{Path, Request, State};
use axum::http::{header, HeaderValue, Method, StatusCode};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde::Serialize;

use crate::ai::{AiProvider, AiRequest, AiResponse};
use crate::auth::middleware::{require_auth_and_rbac, LoginRateLimiter};
use crate::auth::models::AuthConfig;
use crate::auth::routes::{protected_auth_routes, public_auth_routes};
use crate::auth::store::AuthStore;
use crate::booking::routes::booking_routes;
use crate::booking::store::BookingStore;
use crate::error::ApiError;
use crate::finance::routes::finance_routes;
use crate::finance::store::FinanceStore;
use crate::jobs::routes::job_routes;
use crate::jobs::store::JobStore;
use crate::models::{
    GalleryMetadata, SelectionRecord, SelectionsDocument, SubmitSelectionRequest,
    UpsertGalleryRequest,
};
use crate::store::GalleryStore;
use crate::study::routes::study_routes;
use crate::study::store::StudyStore;

#[derive(Clone)]
pub struct AppState {
    pub store: Arc<dyn GalleryStore>,
    pub booking: Arc<dyn BookingStore>,
    pub finance: Arc<dyn FinanceStore>,
    pub jobs: Arc<dyn JobStore>,
    pub study: Arc<dyn StudyStore>,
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
    let public_routes = Router::new()
        .route("/health", get(health))
        .merge(public_auth_routes());

    let protected_routes = Router::new()
        .route("/api/v1/galleries", post(upsert_gallery))
        .route("/api/v1/galleries/{gallery_id}", get(get_gallery))
        .route(
            "/api/v1/galleries/{gallery_id}/selections.json",
            get(get_selections_json),
        )
        .route(
            "/api/v1/galleries/{gallery_id}/selections",
            post(submit_selection),
        )
        .route("/api/v1/ai/assist", post(ai_assist))
        .merge(protected_auth_routes())
        .merge(booking_routes())
        .merge(finance_routes())
        .merge(job_routes())
        .merge(study_routes())
        .route_layer(middleware::from_fn_with_state(
            state.clone(),
            require_auth_and_rbac,
        ));

    public_routes
        .merge(protected_routes)
        .with_state(state)
        .layer(middleware::from_fn(cors_layer))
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
        HeaderValue::from_static("content-type, x-requested-with"),
    );
}

async fn cors_layer(req: Request, next: Next) -> Response {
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
        return response;
    }

    let mut response = next.run(req).await;
    if let Some(origin_value) = allowed_origin {
        apply_cors_headers(response.headers_mut(), &origin_value);
    }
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

async fn get_gallery(
    State(state): State<AppState>,
    Path(gallery_id): Path<String>,
) -> Result<Json<GalleryMetadata>, ApiError> {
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
) -> Result<Json<SelectionsDocument>, ApiError> {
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
    Json(req): Json<SubmitSelectionRequest>,
) -> Result<(StatusCode, Json<SelectionRecord>), ApiError> {
    let saved = state.store.submit_selection(&gallery_id, req).await?;
    Ok((StatusCode::CREATED, Json(saved)))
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
