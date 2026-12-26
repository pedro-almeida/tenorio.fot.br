/*
[PT-BR]: Rotas HTTP Axum para o Svitlo (Acervo, Diálogo com citações verificáveis, Bancada com notas, flashcards, quiz e áudio de estudo, IA desligada por padrão e rotas isoladas /api/svitlo/... sob Mriya2).
[EN-GB]: Axum HTTP routes for Svitlo (Acervo, Diálogo with verifiable citations, Bancada with notes, flashcards, quiz, and study-audio jobs, AI OFF by default, and isolated /api/svitlo/... Mriya2 routes).
[AI-CTX]:
@llm-context: Svitlo study HTTP routing at backend/src/study/routes.rs.
@llm-invariant: AI provider adapter is OFF by default (returns 403); explicit per-source consent is mandatory before any AI/cloud use; /api/svitlo/... uses isolated svitlo_session cookie with Argon2id and zero SSO.
@llm-security: Enforces CSRF X-Requested-With on writes, rate-limited Argon2id login, RBAC, and zero personal data.
*/

use std::collections::HashMap;
use std::sync::Arc;

use axum::extract::{Extension, Path, Query, State};
use axum::http::{header, HeaderMap, HeaderValue, Method, StatusCode};
use axum::routing::{get, post};
use axum::{Json, Router};
use chrono::{DateTime, Duration, NaiveDate, Utc};
use serde::{Deserialize, Serialize};
use tokio::sync::RwLock;
use uuid::Uuid;

use crate::ai::local_noop::LocalDeterministicProvider;
use crate::ai::{AiProvider, AiRequest};
use crate::auth::middleware::{authorize_study_role, LoginRateLimiter, CSRF_HEADER_NAME};
use crate::auth::models::{AuthenticatedSession, Role};
use crate::auth::password::{
    generate_session_token, hash_password, hash_session_token, verify_password,
};
use crate::error::ApiError;
use crate::routes::AppState;
use crate::study::grounding::{
    build_local_dialog_turn, format_citation_locator, select_grounded_citations,
};
use crate::study::models::{
    CreateAudioJobRequest, CreateCardRequest, CreateDialogTurnRequest, CreateNoteRequest,
    CreateNotebookRequest, CreateQuizRequest, CreateSourceRequest, DialogMode,
    LocalSynthesisRequest, RecordReviewRequest, RecordReviewResponse, ReviewQueueResponse,
    SearchQuery, SearchResponse, StudyAiSuggestionRequest, StudyAiSuggestionResponse,
    StudyAudioJob, StudyCard, StudyConsentScope, StudyConsentStatus, StudyDialogTurn, StudyNote,
    StudyNotebook, StudyQuiz, StudyReview, StudySource, StudySourceConsentScope, StudySourceKind,
    StudySourceMetadata, StudySourceOrigin, StudySourceWithChunks, StudySynthesisSnapshot,
    SubmitQuizRequest, SubmitQuizResponse, UpdateAudioJobStatusRequest,
    UpdateNotebookConsentRequest, UpdateSourceConsentRequest,
};
use crate::study::store::{
    normalize_limit, InMemoryStudyStore, StudyStore, DEFAULT_QUEUE_LIMIT, MAX_LIMIT,
};

pub const SVITLO_SESSION_COOKIE_NAME: &str = "svitlo_session";
const SVITLO_NOTICE_PTBR: &str =
    "Svitlo isolado (Mriya2): dados sintéticos, provedor de IA externa DESLIGADO por padrão e consentimento explícito por fonte obrigatório.";
const DUMMY_ARGON2ID_HASH: &str = "$argon2id$v=19$m=19456,t=2,p=1$YWFhYWFhYWFhYWFhYWFhYQ$AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA";

#[derive(Deserialize)]
struct NoteListQuery {
    #[serde(default)]
    notebook_id: Option<Uuid>,
}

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
        .route(
            "/api/v1/study/notebooks",
            post(create_notebook).get(list_notebooks),
        )
        .route("/api/v1/study/notebooks/{notebook_id}", get(get_notebook))
        .route(
            "/api/v1/study/notebooks/{notebook_id}/consent",
            post(update_notebook_consent),
        )
        .route(
            "/api/v1/study/notebooks/{notebook_id}/synthesize",
            post(synthesize_notebook),
        )
        .route(
            "/api/v1/study/notebooks/{notebook_id}/syntheses",
            get(list_notebook_syntheses),
        )
        .route(
            "/api/v1/study/notebooks/{notebook_id}/sources",
            post(create_source).get(list_sources),
        )
        .route("/api/v1/study/sources/{source_id}", get(get_source))
        .route(
            "/api/v1/study/sources/{source_id}/consent",
            post(update_source_consent),
        )
        .route(
            "/api/v1/study/notebooks/{notebook_id}/dialog",
            post(create_dialog_turn).get(list_dialog_turns),
        )
        .route(
            "/api/v1/study/notebooks/{notebook_id}/quizzes",
            post(create_quiz).get(list_quizzes),
        )
        .route("/api/v1/study/quizzes/{quiz_id}/submit", post(submit_quiz))
        .route(
            "/api/v1/study/notebooks/{notebook_id}/audio-jobs",
            post(create_audio_job).get(list_audio_jobs),
        )
        .route(
            "/api/v1/study/audio-jobs/{audio_job_id}/status",
            post(update_audio_job_status),
        )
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

async fn execute_dialog_turn(
    study: &dyn StudyStore,
    ai: &dyn AiProvider,
    ai_enabled: bool,
    notebook_id: Uuid,
    req: CreateDialogTurnRequest,
) -> Result<StudyDialogTurn, ApiError> {
    let question = req.question.trim();
    if question.is_empty() {
        return Err(ApiError::BadRequest(
            "dialog question must not be empty".to_string(),
        ));
    }

    if req.use_ai_cloud {
        if !ai_enabled {
            return Err(ApiError::Forbidden(
                "AI provider adapter is OFF by default; set AI_ASSIST_ENABLED=true and grant explicit per-source consent to use AI/cloud"
                    .to_string(),
            ));
        }
        let (sources, chunks) = study
            .prepare_dialog_context(notebook_id, &req.source_ids, true)
            .await?;
        let citations = select_grounded_citations(question, &sources, &chunks, req.max_citations);
        let mut prompt = format!("Svitlo grounded dialog question: {question}\nCitations:\n");
        for (idx, c) in citations.iter().enumerate() {
            prompt.push_str(&format!(
                "[{}] {} ({}, hash={}): {}\n",
                idx + 1,
                c.source_title,
                format_citation_locator(c),
                c.content_hash,
                c.excerpt
            ));
        }
        let resp = ai
            .complete(AiRequest {
                prompt,
                max_tokens: Some(320),
            })
            .await
            .map_err(|e| ApiError::AiProvider(e.to_string()))?;
        let turn = StudyDialogTurn {
            turn_id: Uuid::new_v4(),
            notebook_id,
            question: question.to_string(),
            answer: resp.output,
            citations,
            mode: DialogMode::AiCloudAssisted,
            uses_external_ai: true,
            engine: format!("{}:{}", resp.provider, resp.model),
            created_at: Utc::now(),
        };
        return study.save_dialog_turn(turn).await;
    }

    let (sources, chunks) = study
        .prepare_dialog_context(notebook_id, &req.source_ids, false)
        .await?;
    let turn =
        build_local_dialog_turn(notebook_id, question, &sources, &chunks, req.max_citations)?;
    study.save_dialog_turn(turn).await
}

async fn create_notebook(
    State(state): State<AppState>,
    Extension(session): Extension<AuthenticatedSession>,
    Json(req): Json<CreateNotebookRequest>,
) -> Result<(StatusCode, Json<StudyNotebook>), ApiError> {
    let notebook = state
        .study
        .create_notebook(req, Some(session.user.user_id))
        .await?;
    Ok((StatusCode::CREATED, Json(notebook)))
}

async fn list_notebooks(
    State(state): State<AppState>,
) -> Result<Json<Vec<StudyNotebook>>, ApiError> {
    let notebooks = state.study.list_notebooks().await?;
    Ok(Json(notebooks))
}

async fn get_notebook(
    State(state): State<AppState>,
    Path(notebook_id): Path<Uuid>,
) -> Result<Json<StudyNotebook>, ApiError> {
    let notebook = state
        .study
        .get_notebook(notebook_id)
        .await?
        .ok_or_else(|| ApiError::NotFound(format!("study notebook '{notebook_id}' not found")))?;
    Ok(Json(notebook))
}

async fn update_notebook_consent(
    State(state): State<AppState>,
    Path(notebook_id): Path<Uuid>,
    Json(req): Json<UpdateNotebookConsentRequest>,
) -> Result<Json<StudyNotebook>, ApiError> {
    let updated = state
        .study
        .update_notebook_consent(notebook_id, req)
        .await?;
    Ok(Json(updated))
}

async fn synthesize_notebook(
    State(state): State<AppState>,
    Path(notebook_id): Path<Uuid>,
    Json(req): Json<LocalSynthesisRequest>,
) -> Result<(StatusCode, Json<StudySynthesisSnapshot>), ApiError> {
    let snapshot = state.study.synthesize_notebook(notebook_id, req).await?;
    Ok((StatusCode::CREATED, Json(snapshot)))
}

async fn list_notebook_syntheses(
    State(state): State<AppState>,
    Path(notebook_id): Path<Uuid>,
) -> Result<Json<Vec<StudySynthesisSnapshot>>, ApiError> {
    let syntheses = state.study.list_notebook_syntheses(notebook_id).await?;
    Ok(Json(syntheses))
}

async fn create_source(
    State(state): State<AppState>,
    Path(notebook_id): Path<Uuid>,
    Json(req): Json<CreateSourceRequest>,
) -> Result<(StatusCode, Json<StudySourceWithChunks>), ApiError> {
    let created = state.study.create_source(notebook_id, req).await?;
    Ok((StatusCode::CREATED, Json(created)))
}

async fn list_sources(
    State(state): State<AppState>,
    Path(notebook_id): Path<Uuid>,
) -> Result<Json<Vec<StudySource>>, ApiError> {
    let sources = state.study.list_sources(notebook_id).await?;
    Ok(Json(sources))
}

async fn get_source(
    State(state): State<AppState>,
    Path(source_id): Path<Uuid>,
) -> Result<Json<StudySourceWithChunks>, ApiError> {
    let found = state
        .study
        .get_source_with_chunks(source_id)
        .await?
        .ok_or_else(|| ApiError::NotFound(format!("study source '{source_id}' not found")))?;
    Ok(Json(found))
}

async fn update_source_consent(
    State(state): State<AppState>,
    Path(source_id): Path<Uuid>,
    Json(req): Json<UpdateSourceConsentRequest>,
) -> Result<Json<StudySource>, ApiError> {
    let updated = state.study.update_source_consent(source_id, req).await?;
    Ok(Json(updated))
}

async fn create_dialog_turn(
    State(state): State<AppState>,
    Path(notebook_id): Path<Uuid>,
    Json(req): Json<CreateDialogTurnRequest>,
) -> Result<(StatusCode, Json<StudyDialogTurn>), ApiError> {
    let turn = execute_dialog_turn(
        state.study.as_ref(),
        state.ai.as_ref(),
        state.ai_enabled,
        notebook_id,
        req,
    )
    .await?;
    Ok((StatusCode::CREATED, Json(turn)))
}

async fn list_dialog_turns(
    State(state): State<AppState>,
    Path(notebook_id): Path<Uuid>,
) -> Result<Json<Vec<StudyDialogTurn>>, ApiError> {
    let turns = state.study.list_dialog_turns(notebook_id).await?;
    Ok(Json(turns))
}

async fn create_quiz(
    State(state): State<AppState>,
    Path(notebook_id): Path<Uuid>,
    Json(req): Json<CreateQuizRequest>,
) -> Result<(StatusCode, Json<StudyQuiz>), ApiError> {
    let quiz = state.study.create_quiz(notebook_id, req).await?;
    Ok((StatusCode::CREATED, Json(quiz)))
}

async fn list_quizzes(
    State(state): State<AppState>,
    Path(notebook_id): Path<Uuid>,
) -> Result<Json<Vec<StudyQuiz>>, ApiError> {
    let quizzes = state.study.list_quizzes(notebook_id).await?;
    Ok(Json(quizzes))
}

async fn submit_quiz(
    State(state): State<AppState>,
    Path(quiz_id): Path<Uuid>,
    Json(req): Json<SubmitQuizRequest>,
) -> Result<Json<SubmitQuizResponse>, ApiError> {
    let graded = state.study.submit_quiz(quiz_id, req).await?;
    Ok(Json(graded))
}

async fn create_audio_job(
    State(state): State<AppState>,
    Path(notebook_id): Path<Uuid>,
    Json(req): Json<CreateAudioJobRequest>,
) -> Result<(StatusCode, Json<StudyAudioJob>), ApiError> {
    let job = state.study.create_audio_job(notebook_id, req).await?;
    Ok((StatusCode::CREATED, Json(job)))
}

async fn list_audio_jobs(
    State(state): State<AppState>,
    Path(notebook_id): Path<Uuid>,
) -> Result<Json<Vec<StudyAudioJob>>, ApiError> {
    let jobs = state.study.list_audio_jobs(notebook_id).await?;
    Ok(Json(jobs))
}

async fn update_audio_job_status(
    State(state): State<AppState>,
    Path(audio_job_id): Path<Uuid>,
    Json(req): Json<UpdateAudioJobStatusRequest>,
) -> Result<Json<StudyAudioJob>, ApiError> {
    let updated = state
        .study
        .update_audio_job_status(audio_job_id, req)
        .await?;
    Ok(Json(updated))
}

async fn create_note(
    State(state): State<AppState>,
    Json(req): Json<CreateNoteRequest>,
) -> Result<(StatusCode, Json<StudyNote>), ApiError> {
    let note = state.study.create_note(req).await?;
    Ok((StatusCode::CREATED, Json(note)))
}

async fn list_notes(
    State(state): State<AppState>,
    Query(query): Query<NoteListQuery>,
) -> Result<Json<Vec<StudyNote>>, ApiError> {
    let notes = state.study.list_notes(query.notebook_id).await?;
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

    let source_context = if let Some(source_id) = req.source_id {
        let found = state
            .study
            .get_source_with_chunks(source_id)
            .await?
            .ok_or_else(|| ApiError::NotFound(format!("study source '{source_id}' not found")))?;
        if let Some(reason) = found.source.consent.ai_cloud_block_reason() {
            return Err(ApiError::Forbidden(reason.to_string()));
        }
        Some(format!(
            "source_title={} source_ref={}",
            found.source.title, found.source.reference
        ))
    } else {
        None
    };

    let note_context = if let Some(note_id) = req.note_id {
        let note = state
            .study
            .get_note(note_id)
            .await?
            .ok_or_else(|| ApiError::NotFound(format!("study note '{note_id}' not found")))?;
        if let Some(nb_id) = note.notebook_id {
            if let Some(notebook) = state.study.get_notebook(nb_id).await? {
                if matches!(
                    notebook.consent.status,
                    StudyConsentStatus::Revoked | StudyConsentStatus::PendingVerification
                ) {
                    return Err(ApiError::Forbidden(
                        "notebook consent does not allow AI suggestions for this note".to_string(),
                    ));
                }
            }
        }
        Some(format!("note_title={} note_body={}", note.title, note.body))
    } else {
        None
    };

    if source_context.is_none() && note_context.is_none() && topic.is_none() {
        return Err(ApiError::BadRequest(
            "provide at least one of 'source_id', 'note_id', or 'topic'".to_string(),
        ));
    }

    let max_cards = req.max_cards.unwrap_or(3).clamp(1, 10);
    let mut prompt = format!("Svitlo study card suggestion (max_cards={max_cards}):");
    if let Some(ctx) = source_context {
        prompt.push(' ');
        prompt.push_str(&ctx);
    }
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

// ============================================================================
// Isolated Mriya2 Svitlo routes (/api/svitlo/*) — dedicated cookie, Argon2id,
// zero SSO, zero shared tenorio_session, AI provider OFF by default.
// ============================================================================

#[derive(Debug, Clone)]
pub struct SvitloOperatorAccount {
    pub operator_id: Uuid,
    pub username: String,
    pub password_hash: String,
    pub role: Role,
    pub active: bool,
}

#[derive(Debug, Clone)]
struct SvitloSessionRecord {
    session_id: Uuid,
    operator_id: Uuid,
    expires_at: DateTime<Utc>,
    revoked_at: Option<DateTime<Utc>>,
}

#[derive(Clone)]
struct SvitloIsolatedState {
    study: Arc<dyn StudyStore>,
    ai: Arc<dyn AiProvider>,
    ai_enabled: bool,
    operators: Arc<RwLock<HashMap<String, SvitloOperatorAccount>>>,
    sessions: Arc<RwLock<HashMap<String, SvitloSessionRecord>>>,
    limiter: LoginRateLimiter,
    seeded: Arc<RwLock<bool>>,
    cookie_secure: bool,
}

impl SvitloIsolatedState {
    fn new(
        accounts: Vec<SvitloOperatorAccount>,
        cookie_secure: bool,
        ai_enabled: bool,
        ai: Arc<dyn AiProvider>,
    ) -> Self {
        let mut map = HashMap::new();
        for acc in accounts {
            map.insert(acc.username.to_ascii_lowercase(), acc);
        }
        Self {
            study: Arc::new(InMemoryStudyStore::new()),
            ai,
            ai_enabled,
            operators: Arc::new(RwLock::new(map)),
            sessions: Arc::new(RwLock::new(HashMap::new())),
            limiter: LoginRateLimiter::new(),
            seeded: Arc::new(RwLock::new(false)),
            cookie_secure,
        }
    }

    async fn ensure_seeded(&self) -> Result<(), ApiError> {
        let mut seeded = self.seeded.write().await;
        if *seeded {
            return Ok(());
        }
        let nb = self
            .study
            .create_notebook(
                CreateNotebookRequest {
                    title: "Svitlo · Caderno Sintético de Arquitetura Rust + PostgreSQL".to_string(),
                    description: "Caderno sintético de demonstração para Acervo, Diálogo e Bancada sem dados pessoais.".to_string(),
                    source: StudySourceMetadata {
                        origin: StudySourceOrigin::AuthorOriginal,
                        reference: "synthetic://svitlo/rust-pg-01".to_string(),
                        license: Some("CC0-1.0".to_string()),
                    },
                    consent_status: StudyConsentStatus::SelfAuthored,
                    consent_scope: StudyConsentScope::LocalSynthesisAllowed,
                    contains_personal_data: false,
                    tags: vec!["rust".to_string(), "postgres".to_string(), "mriya2".to_string()],
                },
                None,
            )
            .await?;

        let _ = self
            .study
            .create_source(
                nb.notebook_id,
                CreateSourceRequest {
                    title: "Manual Sintético de Propriedade e Sessões Isoladas".to_string(),
                    source_kind: StudySourceKind::PdfExtract,
                    origin: StudySourceOrigin::AuthorOriginal,
                    reference: "synthetic://svitlo/manual-rust-mriya2".to_string(),
                    license: Some("CC0-1.0".to_string()),
                    content: "[p.1] Em Rust, o modelo de ownership garante segurança de memória em tempo de compilação sem coletor de lixo.\n\n[p.2] Na arquitetura Mriya2, cada sistema mantém sua própria sessão HttpOnly e senhas com Argon2id, sem SSO compartilhado.".to_string(),
                    consent_status: StudyConsentStatus::SelfAuthored,
                    consent_scope: StudySourceConsentScope::LocalSynthesisAllowed,
                    ai_cloud_consent_explicit: false,
                    contains_personal_data: false,
                },
            )
            .await?;

        let _ = self
            .study
            .create_source(
                nb.notebook_id,
                CreateSourceRequest {
                    title: "Transcrição Sintética de Revisão Espaçada e MVCC".to_string(),
                    source_kind: StudySourceKind::AudioTranscript,
                    origin: StudySourceOrigin::PublicDomain,
                    reference: "synthetic://svitlo/audio-fsrs-mvcc".to_string(),
                    license: Some("CC0-1.0".to_string()),
                    content: "[00:15] A revisão espaçada expande intervalos após acertos consecutivos e reinicia o intervalo para um dia quando ocorre lapso.\n[01:05] O PostgreSQL usa MVCC para permitir leituras concorrentes consistentes sem bloquear gravações.".to_string(),
                    consent_status: StudyConsentStatus::ExplicitConsentRecorded,
                    consent_scope: StudySourceConsentScope::LocalSynthesisAllowed,
                    ai_cloud_consent_explicit: false,
                    contains_personal_data: false,
                },
            )
            .await?;

        let note = self
            .study
            .create_note(CreateNoteRequest {
                title: "Isolamento de Sessões e Consentimento".to_string(),
                body: "Nenhuma fonte sai do Svitlo para IA externa sem consentimento explícito registrado e sem ativação deliberada do provedor.".to_string(),
                tags: vec!["consentimento".to_string(), "mriya2".to_string()],
                notebook_id: Some(nb.notebook_id),
                source_reference: Some("synthetic://svitlo/manual-rust-mriya2#p2".to_string()),
            })
            .await?;

        let today = Utc::now().date_naive();
        let _ = self
            .study
            .create_card(CreateCardRequest {
                note_id: Some(note.note_id),
                front: "Qual é o estado padrão do provedor de IA externa no Svitlo?".to_string(),
                back: "DESLIGADO por padrão (AI_ASSIST_ENABLED=false), exigindo também consentimento explícito por fonte.".to_string(),
                tags: vec!["consentimento".to_string(), "svitlo".to_string()],
                due_on: Some(today),
            })
            .await?;

        *seeded = true;
        Ok(())
    }
}

#[derive(Deserialize)]
struct SvitloLoginRequest {
    username: String,
    password: String,
}

#[derive(Serialize)]
struct SvitloOperatorPublic {
    operator_id: Uuid,
    username: String,
    role: Role,
    scope: &'static str,
}

#[derive(Serialize)]
struct SvitloAuthResponse {
    operator: SvitloOperatorPublic,
    isolated_session: bool,
    cookie_name: &'static str,
    ai_provider_enabled: bool,
    notice_ptbr: &'static str,
}

#[derive(Serialize)]
struct SvitloLogoutResponse {
    logged_out: bool,
    cookie_name: &'static str,
}

fn svitlo_headers() -> HeaderMap {
    let mut headers = HeaderMap::new();
    headers.insert(
        header::CACHE_CONTROL,
        HeaderValue::from_static("no-store, private"),
    );
    headers.insert(
        header::HeaderName::from_static("x-svitlo-scope"),
        HeaderValue::from_static("isolated-study"),
    );
    headers
}

fn extract_svitlo_cookie(headers: &HeaderMap) -> Option<String> {
    let cookie_header = headers.get(header::COOKIE)?.to_str().ok()?;
    for part in cookie_header.split(';') {
        let trimmed = part.trim();
        if let Some((name, value)) = trimmed.split_once('=') {
            if name.trim() == SVITLO_SESSION_COOKIE_NAME {
                let token = value.trim();
                if !token.is_empty() {
                    return Some(token.to_string());
                }
            }
        }
    }
    None
}

fn build_svitlo_cookie(token: &str, max_age_secs: i64, secure: bool) -> HeaderValue {
    let secure_attr = if secure { "; Secure" } else { "" };
    let value = format!(
        "{SVITLO_SESSION_COOKIE_NAME}={token}; HttpOnly; SameSite=Lax; Path=/api/svitlo; Max-Age={max_age_secs}{secure_attr}"
    );
    HeaderValue::from_str(&value).unwrap_or_else(|_| {
        HeaderValue::from_static("svitlo_session=; HttpOnly; Path=/api/svitlo; Max-Age=0")
    })
}

fn require_svitlo_csrf(headers: &HeaderMap) -> Result<(), ApiError> {
    let has_csrf = headers
        .get(CSRF_HEADER_NAME)
        .and_then(|v| v.to_str().ok())
        .map(|v| !v.trim().is_empty())
        .unwrap_or(false);
    if !has_csrf {
        return Err(ApiError::Forbidden(
            "missing required X-Requested-With header".to_string(),
        ));
    }
    Ok(())
}

async fn authenticate_svitlo_request(
    state: &SvitloIsolatedState,
    headers: &HeaderMap,
    method: &Method,
) -> Result<(SvitloOperatorAccount, String), ApiError> {
    let raw_token = extract_svitlo_cookie(headers)
        .ok_or_else(|| ApiError::Unauthorized("svitlo authentication required".to_string()))?;
    let token_hash = hash_session_token(&raw_token);
    let now = Utc::now();

    let operator_id = {
        let sessions = state.sessions.read().await;
        let rec = sessions
            .get(&token_hash)
            .ok_or_else(|| ApiError::Unauthorized("svitlo authentication required".to_string()))?;
        if rec.revoked_at.is_some() || rec.expires_at <= now {
            return Err(ApiError::Unauthorized(
                "svitlo authentication required".to_string(),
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
            .ok_or_else(|| ApiError::Unauthorized("svitlo authentication required".to_string()))?
    };

    if !matches!(*method, Method::GET | Method::HEAD | Method::OPTIONS) {
        require_svitlo_csrf(headers)?;
    }
    authorize_study_role(operator.role, method)?;
    Ok((operator, token_hash))
}

fn default_svitlo_operators() -> Vec<SvitloOperatorAccount> {
    let ops_password = std::env::var("SVITLO_OPS_PASSWORD")
        .ok()
        .filter(|s| s.trim().len() >= 12)
        .unwrap_or_else(|| "SynSvitloOps#2026!".to_string());
    let viewer_password = std::env::var("SVITLO_VIEWER_PASSWORD")
        .ok()
        .filter(|s| s.trim().len() >= 12)
        .unwrap_or_else(|| "SynSvitloView#2026!".to_string());

    let ops_hash = hash_password(&ops_password).unwrap_or_else(|_| DUMMY_ARGON2ID_HASH.to_string());
    let viewer_hash =
        hash_password(&viewer_password).unwrap_or_else(|_| DUMMY_ARGON2ID_HASH.to_string());

    vec![
        SvitloOperatorAccount {
            operator_id: Uuid::new_v4(),
            username: "syn-svitlo-ops".to_string(),
            password_hash: ops_hash,
            role: Role::Member,
            active: true,
        },
        SvitloOperatorAccount {
            operator_id: Uuid::new_v4(),
            username: "syn-svitlo-viewer".to_string(),
            password_hash: viewer_hash,
            role: Role::Viewer,
            active: true,
        },
    ]
}

pub fn svitlo_isolated_routes() -> Router {
    let secure = std::env::var("AUTH_COOKIE_SECURE")
        .map(|v| matches!(v.trim().to_ascii_lowercase().as_str(), "true" | "1"))
        .unwrap_or(false);
    svitlo_isolated_routes_with_config(
        default_svitlo_operators(),
        secure,
        false,
        Arc::new(LocalDeterministicProvider),
    )
}

pub fn svitlo_isolated_routes_with_config(
    accounts: Vec<SvitloOperatorAccount>,
    cookie_secure: bool,
    ai_enabled: bool,
    ai: Arc<dyn AiProvider>,
) -> Router {
    let state = SvitloIsolatedState::new(accounts, cookie_secure, ai_enabled, ai);
    Router::new()
        .route("/api/svitlo/auth/login", post(svitlo_login))
        .route("/api/svitlo/auth/me", get(svitlo_me))
        .route("/api/svitlo/auth/logout", post(svitlo_logout))
        .route(
            "/api/svitlo/notebooks",
            get(svitlo_list_notebooks).post(svitlo_create_notebook),
        )
        .route(
            "/api/svitlo/notebooks/{notebook_id}/sources",
            get(svitlo_list_sources).post(svitlo_create_source),
        )
        .route("/api/svitlo/sources/{source_id}", get(svitlo_get_source))
        .route(
            "/api/svitlo/sources/{source_id}/consent",
            post(svitlo_update_source_consent),
        )
        .route(
            "/api/svitlo/notebooks/{notebook_id}/dialog",
            get(svitlo_list_dialog).post(svitlo_create_dialog),
        )
        .route(
            "/api/svitlo/notebooks/{notebook_id}/quizzes",
            get(svitlo_list_quizzes).post(svitlo_create_quiz),
        )
        .route(
            "/api/svitlo/quizzes/{quiz_id}/submit",
            post(svitlo_submit_quiz),
        )
        .route(
            "/api/svitlo/notebooks/{notebook_id}/audio-jobs",
            get(svitlo_list_audio_jobs).post(svitlo_create_audio_job),
        )
        .route(
            "/api/svitlo/audio-jobs/{audio_job_id}/status",
            post(svitlo_update_audio_job_status),
        )
        .route(
            "/api/svitlo/notes",
            get(svitlo_list_notes).post(svitlo_create_note),
        )
        .route(
            "/api/svitlo/cards",
            get(svitlo_list_cards).post(svitlo_create_card),
        )
        .route("/api/svitlo/queue", get(svitlo_get_queue))
        .route(
            "/api/svitlo/cards/{card_id}/reviews",
            post(svitlo_record_review).get(svitlo_list_card_reviews),
        )
        .with_state(state)
}

async fn svitlo_login(
    State(state): State<SvitloIsolatedState>,
    Json(req): Json<SvitloLoginRequest>,
) -> Result<(HeaderMap, Json<SvitloAuthResponse>), ApiError> {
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
    let rec = SvitloSessionRecord {
        session_id: Uuid::new_v4(),
        operator_id: op.operator_id,
        expires_at: now + Duration::seconds(ttl_secs),
        revoked_at: None,
    };
    state.sessions.write().await.insert(token_hash, rec);

    let mut headers = svitlo_headers();
    headers.insert(
        header::SET_COOKIE,
        build_svitlo_cookie(&raw_token, ttl_secs, state.cookie_secure),
    );

    Ok((
        headers,
        Json(SvitloAuthResponse {
            operator: SvitloOperatorPublic {
                operator_id: op.operator_id,
                username: op.username,
                role: op.role,
                scope: "svitlo",
            },
            isolated_session: true,
            cookie_name: SVITLO_SESSION_COOKIE_NAME,
            ai_provider_enabled: state.ai_enabled,
            notice_ptbr: SVITLO_NOTICE_PTBR,
        }),
    ))
}

async fn svitlo_me(
    State(state): State<SvitloIsolatedState>,
    headers: HeaderMap,
) -> Result<(HeaderMap, Json<SvitloAuthResponse>), ApiError> {
    let (op, _) = authenticate_svitlo_request(&state, &headers, &Method::GET).await?;
    Ok((
        svitlo_headers(),
        Json(SvitloAuthResponse {
            operator: SvitloOperatorPublic {
                operator_id: op.operator_id,
                username: op.username,
                role: op.role,
                scope: "svitlo",
            },
            isolated_session: true,
            cookie_name: SVITLO_SESSION_COOKIE_NAME,
            ai_provider_enabled: state.ai_enabled,
            notice_ptbr: SVITLO_NOTICE_PTBR,
        }),
    ))
}

async fn svitlo_logout(
    State(state): State<SvitloIsolatedState>,
    headers: HeaderMap,
) -> Result<(HeaderMap, Json<SvitloLogoutResponse>), ApiError> {
    let (_, token_hash) = authenticate_svitlo_request(&state, &headers, &Method::GET).await?;
    require_svitlo_csrf(&headers)?;
    if let Some(rec) = state.sessions.write().await.get_mut(&token_hash) {
        let _ = rec.session_id;
        rec.revoked_at = Some(Utc::now());
    }
    let mut resp_headers = svitlo_headers();
    resp_headers.insert(
        header::SET_COOKIE,
        build_svitlo_cookie("", 0, state.cookie_secure),
    );
    Ok((
        resp_headers,
        Json(SvitloLogoutResponse {
            logged_out: true,
            cookie_name: SVITLO_SESSION_COOKIE_NAME,
        }),
    ))
}

async fn svitlo_list_notebooks(
    State(state): State<SvitloIsolatedState>,
    headers: HeaderMap,
) -> Result<(HeaderMap, Json<Vec<StudyNotebook>>), ApiError> {
    let _ = authenticate_svitlo_request(&state, &headers, &Method::GET).await?;
    state.ensure_seeded().await?;
    let list = state.study.list_notebooks().await?;
    Ok((svitlo_headers(), Json(list)))
}

async fn svitlo_create_notebook(
    State(state): State<SvitloIsolatedState>,
    headers: HeaderMap,
    Json(req): Json<CreateNotebookRequest>,
) -> Result<(StatusCode, HeaderMap, Json<StudyNotebook>), ApiError> {
    let (op, _) = authenticate_svitlo_request(&state, &headers, &Method::POST).await?;
    let nb = state
        .study
        .create_notebook(req, Some(op.operator_id))
        .await?;
    Ok((StatusCode::CREATED, svitlo_headers(), Json(nb)))
}

async fn svitlo_list_sources(
    State(state): State<SvitloIsolatedState>,
    headers: HeaderMap,
    Path(notebook_id): Path<Uuid>,
) -> Result<(HeaderMap, Json<Vec<StudySource>>), ApiError> {
    let _ = authenticate_svitlo_request(&state, &headers, &Method::GET).await?;
    let list = state.study.list_sources(notebook_id).await?;
    Ok((svitlo_headers(), Json(list)))
}

async fn svitlo_create_source(
    State(state): State<SvitloIsolatedState>,
    headers: HeaderMap,
    Path(notebook_id): Path<Uuid>,
    Json(req): Json<CreateSourceRequest>,
) -> Result<(StatusCode, HeaderMap, Json<StudySourceWithChunks>), ApiError> {
    let _ = authenticate_svitlo_request(&state, &headers, &Method::POST).await?;
    let created = state.study.create_source(notebook_id, req).await?;
    Ok((StatusCode::CREATED, svitlo_headers(), Json(created)))
}

async fn svitlo_get_source(
    State(state): State<SvitloIsolatedState>,
    headers: HeaderMap,
    Path(source_id): Path<Uuid>,
) -> Result<(HeaderMap, Json<StudySourceWithChunks>), ApiError> {
    let _ = authenticate_svitlo_request(&state, &headers, &Method::GET).await?;
    let found = state
        .study
        .get_source_with_chunks(source_id)
        .await?
        .ok_or_else(|| ApiError::NotFound(format!("study source '{source_id}' not found")))?;
    Ok((svitlo_headers(), Json(found)))
}

async fn svitlo_update_source_consent(
    State(state): State<SvitloIsolatedState>,
    headers: HeaderMap,
    Path(source_id): Path<Uuid>,
    Json(req): Json<UpdateSourceConsentRequest>,
) -> Result<(HeaderMap, Json<StudySource>), ApiError> {
    let _ = authenticate_svitlo_request(&state, &headers, &Method::POST).await?;
    let updated = state.study.update_source_consent(source_id, req).await?;
    Ok((svitlo_headers(), Json(updated)))
}

async fn svitlo_list_dialog(
    State(state): State<SvitloIsolatedState>,
    headers: HeaderMap,
    Path(notebook_id): Path<Uuid>,
) -> Result<(HeaderMap, Json<Vec<StudyDialogTurn>>), ApiError> {
    let _ = authenticate_svitlo_request(&state, &headers, &Method::GET).await?;
    let turns = state.study.list_dialog_turns(notebook_id).await?;
    Ok((svitlo_headers(), Json(turns)))
}

async fn svitlo_create_dialog(
    State(state): State<SvitloIsolatedState>,
    headers: HeaderMap,
    Path(notebook_id): Path<Uuid>,
    Json(req): Json<CreateDialogTurnRequest>,
) -> Result<(StatusCode, HeaderMap, Json<StudyDialogTurn>), ApiError> {
    let _ = authenticate_svitlo_request(&state, &headers, &Method::POST).await?;
    let turn = execute_dialog_turn(
        state.study.as_ref(),
        state.ai.as_ref(),
        state.ai_enabled,
        notebook_id,
        req,
    )
    .await?;
    Ok((StatusCode::CREATED, svitlo_headers(), Json(turn)))
}

async fn svitlo_list_quizzes(
    State(state): State<SvitloIsolatedState>,
    headers: HeaderMap,
    Path(notebook_id): Path<Uuid>,
) -> Result<(HeaderMap, Json<Vec<StudyQuiz>>), ApiError> {
    let _ = authenticate_svitlo_request(&state, &headers, &Method::GET).await?;
    let list = state.study.list_quizzes(notebook_id).await?;
    Ok((svitlo_headers(), Json(list)))
}

async fn svitlo_create_quiz(
    State(state): State<SvitloIsolatedState>,
    headers: HeaderMap,
    Path(notebook_id): Path<Uuid>,
    Json(req): Json<CreateQuizRequest>,
) -> Result<(StatusCode, HeaderMap, Json<StudyQuiz>), ApiError> {
    let _ = authenticate_svitlo_request(&state, &headers, &Method::POST).await?;
    let quiz = state.study.create_quiz(notebook_id, req).await?;
    Ok((StatusCode::CREATED, svitlo_headers(), Json(quiz)))
}

async fn svitlo_submit_quiz(
    State(state): State<SvitloIsolatedState>,
    headers: HeaderMap,
    Path(quiz_id): Path<Uuid>,
    Json(req): Json<SubmitQuizRequest>,
) -> Result<(HeaderMap, Json<SubmitQuizResponse>), ApiError> {
    let _ = authenticate_svitlo_request(&state, &headers, &Method::POST).await?;
    let graded = state.study.submit_quiz(quiz_id, req).await?;
    Ok((svitlo_headers(), Json(graded)))
}

async fn svitlo_list_audio_jobs(
    State(state): State<SvitloIsolatedState>,
    headers: HeaderMap,
    Path(notebook_id): Path<Uuid>,
) -> Result<(HeaderMap, Json<Vec<StudyAudioJob>>), ApiError> {
    let _ = authenticate_svitlo_request(&state, &headers, &Method::GET).await?;
    let list = state.study.list_audio_jobs(notebook_id).await?;
    Ok((svitlo_headers(), Json(list)))
}

async fn svitlo_create_audio_job(
    State(state): State<SvitloIsolatedState>,
    headers: HeaderMap,
    Path(notebook_id): Path<Uuid>,
    Json(req): Json<CreateAudioJobRequest>,
) -> Result<(StatusCode, HeaderMap, Json<StudyAudioJob>), ApiError> {
    let _ = authenticate_svitlo_request(&state, &headers, &Method::POST).await?;
    let job = state.study.create_audio_job(notebook_id, req).await?;
    Ok((StatusCode::CREATED, svitlo_headers(), Json(job)))
}

async fn svitlo_update_audio_job_status(
    State(state): State<SvitloIsolatedState>,
    headers: HeaderMap,
    Path(audio_job_id): Path<Uuid>,
    Json(req): Json<UpdateAudioJobStatusRequest>,
) -> Result<(HeaderMap, Json<StudyAudioJob>), ApiError> {
    let _ = authenticate_svitlo_request(&state, &headers, &Method::POST).await?;
    let job = state
        .study
        .update_audio_job_status(audio_job_id, req)
        .await?;
    Ok((svitlo_headers(), Json(job)))
}

async fn svitlo_list_notes(
    State(state): State<SvitloIsolatedState>,
    headers: HeaderMap,
    Query(query): Query<NoteListQuery>,
) -> Result<(HeaderMap, Json<Vec<StudyNote>>), ApiError> {
    let _ = authenticate_svitlo_request(&state, &headers, &Method::GET).await?;
    let notes = state.study.list_notes(query.notebook_id).await?;
    Ok((svitlo_headers(), Json(notes)))
}

async fn svitlo_create_note(
    State(state): State<SvitloIsolatedState>,
    headers: HeaderMap,
    Json(req): Json<CreateNoteRequest>,
) -> Result<(StatusCode, HeaderMap, Json<StudyNote>), ApiError> {
    let _ = authenticate_svitlo_request(&state, &headers, &Method::POST).await?;
    let note = state.study.create_note(req).await?;
    Ok((StatusCode::CREATED, svitlo_headers(), Json(note)))
}

async fn svitlo_list_cards(
    State(state): State<SvitloIsolatedState>,
    headers: HeaderMap,
    Query(query): Query<CardListQuery>,
) -> Result<(HeaderMap, Json<Vec<StudyCard>>), ApiError> {
    let _ = authenticate_svitlo_request(&state, &headers, &Method::GET).await?;
    let cards = state.study.list_cards(query.note_id).await?;
    Ok((svitlo_headers(), Json(cards)))
}

async fn svitlo_create_card(
    State(state): State<SvitloIsolatedState>,
    headers: HeaderMap,
    Json(req): Json<CreateCardRequest>,
) -> Result<(StatusCode, HeaderMap, Json<StudyCard>), ApiError> {
    let _ = authenticate_svitlo_request(&state, &headers, &Method::POST).await?;
    let card = state.study.create_card(req).await?;
    Ok((StatusCode::CREATED, svitlo_headers(), Json(card)))
}

async fn svitlo_get_queue(
    State(state): State<SvitloIsolatedState>,
    headers: HeaderMap,
    Query(query): Query<QueueQuery>,
) -> Result<(HeaderMap, Json<ReviewQueueResponse>), ApiError> {
    let _ = authenticate_svitlo_request(&state, &headers, &Method::GET).await?;
    let as_of = query.date.unwrap_or_else(|| Utc::now().date_naive());
    let limit = normalize_limit(query.limit, DEFAULT_QUEUE_LIMIT, MAX_LIMIT);
    let queue = state.study.get_review_queue(as_of, limit).await?;
    Ok((svitlo_headers(), Json(queue)))
}

async fn svitlo_record_review(
    State(state): State<SvitloIsolatedState>,
    headers: HeaderMap,
    Path(card_id): Path<Uuid>,
    Json(req): Json<RecordReviewRequest>,
) -> Result<(StatusCode, HeaderMap, Json<RecordReviewResponse>), ApiError> {
    let _ = authenticate_svitlo_request(&state, &headers, &Method::POST).await?;
    let recorded = state.study.record_review(card_id, req).await?;
    Ok((StatusCode::CREATED, svitlo_headers(), Json(recorded)))
}

async fn svitlo_list_card_reviews(
    State(state): State<SvitloIsolatedState>,
    headers: HeaderMap,
    Path(card_id): Path<Uuid>,
) -> Result<(HeaderMap, Json<Vec<StudyReview>>), ApiError> {
    let _ = authenticate_svitlo_request(&state, &headers, &Method::GET).await?;
    let reviews = state.study.list_card_reviews(card_id).await?;
    Ok((svitlo_headers(), Json(reviews)))
}
