/*
[PT-BR]: Middleware de autenticação por cookie HttpOnly, proteção CSRF, RBAC e limitador de taxa de login.
[EN-GB]: HttpOnly cookie authentication middleware, CSRF protection, RBAC enforcement, and login rate limiter.
[AI-CTX]:
@llm-context: Auth middleware and rate limiter at backend/src/auth/middleware.rs.
@llm-invariant: Denies unauthenticated requests with 401, missing CSRF header on writes with 403, and insufficient role with 403.
@llm-security: Enforces SameSite=Lax HttpOnly cookies (Secure when configured), expiry, revocation, and active user flag.
*/

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use axum::extract::{Request, State};
use axum::http::{header, HeaderMap, HeaderValue, Method};
use axum::middleware::Next;
use axum::response::Response;
use chrono::{DateTime, Duration, Utc};

use crate::auth::models::{AuthenticatedSession, GalleryTokenScope, Role};
use crate::auth::password::hash_session_token;
use crate::error::ApiError;
use crate::routes::AppState;

pub const SESSION_COOKIE_NAME: &str = "tenorio_session";
pub const CSRF_HEADER_NAME: &str = "x-requested-with";
pub const GALLERY_TOKEN_HEADER_NAME: &str = "x-gallery-token";
pub const GALLERY_TOKEN_HEADER_DISPLAY: &str = "X-Gallery-Token";

#[derive(Debug, Clone)]
struct FailedAttemptWindow {
    count: u32,
    window_start: DateTime<Utc>,
    locked_until: Option<DateTime<Utc>>,
}

#[derive(Clone, Default)]
pub struct LoginRateLimiter {
    inner: Arc<Mutex<HashMap<String, FailedAttemptWindow>>>,
}

impl LoginRateLimiter {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn check_locked(&self, username: &str, now: DateTime<Utc>) -> Result<(), ApiError> {
        let mut map = self
            .inner
            .lock()
            .map_err(|_| ApiError::Internal("rate limiter lock poisoned".to_string()))?;
        if let Some(entry) = map.get(username) {
            if let Some(locked_until) = entry.locked_until {
                if now < locked_until {
                    return Err(ApiError::TooManyRequests(
                        "too many failed login attempts; try again later".to_string(),
                    ));
                }
                map.remove(username);
            }
        }
        Ok(())
    }

    pub fn record_failure(
        &self,
        username: &str,
        now: DateTime<Utc>,
        max_attempts: u32,
        lockout_seconds: i64,
    ) {
        if let Ok(mut map) = self.inner.lock() {
            let window = Duration::seconds(lockout_seconds);
            let entry = map
                .entry(username.to_string())
                .or_insert(FailedAttemptWindow {
                    count: 0,
                    window_start: now,
                    locked_until: None,
                });
            if now.signed_duration_since(entry.window_start) > window {
                entry.count = 0;
                entry.window_start = now;
                entry.locked_until = None;
            }
            entry.count = entry.count.saturating_add(1);
            if entry.count >= max_attempts {
                entry.locked_until = Some(now + window);
            }
        }
    }

    pub fn clear(&self, username: &str) {
        if let Ok(mut map) = self.inner.lock() {
            map.remove(username);
        }
    }
}

pub fn extract_session_cookie(headers: &HeaderMap) -> Option<String> {
    let cookie_header = headers.get(header::COOKIE)?.to_str().ok()?;
    for part in cookie_header.split(';') {
        let trimmed = part.trim();
        if let Some((name, value)) = trimmed.split_once('=') {
            if name.trim() == SESSION_COOKIE_NAME {
                let token = value.trim();
                if !token.is_empty() {
                    return Some(token.to_string());
                }
            }
        }
    }
    None
}

pub fn build_session_cookie(token: &str, max_age_secs: i64, secure: bool) -> HeaderValue {
    let secure_attr = if secure { "; Secure" } else { "" };
    let value = format!(
        "{SESSION_COOKIE_NAME}={token}; HttpOnly; SameSite=Lax; Path=/; Max-Age={max_age_secs}{secure_attr}"
    );
    HeaderValue::from_str(&value).unwrap_or_else(|_| {
        HeaderValue::from_static("tenorio_session=; HttpOnly; Path=/; Max-Age=0")
    })
}

pub fn build_clear_cookie(secure: bool) -> HeaderValue {
    let secure_attr = if secure { "; Secure" } else { "" };
    let value =
        format!("{SESSION_COOKIE_NAME}=; HttpOnly; SameSite=Lax; Path=/; Max-Age=0{secure_attr}");
    HeaderValue::from_str(&value).unwrap_or_else(|_| {
        HeaderValue::from_static("tenorio_session=; HttpOnly; Path=/; Max-Age=0")
    })
}

pub fn authorize_finance_role(role: Role, method: &Method) -> Result<(), ApiError> {
    match *method {
        Method::GET | Method::HEAD | Method::OPTIONS => match role {
            Role::Owner | Role::Member | Role::Viewer => Ok(()),
        },
        Method::POST | Method::PUT | Method::PATCH | Method::DELETE => match role {
            Role::Owner | Role::Member => Ok(()),
            Role::Viewer => Err(ApiError::Forbidden(
                "owner or member role required for finance mutations".to_string(),
            )),
        },
        _ => Err(ApiError::Forbidden(
            "unsupported HTTP method for finance route".to_string(),
        )),
    }
}

pub fn authorize_jobs_role(role: Role, method: &Method) -> Result<(), ApiError> {
    match *method {
        Method::GET | Method::HEAD | Method::OPTIONS => match role {
            Role::Owner | Role::Member | Role::Viewer => Ok(()),
        },
        Method::POST | Method::PUT | Method::PATCH | Method::DELETE => match role {
            Role::Owner | Role::Member => Ok(()),
            Role::Viewer => Err(ApiError::Forbidden(
                "owner or member role required for svitanok job mutations".to_string(),
            )),
        },
        _ => Err(ApiError::Forbidden(
            "unsupported HTTP method for svitanok job route".to_string(),
        )),
    }
}

pub fn authorize_study_role(role: Role, method: &Method) -> Result<(), ApiError> {
    match *method {
        Method::GET | Method::HEAD | Method::OPTIONS => match role {
            Role::Owner | Role::Member | Role::Viewer => Ok(()),
        },
        Method::POST | Method::PUT | Method::PATCH | Method::DELETE => match role {
            Role::Owner | Role::Member => Ok(()),
            Role::Viewer => Err(ApiError::Forbidden(
                "owner or member role required for svitlo study mutations".to_string(),
            )),
        },
        _ => Err(ApiError::Forbidden(
            "unsupported HTTP method for svitlo study route".to_string(),
        )),
    }
}

pub fn authorize_inbound_role(role: Role, method: &Method) -> Result<(), ApiError> {
    match *method {
        Method::GET | Method::HEAD | Method::OPTIONS => match role {
            Role::Owner | Role::Member | Role::Viewer => Ok(()),
        },
        Method::POST | Method::PUT | Method::PATCH | Method::DELETE => match role {
            Role::Owner | Role::Member => Ok(()),
            Role::Viewer => Err(ApiError::Forbidden(
                "owner or member role required for tenorio inbound mutations".to_string(),
            )),
        },
        _ => Err(ApiError::Forbidden(
            "unsupported HTTP method for tenorio inbound route".to_string(),
        )),
    }
}

pub async fn require_auth_and_rbac(
    State(state): State<AppState>,
    mut req: Request,
    next: Next,
) -> Result<Response, ApiError> {
    let raw_token = extract_session_cookie(req.headers())
        .ok_or_else(|| ApiError::Unauthorized("authentication required".to_string()))?;
    let token_hash = hash_session_token(&raw_token);
    let (session, user) = state
        .auth
        .get_session_with_user(&token_hash)
        .await?
        .ok_or_else(|| ApiError::Unauthorized("authentication required".to_string()))?;

    let now = Utc::now();
    if session.revoked_at.is_some() || session.expires_at <= now || !user.active {
        return Err(ApiError::Unauthorized(
            "authentication required".to_string(),
        ));
    }

    if user.second_factor_enabled && session.second_factor_verified_at.is_none() {
        return Err(ApiError::Unauthorized(
            "second factor verification required".to_string(),
        ));
    }

    state.auth.touch_session(session.session_id, now).await?;

    let method = req.method().clone();
    let is_safe_method = matches!(method, Method::GET | Method::HEAD | Method::OPTIONS);

    // CSRF protection: state-changing cookie-authenticated requests must include X-Requested-With.
    if !is_safe_method {
        let has_csrf_header = req
            .headers()
            .get(CSRF_HEADER_NAME)
            .and_then(|v| v.to_str().ok())
            .map(|v| !v.trim().is_empty())
            .unwrap_or(false);
        if !has_csrf_header {
            return Err(ApiError::Forbidden(
                "missing required X-Requested-With header".to_string(),
            ));
        }
    }

    let path = req.uri().path().to_string();
    let is_auth_self_route = matches!(
        path.as_str(),
        "/api/v1/auth/me"
            | "/api/v1/auth/logout"
            | "/api/v1/auth/logout-all"
            | "/api/v1/auth/sessions"
            | "/api/v1/auth/second-factor/setup"
            | "/api/v1/auth/second-factor/enable"
            | "/api/v1/auth/second-factor/disable"
    );

    if path.starts_with("/api/v1/users") {
        if user.role != Role::Owner {
            return Err(ApiError::Forbidden(
                "owner role required for user management".to_string(),
            ));
        }
    } else if path.starts_with("/api/v1/catalogo") {
        if user.role != Role::Owner {
            return Err(ApiError::Forbidden(
                "owner role required for catalog management".to_string(),
            ));
        }
    } else if path.starts_with("/api/v1/postpone") {
        if user.role != Role::Owner {
            return Err(ApiError::Forbidden(
                "owner role required for postpone draft proxy".to_string(),
            ));
        }
    } else if path.starts_with("/api/v1/mailflow") {
        if user.role != Role::Owner {
            return Err(ApiError::Forbidden(
                "owner role required for mailflow inbox".to_string(),
            ));
        }
    } else if path.starts_with("/api/v1/finance") {
        authorize_finance_role(user.role, &method)?;
    } else if path.starts_with("/api/v1/jobs") {
        authorize_jobs_role(user.role, &method)?;
    } else if path.starts_with("/api/v1/study") {
        authorize_study_role(user.role, &method)?;
    } else if path.starts_with("/api/v1/inbound") {
        authorize_inbound_role(user.role, &method)?;
    } else if !is_auth_self_route && !is_safe_method && user.role == Role::Viewer {
        return Err(ApiError::Forbidden("viewer role is read-only".to_string()));
    }

    req.extensions_mut().insert(AuthenticatedSession {
        session_id: session.session_id,
        user,
        second_factor_verified: session.second_factor_verified_at.is_some(),
    });

    Ok(next.run(req).await)
}

pub fn extract_gallery_token(headers: &HeaderMap) -> Option<Result<String, ApiError>> {
    let raw_header = headers.get(GALLERY_TOKEN_HEADER_NAME)?;
    let Ok(text) = raw_header.to_str() else {
        return Some(Err(ApiError::Unauthorized(
            "invalid or expired gallery token".to_string(),
        )));
    };
    let trimmed = text.trim();
    if trimmed.is_empty() || trimmed.len() > 256 {
        return Some(Err(ApiError::Unauthorized(
            "invalid or expired gallery token".to_string(),
        )));
    }
    Some(Ok(trimmed.to_string()))
}

pub async fn require_staff_or_gallery_token(
    State(state): State<AppState>,
    mut req: Request,
    next: Next,
) -> Result<Response, ApiError> {
    if let Some(token_result) = extract_gallery_token(req.headers()) {
        let raw_token = token_result?;
        let token_hash = hash_session_token(&raw_token);
        let record = state
            .auth
            .find_gallery_token_by_hash(&token_hash)
            .await?
            .ok_or_else(|| {
                ApiError::Unauthorized("invalid or expired gallery token".to_string())
            })?;

        let now = Utc::now();
        if record.revoked_at.is_some() || record.expires_at <= now {
            return Err(ApiError::Unauthorized(
                "invalid or expired gallery token".to_string(),
            ));
        }

        state.auth.touch_gallery_token(record.token_id, now).await?;
        req.extensions_mut().insert(GalleryTokenScope {
            token_id: record.token_id,
            gallery_id: record.gallery_id,
            role: record.role,
        });
        return Ok(next.run(req).await);
    }

    require_auth_and_rbac(State(state), req, next).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn authorize_finance_role_matrix_allows_reads_and_restricts_writes() {
        for safe in [Method::GET, Method::HEAD, Method::OPTIONS] {
            assert!(authorize_finance_role(Role::Owner, &safe).is_ok());
            assert!(authorize_finance_role(Role::Member, &safe).is_ok());
            assert!(authorize_finance_role(Role::Viewer, &safe).is_ok());
        }

        for write in [Method::POST, Method::PUT, Method::PATCH, Method::DELETE] {
            assert!(authorize_finance_role(Role::Owner, &write).is_ok());
            assert!(authorize_finance_role(Role::Member, &write).is_ok());
            assert!(matches!(
                authorize_finance_role(Role::Viewer, &write),
                Err(ApiError::Forbidden(_))
            ));
        }

        assert!(matches!(
            authorize_finance_role(Role::Owner, &Method::TRACE),
            Err(ApiError::Forbidden(_))
        ));
    }

    #[test]
    fn extract_session_cookie_parses_valid_and_rejects_empty_or_missing() {
        let empty = HeaderMap::new();
        assert_eq!(extract_session_cookie(&empty), None);

        let mut blank_cookie = HeaderMap::new();
        blank_cookie.insert(
            header::COOKIE,
            HeaderValue::from_static("other=1; tenorio_session=   "),
        );
        assert_eq!(extract_session_cookie(&blank_cookie), None);

        let mut valid_cookie = HeaderMap::new();
        valid_cookie.insert(
            header::COOKIE,
            HeaderValue::from_static("foo=bar; tenorio_session=syn-token-123; baz=qux"),
        );
        assert_eq!(
            extract_session_cookie(&valid_cookie),
            Some("syn-token-123".to_string())
        );
    }
}
