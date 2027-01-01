/*
[PT-BR]: Guardas de segurança e criptografia de envelope AEAD (AES-256-GCM via ring) com zeroization para o cofre administrativo.
[EN-GB]: Security guards and AEAD envelope encryption (ring AES-256-GCM) with zeroization for the admin integrations vault.
[AI-CTX]:
@llm-context: Security and AEAD envelope primitives at backend/src/vault/security.rs for Front 4.
@llm-invariant: KEK only from VAULT_KEK_V{n} / VAULT_ACTIVE_KEY_VERSION server env; unique 12-byte nonces; AAD bound to integration:field:key_version; sensitive buffers zeroized.
@llm-security: Fails closed on any missing KEK, wrong length, RNG error, or AEAD seal/open error; zero secret values in Debug or error messages.
*/

use std::fmt;

use axum::http::HeaderMap;
use ring::aead::{Aad, LessSafeKey, Nonce, UnboundKey, AES_256_GCM};
use ring::rand::{SecureRandom, SystemRandom};
use zeroize::Zeroize;

use crate::error::ApiError;
use crate::vault::models::VAULT_INTEGRATIONS;

pub const STRICT_ADMIN_CSP: &str = "default-src 'self'; script-src 'self'; frame-ancestors 'none'";
pub const VAULT_RATE_LIMIT_PER_MINUTE: usize = 10;
pub const NONCE_LEN: usize = 12;
pub const KEY_LEN: usize = 32;

#[derive(Clone)]
pub struct VaultKekConfig {
    pub active_key_version: Option<i32>,
    pub kek_present: bool,
}

impl fmt::Debug for VaultKekConfig {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("VaultKekConfig")
            .field("active_key_version", &self.active_key_version)
            .field("kek_present", &self.kek_present)
            .finish()
    }
}

impl VaultKekConfig {
    pub fn from_env() -> Self {
        let active_key_version = std::env::var("VAULT_ACTIVE_KEY_VERSION")
            .ok()
            .and_then(|v| v.trim().parse::<i32>().ok())
            .filter(|v| *v >= 1);
        let kek_present = active_key_version
            .and_then(|ver| std::env::var(format!("VAULT_KEK_V{ver}")).ok())
            .map(|v| {
                let t = v.trim();
                !t.is_empty() && !t.starts_with("REPLACE_WITH_")
            })
            .unwrap_or(false);
        Self {
            active_key_version,
            kek_present,
        }
    }

    pub fn load_kek(&self) -> Result<(i32, [u8; KEY_LEN]), ApiError> {
        let version = self.active_key_version.ok_or_else(|| {
            ApiError::ServiceUnavailable("VAULT_ACTIVE_KEY_VERSION is not configured".to_string())
        })?;
        let mut raw = std::env::var(format!("VAULT_KEK_V{version}")).map_err(|_| {
            ApiError::ServiceUnavailable(format!(
                "VAULT_KEK_V{version} is not configured in server environment"
            ))
        })?;
        let trimmed = raw.trim();
        if trimmed.is_empty() || trimmed.starts_with("REPLACE_WITH_") {
            raw.zeroize();
            return Err(ApiError::ServiceUnavailable(format!(
                "VAULT_KEK_V{version} is not configured in server environment"
            )));
        }
        let mut decoded = hex::decode(trimmed).map_err(|_| {
            raw.zeroize();
            ApiError::ServiceUnavailable(
                "VAULT_KEK must be 64 hex characters (32 bytes)".to_string(),
            )
        })?;
        raw.zeroize();
        if decoded.len() != KEY_LEN {
            decoded.zeroize();
            return Err(ApiError::ServiceUnavailable(
                "VAULT_KEK must decode to exactly 32 bytes".to_string(),
            ));
        }
        let mut key = [0u8; KEY_LEN];
        key.copy_from_slice(&decoded);
        decoded.zeroize();
        Ok((version, key))
    }
}

pub struct VaultEnvelope {
    pub key_version: i32,
    pub wrapped_dek: Vec<u8>,
    pub dek_nonce: [u8; NONCE_LEN],
    pub ciphertext: Vec<u8>,
    pub value_nonce: [u8; NONCE_LEN],
    pub aad: String,
}

impl fmt::Debug for VaultEnvelope {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("VaultEnvelope")
            .field("key_version", &self.key_version)
            .field("aad", &self.aad)
            .field("wrapped_dek_len", &self.wrapped_dek.len())
            .field("ciphertext_len", &self.ciphertext.len())
            .finish()
    }
}

fn make_key(raw: &[u8; KEY_LEN]) -> Result<LessSafeKey, ApiError> {
    let unbound = UnboundKey::new(&AES_256_GCM, raw)
        .map_err(|_| ApiError::Internal("vault AEAD key initialization failed".to_string()))?;
    Ok(LessSafeKey::new(unbound))
}

fn random_bytes<const N: usize>(rng: &SystemRandom) -> Result<[u8; N], ApiError> {
    let mut buf = [0u8; N];
    rng.fill(&mut buf)
        .map_err(|_| ApiError::Internal("vault CSPRNG failure".to_string()))?;
    Ok(buf)
}

pub fn seal_envelope(
    kek_bytes: &mut [u8; KEY_LEN],
    key_version: i32,
    integration: &str,
    field_name: &str,
    plaintext: &mut Vec<u8>,
) -> Result<VaultEnvelope, ApiError> {
    let rng = SystemRandom::new();
    let mut dek = random_bytes::<KEY_LEN>(&rng)?;
    let value_nonce = random_bytes::<NONCE_LEN>(&rng)?;
    let dek_nonce = random_bytes::<NONCE_LEN>(&rng)?;
    let aad_str = build_aad(integration, field_name, key_version);

    let result = (|| {
        let dek_key = make_key(&dek)?;
        let mut ciphertext = plaintext.clone();
        dek_key
            .seal_in_place_append_tag(
                Nonce::assume_unique_for_key(value_nonce),
                Aad::from(aad_str.as_bytes()),
                &mut ciphertext,
            )
            .map_err(|_| ApiError::Internal("vault AEAD seal failed".to_string()))?;

        let kek_key = make_key(kek_bytes)?;
        let mut wrapped_dek = dek.to_vec();
        kek_key
            .seal_in_place_append_tag(
                Nonce::assume_unique_for_key(dek_nonce),
                Aad::from(aad_str.as_bytes()),
                &mut wrapped_dek,
            )
            .map_err(|_| ApiError::Internal("vault DEK wrap failed".to_string()))?;

        Ok(VaultEnvelope {
            key_version,
            wrapped_dek,
            dek_nonce,
            ciphertext,
            value_nonce,
            aad: aad_str,
        })
    })();

    dek.zeroize();
    kek_bytes.zeroize();
    plaintext.zeroize();
    result
}

pub fn open_envelope(
    kek_bytes: &mut [u8; KEY_LEN],
    envelope: &VaultEnvelope,
) -> Result<Vec<u8>, ApiError> {
    let kek_key = make_key(kek_bytes)?;
    let mut wrapped = envelope.wrapped_dek.clone();
    let opened_dek = match kek_key.open_in_place(
        Nonce::assume_unique_for_key(envelope.dek_nonce),
        Aad::from(envelope.aad.as_bytes()),
        &mut wrapped,
    ) {
        Ok(opened) => opened,
        Err(_) => {
            kek_bytes.zeroize();
            wrapped.zeroize();
            return Err(ApiError::Internal("vault DEK unwrap failed".to_string()));
        }
    };

    if opened_dek.len() != KEY_LEN {
        kek_bytes.zeroize();
        wrapped.zeroize();
        return Err(ApiError::Internal(
            "vault unwrapped DEK length mismatch".to_string(),
        ));
    }

    let mut dek = [0u8; KEY_LEN];
    dek.copy_from_slice(opened_dek);
    wrapped.zeroize();
    kek_bytes.zeroize();

    let dek_key = make_key(&dek)?;
    dek.zeroize();

    let mut buf = envelope.ciphertext.clone();
    let opened_len = match dek_key.open_in_place(
        Nonce::assume_unique_for_key(envelope.value_nonce),
        Aad::from(envelope.aad.as_bytes()),
        &mut buf,
    ) {
        Ok(opened) => opened.len(),
        Err(_) => {
            buf.zeroize();
            return Err(ApiError::Internal("vault AEAD open failed".to_string()));
        }
    };
    buf.truncate(opened_len);
    Ok(buf)
}

pub fn validate_integration(integration: &str) -> Result<String, ApiError> {
    let clean = integration.trim();
    if !VAULT_INTEGRATIONS.contains(&clean) {
        return Err(ApiError::BadRequest(format!(
            "unsupported vault integration: {clean}"
        )));
    }
    Ok(clean.to_string())
}

pub fn validate_field_name(field_name: &str) -> Result<String, ApiError> {
    let clean = field_name.trim();
    if clean.is_empty()
        || clean.len() > 64
        || !clean
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
    {
        return Err(ApiError::BadRequest("invalid vault field_name".to_string()));
    }
    Ok(clean.to_string())
}

pub fn build_aad(integration: &str, field_name: &str, key_version: i32) -> String {
    format!("{integration}:{field_name}:{key_version}")
}

pub fn compute_last4(secret: &str) -> Option<String> {
    let clean = secret.trim();
    if clean.len() < 4 {
        return None;
    }
    Some(clean[clean.len() - 4..].to_string())
}

pub fn require_csrf(headers: &HeaderMap) -> Result<(), ApiError> {
    let csrf = headers
        .get("x-csrf-token")
        .and_then(|v| v.to_str().ok())
        .map(str::trim)
        .filter(|v| !v.is_empty());
    if csrf.is_none() {
        return Err(ApiError::Forbidden(
            "missing X-CSRF-Token header".to_string(),
        ));
    }
    Ok(())
}

/// Derives an unpredictable, session-bound CSRF token using HMAC-SHA256 keyed by the vault KEK.
pub fn derive_csrf_token(session_id: uuid::Uuid) -> Result<String, ApiError> {
    let kek = VaultKekConfig::from_env();
    let (_ver, mut kek_bytes) = kek.load_kek()?;
    let key = ring::hmac::Key::new(ring::hmac::HMAC_SHA256, &kek_bytes);
    kek_bytes.zeroize();
    let mut msg = Vec::with_capacity(22 + 16);
    msg.extend_from_slice(b"tenorio-vault-csrf:v1:");
    msg.extend_from_slice(session_id.as_bytes());
    let tag = ring::hmac::sign(&key, &msg);
    Ok(tag
        .as_ref()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect::<String>())
}

/// Validates X-CSRF-Token against the session-bound HMAC token using ring::hmac::verify.
pub fn verify_csrf_token(headers: &HeaderMap, session_id: uuid::Uuid) -> Result<(), ApiError> {
    let provided_hex = headers
        .get("x-csrf-token")
        .and_then(|v| v.to_str().ok())
        .map(str::trim)
        .filter(|v| !v.is_empty())
        .ok_or_else(|| ApiError::Forbidden("missing X-CSRF-Token header".to_string()))?;

    let provided_bytes = hex_decode_32(provided_hex)
        .ok_or_else(|| ApiError::Forbidden("invalid X-CSRF-Token header".to_string()))?;

    let kek = VaultKekConfig::from_env();
    let (_ver, mut kek_bytes) = kek.load_kek()?;
    let key = ring::hmac::Key::new(ring::hmac::HMAC_SHA256, &kek_bytes);
    kek_bytes.zeroize();
    let mut msg = Vec::with_capacity(22 + 16);
    msg.extend_from_slice(b"tenorio-vault-csrf:v1:");
    msg.extend_from_slice(session_id.as_bytes());
    ring::hmac::verify(&key, &msg, &provided_bytes)
        .map_err(|_| ApiError::Forbidden("invalid X-CSRF-Token header".to_string()))
}

fn hex_decode_32(hex: &str) -> Option<[u8; 32]> {
    if hex.len() != 64 || !hex.is_ascii() {
        return None;
    }
    let mut out = [0u8; 32];
    for (i, slot) in out.iter_mut().enumerate() {
        let pair = &hex[i * 2..i * 2 + 2];
        *slot = u8::from_str_radix(pair, 16).ok()?;
    }
    Some(out)
}

#[cfg(test)]
pub(crate) fn vault_env_test_lock() -> &'static tokio::sync::Mutex<()> {
    static VAULT_ENV_LOCK: std::sync::OnceLock<tokio::sync::Mutex<()>> = std::sync::OnceLock::new();
    VAULT_ENV_LOCK.get_or_init(|| tokio::sync::Mutex::new(()))
}

#[cfg(test)]
pub(crate) struct VaultEnvGuard {
    prev_active_version: Option<String>,
    prev_kek_v1: Option<String>,
}

#[cfg(test)]
impl VaultEnvGuard {
    pub(crate) fn set(active_version: &str, kek_v1: &str) -> Self {
        let prev_active_version = std::env::var("VAULT_ACTIVE_KEY_VERSION").ok();
        let prev_kek_v1 = std::env::var("VAULT_KEK_V1").ok();
        std::env::set_var("VAULT_ACTIVE_KEY_VERSION", active_version);
        std::env::set_var("VAULT_KEK_V1", kek_v1);
        Self {
            prev_active_version,
            prev_kek_v1,
        }
    }
}

#[cfg(test)]
impl Drop for VaultEnvGuard {
    fn drop(&mut self) {
        match &self.prev_active_version {
            Some(val) => std::env::set_var("VAULT_ACTIVE_KEY_VERSION", val),
            None => std::env::remove_var("VAULT_ACTIVE_KEY_VERSION"),
        }
        match &self.prev_kek_v1 {
            Some(val) => std::env::set_var("VAULT_KEK_V1", val),
            None => std::env::remove_var("VAULT_KEK_V1"),
        }
    }
}

#[cfg(test)]
mod csrf_tests {
    use super::*;
    use axum::http::HeaderValue;

    #[test]
    fn session_bound_csrf_validates_in_constant_time() {
        let _lock = vault_env_test_lock().blocking_lock();
        let _env = VaultEnvGuard::set(
            "1",
            "000102030405060708090a0b0c0d0e0f101112131415161718191a1b1c1d1e1f",
        );
        let s1 = uuid::Uuid::new_v4();
        let s2 = uuid::Uuid::new_v4();
        let t1 = derive_csrf_token(s1).expect("derive token for s1");
        let t2 = derive_csrf_token(s2).expect("derive token for s2");
        assert_ne!(t1, t2, "tokens must differ per session");

        let mut ok_headers = HeaderMap::new();
        ok_headers.insert("x-csrf-token", HeaderValue::from_str(&t1).unwrap());
        assert!(verify_csrf_token(&ok_headers, s1).is_ok());

        // Missing header => 403
        assert!(verify_csrf_token(&HeaderMap::new(), s1).is_err());

        // Literal constant 'same-origin' => 403
        let mut fake = HeaderMap::new();
        fake.insert("x-csrf-token", HeaderValue::from_static("same-origin"));
        assert!(verify_csrf_token(&fake, s1).is_err());

        // Cross-session token => 403
        let mut cross = HeaderMap::new();
        cross.insert("x-csrf-token", HeaderValue::from_str(&t2).unwrap());
        assert!(verify_csrf_token(&cross, s1).is_err());
    }
}
