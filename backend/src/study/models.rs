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

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StudySourceOrigin {
    AuthorOriginal,
    PublicDomain,
    OpenLicense,
    ExplicitThirdPartyConsent,
}

impl StudySourceOrigin {
    pub fn as_str(&self) -> &'static str {
        match self {
            StudySourceOrigin::AuthorOriginal => "author_original",
            StudySourceOrigin::PublicDomain => "public_domain",
            StudySourceOrigin::OpenLicense => "open_license",
            StudySourceOrigin::ExplicitThirdPartyConsent => "explicit_third_party_consent",
        }
    }

    pub fn from_str_checked(value: &str) -> Result<Self, String> {
        match value {
            "author_original" => Ok(StudySourceOrigin::AuthorOriginal),
            "public_domain" => Ok(StudySourceOrigin::PublicDomain),
            "open_license" => Ok(StudySourceOrigin::OpenLicense),
            "explicit_third_party_consent" => Ok(StudySourceOrigin::ExplicitThirdPartyConsent),
            other => Err(format!("unsupported study source origin: {other}")),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StudyConsentStatus {
    SelfAuthored,
    ExplicitConsentRecorded,
    PendingVerification,
    Revoked,
}

impl StudyConsentStatus {
    pub fn as_str(&self) -> &'static str {
        match self {
            StudyConsentStatus::SelfAuthored => "self_authored",
            StudyConsentStatus::ExplicitConsentRecorded => "explicit_consent_recorded",
            StudyConsentStatus::PendingVerification => "pending_verification",
            StudyConsentStatus::Revoked => "revoked",
        }
    }

    pub fn from_str_checked(value: &str) -> Result<Self, String> {
        match value {
            "self_authored" => Ok(StudyConsentStatus::SelfAuthored),
            "explicit_consent_recorded" => Ok(StudyConsentStatus::ExplicitConsentRecorded),
            "pending_verification" => Ok(StudyConsentStatus::PendingVerification),
            "revoked" => Ok(StudyConsentStatus::Revoked),
            other => Err(format!("unsupported study consent status: {other}")),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StudyConsentScope {
    LocalStudyOnly,
    LocalSynthesisAllowed,
}

impl StudyConsentScope {
    pub fn as_str(&self) -> &'static str {
        match self {
            StudyConsentScope::LocalStudyOnly => "local_study_only",
            StudyConsentScope::LocalSynthesisAllowed => "local_synthesis_allowed",
        }
    }

    pub fn from_str_checked(value: &str) -> Result<Self, String> {
        match value {
            "local_study_only" => Ok(StudyConsentScope::LocalStudyOnly),
            "local_synthesis_allowed" => Ok(StudyConsentScope::LocalSynthesisAllowed),
            other => Err(format!("unsupported study consent scope: {other}")),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StudySourceMetadata {
    pub origin: StudySourceOrigin,
    pub reference: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub license: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StudyConsentMetadata {
    pub status: StudyConsentStatus,
    pub scope: StudyConsentScope,
    pub contains_personal_data: bool,
    pub recorded_at: DateTime<Utc>,
}

impl StudyConsentMetadata {
    pub fn can_synthesize_locally(&self) -> bool {
        self.synthesis_block_reason().is_none()
    }

    pub fn synthesis_block_reason(&self) -> Option<&'static str> {
        if self.contains_personal_data {
            return Some("notebook contains personal data and cannot be synthesized");
        }
        match self.status {
            StudyConsentStatus::Revoked => {
                Some("notebook consent is revoked; local synthesis is blocked")
            }
            StudyConsentStatus::PendingVerification => {
                Some("notebook consent is pending verification; local synthesis is blocked")
            }
            StudyConsentStatus::SelfAuthored | StudyConsentStatus::ExplicitConsentRecorded => {
                if self.scope != StudyConsentScope::LocalSynthesisAllowed {
                    Some("notebook consent scope allows local_study_only; local synthesis is blocked")
                } else {
                    None
                }
            }
        }
    }
}

#[derive(Debug, Clone, Deserialize)]
pub struct CreateNotebookRequest {
    pub title: String,
    #[serde(default)]
    pub description: String,
    pub source: StudySourceMetadata,
    pub consent_status: StudyConsentStatus,
    pub consent_scope: StudyConsentScope,
    #[serde(default)]
    pub contains_personal_data: bool,
    #[serde(default)]
    pub tags: Vec<String>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct UpdateNotebookConsentRequest {
    pub status: StudyConsentStatus,
    pub scope: StudyConsentScope,
    #[serde(default)]
    pub contains_personal_data: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StudyNotebook {
    pub notebook_id: Uuid,
    pub title: String,
    pub description: String,
    pub source: StudySourceMetadata,
    pub consent: StudyConsentMetadata,
    pub tags: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub created_by: Option<Uuid>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct CreateNoteRequest {
    pub title: String,
    pub body: String,
    #[serde(default)]
    pub tags: Vec<String>,
    #[serde(default)]
    pub notebook_id: Option<Uuid>,
    #[serde(default)]
    pub source_reference: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StudyNote {
    pub note_id: Uuid,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub notebook_id: Option<Uuid>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_reference: Option<String>,
    pub title: String,
    pub body: String,
    pub tags: Vec<String>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Deserialize, Default)]
pub struct LocalSynthesisRequest {
    #[serde(default)]
    pub focus_query: Option<String>,
    #[serde(default)]
    pub max_highlights: Option<usize>,
    #[serde(default)]
    pub max_card_drafts: Option<usize>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SynthesisTerm {
    pub term: String,
    pub occurrences: usize,
    pub note_ids: Vec<Uuid>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SynthesisHighlight {
    pub note_id: Uuid,
    pub note_title: String,
    pub source_reference: String,
    pub excerpt: String,
    pub matched_terms: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LocalCardDraft {
    pub source_note_id: Uuid,
    pub front: String,
    pub back: String,
    pub tags: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SynthesisCoverage {
    pub note_count: usize,
    pub linked_card_count: usize,
    pub uncovered_note_ids: Vec<Uuid>,
    pub unique_tags: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SynthesisProvenance {
    pub notebook_id: Uuid,
    pub source_origin: StudySourceOrigin,
    pub source_reference: String,
    pub consent_status: StudyConsentStatus,
    pub consent_scope: StudyConsentScope,
    pub uses_external_ai: bool,
    pub engine: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StudySynthesisSnapshot {
    pub synthesis_id: Uuid,
    pub notebook_id: Uuid,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub focus_query: Option<String>,
    pub key_terms: Vec<SynthesisTerm>,
    pub highlights: Vec<SynthesisHighlight>,
    pub card_drafts: Vec<LocalCardDraft>,
    pub coverage: SynthesisCoverage,
    pub provenance: SynthesisProvenance,
    pub created_at: DateTime<Utc>,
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
