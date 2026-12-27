/*
[PT-BR]: Rotas HTTP do cofre administrativo de integrações (/api/v1/admin/vault/) com persistência PostgreSQL via VaultStore (fail-closed).
[EN-GB]: HTTP routes for the owner-only admin integrations vault (/api/v1/admin/vault/) backed by VaultStore (fail-closed when detached).
[AI-CTX]:
@llm-context: Axum router at backend/src/vault/routes.rs for Front 4.
@llm-invariant: Protected by require_auth_and_rbac; returns only CONFIGURED/MISSING and at most last4; zero outbound sends/charges; all gates OFF.
@llm-security: Enforces CSRF header on mutations (owner session / tailnet, no step-up on vault routes), seals secrets with ring AES-256-GCM envelope encryption, zeroizes plaintext, and fails closed with 503 if VaultStore is absent.
*/

use std::sync::Arc;

use axum::extract::{Extension, Path};
use axum::http::{header::HeaderName, HeaderMap, HeaderValue, StatusCode};
use axum::routing::{delete, get, post, put};
use axum::{Json, Router};
use zeroize::Zeroize;

use crate::auth::models::AuthenticatedSession;
use crate::error::ApiError;
use crate::routes::AppState;
use crate::vault::models::{
    VaultAuditResponse, VaultMutationResponse, VaultStatusResponse, VaultTestReadOnlyRequest,
    VaultTestReadOnlyResponse, VaultUpsertRequest,
};
use crate::vault::security::{
    compute_last4, derive_csrf_token, seal_envelope, validate_field_name, validate_integration,
    verify_csrf_token, VaultKekConfig, STRICT_ADMIN_CSP,
};
use crate::vault::store::VaultStore;

pub fn vault_routes() -> Router<AppState> {
    vault_router(None)
}

pub fn vault_routes_with_store(store: Arc<dyn VaultStore>) -> Router<AppState> {
    vault_router(Some(store))
}

fn vault_router(store: Option<Arc<dyn VaultStore>>) -> Router<AppState> {
    Router::new()
        .route("/api/v1/admin/vault/status", get(list_vault_status))
        .route("/api/v1/admin/vault/entries", put(upsert_vault_entry))
        .route(
            "/api/v1/admin/vault/entries/{integration}/{field_name}",
            delete(delete_vault_entry),
        )
        .route(
            "/api/v1/admin/vault/test-read-only",
            post(test_vault_connection_read_only),
        )
        .route("/api/v1/admin/vault/audit", get(list_vault_audit))
        .layer(Extension(store))
}

fn require_store(store: Option<Arc<dyn VaultStore>>) -> Result<Arc<dyn VaultStore>, ApiError> {
    store.ok_or_else(|| {
        ApiError::ServiceUnavailable(
            "vault PostgreSQL store is not attached (fail-closed)".to_string(),
        )
    })
}

fn with_strict_csp<T>(status: StatusCode, body: T) -> (StatusCode, HeaderMap, Json<T>) {
    let mut headers = HeaderMap::new();
    headers.insert(
        HeaderName::from_static("content-security-policy"),
        HeaderValue::from_static(STRICT_ADMIN_CSP),
    );
    (status, headers, Json(body))
}

async fn list_vault_status(
    Extension(store): Extension<Option<Arc<dyn VaultStore>>>,
    auth: Option<Extension<AuthenticatedSession>>,
) -> Result<(StatusCode, HeaderMap, Json<VaultStatusResponse>), ApiError> {
    let store = require_store(store)?;
    let entries = store.list_status().await?;
    let csrf_token = match auth {
        Some(Extension(session)) => derive_csrf_token(session.session_id).ok(),
        None => None,
    };
    Ok(with_strict_csp(
        StatusCode::OK,
        VaultStatusResponse {
            owner_only: true,
            tailnet_only: true,
            gates_off: true,
            csrf_token,
            entries,
        },
    ))
}

async fn upsert_vault_entry(
    Extension(store): Extension<Option<Arc<dyn VaultStore>>>,
    Extension(auth): Extension<AuthenticatedSession>,
    headers: HeaderMap,
    Json(payload): Json<VaultUpsertRequest>,
) -> Result<(StatusCode, HeaderMap, Json<VaultMutationResponse>), ApiError> {
    verify_csrf_token(&headers, auth.session_id)?;
    let store = require_store(store)?;
    let integration = validate_integration(&payload.integration)?;
    let field_name = validate_field_name(&payload.field_name)?;
    if payload.secret_value.trim().is_empty() {
        return Err(ApiError::BadRequest(
            "secret_value must not be empty".to_string(),
        ));
    }

    let kek = VaultKekConfig::from_env();
    let (key_version, mut kek_bytes) = kek.load_kek()?;
    let last4 = compute_last4(&payload.secret_value);
    let mut plaintext = payload.secret_value.into_bytes();
    let envelope = seal_envelope(
        &mut kek_bytes,
        key_version,
        &integration,
        &field_name,
        &mut plaintext,
    )?;
    plaintext.zeroize();

    store
        .upsert_entry(
            &integration,
            &field_name,
            &envelope,
            last4.as_deref(),
            "owner",
        )
        .await?;

    Ok(with_strict_csp(
        StatusCode::OK,
        VaultMutationResponse {
            integration,
            field_name,
            status: "CONFIGURED",
            last4,
            key_version: Some(key_version),
            gates_off: true,
        },
    ))
}

async fn delete_vault_entry(
    Extension(store): Extension<Option<Arc<dyn VaultStore>>>,
    Extension(auth): Extension<AuthenticatedSession>,
    headers: HeaderMap,
    Path((integration, field_name)): Path<(String, String)>,
) -> Result<(StatusCode, HeaderMap, Json<VaultMutationResponse>), ApiError> {
    verify_csrf_token(&headers, auth.session_id)?;
    let store = require_store(store)?;
    let integration = validate_integration(&integration)?;
    let field_name = validate_field_name(&field_name)?;

    store
        .delete_entry(&integration, &field_name, "owner")
        .await?;

    Ok(with_strict_csp(
        StatusCode::OK,
        VaultMutationResponse {
            integration,
            field_name,
            status: "MISSING",
            last4: None,
            key_version: None,
            gates_off: true,
        },
    ))
}

async fn test_vault_connection_read_only(
    Extension(store): Extension<Option<Arc<dyn VaultStore>>>,
    Json(payload): Json<VaultTestReadOnlyRequest>,
) -> Result<(StatusCode, HeaderMap, Json<VaultTestReadOnlyResponse>), ApiError> {
    let store = require_store(store)?;
    let integration = validate_integration(&payload.integration)?;
    if let Some(mode) = payload.mode.as_deref() {
        if mode.trim() != "read_only" {
            return Err(ApiError::BadRequest(
                "only mode=read_only is permitted in vault connection tests".to_string(),
            ));
        }
    }

    store
        .append_audit(
            &integration,
            "*",
            "test_read_only",
            "owner",
            None,
            "GATES_OFF_NO_OUTBOUND_CALL",
        )
        .await?;

    Ok(with_strict_csp(
        StatusCode::OK,
        VaultTestReadOnlyResponse {
            integration,
            mode: "read_only",
            status: "GATES_OFF_NO_OUTBOUND_CALL",
            outbound_send_performed: false,
            charge_performed: false,
            gates_off: true,
            message: "Read-only check completed with zero outbound sends and zero charges."
                .to_string(),
        },
    ))
}

async fn list_vault_audit(
    Extension(store): Extension<Option<Arc<dyn VaultStore>>>,
) -> Result<(StatusCode, HeaderMap, Json<VaultAuditResponse>), ApiError> {
    let store = require_store(store)?;
    let entries = store.list_audit(100).await?;
    Ok(with_strict_csp(
        StatusCode::OK,
        VaultAuditResponse { entries },
    ))
}
