/*
[PT-BR]: Middleware global deny-by-default de CSRF/Origin e cabeçalhos de segurança HTTP para o backend.
[EN-GB]: Global deny-by-default CSRF/Origin middleware and HTTP security headers for the backend.
[AI-CTX]:
@llm-context: Security middleware at backend/src/security.rs.
@llm-invariant: Denies cross-origin, null-origin, prefix-spoofed, downgraded-http, and origin-less mutations with 403 except closed server-to-server webhook paths.
@llm-security: Enforces layered Sec-Fetch-Site, exact Origin/Referer matching against ALLOWED_ORIGINS, Content-Type application/json on JSON mutations, Cache-Control: no-store, Permissions-Policy, nosniff, Referrer-Policy, X-Frame-Options, and X-Robots-Tag.
*/

use std::collections::HashSet;

use axum::extract::Request;
use axum::http::{header, HeaderMap, HeaderValue, Method};
use axum::middleware::Next;
use axum::response::Response;

use crate::error::ApiError;

pub const DEFAULT_ALLOWED_ORIGIN: &str = "https://tenorio.fot.br";
pub const PERMISSIONS_POLICY_VALUE: &str = "accelerometer=(), autoplay=(), camera=(), display-capture=(), geolocation=(), gyroscope=(), magnetometer=(), microphone=(), payment=(), usb=()";

/// Closed explicit allowlist of server-to-server webhook endpoints exempt from browser Origin/CSRF checks.
/// Each handler enforces its own gate OFF check and cryptographic/HMAC verification on raw bytes (fail-closed).
pub const WEBHOOK_EXCEPTION_PATHS: &[&str] = &[
    "/api/booking/webhooks/autentique",
    "/api/booking/webhooks/infinitepay",
    "/api/v1/whatsapp/webhook",
];

pub const WEBHOOK_TEST_PATH_PREFIX: &str = "/api/booking/webhooks/autentique-test/";
const WEBHOOK_TEST_SECRET_HEX_LEN: usize = 64;

fn is_autentique_webhook_test_path(path: &str) -> bool {
    let Some(secret) = path.strip_prefix(WEBHOOK_TEST_PATH_PREFIX) else {
        return false;
    };
    secret.len() == WEBHOOK_TEST_SECRET_HEX_LEN
        && secret
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

pub fn is_webhook_exception(method: &Method, path: &str) -> bool {
    *method == Method::POST
        && (WEBHOOK_EXCEPTION_PATHS.contains(&path) || is_autentique_webhook_test_path(path))
}

pub fn is_safe_method(method: &Method) -> bool {
    matches!(*method, Method::GET | Method::HEAD | Method::OPTIONS)
}

/// Parses a strict `scheme://host[:port]` origin string. Rejects wildcards, paths, queries, fragments, and `null`.
pub fn normalize_exact_origin(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.eq_ignore_ascii_case("null") || trimmed.contains('*') {
        return None;
    }
    let (scheme, rest) = trimmed.split_once("://")?;
    let scheme_lower = scheme.to_ascii_lowercase();
    if scheme_lower != "https" && scheme_lower != "http" {
        return None;
    }
    if rest.is_empty()
        || rest.contains('/')
        || rest.contains('?')
        || rest.contains('#')
        || rest.contains('@')
        || rest.contains(char::is_whitespace)
    {
        return None;
    }
    Some(format!("{scheme_lower}://{}", rest.to_ascii_lowercase()))
}

/// Extracts exact `scheme://host[:port]` origin from a full `Referer` URL header.
pub fn extract_origin_from_referer(referer: &str) -> Option<String> {
    let trimmed = referer.trim();
    if trimmed.is_empty() || trimmed.eq_ignore_ascii_case("null") {
        return None;
    }
    let (scheme, rest) = trimmed.split_once("://")?;
    let scheme_lower = scheme.to_ascii_lowercase();
    if scheme_lower != "https" && scheme_lower != "http" {
        return None;
    }
    let authority_end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let authority = &rest[..authority_end];
    if authority.is_empty() || authority.contains('@') || authority.contains('*') {
        return None;
    }
    normalize_exact_origin(&format!("{scheme_lower}://{authority}"))
}

/// Resolves allowed origins from `ALLOWED_ORIGINS` (comma-separated) and optional legacy `CORS_ALLOW_ORIGIN`.
/// Always includes `https://tenorio.fot.br` as the secure production default.
pub fn configured_allowed_origins() -> HashSet<String> {
    let mut allowed = HashSet::new();
    allowed.insert(DEFAULT_ALLOWED_ORIGIN.to_string());

    if let Ok(raw_list) = std::env::var("ALLOWED_ORIGINS") {
        for item in raw_list.split(',') {
            if let Some(origin) = normalize_exact_origin(item) {
                allowed.insert(origin);
            }
        }
    }

    if let Ok(single) = std::env::var("CORS_ALLOW_ORIGIN") {
        if let Some(origin) = normalize_exact_origin(&single) {
            allowed.insert(origin);
        }
    }

    allowed
}

/// Exact origin match check against configured allowlist (used by both CSRF guard and CORS layer).
pub fn is_origin_allowed(origin: &str) -> bool {
    let Some(normalized) = normalize_exact_origin(origin) else {
        return false;
    };
    let allowed = configured_allowed_origins();
    allowed.contains(&normalized)
}

fn validate_content_type_for_mutation(headers: &HeaderMap) -> Result<(), ApiError> {
    let content_length = headers
        .get(header::CONTENT_LENGTH)
        .and_then(|v| v.to_str().ok())
        .and_then(|s| s.trim().parse::<usize>().ok())
        .unwrap_or(0);

    let ct_header = headers.get(header::CONTENT_TYPE);
    if ct_header.is_none() && content_length == 0 {
        return Ok(());
    }

    let Some(ct_value) = ct_header.and_then(|v| v.to_str().ok()) else {
        return Err(ApiError::BadRequest(
            "missing Content-Type: application/json for state-changing request".to_string(),
        ));
    };

    let media_type = ct_value
        .split(';')
        .next()
        .unwrap_or("")
        .trim()
        .to_ascii_lowercase();

    if media_type != "application/json" {
        return Err(ApiError::BadRequest(
            "state-changing JSON requests must use Content-Type: application/json".to_string(),
        ));
    }

    Ok(())
}

fn validate_origin_header(
    origin_val: &HeaderValue,
    allowed_origins: &HashSet<String>,
) -> Result<(), ApiError> {
    let raw_origin = origin_val
        .to_str()
        .map_err(|_| ApiError::Forbidden("invalid Origin header".to_string()))?;
    let Some(normalized) = normalize_exact_origin(raw_origin) else {
        return Err(ApiError::Forbidden(
            "Origin header is not permitted".to_string(),
        ));
    };
    if !allowed_origins.contains(&normalized) {
        return Err(ApiError::Forbidden(
            "Origin header is not in ALLOWED_ORIGINS".to_string(),
        ));
    }
    Ok(())
}

/// Validates layered CSRF/Origin rules on state-changing requests.
pub fn validate_mutation_origin_and_csrf(
    method: &Method,
    path: &str,
    headers: &HeaderMap,
    allowed_origins: &HashSet<String>,
) -> Result<(), ApiError> {
    if is_safe_method(method) {
        return Ok(());
    }

    if is_webhook_exception(method, path) {
        if let Some(origin_val) = headers.get(header::ORIGIN) {
            validate_origin_header(origin_val, allowed_origins)?;
        }
        return Ok(());
    }

    // Layer (a): Sec-Fetch-Site present and != same-origin => 403
    if let Some(sfs_val) = headers.get("sec-fetch-site") {
        let sfs = sfs_val
            .to_str()
            .map_err(|_| ApiError::Forbidden("invalid Sec-Fetch-Site header".to_string()))?
            .trim()
            .to_ascii_lowercase();
        if sfs != "same-origin" {
            return Err(ApiError::Forbidden(
                "cross-site or non-same-origin request rejected".to_string(),
            ));
        }
    }

    // Layer (b) & (c): Exact Origin match, or Referer origin fallback when Origin is absent.
    if let Some(origin_val) = headers.get(header::ORIGIN) {
        validate_origin_header(origin_val, allowed_origins)?;
    } else if let Some(referer_val) = headers.get(header::REFERER) {
        let raw_referer = referer_val
            .to_str()
            .map_err(|_| ApiError::Forbidden("invalid Referer header".to_string()))?;
        let Some(ref_origin) = extract_origin_from_referer(raw_referer) else {
            return Err(ApiError::Forbidden(
                "Referer header origin is not permitted".to_string(),
            ));
        };
        if !allowed_origins.contains(&ref_origin) {
            return Err(ApiError::Forbidden(
                "Referer origin is not in ALLOWED_ORIGINS".to_string(),
            ));
        }
    } else {
        return Err(ApiError::Forbidden(
            "missing required Origin or Referer header on state-changing request".to_string(),
        ));
    }

    // Layer (d): Require application/json on JSON mutations with a body or Content-Type header.
    validate_content_type_for_mutation(headers)?;

    Ok(())
}

/// Global Axum middleware enforcing deny-by-default CSRF/Origin validation on all mutations.
pub async fn csrf_origin_guard(req: Request, next: Next) -> Result<Response, ApiError> {
    let method = req.method().clone();
    let path = req.uri().path().to_string();
    let allowed = configured_allowed_origins();
    validate_mutation_origin_and_csrf(&method, &path, req.headers(), &allowed)?;
    Ok(next.run(req).await)
}

/// Applies backend security headers to all responses.
pub fn apply_security_headers_for_path(path: &str, headers: &mut HeaderMap) {
    headers.insert(
        header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    );
    // Keep no-referrer (strictly stronger than strict-origin-when-cross-origin and required by catalog_acceptance).
    headers.insert(
        header::REFERRER_POLICY,
        HeaderValue::from_static("no-referrer"),
    );
    headers.insert(header::X_FRAME_OPTIONS, HeaderValue::from_static("DENY"));
    headers.insert(
        header::HeaderName::from_static("permissions-policy"),
        HeaderValue::from_static(PERMISSIONS_POLICY_VALUE),
    );

    if path.starts_with("/api/") || path.starts_with("/painel") {
        headers
            .entry(header::CACHE_CONTROL)
            .or_insert_with(|| HeaderValue::from_static("no-store"));
        headers.insert(
            header::HeaderName::from_static("x-robots-tag"),
            HeaderValue::from_static("noindex, nofollow"),
        );
    }
}
