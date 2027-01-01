/*
[PT-BR]: Trait PublicBookingStore, validação compartilhada e implementação em memória transacional para bloqueios, idempotência, webhooks e varredura de expiração.
[EN-GB]: PublicBookingStore trait, shared validation, and transactional in-memory implementation for holds, idempotency, webhooks, and expiration sweeps.
[AI-CTX]:
@llm-context: Storage contract and in-memory state machine store at backend/src/public_booking/store.rs.
@llm-invariant: Mirrors PostgreSQL SELECT FOR UPDATE semantics identically; enforces unique idempotency_key, unique order_nsu, unique (provider, dedup_key), and active slot overlap checks.
@llm-security: Never logs raw PII or secrets; preserves contract_status=signed when unpaid holds expire; never expires confirmed or manual_review bookings.
*/

use std::collections::HashMap;
use std::sync::Arc;

use async_trait::async_trait;
use chrono::{DateTime, Duration, NaiveDate, Utc};
use tokio::sync::RwLock;
use uuid::Uuid;

use crate::booking::store::{normalize_non_empty_bounded, slots_overlap};
use crate::error::ApiError;
use crate::public_booking::models::{
    derive_booking_status, is_minor_on, normalize_cpf_11, validate_email_syntax,
    validate_phone_syntax, AuthoritativePackagePricing, BookingStatus, CalendarSyncStatus,
    ContractStatus, CreateBookingHoldRequest, DepositCaptureMethod, ExpirationSweepReport,
    IdempotencyScope, ImageUseConsent, PackageCode, PaymentStatus, PublicBookingRecord,
    ValidatedGuardian, WebhookProvider, DEFAULT_SLOT_DURATION_MINUTES, DEFAULT_TERMS_VERSION,
};
use crate::public_booking::redaction::sha256_hex;

#[derive(Debug, Clone)]
pub struct ValidatedCreateHold {
    pub idempotency_key: String,
    pub request_fingerprint: String,
    pub package_pricing: AuthoritativePackagePricing,
    pub pix_discount_bps: Option<i32>,
    pub service_kind: String,
    pub slot_city: String,
    pub slot_start_at: DateTime<Utc>,
    pub slot_end_at: DateTime<Utc>,
    pub notes: String,
    pub hold_expires_at: DateTime<Utc>,
    pub client_name: String,
    pub client_cpf: String,
    pub client_email: String,
    pub client_phone: String,
    pub client_birth_date: NaiveDate,
    pub is_minor: bool,
    pub guardian: Option<ValidatedGuardian>,
    pub terms_version: String,
    pub image_use_consent: ImageUseConsent,
}

#[derive(Debug, Clone)]
pub enum CreateHoldOutcome {
    Created(PublicBookingRecord),
    Existing(PublicBookingRecord),
}

#[derive(Debug, Clone)]
pub enum ContractActionPlan {
    AlreadyCreated(PublicBookingRecord),
    NeedsProviderCall(PublicBookingRecord),
}

#[derive(Debug, Clone)]
pub enum CheckoutActionPlan {
    AlreadyCreated(PublicBookingRecord),
    NeedsProviderCall(PublicBookingRecord),
}

#[derive(Debug, Clone)]
pub struct SignatureWebhookUpdate<'a> {
    pub dedup_key: &'a str,
    pub document_id: &'a str,
    pub event_kind: &'a str,
    pub target_status: ContractStatus,
    pub payload_sha256: &'a str,
    pub hold_deposit_ttl_hours: i64,
}

#[derive(Debug, Clone)]
pub struct VerifiedPaymentUpdate {
    pub transaction_nsu: String,
    pub invoice_slug: String,
    pub invoice_amount_cents: i64,
    pub paid_amount_cents: i64,
    pub installments: Option<i32>,
    pub capture_method: DepositCaptureMethod,
    pub receipt_url: Option<String>,
}

#[derive(Debug, Clone)]
pub struct WebhookApplyOutcome {
    pub duplicate: bool,
    pub booking: Option<PublicBookingRecord>,
    pub alert_reason: Option<&'static str>,
}

#[derive(Debug, Clone)]
pub struct StoredIdempotencyEntry {
    pub scope: IdempotencyScope,
    pub idempotency_key: String,
    pub booking_id: Uuid,
    pub request_fingerprint: String,
    pub created_at: DateTime<Utc>,
}

#[derive(Debug, Clone)]
pub struct StoredWebhookEvent {
    pub event_id: Uuid,
    pub provider: WebhookProvider,
    pub dedup_key: String,
    pub booking_id: Option<Uuid>,
    pub event_kind: String,
    pub payload_sha256: String,
    pub outcome: String,
    pub received_at: DateTime<Utc>,
}

pub fn validate_create_hold_request(
    req: &CreateBookingHoldRequest,
    pricing: AuthoritativePackagePricing,
    pix_discount_bps: Option<i32>,
    hold_signature_ttl_hours: i64,
    now: DateTime<Utc>,
) -> Result<ValidatedCreateHold, ApiError> {
    let idempotency_key = normalize_text(&req.idempotency_key, "idempotency_key", 128)?;
    let service_kind = normalize_text(&req.service_kind, "service_kind", 120)?;
    let slot_city = normalize_text(&req.city, "city", 120)?;
    let notes = req
        .notes
        .as_deref()
        .unwrap_or("")
        .trim()
        .chars()
        .take(1_000)
        .collect::<String>();
    if notes.chars().any(char::is_control) {
        return Err(ApiError::BadRequest(
            "notes must not contain control characters".to_string(),
        ));
    }

    let slot_start_at = req.slot_start_at;
    let slot_end_at = req
        .slot_end_at
        .unwrap_or_else(|| slot_start_at + Duration::minutes(DEFAULT_SLOT_DURATION_MINUTES));
    if slot_start_at >= slot_end_at {
        return Err(ApiError::BadRequest(
            "slot_start_at must be strictly before slot_end_at".to_string(),
        ));
    }
    if slot_start_at <= now {
        return Err(ApiError::BadRequest(
            "slot_start_at must be in the future".to_string(),
        ));
    }

    if !req.terms_accepted {
        return Err(ApiError::BadRequest(
            "terms_accepted must be explicitly true".to_string(),
        ));
    }
    let terms_version = req
        .terms_version
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(DEFAULT_TERMS_VERSION);
    if terms_version.chars().count() > 64 || terms_version.chars().any(char::is_control) {
        return Err(ApiError::BadRequest(
            "terms_version must be 1..=64 printable characters".to_string(),
        ));
    }

    let image_use_consent = req.image_use_consent.ok_or_else(|| {
        ApiError::BadRequest(
            "image_use_consent is required and must be explicitly 'SIM'/'yes' or 'NÃO'/'no'"
                .to_string(),
        )
    })?;

    let client_name = normalize_text(&req.client_name, "client_name", 160)?;
    let client_cpf = normalize_cpf_11(&req.client_cpf, "client_cpf")?;
    let client_email = validate_email_syntax(&req.client_email, "client_email")?;
    let client_phone = validate_phone_syntax(&req.client_phone, "client_phone")?;

    let is_minor = is_minor_on(req.client_birth_date, now.date_naive())?;
    let guardian = if is_minor {
        let g = req.guardian.as_ref().ok_or_else(|| {
            ApiError::BadRequest(
                "minors under 18 years old cannot book alone: legal guardian fields are required"
                    .to_string(),
            )
        })?;
        let g_name = normalize_text(&g.name, "guardian.name", 160)?;
        let g_cpf = normalize_cpf_11(&g.cpf, "guardian.cpf")?;
        if g_cpf == client_cpf {
            return Err(ApiError::BadRequest(
                "guardian.cpf must belong to the legal guardian, not the minor".to_string(),
            ));
        }
        let g_relationship = normalize_text(&g.relationship, "guardian.relationship", 80)?;
        let g_email = match g.email.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
            Some(e) => Some(validate_email_syntax(e, "guardian.email")?),
            None => None,
        };
        let g_phone = match g.phone.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
            Some(p) => Some(validate_phone_syntax(p, "guardian.phone")?),
            None => None,
        };
        if g_email.is_none() && g_phone.is_none() {
            return Err(ApiError::BadRequest(
                "guardian must provide at least one valid contact (email or phone)".to_string(),
            ));
        }
        Some(ValidatedGuardian {
            name: g_name,
            cpf: g_cpf,
            email: g_email,
            phone: g_phone,
            relationship: g_relationship,
        })
    } else {
        None
    };

    let fingerprint_input = format!(
        "pkg={}|svc={}|city={}|start={}|end={}|minor={}|consent={}|client_cpf_hash={}",
        pricing.package_code.as_str(),
        service_kind,
        slot_city,
        slot_start_at.timestamp(),
        slot_end_at.timestamp(),
        is_minor,
        image_use_consent.as_str(),
        sha256_hex(client_cpf.as_bytes()),
    );
    let request_fingerprint = sha256_hex(fingerprint_input.as_bytes());
    let hold_expires_at = now + Duration::hours(hold_signature_ttl_hours.max(1));

    Ok(ValidatedCreateHold {
        idempotency_key,
        request_fingerprint,
        package_pricing: pricing,
        pix_discount_bps,
        service_kind,
        slot_city,
        slot_start_at,
        slot_end_at,
        notes,
        hold_expires_at,
        client_name,
        client_cpf,
        client_email,
        client_phone,
        client_birth_date: req.client_birth_date,
        is_minor,
        guardian,
        terms_version: terms_version.to_string(),
        image_use_consent,
    })
}

fn normalize_text(raw: &str, field: &str, max_chars: usize) -> Result<String, ApiError> {
    normalize_non_empty_bounded(raw, field, max_chars)
}

pub fn generate_order_nsu(booking_id: Uuid, package_code: PackageCode) -> String {
    format!("tenorio-{}-{}", package_code.as_str(), booking_id.simple())
}

#[async_trait]
pub trait PublicBookingStore: Send + Sync {
    async fn create_hold(
        &self,
        validated: ValidatedCreateHold,
        now: DateTime<Utc>,
    ) -> Result<CreateHoldOutcome, ApiError>;

    async fn get_booking(&self, booking_id: Uuid) -> Result<Option<PublicBookingRecord>, ApiError>;

    async fn get_booking_by_order_nsu(
        &self,
        order_nsu: &str,
    ) -> Result<Option<PublicBookingRecord>, ApiError>;

    async fn get_booking_by_autentique_document_id(
        &self,
        document_id: &str,
    ) -> Result<Option<PublicBookingRecord>, ApiError>;

    async fn list_pending_contract_bookings(
        &self,
        limit: usize,
    ) -> Result<Vec<PublicBookingRecord>, ApiError>;

    async fn record_unverified_signature_webhook(
        &self,
        dedup_key: &str,
        booking_id: Option<Uuid>,
        event_kind: &str,
        payload_sha256: &str,
        outcome: &str,
        now: DateTime<Utc>,
    ) -> Result<bool, ApiError>;

    async fn has_webhook_event(
        &self,
        provider: WebhookProvider,
        dedup_key: &str,
    ) -> Result<bool, ApiError>;

    async fn prepare_contract_creation(
        &self,
        booking_id: Uuid,
        idempotency_key: Option<&str>,
        fingerprint: &str,
        now: DateTime<Utc>,
    ) -> Result<ContractActionPlan, ApiError>;

    async fn complete_contract_creation(
        &self,
        booking_id: Uuid,
        idempotency_key: Option<&str>,
        fingerprint: &str,
        document_id: &str,
        signature_url: Option<&str>,
        now: DateTime<Utc>,
    ) -> Result<PublicBookingRecord, ApiError>;

    async fn record_contract_error(
        &self,
        booking_id: Uuid,
        now: DateTime<Utc>,
    ) -> Result<(), ApiError>;

    async fn update_contract_signature_url(
        &self,
        booking_id: Uuid,
        signature_url: &str,
        now: DateTime<Utc>,
    ) -> Result<bool, ApiError>;

    async fn prepare_checkout_creation(
        &self,
        booking_id: Uuid,
        idempotency_key: Option<&str>,
        fingerprint: &str,
        now: DateTime<Utc>,
    ) -> Result<CheckoutActionPlan, ApiError>;

    async fn complete_checkout_creation(
        &self,
        booking_id: Uuid,
        idempotency_key: Option<&str>,
        fingerprint: &str,
        checkout_url: &str,
        slug: Option<&str>,
        now: DateTime<Utc>,
    ) -> Result<PublicBookingRecord, ApiError>;

    async fn apply_signature_webhook(
        &self,
        update: SignatureWebhookUpdate<'_>,
        now: DateTime<Utc>,
    ) -> Result<WebhookApplyOutcome, ApiError>;

    async fn apply_verified_payment(
        &self,
        dedup_key: &str,
        order_nsu: &str,
        event_kind: &str,
        payload_sha256: &str,
        verified: VerifiedPaymentUpdate,
        now: DateTime<Utc>,
    ) -> Result<WebhookApplyOutcome, ApiError>;

    async fn apply_payment_reversal(
        &self,
        dedup_key: &str,
        order_nsu: &str,
        event_kind: &str,
        payload_sha256: &str,
        reversal_status: PaymentStatus,
        now: DateTime<Utc>,
    ) -> Result<WebhookApplyOutcome, ApiError>;

    async fn sweep_expired_holds(
        &self,
        now: DateTime<Utc>,
    ) -> Result<ExpirationSweepReport, ApiError>;

    async fn has_local_slot_conflict(
        &self,
        slot_start_at: DateTime<Utc>,
        slot_end_at: DateTime<Utc>,
        exclude_booking_id: Option<Uuid>,
    ) -> Result<bool, ApiError>;

    async fn record_calendar_event_synced(
        &self,
        booking_id: Uuid,
        event_id: &str,
        now: DateTime<Utc>,
    ) -> Result<PublicBookingRecord, ApiError>;

    async fn mark_calendar_conflict_manual_review(
        &self,
        booking_id: Uuid,
        reason: &str,
        now: DateTime<Utc>,
    ) -> Result<PublicBookingRecord, ApiError>;

    async fn record_calendar_sync_error(
        &self,
        booking_id: Uuid,
        now: DateTime<Utc>,
    ) -> Result<PublicBookingRecord, ApiError>;
}

#[derive(Default)]
struct InMemoryState {
    bookings: HashMap<Uuid, PublicBookingRecord>,
    idempotency: HashMap<(String, String), StoredIdempotencyEntry>,
    webhooks: HashMap<(String, String), StoredWebhookEvent>,
}

#[derive(Clone, Default)]
pub struct InMemoryPublicBookingStore {
    inner: Arc<RwLock<InMemoryState>>,
}

impl InMemoryPublicBookingStore {
    pub fn new() -> Self {
        Self::default()
    }
}

fn check_action_idempotency_in_mem(
    state: &InMemoryState,
    scope: IdempotencyScope,
    idempotency_key: Option<&str>,
    booking_id: Uuid,
    fingerprint: &str,
) -> Result<bool, ApiError> {
    if let Some(key) = idempotency_key {
        let map_key = (scope.as_str().to_string(), key.to_string());
        if let Some(existing) = state.idempotency.get(&map_key) {
            if existing.booking_id != booking_id || existing.request_fingerprint != fingerprint {
                return Err(ApiError::Conflict(
                    "idempotency_key already used for a different booking action".to_string(),
                ));
            }
            return Ok(true);
        }
    }
    Ok(false)
}

#[async_trait]
impl PublicBookingStore for InMemoryPublicBookingStore {
    async fn create_hold(
        &self,
        validated: ValidatedCreateHold,
        now: DateTime<Utc>,
    ) -> Result<CreateHoldOutcome, ApiError> {
        let mut state = self.inner.write().await;
        let idem_map_key = (
            IdempotencyScope::BookingCreate.as_str().to_string(),
            validated.idempotency_key.clone(),
        );

        if let Some(existing_idem) = state.idempotency.get(&idem_map_key) {
            if existing_idem.request_fingerprint != validated.request_fingerprint {
                return Err(ApiError::Conflict(
                    "idempotency_key already used with a different booking payload".to_string(),
                ));
            }
            if let Some(existing_booking) = state.bookings.get(&existing_idem.booking_id) {
                return Ok(CreateHoldOutcome::Existing(existing_booking.clone()));
            }
        }

        let has_slot_conflict = state.bookings.values().any(|b| {
            b.booking_status.holds_slot()
                && slots_overlap(
                    validated.slot_start_at,
                    validated.slot_end_at,
                    b.slot_start_at,
                    b.slot_end_at,
                )
        });
        if has_slot_conflict {
            return Err(ApiError::Conflict(
                "requested photography slot is currently unavailable".to_string(),
            ));
        }

        let booking_id = Uuid::new_v4();
        let order_nsu = generate_order_nsu(booking_id, validated.package_pricing.package_code);
        let record = PublicBookingRecord {
            booking_id,
            idempotency_key: validated.idempotency_key.clone(),
            order_nsu,
            slot_start_at: validated.slot_start_at,
            slot_end_at: validated.slot_end_at,
            slot_city: validated.slot_city,
            service_kind: validated.service_kind,
            notes: validated.notes,
            hold_expires_at: validated.hold_expires_at,
            package_code: validated.package_pricing.package_code,
            catalog_version: validated.package_pricing.catalog_version,
            treated_photos: validated.package_pricing.treated_photos,
            catalog_pix_cents: validated.package_pricing.pix_cents,
            catalog_card_cents: validated.package_pricing.card_cents,
            extra_photo_cents: validated.package_pricing.extra_photo_cents,
            expected_deposit_cents: validated.package_pricing.expected_deposit_cents,
            pix_discount_bps: validated.pix_discount_bps,
            deposit_invoice_amount_cents: None,
            deposit_paid_cents: None,
            deposit_installments: None,
            deposit_capture_method: None,
            booking_status: BookingStatus::Draft,
            contract_status: ContractStatus::NotCreated,
            payment_status: PaymentStatus::NotCreated,
            manual_review_reason: None,
            client_name: validated.client_name,
            client_cpf: validated.client_cpf,
            client_email: validated.client_email,
            client_phone: validated.client_phone,
            client_birth_date: validated.client_birth_date,
            is_minor: validated.is_minor,
            guardian: validated.guardian,
            terms_accepted: true,
            terms_accepted_at: now,
            terms_version: validated.terms_version,
            image_use_consent: validated.image_use_consent,
            image_use_consent_at: now,
            autentique_document_id: None,
            autentique_signature_url: None,
            contract_signed_at: None,
            infinitepay_slug: None,
            infinitepay_transaction_nsu: None,
            infinitepay_checkout_url: None,
            infinitepay_receipt_url: None,
            payment_verified_at: None,
            google_calendar_event_id: None,
            calendar_sync_status: CalendarSyncStatus::NotCreated,
            calendar_synced_at: None,
            confirmed_at: None,
            expired_at: None,
            canceled_at: None,
            created_at: now,
            updated_at: now,
        };

        state.idempotency.insert(
            idem_map_key,
            StoredIdempotencyEntry {
                scope: IdempotencyScope::BookingCreate,
                idempotency_key: validated.idempotency_key,
                booking_id,
                request_fingerprint: validated.request_fingerprint,
                created_at: now,
            },
        );
        state.bookings.insert(booking_id, record.clone());
        Ok(CreateHoldOutcome::Created(record))
    }

    async fn get_booking(&self, booking_id: Uuid) -> Result<Option<PublicBookingRecord>, ApiError> {
        Ok(self.inner.read().await.bookings.get(&booking_id).cloned())
    }

    async fn get_booking_by_order_nsu(
        &self,
        order_nsu: &str,
    ) -> Result<Option<PublicBookingRecord>, ApiError> {
        let state = self.inner.read().await;
        Ok(state
            .bookings
            .values()
            .find(|b| b.order_nsu == order_nsu)
            .cloned())
    }

    async fn get_booking_by_autentique_document_id(
        &self,
        document_id: &str,
    ) -> Result<Option<PublicBookingRecord>, ApiError> {
        let state = self.inner.read().await;
        Ok(state
            .bookings
            .values()
            .find(|b| b.autentique_document_id.as_deref() == Some(document_id))
            .cloned())
    }

    async fn list_pending_contract_bookings(
        &self,
        limit: usize,
    ) -> Result<Vec<PublicBookingRecord>, ApiError> {
        let state = self.inner.read().await;
        let mut list: Vec<PublicBookingRecord> = state
            .bookings
            .values()
            .filter(|b| {
                b.contract_status == ContractStatus::Pending
                    && b.autentique_document_id.is_some()
                    && !matches!(
                        b.booking_status,
                        BookingStatus::Confirmed
                            | BookingStatus::Expired
                            | BookingStatus::Canceled
                            | BookingStatus::ManualReview
                    )
            })
            .cloned()
            .collect();
        list.sort_by_key(|b| (b.updated_at, b.booking_id));
        list.truncate(limit.min(500));
        Ok(list)
    }

    async fn record_unverified_signature_webhook(
        &self,
        dedup_key: &str,
        booking_id: Option<Uuid>,
        event_kind: &str,
        payload_sha256: &str,
        outcome: &str,
        now: DateTime<Utc>,
    ) -> Result<bool, ApiError> {
        let mut state = self.inner.write().await;
        let wh_key = (
            WebhookProvider::Autentique.as_str().to_string(),
            dedup_key.to_string(),
        );
        if state.webhooks.contains_key(&wh_key) {
            return Ok(true);
        }
        state.webhooks.insert(
            wh_key,
            StoredWebhookEvent {
                event_id: Uuid::new_v4(),
                provider: WebhookProvider::Autentique,
                dedup_key: dedup_key.to_string(),
                booking_id,
                event_kind: event_kind.to_string(),
                payload_sha256: payload_sha256.to_string(),
                outcome: outcome.to_string(),
                received_at: now,
            },
        );
        Ok(false)
    }

    async fn has_webhook_event(
        &self,
        provider: WebhookProvider,
        dedup_key: &str,
    ) -> Result<bool, ApiError> {
        let state = self.inner.read().await;
        Ok(state
            .webhooks
            .contains_key(&(provider.as_str().to_string(), dedup_key.to_string())))
    }

    async fn prepare_contract_creation(
        &self,
        booking_id: Uuid,
        idempotency_key: Option<&str>,
        fingerprint: &str,
        now: DateTime<Utc>,
    ) -> Result<ContractActionPlan, ApiError> {
        let mut state = self.inner.write().await;
        let seen_key = check_action_idempotency_in_mem(
            &state,
            IdempotencyScope::ContractCreate,
            idempotency_key,
            booking_id,
            fingerprint,
        )?;
        let booking = state
            .bookings
            .get(&booking_id)
            .cloned()
            .ok_or_else(|| ApiError::NotFound("booking hold not found".to_string()))?;

        if booking.autentique_document_id.is_some() || seen_key {
            if let Some(key) = idempotency_key {
                let map_key = (
                    IdempotencyScope::ContractCreate.as_str().to_string(),
                    key.to_string(),
                );
                state
                    .idempotency
                    .entry(map_key)
                    .or_insert(StoredIdempotencyEntry {
                        scope: IdempotencyScope::ContractCreate,
                        idempotency_key: key.to_string(),
                        booking_id,
                        request_fingerprint: fingerprint.to_string(),
                        created_at: now,
                    });
            }
            return Ok(ContractActionPlan::AlreadyCreated(booking));
        }

        if matches!(
            booking.booking_status,
            BookingStatus::Expired | BookingStatus::Canceled | BookingStatus::Confirmed
        ) || now >= booking.hold_expires_at
        {
            return Err(ApiError::Conflict(
                "booking hold is not eligible for contract creation".to_string(),
            ));
        }

        Ok(ContractActionPlan::NeedsProviderCall(booking))
    }

    async fn complete_contract_creation(
        &self,
        booking_id: Uuid,
        idempotency_key: Option<&str>,
        fingerprint: &str,
        document_id: &str,
        signature_url: Option<&str>,
        now: DateTime<Utc>,
    ) -> Result<PublicBookingRecord, ApiError> {
        let mut state = self.inner.write().await;
        check_action_idempotency_in_mem(
            &state,
            IdempotencyScope::ContractCreate,
            idempotency_key,
            booking_id,
            fingerprint,
        )?;
        let updated = {
            let booking = state
                .bookings
                .get_mut(&booking_id)
                .ok_or_else(|| ApiError::NotFound("booking hold not found".to_string()))?;
            apply_contract_created_fields(booking, document_id, signature_url, now);
            booking.clone()
        };

        if let Some(key) = idempotency_key {
            let map_key = (
                IdempotencyScope::ContractCreate.as_str().to_string(),
                key.to_string(),
            );
            state
                .idempotency
                .entry(map_key)
                .or_insert(StoredIdempotencyEntry {
                    scope: IdempotencyScope::ContractCreate,
                    idempotency_key: key.to_string(),
                    booking_id,
                    request_fingerprint: fingerprint.to_string(),
                    created_at: now,
                });
        }
        Ok(updated)
    }

    async fn record_contract_error(
        &self,
        booking_id: Uuid,
        now: DateTime<Utc>,
    ) -> Result<(), ApiError> {
        let mut state = self.inner.write().await;
        if let Some(booking) = state.bookings.get_mut(&booking_id) {
            if booking.contract_status == ContractStatus::NotCreated {
                booking.contract_status = ContractStatus::Error;
                booking.updated_at = now;
            }
        }
        Ok(())
    }

    async fn update_contract_signature_url(
        &self,
        booking_id: Uuid,
        signature_url: &str,
        now: DateTime<Utc>,
    ) -> Result<bool, ApiError> {
        let trimmed = signature_url.trim();
        if trimmed.is_empty() {
            return Ok(false);
        }
        let mut state = self.inner.write().await;
        if let Some(booking) = state.bookings.get_mut(&booking_id) {
            if booking.contract_status == ContractStatus::Pending
                && booking.autentique_signature_url.is_none()
            {
                booking.autentique_signature_url = Some(trimmed.to_string());
                booking.updated_at = now;
                return Ok(true);
            }
        }
        Ok(false)
    }

    async fn prepare_checkout_creation(
        &self,
        booking_id: Uuid,
        idempotency_key: Option<&str>,
        fingerprint: &str,
        now: DateTime<Utc>,
    ) -> Result<CheckoutActionPlan, ApiError> {
        let mut state = self.inner.write().await;
        let seen_key = check_action_idempotency_in_mem(
            &state,
            IdempotencyScope::CheckoutCreate,
            idempotency_key,
            booking_id,
            fingerprint,
        )?;
        let booking = state
            .bookings
            .get(&booking_id)
            .cloned()
            .ok_or_else(|| ApiError::NotFound("booking hold not found".to_string()))?;

        if booking.infinitepay_checkout_url.is_some() || seen_key {
            if let Some(key) = idempotency_key {
                let map_key = (
                    IdempotencyScope::CheckoutCreate.as_str().to_string(),
                    key.to_string(),
                );
                state
                    .idempotency
                    .entry(map_key)
                    .or_insert(StoredIdempotencyEntry {
                        scope: IdempotencyScope::CheckoutCreate,
                        idempotency_key: key.to_string(),
                        booking_id,
                        request_fingerprint: fingerprint.to_string(),
                        created_at: now,
                    });
            }
            return Ok(CheckoutActionPlan::AlreadyCreated(booking));
        }

        if matches!(
            booking.booking_status,
            BookingStatus::Expired
                | BookingStatus::Canceled
                | BookingStatus::Confirmed
                | BookingStatus::ManualReview
        ) || now >= booking.hold_expires_at
        {
            return Err(ApiError::Conflict(
                "booking hold is not eligible for deposit checkout creation".to_string(),
            ));
        }

        Ok(CheckoutActionPlan::NeedsProviderCall(booking))
    }

    async fn complete_checkout_creation(
        &self,
        booking_id: Uuid,
        idempotency_key: Option<&str>,
        fingerprint: &str,
        checkout_url: &str,
        slug: Option<&str>,
        now: DateTime<Utc>,
    ) -> Result<PublicBookingRecord, ApiError> {
        let mut state = self.inner.write().await;
        check_action_idempotency_in_mem(
            &state,
            IdempotencyScope::CheckoutCreate,
            idempotency_key,
            booking_id,
            fingerprint,
        )?;
        let updated = {
            let booking = state
                .bookings
                .get_mut(&booking_id)
                .ok_or_else(|| ApiError::NotFound("booking hold not found".to_string()))?;
            apply_checkout_created_fields(booking, checkout_url, slug, now);
            booking.clone()
        };

        if let Some(key) = idempotency_key {
            let map_key = (
                IdempotencyScope::CheckoutCreate.as_str().to_string(),
                key.to_string(),
            );
            state
                .idempotency
                .entry(map_key)
                .or_insert(StoredIdempotencyEntry {
                    scope: IdempotencyScope::CheckoutCreate,
                    idempotency_key: key.to_string(),
                    booking_id,
                    request_fingerprint: fingerprint.to_string(),
                    created_at: now,
                });
        }
        Ok(updated)
    }

    async fn apply_signature_webhook(
        &self,
        update: SignatureWebhookUpdate<'_>,
        now: DateTime<Utc>,
    ) -> Result<WebhookApplyOutcome, ApiError> {
        let SignatureWebhookUpdate {
            dedup_key,
            document_id,
            event_kind,
            target_status,
            payload_sha256,
            hold_deposit_ttl_hours,
        } = update;
        let mut state = self.inner.write().await;
        let wh_key = (
            WebhookProvider::Autentique.as_str().to_string(),
            dedup_key.to_string(),
        );
        if let Some(existing_wh) = state.webhooks.get(&wh_key) {
            let existing_booking = existing_wh
                .booking_id
                .and_then(|id| state.bookings.get(&id).cloned());
            return Ok(WebhookApplyOutcome {
                duplicate: true,
                booking: existing_booking,
                alert_reason: None,
            });
        }

        let maybe_booking_id = state
            .bookings
            .values()
            .find(|b| b.autentique_document_id.as_deref() == Some(document_id))
            .map(|b| b.booking_id);

        let Some(booking_id) = maybe_booking_id else {
            state.webhooks.insert(
                wh_key,
                StoredWebhookEvent {
                    event_id: Uuid::new_v4(),
                    provider: WebhookProvider::Autentique,
                    dedup_key: dedup_key.to_string(),
                    booking_id: None,
                    event_kind: event_kind.to_string(),
                    payload_sha256: payload_sha256.to_string(),
                    outcome: "unmatched_document".to_string(),
                    received_at: now,
                },
            );
            return Ok(WebhookApplyOutcome {
                duplicate: false,
                booking: None,
                alert_reason: None,
            });
        };

        let (updated_booking, alert_reason) = {
            let booking = state
                .bookings
                .get_mut(&booking_id)
                .ok_or_else(|| ApiError::Internal("matched booking missing".to_string()))?;
            let alert =
                apply_signature_webhook_fields(booking, target_status, hold_deposit_ttl_hours, now);
            (booking.clone(), alert)
        };

        state.webhooks.insert(
            wh_key,
            StoredWebhookEvent {
                event_id: Uuid::new_v4(),
                provider: WebhookProvider::Autentique,
                dedup_key: dedup_key.to_string(),
                booking_id: Some(booking_id),
                event_kind: event_kind.to_string(),
                payload_sha256: payload_sha256.to_string(),
                outcome: updated_booking.booking_status.as_str().to_string(),
                received_at: now,
            },
        );

        Ok(WebhookApplyOutcome {
            duplicate: false,
            booking: Some(updated_booking),
            alert_reason,
        })
    }

    async fn apply_verified_payment(
        &self,
        dedup_key: &str,
        order_nsu: &str,
        event_kind: &str,
        payload_sha256: &str,
        verified: VerifiedPaymentUpdate,
        now: DateTime<Utc>,
    ) -> Result<WebhookApplyOutcome, ApiError> {
        let mut state = self.inner.write().await;
        let wh_key = (
            WebhookProvider::InfinitePay.as_str().to_string(),
            dedup_key.to_string(),
        );
        if let Some(existing_wh) = state.webhooks.get(&wh_key) {
            let existing_booking = existing_wh
                .booking_id
                .and_then(|id| state.bookings.get(&id).cloned());
            return Ok(WebhookApplyOutcome {
                duplicate: true,
                booking: existing_booking,
                alert_reason: None,
            });
        }

        let maybe_booking_id = state
            .bookings
            .values()
            .find(|b| b.order_nsu == order_nsu)
            .map(|b| b.booking_id);

        let Some(booking_id) = maybe_booking_id else {
            return Ok(WebhookApplyOutcome {
                duplicate: false,
                booking: None,
                alert_reason: None,
            });
        };

        let (updated_booking, alert_reason) = {
            let booking = state
                .bookings
                .get_mut(&booking_id)
                .ok_or_else(|| ApiError::Internal("matched booking missing".to_string()))?;
            let alert = apply_verified_payment_fields(booking, verified, now);
            (booking.clone(), alert)
        };

        state.webhooks.insert(
            wh_key,
            StoredWebhookEvent {
                event_id: Uuid::new_v4(),
                provider: WebhookProvider::InfinitePay,
                dedup_key: dedup_key.to_string(),
                booking_id: Some(booking_id),
                event_kind: event_kind.to_string(),
                payload_sha256: payload_sha256.to_string(),
                outcome: updated_booking.booking_status.as_str().to_string(),
                received_at: now,
            },
        );

        Ok(WebhookApplyOutcome {
            duplicate: false,
            booking: Some(updated_booking),
            alert_reason,
        })
    }

    async fn apply_payment_reversal(
        &self,
        dedup_key: &str,
        order_nsu: &str,
        event_kind: &str,
        payload_sha256: &str,
        reversal_status: PaymentStatus,
        now: DateTime<Utc>,
    ) -> Result<WebhookApplyOutcome, ApiError> {
        let mut state = self.inner.write().await;
        let wh_key = (
            WebhookProvider::InfinitePay.as_str().to_string(),
            dedup_key.to_string(),
        );
        if let Some(existing_wh) = state.webhooks.get(&wh_key) {
            let existing_booking = existing_wh
                .booking_id
                .and_then(|id| state.bookings.get(&id).cloned());
            return Ok(WebhookApplyOutcome {
                duplicate: true,
                booking: existing_booking,
                alert_reason: None,
            });
        }

        let maybe_booking_id = state
            .bookings
            .values()
            .find(|b| b.order_nsu == order_nsu)
            .map(|b| b.booking_id);

        let Some(booking_id) = maybe_booking_id else {
            return Ok(WebhookApplyOutcome {
                duplicate: false,
                booking: None,
                alert_reason: None,
            });
        };

        let (updated_booking, alert_reason) = {
            let booking = state
                .bookings
                .get_mut(&booking_id)
                .ok_or_else(|| ApiError::Internal("matched booking missing".to_string()))?;
            let alert = apply_payment_reversal_fields(booking, reversal_status, now);
            (booking.clone(), alert)
        };

        state.webhooks.insert(
            wh_key,
            StoredWebhookEvent {
                event_id: Uuid::new_v4(),
                provider: WebhookProvider::InfinitePay,
                dedup_key: dedup_key.to_string(),
                booking_id: Some(booking_id),
                event_kind: event_kind.to_string(),
                payload_sha256: payload_sha256.to_string(),
                outcome: updated_booking.booking_status.as_str().to_string(),
                received_at: now,
            },
        );

        Ok(WebhookApplyOutcome {
            duplicate: false,
            booking: Some(updated_booking),
            alert_reason,
        })
    }

    async fn sweep_expired_holds(
        &self,
        now: DateTime<Utc>,
    ) -> Result<ExpirationSweepReport, ApiError> {
        let mut state = self.inner.write().await;
        let mut expired_ids = Vec::new();

        for booking in state.bookings.values_mut() {
            let eligible = matches!(
                booking.booking_status,
                BookingStatus::Draft
                    | BookingStatus::PendingSignature
                    | BookingStatus::AwaitingDeposit
            ) && booking.payment_status != PaymentStatus::Paid
                && booking.hold_expires_at <= now;

            if eligible {
                apply_expiration_sweep_fields(booking, now);
                expired_ids.push(booking.booking_id);
            }
        }

        expired_ids.sort();
        Ok(ExpirationSweepReport {
            expired_count: expired_ids.len(),
            expired_booking_ids: expired_ids,
            swept_at: now,
        })
    }

    async fn has_local_slot_conflict(
        &self,
        slot_start_at: DateTime<Utc>,
        slot_end_at: DateTime<Utc>,
        exclude_booking_id: Option<Uuid>,
    ) -> Result<bool, ApiError> {
        let state = self.inner.read().await;
        Ok(state.bookings.values().any(|b| {
            exclude_booking_id != Some(b.booking_id)
                && b.booking_status.holds_slot()
                && slots_overlap(slot_start_at, slot_end_at, b.slot_start_at, b.slot_end_at)
        }))
    }

    async fn record_calendar_event_synced(
        &self,
        booking_id: Uuid,
        event_id: &str,
        now: DateTime<Utc>,
    ) -> Result<PublicBookingRecord, ApiError> {
        let mut state = self.inner.write().await;
        let updated = {
            let booking = state
                .bookings
                .get_mut(&booking_id)
                .ok_or_else(|| ApiError::NotFound("booking hold not found".to_string()))?;
            apply_calendar_synced_fields(booking, event_id, now);
            booking.clone()
        };
        let idem_key = booking_id.to_string();
        let map_key = (
            IdempotencyScope::CalendarEventCreate.as_str().to_string(),
            idem_key.clone(),
        );
        state
            .idempotency
            .entry(map_key)
            .or_insert(StoredIdempotencyEntry {
                scope: IdempotencyScope::CalendarEventCreate,
                idempotency_key: idem_key,
                booking_id,
                request_fingerprint: format!("calendar:{booking_id}:{event_id}"),
                created_at: now,
            });
        Ok(updated)
    }

    async fn mark_calendar_conflict_manual_review(
        &self,
        booking_id: Uuid,
        reason: &str,
        now: DateTime<Utc>,
    ) -> Result<PublicBookingRecord, ApiError> {
        let mut state = self.inner.write().await;
        let booking = state
            .bookings
            .get_mut(&booking_id)
            .ok_or_else(|| ApiError::NotFound("booking hold not found".to_string()))?;
        apply_calendar_conflict_fields(booking, reason, now);
        Ok(booking.clone())
    }

    async fn record_calendar_sync_error(
        &self,
        booking_id: Uuid,
        now: DateTime<Utc>,
    ) -> Result<PublicBookingRecord, ApiError> {
        let mut state = self.inner.write().await;
        let booking = state
            .bookings
            .get_mut(&booking_id)
            .ok_or_else(|| ApiError::NotFound("booking hold not found".to_string()))?;
        apply_calendar_error_fields(booking, now);
        Ok(booking.clone())
    }
}

pub fn apply_contract_created_fields(
    booking: &mut PublicBookingRecord,
    document_id: &str,
    signature_url: Option<&str>,
    now: DateTime<Utc>,
) -> bool {
    if booking.autentique_document_id.is_some() {
        return false;
    }
    booking.autentique_document_id = Some(document_id.to_string());
    booking.autentique_signature_url = signature_url.map(str::to_string);
    if matches!(
        booking.contract_status,
        ContractStatus::NotCreated | ContractStatus::Error
    ) {
        booking.contract_status = ContractStatus::Pending;
    }
    let derived = derive_booking_status(
        booking.booking_status,
        booking.contract_status,
        booking.payment_status,
        now >= booking.hold_expires_at,
    );
    apply_derived_lifecycle_fields(booking, derived.booking_status, derived.alert_reason, now);
    true
}

pub fn apply_checkout_created_fields(
    booking: &mut PublicBookingRecord,
    checkout_url: &str,
    slug: Option<&str>,
    now: DateTime<Utc>,
) -> bool {
    if booking.infinitepay_checkout_url.is_some() {
        return false;
    }
    booking.infinitepay_checkout_url = Some(checkout_url.to_string());
    if let Some(s) = slug {
        booking.infinitepay_slug = Some(s.to_string());
    }
    if matches!(
        booking.payment_status,
        PaymentStatus::NotCreated | PaymentStatus::Failed
    ) {
        booking.payment_status = PaymentStatus::Pending;
    }
    booking.updated_at = now;
    true
}

pub fn apply_signature_webhook_fields(
    booking: &mut PublicBookingRecord,
    target_status: ContractStatus,
    hold_deposit_ttl_hours: i64,
    now: DateTime<Utc>,
) -> Option<&'static str> {
    // Do not regress `signed` back to `pending`/`expired` on out-of-order events.
    let next_contract_status = match (booking.contract_status, target_status) {
        (ContractStatus::Signed, ContractStatus::Refused) => ContractStatus::Refused,
        (ContractStatus::Signed, _) => ContractStatus::Signed,
        (_, next) => next,
    };

    let newly_signed = booking.contract_status != ContractStatus::Signed
        && next_contract_status == ContractStatus::Signed;
    booking.contract_status = next_contract_status;

    if newly_signed {
        booking.contract_signed_at = Some(now);
        if booking.payment_status != PaymentStatus::Paid
            && !matches!(
                booking.booking_status,
                BookingStatus::Expired | BookingStatus::Canceled | BookingStatus::ManualReview
            )
            && now < booking.hold_expires_at
        {
            let deposit_deadline = now + Duration::hours(hold_deposit_ttl_hours.max(1));
            if deposit_deadline > booking.hold_expires_at {
                booking.hold_expires_at = deposit_deadline;
            }
        }
    }

    let derived = derive_booking_status(
        booking.booking_status,
        booking.contract_status,
        booking.payment_status,
        now >= booking.hold_expires_at,
    );
    apply_derived_lifecycle_fields(booking, derived.booking_status, derived.alert_reason, now);
    derived.alert_reason
}

pub fn apply_verified_payment_fields(
    booking: &mut PublicBookingRecord,
    verified: VerifiedPaymentUpdate,
    now: DateTime<Utc>,
) -> Option<&'static str> {
    booking.payment_status = PaymentStatus::Paid;
    booking.payment_verified_at = Some(booking.payment_verified_at.unwrap_or(now));
    booking.infinitepay_transaction_nsu = Some(verified.transaction_nsu);
    booking.infinitepay_slug = Some(verified.invoice_slug);
    booking.deposit_invoice_amount_cents = Some(verified.invoice_amount_cents);
    booking.deposit_paid_cents = Some(verified.paid_amount_cents);
    booking.deposit_installments = verified.installments;
    booking.deposit_capture_method = Some(verified.capture_method);
    if let Some(receipt) = verified.receipt_url {
        booking.infinitepay_receipt_url = Some(receipt);
    }

    let derived = derive_booking_status(
        booking.booking_status,
        booking.contract_status,
        booking.payment_status,
        now >= booking.hold_expires_at,
    );
    apply_derived_lifecycle_fields(booking, derived.booking_status, derived.alert_reason, now);
    derived.alert_reason
}

pub fn apply_payment_reversal_fields(
    booking: &mut PublicBookingRecord,
    reversal_status: PaymentStatus,
    now: DateTime<Utc>,
) -> Option<&'static str> {
    booking.payment_status = reversal_status;
    let derived = derive_booking_status(
        booking.booking_status,
        booking.contract_status,
        booking.payment_status,
        now >= booking.hold_expires_at,
    );
    apply_derived_lifecycle_fields(booking, derived.booking_status, derived.alert_reason, now);
    derived.alert_reason
}

pub fn apply_expiration_sweep_fields(booking: &mut PublicBookingRecord, now: DateTime<Utc>) {
    // Keep `contract_status = signed` when an awaiting-deposit hold expires;
    // move `pending` contract_status to `expired`.
    if booking.contract_status == ContractStatus::Pending {
        booking.contract_status = ContractStatus::Expired;
    }
    if booking.payment_status == PaymentStatus::Pending {
        booking.payment_status = PaymentStatus::Expired;
    }
    booking.booking_status = BookingStatus::Expired;
    booking.expired_at = Some(now);
    booking.updated_at = now;
}

pub fn apply_calendar_synced_fields(
    booking: &mut PublicBookingRecord,
    event_id: &str,
    now: DateTime<Utc>,
) {
    if booking.google_calendar_event_id.is_none() {
        booking.google_calendar_event_id = Some(event_id.to_string());
    }
    booking.calendar_sync_status = CalendarSyncStatus::Synced;
    booking.calendar_synced_at = Some(now);
    booking.updated_at = now;
}

pub fn apply_calendar_conflict_fields(
    booking: &mut PublicBookingRecord,
    reason: &str,
    now: DateTime<Utc>,
) {
    booking.booking_status = BookingStatus::ManualReview;
    booking.confirmed_at = None;
    booking.calendar_sync_status = CalendarSyncStatus::ConflictManualReview;
    booking.manual_review_reason = Some(reason.to_string());
    booking.updated_at = now;
}

pub fn apply_calendar_error_fields(booking: &mut PublicBookingRecord, now: DateTime<Utc>) {
    booking.calendar_sync_status = CalendarSyncStatus::Error;
    booking.updated_at = now;
}

pub fn apply_derived_lifecycle_fields(
    booking: &mut PublicBookingRecord,
    next_status: BookingStatus,
    alert_reason: Option<&'static str>,
    now: DateTime<Utc>,
) {
    booking.booking_status = next_status;
    if let Some(reason) = alert_reason {
        booking.manual_review_reason = Some(reason.to_string());
    }
    match next_status {
        BookingStatus::Confirmed if booking.confirmed_at.is_none() => {
            booking.confirmed_at = Some(now);
        }
        BookingStatus::Expired if booking.expired_at.is_none() => {
            booking.expired_at = Some(now);
        }
        BookingStatus::Canceled if booking.canceled_at.is_none() => {
            booking.canceled_at = Some(now);
        }
        _ => {}
    }
    booking.updated_at = now;
}
