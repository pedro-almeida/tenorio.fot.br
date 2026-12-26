/*
[PT-BR]: Implementação PostgreSQL (SQLx) do InboundStore para persistir leads sintéticos, detecção de duplicidade, pipeline novo->qualificado->piloto->proposta e checklist de piloto.
[EN-GB]: PostgreSQL (SQLx) implementation of InboundStore persisting synthetic leads, duplicate detection, novo->qualificado->piloto->proposta pipeline, and pilot onboarding checklist.
[AI-CTX]:
@llm-context: PostgreSQL store adapter at backend/src/inbound/postgres.rs.
@llm-invariant: Parameterized runtime queries only; shares identical validation, anti-PII, and dedup_key semantics with InMemoryInboundStore.
@llm-security: Stores strictly synthetic records without real contact data or external side effects.
*/

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use sqlx::types::Json;
use sqlx::{PgPool, Row};
use uuid::Uuid;

use crate::error::ApiError;
use crate::inbound::models::{
    BudgetBand, CheckDuplicateLeadRequest, CreateInboundLeadRequest, DuplicateCheckResponse,
    InboundLead, InboundQueueResponse, LeadInterest, LeadSource, LeadStatus, ListInboundLeadsQuery,
    PilotOnboardingChecklist, TransitionLeadStatusRequest, UpdateLeadConsentRequest,
    UpdatePilotChecklistRequest,
};
use crate::inbound::store::{
    compute_dedup_key, compute_queue_counts, hydrate_lead, normalize_date_window, normalize_notes,
    normalize_synthetic_ref, validate_status_transition, InboundStore, StoredLeadRow,
};

#[derive(Clone)]
pub struct PgInboundStore {
    pool: PgPool,
}

impl PgInboundStore {
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }

    fn row_to_stored(row: &sqlx::postgres::PgRow) -> Result<StoredLeadRow, ApiError> {
        let source_raw: String = row.try_get("source")?;
        let interest_raw: String = row.try_get("interest")?;
        let budget_raw: String = row.try_get("budget_band")?;
        let status_raw: String = row.try_get("status")?;
        let checklist_json: Json<PilotOnboardingChecklist> = row.try_get("pilot_checklist")?;

        Ok(StoredLeadRow {
            lead_id: row.try_get("lead_id")?,
            synthetic_ref: row.try_get("synthetic_ref")?,
            source: LeadSource::from_str_checked(&source_raw).map_err(ApiError::Internal)?,
            interest: LeadInterest::from_str_checked(&interest_raw).map_err(ApiError::Internal)?,
            budget_band: BudgetBand::from_str_checked(&budget_raw).map_err(ApiError::Internal)?,
            date_window: row.try_get("date_window")?,
            consent_flag: row.try_get("consent_flag")?,
            consent_recorded_at: row.try_get::<Option<DateTime<Utc>>, _>("consent_recorded_at")?,
            status: LeadStatus::from_str_checked(&status_raw).map_err(ApiError::Internal)?,
            dedup_key: row.try_get("dedup_key")?,
            notes: row.try_get("notes")?,
            pilot_checklist: checklist_json.0,
            created_at: row.try_get::<DateTime<Utc>, _>("created_at")?,
            updated_at: row.try_get::<DateTime<Utc>, _>("updated_at")?,
        })
    }

    async fn find_possible_duplicates(
        &self,
        synthetic_ref: &str,
        interest: LeadInterest,
        exclude_lead_id: Option<Uuid>,
    ) -> Result<Vec<Uuid>, ApiError> {
        let rows = sqlx::query(
            r#"
            SELECT lead_id
            FROM tenorio_inbound_leads
            WHERE LOWER(synthetic_ref) = LOWER($1)
              AND interest = $2
              AND ($3::uuid IS NULL OR lead_id <> $3)
            ORDER BY lead_id ASC
            "#,
        )
        .bind(synthetic_ref)
        .bind(interest.as_str())
        .bind(exclude_lead_id)
        .fetch_all(&self.pool)
        .await?;

        let mut ids = Vec::with_capacity(rows.len());
        for row in rows {
            ids.push(row.try_get("lead_id")?);
        }
        Ok(ids)
    }
}

#[async_trait]
impl InboundStore for PgInboundStore {
    async fn create_lead(&self, req: CreateInboundLeadRequest) -> Result<InboundLead, ApiError> {
        let synthetic_ref = normalize_synthetic_ref(&req.synthetic_ref)?;
        let date_window = normalize_date_window(&req.date_window)?;
        let notes = normalize_notes(req.notes.as_deref())?;
        let dedup_key = compute_dedup_key(&synthetic_ref, req.interest, &date_window);

        let existing = sqlx::query(
            r#"
            SELECT lead_id FROM tenorio_inbound_leads WHERE dedup_key = $1
            "#,
        )
        .bind(&dedup_key)
        .fetch_optional(&self.pool)
        .await?;
        if let Some(existing_row) = existing {
            let existing_id: Uuid = existing_row.try_get("lead_id")?;
            return Err(ApiError::Conflict(format!(
                "duplicate synthetic lead detected (existing_lead_id={existing_id})"
            )));
        }

        let now = Utc::now();
        let lead_id = Uuid::new_v4();
        let consent_recorded_at = if req.consent_flag { Some(now) } else { None };
        let default_checklist = PilotOnboardingChecklist::default();

        let inserted = sqlx::query(
            r#"
            INSERT INTO tenorio_inbound_leads (
                lead_id, synthetic_ref, source, interest, budget_band, date_window,
                consent_flag, consent_recorded_at, status, dedup_key, notes,
                pilot_checklist, created_at, updated_at
            )
            VALUES ($1, $2, $3, $4, $5, $6, $7, $8, 'novo', $9, $10, $11, $12, $12)
            RETURNING
                lead_id, synthetic_ref, source, interest, budget_band, date_window,
                consent_flag, consent_recorded_at, status, dedup_key, notes,
                pilot_checklist, created_at, updated_at
            "#,
        )
        .bind(lead_id)
        .bind(&synthetic_ref)
        .bind(req.source.as_str())
        .bind(req.interest.as_str())
        .bind(req.budget_band.as_str())
        .bind(&date_window)
        .bind(req.consent_flag)
        .bind(consent_recorded_at)
        .bind(&dedup_key)
        .bind(&notes)
        .bind(Json(&default_checklist))
        .bind(now)
        .fetch_one(&self.pool)
        .await
        .map_err(|err| {
            if let sqlx::Error::Database(db_err) = &err {
                if db_err.code().as_deref() == Some("23505") {
                    return ApiError::Conflict("duplicate synthetic lead detected".to_string());
                }
            }
            ApiError::Database(err)
        })?;

        let stored = Self::row_to_stored(&inserted)?;
        let possible = self
            .find_possible_duplicates(&stored.synthetic_ref, stored.interest, Some(stored.lead_id))
            .await?;
        Ok(hydrate_lead(stored, possible))
    }

    async fn get_lead(&self, lead_id: Uuid) -> Result<Option<InboundLead>, ApiError> {
        let row = sqlx::query(
            r#"
            SELECT
                lead_id, synthetic_ref, source, interest, budget_band, date_window,
                consent_flag, consent_recorded_at, status, dedup_key, notes,
                pilot_checklist, created_at, updated_at
            FROM tenorio_inbound_leads
            WHERE lead_id = $1
            "#,
        )
        .bind(lead_id)
        .fetch_optional(&self.pool)
        .await?;

        let Some(row) = row else {
            return Ok(None);
        };
        let stored = Self::row_to_stored(&row)?;
        let possible = self
            .find_possible_duplicates(&stored.synthetic_ref, stored.interest, Some(stored.lead_id))
            .await?;
        Ok(Some(hydrate_lead(stored, possible)))
    }

    async fn list_queue(
        &self,
        query: ListInboundLeadsQuery,
    ) -> Result<InboundQueueResponse, ApiError> {
        let rows = sqlx::query(
            r#"
            SELECT
                lead_id, synthetic_ref, source, interest, budget_band, date_window,
                consent_flag, consent_recorded_at, status, dedup_key, notes,
                pilot_checklist, created_at, updated_at
            FROM tenorio_inbound_leads
            ORDER BY created_at DESC, lead_id ASC
            "#,
        )
        .fetch_all(&self.pool)
        .await?;

        let mut stored_rows = Vec::with_capacity(rows.len());
        for row in &rows {
            stored_rows.push(Self::row_to_stored(row)?);
        }

        let mut all_hydrated = Vec::with_capacity(stored_rows.len());
        for row in &stored_rows {
            let mut possible: Vec<Uuid> = stored_rows
                .iter()
                .filter(|other| {
                    other.lead_id != row.lead_id
                        && other.synthetic_ref.eq_ignore_ascii_case(&row.synthetic_ref)
                        && other.interest == row.interest
                })
                .map(|other| other.lead_id)
                .collect();
            possible.sort();
            all_hydrated.push(hydrate_lead(row.clone(), possible));
        }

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

        let exact_match_id = sqlx::query(
            r#"
            SELECT lead_id FROM tenorio_inbound_leads WHERE dedup_key = $1
            "#,
        )
        .bind(&dedup_key)
        .fetch_optional(&self.pool)
        .await?
        .map(|row| row.try_get::<Uuid, _>("lead_id"))
        .transpose()?;

        let possible_duplicate_ids = self
            .find_possible_duplicates(&synthetic_ref, req.interest, exact_match_id)
            .await?;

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
        let mut tx = self.pool.begin().await?;
        let existing_row = sqlx::query(
            r#"
            SELECT status, consent_flag
            FROM tenorio_inbound_leads
            WHERE lead_id = $1
            FOR UPDATE
            "#,
        )
        .bind(lead_id)
        .fetch_optional(&mut *tx)
        .await?
        .ok_or_else(|| ApiError::NotFound(format!("inbound lead '{lead_id}' not found")))?;

        let status_raw: String = existing_row.try_get("status")?;
        let current_status =
            LeadStatus::from_str_checked(&status_raw).map_err(ApiError::Internal)?;
        let consent_flag: bool = existing_row.try_get("consent_flag")?;

        validate_status_transition(current_status, req.target_status, consent_flag)?;
        let now = Utc::now();

        let row = sqlx::query(
            r#"
            UPDATE tenorio_inbound_leads
            SET status = $2, updated_at = $3
            WHERE lead_id = $1
            RETURNING
                lead_id, synthetic_ref, source, interest, budget_band, date_window,
                consent_flag, consent_recorded_at, status, dedup_key, notes,
                pilot_checklist, created_at, updated_at
            "#,
        )
        .bind(lead_id)
        .bind(req.target_status.as_str())
        .bind(now)
        .fetch_one(&mut *tx)
        .await?;

        let stored = Self::row_to_stored(&row)?;
        tx.commit().await?;
        let possible = self
            .find_possible_duplicates(&stored.synthetic_ref, stored.interest, Some(stored.lead_id))
            .await?;
        Ok(hydrate_lead(stored, possible))
    }

    async fn update_consent(
        &self,
        lead_id: Uuid,
        req: UpdateLeadConsentRequest,
    ) -> Result<InboundLead, ApiError> {
        let mut tx = self.pool.begin().await?;
        let existing_row = sqlx::query(
            r#"
            SELECT status
            FROM tenorio_inbound_leads
            WHERE lead_id = $1
            FOR UPDATE
            "#,
        )
        .bind(lead_id)
        .fetch_optional(&mut *tx)
        .await?
        .ok_or_else(|| ApiError::NotFound(format!("inbound lead '{lead_id}' not found")))?;

        let status_raw: String = existing_row.try_get("status")?;
        let current_status =
            LeadStatus::from_str_checked(&status_raw).map_err(ApiError::Internal)?;

        if !req.consent_flag && current_status != LeadStatus::Novo {
            return Err(ApiError::Conflict(
                "cannot revoke consent_flag on a lead already past 'novo' without resetting scope"
                    .to_string(),
            ));
        }
        let now = Utc::now();
        let consent_recorded_at = if req.consent_flag { Some(now) } else { None };

        let row = sqlx::query(
            r#"
            UPDATE tenorio_inbound_leads
            SET consent_flag = $2, consent_recorded_at = $3, updated_at = $4
            WHERE lead_id = $1
            RETURNING
                lead_id, synthetic_ref, source, interest, budget_band, date_window,
                consent_flag, consent_recorded_at, status, dedup_key, notes,
                pilot_checklist, created_at, updated_at
            "#,
        )
        .bind(lead_id)
        .bind(req.consent_flag)
        .bind(consent_recorded_at)
        .bind(now)
        .fetch_one(&mut *tx)
        .await?;

        let stored = Self::row_to_stored(&row)?;
        tx.commit().await?;
        let possible = self
            .find_possible_duplicates(&stored.synthetic_ref, stored.interest, Some(stored.lead_id))
            .await?;
        Ok(hydrate_lead(stored, possible))
    }

    async fn update_pilot_checklist(
        &self,
        lead_id: Uuid,
        req: UpdatePilotChecklistRequest,
    ) -> Result<InboundLead, ApiError> {
        let now = Utc::now();
        let row = sqlx::query(
            r#"
            UPDATE tenorio_inbound_leads
            SET pilot_checklist = $2, updated_at = $3
            WHERE lead_id = $1
            RETURNING
                lead_id, synthetic_ref, source, interest, budget_band, date_window,
                consent_flag, consent_recorded_at, status, dedup_key, notes,
                pilot_checklist, created_at, updated_at
            "#,
        )
        .bind(lead_id)
        .bind(Json(&req.checklist))
        .bind(now)
        .fetch_optional(&self.pool)
        .await?
        .ok_or_else(|| ApiError::NotFound(format!("inbound lead '{lead_id}' not found")))?;

        let stored = Self::row_to_stored(&row)?;
        let possible = self
            .find_possible_duplicates(&stored.synthetic_ref, stored.interest, Some(stored.lead_id))
            .await?;
        Ok(hydrate_lead(stored, possible))
    }
}
