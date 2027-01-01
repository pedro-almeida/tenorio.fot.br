/*
[PT-BR]: Adaptador isolado Autentique v2 GraphQL (atrás de AUTENTIQUE_ENABLED) com suporte a sandbox, upload multipart e validação HMAC constante.
[EN-GB]: Isolated Autentique v2 GraphQL adapter (behind AUTENTIQUE_ENABLED) supporting sandbox mode, multipart document upload, and constant-time HMAC webhook verification.
[AI-CTX]:
@llm-context: Autentique provider adapter at backend/src/public_booking/providers/autentique.rs.
@llm-invariant: Fails closed when AUTENTIQUE_ENABLED=false or secrets are unset; never logs API keys, webhook secrets, CPFs, or raw bodies; isolates unverified live schema fields behind TODO(verify-doc).
@llm-security: Verifies webhook HMAC-SHA256 over raw bytes in constant time before JSON parsing.
*/

use std::fmt;
use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use serde_json::{json, Value};

use crate::public_booking::models::{ContractStatus, PublicBookingConfig};
use crate::public_booking::providers::{
    verify_hmac_sha256_constant_time, ContractCheckOutput, ContractCheckStatus,
    ContractCreationOutput, ContractCreationRequest, ParsedSignatureWebhook, ProviderError,
    SignatureProvider, SignerRole,
};
use crate::vault::routes::resolve_autentique_api_key_vault_first;
use crate::vault::VaultStore;

// Autentique v2 webhook HMAC-SHA256 header: raw hex digest, no `sha256=` prefix.
pub const AUTENTIQUE_SIGNATURE_HEADERS: &[&str] = &["x-autentique-signature"];

pub struct AutentiqueAdapter {
    enabled: bool,
    sandbox: bool,
    api_url: String,
    api_key: Option<String>,
    webhook_secret: Option<String>,
    vault_store: Option<Arc<dyn VaultStore>>,
    client: reqwest::Client,
}

impl fmt::Debug for AutentiqueAdapter {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("AutentiqueAdapter")
            .field("enabled", &self.enabled)
            .field("sandbox", &self.sandbox)
            .field("api_url", &self.api_url)
            .field("api_key", &self.api_key.as_ref().map(|_| "[REDACTED]"))
            .field(
                "webhook_secret",
                &self.webhook_secret.as_ref().map(|_| "[REDACTED]"),
            )
            .field("vault_store_attached", &self.vault_store.is_some())
            .finish()
    }
}

impl AutentiqueAdapter {
    pub fn from_config(cfg: &PublicBookingConfig) -> Result<Self, ProviderError> {
        let client = reqwest::Client::builder()
            .timeout(Duration::from_secs(15))
            .build()
            .map_err(|_| ProviderError::Upstream("failed to initialize HTTP client".to_string()))?;
        Ok(Self {
            enabled: cfg.autentique_enabled,
            sandbox: cfg.autentique_sandbox,
            api_url: cfg.autentique_api_url.clone(),
            api_key: cfg.autentique_api_key.clone(),
            webhook_secret: cfg.autentique_webhook_secret.clone(),
            vault_store: None,
            client,
        })
    }

    /// Attaches the owner-only integrations vault so `autentique.api_key` (or legacy
    /// alias `autentique.api_token` when `api_key` is absent) is resolved Vault-first
    /// at call time without restarting or writing env secrets.
    pub fn with_vault_store(mut self, vault_store: Arc<dyn VaultStore>) -> Self {
        self.vault_store = Some(vault_store);
        self
    }

    /// Resolves `autentique.api_key` Vault-first, falling back to legacy alias
    /// `autentique.api_token` ONLY when no `api_key` entry exists, and to the optional
    /// env reserve (`AUTENTIQUE_API_KEY` / legacy `AUTENTIQUE_TOKEN`) ONLY when
    /// neither vault entry exists. Fails closed on vault read/decrypt errors and never
    /// exposes raw secret values in error messages.
    async fn resolve_api_key(&self) -> Result<String, ProviderError> {
        let resolved =
            resolve_autentique_api_key_vault_first(&self.vault_store, self.api_key.as_deref())
                .await
                .map_err(|_| {
                    ProviderError::Misconfigured(
                        "AUTENTIQUE_API_KEY vault resolution failed".to_string(),
                    )
                })?;
        resolved.ok_or_else(|| {
            ProviderError::Misconfigured("AUTENTIQUE_API_KEY is not configured".to_string())
        })
    }

    /// Checks whether an Autentique API key is configured in the vault or env reserve.
    /// Presence check only — does NOT perform any live call or provider validation.
    pub async fn has_api_key_configured(&self) -> Result<bool, ProviderError> {
        match resolve_autentique_api_key_vault_first(&self.vault_store, self.api_key.as_deref())
            .await
        {
            Ok(Some(_)) => Ok(true),
            Ok(None) => Ok(false),
            Err(_) => Err(ProviderError::Misconfigured(
                "AUTENTIQUE_API_KEY vault resolution failed".to_string(),
            )),
        }
    }
}

/// Renders deterministic pt-BR contract HTML strictly from the real Ajustado 6 baseline (10 clauses)
/// plus Clause 11 (cancellation, rescheduling, reciprocity, and exceptions).
pub fn render_contract_html(req: &ContractCreationRequest) -> String {
    crate::public_booking::contract_generator::render_contract_from_autentique_request(req)
}

fn build_graphql_multipart_body(
    boundary: &str,
    operations_json: &str,
    map_json: &str,
    filename: &str,
    html_bytes: &[u8],
) -> Vec<u8> {
    let mut body = Vec::with_capacity(operations_json.len() + html_bytes.len() + 512);
    body.extend_from_slice(
        format!(
            "--{boundary}\r\nContent-Disposition: form-data; name=\"operations\"\r\nContent-Type: application/json\r\n\r\n{operations_json}\r\n\
--{boundary}\r\nContent-Disposition: form-data; name=\"map\"\r\nContent-Type: application/json\r\n\r\n{map_json}\r\n\
--{boundary}\r\nContent-Disposition: form-data; name=\"file\"; filename=\"{filename}\"\r\nContent-Type: text/html; charset=utf-8\r\n\r\n"
        )
        .as_bytes(),
    );
    body.extend_from_slice(html_bytes);
    body.extend_from_slice(format!("\r\n--{boundary}--\r\n").as_bytes());
    body
}

#[async_trait]
impl SignatureProvider for AutentiqueAdapter {
    fn provider_name(&self) -> &'static str {
        "autentique"
    }

    async fn create_contract(
        &self,
        req: ContractCreationRequest,
    ) -> Result<ContractCreationOutput, ProviderError> {
        if !self.enabled {
            return Err(ProviderError::Disabled(
                "AUTENTIQUE_ENABLED is false".to_string(),
            ));
        }
        let api_key = self.resolve_api_key().await?;

        // TODO(verify-doc): Confirm exact Autentique v2 `SignerInput` fields for CPF validation
        // (`configs.cpf` vs `cpf`) and phone-only/WhatsApp delivery (`delivery_method` + `phone`)
        // when attaching rendered HTML/PDF contract files via `createDocument`.
        let signers_payload: Vec<Value> = req
            .signers
            .iter()
            .filter(|signer| {
                // When minor, legal guardian is always a required signer; adult client signs directly.
                !req.is_minor || signer.role == SignerRole::LegalGuardian || signer.email.is_some()
            })
            .map(|signer| {
                let mut obj = serde_json::Map::new();
                obj.insert("name".to_string(), Value::String(signer.name.clone()));
                obj.insert("action".to_string(), Value::String("SIGN".to_string()));
                if let Some(ref email) = signer.email {
                    obj.insert("email".to_string(), Value::String(email.clone()));
                } else if let Some(ref phone) = signer.phone {
                    obj.insert("phone".to_string(), Value::String(format!("+55{phone}")));
                    obj.insert(
                        "delivery_method".to_string(),
                        Value::String("DELIVERY_METHOD_WHATSAPP".to_string()),
                    );
                }
                Value::Object(obj)
            })
            .collect();

        if signers_payload.is_empty() {
            return Err(ProviderError::Misconfigured(
                "at least one valid contract signer with contact channel is required".to_string(),
            ));
        }

        let query = "mutation CreateDocumentMutation($document: DocumentInput!, $signers: [SignerInput!]!, $file: Upload!, $sandbox: Boolean) { createDocument(sandbox: $sandbox, document: $document, signers: $signers, file: $file) { id name signatures { public_id name action { name } link { short_link } } } }";
        let operations = json!({
            "query": query,
            "variables": {
                "sandbox": self.sandbox,
                "document": {
                    "name": format!("Contrato Tenório Fotografias — {}", req.order_nsu),
                    "refusable": true
                },
                "signers": signers_payload,
                "file": Value::Null
            }
        });
        let map = json!({ "file": ["variables.file"] });
        let html_contract = render_contract_html(&req);
        let boundary = format!("----tenorio-autentique-{}", req.booking_id.simple());
        let multipart_body = build_graphql_multipart_body(
            &boundary,
            &operations.to_string(),
            &map.to_string(),
            &format!("contrato-{}.html", req.order_nsu),
            html_contract.as_bytes(),
        );

        let response = self
            .client
            .post(&self.api_url)
            .header("Authorization", format!("Bearer {api_key}"))
            .header(
                "Content-Type",
                format!("multipart/form-data; boundary={boundary}"),
            )
            .body(multipart_body)
            .send()
            .await
            .map_err(|_| {
                ProviderError::Upstream("Autentique GraphQL HTTP request failed".to_string())
            })?;

        let status = response.status();
        let payload: Value = response.json().await.map_err(|_| {
            ProviderError::Upstream(format!(
                "Autentique returned non-JSON response (HTTP {})",
                status.as_u16()
            ))
        })?;

        if !status.is_success() || payload.get("errors").is_some() {
            return Err(ProviderError::Upstream(format!(
                "Autentique GraphQL createDocument rejected (HTTP {})",
                status.as_u16()
            )));
        }

        let doc = payload
            .pointer("/data/createDocument")
            .ok_or_else(|| ProviderError::Upstream("missing data.createDocument".to_string()))?;
        let document_id = doc
            .get("id")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .ok_or_else(|| ProviderError::Upstream("missing createDocument.id".to_string()))?
            .to_string();

        // TODO(verify-doc): Confirm whether `signatures[].link.short_link` is populated directly
        // on `createDocument` for e-mail signers or requires a second `createLinkToSignature` mutation.
        let signature_url = doc
            .get("signatures")
            .and_then(Value::as_array)
            .and_then(|arr| {
                arr.iter().find_map(|sig| {
                    sig.pointer("/link/short_link")
                        .and_then(Value::as_str)
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                        .map(str::to_string)
                })
            });

        Ok(ContractCreationOutput {
            document_id,
            signature_url,
        })
    }

    async fn check_contract_status(
        &self,
        document_id: &str,
    ) -> Result<ContractCheckOutput, ProviderError> {
        if !self.enabled {
            return Err(ProviderError::Disabled(
                "AUTENTIQUE_ENABLED is false".to_string(),
            ));
        }
        let api_key = self.resolve_api_key().await?;
        let trimmed_id = document_id.trim();
        if trimmed_id.is_empty() {
            return Err(ProviderError::Upstream("missing document id".to_string()));
        }

        let body = json!({
            "query": "query DocumentQuery($id: UUID!) { document(id: $id) { id signatures { public_id signed { created_at } rejected { created_at } } } }",
            "variables": { "id": trimmed_id }
        });

        let response = self
            .client
            .post(&self.api_url)
            .header("Authorization", format!("Bearer {api_key}"))
            .json(&body)
            .send()
            .await
            .map_err(|err| {
                if err.is_timeout() {
                    ProviderError::Upstream("Autentique status query timed out".to_string())
                } else {
                    ProviderError::Upstream("Autentique status query failed".to_string())
                }
            })?;

        let status = response.status();
        if !status.is_success() {
            return Err(ProviderError::Upstream(format!(
                "Autentique status query returned HTTP {}",
                status.as_u16()
            )));
        }

        let payload: Value = response.json().await.map_err(|_| {
            ProviderError::Upstream("Autentique status response was not valid JSON".to_string())
        })?;

        parse_autentique_contract_check(&payload)
    }

    fn verify_webhook_signature(
        &self,
        raw_body: &[u8],
        signature_header: Option<&str>,
    ) -> Result<(), ProviderError> {
        if !self.enabled {
            return Err(ProviderError::Disabled(
                "AUTENTIQUE_ENABLED is false".to_string(),
            ));
        }
        let secret = self.webhook_secret.as_deref().ok_or_else(|| {
            ProviderError::Misconfigured("AUTENTIQUE_WEBHOOK_SECRET is not configured".to_string())
        })?;
        let Some(trimmed) = signature_header
            .map(str::trim)
            .filter(|s| s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit()))
        else {
            return Err(ProviderError::InvalidSignature);
        };
        if verify_hmac_sha256_constant_time(secret.as_bytes(), raw_body, Some(trimmed)) {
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

/// Parses an Autentique GraphQL `document(id)` response into an authoritative
/// `ContractCheckOutput`, reusing the same full-signature invariants as
/// `crate::autentique::parse_fully_signed` (`!signatures.is_empty()`, all signed, none rejected).
pub fn parse_autentique_contract_check(
    payload: &Value,
) -> Result<ContractCheckOutput, ProviderError> {
    if payload.get("errors").is_some() {
        return Err(ProviderError::Upstream(
            "Autentique GraphQL returned errors".to_string(),
        ));
    }
    let Some(signatures) = payload
        .pointer("/data/document/signatures")
        .and_then(Value::as_array)
    else {
        return Ok(ContractCheckOutput {
            status: ContractCheckStatus::Inconclusive,
            signer_count: 0,
            signed_count: 0,
            rejected_count: 0,
        });
    };

    let signer_count = signatures.len();
    if signer_count == 0 {
        return Ok(ContractCheckOutput {
            status: ContractCheckStatus::Inconclusive,
            signer_count: 0,
            signed_count: 0,
            rejected_count: 0,
        });
    }

    let mut signed_count = 0usize;
    let mut rejected_count = 0usize;
    for sig in signatures {
        let (signed_at, rejected_at) = crate::autentique::signature_timestamps(sig);
        if rejected_at.is_some() {
            rejected_count += 1;
        }
        if signed_at.is_some() {
            signed_count += 1;
        }
    }

    let status = if rejected_count > 0 {
        ContractCheckStatus::Refused
    } else if signed_count == signer_count {
        ContractCheckStatus::FullySigned
    } else {
        ContractCheckStatus::Pending
    };

    Ok(ContractCheckOutput {
        status,
        signer_count,
        signed_count,
        rejected_count,
    })
}

pub const MAX_AUTENTIQUE_WEBHOOK_BYTES: usize = 64 * 1024;

/// Shared JSON parser for Autentique webhook events (used by both live adapter and mock tests).
pub fn parse_autentique_webhook_json(
    raw_body: &[u8],
) -> Result<ParsedSignatureWebhook, ProviderError> {
    if raw_body.len() > MAX_AUTENTIQUE_WEBHOOK_BYTES {
        return Err(ProviderError::MalformedWebhook(
            "webhook payload exceeds maximum allowed size".to_string(),
        ));
    }
    let payload: Value = serde_json::from_slice(raw_body)
        .map_err(|_| ProviderError::MalformedWebhook("invalid JSON body".to_string()))?;
    if !payload.is_object() {
        return Err(ProviderError::MalformedWebhook(
            "webhook payload must be a JSON object".to_string(),
        ));
    }

    // TODO(verify-doc): Confirm exact Autentique v2 webhook envelope JSON paths for
    // `event.id`, `event.type`, `document_id`, and multi-signer completion flag when
    // both minor/client and legal guardian sign the document.
    let event_id = payload
        .pointer("/id")
        .or_else(|| payload.pointer("/event/id"))
        .or_else(|| payload.pointer("/webhook_id"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);

    let document_id = payload
        .pointer("/document_id")
        .or_else(|| payload.pointer("/document/id"))
        .or_else(|| payload.pointer("/event/data/document_id"))
        .or_else(|| payload.pointer("/event/data/document/id"))
        .or_else(|| payload.pointer("/data/document/id"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| {
            ProviderError::MalformedWebhook("missing document_id in webhook payload".to_string())
        })?
        .to_string();

    let raw_event = payload
        .pointer("/event/type")
        .or_else(|| payload.pointer("/event"))
        .or_else(|| payload.pointer("/type"))
        .or_else(|| payload.pointer("/status"))
        .and_then(Value::as_str)
        .map(|s| s.trim().to_ascii_lowercase())
        .ok_or_else(|| {
            ProviderError::MalformedWebhook("missing event type in webhook payload".to_string())
        })?;

    let target_status = match raw_event.as_str() {
        "document.finished" | "document.signed" | "signature.accepted" | "signed" => {
            ContractStatus::Signed
        }
        "document.refused" | "signature.rejected" | "signature.refused" | "refused" => {
            ContractStatus::Refused
        }
        "document.expired" | "expired" => ContractStatus::Expired,
        _ => ContractStatus::Pending,
    };

    Ok(ParsedSignatureWebhook {
        event_id,
        document_id,
        event_kind: raw_event,
        target_status,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::public_booking::providers::hmac_sha256;
    use axum::http::{HeaderMap, HeaderName, HeaderValue};

    const DUMMY_SECRET: &str = "dummy-autentique-webhook-secret-for-unit-tests";
    const SAMPLE_BODY: &[u8] =
        br#"{"event":{"id":"evt_1","type":"document.finished","data":{"id":"doc_1"}}}"#;

    fn test_adapter(enabled: bool) -> AutentiqueAdapter {
        let cfg = PublicBookingConfig {
            autentique_enabled: enabled,
            autentique_webhook_secret: Some(DUMMY_SECRET.to_string()),
            ..Default::default()
        };
        AutentiqueAdapter::from_config(&cfg).expect("build test AutentiqueAdapter")
    }

    fn valid_raw_hex(body: &[u8]) -> String {
        hex::encode(hmac_sha256(DUMMY_SECRET.as_bytes(), body))
    }

    fn extract_signature(headers: &HeaderMap) -> Option<&str> {
        AUTENTIQUE_SIGNATURE_HEADERS.iter().find_map(|name| {
            headers
                .get(*name)
                .and_then(|val| val.to_str().ok())
                .map(str::trim)
                .filter(|s| !s.is_empty())
        })
    }

    fn headers_with(name: &'static str, value: &str) -> HeaderMap {
        let mut map = HeaderMap::new();
        map.insert(
            HeaderName::from_static(name),
            HeaderValue::from_str(value).expect("valid header value"),
        );
        map
    }

    #[test]
    fn case1_accepts_x_autentique_signature_with_valid_raw_hex() {
        let adapter = test_adapter(true);
        let sig = valid_raw_hex(SAMPLE_BODY);
        let headers = headers_with("x-autentique-signature", &sig);
        let extracted = extract_signature(&headers);
        assert_eq!(extracted, Some(sig.as_str()));
        assert!(adapter
            .verify_webhook_signature(SAMPLE_BODY, extracted)
            .is_ok());
    }

    #[test]
    fn case2_rejects_sha256_prefixed_valid_hex() {
        let adapter = test_adapter(true);
        let raw = valid_raw_hex(SAMPLE_BODY);
        for prefixed in [format!("sha256={raw}"), format!("SHA256={raw}")] {
            let headers = headers_with("x-autentique-signature", &prefixed);
            let res = adapter.verify_webhook_signature(SAMPLE_BODY, extract_signature(&headers));
            assert!(matches!(res, Err(ProviderError::InvalidSignature)));
        }
    }

    #[test]
    fn case3_rejects_alias_headers_even_with_valid_hex() {
        let adapter = test_adapter(true);
        let raw = valid_raw_hex(SAMPLE_BODY);
        for alias in ["x-hub-signature-256", "x-webhook-signature"] {
            let headers = headers_with(alias, &raw);
            let extracted = extract_signature(&headers);
            assert!(extracted.is_none(), "alias {alias} must not be extracted");
            let res = adapter.verify_webhook_signature(SAMPLE_BODY, extracted);
            assert!(matches!(res, Err(ProviderError::InvalidSignature)));
        }
    }

    #[test]
    fn case4_rejects_missing_signature_header() {
        let adapter = test_adapter(true);
        let headers = HeaderMap::new();
        let res = adapter.verify_webhook_signature(SAMPLE_BODY, extract_signature(&headers));
        assert!(matches!(res, Err(ProviderError::InvalidSignature)));
    }

    #[test]
    fn case5_rejects_invalid_or_malformed_signature() {
        let adapter = test_adapter(true);
        let wrong_hex = "0".repeat(64);
        let bad_values = [
            wrong_hex.as_str(),
            "not-hex-at-all",
            "abcd1234",
            "",
            "   ",
            "zzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzz",
        ];
        for bad in bad_values {
            let headers = headers_with("x-autentique-signature", bad);
            let res = adapter.verify_webhook_signature(SAMPLE_BODY, extract_signature(&headers));
            assert!(
                matches!(res, Err(ProviderError::InvalidSignature)),
                "expected InvalidSignature for {bad:?}"
            );
        }
    }

    #[test]
    fn case6_gate_false_stays_disabled_even_with_valid_signature() {
        let adapter = test_adapter(false);
        let sig = valid_raw_hex(SAMPLE_BODY);
        let headers = headers_with("x-autentique-signature", &sig);
        let res = adapter.verify_webhook_signature(SAMPLE_BODY, extract_signature(&headers));
        assert!(matches!(res, Err(ProviderError::Disabled(_))));
        assert!(!PublicBookingConfig::default().autentique_enabled);
    }

    #[tokio::test]
    async fn vault_resolution_covers_present_missing_precedence_and_fail_closed() {
        use std::sync::{Mutex, OnceLock};

        use crate::error::ApiError;
        use crate::vault::models::{VaultAuditEntry, VaultStatusEntry};
        use crate::vault::security::{seal_envelope, VaultEnvelope};

        static VAULT_ENV_LOCK: OnceLock<tokio::sync::Mutex<()>> = OnceLock::new();
        let _guard = VAULT_ENV_LOCK
            .get_or_init(|| tokio::sync::Mutex::new(()))
            .lock()
            .await;

        fn clone_env(e: &VaultEnvelope) -> VaultEnvelope {
            VaultEnvelope {
                key_version: e.key_version,
                wrapped_dek: e.wrapped_dek.clone(),
                dek_nonce: e.dek_nonce,
                ciphertext: e.ciphertext.clone(),
                value_nonce: e.value_nonce,
                aad: e.aad.clone(),
            }
        }

        struct SyntheticAutentiqueVault {
            api_key_envelope: Mutex<Option<VaultEnvelope>>,
            api_token_envelope: Mutex<Option<VaultEnvelope>>,
            audits: Mutex<Vec<String>>,
        }

        #[async_trait]
        impl VaultStore for SyntheticAutentiqueVault {
            async fn list_status(&self) -> Result<Vec<VaultStatusEntry>, ApiError> {
                Ok(vec![])
            }
            async fn get_envelope(
                &self,
                integration: &str,
                field_name: &str,
            ) -> Result<Option<VaultEnvelope>, ApiError> {
                if integration != "autentique" {
                    return Ok(None);
                }
                let guard = match field_name {
                    "api_key" => self.api_key_envelope.lock().unwrap(),
                    "api_token" => self.api_token_envelope.lock().unwrap(),
                    _ => return Ok(None),
                };
                Ok(guard.as_ref().map(clone_env))
            }
            async fn upsert_entry(
                &self,
                _i: &str,
                _f: &str,
                _e: &VaultEnvelope,
                _l: Option<&str>,
                _a: &str,
            ) -> Result<(), ApiError> {
                Ok(())
            }
            async fn delete_entry(&self, _i: &str, _f: &str, _a: &str) -> Result<bool, ApiError> {
                Ok(false)
            }
            async fn list_audit(&self, _limit: i64) -> Result<Vec<VaultAuditEntry>, ApiError> {
                Ok(vec![])
            }
            async fn append_audit(
                &self,
                _i: &str,
                field_name: &str,
                action: &str,
                _actor: &str,
                _kv: Option<i32>,
                status: &str,
            ) -> Result<(), ApiError> {
                self.audits
                    .lock()
                    .unwrap()
                    .push(format!("{field_name}:{action}:{status}"));
                Ok(())
            }
        }

        const SYN_VAULT_KEY: &str = "syn-autentique-vault-key-0001";
        const SYN_VAULT_LEGACY_TOKEN: &str = "syn-autentique-vault-legacy-token-0003";
        const SYN_ENV_KEY: &str = "syn-autentique-env-reserve-0002";

        let mut kek = [0x51u8; 32];
        let kek_hex = hex::encode(kek);
        let mut plaintext = SYN_VAULT_KEY.as_bytes().to_vec();
        let api_key_envelope =
            seal_envelope(&mut kek, 1, "autentique", "api_key", &mut plaintext).expect("seal");
        let mut legacy_plaintext = SYN_VAULT_LEGACY_TOKEN.as_bytes().to_vec();
        let api_token_envelope = seal_envelope(
            &mut kek,
            1,
            "autentique",
            "api_token",
            &mut legacy_plaintext,
        )
        .expect("seal legacy");

        std::env::set_var("VAULT_ACTIVE_KEY_VERSION", "1");
        std::env::set_var("VAULT_KEK_V1", &kek_hex);

        // (a) api_key takes precedence over BOTH legacy api_token and env reserve.
        let vault_both = Arc::new(SyntheticAutentiqueVault {
            api_key_envelope: Mutex::new(Some(clone_env(&api_key_envelope))),
            api_token_envelope: Mutex::new(Some(clone_env(&api_token_envelope))),
            audits: Mutex::new(vec![]),
        });
        let adapter_precedence = AutentiqueAdapter::from_config(&PublicBookingConfig {
            autentique_enabled: false,
            autentique_api_key: Some(SYN_ENV_KEY.to_string()),
            ..Default::default()
        })
        .expect("adapter")
        .with_vault_store(vault_both);
        assert!(adapter_precedence
            .has_api_key_configured()
            .await
            .expect("vault key presence check should succeed"));
        assert_eq!(
            adapter_precedence
                .resolve_api_key()
                .await
                .expect("api_key must win over api_token and env"),
            SYN_VAULT_KEY
        );
        let dbg = format!("{adapter_precedence:?}");
        assert!(dbg.contains("[REDACTED]"));
        assert!(!dbg.contains(SYN_VAULT_KEY));
        assert!(!dbg.contains(SYN_VAULT_LEGACY_TOKEN));
        assert!(!dbg.contains(SYN_ENV_KEY));

        // (b) api_token legacy alias fallback ONLY when api_key is absent (still beats env reserve).
        let vault_legacy_only = Arc::new(SyntheticAutentiqueVault {
            api_key_envelope: Mutex::new(None),
            api_token_envelope: Mutex::new(Some(clone_env(&api_token_envelope))),
            audits: Mutex::new(vec![]),
        });
        let adapter_legacy = AutentiqueAdapter::from_config(&PublicBookingConfig {
            autentique_enabled: false,
            autentique_api_key: Some(SYN_ENV_KEY.to_string()),
            ..Default::default()
        })
        .expect("adapter")
        .with_vault_store(vault_legacy_only);
        assert!(adapter_legacy
            .has_api_key_configured()
            .await
            .expect("legacy vault token presence check should succeed"));
        assert_eq!(
            adapter_legacy
                .resolve_api_key()
                .await
                .expect("api_token should be used when api_key is absent"),
            SYN_VAULT_LEGACY_TOKEN
        );

        // (c) Both api_key and api_token absent from vault, no env reserve -> missing error.
        let empty_vault = Arc::new(SyntheticAutentiqueVault {
            api_key_envelope: Mutex::new(None),
            api_token_envelope: Mutex::new(None),
            audits: Mutex::new(vec![]),
        });
        let adapter_missing = AutentiqueAdapter::from_config(&PublicBookingConfig::default())
            .expect("adapter")
            .with_vault_store(empty_vault.clone());
        assert!(!adapter_missing
            .has_api_key_configured()
            .await
            .expect("missing key presence check should succeed"));
        let missing_err = adapter_missing
            .resolve_api_key()
            .await
            .expect_err("missing key must error");
        assert!(matches!(missing_err, ProviderError::Misconfigured(_)));

        // (d) Env fallback works ONLY when both vault entries are absent.
        let adapter_fallback = AutentiqueAdapter::from_config(&PublicBookingConfig {
            autentique_api_key: Some(SYN_ENV_KEY.to_string()),
            ..Default::default()
        })
        .expect("adapter")
        .with_vault_store(empty_vault);
        assert!(adapter_fallback
            .has_api_key_configured()
            .await
            .expect("fallback key presence check should succeed"));
        assert_eq!(
            adapter_fallback
                .resolve_api_key()
                .await
                .expect("fallback key resolution should succeed"),
            SYN_ENV_KEY
        );

        // (e) Corrupt api_key fails closed: NO fallback to valid api_token or env reserve, no secret leak.
        let mut wrong_kek = [0xAAu8; 32];
        let mut corrupt_api_key_plain = SYN_VAULT_KEY.as_bytes().to_vec();
        let corrupt_api_key_env = seal_envelope(
            &mut wrong_kek,
            1,
            "autentique",
            "api_key",
            &mut corrupt_api_key_plain,
        )
        .expect("seal corrupt api_key");
        let corrupt_api_key_vault = Arc::new(SyntheticAutentiqueVault {
            api_key_envelope: Mutex::new(Some(corrupt_api_key_env)),
            api_token_envelope: Mutex::new(Some(clone_env(&api_token_envelope))),
            audits: Mutex::new(vec![]),
        });
        let adapter_corrupt_primary = AutentiqueAdapter::from_config(&PublicBookingConfig {
            autentique_api_key: Some(SYN_ENV_KEY.to_string()),
            ..Default::default()
        })
        .expect("adapter")
        .with_vault_store(corrupt_api_key_vault.clone());
        let err = adapter_corrupt_primary
            .resolve_api_key()
            .await
            .expect_err("corrupt api_key must fail closed without falling back to api_token");
        assert!(matches!(err, ProviderError::Misconfigured(_)));
        let err_msg = err.to_string();
        assert!(!err_msg.contains(SYN_VAULT_KEY));
        assert!(!err_msg.contains(SYN_VAULT_LEGACY_TOKEN));
        assert!(!err_msg.contains(SYN_ENV_KEY));
        assert_eq!(
            corrupt_api_key_vault.audits.lock().unwrap().as_slice(),
            &["api_key:decrypt_failed:DECRYPT_ERROR".to_string()]
        );

        // (f) Absent api_key + corrupt api_token fails closed: NO fallback to env reserve, no secret leak.
        let mut corrupt_legacy_plain = SYN_VAULT_LEGACY_TOKEN.as_bytes().to_vec();
        let corrupt_legacy_env = seal_envelope(
            &mut wrong_kek,
            1,
            "autentique",
            "api_token",
            &mut corrupt_legacy_plain,
        )
        .expect("seal corrupt api_token");
        let corrupt_legacy_vault = Arc::new(SyntheticAutentiqueVault {
            api_key_envelope: Mutex::new(None),
            api_token_envelope: Mutex::new(Some(corrupt_legacy_env)),
            audits: Mutex::new(vec![]),
        });
        let adapter_corrupt_legacy = AutentiqueAdapter::from_config(&PublicBookingConfig {
            autentique_api_key: Some(SYN_ENV_KEY.to_string()),
            ..Default::default()
        })
        .expect("adapter")
        .with_vault_store(corrupt_legacy_vault.clone());
        let err = adapter_corrupt_legacy
            .resolve_api_key()
            .await
            .expect_err("corrupt api_token must fail closed without falling back to env");
        assert!(matches!(err, ProviderError::Misconfigured(_)));
        let err_msg = err.to_string();
        assert!(!err_msg.contains(SYN_VAULT_LEGACY_TOKEN));
        assert!(!err_msg.contains(SYN_ENV_KEY));
        assert_eq!(
            corrupt_legacy_vault.audits.lock().unwrap().as_slice(),
            &["api_token:decrypt_failed:DECRYPT_ERROR".to_string()]
        );

        std::env::remove_var("VAULT_ACTIVE_KEY_VERSION");
        std::env::remove_var("VAULT_KEK_V1");
    }
}
