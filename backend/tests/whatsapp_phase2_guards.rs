/*
[PT-BR]: Testes sintéticos das guardas fail-closed da fase 2 do WhatsApp (flag desligada, limites, janela de 24h, opt-out, handoff e hash de aprovação).
[EN-GB]: Synthetic acceptance tests for fail-closed WhatsApp Phase 2 guards (default-OFF flag, limits, 24h window, opt-out, handoff, and approval hash).
[AI-CTX]:
@llm-context: Offline synthetic test suite at backend/tests/whatsapp_phase2_guards.rs (issue #180).
@llm-invariant: Strictly synthetic identifiers (550090000018x), zero real credentials/tokens, zero network calls, zero outbound WhatsApp sends.
@llm-security: Verifies default-OFF composite gate, strict flag parsing, partial overrides failing closed, rate/size bounds, clock skew, opt-out, handoff, approval hash lock, and PII-free denial codes.
*/

use chrono::{Duration, Utc};
use serde_json::json;

use tenorio_zorya_backend::whatsapp::models::{
    OptInStatus, OutboxPayloadKind, CUSTOMER_SERVICE_WINDOW_SECS,
};
use tenorio_zorya_backend::whatsapp::phase2_guards::{
    evaluate_phase2_guard, Phase2BlockReason, Phase2GuardInput, Phase2Limits,
    HARD_MAX_PER_CONVERSATION_PER_HOUR, HARD_MAX_PER_DAY, HARD_MAX_TEMPLATE_PARAMS,
    HARD_MAX_TEXT_CHARS,
};
use tenorio_zorya_backend::whatsapp::security::{
    compute_approval_hash, parse_strict_true_flag, WhatsAppConfig,
};
use tenorio_zorya_backend::whatsapp::sender::{
    CloudApiWhatsAppClient, MetaErrorClass, WhatsAppSender,
};

const SYNTHETIC_WA_ID: &str = "5500900000180";
const SYNTHETIC_TEXT: &str = "Mensagem sintetica aprovada para teste de guarda da fase 2.";

/// Builds an in-memory-only synthetic config with all four flags aligned so individual policy guards can be exercised.
/// Never touches environment variables, vault, network, or credentials.
fn synthetic_aligned_config() -> WhatsAppConfig {
    WhatsAppConfig {
        enabled: true,
        phase2_enabled: true,
        mock_mode: false,
        live_send_enabled: true,
        allow_unsigned_webhook_mock: false,
        verify_token: None,
        app_secret: None,
        access_token: None,
        phone_number_id: "phone_id_synthetic_0180".to_string(),
        waba_id: "waba_synthetic_0180".to_string(),
        graph_api_version: "v21.0".to_string(),
        graph_api_base_url: "https://graph.invalid".to_string(),
        max_outbox_attempts: 3,
    }
}

fn base_input<'a>(
    config: &'a WhatsAppConfig,
    approval_hash: &'a str,
    now: chrono::DateTime<Utc>,
) -> Phase2GuardInput<'a> {
    Phase2GuardInput {
        config,
        limits: Phase2Limits::default(),
        recipient_wa_id: SYNTHETIC_WA_ID,
        opt_in_status: OptInStatus::OptedIn,
        human_handoff: false,
        draft_approved: true,
        approval_hash: Some(approval_hash),
        payload_kind: OutboxPayloadKind::Text,
        body_text: SYNTHETIC_TEXT,
        template_name: None,
        template_params_count: 0,
        last_inbound_at: Some(now - Duration::minutes(10)),
        now,
        sent_in_conversation_last_hour: 0,
        sent_today_total: 0,
    }
}

#[tokio::test]
async fn default_config_keeps_phase2_locked_and_sender_disabled() {
    let cfg = WhatsAppConfig::default();
    assert!(!cfg.enabled);
    assert!(!cfg.phase2_enabled);
    assert!(cfg.mock_mode);
    assert!(!cfg.live_send_enabled);
    assert!(!cfg.phase2_gate_open());

    let now = Utc::now();
    let hash = compute_approval_hash(SYNTHETIC_WA_ID, SYNTHETIC_TEXT);
    let decision = evaluate_phase2_guard(&base_input(&cfg, &hash, now));
    assert!(!decision.allowed);
    assert_eq!(
        decision.block_reason,
        Some(Phase2BlockReason::Phase2FlagDisabled)
    );

    let client = CloudApiWhatsAppClient::from_config(cfg);
    assert!(!client.is_live_enabled());
    let err = client
        .send_payload(&json!({ "type": "text" }))
        .await
        .expect_err("default client must never attempt network send");
    assert_eq!(err.class, MetaErrorClass::Disabled);
}

#[test]
fn strict_true_flag_parser_fails_closed_on_non_exact_values() {
    assert!(parse_strict_true_flag(Some("true")));
    assert!(parse_strict_true_flag(Some("  true  ")));

    for raw in [
        None,
        Some(""),
        Some("false"),
        Some("0"),
        Some("1"),
        Some("TRUE"),
        Some("True"),
        Some("yes"),
        Some("on"),
        Some("true!"),
    ] {
        assert!(
            !parse_strict_true_flag(raw),
            "expected fail-closed false for {raw:?}"
        );
    }
}

#[test]
fn partial_flag_overrides_always_fail_closed() {
    let now = Utc::now();
    let hash = compute_approval_hash(SYNTHETIC_WA_ID, SYNTHETIC_TEXT);

    for enabled in [false, true] {
        for phase2_enabled in [false, true] {
            for mock_mode in [false, true] {
                for live_send_enabled in [false, true] {
                    let mut cfg = synthetic_aligned_config();
                    cfg.enabled = enabled;
                    cfg.phase2_enabled = phase2_enabled;
                    cfg.mock_mode = mock_mode;
                    cfg.live_send_enabled = live_send_enabled;

                    let all_aligned = enabled && phase2_enabled && !mock_mode && live_send_enabled;
                    assert_eq!(cfg.phase2_gate_open(), all_aligned);

                    let decision = evaluate_phase2_guard(&base_input(&cfg, &hash, now));
                    assert_eq!(decision.allowed, all_aligned);
                    if !all_aligned {
                        assert_eq!(
                            decision.block_reason,
                            Some(Phase2BlockReason::Phase2FlagDisabled)
                        );
                    }
                }
            }
        }
    }
}

#[test]
fn valid_text_and_template_pass_only_when_every_guard_is_satisfied() {
    let cfg = synthetic_aligned_config();
    let now = Utc::now();
    let hash = compute_approval_hash(SYNTHETIC_WA_ID, SYNTHETIC_TEXT);

    // Free-form text exactly at 24h boundary is allowed.
    let mut text_input = base_input(&cfg, &hash, now);
    text_input.last_inbound_at = Some(now - Duration::seconds(CUSTOMER_SERVICE_WINDOW_SECS));
    assert_eq!(
        evaluate_phase2_guard(&text_input).block_reason,
        None,
        "text at exact 24h boundary must pass when all guards align"
    );

    // Approved template outside 24h with explicit opt-in is allowed.
    let mut tpl_input = base_input(&cfg, &hash, now);
    tpl_input.payload_kind = OutboxPayloadKind::Template;
    tpl_input.last_inbound_at = Some(now - Duration::hours(48));
    tpl_input.template_name = Some("tenorio_retorno_sintetico");
    tpl_input.template_params_count = 1;
    let tpl_decision = evaluate_phase2_guard(&tpl_input);
    assert!(tpl_decision.allowed);
    assert_eq!(tpl_decision.block_reason, None);
}

#[test]
fn invalid_limits_opt_out_handoff_recipient_and_approval_guards_fail_closed() {
    let cfg = synthetic_aligned_config();
    let now = Utc::now();
    let hash = compute_approval_hash(SYNTHETIC_WA_ID, SYNTHETIC_TEXT);

    // Invalid limits (zero or above hard bounds).
    for limits in [
        Phase2Limits {
            max_per_conversation_per_hour: 0,
            ..Phase2Limits::default()
        },
        Phase2Limits {
            max_per_conversation_per_hour: HARD_MAX_PER_CONVERSATION_PER_HOUR + 1,
            ..Phase2Limits::default()
        },
        Phase2Limits {
            max_per_day: 0,
            ..Phase2Limits::default()
        },
        Phase2Limits {
            max_per_day: HARD_MAX_PER_DAY + 1,
            ..Phase2Limits::default()
        },
        Phase2Limits {
            max_text_chars: 0,
            ..Phase2Limits::default()
        },
        Phase2Limits {
            max_text_chars: HARD_MAX_TEXT_CHARS + 1,
            ..Phase2Limits::default()
        },
        Phase2Limits {
            max_template_params: HARD_MAX_TEMPLATE_PARAMS + 1,
            ..Phase2Limits::default()
        },
    ] {
        let mut input = base_input(&cfg, &hash, now);
        input.limits = limits;
        assert_eq!(
            evaluate_phase2_guard(&input).block_reason,
            Some(Phase2BlockReason::InvalidLimits)
        );
    }

    // Opt-out blocks unconditionally (even for templates).
    let mut opted_out = base_input(&cfg, &hash, now);
    opted_out.opt_in_status = OptInStatus::OptedOut;
    opted_out.payload_kind = OutboxPayloadKind::Template;
    opted_out.template_name = Some("tenorio_retorno_sintetico");
    assert_eq!(
        evaluate_phase2_guard(&opted_out).block_reason,
        Some(Phase2BlockReason::OptedOut)
    );

    // Active human handoff blocks automated dispatch.
    let mut handoff = base_input(&cfg, &hash, now);
    handoff.human_handoff = true;
    assert_eq!(
        evaluate_phase2_guard(&handoff).block_reason,
        Some(Phase2BlockReason::HandoffActive)
    );

    // Invalid recipients.
    for bad_wa_id in ["", "1234", "55009abc00180", "550090000000000000001"] {
        let mut bad_recipient = base_input(&cfg, &hash, now);
        bad_recipient.recipient_wa_id = bad_wa_id;
        assert_eq!(
            evaluate_phase2_guard(&bad_recipient).block_reason,
            Some(Phase2BlockReason::InvalidRecipient)
        );
    }

    // Missing approval flag.
    let mut unapproved = base_input(&cfg, &hash, now);
    unapproved.draft_approved = false;
    assert_eq!(
        evaluate_phase2_guard(&unapproved).block_reason,
        Some(Phase2BlockReason::ApprovalMissing)
    );

    // Missing or tampered approval hash.
    let mut no_hash = base_input(&cfg, &hash, now);
    no_hash.approval_hash = None;
    assert_eq!(
        evaluate_phase2_guard(&no_hash).block_reason,
        Some(Phase2BlockReason::ApprovalHashMismatch)
    );

    let mut tampered = base_input(&cfg, &hash, now);
    tampered.body_text = "Texto alterado apos aprovacao.";
    assert_eq!(
        evaluate_phase2_guard(&tampered).block_reason,
        Some(Phase2BlockReason::ApprovalHashMismatch)
    );
}

#[test]
fn rate_limits_window_clock_skew_and_payload_bounds_fail_closed() {
    let cfg = synthetic_aligned_config();
    let now = Utc::now();
    let hash = compute_approval_hash(SYNTHETIC_WA_ID, SYNTHETIC_TEXT);

    // Per-conversation hourly cap.
    let mut hourly = base_input(&cfg, &hash, now);
    hourly.sent_in_conversation_last_hour = hourly.limits.max_per_conversation_per_hour;
    assert_eq!(
        evaluate_phase2_guard(&hourly).block_reason,
        Some(Phase2BlockReason::ConversationHourlyLimitExceeded)
    );

    // Daily global cap.
    let mut daily = base_input(&cfg, &hash, now);
    daily.sent_today_total = daily.limits.max_per_day;
    assert_eq!(
        evaluate_phase2_guard(&daily).block_reason,
        Some(Phase2BlockReason::DailyLimitExceeded)
    );

    // Future inbound timestamp (clock skew) fails closed.
    let mut skew = base_input(&cfg, &hash, now);
    skew.last_inbound_at = Some(now + Duration::seconds(1));
    assert_eq!(
        evaluate_phase2_guard(&skew).block_reason,
        Some(Phase2BlockReason::InvalidClockSkew)
    );

    // Outside 24h window and missing last_inbound_at fail closed for text.
    let mut expired = base_input(&cfg, &hash, now);
    expired.last_inbound_at = Some(now - Duration::seconds(CUSTOMER_SERVICE_WINDOW_SECS + 1));
    assert_eq!(
        evaluate_phase2_guard(&expired).block_reason,
        Some(Phase2BlockReason::Outside24hWindow)
    );

    let mut missing_inbound = base_input(&cfg, &hash, now);
    missing_inbound.last_inbound_at = None;
    assert_eq!(
        evaluate_phase2_guard(&missing_inbound).block_reason,
        Some(Phase2BlockReason::Outside24hWindow)
    );

    // Empty body fails closed.
    let empty_text = "   ";
    let empty_hash = compute_approval_hash(SYNTHETIC_WA_ID, empty_text);
    let mut empty = base_input(&cfg, &empty_hash, now);
    empty.body_text = empty_text;
    assert_eq!(
        evaluate_phase2_guard(&empty).block_reason,
        Some(Phase2BlockReason::EmptyMessageBody)
    );

    // Oversized text fails closed.
    let long_text = "a".repeat(Phase2Limits::default().max_text_chars + 1);
    let long_hash = compute_approval_hash(SYNTHETIC_WA_ID, &long_text);
    let mut too_long = base_input(&cfg, &long_hash, now);
    too_long.body_text = &long_text;
    assert_eq!(
        evaluate_phase2_guard(&too_long).block_reason,
        Some(Phase2BlockReason::MessageTooLong)
    );

    // Template without opt-in fails closed.
    let mut tpl_no_opt_in = base_input(&cfg, &hash, now);
    tpl_no_opt_in.payload_kind = OutboxPayloadKind::Template;
    tpl_no_opt_in.opt_in_status = OptInStatus::Unknown;
    tpl_no_opt_in.template_name = Some("tenorio_retorno_sintetico");
    assert_eq!(
        evaluate_phase2_guard(&tpl_no_opt_in).block_reason,
        Some(Phase2BlockReason::TemplateOptInRequired)
    );

    // Template without name fails closed.
    let mut tpl_no_name = base_input(&cfg, &hash, now);
    tpl_no_name.payload_kind = OutboxPayloadKind::Template;
    tpl_no_name.template_name = Some("   ");
    assert_eq!(
        evaluate_phase2_guard(&tpl_no_name).block_reason,
        Some(Phase2BlockReason::TemplateNameMissing)
    );

    // Template params above limit fail closed.
    let mut tpl_too_many = base_input(&cfg, &hash, now);
    tpl_too_many.payload_kind = OutboxPayloadKind::Template;
    tpl_too_many.template_name = Some("tenorio_retorno_sintetico");
    tpl_too_many.template_params_count = tpl_too_many.limits.max_template_params + 1;
    assert_eq!(
        evaluate_phase2_guard(&tpl_too_many).block_reason,
        Some(Phase2BlockReason::TemplateParamsLimitExceeded)
    );
}

#[test]
fn guard_denial_output_is_pii_free() {
    let cfg = WhatsAppConfig::default();
    let now = Utc::now();
    let hash = compute_approval_hash(SYNTHETIC_WA_ID, SYNTHETIC_TEXT);
    let decision = evaluate_phase2_guard(&base_input(&cfg, &hash, now));
    let serialized = serde_json::to_string(&decision).expect("serialize decision");
    assert!(!serialized.contains(SYNTHETIC_WA_ID));
    assert!(!serialized.contains(SYNTHETIC_TEXT));
    assert_eq!(
        decision.block_reason.map(|r| r.code()),
        Some("PHASE2_FLAG_DISABLED")
    );
}
