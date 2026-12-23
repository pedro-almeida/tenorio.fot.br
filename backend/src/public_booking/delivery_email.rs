/*
[PT-BR]: Registro de auditoria de entrega (append-only ISO-8601) e adaptador de e-mail de dupla garantia (mockado, atrás de DELIVERY_EMAIL_ENABLED=false).
[EN-GB]: Append-only ISO-8601 delivery audit log and mocked dual-guarantee email adapter behind DELIVERY_EMAIL_ENABLED=false.
[AI-CTX]:
@llm-context: Delivery tracking and mocked dual-guarantee email boundary at backend/src/public_booking/delivery_email.rs.
@llm-invariant: DELIVERY_EMAIL_ENABLED defaults to false; ZERO real emails sent; email failure NEVER silently marks delivery as confirmed; zero PII in Debug or audit logs.
@llm-workflow: Triggers dual-guarantee email on BOTH proofs delivery and final photo delivery.
*/

use std::fmt;
use std::sync::Arc;

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use tokio::sync::Mutex;
use uuid::Uuid;

use crate::error::ApiError;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DeliveryEmailKind {
    Proofs,
    FinalPhotos,
    TestimonialRequest,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DeliveryEmailStatus {
    Disabled,
    Confirmed,
    Failed,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeliveryEmailRecord {
    pub booking_id: Uuid,
    pub kind: DeliveryEmailKind,
    pub status: DeliveryEmailStatus,
    pub provider_message_id: Option<String>,
    pub confirmed_at: Option<DateTime<Utc>>,
    pub error_reason: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeliveryAuditEntry {
    pub event: String,
    pub timestamp_iso: String,
}

/// Append-only ISO-8601 delivery audit log for a booking.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeliveryAuditLog {
    pub proofs_sent_at: Option<String>,
    pub selection_received_at: Option<String>,
    pub final_delivery_sent_at: Option<String>,
    pub delivery_link_closed_at: Option<String>,
    pub entries: Vec<DeliveryAuditEntry>,
}

impl DeliveryAuditLog {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn record_proofs_sent(&mut self, at: DateTime<Utc>) -> Result<(), ApiError> {
        if self.proofs_sent_at.is_some() {
            return Err(ApiError::Conflict(
                "proofs_sent_at is append-only and already recorded".to_string(),
            ));
        }
        let iso = at.to_rfc3339();
        self.proofs_sent_at = Some(iso.clone());
        self.entries.push(DeliveryAuditEntry {
            event: "proofs_sent_at".to_string(),
            timestamp_iso: iso,
        });
        Ok(())
    }

    pub fn record_selection_received(&mut self, at: DateTime<Utc>) -> Result<(), ApiError> {
        if self.selection_received_at.is_some() {
            return Err(ApiError::Conflict(
                "selection_received_at is append-only and already recorded".to_string(),
            ));
        }
        let iso = at.to_rfc3339();
        self.selection_received_at = Some(iso.clone());
        self.entries.push(DeliveryAuditEntry {
            event: "selection_received_at".to_string(),
            timestamp_iso: iso,
        });
        Ok(())
    }

    pub fn record_final_delivery_sent(&mut self, at: DateTime<Utc>) -> Result<(), ApiError> {
        if self.final_delivery_sent_at.is_some() {
            return Err(ApiError::Conflict(
                "final_delivery_sent_at is append-only and already recorded".to_string(),
            ));
        }
        let iso = at.to_rfc3339();
        self.final_delivery_sent_at = Some(iso.clone());
        self.entries.push(DeliveryAuditEntry {
            event: "final_delivery_sent_at".to_string(),
            timestamp_iso: iso,
        });
        Ok(())
    }

    pub fn record_delivery_link_closed(&mut self, at: DateTime<Utc>) -> Result<(), ApiError> {
        if self.delivery_link_closed_at.is_some() {
            return Err(ApiError::Conflict(
                "delivery_link_closed_at is append-only and already recorded".to_string(),
            ));
        }
        let iso = at.to_rfc3339();
        self.delivery_link_closed_at = Some(iso.clone());
        self.entries.push(DeliveryAuditEntry {
            event: "delivery_link_closed_at".to_string(),
            timestamp_iso: iso,
        });
        Ok(())
    }
}

#[derive(Clone)]
pub struct DeliveryEmailRequest {
    pub booking_id: Uuid,
    pub order_nsu: String,
    pub kind: DeliveryEmailKind,
    pub delivery_url: String,
}

impl fmt::Debug for DeliveryEmailRequest {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("DeliveryEmailRequest")
            .field("booking_id", &self.booking_id)
            .field("order_nsu", &self.order_nsu)
            .field("kind", &self.kind)
            .finish()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeliveryEmailProviderOutput {
    pub provider_message_id: String,
    pub confirmed_at: DateTime<Utc>,
}

#[async_trait]
pub trait DeliveryEmailProvider: Send + Sync {
    async fn send_delivery_email(
        &self,
        req: DeliveryEmailRequest,
    ) -> Result<DeliveryEmailProviderOutput, String>;
}

/// Default-OFF adapter: never sends any real email.
#[derive(Debug, Default)]
pub struct DisabledDeliveryEmailAdapter;

#[async_trait]
impl DeliveryEmailProvider for DisabledDeliveryEmailAdapter {
    async fn send_delivery_email(
        &self,
        _req: DeliveryEmailRequest,
    ) -> Result<DeliveryEmailProviderOutput, String> {
        Err("DELIVERY_EMAIL_ENABLED is false".to_string())
    }
}

/// Mocked adapter for automated acceptance tests; zero real emails sent.
#[derive(Default)]
pub struct MockDeliveryEmailAdapter {
    fail_next: Mutex<Option<String>>,
    sent: Mutex<Vec<DeliveryEmailRequest>>,
}

impl MockDeliveryEmailAdapter {
    pub fn new() -> Self {
        Self::default()
    }

    pub async fn set_fail_next(&self, reason: Option<String>) {
        *self.fail_next.lock().await = reason;
    }

    pub async fn recorded_requests(&self) -> Vec<DeliveryEmailRequest> {
        self.sent.lock().await.clone()
    }
}

#[async_trait]
impl DeliveryEmailProvider for MockDeliveryEmailAdapter {
    async fn send_delivery_email(
        &self,
        req: DeliveryEmailRequest,
    ) -> Result<DeliveryEmailProviderOutput, String> {
        self.sent.lock().await.push(req.clone());
        if let Some(reason) = self.fail_next.lock().await.take() {
            return Err(reason);
        }
        let kind_label = match req.kind {
            DeliveryEmailKind::Proofs => "proofs",
            DeliveryEmailKind::FinalPhotos => "final",
            DeliveryEmailKind::TestimonialRequest => "testimonial",
        };
        Ok(DeliveryEmailProviderOutput {
            provider_message_id: format!("mock-{kind_label}-{}", req.order_nsu),
            confirmed_at: Utc::now(),
        })
    }
}

pub struct DeliveryEmailService {
    enabled: bool,
    adapter: Arc<dyn DeliveryEmailProvider>,
    records: Mutex<Vec<DeliveryEmailRecord>>,
}

impl DeliveryEmailService {
    pub fn disabled() -> Self {
        Self {
            enabled: false,
            adapter: Arc::new(DisabledDeliveryEmailAdapter),
            records: Mutex::new(Vec::new()),
        }
    }

    pub fn new(enabled: bool, adapter: Arc<dyn DeliveryEmailProvider>) -> Self {
        Self {
            enabled,
            adapter,
            records: Mutex::new(Vec::new()),
        }
    }

    pub async fn records(&self) -> Vec<DeliveryEmailRecord> {
        self.records.lock().await.clone()
    }

    async fn dispatch_dual_guarantee(
        &self,
        audit_log: &mut DeliveryAuditLog,
        req: DeliveryEmailRequest,
    ) -> DeliveryEmailRecord {
        if !self.enabled {
            let rec = DeliveryEmailRecord {
                booking_id: req.booking_id,
                kind: req.kind,
                status: DeliveryEmailStatus::Disabled,
                provider_message_id: None,
                confirmed_at: None,
                error_reason: Some("DELIVERY_EMAIL_ENABLED is false".to_string()),
            };
            self.records.lock().await.push(rec.clone());
            return rec;
        }

        let kind = req.kind;
        let booking_id = req.booking_id;
        match self.adapter.send_delivery_email(req).await {
            Ok(out) => {
                match kind {
                    DeliveryEmailKind::Proofs => {
                        let _ = audit_log.record_proofs_sent(out.confirmed_at);
                    }
                    DeliveryEmailKind::FinalPhotos => {
                        let _ = audit_log.record_final_delivery_sent(out.confirmed_at);
                    }
                    DeliveryEmailKind::TestimonialRequest => {}
                }
                let rec = DeliveryEmailRecord {
                    booking_id,
                    kind,
                    status: DeliveryEmailStatus::Confirmed,
                    provider_message_id: Some(out.provider_message_id),
                    confirmed_at: Some(out.confirmed_at),
                    error_reason: None,
                };
                self.records.lock().await.push(rec.clone());
                rec
            }
            Err(err) => {
                // Email failure MUST NEVER silently mark delivery as confirmed.
                let rec = DeliveryEmailRecord {
                    booking_id,
                    kind,
                    status: DeliveryEmailStatus::Failed,
                    provider_message_id: None,
                    confirmed_at: None,
                    error_reason: Some(err),
                };
                self.records.lock().await.push(rec.clone());
                rec
            }
        }
    }

    pub async fn deliver_proofs(
        &self,
        audit_log: &mut DeliveryAuditLog,
        booking_id: Uuid,
        order_nsu: &str,
        delivery_url: &str,
    ) -> DeliveryEmailRecord {
        self.dispatch_dual_guarantee(
            audit_log,
            DeliveryEmailRequest {
                booking_id,
                order_nsu: order_nsu.to_string(),
                kind: DeliveryEmailKind::Proofs,
                delivery_url: delivery_url.to_string(),
            },
        )
        .await
    }

    pub async fn deliver_final_photos(
        &self,
        audit_log: &mut DeliveryAuditLog,
        booking_id: Uuid,
        order_nsu: &str,
        delivery_url: &str,
    ) -> DeliveryEmailRecord {
        self.dispatch_dual_guarantee(
            audit_log,
            DeliveryEmailRequest {
                booking_id,
                order_nsu: order_nsu.to_string(),
                kind: DeliveryEmailKind::FinalPhotos,
                delivery_url: delivery_url.to_string(),
            },
        )
        .await
    }

    pub async fn request_testimonial_after_delivery(
        &self,
        audit_log: &mut DeliveryAuditLog,
        booking_id: Uuid,
        order_nsu: &str,
        form_url: &str,
    ) -> DeliveryEmailRecord {
        self.dispatch_dual_guarantee(
            audit_log,
            DeliveryEmailRequest {
                booking_id,
                order_nsu: order_nsu.to_string(),
                kind: DeliveryEmailKind::TestimonialRequest,
                delivery_url: form_url.to_string(),
            },
        )
        .await
    }
}
