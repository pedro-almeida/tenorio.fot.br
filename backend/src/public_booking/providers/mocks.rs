/*
[PT-BR]: Provedores determinísticos MockSignatureProvider e MockPaymentProvider para testes sintéticos e execução local sem rede ou cobranças reais.
[EN-GB]: Deterministic MockSignatureProvider and MockPaymentProvider for synthetic acceptance tests and offline dry-runs with zero real charges.
[AI-CTX]:
@llm-context: Mock provider implementations at backend/src/public_booking/providers/mocks.rs.
@llm-invariant: Zero outbound HTTP calls, zero real credentials, deterministic call counters, real constant-time HMAC check on synthetic webhook secret.
@llm-workflow: Enables full synthetic testing of minor signers, idempotency, webhook replay, fee pass-through, and unverified webhook rejection.
*/

use std::collections::HashMap;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Mutex;

use async_trait::async_trait;

use crate::public_booking::providers::autentique::parse_autentique_webhook_json;
use crate::public_booking::providers::infinitepay::parse_infinitepay_webhook_json;
use crate::public_booking::providers::{
    verify_hmac_sha256_constant_time, CheckoutLinkOutput, CheckoutLinkRequest, ContractCheckOutput,
    ContractCheckStatus, ContractCreationOutput, ContractCreationRequest, ParsedPaymentWebhook,
    ParsedSignatureWebhook, PaymentCheckOutput, PaymentCheckRequest, PaymentProvider,
    ProviderError, SignatureProvider,
};

pub struct MockSignatureProvider {
    webhook_secret: Vec<u8>,
    create_calls: AtomicUsize,
    check_calls: AtomicUsize,
    in_flight_checks: AtomicUsize,
    max_in_flight_checks: AtomicUsize,
    recorded_requests: Mutex<Vec<ContractCreationRequest>>,
    fail_next_create: Mutex<bool>,
    check_results: Mutex<HashMap<String, Result<ContractCheckOutput, String>>>,
    check_delay_ms: AtomicUsize,
}

impl MockSignatureProvider {
    pub fn new(synthetic_webhook_secret: &str) -> Self {
        Self {
            webhook_secret: synthetic_webhook_secret.as_bytes().to_vec(),
            create_calls: AtomicUsize::new(0),
            check_calls: AtomicUsize::new(0),
            in_flight_checks: AtomicUsize::new(0),
            max_in_flight_checks: AtomicUsize::new(0),
            recorded_requests: Mutex::new(Vec::new()),
            fail_next_create: Mutex::new(false),
            check_results: Mutex::new(HashMap::new()),
            check_delay_ms: AtomicUsize::new(0),
        }
    }

    pub fn create_call_count(&self) -> usize {
        self.create_calls.load(Ordering::SeqCst)
    }

    pub fn check_call_count(&self) -> usize {
        self.check_calls.load(Ordering::SeqCst)
    }

    pub fn max_in_flight_checks(&self) -> usize {
        self.max_in_flight_checks.load(Ordering::SeqCst)
    }

    pub fn set_check_delay_ms(&self, delay_ms: usize) {
        self.check_delay_ms.store(delay_ms, Ordering::SeqCst);
    }

    pub fn set_contract_check_output(&self, document_id: &str, output: ContractCheckOutput) {
        if let Ok(mut guard) = self.check_results.lock() {
            guard.insert(document_id.to_string(), Ok(output));
        }
    }

    pub fn set_contract_check_status(&self, document_id: &str, status: ContractCheckStatus) {
        let (signer_count, signed_count, rejected_count) = match status {
            ContractCheckStatus::FullySigned => (1, 1, 0),
            ContractCheckStatus::Pending => (1, 0, 0),
            ContractCheckStatus::Refused => (1, 0, 1),
            ContractCheckStatus::Expired => (1, 0, 0),
            ContractCheckStatus::Inconclusive => (0, 0, 0),
        };
        self.set_contract_check_output(
            document_id,
            ContractCheckOutput {
                status,
                signer_count,
                signed_count,
                rejected_count,
                signature_url: None,
                signature_link_error: None,
            },
        );
    }

    pub fn set_contract_check_error(&self, document_id: &str, message: &str) {
        if let Ok(mut guard) = self.check_results.lock() {
            guard.insert(document_id.to_string(), Err(message.to_string()));
        }
    }

    pub fn recorded_requests(&self) -> Vec<ContractCreationRequest> {
        self.recorded_requests
            .lock()
            .map(|g| g.clone())
            .unwrap_or_default()
    }

    pub fn set_fail_next_create(&self, should_fail: bool) {
        if let Ok(mut guard) = self.fail_next_create.lock() {
            *guard = should_fail;
        }
    }
}

#[async_trait]
impl SignatureProvider for MockSignatureProvider {
    fn provider_name(&self) -> &'static str {
        "mock-autentique"
    }

    async fn create_contract(
        &self,
        req: ContractCreationRequest,
    ) -> Result<ContractCreationOutput, ProviderError> {
        let idx = self.create_calls.fetch_add(1, Ordering::SeqCst) + 1;
        if let Ok(mut fail_guard) = self.fail_next_create.lock() {
            if *fail_guard {
                *fail_guard = false;
                return Err(ProviderError::Upstream(
                    "synthetic signature provider failure".to_string(),
                ));
            }
        }
        if let Ok(mut guard) = self.recorded_requests.lock() {
            guard.push(req.clone());
        }
        let document_id = format!("syn-aut-doc-{}-{idx}", req.booking_id.simple());
        let signature_url = Some(format!(
            "https://sandbox.example.invalid/assinar/{document_id}"
        ));
        Ok(ContractCreationOutput {
            document_id,
            signature_url,
            signature_link_error: None,
        })
    }

    async fn check_contract_status(
        &self,
        document_id: &str,
    ) -> Result<ContractCheckOutput, ProviderError> {
        self.check_calls.fetch_add(1, Ordering::SeqCst);
        let active = self.in_flight_checks.fetch_add(1, Ordering::SeqCst) + 1;
        self.max_in_flight_checks
            .fetch_max(active, Ordering::SeqCst);

        let delay_ms = self.check_delay_ms.load(Ordering::SeqCst);
        if delay_ms > 0 {
            tokio::time::sleep(std::time::Duration::from_millis(delay_ms as u64)).await;
        }

        let result = self
            .check_results
            .lock()
            .ok()
            .and_then(|g| g.get(document_id).cloned());

        self.in_flight_checks.fetch_sub(1, Ordering::SeqCst);

        match result {
            Some(Ok(output)) => Ok(output),
            Some(Err(msg)) => Err(ProviderError::Upstream(msg)),
            // Default fail-closed: never report FullySigned without explicit API confirmation.
            None => Ok(ContractCheckOutput {
                status: ContractCheckStatus::Pending,
                signer_count: 1,
                signed_count: 0,
                rejected_count: 0,
                signature_url: None,
                signature_link_error: None,
            }),
        }
    }

    fn verify_webhook_signature(
        &self,
        raw_body: &[u8],
        signature_header: Option<&str>,
    ) -> Result<(), ProviderError> {
        if verify_hmac_sha256_constant_time(&self.webhook_secret, raw_body, signature_header) {
            Ok(())
        } else {
            Err(ProviderError::InvalidSignature)
        }
    }

    fn parse_webhook_event(
        &self,
        raw_body: &[u8],
    ) -> Result<ParsedSignatureWebhook, ProviderError> {
        parse_autentique_webhook_json(raw_body)
    }
}

pub struct MockPaymentProvider {
    create_calls: AtomicUsize,
    check_calls: AtomicUsize,
    recorded_checkouts: Mutex<Vec<CheckoutLinkRequest>>,
    payment_checks: Mutex<HashMap<String, PaymentCheckOutput>>,
}

impl Default for MockPaymentProvider {
    fn default() -> Self {
        Self::new()
    }
}

impl MockPaymentProvider {
    pub fn new() -> Self {
        Self {
            create_calls: AtomicUsize::new(0),
            check_calls: AtomicUsize::new(0),
            recorded_checkouts: Mutex::new(Vec::new()),
            payment_checks: Mutex::new(HashMap::new()),
        }
    }

    pub fn create_call_count(&self) -> usize {
        self.create_calls.load(Ordering::SeqCst)
    }

    pub fn check_call_count(&self) -> usize {
        self.check_calls.load(Ordering::SeqCst)
    }

    pub fn recorded_checkouts(&self) -> Vec<CheckoutLinkRequest> {
        self.recorded_checkouts
            .lock()
            .map(|g| g.clone())
            .unwrap_or_default()
    }

    /// Configures the deterministic `/payment_check` response for `(order_nsu, transaction_nsu, slug)`.
    pub fn set_payment_check_response(
        &self,
        order_nsu: &str,
        transaction_nsu: &str,
        slug: &str,
        output: PaymentCheckOutput,
    ) {
        let key = format!("{order_nsu}|{transaction_nsu}|{slug}");
        if let Ok(mut guard) = self.payment_checks.lock() {
            guard.insert(key, output);
        }
    }
}

#[async_trait]
impl PaymentProvider for MockPaymentProvider {
    fn provider_name(&self) -> &'static str {
        "mock-infinitepay"
    }

    async fn create_deposit_checkout(
        &self,
        req: CheckoutLinkRequest,
    ) -> Result<CheckoutLinkOutput, ProviderError> {
        let idx = self.create_calls.fetch_add(1, Ordering::SeqCst) + 1;
        if let Ok(mut guard) = self.recorded_checkouts.lock() {
            guard.push(req.clone());
        }
        let slug = format!("syn-inf-slug-{}-{idx}", req.booking_id.simple());
        let checkout_url = format!("https://checkout.example.invalid/{slug}");
        Ok(CheckoutLinkOutput {
            checkout_url,
            slug: Some(slug),
        })
    }

    async fn check_payment(
        &self,
        req: PaymentCheckRequest,
    ) -> Result<PaymentCheckOutput, ProviderError> {
        self.check_calls.fetch_add(1, Ordering::SeqCst);
        let key = format!("{}|{}|{}", req.order_nsu, req.transaction_nsu, req.slug);
        if let Ok(guard) = self.payment_checks.lock() {
            if let Some(found) = guard.get(&key) {
                return Ok(found.clone());
            }
        }
        // Default fail-closed response matching InfinitePay's `paid: false` behavior when unverified.
        Ok(PaymentCheckOutput {
            success: false,
            paid: false,
            order_nsu: Some(req.order_nsu),
            amount_cents: 0,
            paid_amount_cents: 0,
            installments: None,
            capture_method: crate::public_booking::models::DepositCaptureMethod::Unknown,
            receipt_url: None,
        })
    }

    fn parse_webhook_notification(
        &self,
        raw_body: &[u8],
    ) -> Result<ParsedPaymentWebhook, ProviderError> {
        parse_infinitepay_webhook_json(raw_body)
    }
}
