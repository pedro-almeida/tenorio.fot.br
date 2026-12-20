/*
[PT-BR]: Utilitários de senha (Argon2id), validação de credenciais, geração de tokens opacos e comparação em tempo constante.
[EN-GB]: Password helpers (Argon2id), credential validation, opaque token generation, and constant-time comparison.
[AI-CTX]:
@llm-context: Cryptographic auth helpers at backend/src/auth/password.rs.
@llm-invariant: Uses Argon2id only for passwords and SHA-256 hex only for opaque 256-bit random session tokens.
@llm-security: Never stores plaintext passwords or raw tokens; enforces minimum password length of 12 characters.
*/

use argon2::password_hash::rand_core::OsRng;
use argon2::password_hash::{PasswordHash, PasswordHasher, PasswordVerifier, SaltString};
use argon2::{Algorithm, Argon2, Params, Version};
use rand::RngCore;
use sha2::{Digest, Sha256};
use subtle::ConstantTimeEq;

use crate::error::ApiError;

pub const MIN_PASSWORD_LENGTH: usize = 12;
pub const MAX_PASSWORD_LENGTH: usize = 128;

pub fn validate_username(raw: &str) -> Result<String, ApiError> {
    let normalized = raw.trim().to_ascii_lowercase();
    if normalized.len() < 3 || normalized.len() > 64 {
        return Err(ApiError::BadRequest(
            "username must be between 3 and 64 characters".to_string(),
        ));
    }
    if !normalized
        .bytes()
        .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'.' | b'_' | b'-'))
    {
        return Err(ApiError::BadRequest(
            "username may only contain letters, digits, '.', '_', and '-'".to_string(),
        ));
    }
    Ok(normalized)
}

pub fn validate_password(password: &str) -> Result<(), ApiError> {
    let len = password.chars().count();
    if len < MIN_PASSWORD_LENGTH {
        return Err(ApiError::BadRequest(format!(
            "password must be at least {MIN_PASSWORD_LENGTH} characters"
        )));
    }
    if len > MAX_PASSWORD_LENGTH {
        return Err(ApiError::BadRequest(format!(
            "password must be at most {MAX_PASSWORD_LENGTH} characters"
        )));
    }
    Ok(())
}

pub fn hash_password(password: &str) -> Result<String, ApiError> {
    let salt = SaltString::generate(&mut OsRng);
    let argon2 = Argon2::new(Algorithm::Argon2id, Version::V0x13, Params::default());
    argon2
        .hash_password(password.as_bytes(), &salt)
        .map(|h| h.to_string())
        .map_err(|_| ApiError::Internal("failed to hash password".to_string()))
}

pub fn verify_password(password: &str, phc_hash: &str) -> bool {
    let Ok(parsed) = PasswordHash::new(phc_hash) else {
        return false;
    };
    if parsed.algorithm.as_str() != "argon2id" {
        return false;
    }
    Argon2::default()
        .verify_password(password.as_bytes(), &parsed)
        .is_ok()
}

pub fn validate_argon2id_hash(phc_hash: &str) -> Result<(), ApiError> {
    let trimmed = phc_hash.trim();
    if !trimmed.starts_with("$argon2id$") {
        return Err(ApiError::BadRequest(
            "bootstrap password hash must be an Argon2id PHC string".to_string(),
        ));
    }
    PasswordHash::new(trimmed)
        .map_err(|_| ApiError::BadRequest("invalid Argon2id password hash".to_string()))?;
    Ok(())
}

pub fn generate_session_token() -> (String, String) {
    let mut bytes = [0u8; 32];
    rand::rngs::OsRng.fill_bytes(&mut bytes);
    let raw_token = hex::encode(bytes);
    let token_hash = hash_session_token(&raw_token);
    (raw_token, token_hash)
}

pub fn hash_session_token(raw_token: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(raw_token.as_bytes());
    hex::encode(hasher.finalize())
}

pub fn constant_time_eq(a: &str, b: &str) -> bool {
    a.as_bytes().ct_eq(b.as_bytes()).into()
}
