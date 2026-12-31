/*
[PT-BR]: Testes de aceitação do endpoint restrito de link de teste R$1,00 InfinitePay (sem rede, provedor simulado, cofre em memória).
[EN-GB]: Acceptance tests for the restricted InfinitePay R$1.00 test-link endpoint (no network, mocked provider, in-memory vault).
[AI-CTX]:
@llm-context: Integration tests at backend/tests/infinitepay_test_link_acceptance.rs.
@llm-invariant: Verifies owner-only auth, CSRF, gate OFF rejection, fixed 100-cent amount and description, Vault-first handle resolution without leaks, and strict url/id response shape.
@llm-security: Zero live network calls, zero real credentials, zero handle/secret leakage in responses or errors.
*/

use std::sync::{Arc, Mutex, OnceLock};

use async_trait::async_trait;
use axum::body::Bytes;
use axum::extract::Extension;
use axum::http::{HeaderMap, HeaderValue, StatusCode};
use chrono::Utc;
use serde_json::json;
use uuid::Uuid;

use tenorio_zorya_backend::auth::models::{AuthenticatedSession, Role, UserPublic};
use tenorio_zorya_backend::error::ApiError;
use tenorio_zorya_backend::public_booking::providers::{
    CheckoutLinkOutput, CheckoutLinkRequest, ParsedPaymentWebhook, PaymentCheckOutput,
    PaymentCheckRequest, PaymentProvider, ProviderError,
};
use tenorio_zorya_backend::vault::models::{VaultAuditEntry, VaultStatusEntry};
use tenorio_zorya_backend::vault::routes::{
    create_infinitepay_test_link, resolve_infinitepay_handle_vault_first, TestLinkCooldown,
    INFINITEPAY_TEST_LINK_AMOUNT_CENTS, INFINITEPAY_TEST_LINK_DESCRIPTION,
    INFINITEPAY_TEST_LINK_ENABLED_ENV,
};
use tenorio_zorya_backend::vault::security::{derive_csrf_token, seal_envelope, VaultEnvelope};
use tenorio_zorya_backend::vault::VaultStore;

fn env_lock() -> &'static tokio::sync::Mutex<()> {
    static LOCK: OnceLock<tokio::sync::Mutex<()>> = OnceLock::new();
    LOCK.get_or_init(|| tokio::sync::Mutex::new(()))
}

struct MockVaultStore {
    envelope: Mutex<Option<VaultEnvelope>>,
    audits: Mutex<Vec<String>>,
}

impl MockVaultStore {
    fn new(envelope: Option<VaultEnvelope>) -> Self {
        Self {
            envelope: Mutex::new(envelope),
            audits: Mutex::new(Vec::new()),
        }
    }
}

#[async_trait]
impl VaultStore for MockVaultStore {
    async fn list_status(&self) -> Result<Vec<VaultStatusEntry>, ApiError> {
        Ok(vec![])
    }

    async fn get_envelope(
        &self,
        integration: &str,
        field_name: &str,
    ) -> Result<Option<VaultEnvelope>, ApiError> {
        if integration == "infinitepay" && field_name == "handle" {
            let guard = self.envelope.lock().unwrap();
            return Ok(guard.as_ref().map(|e| VaultEnvelope {
                key_version: e.key_version,
                wrapped_dek: e.wrapped_dek.clone(),
                dek_nonce: e.dek_nonce,
                ciphertext: e.ciphertext.clone(),
                value_nonce: e.value_nonce,
                aad: e.aad.clone(),
            }));
        }
        Ok(None)
    }

    async fn upsert_entry(
        &self,
        _integration: &str,
        _field_name: &str,
        _envelope: &VaultEnvelope,
        _last4: Option<&str>,
        _actor_id: &str,
    ) -> Result<(), ApiError> {
        Ok(())
    }

    async fn delete_entry(
        &self,
        _integration: &str,
        _field_name: &str,
        _actor_id: &str,
    ) -> Result<bool, ApiError> {
        Ok(false)
    }

    async fn list_audit(&self, _limit: i64) -> Result<Vec<VaultAuditEntry>, ApiError> {
        Ok(vec![])
    }

    async fn append_audit(
        &self,
        _integration: &str,
        _field_name: &str,
        action: &str,
        _actor_id: &str,
        _key_version: Option<i32>,
        status: &str,
    ) -> Result<(), ApiError> {
        self.audits
            .lock()
            .unwrap()
            .push(format!("{action}:{status}"));
        Ok(())
    }
}

struct MockPaymentProvider {
    captured: Mutex<Option<CheckoutLinkRequest>>,
    fail: bool,
}

impl MockPaymentProvider {
    fn new(fail: bool) -> Self {
        Self {
            captured: Mutex::new(None),
            fail,
        }
    }
}

#[async_trait]
impl PaymentProvider for MockPaymentProvider {
    fn provider_name(&self) -> &'static str {
        "mock-infinitepay"
    }

    async fn create_deposit_checkout(
        &self,
        req: CheckoutLinkRequest,
    ) -> Result<CheckoutLinkOutput, ProviderError> {
        if self.fail {
            return Err(ProviderError::Upstream(
                "secret-handle-must-not-leak".to_string(),
            ));
        }
        *self.captured.lock().unwrap() = Some(req);
        Ok(CheckoutLinkOutput {
            checkout_url: "https://checkout.infinitepay.io/test-slug-123".to_string(),
            slug: Some("test-slug-123".to_string()),
        })
    }

    async fn check_payment(
        &self,
        _req: PaymentCheckRequest,
    ) -> Result<PaymentCheckOutput, ProviderError> {
        Err(ProviderError::Disabled("not used in test".to_string()))
    }

    fn parse_webhook_notification(
        &self,
        _raw_body: &[u8],
    ) -> Result<ParsedPaymentWebhook, ProviderError> {
        Err(ProviderError::MalformedWebhook(
            "not used in test".to_string(),
        ))
    }
}

fn make_session(role: Role) -> AuthenticatedSession {
    let now = Utc::now();
    AuthenticatedSession {
        session_id: Uuid::new_v4(),
        user: UserPublic {
            user_id: Uuid::new_v4(),
            username: "owner".to_string(),
            role,
            active: true,
            second_factor_enabled: true,
            created_at: now,
            updated_at: now,
        },
        second_factor_verified: true,
    }
}

fn csrf_headers(session_id: Uuid) -> HeaderMap {
    let mut headers = HeaderMap::new();
    let token = derive_csrf_token(session_id).expect("csrf token");
    headers.insert("x-csrf-token", HeaderValue::from_str(&token).unwrap());
    headers
}

fn sealed_handle_envelope(handle: &str) -> (String, VaultEnvelope) {
    let mut kek = [0x42u8; 32];
    let kek_hex = hex::encode(kek);
    let mut plaintext = handle.as_bytes().to_vec();
    let env = seal_envelope(&mut kek, 1, "infinitepay", "handle", &mut plaintext).expect("seal");
    (kek_hex, env)
}

#[tokio::test]
async fn vault_first_handle_resolver_prefers_vault_and_falls_back_to_env() {
    let _guard = env_lock().lock().await;
    let (kek_hex, envelope) = sealed_handle_envelope("$vault_tag_syn");
    std::env::set_var("VAULT_ACTIVE_KEY_VERSION", "1");
    std::env::set_var("VAULT_KEK_V1", &kek_hex);

    let store: Arc<dyn VaultStore> = Arc::new(MockVaultStore::new(Some(envelope)));
    let resolved =
        resolve_infinitepay_handle_vault_first(&Some(store), Some("env_fallback_tag")).await;
    assert_eq!(resolved.as_deref(), Some("vault_tag_syn"));

    let empty_store: Arc<dyn VaultStore> = Arc::new(MockVaultStore::new(None));
    let fallback =
        resolve_infinitepay_handle_vault_first(&Some(empty_store), Some("$env_fallback_tag")).await;
    assert_eq!(fallback.as_deref(), Some("env_fallback_tag"));

    std::env::remove_var("VAULT_ACTIVE_KEY_VERSION");
    std::env::remove_var("VAULT_KEK_V1");
}

#[tokio::test]
async fn rejects_non_owner_missing_csrf_gate_off_and_client_fields() {
    let _guard = env_lock().lock().await;
    let (kek_hex, _env) = sealed_handle_envelope("unused");
    std::env::set_var("VAULT_ACTIVE_KEY_VERSION", "1");
    std::env::set_var("VAULT_KEK_V1", &kek_hex);
    std::env::set_var(INFINITEPAY_TEST_LINK_ENABLED_ENV, "true");
    std::env::set_var("INFINITEPAY_HANDLE", "syn_env_handle");

    let store: Option<Arc<dyn VaultStore>> = Some(Arc::new(MockVaultStore::new(None)));
    let provider: Option<Arc<dyn PaymentProvider>> =
        Some(Arc::new(MockPaymentProvider::new(false)));

    // 1. Non-owner rejected
    let member = make_session(Role::Member);
    let err = create_infinitepay_test_link(
        Extension(store.clone()),
        Extension(TestLinkCooldown::default()),
        Extension(provider.clone()),
        Extension(member.clone()),
        csrf_headers(member.session_id),
        Bytes::new(),
    )
    .await
    .unwrap_err();
    assert!(matches!(err, ApiError::Forbidden(_)));

    // 2. Missing CSRF rejected
    let owner = make_session(Role::Owner);
    let err = create_infinitepay_test_link(
        Extension(store.clone()),
        Extension(TestLinkCooldown::default()),
        Extension(provider.clone()),
        Extension(owner.clone()),
        HeaderMap::new(),
        Bytes::new(),
    )
    .await
    .unwrap_err();
    assert!(matches!(err, ApiError::Forbidden(_)));

    // 3. Gate OFF rejected
    std::env::set_var(INFINITEPAY_TEST_LINK_ENABLED_ENV, "false");
    let err = create_infinitepay_test_link(
        Extension(store.clone()),
        Extension(TestLinkCooldown::default()),
        Extension(provider.clone()),
        Extension(owner.clone()),
        csrf_headers(owner.session_id),
        Bytes::new(),
    )
    .await
    .unwrap_err();
    assert!(matches!(err, ApiError::Forbidden(_)));

    // 4. Client-supplied amount/description/handle rejected
    std::env::set_var(INFINITEPAY_TEST_LINK_ENABLED_ENV, "true");
    let bad_body = Bytes::from(
        json!({
            "amount": 5000,
            "description": "Arbitrary",
            "handle": "attacker_tag",
            "redirect_url": "https://evil.invalid",
            "webhook_url": "https://evil.invalid/hook"
        })
        .to_string(),
    );
    let err = create_infinitepay_test_link(
        Extension(store),
        Extension(TestLinkCooldown::default()),
        Extension(provider),
        Extension(owner.clone()),
        csrf_headers(owner.session_id),
        bad_body,
    )
    .await
    .unwrap_err();
    assert!(matches!(err, ApiError::BadRequest(_)));

    std::env::remove_var(INFINITEPAY_TEST_LINK_ENABLED_ENV);
    std::env::remove_var("INFINITEPAY_HANDLE");
    std::env::remove_var("VAULT_ACTIVE_KEY_VERSION");
    std::env::remove_var("VAULT_KEK_V1");
}

#[tokio::test]
async fn creates_fixed_r1_test_link_with_strict_response_and_cooldown() {
    let _guard = env_lock().lock().await;
    let (kek_hex, envelope) = sealed_handle_envelope("secret_syn_handle");
    std::env::set_var("VAULT_ACTIVE_KEY_VERSION", "1");
    std::env::set_var("VAULT_KEK_V1", &kek_hex);
    std::env::set_var(INFINITEPAY_TEST_LINK_ENABLED_ENV, "true");
    std::env::remove_var("INFINITEPAY_HANDLE");

    let mock_vault = Arc::new(MockVaultStore::new(Some(envelope)));
    let store: Option<Arc<dyn VaultStore>> = Some(mock_vault.clone());
    let mock_provider = Arc::new(MockPaymentProvider::new(false));
    let provider: Option<Arc<dyn PaymentProvider>> = Some(mock_provider.clone());
    let cooldown = TestLinkCooldown::default();
    let owner = make_session(Role::Owner);

    let (status, _headers, body) = create_infinitepay_test_link(
        Extension(store.clone()),
        Extension(cooldown.clone()),
        Extension(provider.clone()),
        Extension(owner.clone()),
        csrf_headers(owner.session_id),
        Bytes::new(),
    )
    .await
    .expect("success");

    assert_eq!(status, StatusCode::OK);
    let json_val = serde_json::to_value(&body.0).expect("json");
    assert_eq!(json_val.as_object().unwrap().len(), 2);
    assert_eq!(
        json_val["url"],
        "https://checkout.infinitepay.io/test-slug-123"
    );
    assert_eq!(json_val["id"], "test-slug-123");
    assert!(!json_val.to_string().contains("secret_syn_handle"));

    let captured = mock_provider.captured.lock().unwrap().clone().unwrap();
    assert_eq!(
        captured.deposit_amount_cents,
        INFINITEPAY_TEST_LINK_AMOUNT_CENTS
    );
    assert_eq!(captured.item_description, INFINITEPAY_TEST_LINK_DESCRIPTION);
    assert_eq!(captured.redirect_url, "https://tenorio.fot.br/admin/");
    assert!(!captured.redirect_url.contains("example.invalid"));
    assert!(!captured.redirect_url.contains('?'));
    assert!(captured
        .webhook_url
        .ends_with("/api/booking/webhooks/infinitepay"));
    assert_eq!(captured.assured_installments, 0);
    assert!(captured.pix_discount_bps.is_none());
    assert_eq!(
        mock_vault.audits.lock().unwrap().as_slice(),
        &["test_link_created:OK;handle_sent=true;api_key_used=false".to_string()]
    );

    // Cooldown rejects immediate duplicate call
    let err = create_infinitepay_test_link(
        Extension(store),
        Extension(cooldown),
        Extension(provider),
        Extension(owner.clone()),
        csrf_headers(owner.session_id),
        Bytes::new(),
    )
    .await
    .unwrap_err();
    assert!(matches!(err, ApiError::TooManyRequests(_)));

    // Generic error never leaks handle
    let failing_provider: Option<Arc<dyn PaymentProvider>> =
        Some(Arc::new(MockPaymentProvider::new(true)));
    let err = create_infinitepay_test_link(
        Extension(Some(mock_vault)),
        Extension(TestLinkCooldown::default()),
        Extension(failing_provider),
        Extension(owner.clone()),
        csrf_headers(owner.session_id),
        Bytes::new(),
    )
    .await
    .unwrap_err();
    match err {
        ApiError::ServiceUnavailable(msg) => {
            assert!(!msg.contains("secret-handle-must-not-leak"));
        }
        other => panic!("expected ServiceUnavailable, got {other:?}"),
    }

    std::env::remove_var(INFINITEPAY_TEST_LINK_ENABLED_ENV);
    std::env::remove_var("VAULT_ACTIVE_KEY_VERSION");
    std::env::remove_var("VAULT_KEK_V1");
}

#[tokio::test]
async fn missing_or_empty_handle_returns_generic_error_without_leak() {
    let _guard = env_lock().lock().await;
    let (kek_hex, _env) = sealed_handle_envelope("unused");
    std::env::set_var("VAULT_ACTIVE_KEY_VERSION", "1");
    std::env::set_var("VAULT_KEK_V1", &kek_hex);
    std::env::set_var(INFINITEPAY_TEST_LINK_ENABLED_ENV, "true");
    std::env::set_var("INFINITEPAY_HANDLE", "   ");
    std::env::remove_var("INFINITEPAY_API_KEY");

    let empty_vault = Arc::new(MockVaultStore::new(None));
    let provider: Option<Arc<dyn PaymentProvider>> =
        Some(Arc::new(MockPaymentProvider::new(false)));
    let owner = make_session(Role::Owner);

    let err = create_infinitepay_test_link(
        Extension(Some(empty_vault.clone())),
        Extension(TestLinkCooldown::default()),
        Extension(provider.clone()),
        Extension(owner.clone()),
        csrf_headers(owner.session_id),
        Bytes::new(),
    )
    .await
    .unwrap_err();

    match err {
        ApiError::ServiceUnavailable(msg) => {
            assert_eq!(msg, "InfinitePay handle is not configured");
        }
        other => panic!("expected ServiceUnavailable, got {other:?}"),
    }
    assert!(empty_vault.audits.lock().unwrap().is_empty());

    // Empty handle stored in Vault also falls back and fails generically when env is unset
    let (_k, empty_handle_env) = sealed_handle_envelope(" $ ");
    let whitespace_vault = Arc::new(MockVaultStore::new(Some(empty_handle_env)));
    std::env::remove_var("INFINITEPAY_HANDLE");
    let err = create_infinitepay_test_link(
        Extension(Some(whitespace_vault.clone())),
        Extension(TestLinkCooldown::default()),
        Extension(provider),
        Extension(owner.clone()),
        csrf_headers(owner.session_id),
        Bytes::new(),
    )
    .await
    .unwrap_err();

    match err {
        ApiError::ServiceUnavailable(msg) => {
            assert_eq!(msg, "InfinitePay handle is not configured");
        }
        other => panic!("expected ServiceUnavailable, got {other:?}"),
    }
    assert!(whitespace_vault.audits.lock().unwrap().is_empty());

    std::env::remove_var(INFINITEPAY_TEST_LINK_ENABLED_ENV);
    std::env::remove_var("VAULT_ACTIVE_KEY_VERSION");
    std::env::remove_var("VAULT_KEK_V1");
}

#[tokio::test]
async fn vault_first_api_key_resolver_prefers_vault_and_rejects_empty() {
    let _guard = env_lock().lock().await;
    let mut kek = [0x42u8; 32];
    let kek_hex = hex::encode(kek);
    let mut plaintext = b"inchk_syn_vault_key_9988".to_vec();
    let envelope =
        seal_envelope(&mut kek, 1, "infinitepay", "api_key", &mut plaintext).expect("seal");

    std::env::set_var("VAULT_ACTIVE_KEY_VERSION", "1");
    std::env::set_var("VAULT_KEK_V1", &kek_hex);

    struct ApiKeyVault {
        env: Mutex<Option<VaultEnvelope>>,
        audits: Mutex<Vec<String>>,
    }
    #[async_trait]
    impl VaultStore for ApiKeyVault {
        async fn list_status(&self) -> Result<Vec<VaultStatusEntry>, ApiError> {
            Ok(vec![])
        }
        async fn get_envelope(
            &self,
            integration: &str,
            field_name: &str,
        ) -> Result<Option<VaultEnvelope>, ApiError> {
            if integration == "infinitepay" && field_name == "api_key" {
                return Ok(self.env.lock().unwrap().as_ref().map(|e| VaultEnvelope {
                    key_version: e.key_version,
                    wrapped_dek: e.wrapped_dek.clone(),
                    dek_nonce: e.dek_nonce,
                    ciphertext: e.ciphertext.clone(),
                    value_nonce: e.value_nonce,
                    aad: e.aad.clone(),
                }));
            }
            Ok(None)
        }
        async fn upsert_entry(
            &self,
            _i: &str,
            _f: &str,
            _e: &VaultEnvelope,
            _l: Option<&str>,
            _a: &str,
        ) -> Result<(), ApiError> {
            Ok(())
        }
        async fn delete_entry(&self, _i: &str, _f: &str, _a: &str) -> Result<bool, ApiError> {
            Ok(false)
        }
        async fn list_audit(&self, _limit: i64) -> Result<Vec<VaultAuditEntry>, ApiError> {
            Ok(vec![])
        }
        async fn append_audit(
            &self,
            _i: &str,
            _f: &str,
            act: &str,
            _actor: &str,
            _kv: Option<i32>,
            s: &str,
        ) -> Result<(), ApiError> {
            self.audits.lock().unwrap().push(format!("{act}:{s}"));
            Ok(())
        }
    }

    let store: Arc<dyn VaultStore> = Arc::new(ApiKeyVault {
        env: Mutex::new(Some(envelope)),
        audits: Mutex::new(vec![]),
    });
    let resolved = tenorio_zorya_backend::vault::routes::resolve_infinitepay_api_key_vault_first(
        &Some(store),
        Some("inchk_syn_env_fallback"),
    )
    .await
    .expect("valid vault key should succeed");
    assert_eq!(resolved.as_deref(), Some("inchk_syn_vault_key_9988"));

    let empty_store: Arc<dyn VaultStore> = Arc::new(ApiKeyVault {
        env: Mutex::new(None),
        audits: Mutex::new(vec![]),
    });
    let fallback = tenorio_zorya_backend::vault::routes::resolve_infinitepay_api_key_vault_first(
        &Some(empty_store),
        Some("inchk_syn_env_fallback"),
    )
    .await
    .expect("missing vault entry may fall back to env");
    assert_eq!(fallback.as_deref(), Some("inchk_syn_env_fallback"));

    // Decrypt failure (wrong KEK) MUST fail closed with audit and NEVER fall back to env.
    let mut bad_kek = [0x42u8; 32];
    let mut bad_plain = b"inchk_syn_corrupt".to_vec();
    let corrupt_env =
        seal_envelope(&mut bad_kek, 1, "infinitepay", "api_key", &mut bad_plain).expect("seal");
    let wrong_kek_hex = hex::encode([0x99u8; 32]);
    std::env::set_var("VAULT_KEK_V1", &wrong_kek_hex);
    let corrupt_vault = Arc::new(ApiKeyVault {
        env: Mutex::new(Some(corrupt_env)),
        audits: Mutex::new(vec![]),
    });
    let corrupt_store: Arc<dyn VaultStore> = corrupt_vault.clone();
    let err = tenorio_zorya_backend::vault::routes::resolve_infinitepay_api_key_vault_first(
        &Some(corrupt_store),
        Some("inchk_syn_env_should_not_be_used"),
    )
    .await
    .expect_err("decrypt error must fail closed");
    assert!(matches!(err, ApiError::ServiceUnavailable(_)));
    assert_eq!(
        corrupt_vault.audits.lock().unwrap().as_slice(),
        &["decrypt_failed:DECRYPT_ERROR".to_string()]
    );

    std::env::remove_var("VAULT_ACTIVE_KEY_VERSION");
    std::env::remove_var("VAULT_KEK_V1");
}

#[test]
fn infinitepay_adapter_rejects_advanced_options_without_api_key() {
    use tenorio_zorya_backend::public_booking::models::PublicBookingConfig;
    use tenorio_zorya_backend::public_booking::providers::infinitepay::InfinitePayAdapter;

    let cfg = PublicBookingConfig {
        infinitepay_handle: Some("pedroluisalmeida".to_string()),
        infinitepay_api_key: None,
        ..Default::default()
    };

    let adapter = InfinitePayAdapter::from_config(&cfg).expect("adapter");

    // Basic handle-only payload still works with pedroluisalmeida
    let basic_req = CheckoutLinkRequest {
        booking_id: Uuid::new_v4(),
        order_nsu: "syn-basic-1".to_string(),
        deposit_amount_cents: 10000,
        item_description: "Sinal".to_string(),
        redirect_url: "https://tenorio.fot.br/ok".to_string(),
        webhook_url: "https://tenorio.fot.br/hook".to_string(),
        hold_expires_at: Utc::now() + chrono::Duration::hours(1),
        pix_discount_bps: None,
        assured_installments: 0,
        customer_name: String::new(),
        customer_email: String::new(),
        customer_phone: String::new(),
    };
    let basic_payload = adapter
        .build_links_payload(&basic_req)
        .expect("basic handle-only payload should succeed");
    assert_eq!(basic_payload["handle"], "pedroluisalmeida");
    assert!(basic_payload.get("options").is_none());

    // pix_discount_bps without API key MUST be explicitly rejected
    let mut discount_req = basic_req.clone();
    discount_req.pix_discount_bps = Some(500);
    let err = adapter
        .build_links_payload(&discount_req)
        .expect_err("pix_discount_bps must be rejected without API key");
    assert!(matches!(err, ProviderError::Misconfigured(_)));

    // assured_installments > 0 without API key MUST be explicitly rejected
    let mut installments_req = basic_req.clone();
    installments_req.assured_installments = 3;
    let err = adapter
        .build_links_payload(&installments_req)
        .expect_err("assured_installments must be rejected without API key");
    assert!(matches!(err, ProviderError::Misconfigured(_)));

    // Missing handle MUST be rejected even when API key is configured (required for /payment_check)
    let no_handle_cfg = PublicBookingConfig {
        infinitepay_handle: None,
        infinitepay_api_key: Some("inchk_syn_key".to_string()),
        ..Default::default()
    };
    let no_handle_adapter = InfinitePayAdapter::from_config(&no_handle_cfg).expect("adapter");
    let err = no_handle_adapter
        .build_links_payload(&basic_req)
        .expect_err("missing handle must be rejected even with API key");
    assert!(matches!(err, ProviderError::Misconfigured(_)));
}

#[tokio::test]
async fn infinitepay_adapter_gate_false_fails_closed_without_network() {
    use tenorio_zorya_backend::public_booking::models::PublicBookingConfig;
    use tenorio_zorya_backend::public_booking::providers::infinitepay::InfinitePayAdapter;

    let cfg = PublicBookingConfig {
        infinitepay_enabled: false,
        infinitepay_api_base_url: "https://checkout.example.invalid".to_string(),
        infinitepay_handle: Some("syn_handle".to_string()),
        infinitepay_api_key: Some("inchk_syn_key".to_string()),
        ..Default::default()
    };
    assert!(!PublicBookingConfig::default().infinitepay_enabled);

    let adapter = InfinitePayAdapter::from_config(&cfg).expect("adapter");
    let req = CheckoutLinkRequest {
        booking_id: Uuid::new_v4(),
        order_nsu: "syn-gate-off-1".to_string(),
        deposit_amount_cents: 10000,
        item_description: "Sinal".to_string(),
        redirect_url: "https://tenorio.fot.br/ok".to_string(),
        webhook_url: "https://tenorio.fot.br/hook".to_string(),
        hold_expires_at: Utc::now() + chrono::Duration::hours(1),
        pix_discount_bps: None,
        assured_installments: 0,
        customer_name: String::new(),
        customer_email: String::new(),
        customer_phone: String::new(),
    };
    let link_err = adapter
        .create_deposit_checkout(req)
        .await
        .expect_err("gate false must refuse checkout link creation");
    assert!(matches!(link_err, ProviderError::Disabled(_)));

    let check_err = adapter
        .check_payment(PaymentCheckRequest {
            order_nsu: "syn-gate-off-1".to_string(),
            transaction_nsu: "syn-tx-1".to_string(),
            slug: "syn-slug-1".to_string(),
        })
        .await
        .expect_err("gate false must refuse payment_check");
    assert!(matches!(check_err, ProviderError::Disabled(_)));
}

#[tokio::test]
async fn infinitepay_test_link_gate_unset_defaults_to_off_with_zero_provider_calls() {
    let _guard = env_lock().lock().await;
    std::env::remove_var(INFINITEPAY_TEST_LINK_ENABLED_ENV);
    let (kek_hex, envelope) = sealed_handle_envelope("syn_vault_handle");
    std::env::set_var("VAULT_ACTIVE_KEY_VERSION", "1");
    std::env::set_var("VAULT_KEK_V1", &kek_hex);

    let mock_vault = Arc::new(MockVaultStore::new(Some(envelope)));
    let mock_provider = Arc::new(MockPaymentProvider::new(false));
    let owner = make_session(Role::Owner);

    let err = create_infinitepay_test_link(
        Extension(Some(mock_vault.clone())),
        Extension(TestLinkCooldown::default()),
        Extension(Some(mock_provider.clone() as Arc<dyn PaymentProvider>)),
        Extension(owner.clone()),
        csrf_headers(owner.session_id),
        Bytes::new(),
    )
    .await
    .expect_err("unset gate must default to OFF");
    assert!(matches!(err, ApiError::Forbidden(_)));
    assert!(mock_provider.captured.lock().unwrap().is_none());
    assert!(mock_vault.audits.lock().unwrap().is_empty());

    std::env::remove_var("VAULT_ACTIVE_KEY_VERSION");
    std::env::remove_var("VAULT_KEK_V1");
}
