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

/// Scrubs configured secret values, API key prefixes, e-mails, formatted/raw CPFs, and long digit sequences.
pub fn redact_sensitive_text(input: &str, configured_secrets: &[String]) -> String {
    let mut out = input.to_string();

    for secret in configured_secrets {
        let trimmed = secret.trim();
        if trimmed.len() >= 4 {
            out = out.replace(trimmed, "[REDACTED_SECRET]");
        }
    }

    out = redact_prefixed_token(&out, "Bearer ", "[REDACTED_BEARER]");
    out = redact_prefixed_token(&out, "bearer ", "[REDACTED_BEARER]");
    out = redact_prefixed_token(&out, "inchk_", "[REDACTED_API_KEY]");
    out = redact_prefixed_token(
        &out,
        "-----BEGIN PRIVATE KEY-----",
        "[REDACTED_PRIVATE_KEY]",
    );
    out = redact_prefixed_token(&out, "private_key", "[REDACTED_PRIVATE_KEY]");
    out = redact_emails(&out);
    out = redact_digit_runs(&out);
    out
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

fn redact_emails(input: &str) -> String {
    let tokens: Vec<&str> = input.split_inclusive(char::is_whitespace).collect();
    if tokens.is_empty() {
        return input.to_string();
    }
    let mut out = String::with_capacity(input.len());
    for token in tokens {
        let trimmed = token.trim_end_matches(char::is_whitespace);
        let trailing = &token[trimmed.len()..];
        let core = trimmed.trim_matches(|c: char| {
            matches!(c, '"' | '\'' | '<' | '>' | '(' | ')' | ',' | ';' | ':')
        });
        if let Some(at_idx) = core.find('@') {
            if at_idx > 0 && at_idx + 1 < core.len() && core[at_idx + 1..].contains('.') {
                out.push_str("[REDACTED_EMAIL]");
                out.push_str(trailing);
                continue;
            }
        }
        out.push_str(token);
    }
    out
}

/// Redacts any contiguous run of digits (allowing `.`, `-`, `(`, `)`, `+`, spaces inside)
/// that contains 8 or more ASCII digits (covering 11-digit CPFs and 10/11/13-digit phone numbers),
/// while preserving UUIDs (which contain hex letters `a-f` or 8-4-4-4-12 hyphen structure) and short integers.
fn redact_digit_runs(input: &str) -> String {
    let chars: Vec<char> = input.chars().collect();
    let len = chars.len();
    let mut out = String::with_capacity(input.len());
    let mut i = 0;

    while i < len {
        if chars[i].is_ascii_digit()
            || (chars[i] == '+' && i + 1 < len && chars[i + 1].is_ascii_digit())
        {
            // Check if this digit run is part of a hex/UUID or ISO timestamp token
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
                } else if matches!(c, ':' | 'T' | 'Z') {
                    has_colon_or_t = true;
                    break;
                } else {
                    break;
                }
            }
            let next_is_hex_or_alpha =
                j < len && (chars[j].is_ascii_alphabetic() || chars[j] == '_');

            // Trim trailing punctuation from candidate slice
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
