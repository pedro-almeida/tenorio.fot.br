/*
[PT-BR]: Rotas HTTP Axum do Mailflow (webhook público Svix assinado + API admin autenticada com aprovação humana e flag de envio fail-closed).
[EN-GB]: Axum HTTP routes for Mailflow (signed public Svix webhook + authenticated admin API with human approval and fail-closed send flag).
[AI-CTX]:
@llm-context: HTTP routing layer at backend/src/mailflow/routes.rs.
@llm-invariant: Enforces Svix signature + timestamp tolerance + idempotency on webhook; admin routes require auth; sending requires BOTH MAILFLOW_SEND_ENABLED=true AND valid human approval hash.
@llm-security: Sets STRICT_ADMIN_CSP on admin JSON responses; logs only redacted metadata (zero bodies, zero secrets).
*/

use std::sync::Arc;

use axum::body::Bytes;
use axum::extract::{DefaultBodyLimit, Extension, Path, Query, State};
use axum::http::header::HeaderName;
use axum::http::{HeaderMap, HeaderValue, StatusCode};
use axum::routing::{get, post};
use axum::{Json, Router};
use chrono::Utc;
use uuid::Uuid;

use crate::auth::models::AuthenticatedSession;
use crate::error::ApiError;
use crate::mailflow::models::{
    parse_resend_webhook, validate_attachment_inputs, validate_email_list, ApproveMailRequest,
    AuditEventState, CreateDraftRequest, CreateReplyDraftRequest, MailAuditListResponse,
    MailDirection, MailListQuery, MailMessageDetailResponse, MailMessageRecord,
    MailMessagesListResponse, MailStatus, MailWebhookResponse, MailflowStatusResponse,
    SendMailResponse, UpdateMailMessageRequest, MAX_RESEND_WEBHOOK_BYTES,
};
use crate::mailflow::security::{
    compute_mail_approval_hash, redact_email_for_log, sanitize_svix_id, verify_mail_approval_hash,
    verify_svix_webhook, MailflowConfig,
};
use crate::mailflow::sender::{
    MailSender, MockMailSender, OutboundEmailPayload, ResendApiMailSender,
};
use crate::mailflow::store::{
    AppendAuditInput, CreateDraftInput, InMemoryMailflowStore, MailflowStore,
};
use crate::routes::AppState;
use crate::vault::security::STRICT_ADMIN_CSP;

pub const MAILFLOW_WEBHOOK_PATH: &str = "/api/v1/mailflow/webhook";

#[derive(Clone)]
pub struct MailflowService {
    pub config: MailflowConfig,
    pub store: Arc<dyn MailflowStore>,
    pub sender: Arc<dyn MailSender>,
}

impl MailflowService {
    pub fn new(
        config: MailflowConfig,
        store: Arc<dyn MailflowStore>,
        sender: Arc<dyn MailSender>,
    ) -> Self {
        Self {
            config,
            store,
            sender,
        }
    }

    pub fn from_env(store: Arc<dyn MailflowStore>) -> Self {
        let config = MailflowConfig::from_env();
        let sender: Arc<dyn MailSender> = if config.mock_mode || !config.send_enabled {
            Arc::new(MockMailSender::new())
        } else {
            Arc::new(ResendApiMailSender::from_config(config.clone()))
        };
        Self {
            config,
            store,
            sender,
        }
    }

    pub fn default_mock() -> Self {
        Self {
            config: MailflowConfig::default(),
            store: Arc::new(InMemoryMailflowStore::new()),
            sender: Arc::new(MockMailSender::new()),
        }
    }
}

pub fn public_mailflow_routes() -> Router<AppState> {
    Router::new().route(
        MAILFLOW_WEBHOOK_PATH,
        post(receive_resend_webhook).layer(DefaultBodyLimit::max(MAX_RESEND_WEBHOOK_BYTES)),
    )
}

pub fn protected_mailflow_routes() -> Router<AppState> {
    Router::new()
        .route("/api/v1/mailflow/status", get(get_status))
        .route("/api/v1/mailflow/messages", get(list_messages))
        .route(
            "/api/v1/mailflow/messages/{message_id}",
            get(get_message_detail).patch(update_message),
        )
        .route(
            "/api/v1/mailflow/messages/{message_id}/reply-draft",
            post(create_reply_draft),
        )
        .route("/api/v1/mailflow/drafts", post(create_draft))
        .route(
            "/api/v1/mailflow/messages/{message_id}/approve",
            post(approve_message),
        )
        .route(
            "/api/v1/mailflow/messages/{message_id}/send",
            post(send_message),
        )
        .route("/api/v1/mailflow/audit", get(list_audit))
}

fn with_strict_csp<T>(status: StatusCode, body: T) -> (StatusCode, HeaderMap, Json<T>) {
    let mut headers = HeaderMap::new();
    headers.insert(
        HeaderName::from_static("content-security-policy"),
        HeaderValue::from_static(STRICT_ADMIN_CSP),
    );
    (status, headers, Json(body))
}

fn actor_name(auth: Option<&Extension<AuthenticatedSession>>) -> String {
    auth.map(|a| a.user.username.clone())
        .unwrap_or_else(|| "owner".to_string())
}

fn header_value<'a>(headers: &'a HeaderMap, primary: &str, fallback: &str) -> Option<&'a str> {
    headers
        .get(primary)
        .or_else(|| headers.get(fallback))
        .and_then(|v| v.to_str().ok())
}

async fn receive_resend_webhook(
    State(state): State<AppState>,
    headers: HeaderMap,
    raw_body: Bytes,
) -> Result<(StatusCode, Json<MailWebhookResponse>), ApiError> {
    let svix_id = header_value(&headers, "svix-id", "webhook-id");
    let svix_ts = header_value(&headers, "svix-timestamp", "webhook-timestamp");
    let svix_sig = header_value(&headers, "svix-signature", "webhook-signature");

    let safe_svix_id = svix_id.map(sanitize_svix_id).filter(|s| !s.is_empty());

    let now_unix = Utc::now().timestamp();
    if let Err(err) = verify_svix_webhook(
        state.mailflow.config.webhook_secret.as_deref(),
        svix_id,
        svix_ts,
        svix_sig,
        &raw_body,
        now_unix,
        state.mailflow.config.webhook_tolerance_secs,
    ) {
        let _ = state
            .mailflow
            .store
            .append_audit(AppendAuditInput {
                message_id: None,
                svix_id: safe_svix_id,
                actor: "resend_webhook".to_string(),
                event_state: AuditEventState::Rejected,
                reason_code: Some(err.reason_code().to_string()),
                details_json: serde_json::json!({ "reason": err.reason_code() }),
            })
            .await;
        return Err(ApiError::Unauthorized(format!(
            "webhook signature rejected ({})",
            err.reason_code()
        )));
    }

    let svix_id_str = safe_svix_id.unwrap_or_default();
    let (event_type, parsed_inbound) = match parse_resend_webhook(&raw_body) {
        Ok(res) => res,
        Err(err) => {
            let _ = state
                .mailflow
                .store
                .append_audit(AppendAuditInput {
                    message_id: None,
                    svix_id: Some(svix_id_str),
                    actor: "resend_webhook".to_string(),
                    event_state: AuditEventState::Rejected,
                    reason_code: Some("invalid_webhook_payload".to_string()),
                    details_json: serde_json::json!({}),
                })
                .await;
            return Err(err);
        }
    };

    let raw_event_key = parsed_inbound
        .as_ref()
        .and_then(|e| e.provider_email_id.as_deref())
        .map(|pid| format!("{event_type}:{pid}"))
        .unwrap_or_else(|| format!("{event_type}:{svix_id_str}"));
    let event_key = if raw_event_key.len() > 256 {
        use sha2::{Digest, Sha256};
        format!(
            "sha256:{}",
            hex::encode(Sha256::digest(raw_event_key.as_bytes()))
        )
    } else {
        raw_event_key
    };

    let outcome = state
        .mailflow
        .store
        .ingest_webhook_event(
            &svix_id_str,
            &event_key,
            &event_type,
            parsed_inbound.as_ref(),
        )
        .await?;

    let status_label = if outcome.is_duplicate {
        "duplicate"
    } else {
        "processed"
    };

    Ok((
        StatusCode::OK,
        Json(MailWebhookResponse {
            status: status_label,
            event_type,
            svix_id: svix_id_str,
            duplicate: outcome.is_duplicate,
            message_id: outcome.message_id,
        }),
    ))
}

async fn get_status(
    State(state): State<AppState>,
) -> Result<(StatusCode, HeaderMap, Json<MailflowStatusResponse>), ApiError> {
    let counts = state.mailflow.store.compute_counts().await?;
    Ok(with_strict_csp(
        StatusCode::OK,
        MailflowStatusResponse {
            mailbox: state.mailflow.config.from_email.clone(),
            enabled: state.mailflow.config.enabled,
            send_enabled: state.mailflow.config.send_enabled,
            mock_mode: state.mailflow.config.mock_mode,
            webhook_configured: state.mailflow.config.webhook_secret.is_some(),
            counts,
        },
    ))
}

async fn list_messages(
    State(state): State<AppState>,
    Query(query): Query<MailListQuery>,
) -> Result<(StatusCode, HeaderMap, Json<MailMessagesListResponse>), ApiError> {
    let (messages, counts) = state.mailflow.store.list_messages(&query).await?;
    Ok(with_strict_csp(
        StatusCode::OK,
        MailMessagesListResponse { messages, counts },
    ))
}

async fn get_message_detail(
    State(state): State<AppState>,
    Path(message_id): Path<Uuid>,
) -> Result<(StatusCode, HeaderMap, Json<MailMessageDetailResponse>), ApiError> {
    let Some(detail) = state.mailflow.store.get_message_detail(message_id).await? else {
        return Err(ApiError::NotFound("mail message not found".to_string()));
    };
    Ok(with_strict_csp(StatusCode::OK, detail))
}

async fn update_message(
    State(state): State<AppState>,
    Path(message_id): Path<Uuid>,
    auth: Option<Extension<AuthenticatedSession>>,
    Json(patch): Json<UpdateMailMessageRequest>,
) -> Result<(StatusCode, HeaderMap, Json<MailMessageRecord>), ApiError> {
    let actor = actor_name(auth.as_ref());
    let Some(updated) = state
        .mailflow
        .store
        .update_message(message_id, &patch, &actor)
        .await?
    else {
        return Err(ApiError::NotFound("mail message not found".to_string()));
    };
    Ok(with_strict_csp(StatusCode::OK, updated))
}

async fn create_draft(
    State(state): State<AppState>,
    auth: Option<Extension<AuthenticatedSession>>,
    Json(req): Json<CreateDraftRequest>,
) -> Result<(StatusCode, HeaderMap, Json<MailMessageRecord>), ApiError> {
    let to_addresses = validate_email_list(&req.to_addresses, "to_addresses")?;
    if to_addresses.is_empty() {
        return Err(ApiError::BadRequest(
            "at least one recipient in to_addresses is required".to_string(),
        ));
    }
    let cc_addresses = validate_email_list(&req.cc_addresses, "cc_addresses")?;
    let bcc_addresses = validate_email_list(&req.bcc_addresses, "bcc_addresses")?;
    let subject = req.subject.trim().to_string();
    if subject.is_empty() || subject.len() > 255 {
        return Err(ApiError::BadRequest(
            "subject must be between 1 and 255 characters".to_string(),
        ));
    }
    let body_text = req.body_text.trim().to_string();
    if body_text.is_empty() {
        return Err(ApiError::BadRequest(
            "body_text cannot be empty".to_string(),
        ));
    }
    let attachments = validate_attachment_inputs(&req.attachments)?;
    let actor = actor_name(auth.as_ref());

    let draft = state
        .mailflow
        .store
        .create_draft(CreateDraftInput {
            from_address: state.mailflow.config.from_email.clone(),
            to_addresses,
            cc_addresses,
            bcc_addresses,
            subject,
            body_text,
            in_reply_to: None,
            thread_key: None,
            attachments,
            actor,
        })
        .await?;

    Ok(with_strict_csp(StatusCode::CREATED, draft))
}

async fn create_reply_draft(
    State(state): State<AppState>,
    Path(message_id): Path<Uuid>,
    auth: Option<Extension<AuthenticatedSession>>,
    Json(req): Json<CreateReplyDraftRequest>,
) -> Result<(StatusCode, HeaderMap, Json<MailMessageRecord>), ApiError> {
    let Some(detail) = state.mailflow.store.get_message_detail(message_id).await? else {
        return Err(ApiError::NotFound("original message not found".to_string()));
    };
    let body_text = req.body_text.trim().to_string();
    if body_text.is_empty() {
        return Err(ApiError::BadRequest(
            "body_text cannot be empty".to_string(),
        ));
    }
    let attachments = validate_attachment_inputs(&req.attachments)?;
    let raw_reply_to = detail
        .message
        .reply_to_address
        .clone()
        .unwrap_or_else(|| detail.message.from_address.clone());
    let reply_to =
        if let (Some(start), Some(end)) = (raw_reply_to.rfind('<'), raw_reply_to.rfind('>')) {
            if end > start + 1 {
                raw_reply_to[start + 1..end].trim().to_string()
            } else {
                raw_reply_to
            }
        } else {
            raw_reply_to
        };
    let to_addresses = validate_email_list(&[reply_to], "to_addresses")?;
    let subject = req.subject.unwrap_or_else(|| {
        if detail
            .message
            .subject
            .to_ascii_lowercase()
            .starts_with("re:")
        {
            detail.message.subject.clone()
        } else {
            format!("Re: {}", detail.message.subject)
        }
    });
    let actor = actor_name(auth.as_ref());

    let draft = state
        .mailflow
        .store
        .create_draft(CreateDraftInput {
            from_address: state.mailflow.config.from_email.clone(),
            to_addresses,
            cc_addresses: Vec::new(),
            bcc_addresses: Vec::new(),
            subject,
            body_text,
            in_reply_to: detail.message.rfc_message_id.clone(),
            thread_key: detail.message.thread_key.clone(),
            attachments,
            actor,
        })
        .await?;

    Ok(with_strict_csp(StatusCode::CREATED, draft))
}

async fn approve_message(
    State(state): State<AppState>,
    Path(message_id): Path<Uuid>,
    auth: Option<Extension<AuthenticatedSession>>,
    Json(req): Json<ApproveMailRequest>,
) -> Result<(StatusCode, HeaderMap, Json<MailMessageRecord>), ApiError> {
    if !req.confirm_send {
        return Err(ApiError::BadRequest(
            "explicit confirm_send=true is required for human approval".to_string(),
        ));
    }
    let Some(detail) = state.mailflow.store.get_message_detail(message_id).await? else {
        return Err(ApiError::NotFound("mail message not found".to_string()));
    };
    if detail.message.direction != MailDirection::Outbound {
        return Err(ApiError::BadRequest(
            "only outbound drafts can be approved for sending".to_string(),
        ));
    }
    if detail.message.status == MailStatus::Sent {
        return Err(ApiError::Conflict("message was already sent".to_string()));
    }

    let att_fps: Vec<String> = detail.attachments.iter().map(|a| a.fingerprint()).collect();
    let approval_hash = compute_mail_approval_hash(
        &detail.message.from_address,
        &detail.message.to_addresses,
        &detail.message.cc_addresses,
        &detail.message.bcc_addresses,
        &detail.message.subject,
        &detail.message.body_text,
        &att_fps,
    );
    let actor = actor_name(auth.as_ref());

    let Some(updated) = state
        .mailflow
        .store
        .approve_message(
            message_id,
            &actor,
            &approval_hash,
            req.approval_note.as_deref(),
        )
        .await?
    else {
        return Err(ApiError::Conflict(
            "message cannot be approved in its current state".to_string(),
        ));
    };

    Ok(with_strict_csp(StatusCode::OK, updated))
}

async fn send_message(
    State(state): State<AppState>,
    Path(message_id): Path<Uuid>,
    auth: Option<Extension<AuthenticatedSession>>,
) -> Result<(StatusCode, HeaderMap, Json<SendMailResponse>), ApiError> {
    let actor = actor_name(auth.as_ref());

    // Gate 1: Feature flag must be explicitly enabled (fail-closed default OFF).
    if !state.mailflow.config.send_enabled {
        let _ = state
            .mailflow
            .store
            .append_audit(AppendAuditInput {
                message_id: Some(message_id),
                svix_id: None,
                actor,
                event_state: AuditEventState::Rejected,
                reason_code: Some("send_flag_disabled".to_string()),
                details_json: serde_json::json!({ "send_enabled": false }),
            })
            .await;
        return Err(ApiError::Forbidden(
            "outbound sending is disabled (MAILFLOW_SEND_ENABLED=false)".to_string(),
        ));
    }

    let Some(detail) = state.mailflow.store.get_message_detail(message_id).await? else {
        return Err(ApiError::NotFound("mail message not found".to_string()));
    };

    if detail.message.direction != MailDirection::Outbound {
        return Err(ApiError::BadRequest(
            "only outbound messages can be sent".to_string(),
        ));
    }
    if detail.message.status == MailStatus::Sent {
        return Err(ApiError::Conflict("message was already sent".to_string()));
    }

    // Gate 2: Explicit human approval bound to sender, all recipients, subject, body, and attachments.
    let Some(expected_hash) = detail.message.approval_hash.as_deref() else {
        let _ = state
            .mailflow
            .store
            .append_audit(AppendAuditInput {
                message_id: Some(message_id),
                svix_id: None,
                actor,
                event_state: AuditEventState::Rejected,
                reason_code: Some("missing_human_approval".to_string()),
                details_json: serde_json::json!({}),
            })
            .await;
        return Err(ApiError::Forbidden(
            "explicit human approval is required before sending".to_string(),
        ));
    };

    if detail.message.status != MailStatus::Approved || detail.message.approved_by.is_none() {
        return Err(ApiError::Forbidden(
            "message is not in approved state".to_string(),
        ));
    }

    let att_fps: Vec<String> = detail.attachments.iter().map(|a| a.fingerprint()).collect();
    if !verify_mail_approval_hash(
        &detail.message.from_address,
        &detail.message.to_addresses,
        &detail.message.cc_addresses,
        &detail.message.bcc_addresses,
        &detail.message.subject,
        &detail.message.body_text,
        &att_fps,
        expected_hash,
    ) {
        let _ = state
            .mailflow
            .store
            .append_audit(AppendAuditInput {
                message_id: Some(message_id),
                svix_id: None,
                actor,
                event_state: AuditEventState::Rejected,
                reason_code: Some("approval_hash_mismatch".to_string()),
                details_json: serde_json::json!({}),
            })
            .await;
        return Err(ApiError::Conflict(
            "message content no longer matches human approval hash".to_string(),
        ));
    }

    // Gate 3: Atomic claim prevents concurrent double-send races.
    if state
        .mailflow
        .store
        .claim_message_for_send(message_id)
        .await?
        .is_none()
    {
        return Err(ApiError::Conflict(
            "message already claimed or sent".to_string(),
        ));
    }

    let payload = OutboundEmailPayload {
        message_id: detail.message.message_id,
        from_email: detail.message.from_address.clone(),
        to_addresses: detail.message.to_addresses.clone(),
        cc_addresses: detail.message.cc_addresses.clone(),
        bcc_addresses: detail.message.bcc_addresses.clone(),
        subject: detail.message.subject.clone(),
        body_text: detail.message.body_text.clone(),
        in_reply_to: detail.message.in_reply_to.clone(),
        attachments: detail.attachments,
    };

    match state.mailflow.sender.send_email(&payload).await {
        Ok(receipt) => {
            let _ = state
                .mailflow
                .store
                .mark_message_sent(message_id, &receipt.provider_send_id, receipt.mode, &actor)
                .await?;
            Ok(with_strict_csp(
                StatusCode::OK,
                SendMailResponse {
                    message_id,
                    status: MailStatus::Sent,
                    mode: receipt.mode,
                    provider_send_id: receipt.provider_send_id,
                },
            ))
        }
        Err(_) => {
            let to_redacted: Vec<String> = payload
                .to_addresses
                .iter()
                .map(|a| redact_email_for_log(a))
                .collect();
            let _ = state
                .mailflow
                .store
                .mark_message_failed(message_id, "provider_send_failed", &actor)
                .await;
            let _ = state
                .mailflow
                .store
                .append_audit(AppendAuditInput {
                    message_id: Some(message_id),
                    svix_id: None,
                    actor,
                    event_state: AuditEventState::Failed,
                    reason_code: Some("sender_error".to_string()),
                    details_json: serde_json::json!({ "recipient_hashes": to_redacted }),
                })
                .await;
            Err(ApiError::ServiceUnavailable(
                "email send failed".to_string(),
            ))
        }
    }
}

async fn list_audit(
    State(state): State<AppState>,
    Query(query): Query<MailListQuery>,
) -> Result<(StatusCode, HeaderMap, Json<MailAuditListResponse>), ApiError> {
    let entries = state
        .mailflow
        .store
        .list_audit(query.limit.unwrap_or(50))
        .await?;
    Ok(with_strict_csp(
        StatusCode::OK,
        MailAuditListResponse { entries },
    ))
}
