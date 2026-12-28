/*
[PT-BR]: Modelos de dados e contratos HTTP do cofre administrativo de integrações (sem exposição de segredos em Debug ou JSON de saída).
[EN-GB]: Data models and HTTP contracts for the owner-only admin integrations vault (redacted Debug, zero secret values in responses).
[AI-CTX]:
@llm-context: Data models at backend/src/vault/models.rs for Front 4.
@llm-invariant: Only CONFIGURED/MISSING and at most last4 are returned; secret_value is write-only and redacted in Debug.
@llm-security: VaultAuditEntry intentionally contains zero secret-value columns.
*/

use std::fmt;

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

pub const VAULT_INTEGRATIONS: &[&str] = &[
    "infinitepay",
    "whatsapp_meta",
    "autentique",
    "google_calendar",
    "postpone",
    "ai",
];

#[derive(Debug, Clone, Serialize)]
pub struct VaultStatusEntry {
    pub integration: String,
    pub field_name: String,
    pub status: &'static str, // "CONFIGURED" | "MISSING"
    pub last4: Option<String>,
    pub key_version: Option<i32>,
    pub updated_at: Option<DateTime<Utc>>,
}

#[derive(Debug, Clone, Serialize)]
pub struct VaultStatusResponse {
    pub owner_only: bool,
    pub tailnet_only: bool,
    pub gates_off: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub csrf_token: Option<String>,
    pub entries: Vec<VaultStatusEntry>,
}

#[derive(Clone, Deserialize)]
pub struct VaultUpsertRequest {
    pub integration: String,
    pub field_name: String,
    pub secret_value: String,
}

impl fmt::Debug for VaultUpsertRequest {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("VaultUpsertRequest")
            .field("integration", &self.integration)
            .field("field_name", &self.field_name)
            .field("secret_value", &"[REDACTED]")
            .finish()
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct VaultMutationResponse {
    pub integration: String,
    pub field_name: String,
    pub status: &'static str,
    pub last4: Option<String>,
    pub key_version: Option<i32>,
    pub gates_off: bool,
}

#[derive(Debug, Clone, Deserialize)]
pub struct VaultTestReadOnlyRequest {
    pub integration: String,
    pub mode: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct VaultTestReadOnlyResponse {
    pub integration: String,
    pub mode: &'static str,
    pub status: &'static str,
    pub outbound_send_performed: bool,
    pub charge_performed: bool,
    pub gates_off: bool,
    pub message: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct VaultAuditEntry {
    pub id: Uuid,
    pub integration: String,
    pub field_name: String,
    pub action: String,
    pub actor_id: String,
    pub key_version: Option<i32>,
    pub status: String,
    pub created_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize)]
pub struct VaultAuditResponse {
    pub entries: Vec<VaultAuditEntry>,
}

/// Empty request body for the restricted R$1.00 InfinitePay test-link endpoint.
/// Rejects any client-supplied fields (amount, description, handle, redirect_url, webhook_url, etc.).
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct InfinitePayTestLinkRequest {}

/// Minimal success response for the restricted R$1.00 InfinitePay test-link endpoint.
/// Strictly returns only `url` and `id` (never leaks handle, API key, or internal config).
#[derive(Debug, Clone, Serialize)]
pub struct InfinitePayTestLinkResponse {
    pub url: String,
    pub id: String,
}
