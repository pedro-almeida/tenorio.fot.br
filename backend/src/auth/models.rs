/*
[PT-BR]: Modelos de dados de autenticação, papéis RBAC (owner/member/viewer), sessões e configuração via ambiente.
[EN-GB]: Authentication data models, RBAC roles (owner/member/viewer), sessions, and environment-based configuration.
[AI-CTX]:
@llm-context: Auth models at backend/src/auth/models.rs.
@llm-invariant: UserPublic never includes password_hash; Role is strictly owner, member, or viewer.
@llm-security: Reads AuthConfig exclusively from environment variables with safe defaults and zero hardcoded secrets.
*/

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Role {
    Owner,
    Member,
    Viewer,
}

impl Role {
    pub fn as_str(&self) -> &'static str {
        match self {
            Role::Owner => "owner",
            Role::Member => "member",
            Role::Viewer => "viewer",
        }
    }

    pub fn parse(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "owner" => Some(Role::Owner),
            "member" => Some(Role::Member),
            "viewer" => Some(Role::Viewer),
            _ => None,
        }
    }
}

#[derive(Debug, Clone)]
pub struct UserRecord {
    pub user_id: Uuid,
    pub username: String,
    pub password_hash: String,
    pub role: Role,
    pub active: bool,
    pub second_factor_enabled: bool,
    pub second_factor_secret_hex: Option<String>,
    pub second_factor_last_step: Option<i64>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

impl UserRecord {
    pub fn to_public(&self) -> UserPublic {
        UserPublic {
            user_id: self.user_id,
            username: self.username.clone(),
            role: self.role,
            active: self.active,
            second_factor_enabled: self.second_factor_enabled,
            created_at: self.created_at,
            updated_at: self.updated_at,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct UserPublic {
    pub user_id: Uuid,
    pub username: String,
    pub role: Role,
    pub active: bool,
    #[serde(default)]
    pub second_factor_enabled: bool,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

#[derive(Debug, Clone)]
pub struct SessionRecord {
    pub session_id: Uuid,
    pub user_id: Uuid,
    pub token_hash: String,
    pub expires_at: DateTime<Utc>,
    pub created_at: DateTime<Utc>,
    pub last_seen_at: DateTime<Utc>,
    pub revoked_at: Option<DateTime<Utc>>,
    pub second_factor_verified_at: Option<DateTime<Utc>>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct SessionMetadata {
    pub session_id: Uuid,
    pub created_at: DateTime<Utc>,
    pub last_seen_at: DateTime<Utc>,
    pub expires_at: DateTime<Utc>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub revoked_at: Option<DateTime<Utc>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub second_factor_verified_at: Option<DateTime<Utc>>,
    pub current: bool,
}

#[derive(Debug, Serialize)]
pub struct SessionsListResponse {
    pub sessions: Vec<SessionMetadata>,
}

#[derive(Debug, Clone)]
pub struct SecondFactorChallengeRecord {
    pub challenge_id: Uuid,
    pub user_id: Uuid,
    pub challenge_hash: String,
    pub expires_at: DateTime<Utc>,
    pub created_at: DateTime<Utc>,
    pub consumed_at: Option<DateTime<Utc>>,
}

#[derive(Debug, Clone)]
pub struct AuthenticatedSession {
    pub session_id: Uuid,
    pub user: UserPublic,
    pub second_factor_verified: bool,
}

#[derive(Debug, Deserialize)]
pub struct BootstrapRequest {
    pub setup_token: String,
    pub username: String,
    pub password: String,
}

#[derive(Debug, Deserialize)]
pub struct LoginRequest {
    pub username: String,
    pub password: String,
    #[serde(default)]
    pub second_factor_code: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct LoginResponse {
    pub user: UserPublic,
    pub second_factor_verified: bool,
}

#[derive(Debug, Serialize)]
pub struct SecondFactorChallengeResponse {
    pub status: &'static str,
    pub challenge_token: String,
    pub expires_at: DateTime<Utc>,
}

#[derive(Debug, Deserialize)]
pub struct VerifySecondFactorLoginRequest {
    pub challenge_token: String,
    pub code: String,
}

#[derive(Debug, Serialize)]
pub struct SecondFactorSetupResponse {
    pub secret_hex: String,
    pub algorithm: &'static str,
    pub digits: u32,
    pub period_seconds: i64,
}

#[derive(Debug, Deserialize)]
pub struct EnableSecondFactorRequest {
    pub code: String,
}

#[derive(Debug, Deserialize)]
pub struct DisableSecondFactorRequest {
    pub password: String,
    pub code: String,
}

#[derive(Debug, Serialize)]
pub struct RevokeSessionsResponse {
    pub status: &'static str,
}

#[derive(Debug, Serialize)]
pub struct MeResponse {
    pub user: UserPublic,
    pub second_factor_verified: bool,
}

#[derive(Debug, Deserialize)]
pub struct CreateUserRequest {
    pub username: String,
    pub password: String,
    pub role: Role,
}

#[derive(Debug, Deserialize)]
pub struct ResetPasswordRequest {
    pub password: String,
}

#[derive(Debug, Serialize)]
pub struct UsersListResponse {
    pub users: Vec<UserPublic>,
}

pub const DEFAULT_GALLERY_TOKEN_TTL_HOURS: i64 = 168; // 7 days
pub const MIN_GALLERY_TOKEN_TTL_HOURS: i64 = 1;
pub const MAX_GALLERY_TOKEN_TTL_HOURS: i64 = 720; // 30 days
pub const MAX_GALLERY_TOKEN_LABEL_LEN: usize = 120;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum GalleryTokenRole {
    #[default]
    Guest,
    Editor,
}

impl GalleryTokenRole {
    pub fn as_str(&self) -> &'static str {
        match self {
            GalleryTokenRole::Guest => "guest",
            GalleryTokenRole::Editor => "editor",
        }
    }

    pub fn parse(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "guest" => Some(GalleryTokenRole::Guest),
            "editor" => Some(GalleryTokenRole::Editor),
            _ => None,
        }
    }
}

#[derive(Debug, Clone)]
pub struct GalleryAccessTokenRecord {
    pub token_id: Uuid,
    pub gallery_id: String,
    pub token_hash: String,
    pub role: GalleryTokenRole,
    pub label: Option<String>,
    pub expires_at: DateTime<Utc>,
    pub revoked_at: Option<DateTime<Utc>>,
    pub created_by: Uuid,
    pub created_at: DateTime<Utc>,
    pub last_used_at: Option<DateTime<Utc>>,
}

impl GalleryAccessTokenRecord {
    pub fn to_metadata(&self) -> GalleryAccessTokenMetadata {
        GalleryAccessTokenMetadata {
            token_id: self.token_id,
            gallery_id: self.gallery_id.clone(),
            role: self.role,
            label: self.label.clone(),
            expires_at: self.expires_at,
            revoked_at: self.revoked_at,
            created_by: self.created_by,
            created_at: self.created_at,
            last_used_at: self.last_used_at,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct GalleryAccessTokenMetadata {
    pub token_id: Uuid,
    pub gallery_id: String,
    #[serde(default)]
    pub role: GalleryTokenRole,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    pub expires_at: DateTime<Utc>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub revoked_at: Option<DateTime<Utc>>,
    pub created_by: Uuid,
    pub created_at: DateTime<Utc>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_used_at: Option<DateTime<Utc>>,
}

#[derive(Debug, Deserialize, Default)]
pub struct IssueGalleryTokenRequest {
    #[serde(default)]
    pub expires_in_hours: Option<i64>,
    #[serde(default)]
    pub label: Option<String>,
    #[serde(default)]
    pub role: Option<GalleryTokenRole>,
}

#[derive(Debug, Serialize)]
pub struct IssueGalleryTokenResponse {
    pub token: String,
    pub header_name: &'static str,
    pub token_id: Uuid,
    pub gallery_id: String,
    pub role: GalleryTokenRole,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    pub expires_at: DateTime<Utc>,
    pub created_by: Uuid,
    pub created_at: DateTime<Utc>,
}

#[derive(Debug, Serialize)]
pub struct GalleryTokensListResponse {
    pub tokens: Vec<GalleryAccessTokenMetadata>,
}

#[derive(Debug, Clone)]
pub struct GalleryTokenScope {
    pub token_id: Uuid,
    pub gallery_id: String,
    pub role: GalleryTokenRole,
}

#[derive(Debug, Clone)]
pub struct AuthConfig {
    pub cookie_secure: bool,
    pub session_ttl_seconds: i64,
    pub bootstrap_token: Option<String>,
    pub max_login_attempts: u32,
    pub lockout_seconds: i64,
}

impl Default for AuthConfig {
    fn default() -> Self {
        Self {
            cookie_secure: false,
            session_ttl_seconds: 28_800, // 8 hours
            bootstrap_token: None,
            max_login_attempts: 5,
            lockout_seconds: 300, // 5 minutes
        }
    }
}

impl AuthConfig {
    pub fn from_env() -> Self {
        let cookie_secure = std::env::var("AUTH_COOKIE_SECURE")
            .ok()
            .map(|v| matches!(v.trim().to_ascii_lowercase().as_str(), "1" | "true" | "yes"))
            .unwrap_or(false)
            || std::env::var("APP_ENV")
                .ok()
                .map(|v| v.trim().eq_ignore_ascii_case("production"))
                .unwrap_or(false);

        let session_ttl_seconds = std::env::var("AUTH_SESSION_TTL_SECONDS")
            .ok()
            .and_then(|v| v.trim().parse::<i64>().ok())
            .filter(|&v| v > 0)
            .unwrap_or(28_800);

        let bootstrap_token = std::env::var("AUTH_BOOTSTRAP_TOKEN")
            .ok()
            .map(|v| v.trim().to_string())
            .filter(|v| !v.is_empty());

        let max_login_attempts = std::env::var("AUTH_MAX_LOGIN_ATTEMPTS")
            .ok()
            .and_then(|v| v.trim().parse::<u32>().ok())
            .filter(|&v| v > 0)
            .unwrap_or(5);

        let lockout_seconds = std::env::var("AUTH_LOCKOUT_SECONDS")
            .ok()
            .and_then(|v| v.trim().parse::<i64>().ok())
            .filter(|&v| v > 0)
            .unwrap_or(300);

        Self {
            cookie_secure,
            session_ttl_seconds,
            bootstrap_token,
            max_login_attempts,
            lockout_seconds,
        }
    }
}
