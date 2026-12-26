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
use crate::study::models::{
    CreateCardRequest, CreateNoteRequest, CreateNotebookRequest, LocalSynthesisRequest,
    RecordReviewRequest, RecordReviewResponse, ReviewOutcome, ReviewQueueResponse, SearchQuery,
    SearchResponse, StudyCard, StudyConsentMetadata, StudyConsentScope, StudyConsentStatus,
    StudyNote, StudyNotebook, StudyReview, StudySourceMetadata, StudySourceOrigin,
    StudySynthesisSnapshot, UpdateNotebookConsentRequest,
};
use crate::study::scheduler::{
    schedule_review, ScheduleState, INITIAL_DIFFICULTY, INITIAL_STABILITY_DAYS,
};
use crate::study::store::{
    normalize_non_empty, normalize_optional, normalize_search_query, normalize_tags,
    validate_notebook_source_and_consent, StudyStore,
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
