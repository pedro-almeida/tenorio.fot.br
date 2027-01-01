/*
[PT-BR]: Traits isoladas SignatureProvider e PaymentProvider, modelos de integração redactados e verificação HMAC-SHA256 em tempo constante.
[EN-GB]: Isolated SignatureProvider and PaymentProvider traits, redacted integration DTOs, and constant-time HMAC-SHA256 verification.
[AI-CTX]:
@llm-context: Provider abstraction boundary at backend/src/public_booking/providers/mod.rs.
@llm-invariant: Business state machine never calls external HTTP directly; all PII and secrets are redacted in Debug output; HMAC verification uses subtle::ConstantTimeEq.
@llm-security: Implements RFC 2104 HMAC-SHA256 over sha2::Sha256 with constant-time byte comparison to prevent timing side-channels.
*/

pub mod autentique;
pub mod calendar;
pub mod infinitepay;
pub mod mocks;

use std::fmt;

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use subtle::ConstantTimeEq;
use thiserror::Error;
use uuid::Uuid;

use crate::public_booking::models::{
    ContractStatus, DepositCaptureMethod, ImageUseConsent, PackageCode, PaymentStatus,
};

#[derive(Debug, Error)]
pub enum ProviderError {
    #[error("provider disabled by feature flag: {0}")]
    Disabled(String),
    #[error("provider misconfigured: {0}")]
    Misconfigured(String),
    #[error("invalid webhook signature")]
    InvalidSignature,
    #[error("malformed webhook payload: {0}")]
    MalformedWebhook(String),
    #[error("upstream provider communication failed: {0}")]
    Upstream(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SignerRole {
    Client,
    LegalGuardian,
}

impl SignerRole {
    pub fn as_str(&self) -> &'static str {
        match self {
            SignerRole::Client => "client",
            SignerRole::LegalGuardian => "legal_guardian",
        }
    }
}

#[derive(Clone, PartialEq, Eq)]
pub struct ContractSigner {
    pub role: SignerRole,
    pub name: String,
    pub cpf: String,
    pub email: Option<String>,
    pub phone: Option<String>,
    pub relationship: Option<String>,
}

impl fmt::Debug for ContractSigner {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ContractSigner")
            .field("role", &self.role)
            .field("name", &"[REDACTED]")
            .field("cpf", &"[REDACTED_CPF]")
            .field("relationship", &self.relationship)
            .finish()
    }
}

#[derive(Clone)]
pub struct ContractCreationRequest {
    pub booking_id: Uuid,
    pub order_nsu: String,
    pub package_code: PackageCode,
    pub treated_photos: i32,
    pub catalog_pix_cents: i64,
    pub catalog_card_cents: i64,
    pub expected_deposit_cents: i64,
    pub extra_photo_cents: i64,
    pub service_kind: String,
    pub slot_city: String,
    pub slot_start_at: DateTime<Utc>,
    pub slot_end_at: DateTime<Utc>,
    pub hold_expires_at: DateTime<Utc>,
    pub is_minor: bool,
    pub image_use_consent: ImageUseConsent,
    pub image_use_consent_at: DateTime<Utc>,
    pub signers: Vec<ContractSigner>,
}

impl fmt::Debug for ContractCreationRequest {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ContractCreationRequest")
            .field("booking_id", &self.booking_id)
            .field("order_nsu", &self.order_nsu)
            .field("package_code", &self.package_code)
            .field("expected_deposit_cents", &self.expected_deposit_cents)
            .field("is_minor", &self.is_minor)
            .field("image_use_consent", &self.image_use_consent)
            .field("signer_count", &self.signers.len())
            .finish()
    }
}

/// Sanitized, bounded error categories for Autentique `createLinkToSignature` fallback/backfill.
/// Never carries raw `public_id`, `signature_url`, API keys, PII, or upstream payloads.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SignatureLinkFallbackError {
    MissingPublicId,
    InvalidPublicId,
    Timeout,
    HttpRequestFailed,
    HttpStatus(u16),
    NonJsonResponse,
    GraphQlErrors,
    MissingOrInvalidUrl,
}

impl SignatureLinkFallbackError {
    pub fn category(&self) -> &'static str {
        match self {
            Self::MissingPublicId => "missing_public_id",
            Self::InvalidPublicId => "invalid_public_id",
            Self::Timeout => "timeout",
            Self::HttpRequestFailed => "http_request_failed",
            Self::HttpStatus(_) => "http_status_error",
            Self::NonJsonResponse => "non_json_response",
            Self::GraphQlErrors => "graphql_errors",
            Self::MissingOrInvalidUrl => "missing_or_invalid_url",
        }
    }

    pub fn http_status(&self) -> Option<u16> {
        match self {
            Self::HttpStatus(code) => Some(*code),
            _ => None,
        }
    }

    pub fn sanitized_detail(&self) -> String {
        match self {
            Self::HttpStatus(code) => {
                format!("error_category={} http_status={code}", self.category())
            }
            _ => format!("error_category={}", self.category()),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ContractCreationOutput {
    pub document_id: String,
    pub signature_url: Option<String>,
    pub signature_link_error: Option<SignatureLinkFallbackError>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParsedSignatureWebhook {
    pub event_id: Option<String>,
    pub document_id: String,
    pub event_kind: String,
    pub target_status: ContractStatus,
}

#[derive(Clone)]
pub struct CheckoutLinkRequest {
    pub booking_id: Uuid,
    pub order_nsu: String,
    pub item_description: String,
    pub deposit_amount_cents: i64,
    pub hold_expires_at: DateTime<Utc>,
    pub redirect_url: String,
    pub webhook_url: String,
    pub pix_discount_bps: Option<i32>,
    pub assured_installments: u8,
    pub customer_name: String,
    pub customer_email: String,
    pub customer_phone: String,
}

impl fmt::Debug for CheckoutLinkRequest {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("CheckoutLinkRequest")
            .field("booking_id", &self.booking_id)
            .field("order_nsu", &self.order_nsu)
            .field("deposit_amount_cents", &self.deposit_amount_cents)
            .field("hold_expires_at", &self.hold_expires_at)
            .field("pix_discount_bps", &self.pix_discount_bps)
            .field("assured_installments", &self.assured_installments)
            .finish()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CheckoutLinkOutput {
    pub checkout_url: String,
    pub slug: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PaymentCheckRequest {
    pub order_nsu: String,
    pub transaction_nsu: String,
    pub slug: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PaymentCheckOutput {
    pub success: bool,
    pub paid: bool,
    pub order_nsu: Option<String>,
    pub amount_cents: i64,
    pub paid_amount_cents: i64,
    pub installments: Option<i32>,
    pub capture_method: DepositCaptureMethod,
    pub receipt_url: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParsedPaymentWebhook {
    pub event_kind: String,
    pub order_nsu: String,
    pub transaction_nsu: Option<String>,
    pub invoice_slug: Option<String>,
    pub receipt_url: Option<String>,
    pub lifecycle_hint: Option<PaymentStatus>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ContractCheckStatus {
    /// All signers have signed and none rejected.
    FullySigned,
    /// At least one signer has not signed yet (including partial signatures).
    Pending,
    /// At least one signer refused/rejected the document.
    Refused,
    /// Document is expired upstream.
    Expired,
    /// Response lacked sufficient evidence (e.g. empty signatures list).
    Inconclusive,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ContractCheckOutput {
    pub status: ContractCheckStatus,
    pub signer_count: usize,
    pub signed_count: usize,
    pub rejected_count: usize,
    pub signature_url: Option<String>,
    pub signature_link_error: Option<SignatureLinkFallbackError>,
}

#[async_trait]
pub trait SignatureProvider: Send + Sync {
    fn provider_name(&self) -> &'static str;

    async fn create_contract(
        &self,
        req: ContractCreationRequest,
    ) -> Result<ContractCreationOutput, ProviderError>;

    async fn check_contract_status(
        &self,
        document_id: &str,
    ) -> Result<ContractCheckOutput, ProviderError>;

    /// Like `check_contract_status`, but passes an optional in-memory client email
    /// hint to disambiguate pending client signers when multiple signers exist.
    /// Implementors must never log, store, or echo the hint.
    async fn check_contract_status_with_hint(
        &self,
        document_id: &str,
        _client_email_hint: Option<&str>,
    ) -> Result<ContractCheckOutput, ProviderError> {
        self.check_contract_status(document_id).await
    }

    fn verify_webhook_signature(
        &self,
        raw_body: &[u8],
        signature_header: Option<&str>,
    ) -> Result<(), ProviderError>;

    fn parse_webhook_event(&self, raw_body: &[u8])
        -> Result<ParsedSignatureWebhook, ProviderError>;
}

#[async_trait]
pub trait PaymentProvider: Send + Sync {
    fn provider_name(&self) -> &'static str;

    async fn create_deposit_checkout(
        &self,
        req: CheckoutLinkRequest,
    ) -> Result<CheckoutLinkOutput, ProviderError>;

    async fn check_payment(
        &self,
        req: PaymentCheckRequest,
    ) -> Result<PaymentCheckOutput, ProviderError>;

    fn parse_webhook_notification(
        &self,
        raw_body: &[u8],
    ) -> Result<ParsedPaymentWebhook, ProviderError>;
}

/// RFC 2104 HMAC-SHA256 using `sha2::Sha256` (64-byte block size, zero extra crates).
pub fn hmac_sha256(secret: &[u8], message: &[u8]) -> [u8; 32] {
    const BLOCK_SIZE: usize = 64;
    let mut key_block = [0u8; BLOCK_SIZE];
    if secret.len() > BLOCK_SIZE {
        let hashed = Sha256::digest(secret);
        key_block[..32].copy_from_slice(&hashed);
    } else {
        key_block[..secret.len()].copy_from_slice(secret);
    }

    let mut ipad = [0x36u8; BLOCK_SIZE];
    let mut opad = [0x5cu8; BLOCK_SIZE];
    for idx in 0..BLOCK_SIZE {
        ipad[idx] ^= key_block[idx];
        opad[idx] ^= key_block[idx];
    }

    let mut inner = Sha256::new();
    inner.update(ipad);
    inner.update(message);
    let inner_digest = inner.finalize();

    let mut outer = Sha256::new();
    outer.update(opad);
    outer.update(inner_digest);
    let outer_digest = outer.finalize();

    let mut out = [0u8; 32];
    out.copy_from_slice(&outer_digest);
    out
}

/// Verifies a hex-encoded HMAC-SHA256 signature (with optional `sha256=` prefix) in constant time.
pub fn verify_hmac_sha256_constant_time(
    secret: &[u8],
    raw_body: &[u8],
    signature_header: Option<&str>,
) -> bool {
    if secret.is_empty() {
        return false;
    }
    let Some(header_val) = signature_header else {
        return false;
    };
    let trimmed = header_val.trim();
    let hex_part = trimmed
        .strip_prefix("sha256=")
        .or_else(|| trimmed.strip_prefix("SHA256="))
        .unwrap_or(trimmed);

    let Ok(provided_bytes) = hex::decode(hex_part) else {
        return false;
    };
    if provided_bytes.len() != 32 {
        return false;
    }
    let expected = hmac_sha256(secret, raw_body);
    bool::from(expected.as_slice().ct_eq(provided_bytes.as_slice()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rfc_4231_hmac_sha256_test_vector_2() {
        // RFC 4231 Test Case 2: Key = "Jefe", Data = "what do ya want for nothing?"
        let digest = hmac_sha256(b"Jefe", b"what do ya want for nothing?");
        assert_eq!(
            hex::encode(digest),
            "5bdcc146bf60754e6a042426089575c75a003f089d2739839dec58b964ec3843"
        );
        assert!(verify_hmac_sha256_constant_time(
            b"Jefe",
            b"what do ya want for nothing?",
            Some("5bdcc146bf60754e6a042426089575c75a003f089d2739839dec58b964ec3843")
        ));
        assert!(verify_hmac_sha256_constant_time(
            b"Jefe",
            b"what do ya want for nothing?",
            Some("sha256=5bdcc146bf60754e6a042426089575c75a003f089d2739839dec58b964ec3843")
        ));
        assert!(!verify_hmac_sha256_constant_time(
            b"Jefe",
            b"tampered",
            Some("5bdcc146bf60754e6a042426089575c75a003f089d2739839dec58b964ec3843")
        ));
        assert!(!verify_hmac_sha256_constant_time(b"Jefe", b"data", None));
    }
}
