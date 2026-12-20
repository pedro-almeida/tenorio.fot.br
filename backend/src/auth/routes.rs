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
use axum::routing::{get, post};
use axum::{Json, Router};
use chrono::{Duration, Utc};
use serde::Serialize;
use uuid::Uuid;

use crate::auth::middleware::{build_clear_cookie, build_session_cookie};
use crate::auth::models::{
    AuthenticatedSession, BootstrapRequest, CreateUserRequest, LoginRequest, LoginResponse,
    MeResponse, ResetPasswordRequest, Role, UserPublic, UsersListResponse,
};
use crate::auth::password::{
    constant_time_eq, generate_session_token, hash_password, validate_password, validate_username,
    verify_password,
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
}

pub fn protected_auth_routes() -> Router<AppState> {
    Router::new()
        .route("/api/v1/auth/me", get(me))
        .route("/api/v1/auth/logout", post(logout))
        .route("/api/v1/users", get(list_users).post(create_user))
        .route("/api/v1/users/{user_id}/deactivate", post(deactivate_user))
        .route(
            "/api/v1/users/{user_id}/reset-password",
            post(reset_password),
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
) -> Result<(HeaderMap, Json<LoginResponse>), ApiError> {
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
    state.login_limiter.clear(&username);

    let (raw_token, token_hash) = generate_session_token();
    let expires_at = now + Duration::seconds(state.auth_config.session_ttl_seconds);
    state
        .auth
        .create_session(record.user_id, &token_hash, expires_at)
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
            user: record.to_public(),
        }),
    ))
}

async fn me(Extension(session): Extension<AuthenticatedSession>) -> Json<MeResponse> {
    Json(MeResponse { user: session.user })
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
