/*
[PT-BR]: Rotas HTTP Axum para saúde, metadados de galeria, envio de seleção, retorno selections.json e assistente de IA plugável.
[EN-GB]: Axum HTTP routes for health check, gallery metadata, selection submission, selections.json output, and pluggable AI assist.
[AI-CTX]:
@llm-context: HTTP routing layer at backend/src/routes.rs.
@llm-invariant: Uses strictly typed JSON payloads and sanitized error responses.
@llm-workflow: Implements the minimal Zorya Photo gallery/selections.json API contract.
*/

use std::sync::Arc;

use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::routing::{get, post};
use axum::{Json, Router};
use serde::Serialize;

use crate::ai::{AiProvider, AiRequest, AiResponse};
use crate::error::ApiError;
use crate::models::{
    GalleryMetadata, SelectionRecord, SelectionsDocument, SubmitSelectionRequest,
    UpsertGalleryRequest,
};
use crate::store::GalleryStore;

#[derive(Clone)]
pub struct AppState {
    pub store: Arc<dyn GalleryStore>,
    pub ai: Arc<dyn AiProvider>,
}

#[derive(Serialize)]
struct HealthResponse {
    status: &'static str,
}

pub fn build_router(state: AppState) -> Router {
    Router::new()
        .route("/health", get(health))
        .route("/api/v1/galleries", post(upsert_gallery))
        .route(
            "/api/v1/galleries/{gallery_id}/selections.json",
            get(get_selections_json),
        )
        .route(
            "/api/v1/galleries/{gallery_id}/selections",
            post(submit_selection),
        )
        .route("/api/v1/ai/assist", post(ai_assist))
        .with_state(state)
}

async fn health() -> Json<HealthResponse> {
    Json(HealthResponse { status: "ok" })
}

async fn upsert_gallery(
    State(state): State<AppState>,
    Json(req): Json<UpsertGalleryRequest>,
) -> Result<(StatusCode, Json<GalleryMetadata>), ApiError> {
    let saved = state.store.upsert_gallery(req).await?;
    Ok((StatusCode::CREATED, Json(saved)))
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
    let resp = state
        .ai
        .complete(req)
        .await
        .map_err(|e| ApiError::AiProvider(e.to_string()))?;
    Ok(Json(resp))
}
