/*
[PT-BR]: Rotas HTTP de autenticação (bootstrap único, login, me, logout) e gestão de usuários (apenas owner).
[EN-GB]: HTTP routes for authentication (one-time bootstrap, login, me, logout) and user management (owner only).
[AI-CTX]:
@llm-context: Auth routes at backend/src/auth/routes.rs.
@llm-invariant: No public self-registration; generic error on failed login; setup disabled once an owner exists.
@llm-security: Sets HttpOnly SameSite=Lax cookies, revokes sessions server-side on logout, and never exposes password_hash.
*/

use axum::extract::{Extension, Path, State};
use axum::http::{header, HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use chrono::{Duration, Utc};
use serde::Serialize;
use uuid::Uuid;

use crate::auth::middleware::{build_clear_cookie, build_session_cookie};
use crate::auth::models::{
    AuthenticatedSession, BootstrapRequest, CreateUserRequest, DisableSecondFactorRequest,
    EnableSecondFactorRequest, LoginRequest, LoginResponse, MeResponse, ResetPasswordRequest,
    RevokeSessionsResponse, Role, SecondFactorChallengeResponse, SecondFactorSetupResponse,
    SessionMetadata, SessionsListResponse, UserPublic, UsersListResponse,
    VerifySecondFactorLoginRequest,
};
use crate::auth::password::{
    constant_time_eq, generate_session_token, hash_password, hash_session_token, validate_password,
    validate_username, verify_password,
};
use crate::auth::second_factor::{
    generate_second_factor_secret_hex, verify_totp_code, SECOND_FACTOR_CHALLENGE_TTL_SECONDS,
    TOTP_ALGORITHM, TOTP_DIGITS, TOTP_PERIOD_SECONDS,
};
use crate::error::ApiError;
use crate::routes::AppState;

const GENERIC_LOGIN_ERROR: &str = "invalid credentials";

// Precomputed valid Argon2id hash of an unused random string for constant-time-ish dummy verification.
const DUMMY_ARGON2ID_HASH: &str = "$argon2id$v=19$m=19456,t=2,p=1$YWFhYWFhYWFhYWFhYWFhYQ$AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA";

#[derive(Serialize)]
struct LogoutResponse {
    status: &'static str,
}

pub fn public_auth_routes() -> Router<AppState> {
    Router::new()
        .route("/api/v1/auth/bootstrap", post(bootstrap_owner))
        .route("/api/v1/auth/login", post(login))
        .route(
            "/api/v1/auth/login/second-factor",
            post(verify_second_factor_login),
        )
}

pub fn protected_auth_routes() -> Router<AppState> {
    Router::new()
        .route("/api/v1/auth/me", get(me))
        .route("/api/v1/auth/logout", post(logout))
        .route("/api/v1/auth/logout-all", post(logout_all))
        .route("/api/v1/auth/sessions", get(list_my_sessions))
        .route(
            "/api/v1/auth/second-factor/setup",
            post(setup_second_factor),
        )
        .route(
            "/api/v1/auth/second-factor/enable",
            post(enable_second_factor),
        )
        .route(
            "/api/v1/auth/second-factor/disable",
            post(disable_second_factor),
        )
        .route("/api/v1/users", get(list_users).post(create_user))
        .route("/api/v1/users/{user_id}/deactivate", post(deactivate_user))
        .route(
            "/api/v1/users/{user_id}/reset-password",
            post(reset_password),
        )
        .route(
            "/api/v1/users/{user_id}/revoke-sessions",
            post(revoke_user_sessions),
        )
        .route(
            "/api/v1/users/{user_id}/reset-second-factor",
            post(reset_user_second_factor),
        )
}

async fn bootstrap_owner(
    State(state): State<AppState>,
    Json(req): Json<BootstrapRequest>,
) -> Result<(StatusCode, Json<UserPublic>), ApiError> {
    if state.auth.has_any_owner().await? {
        return Err(ApiError::Forbidden(
            "bootstrap is disabled because an owner already exists".to_string(),
        ));
    }
    let configured_token = state
        .auth_config
        .bootstrap_token
        .as_deref()
        .ok_or_else(|| ApiError::Forbidden("bootstrap token is not configured".to_string()))?;

    if !constant_time_eq(req.setup_token.trim(), configured_token) {
        return Err(ApiError::Unauthorized(
            "invalid bootstrap token".to_string(),
        ));
    }

    let username = validate_username(&req.username)?;
    validate_password(&req.password)?;
    let password_hash = hash_password(&req.password)?;
    let user = state
        .auth
        .create_user(&username, &password_hash, Role::Owner)
        .await?;
    Ok((StatusCode::CREATED, Json(user)))
}

async fn login(
    State(state): State<AppState>,
    Json(req): Json<LoginRequest>,
) -> Result<Response, ApiError> {
    let username = req.username.trim().to_ascii_lowercase();
    let now = Utc::now();

    state.login_limiter.check_locked(&username, now)?;

    let user = state.auth.find_user_by_username(&username).await?;
    let valid = match &user {
        Some(record) => verify_password(&req.password, &record.password_hash) && record.active,
        None => {
            let _ = verify_password(&req.password, DUMMY_ARGON2ID_HASH);
            false
        }
    };

    if !valid {
        state.login_limiter.record_failure(
            &username,
            now,
            state.auth_config.max_login_attempts,
            state.auth_config.lockout_seconds,
        );
        return Err(ApiError::Unauthorized(GENERIC_LOGIN_ERROR.to_string()));
    }

    let record = user.ok_or_else(|| ApiError::Unauthorized(GENERIC_LOGIN_ERROR.to_string()))?;

    let second_factor_verified_at = if record.second_factor_enabled {
        let code_opt = req
            .second_factor_code
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty());

        if let Some(code) = code_opt {
            let secret = record
                .second_factor_secret_hex
                .as_deref()
                .ok_or_else(|| ApiError::Unauthorized(GENERIC_LOGIN_ERROR.to_string()))?;
            let Some(matched_step) = verify_totp_code(
                secret,
                code,
                now.timestamp(),
                record.second_factor_last_step,
            ) else {
                state.login_limiter.record_failure(
                    &username,
                    now,
                    state.auth_config.max_login_attempts,
                    state.auth_config.lockout_seconds,
                );
                return Err(ApiError::Unauthorized(GENERIC_LOGIN_ERROR.to_string()));
            };
            state
                .auth
                .update_second_factor_last_step(record.user_id, matched_step)
                .await?;
            Some(now)
        } else {
            let (challenge_token, challenge_hash) = generate_session_token();
            let expires_at = now + Duration::seconds(SECOND_FACTOR_CHALLENGE_TTL_SECONDS);
            state
                .auth
                .create_second_factor_challenge(record.user_id, &challenge_hash, expires_at)
                .await?;
            return Ok((
                StatusCode::ACCEPTED,
                Json(SecondFactorChallengeResponse {
                    status: "second_factor_required",
                    challenge_token,
                    expires_at,
                }),
            )
                .into_response());
        }
    } else {
        None
    };

    state.login_limiter.clear(&username);

    let (raw_token, token_hash) = generate_session_token();
    let expires_at = now + Duration::seconds(state.auth_config.session_ttl_seconds);
    state
        .auth
        .create_verified_session(
            record.user_id,
            &token_hash,
            expires_at,
            second_factor_verified_at,
        )
        .await?;

    let mut headers = HeaderMap::new();
    headers.insert(
        header::SET_COOKIE,
        build_session_cookie(
            &raw_token,
            state.auth_config.session_ttl_seconds,
            state.auth_config.cookie_secure,
        ),
    );
    Ok((
        StatusCode::OK,
        headers,
        Json(LoginResponse {
            user: record.to_public(),
            second_factor_verified: second_factor_verified_at.is_some(),
        }),
    )
        .into_response())
}

async fn verify_second_factor_login(
    State(state): State<AppState>,
    Json(req): Json<VerifySecondFactorLoginRequest>,
) -> Result<(HeaderMap, Json<LoginResponse>), ApiError> {
    let raw_challenge = req.challenge_token.trim();
    if raw_challenge.is_empty() {
        return Err(ApiError::Unauthorized(GENERIC_LOGIN_ERROR.to_string()));
    }
    let challenge_hash = hash_session_token(raw_challenge);
    let (challenge, user) = state
        .auth
        .get_second_factor_challenge_with_user(&challenge_hash)
        .await?
        .ok_or_else(|| ApiError::Unauthorized(GENERIC_LOGIN_ERROR.to_string()))?;

    let now = Utc::now();
    if challenge.consumed_at.is_some()
        || challenge.expires_at <= now
        || !user.active
        || !user.second_factor_enabled
    {
        return Err(ApiError::Unauthorized(GENERIC_LOGIN_ERROR.to_string()));
    }

    state.login_limiter.check_locked(&user.username, now)?;

    let secret = user
        .second_factor_secret_hex
        .as_deref()
        .ok_or_else(|| ApiError::Unauthorized(GENERIC_LOGIN_ERROR.to_string()))?;
    let Some(matched_step) = verify_totp_code(
        secret,
        &req.code,
        now.timestamp(),
        user.second_factor_last_step,
    ) else {
        state.login_limiter.record_failure(
            &user.username,
            now,
            state.auth_config.max_login_attempts,
            state.auth_config.lockout_seconds,
        );
        return Err(ApiError::Unauthorized(GENERIC_LOGIN_ERROR.to_string()));
    };

    let consumed = state
        .auth
        .consume_second_factor_challenge(challenge.challenge_id, now)
        .await?;
    if !consumed {
        return Err(ApiError::Unauthorized(GENERIC_LOGIN_ERROR.to_string()));
    }

    state
        .auth
        .update_second_factor_last_step(user.user_id, matched_step)
        .await?;
    state.login_limiter.clear(&user.username);

    let (raw_token, token_hash) = generate_session_token();
    let expires_at = now + Duration::seconds(state.auth_config.session_ttl_seconds);
    state
        .auth
        .create_verified_session(user.user_id, &token_hash, expires_at, Some(now))
        .await?;

    let mut headers = HeaderMap::new();
    headers.insert(
        header::SET_COOKIE,
        build_session_cookie(
            &raw_token,
            state.auth_config.session_ttl_seconds,
            state.auth_config.cookie_secure,
        ),
    );
    Ok((
        headers,
        Json(LoginResponse {
            user: user.to_public(),
            second_factor_verified: true,
        }),
    ))
}

async fn me(Extension(session): Extension<AuthenticatedSession>) -> Json<MeResponse> {
    Json(MeResponse {
        user: session.user,
        second_factor_verified: session.second_factor_verified,
    })
}

async fn logout(
    State(state): State<AppState>,
    Extension(session): Extension<AuthenticatedSession>,
) -> Result<(HeaderMap, Json<LogoutResponse>), ApiError> {
    state.auth.revoke_session(session.session_id).await?;
    let mut headers = HeaderMap::new();
    headers.insert(
        header::SET_COOKIE,
        build_clear_cookie(state.auth_config.cookie_secure),
    );
    Ok((
        headers,
        Json(LogoutResponse {
            status: "logged_out",
        }),
    ))
}

async fn logout_all(
    State(state): State<AppState>,
    Extension(session): Extension<AuthenticatedSession>,
) -> Result<(HeaderMap, Json<RevokeSessionsResponse>), ApiError> {
    state
        .auth
        .revoke_user_sessions(session.user.user_id)
        .await?;
    let mut headers = HeaderMap::new();
    headers.insert(
        header::SET_COOKIE,
        build_clear_cookie(state.auth_config.cookie_secure),
    );
    Ok((
        headers,
        Json(RevokeSessionsResponse {
            status: "all_sessions_revoked",
        }),
    ))
}

async fn list_my_sessions(
    State(state): State<AppState>,
    Extension(session): Extension<AuthenticatedSession>,
) -> Result<Json<SessionsListResponse>, ApiError> {
    let records = state.auth.list_user_sessions(session.user.user_id).await?;
    let sessions = records
        .into_iter()
        .map(|s| SessionMetadata {
            current: s.session_id == session.session_id,
            session_id: s.session_id,
            created_at: s.created_at,
            last_seen_at: s.last_seen_at,
            expires_at: s.expires_at,
            revoked_at: s.revoked_at,
            second_factor_verified_at: s.second_factor_verified_at,
        })
        .collect();
    Ok(Json(SessionsListResponse { sessions }))
}

async fn setup_second_factor(
    State(state): State<AppState>,
    Extension(session): Extension<AuthenticatedSession>,
) -> Result<Json<SecondFactorSetupResponse>, ApiError> {
    let user = state
        .auth
        .find_user_record_by_id(session.user.user_id)
        .await?
        .ok_or_else(|| ApiError::NotFound("user not found".to_string()))?;
    if user.second_factor_enabled {
        return Err(ApiError::Conflict(
            "second factor is already enabled".to_string(),
        ));
    }

    let secret_hex = generate_second_factor_secret_hex();
    state
        .auth
        .set_pending_second_factor_secret(user.user_id, &secret_hex)
        .await?;

    Ok(Json(SecondFactorSetupResponse {
        secret_hex,
        algorithm: TOTP_ALGORITHM,
        digits: TOTP_DIGITS,
        period_seconds: TOTP_PERIOD_SECONDS,
    }))
}

async fn enable_second_factor(
    State(state): State<AppState>,
    Extension(session): Extension<AuthenticatedSession>,
    Json(req): Json<EnableSecondFactorRequest>,
) -> Result<Json<UserPublic>, ApiError> {
    let user = state
        .auth
        .find_user_record_by_id(session.user.user_id)
        .await?
        .ok_or_else(|| ApiError::NotFound("user not found".to_string()))?;
    if user.second_factor_enabled {
        return Err(ApiError::Conflict(
            "second factor is already enabled".to_string(),
        ));
    }
    let secret = user.second_factor_secret_hex.as_deref().ok_or_else(|| {
        ApiError::BadRequest("second factor setup has not been started".to_string())
    })?;

    let now = Utc::now();
    let Some(matched_step) = verify_totp_code(secret, &req.code, now.timestamp(), None) else {
        return Err(ApiError::Unauthorized(
            "invalid second factor code".to_string(),
        ));
    };

    let updated = state
        .auth
        .enable_second_factor(user.user_id, matched_step, session.session_id, now)
        .await?;
    Ok(Json(updated))
}

async fn disable_second_factor(
    State(state): State<AppState>,
    Extension(session): Extension<AuthenticatedSession>,
    Json(req): Json<DisableSecondFactorRequest>,
) -> Result<Json<UserPublic>, ApiError> {
    let user = state
        .auth
        .find_user_record_by_id(session.user.user_id)
        .await?
        .ok_or_else(|| ApiError::NotFound("user not found".to_string()))?;
    if !user.second_factor_enabled {
        return Err(ApiError::Conflict(
            "second factor is not enabled".to_string(),
        ));
    }
    if !verify_password(&req.password, &user.password_hash) {
        return Err(ApiError::Unauthorized(GENERIC_LOGIN_ERROR.to_string()));
    }
    let secret = user
        .second_factor_secret_hex
        .as_deref()
        .ok_or_else(|| ApiError::Unauthorized("invalid second factor code".to_string()))?;
    let now = Utc::now();
    if verify_totp_code(
        secret,
        &req.code,
        now.timestamp(),
        user.second_factor_last_step,
    )
    .is_none()
    {
        return Err(ApiError::Unauthorized(
            "invalid second factor code".to_string(),
        ));
    }

    let updated = state
        .auth
        .disable_second_factor(user.user_id, Some(session.session_id))
        .await?;
    Ok(Json(updated))
}

async fn list_users(State(state): State<AppState>) -> Result<Json<UsersListResponse>, ApiError> {
    let users = state.auth.list_users().await?;
    Ok(Json(UsersListResponse { users }))
}

async fn create_user(
    State(state): State<AppState>,
    Json(req): Json<CreateUserRequest>,
) -> Result<(StatusCode, Json<UserPublic>), ApiError> {
    let username = validate_username(&req.username)?;
    validate_password(&req.password)?;
    let password_hash = hash_password(&req.password)?;
    let user = state
        .auth
        .create_user(&username, &password_hash, req.role)
        .await?;
    Ok((StatusCode::CREATED, Json(user)))
}

async fn deactivate_user(
    State(state): State<AppState>,
    Path(user_id): Path<Uuid>,
) -> Result<Json<UserPublic>, ApiError> {
    let user = state.auth.deactivate_user(user_id).await?;
    Ok(Json(user))
}

async fn reset_password(
    State(state): State<AppState>,
    Path(user_id): Path<Uuid>,
    Json(req): Json<ResetPasswordRequest>,
) -> Result<Json<UserPublic>, ApiError> {
    validate_password(&req.password)?;
    let password_hash = hash_password(&req.password)?;
    let user = state.auth.reset_password(user_id, &password_hash).await?;
    Ok(Json(user))
}

async fn revoke_user_sessions(
    State(state): State<AppState>,
    Path(user_id): Path<Uuid>,
) -> Result<Json<RevokeSessionsResponse>, ApiError> {
    if state.auth.find_user_by_id(user_id).await?.is_none() {
        return Err(ApiError::NotFound("user not found".to_string()));
    }
    state.auth.revoke_user_sessions(user_id).await?;
    Ok(Json(RevokeSessionsResponse {
        status: "sessions_revoked",
    }))
}

async fn reset_user_second_factor(
    State(state): State<AppState>,
    Path(user_id): Path<Uuid>,
) -> Result<Json<UserPublic>, ApiError> {
    if state.auth.find_user_by_id(user_id).await?.is_none() {
        return Err(ApiError::NotFound("user not found".to_string()));
    }
    let user = state.auth.disable_second_factor(user_id, None).await?;
    Ok(Json(user))
}
