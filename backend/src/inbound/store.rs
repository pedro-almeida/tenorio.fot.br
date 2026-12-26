/*
[PT-BR]: Contrato de armazenamento, validação sintética anti-PII, detecção determinística de duplicidade e implementação em memória da fila inbound Tenório.
[EN-GB]: Storage trait, synthetic anti-PII validation, deterministic duplicate detection, and in-memory implementation for the Tenório inbound queue.
[AI-CTX]:
@llm-context: Inbound store abstraction and InMemoryInboundStore at backend/src/inbound/store.rs.
@llm-invariant: Enforces synthetic-only identifiers, zero literal contact data (email/phone/CPF/URLs), SHA-256 dedup_key uniqueness, and consent-gated novo->qualificado->piloto->proposta transitions.
@llm-security: Shared validation semantics between InMemoryInboundStore and PgInboundStore.
*/

use std::collections::HashMap;
use std::sync::Arc;

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use sha2::{Digest, Sha256};
use tokio::sync::RwLock;
use uuid::Uuid;

use crate::error::ApiError;
use crate::inbound::models::{
    BudgetBand, CheckDuplicateLeadRequest, CreateInboundLeadRequest, DuplicateCheckResponse,
    InboundLead, InboundQueueResponse, LeadInterest, LeadSource, LeadStatus, ListInboundLeadsQuery,
    PilotOnboardingChecklist, QueueStatusCounts, TransitionLeadStatusRequest,
    UpdateLeadConsentRequest, UpdatePilotChecklistRequest,
};
use crate::store::reject_literal_pii;

pub const MAX_SYNTHETIC_REF_LEN: usize = 64;
pub const MAX_DATE_WINDOW_LEN: usize = 64;
pub const MAX_NOTES_LEN: usize = 500;

#[async_trait]
pub trait InboundStore: Send + Sync {
    async fn create_lead(&self, req: CreateInboundLeadRequest) -> Result<InboundLead, ApiError>;
    async fn get_lead(&self, lead_id: Uuid) -> Result<Option<InboundLead>, ApiError>;
    async fn list_queue(
        &self,
        query: ListInboundLeadsQuery,
    ) -> Result<InboundQueueResponse, ApiError>;
    async fn check_duplicate(
        &self,
        req: CheckDuplicateLeadRequest,
    ) -> Result<DuplicateCheckResponse, ApiError>;
    async fn transition_status(
        &self,
        lead_id: Uuid,
        req: TransitionLeadStatusRequest,
    ) -> Result<InboundLead, ApiError>;
    async fn update_consent(
        &self,
        lead_id: Uuid,
        req: UpdateLeadConsentRequest,
    ) -> Result<InboundLead, ApiError>;
    async fn update_pilot_checklist(
        &self,
        lead_id: Uuid,
        req: UpdatePilotChecklistRequest,
    ) -> Result<InboundLead, ApiError>;
}

/// Rejects literal contact data (email, CPF/CNPJ, phone-like digit sequences, external messaging links).
pub fn reject_literal_contact_data(field_name: &str, value: &str) -> Result<(), ApiError> {
    reject_literal_pii(field_name, value)?;

    let lower = value.to_ascii_lowercase();
    for forbidden in [
        "wa.me/",
        "api.whatsapp.com",
        "mailto:",
        "tel:",
        "http://",
        "https://",
        "t.me/",
    ] {
        if lower.contains(forbidden) {
            return Err(ApiError::BadRequest(format!(
                "{field_name} must not contain external contact links or URLs"
            )));
        }
    }

    // Strip ISO YYYY-MM-DD date tokens so date windows like "2027-05-01..2027-05-14" do not trigger phone detection.
    let scrubbed = strip_iso_dates(value);

    // Reject phone-like runs (10+ digits, or 8+ digits with phone punctuation like +, (, ), -, space)
    let mut digit_run = 0usize;
    let mut has_phone_punct = false;
    for ch in scrubbed.chars() {
        if ch.is_ascii_digit() {
            digit_run += 1;
        } else if matches!(ch, '+' | '(' | ')' | '-' | ' ' | '.' | '/') {
            if digit_run > 0 || ch == '+' || ch == '(' {
                has_phone_punct = true;
            }
        } else {
            if digit_run >= 10 || (digit_run >= 8 && has_phone_punct) {
                return Err(ApiError::BadRequest(format!(
                    "{field_name} must not contain literal phone or document numbers"
                )));
            }
            digit_run = 0;
            has_phone_punct = false;
        }
    }
    if digit_run >= 10 || (digit_run >= 8 && has_phone_punct) {
        return Err(ApiError::BadRequest(format!(
            "{field_name} must not contain literal phone or document numbers"
        )));
    }

    Ok(())
}

fn strip_iso_dates(value: &str) -> String {
    let bytes = value.as_bytes();
    let mut out = String::with_capacity(value.len());
    let mut i = 0;
    while i < bytes.len() {
        if i + 10 <= bytes.len()
            && bytes[i].is_ascii_digit()
            && bytes[i + 1].is_ascii_digit()
            && bytes[i + 2].is_ascii_digit()
            && bytes[i + 3].is_ascii_digit()
            && bytes[i + 4] == b'-'
            && bytes[i + 5].is_ascii_digit()
            && bytes[i + 6].is_ascii_digit()
            && bytes[i + 7] == b'-'
            && bytes[i + 8].is_ascii_digit()
            && bytes[i + 9].is_ascii_digit()
        {
            out.push(' ');
            i += 10;
        } else {
            let ch = value[i..].chars().next().unwrap();
            out.push(ch);
            i += ch.len_utf8();
        }
    }
    out
}

pub fn normalize_synthetic_ref(raw: &str) -> Result<String, ApiError> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.len() > MAX_SYNTHETIC_REF_LEN {
        return Err(ApiError::BadRequest(format!(
            "synthetic_ref must be between 1 and {MAX_SYNTHETIC_REF_LEN} characters"
        )));
    }
    if !trimmed
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_'))
    {
        return Err(ApiError::BadRequest(
            "synthetic_ref must contain only ASCII letters, digits, '-' or '_'".to_string(),
        ));
    }
    reject_literal_contact_data("synthetic_ref", trimmed)?;
    Ok(trimmed.to_string())
}

pub fn normalize_date_window(raw: &str) -> Result<String, ApiError> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.len() > MAX_DATE_WINDOW_LEN {
        return Err(ApiError::BadRequest(format!(
            "date_window must be between 1 and {MAX_DATE_WINDOW_LEN} characters"
        )));
    }
    reject_literal_contact_data("date_window", trimmed)?;
    Ok(trimmed.to_string())
}

pub fn normalize_notes(raw: Option<&str>) -> Result<String, ApiError> {
    let trimmed = raw.unwrap_or("").trim();
    if trimmed.len() > MAX_NOTES_LEN {
        return Err(ApiError::BadRequest(format!(
            "notes must be at most {MAX_NOTES_LEN} characters"
        )));
    }
    if !trimmed.is_empty() {
        reject_literal_contact_data("notes", trimmed)?;
    }
    Ok(trimmed.to_string())
}

/// Deterministic SHA-256 duplicate fingerprint over normalized (synthetic_ref, interest, date_window).
pub fn compute_dedup_key(synthetic_ref: &str, interest: LeadInterest, date_window: &str) -> String {
    let normalized = format!(
        "{}|{}|{}",
        synthetic_ref.trim().to_ascii_lowercase(),
        interest.as_str(),
        date_window
            .trim()
            .to_ascii_lowercase()
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
    );
    let mut hasher = Sha256::new();
    hasher.update(normalized.as_bytes());
    hex::encode(hasher.finalize())
}

pub fn validate_status_transition(
    current: LeadStatus,
    target: LeadStatus,
    consent_flag: bool,
) -> Result<(), ApiError> {
    if !current.can_transition_to(target) {
        return Err(ApiError::Conflict(format!(
            "invalid lead status transition from '{}' to '{}' (expected pipeline: novo -> qualificado -> piloto -> proposta)",
            current.as_str(),
            target.as_str()
        )));
    }
    if !consent_flag {
        return Err(ApiError::Conflict(
            "explicit consent_flag=true is required before advancing lead beyond 'novo'"
                .to_string(),
        ));
    }
    Ok(())
}

#[derive(Debug, Clone)]
pub(crate) struct StoredLeadRow {
    pub lead_id: Uuid,
    pub synthetic_ref: String,
    pub source: LeadSource,
    pub interest: LeadInterest,
    pub budget_band: BudgetBand,
    pub date_window: String,
    pub consent_flag: bool,
    pub consent_recorded_at: Option<DateTime<Utc>>,
    pub status: LeadStatus,
    pub dedup_key: String,
    pub notes: String,
    pub pilot_checklist: PilotOnboardingChecklist,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

pub(crate) fn hydrate_lead(row: StoredLeadRow, possible_duplicate_ids: Vec<Uuid>) -> InboundLead {
    let completed = row.pilot_checklist.completed_steps();
    let ready = row.pilot_checklist.is_ready();
    InboundLead {
        lead_id: row.lead_id,
        synthetic_ref: row.synthetic_ref,
        source: row.source,
        interest: row.interest,
        budget_band: row.budget_band,
        date_window: row.date_window,
        consent_flag: row.consent_flag,
        consent_recorded_at: row.consent_recorded_at,
        status: row.status,
        next_allowed_status: row.status.next_stage(),
        dedup_key: row.dedup_key,
        possible_duplicate_ids,
        notes: row.notes,
        pilot_checklist: row.pilot_checklist,
        pilot_checklist_completed: completed,
        pilot_checklist_total: PilotOnboardingChecklist::TOTAL_STEPS,
        pilot_ready: ready,
        created_at: row.created_at,
        updated_at: row.updated_at,
    }
}

pub(crate) fn compute_queue_counts(all_leads: &[InboundLead]) -> QueueStatusCounts {
    let mut counts = QueueStatusCounts {
        total: all_leads.len(),
        ..QueueStatusCounts::default()
    };
    for lead in all_leads {
        match lead.status {
            LeadStatus::Novo => counts.novo += 1,
            LeadStatus::Qualificado => counts.qualificado += 1,
            LeadStatus::Piloto => counts.piloto += 1,
            LeadStatus::Proposta => counts.proposta += 1,
        }
        if lead.consent_flag {
            counts.consented += 1;
        }
        if !lead.possible_duplicate_ids.is_empty() {
            counts.with_possible_duplicates += 1;
        }
    }
    counts
}

#[derive(Clone, Default)]
pub struct InMemoryInboundStore {
    leads: Arc<RwLock<HashMap<Uuid, StoredLeadRow>>>,
}

impl InMemoryInboundStore {
    pub fn new() -> Self {
        Self::default()
    }

    fn find_possible_duplicates(
        map: &HashMap<Uuid, StoredLeadRow>,
        synthetic_ref: &str,
        interest: LeadInterest,
        exclude_lead_id: Option<Uuid>,
    ) -> Vec<Uuid> {
        let target_ref = synthetic_ref.to_ascii_lowercase();
        let mut ids: Vec<Uuid> = map
            .values()
            .filter(|item| {
                Some(item.lead_id) != exclude_lead_id
                    && item.synthetic_ref.to_ascii_lowercase() == target_ref
                    && item.interest == interest
            })
            .map(|item| item.lead_id)
            .collect();
        ids.sort();
        ids
    }
}

#[async_trait]
impl InboundStore for InMemoryInboundStore {
    async fn create_lead(&self, req: CreateInboundLeadRequest) -> Result<InboundLead, ApiError> {
        let synthetic_ref = normalize_synthetic_ref(&req.synthetic_ref)?;
        let date_window = normalize_date_window(&req.date_window)?;
        let notes = normalize_notes(req.notes.as_deref())?;
        let dedup_key = compute_dedup_key(&synthetic_ref, req.interest, &date_window);

        let mut map = self.leads.write().await;
        if let Some(existing) = map.values().find(|item| item.dedup_key == dedup_key) {
            return Err(ApiError::Conflict(format!(
                "duplicate synthetic lead detected (existing_lead_id={})",
                existing.lead_id
            )));
        }

        let now = Utc::now();
        let lead_id = Uuid::new_v4();
        let possible_duplicate_ids =
            Self::find_possible_duplicates(&map, &synthetic_ref, req.interest, Some(lead_id));
        let row = StoredLeadRow {
            lead_id,
            synthetic_ref,
            source: req.source,
            interest: req.interest,
            budget_band: req.budget_band,
            date_window,
            consent_flag: req.consent_flag,
            consent_recorded_at: if req.consent_flag { Some(now) } else { None },
            status: LeadStatus::Novo,
            dedup_key,
            notes,
            pilot_checklist: PilotOnboardingChecklist::default(),
            created_at: now,
            updated_at: now,
        };
        map.insert(lead_id, row.clone());
        Ok(hydrate_lead(row, possible_duplicate_ids))
    }

    async fn get_lead(&self, lead_id: Uuid) -> Result<Option<InboundLead>, ApiError> {
        let map = self.leads.read().await;
        let Some(row) = map.get(&lead_id).cloned() else {
            return Ok(None);
        };
        let possible_duplicate_ids = Self::find_possible_duplicates(
            &map,
            &row.synthetic_ref,
            row.interest,
            Some(row.lead_id),
        );
        Ok(Some(hydrate_lead(row, possible_duplicate_ids)))
    }

    async fn list_queue(
        &self,
        query: ListInboundLeadsQuery,
    ) -> Result<InboundQueueResponse, ApiError> {
        let map = self.leads.read().await;
        let mut all_hydrated: Vec<InboundLead> = map
            .values()
            .cloned()
            .map(|row| {
                let possible = Self::find_possible_duplicates(
                    &map,
                    &row.synthetic_ref,
                    row.interest,
                    Some(row.lead_id),
                );
                hydrate_lead(row, possible)
            })
            .collect();
        all_hydrated.sort_by(|a, b| {
            b.created_at
                .cmp(&a.created_at)
                .then_with(|| a.lead_id.cmp(&b.lead_id))
        });

        let counts = compute_queue_counts(&all_hydrated);
        let leads = all_hydrated
            .into_iter()
            .filter(|lead| {
                query.status.is_none_or(|s| lead.status == s)
                    && query.source.is_none_or(|src| lead.source == src)
                    && query.interest.is_none_or(|i| lead.interest == i)
            })
            .collect();

        Ok(InboundQueueResponse { counts, leads })
    }

    async fn check_duplicate(
        &self,
        req: CheckDuplicateLeadRequest,
    ) -> Result<DuplicateCheckResponse, ApiError> {
        let synthetic_ref = normalize_synthetic_ref(&req.synthetic_ref)?;
        let date_window = normalize_date_window(&req.date_window)?;
        let dedup_key = compute_dedup_key(&synthetic_ref, req.interest, &date_window);

        let map = self.leads.read().await;
        let exact_match_id = map
            .values()
            .find(|item| item.dedup_key == dedup_key)
            .map(|item| item.lead_id);
        let possible_duplicate_ids =
            Self::find_possible_duplicates(&map, &synthetic_ref, req.interest, exact_match_id);

        Ok(DuplicateCheckResponse {
            dedup_key,
            is_exact_duplicate: exact_match_id.is_some(),
            exact_match_id,
            possible_duplicate_ids,
        })
    }

    async fn transition_status(
        &self,
        lead_id: Uuid,
        req: TransitionLeadStatusRequest,
    ) -> Result<InboundLead, ApiError> {
        let mut map = self.leads.write().await;
        let Some(row) = map.get_mut(&lead_id) else {
            return Err(ApiError::NotFound(format!(
                "inbound lead '{lead_id}' not found"
            )));
        };
        validate_status_transition(row.status, req.target_status, row.consent_flag)?;
        row.status = req.target_status;
        row.updated_at = Utc::now();
        let updated = row.clone();
        let possible = Self::find_possible_duplicates(
            &map,
            &updated.synthetic_ref,
            updated.interest,
            Some(updated.lead_id),
        );
        Ok(hydrate_lead(updated, possible))
    }

    async fn update_consent(
        &self,
        lead_id: Uuid,
        req: UpdateLeadConsentRequest,
    ) -> Result<InboundLead, ApiError> {
        let mut map = self.leads.write().await;
        let Some(row) = map.get_mut(&lead_id) else {
            return Err(ApiError::NotFound(format!(
                "inbound lead '{lead_id}' not found"
            )));
        };
        if !req.consent_flag && row.status != LeadStatus::Novo {
            return Err(ApiError::Conflict(
                "cannot revoke consent_flag on a lead already past 'novo' without resetting scope"
                    .to_string(),
            ));
        }
        let now = Utc::now();
        row.consent_flag = req.consent_flag;
        row.consent_recorded_at = if req.consent_flag { Some(now) } else { None };
        row.updated_at = now;
        let updated = row.clone();
        let possible = Self::find_possible_duplicates(
            &map,
            &updated.synthetic_ref,
            updated.interest,
            Some(updated.lead_id),
        );
        Ok(hydrate_lead(updated, possible))
    }

    async fn update_pilot_checklist(
        &self,
        lead_id: Uuid,
        req: UpdatePilotChecklistRequest,
    ) -> Result<InboundLead, ApiError> {
        let mut map = self.leads.write().await;
        let Some(row) = map.get_mut(&lead_id) else {
            return Err(ApiError::NotFound(format!(
                "inbound lead '{lead_id}' not found"
            )));
        };
        row.pilot_checklist = req.checklist;
        row.updated_at = Utc::now();
        let updated = row.clone();
        let possible = Self::find_possible_duplicates(
            &map,
            &updated.synthetic_ref,
            updated.interest,
            Some(updated.lead_id),
        );
        Ok(hydrate_lead(updated, possible))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dedup_key_is_case_and_whitespace_insensitive() {
        let a = compute_dedup_key(
            "SYN-Lead-001",
            LeadInterest::PilotoCombinado,
            "2026-06-01 .. 2026-06-15",
        );
        let b = compute_dedup_key(
            "  syn-lead-001 ",
            LeadInterest::PilotoCombinado,
            "2026-06-01   ..   2026-06-15",
        );
        assert_eq!(a, b);
        assert_eq!(a.len(), 64);
    }

    #[test]
    fn rejects_literal_contact_data_in_notes_and_refs() {
        assert!(reject_literal_contact_data("notes", "contato@exemplo.com").is_err());
        assert!(reject_literal_contact_data("notes", "123.456.789-01").is_err());
        assert!(reject_literal_contact_data("notes", "+55 88 99999-0000").is_err());
        assert!(reject_literal_contact_data("notes", "(88) 98888-7777").is_err());
        assert!(reject_literal_contact_data("notes", "chamar em wa.me/5588999990000").is_err());
        assert!(reject_literal_contact_data("notes", "mailto:teste@dominio.com").is_err());
        assert!(reject_literal_contact_data("notes", "Lead sintetico de demo local").is_ok());
    }

    #[test]
    fn enforces_linear_pipeline_and_consent_gate() {
        assert!(
            validate_status_transition(LeadStatus::Novo, LeadStatus::Qualificado, false).is_err()
        );
        assert!(
            validate_status_transition(LeadStatus::Novo, LeadStatus::Qualificado, true).is_ok()
        );
        assert!(validate_status_transition(LeadStatus::Novo, LeadStatus::Piloto, true).is_err());
        assert!(
            validate_status_transition(LeadStatus::Qualificado, LeadStatus::Piloto, true).is_ok()
        );
        assert!(validate_status_transition(LeadStatus::Piloto, LeadStatus::Proposta, true).is_ok());
        assert!(validate_status_transition(LeadStatus::Proposta, LeadStatus::Novo, true).is_err());
    }

    #[test]
    fn checklist_readiness_counts_all_six_criteria() {
        let mut checklist = PilotOnboardingChecklist::default();
        assert_eq!(checklist.completed_steps(), 0);
        assert!(!checklist.is_ready());

        checklist.synthetic_scope_confirmed = true;
        checklist.catalog_prices_reviewed = true;
        checklist.local_demo_completed = true;
        checklist.gallery_flow_validated = true;
        checklist.success_criteria_agreed = true;
        assert_eq!(checklist.completed_steps(), 5);
        assert!(!checklist.is_ready());

        checklist.manual_handoff_ready = true;
        assert_eq!(checklist.completed_steps(), 6);
        assert!(checklist.is_ready());
    }
}
