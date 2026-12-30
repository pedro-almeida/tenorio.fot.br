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

pub const AUTENTIQUE_EMAIL_SENDER: &str = "nao-responder@autentique.com.br";
pub const AUTENTIQUE_DOCUMENT_LINK_PREFIX: &str = "https://painel.autentique.com.br/documentos/";
const AUTENTIQUE_DOCUMENT_ID_LEN: usize = 48;

/// Extracts a document ID from an untrusted Autentique notification email link.
///
/// Extracting an ID never changes state and does not replace the `Signed` check
/// against the Autentique API enforced by [`evaluate_email_trigger`].
///
/// Precedence (fail-closed):
/// 1. `gate_enabled == false` -> `None` (even when sender, subject, and link are valid).
/// 2. `sender` must match [`AUTENTIQUE_EMAIL_SENDER`] byte-for-byte
///    (no trim, no case-folding, no display name).
/// 3. `subject_matches == false` -> `None` (subject matching is caller-supplied boolean).
/// 4. `candidate_link` must be strictly
///    `https://painel.autentique.com.br/documentos/<48 lowercase ASCII hex>` and nothing else.
pub fn extract_document_id_from_email_link<'a>(
    gate_enabled: bool,
    sender: &str,
    subject_matches: bool,
    candidate_link: &'a str,
) -> Option<&'a str> {
    if !gate_enabled {
        return None;
    }
    if sender.as_bytes() != AUTENTIQUE_EMAIL_SENDER.as_bytes() {
        return None;
    }
    if !subject_matches {
        return None;
    }
    let id = candidate_link.strip_prefix(AUTENTIQUE_DOCUMENT_LINK_PREFIX)?;
    if id.len() != AUTENTIQUE_DOCUMENT_ID_LEN {
        return None;
    }
    if !id
        .bytes()
        .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
    {
        return None;
    }
    Some(id)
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

    const SYNTHETIC_HEX_48: &str = "0123456789abcdef0123456789abcdef0123456789abcdef";

    fn valid_link() -> String {
        format!("{AUTENTIQUE_DOCUMENT_LINK_PREFIX}{SYNTHETIC_HEX_48}")
    }

    #[test]
    fn extractor_case1_valid_complete_returns_synthetic_id() {
        let link = valid_link();
        assert_eq!(
            extract_document_id_from_email_link(true, AUTENTIQUE_EMAIL_SENDER, true, &link),
            Some(SYNTHETIC_HEX_48)
        );
    }

    #[test]
    fn extractor_case2_gate_false_returns_none_even_when_valid() {
        let link = valid_link();
        assert_eq!(
            extract_document_id_from_email_link(false, AUTENTIQUE_EMAIL_SENDER, true, &link),
            None
        );
    }

    #[test]
    fn extractor_case3_non_exact_or_lookalike_sender_returns_none() {
        let link = valid_link();
        let bad_senders = [
            "Nao-Responder@autentique.com.br",
            " nao-responder@autentique.com.br",
            "nao-responder@autentique.com.br ",
            "Autentique <nao-responder@autentique.com.br>",
            "nao-responder@autentique.com.br.evil.example",
            "nao-responder@sub.autentique.com.br",
            "nao-responder@autentlque.com.br",
            "noreply@autentique.com.br",
            "",
        ];
        for sender in bad_senders {
            assert_eq!(
                extract_document_id_from_email_link(true, sender, true, &link),
                None,
                "sender {sender:?} must be rejected"
            );
        }
    }

    #[test]
    fn extractor_case4_subject_matches_false_returns_none() {
        let link = valid_link();
        assert_eq!(
            extract_document_id_from_email_link(true, AUTENTIQUE_EMAIL_SENDER, false, &link),
            None
        );
    }

    #[test]
    fn extractor_case5_host_lookalike_returns_none() {
        let bad_hosts = [
            format!("https://sub.painel.autentique.com.br/documentos/{SYNTHETIC_HEX_48}"),
            format!("https://evil-painel.autentique.com.br/documentos/{SYNTHETIC_HEX_48}"),
            format!("https://painel.autentique.com.br.evil.example/documentos/{SYNTHETIC_HEX_48}"),
            format!("https://painel-autentique.com.br/documentos/{SYNTHETIC_HEX_48}"),
            format!("https://api.autentique.com.br/documentos/{SYNTHETIC_HEX_48}"),
        ];
        for link in bad_hosts {
            assert_eq!(
                extract_document_id_from_email_link(true, AUTENTIQUE_EMAIL_SENDER, true, &link),
                None,
                "lookalike host {link:?} must be rejected"
            );
        }
    }

    #[test]
    fn extractor_case6_http_and_other_schemes_return_none() {
        let bad_schemes = [
            format!("http://painel.autentique.com.br/documentos/{SYNTHETIC_HEX_48}"),
            format!("HTTPS://painel.autentique.com.br/documentos/{SYNTHETIC_HEX_48}"),
            format!("ftp://painel.autentique.com.br/documentos/{SYNTHETIC_HEX_48}"),
            format!("painel.autentique.com.br/documentos/{SYNTHETIC_HEX_48}"),
        ];
        for link in bad_schemes {
            assert_eq!(
                extract_document_id_from_email_link(true, AUTENTIQUE_EMAIL_SENDER, true, &link),
                None,
                "scheme {link:?} must be rejected"
            );
        }
    }

    #[test]
    fn extractor_case7_query_string_returns_none() {
        let link = format!("{}?utm=1", valid_link());
        assert_eq!(
            extract_document_id_from_email_link(true, AUTENTIQUE_EMAIL_SENDER, true, &link),
            None
        );
    }

    #[test]
    fn extractor_case8_fragment_returns_none() {
        let link = format!("{}#assinar", valid_link());
        assert_eq!(
            extract_document_id_from_email_link(true, AUTENTIQUE_EMAIL_SENDER, true, &link),
            None
        );
    }

    #[test]
    fn extractor_case9_extra_slash_trailing_slash_or_segment_returns_none() {
        let bad_paths = [
            format!("https://painel.autentique.com.br//documentos/{SYNTHETIC_HEX_48}"),
            format!("https://painel.autentique.com.br/documentos//{SYNTHETIC_HEX_48}"),
            format!("{}/", valid_link()),
            format!("{}/assinado.pdf", valid_link()),
        ];
        for link in bad_paths {
            assert_eq!(
                extract_document_id_from_email_link(true, AUTENTIQUE_EMAIL_SENDER, true, &link),
                None,
                "path {link:?} must be rejected"
            );
        }
    }

    #[test]
    fn extractor_case10_wrong_length_or_uppercase_hex_returns_none() {
        let id_47 = &SYNTHETIC_HEX_48[..47];
        let id_49 = format!("{SYNTHETIC_HEX_48}0");
        let id_upper = SYNTHETIC_HEX_48.to_ascii_uppercase();
        let id_non_hex = format!("{}g", &SYNTHETIC_HEX_48[..47]);
        for bad_id in [
            id_47,
            id_49.as_str(),
            id_upper.as_str(),
            id_non_hex.as_str(),
        ] {
            let link = format!("{AUTENTIQUE_DOCUMENT_LINK_PREFIX}{bad_id}");
            assert_eq!(
                extract_document_id_from_email_link(true, AUTENTIQUE_EMAIL_SENDER, true, &link),
                None,
                "id {bad_id:?} must be rejected"
            );
        }
    }

    #[test]
    fn extractor_case11_ambiguous_links_return_none() {
        let base = valid_link();
        let ambiguous = [
            format!("https://user@painel.autentique.com.br/documentos/{SYNTHETIC_HEX_48}"),
            format!("https://painel.autentique.com.br:443/documentos/{SYNTHETIC_HEX_48}"),
            format!(
                "https://painel.autentique.com.br/documentos/%30{}",
                &SYNTHETIC_HEX_48[1..]
            ),
            format!("https://painel.autentique.com.br\\documentos\\{SYNTHETIC_HEX_48}"),
            format!(" {base}"),
            format!("{base} "),
            format!("{base}\n"),
            format!("{base} {base}"),
            format!("{base}{SYNTHETIC_HEX_48}"),
        ];
        for link in ambiguous {
            assert_eq!(
                extract_document_id_from_email_link(true, AUTENTIQUE_EMAIL_SENDER, true, &link),
                None,
                "ambiguous link {link:?} must be rejected"
            );
        }
    }
}
