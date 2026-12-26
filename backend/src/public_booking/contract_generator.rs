/*
[PT-BR]: Gerador dinâmico de contrato baseado estritamente no modelo real Ajustado 6 (10 cláusulas) acrescido da Cláusula 11 (cancelamento, remarcação, reciprocidade e exceções).
[EN-GB]: Dynamic contract generator strictly based on the real Ajustado 6 baseline (10 clauses) plus Clause 11 (cancellation, rescheduling, reciprocity, and exceptions).
[AI-CTX]:
@llm-context: Renders deterministic pt-BR HTML contracts at backend/src/public_booking/contract_generator.rs.
@llm-invariant: Uses Juazeiro do Norte, CE venue; 50% deposit recalculated after valid discount; zero 30% deposit; zero Fortaleza reference; zero equivalent substitute photographer promise; independent unpreselected SIM/NÃO image consent per adult/guardian.
@llm-workflow: Called directly by AutentiqueAdapter::render_contract_html and acceptance tests.
*/

use crate::catalog::models::format_cents_brl_ptbr;
use crate::public_booking::models::ImageUseConsent;
use crate::public_booking::providers::{ContractCreationRequest, SignerRole};
use crate::public_booking::ruleset::{
    compute_travel_fee, package_spec, BookingQuoteSummary, DynamicSignerRole,
    ResolvedContractSigner, CONTRACT_CITY_UF, CONTRACT_VENUE, EXCESS_KM_RATE_CENTS,
    EXTRA_30_MIN_CENTS, EXTRA_30_MIN_PHOTOS, EXTRA_PERSON_CENTS, EXTRA_PERSON_PHOTOS,
    FREE_TRAVEL_RADIUS_KM, ON_SITE_DELAY_TOLERANCE_MINUTES, PORTFOLIO_BONUS_NOTE_PTBR,
    STANDALONE_EXTRA_PHOTO_CENTS, TRAVEL_ORIGIN,
};

pub const CONTRACT_BASELINE_ID: &str = "Contrato_Tenorio_Fotografias_Padrao_Normal_Ajustado6";
pub const CONTRATADO_NAME: &str = "Pedro Luís Tenório Rocha de Almeida (Tenório Fotografias)";
pub const CONTRATADO_CNPJ: &str = "52.601.052/0001-63";

fn escape_html(raw: &str) -> String {
    raw.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&#39;")
}

pub struct DynamicContractInput<'a> {
    pub order_nsu: &'a str,
    pub service_kind: &'a str,
    pub shoot_location: &'a str,
    pub schedule_label: &'a str,
    pub quote: &'a BookingQuoteSummary,
    pub signers: &'a [ResolvedContractSigner],
    pub consent_timestamp_iso: Option<&'a str>,
}

fn consent_checkbox_html(consent: ImageUseConsent) -> String {
    let sim_mark = if consent == ImageUseConsent::Yes {
        "[X]"
    } else {
        "[ ]"
    };
    let nao_mark = if consent == ImageUseConsent::No {
        "[X]"
    } else {
        "[ ]"
    };
    format!(
        "{sim_mark} SIM (autoriza uso em portfólio e divulgação) &nbsp;|&nbsp; {nao_mark} NÃO (apenas entrega privada)"
    )
}

fn render_signers_section(
    signers: &[ResolvedContractSigner],
    is_group_shoot: bool,
) -> (String, String) {
    let mut party_items = String::new();
    let mut sig_items = String::new();

    for signer in signers {
        let role_label = match signer.role {
            DynamicSignerRole::LeadResponsible => "Contratante responsável principal",
            DynamicSignerRole::PhotographedAdult => {
                if is_group_shoot {
                    "Participante adulto(a) fotografado(a) — bloco individual sem responsabilidade solidária"
                } else {
                    "Pessoa fotografada adulta"
                }
            }
            DynamicSignerRole::LegalGuardianForMinor => {
                "Responsável legal signatário(a) por menor de 18 anos"
            }
        };
        let rel = signer
            .relationship
            .as_deref()
            .map(|r| format!(" ({})", escape_html(r)))
            .unwrap_or_default();
        let subject_note = if signer.is_minor_subject {
            format!(
                " — representando o(a) menor fotografado(a) {}",
                escape_html(&signer.photographed_name)
            )
        } else {
            String::new()
        };

        party_items.push_str(&format!(
            "<li><strong>{role_label}{rel}:</strong> {} ({}){subject_note}</li>",
            escape_html(&signer.signer_name),
            escape_html(&signer.document_label),
        ));
        sig_items.push_str(&format!(
            "<li><strong>{role_label}:</strong> {} — Autorização de uso de imagem: {}</li>",
            escape_html(&signer.signer_name),
            consent_checkbox_html(signer.image_use_consent),
        ));
    }

    (party_items, sig_items)
}

fn render_clauses_body(
    input: &DynamicContractInput<'_>,
    party_items: &str,
    sig_items: &str,
    consent_note: &str,
) -> String {
    let order_nsu = input.order_nsu;
    let service_kind = input.service_kind;
    let shoot_location = input.shoot_location;
    let schedule_label = input.schedule_label;
    let quote = input.quote;
    let package_name = quote.package_code.display_name_ptbr();
    let bonus_html = quote
        .portfolio_bonus_note_ptbr
        .as_deref()
        .map(|n| format!(" <br><small>{}</small>", escape_html(n)))
        .unwrap_or_default();
    let discount_row = if quote.discount_cents > 0 {
        format!(
            "<tr><th>Desconto ({})</th><td>-{}</td></tr>",
            escape_html(quote.applied_discount_code.as_deref().unwrap_or("cupom")),
            format_cents_brl_ptbr(quote.discount_cents),
        )
    } else {
        "<tr><th>Desconto</th><td>Nenhum desconto aplicado</td></tr>".to_string()
    };
    let group_note = if quote.is_group_shoot {
        " Em ensaio em grupo (amigos), o valor base do pacote permanece fixo; caso um participante desista, os demais mantêm suas fotos e o adicional do desistente não é cobrado, sem responsabilidade solidária entre blocos individuais."
    } else {
        ""
    };

    format!(
        "<!DOCTYPE html><html lang=\"pt-BR\"><head><meta charset=\"utf-8\">\
<title>Contrato de Prestação de Serviços Fotográficos — {order_nsu}</title></head>\
<body>\
<h1>Contrato de Prestação de Serviços Fotográficos — Tenório Fotografias</h1>\
<p><small>Base documental: {baseline} + Cláusula 11 · Referência: {order_nsu}</small></p>\
<h2>Identificação das Partes</h2>\
<p><strong>CONTRATADO:</strong> {contratado_name}, CNPJ {cnpj}, com sede em {city_uf}.</p>\
<p><strong>CONTRATANTE(S) e Pessoas Fotografadas:</strong></p>\
<ul>{party_items}</ul>\
<h2>Quadro-Resumo do Ensaio</h2>\
<table>\
<tr><th>Serviço</th><td>{service}</td></tr>\
<tr><th>Pacote e Entrega</th><td>{package_name} — {total_photos} fotos tratadas em alta resolução{bonus_html}</td></tr>\
<tr><th>Data e Horário</th><td>{schedule} (duração contratada: {duration} min; tolerância de atraso: {delay} min para ambos os lados)</td></tr>\
<tr><th>Local do Ensaio</th><td>{location} — deslocamento a partir de {travel_origin}: {distance_km} km ({free_km} km grátis; excedente: {excess_km} km a {excess_rate}/km = {travel_fee})</td></tr>\
<tr><th>Valor Original</th><td>{original_total}</td></tr>\
{discount_row}\
<tr><th>Valor Final</th><td>{final_total}</td></tr>\
<tr><th>Sinal de Reserva (50%)</th><td>{deposit} (recalculado sobre o valor final após desconto válido)</td></tr>\
<tr><th>Saldo Restante</th><td>{balance} (nunca cobrado em caso de cancelamento)</td></tr>\
</table>\
<h2>Cláusula 1 — Do Objeto</h2>\
<p>O presente contrato tem por objeto a prestação de serviços fotográficos conforme definido no Quadro-Resumo.</p>\
<p><strong>§1º</strong> A entrega consiste em arquivos digitais no formato JPEG em alta resolução, disponibilizados via Google Drive e/ou Microsoft OneDrive.</p>\
<p><strong>§2º</strong> Os arquivos brutos (RAW/CR3) constituem material de trabalho exclusivo do CONTRATADO e não integram o objeto deste contrato.</p>\
<h2>Cláusula 2 — Das Responsabilidades</h2>\
<p>O CONTRATADO executará o trabalho com qualidade técnica utilizando câmeras, lentes e iluminação adequadas.{group_note}</p>\
<p><strong>§1º</strong> Solicitações de alteração de escopo ou logística exigem aviso prévio por escrito com pelo menos 7 dias úteis.</p>\
<p><strong>§2º</strong> O CONTRATADO não se responsabiliza por alterações solicitadas fora do prazo estabelecido no §1º.</p>\
<p><strong>§3º</strong> O CONTRATADO não se responsabiliza por eventos de caso fortuito, força maior da natureza ou conduta de terceiros.</p>\
<p><strong>§4º</strong> O CONTRATADO atua de forma individual e não promete nem garante contratação de fotógrafo substituto equivalente em caso de impedimento ou cancelamento.</p>\
<p><strong>§5º</strong> O CONTRATADO fica isento de responsabilidade caso proibições ou restrições de acesso do local impeçam a execução do ensaio.</p>\
<p><strong>§6º</strong> O CONTRATADO fica isento de responsabilidade por interferências de outros fotógrafos, convidados ou acompanhantes.</p>\
<p><strong>§7º</strong> Cabe ao CONTRATANTE escolher, informar corretamente e obter autorização prévia para utilização do local do ensaio. A tolerância de atraso no local é de {delay} minutos para ambas as partes.</p>\
<h2>Cláusula 3 — Do Valor e Pagamento</h2>\
<p>O valor total, o sinal de reserva de 50% (recalculado após eventual desconto válido), o saldo restante e o meio de pagamento constam no Quadro-Resumo. O saldo remanescente nunca é cobrado em caso de cancelamento.</p>\
<p><strong>§1º</strong> A entrega final das fotografias fica condicionada à quitação integral do valor contratado e dos adicionais aprovados.</p>\
<p><strong>§2º</strong> Fotos extras somente serão produzidas e cobradas mediante solicitação expressa e acordo prévio por escrito, no valor de {extra_photo} por foto adicional avulsa. Adicionais: pessoa extra (criança acima de 2 anos inclusive) {extra_person}/pessoa (+{extra_person_photos} fotos); criança até 2 anos é isenta; cada 30 minutos extras {extra_time} (+{extra_time_photos} fotos).</p>\
<h2>Cláusula 4 — Dos Prazos de Entrega, Seleção e Contagem</h2>\
<p><strong>§1º</strong> As provas para seleção serão enviadas em até 10 dias corridos contados da assinatura eletrônica deste contrato.</p>\
<p><strong>§2º</strong> O prazo para seleção das fotografias pelo CONTRATANTE é de 90 dias corridos a partir do recebimento das provas.</p>\
<p><strong>§3º</strong> Lembretes automáticos serão enviados nos dias 30, 60, 80, 85 e 90 apenas por cortesia, sem prorrogação do prazo. Decorridos 90 dias sem seleção, o CONTRATADO realizará curadoria técnica e entregará as fotos em até 15 dias corridos, descartando os arquivos brutos remanescentes.</p>\
<p><strong>§4º</strong> A entrega final ocorrerá em até 15 dias corridos após o recebimento da seleção. O link de download permanecerá ativo por 30 dias corridos.</p>\
<p><strong>§5º</strong> A contagem de prazos segue o art. 132 do Código Civil.</p>\
<h2>Cláusula 5 — Dos Direitos Autorais e Licença de Uso</h2>\
<p>Os direitos autorais sobre as fotografias pertencem exclusivamente ao CONTRATADO, nos termos da Lei nº 9.610/1998.</p>\
<p><strong>§1º</strong> Após a entrega, é concedida licença não exclusiva de uso pessoal, profissional ou institucional, vedada a revenda, transferência de autoria ou entrega de arquivos RAW/CR3.</p>\
<p><strong>§2º</strong> Recomenda-se atribuição de crédito ao CONTRATADO sempre que viável.</p>\
<p><strong>§3º</strong> Acompanhantes e terceiros não podem obstruir iluminação, enquadramento ou execução técnica do trabalho.</p>\
<h2>Cláusula 6 — Da Autorização de Uso de Imagem e Revogação</h2>\
<p><strong>§1º</strong> A autorização de uso de imagem exige escolha expressa e obrigatória entre SIM ou NÃO, sem pré-seleção.</p>\
<p><strong>§2º</strong> Quando marcada como SIM, a autorização abrange Instagram, Threads, Facebook, LinkedIn, Behance, TikTok, YouTube, X, Pinterest, portfólio, site, canais oficiais, materiais promocionais e anúncios pagos.</p>\
<p><strong>§3º</strong> A opção NÃO não impede a entrega das fotos nem altera o preço contratado.</p>\
<p><strong>§4º</strong> A revogação é sempre prospectiva, com remoção dos canais controlados pelo CONTRATADO em até 10 dias úteis, preservados usos lícitos anteriores e a licença de uso do CONTRATANTE.{consent_note}</p>\
<h2>Cláusula 7 — Da Proteção de Dados Pessoais (LGPD)</h2>\
<p><strong>§1º</strong> O tratamento de dados pessoais observa a Lei nº 13.709/2018 (LGPD), com base no art. 7º, V (execução de contrato) e no art. 7º, I (consentimento expresso quando aplicável).</p>\
<p><strong>§2º</strong> O compartilhamento é restrito à plataforma Autentique, Google Drive e/ou Microsoft OneDrive, ou ao cumprimento de dever legal.</p>\
<p><strong>§3º</strong> O titular pode exercer os direitos previstos no art. 18 da LGPD, observada a retenção limitada ao necessário para execução e comprovação contratual.</p>\
<h2>Cláusula 8 — Da Formalização Eletrônica e Entrega de Via</h2>\
<p>A formalização ocorre por assinatura eletrônica via plataforma Autentique entre o CONTRATADO e o CONTRATANTE, nos termos da MP nº 2.200-2/2001 e da Lei nº 14.063/2020, com trilha de auditoria e código hash de integridade.</p>\
<p><strong>§1º</strong> A via assinada e a respectiva trilha de auditoria ficam disponíveis na plataforma e por e-mail.</p>\
<h2>Cláusula 9 — Das Ferramentas Digitais e Inteligência Artificial</h2>\
<p>Fica autorizado o uso de ferramentas digitais, softwares de edição e recursos de inteligência artificial para organização, catalogação e aprimoramento técnico (luz, cor e nitidez), sem alterar a autoria fotográfica.</p>\
<h2>Cláusula 10 — Das Disposições Gerais e Foro</h2>\
<p>As partes obrigam-se a agir segundo a boa-fé objetiva. Qualquer alteração depende de aditivo escrito. Fica eleito o foro exclusivo da <strong>{venue}</strong> para dirimir eventuais controvérsias.</p>\
<h2>Cláusula 11 — Do Cancelamento, Remarcação, Reciprocidade e Exceções</h2>\
<p><strong>§1º Faixas de cancelamento:</strong> sobre o valor total do contrato, limitado ao teto do sinal de 50% e sem cobrança de saldo remanescente: 30 dias ou mais de antecedência, multa de 0% (devolução de 100% do sinal); de 8 a 29 dias, multa de 15%; de 0 a 7 dias, multa de 30%. Base da multa: perda de cliente e oportunidade decorrente do bloqueio exclusivo da data reservada.</p>\
<p><strong>§2º Reembolso simétrico:</strong> para ambos os lados, em até 10 dias úteis pelo mesmo meio de pagamento original. Em estorno parcial no cartão, o crédito segue o prazo da fatura da operadora; no Pix, a liquidação é imediata.</p>\
<p><strong>§3º Reciprocidade (cancelamento pelo CONTRATADO):</strong> devolução de 100% do valor pago acrescido da multa correspondente à mesma faixa (0%, 15% ou 30%), sem promessa de fotógrafo substituto equivalente.</p>\
<p><strong>§4º Remarcação (ambos os lados):</strong> até 2 remarcações gratuitas com aviso mínimo de 3 dias, convertendo o sinal em crédito válido por 12 meses. Remarcação tardia (menos de 3 dias, ambos os lados) enseja cobrança de 30% com entrega de valor equivalente em fotos extras (por exemplo, com sinal de 50% pago e 30% cobrado, o CONTRATANTE quita o saldo remanescente somado a 30% recebendo fotos extras equivalentes). Cancelamento posterior após remarcação é calculado pela nova data agendada.</p>\
<p><strong>§5º Exceções sem multa:</strong> chuva no horário do ensaio, doença, luto ou força maior geram multa de 0%, exigindo comprovação simples sem CID apenas quando solicitado reembolso em dinheiro em vez de crédito.</p>\
<p><strong>§6º Teto bilateral de despesas acessórias:</strong> somente despesas diretas, documentadas, não reaproveitáveis e contratadas exclusivamente para este ensaio podem ser ressarcidas, limitadas ao teto da multa da faixa aplicável.</p>\
<h2>Assinaturas</h2>\
<p>{city_uf}</p>\
<ul>\
<li><strong>CONTRATADO:</strong> {contratado_name} — CNPJ {cnpj}</li>\
{sig_items}\
</ul>\
</body></html>",
        order_nsu = escape_html(order_nsu),
        baseline = CONTRACT_BASELINE_ID,
        contratado_name = CONTRATADO_NAME,
        cnpj = CONTRATADO_CNPJ,
        city_uf = CONTRACT_CITY_UF,
        party_items = party_items,
        service = escape_html(service_kind),
        package_name = package_name,
        total_photos = quote.total_photos,
        bonus_html = bonus_html,
        schedule = escape_html(schedule_label),
        duration = quote.requested_duration_minutes,
        delay = ON_SITE_DELAY_TOLERANCE_MINUTES,
        location = escape_html(shoot_location),
        travel_origin = TRAVEL_ORIGIN,
        distance_km = quote.travel_fee.distance_km,
        free_km = FREE_TRAVEL_RADIUS_KM,
        excess_km = quote.travel_fee.excess_km,
        excess_rate = format_cents_brl_ptbr(EXCESS_KM_RATE_CENTS),
        travel_fee = format_cents_brl_ptbr(quote.travel_fee.fee_cents),
        original_total = format_cents_brl_ptbr(quote.original_total_cents),
        discount_row = discount_row,
        final_total = format_cents_brl_ptbr(quote.final_total_cents),
        deposit = format_cents_brl_ptbr(quote.deposit_50_percent_cents),
        balance = format_cents_brl_ptbr(quote.remaining_balance_cents),
        extra_photo = format_cents_brl_ptbr(STANDALONE_EXTRA_PHOTO_CENTS),
        extra_person = format_cents_brl_ptbr(EXTRA_PERSON_CENTS),
        extra_person_photos = EXTRA_PERSON_PHOTOS,
        extra_time = format_cents_brl_ptbr(EXTRA_30_MIN_CENTS),
        extra_time_photos = EXTRA_30_MIN_PHOTOS,
        consent_note = consent_note,
        venue = CONTRACT_VENUE,
        sig_items = sig_items,
    )
}

pub fn render_dynamic_contract_html(input: &DynamicContractInput<'_>) -> String {
    let (party_items, sig_items) =
        render_signers_section(input.signers, input.quote.is_group_shoot);
    let consent_note = input
        .consent_timestamp_iso
        .map(|ts| format!(" Registro do consentimento: {}.", escape_html(ts)))
        .unwrap_or_default();

    render_clauses_body(input, &party_items, &sig_items, &consent_note)
}

/// Bridges the existing `AutentiqueAdapter` request into the real Ajustado 6 + Clause 11 contract HTML.
pub fn render_contract_from_autentique_request(req: &ContractCreationRequest) -> String {
    let spec = package_spec(req.package_code);
    let portfolio_bonus_photos = (req.treated_photos - spec.base_photos).max(0);
    let portfolio_bonus_note_ptbr =
        (portfolio_bonus_photos > 0).then(|| PORTFOLIO_BONUS_NOTE_PTBR.to_string());
    let quote = BookingQuoteSummary {
        package_code: req.package_code,
        package_base_cents: req.catalog_card_cents,
        active_billable_people: spec.included_people,
        free_children_count: 0,
        dropped_out_count: 0,
        extra_people_count: 0,
        extra_people_cents: 0,
        extra_person_photos: 0,
        base_duration_minutes: spec.base_duration_minutes,
        requested_duration_minutes: spec.base_duration_minutes,
        extra_30min_blocks: 0,
        extra_time_cents: 0,
        extra_time_photos: 0,
        travel_fee: compute_travel_fee(0),
        original_total_cents: req.catalog_card_cents,
        applied_discount_code: None,
        discount_cents: 0,
        discount_notice_ptbr: None,
        final_total_cents: req.catalog_card_cents,
        deposit_50_percent_cents: req.expected_deposit_cents,
        remaining_balance_cents: req
            .catalog_card_cents
            .saturating_sub(req.expected_deposit_cents),
        base_photos: spec.base_photos,
        portfolio_bonus_photos,
        total_photos: req.treated_photos,
        portfolio_bonus_note_ptbr,
        is_group_shoot: false,
    };

    let signers: Vec<ResolvedContractSigner> = if req.is_minor {
        let minor_name = req
            .signers
            .iter()
            .find(|s| s.role == SignerRole::Client)
            .map(|s| s.name.clone())
            .unwrap_or_else(|| "menor informado no cadastro".to_string());
        let guardians: Vec<ResolvedContractSigner> = req
            .signers
            .iter()
            .filter(|s| s.role == SignerRole::LegalGuardian)
            .map(|g| ResolvedContractSigner {
                role: DynamicSignerRole::LegalGuardianForMinor,
                signer_name: g.name.clone(),
                document_label: "documento informado no cadastro".to_string(),
                photographed_name: minor_name.clone(),
                is_minor_subject: true,
                image_use_consent: req.image_use_consent,
                relationship: g.relationship.clone(),
            })
            .collect();
        if guardians.is_empty() {
            vec![ResolvedContractSigner {
                role: DynamicSignerRole::LegalGuardianForMinor,
                signer_name: "responsável legal pendente".to_string(),
                document_label: "documento informado no cadastro".to_string(),
                photographed_name: minor_name,
                is_minor_subject: true,
                image_use_consent: req.image_use_consent,
                relationship: None,
            }]
        } else {
            guardians
        }
    } else {
        req.signers
            .iter()
            .map(|s| ResolvedContractSigner {
                role: match s.role {
                    SignerRole::LegalGuardian => DynamicSignerRole::LegalGuardianForMinor,
                    SignerRole::Client => DynamicSignerRole::LeadResponsible,
                },
                signer_name: s.name.clone(),
                document_label: "documento informado no cadastro".to_string(),
                photographed_name: s.name.clone(),
                is_minor_subject: false,
                image_use_consent: req.image_use_consent,
                relationship: s.relationship.clone(),
            })
            .collect()
    };

    let schedule_label = format!(
        "{} até {}",
        req.slot_start_at.to_rfc3339(),
        req.slot_end_at.to_rfc3339()
    );
    let consent_ts = req.image_use_consent_at.to_rfc3339();
    render_dynamic_contract_html(&DynamicContractInput {
        order_nsu: &req.order_nsu,
        service_kind: &req.service_kind,
        shoot_location: &req.slot_city,
        schedule_label: &schedule_label,
        quote: &quote,
        signers: &signers,
        consent_timestamp_iso: Some(&consent_ts),
    })
}
