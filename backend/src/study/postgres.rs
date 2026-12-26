/*
[PT-BR]: Implementação PostgreSQL (SQLx) do StudyStore para notas, cartões, fila de hoje, revisões explicáveis e busca do Svitlo.
[EN-GB]: PostgreSQL (SQLx) implementation of StudyStore for Svitlo notes, cards, today's queue, explainable reviews, and search.
[AI-CTX]:
@llm-context: PostgreSQL study store adapter at backend/src/study/postgres.rs.
@llm-invariant: Uses parameterized runtime queries and transactional FOR UPDATE review updates; zero compile-time DB requirement.
@llm-security: Escapes ILIKE wildcards and never leaks raw SQL or credentials in HTTP errors.
*/

use async_trait::async_trait;
use chrono::{NaiveDate, Utc};
use sqlx::{PgPool, Postgres, QueryBuilder, Row};
use uuid::Uuid;

use crate::error::ApiError;
use crate::study::grounding::{
    build_study_audio_job_locally, chunk_source_content, generate_quiz_locally, grade_quiz,
    sha256_hex,
};
use crate::study::models::{
    AudioJobFormat, AudioJobStatus, CitationRecord, CreateAudioJobRequest, CreateCardRequest,
    CreateNoteRequest, CreateNotebookRequest, CreateQuizRequest, CreateSourceRequest, DialogMode,
    LocalSynthesisRequest, QuizQuestion, RecordReviewRequest, RecordReviewResponse, ReviewOutcome,
    ReviewQueueResponse, SearchQuery, SearchResponse, StudyAudioJob, StudyCard,
    StudyConsentMetadata, StudyConsentScope, StudyConsentStatus, StudyDialogTurn, StudyNote,
    StudyNotebook, StudyQuiz, StudyReview, StudySource, StudySourceChunk, StudySourceConsent,
    StudySourceConsentScope, StudySourceKind, StudySourceMetadata, StudySourceOrigin,
    StudySourceWithChunks, StudySynthesisSnapshot, SubmitQuizRequest, SubmitQuizResponse,
    UpdateAudioJobStatusRequest, UpdateNotebookConsentRequest, UpdateSourceConsentRequest,
};
use crate::study::scheduler::{
    schedule_review, ScheduleState, INITIAL_DIFFICULTY, INITIAL_STABILITY_DAYS,
};
use crate::study::store::{
    normalize_non_empty, normalize_optional, normalize_search_query, normalize_tags,
    validate_notebook_source_and_consent, validate_source_consent, StudyStore,
};
use crate::study::synthesis::synthesize_notebook_locally;

#[derive(Clone)]
pub struct PgStudyStore {
    pool: PgPool,
}

impl PgStudyStore {
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }
}

fn escape_like(input: &str) -> String {
    let mut out = String::with_capacity(input.len() + 4);
    for ch in input.chars() {
        match ch {
            '\\' | '%' | '_' => {
                out.push('\\');
                out.push(ch);
            }
            other => out.push(other),
        }
    }
    format!("%{out}%")
}

fn map_notebook_row(row: &sqlx::postgres::PgRow) -> Result<StudyNotebook, ApiError> {
    let raw_origin: String = row.try_get("source_origin")?;
    let origin = StudySourceOrigin::from_str_checked(&raw_origin).map_err(ApiError::Internal)?;
    let raw_status: String = row.try_get("consent_status")?;
    let status = StudyConsentStatus::from_str_checked(&raw_status).map_err(ApiError::Internal)?;
    let raw_scope: String = row.try_get("consent_scope")?;
    let scope = StudyConsentScope::from_str_checked(&raw_scope).map_err(ApiError::Internal)?;

    Ok(StudyNotebook {
        notebook_id: row.try_get("notebook_id")?,
        title: row.try_get("title")?,
        description: row.try_get("description")?,
        source: StudySourceMetadata {
            origin,
            reference: row.try_get("source_reference")?,
            license: row.try_get("source_license")?,
        },
        consent: StudyConsentMetadata {
            status,
            scope,
            contains_personal_data: row.try_get("contains_personal_data")?,
            recorded_at: row.try_get("consent_recorded_at")?,
        },
        tags: row.try_get("tags")?,
        created_by: row.try_get("created_by")?,
        created_at: row.try_get("created_at")?,
        updated_at: row.try_get("updated_at")?,
    })
}

fn map_note_row(row: &sqlx::postgres::PgRow) -> Result<StudyNote, ApiError> {
    Ok(StudyNote {
        note_id: row.try_get("note_id")?,
        notebook_id: row.try_get("notebook_id")?,
        source_reference: row.try_get("source_reference")?,
        title: row.try_get("title")?,
        body: row.try_get("body")?,
        tags: row.try_get("tags")?,
        created_at: row.try_get("created_at")?,
        updated_at: row.try_get("updated_at")?,
    })
}

fn map_card_row(row: &sqlx::postgres::PgRow) -> Result<StudyCard, ApiError> {
    Ok(StudyCard {
        card_id: row.try_get("card_id")?,
        note_id: row.try_get("note_id")?,
        front: row.try_get("front")?,
        back: row.try_get("back")?,
        tags: row.try_get("tags")?,
        stability_days: row.try_get("stability_days")?,
        difficulty: row.try_get("difficulty")?,
        reps: row.try_get("reps")?,
        lapses: row.try_get("lapses")?,
        last_interval_days: row.try_get("last_interval_days")?,
        due_on: row.try_get("due_on")?,
        last_reviewed_at: row.try_get("last_reviewed_at")?,
        created_at: row.try_get("created_at")?,
        updated_at: row.try_get("updated_at")?,
    })
}

fn map_review_row(row: &sqlx::postgres::PgRow) -> Result<StudyReview, ApiError> {
    let raw_outcome: String = row.try_get("outcome")?;
    let outcome = ReviewOutcome::from_str_checked(&raw_outcome).map_err(ApiError::Internal)?;
    Ok(StudyReview {
        review_id: row.try_get("review_id")?,
        card_id: row.try_get("card_id")?,
        outcome,
        reviewed_on: row.try_get("reviewed_on")?,
        previous_interval_days: row.try_get("previous_interval_days")?,
        next_interval_days: row.try_get("next_interval_days")?,
        next_due_on: row.try_get("next_due_on")?,
        stability_days: row.try_get("stability_days")?,
        difficulty: row.try_get("difficulty")?,
        explanation: row.try_get("explanation")?,
        reviewed_at: row.try_get("reviewed_at")?,
    })
}

fn map_source_row(row: &sqlx::postgres::PgRow) -> Result<StudySource, ApiError> {
    let raw_kind: String = row.try_get("source_kind")?;
    let source_kind = StudySourceKind::from_str_checked(&raw_kind).map_err(ApiError::Internal)?;
    let raw_origin: String = row.try_get("origin")?;
    let origin = StudySourceOrigin::from_str_checked(&raw_origin).map_err(ApiError::Internal)?;
    let raw_status: String = row.try_get("consent_status")?;
    let status = StudyConsentStatus::from_str_checked(&raw_status).map_err(ApiError::Internal)?;
    let raw_scope: String = row.try_get("consent_scope")?;
    let scope =
        StudySourceConsentScope::from_str_checked(&raw_scope).map_err(ApiError::Internal)?;
    let chunk_count_i64: i64 = row.try_get("chunk_count")?;

    Ok(StudySource {
        source_id: row.try_get("source_id")?,
        notebook_id: row.try_get("notebook_id")?,
        title: row.try_get("title")?,
        source_kind,
        origin,
        reference: row.try_get("reference")?,
        license: row.try_get("license")?,
        content: row.try_get("content")?,
        content_hash: row.try_get("content_hash")?,
        consent: StudySourceConsent {
            status,
            scope,
            ai_cloud_consent_explicit: row.try_get("ai_cloud_consent_explicit")?,
            contains_personal_data: row.try_get("contains_personal_data")?,
            recorded_at: row.try_get("consent_recorded_at")?,
        },
        chunk_count: usize::try_from(chunk_count_i64).unwrap_or(0),
        created_at: row.try_get("created_at")?,
        updated_at: row.try_get("updated_at")?,
    })
}

fn map_chunk_row(row: &sqlx::postgres::PgRow) -> Result<StudySourceChunk, ApiError> {
    Ok(StudySourceChunk {
        chunk_id: row.try_get("chunk_id")?,
        source_id: row.try_get("source_id")?,
        notebook_id: row.try_get("notebook_id")?,
        chunk_index: row.try_get("chunk_index")?,
        content: row.try_get("content")?,
        page_number: row.try_get("page_number")?,
        timestamp_ms: row.try_get("timestamp_ms")?,
        content_hash: row.try_get("content_hash")?,
        created_at: row.try_get("created_at")?,
    })
}

fn map_dialog_turn_row(row: &sqlx::postgres::PgRow) -> Result<StudyDialogTurn, ApiError> {
    let raw_mode: String = row.try_get("mode")?;
    let mode = DialogMode::from_str_checked(&raw_mode).map_err(ApiError::Internal)?;
    let citations_val: serde_json::Value = row.try_get("citations")?;
    let citations: Vec<CitationRecord> = serde_json::from_value(citations_val)
        .map_err(|e| ApiError::Internal(format!("invalid stored dialog citations: {e}")))?;
    Ok(StudyDialogTurn {
        turn_id: row.try_get("turn_id")?,
        notebook_id: row.try_get("notebook_id")?,
        question: row.try_get("question")?,
        answer: row.try_get("answer")?,
        citations,
        mode,
        uses_external_ai: row.try_get("uses_external_ai")?,
        engine: row.try_get("engine")?,
        created_at: row.try_get("created_at")?,
    })
}

fn map_quiz_row(row: &sqlx::postgres::PgRow) -> Result<StudyQuiz, ApiError> {
    let questions_val: serde_json::Value = row.try_get("questions")?;
    let questions: Vec<QuizQuestion> = serde_json::from_value(questions_val)
        .map_err(|e| ApiError::Internal(format!("invalid stored quiz questions: {e}")))?;
    Ok(StudyQuiz {
        quiz_id: row.try_get("quiz_id")?,
        notebook_id: row.try_get("notebook_id")?,
        title: row.try_get("title")?,
        questions,
        last_score: row.try_get("last_score")?,
        last_total: row.try_get("last_total")?,
        attempts_count: row.try_get("attempts_count")?,
        created_at: row.try_get("created_at")?,
        updated_at: row.try_get("updated_at")?,
    })
}

fn map_audio_job_row(row: &sqlx::postgres::PgRow) -> Result<StudyAudioJob, ApiError> {
    let raw_format: String = row.try_get("format")?;
    let format = AudioJobFormat::from_str_checked(&raw_format).map_err(ApiError::Internal)?;
    let raw_status: String = row.try_get("status")?;
    let status = AudioJobStatus::from_str_checked(&raw_status).map_err(ApiError::Internal)?;
    let citations_val: serde_json::Value = row.try_get("citations")?;
    let citations: Vec<CitationRecord> = serde_json::from_value(citations_val)
        .map_err(|e| ApiError::Internal(format!("invalid stored audio job citations: {e}")))?;
    Ok(StudyAudioJob {
        audio_job_id: row.try_get("audio_job_id")?,
        notebook_id: row.try_get("notebook_id")?,
        title: row.try_get("title")?,
        format,
        language: row.try_get("language")?,
        status,
        script_text: row.try_get("script_text")?,
        citations,
        estimated_duration_secs: row.try_get("estimated_duration_secs")?,
        uses_external_ai: row.try_get("uses_external_ai")?,
        created_at: row.try_get("created_at")?,
        updated_at: row.try_get("updated_at")?,
    })
}

#[async_trait]
impl StudyStore for PgStudyStore {
    async fn create_notebook(
        &self,
        req: CreateNotebookRequest,
        created_by: Option<Uuid>,
    ) -> Result<StudyNotebook, ApiError> {
        let title = normalize_non_empty(&req.title, "notebook title")?;
        let description = req.description.trim().to_string();
        let source = validate_notebook_source_and_consent(
            &req.source,
            req.consent_status,
            req.contains_personal_data,
        )?;
        let tags = normalize_tags(&req.tags);
        let notebook_id = Uuid::new_v4();
        let now = Utc::now();

        let row = sqlx::query(
            r#"
            INSERT INTO study_notebooks (
                notebook_id, title, description,
                source_origin, source_reference, source_license,
                consent_status, consent_scope, contains_personal_data, consent_recorded_at,
                tags, created_by, created_at, updated_at
            )
            VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $10, $10)
            RETURNING
                notebook_id, title, description,
                source_origin, source_reference, source_license,
                consent_status, consent_scope, contains_personal_data, consent_recorded_at,
                tags, created_by, created_at, updated_at
            "#,
        )
        .bind(notebook_id)
        .bind(&title)
        .bind(&description)
        .bind(source.origin.as_str())
        .bind(&source.reference)
        .bind(&source.license)
        .bind(req.consent_status.as_str())
        .bind(req.consent_scope.as_str())
        .bind(req.contains_personal_data)
        .bind(now)
        .bind(&tags)
        .bind(created_by)
        .fetch_one(&self.pool)
        .await?;
        map_notebook_row(&row)
    }

    async fn list_notebooks(&self) -> Result<Vec<StudyNotebook>, ApiError> {
        let rows = sqlx::query(
            r#"
            SELECT
                notebook_id, title, description,
                source_origin, source_reference, source_license,
                consent_status, consent_scope, contains_personal_data, consent_recorded_at,
                tags, created_by, created_at, updated_at
            FROM study_notebooks
            ORDER BY created_at DESC, notebook_id ASC
            "#,
        )
        .fetch_all(&self.pool)
        .await?;
        rows.iter().map(map_notebook_row).collect()
    }

    async fn get_notebook(&self, notebook_id: Uuid) -> Result<Option<StudyNotebook>, ApiError> {
        let row = sqlx::query(
            r#"
            SELECT
                notebook_id, title, description,
                source_origin, source_reference, source_license,
                consent_status, consent_scope, contains_personal_data, consent_recorded_at,
                tags, created_by, created_at, updated_at
            FROM study_notebooks
            WHERE notebook_id = $1
            "#,
        )
        .bind(notebook_id)
        .fetch_optional(&self.pool)
        .await?;
        row.as_ref().map(map_notebook_row).transpose()
    }

    async fn update_notebook_consent(
        &self,
        notebook_id: Uuid,
        req: UpdateNotebookConsentRequest,
    ) -> Result<StudyNotebook, ApiError> {
        let mut tx = self.pool.begin().await?;
        let existing_row = sqlx::query(
            r#"
            SELECT
                notebook_id, title, description,
                source_origin, source_reference, source_license,
                consent_status, consent_scope, contains_personal_data, consent_recorded_at,
                tags, created_by, created_at, updated_at
            FROM study_notebooks
            WHERE notebook_id = $1
            FOR UPDATE
            "#,
        )
        .bind(notebook_id)
        .fetch_optional(&mut *tx)
        .await?
        .ok_or_else(|| ApiError::NotFound(format!("study notebook '{notebook_id}' not found")))?;
        let existing = map_notebook_row(&existing_row)?;
        let _ = validate_notebook_source_and_consent(
            &existing.source,
            req.status,
            req.contains_personal_data,
        )?;
        let now = Utc::now();
        let updated_row = sqlx::query(
            r#"
            UPDATE study_notebooks
            SET
                consent_status = $2,
                consent_scope = $3,
                contains_personal_data = $4,
                consent_recorded_at = $5,
                updated_at = $5
            WHERE notebook_id = $1
            RETURNING
                notebook_id, title, description,
                source_origin, source_reference, source_license,
                consent_status, consent_scope, contains_personal_data, consent_recorded_at,
                tags, created_by, created_at, updated_at
            "#,
        )
        .bind(notebook_id)
        .bind(req.status.as_str())
        .bind(req.scope.as_str())
        .bind(req.contains_personal_data)
        .bind(now)
        .fetch_one(&mut *tx)
        .await?;
        tx.commit().await?;
        map_notebook_row(&updated_row)
    }

    async fn synthesize_notebook(
        &self,
        notebook_id: Uuid,
        req: LocalSynthesisRequest,
    ) -> Result<StudySynthesisSnapshot, ApiError> {
        let notebook = self.get_notebook(notebook_id).await?.ok_or_else(|| {
            ApiError::NotFound(format!("study notebook '{notebook_id}' not found"))
        })?;
        let note_rows = sqlx::query(
            r#"
            SELECT note_id, notebook_id, source_reference, title, body, tags, created_at, updated_at
            FROM study_notes
            WHERE notebook_id = $1
            ORDER BY created_at ASC, note_id ASC
            "#,
        )
        .bind(notebook_id)
        .fetch_all(&self.pool)
        .await?;
        let notes: Vec<StudyNote> = note_rows
            .iter()
            .map(map_note_row)
            .collect::<Result<_, _>>()?;
        let card_rows = sqlx::query(
            r#"
            SELECT
                c.card_id, c.note_id, c.front, c.back, c.tags,
                c.stability_days, c.difficulty, c.reps, c.lapses, c.last_interval_days,
                c.due_on, c.last_reviewed_at, c.created_at, c.updated_at
            FROM study_cards c
            INNER JOIN study_notes n ON n.note_id = c.note_id
            WHERE n.notebook_id = $1
            "#,
        )
        .bind(notebook_id)
        .fetch_all(&self.pool)
        .await?;
        let cards: Vec<StudyCard> = card_rows
            .iter()
            .map(map_card_row)
            .collect::<Result<_, _>>()?;

        let snapshot = synthesize_notebook_locally(&notebook, &notes, &cards, &req)?;
        let payload = serde_json::to_value(&snapshot)
            .map_err(|e| ApiError::Internal(format!("failed to serialize synthesis: {e}")))?;
        sqlx::query(
            r#"
            INSERT INTO study_syntheses (
                synthesis_id, notebook_id, focus_query, engine, uses_external_ai, payload, created_at
            )
            VALUES ($1, $2, $3, $4, FALSE, $5, $6)
            "#,
        )
        .bind(snapshot.synthesis_id)
        .bind(snapshot.notebook_id)
        .bind(&snapshot.focus_query)
        .bind(&snapshot.provenance.engine)
        .bind(payload)
        .bind(snapshot.created_at)
        .execute(&self.pool)
        .await?;

        Ok(snapshot)
    }

    async fn list_notebook_syntheses(
        &self,
        notebook_id: Uuid,
    ) -> Result<Vec<StudySynthesisSnapshot>, ApiError> {
        let notebook = self.get_notebook(notebook_id).await?.ok_or_else(|| {
            ApiError::NotFound(format!("study notebook '{notebook_id}' not found"))
        })?;
        if notebook.consent.status == StudyConsentStatus::Revoked {
            return Err(ApiError::Forbidden(
                "notebook consent is revoked; syntheses are blocked".to_string(),
            ));
        }

        let rows = sqlx::query(
            r#"
            SELECT payload
            FROM study_syntheses
            WHERE notebook_id = $1
            ORDER BY created_at DESC, synthesis_id DESC
            "#,
        )
        .bind(notebook_id)
        .fetch_all(&self.pool)
        .await?;

        let mut list = Vec::with_capacity(rows.len());
        for row in rows {
            let payload: serde_json::Value = row.try_get("payload")?;
            let snapshot: StudySynthesisSnapshot =
                serde_json::from_value(payload).map_err(|e| {
                    ApiError::Internal(format!("invalid stored synthesis payload: {e}"))
                })?;
            list.push(snapshot);
        }
        Ok(list)
    }

    async fn create_source(
        &self,
        notebook_id: Uuid,
        req: CreateSourceRequest,
    ) -> Result<StudySourceWithChunks, ApiError> {
        let title = normalize_non_empty(&req.title, "source title")?;
        let reference = normalize_non_empty(&req.reference, "source reference")?;
        let content = normalize_non_empty(&req.content, "source content")?;
        let license = normalize_optional(req.license.as_deref());
        validate_source_consent(
            req.origin,
            req.consent_status,
            req.consent_scope,
            req.ai_cloud_consent_explicit,
            req.contains_personal_data,
        )?;

        let notebook = self.get_notebook(notebook_id).await?.ok_or_else(|| {
            ApiError::NotFound(format!("study notebook '{notebook_id}' not found"))
        })?;
        if notebook.consent.status == StudyConsentStatus::Revoked {
            return Err(ApiError::Forbidden(
                "notebook consent is revoked; adding sources is blocked".to_string(),
            ));
        }

        let source_id = Uuid::new_v4();
        let now = Utc::now();
        let chunks = chunk_source_content(source_id, notebook_id, req.source_kind, &content, now);
        if chunks.is_empty() {
            return Err(ApiError::BadRequest(
                "source content produced zero indexable chunks".to_string(),
            ));
        }
        let content_hash = sha256_hex(&content);

        let mut tx = self.pool.begin().await?;
        sqlx::query(
            r#"
            INSERT INTO study_sources (
                source_id, notebook_id, title, source_kind, origin, reference, license,
                content, content_hash, consent_status, consent_scope,
                ai_cloud_consent_explicit, contains_personal_data,
                consent_recorded_at, created_at, updated_at
            )
            VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13, $14, $14, $14)
            "#,
        )
        .bind(source_id)
        .bind(notebook_id)
        .bind(&title)
        .bind(req.source_kind.as_str())
        .bind(req.origin.as_str())
        .bind(&reference)
        .bind(&license)
        .bind(&content)
        .bind(&content_hash)
        .bind(req.consent_status.as_str())
        .bind(req.consent_scope.as_str())
        .bind(req.ai_cloud_consent_explicit)
        .bind(req.contains_personal_data)
        .bind(now)
        .execute(&mut *tx)
        .await?;

        for chunk in &chunks {
            sqlx::query(
                r#"
                INSERT INTO study_source_chunks (
                    chunk_id, source_id, notebook_id, chunk_index, content,
                    page_number, timestamp_ms, content_hash, created_at
                )
                VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9)
                "#,
            )
            .bind(chunk.chunk_id)
            .bind(chunk.source_id)
            .bind(chunk.notebook_id)
            .bind(chunk.chunk_index)
            .bind(&chunk.content)
            .bind(chunk.page_number)
            .bind(chunk.timestamp_ms)
            .bind(&chunk.content_hash)
            .bind(chunk.created_at)
            .execute(&mut *tx)
            .await?;
        }
        tx.commit().await?;

        let source = StudySource {
            source_id,
            notebook_id,
            title,
            source_kind: req.source_kind,
            origin: req.origin,
            reference,
            license,
            content,
            content_hash,
            consent: StudySourceConsent {
                status: req.consent_status,
                scope: req.consent_scope,
                ai_cloud_consent_explicit: req.ai_cloud_consent_explicit,
                contains_personal_data: req.contains_personal_data,
                recorded_at: now,
            },
            chunk_count: chunks.len(),
            created_at: now,
            updated_at: now,
        };
        Ok(StudySourceWithChunks { source, chunks })
    }

    async fn list_sources(&self, notebook_id: Uuid) -> Result<Vec<StudySource>, ApiError> {
        if self.get_notebook(notebook_id).await?.is_none() {
            return Err(ApiError::NotFound(format!(
                "study notebook '{notebook_id}' not found"
            )));
        }
        let rows = sqlx::query(
            r#"
            SELECT
                s.source_id, s.notebook_id, s.title, s.source_kind, s.origin,
                s.reference, s.license, s.content, s.content_hash,
                s.consent_status, s.consent_scope, s.ai_cloud_consent_explicit,
                s.contains_personal_data, s.consent_recorded_at,
                s.created_at, s.updated_at,
                (SELECT COUNT(*) FROM study_source_chunks c WHERE c.source_id = s.source_id) AS chunk_count
            FROM study_sources s
            WHERE s.notebook_id = $1
            ORDER BY s.created_at DESC, s.source_id ASC
            "#,
        )
        .bind(notebook_id)
        .fetch_all(&self.pool)
        .await?;
        rows.iter().map(map_source_row).collect()
    }

    async fn get_source_with_chunks(
        &self,
        source_id: Uuid,
    ) -> Result<Option<StudySourceWithChunks>, ApiError> {
        let row = sqlx::query(
            r#"
            SELECT
                s.source_id, s.notebook_id, s.title, s.source_kind, s.origin,
                s.reference, s.license, s.content, s.content_hash,
                s.consent_status, s.consent_scope, s.ai_cloud_consent_explicit,
                s.contains_personal_data, s.consent_recorded_at,
                s.created_at, s.updated_at,
                (SELECT COUNT(*) FROM study_source_chunks c WHERE c.source_id = s.source_id) AS chunk_count
            FROM study_sources s
            WHERE s.source_id = $1
            "#,
        )
        .bind(source_id)
        .fetch_optional(&self.pool)
        .await?;
        let Some(src_row) = row else {
            return Ok(None);
        };
        let source = map_source_row(&src_row)?;
        let chunk_rows = sqlx::query(
            r#"
            SELECT chunk_id, source_id, notebook_id, chunk_index, content,
                   page_number, timestamp_ms, content_hash, created_at
            FROM study_source_chunks
            WHERE source_id = $1
            ORDER BY chunk_index ASC
            "#,
        )
        .bind(source_id)
        .fetch_all(&self.pool)
        .await?;
        let chunks: Vec<StudySourceChunk> = chunk_rows
            .iter()
            .map(map_chunk_row)
            .collect::<Result<_, _>>()?;
        Ok(Some(StudySourceWithChunks { source, chunks }))
    }

    async fn update_source_consent(
        &self,
        source_id: Uuid,
        req: UpdateSourceConsentRequest,
    ) -> Result<StudySource, ApiError> {
        let mut tx = self.pool.begin().await?;
        let existing_row = sqlx::query(
            r#"
            SELECT
                s.source_id, s.notebook_id, s.title, s.source_kind, s.origin,
                s.reference, s.license, s.content, s.content_hash,
                s.consent_status, s.consent_scope, s.ai_cloud_consent_explicit,
                s.contains_personal_data, s.consent_recorded_at,
                s.created_at, s.updated_at,
                (SELECT COUNT(*) FROM study_source_chunks c WHERE c.source_id = s.source_id) AS chunk_count
            FROM study_sources s
            WHERE s.source_id = $1
            FOR UPDATE
            "#,
        )
        .bind(source_id)
        .fetch_optional(&mut *tx)
        .await?
        .ok_or_else(|| ApiError::NotFound(format!("study source '{source_id}' not found")))?;
        let existing = map_source_row(&existing_row)?;
        validate_source_consent(
            existing.origin,
            req.status,
            req.scope,
            req.ai_cloud_consent_explicit,
            req.contains_personal_data,
        )?;
        let now = Utc::now();
        let updated_row = sqlx::query(
            r#"
            UPDATE study_sources
            SET
                consent_status = $2,
                consent_scope = $3,
                ai_cloud_consent_explicit = $4,
                contains_personal_data = $5,
                consent_recorded_at = $6,
                updated_at = $6
            WHERE source_id = $1
            RETURNING
                source_id, notebook_id, title, source_kind, origin,
                reference, license, content, content_hash,
                consent_status, consent_scope, ai_cloud_consent_explicit,
                contains_personal_data, consent_recorded_at,
                created_at, updated_at,
                (SELECT COUNT(*) FROM study_source_chunks c WHERE c.source_id = study_sources.source_id) AS chunk_count
            "#,
        )
        .bind(source_id)
        .bind(req.status.as_str())
        .bind(req.scope.as_str())
        .bind(req.ai_cloud_consent_explicit)
        .bind(req.contains_personal_data)
        .bind(now)
        .fetch_one(&mut *tx)
        .await?;
        tx.commit().await?;
        map_source_row(&updated_row)
    }

    async fn prepare_dialog_context(
        &self,
        notebook_id: Uuid,
        source_ids: &[Uuid],
        require_ai_cloud_consent: bool,
    ) -> Result<(Vec<StudySource>, Vec<StudySourceChunk>), ApiError> {
        let notebook = self.get_notebook(notebook_id).await?.ok_or_else(|| {
            ApiError::NotFound(format!("study notebook '{notebook_id}' not found"))
        })?;
        if notebook.consent.status == StudyConsentStatus::Revoked {
            return Err(ApiError::Forbidden(
                "notebook consent is revoked; dialog is blocked".to_string(),
            ));
        }

        let all_sources = self.list_sources(notebook_id).await?;
        let selected_sources: Vec<StudySource> = if !source_ids.is_empty() {
            let mut list = Vec::with_capacity(source_ids.len());
            for &sid in source_ids {
                let src = all_sources
                    .iter()
                    .find(|s| s.source_id == sid)
                    .ok_or_else(|| {
                        ApiError::NotFound(format!(
                            "study source '{sid}' not found in notebook '{notebook_id}'"
                        ))
                    })?;
                if require_ai_cloud_consent {
                    if let Some(reason) = src.consent.ai_cloud_block_reason() {
                        return Err(ApiError::Forbidden(reason.to_string()));
                    }
                } else if let Some(reason) = src.consent.local_retrieval_block_reason() {
                    return Err(ApiError::Forbidden(reason.to_string()));
                }
                list.push(src.clone());
            }
            list
        } else {
            if all_sources.is_empty() {
                return Err(ApiError::BadRequest(
                    "notebook has no sources yet; add a synthetic source in Acervo first"
                        .to_string(),
                ));
            }
            if require_ai_cloud_consent {
                for src in &all_sources {
                    if let Some(reason) = src.consent.ai_cloud_block_reason() {
                        return Err(ApiError::Forbidden(reason.to_string()));
                    }
                }
                all_sources
            } else {
                let consented: Vec<StudySource> = all_sources
                    .into_iter()
                    .filter(|s| s.consent.local_retrieval_block_reason().is_none())
                    .collect();
                if consented.is_empty() {
                    return Err(ApiError::Forbidden(
                        "no consented sources available in this notebook".to_string(),
                    ));
                }
                consented
            }
        };

        let selected_ids: Vec<Uuid> = selected_sources.iter().map(|s| s.source_id).collect();
        let chunk_rows = sqlx::query(
            r#"
            SELECT chunk_id, source_id, notebook_id, chunk_index, content,
                   page_number, timestamp_ms, content_hash, created_at
            FROM study_source_chunks
            WHERE notebook_id = $1 AND source_id = ANY($2)
            ORDER BY source_id ASC, chunk_index ASC
            "#,
        )
        .bind(notebook_id)
        .bind(&selected_ids)
        .fetch_all(&self.pool)
        .await?;
        let chunks: Vec<StudySourceChunk> = chunk_rows
            .iter()
            .map(map_chunk_row)
            .collect::<Result<_, _>>()?;
        Ok((selected_sources, chunks))
    }

    async fn save_dialog_turn(&self, turn: StudyDialogTurn) -> Result<StudyDialogTurn, ApiError> {
        let citations_val = serde_json::to_value(&turn.citations)
            .map_err(|e| ApiError::Internal(format!("failed to serialize citations: {e}")))?;
        sqlx::query(
            r#"
            INSERT INTO study_dialog_turns (
                turn_id, notebook_id, question, answer, citations,
                mode, uses_external_ai, engine, created_at
            )
            VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9)
            "#,
        )
        .bind(turn.turn_id)
        .bind(turn.notebook_id)
        .bind(&turn.question)
        .bind(&turn.answer)
        .bind(citations_val)
        .bind(turn.mode.as_str())
        .bind(turn.uses_external_ai)
        .bind(&turn.engine)
        .bind(turn.created_at)
        .execute(&self.pool)
        .await?;
        Ok(turn)
    }

    async fn list_dialog_turns(&self, notebook_id: Uuid) -> Result<Vec<StudyDialogTurn>, ApiError> {
        if self.get_notebook(notebook_id).await?.is_none() {
            return Err(ApiError::NotFound(format!(
                "study notebook '{notebook_id}' not found"
            )));
        }
        let rows = sqlx::query(
            r#"
            SELECT turn_id, notebook_id, question, answer, citations,
                   mode, uses_external_ai, engine, created_at
            FROM study_dialog_turns
            WHERE notebook_id = $1
            ORDER BY created_at DESC, turn_id DESC
            "#,
        )
        .bind(notebook_id)
        .fetch_all(&self.pool)
        .await?;
        rows.iter().map(map_dialog_turn_row).collect()
    }

    async fn create_quiz(
        &self,
        notebook_id: Uuid,
        req: CreateQuizRequest,
    ) -> Result<StudyQuiz, ApiError> {
        let notebook = self.get_notebook(notebook_id).await?.ok_or_else(|| {
            ApiError::NotFound(format!("study notebook '{notebook_id}' not found"))
        })?;
        if notebook.consent.status == StudyConsentStatus::Revoked {
            return Err(ApiError::Forbidden(
                "notebook consent is revoked; quiz generation is blocked".to_string(),
            ));
        }

        let all_sources = self.list_sources(notebook_id).await?;
        let mut sources: Vec<StudySource> = all_sources
            .into_iter()
            .filter(|s| s.consent.local_retrieval_block_reason().is_none())
            .collect();
        sources.sort_by(|a, b| {
            a.created_at
                .cmp(&b.created_at)
                .then_with(|| a.source_id.cmp(&b.source_id))
        });
        let source_ids: Vec<Uuid> = sources.iter().map(|s| s.source_id).collect();
        let chunks: Vec<StudySourceChunk> = if source_ids.is_empty() {
            Vec::new()
        } else {
            let chunk_rows = sqlx::query(
                r#"
                SELECT chunk_id, source_id, notebook_id, chunk_index, content,
                       page_number, timestamp_ms, content_hash, created_at
                FROM study_source_chunks
                WHERE notebook_id = $1 AND source_id = ANY($2)
                ORDER BY created_at ASC, chunk_index ASC
                "#,
            )
            .bind(notebook_id)
            .bind(&source_ids)
            .fetch_all(&self.pool)
            .await?;
            chunk_rows
                .iter()
                .map(map_chunk_row)
                .collect::<Result<_, _>>()?
        };
        let notes = self.list_notes(Some(notebook_id)).await?;

        let quiz = generate_quiz_locally(&notebook, &sources, &chunks, &notes, &req)?;
        let questions_val = serde_json::to_value(&quiz.questions)
            .map_err(|e| ApiError::Internal(format!("failed to serialize quiz questions: {e}")))?;
        sqlx::query(
            r#"
            INSERT INTO study_quizzes (
                quiz_id, notebook_id, title, questions,
                last_score, last_total, attempts_count, created_at, updated_at
            )
            VALUES ($1, $2, $3, $4, NULL, NULL, 0, $5, $5)
            "#,
        )
        .bind(quiz.quiz_id)
        .bind(quiz.notebook_id)
        .bind(&quiz.title)
        .bind(questions_val)
        .bind(quiz.created_at)
        .execute(&self.pool)
        .await?;
        Ok(quiz)
    }

    async fn list_quizzes(&self, notebook_id: Uuid) -> Result<Vec<StudyQuiz>, ApiError> {
        if self.get_notebook(notebook_id).await?.is_none() {
            return Err(ApiError::NotFound(format!(
                "study notebook '{notebook_id}' not found"
            )));
        }
        let rows = sqlx::query(
            r#"
            SELECT quiz_id, notebook_id, title, questions,
                   last_score, last_total, attempts_count, created_at, updated_at
            FROM study_quizzes
            WHERE notebook_id = $1
            ORDER BY created_at DESC, quiz_id DESC
            "#,
        )
        .bind(notebook_id)
        .fetch_all(&self.pool)
        .await?;
        rows.iter().map(map_quiz_row).collect()
    }

    async fn submit_quiz(
        &self,
        quiz_id: Uuid,
        req: SubmitQuizRequest,
    ) -> Result<SubmitQuizResponse, ApiError> {
        let mut tx = self.pool.begin().await?;
        let row = sqlx::query(
            r#"
            SELECT quiz_id, notebook_id, title, questions,
                   last_score, last_total, attempts_count, created_at, updated_at
            FROM study_quizzes
            WHERE quiz_id = $1
            FOR UPDATE
            "#,
        )
        .bind(quiz_id)
        .fetch_optional(&mut *tx)
        .await?
        .ok_or_else(|| ApiError::NotFound(format!("study quiz '{quiz_id}' not found")))?;
        let quiz = map_quiz_row(&row)?;
        let graded = grade_quiz(&quiz, &req.answers)?;
        let now = Utc::now();
        sqlx::query(
            r#"
            UPDATE study_quizzes
            SET last_score = $2, last_total = $3, attempts_count = $4, updated_at = $5
            WHERE quiz_id = $1
            "#,
        )
        .bind(quiz_id)
        .bind(graded.score)
        .bind(graded.total)
        .bind(graded.attempts_count)
        .bind(now)
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;
        Ok(graded)
    }

    async fn create_audio_job(
        &self,
        notebook_id: Uuid,
        req: CreateAudioJobRequest,
    ) -> Result<StudyAudioJob, ApiError> {
        let notebook = self.get_notebook(notebook_id).await?.ok_or_else(|| {
            ApiError::NotFound(format!("study notebook '{notebook_id}' not found"))
        })?;
        if notebook.consent.status == StudyConsentStatus::Revoked {
            return Err(ApiError::Forbidden(
                "notebook consent is revoked; study-audio job creation is blocked".to_string(),
            ));
        }

        let all_sources = self.list_sources(notebook_id).await?;
        let mut sources: Vec<StudySource> = all_sources
            .into_iter()
            .filter(|s| s.consent.local_retrieval_block_reason().is_none())
            .collect();
        sources.sort_by(|a, b| {
            a.created_at
                .cmp(&b.created_at)
                .then_with(|| a.source_id.cmp(&b.source_id))
        });
        let source_ids: Vec<Uuid> = sources.iter().map(|s| s.source_id).collect();
        let chunks: Vec<StudySourceChunk> = if source_ids.is_empty() {
            Vec::new()
        } else {
            let chunk_rows = sqlx::query(
                r#"
                SELECT chunk_id, source_id, notebook_id, chunk_index, content,
                       page_number, timestamp_ms, content_hash, created_at
                FROM study_source_chunks
                WHERE notebook_id = $1 AND source_id = ANY($2)
                ORDER BY created_at ASC, chunk_index ASC
                "#,
            )
            .bind(notebook_id)
            .bind(&source_ids)
            .fetch_all(&self.pool)
            .await?;
            chunk_rows
                .iter()
                .map(map_chunk_row)
                .collect::<Result<_, _>>()?
        };
        let notes = self.list_notes(Some(notebook_id)).await?;

        let job = build_study_audio_job_locally(&notebook, &sources, &chunks, &notes, &req)?;
        let citations_val = serde_json::to_value(&job.citations)
            .map_err(|e| ApiError::Internal(format!("failed to serialize citations: {e}")))?;
        sqlx::query(
            r#"
            INSERT INTO study_audio_jobs (
                audio_job_id, notebook_id, title, format, language, status,
                script_text, citations, estimated_duration_secs, uses_external_ai,
                created_at, updated_at
            )
            VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, FALSE, $10, $10)
            "#,
        )
        .bind(job.audio_job_id)
        .bind(job.notebook_id)
        .bind(&job.title)
        .bind(job.format.as_str())
        .bind(&job.language)
        .bind(job.status.as_str())
        .bind(&job.script_text)
        .bind(citations_val)
        .bind(job.estimated_duration_secs)
        .bind(job.created_at)
        .execute(&self.pool)
        .await?;
        Ok(job)
    }

    async fn list_audio_jobs(&self, notebook_id: Uuid) -> Result<Vec<StudyAudioJob>, ApiError> {
        if self.get_notebook(notebook_id).await?.is_none() {
            return Err(ApiError::NotFound(format!(
                "study notebook '{notebook_id}' not found"
            )));
        }
        let rows = sqlx::query(
            r#"
            SELECT audio_job_id, notebook_id, title, format, language, status,
                   script_text, citations, estimated_duration_secs, uses_external_ai,
                   created_at, updated_at
            FROM study_audio_jobs
            WHERE notebook_id = $1
            ORDER BY created_at DESC, audio_job_id DESC
            "#,
        )
        .bind(notebook_id)
        .fetch_all(&self.pool)
        .await?;
        rows.iter().map(map_audio_job_row).collect()
    }

    async fn update_audio_job_status(
        &self,
        audio_job_id: Uuid,
        req: UpdateAudioJobStatusRequest,
    ) -> Result<StudyAudioJob, ApiError> {
        let now = Utc::now();
        let row = sqlx::query(
            r#"
            UPDATE study_audio_jobs
            SET status = $2, updated_at = $3
            WHERE audio_job_id = $1
            RETURNING audio_job_id, notebook_id, title, format, language, status,
                      script_text, citations, estimated_duration_secs, uses_external_ai,
                      created_at, updated_at
            "#,
        )
        .bind(audio_job_id)
        .bind(req.status.as_str())
        .bind(now)
        .fetch_optional(&self.pool)
        .await?
        .ok_or_else(|| ApiError::NotFound(format!("study audio job '{audio_job_id}' not found")))?;
        map_audio_job_row(&row)
    }

    async fn create_note(&self, req: CreateNoteRequest) -> Result<StudyNote, ApiError> {
        let title = normalize_non_empty(&req.title, "note title")?;
        let body = normalize_non_empty(&req.body, "note body")?;
        let tags = normalize_tags(&req.tags);
        let source_reference = normalize_optional(req.source_reference.as_deref());
        let note_id = Uuid::new_v4();
        let now = Utc::now();

        if let Some(nb_id) = req.notebook_id {
            let notebook = self
                .get_notebook(nb_id)
                .await?
                .ok_or_else(|| ApiError::NotFound(format!("study notebook '{nb_id}' not found")))?;
            if notebook.consent.status == StudyConsentStatus::Revoked {
                return Err(ApiError::Forbidden(
                    "notebook consent is revoked; adding notes is blocked".to_string(),
                ));
            }
        }

        let row = sqlx::query(
            r#"
            INSERT INTO study_notes (note_id, notebook_id, source_reference, title, body, tags, created_at, updated_at)
            VALUES ($1, $2, $3, $4, $5, $6, $7, $7)
            RETURNING note_id, notebook_id, source_reference, title, body, tags, created_at, updated_at
            "#,
        )
        .bind(note_id)
        .bind(req.notebook_id)
        .bind(&source_reference)
        .bind(&title)
        .bind(&body)
        .bind(&tags)
        .bind(now)
        .fetch_one(&self.pool)
        .await?;
        map_note_row(&row)
    }

    async fn list_notes(&self, notebook_id: Option<Uuid>) -> Result<Vec<StudyNote>, ApiError> {
        let mut qb: QueryBuilder<Postgres> = QueryBuilder::new(
            r#"
            SELECT note_id, notebook_id, source_reference, title, body, tags, created_at, updated_at
            FROM study_notes
            "#,
        );
        if let Some(filter_id) = notebook_id {
            qb.push(" WHERE notebook_id = ");
            qb.push_bind(filter_id);
        }
        qb.push(" ORDER BY created_at DESC, note_id ASC");
        let rows = qb.build().fetch_all(&self.pool).await?;
        rows.iter().map(map_note_row).collect()
    }

    async fn get_note(&self, note_id: Uuid) -> Result<Option<StudyNote>, ApiError> {
        let row = sqlx::query(
            r#"
            SELECT note_id, notebook_id, source_reference, title, body, tags, created_at, updated_at
            FROM study_notes
            WHERE note_id = $1
            "#,
        )
        .bind(note_id)
        .fetch_optional(&self.pool)
        .await?;
        row.as_ref().map(map_note_row).transpose()
    }

    async fn create_card(&self, req: CreateCardRequest) -> Result<StudyCard, ApiError> {
        let front = normalize_non_empty(&req.front, "card front")?;
        let back = normalize_non_empty(&req.back, "card back")?;
        let tags = normalize_tags(&req.tags);
        let now = Utc::now();
        let due_on = req.due_on.unwrap_or_else(|| now.date_naive());

        if let Some(note_id) = req.note_id {
            let exists = sqlx::query("SELECT 1 FROM study_notes WHERE note_id = $1")
                .bind(note_id)
                .fetch_optional(&self.pool)
                .await?;
            if exists.is_none() {
                return Err(ApiError::NotFound(format!(
                    "study note '{note_id}' not found"
                )));
            }
        }

        let card_id = Uuid::new_v4();
        let row = sqlx::query(
            r#"
            INSERT INTO study_cards (
                card_id, note_id, front, back, tags,
                stability_days, difficulty, reps, lapses, last_interval_days,
                due_on, last_reviewed_at, created_at, updated_at
            )
            VALUES ($1, $2, $3, $4, $5, $6, $7, 0, 0, 0, $8, NULL, $9, $9)
            RETURNING
                card_id, note_id, front, back, tags,
                stability_days, difficulty, reps, lapses, last_interval_days,
                due_on, last_reviewed_at, created_at, updated_at
            "#,
        )
        .bind(card_id)
        .bind(req.note_id)
        .bind(&front)
        .bind(&back)
        .bind(&tags)
        .bind(INITIAL_STABILITY_DAYS)
        .bind(INITIAL_DIFFICULTY)
        .bind(due_on)
        .bind(now)
        .fetch_one(&self.pool)
        .await?;
        map_card_row(&row)
    }

    async fn list_cards(&self, note_id: Option<Uuid>) -> Result<Vec<StudyCard>, ApiError> {
        let mut qb: QueryBuilder<Postgres> = QueryBuilder::new(
            r#"
            SELECT
                card_id, note_id, front, back, tags,
                stability_days, difficulty, reps, lapses, last_interval_days,
                due_on, last_reviewed_at, created_at, updated_at
            FROM study_cards
            "#,
        );
        if let Some(filter_id) = note_id {
            qb.push(" WHERE note_id = ");
            qb.push_bind(filter_id);
        }
        qb.push(" ORDER BY created_at ASC, card_id ASC");
        let rows = qb.build().fetch_all(&self.pool).await?;
        rows.iter().map(map_card_row).collect()
    }

    async fn get_card(&self, card_id: Uuid) -> Result<Option<StudyCard>, ApiError> {
        let row = sqlx::query(
            r#"
            SELECT
                card_id, note_id, front, back, tags,
                stability_days, difficulty, reps, lapses, last_interval_days,
                due_on, last_reviewed_at, created_at, updated_at
            FROM study_cards
            WHERE card_id = $1
            "#,
        )
        .bind(card_id)
        .fetch_optional(&self.pool)
        .await?;
        row.as_ref().map(map_card_row).transpose()
    }

    async fn get_review_queue(
        &self,
        as_of: NaiveDate,
        limit: usize,
    ) -> Result<ReviewQueueResponse, ApiError> {
        let rows = sqlx::query(
            r#"
            SELECT
                card_id, note_id, front, back, tags,
                stability_days, difficulty, reps, lapses, last_interval_days,
                due_on, last_reviewed_at, created_at, updated_at
            FROM study_cards
            WHERE due_on <= $1
            ORDER BY due_on ASC, lapses DESC, created_at ASC, card_id ASC
            LIMIT $2
            "#,
        )
        .bind(as_of)
        .bind(limit as i64)
        .fetch_all(&self.pool)
        .await?;
        let cards: Vec<StudyCard> = rows.iter().map(map_card_row).collect::<Result<_, _>>()?;
        Ok(ReviewQueueResponse {
            as_of,
            due_count: cards.len(),
            cards,
        })
    }

    async fn record_review(
        &self,
        card_id: Uuid,
        req: RecordReviewRequest,
    ) -> Result<RecordReviewResponse, ApiError> {
        let mut tx = self.pool.begin().await?;
        let existing_row = sqlx::query(
            r#"
            SELECT
                card_id, note_id, front, back, tags,
                stability_days, difficulty, reps, lapses, last_interval_days,
                due_on, last_reviewed_at, created_at, updated_at
            FROM study_cards
            WHERE card_id = $1
            FOR UPDATE
            "#,
        )
        .bind(card_id)
        .fetch_optional(&mut *tx)
        .await?;
        let existing = match existing_row {
            Some(row) => map_card_row(&row)?,
            None => {
                return Err(ApiError::NotFound(format!(
                    "study card '{card_id}' not found"
                )));
            }
        };

        let now = Utc::now();
        let reviewed_on = req.reviewed_on.unwrap_or_else(|| now.date_naive());
        let previous_interval_days = existing.last_interval_days;
        let scheduled = schedule_review(
            ScheduleState {
                stability_days: existing.stability_days,
                difficulty: existing.difficulty,
                reps: existing.reps,
                lapses: existing.lapses,
                last_interval_days: existing.last_interval_days,
            },
            req.outcome,
            reviewed_on,
        );

        let updated_row = sqlx::query(
            r#"
            UPDATE study_cards
            SET
                stability_days = $2,
                difficulty = $3,
                reps = $4,
                lapses = $5,
                last_interval_days = $6,
                due_on = $7,
                last_reviewed_at = $8,
                updated_at = $8
            WHERE card_id = $1
            RETURNING
                card_id, note_id, front, back, tags,
                stability_days, difficulty, reps, lapses, last_interval_days,
                due_on, last_reviewed_at, created_at, updated_at
            "#,
        )
        .bind(card_id)
        .bind(scheduled.stability_days)
        .bind(scheduled.difficulty)
        .bind(scheduled.reps)
        .bind(scheduled.lapses)
        .bind(scheduled.next_interval_days)
        .bind(scheduled.next_due_on)
        .bind(now)
        .fetch_one(&mut *tx)
        .await?;
        let card = map_card_row(&updated_row)?;

        let review_id = Uuid::new_v4();
        let review_row = sqlx::query(
            r#"
            INSERT INTO study_reviews (
                review_id, card_id, outcome, reviewed_on,
                previous_interval_days, next_interval_days, next_due_on,
                stability_days, difficulty, explanation, reviewed_at
            )
            VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11)
            RETURNING
                review_id, card_id, outcome, reviewed_on,
                previous_interval_days, next_interval_days, next_due_on,
                stability_days, difficulty, explanation, reviewed_at
            "#,
        )
        .bind(review_id)
        .bind(card_id)
        .bind(req.outcome.as_str())
        .bind(reviewed_on)
        .bind(previous_interval_days)
        .bind(scheduled.next_interval_days)
        .bind(scheduled.next_due_on)
        .bind(scheduled.stability_days)
        .bind(scheduled.difficulty)
        .bind(&scheduled.explanation)
        .bind(now)
        .fetch_one(&mut *tx)
        .await?;
        let review = map_review_row(&review_row)?;

        tx.commit().await?;
        Ok(RecordReviewResponse { review, card })
    }

    async fn list_card_reviews(&self, card_id: Uuid) -> Result<Vec<StudyReview>, ApiError> {
        let exists = sqlx::query("SELECT 1 FROM study_cards WHERE card_id = $1")
            .bind(card_id)
            .fetch_optional(&self.pool)
            .await?;
        if exists.is_none() {
            return Err(ApiError::NotFound(format!(
                "study card '{card_id}' not found"
            )));
        }

        let rows = sqlx::query(
            r#"
            SELECT
                review_id, card_id, outcome, reviewed_on,
                previous_interval_days, next_interval_days, next_due_on,
                stability_days, difficulty, explanation, reviewed_at
            FROM study_reviews
            WHERE card_id = $1
            ORDER BY reviewed_at DESC, review_id DESC
            "#,
        )
        .bind(card_id)
        .fetch_all(&self.pool)
        .await?;
        rows.iter().map(map_review_row).collect()
    }

    async fn search(&self, query: SearchQuery) -> Result<SearchResponse, ApiError> {
        let (q, tag, limit) = normalize_search_query(&query)?;
        let pattern = q.as_deref().map(escape_like);

        let mut note_qb: QueryBuilder<Postgres> = QueryBuilder::new(
            r#"
            SELECT note_id, notebook_id, source_reference, title, body, tags, created_at, updated_at
            FROM study_notes
            WHERE TRUE
            "#,
        );
        if let Some(ref pat) = pattern {
            note_qb.push(" AND (title ILIKE ");
            note_qb.push_bind(pat.clone());
            note_qb.push(" ESCAPE '\\' OR body ILIKE ");
            note_qb.push_bind(pat.clone());
            note_qb.push(" ESCAPE '\\' OR EXISTS (SELECT 1 FROM unnest(tags) AS t WHERE t ILIKE ");
            note_qb.push_bind(pat.clone());
            note_qb.push(" ESCAPE '\\'))");
        }
        if let Some(ref tag_filter) = tag {
            note_qb.push(" AND EXISTS (SELECT 1 FROM unnest(tags) AS t WHERE t = ");
            note_qb.push_bind(tag_filter.clone());
            note_qb.push(")");
        }
        note_qb.push(" ORDER BY created_at DESC, note_id ASC LIMIT ");
        note_qb.push_bind(limit as i64);
        let note_rows = note_qb.build().fetch_all(&self.pool).await?;
        let notes: Vec<StudyNote> = note_rows
            .iter()
            .map(map_note_row)
            .collect::<Result<_, _>>()?;

        let mut card_qb: QueryBuilder<Postgres> = QueryBuilder::new(
            r#"
            SELECT
                card_id, note_id, front, back, tags,
                stability_days, difficulty, reps, lapses, last_interval_days,
                due_on, last_reviewed_at, created_at, updated_at
            FROM study_cards
            WHERE TRUE
            "#,
        );
        if let Some(ref pat) = pattern {
            card_qb.push(" AND (front ILIKE ");
            card_qb.push_bind(pat.clone());
            card_qb.push(" ESCAPE '\\' OR back ILIKE ");
            card_qb.push_bind(pat.clone());
            card_qb.push(" ESCAPE '\\' OR EXISTS (SELECT 1 FROM unnest(tags) AS t WHERE t ILIKE ");
            card_qb.push_bind(pat.clone());
            card_qb.push(" ESCAPE '\\'))");
        }
        if let Some(ref tag_filter) = tag {
            card_qb.push(" AND EXISTS (SELECT 1 FROM unnest(tags) AS t WHERE t = ");
            card_qb.push_bind(tag_filter.clone());
            card_qb.push(")");
        }
        card_qb.push(" ORDER BY created_at DESC, card_id ASC LIMIT ");
        card_qb.push_bind(limit as i64);
        let card_rows = card_qb.build().fetch_all(&self.pool).await?;
        let cards: Vec<StudyCard> = card_rows
            .iter()
            .map(map_card_row)
            .collect::<Result<_, _>>()?;

        Ok(SearchResponse {
            query: q,
            tag,
            notes,
            cards,
        })
    }
}
