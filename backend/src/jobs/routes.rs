/*
[PT-BR]: Rotas HTTP Axum para registro, consulta, transição de estados, cancelamento, listagem e sugestões de IA desabilitadas por padrão no Svitanok.
[EN-GB]: Axum HTTP routes for Svitanok job registration, lookup, state transitions, cancellation, listing, and disabled-by-default AI suggestions.
[AI-CTX]:
@llm-context: Svitanok job HTTP routing at backend/src/jobs/routes.rs.
@llm-invariant: Validates linked Mistse reservations and Zorya galleries before writing; AI suggestions return 403 Forbidden unless AI_ASSIST_ENABLED=true.
@llm-security: Uses strictly typed JSON payloads and sanitized error responses.
*/

use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::routing::{get, post};
use axum::{Json, Router};
use uuid::Uuid;

use crate::ai::AiRequest;
use crate::error::ApiError;
use crate::jobs::models::{
    CreateJobRequest, JobAiSuggestionRequest, JobAiSuggestionResponse, JobState, ListJobsQuery,
    PhotographyJob, TransitionJobRequest,
};
use crate::jobs::store::normalize_optional_gallery_id;
use crate::routes::AppState;

pub fn job_routes() -> Router<AppState> {
    Router::new()
        .route("/api/v1/jobs", post(create_job).get(list_jobs))
        .route("/api/v1/jobs/{job_id}", get(get_job))
        .route("/api/v1/jobs/{job_id}/transition", post(transition_job))
        .route("/api/v1/jobs/{job_id}/cancel", post(cancel_job))
        .route("/api/v1/jobs/ai/suggestions", post(ai_suggestions))
}

async fn create_job(
    State(state): State<AppState>,
    Json(mut req): Json<CreateJobRequest>,
) -> Result<(StatusCode, Json<PhotographyJob>), ApiError> {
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
    Path(job_id): Path<Uuid>,
) -> Result<Json<PhotographyJob>, ApiError> {
    let job = state
        .jobs
        .get_job(job_id)
        .await?
        .ok_or_else(|| ApiError::NotFound(format!("job '{job_id}' not found")))?;
    Ok(Json(job))
}

async fn transition_job(
    State(state): State<AppState>,
    Path(job_id): Path<Uuid>,
    Json(mut req): Json<TransitionJobRequest>,
) -> Result<Json<PhotographyJob>, ApiError> {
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
    Path(job_id): Path<Uuid>,
) -> Result<Json<PhotographyJob>, ApiError> {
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
    Query(query): Query<ListJobsQuery>,
) -> Result<Json<Vec<PhotographyJob>>, ApiError> {
    let jobs = state.jobs.list_jobs(query).await?;
    Ok(Json(jobs))
}

async fn ai_suggestions(
    State(state): State<AppState>,
    Json(req): Json<JobAiSuggestionRequest>,
) -> Result<Json<JobAiSuggestionResponse>, ApiError> {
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
            "job={} state={} has_reservation={} has_gallery={}",
            job.job_code,
            job.state.as_str(),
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
