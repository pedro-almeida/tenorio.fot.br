/*
[PT-BR]: Implementação PostgreSQL (SQLx) do PublicBookingStore utilizando transações explícitas, SELECT FOR UPDATE, chaves de idempotência e deduplicação de webhooks.
[EN-GB]: PostgreSQL (SQLx) implementation of PublicBookingStore using explicit transactions, SELECT FOR UPDATE, idempotency keys, and webhook deduplication.
[AI-CTX]:
@llm-context: PostgreSQL adapter at backend/src/public_booking/postgres.rs.
@llm-invariant: Semantically identical to InMemoryPublicBookingStore; serializes slot creation via pg_advisory_xact_lock and state transitions via SELECT ... FOR UPDATE.
@llm-security: Parameterized SQL queries only; zero raw PII or secret logging; stores only SHA-256 webhook payload digests.
*/

use async_trait::async_trait;
use chrono::{DateTime, Duration, Utc};
use sqlx::postgres::PgRow;
use sqlx::{PgPool, Postgres, Row, Transaction};
use uuid::Uuid;

use crate::error::ApiError;
use crate::public_booking::models::{
    derive_booking_status, BookingStatus, CalendarSyncStatus, ContractStatus, DepositCaptureMethod,
    ExpirationSweepReport, IdempotencyScope, ImageUseConsent, PackageCode, PaymentStatus,
    PublicBookingRecord, ValidatedGuardian, WebhookProvider,
};
use crate::public_booking::store::{
    apply_derived_lifecycle_fields, generate_order_nsu, CheckoutActionPlan, ContractActionPlan,
    CreateHoldOutcome, PublicBookingStore, ValidatedCreateHold, VerifiedPaymentUpdate,
    WebhookApplyOutcome,
};

const SLOT_ADVISORY_LOCK_KEY: i64 = 0x5445_4e4f_5249_4f09; // "TENORIO\t"

const SELECT_PUBLIC_BOOKING_COLS: &str = r#"
    booking_id, idempotency_key, order_nsu,
    slot_start_at, slot_end_at, slot_city, service_kind, notes, hold_expires_at,
    package_code, catalog_version, treated_photos,
    catalog_pix_cents, catalog_card_cents, extra_photo_cents, expected_deposit_cents,
    pix_discount_bps, deposit_invoice_amount_cents, deposit_paid_cents,
    deposit_installments, deposit_capture_method,
    booking_status, contract_status, payment_status, manual_review_reason,
    client_name, client_cpf, client_email, client_phone, client_birth_date,
    is_minor, guardian_name, guardian_cpf, guardian_email, guardian_phone, guardian_relationship,
    terms_accepted, terms_accepted_at, terms_version,
    image_use_consent, image_use_consent_at,
    autentique_document_id, autentique_signature_url, contract_signed_at,
    infinitepay_slug, infinitepay_transaction_nsu, infinitepay_checkout_url,
    infinitepay_receipt_url, payment_verified_at,
    google_calendar_event_id, calendar_sync_status, calendar_synced_at,
    confirmed_at, expired_at, canceled_at, created_at, updated_at
"#;

#[derive(Clone)]
pub struct PgPublicBookingStore {
    pool: PgPool,
}

impl PgPublicBookingStore {
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }
}

fn map_booking_row(row: &PgRow) -> Result<PublicBookingRecord, ApiError> {
    let package_code_raw: String = row.try_get("package_code")?;
    let package_code = PackageCode::parse_input(&package_code_raw)
        .map_err(|_| ApiError::Internal(format!("invalid db package_code '{package_code_raw}'")))?;

    let booking_status_raw: String = row.try_get("booking_status")?;
    let booking_status = BookingStatus::from_str_checked(&booking_status_raw)?;

    let contract_status_raw: String = row.try_get("contract_status")?;
    let contract_status = ContractStatus::from_str_checked(&contract_status_raw)?;

    let payment_status_raw: String = row.try_get("payment_status")?;
    let payment_status = PaymentStatus::from_str_checked(&payment_status_raw)?;

    let capture_raw: Option<String> = row.try_get("deposit_capture_method")?;
    let deposit_capture_method = DepositCaptureMethod::from_db_opt(capture_raw.as_deref())?;

    let consent_raw: String = row.try_get("image_use_consent")?;
    let image_use_consent = ImageUseConsent::from_str_checked(&consent_raw)
        .map_err(|_| ApiError::Internal(format!("invalid db image_use_consent '{consent_raw}'")))?;

    let calendar_sync_raw: String = row.try_get("calendar_sync_status")?;
    let calendar_sync_status = CalendarSyncStatus::from_str_checked(&calendar_sync_raw)?;

    let is_minor: bool = row.try_get("is_minor")?;
    let guardian = if is_minor {
        let name: Option<String> = row.try_get("guardian_name")?;
        let cpf: Option<String> = row.try_get("guardian_cpf")?;
        let relationship: Option<String> = row.try_get("guardian_relationship")?;
        match (name, cpf, relationship) {
            (Some(name), Some(cpf), Some(relationship)) => Some(ValidatedGuardian {
                name,
                cpf,
                email: row.try_get("guardian_email")?,
                phone: row.try_get("guardian_phone")?,
                relationship,
            }),
            _ => None,
        }
    } else {
        None
    };

    Ok(PublicBookingRecord {
        booking_id: row.try_get("booking_id")?,
        idempotency_key: row.try_get("idempotency_key")?,
        order_nsu: row.try_get("order_nsu")?,
        slot_start_at: row.try_get("slot_start_at")?,
        slot_end_at: row.try_get("slot_end_at")?,
        slot_city: row.try_get("slot_city")?,
        service_kind: row.try_get("service_kind")?,
        notes: row.try_get("notes")?,
        hold_expires_at: row.try_get("hold_expires_at")?,
        package_code,
        catalog_version: row.try_get("catalog_version")?,
        treated_photos: row.try_get("treated_photos")?,
        catalog_pix_cents: row.try_get("catalog_pix_cents")?,
        catalog_card_cents: row.try_get("catalog_card_cents")?,
        extra_photo_cents: row.try_get("extra_photo_cents")?,
        expected_deposit_cents: row.try_get("expected_deposit_cents")?,
        pix_discount_bps: row.try_get("pix_discount_bps")?,
        deposit_invoice_amount_cents: row.try_get("deposit_invoice_amount_cents")?,
        deposit_paid_cents: row.try_get("deposit_paid_cents")?,
        deposit_installments: row.try_get("deposit_installments")?,
        deposit_capture_method,
        booking_status,
        contract_status,
        payment_status,
        manual_review_reason: row.try_get("manual_review_reason")?,
        client_name: row.try_get("client_name")?,
        client_cpf: row.try_get("client_cpf")?,
        client_email: row.try_get("client_email")?,
        client_phone: row.try_get("client_phone")?,
        client_birth_date: row.try_get("client_birth_date")?,
        is_minor,
        guardian,
        terms_accepted: row.try_get("terms_accepted")?,
        terms_accepted_at: row.try_get("terms_accepted_at")?,
        terms_version: row.try_get("terms_version")?,
        image_use_consent,
        image_use_consent_at: row.try_get("image_use_consent_at")?,
        autentique_document_id: row.try_get("autentique_document_id")?,
        autentique_signature_url: row.try_get("autentique_signature_url")?,
        contract_signed_at: row.try_get("contract_signed_at")?,
        infinitepay_slug: row.try_get("infinitepay_slug")?,
        infinitepay_transaction_nsu: row.try_get("infinitepay_transaction_nsu")?,
        infinitepay_checkout_url: row.try_get("infinitepay_checkout_url")?,
        infinitepay_receipt_url: row.try_get("infinitepay_receipt_url")?,
        payment_verified_at: row.try_get("payment_verified_at")?,
        google_calendar_event_id: row.try_get("google_calendar_event_id")?,
        calendar_sync_status,
        calendar_synced_at: row.try_get("calendar_synced_at")?,
        confirmed_at: row.try_get("confirmed_at")?,
        expired_at: row.try_get("expired_at")?,
        canceled_at: row.try_get("canceled_at")?,
        created_at: row.try_get("created_at")?,
        updated_at: row.try_get("updated_at")?,
    })
}

async fn check_action_idempotency_pg(
    tx: &mut Transaction<'_, Postgres>,
    scope: IdempotencyScope,
    idempotency_key: Option<&str>,
    booking_id: Uuid,
    fingerprint: &str,
) -> Result<bool, ApiError> {
    let Some(key) = idempotency_key else {
        return Ok(false);
    };
    let row = sqlx::query(
        r#"
        SELECT booking_id, request_fingerprint
        FROM idempotency_keys
        WHERE scope = $1 AND idempotency_key = $2
        "#,
    )
    .bind(scope.as_str())
    .bind(key)
    .fetch_optional(&mut **tx)
    .await?;

    if let Some(row) = row {
        let existing_booking_id: Uuid = row.try_get("booking_id")?;
        let existing_fp: String = row.try_get("request_fingerprint")?;
        if existing_booking_id != booking_id || existing_fp != fingerprint {
            return Err(ApiError::Conflict(
                "idempotency_key already used for a different booking action".to_string(),
            ));
        }
        return Ok(true);
    }
    Ok(false)
}

async fn upsert_idempotency_pg(
    tx: &mut Transaction<'_, Postgres>,
    scope: IdempotencyScope,
    idempotency_key: Option<&str>,
    booking_id: Uuid,
    fingerprint: &str,
    now: DateTime<Utc>,
) -> Result<(), ApiError> {
    let Some(key) = idempotency_key else {
        return Ok(());
    };
    sqlx::query(
        r#"
        INSERT INTO idempotency_keys (scope, idempotency_key, booking_id, request_fingerprint, created_at)
        VALUES ($1, $2, $3, $4, $5)
        ON CONFLICT (scope, idempotency_key) DO NOTHING
        "#,
    )
    .bind(scope.as_str())
    .bind(key)
    .bind(booking_id)
    .bind(fingerprint)
    .bind(now)
    .execute(&mut **tx)
    .await?;
    Ok(())
}

async fn fetch_booking_for_update_by_id(
    tx: &mut Transaction<'_, Postgres>,
    booking_id: Uuid,
) -> Result<Option<PublicBookingRecord>, ApiError> {
    let sql = format!(
        "SELECT {SELECT_PUBLIC_BOOKING_COLS} FROM public_bookings WHERE booking_id = $1 FOR UPDATE"
    );
    let row = sqlx::query(&sql)
        .bind(booking_id)
        .fetch_optional(&mut **tx)
        .await?;
    row.as_ref().map(map_booking_row).transpose()
}

async fn persist_locked_booking(
    tx: &mut Transaction<'_, Postgres>,
    booking: &PublicBookingRecord,
) -> Result<(), ApiError> {
    sqlx::query(
        r#"
        UPDATE public_bookings SET
            hold_expires_at = $2,
            deposit_invoice_amount_cents = $3,
            deposit_paid_cents = $4,
            deposit_installments = $5,
            deposit_capture_method = $6,
            booking_status = $7,
            contract_status = $8,
            payment_status = $9,
            manual_review_reason = $10,
            autentique_document_id = $11,
            autentique_signature_url = $12,
            contract_signed_at = $13,
            infinitepay_slug = $14,
            infinitepay_transaction_nsu = $15,
            infinitepay_checkout_url = $16,
            infinitepay_receipt_url = $17,
            payment_verified_at = $18,
            confirmed_at = $19,
            expired_at = $20,
            canceled_at = $21,
            updated_at = $22
        WHERE booking_id = $1
        "#,
    )
    .bind(booking.booking_id)
    .bind(booking.hold_expires_at)
    .bind(booking.deposit_invoice_amount_cents)
    .bind(booking.deposit_paid_cents)
    .bind(booking.deposit_installments)
    .bind(booking.deposit_capture_method.map(|m| m.as_str()))
    .bind(booking.booking_status.as_str())
    .bind(booking.contract_status.as_str())
    .bind(booking.payment_status.as_str())
    .bind(&booking.manual_review_reason)
    .bind(&booking.autentique_document_id)
    .bind(&booking.autentique_signature_url)
    .bind(booking.contract_signed_at)
    .bind(&booking.infinitepay_slug)
    .bind(&booking.infinitepay_transaction_nsu)
    .bind(&booking.infinitepay_checkout_url)
    .bind(&booking.infinitepay_receipt_url)
    .bind(booking.payment_verified_at)
    .bind(booking.confirmed_at)
    .bind(booking.expired_at)
    .bind(booking.canceled_at)
    .bind(booking.updated_at)
    .execute(&mut **tx)
    .await?;
    Ok(())
}

#[async_trait]
impl PublicBookingStore for PgPublicBookingStore {
    async fn create_hold(
        &self,
        validated: ValidatedCreateHold,
        now: DateTime<Utc>,
    ) -> Result<CreateHoldOutcome, ApiError> {
        let mut tx = self.pool.begin().await?;
        sqlx::query("SELECT pg_advisory_xact_lock($1)")
            .bind(SLOT_ADVISORY_LOCK_KEY)
            .execute(&mut *tx)
            .await?;

        let existing_idem = sqlx::query(
            r#"
            SELECT booking_id, request_fingerprint
            FROM idempotency_keys
            WHERE scope = $1 AND idempotency_key = $2
            "#,
        )
        .bind(IdempotencyScope::BookingCreate.as_str())
        .bind(&validated.idempotency_key)
        .fetch_optional(&mut *tx)
        .await?;

        if let Some(idem_row) = existing_idem {
            let existing_booking_id: Uuid = idem_row.try_get("booking_id")?;
            let existing_fp: String = idem_row.try_get("request_fingerprint")?;
            if existing_fp != validated.request_fingerprint {
                return Err(ApiError::Conflict(
                    "idempotency_key already used with a different booking payload".to_string(),
                ));
            }
            let existing = fetch_booking_for_update_by_id(&mut tx, existing_booking_id)
                .await?
                .ok_or_else(|| ApiError::Internal("idempotent booking row missing".to_string()))?;
            tx.commit().await?;
            return Ok(CreateHoldOutcome::Existing(existing));
        }

        let conflict = sqlx::query(
            r#"
            SELECT 1
            FROM public_bookings
            WHERE booking_status IN ('draft', 'pending_signature', 'awaiting_deposit', 'confirmed', 'manual_review')
              AND slot_start_at < $2
              AND slot_end_at > $1
            LIMIT 1
            "#,
        )
        .bind(validated.slot_start_at)
        .bind(validated.slot_end_at)
        .fetch_optional(&mut *tx)
        .await?;

        if conflict.is_some() {
            return Err(ApiError::Conflict(
                "requested photography slot is currently unavailable".to_string(),
            ));
        }

        let booking_id = Uuid::new_v4();
        let order_nsu = generate_order_nsu(booking_id, validated.package_pricing.package_code);
        let (g_name, g_cpf, g_email, g_phone, g_rel) = match &validated.guardian {
            Some(g) => (
                Some(g.name.as_str()),
                Some(g.cpf.as_str()),
                g.email.as_deref(),
                g.phone.as_deref(),
                Some(g.relationship.as_str()),
            ),
            None => (None, None, None, None, None),
        };

        let insert_sql = format!(
            r#"
            INSERT INTO public_bookings (
                booking_id, idempotency_key, order_nsu,
                slot_start_at, slot_end_at, slot_city, service_kind, notes, hold_expires_at,
                package_code, catalog_version, treated_photos,
                catalog_pix_cents, catalog_card_cents, extra_photo_cents, expected_deposit_cents,
                pix_discount_bps,
                booking_status, contract_status, payment_status,
                client_name, client_cpf, client_email, client_phone, client_birth_date,
                is_minor, guardian_name, guardian_cpf, guardian_email, guardian_phone, guardian_relationship,
                terms_accepted, terms_accepted_at, terms_version,
                image_use_consent, image_use_consent_at,
                created_at, updated_at
            )
            VALUES (
                $1, $2, $3,
                $4, $5, $6, $7, $8, $9,
                $10, $11, $12,
                $13, $14, $15, $16,
                $17,
                'draft', 'not_created', 'not_created',
                $18, $19, $20, $21, $22,
                $23, $24, $25, $26, $27, $28,
                TRUE, $29, $30,
                $31, $29,
                $29, $29
            )
            RETURNING {SELECT_PUBLIC_BOOKING_COLS}
            "#
        );

        let inserted_row = sqlx::query(&insert_sql)
            .bind(booking_id)
            .bind(&validated.idempotency_key)
            .bind(&order_nsu)
            .bind(validated.slot_start_at)
            .bind(validated.slot_end_at)
            .bind(&validated.slot_city)
            .bind(&validated.service_kind)
            .bind(&validated.notes)
            .bind(validated.hold_expires_at)
            .bind(validated.package_pricing.package_code.as_str())
            .bind(validated.package_pricing.catalog_version)
            .bind(validated.package_pricing.treated_photos)
            .bind(validated.package_pricing.pix_cents)
            .bind(validated.package_pricing.card_cents)
            .bind(validated.package_pricing.extra_photo_cents)
            .bind(validated.package_pricing.expected_deposit_cents)
            .bind(validated.pix_discount_bps)
            .bind(&validated.client_name)
            .bind(&validated.client_cpf)
            .bind(&validated.client_email)
            .bind(&validated.client_phone)
            .bind(validated.client_birth_date)
            .bind(validated.is_minor)
            .bind(g_name)
            .bind(g_cpf)
            .bind(g_email)
            .bind(g_phone)
            .bind(g_rel)
            .bind(now)
            .bind(&validated.terms_version)
            .bind(validated.image_use_consent.as_str())
            .fetch_one(&mut *tx)
            .await?;

        upsert_idempotency_pg(
            &mut tx,
            IdempotencyScope::BookingCreate,
            Some(&validated.idempotency_key),
            booking_id,
            &validated.request_fingerprint,
            now,
        )
        .await?;

        let record = map_booking_row(&inserted_row)?;
        tx.commit().await?;
        Ok(CreateHoldOutcome::Created(record))
    }

    async fn get_booking(&self, booking_id: Uuid) -> Result<Option<PublicBookingRecord>, ApiError> {
        let sql = format!(
            "SELECT {SELECT_PUBLIC_BOOKING_COLS} FROM public_bookings WHERE booking_id = $1"
        );
        let row = sqlx::query(&sql)
            .bind(booking_id)
            .fetch_optional(&self.pool)
            .await?;
        row.as_ref().map(map_booking_row).transpose()
    }

    async fn get_booking_by_order_nsu(
        &self,
        order_nsu: &str,
    ) -> Result<Option<PublicBookingRecord>, ApiError> {
        let sql = format!(
            "SELECT {SELECT_PUBLIC_BOOKING_COLS} FROM public_bookings WHERE order_nsu = $1"
        );
        let row = sqlx::query(&sql)
            .bind(order_nsu)
            .fetch_optional(&self.pool)
            .await?;
        row.as_ref().map(map_booking_row).transpose()
    }

    async fn has_webhook_event(
        &self,
        provider: WebhookProvider,
        dedup_key: &str,
    ) -> Result<bool, ApiError> {
        let row = sqlx::query(
            "SELECT 1 FROM webhook_events WHERE provider = $1 AND dedup_key = $2 LIMIT 1",
        )
        .bind(provider.as_str())
        .bind(dedup_key)
        .fetch_optional(&self.pool)
        .await?;
        Ok(row.is_some())
    }

    async fn prepare_contract_creation(
        &self,
        booking_id: Uuid,
        idempotency_key: Option<&str>,
        fingerprint: &str,
        now: DateTime<Utc>,
    ) -> Result<ContractActionPlan, ApiError> {
        let mut tx = self.pool.begin().await?;
        let seen_key = check_action_idempotency_pg(
            &mut tx,
            IdempotencyScope::ContractCreate,
            idempotency_key,
            booking_id,
            fingerprint,
        )
        .await?;

        let booking = fetch_booking_for_update_by_id(&mut tx, booking_id)
            .await?
            .ok_or_else(|| ApiError::NotFound("booking hold not found".to_string()))?;

        if booking.autentique_document_id.is_some() || seen_key {
            upsert_idempotency_pg(
                &mut tx,
                IdempotencyScope::ContractCreate,
                idempotency_key,
                booking_id,
                fingerprint,
                now,
            )
            .await?;
            tx.commit().await?;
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

        tx.commit().await?;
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
        let mut tx = self.pool.begin().await?;
        check_action_idempotency_pg(
            &mut tx,
            IdempotencyScope::ContractCreate,
            idempotency_key,
            booking_id,
            fingerprint,
        )
        .await?;

        let mut booking = fetch_booking_for_update_by_id(&mut tx, booking_id)
            .await?
            .ok_or_else(|| ApiError::NotFound("booking hold not found".to_string()))?;

        if booking.autentique_document_id.is_none() {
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
            apply_derived_lifecycle_fields(
                &mut booking,
                derived.booking_status,
                derived.alert_reason,
                now,
            );
            persist_locked_booking(&mut tx, &booking).await?;
        }

        upsert_idempotency_pg(
            &mut tx,
            IdempotencyScope::ContractCreate,
            idempotency_key,
            booking_id,
            fingerprint,
            now,
        )
        .await?;

        tx.commit().await?;
        Ok(booking)
    }

    async fn record_contract_error(
        &self,
        booking_id: Uuid,
        now: DateTime<Utc>,
    ) -> Result<(), ApiError> {
        sqlx::query(
            r#"
            UPDATE public_bookings
            SET contract_status = 'error', updated_at = $2
            WHERE booking_id = $1 AND contract_status = 'not_created'
            "#,
        )
        .bind(booking_id)
        .bind(now)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    async fn prepare_checkout_creation(
        &self,
        booking_id: Uuid,
        idempotency_key: Option<&str>,
        fingerprint: &str,
        now: DateTime<Utc>,
    ) -> Result<CheckoutActionPlan, ApiError> {
        let mut tx = self.pool.begin().await?;
        let seen_key = check_action_idempotency_pg(
            &mut tx,
            IdempotencyScope::CheckoutCreate,
            idempotency_key,
            booking_id,
            fingerprint,
        )
        .await?;

        let booking = fetch_booking_for_update_by_id(&mut tx, booking_id)
            .await?
            .ok_or_else(|| ApiError::NotFound("booking hold not found".to_string()))?;

        if booking.infinitepay_checkout_url.is_some() || seen_key {
            upsert_idempotency_pg(
                &mut tx,
                IdempotencyScope::CheckoutCreate,
                idempotency_key,
                booking_id,
                fingerprint,
                now,
            )
            .await?;
            tx.commit().await?;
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

        tx.commit().await?;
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
        let mut tx = self.pool.begin().await?;
        check_action_idempotency_pg(
            &mut tx,
            IdempotencyScope::CheckoutCreate,
            idempotency_key,
            booking_id,
            fingerprint,
        )
        .await?;

        let mut booking = fetch_booking_for_update_by_id(&mut tx, booking_id)
            .await?
            .ok_or_else(|| ApiError::NotFound("booking hold not found".to_string()))?;

        if booking.infinitepay_checkout_url.is_none() {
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
            persist_locked_booking(&mut tx, &booking).await?;
        }

        upsert_idempotency_pg(
            &mut tx,
            IdempotencyScope::CheckoutCreate,
            idempotency_key,
            booking_id,
            fingerprint,
            now,
        )
        .await?;

        tx.commit().await?;
        Ok(booking)
    }

    async fn apply_signature_webhook(
        &self,
        update: crate::public_booking::store::SignatureWebhookUpdate<'_>,
        now: DateTime<Utc>,
    ) -> Result<WebhookApplyOutcome, ApiError> {
        let crate::public_booking::store::SignatureWebhookUpdate {
            dedup_key,
            document_id,
            event_kind,
            target_status,
            payload_sha256,
            hold_deposit_ttl_hours,
        } = update;
        let mut tx = self.pool.begin().await?;

        let existing_wh = sqlx::query(
            "SELECT booking_id FROM webhook_events WHERE provider = $1 AND dedup_key = $2",
        )
        .bind(WebhookProvider::Autentique.as_str())
        .bind(dedup_key)
        .fetch_optional(&mut *tx)
        .await?;

        if let Some(wh_row) = existing_wh {
            let existing_id: Option<Uuid> = wh_row.try_get("booking_id")?;
            let existing_booking = match existing_id {
                Some(id) => fetch_booking_for_update_by_id(&mut tx, id).await?,
                None => None,
            };
            tx.commit().await?;
            return Ok(WebhookApplyOutcome {
                duplicate: true,
                booking: existing_booking,
                alert_reason: None,
            });
        }

        let sql = format!(
            "SELECT {SELECT_PUBLIC_BOOKING_COLS} FROM public_bookings WHERE autentique_document_id = $1 FOR UPDATE"
        );
        let maybe_row = sqlx::query(&sql)
            .bind(document_id)
            .fetch_optional(&mut *tx)
            .await?;

        let Some(row) = maybe_row else {
            let inserted = sqlx::query(
                r#"
                INSERT INTO webhook_events (
                    event_id, provider, dedup_key, booking_id, event_kind, payload_sha256, outcome, received_at
                )
                VALUES ($1, $2, $3, NULL, $4, $5, 'unmatched_document', $6)
                ON CONFLICT (provider, dedup_key) DO NOTHING
                "#,
            )
            .bind(Uuid::new_v4())
            .bind(WebhookProvider::Autentique.as_str())
            .bind(dedup_key)
            .bind(event_kind)
            .bind(payload_sha256)
            .bind(now)
            .execute(&mut *tx)
            .await?;

            tx.commit().await?;
            return Ok(WebhookApplyOutcome {
                duplicate: inserted.rows_affected() == 0,
                booking: None,
                alert_reason: None,
            });
        };

        let mut booking = map_booking_row(&row)?;

        let inserted = sqlx::query(
            r#"
            INSERT INTO webhook_events (
                event_id, provider, dedup_key, booking_id, event_kind, payload_sha256, outcome, received_at
            )
            VALUES ($1, $2, $3, $4, $5, $6, 'processing', $7)
            ON CONFLICT (provider, dedup_key) DO NOTHING
            "#,
        )
        .bind(Uuid::new_v4())
        .bind(WebhookProvider::Autentique.as_str())
        .bind(dedup_key)
        .bind(booking.booking_id)
        .bind(event_kind)
        .bind(payload_sha256)
        .bind(now)
        .execute(&mut *tx)
        .await?;

        if inserted.rows_affected() == 0 {
            tx.commit().await?;
            return Ok(WebhookApplyOutcome {
                duplicate: true,
                booking: Some(booking),
                alert_reason: None,
            });
        }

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
        apply_derived_lifecycle_fields(
            &mut booking,
            derived.booking_status,
            derived.alert_reason,
            now,
        );
        persist_locked_booking(&mut tx, &booking).await?;

        sqlx::query(
            "UPDATE webhook_events SET outcome = $3 WHERE provider = $1 AND dedup_key = $2",
        )
        .bind(WebhookProvider::Autentique.as_str())
        .bind(dedup_key)
        .bind(booking.booking_status.as_str())
        .execute(&mut *tx)
        .await?;

        tx.commit().await?;
        Ok(WebhookApplyOutcome {
            duplicate: false,
            booking: Some(booking),
            alert_reason: derived.alert_reason,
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
        let mut tx = self.pool.begin().await?;

        let existing_wh = sqlx::query(
            "SELECT booking_id FROM webhook_events WHERE provider = $1 AND dedup_key = $2",
        )
        .bind(WebhookProvider::InfinitePay.as_str())
        .bind(dedup_key)
        .fetch_optional(&mut *tx)
        .await?;

        if let Some(wh_row) = existing_wh {
            let existing_id: Option<Uuid> = wh_row.try_get("booking_id")?;
            let existing_booking = match existing_id {
                Some(id) => fetch_booking_for_update_by_id(&mut tx, id).await?,
                None => None,
            };
            tx.commit().await?;
            return Ok(WebhookApplyOutcome {
                duplicate: true,
                booking: existing_booking,
                alert_reason: None,
            });
        }

        let sql = format!(
            "SELECT {SELECT_PUBLIC_BOOKING_COLS} FROM public_bookings WHERE order_nsu = $1 FOR UPDATE"
        );
        let Some(row) = sqlx::query(&sql)
            .bind(order_nsu)
            .fetch_optional(&mut *tx)
            .await?
        else {
            tx.commit().await?;
            return Ok(WebhookApplyOutcome {
                duplicate: false,
                booking: None,
                alert_reason: None,
            });
        };

        let mut booking = map_booking_row(&row)?;

        let inserted = sqlx::query(
            r#"
            INSERT INTO webhook_events (
                event_id, provider, dedup_key, booking_id, event_kind, payload_sha256, outcome, received_at
            )
            VALUES ($1, $2, $3, $4, $5, $6, 'processing', $7)
            ON CONFLICT (provider, dedup_key) DO NOTHING
            "#,
        )
        .bind(Uuid::new_v4())
        .bind(WebhookProvider::InfinitePay.as_str())
        .bind(dedup_key)
        .bind(booking.booking_id)
        .bind(event_kind)
        .bind(payload_sha256)
        .bind(now)
        .execute(&mut *tx)
        .await?;

        if inserted.rows_affected() == 0 {
            tx.commit().await?;
            return Ok(WebhookApplyOutcome {
                duplicate: true,
                booking: Some(booking),
                alert_reason: None,
            });
        }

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
        apply_derived_lifecycle_fields(
            &mut booking,
            derived.booking_status,
            derived.alert_reason,
            now,
        );
        persist_locked_booking(&mut tx, &booking).await?;

        sqlx::query(
            "UPDATE webhook_events SET outcome = $3 WHERE provider = $1 AND dedup_key = $2",
        )
        .bind(WebhookProvider::InfinitePay.as_str())
        .bind(dedup_key)
        .bind(booking.booking_status.as_str())
        .execute(&mut *tx)
        .await?;

        tx.commit().await?;
        Ok(WebhookApplyOutcome {
            duplicate: false,
            booking: Some(booking),
            alert_reason: derived.alert_reason,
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
        let mut tx = self.pool.begin().await?;

        let existing_wh = sqlx::query(
            "SELECT booking_id FROM webhook_events WHERE provider = $1 AND dedup_key = $2",
        )
        .bind(WebhookProvider::InfinitePay.as_str())
        .bind(dedup_key)
        .fetch_optional(&mut *tx)
        .await?;

        if let Some(wh_row) = existing_wh {
            let existing_id: Option<Uuid> = wh_row.try_get("booking_id")?;
            let existing_booking = match existing_id {
                Some(id) => fetch_booking_for_update_by_id(&mut tx, id).await?,
                None => None,
            };
            tx.commit().await?;
            return Ok(WebhookApplyOutcome {
                duplicate: true,
                booking: existing_booking,
                alert_reason: None,
            });
        }

        let sql = format!(
            "SELECT {SELECT_PUBLIC_BOOKING_COLS} FROM public_bookings WHERE order_nsu = $1 FOR UPDATE"
        );
        let Some(row) = sqlx::query(&sql)
            .bind(order_nsu)
            .fetch_optional(&mut *tx)
            .await?
        else {
            tx.commit().await?;
            return Ok(WebhookApplyOutcome {
                duplicate: false,
                booking: None,
                alert_reason: None,
            });
        };

        let mut booking = map_booking_row(&row)?;

        let inserted = sqlx::query(
            r#"
            INSERT INTO webhook_events (
                event_id, provider, dedup_key, booking_id, event_kind, payload_sha256, outcome, received_at
            )
            VALUES ($1, $2, $3, $4, $5, $6, 'processing', $7)
            ON CONFLICT (provider, dedup_key) DO NOTHING
            "#,
        )
        .bind(Uuid::new_v4())
        .bind(WebhookProvider::InfinitePay.as_str())
        .bind(dedup_key)
        .bind(booking.booking_id)
        .bind(event_kind)
        .bind(payload_sha256)
        .bind(now)
        .execute(&mut *tx)
        .await?;

        if inserted.rows_affected() == 0 {
            tx.commit().await?;
            return Ok(WebhookApplyOutcome {
                duplicate: true,
                booking: Some(booking),
                alert_reason: None,
            });
        }

        booking.payment_status = reversal_status;
        let derived = derive_booking_status(
            booking.booking_status,
            booking.contract_status,
            booking.payment_status,
            now >= booking.hold_expires_at,
        );
        apply_derived_lifecycle_fields(
            &mut booking,
            derived.booking_status,
            derived.alert_reason,
            now,
        );
        persist_locked_booking(&mut tx, &booking).await?;

        sqlx::query(
            "UPDATE webhook_events SET outcome = $3 WHERE provider = $1 AND dedup_key = $2",
        )
        .bind(WebhookProvider::InfinitePay.as_str())
        .bind(dedup_key)
        .bind(booking.booking_status.as_str())
        .execute(&mut *tx)
        .await?;

        tx.commit().await?;
        Ok(WebhookApplyOutcome {
            duplicate: false,
            booking: Some(booking),
            alert_reason: derived.alert_reason,
        })
    }

    async fn sweep_expired_holds(
        &self,
        now: DateTime<Utc>,
    ) -> Result<ExpirationSweepReport, ApiError> {
        let mut tx = self.pool.begin().await?;
        let sql = format!(
            r#"
            SELECT {SELECT_PUBLIC_BOOKING_COLS}
            FROM public_bookings
            WHERE booking_status IN ('draft', 'pending_signature', 'awaiting_deposit')
              AND payment_status <> 'paid'
              AND hold_expires_at <= $1
            ORDER BY booking_id ASC
            FOR UPDATE
            "#
        );

        let rows = sqlx::query(&sql).bind(now).fetch_all(&mut *tx).await?;
        let mut expired_ids = Vec::with_capacity(rows.len());

        for row in rows {
            let mut booking = map_booking_row(&row)?;
            if booking.contract_status == ContractStatus::Pending {
                booking.contract_status = ContractStatus::Expired;
            }
            if booking.payment_status == PaymentStatus::Pending {
                booking.payment_status = PaymentStatus::Expired;
            }
            booking.booking_status = BookingStatus::Expired;
            booking.expired_at = Some(now);
            booking.updated_at = now;
            persist_locked_booking(&mut tx, &booking).await?;
            expired_ids.push(booking.booking_id);
        }

        tx.commit().await?;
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
        let count: i64 = sqlx::query_scalar(
            r#"
            SELECT COUNT(*)
            FROM public_bookings
            WHERE booking_status IN ('draft', 'pending_signature', 'awaiting_deposit', 'confirmed', 'manual_review')
              AND slot_start_at < $2
              AND slot_end_at > $1
              AND ($3::uuid IS NULL OR booking_id <> $3)
            "#,
        )
        .bind(slot_start_at)
        .bind(slot_end_at)
        .bind(exclude_booking_id)
        .fetch_one(&self.pool)
        .await?;
        Ok(count > 0)
    }

    async fn record_calendar_event_synced(
        &self,
        booking_id: Uuid,
        event_id: &str,
        now: DateTime<Utc>,
    ) -> Result<PublicBookingRecord, ApiError> {
        let mut tx = self.pool.begin().await?;
        let select_sql = format!(
            "SELECT {SELECT_PUBLIC_BOOKING_COLS} FROM public_bookings WHERE booking_id = $1 FOR UPDATE"
        );
        let row = sqlx::query(&select_sql)
            .bind(booking_id)
            .fetch_optional(&mut *tx)
            .await?
            .ok_or_else(|| ApiError::NotFound("booking hold not found".to_string()))?;
        let mut booking = map_booking_row(&row)?;
        if booking.google_calendar_event_id.is_none() {
            booking.google_calendar_event_id = Some(event_id.to_string());
        }
        booking.calendar_sync_status = CalendarSyncStatus::Synced;
        booking.calendar_synced_at = Some(now);
        booking.updated_at = now;

        sqlx::query(
            r#"
            UPDATE public_bookings
            SET google_calendar_event_id = $2,
                calendar_sync_status = $3,
                calendar_synced_at = $4,
                updated_at = $5
            WHERE booking_id = $1
            "#,
        )
        .bind(booking.booking_id)
        .bind(&booking.google_calendar_event_id)
        .bind(booking.calendar_sync_status.as_str())
        .bind(booking.calendar_synced_at)
        .bind(booking.updated_at)
        .execute(&mut *tx)
        .await?;

        sqlx::query(
            r#"
            INSERT INTO idempotency_keys (scope, idempotency_key, booking_id, request_fingerprint, created_at)
            VALUES ('calendar_event_create', $1, $2, $3, $4)
            ON CONFLICT (scope, idempotency_key) DO NOTHING
            "#,
        )
        .bind(booking.booking_id.to_string())
        .bind(booking.booking_id)
        .bind(format!("calendar:{}:{}", booking.booking_id, event_id))
        .bind(now)
        .execute(&mut *tx)
        .await?;

        tx.commit().await?;
        Ok(booking)
    }

    async fn mark_calendar_conflict_manual_review(
        &self,
        booking_id: Uuid,
        reason: &str,
        now: DateTime<Utc>,
    ) -> Result<PublicBookingRecord, ApiError> {
        let mut tx = self.pool.begin().await?;
        let select_sql = format!(
            "SELECT {SELECT_PUBLIC_BOOKING_COLS} FROM public_bookings WHERE booking_id = $1 FOR UPDATE"
        );
        let row = sqlx::query(&select_sql)
            .bind(booking_id)
            .fetch_optional(&mut *tx)
            .await?
            .ok_or_else(|| ApiError::NotFound("booking hold not found".to_string()))?;
        let mut booking = map_booking_row(&row)?;
        booking.booking_status = BookingStatus::ManualReview;
        booking.confirmed_at = None;
        booking.calendar_sync_status = CalendarSyncStatus::ConflictManualReview;
        booking.manual_review_reason = Some(reason.to_string());
        booking.updated_at = now;

        sqlx::query(
            r#"
            UPDATE public_bookings
            SET booking_status = $2,
                confirmed_at = NULL,
                calendar_sync_status = $3,
                manual_review_reason = $4,
                updated_at = $5
            WHERE booking_id = $1
            "#,
        )
        .bind(booking.booking_id)
        .bind(booking.booking_status.as_str())
        .bind(booking.calendar_sync_status.as_str())
        .bind(&booking.manual_review_reason)
        .bind(booking.updated_at)
        .execute(&mut *tx)
        .await?;

        tx.commit().await?;
        Ok(booking)
    }
}
