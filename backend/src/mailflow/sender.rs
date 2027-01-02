/*
[PT-BR]: Abstração de envio de e-mail do Mailflow com implementação mock padrão e cliente HTTP Resend fail-closed.
[EN-GB]: Mailflow outbound email sender trait with default mock implementation and fail-closed Resend HTTP client.
[AI-CTX]:
@llm-context: Outbound sender layer at backend/src/mailflow/sender.rs.
@llm-invariant: Dev/test uses MockMailSender exclusively; ResendApiMailSender refuses execution unless explicitly constructed with an API key and never logs secrets or bodies.
@llm-security: Sanitizes provider errors and never returns credentials in error payloads.
*/

use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use serde::Serialize;
use uuid::Uuid;

use crate::error::ApiError;
use crate::mailflow::models::MailAttachmentRecord;
use crate::mailflow::security::MailflowConfig;

#[derive(Debug, Clone)]
pub struct OutboundEmailPayload {
    pub message_id: Uuid,
    pub from_email: String,
    pub to_addresses: Vec<String>,
    pub cc_addresses: Vec<String>,
    pub bcc_addresses: Vec<String>,
    pub subject: String,
    pub body_text: String,
    pub in_reply_to: Option<String>,
    pub attachments: Vec<MailAttachmentRecord>,
}

#[derive(Debug, Clone)]
pub struct MailSendReceipt {
    pub provider_send_id: String,
    pub mode: &'static str,
}

#[async_trait]
pub trait MailSender: Send + Sync {
    async fn send_email(&self, payload: &OutboundEmailPayload)
        -> Result<MailSendReceipt, ApiError>;
}

/// Safe mock sender used in tests, dev, and whenever MAILFLOW_MOCK_MODE=true. Never performs network calls.
#[derive(Clone, Default)]
pub struct MockMailSender {
    sent: Arc<Mutex<Vec<OutboundEmailPayload>>>,
    fail_next: Arc<Mutex<Option<String>>>,
}

impl MockMailSender {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn sent_messages(&self) -> Vec<OutboundEmailPayload> {
        self.sent.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    pub fn force_next_failure(&self, reason: impl Into<String>) {
        let mut guard = self.fail_next.lock().unwrap_or_else(|e| e.into_inner());
        *guard = Some(reason.into());
    }
}

#[async_trait]
impl MailSender for MockMailSender {
    async fn send_email(
        &self,
        payload: &OutboundEmailPayload,
    ) -> Result<MailSendReceipt, ApiError> {
        if let Some(reason) = self
            .fail_next
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .take()
        {
            return Err(ApiError::ServiceUnavailable(reason));
        }
        self.sent
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push(payload.clone());
        Ok(MailSendReceipt {
            provider_send_id: format!("mock_resend_{}", Uuid::new_v4()),
            mode: "mock",
        })
    }
}

/// Real Resend HTTP API client (only constructed when MAILFLOW_MOCK_MODE=false AND MAILFLOW_SEND_ENABLED=true).
#[derive(Clone)]
pub struct ResendApiMailSender {
    config: MailflowConfig,
    client: reqwest::Client,
}

impl ResendApiMailSender {
    pub fn from_config(config: MailflowConfig) -> Self {
        let client = reqwest::Client::builder()
            .timeout(std::time::Duration::from_secs(15))
            .build()
            .unwrap_or_else(|_| reqwest::Client::new());
        Self { config, client }
    }
}

#[derive(Serialize)]
struct ResendAttachmentBody<'a> {
    filename: &'a str,
    content: &'a str,
}

fn slice_is_empty(s: &&[String]) -> bool {
    s.is_empty()
}

#[derive(Serialize)]
struct ResendSendRequest<'a> {
    from: &'a str,
    to: &'a [String],
    #[serde(skip_serializing_if = "slice_is_empty")]
    cc: &'a [String],
    #[serde(skip_serializing_if = "slice_is_empty")]
    bcc: &'a [String],
    subject: &'a str,
    text: &'a str,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    attachments: Vec<ResendAttachmentBody<'a>>,
}

#[async_trait]
impl MailSender for ResendApiMailSender {
    async fn send_email(
        &self,
        payload: &OutboundEmailPayload,
    ) -> Result<MailSendReceipt, ApiError> {
        if self.config.mock_mode || !self.config.send_enabled {
            return Err(ApiError::Forbidden(
                "mailflow live sending is disabled (fail-closed)".to_string(),
            ));
        }
        let Some(api_key) = self.config.api_key.as_deref() else {
            return Err(ApiError::ServiceUnavailable(
                "RESEND_API_KEY is not configured".to_string(),
            ));
        };

        let url = format!(
            "{}/emails",
            self.config.resend_api_base_url.trim_end_matches('/')
        );
        let attachments: Vec<ResendAttachmentBody<'_>> = payload
            .attachments
            .iter()
            .filter_map(|att| {
                att.content_base64
                    .as_deref()
                    .map(|content| ResendAttachmentBody {
                        filename: &att.filename,
                        content,
                    })
            })
            .collect();

        let body = ResendSendRequest {
            from: &payload.from_email,
            to: &payload.to_addresses,
            cc: &payload.cc_addresses,
            bcc: &payload.bcc_addresses,
            subject: &payload.subject,
            text: &payload.body_text,
            attachments,
        };

        let resp = self
            .client
            .post(&url)
            .bearer_auth(api_key)
            .json(&body)
            .send()
            .await
            .map_err(|_| ApiError::ServiceUnavailable("resend request failed".to_string()))?;

        if !resp.status().is_success() {
            return Err(ApiError::ServiceUnavailable(
                "resend api returned non-success status".to_string(),
            ));
        }

        let json: serde_json::Value = resp
            .json()
            .await
            .map_err(|_| ApiError::ServiceUnavailable("invalid resend response".to_string()))?;
        let provider_send_id = json
            .get("id")
            .and_then(|v| v.as_str())
            .map(str::to_string)
            .unwrap_or_else(|| format!("resend_{}", Uuid::new_v4()));

        Ok(MailSendReceipt {
            provider_send_id,
            mode: "live",
        })
    }
}
