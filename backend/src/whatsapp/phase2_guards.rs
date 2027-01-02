/*
[PT-BR]: Guardas puras e fail-closed da fase 2 do WhatsApp (flag desligada por padrão, limites, janela de 24h, consentimento e hash de aprovação).
[EN-GB]: Pure fail-closed WhatsApp Phase 2 guards (default-OFF flag, rate/size limits, 24h window, opt-in/opt-out, handoff, and approval hash).
[AI-CTX]:
@llm-context: Pure domain guard evaluator at backend/src/whatsapp/phase2_guards.rs (issue #180).
@llm-invariant: Zero network calls, zero credential/env reads, zero outbound sends; phase2_gate_open() must be true alongside every policy check.
@llm-security: Fails closed on partial flag overrides, invalid limits, clock skew, opt-out, active handoff, missing/mismatched approval hash, and emits PII-free reason codes only.
*/

use chrono::{DateTime, Duration, Utc};
use serde::{Deserialize, Serialize};

use crate::whatsapp::models::{OptInStatus, OutboxPayloadKind, CUSTOMER_SERVICE_WINDOW_SECS};
use crate::whatsapp::security::{verify_approval_hash, WhatsAppConfig};

pub const DEFAULT_MAX_PER_CONVERSATION_PER_HOUR: u32 = 5;
pub const HARD_MAX_PER_CONVERSATION_PER_HOUR: u32 = 50;

pub const DEFAULT_MAX_PER_DAY: u32 = 50;
pub const HARD_MAX_PER_DAY: u32 = 500;

pub const DEFAULT_MAX_TEXT_CHARS: usize = 1_000;
pub const HARD_MAX_TEXT_CHARS: usize = 4_096;

pub const DEFAULT_MAX_TEMPLATE_PARAMS: usize = 10;
pub const HARD_MAX_TEMPLATE_PARAMS: usize = 20;

const MIN_WA_ID_DIGITS: usize = 8;
const MAX_WA_ID_DIGITS: usize = 20;

/// Rate and payload limits for WhatsApp Phase 2 outbound guard checks.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Phase2Limits {
    pub max_per_conversation_per_hour: u32,
    pub max_per_day: u32,
    pub max_text_chars: usize,
    pub max_template_params: usize,
}

impl Default for Phase2Limits {
    fn default() -> Self {
        Self {
            max_per_conversation_per_hour: DEFAULT_MAX_PER_CONVERSATION_PER_HOUR,
            max_per_day: DEFAULT_MAX_PER_DAY,
            max_text_chars: DEFAULT_MAX_TEXT_CHARS,
            max_template_params: DEFAULT_MAX_TEMPLATE_PARAMS,
        }
    }
}

impl Phase2Limits {
    /// Returns true only when every limit stays strictly within hard safety bounds.
    pub fn is_valid(&self) -> bool {
        self.max_per_conversation_per_hour >= 1
            && self.max_per_conversation_per_hour <= HARD_MAX_PER_CONVERSATION_PER_HOUR
            && self.max_per_day >= 1
            && self.max_per_day <= HARD_MAX_PER_DAY
            && self.max_text_chars >= 1
            && self.max_text_chars <= HARD_MAX_TEXT_CHARS
            && self.max_template_params <= HARD_MAX_TEMPLATE_PARAMS
    }
}

/// PII-free, machine-readable denial reasons returned by Phase 2 guards.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Phase2BlockReason {
    Phase2FlagDisabled,
    InvalidLimits,
    OptedOut,
    HandoffActive,
    ApprovalMissing,
    ApprovalHashMismatch,
    InvalidRecipient,
    ConversationHourlyLimitExceeded,
    DailyLimitExceeded,
    InvalidClockSkew,
    Outside24hWindow,
    TemplateOptInRequired,
    TemplateNameMissing,
    TemplateParamsLimitExceeded,
    EmptyMessageBody,
    MessageTooLong,
}

impl Phase2BlockReason {
    pub fn code(&self) -> &'static str {
        match self {
            Phase2BlockReason::Phase2FlagDisabled => "PHASE2_FLAG_DISABLED",
            Phase2BlockReason::InvalidLimits => "PHASE2_INVALID_LIMITS",
            Phase2BlockReason::OptedOut => "PHASE2_OPTED_OUT",
            Phase2BlockReason::HandoffActive => "PHASE2_HANDOFF_ACTIVE",
            Phase2BlockReason::ApprovalMissing => "PHASE2_APPROVAL_MISSING",
            Phase2BlockReason::ApprovalHashMismatch => "PHASE2_APPROVAL_HASH_MISMATCH",
            Phase2BlockReason::InvalidRecipient => "PHASE2_INVALID_RECIPIENT",
            Phase2BlockReason::ConversationHourlyLimitExceeded => {
                "PHASE2_CONVERSATION_HOURLY_LIMIT_EXCEEDED"
            }
            Phase2BlockReason::DailyLimitExceeded => "PHASE2_DAILY_LIMIT_EXCEEDED",
            Phase2BlockReason::InvalidClockSkew => "PHASE2_INVALID_CLOCK_SKEW",
            Phase2BlockReason::Outside24hWindow => "PHASE2_OUTSIDE_24H_WINDOW",
            Phase2BlockReason::TemplateOptInRequired => "PHASE2_TEMPLATE_OPT_IN_REQUIRED",
            Phase2BlockReason::TemplateNameMissing => "PHASE2_TEMPLATE_NAME_MISSING",
            Phase2BlockReason::TemplateParamsLimitExceeded => {
                "PHASE2_TEMPLATE_PARAMS_LIMIT_EXCEEDED"
            }
            Phase2BlockReason::EmptyMessageBody => "PHASE2_EMPTY_MESSAGE_BODY",
            Phase2BlockReason::MessageTooLong => "PHASE2_MESSAGE_TOO_LONG",
        }
    }
}

/// Pure input snapshot for evaluating Phase 2 guards without I/O, network, or credentials.
#[derive(Debug, Clone)]
pub struct Phase2GuardInput<'a> {
    pub config: &'a WhatsAppConfig,
    pub limits: Phase2Limits,
    pub recipient_wa_id: &'a str,
    pub opt_in_status: OptInStatus,
    pub human_handoff: bool,
    pub draft_approved: bool,
    pub approval_hash: Option<&'a str>,
    pub payload_kind: OutboxPayloadKind,
    pub body_text: &'a str,
    pub template_name: Option<&'a str>,
    pub template_params_count: usize,
    pub last_inbound_at: Option<DateTime<Utc>>,
    pub now: DateTime<Utc>,
    pub sent_in_conversation_last_hour: u32,
    pub sent_today_total: u32,
}

/// Structured, PII-free guard evaluation outcome.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Phase2GuardDecision {
    pub allowed: bool,
    pub block_reason: Option<Phase2BlockReason>,
}

impl Phase2GuardDecision {
    fn allow() -> Self {
        Self {
            allowed: true,
            block_reason: None,
        }
    }

    fn block(reason: Phase2BlockReason) -> Self {
        Self {
            allowed: false,
            block_reason: Some(reason),
        }
    }
}

fn is_valid_wa_id(raw: &str) -> bool {
    let trimmed = raw.trim();
    trimmed.len() >= MIN_WA_ID_DIGITS
        && trimmed.len() <= MAX_WA_ID_DIGITS
        && trimmed.bytes().all(|b| b.is_ascii_digit())
}

/// Evaluates all WhatsApp Phase 2 safety guards deterministically and fails closed on any violation.
pub fn evaluate_phase2_guard(input: &Phase2GuardInput<'_>) -> Phase2GuardDecision {
    // 1. Master composite gate (enabled && phase2_enabled && !mock_mode && live_send_enabled).
    if !input.config.phase2_gate_open() {
        return Phase2GuardDecision::block(Phase2BlockReason::Phase2FlagDisabled);
    }

    // 2. Limit configuration sanity check (fail closed instead of widening bounds).
    if !input.limits.is_valid() {
        return Phase2GuardDecision::block(Phase2BlockReason::InvalidLimits);
    }

    // 3. Unconditional opt-out stop and active human handoff guard.
    if input.opt_in_status == OptInStatus::OptedOut {
        return Phase2GuardDecision::block(Phase2BlockReason::OptedOut);
    }
    if input.human_handoff {
        return Phase2GuardDecision::block(Phase2BlockReason::HandoffActive);
    }

    // 4. Recipient format guard (ASCII digits only, bounded E.164-like length).
    if !is_valid_wa_id(input.recipient_wa_id) {
        return Phase2GuardDecision::block(Phase2BlockReason::InvalidRecipient);
    }

    // 5. Explicit human approval and constant-time approval hash lock.
    if !input.draft_approved {
        return Phase2GuardDecision::block(Phase2BlockReason::ApprovalMissing);
    }
    let Some(expected_hash) = input.approval_hash else {
        return Phase2GuardDecision::block(Phase2BlockReason::ApprovalHashMismatch);
    };
    if !verify_approval_hash(input.recipient_wa_id, input.body_text, expected_hash) {
        return Phase2GuardDecision::block(Phase2BlockReason::ApprovalHashMismatch);
    }

    // 6. Rate limits (per-conversation hourly and global daily caps).
    if input.sent_in_conversation_last_hour >= input.limits.max_per_conversation_per_hour {
        return Phase2GuardDecision::block(Phase2BlockReason::ConversationHourlyLimitExceeded);
    }
    if input.sent_today_total >= input.limits.max_per_day {
        return Phase2GuardDecision::block(Phase2BlockReason::DailyLimitExceeded);
    }

    // 7. 24-hour customer service window and payload-kind rules.
    match input.payload_kind {
        OutboxPayloadKind::Text => {
            let Some(last_inbound) = input.last_inbound_at else {
                return Phase2GuardDecision::block(Phase2BlockReason::Outside24hWindow);
            };
            let elapsed = input.now.signed_duration_since(last_inbound);
            if elapsed < Duration::zero() {
                return Phase2GuardDecision::block(Phase2BlockReason::InvalidClockSkew);
            }
            if elapsed.num_seconds() > CUSTOMER_SERVICE_WINDOW_SECS {
                return Phase2GuardDecision::block(Phase2BlockReason::Outside24hWindow);
            }
            if input.body_text.trim().is_empty() {
                return Phase2GuardDecision::block(Phase2BlockReason::EmptyMessageBody);
            }
            if input.body_text.chars().count() > input.limits.max_text_chars {
                return Phase2GuardDecision::block(Phase2BlockReason::MessageTooLong);
            }
        }
        OutboxPayloadKind::Template => {
            if input.opt_in_status != OptInStatus::OptedIn {
                return Phase2GuardDecision::block(Phase2BlockReason::TemplateOptInRequired);
            }
            let has_name = input
                .template_name
                .map(str::trim)
                .is_some_and(|s| !s.is_empty());
            if !has_name {
                return Phase2GuardDecision::block(Phase2BlockReason::TemplateNameMissing);
            }
            if input.template_params_count > input.limits.max_template_params {
                return Phase2GuardDecision::block(Phase2BlockReason::TemplateParamsLimitExceeded);
            }
        }
    }

    Phase2GuardDecision::allow()
}
