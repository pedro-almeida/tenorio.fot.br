/*
[PT-BR]: Serviço orquestrador do fluxo público de reserva aplicando feature flags default-OFF, cálculo de preços no servidor, verificação ativa de pagamentos, logs redactados e varredura de expiração.
[EN-GB]: Public booking orchestration service enforcing default-OFF feature flags, server-side pricing, active payment verification, redacted logging, and expiration sweeps.
[AI-CTX]:
@llm-context: Orchestration service at backend/src/public_booking/service.rs.
@llm-invariant: Never confirms without signed contract AND active payment_check paid==true; rejects all disabled flows with 503 and zero outbound calls; never logs CPFs, emails, phones, or secrets.
@llm-security: Enforces constant-time HMAC check on Autentique webhooks before JSON parse and active /payment_check verification on all InfinitePay notifications.
*/

use std::sync::Arc;

use axum::http::{header, HeaderMap, StatusCode};
use chrono::{DateTime, Utc};
use uuid::Uuid;

use crate::catalog::store::CatalogStore;
use crate::error::ApiError;
use crate::public_booking::autentique_polling::{
    AdaptivePollScheduler, AutentiquePollReport, AUTENTIQUE_POLL_MAX_BATCH_SIZE,
    AUTENTIQUE_POLL_MAX_IN_FLIGHT,
};
use crate::public_booking::models::{
    min_acceptable_payment_amount_cents, resolve_package_pricing, BookingStatus, ContractStatus,
    CreateBookingHoldRequest, ExpirationSweepReport, PackageCode, PaymentStatus,
    PublicBookingConfig, PublicBookingConfigResponse, PublicBookingPackageView,
    PublicBookingRecord, PublicBookingStatusResponse, SlotAvailabilityResponse, WebhookAckResponse,
    WebhookProvider, AUTHORITATIVE_EXTRA_PHOTO_CENTS, DEFAULT_SLOT_DURATION_MINUTES,
};
use crate::public_booking::providers::autentique::{
    AutentiqueAdapter, AUTENTIQUE_SIGNATURE_HEADERS,
};
use crate::public_booking::providers::calendar::{
    deterministic_calendar_event_id, CalendarProvider, CreateCalendarEventRequest,
    GoogleCalendarAdapter,
};
use crate::public_booking::providers::infinitepay::InfinitePayAdapter;
use crate::public_booking::providers::{
    CheckoutLinkRequest, ContractCheckStatus, ContractCreationRequest, ContractSigner,
    PaymentCheckRequest, PaymentProvider, ProviderError, SignatureProvider, SignerRole,
};
use crate::public_booking::redaction::{sha256_hex, BookingLogger, StderrBookingLogSink};
use crate::public_booking::store::{
    validate_create_hold_request, CheckoutActionPlan, ContractActionPlan, CreateHoldOutcome,
    InMemoryPublicBookingStore, PublicBookingStore, VerifiedPaymentUpdate,
};

pub type ClockFn = Arc<dyn Fn() -> DateTime<Utc> + Send + Sync>;

#[derive(Clone)]
pub struct PublicBookingService {
    config: PublicBookingConfig,
    store: Arc<dyn PublicBookingStore>,
    signature_provider: Arc<dyn SignatureProvider>,
    payment_provider: Arc<dyn PaymentProvider>,
    calendar_provider: Arc<dyn CalendarProvider>,
    logger: BookingLogger,
    clock: ClockFn,
    poll_scheduler: Arc<tokio::sync::Mutex<AdaptivePollScheduler>>,
    autentique_check_permit: Arc<tokio::sync::Semaphore>,
}

impl Default for PublicBookingService {
    fn default() -> Self {
        Self::default_disabled()
    }
}

impl PublicBookingService {
    pub fn default_disabled() -> Self {
        let config = PublicBookingConfig::default();
        let store = Arc::new(InMemoryPublicBookingStore::new());
        let signature_provider = Arc::new(
            AutentiqueAdapter::from_config(&config)
                .expect("default disabled AutentiqueAdapter construction"),
        );
        let payment_provider = Arc::new(
            InfinitePayAdapter::from_config(&config)
                .expect("default disabled InfinitePayAdapter construction"),
        );
        let calendar_provider = Arc::new(GoogleCalendarAdapter::disabled());
        let logger =
            BookingLogger::new(Arc::new(StderrBookingLogSink), config.configured_secrets());
        Self {
            config,
            store,
            signature_provider,
            payment_provider,
            calendar_provider,
            logger,
            clock: Arc::new(Utc::now),
            poll_scheduler: Arc::new(tokio::sync::Mutex::new(AdaptivePollScheduler::new())),
            autentique_check_permit: Arc::new(tokio::sync::Semaphore::new(
                AUTENTIQUE_POLL_MAX_IN_FLIGHT,
            )),
        }
    }

    pub fn new(
        config: PublicBookingConfig,
        store: Arc<dyn PublicBookingStore>,
        signature_provider: Arc<dyn SignatureProvider>,
        payment_provider: Arc<dyn PaymentProvider>,
        logger: BookingLogger,
    ) -> Self {
        let calendar_provider: Arc<dyn CalendarProvider> = Arc::new(GoogleCalendarAdapter::new(
            config.google_calendar_enabled,
            config.google_calendar_api_base_url.clone(),
            config.google_calendar_id.clone(),
            config.google_calendar_name.clone(),
            config.google_calendar_timezone.clone(),
            config.google_calendar_service_account_json.clone(),
        ));
        Self {
            config,
            store,
            signature_provider,
            payment_provider,
            calendar_provider,
            logger,
            clock: Arc::new(Utc::now),
            poll_scheduler: Arc::new(tokio::sync::Mutex::new(AdaptivePollScheduler::new())),
            autentique_check_permit: Arc::new(tokio::sync::Semaphore::new(
                AUTENTIQUE_POLL_MAX_IN_FLIGHT,
            )),
        }
    }

    pub fn with_calendar_provider(mut self, calendar_provider: Arc<dyn CalendarProvider>) -> Self {
        self.calendar_provider = calendar_provider;
        self
    }

    pub fn with_clock(mut self, clock: ClockFn) -> Self {
        self.clock = clock;
        self
    }

    pub fn config(&self) -> &PublicBookingConfig {
        &self.config
    }

    pub fn store(&self) -> &Arc<dyn PublicBookingStore> {
        &self.store
    }

    fn now(&self) -> DateTime<Utc> {
        (self.clock)()
    }

    fn ensure_public_booking_enabled(&self) -> Result<(), ApiError> {
        if !self.config.booking_public_enabled {
            return Err(ApiError::ServiceUnavailable(
                "public booking flow is disabled by default".to_string(),
            ));
        }
        Ok(())
    }

    fn ensure_autentique_enabled(&self) -> Result<(), ApiError> {
        if !self.config.autentique_enabled {
            return Err(ApiError::ServiceUnavailable(
                "contract signature provider is disabled by default".to_string(),
            ));
        }
        Ok(())
    }

    fn ensure_infinitepay_enabled(&self) -> Result<(), ApiError> {
        if !self.config.infinitepay_enabled {
            return Err(ApiError::ServiceUnavailable(
                "deposit checkout provider is disabled by default".to_string(),
            ));
        }
        Ok(())
    }

    pub async fn get_public_config(
        &self,
        catalog: &dyn CatalogStore,
    ) -> PublicBookingConfigResponse {
        let catalog_snapshot = catalog.get_public_catalog().await.ok();
        let codes = [
            PackageCode::Essencial,
            PackageCode::Completo,
            PackageCode::Premium,
        ];
        let mut packages = Vec::with_capacity(codes.len());
        let mut extra_photo_cents = AUTHORITATIVE_EXTRA_PHOTO_CENTS;

        for code in codes {
            let pricing = resolve_package_pricing(code, catalog_snapshot.as_ref());
            extra_photo_cents = pricing.extra_photo_cents;
            packages.push(PublicBookingPackageView {
                package_code: code,
                item_id: code.catalog_item_id().to_string(),
                name: code.display_name_ptbr().to_string(),
                treated_photos: pricing.treated_photos,
                pix_price_cents: pricing.pix_cents,
                card_price_cents: pricing.card_cents,
                deposit_card_base_cents: pricing.expected_deposit_cents,
            });
        }

        PublicBookingConfigResponse {
            booking_public_enabled: self.config.booking_public_enabled,
            autentique_enabled: self.config.booking_public_enabled
                && self.config.autentique_enabled,
            infinitepay_enabled: self.config.booking_public_enabled
                && self.config.infinitepay_enabled,
            google_calendar_enabled: self.config.booking_public_enabled
                && self.config.google_calendar_enabled,
            delivery_email_enabled: self.config.booking_public_enabled
                && self.config.delivery_email_enabled,
            pix_discount_configured: self.config.infinitepay_pix_discount_bps.is_some(),
            hold_signature_ttl_hours: self.config.hold_signature_ttl_hours,
            hold_deposit_ttl_hours: self.config.hold_deposit_ttl_hours,
            extra_photo_cents,
            packages,
        }
    }

    /// Queries real availability (local active holds + Google Calendar `"Fotografias"` when enabled).
    /// Returns ONLY free/occupied status — never exposes other event details.
    pub async fn check_slot_availability(
        &self,
        slot_start_at: DateTime<Utc>,
        slot_end_at: Option<DateTime<Utc>>,
    ) -> Result<SlotAvailabilityResponse, ApiError> {
        self.ensure_public_booking_enabled()?;
        let slot_end_at = slot_end_at.unwrap_or_else(|| {
            slot_start_at + chrono::Duration::minutes(DEFAULT_SLOT_DURATION_MINUTES)
        });
        if slot_start_at >= slot_end_at {
            return Err(ApiError::BadRequest(
                "slot_start_at must be strictly before slot_end_at".to_string(),
            ));
        }

        let mut occupied = self
            .store
            .has_local_slot_conflict(slot_start_at, slot_end_at, None)
            .await?;

        if !occupied && self.config.google_calendar_enabled {
            let busy = self
                .calendar_provider
                .query_busy_windows(slot_start_at, slot_end_at)
                .await
                .map_err(map_provider_error)?;
            occupied = busy.iter().any(|w| w.overlaps(slot_start_at, slot_end_at));
        }

        Ok(SlotAvailabilityResponse {
            slot_start_at,
            slot_end_at,
            available: !occupied,
            status: if occupied {
                "occupied".to_string()
            } else {
                "free".to_string()
            },
        })
    }

    pub async fn create_hold(
        &self,
        catalog: &dyn CatalogStore,
        req: CreateBookingHoldRequest,
        header_idempotency_key: Option<&str>,
    ) -> Result<(StatusCode, PublicBookingStatusResponse), ApiError> {
        self.ensure_public_booking_enabled()?;
        let now = self.now();

        if req.has_tampered_pricing_fields() {
            self.logger.warn(
                "ignored_client_pricing_override",
                None,
                "client payload included untrusted price/amount/discount fields; enforcing server catalog pricing",
            );
        }

        let mut normalized_req = req;
        if let Some(hdr_key) = header_idempotency_key
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            if normalized_req.idempotency_key.trim().is_empty() {
                normalized_req.idempotency_key = hdr_key.to_string();
            } else if normalized_req.idempotency_key.trim() != hdr_key {
                return Err(ApiError::BadRequest(
                    "Idempotency-Key header does not match body idempotency_key".to_string(),
                ));
            }
        }

        let package_code = PackageCode::parse_input(&normalized_req.package_code)?;
        let catalog_snapshot = catalog.get_public_catalog().await.ok();
        let pricing = resolve_package_pricing(package_code, catalog_snapshot.as_ref());

        let validated = validate_create_hold_request(
            &normalized_req,
            pricing,
            self.config.infinitepay_pix_discount_bps,
            self.config.hold_signature_ttl_hours,
            now,
        )?;

        if self.config.google_calendar_enabled {
            let busy = self
                .calendar_provider
                .query_busy_windows(validated.slot_start_at, validated.slot_end_at)
                .await
                .map_err(map_provider_error)?;
            if busy
                .iter()
                .any(|w| w.overlaps(validated.slot_start_at, validated.slot_end_at))
            {
                return Err(ApiError::Conflict(
                    "requested photography slot is currently unavailable".to_string(),
                ));
            }
        }

        match self.store.create_hold(validated, now).await? {
            CreateHoldOutcome::Created(record) => {
                self.logger.info(
                    "booking_hold_created",
                    Some(record.booking_id),
                    &format!(
                        "pkg={} deposit_cents={} is_minor={} image_consent={}",
                        record.package_code.as_str(),
                        record.expected_deposit_cents,
                        record.is_minor,
                        record.image_use_consent.as_str(),
                    ),
                );
                Ok((StatusCode::CREATED, record.to_public_response()))
            }
            CreateHoldOutcome::Existing(record) => {
                self.logger.info(
                    "booking_hold_idempotent_replay",
                    Some(record.booking_id),
                    "returned existing hold without duplicate creation",
                );
                Ok((StatusCode::OK, record.to_public_response()))
            }
        }
    }

    pub async fn get_hold_status(
        &self,
        booking_id: Uuid,
    ) -> Result<PublicBookingStatusResponse, ApiError> {
        self.ensure_public_booking_enabled()?;
        let record = self
            .store
            .get_booking(booking_id)
            .await?
            .ok_or_else(|| ApiError::NotFound("booking hold not found".to_string()))?;
        Ok(record.to_public_response())
    }

    pub async fn create_contract(
        &self,
        booking_id: Uuid,
        idempotency_key: Option<&str>,
    ) -> Result<PublicBookingStatusResponse, ApiError> {
        self.ensure_public_booking_enabled()?;
        self.ensure_autentique_enabled()?;
        let now = self.now();
        let clean_key = normalize_optional_idem_key(idempotency_key)?;
        let fingerprint = format!("contract:{booking_id}");

        let booking = match self
            .store
            .prepare_contract_creation(booking_id, clean_key.as_deref(), &fingerprint, now)
            .await?
        {
            ContractActionPlan::AlreadyCreated(existing) => {
                self.logger.info(
                    "contract_idempotent_replay",
                    Some(booking_id),
                    "returned existing contract metadata without duplicate provider call",
                );
                return Ok(existing.to_public_response());
            }
            ContractActionPlan::NeedsProviderCall(record) => record,
        };

        let signers = build_contract_signers(&booking)?;
        let provider_req = ContractCreationRequest {
            booking_id: booking.booking_id,
            order_nsu: booking.order_nsu.clone(),
            package_code: booking.package_code,
            treated_photos: booking.treated_photos,
            catalog_pix_cents: booking.catalog_pix_cents,
            catalog_card_cents: booking.catalog_card_cents,
            expected_deposit_cents: booking.expected_deposit_cents,
            extra_photo_cents: booking.extra_photo_cents,
            service_kind: booking.service_kind.clone(),
            slot_city: booking.slot_city.clone(),
            slot_start_at: booking.slot_start_at,
            slot_end_at: booking.slot_end_at,
            hold_expires_at: booking.hold_expires_at,
            is_minor: booking.is_minor,
            image_use_consent: booking.image_use_consent,
            image_use_consent_at: booking.image_use_consent_at,
            signers,
        };

        let output = match self.signature_provider.create_contract(provider_req).await {
            Ok(out) => out,
            Err(err) => {
                let _ = self.store.record_contract_error(booking_id, now).await;
                self.logger.warn(
                    "contract_provider_error",
                    Some(booking_id),
                    &err.to_string(),
                );
                return Err(map_provider_error(err));
            }
        };

        if let Some(fallback_err) = output.signature_link_error {
            self.logger.warn(
                "autentique_signature_link_fallback_failed",
                Some(booking_id),
                &format!(
                    "operation=create_contract outcome=error {}",
                    fallback_err.sanitized_detail()
                ),
            );
        }

        let updated = self
            .store
            .complete_contract_creation(
                booking_id,
                clean_key.as_deref(),
                &fingerprint,
                &output.document_id,
                output.signature_url.as_deref(),
                now,
            )
            .await?;

        self.logger.info(
            "contract_created",
            Some(booking_id),
            &format!(
                "provider={} status={} is_minor={} has_signature_url={}",
                self.signature_provider.provider_name(),
                updated.booking_status.as_str(),
                updated.is_minor,
                updated.autentique_signature_url.is_some(),
            ),
        );
        Ok(updated.to_public_response())
    }

    pub async fn create_deposit_checkout(
        &self,
        booking_id: Uuid,
        idempotency_key: Option<&str>,
    ) -> Result<PublicBookingStatusResponse, ApiError> {
        self.ensure_public_booking_enabled()?;
        self.ensure_infinitepay_enabled()?;
        let now = self.now();
        let clean_key = normalize_optional_idem_key(idempotency_key)?;
        let fingerprint = format!("checkout:{booking_id}");

        let booking = match self
            .store
            .prepare_checkout_creation(booking_id, clean_key.as_deref(), &fingerprint, now)
            .await?
        {
            CheckoutActionPlan::AlreadyCreated(existing) => {
                self.logger.info(
                    "checkout_idempotent_replay",
                    Some(booking_id),
                    "returned existing checkout link without duplicate provider call",
                );
                return Ok(existing.to_public_response());
            }
            CheckoutActionPlan::NeedsProviderCall(record) => record,
        };

        let base_url = self.config.public_base_url.trim_end_matches('/');
        let checkout_req = CheckoutLinkRequest {
            booking_id: booking.booking_id,
            order_nsu: booking.order_nsu.clone(),
            item_description: format!(
                "Sinal 50% Reserva Ensaio Fotográfico — Pacote {} ({})",
                booking.package_code.display_name_ptbr(),
                booking.order_nsu,
            ),
            // Strictly 50% of CARD price — never Pix price.
            deposit_amount_cents: booking.expected_deposit_cents,
            hold_expires_at: booking.hold_expires_at,
            redirect_url: format!("{base_url}/?reserva={}", booking.booking_id),
            webhook_url: format!("{base_url}/api/booking/webhooks/infinitepay"),
            pix_discount_bps: booking.pix_discount_bps,
            assured_installments: self.config.infinitepay_assured_installments,
            customer_name: booking.client_name.clone(),
            customer_email: booking.client_email.clone(),
            customer_phone: booking.client_phone.clone(),
        };

        let output = self
            .payment_provider
            .create_deposit_checkout(checkout_req)
            .await
            .map_err(|err| {
                self.logger.warn(
                    "checkout_provider_error",
                    Some(booking_id),
                    &err.to_string(),
                );
                map_provider_error(err)
            })?;

        let updated = self
            .store
            .complete_checkout_creation(
                booking_id,
                clean_key.as_deref(),
                &fingerprint,
                &output.checkout_url,
                output.slug.as_deref(),
                now,
            )
            .await?;

        self.logger.info(
            "deposit_checkout_created",
            Some(booking_id),
            &format!(
                "provider={} deposit_cents={}",
                self.payment_provider.provider_name(),
                updated.expected_deposit_cents,
            ),
        );
        Ok(updated.to_public_response())
    }

    pub async fn ingest_autentique_webhook(
        &self,
        headers: &HeaderMap,
        raw_body: &[u8],
    ) -> Result<WebhookAckResponse, ApiError> {
        self.ensure_autentique_enabled()?;
        let now = self.now();

        if !is_allowed_json_content_type(headers) {
            self.logger.warn(
                "autentique_webhook_content_type_rejected",
                None,
                "rejected webhook with unsupported content type",
            );
            return Err(ApiError::BadRequest(
                "invalid webhook content type".to_string(),
            ));
        }

        if raw_body.len()
            > crate::public_booking::providers::autentique::MAX_AUTENTIQUE_WEBHOOK_BYTES
        {
            self.logger.warn(
                "autentique_webhook_oversized_rejected",
                None,
                "rejected webhook exceeding maximum allowed payload size",
            );
            return Err(ApiError::BadRequest(
                "webhook payload exceeds maximum allowed size".to_string(),
            ));
        }

        let sig_header = extract_single_autentique_signature(headers).map_err(|_| {
            self.logger.warn(
                "autentique_webhook_signature_rejected",
                None,
                "rejected webhook with duplicate signature headers",
            );
            ApiError::Unauthorized("invalid webhook signature".to_string())
        })?;

        if let Err(err) = self
            .signature_provider
            .verify_webhook_signature(raw_body, sig_header)
        {
            self.logger.warn(
                "autentique_webhook_signature_rejected",
                None,
                "rejected webhook with missing or invalid HMAC signature",
            );
            return Err(match err {
                ProviderError::InvalidSignature => {
                    ApiError::Unauthorized("invalid webhook signature".to_string())
                }
                ProviderError::Misconfigured(_) => ApiError::ServiceUnavailable(
                    "webhook authentication is unavailable".to_string(),
                ),
                other => map_provider_error(other),
            });
        }

        let parsed = self
            .signature_provider
            .parse_webhook_event(raw_body)
            .map_err(|err| match err {
                ProviderError::MalformedWebhook(_) => {
                    self.logger.warn(
                        "autentique_webhook_malformed_rejected",
                        None,
                        "rejected malformed webhook payload",
                    );
                    ApiError::BadRequest("invalid webhook payload".to_string())
                }
                other => map_provider_error(other),
            })?;

        let payload_hash = sha256_hex(raw_body);
        let dedup_key = parsed.event_id.clone().unwrap_or_else(|| {
            format!(
                "{}:{}:{}",
                parsed.document_id, parsed.event_kind, payload_hash
            )
        });

        // Fast idempotency check before any lookup or upstream API confirmation.
        if self
            .store
            .has_webhook_event(WebhookProvider::Autentique, &dedup_key)
            .await?
        {
            let existing_booking = self
                .store
                .get_booking_by_autentique_document_id(&parsed.document_id)
                .await?;
            let booking_id = existing_booking.as_ref().map(|b| b.booking_id);
            let booking_status = existing_booking.as_ref().map(|b| b.booking_status);
            self.logger.info(
                "autentique_webhook_duplicate_ignored",
                booking_id,
                &format!("event_kind={}", parsed.event_kind),
            );
            return Ok(WebhookAckResponse {
                received: true,
                duplicate: true,
                booking_status,
            });
        }

        let Some(booking) = self
            .store
            .get_booking_by_autentique_document_id(&parsed.document_id)
            .await?
        else {
            let duplicate = self
                .store
                .record_unverified_signature_webhook(
                    &dedup_key,
                    None,
                    &parsed.event_kind,
                    &payload_hash,
                    "unmatched_document",
                    now,
                )
                .await?;
            self.logger.info(
                "autentique_webhook_unmatched_document",
                None,
                &format!("event_kind={} duplicate={duplicate}", parsed.event_kind),
            );
            return Ok(WebhookAckResponse {
                received: true,
                duplicate,
                booking_status: None,
            });
        };

        // Never regress an already signed contract on duplicate or out-of-order events.
        if booking.contract_status == ContractStatus::Signed {
            let duplicate = self
                .store
                .record_unverified_signature_webhook(
                    &dedup_key,
                    Some(booking.booking_id),
                    &parsed.event_kind,
                    &payload_hash,
                    "already_signed",
                    now,
                )
                .await?;
            self.logger.info(
                "autentique_webhook_already_signed",
                Some(booking.booking_id),
                &format!("event_kind={} duplicate={duplicate}", parsed.event_kind),
            );
            return Ok(WebhookAckResponse {
                received: true,
                duplicate,
                booking_status: Some(booking.booking_status),
            });
        }

        // Security invariant (issue #134): NEVER transition state from webhook payload alone.
        // When AUTENTIQUE_POLLING_ENABLED=false, do not issue any outbound API check either;
        // record the webhook for idempotency and leave booking state unchanged.
        if !self.config.autentique_polling_enabled {
            let duplicate = self
                .store
                .record_unverified_signature_webhook(
                    &dedup_key,
                    Some(booking.booking_id),
                    &parsed.event_kind,
                    &payload_hash,
                    "deferred_unverified_gate_off",
                    now,
                )
                .await?;
            self.logger.info(
                "autentique_webhook_deferred_gate_off",
                Some(booking.booking_id),
                &format!("event_kind={} duplicate={duplicate}", parsed.event_kind),
            );
            return Ok(WebhookAckResponse {
                received: true,
                duplicate,
                booking_status: Some(booking.booking_status),
            });
        }

        // Webhook acts strictly as a wake-up trigger to accelerate active API confirmation.
        {
            let mut scheduler = self.poll_scheduler.lock().await;
            scheduler.schedule_immediate(booking.booking_id, booking.created_at, now);
        }

        // Enforce strictly at most 1 in-flight Autentique verification at a time.
        let Ok(_permit) = self.autentique_check_permit.try_acquire() else {
            let duplicate = self
                .store
                .record_unverified_signature_webhook(
                    &dedup_key,
                    Some(booking.booking_id),
                    &parsed.event_kind,
                    &payload_hash,
                    "deferred_in_flight",
                    now,
                )
                .await?;
            self.logger.info(
                "autentique_webhook_deferred_in_flight",
                Some(booking.booking_id),
                &format!("event_kind={} duplicate={duplicate}", parsed.event_kind),
            );
            return Ok(WebhookAckResponse {
                received: true,
                duplicate,
                booking_status: Some(booking.booking_status),
            });
        };

        let result = self
            .verify_and_apply_contract_status(
                &booking,
                &dedup_key,
                &parsed.event_kind,
                &payload_hash,
                "autentique_webhook",
                now,
            )
            .await?;

        Ok(WebhookAckResponse {
            received: true,
            duplicate: result.duplicate,
            booking_status: Some(result.booking_status),
        })
    }

    pub async fn ingest_infinitepay_webhook(
        &self,
        raw_body: &[u8],
    ) -> Result<WebhookAckResponse, ApiError> {
        self.ensure_infinitepay_enabled()?;
        let now = self.now();

        let parsed = self
            .payment_provider
            .parse_webhook_notification(raw_body)
            .map_err(map_provider_error)?;
        let payload_hash = sha256_hex(raw_body);

        let Some(booking) = self
            .store
            .get_booking_by_order_nsu(&parsed.order_nsu)
            .await?
        else {
            self.logger.warn(
                "infinitepay_webhook_unknown_order_nsu",
                None,
                "webhook order_nsu did not match any booking hold",
            );
            return Ok(WebhookAckResponse {
                received: true,
                duplicate: false,
                booking_status: None,
            });
        };

        let Some(tx_nsu) = parsed
            .transaction_nsu
            .clone()
            .or_else(|| booking.infinitepay_transaction_nsu.clone())
        else {
            self.logger.warn(
                "infinitepay_webhook_missing_transaction_nsu",
                Some(booking.booking_id),
                "ignoring unverified notification lacking transaction_nsu",
            );
            return Ok(WebhookAckResponse {
                received: true,
                duplicate: false,
                booking_status: Some(booking.booking_status),
            });
        };

        let Some(slug) = parsed
            .invoice_slug
            .clone()
            .or_else(|| booking.infinitepay_slug.clone())
        else {
            self.logger.warn(
                "infinitepay_webhook_missing_slug",
                Some(booking.booking_id),
                "ignoring unverified notification lacking invoice_slug",
            );
            return Ok(WebhookAckResponse {
                received: true,
                duplicate: false,
                booking_status: Some(booking.booking_status),
            });
        };

        let is_reversal_hint = matches!(
            parsed.lifecycle_hint,
            Some(PaymentStatus::Refunded | PaymentStatus::Canceled)
        );
        let dedup_key = if is_reversal_hint {
            format!("{}:{}:{}", booking.order_nsu, tx_nsu, parsed.event_kind)
        } else {
            format!("{}:{}:paid", booking.order_nsu, tx_nsu)
        };

        // Fast deduplication check before invoking upstream `/payment_check`.
        if self
            .store
            .has_webhook_event(WebhookProvider::InfinitePay, &dedup_key)
            .await?
        {
            self.logger.info(
                "infinitepay_webhook_duplicate_ignored",
                Some(booking.booking_id),
                &format!("event_kind={}", parsed.event_kind),
            );
            return Ok(WebhookAckResponse {
                received: true,
                duplicate: true,
                booking_status: Some(booking.booking_status),
            });
        }

        // Security rule: NEVER trust InfinitePay webhook payload alone; ALWAYS call `/payment_check`.
        let check = self
            .payment_provider
            .check_payment(PaymentCheckRequest {
                order_nsu: booking.order_nsu.clone(),
                transaction_nsu: tx_nsu.clone(),
                slug: slug.clone(),
            })
            .await
            .map_err(|err| {
                self.logger.warn(
                    "infinitepay_payment_check_error",
                    Some(booking.booking_id),
                    &err.to_string(),
                );
                map_provider_error(err)
            })?;

        if check.success && check.paid {
            let returned_order_nsu = check.order_nsu.as_deref().unwrap_or(&booking.order_nsu);
            if returned_order_nsu != booking.order_nsu {
                self.logger.alert(
                    "infinitepay_order_nsu_mismatch",
                    Some(booking.booking_id),
                    "payment_check order_nsu did not match booking record; refusing confirmation",
                );
                return Ok(WebhookAckResponse {
                    received: true,
                    duplicate: false,
                    booking_status: Some(booking.booking_status),
                });
            }

            let min_amount = min_acceptable_payment_amount_cents(
                booking.expected_deposit_cents,
                booking.pix_discount_bps,
                check.capture_method,
            );
            if check.amount_cents < min_amount || check.paid_amount_cents < min_amount {
                self.logger.alert(
                    "infinitepay_deposit_underpayment_detected",
                    Some(booking.booking_id),
                    &format!(
                        "amount_cents={} paid_amount_cents={} min_expected_cents={min_amount}",
                        check.amount_cents, check.paid_amount_cents
                    ),
                );
                let underpaid_dedup = format!("{}:{}:underpaid", booking.order_nsu, tx_nsu);
                let outcome = self
                    .store
                    .apply_payment_reversal(
                        &underpaid_dedup,
                        &booking.order_nsu,
                        "underpaid_manual_review",
                        &payload_hash,
                        PaymentStatus::Refunded,
                        now,
                    )
                    .await?;
                return Ok(WebhookAckResponse {
                    received: true,
                    duplicate: outcome.duplicate,
                    booking_status: outcome.booking.map(|b| b.booking_status),
                });
            }

            let outcome = self
                .store
                .apply_verified_payment(
                    &dedup_key,
                    &booking.order_nsu,
                    &parsed.event_kind,
                    &payload_hash,
                    VerifiedPaymentUpdate {
                        transaction_nsu: tx_nsu,
                        invoice_slug: slug,
                        invoice_amount_cents: check.amount_cents,
                        paid_amount_cents: check.paid_amount_cents,
                        installments: check.installments,
                        capture_method: check.capture_method,
                        receipt_url: check.receipt_url.or(parsed.receipt_url),
                    },
                    now,
                )
                .await?;

            let mut final_booking = outcome.booking;
            if !outcome.duplicate {
                if let Some(record) = final_booking.take() {
                    final_booking = Some(
                        self.finalize_calendar_sync_if_confirmed(record, now)
                            .await?,
                    );
                }
            }

            if let Some(reason) = outcome.alert_reason {
                self.logger.alert(
                    "booking_manual_review_alert",
                    Some(booking.booking_id),
                    &format!("source=infinitepay_verified_payment reason={reason}"),
                );
            } else if !outcome.duplicate {
                self.logger.info(
                    "infinitepay_deposit_verified",
                    Some(booking.booking_id),
                    &format!(
                        "capture_method={} paid_cents={} next_status={:?}",
                        check.capture_method.as_str(),
                        check.paid_amount_cents,
                        final_booking.as_ref().map(|b| b.booking_status.as_str())
                    ),
                );
            }

            return Ok(WebhookAckResponse {
                received: true,
                duplicate: outcome.duplicate,
                booking_status: final_booking.map(|b| b.booking_status),
            });
        }

        // `payment_check` returned `paid == false`.
        if let Some(reversal_status) = parsed.lifecycle_hint {
            if matches!(
                reversal_status,
                PaymentStatus::Refunded | PaymentStatus::Canceled
            ) && (booking.payment_status == PaymentStatus::Paid
                || booking.booking_status == BookingStatus::Confirmed)
            {
                let outcome = self
                    .store
                    .apply_payment_reversal(
                        &dedup_key,
                        &booking.order_nsu,
                        &parsed.event_kind,
                        &payload_hash,
                        reversal_status,
                        now,
                    )
                    .await?;
                if let Some(reason) = outcome.alert_reason {
                    self.logger.alert(
                        "booking_manual_review_alert",
                        Some(booking.booking_id),
                        &format!("source=infinitepay_reversal reason={reason}"),
                    );
                }
                return Ok(WebhookAckResponse {
                    received: true,
                    duplicate: outcome.duplicate,
                    booking_status: outcome.booking.map(|b| b.booking_status),
                });
            }
        }

        self.logger.warn(
            "infinitepay_webhook_unverified_not_paid",
            Some(booking.booking_id),
            "payment_check returned paid=false; booking state unchanged",
        );
        Ok(WebhookAckResponse {
            received: true,
            duplicate: false,
            booking_status: Some(booking.booking_status),
        })
    }

    /// Re-checks Google Calendar `"Fotografias"` availability immediately before final
    /// confirmation/event creation. Runs ONLY when `contract_status == signed` AND
    /// `payment_status == paid` (active `payment_check`). On concurrent overlap, moves
    /// the booking to `manual_review` instead of double-booking.
    async fn finalize_calendar_sync_if_confirmed(
        &self,
        booking: PublicBookingRecord,
        now: DateTime<Utc>,
    ) -> Result<PublicBookingRecord, ApiError> {
        if !self.config.google_calendar_enabled {
            return Ok(booking);
        }
        if booking.booking_status != BookingStatus::Confirmed
            || booking.contract_status != ContractStatus::Signed
            || booking.payment_status != PaymentStatus::Paid
        {
            return Ok(booking);
        }
        if booking.google_calendar_event_id.is_some() {
            return Ok(booking);
        }

        let det_event_id = deterministic_calendar_event_id(booking.booking_id);
        let busy = self
            .calendar_provider
            .query_busy_windows(booking.slot_start_at, booking.slot_end_at)
            .await
            .map_err(map_provider_error)?;

        let has_external_conflict = busy.iter().any(|w| {
            w.overlaps(booking.slot_start_at, booking.slot_end_at)
                && w.internal_event_id.as_deref() != Some(det_event_id.as_str())
        });

        if has_external_conflict {
            let moved = self
                .store
                .mark_calendar_conflict_manual_review(
                    booking.booking_id,
                    "calendar_slot_conflict_on_confirm",
                    now,
                )
                .await?;
            self.logger.alert(
                "booking_manual_review_alert",
                Some(booking.booking_id),
                "source=google_calendar_recheck reason=calendar_slot_conflict_on_confirm",
            );
            return Ok(moved);
        }

        let event_resp = match self
            .calendar_provider
            .create_confirmed_event(CreateCalendarEventRequest {
                booking_id: booking.booking_id,
                deterministic_event_id: det_event_id,
                package_code: booking.package_code,
                service_kind: booking.service_kind.clone(),
                slot_city: booking.slot_city.clone(),
                slot_start_at: booking.slot_start_at,
                slot_end_at: booking.slot_end_at,
                timezone: self.config.google_calendar_timezone.clone(),
            })
            .await
        {
            Ok(resp) => resp,
            Err(err) => {
                let _ = self
                    .store
                    .record_calendar_sync_error(booking.booking_id, now)
                    .await;
                self.logger.warn(
                    "google_calendar_sync_error",
                    Some(booking.booking_id),
                    &err.to_string(),
                );
                return Err(map_provider_error(err));
            }
        };

        let synced = self
            .store
            .record_calendar_event_synced(booking.booking_id, &event_resp.event_id, now)
            .await?;

        self.logger.info(
            "google_calendar_event_synced",
            Some(booking.booking_id),
            &format!("created={}", event_resp.created),
        );
        Ok(synced)
    }

    pub async fn run_expiration_sweep(&self) -> Result<ExpirationSweepReport, ApiError> {
        self.run_expiration_sweep_at(self.now()).await
    }

    pub async fn run_expiration_sweep_at(
        &self,
        now: DateTime<Utc>,
    ) -> Result<ExpirationSweepReport, ApiError> {
        let report = self.store.sweep_expired_holds(now).await?;
        if report.expired_count > 0 {
            self.logger.info(
                "expiration_sweep_completed",
                None,
                &format!("expired_count={}", report.expired_count),
            );
        }
        Ok(report)
    }

    /// Runs one adaptive polling cycle over pending Autentique contracts.
    /// No-op when `AUTENTIQUE_ENABLED` or `AUTENTIQUE_POLLING_ENABLED` is `false`.
    pub async fn run_autentique_poll_cycle(&self) -> Result<AutentiquePollReport, ApiError> {
        self.run_autentique_poll_cycle_at(self.now()).await
    }

    pub async fn run_autentique_poll_cycle_at(
        &self,
        now: DateTime<Utc>,
    ) -> Result<AutentiquePollReport, ApiError> {
        if !(self.config.autentique_enabled && self.config.autentique_polling_enabled) {
            return Ok(AutentiquePollReport::disabled(now));
        }

        // Enforce strictly at most 1 in-flight verification cycle at a time.
        let Ok(_permit) = self.autentique_check_permit.try_acquire() else {
            return Ok(AutentiquePollReport::skipped_in_flight(now));
        };

        let pending = self.store.list_pending_contract_bookings(100).await?;
        let candidates: Vec<(Uuid, DateTime<Utc>)> = pending
            .iter()
            .map(|b| (b.booking_id, b.created_at))
            .collect();

        let due_ids = {
            let scheduler = self.poll_scheduler.lock().await;
            scheduler.select_due_batch(&candidates, now, AUTENTIQUE_POLL_MAX_BATCH_SIZE)
        };

        let mut report = AutentiquePollReport {
            disabled: false,
            skipped_in_flight: false,
            candidates_found: candidates.len(),
            checked_count: 0,
            transitioned_count: 0,
            pending_count: 0,
            inconclusive_count: 0,
            error_count: 0,
            signature_link_backfill_error_count: 0,
            polled_at: now,
        };

        for booking_id in due_ids {
            let Some(booking) = pending.iter().find(|b| b.booking_id == booking_id) else {
                continue;
            };
            let Some(ref document_id) = booking.autentique_document_id else {
                continue;
            };
            let dedup_key = format!("poll:{document_id}");
            let payload_hash = sha256_hex(dedup_key.as_bytes());
            report.checked_count += 1;

            let outcome = self
                .verify_and_apply_contract_status(
                    booking,
                    &dedup_key,
                    "polling.check",
                    &payload_hash,
                    "autentique_poll",
                    now,
                )
                .await?;
            if outcome.signature_link_backfill_error {
                report.signature_link_backfill_error_count += 1;
            }
            match outcome.kind {
                VerificationOutcomeKind::Transitioned => report.transitioned_count += 1,
                VerificationOutcomeKind::Pending => report.pending_count += 1,
                VerificationOutcomeKind::Inconclusive => report.inconclusive_count += 1,
                VerificationOutcomeKind::Error => report.error_count += 1,
            }
        }

        if report.checked_count > 0 {
            self.logger.info(
                "autentique_poll_cycle_completed",
                None,
                &format!(
                    "candidates={} checked={} transitioned={} pending={} inconclusive={} errors={} signature_link_backfill_errors={}",
                    report.candidates_found,
                    report.checked_count,
                    report.transitioned_count,
                    report.pending_count,
                    report.inconclusive_count,
                    report.error_count,
                    report.signature_link_backfill_error_count,
                ),
            );
        }

        Ok(report)
    }

    pub async fn autentique_next_poll_at(&self, booking_id: Uuid) -> Option<DateTime<Utc>> {
        let scheduler = self.poll_scheduler.lock().await;
        scheduler.entry(booking_id).map(|e| e.next_check_at)
    }

    /// Queries the Autentique API directly and only transitions booking/contract state
    /// when the API authoritatively confirms a terminal status (FullySigned / Refused / Expired).
    /// Partial signatures, pending, inconclusive responses, timeouts, or API errors never
    /// change state and are rescheduled via the adaptive backoff policy.
    async fn verify_and_apply_contract_status(
        &self,
        booking: &PublicBookingRecord,
        dedup_key: &str,
        event_kind: &str,
        payload_hash: &str,
        source: &'static str,
        now: DateTime<Utc>,
    ) -> Result<ContractVerificationResult, ApiError> {
        let Some(ref document_id) = booking.autentique_document_id else {
            return Ok(ContractVerificationResult {
                kind: VerificationOutcomeKind::Inconclusive,
                duplicate: false,
                booking_status: booking.booking_status,
                signature_link_backfill_error: false,
            });
        };

        let check = match self
            .signature_provider
            .check_contract_status_with_hint(document_id, Some(&booking.client_email))
            .await
        {
            Ok(check) => check,
            Err(_) => {
                let next_interval = {
                    let mut scheduler = self.poll_scheduler.lock().await;
                    scheduler.record_error_or_inconclusive(
                        booking.booking_id,
                        booking.created_at,
                        now,
                    )
                };
                let duplicate = if source == "autentique_webhook" {
                    self.store
                        .record_unverified_signature_webhook(
                            dedup_key,
                            Some(booking.booking_id),
                            event_kind,
                            payload_hash,
                            "deferred_api_error",
                            now,
                        )
                        .await?
                } else {
                    false
                };
                self.logger.warn(
                    "autentique_contract_check_error",
                    Some(booking.booking_id),
                    &format!("source={source} next_interval_secs={next_interval}"),
                );
                return Ok(ContractVerificationResult {
                    kind: VerificationOutcomeKind::Error,
                    duplicate,
                    booking_status: booking.booking_status,
                    signature_link_backfill_error: false,
                });
            }
        };

        let target_status = match check.status {
            ContractCheckStatus::FullySigned => ContractStatus::Signed,
            ContractCheckStatus::Refused => ContractStatus::Refused,
            ContractCheckStatus::Expired => ContractStatus::Expired,
            ContractCheckStatus::Pending => {
                let mut signature_link_backfill_error = false;
                if booking.autentique_signature_url.is_none() {
                    if let Some(ref sig_url) = check.signature_url {
                        if self
                            .store
                            .update_contract_signature_url(booking.booking_id, sig_url, now)
                            .await?
                        {
                            self.logger.info(
                                "autentique_signature_url_backfilled",
                                Some(booking.booking_id),
                                &format!("source={source}"),
                            );
                        }
                    } else if let Some(fallback_err) = check.signature_link_error {
                        signature_link_backfill_error = true;
                        self.logger.warn(
                            "autentique_signature_link_backfill_failed",
                            Some(booking.booking_id),
                            &format!(
                                "source={source} operation=check_contract_status outcome=error {}",
                                fallback_err.sanitized_detail()
                            ),
                        );
                    }
                }
                let next_interval = {
                    let mut scheduler = self.poll_scheduler.lock().await;
                    scheduler.record_pending(booking.booking_id, booking.created_at, now)
                };
                let duplicate = if source == "autentique_webhook" {
                    self.store
                        .record_unverified_signature_webhook(
                            dedup_key,
                            Some(booking.booking_id),
                            event_kind,
                            payload_hash,
                            "deferred_pending",
                            now,
                        )
                        .await?
                } else {
                    false
                };
                self.logger.info(
                    "autentique_contract_check_pending",
                    Some(booking.booking_id),
                    &format!(
                        "source={source} signer_count={} signed_count={} next_interval_secs={next_interval} backfill_error={signature_link_backfill_error}",
                        check.signer_count, check.signed_count
                    ),
                );
                return Ok(ContractVerificationResult {
                    kind: VerificationOutcomeKind::Pending,
                    duplicate,
                    booking_status: booking.booking_status,
                    signature_link_backfill_error,
                });
            }
            ContractCheckStatus::Inconclusive => {
                let next_interval = {
                    let mut scheduler = self.poll_scheduler.lock().await;
                    scheduler.record_error_or_inconclusive(
                        booking.booking_id,
                        booking.created_at,
                        now,
                    )
                };
                let duplicate = if source == "autentique_webhook" {
                    self.store
                        .record_unverified_signature_webhook(
                            dedup_key,
                            Some(booking.booking_id),
                            event_kind,
                            payload_hash,
                            "deferred_inconclusive",
                            now,
                        )
                        .await?
                } else {
                    false
                };
                self.logger.warn(
                    "autentique_contract_check_inconclusive",
                    Some(booking.booking_id),
                    &format!(
                        "source={source} signer_count={} next_interval_secs={next_interval}",
                        check.signer_count
                    ),
                );
                return Ok(ContractVerificationResult {
                    kind: VerificationOutcomeKind::Inconclusive,
                    duplicate,
                    booking_status: booking.booking_status,
                    signature_link_backfill_error: false,
                });
            }
        };

        // Authoritative API transition using deterministic dedup key so polls and webhooks stay idempotent.
        let apply_dedup_key = if source == "autentique_poll" {
            format!("poll:{document_id}:{}", target_status.as_str())
        } else {
            dedup_key.to_string()
        };

        let outcome = self
            .store
            .apply_signature_webhook(
                crate::public_booking::store::SignatureWebhookUpdate {
                    dedup_key: &apply_dedup_key,
                    document_id,
                    event_kind,
                    target_status,
                    payload_sha256: payload_hash,
                    hold_deposit_ttl_hours: self.config.hold_deposit_ttl_hours,
                },
                now,
            )
            .await?;

        let mut final_booking = outcome.booking;
        if !outcome.duplicate {
            if let Some(record) = final_booking.take() {
                final_booking = Some(
                    self.finalize_calendar_sync_if_confirmed(record, now)
                        .await?,
                );
            }
        }

        {
            let mut scheduler = self.poll_scheduler.lock().await;
            scheduler.remove(booking.booking_id);
        }

        let booking_status = final_booking
            .as_ref()
            .map(|b| b.booking_status)
            .unwrap_or(booking.booking_status);

        if let Some(reason) = outcome.alert_reason {
            self.logger.alert(
                "booking_manual_review_alert",
                Some(booking.booking_id),
                &format!("source={source} reason={reason}"),
            );
        } else if !outcome.duplicate {
            self.logger.info(
                "autentique_contract_verified",
                Some(booking.booking_id),
                &format!(
                    "source={source} target_status={} signer_count={} signed_count={} rejected_count={} next_status={}",
                    target_status.as_str(),
                    check.signer_count,
                    check.signed_count,
                    check.rejected_count,
                    booking_status.as_str(),
                ),
            );
        }

        Ok(ContractVerificationResult {
            kind: VerificationOutcomeKind::Transitioned,
            duplicate: outcome.duplicate,
            booking_status,
            signature_link_backfill_error: false,
        })
    }
}

enum VerificationOutcomeKind {
    Transitioned,
    Pending,
    Inconclusive,
    Error,
}

struct ContractVerificationResult {
    kind: VerificationOutcomeKind,
    duplicate: bool,
    booking_status: BookingStatus,
    signature_link_backfill_error: bool,
}

fn normalize_optional_idem_key(raw: Option<&str>) -> Result<Option<String>, ApiError> {
    let Some(val) = raw.map(str::trim).filter(|s| !s.is_empty()) else {
        return Ok(None);
    };
    if val.chars().count() > 128 || val.chars().any(char::is_control) {
        return Err(ApiError::BadRequest(
            "idempotency_key must be 1..=128 printable characters".to_string(),
        ));
    }
    Ok(Some(val.to_string()))
}

fn build_contract_signers(booking: &PublicBookingRecord) -> Result<Vec<ContractSigner>, ApiError> {
    let mut signers = Vec::with_capacity(2);
    if booking.is_minor {
        let guardian = booking.guardian.as_ref().ok_or_else(|| {
            ApiError::BadRequest(
                "minor booking is missing mandatory legal guardian metadata".to_string(),
            )
        })?;
        // Legal guardian is always included as a required signer for minors (< 18).
        signers.push(ContractSigner {
            role: SignerRole::LegalGuardian,
            name: guardian.name.clone(),
            cpf: guardian.cpf.clone(),
            email: guardian.email.clone(),
            phone: guardian.phone.clone(),
            relationship: Some(guardian.relationship.clone()),
        });
    }
    signers.push(ContractSigner {
        role: SignerRole::Client,
        name: booking.client_name.clone(),
        cpf: booking.client_cpf.clone(),
        email: Some(booking.client_email.clone()),
        phone: Some(booking.client_phone.clone()),
        relationship: None,
    });
    Ok(signers)
}

fn map_provider_error(err: ProviderError) -> ApiError {
    match err {
        ProviderError::Disabled(msg) | ProviderError::Misconfigured(msg) => {
            ApiError::ServiceUnavailable(msg)
        }
        ProviderError::InvalidSignature => {
            ApiError::Unauthorized("invalid webhook signature".to_string())
        }
        ProviderError::MalformedWebhook(msg) => ApiError::BadRequest(msg),
        ProviderError::Upstream(_) => {
            ApiError::ServiceUnavailable("external provider request failed".to_string())
        }
    }
}

fn is_allowed_json_content_type(headers: &HeaderMap) -> bool {
    let Some(raw) = headers
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
    else {
        return false;
    };
    let mut parts = raw.split(';');
    let Some(media_type) = parts.next().map(str::trim) else {
        return false;
    };
    if !media_type.eq_ignore_ascii_case("application/json") {
        return false;
    }
    match (parts.next(), parts.next()) {
        (None, None) => true,
        (Some(param), None) => {
            let Some((key, val)) = param.trim().split_once('=') else {
                return false;
            };
            key.trim().eq_ignore_ascii_case("charset")
                && val.trim().trim_matches('"').eq_ignore_ascii_case("utf-8")
        }
        _ => false,
    }
}

fn extract_single_autentique_signature(headers: &HeaderMap) -> Result<Option<&str>, ()> {
    let mut found: Option<&str> = None;
    for name in AUTENTIQUE_SIGNATURE_HEADERS {
        let mut values = headers.get_all(*name).iter();
        let Some(first) = values.next() else {
            continue;
        };
        if values.next().is_some() {
            return Err(());
        }
        if found.is_some() {
            return Err(());
        }
        found = first.to_str().ok().map(str::trim).filter(|s| !s.is_empty());
    }
    Ok(found)
}
