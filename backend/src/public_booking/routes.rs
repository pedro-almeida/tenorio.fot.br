/*
[PT-BR]: Rotas HTTP públicas e de webhook para configuração não sensível, bloqueio temporário, assinatura Autentique e sinal InfinitePay.
[EN-GB]: Public and webhook Axum HTTP routes for non-secret booking config, temporary holds, Autentique signature, and InfinitePay 50% deposit checkout.
[AI-CTX]:
@llm-context: Axum route handlers at backend/src/public_booking/routes.rs.
@llm-invariant: GET /api/booking/config exposes strictly non-secret booleans and public prices; action and webhook endpoints fail closed when their feature flags are false.
@llm-security: Reads raw request bytes on webhook endpoints so constant-time HMAC verification runs before JSON deserialization.
*/

use axum::body::Bytes;
use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::routing::{get, post};
use axum::{Json, Router};
use uuid::Uuid;

use crate::error::ApiError;
use crate::public_booking::models::{
    ActionIdempotencyRequest, CreateBookingHoldRequest, PublicBookingConfigResponse,
    PublicBookingStatusResponse, SlotAvailabilityQuery, SlotAvailabilityResponse,
    WebhookAckResponse,
};
use crate::routes::AppState;

pub const PUBLIC_BOOKING_CONFIG_PATH: &str = "/api/booking/config";

pub fn public_booking_routes() -> Router<AppState> {
    Router::new()
        .route(PUBLIC_BOOKING_CONFIG_PATH, get(get_booking_config))
        .route("/api/booking/availability", get(get_booking_availability))
        .route("/api/booking/holds", post(create_booking_hold))
        .route("/api/booking/holds/{booking_id}", get(get_booking_hold))
        .route(
            "/api/booking/holds/{booking_id}/contract",
            post(create_booking_contract),
        )
        .route(
            "/api/booking/holds/{booking_id}/checkout",
            post(create_booking_checkout),
        )
        .route("/api/booking/webhooks/autentique", post(autentique_webhook))
        .route(
            "/api/booking/webhooks/infinitepay",
            post(infinitepay_webhook),
        )
        .merge(
            crate::public_booking::webhook_test::webhook_test_routes_with_state(
                crate::public_booking::webhook_test::WebhookTestState::from_env(),
            ),
        )
}

fn extract_idempotency_header(headers: &HeaderMap) -> Option<&str> {
    headers
        .get("idempotency-key")
        .and_then(|v| v.to_str().ok())
        .map(str::trim)
        .filter(|s| !s.is_empty())
}

async fn get_booking_config(State(state): State<AppState>) -> Json<PublicBookingConfigResponse> {
    let resp = state
        .public_booking
        .get_public_config(state.catalog.as_ref())
        .await;
    Json(resp)
}

async fn get_booking_availability(
    State(state): State<AppState>,
    Query(query): Query<SlotAvailabilityQuery>,
) -> Result<Json<SlotAvailabilityResponse>, ApiError> {
    let resp = state
        .public_booking
        .check_slot_availability(query.slot_start_at, query.slot_end_at)
        .await?;
    Ok(Json(resp))
}

async fn create_booking_hold(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(req): Json<CreateBookingHoldRequest>,
) -> Result<(StatusCode, Json<PublicBookingStatusResponse>), ApiError> {
    let hdr_key = extract_idempotency_header(&headers);
    let (status, resp) = state
        .public_booking
        .create_hold(state.catalog.as_ref(), req, hdr_key)
        .await?;
    Ok((status, Json(resp)))
}

async fn get_booking_hold(
    State(state): State<AppState>,
    Path(booking_id): Path<Uuid>,
) -> Result<Json<PublicBookingStatusResponse>, ApiError> {
    let resp = state.public_booking.get_hold_status(booking_id).await?;
    Ok(Json(resp))
}

async fn create_booking_contract(
    State(state): State<AppState>,
    Path(booking_id): Path<Uuid>,
    headers: HeaderMap,
    body: Bytes,
) -> Result<Json<PublicBookingStatusResponse>, ApiError> {
    let parsed_body = parse_optional_action_body(&body)?;
    let idem = resolve_idempotency_key(
        extract_idempotency_header(&headers),
        parsed_body.idempotency_key.as_deref(),
    )?;
    let resp = state
        .public_booking
        .create_contract(booking_id, idem.as_deref())
        .await?;
    Ok(Json(resp))
}

async fn create_booking_checkout(
    State(state): State<AppState>,
    Path(booking_id): Path<Uuid>,
    headers: HeaderMap,
    body: Bytes,
) -> Result<Json<PublicBookingStatusResponse>, ApiError> {
    let parsed_body = parse_optional_action_body(&body)?;
    let idem = resolve_idempotency_key(
        extract_idempotency_header(&headers),
        parsed_body.idempotency_key.as_deref(),
    )?;
    let resp = state
        .public_booking
        .create_deposit_checkout(booking_id, idem.as_deref())
        .await?;
    Ok(Json(resp))
}

async fn autentique_webhook(
    State(state): State<AppState>,
    headers: HeaderMap,
    raw_body: Bytes,
) -> Result<Json<WebhookAckResponse>, ApiError> {
    let ack = state
        .public_booking
        .ingest_autentique_webhook(&headers, &raw_body)
        .await?;
    Ok(Json(ack))
}

async fn infinitepay_webhook(
    State(state): State<AppState>,
    raw_body: Bytes,
) -> Result<Json<WebhookAckResponse>, ApiError> {
    let ack = state
        .public_booking
        .ingest_infinitepay_webhook(&raw_body)
        .await?;
    Ok(Json(ack))
}

fn parse_optional_action_body(body: &[u8]) -> Result<ActionIdempotencyRequest, ApiError> {
    const MAX_ACTION_BODY_BYTES: usize = 4096;
    if body.len() > MAX_ACTION_BODY_BYTES {
        return Err(ApiError::BadRequest(
            "JSON action body exceeds maximum allowed size".to_string(),
        ));
    }
    if body.iter().all(|b| b.is_ascii_whitespace()) {
        return Ok(ActionIdempotencyRequest::default());
    }
    serde_json::from_slice(body)
        .map_err(|_| ApiError::BadRequest("invalid JSON action body".to_string()))
}

fn resolve_idempotency_key(
    header_key: Option<&str>,
    body_key: Option<&str>,
) -> Result<Option<String>, ApiError> {
    let h = header_key.map(str::trim).filter(|s| !s.is_empty());
    let b = body_key.map(str::trim).filter(|s| !s.is_empty());
    match (h, b) {
        (Some(hk), Some(bk)) if hk != bk => Err(ApiError::BadRequest(
            "Idempotency-Key header does not match body idempotency_key".to_string(),
        )),
        (Some(k), _) | (None, Some(k)) => Ok(Some(k.to_string())),
        (None, None) => Ok(None),
    }
}
