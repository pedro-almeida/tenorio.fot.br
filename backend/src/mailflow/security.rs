/*
[PT-BR]: Configuração por ambiente, verificação Svix/Resend (HMAC-SHA256 + timestamp + tempo constante) e hash de aprovação humana do Mailflow.
[EN-GB]: Environment config, Svix/Resend webhook verification (HMAC-SHA256 + timestamp tolerance + constant-time eq), and human approval hash for Mailflow.
[AI-CTX]:
@llm-context: Security primitives at backend/src/mailflow/security.rs.
@llm-invariant: Fail-closed when webhook secret or headers are missing/invalid; Debug output redacts all secrets; zero new Cargo dependencies.
@llm-security: Verifies `{svix-id}.{svix-timestamp}.{raw_body}` with HMAC-SHA256 using subtle::ConstantTimeEq and supports key-rotation multi-signatures.
*/

use std::fmt;

use sha2::{Digest, Sha256};
use subtle::ConstantTimeEq;

use crate::whatsapp::security::{constant_time_str_eq, hmac_sha256};

pub const DEFAULT_MAILFLOW_FROM: &str = "pedro@tenorio.fot.br";
pub const DEFAULT_RESEND_API_BASE_URL: &str = "https://api.resend.com";
pub const DEFAULT_WEBHOOK_TOLERANCE_SECS: i64 = 300;
pub const MAX_ATTACHMENT_BYTES: i64 = 10 * 1024 * 1024; // 10 MiB

#[derive(Clone)]
pub struct MailflowConfig {
    pub enabled: bool,
    pub send_enabled: bool,
    pub mock_mode: bool,
    pub from_email: String,
    pub resend_api_base_url: String,
    pub api_key: Option<String>,
    pub webhook_secret: Option<String>,
    pub webhook_tolerance_secs: i64,
}

impl fmt::Debug for MailflowConfig {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("MailflowConfig")
            .field("enabled", &self.enabled)
            .field("send_enabled", &self.send_enabled)
            .field("mock_mode", &self.mock_mode)
            .field("from_email", &self.from_email)
            .field("resend_api_base_url", &self.resend_api_base_url)
            .field("api_key", &self.api_key.as_ref().map(|_| "[REDACTED]"))
            .field(
                "webhook_secret",
                &self.webhook_secret.as_ref().map(|_| "[REDACTED]"),
            )
            .field("webhook_tolerance_secs", &self.webhook_tolerance_secs)
            .finish()
    }
}

impl Default for MailflowConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            send_enabled: false,
            mock_mode: true,
            from_email: DEFAULT_MAILFLOW_FROM.to_string(),
            resend_api_base_url: DEFAULT_RESEND_API_BASE_URL.to_string(),
            api_key: None,
            webhook_secret: None,
            webhook_tolerance_secs: DEFAULT_WEBHOOK_TOLERANCE_SECS,
        }
    }
}

fn env_bool(name: &str, default: bool) -> bool {
    match std::env::var(name) {
        Ok(val) => matches!(val.trim().to_ascii_lowercase().as_str(), "true" | "1"),
        Err(_) => default,
    }
}

fn env_non_empty(name: &str) -> Option<String> {
    std::env::var(name)
        .ok()
        .map(|v| v.trim().to_string())
        .filter(|v| !v.is_empty() && !v.starts_with("REPLACE_WITH_"))
}

impl MailflowConfig {
    pub fn from_env() -> Self {
        let tolerance = std::env::var("MAILFLOW_WEBHOOK_TOLERANCE_SECS")
            .ok()
            .and_then(|v| v.parse::<i64>().ok())
            .filter(|v| (30..=900).contains(v))
            .unwrap_or(DEFAULT_WEBHOOK_TOLERANCE_SECS);

        Self {
            enabled: env_bool("MAILFLOW_ENABLED", false),
            send_enabled: env_bool("MAILFLOW_SEND_ENABLED", false),
            mock_mode: env_bool("MAILFLOW_MOCK_MODE", true),
            from_email: env_non_empty("MAILFLOW_FROM_EMAIL")
                .unwrap_or_else(|| DEFAULT_MAILFLOW_FROM.to_string()),
            resend_api_base_url: env_non_empty("RESEND_API_BASE_URL")
                .unwrap_or_else(|| DEFAULT_RESEND_API_BASE_URL.to_string()),
            api_key: env_non_empty("RESEND_API_KEY"),
            webhook_secret: env_non_empty("RESEND_WEBHOOK_SECRET"),
            webhook_tolerance_secs: tolerance,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WebhookVerifyError {
    NotConfigured,
    InvalidSecret,
    MissingHeaders,
    InvalidTimestamp,
    TimestampOutOfTolerance,
    InvalidSignature,
}

impl WebhookVerifyError {
    pub fn reason_code(&self) -> &'static str {
        match self {
            WebhookVerifyError::NotConfigured => "webhook_secret_missing",
            WebhookVerifyError::InvalidSecret => "webhook_secret_invalid",
            WebhookVerifyError::MissingHeaders => "missing_svix_headers",
            WebhookVerifyError::InvalidTimestamp => "invalid_svix_timestamp",
            WebhookVerifyError::TimestampOutOfTolerance => "timestamp_out_of_tolerance",
            WebhookVerifyError::InvalidSignature => "invalid_svix_signature",
        }
    }
}

/// Decodes a standard RFC 4648 base64 string (strictly validates alphabet and padding).
pub fn base64_decode(input: &str) -> Result<Vec<u8>, &'static str> {
    let clean = input.trim();
    if clean.is_empty() || !clean.len().is_multiple_of(4) {
        return Err("invalid base64 length");
    }

    fn val(b: u8) -> Result<u8, &'static str> {
        match b {
            b'A'..=b'Z' => Ok(b - b'A'),
            b'a'..=b'z' => Ok(b - b'a' + 26),
            b'0'..=b'9' => Ok(b - b'0' + 52),
            b'+' => Ok(62),
            b'/' => Ok(63),
            _ => Err("invalid base64 character"),
        }
    }

    let bytes = clean.as_bytes();
    let mut out = Vec::with_capacity((bytes.len() / 4) * 3);
    for chunk in bytes.as_chunks::<4>().0 {
        let a = val(chunk[0])?;
        let b = val(chunk[1])?;
        if chunk[2] == b'=' {
            if chunk[3] != b'=' {
                return Err("invalid base64 padding");
            }
            out.push((a << 2) | (b >> 4));
        } else if chunk[3] == b'=' {
            let c = val(chunk[2])?;
            out.push((a << 2) | (b >> 4));
            out.push((b << 4) | (c >> 2));
        } else {
            let c = val(chunk[2])?;
            let d = val(chunk[3])?;
            out.push((a << 2) | (b >> 4));
            out.push((b << 4) | (c >> 2));
            out.push((c << 6) | d);
        }
    }
    Ok(out)
}

/// Encodes bytes as standard RFC 4648 base64 with `=` padding.
pub fn base64_encode(input: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(input.len().div_ceil(3) * 4);
    let mut i = 0;
    while i < input.len() {
        let b0 = input[i];
        let b1 = if i + 1 < input.len() { input[i + 1] } else { 0 };
        let b2 = if i + 2 < input.len() { input[i + 2] } else { 0 };

        out.push(TABLE[(b0 >> 2) as usize] as char);
        out.push(TABLE[(((b0 & 0x03) << 4) | (b1 >> 4)) as usize] as char);
        if i + 1 < input.len() {
            out.push(TABLE[(((b1 & 0x0f) << 2) | (b2 >> 6)) as usize] as char);
        } else {
            out.push('=');
        }
        if i + 2 < input.len() {
            out.push(TABLE[(b2 & 0x3f) as usize] as char);
        } else {
            out.push('=');
        }
        i += 3;
    }
    out
}

/// Decodes a Resend/Svix signing secret (`whsec_<base64>`).
pub fn decode_svix_secret(secret: &str) -> Result<Vec<u8>, WebhookVerifyError> {
    let trimmed = secret.trim();
    if trimmed.is_empty() {
        return Err(WebhookVerifyError::NotConfigured);
    }
    let b64 = trimmed.strip_prefix("whsec_").unwrap_or(trimmed);
    let decoded = base64_decode(b64).map_err(|_| WebhookVerifyError::InvalidSecret)?;
    if decoded.is_empty() {
        return Err(WebhookVerifyError::InvalidSecret);
    }
    Ok(decoded)
}

/// Computes a Svix v1 signature header (`v1,<base64>`) for testing and contract verification.
pub fn compute_svix_signature(
    secret: &str,
    svix_id: &str,
    svix_timestamp: &str,
    raw_body: &[u8],
) -> Result<String, WebhookVerifyError> {
    let key = decode_svix_secret(secret)?;
    let mut signed_content =
        Vec::with_capacity(svix_id.len() + svix_timestamp.len() + raw_body.len() + 2);
    signed_content.extend_from_slice(svix_id.as_bytes());
    signed_content.push(b'.');
    signed_content.extend_from_slice(svix_timestamp.as_bytes());
    signed_content.push(b'.');
    signed_content.extend_from_slice(raw_body);
    let mac = hmac_sha256(&key, &signed_content);
    Ok(format!("v1,{}", base64_encode(&mac)))
}

/// Verifies a Resend/Svix webhook request over exact raw bytes with timestamp tolerance and constant-time comparison.
pub fn verify_svix_webhook(
    secret: Option<&str>,
    svix_id: Option<&str>,
    svix_timestamp: Option<&str>,
    svix_signature: Option<&str>,
    raw_body: &[u8],
    now_unix_secs: i64,
    tolerance_secs: i64,
) -> Result<(), WebhookVerifyError> {
    let secret = secret
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or(WebhookVerifyError::NotConfigured)?;
    let key = decode_svix_secret(secret)?;

    let id = svix_id
        .map(str::trim)
        .filter(|s| !s.is_empty() && s.len() <= 256)
        .ok_or(WebhookVerifyError::MissingHeaders)?;
    let ts_raw = svix_timestamp
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or(WebhookVerifyError::MissingHeaders)?;
    let sig_header = svix_signature
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or(WebhookVerifyError::MissingHeaders)?;

    let ts = ts_raw
        .parse::<i64>()
        .map_err(|_| WebhookVerifyError::InvalidTimestamp)?;
    if (now_unix_secs - ts).abs() > tolerance_secs {
        return Err(WebhookVerifyError::TimestampOutOfTolerance);
    }

    let mut signed_content = Vec::with_capacity(id.len() + ts_raw.len() + raw_body.len() + 2);
    signed_content.extend_from_slice(id.as_bytes());
    signed_content.push(b'.');
    signed_content.extend_from_slice(ts_raw.as_bytes());
    signed_content.push(b'.');
    signed_content.extend_from_slice(raw_body);

    let expected_mac = hmac_sha256(&key, &signed_content);
    let mut matched = false;

    for token in sig_header.split_whitespace() {
        let Some((version, b64_sig)) = token.split_once(',') else {
            continue;
        };
        if version != "v1" {
            continue;
        }
        let Ok(provided_bytes) = base64_decode(b64_sig) else {
            continue;
        };
        if provided_bytes.len() == expected_mac.len()
            && bool::from(expected_mac.as_slice().ct_eq(provided_bytes.as_slice()))
        {
            matched = true;
        }
    }

    if matched {
        Ok(())
    } else {
        Err(WebhookVerifyError::InvalidSignature)
    }
}

/// Deterministic SHA-256 hex digest binding sender, all recipients, subject, body, and attachment metadata+content hashes for explicit human approval.
#[allow(clippy::too_many_arguments)]
pub fn compute_mail_approval_hash(
    from_email: &str,
    to_addresses: &[String],
    cc_addresses: &[String],
    bcc_addresses: &[String],
    subject: &str,
    body_text: &str,
    attachment_fingerprints: &[String],
) -> String {
    use std::fmt::Write;
    let mut canonical = String::new();
    canonical.push_str("mailflow-approval-v2\n");
    let _ = writeln!(canonical, "from:{}:{from_email}", from_email.len());
    for to in to_addresses {
        let _ = writeln!(canonical, "to:{}:{to}", to.len());
    }
    for cc in cc_addresses {
        let _ = writeln!(canonical, "cc:{}:{cc}", cc.len());
    }
    for bcc in bcc_addresses {
        let _ = writeln!(canonical, "bcc:{}:{bcc}", bcc.len());
    }
    let _ = writeln!(canonical, "subject:{}:{subject}", subject.len());
    let _ = writeln!(canonical, "body:{}:{body_text}", body_text.len());
    for att in attachment_fingerprints {
        let _ = writeln!(canonical, "att:{}:{att}", att.len());
    }
    let digest = Sha256::digest(canonical.as_bytes());
    hex::encode(digest)
}

/// Constant-time check that an outbound message matches its human-approved hash.
#[allow(clippy::too_many_arguments)]
pub fn verify_mail_approval_hash(
    from_email: &str,
    to_addresses: &[String],
    cc_addresses: &[String],
    bcc_addresses: &[String],
    subject: &str,
    body_text: &str,
    attachment_fingerprints: &[String],
    expected_hash: &str,
) -> bool {
    if expected_hash.len() != 64 {
        return false;
    }
    let computed = compute_mail_approval_hash(
        from_email,
        to_addresses,
        cc_addresses,
        bcc_addresses,
        subject,
        body_text,
        attachment_fingerprints,
    );
    constant_time_str_eq(&computed, expected_hash)
}

/// Sanitizes an untrusted webhook identifier before persisting to audit logs (printable ASCII, max 256 chars).
pub fn sanitize_svix_id(raw: &str) -> String {
    raw.trim()
        .chars()
        .filter(|c| c.is_ascii_graphic())
        .take(256)
        .collect()
}

/// Masks an email address for PII-free audit logs (keeps only domain hash prefix).
pub fn redact_email_for_log(addr: &str) -> String {
    let digest = Sha256::digest(addr.trim().to_ascii_lowercase().as_bytes());
    format!("sha256:{}", &hex::encode(digest)[..12])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn base64_roundtrip_and_svix_secret() {
        let samples: &[&[u8]] = &[
            b"",
            b"a",
            b"ab",
            b"abc",
            b"resend-test-key-bytes-32-chars!!",
        ];
        for s in samples {
            let enc = base64_encode(s);
            if s.is_empty() {
                assert_eq!(enc, "");
                continue;
            }
            let dec = base64_decode(&enc).expect("decode");
            assert_eq!(dec.as_slice(), *s);
        }
        assert!(base64_decode("not!valid").is_err());
    }

    #[test]
    fn debug_redacts_secrets() {
        let cfg = MailflowConfig {
            api_key: Some("re_syn_secret_123".to_string()),
            webhook_secret: Some("whsec_c3luX3NlY3JldF8xMjM=".to_string()),
            ..Default::default()
        };
        let dbg = format!("{cfg:?}");
        assert!(!dbg.contains("re_syn_secret_123"));
        assert!(!dbg.contains("whsec_c3luX3NlY3JldF8xMjM="));
        assert!(dbg.contains("[REDACTED]"));
    }
}
