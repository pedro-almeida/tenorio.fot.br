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
    pub source_id: Option<Uuid>,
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

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StudySourceKind {
    Text,
    Markdown,
    Transcript,
    PdfExtract,
    AudioTranscript,
}

impl StudySourceKind {
    pub fn as_str(&self) -> &'static str {
        match self {
            StudySourceKind::Text => "text",
            StudySourceKind::Markdown => "markdown",
            StudySourceKind::Transcript => "transcript",
            StudySourceKind::PdfExtract => "pdf_extract",
            StudySourceKind::AudioTranscript => "audio_transcript",
        }
    }

    pub fn from_str_checked(value: &str) -> Result<Self, String> {
        match value {
            "text" => Ok(StudySourceKind::Text),
            "markdown" => Ok(StudySourceKind::Markdown),
            "transcript" => Ok(StudySourceKind::Transcript),
            "pdf_extract" => Ok(StudySourceKind::PdfExtract),
            "audio_transcript" => Ok(StudySourceKind::AudioTranscript),
            other => Err(format!("unsupported study source kind: {other}")),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StudySourceConsentScope {
    LocalStudyOnly,
    LocalSynthesisAllowed,
    AiCloudAllowed,
}

impl StudySourceConsentScope {
    pub fn as_str(&self) -> &'static str {
        match self {
            StudySourceConsentScope::LocalStudyOnly => "local_study_only",
            StudySourceConsentScope::LocalSynthesisAllowed => "local_synthesis_allowed",
            StudySourceConsentScope::AiCloudAllowed => "ai_cloud_allowed",
        }
    }

    pub fn from_str_checked(value: &str) -> Result<Self, String> {
        match value {
            "local_study_only" => Ok(StudySourceConsentScope::LocalStudyOnly),
            "local_synthesis_allowed" => Ok(StudySourceConsentScope::LocalSynthesisAllowed),
            "ai_cloud_allowed" => Ok(StudySourceConsentScope::AiCloudAllowed),
            other => Err(format!("unsupported source consent scope: {other}")),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StudySourceConsent {
    pub status: StudyConsentStatus,
    pub scope: StudySourceConsentScope,
    pub ai_cloud_consent_explicit: bool,
    pub contains_personal_data: bool,
    pub recorded_at: DateTime<Utc>,
}

impl StudySourceConsent {
    pub fn local_retrieval_block_reason(&self) -> Option<&'static str> {
        if self.contains_personal_data {
            return Some("source contains personal data and is blocked");
        }
        match self.status {
            StudyConsentStatus::Revoked => {
                Some("source consent is revoked; retrieval and synthesis are blocked")
            }
            StudyConsentStatus::PendingVerification => {
                Some("source consent is pending verification; retrieval and synthesis are blocked")
            }
            StudyConsentStatus::SelfAuthored | StudyConsentStatus::ExplicitConsentRecorded => None,
        }
    }

    pub fn ai_cloud_block_reason(&self) -> Option<&'static str> {
        if let Some(reason) = self.local_retrieval_block_reason() {
            return Some(reason);
        }
        if !self.ai_cloud_consent_explicit {
            return Some(
                "explicit source consent (ai_cloud_consent_explicit=true) is required before any AI/cloud use",
            );
        }
        if self.scope != StudySourceConsentScope::AiCloudAllowed {
            return Some("source consent scope must be 'ai_cloud_allowed' before any AI/cloud use");
        }
        None
    }
}

#[derive(Debug, Clone, Deserialize)]
pub struct CreateSourceRequest {
    pub title: String,
    #[serde(default = "default_source_kind")]
    pub source_kind: StudySourceKind,
    pub origin: StudySourceOrigin,
    pub reference: String,
    #[serde(default)]
    pub license: Option<String>,
    pub content: String,
    pub consent_status: StudyConsentStatus,
    pub consent_scope: StudySourceConsentScope,
    #[serde(default)]
    pub ai_cloud_consent_explicit: bool,
    #[serde(default)]
    pub contains_personal_data: bool,
}

fn default_source_kind() -> StudySourceKind {
    StudySourceKind::Text
}

#[derive(Debug, Clone, Deserialize)]
pub struct UpdateSourceConsentRequest {
    pub status: StudyConsentStatus,
    pub scope: StudySourceConsentScope,
    #[serde(default)]
    pub ai_cloud_consent_explicit: bool,
    #[serde(default)]
    pub contains_personal_data: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StudySource {
    pub source_id: Uuid,
    pub notebook_id: Uuid,
    pub title: String,
    pub source_kind: StudySourceKind,
    pub origin: StudySourceOrigin,
    pub reference: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub license: Option<String>,
    pub content: String,
    pub content_hash: String,
    pub consent: StudySourceConsent,
    pub chunk_count: usize,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StudySourceChunk {
    pub chunk_id: Uuid,
    pub source_id: Uuid,
    pub notebook_id: Uuid,
    pub chunk_index: i32,
    pub content: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub page_number: Option<i32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub timestamp_ms: Option<i64>,
    pub content_hash: String,
    pub created_at: DateTime<Utc>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StudySourceWithChunks {
    pub source: StudySource,
    pub chunks: Vec<StudySourceChunk>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CitationRecord {
    pub citation_id: Uuid,
    pub source_id: Uuid,
    pub source_title: String,
    pub source_reference: String,
    pub chunk_id: Uuid,
    pub chunk_index: i32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub page_number: Option<i32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub timestamp_ms: Option<i64>,
    pub content_hash: String,
    pub excerpt: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DialogMode {
    LocalGrounded,
    AiCloudAssisted,
}

impl DialogMode {
    pub fn as_str(&self) -> &'static str {
        match self {
            DialogMode::LocalGrounded => "local_grounded",
            DialogMode::AiCloudAssisted => "ai_cloud_assisted",
        }
    }

    pub fn from_str_checked(value: &str) -> Result<Self, String> {
        match value {
            "local_grounded" => Ok(DialogMode::LocalGrounded),
            "ai_cloud_assisted" => Ok(DialogMode::AiCloudAssisted),
            other => Err(format!("unsupported dialog mode: {other}")),
        }
    }
}

#[derive(Debug, Clone, Deserialize)]
pub struct CreateDialogTurnRequest {
    pub question: String,
    #[serde(default)]
    pub source_ids: Vec<Uuid>,
    #[serde(default)]
    pub max_citations: Option<usize>,
    #[serde(default)]
    pub use_ai_cloud: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StudyDialogTurn {
    pub turn_id: Uuid,
    pub notebook_id: Uuid,
    pub question: String,
    pub answer: String,
    pub citations: Vec<CitationRecord>,
    pub mode: DialogMode,
    pub uses_external_ai: bool,
    pub engine: String,
    pub created_at: DateTime<Utc>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct QuizQuestion {
    pub question_id: Uuid,
    pub prompt: String,
    pub options: Vec<String>,
    pub correct_option_index: usize,
    pub explanation: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub citation: Option<CitationRecord>,
}

#[derive(Debug, Clone, Deserialize, Default)]
pub struct CreateQuizRequest {
    #[serde(default)]
    pub title: Option<String>,
    #[serde(default)]
    pub max_questions: Option<usize>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StudyQuiz {
    pub quiz_id: Uuid,
    pub notebook_id: Uuid,
    pub title: String,
    pub questions: Vec<QuizQuestion>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_score: Option<i32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_total: Option<i32>,
    pub attempts_count: i32,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct SubmitQuizRequest {
    pub answers: Vec<usize>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct QuizQuestionResult {
    pub question_id: Uuid,
    pub selected_index: usize,
    pub correct_option_index: usize,
    pub is_correct: bool,
    pub explanation: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub citation: Option<CitationRecord>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SubmitQuizResponse {
    pub quiz_id: Uuid,
    pub score: i32,
    pub total: i32,
    pub attempts_count: i32,
    pub results: Vec<QuizQuestionResult>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AudioJobFormat {
    Briefing,
    DialogueDuo,
    FlashcardDrill,
}

impl AudioJobFormat {
    pub fn as_str(&self) -> &'static str {
        match self {
            AudioJobFormat::Briefing => "briefing",
            AudioJobFormat::DialogueDuo => "dialogue_duo",
            AudioJobFormat::FlashcardDrill => "flashcard_drill",
        }
    }

    pub fn from_str_checked(value: &str) -> Result<Self, String> {
        match value {
            "briefing" => Ok(AudioJobFormat::Briefing),
            "dialogue_duo" => Ok(AudioJobFormat::DialogueDuo),
            "flashcard_drill" => Ok(AudioJobFormat::FlashcardDrill),
            other => Err(format!("unsupported audio job format: {other}")),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AudioJobStatus {
    Queued,
    ScriptReady,
    Completed,
    Cancelled,
}

impl AudioJobStatus {
    pub fn as_str(&self) -> &'static str {
        match self {
            AudioJobStatus::Queued => "queued",
            AudioJobStatus::ScriptReady => "script_ready",
            AudioJobStatus::Completed => "completed",
            AudioJobStatus::Cancelled => "cancelled",
        }
    }

    pub fn from_str_checked(value: &str) -> Result<Self, String> {
        match value {
            "queued" => Ok(AudioJobStatus::Queued),
            "script_ready" => Ok(AudioJobStatus::ScriptReady),
            "completed" => Ok(AudioJobStatus::Completed),
            "cancelled" => Ok(AudioJobStatus::Cancelled),
            other => Err(format!("unsupported audio job status: {other}")),
        }
    }
}

#[derive(Debug, Clone, Deserialize)]
pub struct CreateAudioJobRequest {
    #[serde(default)]
    pub title: Option<String>,
    #[serde(default = "default_audio_job_format")]
    pub format: AudioJobFormat,
    #[serde(default)]
    pub language: Option<String>,
}

fn default_audio_job_format() -> AudioJobFormat {
    AudioJobFormat::Briefing
}

#[derive(Debug, Clone, Deserialize)]
pub struct UpdateAudioJobStatusRequest {
    pub status: AudioJobStatus,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StudyAudioJob {
    pub audio_job_id: Uuid,
    pub notebook_id: Uuid,
    pub title: String,
    pub format: AudioJobFormat,
    pub language: String,
    pub status: AudioJobStatus,
    pub script_text: String,
    pub citations: Vec<CitationRecord>,
    pub estimated_duration_secs: i32,
    pub uses_external_ai: bool,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}
