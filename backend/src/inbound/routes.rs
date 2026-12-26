/*
[PT-BR]: Rotas HTTP Axum da fila local de entrada (inbound) e prontidão de piloto Tenório.
[EN-GB]: Axum HTTP routes for Tenório local inbound lead capture, duplicate detection, operator queue, and pilot onboarding checklist.
[AI-CTX]:
@llm-context: Inbound HTTP routing layer at backend/src/inbound/routes.rs.
@llm-invariant: Mounted strictly behind operator session authentication + CSRF + RBAC; zero outbound email/WhatsApp sends, zero analytics trackers.
@llm-security: Accepts strictly typed synthetic lead payloads and returns sanitized JSON responses.
*/

use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::routing::{get, patch, post};
use axum::{Json, Router};
use uuid::Uuid;

use crate::error::ApiError;
use crate::inbound::models::{
    CheckDuplicateLeadRequest, CreateInboundLeadRequest, DuplicateCheckResponse, InboundLead,
    InboundQueueResponse, ListInboundLeadsQuery, TransitionLeadStatusRequest,
    UpdateLeadConsentRequest, UpdatePilotChecklistRequest,
};
use crate::routes::AppState;

pub fn inbound_routes() -> Router<AppState> {
    Router::new()
        .route("/api/v1/inbound/leads", post(create_lead).get(list_queue))
        .route(
            "/api/v1/inbound/leads/check-duplicate",
            post(check_duplicate),
        )
        .route("/api/v1/inbound/leads/{lead_id}", get(get_lead))
        .route(
            "/api/v1/inbound/leads/{lead_id}/status",
            patch(transition_status),
        )
        .route(
            "/api/v1/inbound/leads/{lead_id}/consent",
            patch(update_consent),
        )
        .route(
            "/api/v1/inbound/leads/{lead_id}/pilot-checklist",
            patch(update_pilot_checklist),
        )
}

async fn create_lead(
    State(state): State<AppState>,
    Json(req): Json<CreateInboundLeadRequest>,
) -> Result<(StatusCode, Json<InboundLead>), ApiError> {
    let lead = state.inbound.create_lead(req).await?;
    Ok((StatusCode::CREATED, Json(lead)))
}

async fn list_queue(
    State(state): State<AppState>,
    Query(query): Query<ListInboundLeadsQuery>,
) -> Result<Json<InboundQueueResponse>, ApiError> {
    let queue = state.inbound.list_queue(query).await?;
    Ok(Json(queue))
}

async fn get_lead(
    State(state): State<AppState>,
    Path(lead_id): Path<Uuid>,
) -> Result<Json<InboundLead>, ApiError> {
    let lead = state
        .inbound
        .get_lead(lead_id)
        .await?
        .ok_or_else(|| ApiError::NotFound(format!("inbound lead '{lead_id}' not found")))?;
    Ok(Json(lead))
}

async fn check_duplicate(
    State(state): State<AppState>,
    Json(req): Json<CheckDuplicateLeadRequest>,
) -> Result<Json<DuplicateCheckResponse>, ApiError> {
    let report = state.inbound.check_duplicate(req).await?;
    Ok(Json(report))
}

async fn transition_status(
    State(state): State<AppState>,
    Path(lead_id): Path<Uuid>,
    Json(req): Json<TransitionLeadStatusRequest>,
) -> Result<Json<InboundLead>, ApiError> {
    let lead = state.inbound.transition_status(lead_id, req).await?;
    Ok(Json(lead))
}

async fn update_consent(
    State(state): State<AppState>,
    Path(lead_id): Path<Uuid>,
    Json(req): Json<UpdateLeadConsentRequest>,
) -> Result<Json<InboundLead>, ApiError> {
    let lead = state.inbound.update_consent(lead_id, req).await?;
    Ok(Json(lead))
}

async fn update_pilot_checklist(
    State(state): State<AppState>,
    Path(lead_id): Path<Uuid>,
    Json(req): Json<UpdatePilotChecklistRequest>,
) -> Result<Json<InboundLead>, ApiError> {
    let lead = state.inbound.update_pilot_checklist(lead_id, req).await?;
    Ok(Json(lead))
}
