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
    GalleryAccessTokenMetadata, GalleryAccessTokenRecord, Role, SessionRecord, UserPublic,
    UserRecord,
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
        created_at: row.try_get("created_at")?,
        updated_at: row.try_get("updated_at")?,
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
            RETURNING user_id, username, role, active, created_at, updated_at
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
            SELECT user_id, username, password_hash, role, active, created_at, updated_at
            FROM users
            WHERE username = $1
            "#,
        )
        .bind(username)
        .fetch_optional(&self.pool)
        .await?;

        let Some(row) = row else {
            return Ok(None);
        };
        let role_str: String = row.try_get("role")?;
        let role = Role::parse(&role_str)
            .ok_or_else(|| ApiError::Internal(format!("invalid stored role: {role_str}")))?;
        Ok(Some(UserRecord {
            user_id: row.try_get("user_id")?,
            username: row.try_get("username")?,
            password_hash: row.try_get("password_hash")?,
            role,
            active: row.try_get("active")?,
            created_at: row.try_get("created_at")?,
            updated_at: row.try_get("updated_at")?,
        }))
    }

    async fn find_user_by_id(&self, user_id: Uuid) -> Result<Option<UserPublic>, ApiError> {
        let row = sqlx::query(
            r#"
            SELECT user_id, username, role, active, created_at, updated_at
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
            SELECT user_id, username, role, active, created_at, updated_at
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
            RETURNING user_id, username, role, active, created_at, updated_at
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
            RETURNING user_id, username, role, active, created_at, updated_at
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

        tx.commit().await?;
        map_user_public(&updated)
    }

    async fn create_session(
        &self,
        user_id: Uuid,
        token_hash: &str,
        expires_at: DateTime<Utc>,
    ) -> Result<SessionRecord, ApiError> {
        let session_id = Uuid::new_v4();
        let row = sqlx::query(
            r#"
            INSERT INTO sessions (session_id, user_id, token_hash, expires_at)
            VALUES ($1, $2, $3, $4)
            RETURNING session_id, user_id, token_hash, expires_at, created_at, last_seen_at, revoked_at
            "#,
        )
        .bind(session_id)
        .bind(user_id)
        .bind(token_hash)
        .bind(expires_at)
        .fetch_one(&self.pool)
        .await?;

        Ok(SessionRecord {
            session_id: row.try_get("session_id")?,
            user_id: row.try_get("user_id")?,
            token_hash: row.try_get("token_hash")?,
            expires_at: row.try_get("expires_at")?,
            created_at: row.try_get("created_at")?,
            last_seen_at: row.try_get("last_seen_at")?,
            revoked_at: row.try_get("revoked_at")?,
        })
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
                u.username, u.role, u.active,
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
        };
        let user = UserPublic {
            user_id: row.try_get("user_id")?,
            username: row.try_get("username")?,
            role,
            active: row.try_get("active")?,
            created_at: row.try_get("u_created_at")?,
            updated_at: row.try_get("u_updated_at")?,
        };
        Ok(Some((session, user)))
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

    async fn create_gallery_token(
        &self,
        gallery_id: &str,
        token_hash: &str,
        label: Option<&str>,
        expires_at: DateTime<Utc>,
        created_by: Uuid,
    ) -> Result<GalleryAccessTokenRecord, ApiError> {
        let token_id = Uuid::new_v4();
        let row = sqlx::query(
            r#"
            INSERT INTO gallery_access_tokens (token_id, gallery_id, token_hash, label, expires_at, created_by)
            VALUES ($1, $2, $3, $4, $5, $6)
            RETURNING token_id, gallery_id, token_hash, label, expires_at, revoked_at, created_by, created_at, last_used_at
            "#,
        )
        .bind(token_id)
        .bind(gallery_id)
        .bind(token_hash)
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

        Ok(GalleryAccessTokenRecord {
            token_id: row.try_get("token_id")?,
            gallery_id: row.try_get("gallery_id")?,
            token_hash: row.try_get("token_hash")?,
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
            SELECT token_id, gallery_id, token_hash, label, expires_at, revoked_at, created_by, created_at, last_used_at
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
        Ok(Some(GalleryAccessTokenRecord {
            token_id: row.try_get("token_id")?,
            gallery_id: row.try_get("gallery_id")?,
            token_hash: row.try_get("token_hash")?,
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
            SELECT token_id, gallery_id, label, expires_at, revoked_at, created_by, created_at, last_used_at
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
            list.push(GalleryAccessTokenMetadata {
                token_id: row.try_get("token_id")?,
                gallery_id: row.try_get("gallery_id")?,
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
            RETURNING token_id, gallery_id, label, expires_at, revoked_at, created_by, created_at, last_used_at
            "#,
        )
        .bind(token_id)
        .bind(gallery_id)
        .fetch_optional(&self.pool)
        .await?
        .ok_or_else(|| ApiError::NotFound("gallery token not found".to_string()))?;

        Ok(GalleryAccessTokenMetadata {
            token_id: row.try_get("token_id")?,
            gallery_id: row.try_get("gallery_id")?,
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
