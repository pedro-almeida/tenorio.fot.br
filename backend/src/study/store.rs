/*
[PT-BR]: Contrato de armazenamento StudyStore, validação compartilhada e implementação em memória do módulo de estudos do Svitlo.
[EN-GB]: StudyStore storage trait, shared validation helpers, and in-memory adapter for the Svitlo study module.
[AI-CTX]:
@llm-context: Study storage abstraction at backend/src/study/store.rs.
@llm-invariant: Keeps InMemoryStudyStore and PgStudyStore semantically identical; enforces non-empty text, normalized tags, and valid search queries.
@llm-workflow: Supports notes, cards, today's due queue, explainable review recording, review history, and simple search.
*/

use std::cmp::Reverse;
use std::collections::HashMap;
use std::sync::Arc;

use async_trait::async_trait;
use chrono::{NaiveDate, Utc};
use tokio::sync::RwLock;
use uuid::Uuid;

use crate::error::ApiError;
use crate::study::models::{
    CreateCardRequest, CreateNoteRequest, CreateNotebookRequest, LocalSynthesisRequest,
    RecordReviewRequest, RecordReviewResponse, ReviewQueueResponse, SearchQuery, SearchResponse,
    StudyCard, StudyConsentMetadata, StudyConsentStatus, StudyNote, StudyNotebook, StudyReview,
    StudySourceMetadata, StudySourceOrigin, StudySynthesisSnapshot, UpdateNotebookConsentRequest,
};
use crate::study::scheduler::{
    schedule_review, ScheduleState, INITIAL_DIFFICULTY, INITIAL_STABILITY_DAYS,
};
use crate::study::synthesis::synthesize_notebook_locally;

pub const DEFAULT_QUEUE_LIMIT: usize = 50;
pub const DEFAULT_SEARCH_LIMIT: usize = 50;
pub const MAX_LIMIT: usize = 200;

#[async_trait]
pub trait StudyStore: Send + Sync {
    async fn create_notebook(
        &self,
        req: CreateNotebookRequest,
        created_by: Option<Uuid>,
    ) -> Result<StudyNotebook, ApiError>;
    async fn list_notebooks(&self) -> Result<Vec<StudyNotebook>, ApiError>;
    async fn get_notebook(&self, notebook_id: Uuid) -> Result<Option<StudyNotebook>, ApiError>;
    async fn update_notebook_consent(
        &self,
        notebook_id: Uuid,
        req: UpdateNotebookConsentRequest,
    ) -> Result<StudyNotebook, ApiError>;
    async fn synthesize_notebook(
        &self,
        notebook_id: Uuid,
        req: LocalSynthesisRequest,
    ) -> Result<StudySynthesisSnapshot, ApiError>;
    async fn list_notebook_syntheses(
        &self,
        notebook_id: Uuid,
    ) -> Result<Vec<StudySynthesisSnapshot>, ApiError>;

    async fn create_note(&self, req: CreateNoteRequest) -> Result<StudyNote, ApiError>;
    async fn list_notes(&self, notebook_id: Option<Uuid>) -> Result<Vec<StudyNote>, ApiError>;
    async fn get_note(&self, note_id: Uuid) -> Result<Option<StudyNote>, ApiError>;

    async fn create_card(&self, req: CreateCardRequest) -> Result<StudyCard, ApiError>;
    async fn list_cards(&self, note_id: Option<Uuid>) -> Result<Vec<StudyCard>, ApiError>;
    async fn get_card(&self, card_id: Uuid) -> Result<Option<StudyCard>, ApiError>;

    async fn get_review_queue(
        &self,
        as_of: NaiveDate,
        limit: usize,
    ) -> Result<ReviewQueueResponse, ApiError>;
    async fn record_review(
        &self,
        card_id: Uuid,
        req: RecordReviewRequest,
    ) -> Result<RecordReviewResponse, ApiError>;
    async fn list_card_reviews(&self, card_id: Uuid) -> Result<Vec<StudyReview>, ApiError>;

    async fn search(&self, query: SearchQuery) -> Result<SearchResponse, ApiError>;
}

pub fn normalize_non_empty(value: &str, field: &str) -> Result<String, ApiError> {
    let trimmed = value.trim();
    if trimmed.is_empty() {
        return Err(ApiError::BadRequest(format!("{field} must not be empty")));
    }
    Ok(trimmed.to_string())
}

pub fn normalize_optional(value: Option<&str>) -> Option<String> {
    value
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
}

pub fn validate_notebook_source_and_consent(
    source: &StudySourceMetadata,
    consent_status: StudyConsentStatus,
    contains_personal_data: bool,
) -> Result<StudySourceMetadata, ApiError> {
    let reference = normalize_non_empty(&source.reference, "source.reference")?;
    let license = normalize_optional(source.license.as_deref());
    if contains_personal_data {
        return Err(ApiError::BadRequest(
            "study notebooks must not contain personal or client data".to_string(),
        ));
    }
    if source.origin == StudySourceOrigin::ExplicitThirdPartyConsent
        && consent_status == StudyConsentStatus::SelfAuthored
    {
        return Err(ApiError::BadRequest(
            "third-party source origin cannot use self_authored consent status".to_string(),
        ));
    }
    Ok(StudySourceMetadata {
        origin: source.origin,
        reference,
        license,
    })
}

pub fn normalize_tags(tags: &[String]) -> Vec<String> {
    let mut normalized = Vec::new();
    for raw in tags {
        let tag = raw.trim().to_ascii_lowercase();
        if !tag.is_empty() && !normalized.contains(&tag) {
            normalized.push(tag);
        }
    }
    normalized
}

pub fn normalize_limit(limit: Option<usize>, default: usize, max: usize) -> usize {
    limit.unwrap_or(default).clamp(1, max)
}

pub fn normalize_search_query(
    query: &SearchQuery,
) -> Result<(Option<String>, Option<String>, usize), ApiError> {
    let q = query
        .q
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);
    let tag = query
        .tag
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| s.to_ascii_lowercase());
    if q.is_none() && tag.is_none() {
        return Err(ApiError::BadRequest(
            "provide at least one of 'q' or 'tag' query parameters".to_string(),
        ));
    }
    let limit = normalize_limit(query.limit, DEFAULT_SEARCH_LIMIT, MAX_LIMIT);
    Ok((q, tag, limit))
}

#[derive(Default)]
struct MemoryState {
    notebooks: HashMap<Uuid, StudyNotebook>,
    syntheses: Vec<StudySynthesisSnapshot>,
    notes: HashMap<Uuid, StudyNote>,
    cards: HashMap<Uuid, StudyCard>,
    reviews: Vec<StudyReview>,
}

#[derive(Clone, Default)]
pub struct InMemoryStudyStore {
    inner: Arc<RwLock<MemoryState>>,
}

impl InMemoryStudyStore {
    pub fn new() -> Self {
        Self::default()
    }
}

#[async_trait]
impl StudyStore for InMemoryStudyStore {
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
        let now = Utc::now();
        let notebook = StudyNotebook {
            notebook_id: Uuid::new_v4(),
            title,
            description,
            source,
            consent: StudyConsentMetadata {
                status: req.consent_status,
                scope: req.consent_scope,
                contains_personal_data: req.contains_personal_data,
                recorded_at: now,
            },
            tags,
            created_by,
            created_at: now,
            updated_at: now,
        };
        self.inner
            .write()
            .await
            .notebooks
            .insert(notebook.notebook_id, notebook.clone());
        Ok(notebook)
    }

    async fn list_notebooks(&self) -> Result<Vec<StudyNotebook>, ApiError> {
        let state = self.inner.read().await;
        let mut notebooks: Vec<StudyNotebook> = state.notebooks.values().cloned().collect();
        notebooks.sort_by(|a, b| {
            b.created_at
                .cmp(&a.created_at)
                .then_with(|| a.notebook_id.cmp(&b.notebook_id))
        });
        Ok(notebooks)
    }

    async fn get_notebook(&self, notebook_id: Uuid) -> Result<Option<StudyNotebook>, ApiError> {
        Ok(self.inner.read().await.notebooks.get(&notebook_id).cloned())
    }

    async fn update_notebook_consent(
        &self,
        notebook_id: Uuid,
        req: UpdateNotebookConsentRequest,
    ) -> Result<StudyNotebook, ApiError> {
        let mut state = self.inner.write().await;
        let now = Utc::now();
        let notebook = state.notebooks.get_mut(&notebook_id).ok_or_else(|| {
            ApiError::NotFound(format!("study notebook '{notebook_id}' not found"))
        })?;
        let _ = validate_notebook_source_and_consent(
            &notebook.source,
            req.status,
            req.contains_personal_data,
        )?;
        notebook.consent = StudyConsentMetadata {
            status: req.status,
            scope: req.scope,
            contains_personal_data: req.contains_personal_data,
            recorded_at: now,
        };
        notebook.updated_at = now;
        Ok(notebook.clone())
    }

    async fn synthesize_notebook(
        &self,
        notebook_id: Uuid,
        req: LocalSynthesisRequest,
    ) -> Result<StudySynthesisSnapshot, ApiError> {
        let mut state = self.inner.write().await;
        let notebook = state.notebooks.get(&notebook_id).cloned().ok_or_else(|| {
            ApiError::NotFound(format!("study notebook '{notebook_id}' not found"))
        })?;
        let mut notes: Vec<StudyNote> = state
            .notes
            .values()
            .filter(|n| n.notebook_id == Some(notebook_id))
            .cloned()
            .collect();
        notes.sort_by(|a, b| {
            a.created_at
                .cmp(&b.created_at)
                .then_with(|| a.note_id.cmp(&b.note_id))
        });
        let cards: Vec<StudyCard> = state.cards.values().cloned().collect();
        let snapshot = synthesize_notebook_locally(&notebook, &notes, &cards, &req)?;
        state.syntheses.push(snapshot.clone());
        Ok(snapshot)
    }

    async fn list_notebook_syntheses(
        &self,
        notebook_id: Uuid,
    ) -> Result<Vec<StudySynthesisSnapshot>, ApiError> {
        let state = self.inner.read().await;
        let notebook = state.notebooks.get(&notebook_id).ok_or_else(|| {
            ApiError::NotFound(format!("study notebook '{notebook_id}' not found"))
        })?;
        if notebook.consent.status == StudyConsentStatus::Revoked {
            return Err(ApiError::Forbidden(
                "notebook consent is revoked; syntheses are blocked".to_string(),
            ));
        }
        let mut list: Vec<StudySynthesisSnapshot> = state
            .syntheses
            .iter()
            .filter(|s| s.notebook_id == notebook_id)
            .cloned()
            .collect();
        list.sort_by(|a, b| {
            b.created_at
                .cmp(&a.created_at)
                .then_with(|| b.synthesis_id.cmp(&a.synthesis_id))
        });
        Ok(list)
    }

    async fn create_note(&self, req: CreateNoteRequest) -> Result<StudyNote, ApiError> {
        let title = normalize_non_empty(&req.title, "note title")?;
        let body = normalize_non_empty(&req.body, "note body")?;
        let tags = normalize_tags(&req.tags);
        let source_reference = normalize_optional(req.source_reference.as_deref());
        let now = Utc::now();

        let mut state = self.inner.write().await;
        if let Some(nb_id) = req.notebook_id {
            let notebook = state
                .notebooks
                .get(&nb_id)
                .ok_or_else(|| ApiError::NotFound(format!("study notebook '{nb_id}' not found")))?;
            if notebook.consent.status == StudyConsentStatus::Revoked {
                return Err(ApiError::Forbidden(
                    "notebook consent is revoked; adding notes is blocked".to_string(),
                ));
            }
        }

        let note = StudyNote {
            note_id: Uuid::new_v4(),
            notebook_id: req.notebook_id,
            source_reference,
            title,
            body,
            tags,
            created_at: now,
            updated_at: now,
        };
        state.notes.insert(note.note_id, note.clone());
        Ok(note)
    }

    async fn list_notes(&self, notebook_id: Option<Uuid>) -> Result<Vec<StudyNote>, ApiError> {
        let state = self.inner.read().await;
        let mut notes: Vec<StudyNote> = state
            .notes
            .values()
            .filter(|n| match notebook_id {
                Some(filter_id) => n.notebook_id == Some(filter_id),
                None => true,
            })
            .cloned()
            .collect();
        notes.sort_by(|a, b| {
            b.created_at
                .cmp(&a.created_at)
                .then_with(|| a.note_id.cmp(&b.note_id))
        });
        Ok(notes)
    }

    async fn get_note(&self, note_id: Uuid) -> Result<Option<StudyNote>, ApiError> {
        Ok(self.inner.read().await.notes.get(&note_id).cloned())
    }

    async fn create_card(&self, req: CreateCardRequest) -> Result<StudyCard, ApiError> {
        let front = normalize_non_empty(&req.front, "card front")?;
        let back = normalize_non_empty(&req.back, "card back")?;
        let tags = normalize_tags(&req.tags);
        let now = Utc::now();
        let due_on = req.due_on.unwrap_or_else(|| now.date_naive());

        let mut state = self.inner.write().await;
        if let Some(note_id) = req.note_id {
            if !state.notes.contains_key(&note_id) {
                return Err(ApiError::NotFound(format!(
                    "study note '{note_id}' not found"
                )));
            }
        }

        let card = StudyCard {
            card_id: Uuid::new_v4(),
            note_id: req.note_id,
            front,
            back,
            tags,
            stability_days: INITIAL_STABILITY_DAYS,
            difficulty: INITIAL_DIFFICULTY,
            reps: 0,
            lapses: 0,
            last_interval_days: 0,
            due_on,
            last_reviewed_at: None,
            created_at: now,
            updated_at: now,
        };
        state.cards.insert(card.card_id, card.clone());
        Ok(card)
    }

    async fn list_cards(&self, note_id: Option<Uuid>) -> Result<Vec<StudyCard>, ApiError> {
        let state = self.inner.read().await;
        let mut cards: Vec<StudyCard> = state
            .cards
            .values()
            .filter(|card| match note_id {
                Some(filter_id) => card.note_id == Some(filter_id),
                None => true,
            })
            .cloned()
            .collect();
        cards.sort_by(|a, b| {
            a.created_at
                .cmp(&b.created_at)
                .then_with(|| a.card_id.cmp(&b.card_id))
        });
        Ok(cards)
    }

    async fn get_card(&self, card_id: Uuid) -> Result<Option<StudyCard>, ApiError> {
        Ok(self.inner.read().await.cards.get(&card_id).cloned())
    }

    async fn get_review_queue(
        &self,
        as_of: NaiveDate,
        limit: usize,
    ) -> Result<ReviewQueueResponse, ApiError> {
        let state = self.inner.read().await;
        let mut cards: Vec<StudyCard> = state
            .cards
            .values()
            .filter(|card| card.due_on <= as_of)
            .cloned()
            .collect();
        cards.sort_by(|a, b| {
            a.due_on
                .cmp(&b.due_on)
                .then_with(|| Reverse(a.lapses).cmp(&Reverse(b.lapses)))
                .then_with(|| a.created_at.cmp(&b.created_at))
                .then_with(|| a.card_id.cmp(&b.card_id))
        });
        cards.truncate(limit);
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
        let mut state = self.inner.write().await;
        let now = Utc::now();
        let reviewed_on = req.reviewed_on.unwrap_or_else(|| now.date_naive());

        let updated_card = {
            let card = state
                .cards
                .get_mut(&card_id)
                .ok_or_else(|| ApiError::NotFound(format!("study card '{card_id}' not found")))?;
            let previous_interval_days = card.last_interval_days;
            let scheduled = schedule_review(
                ScheduleState {
                    stability_days: card.stability_days,
                    difficulty: card.difficulty,
                    reps: card.reps,
                    lapses: card.lapses,
                    last_interval_days: card.last_interval_days,
                },
                req.outcome,
                reviewed_on,
            );
            card.stability_days = scheduled.stability_days;
            card.difficulty = scheduled.difficulty;
            card.reps = scheduled.reps;
            card.lapses = scheduled.lapses;
            card.last_interval_days = scheduled.next_interval_days;
            card.due_on = scheduled.next_due_on;
            card.last_reviewed_at = Some(now);
            card.updated_at = now;
            (card.clone(), previous_interval_days, scheduled)
        };

        let (card, previous_interval_days, scheduled) = updated_card;
        let review = StudyReview {
            review_id: Uuid::new_v4(),
            card_id,
            outcome: req.outcome,
            reviewed_on,
            previous_interval_days,
            next_interval_days: scheduled.next_interval_days,
            next_due_on: scheduled.next_due_on,
            stability_days: scheduled.stability_days,
            difficulty: scheduled.difficulty,
            explanation: scheduled.explanation,
            reviewed_at: now,
        };
        state.reviews.push(review.clone());
        Ok(RecordReviewResponse { review, card })
    }

    async fn list_card_reviews(&self, card_id: Uuid) -> Result<Vec<StudyReview>, ApiError> {
        let state = self.inner.read().await;
        if !state.cards.contains_key(&card_id) {
            return Err(ApiError::NotFound(format!(
                "study card '{card_id}' not found"
            )));
        }
        let mut reviews: Vec<StudyReview> = state
            .reviews
            .iter()
            .filter(|review| review.card_id == card_id)
            .cloned()
            .collect();
        reviews.sort_by(|a, b| {
            b.reviewed_at
                .cmp(&a.reviewed_at)
                .then_with(|| b.review_id.cmp(&a.review_id))
        });
        Ok(reviews)
    }

    async fn search(&self, query: SearchQuery) -> Result<SearchResponse, ApiError> {
        let (q, tag, limit) = normalize_search_query(&query)?;
        let q_lower = q.as_deref().map(str::to_lowercase);
        let state = self.inner.read().await;

        let mut notes: Vec<StudyNote> = state
            .notes
            .values()
            .filter(|note| {
                let text_match = match &q_lower {
                    Some(needle) => {
                        note.title.to_lowercase().contains(needle)
                            || note.body.to_lowercase().contains(needle)
                            || note.tags.iter().any(|t| t.to_lowercase().contains(needle))
                    }
                    None => true,
                };
                let tag_match = match &tag {
                    Some(needle) => note.tags.iter().any(|t| t == needle),
                    None => true,
                };
                text_match && tag_match
            })
            .cloned()
            .collect();
        notes.sort_by(|a, b| {
            b.created_at
                .cmp(&a.created_at)
                .then_with(|| a.note_id.cmp(&b.note_id))
        });
        notes.truncate(limit);

        let mut cards: Vec<StudyCard> = state
            .cards
            .values()
            .filter(|card| {
                let text_match = match &q_lower {
                    Some(needle) => {
                        card.front.to_lowercase().contains(needle)
                            || card.back.to_lowercase().contains(needle)
                            || card.tags.iter().any(|t| t.to_lowercase().contains(needle))
                    }
                    None => true,
                };
                let tag_match = match &tag {
                    Some(needle) => card.tags.iter().any(|t| t == needle),
                    None => true,
                };
                text_match && tag_match
            })
            .cloned()
            .collect();
        cards.sort_by(|a, b| {
            b.created_at
                .cmp(&a.created_at)
                .then_with(|| a.card_id.cmp(&b.card_id))
        });
        cards.truncate(limit);

        Ok(SearchResponse {
            query: q,
            tag,
            notes,
            cards,
        })
    }
}
