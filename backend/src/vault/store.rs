/*
[PT-BR]: Persistência PostgreSQL (sqlx PgPool) do cofre administrativo de integrações (somente ciphertext e auditoria sem segredos).
[EN-GB]: PostgreSQL (sqlx PgPool) persistence for the owner-only admin integrations vault (ciphertext-only + secret-free audit log).
[AI-CTX]:
@llm-context: SQL store at backend/src/vault/store.rs for Front 4 (migration 0020_integrations_vault.sql).
@llm-invariant: Stores only wrapped_dek, dek_nonce, ciphertext, value_nonce, aad, key_version, last4; never stores or logs plaintext secrets.
@llm-security: list_status never selects ciphertext/DEK columns; append_audit inserts zero secret values.
*/

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use sqlx::{PgPool, Row};
use uuid::Uuid;

use crate::error::ApiError;
use crate::vault::models::{VaultAuditEntry, VaultStatusEntry};
use crate::vault::security::VaultEnvelope;

#[async_trait]
pub trait VaultStore: Send + Sync {
    async fn list_status(&self) -> Result<Vec<VaultStatusEntry>, ApiError>;

    /// Internal server-side envelope fetch for Vault-first secret resolution (never returned by HTTP routes).
    async fn get_envelope(
        &self,
        _integration: &str,
        _field_name: &str,
    ) -> Result<Option<VaultEnvelope>, ApiError> {
        Ok(None)
    }

    async fn upsert_entry(
        &self,
        integration: &str,
        field_name: &str,
        envelope: &VaultEnvelope,
        last4: Option<&str>,
        actor_id: &str,
    ) -> Result<(), ApiError>;

    async fn delete_entry(
        &self,
        integration: &str,
        field_name: &str,
        actor_id: &str,
    ) -> Result<bool, ApiError>;

    async fn list_audit(&self, limit: i64) -> Result<Vec<VaultAuditEntry>, ApiError>;

    async fn append_audit(
        &self,
        integration: &str,
        field_name: &str,
        action: &str,
        actor_id: &str,
        key_version: Option<i32>,
        status: &str,
    ) -> Result<(), ApiError>;
}

#[derive(Clone)]
pub struct PgVaultStore {
    pool: PgPool,
}

impl PgVaultStore {
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }
}

#[async_trait]
impl VaultStore for PgVaultStore {
    async fn list_status(&self) -> Result<Vec<VaultStatusEntry>, ApiError> {
        let rows = sqlx::query(
            r#"
            SELECT integration, field_name, key_version, last4, updated_at
            FROM integrations_vault_entries
            ORDER BY integration ASC, field_name ASC
            "#,
        )
        .fetch_all(&self.pool)
        .await
        .map_err(|_| ApiError::Internal("failed to query vault status".to_string()))?;

        let mut entries = Vec::with_capacity(rows.len());
        for row in rows {
            let integration: String = row
                .try_get("integration")
                .map_err(|_| ApiError::Internal("vault row decode error".to_string()))?;
            let field_name: String = row
                .try_get("field_name")
                .map_err(|_| ApiError::Internal("vault row decode error".to_string()))?;
            let key_version: i32 = row
                .try_get("key_version")
                .map_err(|_| ApiError::Internal("vault row decode error".to_string()))?;
            let last4: Option<String> = row
                .try_get("last4")
                .map_err(|_| ApiError::Internal("vault row decode error".to_string()))?;
            let updated_at: DateTime<Utc> = row
                .try_get("updated_at")
                .map_err(|_| ApiError::Internal("vault row decode error".to_string()))?;

            entries.push(VaultStatusEntry {
                integration,
                field_name,
                status: "CONFIGURED",
                last4,
                key_version: Some(key_version),
                updated_at: Some(updated_at),
            });
        }
        Ok(entries)
    }

    async fn get_envelope(
        &self,
        integration: &str,
        field_name: &str,
    ) -> Result<Option<VaultEnvelope>, ApiError> {
        let row = sqlx::query(
            r#"
            SELECT key_version, wrapped_dek, dek_nonce, ciphertext, value_nonce, aad
            FROM integrations_vault_entries
            WHERE integration = $1 AND field_name = $2
            "#,
        )
        .bind(integration)
        .bind(field_name)
        .fetch_optional(&self.pool)
        .await
        .map_err(|_| ApiError::Internal("failed to query vault envelope".to_string()))?;

        let Some(row) = row else {
            return Ok(None);
        };

        let key_version: i32 = row
            .try_get("key_version")
            .map_err(|_| ApiError::Internal("vault envelope decode error".to_string()))?;
        let wrapped_dek: Vec<u8> = row
            .try_get("wrapped_dek")
            .map_err(|_| ApiError::Internal("vault envelope decode error".to_string()))?;
        let dek_nonce_vec: Vec<u8> = row
            .try_get("dek_nonce")
            .map_err(|_| ApiError::Internal("vault envelope decode error".to_string()))?;
        let ciphertext: Vec<u8> = row
            .try_get("ciphertext")
            .map_err(|_| ApiError::Internal("vault envelope decode error".to_string()))?;
        let value_nonce_vec: Vec<u8> = row
            .try_get("value_nonce")
            .map_err(|_| ApiError::Internal("vault envelope decode error".to_string()))?;
        let aad: String = row
            .try_get("aad")
            .map_err(|_| ApiError::Internal("vault envelope decode error".to_string()))?;

        let dek_nonce: [u8; 12] = dek_nonce_vec
            .try_into()
            .map_err(|_| ApiError::Internal("invalid vault dek_nonce length".to_string()))?;
        let value_nonce: [u8; 12] = value_nonce_vec
            .try_into()
            .map_err(|_| ApiError::Internal("invalid vault value_nonce length".to_string()))?;

        Ok(Some(VaultEnvelope {
            key_version,
            wrapped_dek,
            dek_nonce,
            ciphertext,
            value_nonce,
            aad,
        }))
    }

    async fn upsert_entry(
        &self,
        integration: &str,
        field_name: &str,
        envelope: &VaultEnvelope,
        last4: Option<&str>,
        actor_id: &str,
    ) -> Result<(), ApiError> {
        sqlx::query(
            r#"
            INSERT INTO integrations_vault_entries (
                integration,
                field_name,
                key_version,
                wrapped_dek,
                dek_nonce,
                ciphertext,
                value_nonce,
                aad,
                last4,
                updated_at,
                updated_by
            )
            VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, NOW(), $10)
            ON CONFLICT (integration, field_name) DO UPDATE SET
                key_version = EXCLUDED.key_version,
                wrapped_dek = EXCLUDED.wrapped_dek,
                dek_nonce   = EXCLUDED.dek_nonce,
                ciphertext  = EXCLUDED.ciphertext,
                value_nonce = EXCLUDED.value_nonce,
                aad         = EXCLUDED.aad,
                last4       = EXCLUDED.last4,
                updated_at  = NOW(),
                updated_by  = EXCLUDED.updated_by
            "#,
        )
        .bind(integration)
        .bind(field_name)
        .bind(envelope.key_version)
        .bind(&envelope.wrapped_dek)
        .bind(&envelope.dek_nonce[..])
        .bind(&envelope.ciphertext)
        .bind(&envelope.value_nonce[..])
        .bind(&envelope.aad)
        .bind(last4)
        .bind(actor_id)
        .execute(&self.pool)
        .await
        .map_err(|_| ApiError::Internal("failed to persist encrypted vault entry".to_string()))?;

        self.append_audit(
            integration,
            field_name,
            "upsert",
            actor_id,
            Some(envelope.key_version),
            "CONFIGURED",
        )
        .await?;
        Ok(())
    }

    async fn delete_entry(
        &self,
        integration: &str,
        field_name: &str,
        actor_id: &str,
    ) -> Result<bool, ApiError> {
        let res = sqlx::query(
            r#"
            DELETE FROM integrations_vault_entries
            WHERE integration = $1 AND field_name = $2
            "#,
        )
        .bind(integration)
        .bind(field_name)
        .execute(&self.pool)
        .await
        .map_err(|_| ApiError::Internal("failed to delete vault entry".to_string()))?;

        let deleted = res.rows_affected() > 0;
        self.append_audit(
            integration,
            field_name,
            "delete",
            actor_id,
            None,
            if deleted { "MISSING" } else { "NOT_FOUND" },
        )
        .await?;
        Ok(deleted)
    }

    async fn list_audit(&self, limit: i64) -> Result<Vec<VaultAuditEntry>, ApiError> {
        let bounded = limit.clamp(1, 200);
        let rows = sqlx::query(
            r#"
            SELECT id, integration, field_name, action, actor_id, key_version, status, created_at
            FROM integrations_vault_audit
            ORDER BY created_at DESC
            LIMIT $1
            "#,
        )
        .bind(bounded)
        .fetch_all(&self.pool)
        .await
        .map_err(|_| ApiError::Internal("failed to query vault audit log".to_string()))?;

        let mut entries = Vec::with_capacity(rows.len());
        for row in rows {
            entries.push(VaultAuditEntry {
                id: row
                    .try_get("id")
                    .map_err(|_| ApiError::Internal("vault audit decode error".to_string()))?,
                integration: row
                    .try_get("integration")
                    .map_err(|_| ApiError::Internal("vault audit decode error".to_string()))?,
                field_name: row
                    .try_get("field_name")
                    .map_err(|_| ApiError::Internal("vault audit decode error".to_string()))?,
                action: row
                    .try_get("action")
                    .map_err(|_| ApiError::Internal("vault audit decode error".to_string()))?,
                actor_id: row
                    .try_get("actor_id")
                    .map_err(|_| ApiError::Internal("vault audit decode error".to_string()))?,
                key_version: row
                    .try_get("key_version")
                    .map_err(|_| ApiError::Internal("vault audit decode error".to_string()))?,
                status: row
                    .try_get("status")
                    .map_err(|_| ApiError::Internal("vault audit decode error".to_string()))?,
                created_at: row
                    .try_get("created_at")
                    .map_err(|_| ApiError::Internal("vault audit decode error".to_string()))?,
            });
        }
        Ok(entries)
    }

    async fn append_audit(
        &self,
        integration: &str,
        field_name: &str,
        action: &str,
        actor_id: &str,
        key_version: Option<i32>,
        status: &str,
    ) -> Result<(), ApiError> {
        sqlx::query(
            r#"
            INSERT INTO integrations_vault_audit (
                id,
                integration,
                field_name,
                action,
                actor_id,
                key_version,
                status,
                created_at
            )
            VALUES ($1, $2, $3, $4, $5, $6, $7, NOW())
            "#,
        )
        .bind(Uuid::new_v4())
        .bind(integration)
        .bind(field_name)
        .bind(action)
        .bind(actor_id)
        .bind(key_version)
        .bind(status)
        .execute(&self.pool)
        .await
        .map_err(|_| ApiError::Internal("failed to append vault audit entry".to_string()))?;
        Ok(())
    }
}
