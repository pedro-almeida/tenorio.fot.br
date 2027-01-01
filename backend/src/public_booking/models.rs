/*
[PT-BR]: Modelos de domínio, tabela autoritativa de preços/sinal 50%, validação de menor/responsável, consentimento explícito e máquina de estados do fluxo público de reserva.
[EN-GB]: Domain models, authoritative 50% card-deposit pricing rules, minor/guardian validation, explicit image-use consent, and deterministic state machine for the public booking flow.
[AI-CTX]:
@llm-context: Public booking domain models and pure invariants at backend/src/public_booking/models.rs.
@llm-invariant: All flags default to false; prices are integer cents computed strictly on server; Debug impls redact all PII and secrets; confirmed requires signed contract AND active payment_check paid==true.
@llm-security: Enforces explicit SIM/NÃO image-use consent without default, server-side <18 minor age detection with mandatory guardian fields, and non-regressing state transitions.
*/

use std::fmt;

use chrono::{DateTime, Datelike, NaiveDate, Utc};
use serde::de::{self, Deserializer};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use uuid::Uuid;

use crate::catalog::models::{PublicCatalogResponse, ITEM_COMPLETO, ITEM_ESSENCIAL, ITEM_PREMIUM};
use crate::error::ApiError;

pub const DEFAULT_AUTENTIQUE_API_URL: &str = "https://api.autentique.com.br/v2/graphql";
pub const DEFAULT_INFINITEPAY_API_BASE_URL: &str = "https://api.checkout.infinitepay.io";
pub const DEFAULT_PUBLIC_BASE_URL: &str = "https://example.invalid";
pub const DEFAULT_HOLD_SIGNATURE_TTL_HOURS: i64 = 24;
pub const DEFAULT_HOLD_DEPOSIT_TTL_HOURS: i64 = 24;
pub const DEFAULT_SLOT_DURATION_MINUTES: i64 = 120;
pub const DEFAULT_TERMS_VERSION: &str = "2026-12-rascunho-v1";

pub const AUTHORITATIVE_EXTRA_PHOTO_CENTS: i64 = 1_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PackageCode {
    Essencial,
    Completo,
    Premium,
}

impl PackageCode {
    pub fn as_str(&self) -> &'static str {
        match self {
            PackageCode::Essencial => "essencial",
            PackageCode::Completo => "completo",
            PackageCode::Premium => "premium",
        }
    }

    pub fn catalog_item_id(&self) -> &'static str {
        match self {
            PackageCode::Essencial => ITEM_ESSENCIAL,
            PackageCode::Completo => ITEM_COMPLETO,
            PackageCode::Premium => ITEM_PREMIUM,
        }
    }

    pub fn display_name_ptbr(&self) -> &'static str {
        match self {
            PackageCode::Essencial => "Essencial",
            PackageCode::Completo => "Completo",
            PackageCode::Premium => "Premium",
        }
    }

    pub fn parse_input(raw: &str) -> Result<Self, ApiError> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "essencial" | "pacote-essencial" => Ok(PackageCode::Essencial),
            "completo" | "pacote-completo" => Ok(PackageCode::Completo),
            "premium" | "pacote-premium" => Ok(PackageCode::Premium),
            _ => Err(ApiError::BadRequest(
                "package_code must be one of 'essencial', 'completo', or 'premium'".to_string(),
            )),
        }
    }

    pub fn authoritative_fallback_pricing(&self) -> AuthoritativePackagePricing {
        let spec = crate::public_booking::ruleset::package_spec(*self);
        AuthoritativePackagePricing {
            package_code: *self,
            catalog_version: 1,
            treated_photos: spec.base_photos,
            pix_cents: spec.base_pix_cents,
            card_cents: spec.base_card_cents,
            extra_photo_cents: AUTHORITATIVE_EXTRA_PHOTO_CENTS,
            expected_deposit_cents: compute_card_deposit_cents(spec.base_card_cents),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AuthoritativePackagePricing {
    pub package_code: PackageCode,
    pub catalog_version: i64,
    pub treated_photos: i32,
    pub pix_cents: i64,
    pub card_cents: i64,
    pub extra_photo_cents: i64,
    pub expected_deposit_cents: i64,
}

/// Computes the mandatory 50% base deposit strictly from the CARD package price in integer cents.
/// Never uses the cheaper Pix price because InfinitePay Checkout always keeps `credit_card` enabled.
pub fn compute_card_deposit_cents(card_price_cents: i64) -> i64 {
    crate::public_booking::ruleset::compute_50_percent_deposit_cents(card_price_cents)
}

pub fn resolve_package_pricing(
    package_code: PackageCode,
    catalog: Option<&PublicCatalogResponse>,
) -> AuthoritativePackagePricing {
    if let Some(cat) = catalog {
        if let Some(pkg) = cat
            .packages
            .iter()
            .find(|item| item.item_id == package_code.catalog_item_id())
        {
            if pkg.pix_price_cents > 0 && pkg.card_price_cents > 0 && pkg.treated_photos > 0 {
                let extra = if cat.extra_photo.price_cents > 0 {
                    cat.extra_photo.price_cents
                } else {
                    AUTHORITATIVE_EXTRA_PHOTO_CENTS
                };
                return AuthoritativePackagePricing {
                    package_code,
                    catalog_version: cat.version.max(1),
                    treated_photos: pkg.treated_photos,
                    pix_cents: pkg.pix_price_cents,
                    card_cents: pkg.card_price_cents,
                    extra_photo_cents: extra,
                    expected_deposit_cents: compute_card_deposit_cents(pkg.card_price_cents),
                };
            }
        }
    }
    package_code.authoritative_fallback_pricing()
}

/// Computes the minimum acceptable `amount` in cents returned by InfinitePay `/payment_check`.
/// Note: `paid_amount` may exceed `amount` when installment fees are passed through to the buyer.
pub fn min_acceptable_payment_amount_cents(
    expected_deposit_cents: i64,
    pix_discount_bps: Option<i32>,
    capture_method: DepositCaptureMethod,
) -> i64 {
    if capture_method == DepositCaptureMethod::Pix {
        if let Some(bps) = pix_discount_bps {
            if (1..10_000).contains(&bps) {
                let discounted_floor =
                    (expected_deposit_cents * (10_000 - i64::from(bps))) / 10_000;
                // Allow 1-cent rounding tolerance on fractional discount percentages (exact rule verified in providers/infinitepay.rs).
                return (discounted_floor - 1).max(100);
            }
        }
    }
    expected_deposit_cents
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BookingStatus {
    Draft,
    PendingSignature,
    AwaitingDeposit,
    Confirmed,
    Expired,
    Canceled,
    ManualReview,
}

impl BookingStatus {
    pub fn as_str(&self) -> &'static str {
        match self {
            BookingStatus::Draft => "draft",
            BookingStatus::PendingSignature => "pending_signature",
            BookingStatus::AwaitingDeposit => "awaiting_deposit",
            BookingStatus::Confirmed => "confirmed",
            BookingStatus::Expired => "expired",
            BookingStatus::Canceled => "canceled",
            BookingStatus::ManualReview => "manual_review",
        }
    }

    pub fn from_str_checked(raw: &str) -> Result<Self, ApiError> {
        match raw {
            "draft" => Ok(BookingStatus::Draft),
            "pending_signature" => Ok(BookingStatus::PendingSignature),
            "awaiting_deposit" => Ok(BookingStatus::AwaitingDeposit),
            "confirmed" => Ok(BookingStatus::Confirmed),
            "expired" => Ok(BookingStatus::Expired),
            "canceled" => Ok(BookingStatus::Canceled),
            "manual_review" => Ok(BookingStatus::ManualReview),
            other => Err(ApiError::Internal(format!(
                "invalid booking_status '{other}'"
            ))),
        }
    }

    pub fn holds_slot(&self) -> bool {
        matches!(
            self,
            BookingStatus::Draft
                | BookingStatus::PendingSignature
                | BookingStatus::AwaitingDeposit
                | BookingStatus::Confirmed
                | BookingStatus::ManualReview
        )
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ContractStatus {
    NotCreated,
    Pending,
    Signed,
    Refused,
    Expired,
    Error,
}

impl ContractStatus {
    pub fn as_str(&self) -> &'static str {
        match self {
            ContractStatus::NotCreated => "not_created",
            ContractStatus::Pending => "pending",
            ContractStatus::Signed => "signed",
            ContractStatus::Refused => "refused",
            ContractStatus::Expired => "expired",
            ContractStatus::Error => "error",
        }
    }

    pub fn from_str_checked(raw: &str) -> Result<Self, ApiError> {
        match raw {
            "not_created" => Ok(ContractStatus::NotCreated),
            "pending" => Ok(ContractStatus::Pending),
            "signed" => Ok(ContractStatus::Signed),
            "refused" => Ok(ContractStatus::Refused),
            "expired" => Ok(ContractStatus::Expired),
            "error" => Ok(ContractStatus::Error),
            other => Err(ApiError::Internal(format!(
                "invalid contract_status '{other}'"
            ))),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PaymentStatus {
    NotCreated,
    Pending,
    Paid,
    Refunded,
    Canceled,
    Expired,
    Failed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CalendarSyncStatus {
    NotCreated,
    Synced,
    ConflictManualReview,
    Error,
}

impl CalendarSyncStatus {
    pub fn as_str(&self) -> &'static str {
        match self {
            CalendarSyncStatus::NotCreated => "not_created",
            CalendarSyncStatus::Synced => "synced",
            CalendarSyncStatus::ConflictManualReview => "conflict_manual_review",
            CalendarSyncStatus::Error => "error",
        }
    }

    pub fn from_str_checked(raw: &str) -> Result<Self, ApiError> {
        match raw {
            "not_created" => Ok(CalendarSyncStatus::NotCreated),
            "synced" => Ok(CalendarSyncStatus::Synced),
            "conflict_manual_review" => Ok(CalendarSyncStatus::ConflictManualReview),
            "error" => Ok(CalendarSyncStatus::Error),
            other => Err(ApiError::Internal(format!(
                "invalid calendar_sync_status '{other}'"
            ))),
        }
    }
}

#[derive(Debug, Clone, Deserialize)]
pub struct SlotAvailabilityQuery {
    pub slot_start_at: DateTime<Utc>,
    #[serde(default)]
    pub slot_end_at: Option<DateTime<Utc>>,
}

/// Strictly privacy-preserving public availability response: exposes ONLY free/occupied.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SlotAvailabilityResponse {
    pub slot_start_at: DateTime<Utc>,
    pub slot_end_at: DateTime<Utc>,
    pub available: bool,
    pub status: String,
}

impl PaymentStatus {
    pub fn as_str(&self) -> &'static str {
        match self {
            PaymentStatus::NotCreated => "not_created",
            PaymentStatus::Pending => "pending",
            PaymentStatus::Paid => "paid",
            PaymentStatus::Refunded => "refunded",
            PaymentStatus::Canceled => "canceled",
            PaymentStatus::Expired => "expired",
            PaymentStatus::Failed => "failed",
        }
    }

    pub fn from_str_checked(raw: &str) -> Result<Self, ApiError> {
        match raw {
            "not_created" => Ok(PaymentStatus::NotCreated),
            "pending" => Ok(PaymentStatus::Pending),
            "paid" => Ok(PaymentStatus::Paid),
            "refunded" => Ok(PaymentStatus::Refunded),
            "canceled" => Ok(PaymentStatus::Canceled),
            "expired" => Ok(PaymentStatus::Expired),
            "failed" => Ok(PaymentStatus::Failed),
            other => Err(ApiError::Internal(format!(
                "invalid payment_status '{other}'"
            ))),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DepositCaptureMethod {
    Pix,
    CreditCard,
    Unknown,
}

impl DepositCaptureMethod {
    pub fn as_str(&self) -> &'static str {
        match self {
            DepositCaptureMethod::Pix => "pix",
            DepositCaptureMethod::CreditCard => "credit_card",
            DepositCaptureMethod::Unknown => "unknown",
        }
    }

    pub fn from_provider_str(raw: Option<&str>) -> Self {
        match raw.map(|s| s.trim().to_ascii_lowercase()).as_deref() {
            Some("pix") => DepositCaptureMethod::Pix,
            Some("credit_card") | Some("card") => DepositCaptureMethod::CreditCard,
            _ => DepositCaptureMethod::Unknown,
        }
    }

    pub fn from_db_opt(raw: Option<&str>) -> Result<Option<Self>, ApiError> {
        match raw {
            None => Ok(None),
            Some("pix") => Ok(Some(DepositCaptureMethod::Pix)),
            Some("credit_card") => Ok(Some(DepositCaptureMethod::CreditCard)),
            Some("unknown") => Ok(Some(DepositCaptureMethod::Unknown)),
            Some(other) => Err(ApiError::Internal(format!(
                "invalid deposit_capture_method '{other}'"
            ))),
        }
    }
}

/// Explicit image-use consent (`SIM` / `yes` vs `NÃO` / `no`). Never defaults; rejects missing/ambiguous input.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ImageUseConsent {
    Yes,
    No,
}

impl ImageUseConsent {
    pub fn as_str(&self) -> &'static str {
        match self {
            ImageUseConsent::Yes => "yes",
            ImageUseConsent::No => "no",
        }
    }

    pub fn as_contract_ptbr(&self) -> &'static str {
        match self {
            ImageUseConsent::Yes => "SIM (autoriza uso em portfólio e divulgação institucional)",
            ImageUseConsent::No => {
                "NÃO (proibido uso em portfólio ou divulgação; entrega privada apenas)"
            }
        }
    }

    pub fn from_str_checked(raw: &str) -> Result<Self, ApiError> {
        match raw.trim().to_uppercase().as_str() {
            "YES" | "SIM" => Ok(ImageUseConsent::Yes),
            "NO" | "NÃO" | "NAO" => Ok(ImageUseConsent::No),
            _ => Err(ApiError::BadRequest(
                "image_use_consent must be explicitly 'SIM'/'yes' or 'NÃO'/'no'".to_string(),
            )),
        }
    }
}

impl<'de> Deserialize<'de> for ImageUseConsent {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        let value = Value::deserialize(deserializer)?;
        match value {
            Value::String(s) => ImageUseConsent::from_str_checked(&s).map_err(de::Error::custom),
            _ => Err(de::Error::custom(
                "image_use_consent must be an explicit string ('SIM'/'yes' or 'NÃO'/'no')",
            )),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IdempotencyScope {
    BookingCreate,
    ContractCreate,
    CheckoutCreate,
    CalendarEventCreate,
}

impl IdempotencyScope {
    pub fn as_str(&self) -> &'static str {
        match self {
            IdempotencyScope::BookingCreate => "booking_create",
            IdempotencyScope::ContractCreate => "contract_create",
            IdempotencyScope::CheckoutCreate => "checkout_create",
            IdempotencyScope::CalendarEventCreate => "calendar_event_create",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WebhookProvider {
    Autentique,
    InfinitePay,
}

impl WebhookProvider {
    pub fn as_str(&self) -> &'static str {
        match self {
            WebhookProvider::Autentique => "autentique",
            WebhookProvider::InfinitePay => "infinitepay",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DerivedTransition {
    pub booking_status: BookingStatus,
    pub alert_reason: Option<&'static str>,
}

/// Pure deterministic state derivation executed inside `SELECT ... FOR UPDATE`.
pub fn derive_booking_status(
    previous_booking_status: BookingStatus,
    contract_status: ContractStatus,
    payment_status: PaymentStatus,
    is_past_hold_expiry: bool,
) -> DerivedTransition {
    // 1. No regression from `confirmed`, EXCEPT `refunded`/`canceled` payment or `refused` contract -> `manual_review` + alert.
    if previous_booking_status == BookingStatus::Confirmed {
        if matches!(
            payment_status,
            PaymentStatus::Refunded | PaymentStatus::Canceled
        ) {
            return DerivedTransition {
                booking_status: BookingStatus::ManualReview,
                alert_reason: Some("confirmed_booking_payment_reversed"),
            };
        }
        if contract_status == ContractStatus::Refused {
            return DerivedTransition {
                booking_status: BookingStatus::ManualReview,
                alert_reason: Some("confirmed_booking_contract_refused"),
            };
        }
        return DerivedTransition {
            booking_status: BookingStatus::Confirmed,
            alert_reason: None,
        };
    }

    // 2. Sticky manual_review: never auto-confirm once flagged for human review.
    if previous_booking_status == BookingStatus::ManualReview {
        return DerivedTransition {
            booking_status: BookingStatus::ManualReview,
            alert_reason: None,
        };
    }

    // 3. Payment arriving after `expired` or `canceled` -> `manual_review` + alert.
    if matches!(
        previous_booking_status,
        BookingStatus::Expired | BookingStatus::Canceled
    ) {
        if matches!(
            payment_status,
            PaymentStatus::Paid | PaymentStatus::Refunded
        ) {
            return DerivedTransition {
                booking_status: BookingStatus::ManualReview,
                alert_reason: Some("payment_received_after_hold_closed"),
            };
        }
        return DerivedTransition {
            booking_status: previous_booking_status,
            alert_reason: None,
        };
    }

    // 4. Paid or refunded when contract is NOT signed -> `manual_review` (hold slot, alert, NEVER auto-confirm).
    if matches!(
        payment_status,
        PaymentStatus::Paid | PaymentStatus::Refunded
    ) {
        if contract_status != ContractStatus::Signed {
            return DerivedTransition {
                booking_status: BookingStatus::ManualReview,
                alert_reason: Some("deposit_paid_without_signed_contract"),
            };
        }
        if payment_status == PaymentStatus::Refunded {
            return DerivedTransition {
                booking_status: BookingStatus::ManualReview,
                alert_reason: Some("deposit_refunded_before_confirmation"),
            };
        }
        if is_past_hold_expiry {
            return DerivedTransition {
                booking_status: BookingStatus::ManualReview,
                alert_reason: Some("deposit_paid_after_hold_expiry"),
            };
        }
        // `signed` + `paid` within valid hold window -> `confirmed`!
        return DerivedTransition {
            booking_status: BookingStatus::Confirmed,
            alert_reason: None,
        };
    }

    // 5. Unpaid contract states:
    match contract_status {
        ContractStatus::Refused => DerivedTransition {
            booking_status: BookingStatus::Canceled,
            alert_reason: None,
        },
        ContractStatus::Signed => {
            if is_past_hold_expiry {
                DerivedTransition {
                    booking_status: BookingStatus::Expired,
                    alert_reason: None,
                }
            } else {
                DerivedTransition {
                    booking_status: BookingStatus::AwaitingDeposit,
                    alert_reason: None,
                }
            }
        }
        ContractStatus::Pending => {
            if is_past_hold_expiry {
                DerivedTransition {
                    booking_status: BookingStatus::Expired,
                    alert_reason: None,
                }
            } else {
                DerivedTransition {
                    booking_status: BookingStatus::PendingSignature,
                    alert_reason: None,
                }
            }
        }
        ContractStatus::Expired => DerivedTransition {
            booking_status: BookingStatus::Expired,
            alert_reason: None,
        },
        ContractStatus::NotCreated | ContractStatus::Error => {
            if is_past_hold_expiry {
                DerivedTransition {
                    booking_status: BookingStatus::Expired,
                    alert_reason: None,
                }
            } else {
                DerivedTransition {
                    booking_status: BookingStatus::Draft,
                    alert_reason: None,
                }
            }
        }
    }
}

/// Computes exact completed years of age on `today` from `birth_date`.
pub fn calculate_age_years(birth_date: NaiveDate, today: NaiveDate) -> Result<i32, ApiError> {
    if birth_date > today {
        return Err(ApiError::BadRequest(
            "client_birth_date cannot be in the future".to_string(),
        ));
    }
    let mut years = today.year() - birth_date.year();
    let had_birthday = (today.month(), today.day()) >= (birth_date.month(), birth_date.day());
    if !had_birthday {
        years -= 1;
    }
    if !(0..=120).contains(&years) {
        return Err(ApiError::BadRequest(
            "client_birth_date is outside valid age range".to_string(),
        ));
    }
    Ok(years)
}

pub fn is_minor_on(birth_date: NaiveDate, today: NaiveDate) -> Result<bool, ApiError> {
    Ok(calculate_age_years(birth_date, today)? < 18)
}

pub fn normalize_cpf_11(raw: &str, field: &str) -> Result<String, ApiError> {
    let cleaned: String = raw
        .chars()
        .filter(|c| !matches!(c, '.' | '-' | ' '))
        .collect();
    if cleaned.len() != 11 || !cleaned.chars().all(|c| c.is_ascii_digit()) {
        return Err(ApiError::BadRequest(format!(
            "{field} must contain exactly 11 numeric digits"
        )));
    }
    Ok(cleaned)
}

pub fn validate_email_syntax(raw: &str, field: &str) -> Result<String, ApiError> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.len() > 160 || trimmed.chars().any(char::is_whitespace) {
        return Err(ApiError::BadRequest(format!(
            "{field} must be a valid email address"
        )));
    }
    let Some((local, domain)) = trimmed.split_once('@') else {
        return Err(ApiError::BadRequest(format!(
            "{field} must be a valid email address"
        )));
    };
    if local.is_empty() || !domain.contains('.') || domain.starts_with('.') || domain.ends_with('.')
    {
        return Err(ApiError::BadRequest(format!(
            "{field} must be a valid email address"
        )));
    }
    Ok(trimmed.to_string())
}

pub fn validate_phone_syntax(raw: &str, field: &str) -> Result<String, ApiError> {
    let digits: String = raw.chars().filter(|c| c.is_ascii_digit()).collect();
    if !(10..=15).contains(&digits.len()) {
        return Err(ApiError::BadRequest(format!(
            "{field} must contain between 10 and 15 digits"
        )));
    }
    Ok(digits)
}

#[derive(Clone)]
pub struct PublicBookingConfig {
    pub booking_public_enabled: bool,
    pub autentique_enabled: bool,
    pub autentique_polling_enabled: bool,
    pub autentique_sandbox: bool,
    pub autentique_api_url: String,
    pub autentique_api_key: Option<String>,
    pub autentique_webhook_secret: Option<String>,
    pub infinitepay_enabled: bool,
    pub infinitepay_api_base_url: String,
    pub infinitepay_handle: Option<String>,
    pub infinitepay_api_key: Option<String>,
    pub infinitepay_pix_discount_bps: Option<i32>,
    pub infinitepay_assured_installments: u8,
    pub google_calendar_enabled: bool,
    pub google_calendar_api_base_url: String,
    pub google_calendar_id: Option<String>,
    pub google_calendar_name: String,
    pub google_calendar_timezone: String,
    pub google_calendar_service_account_json: Option<String>,
    pub public_base_url: String,
    pub hold_signature_ttl_hours: i64,
    pub hold_deposit_ttl_hours: i64,
    pub expiration_sweep_enabled: bool,
    pub delivery_email_enabled: bool,
}

impl Default for PublicBookingConfig {
    fn default() -> Self {
        Self {
            booking_public_enabled: false,
            autentique_enabled: false,
            autentique_polling_enabled: false,
            autentique_sandbox: true,
            autentique_api_url: DEFAULT_AUTENTIQUE_API_URL.to_string(),
            autentique_api_key: None,
            autentique_webhook_secret: None,
            infinitepay_enabled: false,
            infinitepay_api_base_url: DEFAULT_INFINITEPAY_API_BASE_URL.to_string(),
            infinitepay_handle: None,
            infinitepay_api_key: None,
            infinitepay_pix_discount_bps: None,
            infinitepay_assured_installments: 0,
            google_calendar_enabled: false,
            google_calendar_api_base_url: "https://www.googleapis.com/calendar/v3".to_string(),
            google_calendar_id: None,
            google_calendar_name: "Fotografias".to_string(),
            google_calendar_timezone: "America/Fortaleza".to_string(),
            google_calendar_service_account_json: None,
            public_base_url: DEFAULT_PUBLIC_BASE_URL.to_string(),
            hold_signature_ttl_hours: DEFAULT_HOLD_SIGNATURE_TTL_HOURS,
            hold_deposit_ttl_hours: DEFAULT_HOLD_DEPOSIT_TTL_HOURS,
            expiration_sweep_enabled: false,
            delivery_email_enabled: false,
        }
    }
}

impl fmt::Debug for PublicBookingConfig {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PublicBookingConfig")
            .field("booking_public_enabled", &self.booking_public_enabled)
            .field("autentique_enabled", &self.autentique_enabled)
            .field(
                "autentique_polling_enabled",
                &self.autentique_polling_enabled,
            )
            .field("autentique_sandbox", &self.autentique_sandbox)
            .field("autentique_api_url", &self.autentique_api_url)
            .field(
                "autentique_api_key",
                &self.autentique_api_key.as_ref().map(|_| "[REDACTED]"),
            )
            .field(
                "autentique_webhook_secret",
                &self
                    .autentique_webhook_secret
                    .as_ref()
                    .map(|_| "[REDACTED]"),
            )
            .field("infinitepay_enabled", &self.infinitepay_enabled)
            .field("infinitepay_api_base_url", &self.infinitepay_api_base_url)
            .field("infinitepay_handle", &self.infinitepay_handle)
            .field(
                "infinitepay_api_key",
                &self.infinitepay_api_key.as_ref().map(|_| "[REDACTED]"),
            )
            .field(
                "infinitepay_pix_discount_bps",
                &self.infinitepay_pix_discount_bps,
            )
            .field(
                "infinitepay_assured_installments",
                &self.infinitepay_assured_installments,
            )
            .field("google_calendar_enabled", &self.google_calendar_enabled)
            .field("google_calendar_name", &self.google_calendar_name)
            .field("google_calendar_timezone", &self.google_calendar_timezone)
            .field(
                "google_calendar_id",
                &self.google_calendar_id.as_ref().map(|_| "[REDACTED]"),
            )
            .field(
                "google_calendar_service_account_json",
                &self
                    .google_calendar_service_account_json
                    .as_ref()
                    .map(|_| "[REDACTED]"),
            )
            .field("public_base_url", &self.public_base_url)
            .field("hold_signature_ttl_hours", &self.hold_signature_ttl_hours)
            .field("hold_deposit_ttl_hours", &self.hold_deposit_ttl_hours)
            .field("expiration_sweep_enabled", &self.expiration_sweep_enabled)
            .field("delivery_email_enabled", &self.delivery_email_enabled)
            .finish()
    }
}

impl PublicBookingConfig {
    pub fn from_env() -> Self {
        let default = Self::default();
        Self {
            booking_public_enabled: parse_bool_env("BOOKING_PUBLIC_ENABLED", false),
            autentique_enabled: parse_bool_env("AUTENTIQUE_ENABLED", false),
            autentique_polling_enabled: parse_bool_env("AUTENTIQUE_POLLING_ENABLED", false),
            autentique_sandbox: crate::autentique::parse_sandbox_flag(
                std::env::var("AUTENTIQUE_SANDBOX").ok().as_deref(),
            ),
            autentique_api_url: read_non_placeholder_env("AUTENTIQUE_API_URL")
                .unwrap_or(default.autentique_api_url),
            autentique_api_key: crate::autentique::resolve_autentique_env_token(),
            autentique_webhook_secret: read_non_placeholder_env("AUTENTIQUE_WEBHOOK_SECRET"),
            infinitepay_enabled: parse_bool_env("INFINITEPAY_ENABLED", false),
            infinitepay_api_base_url: read_non_placeholder_env("INFINITEPAY_API_BASE_URL")
                .unwrap_or(default.infinitepay_api_base_url),
            infinitepay_handle: read_non_placeholder_env("INFINITEPAY_HANDLE")
                .map(|h| h.trim_start_matches('$').trim().to_string())
                .filter(|h| !h.is_empty()),
            infinitepay_api_key: read_non_placeholder_env("INFINITEPAY_API_KEY"),
            infinitepay_pix_discount_bps: std::env::var("INFINITEPAY_PIX_DISCOUNT_PERCENT")
                .ok()
                .and_then(|raw| parse_percent_to_bps(&raw)),
            infinitepay_assured_installments: std::env::var("INFINITEPAY_ASSURED_INSTALLMENTS")
                .ok()
                .and_then(|raw| raw.trim().parse::<u8>().ok())
                .map(|parsed| parsed.min(12))
                .unwrap_or(default.infinitepay_assured_installments),
            google_calendar_enabled: parse_bool_env("GOOGLE_CALENDAR_ENABLED", false),
            google_calendar_api_base_url: read_non_placeholder_env("GOOGLE_CALENDAR_API_BASE_URL")
                .unwrap_or(default.google_calendar_api_base_url),
            google_calendar_id: read_non_placeholder_env("GOOGLE_CALENDAR_ID"),
            google_calendar_name: read_non_placeholder_env("GOOGLE_CALENDAR_NAME")
                .unwrap_or(default.google_calendar_name),
            google_calendar_timezone: read_non_placeholder_env("GOOGLE_CALENDAR_TIMEZONE")
                .unwrap_or(default.google_calendar_timezone),
            google_calendar_service_account_json: read_non_placeholder_env(
                "GOOGLE_CALENDAR_SERVICE_ACCOUNT_JSON",
            ),
            public_base_url: read_non_placeholder_env("PUBLIC_BASE_URL")
                .map(|base| base.trim_end_matches('/').to_string())
                .unwrap_or(default.public_base_url),
            hold_signature_ttl_hours: std::env::var("HOLD_SIGNATURE_TTL_HOURS")
                .ok()
                .and_then(|raw| raw.trim().parse::<i64>().ok())
                .filter(|hours| (1..=720).contains(hours))
                .unwrap_or(default.hold_signature_ttl_hours),
            hold_deposit_ttl_hours: std::env::var("HOLD_DEPOSIT_TTL_HOURS")
                .ok()
                .and_then(|raw| raw.trim().parse::<i64>().ok())
                .filter(|hours| (1..=720).contains(hours))
                .unwrap_or(default.hold_deposit_ttl_hours),
            expiration_sweep_enabled: parse_bool_env("EXPIRATION_SWEEP_ENABLED", false),
            delivery_email_enabled: parse_bool_env("DELIVERY_EMAIL_ENABLED", false),
        }
    }

    pub fn configured_secrets(&self) -> Vec<String> {
        let mut secrets = Vec::new();
        if let Some(ref k) = self.autentique_api_key {
            secrets.push(k.clone());
        }
        if let Some(ref s) = self.autentique_webhook_secret {
            secrets.push(s.clone());
        }
        if let Some(ref k) = self.infinitepay_api_key {
            secrets.push(k.clone());
        }
        if let Some(ref id) = self.google_calendar_id {
            secrets.push(id.clone());
        }
        if let Some(ref g) = self.google_calendar_service_account_json {
            secrets.push(g.clone());
        }
        secrets
    }
}

fn parse_bool_env(key: &str, default: bool) -> bool {
    match std::env::var(key) {
        Ok(val) => matches!(
            val.trim().to_ascii_lowercase().as_str(),
            "1" | "true" | "yes" | "on"
        ),
        Err(_) => default,
    }
}

fn read_non_placeholder_env(key: &str) -> Option<String> {
    let val = std::env::var(key).ok()?;
    let trimmed = val.trim();
    if trimmed.is_empty() || trimmed.starts_with("REPLACE_WITH_") {
        return None;
    }
    Some(trimmed.to_string())
}

pub fn parse_percent_to_bps(raw: &str) -> Option<i32> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    let parsed: f64 = trimmed.parse().ok()?;
    if !parsed.is_finite() || parsed <= 0.0 || parsed >= 100.0 {
        return None;
    }
    let bps = (parsed * 100.0).round() as i32;
    (1..10_000).contains(&bps).then_some(bps)
}

pub fn bps_to_percent_f64(bps: i32) -> f64 {
    f64::from(bps) / 100.0
}

#[derive(Clone, Deserialize)]
pub struct GuardianInput {
    pub name: String,
    pub cpf: String,
    #[serde(default)]
    pub email: Option<String>,
    #[serde(default)]
    pub phone: Option<String>,
    pub relationship: String,
}

impl fmt::Debug for GuardianInput {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("GuardianInput")
            .field("name", &"[REDACTED]")
            .field("cpf", &"[REDACTED_CPF]")
            .field("email", &self.email.as_ref().map(|_| "[REDACTED_EMAIL]"))
            .field("phone", &self.phone.as_ref().map(|_| "[REDACTED_PHONE]"))
            .field("relationship", &self.relationship)
            .finish()
    }
}

/// Public hold creation payload.
/// Note: untrusted client pricing fields (`price_cents`, `amount`, `discount`, etc.) are captured
/// only to detect tampering and are strictly ignored when computing server-side pricing.
#[derive(Clone, Deserialize)]
pub struct CreateBookingHoldRequest {
    pub idempotency_key: String,
    pub package_code: String,
    pub service_kind: String,
    pub city: String,
    pub slot_start_at: DateTime<Utc>,
    #[serde(default)]
    pub slot_end_at: Option<DateTime<Utc>>,
    #[serde(default)]
    pub notes: Option<String>,
    pub client_name: String,
    pub client_cpf: String,
    pub client_email: String,
    pub client_phone: String,
    pub client_birth_date: NaiveDate,
    #[serde(default)]
    pub guardian: Option<GuardianInput>,
    pub terms_accepted: bool,
    #[serde(default)]
    pub terms_version: Option<String>,
    pub image_use_consent: Option<ImageUseConsent>,

    // Untrusted client fields intentionally captured & discarded to prevent price/discount injection.
    #[serde(default, rename = "price")]
    pub untrusted_price: Option<Value>,
    #[serde(default, rename = "price_cents")]
    pub untrusted_price_cents: Option<Value>,
    #[serde(default, rename = "pix_price_cents")]
    pub untrusted_pix_price_cents: Option<Value>,
    #[serde(default, rename = "card_price_cents")]
    pub untrusted_card_price_cents: Option<Value>,
    #[serde(default, rename = "deposit_cents")]
    pub untrusted_deposit_cents: Option<Value>,
    #[serde(default, rename = "amount")]
    pub untrusted_amount: Option<Value>,
    #[serde(default, rename = "amount_cents")]
    pub untrusted_amount_cents: Option<Value>,
    #[serde(default, rename = "discount")]
    pub untrusted_discount: Option<Value>,
    #[serde(default, rename = "discount_percent")]
    pub untrusted_discount_percent: Option<Value>,
}

impl CreateBookingHoldRequest {
    pub fn has_tampered_pricing_fields(&self) -> bool {
        self.untrusted_price.is_some()
            || self.untrusted_price_cents.is_some()
            || self.untrusted_pix_price_cents.is_some()
            || self.untrusted_card_price_cents.is_some()
            || self.untrusted_deposit_cents.is_some()
            || self.untrusted_amount.is_some()
            || self.untrusted_amount_cents.is_some()
            || self.untrusted_discount.is_some()
            || self.untrusted_discount_percent.is_some()
    }
}

impl fmt::Debug for CreateBookingHoldRequest {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("CreateBookingHoldRequest")
            .field("idempotency_key", &self.idempotency_key)
            .field("package_code", &self.package_code)
            .field("service_kind", &self.service_kind)
            .field("city", &self.city)
            .field("slot_start_at", &self.slot_start_at)
            .field("client_cpf", &"[REDACTED_CPF]")
            .field("client_email", &"[REDACTED_EMAIL]")
            .field("client_phone", &"[REDACTED_PHONE]")
            .field("guardian", &self.guardian)
            .field("terms_accepted", &self.terms_accepted)
            .field("image_use_consent", &self.image_use_consent)
            .finish()
    }
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct ActionIdempotencyRequest {
    #[serde(default)]
    pub idempotency_key: Option<String>,
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ValidatedGuardian {
    pub name: String,
    pub cpf: String,
    pub email: Option<String>,
    pub phone: Option<String>,
    pub relationship: String,
}

impl fmt::Debug for ValidatedGuardian {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ValidatedGuardian")
            .field("name", &"[REDACTED]")
            .field("cpf", &"[REDACTED_CPF]")
            .field("relationship", &self.relationship)
            .finish()
    }
}

#[derive(Clone, PartialEq, Eq)]
pub struct PublicBookingRecord {
    pub booking_id: Uuid,
    pub idempotency_key: String,
    pub order_nsu: String,
    pub slot_start_at: DateTime<Utc>,
    pub slot_end_at: DateTime<Utc>,
    pub slot_city: String,
    pub service_kind: String,
    pub notes: String,
    pub hold_expires_at: DateTime<Utc>,
    pub package_code: PackageCode,
    pub catalog_version: i64,
    pub treated_photos: i32,
    pub catalog_pix_cents: i64,
    pub catalog_card_cents: i64,
    pub extra_photo_cents: i64,
    pub expected_deposit_cents: i64,
    pub pix_discount_bps: Option<i32>,
    pub deposit_invoice_amount_cents: Option<i64>,
    pub deposit_paid_cents: Option<i64>,
    pub deposit_installments: Option<i32>,
    pub deposit_capture_method: Option<DepositCaptureMethod>,
    pub booking_status: BookingStatus,
    pub contract_status: ContractStatus,
    pub payment_status: PaymentStatus,
    pub manual_review_reason: Option<String>,
    pub client_name: String,
    pub client_cpf: String,
    pub client_email: String,
    pub client_phone: String,
    pub client_birth_date: NaiveDate,
    pub is_minor: bool,
    pub guardian: Option<ValidatedGuardian>,
    pub terms_accepted: bool,
    pub terms_accepted_at: DateTime<Utc>,
    pub terms_version: String,
    pub image_use_consent: ImageUseConsent,
    pub image_use_consent_at: DateTime<Utc>,
    pub autentique_document_id: Option<String>,
    pub autentique_signature_url: Option<String>,
    pub contract_signed_at: Option<DateTime<Utc>>,
    pub infinitepay_slug: Option<String>,
    pub infinitepay_transaction_nsu: Option<String>,
    pub infinitepay_checkout_url: Option<String>,
    pub infinitepay_receipt_url: Option<String>,
    pub payment_verified_at: Option<DateTime<Utc>>,
    pub google_calendar_event_id: Option<String>,
    pub calendar_sync_status: CalendarSyncStatus,
    pub calendar_synced_at: Option<DateTime<Utc>>,
    pub confirmed_at: Option<DateTime<Utc>>,
    pub expired_at: Option<DateTime<Utc>>,
    pub canceled_at: Option<DateTime<Utc>>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

impl fmt::Debug for PublicBookingRecord {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PublicBookingRecord")
            .field("booking_id", &self.booking_id)
            .field("order_nsu", &self.order_nsu)
            .field("package_code", &self.package_code)
            .field("booking_status", &self.booking_status)
            .field("contract_status", &self.contract_status)
            .field("payment_status", &self.payment_status)
            .field("calendar_sync_status", &self.calendar_sync_status)
            .field("expected_deposit_cents", &self.expected_deposit_cents)
            .field("deposit_paid_cents", &self.deposit_paid_cents)
            .field("is_minor", &self.is_minor)
            .field("client_cpf", &"[REDACTED_CPF]")
            .field("guardian", &self.guardian)
            .field("image_use_consent", &self.image_use_consent)
            .finish()
    }
}

impl PublicBookingRecord {
    pub fn to_public_response(&self) -> PublicBookingStatusResponse {
        PublicBookingStatusResponse {
            booking_id: self.booking_id,
            order_nsu: self.order_nsu.clone(),
            booking_status: self.booking_status,
            contract_status: self.contract_status,
            payment_status: self.payment_status,
            package_code: self.package_code,
            package_name: self.package_code.display_name_ptbr().to_string(),
            treated_photos: self.treated_photos,
            catalog_pix_cents: self.catalog_pix_cents,
            catalog_card_cents: self.catalog_card_cents,
            extra_photo_cents: self.extra_photo_cents,
            expected_deposit_cents: self.expected_deposit_cents,
            deposit_paid_cents: self.deposit_paid_cents,
            deposit_capture_method: self.deposit_capture_method,
            slot_start_at: self.slot_start_at,
            slot_end_at: self.slot_end_at,
            slot_city: self.slot_city.clone(),
            service_kind: self.service_kind.clone(),
            hold_expires_at: self.hold_expires_at,
            is_minor: self.is_minor,
            guardian_required_and_recorded: self.is_minor && self.guardian.is_some(),
            image_use_consent: self.image_use_consent,
            image_use_consent_at: self.image_use_consent_at,
            terms_accepted: self.terms_accepted,
            terms_accepted_at: self.terms_accepted_at,
            signature_url: (self.contract_status == ContractStatus::Pending)
                .then(|| self.autentique_signature_url.clone())
                .flatten(),
            checkout_url: matches!(
                self.payment_status,
                PaymentStatus::Pending | PaymentStatus::Failed
            )
            .then(|| self.infinitepay_checkout_url.clone())
            .flatten(),
            receipt_url: (self.booking_status == BookingStatus::Confirmed)
                .then(|| self.infinitepay_receipt_url.clone())
                .flatten(),
            confirmed_at: self.confirmed_at,
            created_at: self.created_at,
            updated_at: self.updated_at,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PublicBookingPackageView {
    pub package_code: PackageCode,
    pub item_id: String,
    pub name: String,
    pub treated_photos: i32,
    pub pix_price_cents: i64,
    pub card_price_cents: i64,
    pub deposit_card_base_cents: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PublicBookingConfigResponse {
    pub booking_public_enabled: bool,
    pub autentique_enabled: bool,
    pub infinitepay_enabled: bool,
    pub google_calendar_enabled: bool,
    pub delivery_email_enabled: bool,
    pub pix_discount_configured: bool,
    pub hold_signature_ttl_hours: i64,
    pub hold_deposit_ttl_hours: i64,
    pub extra_photo_cents: i64,
    pub packages: Vec<PublicBookingPackageView>,
}

/// PII-free public booking response returned to browser clients.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PublicBookingStatusResponse {
    pub booking_id: Uuid,
    pub order_nsu: String,
    pub booking_status: BookingStatus,
    pub contract_status: ContractStatus,
    pub payment_status: PaymentStatus,
    pub package_code: PackageCode,
    pub package_name: String,
    pub treated_photos: i32,
    pub catalog_pix_cents: i64,
    pub catalog_card_cents: i64,
    pub extra_photo_cents: i64,
    pub expected_deposit_cents: i64,
    pub deposit_paid_cents: Option<i64>,
    pub deposit_capture_method: Option<DepositCaptureMethod>,
    pub slot_start_at: DateTime<Utc>,
    pub slot_end_at: DateTime<Utc>,
    pub slot_city: String,
    pub service_kind: String,
    pub hold_expires_at: DateTime<Utc>,
    pub is_minor: bool,
    pub guardian_required_and_recorded: bool,
    pub image_use_consent: ImageUseConsent,
    pub image_use_consent_at: DateTime<Utc>,
    pub terms_accepted: bool,
    pub terms_accepted_at: DateTime<Utc>,
    pub signature_url: Option<String>,
    pub checkout_url: Option<String>,
    pub receipt_url: Option<String>,
    pub confirmed_at: Option<DateTime<Utc>>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WebhookAckResponse {
    pub received: bool,
    pub duplicate: bool,
    pub booking_status: Option<BookingStatus>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExpirationSweepReport {
    pub expired_count: usize,
    pub expired_booking_ids: Vec<Uuid>,
    pub swept_at: DateTime<Utc>,
}
