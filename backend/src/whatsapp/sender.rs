/*
[PT-BR]: Trait WhatsAppSender, MockWhatsAppSender funcional, cliente Cloud API desabilitado por padrão e classificação de erros Meta.
[EN-GB]: WhatsAppSender trait, functional MockWhatsAppSender, default-OFF Cloud API client, and Meta error classification.
[AI-CTX]:
@llm-context: Outbound sender abstraction at backend/src/whatsapp/sender.rs.
@llm-invariant: Zero live Meta API calls in mock mode or default config; CloudApiWhatsAppClient refuses to send unless live_send_enabled=true and mock_mode=false.
@llm-security: Never logs access_token or recipient phone numbers in error messages.
*/

use std::collections::VecDeque;
use std::sync::Mutex;

use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use uuid::Uuid;

use crate::whatsapp::security::WhatsAppConfig;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MetaErrorClass {
    RateLimit,
    Transient,
    AuthError,
    InvalidRecipient,
    Outside24hWindow,
    PolicyViolation,
    Disabled,
}

impl MetaErrorClass {
    pub fn as_str(&self) -> &'static str {
        match self {
            MetaErrorClass::RateLimit => "rate_limit",
            MetaErrorClass::Transient => "transient",
            MetaErrorClass::AuthError => "auth_error",
            MetaErrorClass::InvalidRecipient => "invalid_recipient",
            MetaErrorClass::Outside24hWindow => "outside_24h_window",
            MetaErrorClass::PolicyViolation => "policy_violation",
            MetaErrorClass::Disabled => "disabled",
        }
    }

    pub fn is_retryable(&self) -> bool {
        matches!(self, MetaErrorClass::RateLimit | MetaErrorClass::Transient)
    }
}

/// Maps documented Meta WhatsApp Cloud API error codes to retryable/non-retryable classes.
pub fn classify_meta_error_code(code: i32) -> MetaErrorClass {
    match code {
        4 | 80007 | 130429 | 131048 | 131056 => MetaErrorClass::RateLimit,
        1 | 2 | 131000 | 131016 => MetaErrorClass::Transient,
        190 | 10 | 200 => MetaErrorClass::AuthError,
        131026 | 131030 => MetaErrorClass::InvalidRecipient,
        131047 => MetaErrorClass::Outside24hWindow,
        368 | 131049 | 131050 => MetaErrorClass::PolicyViolation,
        _ => MetaErrorClass::Transient,
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SendSuccess {
    pub provider_message_id: String,
    pub is_mock: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SendFailure {
    pub code: String,
    pub class: MetaErrorClass,
    pub message: String,
}

impl SendFailure {
    pub fn from_meta_code(code: i32, message: impl Into<String>) -> Self {
        Self {
            code: code.to_string(),
            class: classify_meta_error_code(code),
            message: message.into(),
        }
    }
}

#[async_trait]
pub trait WhatsAppSender: Send + Sync {
    fn mode_name(&self) -> &'static str;
    async fn send_payload(&self, payload: &Value) -> Result<SendSuccess, SendFailure>;
}

/// Recorded mock dispatch for deterministic test assertions (zero network calls).
#[derive(Debug, Clone)]
pub struct MockDispatchedMessage {
    pub provider_message_id: String,
    pub payload: Value,
}

/// Functional in-memory mock sender supporting fault injection for retry/dead-letter tests.
#[derive(Default)]
pub struct MockWhatsAppSender {
    sent: Mutex<Vec<MockDispatchedMessage>>,
    queued_failures: Mutex<VecDeque<SendFailure>>,
}

impl MockWhatsAppSender {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn inject_failure(&self, failure: SendFailure) {
        self.queued_failures
            .lock()
            .expect("mock sender lock")
            .push_back(failure);
    }

    pub fn sent_messages(&self) -> Vec<MockDispatchedMessage> {
        self.sent.lock().expect("mock sender lock").clone()
    }
}

#[async_trait]
impl WhatsAppSender for MockWhatsAppSender {
    fn mode_name(&self) -> &'static str {
        "mock"
    }

    async fn send_payload(&self, payload: &Value) -> Result<SendSuccess, SendFailure> {
        if let Some(failure) = self
            .queued_failures
            .lock()
            .expect("mock sender lock")
            .pop_front()
        {
            return Err(failure);
        }

        let provider_message_id = format!("wamid.MOCK_OUT_{}", Uuid::new_v4().simple());
        self.sent
            .lock()
            .expect("mock sender lock")
            .push(MockDispatchedMessage {
                provider_message_id: provider_message_id.clone(),
                payload: payload.clone(),
            });

        Ok(SendSuccess {
            provider_message_id,
            is_mock: true,
        })
    }
}

/// Configurable WhatsApp Cloud API HTTP client, hard-disabled by default.
pub struct CloudApiWhatsAppClient {
    config: WhatsAppConfig,
    http: reqwest::Client,
}

impl CloudApiWhatsAppClient {
    pub fn from_config(config: WhatsAppConfig) -> Self {
        let http = reqwest::Client::builder()
            .connect_timeout(std::time::Duration::from_secs(5))
            .timeout(std::time::Duration::from_secs(15))
            .build()
            .unwrap_or_else(|_| reqwest::Client::new());
        Self { config, http }
    }

    pub fn messages_endpoint(&self) -> String {
        format!(
            "{}/{}/{}/messages",
            self.config.graph_api_base_url.trim_end_matches('/'),
            self.config.graph_api_version,
            self.config.phone_number_id
        )
    }

    pub fn is_live_enabled(&self) -> bool {
        self.config.live_send_enabled && !self.config.mock_mode
    }
}

#[async_trait]
impl WhatsAppSender for CloudApiWhatsAppClient {
    fn mode_name(&self) -> &'static str {
        if self.is_live_enabled() {
            "cloud_api_live"
        } else {
            "cloud_api_disabled"
        }
    }

    async fn send_payload(&self, payload: &Value) -> Result<SendSuccess, SendFailure> {
        if !self.is_live_enabled() {
            return Err(SendFailure {
                code: "LIVE_SEND_DISABLED".to_string(),
                class: MetaErrorClass::Disabled,
                message: "WhatsApp live Cloud API sending is disabled by configuration".to_string(),
            });
        }

        let Some(token) = self.config.access_token.as_deref() else {
            return Err(SendFailure {
                code: "190".to_string(),
                class: MetaErrorClass::AuthError,
                message: "WHATSAPP_ACCESS_TOKEN is not configured".to_string(),
            });
        };

        let endpoint = self.messages_endpoint();
        #[cfg(not(test))]
        let scheme_ok = endpoint.starts_with("https://");
        #[cfg(test)]
        let scheme_ok = endpoint.starts_with("https://")
            || endpoint.starts_with("http://127.0.0.1")
            || endpoint.starts_with("http://localhost");
        if !scheme_ok {
            return Err(SendFailure {
                code: "INSECURE_ENDPOINT".to_string(),
                class: MetaErrorClass::AuthError,
                message: "WhatsApp Cloud API endpoint must use https://".to_string(),
            });
        }

        let resp = self
            .http
            .post(endpoint)
            .bearer_auth(token)
            .json(payload)
            .send()
            .await
            .map_err(|_| SendFailure {
                code: "NETWORK".to_string(),
                class: MetaErrorClass::Transient,
                message: "Cloud API transport request failed".to_string(),
            })?;

        let status = resp.status();
        let body: Value = resp.json().await.unwrap_or(Value::Null);
        if status.is_success() {
            let msg_id = body
                .get("messages")
                .and_then(Value::as_array)
                .and_then(|arr| arr.first())
                .and_then(|m| m.get("id"))
                .and_then(Value::as_str)
                .unwrap_or("wamid.UNKNOWN")
                .to_string();
            return Ok(SendSuccess {
                provider_message_id: msg_id,
                is_mock: false,
            });
        }

        let code = body
            .get("error")
            .and_then(|e| e.get("code"))
            .and_then(Value::as_i64)
            .unwrap_or(1) as i32;
        Err(SendFailure::from_meta_code(
            code,
            format!("Meta Cloud API returned HTTP {}", status.as_u16()),
        ))
    }
}
