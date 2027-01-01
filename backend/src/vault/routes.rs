/*
[PT-BR]: Rotas HTTP do cofre administrativo de integrações (/api/v1/admin/vault/) com persistência PostgreSQL via VaultStore (fail-closed).
[EN-GB]: HTTP routes for the owner-only admin integrations vault (/api/v1/admin/vault/) backed by VaultStore (fail-closed when detached).
[AI-CTX]:
@llm-context: Axum router at backend/src/vault/routes.rs for Front 4.
@llm-invariant: Protected by require_auth_and_rbac; returns only CONFIGURED/MISSING and at most last4; zero outbound sends/charges; all gates OFF.
@llm-security: Enforces CSRF header on mutations (owner session / tailnet, no step-up on vault routes), seals secrets with ring AES-256-GCM envelope encryption, zeroizes plaintext, and fails closed with 503 if VaultStore is absent.
*/

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use axum::body::Bytes;
use axum::extract::{Extension, Path};
use axum::http::{header::HeaderName, HeaderMap, HeaderValue, StatusCode};
use axum::routing::{delete, get, post, put};
use axum::{Json, Router};
use chrono::Utc;
use uuid::Uuid;
use zeroize::Zeroize;

use crate::auth::models::{AuthenticatedSession, Role};
use crate::error::ApiError;
use crate::public_booking::models::PublicBookingConfig;
use crate::public_booking::providers::infinitepay::InfinitePayAdapter;
use crate::public_booking::providers::{CheckoutLinkRequest, PaymentProvider};
use crate::routes::AppState;
use crate::vault::models::{
    InfinitePayTestLinkRequest, InfinitePayTestLinkResponse, VaultAuditResponse,
    VaultMutationResponse, VaultStatusResponse, VaultTestReadOnlyRequest,
    VaultTestReadOnlyResponse, VaultUpsertRequest,
};
use crate::vault::security::{
    compute_last4, derive_csrf_token, open_envelope, seal_envelope, validate_field_name,
    validate_integration, verify_csrf_token, VaultKekConfig, STRICT_ADMIN_CSP,
};
use crate::vault::store::VaultStore;

pub const INFINITEPAY_TEST_LINK_ENABLED_ENV: &str = "INFINITEPAY_TEST_LINK_ENABLED";
pub const INFINITEPAY_TEST_LINK_AMOUNT_CENTS: i64 = 100;
pub const INFINITEPAY_TEST_LINK_DESCRIPTION: &str = "Teste Tenório Fotografias";
pub const INFINITEPAY_TEST_LINK_COOLDOWN_SECS: u64 = 60;
const INFINITEPAY_TEST_LINK_COOLDOWN_MAX_ENTRIES: usize = 256;
const INFINITEPAY_TEST_LINK_REDIRECT_URL: &str = "https://tenorio.fot.br/admin/";

/// Simple in-memory per-owner cooldown guard with TTL pruning and cap to prevent unbounded growth.
#[derive(Clone, Default)]
pub struct TestLinkCooldown(Arc<Mutex<HashMap<Uuid, Instant>>>);

impl TestLinkCooldown {
    fn check_and_mark(&self, actor_id: Uuid) -> bool {
        let mut guard = self.0.lock().unwrap_or_else(|e| e.into_inner());
        let now = Instant::now();
        let ttl = Duration::from_secs(INFINITEPAY_TEST_LINK_COOLDOWN_SECS);
        guard.retain(|_, last| now.duration_since(*last) < ttl);
        if guard.contains_key(&actor_id) {
            return false;
        }
        if guard.len() >= INFINITEPAY_TEST_LINK_COOLDOWN_MAX_ENTRIES {
            if let Some(oldest_key) = guard.iter().min_by_key(|(_, ts)| *ts).map(|(k, _)| *k) {
                guard.remove(&oldest_key);
            }
        }
        guard.insert(actor_id, now);
        true
    }
}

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
        .route(
            "/api/v1/admin/vault/infinitepay/test-link",
            post(create_infinitepay_test_link),
        )
        .route("/api/v1/admin/vault/audit", get(list_vault_audit))
        .layer(Extension(store))
        .layer(Extension(TestLinkCooldown::default()))
        .layer(Extension(None::<Arc<dyn PaymentProvider>>))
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
    let last4 = if matches!(
        (integration.as_str(), field_name.as_str()),
        ("infinitepay", "api_key") | ("autentique", "api_key") | ("autentique", "api_token")
    ) {
        None
    } else {
        compute_last4(&payload.secret_value)
    };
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

fn is_infinitepay_test_link_enabled() -> bool {
    std::env::var(INFINITEPAY_TEST_LINK_ENABLED_ENV)
        .ok()
        .map(|v| matches!(v.trim().to_ascii_lowercase().as_str(), "1" | "true" | "yes"))
        .unwrap_or(false)
}

fn normalize_handle(raw: &str) -> Option<String> {
    let trimmed = raw.trim().trim_start_matches('$').trim();
    if trimmed.is_empty() || trimmed.starts_with("REPLACE_WITH_") {
        None
    } else {
        Some(trimmed.to_string())
    }
}

/// Resolves `infinitepay.handle` Vault-first (decrypted via KEK), falling back to `INFINITEPAY_HANDLE` env only when unset/empty.
/// Never logs or returns the resolved handle value in errors.
pub async fn resolve_infinitepay_handle_vault_first(
    vault_store: &Option<Arc<dyn VaultStore>>,
    env_fallback: Option<&str>,
) -> Option<String> {
    if let Some(store) = vault_store {
        if let Ok(Some(envelope)) = store.get_envelope("infinitepay", "handle").await {
            if let Ok((_ver, mut kek_bytes)) = VaultKekConfig::from_env().load_kek() {
                let opened = open_envelope(&mut kek_bytes, &envelope);
                kek_bytes.zeroize();
                if let Ok(mut plaintext) = opened {
                    let normalized = std::str::from_utf8(&plaintext)
                        .ok()
                        .and_then(normalize_handle);
                    plaintext.zeroize();
                    if normalized.is_some() {
                        return normalized;
                    }
                }
            }
        }
    }
    env_fallback.and_then(normalize_handle)
}

fn normalize_api_key(raw: &str) -> Option<String> {
    crate::autentique::normalize_autentique_credential(raw)
}

/// Resolves `{integration}.{field_name}` Vault-first across `field_names` in priority order
/// (decrypted via KEK), falling back to the next candidate or `env_fallback` ONLY when no entry
/// exists in the vault for the current candidate.
/// If a vault entry exists but fails to decrypt/decode, or reading the vault fails,
/// fails closed with an error and a secret-free audit event (never falls back to later
/// candidates or to env).
/// Note: vault presence/decryption is NOT live provider validation.
async fn resolve_vault_api_key_candidates(
    vault_store: &Option<Arc<dyn VaultStore>>,
    integration: &str,
    field_names: &[&str],
    env_fallback: Option<&str>,
) -> Result<Option<String>, ApiError> {
    if let Some(store) = vault_store {
        for &field_name in field_names {
            match store.get_envelope(integration, field_name).await {
                Ok(Some(envelope)) => {
                    let (_ver, mut kek_bytes) = match VaultKekConfig::from_env().load_kek() {
                        Ok(v) => v,
                        Err(_) => {
                            let _ = store
                                .append_audit(
                                    integration,
                                    field_name,
                                    "decrypt_failed",
                                    "system",
                                    Some(envelope.key_version),
                                    "KEK_UNAVAILABLE",
                                )
                                .await;
                            return Err(ApiError::ServiceUnavailable(
                                "failed to decrypt vault API key".to_string(),
                            ));
                        }
                    };
                    let opened = open_envelope(&mut kek_bytes, &envelope);
                    kek_bytes.zeroize();
                    let mut plaintext = match opened {
                        Ok(bytes) => bytes,
                        Err(_) => {
                            let _ = store
                                .append_audit(
                                    integration,
                                    field_name,
                                    "decrypt_failed",
                                    "system",
                                    Some(envelope.key_version),
                                    "DECRYPT_ERROR",
                                )
                                .await;
                            return Err(ApiError::ServiceUnavailable(
                                "failed to decrypt vault API key".to_string(),
                            ));
                        }
                    };
                    let normalized = std::str::from_utf8(&plaintext)
                        .ok()
                        .and_then(normalize_api_key);
                    plaintext.zeroize();
                    return match normalized {
                        Some(key) => Ok(Some(key)),
                        None => {
                            let _ = store
                                .append_audit(
                                    integration,
                                    field_name,
                                    "decrypt_failed",
                                    "system",
                                    Some(envelope.key_version),
                                    "INVALID_PAYLOAD",
                                )
                                .await;
                            Err(ApiError::ServiceUnavailable(
                                "invalid vault API key payload".to_string(),
                            ))
                        }
                    };
                }
                Ok(None) => continue,
                Err(_) => {
                    let _ = store
                        .append_audit(
                            integration,
                            field_name,
                            "decrypt_failed",
                            "system",
                            None,
                            "VAULT_READ_ERROR",
                        )
                        .await;
                    return Err(ApiError::ServiceUnavailable(
                        "failed to read vault API key".to_string(),
                    ));
                }
            }
        }
    }
    Ok(env_fallback.and_then(normalize_api_key))
}

/// Resolves `infinitepay.api_key` Vault-first (decrypted via KEK), falling back to `INFINITEPAY_API_KEY` env ONLY when no entry exists in the vault.
/// If a vault entry exists but fails to decrypt/decode, fails closed with an error and secret-free audit event (never falls back to env).
pub async fn resolve_infinitepay_api_key_vault_first(
    vault_store: &Option<Arc<dyn VaultStore>>,
    env_fallback: Option<&str>,
) -> Result<Option<String>, ApiError> {
    resolve_vault_api_key_candidates(vault_store, "infinitepay", &["api_key"], env_fallback).await
}

/// Resolves `autentique.api_key` Vault-first (decrypted via KEK), falling back to the
/// legacy alias `autentique.api_token` ONLY when no `api_key` entry exists in the vault,
/// and then to `AUTENTIQUE_API_KEY` (or legacy `AUTENTIQUE_TOKEN`) env reserve ONLY when
/// neither vault entry exists.
/// If a vault entry exists but fails to decrypt/decode, or reading the vault fails,
/// fails closed with an error and secret-free audit event (never falls back to `api_token`
/// or to env).
/// Note: vault presence is NOT live Autentique validation.
pub async fn resolve_autentique_api_key_vault_first(
    vault_store: &Option<Arc<dyn VaultStore>>,
    env_fallback: Option<&str>,
) -> Result<Option<String>, ApiError> {
    resolve_vault_api_key_candidates(
        vault_store,
        "autentique",
        &["api_key", "api_token"],
        env_fallback,
    )
    .await
}

/// Owner-only, CSRF-protected, gate-controlled endpoint that creates a standalone fixed R$1.00 InfinitePay test link.
/// Fixed amount (100 cents) and fixed description ("Teste Tenório Fotografias") are enforced server-side.
/// Client-supplied body fields are strictly rejected. General payment/send/publish gates stay OFF.
pub async fn create_infinitepay_test_link(
    Extension(store): Extension<Option<Arc<dyn VaultStore>>>,
    Extension(cooldown): Extension<TestLinkCooldown>,
    Extension(provider_override): Extension<Option<Arc<dyn PaymentProvider>>>,
    Extension(auth): Extension<AuthenticatedSession>,
    headers: HeaderMap,
    raw_body: Bytes,
) -> Result<(StatusCode, HeaderMap, Json<InfinitePayTestLinkResponse>), ApiError> {
    if auth.user.role != Role::Owner {
        return Err(ApiError::Forbidden(
            "owner role required for infinitepay test-link".to_string(),
        ));
    }
    verify_csrf_token(&headers, auth.session_id)?;

    if !is_infinitepay_test_link_enabled() {
        return Err(ApiError::Forbidden(
            "infinitepay test-link endpoint is disabled".to_string(),
        ));
    }

    const MAX_TEST_LINK_BODY_BYTES: usize = 1024;
    if raw_body.len() > MAX_TEST_LINK_BODY_BYTES {
        return Err(ApiError::BadRequest(
            "request body exceeds maximum allowed size".to_string(),
        ));
    }

    if !raw_body.iter().all(|b| b.is_ascii_whitespace()) {
        let _: InfinitePayTestLinkRequest = serde_json::from_slice(&raw_body).map_err(|_| {
            ApiError::BadRequest(
                "request body must be empty; client-supplied parameters are not allowed"
                    .to_string(),
            )
        })?;
    }

    if !cooldown.check_and_mark(auth.user.user_id) {
        return Err(ApiError::TooManyRequests(
            "please wait before creating another test link".to_string(),
        ));
    }

    let mut cfg = PublicBookingConfig::from_env();
    let handle =
        resolve_infinitepay_handle_vault_first(&store, cfg.infinitepay_handle.as_deref()).await;
    let api_key =
        resolve_infinitepay_api_key_vault_first(&store, cfg.infinitepay_api_key.as_deref()).await?;
    if handle.is_none() {
        return Err(ApiError::ServiceUnavailable(
            "InfinitePay handle is not configured".to_string(),
        ));
    }
    let api_key_used = api_key.is_some();
    let handle_sent = !api_key_used;
    cfg.infinitepay_handle = handle;
    cfg.infinitepay_api_key = api_key;
    // Enable only the local adapter instance for this owner-authorized test link.
    // Global INFINITEPAY_ENABLED and all other gates remain OFF.
    cfg.infinitepay_enabled = true;

    let provider: Arc<dyn PaymentProvider> = match provider_override {
        Some(mock) => mock,
        None => Arc::new(InfinitePayAdapter::from_config(&cfg).map_err(|_| {
            ApiError::ServiceUnavailable("failed to initialize InfinitePay adapter".to_string())
        })?),
    };

    let base_url = cfg.public_base_url.trim_end_matches('/');
    let order_nsu = format!("test-r1-{}", Uuid::new_v4());
    let req = CheckoutLinkRequest {
        booking_id: Uuid::new_v4(),
        order_nsu: order_nsu.clone(),
        deposit_amount_cents: INFINITEPAY_TEST_LINK_AMOUNT_CENTS,
        item_description: INFINITEPAY_TEST_LINK_DESCRIPTION.to_string(),
        redirect_url: INFINITEPAY_TEST_LINK_REDIRECT_URL.to_string(),
        webhook_url: format!("{base_url}/api/booking/webhooks/infinitepay"),
        hold_expires_at: Utc::now() + chrono::Duration::hours(1),
        pix_discount_bps: None,
        assured_installments: 0,
        customer_name: String::new(),
        customer_email: String::new(),
        customer_phone: String::new(),
    };

    let output = provider.create_deposit_checkout(req).await.map_err(|_| {
        ApiError::ServiceUnavailable("failed to create InfinitePay test link".to_string())
    })?;

    if let Some(ref vault_store) = store {
        let audit_field = if api_key_used { "api_key" } else { "handle" };
        let audit_status = format!("OK;handle_sent={handle_sent};api_key_used={api_key_used}");
        let _ = vault_store
            .append_audit(
                "infinitepay",
                audit_field,
                "test_link_created",
                "owner",
                None,
                &audit_status,
            )
            .await;
    }

    Ok(with_strict_csp(
        StatusCode::OK,
        InfinitePayTestLinkResponse {
            url: output.checkout_url,
            id: output.slug.unwrap_or(order_nsu),
        },
    ))
}
