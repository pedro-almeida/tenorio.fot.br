/*
[PT-BR]: Rotas HTTP Axum para recursos, janelas de disponibilidade, reservas, cancelamento, listagem e sugestões de IA desabilitadas por padrão no Mistse.
[EN-GB]: Axum HTTP routes for Mistse resources, availability windows, reservations, cancellation, listing, and disabled-by-default AI suggestions.
[AI-CTX]:
@llm-context: Mistse booking HTTP routing at backend/src/booking/routes.rs.
@llm-invariant: AI suggestions endpoint returns 403 Forbidden unless AI_ASSIST_ENABLED=true.
@llm-security: Uses strictly typed JSON payloads and sanitized error responses.
*/

use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::routing::{get, post};
use axum::{Json, Router};
use uuid::Uuid;

use crate::ai::AiRequest;
use crate::booking::models::{
    AvailabilityWindow, BookableResource, BookingAiSuggestionRequest, BookingAiSuggestionResponse,
    CreateAvailabilityWindowRequest, CreateReservationRequest, CreateResourceRequest,
    ListReservationsQuery, Reservation,
};
use crate::error::ApiError;
use crate::routes::AppState;

pub fn booking_routes() -> Router<AppState> {
    Router::new()
        .route(
            "/api/v1/booking/resources",
            post(create_resource).get(list_resources),
        )
        .route("/api/v1/booking/resources/{resource_id}", get(get_resource))
        .route(
            "/api/v1/booking/resources/{resource_id}/availability",
            post(add_availability_window).get(list_availability_windows),
        )
        .route(
            "/api/v1/booking/resources/{resource_id}/reservations",
            get(list_resource_reservations),
        )
        .route(
            "/api/v1/booking/reservations",
            post(create_reservation).get(list_reservations),
        )
        .route(
            "/api/v1/booking/reservations/{reservation_id}",
            get(get_reservation),
        )
        .route(
            "/api/v1/booking/reservations/{reservation_id}/cancel",
            post(cancel_reservation),
        )
        .route("/api/v1/booking/ai/suggestions", post(ai_suggestions))
}

async fn create_resource(
    State(state): State<AppState>,
    Json(req): Json<CreateResourceRequest>,
) -> Result<(StatusCode, Json<BookableResource>), ApiError> {
    let resource = state.booking.create_resource(req).await?;
    Ok((StatusCode::CREATED, Json(resource)))
}

async fn list_resources(
    State(state): State<AppState>,
) -> Result<Json<Vec<BookableResource>>, ApiError> {
    let resources = state.booking.list_resources().await?;
    Ok(Json(resources))
}

async fn get_resource(
    State(state): State<AppState>,
    Path(resource_id): Path<Uuid>,
) -> Result<Json<BookableResource>, ApiError> {
    let resource = state
        .booking
        .get_resource(resource_id)
        .await?
        .ok_or_else(|| ApiError::NotFound(format!("booking resource '{resource_id}' not found")))?;
    Ok(Json(resource))
}

async fn add_availability_window(
    State(state): State<AppState>,
    Path(resource_id): Path<Uuid>,
    Json(req): Json<CreateAvailabilityWindowRequest>,
) -> Result<(StatusCode, Json<AvailabilityWindow>), ApiError> {
    let window = state
        .booking
        .add_availability_window(resource_id, req)
        .await?;
    Ok((StatusCode::CREATED, Json(window)))
}

async fn list_availability_windows(
    State(state): State<AppState>,
    Path(resource_id): Path<Uuid>,
) -> Result<Json<Vec<AvailabilityWindow>>, ApiError> {
    let windows = state.booking.list_availability_windows(resource_id).await?;
    Ok(Json(windows))
}

async fn list_resource_reservations(
    State(state): State<AppState>,
    Path(resource_id): Path<Uuid>,
    Query(mut query): Query<ListReservationsQuery>,
) -> Result<Json<Vec<Reservation>>, ApiError> {
    let exists = state.booking.get_resource(resource_id).await?;
    if exists.is_none() {
        return Err(ApiError::NotFound(format!(
            "booking resource '{resource_id}' not found"
        )));
    }
    query.resource_id = Some(resource_id);
    let reservations = state.booking.list_reservations(query).await?;
    Ok(Json(reservations))
}

async fn create_reservation(
    State(state): State<AppState>,
    Json(req): Json<CreateReservationRequest>,
) -> Result<(StatusCode, Json<Reservation>), ApiError> {
    let reservation = state.booking.create_reservation(req).await?;
    Ok((StatusCode::CREATED, Json(reservation)))
}

async fn get_reservation(
    State(state): State<AppState>,
    Path(reservation_id): Path<Uuid>,
) -> Result<Json<Reservation>, ApiError> {
    let reservation = state
        .booking
        .get_reservation(reservation_id)
        .await?
        .ok_or_else(|| ApiError::NotFound(format!("reservation '{reservation_id}' not found")))?;
    Ok(Json(reservation))
}

async fn cancel_reservation(
    State(state): State<AppState>,
    Path(reservation_id): Path<Uuid>,
) -> Result<Json<Reservation>, ApiError> {
    let reservation = state.booking.cancel_reservation(reservation_id).await?;
    Ok(Json(reservation))
}

async fn list_reservations(
    State(state): State<AppState>,
    Query(query): Query<ListReservationsQuery>,
) -> Result<Json<Vec<Reservation>>, ApiError> {
    let reservations = state.booking.list_reservations(query).await?;
    Ok(Json(reservations))
}

async fn ai_suggestions(
    State(state): State<AppState>,
    Json(req): Json<BookingAiSuggestionRequest>,
) -> Result<Json<BookingAiSuggestionResponse>, ApiError> {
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

    let resource_context = if let Some(resource_id) = req.resource_id {
        let resource = state
            .booking
            .get_resource(resource_id)
            .await?
            .ok_or_else(|| {
                ApiError::NotFound(format!("booking resource '{resource_id}' not found"))
            })?;
        let active_count = state
            .booking
            .list_reservations(ListReservationsQuery {
                resource_id: Some(resource_id),
                date: req.date,
                from: None,
                to: None,
                include_cancelled: Some(false),
            })
            .await?
            .len();
        Some(format!(
            "resource={} kind={} active_reservations={}",
            resource.name,
            resource.resource_kind.as_str(),
            active_count
        ))
    } else {
        None
    };

    if resource_context.is_none() && goal.is_none() {
        return Err(ApiError::BadRequest(
            "provide at least one of 'resource_id' or 'goal'".to_string(),
        ));
    }

    let mut prompt = "Mistse booking scheduling suggestion:".to_string();
    if let Some(ctx) = resource_context {
        prompt.push(' ');
        prompt.push_str(&ctx);
    }
    if let Some(date) = req.date {
        prompt.push_str(&format!(" date={date}"));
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

    Ok(Json(BookingAiSuggestionResponse {
        provider: resp.provider,
        model: resp.model,
        suggestion: resp.output,
    }))
}
