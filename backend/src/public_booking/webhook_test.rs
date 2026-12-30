/*
[PT-BR]: Endpoint de teste isolado POST /api/booking/webhooks/autentique-test/{secret} (default-OFF, stateless, sem DB/provider/log de segredo ou payload).
[EN-GB]: Isolated test endpoint POST /api/booking/webhooks/autentique-test/{secret} (default-OFF, stateless, zero DB/provider calls, zero secret/payload logging).
[AI-CTX]:
@llm-context: Stateless webhook test handler at backend/src/public_booking/webhook_test.rs.
@llm-invariant: AUTENTIQUE_WEBHOOK_TEST_ENABLED defaults to false (only exact "true" enables); every rejection returns the identical generic 404 JSON response; zero DB writes, zero provider/service calls, zero secrets/payload/PII logged or stored.
@llm-security: Validates 64-hex (32-byte) path secret in constant time via subtle::ConstantTimeEq; enforces 64 KiB body limit before JSON parse; applies bounded in-memory per-IP (10/60s) and global (30/60s) rate limits without trusting X-Forwarded-For; optional HMAC-SHA256 telemetry never rejects.
*/

use std::collections::{HashMap, VecDeque};
use std::fmt;
use std::net::SocketAddr;
use std::sync::{Arc, Mutex};

use axum::body::{to_bytes, Body};
use axum::extract::{ConnectInfo, Path, Request};
use axum::http::{header, HeaderMap, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::post;
use axum::{Extension, Router};
use chrono::{DateTime, Duration, Utc};
use serde_json::Value;
use sha2::{Digest, Sha256};
use subtle::ConstantTimeEq;
use zeroize::Zeroizing;

use crate::public_booking::providers::hmac_sha256;

pub const AUTENTIQUE_WEBHOOK_TEST_PATH: &str = "/api/booking/webhooks/autentique-test/{secret}";
pub const MAX_BODY_BYTES: usize = 65_536;
pub const RATE_LIMIT_WINDOW_SECS: i64 = 60;
pub const MAX_PER_IP_ATTEMPTS: usize = 10;
pub const MAX_GLOBAL_ATTEMPTS: usize = 30;
pub const MAX_RATE_LIMIT_IPS: usize = 4_096;
/// Dedup entries expire after 5 minutes (300 seconds) and are capped at 1024 hashes.
pub const DEDUP_TTL_SECS: i64 = 300;
pub const MAX_DEDUP_ENTRIES: usize = 1_024;

const GENERIC_NOT_FOUND_BODY: &str = r#"{"error":"not_found"}"#;
const OK_BODY: &str = r#"{"status":"ok"}"#;
const DUPLICATE_BODY: &str = r#"{"status":"duplicate"}"#;

pub type ClockFn = Arc<dyn Fn() -> DateTime<Utc> + Send + Sync>;

#[derive(Clone)]
pub struct WebhookTestConfig {
    pub enabled: bool,
    pub path_secret: Option<Zeroizing<[u8; 32]>>,
    pub hmac_secret: Option<Zeroizing<Vec<u8>>>,
}

impl fmt::Debug for WebhookTestConfig {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("WebhookTestConfig")
            .field("enabled", &self.enabled)
            .field("path_secret_configured", &self.path_secret.is_some())
            .field("hmac_secret_configured", &self.hmac_secret.is_some())
            .finish()
    }
}

impl Default for WebhookTestConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            path_secret: None,
            hmac_secret: None,
        }
    }
}

impl WebhookTestConfig {
    pub fn from_env() -> Self {
        let enabled = std::env::var("AUTENTIQUE_WEBHOOK_TEST_ENABLED")
            .ok()
            .as_deref()
            == Some("true");
        let path_secret = std::env::var("AUTENTIQUE_WEBHOOK_TEST_SECRET")
            .ok()
            .and_then(|raw| decode_hex_32(&raw))
            .map(Zeroizing::new);
        let hmac_secret = std::env::var("AUTENTIQUE_WEBHOOK_SECRET")
            .ok()
            .filter(|raw| !raw.is_empty() && !raw.starts_with("REPLACE_WITH_"))
            .map(|raw| Zeroizing::new(raw.into_bytes()));
        Self {
            enabled,
            path_secret,
            hmac_secret,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HmacStatus {
    Valid,
    Invalid,
    Absent,
    Unconfigured,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DedupEntry {
    pub body_sha256: [u8; 32],
    pub last_seen_at: DateTime<Utc>,
    pub count: u64,
}

#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct WebhookTestTelemetry {
    pub accepted: u64,
    pub duplicate: u64,
    pub rejected: u64,
    pub last_timestamp: Option<DateTime<Utc>>,
    pub last_body_len: Option<usize>,
    pub hmac_valid: u64,
    pub hmac_invalid: u64,
    pub hmac_absent: u64,
    pub hmac_unconfigured: u64,
}

impl WebhookTestTelemetry {
    fn record_hmac(&mut self, status: HmacStatus) {
        match status {
            HmacStatus::Valid => self.hmac_valid += 1,
            HmacStatus::Invalid => self.hmac_invalid += 1,
            HmacStatus::Absent => self.hmac_absent += 1,
            HmacStatus::Unconfigured => self.hmac_unconfigured += 1,
        }
    }
}

#[derive(Default)]
struct InnerState {
    global_attempts: VecDeque<DateTime<Utc>>,
    per_ip_attempts: HashMap<String, VecDeque<DateTime<Utc>>>,
    dedup: HashMap<[u8; 32], DedupEntry>,
    telemetry: WebhookTestTelemetry,
}

#[derive(Clone)]
pub struct WebhookTestState {
    config: Arc<WebhookTestConfig>,
    clock: ClockFn,
    inner: Arc<Mutex<InnerState>>,
}

impl fmt::Debug for WebhookTestState {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let telemetry = self.inner.lock().map(|guard| guard.telemetry.clone()).ok();
        f.debug_struct("WebhookTestState")
            .field("config", &self.config)
            .field("telemetry", &telemetry)
            .finish()
    }
}

impl WebhookTestState {
    pub fn from_env() -> Self {
        Self::new(WebhookTestConfig::from_env(), Arc::new(Utc::now))
    }

    pub fn new(config: WebhookTestConfig, clock: ClockFn) -> Self {
        Self {
            config: Arc::new(config),
            clock,
            inner: Arc::new(Mutex::new(InnerState::default())),
        }
    }

    #[cfg(test)]
    pub fn telemetry_snapshot(&self) -> WebhookTestTelemetry {
        self.inner
            .lock()
            .expect("webhook test state lock")
            .telemetry
            .clone()
    }

    #[cfg(test)]
    pub fn dedup_snapshot(&self) -> Vec<DedupEntry> {
        self.inner
            .lock()
            .expect("webhook test state lock")
            .dedup
            .values()
            .copied()
            .collect()
    }

    fn record_rejection(&self) {
        if let Ok(mut guard) = self.inner.lock() {
            guard.telemetry.rejected += 1;
        }
    }

    fn check_and_record_rate_limit(&self, client_ip: &str, now: DateTime<Utc>) -> bool {
        let Ok(mut guard) = self.inner.lock() else {
            return false;
        };
        let window = Duration::seconds(RATE_LIMIT_WINDOW_SECS);
        while let Some(front) = guard.global_attempts.front() {
            if now.signed_duration_since(*front) >= window {
                guard.global_attempts.pop_front();
            } else {
                break;
            }
        }
        if guard.global_attempts.len() >= MAX_GLOBAL_ATTEMPTS {
            guard.telemetry.rejected += 1;
            return false;
        }

        if !guard.per_ip_attempts.contains_key(client_ip)
            && guard.per_ip_attempts.len() >= MAX_RATE_LIMIT_IPS
        {
            guard.per_ip_attempts.retain(|_, attempts| {
                while let Some(front) = attempts.front() {
                    if now.signed_duration_since(*front) >= window {
                        attempts.pop_front();
                    } else {
                        break;
                    }
                }
                !attempts.is_empty()
            });
            if guard.per_ip_attempts.len() >= MAX_RATE_LIMIT_IPS {
                guard.telemetry.rejected += 1;
                return false;
            }
        }

        let ip_attempts = guard
            .per_ip_attempts
            .entry(client_ip.to_string())
            .or_default();
        while let Some(front) = ip_attempts.front() {
            if now.signed_duration_since(*front) >= window {
                ip_attempts.pop_front();
            } else {
                break;
            }
        }
        if ip_attempts.len() >= MAX_PER_IP_ATTEMPTS {
            guard.telemetry.rejected += 1;
            return false;
        }

        ip_attempts.push_back(now);
        guard.global_attempts.push_back(now);
        true
    }

    fn record_delivery(
        &self,
        body_sha256: [u8; 32],
        body_len: usize,
        hmac_status: HmacStatus,
        now: DateTime<Utc>,
    ) -> bool {
        let Ok(mut guard) = self.inner.lock() else {
            return false;
        };
        let ttl = Duration::seconds(DEDUP_TTL_SECS);
        guard
            .dedup
            .retain(|_, entry| now.signed_duration_since(entry.last_seen_at) < ttl);

        let is_duplicate = if let Some(entry) = guard.dedup.get_mut(&body_sha256) {
            entry.last_seen_at = now;
            entry.count += 1;
            true
        } else {
            if guard.dedup.len() >= MAX_DEDUP_ENTRIES {
                if let Some(oldest_key) = guard
                    .dedup
                    .iter()
                    .min_by_key(|(_, entry)| entry.last_seen_at)
                    .map(|(key, _)| *key)
                {
                    guard.dedup.remove(&oldest_key);
                }
            }
            guard.dedup.insert(
                body_sha256,
                DedupEntry {
                    body_sha256,
                    last_seen_at: now,
                    count: 1,
                },
            );
            false
        };

        if is_duplicate {
            guard.telemetry.duplicate += 1;
        } else {
            guard.telemetry.accepted += 1;
        }
        guard.telemetry.last_timestamp = Some(now);
        guard.telemetry.last_body_len = Some(body_len);
        guard.telemetry.record_hmac(hmac_status);
        is_duplicate
    }
}

pub fn webhook_test_routes(state: WebhookTestState) -> Router {
    webhook_test_routes_with_state(state)
}

pub fn webhook_test_routes_with_state<S>(state: WebhookTestState) -> Router<S>
where
    S: Clone + Send + Sync + 'static,
{
    Router::new()
        .route(
            AUTENTIQUE_WEBHOOK_TEST_PATH,
            post(handle_webhook_test).fallback(generic_not_found),
        )
        .layer(Extension(state))
}

pub async fn generic_not_found() -> Response {
    json_response(StatusCode::NOT_FOUND, GENERIC_NOT_FOUND_BODY)
}

fn json_response(status: StatusCode, body: &'static str) -> Response {
    let mut resp = (status, body).into_response();
    let headers = resp.headers_mut();
    headers.insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("application/json"),
    );
    headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    headers.insert(
        header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    );
    resp
}

fn decode_hex_32(raw: &str) -> Option<[u8; 32]> {
    if raw.len() != 64 || !raw.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let decoded = hex::decode(raw).ok()?;
    decoded.try_into().ok()
}

fn decode_lowercase_hex_32(raw: &str) -> Option<[u8; 32]> {
    if raw.len() != 64
        || !raw
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
    {
        return None;
    }
    let decoded = hex::decode(raw).ok()?;
    decoded.try_into().ok()
}

fn is_allowed_json_content_type(headers: &HeaderMap) -> bool {
    let Some(raw) = headers
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
    else {
        return false;
    };
    let mut parts = raw.split(';');
    let Some(media_type) = parts.next().map(str::trim) else {
        return false;
    };
    if !media_type.eq_ignore_ascii_case("application/json") {
        return false;
    }
    match (parts.next(), parts.next()) {
        (None, None) => true,
        (Some(param), None) => {
            let Some((key, val)) = param.trim().split_once('=') else {
                return false;
            };
            key.trim().eq_ignore_ascii_case("charset")
                && val.trim().trim_matches('"').eq_ignore_ascii_case("utf-8")
        }
        _ => false,
    }
}

fn evaluate_optional_hmac(
    headers: &HeaderMap,
    raw_body: &[u8],
    hmac_secret: Option<&[u8]>,
) -> HmacStatus {
    let Some(sig_raw) = headers
        .get("x-autentique-signature")
        .and_then(|v| v.to_str().ok())
        .filter(|s| !s.is_empty())
    else {
        return HmacStatus::Absent;
    };
    let Some(secret) = hmac_secret else {
        return HmacStatus::Unconfigured;
    };
    let Some(provided) = decode_lowercase_hex_32(sig_raw) else {
        return HmacStatus::Invalid;
    };
    let expected = hmac_sha256(secret, raw_body);
    if bool::from(expected.as_slice().ct_eq(provided.as_slice())) {
        HmacStatus::Valid
    } else {
        HmacStatus::Invalid
    }
}

fn extract_client_ip(req: &Request<Body>) -> String {
    req.extensions()
        .get::<ConnectInfo<SocketAddr>>()
        .map(|ci| ci.0.ip().to_string())
        .unwrap_or_else(|| "unknown".to_string())
}

async fn handle_webhook_test(
    Extension(state): Extension<WebhookTestState>,
    Path(path_secret): Path<String>,
    req: Request<Body>,
) -> Response {
    if !state.config.enabled {
        state.record_rejection();
        return generic_not_found().await;
    }

    let Some(expected_secret) = state.config.path_secret.as_ref() else {
        state.record_rejection();
        return generic_not_found().await;
    };

    let now = (state.clock)();
    let client_ip = extract_client_ip(&req);
    if !state.check_and_record_rate_limit(&client_ip, now) {
        return generic_not_found().await;
    }

    let Some(provided_secret) = decode_hex_32(&path_secret) else {
        state.record_rejection();
        return generic_not_found().await;
    };
    if !bool::from(expected_secret.as_slice().ct_eq(provided_secret.as_slice())) {
        state.record_rejection();
        return generic_not_found().await;
    }

    let (parts, body) = req.into_parts();
    if !is_allowed_json_content_type(&parts.headers) {
        state.record_rejection();
        return generic_not_found().await;
    }

    if let Some(cl) = parts
        .headers
        .get(header::CONTENT_LENGTH)
        .and_then(|v| v.to_str().ok())
        .and_then(|s| s.trim().parse::<usize>().ok())
    {
        if cl > MAX_BODY_BYTES {
            state.record_rejection();
            return generic_not_found().await;
        }
    }

    let Ok(raw_body) = to_bytes(body, MAX_BODY_BYTES).await else {
        state.record_rejection();
        return generic_not_found().await;
    };

    let Ok(parsed) = serde_json::from_slice::<Value>(&raw_body) else {
        state.record_rejection();
        return generic_not_found().await;
    };
    if !parsed.is_object() {
        state.record_rejection();
        return generic_not_found().await;
    }

    let hmac_status = evaluate_optional_hmac(
        &parts.headers,
        &raw_body,
        state.config.hmac_secret.as_deref().map(Vec::as_slice),
    );
    let body_sha256: [u8; 32] = Sha256::digest(&raw_body).into();
    let is_duplicate = state.record_delivery(body_sha256, raw_body.len(), hmac_status, now);

    if is_duplicate {
        json_response(StatusCode::OK, DUPLICATE_BODY)
    } else {
        json_response(StatusCode::OK, OK_BODY)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::http::Method;
    use http_body_util::BodyExt;
    use std::net::Ipv4Addr;
    use tower::ServiceExt;

    const DUMMY_PATH_SECRET_HEX: &str =
        "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";
    const WRONG_PATH_SECRET_HEX: &str =
        "fedcba9876543210fedcba9876543210fedcba9876543210fedcba9876543210";
    const DUMMY_HMAC_SECRET: &[u8] = b"dummy-hmac-secret-for-webhook-test";
    const SAMPLE_OBJECT_JSON: &str = r#"{"event":"synthetic_ping","ok":true}"#;

    fn fixed_clock(ts: DateTime<Utc>) -> ClockFn {
        Arc::new(move || ts)
    }

    fn base_time() -> DateTime<Utc> {
        DateTime::parse_from_rfc3339("2026-12-30T12:00:00Z")
            .expect("valid timestamp")
            .with_timezone(&Utc)
    }

    fn enabled_state(hmac_secret: Option<&[u8]>, clock: ClockFn) -> WebhookTestState {
        let secret_bytes = decode_hex_32(DUMMY_PATH_SECRET_HEX).expect("valid dummy hex");
        WebhookTestState::new(
            WebhookTestConfig {
                enabled: true,
                path_secret: Some(Zeroizing::new(secret_bytes)),
                hmac_secret: hmac_secret.map(|s| Zeroizing::new(s.to_vec())),
            },
            clock,
        )
    }

    fn build_request(
        method: Method,
        secret: &str,
        content_type: Option<&str>,
        body: impl Into<Body>,
        ip: Option<[u8; 4]>,
        sig: Option<&str>,
    ) -> Request<Body> {
        let mut builder = Request::builder()
            .method(method)
            .uri(format!("/api/booking/webhooks/autentique-test/{secret}"));
        if let Some(ct) = content_type {
            builder = builder.header(header::CONTENT_TYPE, ct);
        }
        if let Some(signature) = sig {
            builder = builder.header("x-autentique-signature", signature);
        }
        let mut req = builder.body(body.into()).expect("build request");
        if let Some(octets) = ip {
            req.extensions_mut().insert(ConnectInfo(SocketAddr::from((
                Ipv4Addr::from(octets),
                4000,
            ))));
        }
        req
    }

    async fn read_response(resp: Response) -> (StatusCode, HeaderMap, String) {
        let status = resp.status();
        let headers = resp.headers().clone();
        let bytes = resp
            .into_body()
            .collect()
            .await
            .expect("collect body")
            .to_bytes();
        let text = String::from_utf8(bytes.to_vec()).expect("utf8 body");
        (status, headers, text)
    }

    fn assert_generic_404(status: StatusCode, headers: &HeaderMap, body: &str) {
        assert_eq!(status, StatusCode::NOT_FOUND);
        assert_eq!(body, GENERIC_NOT_FOUND_BODY);
        assert_eq!(
            headers
                .get(header::CONTENT_TYPE)
                .and_then(|v| v.to_str().ok()),
            Some("application/json")
        );
        assert_eq!(
            headers
                .get(header::CACHE_CONTROL)
                .and_then(|v| v.to_str().ok()),
            Some("no-store")
        );
        assert_eq!(
            headers
                .get(header::X_CONTENT_TYPE_OPTIONS)
                .and_then(|v| v.to_str().ok()),
            Some("nosniff")
        );
    }

    #[tokio::test]
    async fn test1_gate_false_returns_generic_404_even_when_valid() {
        let secret_bytes = decode_hex_32(DUMMY_PATH_SECRET_HEX).expect("valid hex");
        let state = WebhookTestState::new(
            WebhookTestConfig {
                enabled: false,
                path_secret: Some(Zeroizing::new(secret_bytes)),
                hmac_secret: None,
            },
            fixed_clock(base_time()),
        );
        let app = webhook_test_routes(state.clone());
        let req = build_request(
            Method::POST,
            DUMMY_PATH_SECRET_HEX,
            Some("application/json"),
            SAMPLE_OBJECT_JSON,
            Some([198, 51, 100, 1]),
            None,
        );
        let (status, headers, body) = read_response(app.oneshot(req).await.unwrap()).await;
        assert_generic_404(status, &headers, &body);
        assert_eq!(state.telemetry_snapshot().accepted, 0);
        assert!(state.dedup_snapshot().is_empty());
    }

    #[tokio::test]
    async fn test2_missing_or_invalid_env_secret_returns_generic_404() {
        assert!(decode_hex_32("").is_none());
        assert!(decode_hex_32("abcd").is_none());
        assert!(decode_hex_32(&"g".repeat(64)).is_none());
        assert!(decode_hex_32(&format!("{DUMMY_PATH_SECRET_HEX}0")).is_none());

        let state = WebhookTestState::new(
            WebhookTestConfig {
                enabled: true,
                path_secret: None,
                hmac_secret: None,
            },
            fixed_clock(base_time()),
        );
        let app = webhook_test_routes(state.clone());
        let req = build_request(
            Method::POST,
            DUMMY_PATH_SECRET_HEX,
            Some("application/json"),
            SAMPLE_OBJECT_JSON,
            Some([198, 51, 100, 2]),
            None,
        );
        let (status, headers, body) = read_response(app.oneshot(req).await.unwrap()).await;
        assert_generic_404(status, &headers, &body);
        assert_eq!(state.telemetry_snapshot().accepted, 0);
    }

    #[tokio::test]
    async fn test3_wrong_or_malformed_path_secret_returns_identical_generic_404() {
        let state = enabled_state(None, fixed_clock(base_time()));
        let app = webhook_test_routes(state.clone());
        for bad_secret in [WRONG_PATH_SECRET_HEX, "short", "zz"] {
            let req = build_request(
                Method::POST,
                bad_secret,
                Some("application/json"),
                SAMPLE_OBJECT_JSON,
                Some([198, 51, 100, 3]),
                None,
            );
            let (status, headers, body) =
                read_response(app.clone().oneshot(req).await.unwrap()).await;
            assert_generic_404(status, &headers, &body);
        }
        let get_req = build_request(
            Method::GET,
            DUMMY_PATH_SECRET_HEX,
            None,
            Body::empty(),
            Some([198, 51, 100, 3]),
            None,
        );
        let (status, headers, body) = read_response(app.oneshot(get_req).await.unwrap()).await;
        assert_generic_404(status, &headers, &body);
        assert_eq!(state.telemetry_snapshot().accepted, 0);
    }

    #[tokio::test]
    async fn test4_valid_secret_and_json_object_returns_200_ok_without_state_change() {
        let now = base_time();
        let state = enabled_state(None, fixed_clock(now));
        let app = webhook_test_routes(state.clone());
        let req = build_request(
            Method::POST,
            DUMMY_PATH_SECRET_HEX,
            Some("application/json; charset=utf-8"),
            SAMPLE_OBJECT_JSON,
            Some([198, 51, 100, 4]),
            None,
        );
        let (status, headers, body) = read_response(app.oneshot(req).await.unwrap()).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(body, OK_BODY);
        assert_eq!(
            headers
                .get(header::CONTENT_TYPE)
                .and_then(|v| v.to_str().ok()),
            Some("application/json")
        );
        let tel = state.telemetry_snapshot();
        assert_eq!(tel.accepted, 1);
        assert_eq!(tel.duplicate, 0);
        assert_eq!(tel.rejected, 0);
        assert_eq!(tel.last_timestamp, Some(now));
        assert_eq!(tel.last_body_len, Some(SAMPLE_OBJECT_JSON.len()));
        assert_eq!(tel.hmac_absent, 1);
    }

    #[tokio::test]
    async fn test5_non_json_content_type_returns_generic_404() {
        let state = enabled_state(None, fixed_clock(base_time()));
        let app = webhook_test_routes(state.clone());
        for ct in [
            None,
            Some("text/plain"),
            Some("application/x-www-form-urlencoded"),
            Some("application/json; charset=latin1"),
        ] {
            let req = build_request(
                Method::POST,
                DUMMY_PATH_SECRET_HEX,
                ct,
                SAMPLE_OBJECT_JSON,
                Some([198, 51, 100, 5]),
                None,
            );
            let (status, headers, body) =
                read_response(app.clone().oneshot(req).await.unwrap()).await;
            assert_generic_404(status, &headers, &body);
        }
        assert_eq!(state.telemetry_snapshot().accepted, 0);
    }

    #[tokio::test]
    async fn test6_invalid_or_non_object_json_returns_generic_404() {
        let state = enabled_state(None, fixed_clock(base_time()));
        let app = webhook_test_routes(state.clone());
        for bad_body in ["{invalid", "[]", "\"str\"", "123", "true", "null"] {
            let req = build_request(
                Method::POST,
                DUMMY_PATH_SECRET_HEX,
                Some("application/json"),
                bad_body,
                Some([198, 51, 100, 6]),
                None,
            );
            let (status, headers, body) =
                read_response(app.clone().oneshot(req).await.unwrap()).await;
            assert_generic_404(status, &headers, &body);
        }
        assert_eq!(state.telemetry_snapshot().accepted, 0);
    }

    #[tokio::test]
    async fn test7_body_size_limit_65536_accepted_and_65537_rejected() {
        let state = enabled_state(None, fixed_clock(base_time()));
        let app = webhook_test_routes(state.clone());
        let prefix = r#"{"p":""#;
        let suffix = r#""}"#;

        let ok_body = format!(
            "{prefix}{}{suffix}",
            "a".repeat(MAX_BODY_BYTES - prefix.len() - suffix.len())
        );
        assert_eq!(ok_body.len(), MAX_BODY_BYTES);
        let req_ok = build_request(
            Method::POST,
            DUMMY_PATH_SECRET_HEX,
            Some("application/json"),
            ok_body,
            Some([198, 51, 100, 7]),
            None,
        );
        let (status, _, body) = read_response(app.clone().oneshot(req_ok).await.unwrap()).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(body, OK_BODY);

        let too_big = format!(
            "{prefix}{}{suffix}",
            "a".repeat((MAX_BODY_BYTES + 1) - prefix.len() - suffix.len())
        );
        assert_eq!(too_big.len(), MAX_BODY_BYTES + 1);
        let req_big = build_request(
            Method::POST,
            DUMMY_PATH_SECRET_HEX,
            Some("application/json"),
            too_big,
            Some([198, 51, 100, 7]),
            None,
        );
        let (status, headers, body) = read_response(app.oneshot(req_big).await.unwrap()).await;
        assert_generic_404(status, &headers, &body);
    }

    #[tokio::test]
    async fn test8_per_ip_rate_limit_blocks_11th_attempt_in_window() {
        let state = enabled_state(None, fixed_clock(base_time()));
        let app = webhook_test_routes(state.clone());
        for i in 0..MAX_PER_IP_ATTEMPTS {
            let req = build_request(
                Method::POST,
                WRONG_PATH_SECRET_HEX,
                Some("application/json"),
                format!(r#"{{"i":{i}}}"#),
                Some([198, 51, 100, 8]),
                None,
            );
            let (status, headers, body) =
                read_response(app.clone().oneshot(req).await.unwrap()).await;
            assert_generic_404(status, &headers, &body);
        }
        // Even with the right secret, 11th attempt from same IP inside 60s is blocked.
        let req_11 = build_request(
            Method::POST,
            DUMMY_PATH_SECRET_HEX,
            Some("application/json"),
            SAMPLE_OBJECT_JSON,
            Some([198, 51, 100, 8]),
            None,
        );
        let (status, headers, body) = read_response(app.oneshot(req_11).await.unwrap()).await;
        assert_generic_404(status, &headers, &body);
        assert_eq!(state.telemetry_snapshot().accepted, 0);
    }

    #[tokio::test]
    async fn test9_global_rate_limit_blocks_31st_attempt_across_ips() {
        let state = enabled_state(None, fixed_clock(base_time()));
        let app = webhook_test_routes(state.clone());
        for i in 0..MAX_GLOBAL_ATTEMPTS {
            let ip = [203, 0, 113, (i as u8) + 1];
            let req = build_request(
                Method::POST,
                DUMMY_PATH_SECRET_HEX,
                Some("application/json"),
                format!(r#"{{"n":{i}}}"#),
                Some(ip),
                None,
            );
            let (status, _, body) = read_response(app.clone().oneshot(req).await.unwrap()).await;
            assert_eq!(status, StatusCode::OK);
            assert_eq!(body, OK_BODY);
        }
        let req_31 = build_request(
            Method::POST,
            DUMMY_PATH_SECRET_HEX,
            Some("application/json"),
            r#"{"n":31}"#,
            Some([203, 0, 113, 250]),
            None,
        );
        let (status, headers, body) = read_response(app.oneshot(req_31).await.unwrap()).await;
        assert_generic_404(status, &headers, &body);
        assert_eq!(
            state.telemetry_snapshot().accepted,
            MAX_GLOBAL_ATTEMPTS as u64
        );
    }

    #[tokio::test]
    async fn test10_dedup_returns_duplicate_and_stores_only_hash_timestamp_count() {
        let now = base_time();
        let state = enabled_state(None, fixed_clock(now));
        let app = webhook_test_routes(state.clone());

        let r1 = build_request(
            Method::POST,
            DUMMY_PATH_SECRET_HEX,
            Some("application/json"),
            SAMPLE_OBJECT_JSON,
            Some([198, 51, 100, 10]),
            None,
        );
        let (s1, _, b1) = read_response(app.clone().oneshot(r1).await.unwrap()).await;
        assert_eq!(s1, StatusCode::OK);
        assert_eq!(b1, OK_BODY);

        let r2 = build_request(
            Method::POST,
            DUMMY_PATH_SECRET_HEX,
            Some("application/json"),
            SAMPLE_OBJECT_JSON,
            Some([198, 51, 100, 10]),
            None,
        );
        let (s2, _, b2) = read_response(app.clone().oneshot(r2).await.unwrap()).await;
        assert_eq!(s2, StatusCode::OK);
        assert_eq!(b2, DUPLICATE_BODY);

        let r3 = build_request(
            Method::POST,
            DUMMY_PATH_SECRET_HEX,
            Some("application/json"),
            r#"{"event":"other_ping"}"#,
            Some([198, 51, 100, 10]),
            None,
        );
        let (s3, _, b3) = read_response(app.oneshot(r3).await.unwrap()).await;
        assert_eq!(s3, StatusCode::OK);
        assert_eq!(b3, OK_BODY);

        let dedup = state.dedup_snapshot();
        assert_eq!(dedup.len(), 2);
        let expected_hash: [u8; 32] = Sha256::digest(SAMPLE_OBJECT_JSON.as_bytes()).into();
        let entry = dedup
            .iter()
            .find(|e| e.body_sha256 == expected_hash)
            .expect("hash entry present");
        assert_eq!(entry.count, 2);
        assert_eq!(entry.last_seen_at, now);
    }

    #[tokio::test]
    async fn test11_optional_hmac_telemetry_never_rejects_and_redacts_secrets_and_payload() {
        let state = enabled_state(Some(DUMMY_HMAC_SECRET), fixed_clock(base_time()));
        let app = webhook_test_routes(state.clone());
        let payload = r#"{"synthetic_field":"marker_never_in_telemetry"}"#;
        let valid_sig = hex::encode(hmac_sha256(DUMMY_HMAC_SECRET, payload.as_bytes()));

        // Absent HMAC -> still 200 ok
        let r_absent = build_request(
            Method::POST,
            DUMMY_PATH_SECRET_HEX,
            Some("application/json"),
            r#"{"seq":1}"#,
            Some([198, 51, 100, 11]),
            None,
        );
        assert_eq!(
            read_response(app.clone().oneshot(r_absent).await.unwrap())
                .await
                .0,
            StatusCode::OK
        );

        // Invalid HMAC (prefixed / wrong) -> still 200 ok
        let r_invalid = build_request(
            Method::POST,
            DUMMY_PATH_SECRET_HEX,
            Some("application/json"),
            r#"{"seq":2}"#,
            Some([198, 51, 100, 11]),
            Some(&format!("sha256={valid_sig}")),
        );
        assert_eq!(
            read_response(app.clone().oneshot(r_invalid).await.unwrap())
                .await
                .0,
            StatusCode::OK
        );

        // Valid raw lowercase hex HMAC -> 200 ok & hmac_valid=1
        let r_valid = build_request(
            Method::POST,
            DUMMY_PATH_SECRET_HEX,
            Some("application/json"),
            payload,
            Some([198, 51, 100, 11]),
            Some(&valid_sig),
        );
        assert_eq!(
            read_response(app.oneshot(r_valid).await.unwrap()).await.0,
            StatusCode::OK
        );

        let tel = state.telemetry_snapshot();
        assert_eq!(tel.accepted, 3);
        assert_eq!(tel.hmac_absent, 1);
        assert_eq!(tel.hmac_invalid, 1);
        assert_eq!(tel.hmac_valid, 1);
        assert_eq!(tel.hmac_unconfigured, 0);

        let debug_str = format!("{state:?} {tel:?}");
        assert!(!debug_str.contains(DUMMY_PATH_SECRET_HEX));
        assert!(!debug_str.contains("dummy-hmac-secret-for-webhook-test"));
        assert!(!debug_str.contains("marker_never_in_telemetry"));
        assert!(!debug_str.contains(&valid_sig));
    }
}
