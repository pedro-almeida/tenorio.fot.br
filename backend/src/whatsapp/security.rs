/*
[PT-BR]: Configuração por ambiente, HMAC-SHA256 em tempo constante e minimização/hash de identificadores do gateway WhatsApp.
[EN-GB]: Environment configuration, constant-time HMAC-SHA256 verification, and identifier hashing/masking for the WhatsApp gateway.
[AI-CTX]:
@llm-context: Security and configuration primitives at backend/src/whatsapp/security.rs.
@llm-invariant: Fail-closed verification outside explicit mock flags; Debug output redacts all tokens and secrets.
@llm-security: Implements RFC 2104 HMAC-SHA256 over exact raw request bytes using sha2 + subtle::ConstantTimeEq.
*/

use std::fmt;

use sha2::{Digest, Sha256};
use subtle::ConstantTimeEq;

#[derive(Clone)]
pub struct WhatsAppConfig {
    pub enabled: bool,
    pub phase2_enabled: bool,
    pub mock_mode: bool,
    pub live_send_enabled: bool,
    pub allow_unsigned_webhook_mock: bool,
    pub verify_token: Option<String>,
    pub app_secret: Option<String>,
    pub access_token: Option<String>,
    pub phone_number_id: String,
    pub waba_id: String,
    pub graph_api_version: String,
    pub graph_api_base_url: String,
    pub max_outbox_attempts: i32,
}

impl fmt::Debug for WhatsAppConfig {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("WhatsAppConfig")
            .field("enabled", &self.enabled)
            .field("phase2_enabled", &self.phase2_enabled)
            .field("mock_mode", &self.mock_mode)
            .field("live_send_enabled", &self.live_send_enabled)
            .field(
                "allow_unsigned_webhook_mock",
                &self.allow_unsigned_webhook_mock,
            )
            .field(
                "verify_token",
                &self.verify_token.as_ref().map(|_| "[REDACTED]"),
            )
            .field(
                "app_secret",
                &self.app_secret.as_ref().map(|_| "[REDACTED]"),
            )
            .field(
                "access_token",
                &self.access_token.as_ref().map(|_| "[REDACTED]"),
            )
            .field("phone_number_id", &self.phone_number_id)
            .field("waba_id", &self.waba_id)
            .field("graph_api_version", &self.graph_api_version)
            .field("graph_api_base_url", &self.graph_api_base_url)
            .field("max_outbox_attempts", &self.max_outbox_attempts)
            .finish()
    }
}

impl Default for WhatsAppConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            phase2_enabled: false,
            mock_mode: true,
            live_send_enabled: false,
            allow_unsigned_webhook_mock: false,
            verify_token: None,
            app_secret: None,
            access_token: None,
            phone_number_id: "phone_id_synthetic_0001".to_string(),
            waba_id: "waba_synthetic_0001".to_string(),
            graph_api_version: "v21.0".to_string(),
            graph_api_base_url: "https://graph.facebook.com".to_string(),
            max_outbox_attempts: 3,
        }
    }
}

fn env_bool(name: &str, default: bool) -> bool {
    match std::env::var(name) {
        Ok(val) => matches!(val.trim().to_ascii_lowercase().as_str(), "true" | "1"),
        Err(_) => default,
    }
}

/// Fail-closed parser for high-risk flags: only exact `"true"` enables the gate.
pub fn parse_strict_true_flag(raw: Option<&str>) -> bool {
    matches!(raw.map(str::trim), Some("true"))
}

fn env_non_empty(name: &str) -> Option<String> {
    std::env::var(name)
        .ok()
        .map(|v| v.trim().to_string())
        .filter(|v| !v.is_empty() && !v.starts_with("REPLACE_WITH_"))
}

impl WhatsAppConfig {
    pub fn from_env() -> Self {
        let phase2_raw = std::env::var("WHATSAPP_PHASE2_ENABLED").ok();
        Self {
            enabled: env_bool("WHATSAPP_ENABLED", false),
            phase2_enabled: parse_strict_true_flag(phase2_raw.as_deref()),
            mock_mode: env_bool("WHATSAPP_MOCK_MODE", true),
            live_send_enabled: env_bool("WHATSAPP_LIVE_SEND_ENABLED", false),
            allow_unsigned_webhook_mock: env_bool("WHATSAPP_ALLOW_UNSIGNED_WEBHOOK_MOCK", false),
            verify_token: env_non_empty("WHATSAPP_VERIFY_TOKEN"),
            app_secret: env_non_empty("WHATSAPP_APP_SECRET"),
            access_token: env_non_empty("WHATSAPP_ACCESS_TOKEN"),
            phone_number_id: env_non_empty("WHATSAPP_PHONE_NUMBER_ID")
                .unwrap_or_else(|| "phone_id_synthetic_0001".to_string()),
            waba_id: env_non_empty("WHATSAPP_WABA_ID")
                .unwrap_or_else(|| "waba_synthetic_0001".to_string()),
            graph_api_version: env_non_empty("WHATSAPP_GRAPH_API_VERSION")
                .unwrap_or_else(|| "v21.0".to_string()),
            graph_api_base_url: env_non_empty("WHATSAPP_GRAPH_API_BASE_URL")
                .unwrap_or_else(|| "https://graph.facebook.com".to_string()),
            max_outbox_attempts: std::env::var("WHATSAPP_MAX_OUTBOX_ATTEMPTS")
                .ok()
                .and_then(|v| v.parse::<i32>().ok())
                .filter(|v| *v >= 1 && *v <= 10)
                .unwrap_or(3),
        }
    }

    pub fn unsigned_bypass_allowed(&self) -> bool {
        self.mock_mode && self.allow_unsigned_webhook_mock
    }

    /// Composite fail-closed gate for WhatsApp Phase 2: all four prerequisites must align.
    pub fn phase2_gate_open(&self) -> bool {
        self.enabled && self.phase2_enabled && !self.mock_mode && self.live_send_enabled
    }
}

/// Constant-time comparison of UTF-8 strings.
pub fn constant_time_str_eq(a: &str, b: &str) -> bool {
    a.as_bytes().ct_eq(b.as_bytes()).into()
}

/// Pure RFC 2104 HMAC-SHA256 using sha2::Sha256 (zero external crate overhead).
pub fn hmac_sha256(key: &[u8], message: &[u8]) -> [u8; 32] {
    const BLOCK_SIZE: usize = 64;
    let mut key_block = [0u8; BLOCK_SIZE];
    if key.len() > BLOCK_SIZE {
        let digest = Sha256::digest(key);
        key_block[..32].copy_from_slice(&digest);
    } else {
        key_block[..key.len()].copy_from_slice(key);
    }

    let mut ipad = [0x36u8; BLOCK_SIZE];
    let mut opad = [0x5cu8; BLOCK_SIZE];
    for i in 0..BLOCK_SIZE {
        ipad[i] ^= key_block[i];
        opad[i] ^= key_block[i];
    }

    let mut inner = Sha256::new();
    inner.update(ipad);
    inner.update(message);
    let inner_hash = inner.finalize();

    let mut outer = Sha256::new();
    outer.update(opad);
    outer.update(inner_hash);
    outer.finalize().into()
}

/// Computes `sha256=<lowercase_hex>` for a raw webhook body.
pub fn compute_hub_signature_256(app_secret: &str, raw_body: &[u8]) -> String {
    let mac = hmac_sha256(app_secret.as_bytes(), raw_body);
    format!("sha256={}", hex::encode(mac))
}

/// Verifies `X-Hub-Signature-256` against raw body bytes in constant time.
pub fn verify_hub_signature_256(app_secret: &str, raw_body: &[u8], header_value: &str) -> bool {
    let Some(hex_part) = header_value.strip_prefix("sha256=") else {
        return false;
    };
    if hex_part.len() != 64 {
        return false;
    }
    let Ok(provided_bytes) = hex::decode(hex_part) else {
        return false;
    };
    let expected = hmac_sha256(app_secret.as_bytes(), raw_body);
    expected.as_slice().ct_eq(provided_bytes.as_slice()).into()
}

/// Deterministic SHA-256 hex digest of a wa_id for PII-free logs and unique indexing.
pub fn hash_wa_id(wa_id: &str) -> String {
    let digest = Sha256::digest(wa_id.trim().as_bytes());
    hex::encode(digest)
}

/// Masks a wa_id for admin display (keeps only last 4 digits/chars).
pub fn mask_wa_id(wa_id: &str) -> String {
    let trimmed = wa_id.trim();
    if trimmed.len() <= 4 {
        return "****".to_string();
    }
    let suffix = &trimmed[trimmed.len() - 4..];
    format!("***{suffix}")
}

/// Computes a deterministic SHA-256 hex lock binding the exact approved recipient and exact approved message text.
/// Length-prefixes both fields so no delimiter ambiguity is possible; a single-character change alters the hash.
pub fn compute_approval_hash(recipient_wa_id: &str, exact_text: &str) -> String {
    let canonical = format!(
        "v1\nrecipient:{}:{}\ntext:{}:{}",
        recipient_wa_id.len(),
        recipient_wa_id,
        exact_text.len(),
        exact_text
    );
    let digest = Sha256::digest(canonical.as_bytes());
    hex::encode(digest)
}

/// Verifies a recipient + exact text approval hash in constant time.
pub fn verify_approval_hash(recipient_wa_id: &str, exact_text: &str, expected_hash: &str) -> bool {
    if expected_hash.len() != 64 {
        return false;
    }
    let computed = compute_approval_hash(recipient_wa_id, exact_text);
    constant_time_str_eq(&computed, expected_hash)
}

/// Resolves a webhook secret with Vault-first precedence, falling back to env only when Vault is unset/empty.
/// Returns `None` when both are missing/blank so callers fail closed.
pub fn resolve_secret_vault_first(
    vault_value: Option<String>,
    env_value: Option<&str>,
) -> Option<String> {
    if let Some(v) = vault_value {
        let trimmed = v.trim();
        if !trimmed.is_empty() {
            return Some(trimmed.to_string());
        }
    }
    env_value
        .map(str::trim)
        .filter(|v| !v.is_empty())
        .map(str::to_string)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolve_secret_prefers_vault_then_env_then_none() {
        assert_eq!(
            resolve_secret_vault_first(Some("vault-tok".to_string()), Some("env-tok")),
            Some("vault-tok".to_string())
        );
        assert_eq!(
            resolve_secret_vault_first(Some("   ".to_string()), Some("env-tok")),
            Some("env-tok".to_string())
        );
        assert_eq!(
            resolve_secret_vault_first(None, Some("env-tok")),
            Some("env-tok".to_string())
        );
        assert_eq!(resolve_secret_vault_first(None, None), None);
        assert_eq!(
            resolve_secret_vault_first(Some("".to_string()), Some("  ")),
            None
        );
    }

    #[test]
    fn verify_hub_signature_accepts_match_and_rejects_mismatch() {
        let body = br#"{"entry":[]}"#;
        let sig = compute_hub_signature_256("test-app-secret", body);
        assert!(verify_hub_signature_256("test-app-secret", body, &sig));
        assert!(!verify_hub_signature_256("wrong-secret", body, &sig));
        assert!(!verify_hub_signature_256(
            "test-app-secret",
            body,
            "sha256=deadbeef"
        ));
        assert!(!verify_hub_signature_256("test-app-secret", body, ""));
    }
}
