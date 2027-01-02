/*
[PT-BR]: Rotas HTTP Axum do gateway WhatsApp IA (webhook público GET/POST + endpoints admin autenticados com aprovação humana e outbox mock).
[EN-GB]: Axum HTTP routes for the WhatsApp AI gateway (public GET/POST webhook + authenticated admin endpoints with human approval and mock outbox).
[AI-CTX]:
@llm-context: HTTP routing and service orchestration at backend/src/whatsapp/routes.rs.
@llm-invariant: AI generates pending_approval drafts only and never auto-sends; outbound target always comes from stored conversation; opt-out halts drafts and sends immediately.
@llm-security: Webhook GET uses constant-time verify_token; Webhook POST verifies X-Hub-Signature-256 over exact raw bytes; admin routes require auth + CSRF + RBAC.
*/

use std::collections::HashMap;
use std::sync::Arc;

use axum::body::Bytes;
use axum::extract::{Extension, Path, Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::routing::{get, patch, post};
use axum::{Json, Router};
use chrono::Utc;
use serde_json::json;
use uuid::Uuid;

use crate::ai::AiRequest;
use crate::auth::models::AuthenticatedSession;
use crate::error::ApiError;
use crate::routes::AppState;
use crate::vault::security::{open_envelope, VaultKekConfig};
use crate::vault::store::VaultStore;
use crate::whatsapp::models::{
    build_phase1_shadow_draft_text, build_template_message_payload, build_text_message_payload,
    classify_inbound_message, format_catalog_reference_ptbr, parse_cloud_api_webhook,
    ConversationDetailResponse, DecideDraftRequest, DraftStatus, EnqueueDraftRequest, OptInStatus,
    OutboxPayloadKind, OutboxProcessResponse, OutboxStatus, UpdateOptInRequest,
    WebhookIngestResponse, WhatsAppAiDraft, WhatsAppConversation, WhatsAppOutboxItem,
};
use crate::whatsapp::security::{
    compute_approval_hash, constant_time_str_eq, resolve_secret_vault_first, verify_approval_hash,
    verify_hub_signature_256, WhatsAppConfig,
};
use crate::whatsapp::sender::{CloudApiWhatsAppClient, MockWhatsAppSender, WhatsAppSender};
use crate::whatsapp::store::{
    CreateDraftInput, EnqueueOutboxInput, InMemoryWhatsAppStore, WhatsAppStore,
};
use zeroize::Zeroize;

pub const WHATSAPP_WEBHOOK_PATH: &str = "/api/v1/whatsapp/webhook";

#[derive(Clone)]
pub struct WhatsAppGateway {
    pub config: WhatsAppConfig,
    pub store: Arc<dyn WhatsAppStore>,
    pub sender: Arc<dyn WhatsAppSender>,
}

impl WhatsAppGateway {
    pub fn new(
        config: WhatsAppConfig,
        store: Arc<dyn WhatsAppStore>,
        sender: Arc<dyn WhatsAppSender>,
    ) -> Self {
        Self {
            config,
            store,
            sender,
        }
    }

    pub fn from_env(store: Arc<dyn WhatsAppStore>) -> Self {
        let config = WhatsAppConfig::from_env();
        let sender: Arc<dyn WhatsAppSender> = if config.mock_mode || !config.live_send_enabled {
            Arc::new(MockWhatsAppSender::new())
        } else {
            Arc::new(CloudApiWhatsAppClient::from_config(config.clone()))
        };
        Self {
            config,
            store,
            sender,
        }
    }

    pub fn default_mock() -> Self {
        Self {
            config: WhatsAppConfig::default(),
            store: Arc::new(InMemoryWhatsAppStore::new()),
            sender: Arc::new(MockWhatsAppSender::new()),
        }
    }
}

pub fn public_whatsapp_routes() -> Router<AppState> {
    Router::new().route(
        WHATSAPP_WEBHOOK_PATH,
        get(verify_webhook).post(receive_webhook),
    )
}

pub fn protected_whatsapp_routes() -> Router<AppState> {
    Router::new()
        .route("/api/v1/whatsapp/conversations", get(list_conversations))
        .route(
            "/api/v1/whatsapp/conversations/{conversation_id}",
            get(get_conversation_detail),
        )
        .route(
            "/api/v1/whatsapp/conversations/{conversation_id}/opt-in",
            patch(update_conversation_opt_in),
        )
        .route(
            "/api/v1/whatsapp/drafts/{draft_id}/decide",
            post(decide_draft),
        )
        .route(
            "/api/v1/whatsapp/drafts/{draft_id}/enqueue",
            post(enqueue_draft),
        )
        .route("/api/v1/whatsapp/outbox/process", post(process_outbox))
}

/// Resolves a WhatsApp webhook secret per-request: Vault (decrypted via KEK) first, env fallback only when unset/empty.
/// Never logs or returns secret values in error messages.
async fn resolve_whatsapp_vault_secret(
    vault_store: &Option<Arc<dyn VaultStore>>,
    field_name: &str,
    env_fallback: Option<&str>,
) -> Option<String> {
    let mut vault_value: Option<String> = None;
    if let Some(store) = vault_store {
        if let Ok(Some(envelope)) = store.get_envelope("whatsapp_meta", field_name).await {
            if let Ok((_ver, mut kek_bytes)) = VaultKekConfig::from_env().load_kek() {
                if let Ok(mut plaintext) = open_envelope(&mut kek_bytes, &envelope) {
                    if let Ok(s) = std::str::from_utf8(&plaintext) {
                        vault_value = Some(s.to_string());
                    }
                    plaintext.zeroize();
                }
            }
        }
    }
    resolve_secret_vault_first(vault_value, env_fallback)
}

/// Meta webhook GET verification handshake (Vault-first, env fallback, fail-closed when unset).
async fn verify_webhook(
    State(state): State<AppState>,
    Extension(vault_store): Extension<Option<Arc<dyn VaultStore>>>,
    Query(params): Query<HashMap<String, String>>,
) -> Result<(StatusCode, String), ApiError> {
    let mode = params
        .get("hub.mode")
        .map(|s| s.trim())
        .filter(|s| !s.is_empty())
        .ok_or_else(|| ApiError::BadRequest("missing hub.mode".to_string()))?;
    let challenge = params
        .get("hub.challenge")
        .map(|s| s.trim())
        .filter(|s| !s.is_empty())
        .ok_or_else(|| ApiError::BadRequest("missing hub.challenge".to_string()))?;
    let provided_token = params
        .get("hub.verify_token")
        .map(|s| s.as_str())
        .unwrap_or("");

    let Some(expected_token) = resolve_whatsapp_vault_secret(
        &vault_store,
        "verify_token",
        state.whatsapp.config.verify_token.as_deref(),
    )
    .await
    else {
        return Err(ApiError::Forbidden(
            "webhook verification token is not configured".to_string(),
        ));
    };

    if mode != "subscribe" || !constant_time_str_eq(&expected_token, provided_token) {
        return Err(ApiError::Forbidden(
            "invalid webhook verification parameters".to_string(),
        ));
    }

    Ok((StatusCode::OK, challenge.to_string()))
}

/// Meta webhook POST ingestion with mandatory X-Hub-Signature-256 verification over raw bytes (Vault-first, env fallback).
async fn receive_webhook(
    State(state): State<AppState>,
    Extension(vault_store): Extension<Option<Arc<dyn VaultStore>>>,
    headers: HeaderMap,
    raw_body: Bytes,
) -> Result<(StatusCode, Json<WebhookIngestResponse>), ApiError> {
    let sig_header = headers
        .get("x-hub-signature-256")
        .and_then(|v| v.to_str().ok());

    if let Some(app_secret) = resolve_whatsapp_vault_secret(
        &vault_store,
        "app_secret",
        state.whatsapp.config.app_secret.as_deref(),
    )
    .await
    {
        match sig_header {
            Some(sig) if verify_hub_signature_256(&app_secret, &raw_body, sig) => {}
            _ => {
                if !state.whatsapp.config.unsigned_bypass_allowed() {
                    return Err(ApiError::Unauthorized(
                        "invalid or missing X-Hub-Signature-256".to_string(),
                    ));
                }
            }
        }
    } else if !state.whatsapp.config.unsigned_bypass_allowed() {
        return Err(ApiError::Unauthorized(
            "webhook signature verification is not configured".to_string(),
        ));
    }

    let batch = parse_cloud_api_webhook(&raw_body)?;
    let mut processed_messages = 0usize;
    let mut duplicate_messages = 0usize;
    let mut processed_statuses = 0usize;
    let mut drafts_created = 0usize;

    for parsed_msg in &batch.messages {
        let outcome = state
            .whatsapp
            .store
            .ingest_inbound_message(parsed_msg)
            .await?;

        if outcome.is_duplicate {
            duplicate_messages += 1;
            continue;
        }
        processed_messages += 1;

        let classification =
            classify_inbound_message(&parsed_msg.message_type, &parsed_msg.body_text);
        let mut conv = outcome.conversation;

        if classification.is_opt_out {
            conv = state
                .whatsapp
                .store
                .set_conversation_opt_in(conv.conversation_id, OptInStatus::OptedOut)
                .await?;
            let _ = state
                .whatsapp
                .store
                .append_audit(
                    Some(conv.conversation_id),
                    "webhook",
                    "conversation_opted_out",
                    json!({ "wa_id_hash": conv.wa_id_hash, "wamid": parsed_msg.wamid }),
                )
                .await?;
            // Immediate stop on opt-out: do not generate AI draft.
            continue;
        }

        if classification.is_opt_in && conv.opt_in_status != OptInStatus::OptedOut {
            conv = state
                .whatsapp
                .store
                .set_conversation_opt_in(conv.conversation_id, OptInStatus::OptedIn)
                .await?;
            let _ = state
                .whatsapp
                .store
                .append_audit(
                    Some(conv.conversation_id),
                    "webhook",
                    "conversation_opted_in",
                    json!({ "wa_id_hash": conv.wa_id_hash, "wamid": parsed_msg.wamid }),
                )
                .await?;
        }

        if conv.opt_in_status == OptInStatus::OptedOut {
            // Respect prior opt-out: never generate drafts for opted-out conversations.
            continue;
        }

        if classification.handoff_recommended && !conv.human_handoff {
            conv = state
                .whatsapp
                .store
                .set_conversation_handoff(conv.conversation_id, true)
                .await?;
        }

        // Reuse existing AI provider (deterministic local provider in mock mode) to create a pending draft only.
        let minimal_prompt = format!(
            "tenorio_whatsapp_draft intent={} type={} handoff={} msg_len={}",
            classification.intent,
            parsed_msg.message_type,
            classification.handoff_recommended,
            parsed_msg.body_text.chars().count()
        );
        let ai_output = state
            .ai
            .complete(AiRequest {
                prompt: minimal_prompt,
                max_tokens: Some(160),
            })
            .await
            .map(|res| res.output)
            .unwrap_or_else(|_| {
                "Rascunho pendente de revisao humana para atendimento Tenorio Fotografias."
                    .to_string()
            });

        let (catalog_ref, catalog_version) = if classification.intent == "pricing_inquiry" {
            match state.catalog.get_public_catalog().await {
                Ok(catalog) => (
                    Some(format_catalog_reference_ptbr(&catalog)),
                    Some(catalog.version),
                ),
                Err(_) => (None, None),
            }
        } else {
            (None, None)
        };

        let draft_text =
            build_phase1_shadow_draft_text(&classification, &ai_output, catalog_ref.as_deref());

        let (draft, created) = state
            .whatsapp
            .store
            .create_draft_if_absent(CreateDraftInput {
                conversation_id: conv.conversation_id,
                trigger_message_id: outcome.message.message_id,
                intent: classification.intent.to_string(),
                handoff_recommended: classification.handoff_recommended,
                draft_text,
            })
            .await?;

        if created {
            drafts_created += 1;
            let mut details = json!({
                "draft_id": draft.draft_id,
                "trigger_message_id": draft.trigger_message_id,
                "intent": draft.intent,
                "handoff_recommended": draft.handoff_recommended
            });
            if let Some(version) = catalog_version {
                details["catalog_source"] = json!("catalog_store:get_public_catalog");
                details["catalog_version"] = json!(version);
            }
            let _ = state
                .whatsapp
                .store
                .append_audit(
                    Some(conv.conversation_id),
                    "ai_assist_mock",
                    "draft_created_pending_approval",
                    details,
                )
                .await?;
        }
    }

    for status_upd in &batch.statuses {
        let applied = state.whatsapp.store.apply_status_update(status_upd).await?;
        if applied {
            processed_statuses += 1;
        }
    }

    Ok((
        StatusCode::OK,
        Json(WebhookIngestResponse {
            status: "ok".to_string(),
            processed_messages,
            duplicate_messages,
            processed_statuses,
            ignored_events: batch.ignored_events,
            drafts_created,
        }),
    ))
}

async fn list_conversations(
    State(state): State<AppState>,
) -> Result<Json<Vec<WhatsAppConversation>>, ApiError> {
    let items = state.whatsapp.store.list_conversations().await?;
    Ok(Json(items))
}

async fn get_conversation_detail(
    State(state): State<AppState>,
    Path(conversation_id): Path<Uuid>,
) -> Result<Json<ConversationDetailResponse>, ApiError> {
    let conversation = state
        .whatsapp
        .store
        .get_conversation(conversation_id)
        .await?
        .ok_or_else(|| ApiError::NotFound("whatsapp conversation not found".to_string()))?;
    let within_24h_window = conversation.within_24h_window(Utc::now());
    let messages = state.whatsapp.store.list_messages(conversation_id).await?;
    let drafts = state.whatsapp.store.list_drafts(conversation_id).await?;
    let outbox = state
        .whatsapp
        .store
        .list_outbox_for_conversation(conversation_id)
        .await?;
    let audit_log = state.whatsapp.store.list_audit(conversation_id).await?;

    Ok(Json(ConversationDetailResponse {
        conversation,
        within_24h_window,
        messages,
        drafts,
        outbox,
        audit_log,
    }))
}

async fn update_conversation_opt_in(
    State(state): State<AppState>,
    Extension(session): Extension<AuthenticatedSession>,
    Path(conversation_id): Path<Uuid>,
    Json(req): Json<UpdateOptInRequest>,
) -> Result<Json<WhatsAppConversation>, ApiError> {
    let updated = state
        .whatsapp
        .store
        .set_conversation_opt_in(conversation_id, req.opt_in_status)
        .await?;
    let _ = state
        .whatsapp
        .store
        .append_audit(
            Some(conversation_id),
            &session.user.username,
            "opt_in_updated",
            json!({ "opt_in_status": updated.opt_in_status }),
        )
        .await?;
    Ok(Json(updated))
}

async fn decide_draft(
    State(state): State<AppState>,
    Extension(session): Extension<AuthenticatedSession>,
    Path(draft_id): Path<Uuid>,
    Json(req): Json<DecideDraftRequest>,
) -> Result<Json<WhatsAppAiDraft>, ApiError> {
    let next_status = match req.decision.trim().to_ascii_lowercase().as_str() {
        "approve" | "approved" => DraftStatus::Approved,
        "reject" | "rejected" => DraftStatus::Rejected,
        _ => {
            return Err(ApiError::BadRequest(
                "decision must be 'approve' or 'reject'".to_string(),
            ));
        }
    };
    let updated = state
        .whatsapp
        .store
        .decide_draft(
            draft_id,
            next_status,
            req.edited_text,
            &session.user.username,
        )
        .await?;
    let mut details = json!({
        "draft_id": updated.draft_id,
        "status": updated.status
    });
    if updated.status == DraftStatus::Approved {
        let conv = state
            .whatsapp
            .store
            .get_conversation(updated.conversation_id)
            .await?
            .ok_or_else(|| ApiError::NotFound("whatsapp conversation not found".to_string()))?;
        let approval_hash = compute_approval_hash(&conv.wa_id_target, &updated.draft_text);
        details["approval_hash"] = json!(approval_hash);
    }
    let _ = state
        .whatsapp
        .store
        .append_audit(
            Some(updated.conversation_id),
            &session.user.username,
            "draft_decided",
            details,
        )
        .await?;
    Ok(Json(updated))
}

async fn enqueue_draft(
    State(state): State<AppState>,
    Extension(session): Extension<AuthenticatedSession>,
    Path(draft_id): Path<Uuid>,
    Json(req): Json<EnqueueDraftRequest>,
) -> Result<(StatusCode, Json<WhatsAppOutboxItem>), ApiError> {
    let draft = state
        .whatsapp
        .store
        .get_draft(draft_id)
        .await?
        .ok_or_else(|| ApiError::NotFound("whatsapp ai draft not found".to_string()))?;

    if draft.status != DraftStatus::Approved {
        return Err(ApiError::Conflict(
            "only approved drafts can be enqueued for outbound delivery".to_string(),
        ));
    }

    let conv = state
        .whatsapp
        .store
        .get_conversation(draft.conversation_id)
        .await?
        .ok_or_else(|| ApiError::NotFound("whatsapp conversation not found".to_string()))?;

    if conv.opt_in_status == OptInStatus::OptedOut {
        return Err(ApiError::Forbidden(
            "cannot enqueue outbound message for opted-out conversation".to_string(),
        ));
    }

    let now = Utc::now();
    let within_24h = conv.within_24h_window(now);
    let (payload_kind, template_name, payload_json) = if let Some(tpl) = req
        .template_name
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        if conv.opt_in_status != OptInStatus::OptedIn {
            return Err(ApiError::Forbidden(
                "template messages require explicit customer opt-in".to_string(),
            ));
        }
        let lang = req
            .template_language
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or("pt_BR");
        let payload =
            build_template_message_payload(&conv.wa_id_target, tpl, lang, &req.template_params);
        (OutboxPayloadKind::Template, Some(tpl.to_string()), payload)
    } else {
        if !within_24h {
            return Err(ApiError::Forbidden(
                "free-form text is forbidden outside the 24h customer service window; use an approved template with opt-in".to_string(),
            ));
        }
        let payload = build_text_message_payload(&conv.wa_id_target, &draft.draft_text);
        (OutboxPayloadKind::Text, None, payload)
    };

    let (item, created) = state
        .whatsapp
        .store
        .enqueue_outbox_idempotent(EnqueueOutboxInput {
            conversation_id: conv.conversation_id,
            draft_id: draft.draft_id,
            payload_kind,
            template_name: template_name.clone(),
            payload_json,
            max_attempts: state.whatsapp.config.max_outbox_attempts,
        })
        .await?;

    if created {
        let _ = state
            .whatsapp
            .store
            .append_audit(
                Some(conv.conversation_id),
                &session.user.username,
                "outbox_enqueued",
                json!({
                    "outbox_id": item.outbox_id,
                    "draft_id": draft.draft_id,
                    "payload_kind": payload_kind,
                    "template_name": template_name
                }),
            )
            .await?;
    }

    let code = if created {
        StatusCode::CREATED
    } else {
        StatusCode::OK
    };
    Ok((code, Json(item)))
}

async fn verify_outbox_approval_lock(
    store: &dyn WhatsAppStore,
    item: &WhatsAppOutboxItem,
) -> Result<(), &'static str> {
    let draft = store
        .get_draft(item.draft_id)
        .await
        .map_err(|_| "APPROVAL_LOCK_STORE_ERROR")?
        .ok_or("APPROVAL_DRAFT_NOT_FOUND")?;
    if draft.status != DraftStatus::Approved {
        return Err("APPROVAL_DRAFT_NOT_APPROVED");
    }

    let conv = store
        .get_conversation(item.conversation_id)
        .await
        .map_err(|_| "APPROVAL_LOCK_STORE_ERROR")?
        .ok_or("APPROVAL_CONVERSATION_NOT_FOUND")?;
    if draft.conversation_id != conv.conversation_id {
        return Err("APPROVAL_CONVERSATION_MISMATCH");
    }

    let audit_entries = store
        .list_audit(item.conversation_id)
        .await
        .map_err(|_| "APPROVAL_LOCK_STORE_ERROR")?;
    let draft_id_str = item.draft_id.to_string();
    let recorded_hash = audit_entries
        .iter()
        .find(|entry| {
            entry.action == "draft_decided"
                && entry.details_json.get("draft_id").and_then(|v| v.as_str())
                    == Some(draft_id_str.as_str())
                && entry.details_json.get("status").and_then(|v| v.as_str()) == Some("approved")
        })
        .and_then(|entry| {
            entry
                .details_json
                .get("approval_hash")
                .and_then(|v| v.as_str())
        })
        .ok_or("APPROVAL_HASH_MISSING")?;

    if !verify_approval_hash(&conv.wa_id_target, &draft.draft_text, recorded_hash) {
        return Err("APPROVAL_HASH_MISMATCH");
    }

    let payload_recipient = item
        .payload_json
        .get("to")
        .and_then(|v| v.as_str())
        .ok_or("APPROVAL_RECIPIENT_MISSING")?;
    if !constant_time_str_eq(payload_recipient, &conv.wa_id_target) {
        return Err("APPROVAL_RECIPIENT_MISMATCH");
    }

    if item.payload_kind == OutboxPayloadKind::Text {
        let payload_text = item
            .payload_json
            .get("text")
            .and_then(|t| t.get("body"))
            .and_then(|b| b.as_str())
            .ok_or("APPROVAL_TEXT_MISSING")?;
        if !verify_approval_hash(payload_recipient, payload_text, recorded_hash) {
            return Err("APPROVAL_HASH_MISMATCH");
        }
    }

    Ok(())
}

async fn process_outbox(
    State(state): State<AppState>,
    Extension(session): Extension<AuthenticatedSession>,
) -> Result<Json<OutboxProcessResponse>, ApiError> {
    let pending = state.whatsapp.store.list_retryable_outbox().await?;
    let mut processed = 0usize;
    let mut sent_mock = 0usize;
    let mut retried_failed = 0usize;
    let mut dead_lettered = 0usize;

    for item in pending {
        processed += 1;
        if let Err(lock_err_code) =
            verify_outbox_approval_lock(state.whatsapp.store.as_ref(), &item).await
        {
            let updated = state
                .whatsapp
                .store
                .mark_outbox_failed(item.outbox_id, true, lock_err_code, "policy_violation")
                .await?;
            let _ = state
                .whatsapp
                .store
                .append_audit(
                    Some(item.conversation_id),
                    &session.user.username,
                    "outbox_blocked_approval_hash_mismatch",
                    json!({
                        "outbox_id": item.outbox_id,
                        "draft_id": item.draft_id,
                        "error_code": lock_err_code,
                        "status": updated.status
                    }),
                )
                .await?;
            if updated.status == OutboxStatus::DeadLetter {
                dead_lettered += 1;
            }
            continue;
        }
        match state.whatsapp.sender.send_payload(&item.payload_json).await {
            Ok(success) => {
                let _ = state
                    .whatsapp
                    .store
                    .mark_outbox_sent_mock(item.outbox_id, &success.provider_message_id)
                    .await?;
                let body_text = item
                    .payload_json
                    .get("text")
                    .and_then(|t| t.get("body"))
                    .and_then(|b| b.as_str())
                    .map(str::to_string)
                    .unwrap_or_else(|| {
                        format!(
                            "[template:{}]",
                            item.template_name.as_deref().unwrap_or("approved")
                        )
                    });
                let _ = state
                    .whatsapp
                    .store
                    .record_outbound_message(
                        item.conversation_id,
                        &success.provider_message_id,
                        item.payload_kind.as_str(),
                        &body_text,
                        json!({ "mock": success.is_mock, "outbox_id": item.outbox_id }),
                    )
                    .await?;
                let _ = state
                    .whatsapp
                    .store
                    .append_audit(
                        Some(item.conversation_id),
                        &session.user.username,
                        "outbox_sent_mock",
                        json!({
                            "outbox_id": item.outbox_id,
                            "provider_message_id": success.provider_message_id,
                            "sender_mode": state.whatsapp.sender.mode_name()
                        }),
                    )
                    .await?;
                sent_mock += 1;
            }
            Err(err) => {
                let non_retryable = !err.class.is_retryable();
                let updated = state
                    .whatsapp
                    .store
                    .mark_outbox_failed(
                        item.outbox_id,
                        non_retryable,
                        &err.code,
                        err.class.as_str(),
                    )
                    .await?;
                let _ = state
                    .whatsapp
                    .store
                    .append_audit(
                        Some(item.conversation_id),
                        &session.user.username,
                        "outbox_send_failed",
                        json!({
                            "outbox_id": item.outbox_id,
                            "error_code": err.code,
                            "error_class": err.class.as_str(),
                            "attempts": updated.attempts,
                            "status": updated.status
                        }),
                    )
                    .await?;
                if updated.status == crate::whatsapp::models::OutboxStatus::DeadLetter {
                    dead_lettered += 1;
                } else {
                    retried_failed += 1;
                }
            }
        }
    }

    Ok(Json(OutboxProcessResponse {
        processed,
        sent_mock,
        retried_failed,
        dead_lettered,
    }))
}
