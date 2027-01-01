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

use crate::autentique::document_author_id;
use crate::public_booking::models::{ContractStatus, PublicBookingConfig};
use crate::public_booking::providers::{
    verify_hmac_sha256_constant_time, ContractCheckOutput, ContractCheckStatus,
    ContractCreationOutput, ContractCreationRequest, ParsedSignatureWebhook, ProviderError,
    SignatureLinkFallbackError, SignatureProvider, SignerRole,
};
use crate::public_booking::redaction::{BookingLogger, StderrBookingLogSink};
use crate::vault::routes::resolve_autentique_api_key_vault_first;
use crate::vault::VaultStore;

// Autentique v2 webhook HMAC-SHA256 header: raw hex digest, no `sha256=` prefix.
pub const AUTENTIQUE_SIGNATURE_HEADERS: &[&str] = &["x-autentique-signature"];

const CREATE_LINK_TO_SIGNATURE_MUTATION: &str = "mutation CreateLinkToSignatureMutation($public_id: UUID!) { createLinkToSignature(public_id: $public_id) { short_link } }";

pub struct AutentiqueAdapter {
    enabled: bool,
    sandbox: bool,
    api_url: String,
    api_key: Option<String>,
    webhook_secret: Option<String>,
    vault_store: Option<Arc<dyn VaultStore>>,
    logger: BookingLogger,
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
        let logger = BookingLogger::new(Arc::new(StderrBookingLogSink), cfg.configured_secrets());
        Ok(Self {
            enabled: cfg.autentique_enabled,
            sandbox: cfg.autentique_sandbox,
            api_url: cfg.autentique_api_url.clone(),
            api_key: cfg.autentique_api_key.clone(),
            webhook_secret: cfg.autentique_webhook_secret.clone(),
            vault_store: None,
            logger,
            client,
        })
    }

    /// Attaches a custom redacted `BookingLogger` (e.g. `CapturedBookingLogSink` in tests).
    pub fn with_logger(mut self, logger: BookingLogger) -> Self {
        self.logger = logger;
        self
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

    /// Calls Autentique v2 GraphQL mutation `createLinkToSignature(public_id)` to
    /// generate a fresh signer link for the eligible pending client signer (including
    /// when `signatures[].link.short_link` is already present, since sandbox direct
    /// links can return `Not found`). Validates `public_id` strictly and never leaks
    /// credentials or raw upstream payloads in errors.
    pub async fn create_signature_link(
        &self,
        public_id: &str,
    ) -> Result<Option<String>, ProviderError> {
        if !self.enabled {
            return Err(ProviderError::Disabled(
                "AUTENTIQUE_ENABLED is false".to_string(),
            ));
        }
        let validated_id = validate_signature_public_id(public_id)?;
        let api_key = self.resolve_api_key().await?;
        self.create_signature_link_with_key(&api_key, &validated_id)
            .await
            .map_err(fallback_error_to_provider_error)
    }

    async fn create_signature_link_with_key(
        &self,
        api_key: &str,
        public_id: &str,
    ) -> Result<Option<String>, SignatureLinkFallbackError> {
        let validated_id = validate_signature_public_id(public_id).map_err(|err| match err {
            ProviderError::Upstream(msg) if msg == "missing signature public_id" => {
                SignatureLinkFallbackError::MissingPublicId
            }
            _ => SignatureLinkFallbackError::InvalidPublicId,
        })?;
        let body = json!({
            "query": CREATE_LINK_TO_SIGNATURE_MUTATION,
            "variables": { "public_id": validated_id }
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
                    SignatureLinkFallbackError::Timeout
                } else {
                    SignatureLinkFallbackError::HttpRequestFailed
                }
            })?;

        let status = response.status();
        if !status.is_success() {
            return Err(SignatureLinkFallbackError::HttpStatus(status.as_u16()));
        }

        let payload: Value = response
            .json()
            .await
            .map_err(|_| SignatureLinkFallbackError::NonJsonResponse)?;
        parse_create_link_to_signature(&payload)
            .map_err(|_| SignatureLinkFallbackError::GraphQlErrors)
    }

    /// Requests a fresh signer link via `createLinkToSignature(public_id)` for the
    /// eligible pending client signer after `createDocument` or `document(id)`, even
    /// when `signatures[].link.short_link` is already present. Never swallows errors
    /// silently: emits a sanitized structured diagnostic log (`operation`, `outcome`,
    /// `error_category`, optional `http_status`) and returns the typed error so
    /// callers can preserve any existing valid link and surface telemetry without
    /// dropping an already-created pending contract.
    async fn resolve_missing_signature_url(
        &self,
        api_key: &str,
        operation: &'static str,
        signatures: Option<&[Value]>,
        client_email_hint: Option<&str>,
        author_user_id: Option<&str>,
    ) -> Result<String, SignatureLinkFallbackError> {
        let Some(signatures) = signatures else {
            let err = SignatureLinkFallbackError::MissingPublicId;
            self.log_signature_link_fallback_error(operation, err);
            return Err(err);
        };
        let public_id =
            match extract_pending_signer_public_id(signatures, client_email_hint, author_user_id) {
                Ok(Some(id)) => id,
                Ok(None) => {
                    let err = SignatureLinkFallbackError::MissingPublicId;
                    self.log_signature_link_fallback_error(operation, err);
                    return Err(err);
                }
                Err(_) => {
                    let err = SignatureLinkFallbackError::InvalidPublicId;
                    self.log_signature_link_fallback_error(operation, err);
                    return Err(err);
                }
            };
        match self
            .create_signature_link_with_key(api_key, &public_id)
            .await
        {
            Ok(Some(url)) => {
                self.logger.info(
                    "autentique_signature_link_fallback",
                    None,
                    &format!("operation={operation} outcome=ok"),
                );
                Ok(url)
            }
            Ok(None) => {
                let err = SignatureLinkFallbackError::MissingOrInvalidUrl;
                self.log_signature_link_fallback_error(operation, err);
                Err(err)
            }
            Err(err) => {
                self.log_signature_link_fallback_error(operation, err);
                Err(err)
            }
        }
    }

    fn log_signature_link_fallback_error(
        &self,
        operation: &'static str,
        err: SignatureLinkFallbackError,
    ) {
        self.logger.warn(
            "autentique_signature_link_fallback",
            None,
            &format!(
                "operation={operation} outcome=error {}",
                err.sanitized_detail()
            ),
        );
    }
}

fn fallback_error_to_provider_error(err: SignatureLinkFallbackError) -> ProviderError {
    let msg = match err {
        SignatureLinkFallbackError::MissingPublicId => "missing signature public_id".to_string(),
        SignatureLinkFallbackError::InvalidPublicId => "invalid signature public_id".to_string(),
        SignatureLinkFallbackError::Timeout => {
            "Autentique createLinkToSignature timed out".to_string()
        }
        SignatureLinkFallbackError::HttpRequestFailed => {
            "Autentique createLinkToSignature HTTP request failed".to_string()
        }
        SignatureLinkFallbackError::HttpStatus(code) => {
            format!("Autentique createLinkToSignature returned HTTP {code}")
        }
        SignatureLinkFallbackError::NonJsonResponse => {
            "Autentique createLinkToSignature returned non-JSON response".to_string()
        }
        SignatureLinkFallbackError::GraphQlErrors => {
            "Autentique GraphQL createLinkToSignature returned errors".to_string()
        }
        SignatureLinkFallbackError::MissingOrInvalidUrl => {
            "Autentique createLinkToSignature returned missing or invalid short_link".to_string()
        }
    };
    ProviderError::Upstream(msg)
}

fn validate_signature_public_id(raw: &str) -> Result<String, ProviderError> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(ProviderError::Upstream(
            "missing signature public_id".to_string(),
        ));
    }
    uuid::Uuid::parse_str(trimmed)
        .map(|_| trimmed.to_string())
        .map_err(|_| ProviderError::Upstream("invalid signature public_id".to_string()))
}

fn validate_signature_url(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    let after_scheme = trimmed
        .strip_prefix("https://")
        .or_else(|| trimmed.strip_prefix("http://"))?;
    let authority = after_scheme
        .split(['/', '\\', '?', '#'])
        .next()
        .unwrap_or_default();
    if authority.trim().is_empty() || authority.starts_with(':') {
        return None;
    }
    let parsed = reqwest::Url::parse(trimmed).ok()?;
    let scheme = parsed.scheme();
    if scheme != "https" && scheme != "http" {
        return None;
    }
    let host = parsed.host_str()?;
    if host.trim().is_empty() {
        return None;
    }
    Some(trimmed.to_string())
}

fn normalize_email_for_match(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        None
    } else {
        Some(trimmed.to_ascii_lowercase())
    }
}

fn pending_client_signer_priority(
    sig: &Value,
    normalized_client_email: Option<&str>,
    author_user_id: Option<&str>,
) -> Option<u8> {
    let (signed_at, rejected_at) = crate::autentique::signature_timestamps(sig);
    if signed_at.is_some() || rejected_at.is_some() {
        return None;
    }

    if crate::autentique::is_author_or_sender_signature(sig, author_user_id) {
        return None;
    }

    let action_name = crate::autentique::signature_action_name(sig);

    let email_matches = normalized_client_email.is_some_and(|expected| {
        sig.get("email")
            .and_then(Value::as_str)
            .and_then(normalize_email_for_match)
            .is_some_and(|actual| actual == expected)
    });

    let is_sign_action = action_name.as_deref() == Some("SIGN");
    let has_other_action = action_name.is_some() && !is_sign_action;

    let priority = match (email_matches, is_sign_action, has_other_action) {
        (true, true, _) => 0,
        (true, false, true) => 1,
        (true, false, false) => 2,
        (false, true, _) => 3,
        (false, false, true) => 4,
        (false, false, false) => 5,
    };
    Some(priority)
}

fn ranked_pending_client_signers<'a>(
    signatures: &'a [Value],
    client_email_hint: Option<&str>,
    author_user_id: Option<&str>,
) -> Vec<(u8, &'a Value)> {
    let normalized_client_email = client_email_hint.and_then(normalize_email_for_match);
    let mut candidates: Vec<(u8, &'a Value)> = signatures
        .iter()
        .filter_map(|sig| {
            pending_client_signer_priority(sig, normalized_client_email.as_deref(), author_user_id)
                .map(|prio| (prio, sig))
        })
        .collect();
    candidates.sort_by_key(|(prio, _)| *prio);
    // When at least one eligible candidate matches the client email hint, never
    // fall through to non-matching candidates (e.g. a studio/author signer).
    if candidates.iter().any(|(prio, _)| *prio <= 2) {
        candidates.retain(|(prio, _)| *prio <= 2);
    }
    candidates
}

fn extract_signature_url_from_signatures(
    signatures: &[Value],
    client_email_hint: Option<&str>,
    author_user_id: Option<&str>,
) -> Option<String> {
    ranked_pending_client_signers(signatures, client_email_hint, author_user_id)
        .into_iter()
        .find_map(|(_, sig)| {
            sig.pointer("/link/short_link")
                .and_then(Value::as_str)
                .and_then(validate_signature_url)
        })
}

fn extract_pending_signer_public_id(
    signatures: &[Value],
    client_email_hint: Option<&str>,
    author_user_id: Option<&str>,
) -> Result<Option<String>, ProviderError> {
    let mut saw_invalid = false;
    for (_, sig) in ranked_pending_client_signers(signatures, client_email_hint, author_user_id) {
        let Some(raw_id) = sig.get("public_id").and_then(Value::as_str) else {
            continue;
        };
        match validate_signature_public_id(raw_id) {
            Ok(valid) => return Ok(Some(valid)),
            Err(_) => saw_invalid = true,
        }
    }
    if saw_invalid {
        Err(ProviderError::Upstream(
            "invalid signature public_id".to_string(),
        ))
    } else {
        Ok(None)
    }
}

fn parse_create_link_to_signature(payload: &Value) -> Result<Option<String>, ProviderError> {
    if payload.get("errors").is_some() {
        return Err(ProviderError::Upstream(
            "Autentique GraphQL createLinkToSignature returned errors".to_string(),
        ));
    }
    Ok(payload
        .pointer("/data/createLinkToSignature/short_link")
        .and_then(Value::as_str)
        .and_then(validate_signature_url))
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

        let query = "mutation CreateDocumentMutation($document: DocumentInput!, $signers: [SignerInput!]!, $file: Upload!, $sandbox: Boolean) { createDocument(sandbox: $sandbox, document: $document, signers: $signers, file: $file) { id name author { id } signatures { public_id name email action { name } user { id } link { short_link } signed { created_at } rejected { created_at } } } }";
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

        let client_email_hint = req
            .signers
            .iter()
            .find(|s| s.role == SignerRole::Client)
            .and_then(|s| s.email.as_deref())
            .or_else(|| req.signers.iter().find_map(|s| s.email.as_deref()));

        let author_user_id = document_author_id(doc);
        let signatures = doc.get("signatures").and_then(Value::as_array);
        let existing_link = signatures.and_then(|arr| {
            extract_signature_url_from_signatures(arr, client_email_hint, author_user_id)
        });
        let (signature_url, signature_link_error) = match self
            .resolve_missing_signature_url(
                &api_key,
                "create_contract",
                signatures.map(Vec::as_slice),
                client_email_hint,
                author_user_id,
            )
            .await
        {
            Ok(url) => (Some(url), None),
            Err(err) => (existing_link, Some(err)),
        };

        Ok(ContractCreationOutput {
            document_id,
            signature_url,
            signature_link_error,
        })
    }

    async fn check_contract_status(
        &self,
        document_id: &str,
    ) -> Result<ContractCheckOutput, ProviderError> {
        self.check_contract_status_with_hint(document_id, None)
            .await
    }

    async fn check_contract_status_with_hint(
        &self,
        document_id: &str,
        client_email_hint: Option<&str>,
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
            "query": "query DocumentQuery($id: UUID!) { document(id: $id) { id author { id } signatures { public_id name email action { name } user { id } link { short_link } signed { created_at } rejected { created_at } } } }",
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

        let mut output = parse_autentique_contract_check(&payload)?;
        if output.status == ContractCheckStatus::Pending {
            let author_user_id = payload
                .pointer("/data/document")
                .and_then(document_author_id);
            let signatures = payload
                .pointer("/data/document/signatures")
                .and_then(Value::as_array)
                .map(Vec::as_slice);
            let existing_link = signatures.and_then(|arr| {
                extract_signature_url_from_signatures(arr, client_email_hint, author_user_id)
            });
            match self
                .resolve_missing_signature_url(
                    &api_key,
                    "check_contract_status",
                    signatures,
                    client_email_hint,
                    author_user_id,
                )
                .await
            {
                Ok(url) => {
                    output.signature_url = Some(url);
                    output.signature_link_error = None;
                }
                Err(err) => {
                    output.signature_url = existing_link;
                    output.signature_link_error = Some(err);
                }
            }
        }
        Ok(output)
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
/// `crate::autentique::parse_fully_signed`: excludes author/sender entries from
/// required signer counts, tolerates absent `author`, preserves rejection blocking
/// across all entries, and fails closed (`Inconclusive`) when zero required
/// signers remain with no rejection.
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
            signature_url: None,
            signature_link_error: None,
        });
    };

    let author_user_id = payload
        .pointer("/data/document")
        .and_then(document_author_id);

    let mut signer_count = 0usize;
    let mut signed_count = 0usize;
    let mut rejected_count = 0usize;
    for sig in signatures {
        let (signed_at, rejected_at) = crate::autentique::signature_timestamps(sig);
        if rejected_at.is_some() {
            rejected_count += 1;
        }
        if crate::autentique::is_author_or_sender_signature(sig, author_user_id) {
            continue;
        }
        signer_count += 1;
        if signed_at.is_some() {
            signed_count += 1;
        }
    }

    let status = if rejected_count > 0 {
        ContractCheckStatus::Refused
    } else if signer_count == 0 {
        ContractCheckStatus::Inconclusive
    } else if signed_count == signer_count {
        ContractCheckStatus::FullySigned
    } else {
        ContractCheckStatus::Pending
    };

    let signature_url = if status == ContractCheckStatus::Pending {
        extract_signature_url_from_signatures(signatures, None, author_user_id)
    } else {
        None
    };

    Ok(ContractCheckOutput {
        status,
        signer_count,
        signed_count,
        rejected_count,
        signature_url,
        signature_link_error: None,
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
        use std::sync::Mutex;

        use crate::error::ApiError;
        use crate::vault::models::{VaultAuditEntry, VaultStatusEntry};
        use crate::vault::security::{
            seal_envelope, vault_env_test_lock, VaultEnvGuard, VaultEnvelope,
        };

        let _lock = vault_env_test_lock().lock().await;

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
        let mut legacy_kek = [0x51u8; 32];
        let mut legacy_plaintext = SYN_VAULT_LEGACY_TOKEN.as_bytes().to_vec();
        let api_token_envelope = seal_envelope(
            &mut legacy_kek,
            1,
            "autentique",
            "api_token",
            &mut legacy_plaintext,
        )
        .expect("seal legacy");

        let _env = VaultEnvGuard::set("1", &kek_hex);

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
        let mut wrong_legacy_kek = [0xAAu8; 32];
        let mut corrupt_legacy_plain = SYN_VAULT_LEGACY_TOKEN.as_bytes().to_vec();
        let corrupt_legacy_env = seal_envelope(
            &mut wrong_legacy_kek,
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
    }

    fn sample_contract_request() -> ContractCreationRequest {
        use crate::public_booking::models::{ImageUseConsent, PackageCode};
        use crate::public_booking::providers::ContractSigner;
        use chrono::Utc;
        use uuid::Uuid;

        let now = Utc::now();
        ContractCreationRequest {
            booking_id: Uuid::new_v4(),
            order_nsu: "TEN-SYN-001".to_string(),
            package_code: PackageCode::Essencial,
            treated_photos: 15,
            catalog_pix_cents: 50_000,
            catalog_card_cents: 55_000,
            expected_deposit_cents: 27_500,
            extra_photo_cents: 2_500,
            service_kind: "ensaio_externo".to_string(),
            slot_city: "Natal".to_string(),
            slot_start_at: now,
            slot_end_at: now + chrono::Duration::hours(1),
            hold_expires_at: now + chrono::Duration::hours(24),
            is_minor: false,
            image_use_consent: ImageUseConsent::No,
            image_use_consent_at: now,
            signers: vec![ContractSigner {
                role: SignerRole::Client,
                name: "Cliente Sintetico".to_string(),
                cpf: "00000000000".to_string(),
                email: Some("cliente-sintetico@example.invalid".to_string()),
                phone: None,
                relationship: None,
            }],
        }
    }

    async fn spawn_mock_graphql<F, Fut>(handler: F) -> String
    where
        F: Fn(String) -> Fut + Clone + Send + Sync + 'static,
        Fut: std::future::Future<Output = (axum::http::StatusCode, Value)> + Send,
    {
        use axum::{routing::post, Json, Router};

        let app = Router::new().route(
            "/v2/graphql",
            post(move |body: String| {
                let handler = handler.clone();
                async move {
                    let (status, json) = handler(body).await;
                    (status, Json(json))
                }
            }),
        );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind loopback");
        let addr = listener.local_addr().expect("local_addr");
        tokio::spawn(async move {
            axum::serve(listener, app).await.expect("serve mock");
        });
        format!("http://{addr}/v2/graphql")
    }

    #[tokio::test]
    async fn create_contract_falls_back_to_create_link_to_signature_when_short_link_is_null() {
        use std::sync::Mutex;

        const SYN_KEY: &str = "syn-autentique-api-key-create-fallback-9999";
        let sig_public_id = "11111111-2222-4333-8444-555555555555";
        let doc_id = "aaaaaaaa-bbbb-4ccc-8ddd-eeeeeeeeeeee";
        let expected_link = "https://assina.ae/SYNTHETIC_FALLBACK_01";
        let seen_ops: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
        let seen_ops_srv = seen_ops.clone();

        let url = spawn_mock_graphql(move |body| {
            let seen_ops = seen_ops_srv.clone();
            async move {
                if body.contains("CreateDocumentMutation") {
                    seen_ops.lock().unwrap().push("createDocument".to_string());
                    assert!(
                        body.contains("\"sandbox\":true"),
                        "sandbox must default to true"
                    );
                    (
                        axum::http::StatusCode::OK,
                        json!({
                            "data": {
                                "createDocument": {
                                    "id": doc_id,
                                    "name": "Contrato Sintetico",
                                    "signatures": [
                                        { "public_id": sig_public_id, "name": "Cliente", "action": { "name": "SIGN" }, "link": null }
                                    ]
                                }
                            }
                        }),
                    )
                } else if body.contains("CreateLinkToSignatureMutation") {
                    seen_ops
                        .lock()
                        .unwrap()
                        .push("createLinkToSignature".to_string());
                    assert!(body.contains(sig_public_id));
                    (
                        axum::http::StatusCode::OK,
                        json!({
                            "data": {
                                "createLinkToSignature": {
                                    "short_link": expected_link
                                }
                            }
                        }),
                    )
                } else {
                    (
                        axum::http::StatusCode::BAD_REQUEST,
                        json!({ "errors": [{ "message": "unexpected operation" }] }),
                    )
                }
            }
        })
        .await;

        let cfg = PublicBookingConfig {
            autentique_enabled: true,
            autentique_api_url: url,
            autentique_api_key: Some(SYN_KEY.to_string()),
            ..Default::default()
        };
        assert!(cfg.autentique_sandbox, "sandbox must fail-safe to true");
        let adapter = AutentiqueAdapter::from_config(&cfg).expect("adapter");
        let out = adapter
            .create_contract(sample_contract_request())
            .await
            .expect("create_contract should succeed with fallback link");
        assert_eq!(out.document_id, doc_id);
        assert_eq!(out.signature_url.as_deref(), Some(expected_link));
        assert_eq!(
            seen_ops.lock().unwrap().as_slice(),
            &["createDocument", "createLinkToSignature"]
        );
    }

    #[tokio::test]
    async fn create_contract_requests_fresh_link_even_when_short_link_already_present() {
        use std::sync::atomic::{AtomicUsize, Ordering};

        const SYN_KEY: &str = "syn-autentique-api-key-direct-link-8888";
        let sig_public_id = "11111111-2222-4333-8444-555555555555";
        let doc_id = "aaaaaaaa-bbbb-4ccc-8ddd-000000000001";
        let stale_direct_link = "https://assina.ae/STALE_DIRECT_01";
        let fresh_link = "https://assina.ae/FRESH_CREATED_01";
        let link_calls = Arc::new(AtomicUsize::new(0));
        let link_calls_srv = link_calls.clone();

        let url = spawn_mock_graphql(move |body| {
            let link_calls = link_calls_srv.clone();
            async move {
                if body.contains("CreateLinkToSignatureMutation") {
                    link_calls.fetch_add(1, Ordering::SeqCst);
                    assert!(body.contains(sig_public_id));
                    (
                        axum::http::StatusCode::OK,
                        json!({
                            "data": {
                                "createLinkToSignature": { "short_link": fresh_link }
                            }
                        }),
                    )
                } else {
                    (
                        axum::http::StatusCode::OK,
                        json!({
                            "data": {
                                "createDocument": {
                                    "id": doc_id,
                                    "signatures": [
                                        {
                                            "public_id": sig_public_id,
                                            "link": { "short_link": stale_direct_link }
                                        }
                                    ]
                                }
                            }
                        }),
                    )
                }
            }
        })
        .await;

        let adapter = AutentiqueAdapter::from_config(&PublicBookingConfig {
            autentique_enabled: true,
            autentique_api_url: url,
            autentique_api_key: Some(SYN_KEY.to_string()),
            ..Default::default()
        })
        .expect("adapter");
        let out = adapter
            .create_contract(sample_contract_request())
            .await
            .expect("create_contract should succeed");
        assert_eq!(out.signature_url.as_deref(), Some(fresh_link));
        assert_eq!(out.signature_link_error, None);
        assert_eq!(link_calls.load(Ordering::SeqCst), 1);
    }

    #[tokio::test]
    async fn check_status_requests_fresh_link_and_preserves_valid_existing_link_on_failure() {
        use crate::public_booking::redaction::CapturedBookingLogSink;
        use std::sync::atomic::{AtomicBool, Ordering};

        const SYN_KEY: &str = "syn-autentique-refresh-status-9999";
        const AUTHOR_USER_ID: &str = "99999999-8888-4777-8666-dddddddd0001";
        const AUTHOR_PUBLIC_ID: &str = "11111111-2222-4333-8444-dddddddd0001";
        const CLIENT_PUBLIC_ID: &str = "11111111-2222-4333-8444-dddddddd0002";
        const CLIENT_EMAIL: &str = "cliente-sintetico@example.invalid";
        const EXISTING_CLIENT_LINK: &str = "https://assina.ae/EXISTING_CLIENT_LINK";
        const FRESH_CLIENT_LINK: &str = "https://assina.ae/FRESH_CLIENT_LINK";
        const AUTHOR_LINK: &str = "https://assina.ae/AUTHOR_LINK";

        let should_fail = Arc::new(AtomicBool::new(false));
        let should_fail_srv = should_fail.clone();

        let url = spawn_mock_graphql(move |body| {
            let should_fail = should_fail_srv.clone();
            async move {
                if body.contains("DocumentQuery") {
                    (
                        axum::http::StatusCode::OK,
                        json!({
                            "data": {
                                "document": {
                                    "id": "doc-refresh-status",
                                    "author": { "id": AUTHOR_USER_ID },
                                    "signatures": [
                                        {
                                            "public_id": AUTHOR_PUBLIC_ID,
                                            "email": "autor@example.invalid",
                                            "user": { "id": AUTHOR_USER_ID },
                                            "action": { "name": "SIGN" },
                                            "link": { "short_link": AUTHOR_LINK },
                                            "signed": null,
                                            "rejected": null
                                        },
                                        {
                                            "public_id": CLIENT_PUBLIC_ID,
                                            "email": CLIENT_EMAIL,
                                            "user": null,
                                            "action": { "name": "SIGN" },
                                            "link": { "short_link": EXISTING_CLIENT_LINK },
                                            "signed": null,
                                            "rejected": null
                                        }
                                    ]
                                }
                            }
                        }),
                    )
                } else if body.contains("CreateLinkToSignatureMutation") {
                    assert!(
                        body.contains(CLIENT_PUBLIC_ID) && !body.contains(AUTHOR_PUBLIC_ID),
                        "must request fresh link for pending client signer only"
                    );
                    if should_fail.load(Ordering::SeqCst) {
                        (
                            axum::http::StatusCode::INTERNAL_SERVER_ERROR,
                            json!({ "errors": [{ "message": "temporary failure" }] }),
                        )
                    } else {
                        (
                            axum::http::StatusCode::OK,
                            json!({
                                "data": { "createLinkToSignature": { "short_link": FRESH_CLIENT_LINK } }
                            }),
                        )
                    }
                } else {
                    (
                        axum::http::StatusCode::BAD_REQUEST,
                        json!({ "errors": [{ "message": "unexpected" }] }),
                    )
                }
            }
        })
        .await;

        let sink = Arc::new(CapturedBookingLogSink::new());
        let adapter = AutentiqueAdapter::from_config(&PublicBookingConfig {
            autentique_enabled: true,
            autentique_api_url: url,
            autentique_api_key: Some(SYN_KEY.to_string()),
            ..Default::default()
        })
        .expect("adapter")
        .with_logger(BookingLogger::new(sink.clone(), vec![SYN_KEY.to_string()]));

        // 1. Success: replaces stale short_link with fresh link from createLinkToSignature
        let refreshed = adapter
            .check_contract_status_with_hint("doc-refresh-status", Some(CLIENT_EMAIL))
            .await
            .expect("refresh should succeed");
        assert_eq!(refreshed.status, ContractCheckStatus::Pending);
        assert_eq!(refreshed.signature_url.as_deref(), Some(FRESH_CLIENT_LINK));
        assert_eq!(refreshed.signature_link_error, None);

        // 2. Fallback failure: preserves existing valid client link and surfaces error
        should_fail.store(true, Ordering::SeqCst);
        let preserved = adapter
            .check_contract_status_with_hint("doc-refresh-status", Some(CLIENT_EMAIL))
            .await
            .expect("fallback failure should stay Pending");
        assert_eq!(preserved.status, ContractCheckStatus::Pending);
        assert_eq!(
            preserved.signature_url.as_deref(),
            Some(EXISTING_CLIENT_LINK)
        );
        assert_eq!(
            preserved.signature_link_error,
            Some(SignatureLinkFallbackError::HttpStatus(500))
        );

        let logs = sink.joined();
        assert!(logs.contains("operation=check_contract_status outcome=ok"));
        assert!(logs.contains(
            "operation=check_contract_status outcome=error error_category=http_status_error http_status=500"
        ));
        assert!(!logs.contains(AUTHOR_USER_ID));
        assert!(!logs.contains(AUTHOR_PUBLIC_ID));
        assert!(!logs.contains(CLIENT_PUBLIC_ID));
        assert!(!logs.contains(CLIENT_EMAIL));
        assert!(!logs.contains(EXISTING_CLIENT_LINK));
        assert!(!logs.contains(FRESH_CLIENT_LINK));
        assert!(!logs.contains(AUTHOR_LINK));
        assert!(!logs.contains(SYN_KEY));
    }

    #[test]
    fn validate_signature_url_requires_http_or_https_and_non_empty_host() {
        assert_eq!(
            validate_signature_url("https://assina.ae/abc"),
            Some("https://assina.ae/abc".to_string())
        );
        assert_eq!(
            validate_signature_url("http://localhost:8080/sign/1"),
            Some("http://localhost:8080/sign/1".to_string())
        );
        assert_eq!(
            validate_signature_url("  https://assina.ae/trimmed  "),
            Some("https://assina.ae/trimmed".to_string())
        );
        for bad in [
            "",
            "   ",
            "https://",
            "http://",
            "https:///no-host",
            "http:///no-host",
            "https://\\no-host",
            "https://?query=1",
            "https://#frag",
            "https://:8080/path",
            "ftp://assina.ae/file",
            "javascript:alert(1)",
            "not-a-url",
        ] {
            assert_eq!(validate_signature_url(bad), None, "must reject {bad:?}");
        }
    }

    #[tokio::test]
    async fn check_contract_status_backfills_missing_link_for_unsigned_signer() {
        const SYN_KEY: &str = "syn-autentique-api-key-status-backfill-7777";
        let signed_public_id = "11111111-2222-4333-8444-000000000001";
        let unsigned_public_id = "11111111-2222-4333-8444-000000000002";
        let expected_link = "https://assina.ae/UNSIGNED_SIGNER_LINK";

        let url = spawn_mock_graphql(move |body| async move {
            if body.contains("DocumentQuery") {
                (
                    axum::http::StatusCode::OK,
                    json!({
                        "data": {
                            "document": {
                                "id": "doc-1",
                                "signatures": [
                                    { "public_id": signed_public_id, "link": null, "signed": { "created_at": "2027-01-01T10:00:00Z" }, "rejected": null },
                                    { "public_id": unsigned_public_id, "link": null, "signed": null, "rejected": null }
                                ]
                            }
                        }
                    }),
                )
            } else if body.contains("CreateLinkToSignatureMutation") {
                assert!(
                    body.contains(unsigned_public_id) && !body.contains(signed_public_id),
                    "must request link for unsigned signer only"
                );
                (
                    axum::http::StatusCode::OK,
                    json!({
                        "data": {
                            "createLinkToSignature": { "short_link": expected_link }
                        }
                    }),
                )
            } else {
                (
                    axum::http::StatusCode::BAD_REQUEST,
                    json!({ "errors": [{ "message": "unexpected" }] }),
                )
            }
        })
        .await;

        let adapter = AutentiqueAdapter::from_config(&PublicBookingConfig {
            autentique_enabled: true,
            autentique_api_url: url,
            autentique_api_key: Some(SYN_KEY.to_string()),
            ..Default::default()
        })
        .expect("adapter");

        let out = adapter
            .check_contract_status("doc-1")
            .await
            .expect("status lookup should succeed");
        assert_eq!(out.status, ContractCheckStatus::Pending);
        assert_eq!(out.signer_count, 2);
        assert_eq!(out.signed_count, 1);
        assert_eq!(out.signature_url.as_deref(), Some(expected_link));
    }

    #[tokio::test]
    async fn missing_invalid_public_id_and_upstream_errors_fail_safe_without_leaking_secrets() {
        use crate::public_booking::redaction::CapturedBookingLogSink;

        const SYN_KEY: &str = "syn-autentique-secret-do-not-leak-5555";
        const BAD_PUBLIC_ID: &str = "not-a-valid-uuid";
        const VALID_PUBLIC_ID: &str = "22222222-3333-4444-8555-666666666666";
        let url = spawn_mock_graphql(move |body| async move {
            if body.contains("CreateDocumentMutation") {
                (
                    axum::http::StatusCode::OK,
                    json!({
                        "data": {
                            "createDocument": {
                                "id": "doc-invalid-pub-id",
                                "signatures": [
                                    { "public_id": BAD_PUBLIC_ID, "link": null }
                                ]
                            }
                        }
                    }),
                )
            } else if body.contains("DocumentQuery") {
                (
                    axum::http::StatusCode::OK,
                    json!({
                        "data": {
                            "document": {
                                "id": "doc-upstream-err",
                                "signatures": [
                                    { "public_id": VALID_PUBLIC_ID, "link": null, "signed": null, "rejected": null }
                                ]
                            }
                        }
                    }),
                )
            } else {
                (
                    axum::http::StatusCode::INTERNAL_SERVER_ERROR,
                    json!({ "errors": [{ "message": format!("upstream boom {SYN_KEY}") }] }),
                )
            }
        })
        .await;

        let disabled = AutentiqueAdapter::from_config(&PublicBookingConfig {
            autentique_enabled: false,
            autentique_api_url: url.clone(),
            autentique_api_key: Some(SYN_KEY.to_string()),
            ..Default::default()
        })
        .expect("disabled adapter");
        assert!(matches!(
            disabled.create_signature_link(VALID_PUBLIC_ID).await,
            Err(ProviderError::Disabled(_))
        ));

        let sink = Arc::new(CapturedBookingLogSink::new());
        let logger = BookingLogger::new(sink.clone(), vec![SYN_KEY.to_string()]);
        let adapter = AutentiqueAdapter::from_config(&PublicBookingConfig {
            autentique_enabled: true,
            autentique_api_url: url,
            autentique_api_key: Some(SYN_KEY.to_string()),
            ..Default::default()
        })
        .expect("enabled adapter")
        .with_logger(logger);

        for bad in ["", "   ", "not-a-uuid", "\") { injected }"] {
            let err = adapter
                .create_signature_link(bad)
                .await
                .expect_err("invalid public_id must fail");
            let msg = err.to_string();
            assert!(!msg.contains(SYN_KEY), "must not leak API key");
            if !bad.trim().is_empty() {
                assert!(!msg.contains(bad), "must not echo raw invalid public_id");
            }
        }

        // createDocument with invalid public_id keeps document_id and surfaces InvalidPublicId
        let created = adapter
            .create_contract(sample_contract_request())
            .await
            .expect("create_contract stays fail-safe");
        assert_eq!(created.document_id, "doc-invalid-pub-id");
        assert_eq!(created.signature_url, None);
        assert_eq!(
            created.signature_link_error,
            Some(SignatureLinkFallbackError::InvalidPublicId)
        );

        // check_contract_status when createLinkToSignature returns 500 keeps Pending and surfaces HttpStatus(500)
        let checked = adapter
            .check_contract_status("doc-upstream-err")
            .await
            .expect("status lookup stays fail-safe");
        assert_eq!(checked.status, ContractCheckStatus::Pending);
        assert_eq!(checked.signature_url, None);
        assert_eq!(
            checked.signature_link_error,
            Some(SignatureLinkFallbackError::HttpStatus(500))
        );

        // Verify sanitized structured logs: operation/outcome/category present, zero raw IDs or secrets
        let logs = sink.joined();
        assert!(logs
            .contains("operation=create_contract outcome=error error_category=invalid_public_id"));
        assert!(logs.contains("operation=check_contract_status outcome=error error_category=http_status_error http_status=500"));
        assert!(
            !logs.contains(BAD_PUBLIC_ID),
            "must not log raw invalid public_id"
        );
        assert!(
            !logs.contains(VALID_PUBLIC_ID),
            "must not log raw signer public_id"
        );
        assert!(!logs.contains(SYN_KEY), "must not log API key");
        assert!(
            !logs.contains("upstream boom"),
            "must not log raw upstream payload"
        );

        // direct create_signature_link surfaces Upstream error without leaking key
        let direct_err = adapter
            .create_signature_link(VALID_PUBLIC_ID)
            .await
            .expect_err("upstream 500 should error");
        assert!(matches!(direct_err, ProviderError::Upstream(_)));
        assert!(!direct_err.to_string().contains(SYN_KEY));

        // javascript: URLs are rejected
        assert_eq!(
            parse_create_link_to_signature(&json!({
                "data": { "createLinkToSignature": { "short_link": "javascript:alert(1)" } }
            }))
            .expect("parse"),
            None
        );
    }

    #[tokio::test]
    async fn graphql_errors_and_invalid_url_emit_sanitized_logs_without_leaking_payload() {
        use crate::public_booking::redaction::CapturedBookingLogSink;

        const SYN_KEY: &str = "syn-autentique-gql-secret-6666";
        const SIGNER_PUBLIC_ID: &str = "33333333-4444-4555-8666-777777777777";
        const LEAK_MARKER: &str = "RAW_GQL_PAYLOAD_MUST_NOT_APPEAR";
        const BAD_SHORT_LINK: &str = "javascript:alert('xss-marker')";

        // 1. GraphQL 200 OK with `errors` array
        let gql_err_url = spawn_mock_graphql(move |body| async move {
            if body.contains("DocumentQuery") {
                (
                    axum::http::StatusCode::OK,
                    json!({
                        "data": {
                            "document": {
                                "id": "doc-gql-err",
                                "signatures": [
                                    { "public_id": SIGNER_PUBLIC_ID, "link": null, "signed": null, "rejected": null }
                                ]
                            }
                        }
                    }),
                )
            } else {
                (
                    axum::http::StatusCode::OK,
                    json!({
                        "errors": [{ "message": format!("{LEAK_MARKER} {SYN_KEY}") }]
                    }),
                )
            }
        })
        .await;

        let sink = Arc::new(CapturedBookingLogSink::new());
        let adapter = AutentiqueAdapter::from_config(&PublicBookingConfig {
            autentique_enabled: true,
            autentique_api_url: gql_err_url,
            autentique_api_key: Some(SYN_KEY.to_string()),
            ..Default::default()
        })
        .expect("adapter")
        .with_logger(BookingLogger::new(sink.clone(), vec![SYN_KEY.to_string()]));

        let checked = adapter
            .check_contract_status("doc-gql-err")
            .await
            .expect("status lookup stays pending on fallback GraphQL error");
        assert_eq!(checked.status, ContractCheckStatus::Pending);
        assert_eq!(checked.signature_url, None);
        assert_eq!(
            checked.signature_link_error,
            Some(SignatureLinkFallbackError::GraphQlErrors)
        );
        let logs = sink.joined();
        assert!(logs.contains(
            "operation=check_contract_status outcome=error error_category=graphql_errors"
        ));
        assert!(!logs.contains(SIGNER_PUBLIC_ID));
        assert!(!logs.contains(LEAK_MARKER));
        assert!(!logs.contains(SYN_KEY));

        // 2. GraphQL 200 OK with invalid short_link scheme
        let bad_link_url = spawn_mock_graphql(move |body| async move {
            if body.contains("CreateDocumentMutation") {
                (
                    axum::http::StatusCode::OK,
                    json!({
                        "data": {
                            "createDocument": {
                                "id": "doc-bad-link",
                                "signatures": [
                                    { "public_id": SIGNER_PUBLIC_ID, "link": null }
                                ]
                            }
                        }
                    }),
                )
            } else {
                (
                    axum::http::StatusCode::OK,
                    json!({
                        "data": { "createLinkToSignature": { "short_link": BAD_SHORT_LINK } }
                    }),
                )
            }
        })
        .await;

        let sink2 = Arc::new(CapturedBookingLogSink::new());
        let adapter2 = AutentiqueAdapter::from_config(&PublicBookingConfig {
            autentique_enabled: true,
            autentique_api_url: bad_link_url,
            autentique_api_key: Some(SYN_KEY.to_string()),
            ..Default::default()
        })
        .expect("adapter2")
        .with_logger(BookingLogger::new(sink2.clone(), vec![SYN_KEY.to_string()]));

        let created = adapter2
            .create_contract(sample_contract_request())
            .await
            .expect("create_contract keeps document_id on invalid short_link");
        assert_eq!(created.document_id, "doc-bad-link");
        assert_eq!(created.signature_url, None);
        assert_eq!(
            created.signature_link_error,
            Some(SignatureLinkFallbackError::MissingOrInvalidUrl)
        );
        let logs2 = sink2.joined();
        assert!(logs2.contains(
            "operation=create_contract outcome=error error_category=missing_or_invalid_url"
        ));
        assert!(!logs2.contains(SIGNER_PUBLIC_ID));
        assert!(!logs2.contains(BAD_SHORT_LINK));
        assert!(!logs2.contains("xss-marker"));
        assert!(!logs2.contains(SYN_KEY));
    }

    #[test]
    fn signer_selection_excludes_author_sender_signed_rejected_and_matches_normalized_email() {
        let author_user_id = "99999999-8888-4777-8666-000000000001";
        let client_user_id = "99999999-8888-4777-8666-000000000002";
        let author_id = "11111111-2222-4333-8444-aaaaaaaa0001";
        let signed_id = "11111111-2222-4333-8444-aaaaaaaa0002";
        let rejected_id = "11111111-2222-4333-8444-aaaaaaaa0003";
        let client_id = "11111111-2222-4333-8444-aaaaaaaa0004";

        // Author (action: null) + client (action: SIGN), nullable/absent user objects handled safely
        let sigs_null_author = vec![
            json!({ "public_id": author_id, "email": "autor@example.invalid", "action": null, "user": null, "link": null, "signed": null, "rejected": null }),
            json!({ "public_id": client_id, "email": " Cliente-Sintetico@EXAMPLE.invalid ", "action": { "name": "SIGN" }, "link": null, "signed": null, "rejected": null }),
        ];
        assert_eq!(
            extract_pending_signer_public_id(
                &sigs_null_author,
                Some("cliente-sintetico@example.invalid"),
                None,
            )
            .expect("select client"),
            Some(client_id.to_string())
        );

        // Signature whose user.id matches Document.author.id MUST be excluded even when email matches
        let sigs_same_email_author = vec![
            json!({ "public_id": author_id, "email": "cliente-sintetico@example.invalid", "action": { "name": "SIGN" }, "user": { "id": author_user_id }, "link": { "short_link": "https://assina.ae/AUTHOR_LINK" } }),
            json!({ "public_id": client_id, "email": "cliente-sintetico@example.invalid", "action": { "name": "SIGN" }, "user": { "id": client_user_id }, "link": null }),
        ];
        assert_eq!(
            extract_pending_signer_public_id(
                &sigs_same_email_author,
                Some("cliente-sintetico@example.invalid"),
                Some(author_user_id),
            )
            .expect("exclude author by user.id even when email matches"),
            Some(client_id.to_string())
        );
        assert_eq!(
            extract_signature_url_from_signatures(
                &sigs_same_email_author,
                Some("cliente-sintetico@example.invalid"),
                Some(author_user_id),
            ),
            None,
            "must never return author short_link when client link is null"
        );

        // Author with invalid public_id + explicit CREATED/AUTHOR/SENDER/OWNER labels excluded
        for author_sig in [
            json!({ "public_id": "invalid-author-id", "action": { "name": "CREATED" }, "link": null }),
            json!({ "public_id": "invalid-author-id", "action": { "name": "AUTHOR" }, "link": null }),
            json!({ "public_id": "invalid-author-id", "action": { "name": "SENDER" }, "link": null }),
            json!({ "public_id": "invalid-author-id", "action": { "name": "OWNER" }, "link": null }),
            json!({ "public_id": "invalid-author-id", "role": "AUTHOR", "action": { "name": "SIGN" }, "link": null }),
            json!({ "public_id": "invalid-author-id", "role": "SENDER", "action": { "name": "SIGN" }, "link": null }),
            json!({ "public_id": "invalid-author-id", "user": { "id": author_user_id }, "action": { "name": "SIGN" }, "link": null }),
        ] {
            let sigs = vec![
                author_sig,
                json!({ "public_id": client_id, "action": { "name": "SIGN" }, "link": null }),
            ];
            assert_eq!(
                extract_pending_signer_public_id(&sigs, None, Some(author_user_id))
                    .expect("skip author"),
                Some(client_id.to_string())
            );
        }

        // Both signers have action SIGN and no user.id -> normalized client email selects client
        // and does NOT fall through to author's short_link when client link is null
        let sigs_both_sign = vec![
            json!({ "public_id": author_id, "email": "estudio@example.invalid", "action": { "name": "SIGN" }, "link": { "short_link": "https://assina.ae/AUTHOR_LINK" } }),
            json!({ "public_id": client_id, "email": "  CLIENTE-SINTETICO@EXAMPLE.INVALID ", "action": { "name": "SIGN" }, "link": null }),
        ];
        assert_eq!(
            extract_pending_signer_public_id(
                &sigs_both_sign,
                Some("cliente-sintetico@example.invalid"),
                None,
            )
            .expect("email match"),
            Some(client_id.to_string())
        );
        assert_eq!(
            extract_signature_url_from_signatures(
                &sigs_both_sign,
                Some("cliente-sintetico@example.invalid"),
                None,
            ),
            None,
            "must not fall through to non-matching signer short_link"
        );

        // Signed and rejected signers are excluded even if email matches
        let sigs_terminal = vec![
            json!({ "public_id": signed_id, "email": "cliente-sintetico@example.invalid", "action": { "name": "SIGN" }, "signed": { "created_at": "2027-01-01T10:00:00Z" }, "rejected": null }),
            json!({ "public_id": rejected_id, "email": "cliente-sintetico@example.invalid", "action": { "name": "SIGN" }, "signed": null, "rejected": { "created_at": "2027-01-01T10:05:00Z" } }),
            json!({ "public_id": author_id, "email": "autor@example.invalid", "action": null, "signed": null, "rejected": null }),
        ];
        assert_eq!(
            extract_pending_signer_public_id(
                &sigs_terminal,
                Some("cliente-sintetico@example.invalid"),
                Some(author_user_id),
            )
            .expect("no eligible signer"),
            None
        );

        // document_author_id / signature_user_id handle absent, null, and blank safely
        assert_eq!(document_author_id(&json!({})), None);
        assert_eq!(document_author_id(&json!({ "author": null })), None);
        assert_eq!(
            document_author_id(&json!({ "author": { "id": "  " } })),
            None
        );
        assert_eq!(crate::autentique::signature_user_id(&json!({})), None);
        assert_eq!(
            crate::autentique::signature_user_id(&json!({ "user": null })),
            None
        );
        assert_eq!(
            crate::autentique::signature_user_id(&json!({ "user": { "id": "  " } })),
            None
        );
    }

    #[tokio::test]
    async fn create_and_poll_with_signer_count_2_target_pending_client_without_leaking_pii() {
        use crate::public_booking::redaction::CapturedBookingLogSink;

        const SYN_KEY: &str = "syn-autentique-two-signer-secret-7777";
        const AUTHOR_USER_ID: &str = "99999999-8888-4777-8666-bbbbbbbb0001";
        const CLIENT_USER_ID: &str = "99999999-8888-4777-8666-bbbbbbbb0002";
        const AUTHOR_EMAIL: &str = "autor-sandbox@example.invalid";
        const CLIENT_EMAIL: &str = "cliente-sintetico@example.invalid";
        const AUTHOR_PUBLIC_ID: &str = "11111111-2222-4333-8444-bbbbbbbb0001";
        const CLIENT_PUBLIC_ID: &str = "11111111-2222-4333-8444-bbbbbbbb0002";
        const CLIENT_LINK: &str = "https://assina.ae/CLIENT_ONLY_LINK";
        const AUTHOR_LINK: &str = "https://assina.ae/AUTHOR_WRONG_LINK";

        let url = spawn_mock_graphql(move |body| async move {
            if body.contains("CreateDocumentMutation") {
                assert!(body.contains("author { id }"));
                assert!(body.contains("user { id }"));
                assert!(body.contains("email"));
                assert!(body.contains("signed { created_at }"));
                assert!(body.contains("rejected { created_at }"));
                (
                    axum::http::StatusCode::OK,
                    json!({
                        "data": {
                            "createDocument": {
                                "id": "doc-two-signers-create",
                                "name": "Contrato Sintetico",
                                "author": { "id": AUTHOR_USER_ID },
                                "signatures": [
                                    {
                                        "public_id": AUTHOR_PUBLIC_ID,
                                        "name": "Autor",
                                        "email": CLIENT_EMAIL,
                                        "action": { "name": "SIGN" },
                                        "user": { "id": AUTHOR_USER_ID },
                                        "link": { "short_link": AUTHOR_LINK },
                                        "signed": null,
                                        "rejected": null
                                    },
                                    {
                                        "public_id": CLIENT_PUBLIC_ID,
                                        "name": "Cliente",
                                        "email": " CLIENTE-SINTETICO@EXAMPLE.INVALID ",
                                        "action": { "name": "SIGN" },
                                        "user": { "id": CLIENT_USER_ID },
                                        "link": null,
                                        "signed": null,
                                        "rejected": null
                                    }
                                ]
                            }
                        }
                    }),
                )
            } else if body.contains("DocumentQuery") {
                assert!(body.contains("author { id }"));
                assert!(body.contains("user { id }"));
                assert!(body.contains("name email action { name }"));
                (
                    axum::http::StatusCode::OK,
                    json!({
                        "data": {
                            "document": {
                                "id": "doc-two-signers-poll",
                                "author": { "id": AUTHOR_USER_ID },
                                "signatures": [
                                    {
                                        "public_id": AUTHOR_PUBLIC_ID,
                                        "name": "Autor",
                                        "email": AUTHOR_EMAIL,
                                        "action": { "name": "SIGN" },
                                        "user": { "id": AUTHOR_USER_ID },
                                        "link": { "short_link": AUTHOR_LINK },
                                        "signed": null,
                                        "rejected": null
                                    },
                                    {
                                        "public_id": CLIENT_PUBLIC_ID,
                                        "name": "Cliente",
                                        "email": CLIENT_EMAIL,
                                        "action": { "name": "SIGN" },
                                        "user": null,
                                        "link": null,
                                        "signed": null,
                                        "rejected": null
                                    }
                                ]
                            }
                        }
                    }),
                )
            } else if body.contains("CreateLinkToSignatureMutation") {
                assert!(
                    body.contains(CLIENT_PUBLIC_ID) && !body.contains(AUTHOR_PUBLIC_ID),
                    "must target pending client signer public_id only"
                );
                (
                    axum::http::StatusCode::OK,
                    json!({
                        "data": { "createLinkToSignature": { "short_link": CLIENT_LINK } }
                    }),
                )
            } else {
                (
                    axum::http::StatusCode::BAD_REQUEST,
                    json!({ "errors": [{ "message": "unexpected operation" }] }),
                )
            }
        })
        .await;

        let sink = Arc::new(CapturedBookingLogSink::new());
        let adapter = AutentiqueAdapter::from_config(&PublicBookingConfig {
            autentique_enabled: true,
            autentique_api_url: url,
            autentique_api_key: Some(SYN_KEY.to_string()),
            ..Default::default()
        })
        .expect("adapter")
        .with_logger(BookingLogger::new(sink.clone(), vec![SYN_KEY.to_string()]));

        // 1. create_contract excludes author (user.id == author.id even with matching email)
        let created = adapter
            .create_contract(sample_contract_request())
            .await
            .expect("create_contract should resolve client link");
        assert_eq!(created.document_id, "doc-two-signers-create");
        assert_eq!(created.signature_url.as_deref(), Some(CLIENT_LINK));
        assert_eq!(created.signature_link_error, None);

        // 2. check_contract_status_with_hint ignores author's short_link and generates client link
        let checked = adapter
            .check_contract_status_with_hint("doc-two-signers-poll", Some(CLIENT_EMAIL))
            .await
            .expect("polling should resolve client link");
        assert_eq!(checked.status, ContractCheckStatus::Pending);
        assert_eq!(checked.signer_count, 1);
        assert_eq!(checked.signed_count, 0);
        assert_eq!(checked.signature_url.as_deref(), Some(CLIENT_LINK));
        assert_eq!(checked.signature_link_error, None);

        // 3. Telemetry contains zero author.id, user.id, public_id, signature_url, emails, CPFs, or tokens
        let logs = sink.joined();
        assert!(logs.contains("operation=create_contract outcome=ok"));
        assert!(logs.contains("operation=check_contract_status outcome=ok"));
        assert!(!logs.contains(AUTHOR_USER_ID));
        assert!(!logs.contains(CLIENT_USER_ID));
        assert!(!logs.contains(AUTHOR_EMAIL));
        assert!(!logs.contains(CLIENT_EMAIL));
        assert!(!logs.contains("00000000000"));
        assert!(!logs.contains(AUTHOR_PUBLIC_ID));
        assert!(!logs.contains(CLIENT_PUBLIC_ID));
        assert!(!logs.contains(CLIENT_LINK));
        assert!(!logs.contains(AUTHOR_LINK));
        assert!(!logs.contains(SYN_KEY));
    }

    #[tokio::test]
    async fn author_pending_client_signed_completes_without_link_mutation_or_pii_leaks() {
        use crate::public_booking::redaction::CapturedBookingLogSink;
        use std::sync::atomic::{AtomicUsize, Ordering};

        const SYN_KEY: &str = "syn-autentique-author-only-8888";
        const AUTHOR_USER_ID: &str = "99999999-8888-4777-8666-cccccccc0001";
        const AUTHOR_PUBLIC_ID: &str = "11111111-2222-4333-8444-cccccccc0001";
        const CLIENT_PUBLIC_ID: &str = "11111111-2222-4333-8444-cccccccc0002";
        const CLIENT_EMAIL: &str = "cliente-sintetico@example.invalid";
        let link_calls = Arc::new(AtomicUsize::new(0));
        let link_calls_srv = link_calls.clone();

        let url = spawn_mock_graphql(move |body| {
            let link_calls = link_calls_srv.clone();
            async move {
                if body.contains("CreateLinkToSignatureMutation") {
                    link_calls.fetch_add(1, Ordering::SeqCst);
                }
                (
                    axum::http::StatusCode::OK,
                    json!({
                        "data": {
                            "document": {
                                "id": "doc-author-pending-client-signed",
                                "author": { "id": AUTHOR_USER_ID },
                                "signatures": [
                                    { "public_id": AUTHOR_PUBLIC_ID, "email": CLIENT_EMAIL, "user": { "id": AUTHOR_USER_ID }, "action": { "name": "SIGN" }, "link": null, "signed": null, "rejected": null },
                                    { "public_id": CLIENT_PUBLIC_ID, "email": CLIENT_EMAIL, "user": null, "action": { "name": "SIGN" }, "link": null, "signed": { "created_at": "2027-01-01T12:00:00Z" }, "rejected": null }
                                ]
                            }
                        }
                    }),
                )
            }
        })
        .await;

        let sink = Arc::new(CapturedBookingLogSink::new());
        let adapter = AutentiqueAdapter::from_config(&PublicBookingConfig {
            autentique_enabled: true,
            autentique_api_url: url,
            autentique_api_key: Some(SYN_KEY.to_string()),
            ..Default::default()
        })
        .expect("adapter")
        .with_logger(BookingLogger::new(sink.clone(), vec![SYN_KEY.to_string()]));

        let checked = adapter
            .check_contract_status_with_hint("doc-author-pending-client-signed", Some(CLIENT_EMAIL))
            .await
            .expect("client signed with only author pending should complete");
        assert_eq!(checked.status, ContractCheckStatus::FullySigned);
        assert_eq!(checked.signer_count, 1);
        assert_eq!(checked.signed_count, 1);
        assert_eq!(checked.rejected_count, 0);
        assert_eq!(checked.signature_url, None);
        assert_eq!(checked.signature_link_error, None);
        assert_eq!(link_calls.load(Ordering::SeqCst), 0);

        let logs = sink.joined();
        assert!(!logs.contains(AUTHOR_USER_ID));
        assert!(!logs.contains(AUTHOR_PUBLIC_ID));
        assert!(!logs.contains(CLIENT_PUBLIC_ID));
        assert!(!logs.contains(CLIENT_EMAIL));
        assert!(!logs.contains(SYN_KEY));
    }

    #[test]
    fn completion_calculation_excludes_author_tolerates_absent_author_and_blocks_rejection() {
        const AUTHOR_USER_ID: &str = "99999999-8888-4777-8666-dddddddd0001";
        const AUTHOR_PUBLIC_ID: &str = "11111111-2222-4333-8444-dddddddd0001";
        const CLIENT_PUBLIC_ID: &str = "11111111-2222-4333-8444-dddddddd0002";
        const SECOND_CLIENT_ID: &str = "11111111-2222-4333-8444-dddddddd0003";

        // 1. Raw signer_count=2: author pending (user.id == author.id) + client signed => FullySigned (1/1)
        let author_pending_client_signed = json!({
            "data": {
                "document": {
                    "id": "doc-syn-complete",
                    "author": { "id": AUTHOR_USER_ID },
                    "signatures": [
                        { "public_id": AUTHOR_PUBLIC_ID, "action": { "name": "SIGN" }, "user": { "id": AUTHOR_USER_ID }, "signed": null, "rejected": null },
                        { "public_id": CLIENT_PUBLIC_ID, "action": { "name": "SIGN" }, "user": null, "signed": { "created_at": "2027-01-01T12:00:00Z" }, "rejected": null }
                    ]
                }
            }
        });
        let out = parse_autentique_contract_check(&author_pending_client_signed).expect("parse");
        assert_eq!(out.status, ContractCheckStatus::FullySigned);
        assert_eq!(out.signer_count, 1);
        assert_eq!(out.signed_count, 1);
        assert_eq!(out.rejected_count, 0);
        assert_eq!(out.signature_url, None);

        // 2. Absent author: author/sender labels and explicit action:null are excluded
        for author_sig in [
            json!({ "public_id": AUTHOR_PUBLIC_ID, "action": null, "signed": null, "rejected": null }),
            json!({ "public_id": AUTHOR_PUBLIC_ID, "action": { "name": "CREATED" }, "signed": null, "rejected": null }),
            json!({ "public_id": AUTHOR_PUBLIC_ID, "action": { "name": "AUTHOR" }, "signed": null, "rejected": null }),
            json!({ "public_id": AUTHOR_PUBLIC_ID, "action": { "name": "SENDER" }, "signed": null, "rejected": null }),
            json!({ "public_id": AUTHOR_PUBLIC_ID, "action": { "name": "OWNER" }, "signed": null, "rejected": null }),
            json!({ "public_id": AUTHOR_PUBLIC_ID, "role": "AUTHOR", "action": { "name": "SIGN" }, "signed": null, "rejected": null }),
            json!({ "public_id": AUTHOR_PUBLIC_ID, "role": "SENDER", "action": { "name": "SIGN" }, "signed": null, "rejected": null }),
        ] {
            let payload = json!({
                "data": {
                    "document": {
                        "id": "doc-syn-absent-author",
                        "signatures": [
                            author_sig,
                            { "public_id": CLIENT_PUBLIC_ID, "action": { "name": "SIGN" }, "signed": { "created_at": "2027-01-01T12:00:00Z" }, "rejected": null }
                        ]
                    }
                }
            });
            let out = parse_autentique_contract_check(&payload).expect("parse");
            assert_eq!(out.status, ContractCheckStatus::FullySigned);
            assert_eq!(out.signer_count, 1);
            assert_eq!(out.signed_count, 1);
            assert_eq!(out.rejected_count, 0);
        }

        // 3. Absent author with two required signers (one signed, one pending) stays Pending (1/2)
        let two_required = json!({
            "data": {
                "document": {
                    "id": "doc-syn-two-required",
                    "signatures": [
                        { "public_id": CLIENT_PUBLIC_ID, "action": { "name": "SIGN" }, "signed": { "created_at": "2027-01-01T12:00:00Z" }, "rejected": null },
                        { "public_id": SECOND_CLIENT_ID, "action": { "name": "SIGN" }, "signed": null, "rejected": null }
                    ]
                }
            }
        });
        let out = parse_autentique_contract_check(&two_required).expect("parse");
        assert_eq!(out.status, ContractCheckStatus::Pending);
        assert_eq!(out.signer_count, 2);
        assert_eq!(out.signed_count, 1);
        assert_eq!(out.rejected_count, 0);

        // 4. Raw signer_count=2: author pending + client rejected => Refused
        let client_rejected = json!({
            "data": {
                "document": {
                    "id": "doc-syn-client-rejected",
                    "author": { "id": AUTHOR_USER_ID },
                    "signatures": [
                        { "public_id": AUTHOR_PUBLIC_ID, "action": { "name": "SIGN" }, "user": { "id": AUTHOR_USER_ID }, "signed": null, "rejected": null },
                        { "public_id": CLIENT_PUBLIC_ID, "action": { "name": "SIGN" }, "signed": null, "rejected": { "created_at": "2027-01-01T12:05:00Z" } }
                    ]
                }
            }
        });
        let out = parse_autentique_contract_check(&client_rejected).expect("parse");
        assert_eq!(out.status, ContractCheckStatus::Refused);
        assert_eq!(out.signer_count, 1);
        assert_eq!(out.signed_count, 0);
        assert_eq!(out.rejected_count, 1);

        // 5. Rejected author STILL blocks completion even if client signed => Refused
        let author_rejected = json!({
            "data": {
                "document": {
                    "id": "doc-syn-author-rejected",
                    "author": { "id": AUTHOR_USER_ID },
                    "signatures": [
                        { "public_id": AUTHOR_PUBLIC_ID, "action": { "name": "SIGN" }, "user": { "id": AUTHOR_USER_ID }, "signed": null, "rejected": { "created_at": "2027-01-01T12:05:00Z" } },
                        { "public_id": CLIENT_PUBLIC_ID, "action": { "name": "SIGN" }, "signed": { "created_at": "2027-01-01T12:00:00Z" }, "rejected": null }
                    ]
                }
            }
        });
        let out = parse_autentique_contract_check(&author_rejected).expect("parse");
        assert_eq!(out.status, ContractCheckStatus::Refused);
        assert_eq!(out.signer_count, 1);
        assert_eq!(out.signed_count, 1);
        assert_eq!(out.rejected_count, 1);

        // 6. Author-only (zero required signers): pending => Inconclusive, rejected => Refused
        let author_only_pending = json!({
            "data": {
                "document": {
                    "id": "doc-syn-author-only",
                    "author": { "id": AUTHOR_USER_ID },
                    "signatures": [
                        { "public_id": AUTHOR_PUBLIC_ID, "action": { "name": "SIGN" }, "user": { "id": AUTHOR_USER_ID }, "signed": null, "rejected": null }
                    ]
                }
            }
        });
        let out = parse_autentique_contract_check(&author_only_pending).expect("parse");
        assert_eq!(out.status, ContractCheckStatus::Inconclusive);
        assert_eq!(out.signer_count, 0);
        assert_eq!(out.signed_count, 0);
        assert_eq!(out.rejected_count, 0);

        let author_only_rejected = json!({
            "data": {
                "document": {
                    "id": "doc-syn-author-only-rejected",
                    "author": { "id": AUTHOR_USER_ID },
                    "signatures": [
                        { "public_id": AUTHOR_PUBLIC_ID, "action": { "name": "SIGN" }, "user": { "id": AUTHOR_USER_ID }, "signed": null, "rejected": { "created_at": "2027-01-01T12:05:00Z" } }
                    ]
                }
            }
        });
        let out = parse_autentique_contract_check(&author_only_rejected).expect("parse");
        assert_eq!(out.status, ContractCheckStatus::Refused);
        assert_eq!(out.signer_count, 0);
        assert_eq!(out.signed_count, 0);
        assert_eq!(out.rejected_count, 1);
    }
}
