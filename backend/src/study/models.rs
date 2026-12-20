/*
[PT-BR]: Modelos de dados para notas, cartões, revisões espaçadas, fila do dia, busca e sugestões de IA do Svitlo.
[EN-GB]: Data models for Svitlo study notes, flashcards, spaced reviews, today's queue, search, and AI suggestions.
[AI-CTX]:
@llm-context: Svitlo study domain models at backend/src/study/models.rs.
@llm-invariant: Uses explicit typed outcomes (correct/incorrect) and bounded scheduling fields; zero personal, client, or work data.
@llm-workflow: Defines request/response JSON contracts for the /api/v1/study API slice.
*/

use chrono::{DateTime, NaiveDate, Utc};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReviewOutcome {
    Correct,
    Incorrect,
}

impl ReviewOutcome {
    pub fn as_str(&self) -> &'static str {
        match self {
            ReviewOutcome::Correct => "correct",
            ReviewOutcome::Incorrect => "incorrect",
        }
    }

    pub fn from_str_checked(value: &str) -> Result<Self, String> {
        match value {
            "correct" => Ok(ReviewOutcome::Correct),
            "incorrect" => Ok(ReviewOutcome::Incorrect),
            other => Err(format!("unsupported review outcome: {other}")),
        }
    }
}

#[derive(Debug, Clone, Deserialize)]
pub struct CreateNoteRequest {
    pub title: String,
    pub body: String,
    #[serde(default)]
    pub tags: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StudyNote {
    pub note_id: Uuid,
    pub title: String,
    pub body: String,
    pub tags: Vec<String>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct CreateCardRequest {
    #[serde(default)]
    pub note_id: Option<Uuid>,
    pub front: String,
    pub back: String,
    #[serde(default)]
    pub tags: Vec<String>,
    #[serde(default)]
    pub due_on: Option<NaiveDate>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StudyCard {
    pub card_id: Uuid,
    pub note_id: Option<Uuid>,
    pub front: String,
    pub back: String,
    pub tags: Vec<String>,
    pub stability_days: f64,
    pub difficulty: f64,
    pub reps: i32,
    pub lapses: i32,
    pub last_interval_days: i32,
    pub due_on: NaiveDate,
    pub last_reviewed_at: Option<DateTime<Utc>>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ReviewQueueResponse {
    pub as_of: NaiveDate,
    pub due_count: usize,
    pub cards: Vec<StudyCard>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct RecordReviewRequest {
    pub outcome: ReviewOutcome,
    #[serde(default)]
    pub reviewed_on: Option<NaiveDate>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StudyReview {
    pub review_id: Uuid,
    pub card_id: Uuid,
    pub outcome: ReviewOutcome,
    pub reviewed_on: NaiveDate,
    pub previous_interval_days: i32,
    pub next_interval_days: i32,
    pub next_due_on: NaiveDate,
    pub stability_days: f64,
    pub difficulty: f64,
    pub explanation: String,
    pub reviewed_at: DateTime<Utc>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RecordReviewResponse {
    pub review: StudyReview,
    pub card: StudyCard,
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct SearchQuery {
    #[serde(default)]
    pub q: Option<String>,
    #[serde(default)]
    pub tag: Option<String>,
    #[serde(default)]
    pub limit: Option<usize>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SearchResponse {
    pub query: Option<String>,
    pub tag: Option<String>,
    pub notes: Vec<StudyNote>,
    pub cards: Vec<StudyCard>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct StudyAiSuggestionRequest {
    #[serde(default)]
    pub note_id: Option<Uuid>,
    #[serde(default)]
    pub topic: Option<String>,
    #[serde(default)]
    pub max_cards: Option<u8>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StudyAiSuggestionResponse {
    pub provider: String,
    pub model: String,
    pub suggestion: String,
}
