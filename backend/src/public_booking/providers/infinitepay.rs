/*
[PT-BR]: Adaptador isolado InfinitePay Checkout Integrado (atrás de INFINITEPAY_ENABLED) para criação de link 50% base cartão e verificação ativa em /payment_check.
[EN-GB]: Isolated InfinitePay Checkout adapter (behind INFINITEPAY_ENABLED) for 50% card-base deposit link creation and active /payment_check verification.
[AI-CTX]:
@llm-context: InfinitePay provider adapter at backend/src/public_booking/providers/infinitepay.rs.
@llm-invariant: InfinitePay has NO sandbox, NO API link cancellation, and NO API refund endpoint; webhook notifications have NO cryptographic signature and are NEVER trusted without active /payment_check.
@llm-security: Never logs X-Api-Key or customer PII; enforces single_payment=true and valid_until=hold_expires_at when X-Api-Key is configured.
*/

use std::time::Duration;

use async_trait::async_trait;
use serde_json::{json, Value};

use crate::public_booking::models::{
    bps_to_percent_f64, DepositCaptureMethod, PaymentStatus, PublicBookingConfig,
};
use crate::public_booking::providers::{
    CheckoutLinkOutput, CheckoutLinkRequest, ParsedPaymentWebhook, PaymentCheckOutput,
    PaymentCheckRequest, PaymentProvider, ProviderError,
};

/// Operational notes documented from official InfinitePay Checkout Integrado docs:
/// 1. InfinitePay has NO sandbox environment (every `/links` call against live credentials creates a real link).
/// 2. InfinitePay has NO API endpoint to cancel an already-created link (links expire only when created with
///    `X-Api-Key` and `options.valid_until` + `options.single_payment = true`).
/// 3. InfinitePay has NO API refund endpoint (refunds must be executed manually in the InfinitePay App or Web account).
/// 4. InfinitePay webhooks carry NO signature header; confirmation MUST always call `POST /payment_check`.
pub struct InfinitePayAdapter {
    enabled: bool,
    api_base_url: String,
    handle: Option<String>,
    api_key: Option<String>,
    client: reqwest::Client,
}

impl InfinitePayAdapter {
    pub fn from_config(cfg: &PublicBookingConfig) -> Result<Self, ProviderError> {
        let client = reqwest::Client::builder()
            .timeout(Duration::from_secs(15))
            .build()
            .map_err(|_| ProviderError::Upstream("failed to initialize HTTP client".to_string()))?;
        Ok(Self {
            enabled: cfg.infinitepay_enabled,
            api_base_url: cfg
                .infinitepay_api_base_url
                .trim_end_matches('/')
                .to_string(),
            handle: cfg.infinitepay_handle.clone(),
            api_key: cfg.infinitepay_api_key.clone(),
            client,
        })
    }

    pub fn build_links_payload(&self, req: &CheckoutLinkRequest) -> Result<Value, ProviderError> {
        if self.handle.is_none() {
            return Err(ProviderError::Misconfigured(
                "INFINITEPAY_HANDLE must be configured (required for /payment_check confirmation)"
                    .to_string(),
            ));
        }
        if req.deposit_amount_cents < 100 {
            return Err(ProviderError::Misconfigured(
                "InfinitePay minimum link amount is 100 cents (R$ 1,00)".to_string(),
            ));
        }

        let mut payload = serde_json::Map::new();
        // Per official InfinitePay docs: when `X-Api-Key` is omitted, `handle` is mandatory in payload;
        // when `X-Api-Key` is present, omit `handle` from `POST /links` (while keeping `handle` in `POST /payment_check`).
        if self.api_key.is_none() {
            if let Some(ref handle) = self.handle {
                payload.insert("handle".to_string(), Value::String(handle.clone()));
            }
        }

        payload.insert(
            "items".to_string(),
            json!([{
                "quantity": 1,
                "price": req.deposit_amount_cents,
                "description": req.item_description,
            }]),
        );
        payload.insert(
            "order_nsu".to_string(),
            Value::String(req.order_nsu.clone()),
        );
        payload.insert(
            "redirect_url".to_string(),
            Value::String(req.redirect_url.clone()),
        );
        // TODO(verify-doc): Confirm whether sending both `webhook_url` and `webhook: { url, events }`
        // is accepted or whether only one should be sent when subscribing to `refunded`/`canceled` events.
        payload.insert(
            "webhook_url".to_string(),
            Value::String(req.webhook_url.clone()),
        );

        if self.api_key.is_none()
            && (req.pix_discount_bps.is_some() || req.assured_installments > 0)
        {
            return Err(ProviderError::Misconfigured(
                "InfinitePay API key (X-Api-Key) is required for advanced link options (discount, guaranteed installments, single payment, expiration)".to_string(),
            ));
        }

        if self.api_key.is_some() {
            let mut options = serde_json::Map::new();
            options.insert("single_payment".to_string(), Value::Bool(true));
            options.insert(
                "valid_until".to_string(),
                Value::String(req.hold_expires_at.to_rfc3339()),
            );
            options.insert(
                "assured_installments".to_string(),
                Value::Number(req.assured_installments.min(12).into()),
            );
            options.insert("require_delivery_address".to_string(), Value::Bool(false));

            // TODO(verify-doc): Confirm exact decimal precision and centavo rounding rule applied
            // by InfinitePay Checkout for fractional `options.discounts.pix` values (e.g. `9.09`).
            if let Some(bps) = req.pix_discount_bps {
                if (1..10_000).contains(&bps) {
                    let pct = bps_to_percent_f64(bps);
                    options.insert("discounts".to_string(), json!({ "pix": pct }));
                }
            }
            payload.insert("options".to_string(), Value::Object(options));
        }

        Ok(Value::Object(payload))
    }
}

#[async_trait]
impl PaymentProvider for InfinitePayAdapter {
    fn provider_name(&self) -> &'static str {
        "infinitepay"
    }

    async fn create_deposit_checkout(
        &self,
        req: CheckoutLinkRequest,
    ) -> Result<CheckoutLinkOutput, ProviderError> {
        if !self.enabled {
            return Err(ProviderError::Disabled(
                "INFINITEPAY_ENABLED is false".to_string(),
            ));
        }
        let body = self.build_links_payload(&req)?;
        let url = format!("{}/links", self.api_base_url);
        let mut builder = self
            .client
            .post(&url)
            .header("Content-Type", "application/json");
        if let Some(ref api_key) = self.api_key {
            builder = builder.header("X-Api-Key", api_key);
        }

        let response = builder.json(&body).send().await.map_err(|_| {
            ProviderError::Upstream("InfinitePay /links request failed".to_string())
        })?;
        let status = response.status();
        let payload: Value = response.json().await.map_err(|_| {
            ProviderError::Upstream(format!(
                "InfinitePay /links returned non-JSON response (HTTP {})",
                status.as_u16()
            ))
        })?;

        if !status.is_success() {
            return Err(ProviderError::Upstream(format!(
                "InfinitePay /links rejected request (HTTP {})",
                status.as_u16()
            )));
        }

        // TODO(verify-doc): Confirm exact response JSON field names on `POST /links`
        // (`url` vs `checkout_url` and optional `slug` / `invoice_slug`).
        let checkout_url = payload
            .get("url")
            .or_else(|| payload.get("checkout_url"))
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| s.starts_with("https://"))
            .ok_or_else(|| {
                ProviderError::Upstream("InfinitePay /links missing valid HTTPS url".to_string())
            })?
            .to_string();

        let slug = payload
            .get("slug")
            .or_else(|| payload.get("invoice_slug"))
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string);

        Ok(CheckoutLinkOutput { checkout_url, slug })
    }

    async fn check_payment(
        &self,
        req: PaymentCheckRequest,
    ) -> Result<PaymentCheckOutput, ProviderError> {
        if !self.enabled {
            return Err(ProviderError::Disabled(
                "INFINITEPAY_ENABLED is false".to_string(),
            ));
        }
        let handle = self.handle.as_deref().ok_or_else(|| {
            ProviderError::Misconfigured(
                "INFINITEPAY_HANDLE is required for /payment_check".to_string(),
            )
        })?;

        let url = format!("{}/payment_check", self.api_base_url);
        let body = json!({
            "handle": handle,
            "order_nsu": req.order_nsu,
            "transaction_nsu": req.transaction_nsu,
            "slug": req.slug,
        });

        let mut builder = self
            .client
            .post(&url)
            .header("Content-Type", "application/json");
        if let Some(ref api_key) = self.api_key {
            builder = builder.header("X-Api-Key", api_key);
        }

        let response = builder.json(&body).send().await.map_err(|_| {
            ProviderError::Upstream("InfinitePay /payment_check request failed".to_string())
        })?;
        let status = response.status();
        let payload: Value = response.json().await.map_err(|_| {
            ProviderError::Upstream(format!(
                "InfinitePay /payment_check returned non-JSON response (HTTP {})",
                status.as_u16()
            ))
        })?;

        if !status.is_success() {
            return Err(ProviderError::Upstream(format!(
                "InfinitePay /payment_check failed (HTTP {})",
                status.as_u16()
            )));
        }

        let success = payload
            .get("success")
            .and_then(Value::as_bool)
            .unwrap_or(true);
        let paid = payload
            .get("paid")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        let amount_cents = payload.get("amount").and_then(Value::as_i64).unwrap_or(0);
        let paid_amount_cents = payload
            .get("paid_amount")
            .and_then(Value::as_i64)
            .unwrap_or(amount_cents);
        let installments = payload
            .get("installments")
            .and_then(Value::as_i64)
            .and_then(|v| i32::try_from(v).ok());
        let capture_method = DepositCaptureMethod::from_provider_str(
            payload.get("capture_method").and_then(Value::as_str),
        );
        let order_nsu = payload
            .get("order_nsu")
            .and_then(Value::as_str)
            .map(str::to_string)
            .or_else(|| Some(req.order_nsu.clone()));
        let receipt_url = payload
            .get("receipt_url")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| s.starts_with("https://"))
            .map(str::to_string);

        Ok(PaymentCheckOutput {
            success,
            paid,
            order_nsu,
            amount_cents,
            paid_amount_cents,
            installments,
            capture_method,
            receipt_url,
        })
    }

    fn parse_webhook_notification(
        &self,
        raw_body: &[u8],
    ) -> Result<ParsedPaymentWebhook, ProviderError> {
        parse_infinitepay_webhook_json(raw_body)
    }
}

/// Shared JSON parser for InfinitePay webhook bodies (used by both live adapter and mock tests).
pub fn parse_infinitepay_webhook_json(
    raw_body: &[u8],
) -> Result<ParsedPaymentWebhook, ProviderError> {
    const MAX_INFINITEPAY_WEBHOOK_BYTES: usize = 64 * 1024;
    if raw_body.len() > MAX_INFINITEPAY_WEBHOOK_BYTES {
        return Err(ProviderError::MalformedWebhook(
            "webhook payload exceeds maximum allowed size".to_string(),
        ));
    }
    let payload: Value = serde_json::from_slice(raw_body)
        .map_err(|_| ProviderError::MalformedWebhook("invalid JSON body".to_string()))?;

    let order_nsu = payload
        .get("order_nsu")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| {
            ProviderError::MalformedWebhook("missing order_nsu in webhook payload".to_string())
        })?
        .to_string();

    let invoice_slug = payload
        .get("invoice_slug")
        .or_else(|| payload.get("slug"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);

    let transaction_nsu = payload
        .get("transaction_nsu")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);

    let receipt_url = payload
        .get("receipt_url")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| s.starts_with("https://"))
        .map(str::to_string);

    // TODO(verify-doc): Confirm exact event discriminator field (`event` vs `status` vs `type`)
    // sent by InfinitePay when subscribing to `webhook: { url, events: [...] }` vs `webhook_url`.
    let event_kind = payload
        .get("event")
        .or_else(|| payload.get("status"))
        .or_else(|| payload.get("type"))
        .and_then(Value::as_str)
        .map(|s| s.trim().to_ascii_lowercase())
        .unwrap_or_else(|| "payment_notification".to_string());

    let lifecycle_hint = match event_kind.as_str() {
        "refunded" => Some(PaymentStatus::Refunded),
        "canceled" | "cancelled" => Some(PaymentStatus::Canceled),
        "payment_failed" | "failed" => Some(PaymentStatus::Failed),
        _ => None,
    };

    Ok(ParsedPaymentWebhook {
        event_kind,
        order_nsu,
        transaction_nsu,
        invoice_slug,
        receipt_url,
        lifecycle_hint,
    })
}
