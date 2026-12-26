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
use chrono::{Datelike, Duration, NaiveTime};
use uuid::Uuid;

use crate::ai::AiRequest;
use crate::booking::models::{
    AvailabilityWindow, BookableResource, BookingAiSuggestionRequest, BookingAiSuggestionResponse,
    CreateAvailabilityWindowRequest, CreateReservationRequest, CreateResourceRequest,
    CreateTestHoldRequest, DaySlotsQuery, DaySlotsResponse, ListReservationsQuery,
    PublicBookableResource, PublicSlotView, Reservation, ReservationStatus, SlotAvailabilityStatus,
    TestHoldResponse, MISTSE_TEST_HOLD_HOLDER_ID,
};
use crate::booking::store::slots_overlap;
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

const DEFAULT_SLOT_MINUTES: i64 = 60;
const MIN_SLOT_MINUTES: i64 = 30;
const MAX_SLOT_MINUTES: i64 = 240;
const DEFAULT_PREVIEW_START_HOUR: u32 = 9;
const DEFAULT_PREVIEW_END_HOUR: u32 = 18;
const TEST_HOLD_CREATED_NOTICE_PTBR: &str =
    "Pré-reserva de teste criada (somente prévia: sem confirmação real, contrato, pagamento, agenda ou envio de mensagem).";
const TEST_HOLD_CANCELLED_NOTICE_PTBR: &str =
    "Pré-reserva de teste cancelada. O horário voltou a ficar livre.";

pub fn mistse_preview_routes() -> Router<AppState> {
    Router::new()
        .route("/api/mistse/resources", get(list_public_resources))
        .route("/api/mistse/slots", get(list_public_day_slots))
        .route("/api/mistse/test-holds", post(create_test_hold))
        .route(
            "/api/mistse/test-holds/{hold_id}/cancel",
            post(cancel_test_hold),
        )
}

async fn list_public_resources(
    State(state): State<AppState>,
) -> Result<Json<Vec<PublicBookableResource>>, ApiError> {
    let resources = state.booking.list_resources().await?;
    let active = resources
        .into_iter()
        .filter(|r| r.active)
        .map(|r| PublicBookableResource {
            resource_id: r.resource_id,
            name: r.name,
            resource_kind: r.resource_kind,
            description: r.description,
            capacity: r.capacity,
        })
        .collect();
    Ok(Json(active))
}

async fn list_public_day_slots(
    State(state): State<AppState>,
    Query(query): Query<DaySlotsQuery>,
) -> Result<Json<DaySlotsResponse>, ApiError> {
    let slot_minutes = query.slot_minutes.unwrap_or(DEFAULT_SLOT_MINUTES);
    if !(MIN_SLOT_MINUTES..=MAX_SLOT_MINUTES).contains(&slot_minutes) {
        return Err(ApiError::BadRequest(format!(
            "slot_minutes must be between {MIN_SLOT_MINUTES} and {MAX_SLOT_MINUTES}"
        )));
    }

    let resource = state
        .booking
        .get_resource(query.resource_id)
        .await?
        .ok_or_else(|| {
            ApiError::NotFound(format!(
                "booking resource '{}' not found",
                query.resource_id
            ))
        })?;
    if !resource.active {
        return Err(ApiError::NotFound(format!(
            "booking resource '{}' not found",
            query.resource_id
        )));
    }

    let windows = state
        .booking
        .list_availability_windows(query.resource_id)
        .await?;
    let weekday = query.date.weekday().number_from_monday() as u8;
    let ranges: Vec<(NaiveTime, NaiveTime)> = if windows.is_empty() {
        let start = NaiveTime::from_hms_opt(DEFAULT_PREVIEW_START_HOUR, 0, 0)
            .ok_or_else(|| ApiError::Internal("invalid default start time".to_string()))?;
        let end = NaiveTime::from_hms_opt(DEFAULT_PREVIEW_END_HOUR, 0, 0)
            .ok_or_else(|| ApiError::Internal("invalid default end time".to_string()))?;
        vec![(start, end)]
    } else {
        windows
            .into_iter()
            .filter(|w| w.weekday == weekday)
            .map(|w| (w.start_time, w.end_time))
            .collect()
    };

    let active_reservations = state
        .booking
        .list_reservations(ListReservationsQuery {
            resource_id: Some(query.resource_id),
            date: Some(query.date),
            from: None,
            to: None,
            include_cancelled: Some(false),
        })
        .await?;

    let step = Duration::minutes(slot_minutes);
    let mut slots = Vec::new();
    for (range_start, range_end) in ranges {
        let mut cursor = query.date.and_time(range_start).and_utc();
        let limit = query.date.and_time(range_end).and_utc();
        while cursor + step <= limit {
            let slot_end = cursor + step;
            let occupied = active_reservations
                .iter()
                .any(|r| slots_overlap(cursor, slot_end, r.start_at, r.end_at));
            slots.push(PublicSlotView {
                start_at: cursor,
                end_at: slot_end,
                status: if occupied {
                    SlotAvailabilityStatus::Occupied
                } else {
                    SlotAvailabilityStatus::Free
                },
            });
            cursor = slot_end;
        }
    }

    Ok(Json(DaySlotsResponse {
        resource_id: query.resource_id,
        date: query.date,
        slot_minutes,
        test_only: true,
        gates_off: true,
        slots,
    }))
}

async fn create_test_hold(
    State(state): State<AppState>,
    Json(req): Json<CreateTestHoldRequest>,
) -> Result<(StatusCode, Json<TestHoldResponse>), ApiError> {
    let created = state
        .booking
        .create_reservation(CreateReservationRequest {
            resource_id: req.resource_id,
            holder_id: MISTSE_TEST_HOLD_HOLDER_ID.to_string(),
            title: "Pré-reserva de teste (preview)".to_string(),
            notes: Some("test_only_hold_gates_off".to_string()),
            start_at: req.start_at,
            end_at: req.end_at,
        })
        .await?;

    Ok((
        StatusCode::CREATED,
        Json(TestHoldResponse {
            hold_id: created.reservation_id,
            resource_id: created.resource_id,
            start_at: created.start_at,
            end_at: created.end_at,
            status: created.status,
            test_only: true,
            real_booking_confirmed: false,
            gates_off: true,
            notice_ptbr: TEST_HOLD_CREATED_NOTICE_PTBR,
        }),
    ))
}

async fn cancel_test_hold(
    State(state): State<AppState>,
    Path(hold_id): Path<Uuid>,
) -> Result<Json<TestHoldResponse>, ApiError> {
    let existing = state
        .booking
        .get_reservation(hold_id)
        .await?
        .ok_or_else(|| ApiError::NotFound(format!("test hold '{hold_id}' not found")))?;
    if existing.holder_id != MISTSE_TEST_HOLD_HOLDER_ID {
        return Err(ApiError::Forbidden(
            "only preview test holds may be cancelled through this endpoint".to_string(),
        ));
    }
    let cancelled = state.booking.cancel_reservation(hold_id).await?;
    Ok(Json(TestHoldResponse {
        hold_id: cancelled.reservation_id,
        resource_id: cancelled.resource_id,
        start_at: cancelled.start_at,
        end_at: cancelled.end_at,
        status: ReservationStatus::Cancelled,
        test_only: true,
        real_booking_confirmed: false,
        gates_off: true,
        notice_ptbr: TEST_HOLD_CANCELLED_NOTICE_PTBR,
    }))
}
