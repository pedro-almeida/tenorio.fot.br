/*
[PT-BR]: Rotas HTTP Axum para notas, cartões, fila de revisão do dia, registro de revisões, busca e sugestões de IA desabilitadas por padrão no Svitlo.
[EN-GB]: Axum HTTP routes for Svitlo notes, cards, today's review queue, review recording, search, and disabled-by-default AI suggestions.
[AI-CTX]:
@llm-context: Svitlo study HTTP routing at backend/src/study/routes.rs.
@llm-invariant: AI suggestions endpoint returns 403 Forbidden unless AI_ASSIST_ENABLED=true.
@llm-security: Uses strictly typed JSON payloads and sanitized error responses.
*/

use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::routing::{get, post};
use axum::{Json, Router};
use chrono::{NaiveDate, Utc};
use serde::Deserialize;
use uuid::Uuid;

use crate::ai::AiRequest;
use crate::error::ApiError;
use crate::routes::AppState;
use crate::study::models::{
    CreateCardRequest, CreateNoteRequest, RecordReviewRequest, RecordReviewResponse,
    ReviewQueueResponse, SearchQuery, SearchResponse, StudyAiSuggestionRequest,
    StudyAiSuggestionResponse, StudyCard, StudyNote, StudyReview,
};
use crate::study::store::{normalize_limit, DEFAULT_QUEUE_LIMIT, MAX_LIMIT};

#[derive(Deserialize)]
struct CardListQuery {
    #[serde(default)]
    note_id: Option<Uuid>,
}

#[derive(Deserialize)]
struct QueueQuery {
    #[serde(default)]
    date: Option<NaiveDate>,
    #[serde(default)]
    limit: Option<usize>,
}

pub fn study_routes() -> Router<AppState> {
    Router::new()
        .route("/api/v1/study/notes", post(create_note).get(list_notes))
        .route("/api/v1/study/notes/{note_id}", get(get_note))
        .route("/api/v1/study/cards", post(create_card).get(list_cards))
        .route("/api/v1/study/cards/{card_id}", get(get_card))
        .route("/api/v1/study/queue", get(get_review_queue))
        .route(
            "/api/v1/study/cards/{card_id}/reviews",
            post(record_review).get(list_card_reviews),
        )
        .route("/api/v1/study/search", get(search))
        .route("/api/v1/study/ai/suggestions", post(ai_suggestions))
}

async fn create_note(
    State(state): State<AppState>,
    Json(req): Json<CreateNoteRequest>,
) -> Result<(StatusCode, Json<StudyNote>), ApiError> {
    let note = state.study.create_note(req).await?;
    Ok((StatusCode::CREATED, Json(note)))
}

async fn list_notes(State(state): State<AppState>) -> Result<Json<Vec<StudyNote>>, ApiError> {
    let notes = state.study.list_notes().await?;
    Ok(Json(notes))
}

async fn get_note(
    State(state): State<AppState>,
    Path(note_id): Path<Uuid>,
) -> Result<Json<StudyNote>, ApiError> {
    let note = state
        .study
        .get_note(note_id)
        .await?
        .ok_or_else(|| ApiError::NotFound(format!("study note '{note_id}' not found")))?;
    Ok(Json(note))
}

async fn create_card(
    State(state): State<AppState>,
    Json(req): Json<CreateCardRequest>,
) -> Result<(StatusCode, Json<StudyCard>), ApiError> {
    let card = state.study.create_card(req).await?;
    Ok((StatusCode::CREATED, Json(card)))
}

async fn list_cards(
    State(state): State<AppState>,
    Query(query): Query<CardListQuery>,
) -> Result<Json<Vec<StudyCard>>, ApiError> {
    let cards = state.study.list_cards(query.note_id).await?;
    Ok(Json(cards))
}

async fn get_card(
    State(state): State<AppState>,
    Path(card_id): Path<Uuid>,
) -> Result<Json<StudyCard>, ApiError> {
    let card = state
        .study
        .get_card(card_id)
        .await?
        .ok_or_else(|| ApiError::NotFound(format!("study card '{card_id}' not found")))?;
    Ok(Json(card))
}

async fn get_review_queue(
    State(state): State<AppState>,
    Query(query): Query<QueueQuery>,
) -> Result<Json<ReviewQueueResponse>, ApiError> {
    let as_of = query.date.unwrap_or_else(|| Utc::now().date_naive());
    let limit = normalize_limit(query.limit, DEFAULT_QUEUE_LIMIT, MAX_LIMIT);
    let queue = state.study.get_review_queue(as_of, limit).await?;
    Ok(Json(queue))
}

async fn record_review(
    State(state): State<AppState>,
    Path(card_id): Path<Uuid>,
    Json(req): Json<RecordReviewRequest>,
) -> Result<(StatusCode, Json<RecordReviewResponse>), ApiError> {
    let recorded = state.study.record_review(card_id, req).await?;
    Ok((StatusCode::CREATED, Json(recorded)))
}

async fn list_card_reviews(
    State(state): State<AppState>,
    Path(card_id): Path<Uuid>,
) -> Result<Json<Vec<StudyReview>>, ApiError> {
    let reviews = state.study.list_card_reviews(card_id).await?;
    Ok(Json(reviews))
}

async fn search(
    State(state): State<AppState>,
    Query(query): Query<SearchQuery>,
) -> Result<Json<SearchResponse>, ApiError> {
    let results = state.study.search(query).await?;
    Ok(Json(results))
}

async fn ai_suggestions(
    State(state): State<AppState>,
    Json(req): Json<StudyAiSuggestionRequest>,
) -> Result<Json<StudyAiSuggestionResponse>, ApiError> {
    if !state.ai_enabled {
        return Err(ApiError::Forbidden(
            "AI suggestions are disabled by default; set AI_ASSIST_ENABLED=true to enable"
                .to_string(),
        ));
    }

    let topic = req
        .topic
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);

    let note_context = if let Some(note_id) = req.note_id {
        let note = state
            .study
            .get_note(note_id)
            .await?
            .ok_or_else(|| ApiError::NotFound(format!("study note '{note_id}' not found")))?;
        Some(format!("note_title={} note_body={}", note.title, note.body))
    } else {
        None
    };

    if note_context.is_none() && topic.is_none() {
        return Err(ApiError::BadRequest(
            "provide at least one of 'note_id' or 'topic'".to_string(),
        ));
    }

    let max_cards = req.max_cards.unwrap_or(3).clamp(1, 10);
    let mut prompt = format!("Svitlo study card suggestion (max_cards={max_cards}):");
    if let Some(ctx) = note_context {
        prompt.push(' ');
        prompt.push_str(&ctx);
    }
    if let Some(t) = topic {
        prompt.push_str(&format!(" topic={t}"));
    }

    let resp = state
        .ai
        .complete(AiRequest {
            prompt,
            max_tokens: Some(256),
        })
        .await
        .map_err(|e| ApiError::AiProvider(e.to_string()))?;

    Ok(Json(StudyAiSuggestionResponse {
        provider: resp.provider,
        model: resp.model,
        suggestion: resp.output,
    }))
}
