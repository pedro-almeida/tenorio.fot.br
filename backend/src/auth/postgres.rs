/*
[PT-BR]: Implementação PostgreSQL do AuthStore usando SQLx com consultas parametrizadas.
[EN-GB]: PostgreSQL implementation of AuthStore using SQLx with parameterised queries.
[AI-CTX]:
@llm-context: PostgreSQL auth store at backend/src/auth/postgres.rs.
@llm-invariant: Uses parameterised queries only; maps unique violations (23505) to 409 Conflict; never logs password hashes or tokens.
@llm-security: Revokes active sessions atomically inside transactions on deactivation or password reset.
*/

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use sqlx::{PgPool, Row};
use uuid::Uuid;

use crate::auth::models::{
    GalleryAccessTokenMetadata, GalleryAccessTokenRecord, GalleryTokenRole, Role,
    SecondFactorChallengeRecord, SessionRecord, UserPublic, UserRecord,
};
use crate::auth::store::AuthStore;
use crate::error::ApiError;

#[derive(Clone)]
pub struct PgAuthStore {
    pool: PgPool,
}

impl PgAuthStore {
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }
}

fn map_user_public(row: &sqlx::postgres::PgRow) -> Result<UserPublic, ApiError> {
    let role_str: String = row.try_get("role")?;
    let role = Role::parse(&role_str)
        .ok_or_else(|| ApiError::Internal(format!("invalid stored role: {role_str}")))?;
    Ok(UserPublic {
        user_id: row.try_get("user_id")?,
        username: row.try_get("username")?,
        role,
        active: row.try_get("active")?,
        second_factor_enabled: row.try_get("second_factor_enabled")?,
        created_at: row.try_get("created_at")?,
        updated_at: row.try_get("updated_at")?,
    })
}

fn map_user_record(row: &sqlx::postgres::PgRow) -> Result<UserRecord, ApiError> {
    let role_str: String = row.try_get("role")?;
    let role = Role::parse(&role_str)
        .ok_or_else(|| ApiError::Internal(format!("invalid stored role: {role_str}")))?;
    Ok(UserRecord {
        user_id: row.try_get("user_id")?,
        username: row.try_get("username")?,
        password_hash: row.try_get("password_hash")?,
        role,
        active: row.try_get("active")?,
        second_factor_enabled: row.try_get("second_factor_enabled")?,
        second_factor_secret_hex: row.try_get("second_factor_secret_hex")?,
        second_factor_last_step: row.try_get("second_factor_last_step")?,
        created_at: row.try_get("created_at")?,
        updated_at: row.try_get("updated_at")?,
    })
}

fn map_session_record(row: &sqlx::postgres::PgRow) -> Result<SessionRecord, ApiError> {
    Ok(SessionRecord {
        session_id: row.try_get("session_id")?,
        user_id: row.try_get("user_id")?,
        token_hash: row.try_get("token_hash")?,
        expires_at: row.try_get("expires_at")?,
        created_at: row.try_get("created_at")?,
        last_seen_at: row.try_get("last_seen_at")?,
        revoked_at: row.try_get("revoked_at")?,
        second_factor_verified_at: row.try_get("second_factor_verified_at")?,
    })
}

fn is_unique_violation(err: &sqlx::Error) -> bool {
    if let sqlx::Error::Database(db_err) = err {
        return db_err.code().as_deref() == Some("23505");
    }
    false
}

#[async_trait]
impl AuthStore for PgAuthStore {
    async fn has_any_owner(&self) -> Result<bool, ApiError> {
        let exists: bool =
            sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM users WHERE role = 'owner')")
                .fetch_one(&self.pool)
                .await?;
        Ok(exists)
    }

    async fn create_user(
        &self,
        username: &str,
        password_hash: &str,
        role: Role,
    ) -> Result<UserPublic, ApiError> {
        let user_id = Uuid::new_v4();
        let row = sqlx::query(
            r#"
            INSERT INTO users (user_id, username, password_hash, role, active)
            VALUES ($1, $2, $3, $4, TRUE)
            RETURNING user_id, username, role, active, second_factor_enabled, created_at, updated_at
            "#,
        )
        .bind(user_id)
        .bind(username)
        .bind(password_hash)
        .bind(role.as_str())
        .fetch_one(&self.pool)
        .await
        .map_err(|err| {
            if is_unique_violation(&err) {
                ApiError::Conflict(format!("username '{username}' already exists"))
            } else {
                ApiError::Database(err)
            }
        })?;
        map_user_public(&row)
    }

    async fn find_user_by_username(&self, username: &str) -> Result<Option<UserRecord>, ApiError> {
        let row = sqlx::query(
            r#"
            SELECT
                user_id, username, password_hash, role, active,
                second_factor_enabled, second_factor_secret_hex, second_factor_last_step,
                created_at, updated_at
            FROM users
            WHERE username = $1
            "#,
        )
        .bind(username)
        .fetch_optional(&self.pool)
        .await?;

        row.as_ref().map(map_user_record).transpose()
    }

    async fn find_user_record_by_id(&self, user_id: Uuid) -> Result<Option<UserRecord>, ApiError> {
        let row = sqlx::query(
            r#"
            SELECT
                user_id, username, password_hash, role, active,
                second_factor_enabled, second_factor_secret_hex, second_factor_last_step,
                created_at, updated_at
            FROM users
            WHERE user_id = $1
            "#,
        )
        .bind(user_id)
        .fetch_optional(&self.pool)
        .await?;
        row.as_ref().map(map_user_record).transpose()
    }

    async fn find_user_by_id(&self, user_id: Uuid) -> Result<Option<UserPublic>, ApiError> {
        let row = sqlx::query(
            r#"
            SELECT user_id, username, role, active, second_factor_enabled, created_at, updated_at
            FROM users
            WHERE user_id = $1
            "#,
        )
        .bind(user_id)
        .fetch_optional(&self.pool)
        .await?;
        row.as_ref().map(map_user_public).transpose()
    }

    async fn list_users(&self) -> Result<Vec<UserPublic>, ApiError> {
        let rows = sqlx::query(
            r#"
            SELECT user_id, username, role, active, second_factor_enabled, created_at, updated_at
            FROM users
            ORDER BY username ASC
            "#,
        )
        .fetch_all(&self.pool)
        .await?;
        rows.iter().map(map_user_public).collect()
    }

    async fn deactivate_user(&self, user_id: Uuid) -> Result<UserPublic, ApiError> {
        let mut tx = self.pool.begin().await?;
        let target_row =
            sqlx::query("SELECT role, active FROM users WHERE user_id = $1 FOR UPDATE")
                .bind(user_id)
                .fetch_optional(&mut *tx)
                .await?
                .ok_or_else(|| ApiError::NotFound("user not found".to_string()))?;

        let role_str: String = target_row.try_get("role")?;
        let active: bool = target_row.try_get("active")?;
        if role_str == "owner" && active {
            let active_owners: i64 = sqlx::query_scalar(
                "SELECT COUNT(*) FROM users WHERE role = 'owner' AND active = TRUE",
            )
            .fetch_one(&mut *tx)
            .await?;
            if active_owners <= 1 {
                return Err(ApiError::Conflict(
                    "cannot deactivate the last active owner".to_string(),
                ));
            }
        }

        let updated = sqlx::query(
            r#"
            UPDATE users
            SET active = FALSE, updated_at = NOW()
            WHERE user_id = $1
            RETURNING user_id, username, role, active, second_factor_enabled, created_at, updated_at
            "#,
        )
        .bind(user_id)
        .fetch_one(&mut *tx)
        .await?;

        sqlx::query(
            "UPDATE sessions SET revoked_at = NOW() WHERE user_id = $1 AND revoked_at IS NULL",
        )
        .bind(user_id)
        .execute(&mut *tx)
        .await?;

        sqlx::query(
            "UPDATE auth_second_factor_challenges SET consumed_at = NOW() WHERE user_id = $1 AND consumed_at IS NULL",
        )
        .bind(user_id)
        .execute(&mut *tx)
        .await?;

        tx.commit().await?;
        map_user_public(&updated)
    }

    async fn reset_password(
        &self,
        user_id: Uuid,
        new_password_hash: &str,
    ) -> Result<UserPublic, ApiError> {
        let mut tx = self.pool.begin().await?;
        let updated = sqlx::query(
            r#"
            UPDATE users
            SET password_hash = $2, updated_at = NOW()
            WHERE user_id = $1
            RETURNING user_id, username, role, active, second_factor_enabled, created_at, updated_at
            "#,
        )
        .bind(user_id)
        .bind(new_password_hash)
        .fetch_optional(&mut *tx)
        .await?
        .ok_or_else(|| ApiError::NotFound("user not found".to_string()))?;

        sqlx::query(
            "UPDATE sessions SET revoked_at = NOW() WHERE user_id = $1 AND revoked_at IS NULL",
        )
        .bind(user_id)
        .execute(&mut *tx)
        .await?;

        sqlx::query(
            "UPDATE auth_second_factor_challenges SET consumed_at = NOW() WHERE user_id = $1 AND consumed_at IS NULL",
        )
        .bind(user_id)
        .execute(&mut *tx)
        .await?;

        tx.commit().await?;
        map_user_public(&updated)
    }

    async fn set_pending_second_factor_secret(
        &self,
        user_id: Uuid,
        secret_hex: &str,
    ) -> Result<(), ApiError> {
        let result = sqlx::query(
            r#"
            UPDATE users
            SET second_factor_secret_hex = $2, second_factor_last_step = NULL, updated_at = NOW()
            WHERE user_id = $1
            "#,
        )
        .bind(user_id)
        .bind(secret_hex)
        .execute(&self.pool)
        .await?;
        if result.rows_affected() == 0 {
            return Err(ApiError::NotFound("user not found".to_string()));
        }
        Ok(())
    }

    async fn enable_second_factor(
        &self,
        user_id: Uuid,
        last_step: i64,
        current_session_id: Uuid,
        verified_at: DateTime<Utc>,
    ) -> Result<UserPublic, ApiError> {
        let mut tx = self.pool.begin().await?;
        let updated = sqlx::query(
            r#"
            UPDATE users
            SET second_factor_enabled = TRUE, second_factor_last_step = $2, updated_at = $3
            WHERE user_id = $1
            RETURNING user_id, username, role, active, second_factor_enabled, created_at, updated_at
            "#,
        )
        .bind(user_id)
        .bind(last_step)
        .bind(verified_at)
        .fetch_optional(&mut *tx)
        .await?
        .ok_or_else(|| ApiError::NotFound("user not found".to_string()))?;

        sqlx::query(
            "UPDATE sessions SET second_factor_verified_at = $2 WHERE session_id = $1 AND user_id = $3",
        )
        .bind(current_session_id)
        .bind(verified_at)
        .bind(user_id)
        .execute(&mut *tx)
        .await?;

        sqlx::query(
            "UPDATE sessions SET revoked_at = $3 WHERE user_id = $1 AND session_id <> $2 AND revoked_at IS NULL",
        )
        .bind(user_id)
        .bind(current_session_id)
        .bind(verified_at)
        .execute(&mut *tx)
        .await?;

        tx.commit().await?;
        map_user_public(&updated)
    }

    async fn disable_second_factor(
        &self,
        user_id: Uuid,
        keep_session_id: Option<Uuid>,
    ) -> Result<UserPublic, ApiError> {
        let mut tx = self.pool.begin().await?;
        let updated = sqlx::query(
            r#"
            UPDATE users
            SET
                second_factor_enabled = FALSE,
                second_factor_secret_hex = NULL,
                second_factor_last_step = NULL,
                updated_at = NOW()
            WHERE user_id = $1
            RETURNING user_id, username, role, active, second_factor_enabled, created_at, updated_at
            "#,
        )
        .bind(user_id)
        .fetch_optional(&mut *tx)
        .await?
        .ok_or_else(|| ApiError::NotFound("user not found".to_string()))?;

        sqlx::query(
            "UPDATE auth_second_factor_challenges SET consumed_at = NOW() WHERE user_id = $1 AND consumed_at IS NULL",
        )
        .bind(user_id)
        .execute(&mut *tx)
        .await?;

        match keep_session_id {
            Some(keep_id) => {
                sqlx::query(
                    "UPDATE sessions SET revoked_at = NOW() WHERE user_id = $1 AND session_id <> $2 AND revoked_at IS NULL",
                )
                .bind(user_id)
                .bind(keep_id)
                .execute(&mut *tx)
                .await?;
            }
            None => {
                sqlx::query(
                    "UPDATE sessions SET revoked_at = NOW() WHERE user_id = $1 AND revoked_at IS NULL",
                )
                .bind(user_id)
                .execute(&mut *tx)
                .await?;
            }
        }

        tx.commit().await?;
        map_user_public(&updated)
    }

    async fn update_second_factor_last_step(
        &self,
        user_id: Uuid,
        last_step: i64,
    ) -> Result<(), ApiError> {
        sqlx::query(
            "UPDATE users SET second_factor_last_step = $2, updated_at = NOW() WHERE user_id = $1",
        )
        .bind(user_id)
        .bind(last_step)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    async fn create_second_factor_challenge(
        &self,
        user_id: Uuid,
        challenge_hash: &str,
        expires_at: DateTime<Utc>,
    ) -> Result<SecondFactorChallengeRecord, ApiError> {
        let challenge_id = Uuid::new_v4();
        let row = sqlx::query(
            r#"
            INSERT INTO auth_second_factor_challenges (challenge_id, user_id, challenge_hash, expires_at)
            VALUES ($1, $2, $3, $4)
            RETURNING challenge_id, user_id, challenge_hash, expires_at, created_at, consumed_at
            "#,
        )
        .bind(challenge_id)
        .bind(user_id)
        .bind(challenge_hash)
        .bind(expires_at)
        .fetch_one(&self.pool)
        .await?;

        Ok(SecondFactorChallengeRecord {
            challenge_id: row.try_get("challenge_id")?,
            user_id: row.try_get("user_id")?,
            challenge_hash: row.try_get("challenge_hash")?,
            expires_at: row.try_get("expires_at")?,
            created_at: row.try_get("created_at")?,
            consumed_at: row.try_get("consumed_at")?,
        })
    }

    async fn get_second_factor_challenge_with_user(
        &self,
        challenge_hash: &str,
    ) -> Result<Option<(SecondFactorChallengeRecord, UserRecord)>, ApiError> {
        let row = sqlx::query(
            r#"
            SELECT
                c.challenge_id, c.user_id, c.challenge_hash, c.expires_at,
                c.created_at AS c_created_at, c.consumed_at,
                u.username, u.password_hash, u.role, u.active,
                u.second_factor_enabled, u.second_factor_secret_hex, u.second_factor_last_step,
                u.created_at AS u_created_at, u.updated_at AS u_updated_at
            FROM auth_second_factor_challenges c
            INNER JOIN users u ON u.user_id = c.user_id
            WHERE c.challenge_hash = $1
            "#,
        )
        .bind(challenge_hash)
        .fetch_optional(&self.pool)
        .await?;

        let Some(row) = row else {
            return Ok(None);
        };
        let role_str: String = row.try_get("role")?;
        let role = Role::parse(&role_str)
            .ok_or_else(|| ApiError::Internal(format!("invalid stored role: {role_str}")))?;
        let challenge = SecondFactorChallengeRecord {
            challenge_id: row.try_get("challenge_id")?,
            user_id: row.try_get("user_id")?,
            challenge_hash: row.try_get("challenge_hash")?,
            expires_at: row.try_get("expires_at")?,
            created_at: row.try_get("c_created_at")?,
            consumed_at: row.try_get("consumed_at")?,
        };
        let user = UserRecord {
            user_id: row.try_get("user_id")?,
            username: row.try_get("username")?,
            password_hash: row.try_get("password_hash")?,
            role,
            active: row.try_get("active")?,
            second_factor_enabled: row.try_get("second_factor_enabled")?,
            second_factor_secret_hex: row.try_get("second_factor_secret_hex")?,
            second_factor_last_step: row.try_get("second_factor_last_step")?,
            created_at: row.try_get("u_created_at")?,
            updated_at: row.try_get("u_updated_at")?,
        };
        Ok(Some((challenge, user)))
    }

    async fn consume_second_factor_challenge(
        &self,
        challenge_id: Uuid,
        consumed_at: DateTime<Utc>,
    ) -> Result<bool, ApiError> {
        let result = sqlx::query(
            r#"
            UPDATE auth_second_factor_challenges
            SET consumed_at = $2
            WHERE challenge_id = $1 AND consumed_at IS NULL
            "#,
        )
        .bind(challenge_id)
        .bind(consumed_at)
        .execute(&self.pool)
        .await?;
        Ok(result.rows_affected() == 1)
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
        let session_id = Uuid::new_v4();
        let row = sqlx::query(
            r#"
            INSERT INTO sessions (session_id, user_id, token_hash, expires_at, second_factor_verified_at)
            VALUES ($1, $2, $3, $4, $5)
            RETURNING
                session_id, user_id, token_hash, expires_at,
                created_at, last_seen_at, revoked_at, second_factor_verified_at
            "#,
        )
        .bind(session_id)
        .bind(user_id)
        .bind(token_hash)
        .bind(expires_at)
        .bind(second_factor_verified_at)
        .fetch_one(&self.pool)
        .await?;

        map_session_record(&row)
    }

    async fn get_session_with_user(
        &self,
        token_hash: &str,
    ) -> Result<Option<(SessionRecord, UserPublic)>, ApiError> {
        let row = sqlx::query(
            r#"
            SELECT
                s.session_id, s.user_id, s.token_hash, s.expires_at,
                s.created_at AS s_created_at, s.last_seen_at, s.revoked_at,
                s.second_factor_verified_at,
                u.username, u.role, u.active, u.second_factor_enabled,
                u.created_at AS u_created_at, u.updated_at AS u_updated_at
            FROM sessions s
            INNER JOIN users u ON u.user_id = s.user_id
            WHERE s.token_hash = $1
            "#,
        )
        .bind(token_hash)
        .fetch_optional(&self.pool)
        .await?;

        let Some(row) = row else {
            return Ok(None);
        };
        let role_str: String = row.try_get("role")?;
        let role = Role::parse(&role_str)
            .ok_or_else(|| ApiError::Internal(format!("invalid stored role: {role_str}")))?;
        let session = SessionRecord {
            session_id: row.try_get("session_id")?,
            user_id: row.try_get("user_id")?,
            token_hash: row.try_get("token_hash")?,
            expires_at: row.try_get("expires_at")?,
            created_at: row.try_get("s_created_at")?,
            last_seen_at: row.try_get("last_seen_at")?,
            revoked_at: row.try_get("revoked_at")?,
            second_factor_verified_at: row.try_get("second_factor_verified_at")?,
        };
        let user = UserPublic {
            user_id: row.try_get("user_id")?,
            username: row.try_get("username")?,
            role,
            active: row.try_get("active")?,
            second_factor_enabled: row.try_get("second_factor_enabled")?,
            created_at: row.try_get("u_created_at")?,
            updated_at: row.try_get("u_updated_at")?,
        };
        Ok(Some((session, user)))
    }

    async fn list_user_sessions(&self, user_id: Uuid) -> Result<Vec<SessionRecord>, ApiError> {
        let rows = sqlx::query(
            r#"
            SELECT
                session_id, user_id, token_hash, expires_at,
                created_at, last_seen_at, revoked_at, second_factor_verified_at
            FROM sessions
            WHERE user_id = $1
            ORDER BY created_at DESC
            "#,
        )
        .bind(user_id)
        .fetch_all(&self.pool)
        .await?;
        rows.iter().map(map_session_record).collect()
    }

    async fn touch_session(
        &self,
        session_id: Uuid,
        seen_at: DateTime<Utc>,
    ) -> Result<(), ApiError> {
        sqlx::query("UPDATE sessions SET last_seen_at = $2 WHERE session_id = $1")
            .bind(session_id)
            .bind(seen_at)
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    async fn mark_session_second_factor_verified(
        &self,
        session_id: Uuid,
        verified_at: DateTime<Utc>,
    ) -> Result<(), ApiError> {
        sqlx::query("UPDATE sessions SET second_factor_verified_at = $2 WHERE session_id = $1")
            .bind(session_id)
            .bind(verified_at)
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    async fn revoke_session(&self, session_id: Uuid) -> Result<(), ApiError> {
        sqlx::query(
            "UPDATE sessions SET revoked_at = NOW() WHERE session_id = $1 AND revoked_at IS NULL",
        )
        .bind(session_id)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    async fn revoke_user_sessions(&self, user_id: Uuid) -> Result<(), ApiError> {
        sqlx::query(
            "UPDATE sessions SET revoked_at = NOW() WHERE user_id = $1 AND revoked_at IS NULL",
        )
        .bind(user_id)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    async fn revoke_other_user_sessions(
        &self,
        user_id: Uuid,
        keep_session_id: Uuid,
    ) -> Result<(), ApiError> {
        sqlx::query(
            "UPDATE sessions SET revoked_at = NOW() WHERE user_id = $1 AND session_id <> $2 AND revoked_at IS NULL",
        )
        .bind(user_id)
        .bind(keep_session_id)
        .execute(&self.pool)
        .await?;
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
        let token_id = Uuid::new_v4();
        let row = sqlx::query(
            r#"
            INSERT INTO gallery_access_tokens (token_id, gallery_id, token_hash, token_role, label, expires_at, created_by)
            VALUES ($1, $2, $3, $4, $5, $6, $7)
            RETURNING token_id, gallery_id, token_hash, token_role, label, expires_at, revoked_at, created_by, created_at, last_used_at
            "#,
        )
        .bind(token_id)
        .bind(gallery_id)
        .bind(token_hash)
        .bind(role.as_str())
        .bind(label)
        .bind(expires_at)
        .bind(created_by)
        .fetch_one(&self.pool)
        .await
        .map_err(|err| {
            if let sqlx::Error::Database(db_err) = &err {
                if db_err.code().as_deref() == Some("23503") {
                    return ApiError::NotFound(format!("gallery '{gallery_id}' not found"));
                }
            }
            ApiError::Database(err)
        })?;

        let raw_role: String = row.try_get("token_role")?;
        let parsed_role = GalleryTokenRole::parse(&raw_role).unwrap_or(GalleryTokenRole::Guest);
        Ok(GalleryAccessTokenRecord {
            token_id: row.try_get("token_id")?,
            gallery_id: row.try_get("gallery_id")?,
            token_hash: row.try_get("token_hash")?,
            role: parsed_role,
            label: row.try_get("label")?,
            expires_at: row.try_get("expires_at")?,
            revoked_at: row.try_get("revoked_at")?,
            created_by: row.try_get("created_by")?,
            created_at: row.try_get("created_at")?,
            last_used_at: row.try_get("last_used_at")?,
        })
    }

    async fn find_gallery_token_by_hash(
        &self,
        token_hash: &str,
    ) -> Result<Option<GalleryAccessTokenRecord>, ApiError> {
        let row = sqlx::query(
            r#"
            SELECT token_id, gallery_id, token_hash, token_role, label, expires_at, revoked_at, created_by, created_at, last_used_at
            FROM gallery_access_tokens
            WHERE token_hash = $1
            "#,
        )
        .bind(token_hash)
        .fetch_optional(&self.pool)
        .await?;

        let Some(row) = row else {
            return Ok(None);
        };
        let raw_role: String = row.try_get("token_role")?;
        let parsed_role = GalleryTokenRole::parse(&raw_role).unwrap_or(GalleryTokenRole::Guest);
        Ok(Some(GalleryAccessTokenRecord {
            token_id: row.try_get("token_id")?,
            gallery_id: row.try_get("gallery_id")?,
            token_hash: row.try_get("token_hash")?,
            role: parsed_role,
            label: row.try_get("label")?,
            expires_at: row.try_get("expires_at")?,
            revoked_at: row.try_get("revoked_at")?,
            created_by: row.try_get("created_by")?,
            created_at: row.try_get("created_at")?,
            last_used_at: row.try_get("last_used_at")?,
        }))
    }

    async fn list_gallery_tokens(
        &self,
        gallery_id: &str,
    ) -> Result<Vec<GalleryAccessTokenMetadata>, ApiError> {
        let rows = sqlx::query(
            r#"
            SELECT token_id, gallery_id, token_role, label, expires_at, revoked_at, created_by, created_at, last_used_at
            FROM gallery_access_tokens
            WHERE gallery_id = $1
            ORDER BY created_at DESC
            "#,
        )
        .bind(gallery_id)
        .fetch_all(&self.pool)
        .await?;

        let mut list = Vec::with_capacity(rows.len());
        for row in rows {
            let raw_role: String = row.try_get("token_role")?;
            let parsed_role = GalleryTokenRole::parse(&raw_role).unwrap_or(GalleryTokenRole::Guest);
            list.push(GalleryAccessTokenMetadata {
                token_id: row.try_get("token_id")?,
                gallery_id: row.try_get("gallery_id")?,
                role: parsed_role,
                label: row.try_get("label")?,
                expires_at: row.try_get("expires_at")?,
                revoked_at: row.try_get("revoked_at")?,
                created_by: row.try_get("created_by")?,
                created_at: row.try_get("created_at")?,
                last_used_at: row.try_get("last_used_at")?,
            });
        }
        Ok(list)
    }

    async fn revoke_gallery_token(
        &self,
        gallery_id: &str,
        token_id: Uuid,
    ) -> Result<GalleryAccessTokenMetadata, ApiError> {
        let row = sqlx::query(
            r#"
            UPDATE gallery_access_tokens
            SET revoked_at = COALESCE(revoked_at, NOW())
            WHERE token_id = $1 AND gallery_id = $2
            RETURNING token_id, gallery_id, token_role, label, expires_at, revoked_at, created_by, created_at, last_used_at
            "#,
        )
        .bind(token_id)
        .bind(gallery_id)
        .fetch_optional(&self.pool)
        .await?
        .ok_or_else(|| ApiError::NotFound("gallery token not found".to_string()))?;

        let raw_role: String = row.try_get("token_role")?;
        let parsed_role = GalleryTokenRole::parse(&raw_role).unwrap_or(GalleryTokenRole::Guest);
        Ok(GalleryAccessTokenMetadata {
            token_id: row.try_get("token_id")?,
            gallery_id: row.try_get("gallery_id")?,
            role: parsed_role,
            label: row.try_get("label")?,
            expires_at: row.try_get("expires_at")?,
            revoked_at: row.try_get("revoked_at")?,
            created_by: row.try_get("created_by")?,
            created_at: row.try_get("created_at")?,
            last_used_at: row.try_get("last_used_at")?,
        })
    }

    async fn touch_gallery_token(
        &self,
        token_id: Uuid,
        used_at: DateTime<Utc>,
    ) -> Result<(), ApiError> {
        sqlx::query("UPDATE gallery_access_tokens SET last_used_at = $2 WHERE token_id = $1")
            .bind(token_id)
            .bind(used_at)
            .execute(&self.pool)
            .await?;
        Ok(())
    }
}
