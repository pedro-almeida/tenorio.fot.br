/*
[PT-BR]: Núcleo puro e offline de decisão para gatilho por email da Autentique. Email é somente gatilho não confiável; email nunca muda estado; somente resultado Signed vindo da API pode autorizar mudança de estado.
[EN-GB]: Pure, offline decision core for Autentique email triggers. Email is strictly an untrusted trigger; email never changes state; only a Signed result from the API may authorize a state change.
[AI-CTX]:
@llm-context: Pure decision module at backend/src/public_booking/autentique_email_trigger.rs (no I/O, no env/config, no clock, no logging, no secrets/tokens, no state mutation).
@llm-invariant: Fails closed with gate_enabled=false evaluated first; untrusted sender, missing/blank document_id, and duplicate events never authorize API checks or state changes; allows_state_change() is true solely for MarkSigned.
@llm-security: Never accepts, stores, or inspects token values or raw email headers/DKIM.
*/

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ApiDocumentStatus {
    NotChecked,
    Signed,
    NotSigned,
    NotFound,
    AuthError,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EmailTriggerInput<'a> {
    pub gate_enabled: bool,
    pub sender_authenticated: bool,
    pub document_id: Option<&'a str>,
    pub duplicate: bool,
    pub api_status: ApiDocumentStatus,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NoChangeReason {
    UntrustedSender,
    MissingDocumentId,
    Duplicate,
    ApiNotSigned,
    ApiNotFound,
    ApiAuthError,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EmailTriggerDecision {
    Disabled,
    VerifyViaApi,
    MarkSigned,
    NoChange(NoChangeReason),
}

impl EmailTriggerDecision {
    pub fn allows_state_change(self) -> bool {
        matches!(self, Self::MarkSigned)
    }
}

/// Evaluates whether an untrusted Autentique email trigger authorizes an API check or state change.
///
/// Precedence (fail-closed):
/// 1. `gate_enabled == false` -> `Disabled` (even if all other inputs are valid and API is `Signed`).
/// 2. `!sender_authenticated` -> `NoChange(UntrustedSender)`.
/// 3. `document_id` missing, empty, or whitespace-only -> `NoChange(MissingDocumentId)`.
/// 4. `duplicate == true` -> `NoChange(Duplicate)`.
/// 5. `api_status`:
///    - `NotChecked` -> `VerifyViaApi` (never changes state).
///    - `Signed` -> `MarkSigned` (the only decision where `allows_state_change() == true`).
///    - `NotSigned` / `NotFound` / `AuthError` -> `NoChange(...)`.
pub fn evaluate_email_trigger(input: EmailTriggerInput<'_>) -> EmailTriggerDecision {
    if !input.gate_enabled {
        return EmailTriggerDecision::Disabled;
    }

    if !input.sender_authenticated {
        return EmailTriggerDecision::NoChange(NoChangeReason::UntrustedSender);
    }

    let has_document_id = input
        .document_id
        .map(str::trim)
        .is_some_and(|id| !id.is_empty());
    if !has_document_id {
        return EmailTriggerDecision::NoChange(NoChangeReason::MissingDocumentId);
    }

    if input.duplicate {
        return EmailTriggerDecision::NoChange(NoChangeReason::Duplicate);
    }

    match input.api_status {
        ApiDocumentStatus::NotChecked => EmailTriggerDecision::VerifyViaApi,
        ApiDocumentStatus::Signed => EmailTriggerDecision::MarkSigned,
        ApiDocumentStatus::NotSigned => {
            EmailTriggerDecision::NoChange(NoChangeReason::ApiNotSigned)
        }
        ApiDocumentStatus::NotFound => EmailTriggerDecision::NoChange(NoChangeReason::ApiNotFound),
        ApiDocumentStatus::AuthError => {
            EmailTriggerDecision::NoChange(NoChangeReason::ApiAuthError)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE_DOC_ID: &str = "doc_example_001";

    #[test]
    fn case1_gate_false_checked_first_even_when_api_signed() {
        let decision = evaluate_email_trigger(EmailTriggerInput {
            gate_enabled: false,
            sender_authenticated: true,
            document_id: Some(SAMPLE_DOC_ID),
            duplicate: false,
            api_status: ApiDocumentStatus::Signed,
        });
        assert_eq!(decision, EmailTriggerDecision::Disabled);
        assert!(!decision.allows_state_change());
    }

    #[test]
    fn case2_valid_email_without_api_check_requests_api_verification() {
        let decision = evaluate_email_trigger(EmailTriggerInput {
            gate_enabled: true,
            sender_authenticated: true,
            document_id: Some(SAMPLE_DOC_ID),
            duplicate: false,
            api_status: ApiDocumentStatus::NotChecked,
        });
        assert_eq!(decision, EmailTriggerDecision::VerifyViaApi);
        assert!(!decision.allows_state_change());
    }

    #[test]
    fn case3_api_signed_with_valid_inputs_allows_mark_signed() {
        let decision = evaluate_email_trigger(EmailTriggerInput {
            gate_enabled: true,
            sender_authenticated: true,
            document_id: Some(SAMPLE_DOC_ID),
            duplicate: false,
            api_status: ApiDocumentStatus::Signed,
        });
        assert_eq!(decision, EmailTriggerDecision::MarkSigned);
        assert!(decision.allows_state_change());
    }

    #[test]
    fn case4_duplicate_returns_no_change_duplicate() {
        let decision = evaluate_email_trigger(EmailTriggerInput {
            gate_enabled: true,
            sender_authenticated: true,
            document_id: Some(SAMPLE_DOC_ID),
            duplicate: true,
            api_status: ApiDocumentStatus::Signed,
        });
        assert_eq!(
            decision,
            EmailTriggerDecision::NoChange(NoChangeReason::Duplicate)
        );
        assert!(!decision.allows_state_change());
    }

    #[test]
    fn case5_untrusted_sender_returns_no_change_spoof_rejected() {
        let decision = evaluate_email_trigger(EmailTriggerInput {
            gate_enabled: true,
            sender_authenticated: false,
            document_id: Some(SAMPLE_DOC_ID),
            duplicate: false,
            api_status: ApiDocumentStatus::Signed,
        });
        assert_eq!(
            decision,
            EmailTriggerDecision::NoChange(NoChangeReason::UntrustedSender)
        );
        assert!(!decision.allows_state_change());
    }

    #[test]
    fn case6_missing_or_blank_document_id_returns_no_change() {
        for missing_id in [None, Some(""), Some("   \t\n  ")] {
            let decision = evaluate_email_trigger(EmailTriggerInput {
                gate_enabled: true,
                sender_authenticated: true,
                document_id: missing_id,
                duplicate: false,
                api_status: ApiDocumentStatus::Signed,
            });
            assert_eq!(
                decision,
                EmailTriggerDecision::NoChange(NoChangeReason::MissingDocumentId)
            );
            assert!(!decision.allows_state_change());
        }
    }

    #[test]
    fn case7_api_not_signed_returns_no_change() {
        let decision = evaluate_email_trigger(EmailTriggerInput {
            gate_enabled: true,
            sender_authenticated: true,
            document_id: Some(SAMPLE_DOC_ID),
            duplicate: false,
            api_status: ApiDocumentStatus::NotSigned,
        });
        assert_eq!(
            decision,
            EmailTriggerDecision::NoChange(NoChangeReason::ApiNotSigned)
        );
        assert!(!decision.allows_state_change());
    }

    #[test]
    fn case8_api_not_found_returns_no_change() {
        let decision = evaluate_email_trigger(EmailTriggerInput {
            gate_enabled: true,
            sender_authenticated: true,
            document_id: Some(SAMPLE_DOC_ID),
            duplicate: false,
            api_status: ApiDocumentStatus::NotFound,
        });
        assert_eq!(
            decision,
            EmailTriggerDecision::NoChange(NoChangeReason::ApiNotFound)
        );
        assert!(!decision.allows_state_change());
    }

    #[test]
    fn case9_api_auth_error_returns_no_change_fail_closed() {
        let decision = evaluate_email_trigger(EmailTriggerInput {
            gate_enabled: true,
            sender_authenticated: true,
            document_id: Some(SAMPLE_DOC_ID),
            duplicate: false,
            api_status: ApiDocumentStatus::AuthError,
        });
        assert_eq!(
            decision,
            EmailTriggerDecision::NoChange(NoChangeReason::ApiAuthError)
        );
        assert!(!decision.allows_state_change());
    }
}
