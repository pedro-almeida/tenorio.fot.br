/*
[PT-BR]: Sanitizador de logs e coletor auditável garantindo que CPFs, e-mails, telefones e segredos nunca apareçam em logs.
[EN-GB]: Log redactor and auditable log sink guaranteeing CPFs, e-mails, phone numbers, and secrets never appear in logs.
[AI-CTX]:
@llm-context: Log redaction and structured audit sink at backend/src/public_booking/redaction.rs.
@llm-invariant: Scrubs configured secrets, Bearer/inchk tokens, 11-digit CPFs, e-mail addresses, and phone numbers before emitting or storing any log line.
@llm-security: Provides CapturedBookingLogSink so synthetic tests can assert zero PII or secret leakage across every code path.
*/

use std::sync::{Arc, Mutex};

use sha2::{Digest, Sha256};
use uuid::Uuid;

pub fn sha256_hex(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    hex::encode(digest)
}

/// Scrubs configured secret values, PEM private key blocks, API key/header prefixes,
/// e-mails (including key=value and compact JSON), formatted/spaced/raw CPFs, and phone numbers.
pub fn redact_sensitive_text(input: &str, configured_secrets: &[String]) -> String {
    let mut out = input.to_string();

    for secret in configured_secrets {
        let trimmed = secret.trim();
        if trimmed.len() >= 4 {
            out = out.replace(trimmed, "[REDACTED_SECRET]");
        }
    }

    out = redact_pem_blocks(&out);
    out = redact_kv_secret(&out, "private_key", "[REDACTED_PRIVATE_KEY]");
    out = redact_kv_secret(&out, "private_key_id", "[REDACTED_SECRET]");
    out = redact_kv_secret(&out, "x-api-key", "[REDACTED_API_KEY]");
    out = redact_kv_secret(&out, "x-autentique-signature", "[REDACTED_SIGNATURE]");
    out = redact_kv_secret(&out, "x-hub-signature-256", "[REDACTED_SIGNATURE]");
    out = redact_prefixed_token_ci(&out, "bearer ", "[REDACTED_BEARER]");
    out = redact_prefixed_token(&out, "inchk_", "[REDACTED_API_KEY]");
    out = redact_emails(&out);
    out = redact_digit_runs(&out);
    out
}

/// Redacts complete PEM private key blocks (both multi-line and JSON-escaped `\n`),
/// including truncated headers without an END marker.
fn redact_pem_blocks(input: &str) -> String {
    let mut result = String::with_capacity(input.len());
    let mut rest = input;
    while let Some(start) = rest.find("-----BEGIN ") {
        let after_begin = &rest[start..];
        let Some(header_end_rel) = after_begin.find("PRIVATE KEY-----") else {
            result.push_str(&rest[..start + "-----BEGIN ".len()]);
            rest = &rest[start + "-----BEGIN ".len()..];
            continue;
        };
        result.push_str(&rest[..start]);
        result.push_str("[REDACTED_PRIVATE_KEY]");
        let after_header = &after_begin[header_end_rel + "PRIVATE KEY-----".len()..];
        if let Some(end_marker) = after_header.find("PRIVATE KEY-----") {
            rest = &after_header[end_marker + "PRIVATE KEY-----".len()..];
        } else {
            let cut = after_header
                .find(['"', '\'', '}'])
                .unwrap_or(after_header.len());
            rest = &after_header[cut..];
        }
    }
    result.push_str(rest);
    result
}

/// Redacts secret values attached to a JSON or `key=value` / `key: value` label (case-insensitive).
fn redact_kv_secret(input: &str, key_lower: &str, replacement: &str) -> String {
    let mut result = String::with_capacity(input.len());
    let mut rest = input;
    while !rest.is_empty() {
        let rest_lower = rest.to_ascii_lowercase();
        let Some(pos) = rest_lower.find(key_lower) else {
            result.push_str(rest);
            break;
        };
        let after_key_idx = pos + key_lower.len();
        let bytes = rest.as_bytes();
        // Ensure we didn't match inside a longer identifier (e.g. `private_key_id` vs `private_key`).
        let before_ok =
            pos == 0 || !(bytes[pos - 1].is_ascii_alphanumeric() || bytes[pos - 1] == b'_');
        let after_ok = after_key_idx >= bytes.len()
            || !(bytes[after_key_idx].is_ascii_alphanumeric() || bytes[after_key_idx] == b'_');
        if !before_ok || !after_ok {
            result.push_str(&rest[..after_key_idx]);
            rest = &rest[after_key_idx..];
            continue;
        }

        // Scan optional closing quote + separator (`:` or `=`) + whitespace.
        let mut cursor = after_key_idx;
        if cursor < bytes.len() && matches!(bytes[cursor], b'"' | b'\'') {
            cursor += 1;
        }
        while cursor < bytes.len() && bytes[cursor].is_ascii_whitespace() {
            cursor += 1;
        }
        if cursor >= bytes.len() || !matches!(bytes[cursor], b':' | b'=') {
            result.push_str(&rest[..after_key_idx]);
            rest = &rest[after_key_idx..];
            continue;
        }
        cursor += 1; // consume `:` or `=`
        while cursor < bytes.len() && bytes[cursor].is_ascii_whitespace() {
            cursor += 1;
        }

        result.push_str(&rest[..cursor]);
        let value_rest = &rest[cursor..];
        if let Some(quote) = value_rest
            .chars()
            .next()
            .filter(|c| matches!(c, '"' | '\''))
        {
            result.push(quote);
            result.push_str(replacement);
            let after_open = &value_rest[quote.len_utf8()..];
            let mut end_idx = after_open.len();
            let mut escaped = false;
            for (idx, ch) in after_open.char_indices() {
                if escaped {
                    escaped = false;
                    continue;
                }
                if ch == '\\' {
                    escaped = true;
                    continue;
                }
                if ch == quote {
                    end_idx = idx;
                    break;
                }
            }
            if end_idx < after_open.len() {
                result.push(quote);
                rest = &after_open[end_idx + quote.len_utf8()..];
            } else {
                rest = "";
            }
        } else {
            result.push_str(replacement);
            let end_idx = value_rest
                .find(|c: char| {
                    c.is_whitespace() || matches!(c, '"' | '\'' | ',' | ';' | ')' | ']' | '}')
                })
                .unwrap_or(value_rest.len());
            rest = &value_rest[end_idx..];
        }
    }
    result
}

fn redact_prefixed_token(input: &str, prefix: &str, replacement: &str) -> String {
    let mut result = String::with_capacity(input.len());
    let mut rest = input;
    while let Some(pos) = rest.find(prefix) {
        result.push_str(&rest[..pos]);
        result.push_str(replacement);
        let after_prefix = &rest[pos + prefix.len()..];
        let end = after_prefix
            .find(|c: char| {
                c.is_whitespace() || matches!(c, '"' | '\'' | ',' | ';' | ')' | ']' | '}')
            })
            .unwrap_or(after_prefix.len());
        rest = &after_prefix[end..];
    }
    result.push_str(rest);
    result
}

fn redact_prefixed_token_ci(input: &str, prefix_lower: &str, replacement: &str) -> String {
    let mut result = String::with_capacity(input.len());
    let mut rest = input;
    while !rest.is_empty() {
        let lower = rest.to_ascii_lowercase();
        let Some(pos) = lower.find(prefix_lower) else {
            result.push_str(rest);
            break;
        };
        result.push_str(&rest[..pos]);
        result.push_str(replacement);
        let after_prefix = &rest[pos + prefix_lower.len()..];
        let end = after_prefix
            .find(|c: char| {
                c.is_whitespace() || matches!(c, '"' | '\'' | ',' | ';' | ')' | ']' | '}')
            })
            .unwrap_or(after_prefix.len());
        rest = &after_prefix[end..];
    }
    result
}

fn is_email_local_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '%' | '+' | '-')
}

fn is_email_domain_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || matches!(c, '.' | '-')
}

/// Redacts email substrings in plain text, `key=email` pairs, and compact JSON payloads.
fn redact_emails(input: &str) -> String {
    let bytes = input.as_bytes();
    let len = bytes.len();
    let mut out = String::with_capacity(len);
    let mut last_copied = 0usize;
    let mut i = 0usize;

    while i < len {
        if bytes[i] == b'@' {
            let mut local_start = i;
            while local_start > last_copied && is_email_local_char(bytes[local_start - 1] as char) {
                local_start -= 1;
            }
            let mut domain_end = i + 1;
            while domain_end < len && is_email_domain_char(bytes[domain_end] as char) {
                domain_end += 1;
            }
            while domain_end > i + 1 && bytes[domain_end - 1] == b'.' {
                domain_end -= 1;
            }
            let local = &input[local_start..i];
            let domain = &input[i + 1..domain_end];
            let valid_domain = !domain.is_empty()
                && domain.contains('.')
                && !domain.starts_with('.')
                && !domain.ends_with('.');
            if !local.is_empty() && valid_domain {
                out.push_str(&input[last_copied..local_start]);
                out.push_str("[REDACTED_EMAIL]");
                last_copied = domain_end;
                i = domain_end;
                continue;
            }
        }
        i += 1;
    }

    out.push_str(&input[last_copied..]);
    out
}

fn is_uuid_at(chars: &[char], start: usize) -> bool {
    if start + 36 > chars.len() {
        return false;
    }
    if start > 0 && chars[start - 1].is_ascii_alphanumeric() {
        return false;
    }
    if start + 36 < chars.len() && chars[start + 36].is_ascii_alphanumeric() {
        return false;
    }
    for offset in 0..36 {
        let ch = chars[start + offset];
        if matches!(offset, 8 | 13 | 18 | 23) {
            if ch != '-' {
                return false;
            }
        } else if !ch.is_ascii_hexdigit() {
            return false;
        }
    }
    true
}

/// Redacts any contiguous run of digits (allowing `.`, `-`, `(`, `)`, `+`, and single spaces inside)
/// that contains 8 to 15 ASCII digits (covering 11-digit CPFs and 10/11/13-digit phone numbers),
/// while preserving UUIDs, ISO dates (`YYYY-MM-DD`), ISO timestamps, and short integers.
fn redact_digit_runs(input: &str) -> String {
    let chars: Vec<char> = input.chars().collect();
    let len = chars.len();
    let mut out = String::with_capacity(input.len());
    let mut i = 0;

    while i < len {
        if is_uuid_at(&chars, i) {
            for &ch in &chars[i..i + 36] {
                out.push(ch);
            }
            i += 36;
            continue;
        }
        let starts_candidate = chars[i].is_ascii_digit()
            || (matches!(chars[i], '+' | '(') && i + 1 < len && chars[i + 1].is_ascii_digit());
        if starts_candidate {
            // Check if this digit run is part of a hex/UUID or identifier token
            let prev_is_hex_or_alpha =
                i > 0 && (chars[i - 1].is_ascii_alphabetic() || chars[i - 1] == '_');
            let mut j = i;
            let mut digit_count = 0usize;
            let mut has_colon_or_t = false;
            while j < len {
                let c = chars[j];
                if c.is_ascii_digit() {
                    digit_count += 1;
                    j += 1;
                } else if matches!(c, '.' | '-' | '(' | ')' | '+') {
                    j += 1;
                } else if c == ' '
                    && j + 1 < len
                    && (chars[j + 1].is_ascii_digit() || chars[j + 1] == '(')
                {
                    // Allow single space separating phone/CPF digit groups (e.g. "+55 88 99123-4567").
                    j += 1;
                } else if matches!(c, ':' | 'T' | 'Z') {
                    has_colon_or_t = true;
                    break;
                } else {
                    break;
                }
            }
            let next_is_hex_or_alpha =
                j < len && (chars[j].is_ascii_alphabetic() || chars[j] == '_');

            // Trim trailing punctuation/spaces from candidate slice
            while j > i && !chars[j - 1].is_ascii_digit() && chars[j - 1] != ')' {
                j -= 1;
            }

            let slice: String = chars[i..j].iter().collect();
            let looks_like_iso_date = slice.len() == 10
                && slice.as_bytes().get(4) == Some(&b'-')
                && slice.as_bytes().get(7) == Some(&b'-');

            if !prev_is_hex_or_alpha
                && !next_is_hex_or_alpha
                && !has_colon_or_t
                && !looks_like_iso_date
                && (8..=15).contains(&digit_count)
            {
                if digit_count == 11 {
                    out.push_str("[REDACTED_CPF_OR_PHONE]");
                } else {
                    out.push_str("[REDACTED_NUMBER]");
                }
                i = j;
                continue;
            }
        }
        out.push(chars[i]);
        i += 1;
    }

    out
}

pub trait BookingLogSink: Send + Sync {
    fn record(&self, line: String);
}

#[derive(Default)]
pub struct StderrBookingLogSink;

impl BookingLogSink for StderrBookingLogSink {
    fn record(&self, line: String) {
        eprintln!("{line}");
    }
}

#[derive(Clone, Default)]
pub struct CapturedBookingLogSink {
    lines: Arc<Mutex<Vec<String>>>,
}

impl CapturedBookingLogSink {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn snapshot(&self) -> Vec<String> {
        self.lines
            .lock()
            .map(|guard| guard.clone())
            .unwrap_or_default()
    }

    pub fn joined(&self) -> String {
        self.snapshot().join("\n")
    }
}

impl BookingLogSink for CapturedBookingLogSink {
    fn record(&self, line: String) {
        if let Ok(mut guard) = self.lines.lock() {
            guard.push(line);
        }
    }
}

#[derive(Clone)]
pub struct BookingLogger {
    sink: Arc<dyn BookingLogSink>,
    secrets: Arc<Vec<String>>,
}

impl Default for BookingLogger {
    fn default() -> Self {
        Self {
            sink: Arc::new(StderrBookingLogSink),
            secrets: Arc::new(Vec::new()),
        }
    }
}

impl BookingLogger {
    pub fn new(sink: Arc<dyn BookingLogSink>, secrets: Vec<String>) -> Self {
        let filtered: Vec<String> = secrets
            .into_iter()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .collect();
        Self {
            sink,
            secrets: Arc::new(filtered),
        }
    }

    pub fn info(&self, event: &str, booking_id: Option<Uuid>, detail: &str) {
        self.emit("INFO", event, booking_id, detail);
    }

    pub fn warn(&self, event: &str, booking_id: Option<Uuid>, detail: &str) {
        self.emit("WARN", event, booking_id, detail);
    }

    pub fn alert(&self, event: &str, booking_id: Option<Uuid>, detail: &str) {
        self.emit("ALERT", event, booking_id, detail);
    }

    fn emit(&self, level: &str, event: &str, booking_id: Option<Uuid>, detail: &str) {
        let safe_detail = redact_sensitive_text(detail, &self.secrets);
        let id_str = booking_id
            .map(|id| id.to_string())
            .unwrap_or_else(|| "none".to_string());
        let line = format!(
            "[public_booking][{level}] event={event} booking_id={id_str} detail={safe_detail}"
        );
        self.sink.record(line);
    }
}
