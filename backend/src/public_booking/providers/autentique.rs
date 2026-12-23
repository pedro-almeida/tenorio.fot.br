/*
[PT-BR]: Adaptador isolado Autentique v2 GraphQL (atrás de AUTENTIQUE_ENABLED) com suporte a sandbox, upload multipart e validação HMAC constante.
[EN-GB]: Isolated Autentique v2 GraphQL adapter (behind AUTENTIQUE_ENABLED) supporting sandbox mode, multipart document upload, and constant-time HMAC webhook verification.
[AI-CTX]:
@llm-context: Autentique provider adapter at backend/src/public_booking/providers/autentique.rs.
@llm-invariant: Fails closed when AUTENTIQUE_ENABLED=false or secrets are unset; never logs API keys, webhook secrets, CPFs, or raw bodies; isolates unverified live schema fields behind TODO(verify-doc).
@llm-security: Verifies webhook HMAC-SHA256 over raw bytes in constant time before JSON parsing.
*/

use std::time::Duration;

use async_trait::async_trait;
use serde_json::{json, Value};

use crate::catalog::models::format_cents_brl_ptbr;
use crate::public_booking::models::{ContractStatus, PublicBookingConfig};
use crate::public_booking::providers::{
    verify_hmac_sha256_constant_time, ContractCreationOutput, ContractCreationRequest,
    ParsedSignatureWebhook, ProviderError, SignatureProvider, SignerRole,
};

// TODO(verify-doc): Confirm exact Autentique v2 webhook HMAC HTTP header name
// (`x-autentique-signature` vs `x-hub-signature-256`) and whether live deliveries prefix `sha256=`.
pub const AUTENTIQUE_SIGNATURE_HEADERS: &[&str] = &[
    "x-autentique-signature",
    "x-hub-signature-256",
    "x-webhook-signature",
];

pub struct AutentiqueAdapter {
    enabled: bool,
    sandbox: bool,
    api_url: String,
    api_key: Option<String>,
    webhook_secret: Option<String>,
    client: reqwest::Client,
}

impl AutentiqueAdapter {
    pub fn from_config(cfg: &PublicBookingConfig) -> Result<Self, ProviderError> {
        let client = reqwest::Client::builder()
            .timeout(Duration::from_secs(15))
            .build()
            .map_err(|_| ProviderError::Upstream("failed to initialize HTTP client".to_string()))?;
        Ok(Self {
            enabled: cfg.autentique_enabled,
            sandbox: cfg.autentique_sandbox,
            api_url: cfg.autentique_api_url.clone(),
            api_key: cfg.autentique_api_key.clone(),
            webhook_secret: cfg.autentique_webhook_secret.clone(),
            client,
        })
    }
}

fn escape_html(raw: &str) -> String {
    raw.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&#39;")
}

/// Renders deterministic pt-BR contract HTML attachment carrying server-authoritative package prices,
/// separate explicit image-use authorization clause, and adult/guardian signer declarations.
pub fn render_contract_html(req: &ContractCreationRequest) -> String {
    let mut signers_html = String::new();
    for signer in &req.signers {
        let role_label = match signer.role {
            SignerRole::Client => {
                if req.is_minor {
                    "Fotografado(a) menor de 18 anos (assistido/representado)"
                } else {
                    "Contratante"
                }
            }
            SignerRole::LegalGuardian => "Responsável legal signatário(a) obrigatório(a)",
        };
        let rel = signer
            .relationship
            .as_deref()
            .map(|r| format!(" ({})", escape_html(r)))
            .unwrap_or_default();
        signers_html.push_str(&format!(
            "<li><strong>{role_label}{rel}:</strong> {} — CPF informado no cadastro</li>",
            escape_html(&signer.name),
        ));
    }

    format!(
        "<!DOCTYPE html><html lang=\"pt-BR\"><head><meta charset=\"utf-8\"><title>Contrato de Prestação de Serviços Fotográficos — {order_nsu}</title></head>\
<body>\
<h1>Contrato de Prestação de Serviços Fotográficos — Tenório Fotografias</h1>\
<p><strong>Referência da reserva:</strong> {order_nsu}</p>\
<p><strong>Serviço e cidade:</strong> {service} · {city}</p>\
<p><strong>Data/horário reservado (UTC):</strong> {start} até {end}</p>\
<p><strong>Pacote contratado:</strong> {pkg} ({photos} fotos tratadas em alta resolução)</p>\
<p><strong>Valor integral tabela Pix:</strong> {pix} | <strong>Valor integral tabela Cartão:</strong> {card}</p>\
<p><strong>Sinal de reserva (50% base cartão):</strong> {deposit} (a reserva só é confirmada após assinatura deste contrato e compensação verificada do sinal)</p>\
<p><strong>Foto extra tratada (opcional pós-ensaio):</strong> {extra} por foto adicional escolhida na seleção</p>\
<h2>Cláusula Separada de Uso de Imagem</h2>\
<p><strong>Autorização de uso de imagem selecionada expressamente:</strong> {consent} (registrada em {consent_at})</p>\
<h2>Partes e Signatários</h2>\
<ul>{signers}</ul>\
</body></html>",
        order_nsu = escape_html(&req.order_nsu),
        service = escape_html(&req.service_kind),
        city = escape_html(&req.slot_city),
        start = req.slot_start_at.to_rfc3339(),
        end = req.slot_end_at.to_rfc3339(),
        pkg = req.package_code.display_name_ptbr(),
        photos = req.treated_photos,
        pix = format_cents_brl_ptbr(req.catalog_pix_cents),
        card = format_cents_brl_ptbr(req.catalog_card_cents),
        deposit = format_cents_brl_ptbr(req.expected_deposit_cents),
        extra = format_cents_brl_ptbr(req.extra_photo_cents),
        consent = escape_html(req.image_use_consent.as_contract_ptbr()),
        consent_at = req.image_use_consent_at.to_rfc3339(),
        signers = signers_html,
    )
}

fn build_graphql_multipart_body(
    boundary: &str,
    operations_json: &str,
    map_json: &str,
    filename: &str,
    html_bytes: &[u8],
) -> Vec<u8> {
    let mut body = Vec::with_capacity(operations_json.len() + html_bytes.len() + 512);
    body.extend_from_slice(
        format!(
            "--{boundary}\r\nContent-Disposition: form-data; name=\"operations\"\r\nContent-Type: application/json\r\n\r\n{operations_json}\r\n\
--{boundary}\r\nContent-Disposition: form-data; name=\"map\"\r\nContent-Type: application/json\r\n\r\n{map_json}\r\n\
--{boundary}\r\nContent-Disposition: form-data; name=\"file\"; filename=\"{filename}\"\r\nContent-Type: text/html; charset=utf-8\r\n\r\n"
        )
        .as_bytes(),
    );
    body.extend_from_slice(html_bytes);
    body.extend_from_slice(format!("\r\n--{boundary}--\r\n").as_bytes());
    body
}

#[async_trait]
impl SignatureProvider for AutentiqueAdapter {
    fn provider_name(&self) -> &'static str {
        "autentique"
    }

    async fn create_contract(
        &self,
        req: ContractCreationRequest,
    ) -> Result<ContractCreationOutput, ProviderError> {
        if !self.enabled {
            return Err(ProviderError::Disabled(
                "AUTENTIQUE_ENABLED is false".to_string(),
            ));
        }
        let api_key = self.api_key.as_deref().ok_or_else(|| {
            ProviderError::Misconfigured("AUTENTIQUE_API_KEY is not configured".to_string())
        })?;

        // TODO(verify-doc): Confirm exact Autentique v2 `SignerInput` fields for CPF validation
        // (`configs.cpf` vs `cpf`) and phone-only/WhatsApp delivery (`delivery_method` + `phone`)
        // when attaching rendered HTML/PDF contract files via `createDocument`.
        let signers_payload: Vec<Value> = req
            .signers
            .iter()
            .filter(|signer| {
                // When minor, legal guardian is always a required signer; adult client signs directly.
                !req.is_minor || signer.role == SignerRole::LegalGuardian || signer.email.is_some()
            })
            .map(|signer| {
                let mut obj = serde_json::Map::new();
                obj.insert("name".to_string(), Value::String(signer.name.clone()));
                obj.insert("action".to_string(), Value::String("SIGN".to_string()));
                if let Some(ref email) = signer.email {
                    obj.insert("email".to_string(), Value::String(email.clone()));
                } else if let Some(ref phone) = signer.phone {
                    obj.insert("phone".to_string(), Value::String(format!("+55{phone}")));
                    obj.insert(
                        "delivery_method".to_string(),
                        Value::String("DELIVERY_METHOD_WHATSAPP".to_string()),
                    );
                }
                Value::Object(obj)
            })
            .collect();

        if signers_payload.is_empty() {
            return Err(ProviderError::Misconfigured(
                "at least one valid contract signer with contact channel is required".to_string(),
            ));
        }

        let query = "mutation CreateDocumentMutation($document: DocumentInput!, $signers: [SignerInput!]!, $file: Upload!, $sandbox: Boolean) { createDocument(sandbox: $sandbox, document: $document, signers: $signers, file: $file) { id name signatures { public_id name action { name } link { short_link } } } }";
        let operations = json!({
            "query": query,
            "variables": {
                "sandbox": self.sandbox,
                "document": {
                    "name": format!("Contrato Tenório Fotografias — {}", req.order_nsu),
                    "refusable": true
                },
                "signers": signers_payload,
                "file": Value::Null
            }
        });
        let map = json!({ "file": ["variables.file"] });
        let html_contract = render_contract_html(&req);
        let boundary = format!("----tenorio-autentique-{}", req.booking_id.simple());
        let multipart_body = build_graphql_multipart_body(
            &boundary,
            &operations.to_string(),
            &map.to_string(),
            &format!("contrato-{}.html", req.order_nsu),
            html_contract.as_bytes(),
        );

        let response = self
            .client
            .post(&self.api_url)
            .header("Authorization", format!("Bearer {api_key}"))
            .header(
                "Content-Type",
                format!("multipart/form-data; boundary={boundary}"),
            )
            .body(multipart_body)
            .send()
            .await
            .map_err(|_| {
                ProviderError::Upstream("Autentique GraphQL HTTP request failed".to_string())
            })?;

        let status = response.status();
        let payload: Value = response.json().await.map_err(|_| {
            ProviderError::Upstream(format!(
                "Autentique returned non-JSON response (HTTP {})",
                status.as_u16()
            ))
        })?;

        if !status.is_success() || payload.get("errors").is_some() {
            return Err(ProviderError::Upstream(format!(
                "Autentique GraphQL createDocument rejected (HTTP {})",
                status.as_u16()
            )));
        }

        let doc = payload
            .pointer("/data/createDocument")
            .ok_or_else(|| ProviderError::Upstream("missing data.createDocument".to_string()))?;
        let document_id = doc
            .get("id")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .ok_or_else(|| ProviderError::Upstream("missing createDocument.id".to_string()))?
            .to_string();

        // TODO(verify-doc): Confirm whether `signatures[].link.short_link` is populated directly
        // on `createDocument` for e-mail signers or requires a second `createLinkToSignature` mutation.
        let signature_url = doc
            .get("signatures")
            .and_then(Value::as_array)
            .and_then(|arr| {
                arr.iter().find_map(|sig| {
                    sig.pointer("/link/short_link")
                        .and_then(Value::as_str)
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                        .map(str::to_string)
                })
            });

        Ok(ContractCreationOutput {
            document_id,
            signature_url,
        })
    }

    fn verify_webhook_signature(
        &self,
        raw_body: &[u8],
        signature_header: Option<&str>,
    ) -> Result<(), ProviderError> {
        if !self.enabled {
            return Err(ProviderError::Disabled(
                "AUTENTIQUE_ENABLED is false".to_string(),
            ));
        }
        let secret = self.webhook_secret.as_deref().ok_or_else(|| {
            ProviderError::Misconfigured("AUTENTIQUE_WEBHOOK_SECRET is not configured".to_string())
        })?;
        if verify_hmac_sha256_constant_time(secret.as_bytes(), raw_body, signature_header) {
            Ok(())
        } else {
            Err(ProviderError::InvalidSignature)
        }
    }

    fn parse_webhook_event(
        &self,
        raw_body: &[u8],
    ) -> Result<ParsedSignatureWebhook, ProviderError> {
        parse_autentique_webhook_json(raw_body)
    }
}

/// Shared JSON parser for Autentique webhook events (used by both live adapter and mock tests).
pub fn parse_autentique_webhook_json(
    raw_body: &[u8],
) -> Result<ParsedSignatureWebhook, ProviderError> {
    let payload: Value = serde_json::from_slice(raw_body)
        .map_err(|_| ProviderError::MalformedWebhook("invalid JSON body".to_string()))?;

    // TODO(verify-doc): Confirm exact Autentique v2 webhook envelope JSON paths for
    // `event.id`, `event.type`, `document_id`, and multi-signer completion flag when
    // both minor/client and legal guardian sign the document.
    let event_id = payload
        .pointer("/id")
        .or_else(|| payload.pointer("/event/id"))
        .or_else(|| payload.pointer("/webhook_id"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);

    let document_id = payload
        .pointer("/document_id")
        .or_else(|| payload.pointer("/document/id"))
        .or_else(|| payload.pointer("/event/data/document_id"))
        .or_else(|| payload.pointer("/event/data/document/id"))
        .or_else(|| payload.pointer("/data/document/id"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| {
            ProviderError::MalformedWebhook("missing document_id in webhook payload".to_string())
        })?
        .to_string();

    let raw_event = payload
        .pointer("/event/type")
        .or_else(|| payload.pointer("/event"))
        .or_else(|| payload.pointer("/type"))
        .or_else(|| payload.pointer("/status"))
        .and_then(Value::as_str)
        .map(|s| s.trim().to_ascii_lowercase())
        .ok_or_else(|| {
            ProviderError::MalformedWebhook("missing event type in webhook payload".to_string())
        })?;

    let target_status = match raw_event.as_str() {
        "document.finished" | "document.signed" | "signature.accepted" | "signed" => {
            ContractStatus::Signed
        }
        "document.refused" | "signature.rejected" | "signature.refused" | "refused" => {
            ContractStatus::Refused
        }
        "document.expired" | "expired" => ContractStatus::Expired,
        _ => ContractStatus::Pending,
    };

    Ok(ParsedSignatureWebhook {
        event_id,
        document_id,
        event_kind: raw_event,
        target_status,
    })
}
