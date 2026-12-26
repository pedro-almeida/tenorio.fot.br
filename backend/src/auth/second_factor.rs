/*
[PT-BR]: Segundo fator opcional simples (TOTP-SHA256 com HMAC-SHA256 puro e proteção contra replay) sem uso de JWT.
[EN-GB]: Optional simple second factor (TOTP-SHA256 using pure HMAC-SHA256 with replay protection) without JWT.
[AI-CTX]:
@llm-context: Second-factor helper module at backend/src/auth/second_factor.rs.
@llm-invariant: Uses standard OsRng secrets, constant-time code comparison, ±1 step window, and strict replay rejection; zero external crates added.
@llm-security: Never logs secrets or codes; opaque session cookies remain the sole session mechanism.
*/

use rand::RngCore;
use sha2::{Digest, Sha256};

use crate::auth::password::constant_time_eq;
use crate::error::ApiError;

pub const TOTP_PERIOD_SECONDS: i64 = 30;
pub const TOTP_DIGITS: u32 = 6;
pub const TOTP_ALLOWED_SKEW_STEPS: i64 = 1;
pub const TOTP_ALGORITHM: &str = "TOTP-SHA256";
pub const SECOND_FACTOR_CHALLENGE_TTL_SECONDS: i64 = 300;
const HMAC_BLOCK_SIZE: usize = 64;

pub fn hmac_sha256(key: &[u8], data: &[u8]) -> [u8; 32] {
    let mut key_block = [0u8; HMAC_BLOCK_SIZE];
    if key.len() > HMAC_BLOCK_SIZE {
        let hashed_key = Sha256::digest(key);
        key_block[..32].copy_from_slice(&hashed_key);
    } else {
        key_block[..key.len()].copy_from_slice(key);
    }

    let mut ipad = [0x36u8; HMAC_BLOCK_SIZE];
    let mut opad = [0x5cu8; HMAC_BLOCK_SIZE];
    for i in 0..HMAC_BLOCK_SIZE {
        ipad[i] ^= key_block[i];
        opad[i] ^= key_block[i];
    }

    let mut inner = Sha256::new();
    inner.update(ipad);
    inner.update(data);
    let inner_hash = inner.finalize();

    let mut outer = Sha256::new();
    outer.update(opad);
    outer.update(inner_hash);
    let outer_hash = outer.finalize();

    let mut out = [0u8; 32];
    out.copy_from_slice(&outer_hash);
    out
}

pub fn generate_second_factor_secret_hex() -> String {
    let mut bytes = [0u8; 20];
    rand::rngs::OsRng.fill_bytes(&mut bytes);
    hex::encode(bytes)
}

pub fn totp_step(unix_timestamp: i64) -> i64 {
    unix_timestamp.div_euclid(TOTP_PERIOD_SECONDS)
}

pub fn generate_totp_code_for_step(secret_hex: &str, step: i64) -> Result<String, ApiError> {
    let key = hex::decode(secret_hex.trim())
        .map_err(|_| ApiError::Internal("invalid second-factor secret encoding".to_string()))?;
    if key.is_empty() {
        return Err(ApiError::Internal(
            "second-factor secret must not be empty".to_string(),
        ));
    }
    let counter = (step as u64).to_be_bytes();
    let mac = hmac_sha256(&key, &counter);
    let offset = (mac[31] & 0x0f) as usize;
    let binary = ((u32::from(mac[offset]) & 0x7f) << 24)
        | (u32::from(mac[offset + 1]) << 16)
        | (u32::from(mac[offset + 2]) << 8)
        | u32::from(mac[offset + 3]);
    let modulo = 10u32.pow(TOTP_DIGITS);
    let code = binary % modulo;
    Ok(format!("{code:06}"))
}

pub fn generate_totp_code(secret_hex: &str, unix_timestamp: i64) -> Result<String, ApiError> {
    generate_totp_code_for_step(secret_hex, totp_step(unix_timestamp))
}

pub fn verify_totp_code(
    secret_hex: &str,
    raw_code: &str,
    unix_timestamp: i64,
    last_used_step: Option<i64>,
) -> Option<i64> {
    let trimmed = raw_code.trim();
    if trimmed.len() != TOTP_DIGITS as usize || !trimmed.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }

    let current = totp_step(unix_timestamp);
    for delta in -TOTP_ALLOWED_SKEW_STEPS..=TOTP_ALLOWED_SKEW_STEPS {
        let candidate = current + delta;
        if let Some(last_step) = last_used_step {
            if candidate <= last_step {
                continue;
            }
        }
        let Ok(expected) = generate_totp_code_for_step(secret_hex, candidate) else {
            return None;
        };
        if constant_time_eq(&expected, trimmed) {
            return Some(candidate);
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rfc_4231_hmac_sha256_vectors() {
        // Test Case 1
        let key1 = [0x0bu8; 20];
        let mac1 = hmac_sha256(&key1, b"Hi There");
        assert_eq!(
            hex::encode(mac1),
            "b0344c61d8db38535ca8afceaf0bf12b881dc200c9833da726e9376c2e32cff7"
        );

        // Test Case 2 ("Jefe")
        let mac2 = hmac_sha256(b"Jefe", b"what do ya want for nothing?");
        assert_eq!(
            hex::encode(mac2),
            "5bdcc146bf60754e6a042426089575c75a003f089d2739839dec58b964ec3843"
        );
    }

    #[test]
    fn totp_round_trip_skew_window_and_replay_rejection() {
        let secret = generate_second_factor_secret_hex();
        assert_eq!(secret.len(), 40);

        let ts = 1_700_000_000i64;
        let current_step = totp_step(ts);
        let code_prev = generate_totp_code_for_step(&secret, current_step - 1).expect("prev code");
        let code_curr = generate_totp_code(&secret, ts).expect("current code");
        let code_next = generate_totp_code_for_step(&secret, current_step + 1).expect("next code");
        let code_too_old =
            generate_totp_code_for_step(&secret, current_step - 2).expect("old code");
        let code_too_new =
            generate_totp_code_for_step(&secret, current_step + 2).expect("future code");

        assert_eq!(
            verify_totp_code(&secret, &code_prev, ts, None),
            Some(current_step - 1)
        );
        assert_eq!(
            verify_totp_code(&secret, &code_curr, ts, None),
            Some(current_step)
        );
        assert_eq!(
            verify_totp_code(&secret, &code_next, ts, None),
            Some(current_step + 1)
        );
        assert_eq!(verify_totp_code(&secret, &code_too_old, ts, None), None);
        assert_eq!(verify_totp_code(&secret, &code_too_new, ts, None), None);

        // Replay rejection: same or older step must fail once recorded.
        assert_eq!(
            verify_totp_code(&secret, &code_curr, ts, Some(current_step)),
            None
        );
        assert_eq!(
            verify_totp_code(&secret, &code_prev, ts, Some(current_step)),
            None
        );
        assert_eq!(
            verify_totp_code(&secret, &code_next, ts, Some(current_step)),
            Some(current_step + 1)
        );
    }

    #[test]
    fn rejects_invalid_code_formats() {
        let secret = generate_second_factor_secret_hex();
        let ts = 1_700_000_000i64;
        assert_eq!(verify_totp_code(&secret, "", ts, None), None);
        assert_eq!(verify_totp_code(&secret, "12345", ts, None), None);
        assert_eq!(verify_totp_code(&secret, "1234567", ts, None), None);
        assert_eq!(verify_totp_code(&secret, "abcdef", ts, None), None);
    }
}
