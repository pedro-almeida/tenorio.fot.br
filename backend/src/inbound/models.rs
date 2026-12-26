/*
[PT-BR]: Modelos de dados para leads sintéticos de entrada Tenório, detecção de duplicidade, pipeline novo->qualificado->piloto->proposta, fila do operador e checklist de piloto.
[EN-GB]: Data models for Tenório synthetic inbound leads, duplicate detection, novo->qualificado->piloto->proposta pipeline, operator queue, and pilot onboarding checklist.
[AI-CTX]:
@llm-context: Inbound domain models at backend/src/inbound/models.rs.
@llm-invariant: Strict typed enums for source, interest, budget_band, and status; explicit consent_flag required before leaving novo; synthetic_ref only (zero real PII).
@llm-security: No contact fields (no phone, no email, no CPF, no external URLs).
*/

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LeadSource {
    SiteDireto,
    InstagramOrganico,
    IndicacaoLocal,
    PortfolioQr,
    DemoLocal,
}

impl LeadSource {
    pub fn as_str(&self) -> &'static str {
        match self {
            LeadSource::SiteDireto => "site_direto",
            LeadSource::InstagramOrganico => "instagram_organico",
            LeadSource::IndicacaoLocal => "indicacao_local",
            LeadSource::PortfolioQr => "portfolio_qr",
            LeadSource::DemoLocal => "demo_local",
        }
    }

    pub fn from_str_checked(value: &str) -> Result<Self, String> {
        match value {
            "site_direto" => Ok(LeadSource::SiteDireto),
            "instagram_organico" => Ok(LeadSource::InstagramOrganico),
            "indicacao_local" => Ok(LeadSource::IndicacaoLocal),
            "portfolio_qr" => Ok(LeadSource::PortfolioQr),
            "demo_local" => Ok(LeadSource::DemoLocal),
            other => Err(format!("unsupported lead source: {other}")),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LeadInterest {
    EnsaioEssencial,
    EnsaioCompleto,
    EnsaioPremium,
    PilotoZorya,
    PilotoSvitanok,
    PilotoCombinado,
}

impl LeadInterest {
    pub fn as_str(&self) -> &'static str {
        match self {
            LeadInterest::EnsaioEssencial => "ensaio_essencial",
            LeadInterest::EnsaioCompleto => "ensaio_completo",
            LeadInterest::EnsaioPremium => "ensaio_premium",
            LeadInterest::PilotoZorya => "piloto_zorya",
            LeadInterest::PilotoSvitanok => "piloto_svitanok",
            LeadInterest::PilotoCombinado => "piloto_combinado",
        }
    }

    pub fn from_str_checked(value: &str) -> Result<Self, String> {
        match value {
            "ensaio_essencial" => Ok(LeadInterest::EnsaioEssencial),
            "ensaio_completo" => Ok(LeadInterest::EnsaioCompleto),
            "ensaio_premium" => Ok(LeadInterest::EnsaioPremium),
            "piloto_zorya" => Ok(LeadInterest::PilotoZorya),
            "piloto_svitanok" => Ok(LeadInterest::PilotoSvitanok),
            "piloto_combinado" => Ok(LeadInterest::PilotoCombinado),
            other => Err(format!("unsupported lead interest: {other}")),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum BudgetBand {
    #[serde(rename = "ate_350")]
    Ate350,
    #[serde(rename = "entre_350_500")]
    Entre350500,
    #[serde(rename = "entre_500_800")]
    Entre500800,
    #[serde(rename = "acima_800")]
    Acima800,
    #[serde(rename = "piloto_sob_consulta")]
    PilotoSobConsulta,
}

impl BudgetBand {
    pub fn as_str(&self) -> &'static str {
        match self {
            BudgetBand::Ate350 => "ate_350",
            BudgetBand::Entre350500 => "entre_350_500",
            BudgetBand::Entre500800 => "entre_500_800",
            BudgetBand::Acima800 => "acima_800",
            BudgetBand::PilotoSobConsulta => "piloto_sob_consulta",
        }
    }

    pub fn from_str_checked(value: &str) -> Result<Self, String> {
        match value {
            "ate_350" => Ok(BudgetBand::Ate350),
            "entre_350_500" => Ok(BudgetBand::Entre350500),
            "entre_500_800" => Ok(BudgetBand::Entre500800),
            "acima_800" => Ok(BudgetBand::Acima800),
            "piloto_sob_consulta" => Ok(BudgetBand::PilotoSobConsulta),
            other => Err(format!("unsupported budget band: {other}")),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LeadStatus {
    Novo,
    Qualificado,
    Piloto,
    Proposta,
}

impl LeadStatus {
    pub fn as_str(&self) -> &'static str {
        match self {
            LeadStatus::Novo => "novo",
            LeadStatus::Qualificado => "qualificado",
            LeadStatus::Piloto => "piloto",
            LeadStatus::Proposta => "proposta",
        }
    }

    pub fn from_str_checked(value: &str) -> Result<Self, String> {
        match value {
            "novo" => Ok(LeadStatus::Novo),
            "qualificado" => Ok(LeadStatus::Qualificado),
            "piloto" => Ok(LeadStatus::Piloto),
            "proposta" => Ok(LeadStatus::Proposta),
            other => Err(format!("unsupported lead status: {other}")),
        }
    }

    /// Returns the strictly ordered next stage in `novo -> qualificado -> piloto -> proposta`.
    pub fn next_stage(&self) -> Option<LeadStatus> {
        match self {
            LeadStatus::Novo => Some(LeadStatus::Qualificado),
            LeadStatus::Qualificado => Some(LeadStatus::Piloto),
            LeadStatus::Piloto => Some(LeadStatus::Proposta),
            LeadStatus::Proposta => None,
        }
    }

    pub fn can_transition_to(&self, target: LeadStatus) -> bool {
        self.next_stage() == Some(target)
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PilotOnboardingChecklist {
    #[serde(default)]
    pub synthetic_scope_confirmed: bool,
    #[serde(default)]
    pub catalog_prices_reviewed: bool,
    #[serde(default)]
    pub local_demo_completed: bool,
    #[serde(default)]
    pub gallery_flow_validated: bool,
    #[serde(default)]
    pub success_criteria_agreed: bool,
    #[serde(default)]
    pub manual_handoff_ready: bool,
}

impl PilotOnboardingChecklist {
    pub const TOTAL_STEPS: usize = 6;

    pub fn completed_steps(&self) -> usize {
        [
            self.synthetic_scope_confirmed,
            self.catalog_prices_reviewed,
            self.local_demo_completed,
            self.gallery_flow_validated,
            self.success_criteria_agreed,
            self.manual_handoff_ready,
        ]
        .into_iter()
        .filter(|v| *v)
        .count()
    }

    pub fn is_ready(&self) -> bool {
        self.completed_steps() == Self::TOTAL_STEPS
    }
}

#[derive(Debug, Clone, Deserialize)]
pub struct CreateInboundLeadRequest {
    pub synthetic_ref: String,
    pub source: LeadSource,
    pub interest: LeadInterest,
    pub budget_band: BudgetBand,
    pub date_window: String,
    #[serde(default)]
    pub consent_flag: bool,
    #[serde(default)]
    pub notes: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct CheckDuplicateLeadRequest {
    pub synthetic_ref: String,
    pub interest: LeadInterest,
    pub date_window: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DuplicateCheckResponse {
    pub dedup_key: String,
    pub is_exact_duplicate: bool,
    pub exact_match_id: Option<Uuid>,
    pub possible_duplicate_ids: Vec<Uuid>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct TransitionLeadStatusRequest {
    pub target_status: LeadStatus,
}

#[derive(Debug, Clone, Deserialize)]
pub struct UpdateLeadConsentRequest {
    pub consent_flag: bool,
}

#[derive(Debug, Clone, Deserialize)]
pub struct UpdatePilotChecklistRequest {
    pub checklist: PilotOnboardingChecklist,
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct ListInboundLeadsQuery {
    #[serde(default)]
    pub status: Option<LeadStatus>,
    #[serde(default)]
    pub source: Option<LeadSource>,
    #[serde(default)]
    pub interest: Option<LeadInterest>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct InboundLead {
    pub lead_id: Uuid,
    pub synthetic_ref: String,
    pub source: LeadSource,
    pub interest: LeadInterest,
    pub budget_band: BudgetBand,
    pub date_window: String,
    pub consent_flag: bool,
    pub consent_recorded_at: Option<DateTime<Utc>>,
    pub status: LeadStatus,
    pub next_allowed_status: Option<LeadStatus>,
    pub dedup_key: String,
    pub possible_duplicate_ids: Vec<Uuid>,
    pub notes: String,
    pub pilot_checklist: PilotOnboardingChecklist,
    pub pilot_checklist_completed: usize,
    pub pilot_checklist_total: usize,
    pub pilot_ready: bool,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct QueueStatusCounts {
    pub novo: usize,
    pub qualificado: usize,
    pub piloto: usize,
    pub proposta: usize,
    pub total: usize,
    pub consented: usize,
    pub with_possible_duplicates: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct InboundQueueResponse {
    pub counts: QueueStatusCounts,
    pub leads: Vec<InboundLead>,
}
