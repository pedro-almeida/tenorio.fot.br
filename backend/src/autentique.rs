/*
[PT-BR]: Cliente Autentique GraphQL para criar documento do modelo existente, consultar assinatura e validar webhook HMAC.
[EN-GB]: Autentique GraphQL client to create a document from the existing model, query signatures and validate HMAC webhooks.
[AI-CTX]:
@llm-context: Autentique adapter at backend/src/autentique.rs, official API token and webhook flow, gates handled by orders.
@llm-invariant: No legal clause is generated here; the PDF/model already approved by Pedro is uploaded unchanged.
@llm-security: Token and webhook secret only from server environment; HMAC compared in constant time; no secret logging.
*/

use std::fmt;
use std::time::Duration;

use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use subtle::ConstantTimeEq;

use crate::error::ApiError;

pub const AUTENTIQUE_GRAPHQL_URL: &str = "https://api.autentique.com.br/v2/graphql";
const AUTENTIQUE_HTTP_TIMEOUT_SECS: u64 = 15;

#[derive(Clone)]
pub struct AutentiqueClient {
    token: String,
    pub sandbox: bool,
    http: reqwest::Client,
}

impl fmt::Debug for AutentiqueClient {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("AutentiqueClient")
            .field("token", &"[REDACTED]")
            .field("sandbox", &self.sandbox)
            .finish()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CreatedDocument {
    pub id: String,
    pub signature_link: Option<String>,
}

impl AutentiqueClient {
    /// Builds an Autentique client from environment variables.
    ///
    /// Resolves `AUTENTIQUE_API_KEY` first, falling back to legacy `AUTENTIQUE_TOKEN`.
    /// Note: `AUTENTIQUE_SANDBOX` defaults to `true` when unset, empty, or invalid
    /// (project invariant). Only an explicit falsey value (`false`, `0`, `no`, `off`)
    /// disables it. All contract, signature, billing, and webhook gates remain OFF by default.
    pub fn from_env() -> Result<Self, ApiError> {
        let token = resolve_autentique_env_token().ok_or_else(|| {
            ApiError::ServiceUnavailable(
                "AUTENTIQUE_API_KEY (or legacy AUTENTIQUE_TOKEN) is not configured on the server"
                    .into(),
            )
        })?;
        let sandbox = parse_sandbox_flag(std::env::var("AUTENTIQUE_SANDBOX").ok().as_deref());
        let http = reqwest::Client::builder()
            .timeout(Duration::from_secs(AUTENTIQUE_HTTP_TIMEOUT_SECS))
            .build()
            .map_err(|_| {
                ApiError::Internal("failed to initialize Autentique HTTP client".into())
            })?;
        Ok(Self {
            token,
            sandbox,
            http,
        })
    }

    pub async fn create_document(
        &self,
        document_name: &str,
        signer_name: &str,
        signer_email: &str,
        pdf_bytes: Vec<u8>,
    ) -> Result<CreatedDocument, ApiError> {
        if !pdf_bytes.starts_with(b"%PDF") {
            return Err(ApiError::BadRequest(
                "existing Autentique contract model must be a PDF".into(),
            ));
        }
        let operations = json!({
            "query": "mutation CreateDocumentMutation($document: DocumentInput!, $signers: [SignerInput!]!, $file: Upload!) { createDocument(document: $document, signers: $signers, file: $file) { id name created_at signatures { public_id name email action { name } link { short_link } signed { created_at } rejected { created_at } } } }",
            "variables": {
                "document": {"name": document_name, "refusable": true, "sandbox": self.sandbox},
                "signers": [{"name": signer_name, "email": signer_email, "action": "SIGN"}],
                "file": null
            }
        });
        let form = reqwest::multipart::Form::new()
            .text("operations", operations.to_string())
            .text("map", json!({"0": ["variables.file"]}).to_string())
            .part(
                "0",
                reqwest::multipart::Part::bytes(pdf_bytes)
                    .file_name("contrato-tenorio-fotografias.pdf")
                    .mime_str("application/pdf")
                    .map_err(|e| ApiError::Internal(e.to_string()))?,
            );
        let response = self
            .http
            .post(AUTENTIQUE_GRAPHQL_URL)
            .bearer_auth(&self.token)
            .multipart(form)
            .send()
            .await
            .map_err(|_| ApiError::ServiceUnavailable("Autentique request failed".into()))?;
        if !response.status().is_success() {
            return Err(ApiError::ServiceUnavailable(
                "Autentique request returned non-success status".into(),
            ));
        }
        let value: Value = response
            .json()
            .await
            .map_err(|_| ApiError::ServiceUnavailable("Autentique response was invalid".into()))?;
        parse_created_document(&value)
    }

    pub async fn document_is_fully_signed(&self, document_id: &str) -> Result<bool, ApiError> {
        let body = json!({
            "query": "query DocumentQuery($id: UUID!) { document(id: $id) { id author { id } signatures { public_id action { name } user { id } signed { created_at } rejected { created_at } } } }",
            "variables": {"id": document_id}
        });
        let response = self
            .http
            .post(AUTENTIQUE_GRAPHQL_URL)
            .bearer_auth(&self.token)
            .json(&body)
            .send()
            .await
            .map_err(|_| ApiError::ServiceUnavailable("Autentique query failed".into()))?;
        if !response.status().is_success() {
            return Err(ApiError::ServiceUnavailable(
                "Autentique query returned non-success status".into(),
            ));
        }
        let value: Value = response
            .json()
            .await
            .map_err(|_| ApiError::ServiceUnavailable("Autentique response was invalid".into()))?;
        parse_fully_signed(&value)
    }
}

/// Normalizes an Autentique credential by trimming whitespace and rejecting empty
/// strings or `REPLACE_WITH_` placeholders.
pub fn normalize_autentique_credential(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.starts_with("REPLACE_WITH_") {
        None
    } else {
        Some(trimmed.to_string())
    }
}

/// Resolves an Autentique API credential from explicit optional inputs using
/// canonical precedence: `AUTENTIQUE_API_KEY` first, then legacy `AUTENTIQUE_TOKEN`.
pub fn resolve_autentique_env_token_from(
    api_key: Option<&str>,
    legacy_token: Option<&str>,
) -> Option<String> {
    api_key
        .and_then(normalize_autentique_credential)
        .or_else(|| legacy_token.and_then(normalize_autentique_credential))
}

/// Reads the Autentique API credential from the server environment, preferring
/// `AUTENTIQUE_API_KEY` and falling back to legacy `AUTENTIQUE_TOKEN`.
pub fn resolve_autentique_env_token() -> Option<String> {
    let api_key = std::env::var("AUTENTIQUE_API_KEY").ok();
    let legacy_token = std::env::var("AUTENTIQUE_TOKEN").ok();
    resolve_autentique_env_token_from(api_key.as_deref(), legacy_token.as_deref())
}

/// Fail-safe parser for `AUTENTIQUE_SANDBOX`.
/// Defaults to `true` when missing, empty, whitespace-only, or invalid.
/// Only an explicit falsey value (`false`, `0`, `no`, `off`, case-insensitive
/// trimmed) disables sandbox mode.
pub fn parse_sandbox_flag(raw: Option<&str>) -> bool {
    !matches!(
        raw.map(|v| v.trim().to_ascii_lowercase()).as_deref(),
        Some("false" | "0" | "no" | "off")
    )
}

/// Sandbox is ON unless the value is an explicit falsey token.
#[cfg(test)]
fn parse_sandbox(raw: Option<&str>) -> bool {
    parse_sandbox_flag(raw)
}

fn graphql_data(value: &Value) -> Result<&Value, ApiError> {
    if value.get("errors").is_some() {
        return Err(ApiError::ServiceUnavailable(
            "Autentique GraphQL returned errors".into(),
        ));
    }
    value
        .get("data")
        .ok_or_else(|| ApiError::ServiceUnavailable("Autentique data missing".into()))
}

pub fn parse_created_document(value: &Value) -> Result<CreatedDocument, ApiError> {
    let doc = graphql_data(value)?
        .get("createDocument")
        .ok_or_else(|| ApiError::ServiceUnavailable("createDocument missing".into()))?;
    let id = doc
        .get("id")
        .and_then(Value::as_str)
        .filter(|v| !v.is_empty())
        .ok_or_else(|| ApiError::ServiceUnavailable("document id missing".into()))?
        .to_string();
    let signature_link = doc
        .get("signatures")
        .and_then(Value::as_array)
        .and_then(|items| items.first())
        .and_then(|item| item.get("link"))
        .and_then(|link| link.get("short_link"))
        .and_then(Value::as_str)
        .map(str::to_string);
    Ok(CreatedDocument { id, signature_link })
}

pub fn is_author_or_sender_label(label: &str) -> bool {
    matches!(label, "AUTHOR" | "SENDER" | "CREATOR" | "CREATED" | "OWNER")
}

pub fn normalized_signer_label(value: &Value) -> Option<String> {
    value
        .as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_ascii_uppercase)
}

pub fn document_author_id(doc: &Value) -> Option<&str> {
    doc.pointer("/author/id")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
}

pub fn signature_user_id(sig: &Value) -> Option<&str> {
    sig.pointer("/user/id")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
}

pub fn signature_action_name(sig: &Value) -> Option<String> {
    sig.get("action").and_then(|action| {
        action
            .get("name")
            .and_then(normalized_signer_label)
            .or_else(|| normalized_signer_label(action))
    })
}

/// Returns true when a signature entry represents the document author/sender
/// rather than a required external signer:
/// - `user.id == document.author.id` (when both are present and non-blank),
/// - `action` is explicitly `null` (absent `action` is tolerated),
/// - `action` / `action.name` is an author/sender label, or
/// - `role` is an author/sender label.
pub fn is_author_or_sender_signature(sig: &Value, author_user_id: Option<&str>) -> bool {
    if let (Some(author_id), Some(sig_user_id)) = (author_user_id, signature_user_id(sig)) {
        if sig_user_id == author_id {
            return true;
        }
    }
    if sig.get("action").is_some_and(Value::is_null) {
        return true;
    }
    if signature_action_name(sig)
        .as_deref()
        .is_some_and(is_author_or_sender_label)
    {
        return true;
    }
    sig.get("role")
        .and_then(normalized_signer_label)
        .as_deref()
        .is_some_and(is_author_or_sender_label)
}

pub fn parse_fully_signed(value: &Value) -> Result<bool, ApiError> {
    let doc = graphql_data(value)?
        .get("document")
        .ok_or_else(|| ApiError::ServiceUnavailable("document signatures missing".into()))?;
    let signatures = doc
        .get("signatures")
        .and_then(Value::as_array)
        .ok_or_else(|| ApiError::ServiceUnavailable("document signatures missing".into()))?;
    let author_user_id = document_author_id(doc);
    let mut required_count = 0usize;
    let mut signed_count = 0usize;
    for item in signatures {
        let (signed_at, rejected_at) = signature_timestamps(item);
        if rejected_at.is_some() {
            return Ok(false);
        }
        if is_author_or_sender_signature(item, author_user_id) {
            continue;
        }
        required_count += 1;
        if signed_at.is_some() {
            signed_count += 1;
        }
    }
    Ok(required_count > 0 && signed_count == required_count)
}

/// Maps the official `signed { created_at }` / `rejected { created_at }` shape
/// to the internal `(signed_at, rejected_at)` pair. Null or missing objects
/// and null timestamps map to `None`.
pub fn signature_timestamps(item: &Value) -> (Option<String>, Option<String>) {
    let at = |key: &str| {
        item.get(key)
            .and_then(|v| v.get("created_at"))
            .and_then(Value::as_str)
            .filter(|v| !v.is_empty())
            .map(str::to_string)
    };
    (at("signed"), at("rejected"))
}

fn hmac_sha256(key: &[u8], message: &[u8]) -> [u8; 32] {
    let mut key_block = [0u8; 64];
    if key.len() > 64 {
        key_block[..32].copy_from_slice(&Sha256::digest(key));
    } else {
        key_block[..key.len()].copy_from_slice(key);
    }
    let inner: Vec<u8> = key_block
        .iter()
        .map(|b| b ^ 0x36)
        .chain(message.iter().copied())
        .collect();
    let inner_hash = Sha256::digest(&inner);
    let outer: Vec<u8> = key_block
        .iter()
        .map(|b| b ^ 0x5c)
        .chain(inner_hash.iter().copied())
        .collect();
    Sha256::digest(&outer).into()
}

pub fn verify_webhook_signature(secret: &str, body: &[u8], signature_hex: &str) -> bool {
    if secret.trim().is_empty() {
        return false;
    }
    let expected = hmac_sha256(secret.as_bytes(), body);
    let Ok(provided) = hex::decode(signature_hex.trim()) else {
        return false;
    };
    provided.len() == expected.len() && bool::from(provided.ct_eq(&expected))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_created_document_and_signed_state() {
        let created = json!({"data":{"createDocument":{"id":"doc-1","signatures":[{"link":{"short_link":"https://example.invalid/sign"},"signed":null,"rejected":null}]}}});
        assert_eq!(parse_created_document(&created).unwrap().id, "doc-1");
        let signed = json!({"data":{"document":{"signatures":[{"signed":{"created_at":"2026-12-22T00:00:00Z"},"rejected":null}]}}});
        assert!(parse_fully_signed(&signed).unwrap());
        let pending = json!({"data":{"document":{"signatures":[{"signed":null,"rejected":null}]}}});
        assert!(!parse_fully_signed(&pending).unwrap());
    }

    #[test]
    fn maps_signed_and_rejected_created_at() {
        let item = json!({"signed":{"created_at":"2026-12-22T00:00:00Z"},"rejected":null});
        assert_eq!(
            signature_timestamps(&item),
            (Some("2026-12-22T00:00:00Z".to_string()), None)
        );
        let item = json!({"signed":null,"rejected":{"created_at":"2026-12-23T00:00:00Z"}});
        assert_eq!(
            signature_timestamps(&item),
            (None, Some("2026-12-23T00:00:00Z".to_string()))
        );
        assert_eq!(signature_timestamps(&json!({})), (None, None));
        // Legacy flat fields are not part of the official schema and are ignored.
        let legacy =
            json!({"signatures":[{"signed_at":"2026-12-22T00:00:00Z","rejected_at":null}]});
        let doc = json!({"data":{"document":legacy}});
        assert!(!parse_fully_signed(&doc).unwrap());
    }

    #[test]
    fn rejected_signature_is_not_fully_signed() {
        let both = json!({"data":{"document":{"signatures":[{"signed":{"created_at":"a"},"rejected":{"created_at":"b"}}]}}});
        assert!(!parse_fully_signed(&both).unwrap());
        let mixed = json!({"data":{"document":{"signatures":[{"signed":{"created_at":"a"},"rejected":null},{"signed":null,"rejected":null}]}}});
        assert!(!parse_fully_signed(&mixed).unwrap());
    }

    #[test]
    fn parse_fully_signed_excludes_author_tolerates_absent_and_blocks_rejection() {
        let author_pending_client_signed = json!({
            "data": {
                "document": {
                    "author": { "id": "author-syn-1" },
                    "signatures": [
                        { "action": { "name": "SIGN" }, "user": { "id": "author-syn-1" }, "signed": null, "rejected": null },
                        { "action": { "name": "SIGN" }, "user": null, "signed": { "created_at": "2027-01-01T12:00:00Z" }, "rejected": null }
                    ]
                }
            }
        });
        assert!(parse_fully_signed(&author_pending_client_signed).unwrap());

        for author_sig in [
            json!({ "action": null, "signed": null, "rejected": null }),
            json!({ "action": { "name": "CREATED" }, "signed": null, "rejected": null }),
            json!({ "action": { "name": "AUTHOR" }, "signed": null, "rejected": null }),
            json!({ "action": { "name": "SENDER" }, "signed": null, "rejected": null }),
            json!({ "action": { "name": "OWNER" }, "signed": null, "rejected": null }),
            json!({ "role": "AUTHOR", "action": { "name": "SIGN" }, "signed": null, "rejected": null }),
            json!({ "role": "SENDER", "action": { "name": "SIGN" }, "signed": null, "rejected": null }),
        ] {
            let doc = json!({
                "data": {
                    "document": {
                        "signatures": [
                            author_sig,
                            { "action": { "name": "SIGN" }, "signed": { "created_at": "2027-01-01T12:00:00Z" }, "rejected": null }
                        ]
                    }
                }
            });
            assert!(parse_fully_signed(&doc).unwrap());
        }

        // Author-only (zero required signers) must never report fully signed
        let author_only = json!({
            "data": {
                "document": {
                    "author": { "id": "author-syn-1" },
                    "signatures": [
                        { "action": { "name": "SIGN" }, "user": { "id": "author-syn-1" }, "signed": { "created_at": "2027-01-01T12:00:00Z" }, "rejected": null }
                    ]
                }
            }
        });
        assert!(!parse_fully_signed(&author_only).unwrap());

        // Rejected author or client blocks completion
        let author_rejected = json!({
            "data": {
                "document": {
                    "author": { "id": "author-syn-1" },
                    "signatures": [
                        { "action": { "name": "SIGN" }, "user": { "id": "author-syn-1" }, "signed": null, "rejected": { "created_at": "2027-01-01T12:05:00Z" } },
                        { "action": { "name": "SIGN" }, "signed": { "created_at": "2027-01-01T12:00:00Z" }, "rejected": null }
                    ]
                }
            }
        });
        assert!(!parse_fully_signed(&author_rejected).unwrap());

        let client_rejected = json!({
            "data": {
                "document": {
                    "author": { "id": "author-syn-1" },
                    "signatures": [
                        { "action": { "name": "SIGN" }, "user": { "id": "author-syn-1" }, "signed": null, "rejected": null },
                        { "action": { "name": "SIGN" }, "signed": null, "rejected": { "created_at": "2027-01-01T12:05:00Z" } }
                    ]
                }
            }
        });
        assert!(!parse_fully_signed(&client_rejected).unwrap());
    }

    #[test]
    fn sandbox_defaults_to_true_unless_explicit_false() {
        assert!(parse_sandbox(None));
        assert!(parse_sandbox(Some("")));
        assert!(parse_sandbox(Some("   ")));
        assert!(parse_sandbox(Some("true")));
        assert!(parse_sandbox(Some("1")));
        assert!(parse_sandbox(Some("yes")));
        assert!(parse_sandbox(Some("on")));
        assert!(parse_sandbox(Some("garbage")));
        assert!(parse_sandbox(Some("enabled")));
        assert!(!parse_sandbox(Some("false")));
        assert!(!parse_sandbox(Some(" FALSE ")));
        assert!(!parse_sandbox(Some("0")));
        assert!(!parse_sandbox(Some(" 0 ")));
        assert!(!parse_sandbox(Some("no")));
        assert!(!parse_sandbox(Some(" NO ")));
        assert!(!parse_sandbox(Some("off")));
        assert!(!parse_sandbox(Some(" Off ")));
    }

    #[test]
    fn env_credential_resolver_prefers_api_key_over_legacy_token() {
        assert_eq!(
            resolve_autentique_env_token_from(
                Some("  syn-api-key-primary  "),
                Some("syn-legacy-token"),
            )
            .as_deref(),
            Some("syn-api-key-primary")
        );
        assert_eq!(
            resolve_autentique_env_token_from(None, Some("  syn-legacy-token  ")).as_deref(),
            Some("syn-legacy-token")
        );
        assert_eq!(
            resolve_autentique_env_token_from(Some("   "), Some("syn-legacy-token")).as_deref(),
            Some("syn-legacy-token")
        );
        assert_eq!(
            resolve_autentique_env_token_from(
                Some("REPLACE_WITH_AUTENTIQUE_KEY"),
                Some("syn-legacy-token"),
            )
            .as_deref(),
            Some("syn-legacy-token")
        );
        assert_eq!(resolve_autentique_env_token_from(None, None), None);
        assert_eq!(
            resolve_autentique_env_token_from(Some(""), Some("   ")),
            None
        );
        assert_eq!(
            resolve_autentique_env_token_from(Some("REPLACE_WITH_KEY"), Some("REPLACE_WITH_TOKEN"),),
            None
        );
    }

    #[test]
    fn webhook_hmac_is_verified() {
        let body = br#"{"event":"document.finished"}"#;
        let signature = hex::encode(hmac_sha256(b"synthetic-secret", body));
        assert!(verify_webhook_signature(
            "synthetic-secret",
            body,
            &signature
        ));
        assert!(!verify_webhook_signature("wrong", body, &signature));
        assert!(!verify_webhook_signature("", body, &signature));
        assert!(!verify_webhook_signature("   ", body, &signature));
    }

    #[test]
    fn debug_redacts_token() {
        let client = AutentiqueClient {
            token: "synthetic-token-value".into(),
            sandbox: true,
            http: reqwest::Client::new(),
        };
        let formatted = format!("{client:?}");
        assert!(formatted.contains("[REDACTED]"));
        assert!(!formatted.contains("synthetic-token-value"));
    }
}
