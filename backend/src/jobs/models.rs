/*
[PT-BR]: Modelos de dados para trabalhos fotográficos, estados do fluxo Svitanok e sugestões de IA desabilitadas por padrão.
[EN-GB]: Data models for photography jobs, Svitanok workflow states, and disabled-by-default AI suggestions.
[AI-CTX]:
@llm-context: Svitanok job domain models at backend/src/jobs/models.rs.
@llm-invariant: Enforces explicit workflow states (scheduled -> photographed -> selection_sent -> client_chose -> delivered, plus cancelled from non-final states); zero payments, zero photo files, zero personal/client/work data.
@llm-workflow: Defines request/response JSON contracts for the /api/v1/jobs API slice.
*/

use chrono::{DateTime, NaiveDate, Utc};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum JobState {
    Scheduled,
    Photographed,
    SelectionSent,
    ClientChose,
    Delivered,
    Cancelled,
}

impl JobState {
    pub fn as_str(&self) -> &'static str {
        match self {
            JobState::Scheduled => "scheduled",
            JobState::Photographed => "photographed",
            JobState::SelectionSent => "selection_sent",
            JobState::ClientChose => "client_chose",
            JobState::Delivered => "delivered",
            JobState::Cancelled => "cancelled",
        }
    }

    pub fn from_str_checked(value: &str) -> Result<Self, String> {
        match value {
            "scheduled" => Ok(JobState::Scheduled),
            "photographed" => Ok(JobState::Photographed),
            "selection_sent" => Ok(JobState::SelectionSent),
            "client_chose" => Ok(JobState::ClientChose),
            "delivered" => Ok(JobState::Delivered),
            "cancelled" => Ok(JobState::Cancelled),
            other => Err(format!("unsupported job state: {other}")),
        }
    }

    pub fn is_final(&self) -> bool {
        matches!(self, JobState::Delivered | JobState::Cancelled)
    }

    pub fn can_transition_to(&self, next: JobState) -> bool {
        matches!(
            (self, next),
            (JobState::Scheduled, JobState::Photographed)
                | (JobState::Photographed, JobState::SelectionSent)
                | (JobState::SelectionSent, JobState::ClientChose)
                | (JobState::ClientChose, JobState::Delivered)
                | (JobState::Scheduled, JobState::Cancelled)
                | (JobState::Photographed, JobState::Cancelled)
                | (JobState::SelectionSent, JobState::Cancelled)
                | (JobState::ClientChose, JobState::Cancelled)
        )
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PhotographyJob {
    pub job_id: Uuid,
    pub job_code: String,
    pub title: String,
    pub notes: String,
    pub state: JobState,
    pub scheduled_at: DateTime<Utc>,
    pub reservation_id: Option<Uuid>,
    pub gallery_id: Option<String>,
    pub photographed_at: Option<DateTime<Utc>>,
    pub selection_sent_at: Option<DateTime<Utc>>,
    pub client_chose_at: Option<DateTime<Utc>>,
    pub delivered_at: Option<DateTime<Utc>>,
    pub cancelled_at: Option<DateTime<Utc>>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct CreateJobRequest {
    pub job_code: String,
    pub title: String,
    #[serde(default)]
    pub notes: Option<String>,
    pub scheduled_at: DateTime<Utc>,
    #[serde(default)]
    pub reservation_id: Option<Uuid>,
    #[serde(default)]
    pub gallery_id: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct TransitionJobRequest {
    pub target_state: JobState,
    #[serde(default)]
    pub gallery_id: Option<String>,
    #[serde(default)]
    pub notes: Option<String>,
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct ListJobsQuery {
    #[serde(default)]
    pub state: Option<JobState>,
    #[serde(default)]
    pub date: Option<NaiveDate>,
    #[serde(default)]
    pub from: Option<DateTime<Utc>>,
    #[serde(default)]
    pub to: Option<DateTime<Utc>>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct JobAiSuggestionRequest {
    #[serde(default)]
    pub job_id: Option<Uuid>,
    #[serde(default)]
    pub state: Option<JobState>,
    #[serde(default)]
    pub goal: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct JobAiSuggestionResponse {
    pub provider: String,
    pub model: String,
    pub suggestion: String,
}
