/*
[PT-BR]: Trait AuthStore, implementação em memória para testes e bootstrap inicial do primeiro owner via ambiente.
[EN-GB]: AuthStore trait, in-memory implementation for tests, and initial first-owner bootstrap from environment variables.
[AI-CTX]:
@llm-context: Auth store abstraction at backend/src/auth/store.rs.
@llm-invariant: Forbids deactivating the last active owner and revokes sessions on deactivation or password reset.
@llm-security: Stores password_hash and token_hash only; bootstrap_owner_from_env is a no-op once any owner exists.
*/

use std::collections::HashMap;
use std::sync::Arc;

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use tokio::sync::RwLock;
use uuid::Uuid;

use crate::auth::models::{
    GalleryAccessTokenMetadata, GalleryAccessTokenRecord, GalleryTokenRole, Role,
    SecondFactorChallengeRecord, SessionRecord, UserPublic, UserRecord,
};
use crate::auth::password::{validate_argon2id_hash, validate_username};
use crate::error::ApiError;

#[async_trait]
pub trait AuthStore: Send + Sync {
    async fn has_any_owner(&self) -> Result<bool, ApiError>;
    async fn create_user(
        &self,
        username: &str,
        password_hash: &str,
        role: Role,
    ) -> Result<UserPublic, ApiError>;
    async fn find_user_by_username(&self, username: &str) -> Result<Option<UserRecord>, ApiError>;
    async fn find_user_record_by_id(&self, user_id: Uuid) -> Result<Option<UserRecord>, ApiError>;
    async fn find_user_by_id(&self, user_id: Uuid) -> Result<Option<UserPublic>, ApiError>;
    async fn list_users(&self) -> Result<Vec<UserPublic>, ApiError>;
    async fn deactivate_user(&self, user_id: Uuid) -> Result<UserPublic, ApiError>;
    async fn reset_password(
        &self,
        user_id: Uuid,
        new_password_hash: &str,
    ) -> Result<UserPublic, ApiError>;
    async fn set_pending_second_factor_secret(
        &self,
        user_id: Uuid,
        secret_hex: &str,
    ) -> Result<(), ApiError>;
    async fn enable_second_factor(
        &self,
        user_id: Uuid,
        last_step: i64,
        current_session_id: Uuid,
        verified_at: DateTime<Utc>,
    ) -> Result<UserPublic, ApiError>;
    async fn disable_second_factor(
        &self,
        user_id: Uuid,
        keep_session_id: Option<Uuid>,
    ) -> Result<UserPublic, ApiError>;
    async fn update_second_factor_last_step(
        &self,
        user_id: Uuid,
        last_step: i64,
    ) -> Result<(), ApiError>;
    async fn create_second_factor_challenge(
        &self,
        user_id: Uuid,
        challenge_hash: &str,
        expires_at: DateTime<Utc>,
    ) -> Result<SecondFactorChallengeRecord, ApiError>;
    async fn get_second_factor_challenge_with_user(
        &self,
        challenge_hash: &str,
    ) -> Result<Option<(SecondFactorChallengeRecord, UserRecord)>, ApiError>;
    async fn consume_second_factor_challenge(
        &self,
        challenge_id: Uuid,
        consumed_at: DateTime<Utc>,
    ) -> Result<bool, ApiError>;
    async fn create_session(
        &self,
        user_id: Uuid,
        token_hash: &str,
        expires_at: DateTime<Utc>,
    ) -> Result<SessionRecord, ApiError>;
    async fn create_verified_session(
        &self,
        user_id: Uuid,
        token_hash: &str,
        expires_at: DateTime<Utc>,
        second_factor_verified_at: Option<DateTime<Utc>>,
    ) -> Result<SessionRecord, ApiError>;
    async fn get_session_with_user(
        &self,
        token_hash: &str,
    ) -> Result<Option<(SessionRecord, UserPublic)>, ApiError>;
    async fn list_user_sessions(&self, user_id: Uuid) -> Result<Vec<SessionRecord>, ApiError>;
    async fn touch_session(&self, session_id: Uuid, seen_at: DateTime<Utc>)
        -> Result<(), ApiError>;
    async fn mark_session_second_factor_verified(
        &self,
        session_id: Uuid,
        verified_at: DateTime<Utc>,
    ) -> Result<(), ApiError>;
    async fn revoke_session(&self, session_id: Uuid) -> Result<(), ApiError>;
    async fn revoke_user_sessions(&self, user_id: Uuid) -> Result<(), ApiError>;
    async fn revoke_other_user_sessions(
        &self,
        user_id: Uuid,
        keep_session_id: Uuid,
    ) -> Result<(), ApiError>;
    async fn create_gallery_token(
        &self,
        gallery_id: &str,
        token_hash: &str,
        role: GalleryTokenRole,
        label: Option<&str>,
        expires_at: DateTime<Utc>,
        created_by: Uuid,
    ) -> Result<GalleryAccessTokenRecord, ApiError>;
    async fn find_gallery_token_by_hash(
        &self,
        token_hash: &str,
    ) -> Result<Option<GalleryAccessTokenRecord>, ApiError>;
    async fn list_gallery_tokens(
        &self,
        gallery_id: &str,
    ) -> Result<Vec<GalleryAccessTokenMetadata>, ApiError>;
    async fn revoke_gallery_token(
        &self,
        gallery_id: &str,
        token_id: Uuid,
    ) -> Result<GalleryAccessTokenMetadata, ApiError>;
    async fn touch_gallery_token(
        &self,
        token_id: Uuid,
        used_at: DateTime<Utc>,
    ) -> Result<(), ApiError>;
}

#[derive(Default)]
struct InMemoryState {
    users: HashMap<Uuid, UserRecord>,
    sessions: HashMap<Uuid, SessionRecord>,
    second_factor_challenges: HashMap<Uuid, SecondFactorChallengeRecord>,
    gallery_tokens: HashMap<Uuid, GalleryAccessTokenRecord>,
}

#[derive(Clone, Default)]
pub struct InMemoryAuthStore {
    inner: Arc<RwLock<InMemoryState>>,
}

impl InMemoryAuthStore {
    pub fn new() -> Self {
        Self::default()
    }
}

#[async_trait]
impl AuthStore for InMemoryAuthStore {
    async fn has_any_owner(&self) -> Result<bool, ApiError> {
        let state = self.inner.read().await;
        Ok(state.users.values().any(|u| u.role == Role::Owner))
    }

    async fn create_user(
        &self,
        username: &str,
        password_hash: &str,
        role: Role,
    ) -> Result<UserPublic, ApiError> {
        let mut state = self.inner.write().await;
        if state.users.values().any(|u| u.username == username) {
            return Err(ApiError::Conflict(format!(
                "username '{username}' already exists"
            )));
        }
        let now = Utc::now();
        let record = UserRecord {
            user_id: Uuid::new_v4(),
            username: username.to_string(),
            password_hash: password_hash.to_string(),
            role,
            active: true,
            second_factor_enabled: false,
            second_factor_secret_hex: None,
            second_factor_last_step: None,
            created_at: now,
            updated_at: now,
        };
        let public = record.to_public();
        state.users.insert(record.user_id, record);
        Ok(public)
    }

    async fn find_user_by_username(&self, username: &str) -> Result<Option<UserRecord>, ApiError> {
        let state = self.inner.read().await;
        Ok(state
            .users
            .values()
            .find(|u| u.username == username)
            .cloned())
    }

    async fn find_user_record_by_id(&self, user_id: Uuid) -> Result<Option<UserRecord>, ApiError> {
        let state = self.inner.read().await;
        Ok(state.users.get(&user_id).cloned())
    }

    async fn find_user_by_id(&self, user_id: Uuid) -> Result<Option<UserPublic>, ApiError> {
        let state = self.inner.read().await;
        Ok(state.users.get(&user_id).map(UserRecord::to_public))
    }

    async fn list_users(&self) -> Result<Vec<UserPublic>, ApiError> {
        let state = self.inner.read().await;
        let mut list: Vec<UserPublic> = state.users.values().map(UserRecord::to_public).collect();
        list.sort_by(|a, b| a.username.cmp(&b.username));
        Ok(list)
    }

    async fn deactivate_user(&self, user_id: Uuid) -> Result<UserPublic, ApiError> {
        let mut state = self.inner.write().await;
        let target = state
            .users
            .get(&user_id)
            .ok_or_else(|| ApiError::NotFound("user not found".to_string()))?;
        if target.role == Role::Owner && target.active {
            let active_owners = state
                .users
                .values()
                .filter(|u| u.role == Role::Owner && u.active)
                .count();
            if active_owners <= 1 {
                return Err(ApiError::Conflict(
                    "cannot deactivate the last active owner".to_string(),
                ));
            }
        }
        let now = Utc::now();
        let user = state
            .users
            .get_mut(&user_id)
            .ok_or_else(|| ApiError::NotFound("user not found".to_string()))?;
        user.active = false;
        user.updated_at = now;
        let public = user.to_public();
        for session in state.sessions.values_mut() {
            if session.user_id == user_id && session.revoked_at.is_none() {
                session.revoked_at = Some(now);
            }
        }
        for challenge in state.second_factor_challenges.values_mut() {
            if challenge.user_id == user_id && challenge.consumed_at.is_none() {
                challenge.consumed_at = Some(now);
            }
        }
        Ok(public)
    }

    async fn reset_password(
        &self,
        user_id: Uuid,
        new_password_hash: &str,
    ) -> Result<UserPublic, ApiError> {
        let mut state = self.inner.write().await;
        let now = Utc::now();
        let user = state
            .users
            .get_mut(&user_id)
            .ok_or_else(|| ApiError::NotFound("user not found".to_string()))?;
        user.password_hash = new_password_hash.to_string();
        user.updated_at = now;
        let public = user.to_public();
        for session in state.sessions.values_mut() {
            if session.user_id == user_id && session.revoked_at.is_none() {
                session.revoked_at = Some(now);
            }
        }
        for challenge in state.second_factor_challenges.values_mut() {
            if challenge.user_id == user_id && challenge.consumed_at.is_none() {
                challenge.consumed_at = Some(now);
            }
        }
        Ok(public)
    }

    async fn set_pending_second_factor_secret(
        &self,
        user_id: Uuid,
        secret_hex: &str,
    ) -> Result<(), ApiError> {
        let mut state = self.inner.write().await;
        let now = Utc::now();
        let user = state
            .users
            .get_mut(&user_id)
            .ok_or_else(|| ApiError::NotFound("user not found".to_string()))?;
        user.second_factor_secret_hex = Some(secret_hex.to_string());
        user.second_factor_last_step = None;
        user.updated_at = now;
        Ok(())
    }

    async fn enable_second_factor(
        &self,
        user_id: Uuid,
        last_step: i64,
        current_session_id: Uuid,
        verified_at: DateTime<Utc>,
    ) -> Result<UserPublic, ApiError> {
        let mut state = self.inner.write().await;
        let user = state
            .users
            .get_mut(&user_id)
            .ok_or_else(|| ApiError::NotFound("user not found".to_string()))?;
        user.second_factor_enabled = true;
        user.second_factor_last_step = Some(last_step);
        user.updated_at = verified_at;
        let public = user.to_public();

        for session in state.sessions.values_mut() {
            if session.user_id == user_id {
                if session.session_id == current_session_id {
                    session.second_factor_verified_at = Some(verified_at);
                } else if session.revoked_at.is_none() {
                    session.revoked_at = Some(verified_at);
                }
            }
        }
        Ok(public)
    }

    async fn disable_second_factor(
        &self,
        user_id: Uuid,
        keep_session_id: Option<Uuid>,
    ) -> Result<UserPublic, ApiError> {
        let mut state = self.inner.write().await;
        let now = Utc::now();
        let user = state
            .users
            .get_mut(&user_id)
            .ok_or_else(|| ApiError::NotFound("user not found".to_string()))?;
        user.second_factor_enabled = false;
        user.second_factor_secret_hex = None;
        user.second_factor_last_step = None;
        user.updated_at = now;
        let public = user.to_public();

        for challenge in state.second_factor_challenges.values_mut() {
            if challenge.user_id == user_id && challenge.consumed_at.is_none() {
                challenge.consumed_at = Some(now);
            }
        }
        for session in state.sessions.values_mut() {
            if session.user_id == user_id
                && session.revoked_at.is_none()
                && Some(session.session_id) != keep_session_id
            {
                session.revoked_at = Some(now);
            }
        }
        Ok(public)
    }

    async fn update_second_factor_last_step(
        &self,
        user_id: Uuid,
        last_step: i64,
    ) -> Result<(), ApiError> {
        let mut state = self.inner.write().await;
        if let Some(user) = state.users.get_mut(&user_id) {
            user.second_factor_last_step = Some(last_step);
            user.updated_at = Utc::now();
        }
        Ok(())
    }

    async fn create_second_factor_challenge(
        &self,
        user_id: Uuid,
        challenge_hash: &str,
        expires_at: DateTime<Utc>,
    ) -> Result<SecondFactorChallengeRecord, ApiError> {
        let mut state = self.inner.write().await;
        let now = Utc::now();
        let record = SecondFactorChallengeRecord {
            challenge_id: Uuid::new_v4(),
            user_id,
            challenge_hash: challenge_hash.to_string(),
            expires_at,
            created_at: now,
            consumed_at: None,
        };
        state
            .second_factor_challenges
            .insert(record.challenge_id, record.clone());
        Ok(record)
    }

    async fn get_second_factor_challenge_with_user(
        &self,
        challenge_hash: &str,
    ) -> Result<Option<(SecondFactorChallengeRecord, UserRecord)>, ApiError> {
        let state = self.inner.read().await;
        let Some(challenge) = state
            .second_factor_challenges
            .values()
            .find(|c| c.challenge_hash == challenge_hash)
            .cloned()
        else {
            return Ok(None);
        };
        let Some(user) = state.users.get(&challenge.user_id).cloned() else {
            return Ok(None);
        };
        Ok(Some((challenge, user)))
    }

    async fn consume_second_factor_challenge(
        &self,
        challenge_id: Uuid,
        consumed_at: DateTime<Utc>,
    ) -> Result<bool, ApiError> {
        let mut state = self.inner.write().await;
        if let Some(challenge) = state.second_factor_challenges.get_mut(&challenge_id) {
            if challenge.consumed_at.is_none() {
                challenge.consumed_at = Some(consumed_at);
                return Ok(true);
            }
        }
        Ok(false)
    }

    async fn create_session(
        &self,
        user_id: Uuid,
        token_hash: &str,
        expires_at: DateTime<Utc>,
    ) -> Result<SessionRecord, ApiError> {
        self.create_verified_session(user_id, token_hash, expires_at, None)
            .await
    }

    async fn create_verified_session(
        &self,
        user_id: Uuid,
        token_hash: &str,
        expires_at: DateTime<Utc>,
        second_factor_verified_at: Option<DateTime<Utc>>,
    ) -> Result<SessionRecord, ApiError> {
        let mut state = self.inner.write().await;
        let now = Utc::now();
        let session = SessionRecord {
            session_id: Uuid::new_v4(),
            user_id,
            token_hash: token_hash.to_string(),
            expires_at,
            created_at: now,
            last_seen_at: now,
            revoked_at: None,
            second_factor_verified_at,
        };
        state.sessions.insert(session.session_id, session.clone());
        Ok(session)
    }

    async fn get_session_with_user(
        &self,
        token_hash: &str,
    ) -> Result<Option<(SessionRecord, UserPublic)>, ApiError> {
        let state = self.inner.read().await;
        let Some(session) = state
            .sessions
            .values()
            .find(|s| s.token_hash == token_hash)
            .cloned()
        else {
            return Ok(None);
        };
        let Some(user) = state.users.get(&session.user_id).map(UserRecord::to_public) else {
            return Ok(None);
        };
        Ok(Some((session, user)))
    }

    async fn list_user_sessions(&self, user_id: Uuid) -> Result<Vec<SessionRecord>, ApiError> {
        let state = self.inner.read().await;
        let mut list: Vec<SessionRecord> = state
            .sessions
            .values()
            .filter(|s| s.user_id == user_id)
            .cloned()
            .collect();
        list.sort_by_key(|s| std::cmp::Reverse(s.created_at));
        Ok(list)
    }

    async fn touch_session(
        &self,
        session_id: Uuid,
        seen_at: DateTime<Utc>,
    ) -> Result<(), ApiError> {
        let mut state = self.inner.write().await;
        if let Some(session) = state.sessions.get_mut(&session_id) {
            session.last_seen_at = seen_at;
        }
        Ok(())
    }

    async fn mark_session_second_factor_verified(
        &self,
        session_id: Uuid,
        verified_at: DateTime<Utc>,
    ) -> Result<(), ApiError> {
        let mut state = self.inner.write().await;
        if let Some(session) = state.sessions.get_mut(&session_id) {
            session.second_factor_verified_at = Some(verified_at);
        }
        Ok(())
    }

    async fn revoke_session(&self, session_id: Uuid) -> Result<(), ApiError> {
        let mut state = self.inner.write().await;
        if let Some(session) = state.sessions.get_mut(&session_id) {
            session.revoked_at = Some(Utc::now());
        }
        Ok(())
    }

    async fn revoke_user_sessions(&self, user_id: Uuid) -> Result<(), ApiError> {
        let mut state = self.inner.write().await;
        let now = Utc::now();
        for session in state.sessions.values_mut() {
            if session.user_id == user_id && session.revoked_at.is_none() {
                session.revoked_at = Some(now);
            }
        }
        Ok(())
    }

    async fn revoke_other_user_sessions(
        &self,
        user_id: Uuid,
        keep_session_id: Uuid,
    ) -> Result<(), ApiError> {
        let mut state = self.inner.write().await;
        let now = Utc::now();
        for session in state.sessions.values_mut() {
            if session.user_id == user_id
                && session.session_id != keep_session_id
                && session.revoked_at.is_none()
            {
                session.revoked_at = Some(now);
            }
        }
        Ok(())
    }

    async fn create_gallery_token(
        &self,
        gallery_id: &str,
        token_hash: &str,
        role: GalleryTokenRole,
        label: Option<&str>,
        expires_at: DateTime<Utc>,
        created_by: Uuid,
    ) -> Result<GalleryAccessTokenRecord, ApiError> {
        let mut state = self.inner.write().await;
        let now = Utc::now();
        let record = GalleryAccessTokenRecord {
            token_id: Uuid::new_v4(),
            gallery_id: gallery_id.to_string(),
            token_hash: token_hash.to_string(),
            role,
            label: label.map(str::to_string),
            expires_at,
            revoked_at: None,
            created_by,
            created_at: now,
            last_used_at: None,
        };
        state.gallery_tokens.insert(record.token_id, record.clone());
        Ok(record)
    }

    async fn find_gallery_token_by_hash(
        &self,
        token_hash: &str,
    ) -> Result<Option<GalleryAccessTokenRecord>, ApiError> {
        let state = self.inner.read().await;
        Ok(state
            .gallery_tokens
            .values()
            .find(|t| t.token_hash == token_hash)
            .cloned())
    }

    async fn list_gallery_tokens(
        &self,
        gallery_id: &str,
    ) -> Result<Vec<GalleryAccessTokenMetadata>, ApiError> {
        let state = self.inner.read().await;
        let mut list: Vec<GalleryAccessTokenMetadata> = state
            .gallery_tokens
            .values()
            .filter(|t| t.gallery_id == gallery_id)
            .map(GalleryAccessTokenRecord::to_metadata)
            .collect();
        list.sort_by_key(|a| std::cmp::Reverse(a.created_at));
        Ok(list)
    }

    async fn revoke_gallery_token(
        &self,
        gallery_id: &str,
        token_id: Uuid,
    ) -> Result<GalleryAccessTokenMetadata, ApiError> {
        let mut state = self.inner.write().await;
        let record = state
            .gallery_tokens
            .get_mut(&token_id)
            .filter(|t| t.gallery_id == gallery_id)
            .ok_or_else(|| ApiError::NotFound("gallery token not found".to_string()))?;
        if record.revoked_at.is_none() {
            record.revoked_at = Some(Utc::now());
        }
        Ok(record.to_metadata())
    }

    async fn touch_gallery_token(
        &self,
        token_id: Uuid,
        used_at: DateTime<Utc>,
    ) -> Result<(), ApiError> {
        let mut state = self.inner.write().await;
        if let Some(record) = state.gallery_tokens.get_mut(&token_id) {
            record.last_used_at = Some(used_at);
        }
        Ok(())
    }
}

pub async fn bootstrap_owner_from_env(auth: &dyn AuthStore) -> Result<bool, ApiError> {
    if auth.has_any_owner().await? {
        return Ok(false);
    }
    let username = std::env::var("AUTH_BOOTSTRAP_USERNAME")
        .ok()
        .map(|v| v.trim().to_string())
        .filter(|v| !v.is_empty());
    let password_hash = std::env::var("AUTH_BOOTSTRAP_PASSWORD_HASH")
        .ok()
        .map(|v| v.trim().to_string())
        .filter(|v| !v.is_empty());

    match (username, password_hash) {
        (Some(raw_user), Some(raw_hash)) => {
            let normalized = validate_username(&raw_user)?;
            validate_argon2id_hash(&raw_hash)?;
            auth.create_user(&normalized, &raw_hash, Role::Owner)
                .await?;
            Ok(true)
        }
        _ => Ok(false),
    }
}
