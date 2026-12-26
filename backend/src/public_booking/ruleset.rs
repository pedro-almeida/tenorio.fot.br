/*
[PT-BR]: Regras dinâmicas de pacotes, adicionais, crianças, grupos, deslocamento, bônus de portfólio, cupons de desconto e Cláusula 11 (cancelamento, remarcação, reciprocidade e exceções).
[EN-GB]: Dynamic ruleset for packages, add-ons, children, groups, travel distance, portfolio bonus, discount codes, and Clause 11 (cancellation, rescheduling, reciprocity, and exceptions).
[AI-CTX]:
@llm-context: Pure integer-cent domain ruleset at backend/src/public_booking/ruleset.rs based on Pedro's closed decisions.
@llm-invariant: Storefront prices published with Pedro explicit approval on 2026-12-23; 50% deposit recalculated after valid discount; zero 30% deposit; zero Fortaleza venue; zero equivalent substitute photographer promise; all PII redacted in Debug.
@llm-workflow: Feeds pre-signature quotes and Ajustado 6 + Clause 11 contract rendering.
*/

use std::collections::HashMap;
use std::fmt;

use chrono::{DateTime, NaiveDate, Utc};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::error::ApiError;
use crate::public_booking::models::{
    calculate_age_years, ImageUseConsent, PackageCode, ValidatedGuardian,
};

pub const STANDALONE_EXTRA_PHOTO_CENTS: i64 = 1_000;
pub const EXTRA_PERSON_CENTS: i64 = 5_000;
pub const EXTRA_PERSON_PHOTOS: i32 = 5;
pub const EXTRA_30_MIN_CENTS: i64 = 5_000;
pub const EXTRA_30_MIN_PHOTOS: i32 = 5;
pub const ON_SITE_DELAY_TOLERANCE_MINUTES: i64 = 10;
pub const FREE_TRAVEL_RADIUS_KM: u32 = 15;
pub const EXCESS_KM_RATE_CENTS: i64 = 200;
pub const TRAVEL_ORIGIN: &str = "Hospital Regional do Cariri (Juazeiro do Norte, CE)";
pub const CONTRACT_VENUE: &str = "Comarca de Juazeiro do Norte, CE";
pub const CONTRACT_CITY_UF: &str = "Juazeiro do Norte, CE";
pub const PORTFOLIO_BONUS_PHOTOS: i32 = 10;
pub const PORTFOLIO_BONUS_NOTE_PTBR: &str =
    "* Inclui +10 fotos bônus de portfólio vinculadas à autorização expressa de uso de imagem (SIM). Contratos anteriores permanecem honrados conforme assinados.";
pub const MAX_FREE_RESCHEDULES: u8 = 2;
pub const FREE_RESCHEDULE_MIN_NOTICE_DAYS: i64 = 3;
pub const RESCHEDULE_CREDIT_VALIDITY_MONTHS: u32 = 12;
pub const LATE_RESCHEDULE_FEE_BPS: i32 = 3_000;
pub const SYMMETRIC_REFUND_BUSINESS_DAYS: u8 = 10;
pub const LINKTREE_MAINTENANCE_PRICE_BRL_CENTS: Option<i64> = None;

pub fn is_linktree_eligible(code: PackageCode) -> bool {
    matches!(code, PackageCode::Completo | PackageCode::Premium)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct PackageSpec {
    pub package_code: PackageCode,
    pub base_pix_cents: i64,
    pub base_card_cents: i64,
    pub base_photos: i32,
    pub portfolio_bonus_photos: i32,
    pub included_people: usize,
    pub base_duration_minutes: i64,
}

impl PackageSpec {
    pub fn photos_with_portfolio_bonus(&self) -> i32 {
        self.base_photos + self.portfolio_bonus_photos
    }
}

pub fn package_spec(code: PackageCode) -> PackageSpec {
    match code {
        PackageCode::Essencial => PackageSpec {
            package_code: code,
            base_pix_cents: 29_990,
            base_card_cents: 32_990,
            base_photos: 20,
            portfolio_bonus_photos: PORTFOLIO_BONUS_PHOTOS,
            included_people: 1,
            base_duration_minutes: 60,
        },
        PackageCode::Completo => PackageSpec {
            package_code: code,
            base_pix_cents: 44_990,
            base_card_cents: 49_990,
            base_photos: 35,
            portfolio_bonus_photos: PORTFOLIO_BONUS_PHOTOS,
            included_people: 1,
            base_duration_minutes: 90,
        },
        PackageCode::Premium => PackageSpec {
            package_code: code,
            base_pix_cents: 59_990,
            base_card_cents: 65_990,
            base_photos: 50,
            portfolio_bonus_photos: PORTFOLIO_BONUS_PHOTOS,
            included_people: 2,
            base_duration_minutes: 120,
        },
    }
}

/// Computes the 50% deposit in integer cents (half-up for odd cent totals).
pub fn compute_50_percent_deposit_cents(final_total_cents: i64) -> i64 {
    if final_total_cents <= 0 {
        return 0;
    }
    (final_total_cents + 1) / 2
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TravelFeeBreakdown {
    pub origin: String,
    pub distance_km: u32,
    pub free_radius_km: u32,
    pub excess_km: u32,
    pub fee_cents: i64,
}

pub fn compute_travel_fee(distance_km: u32) -> TravelFeeBreakdown {
    let excess_km = distance_km.saturating_sub(FREE_TRAVEL_RADIUS_KM);
    TravelFeeBreakdown {
        origin: TRAVEL_ORIGIN.to_string(),
        distance_km,
        free_radius_km: FREE_TRAVEL_RADIUS_KM,
        excess_km,
        fee_cents: i64::from(excess_km) * EXCESS_KM_RATE_CENTS,
    }
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PhotographedPerson {
    pub full_name: String,
    pub document_id: String,
    pub email: Option<String>,
    pub phone: Option<String>,
    pub birth_date: NaiveDate,
    pub is_lead: bool,
    pub dropped_out: bool,
    pub image_use_consent: Option<ImageUseConsent>,
    pub guardian: Option<ValidatedGuardian>,
    pub guardian_image_use_consent: Option<ImageUseConsent>,
}

impl fmt::Debug for PhotographedPerson {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PhotographedPerson")
            .field("full_name", &"[REDACTED]")
            .field("document_id", &"[REDACTED_DOC]")
            .field("email", &self.email.as_ref().map(|_| "[REDACTED_EMAIL]"))
            .field("phone", &self.phone.as_ref().map(|_| "[REDACTED_PHONE]"))
            .field("is_lead", &self.is_lead)
            .field("dropped_out", &self.dropped_out)
            .field("image_use_consent", &self.image_use_consent)
            .field("has_guardian", &self.guardian.is_some())
            .field(
                "guardian_image_use_consent",
                &self.guardian_image_use_consent,
            )
            .finish()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum DynamicSignerRole {
    LeadResponsible,
    PhotographedAdult,
    LegalGuardianForMinor,
}

#[derive(Clone, PartialEq, Eq)]
pub struct ResolvedContractSigner {
    pub role: DynamicSignerRole,
    pub signer_name: String,
    pub document_label: String,
    pub photographed_name: String,
    pub is_minor_subject: bool,
    pub image_use_consent: ImageUseConsent,
    pub relationship: Option<String>,
}

impl fmt::Debug for ResolvedContractSigner {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ResolvedContractSigner")
            .field("role", &self.role)
            .field("signer_name", &"[REDACTED]")
            .field("is_minor_subject", &self.is_minor_subject)
            .field("image_use_consent", &self.image_use_consent)
            .field("relationship", &self.relationship)
            .finish()
    }
}

/// Resolves contract signers and enforces:
/// - Lead responsible party is present and active.
/// - Every active adult chooses YES or NO independently with no pre-selection.
/// - Every active minor (< 18) is signed by a legal guardian who decides image consent.
pub fn resolve_dynamic_signers(
    people: &[PhotographedPerson],
    shoot_date: NaiveDate,
) -> Result<Vec<ResolvedContractSigner>, ApiError> {
    let active: Vec<&PhotographedPerson> = people.iter().filter(|p| !p.dropped_out).collect();
    if active.is_empty() {
        return Err(ApiError::BadRequest(
            "at least one active participant is required".to_string(),
        ));
    }
    if !active.iter().any(|p| p.is_lead) {
        return Err(ApiError::BadRequest(
            "an active lead responsible party is required".to_string(),
        ));
    }

    let mut signers = Vec::with_capacity(active.len());
    for person in active {
        let person_name = person.full_name.trim();
        if person_name.is_empty() {
            return Err(ApiError::BadRequest(
                "participant full_name must not be empty".to_string(),
            ));
        }
        let age = calculate_age_years(person.birth_date, shoot_date)?;
        if age < 18 {
            let guardian = person.guardian.as_ref().ok_or_else(|| {
                ApiError::BadRequest(
                    "legal guardian is required for photographed minors under 18".to_string(),
                )
            })?;
            let guardian_name = guardian.name.trim();
            if guardian_name.is_empty() {
                return Err(ApiError::BadRequest(
                    "legal guardian name must not be empty".to_string(),
                ));
            }
            let guardian_rel = guardian.relationship.trim();
            if guardian_rel.is_empty() {
                return Err(ApiError::BadRequest(
                    "legal guardian relationship must not be empty".to_string(),
                ));
            }
            let has_email = guardian
                .email
                .as_deref()
                .map(str::trim)
                .is_some_and(|e| !e.is_empty());
            let has_phone = guardian
                .phone
                .as_deref()
                .map(str::trim)
                .is_some_and(|p| !p.is_empty());
            if !has_email && !has_phone {
                return Err(ApiError::BadRequest(
                    "legal guardian must provide at least one contact (email or phone)".to_string(),
                ));
            }
            let minor_doc_digits: String = person
                .document_id
                .chars()
                .filter(|c| c.is_ascii_digit())
                .collect();
            let guardian_cpf_digits: String = guardian
                .cpf
                .chars()
                .filter(|c| c.is_ascii_digit())
                .collect();
            if !minor_doc_digits.is_empty() && minor_doc_digits == guardian_cpf_digits {
                return Err(ApiError::BadRequest(
                    "legal guardian CPF must belong to the guardian, not the minor".to_string(),
                ));
            }
            let consent = person.guardian_image_use_consent.ok_or_else(|| {
                ApiError::BadRequest(
                    "legal guardian must explicitly choose YES or NO for minor image consent"
                        .to_string(),
                )
            })?;
            signers.push(ResolvedContractSigner {
                role: DynamicSignerRole::LegalGuardianForMinor,
                signer_name: guardian_name.to_string(),
                document_label: "documento informado no cadastro".to_string(),
                photographed_name: person_name.to_string(),
                is_minor_subject: true,
                image_use_consent: consent,
                relationship: Some(guardian_rel.to_string()),
            });
        } else {
            let consent = person.image_use_consent.ok_or_else(|| {
                ApiError::BadRequest(
                    "each adult participant must explicitly choose YES or NO for image consent"
                        .to_string(),
                )
            })?;
            signers.push(ResolvedContractSigner {
                role: if person.is_lead {
                    DynamicSignerRole::LeadResponsible
                } else {
                    DynamicSignerRole::PhotographedAdult
                },
                signer_name: person_name.to_string(),
                document_label: "documento informado no cadastro".to_string(),
                photographed_name: person_name.to_string(),
                is_minor_subject: false,
                image_use_consent: consent,
                relationship: None,
            });
        }
    }
    Ok(signers)
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum DiscountKind {
    PercentageTotal { bps: i32 },
    PercentagePackageOnly { bps: i32 },
    FixedCents(i64),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DiscountCodeRule {
    pub code: String,
    pub kind: DiscountKind,
    pub max_uses: u32,
    pub confirmed_uses: u32,
    pub valid_from: DateTime<Utc>,
    pub valid_until: DateTime<Utc>,
    pub allowed_packages: Vec<PackageCode>,
    pub allow_stacking: bool,
    pub active: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DiscountAuditEntry {
    pub timestamp: DateTime<Utc>,
    pub code: String,
    pub booking_id: Option<Uuid>,
    pub action: String,
    pub reason: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DiscountPreview {
    pub applied_code: Option<String>,
    pub applied_cents: i64,
    pub message_ptbr: Option<String>,
    pub blocking: bool,
}

#[derive(Debug, Clone, Default)]
pub struct DiscountCodeRegistry {
    rules: HashMap<String, DiscountCodeRule>,
    audit_log: Vec<DiscountAuditEntry>,
}

impl DiscountCodeRegistry {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn register_rule(&mut self, mut rule: DiscountCodeRule) {
        rule.code = rule.code.trim().to_ascii_uppercase();
        self.rules.insert(rule.code.clone(), rule);
    }

    pub fn rule(&self, code: &str) -> Option<&DiscountCodeRule> {
        let key = code.trim().to_ascii_uppercase();
        self.rules.get(&key)
    }

    pub fn audit_log(&self) -> &[DiscountAuditEntry] {
        &self.audit_log
    }

    fn record_audit(
        &mut self,
        now: DateTime<Utc>,
        code: &str,
        booking_id: Option<Uuid>,
        action: &str,
        reason: &str,
    ) {
        self.audit_log.push(DiscountAuditEntry {
            timestamp: now,
            code: code.trim().to_ascii_uppercase(),
            booking_id,
            action: action.to_string(),
            reason: reason.to_string(),
        });
    }

    /// Previews discount codes without decrementing `confirmed_uses`.
    /// Invalid, expired, exhausted, or disallowed-stacking codes return a non-blocking pt-BR message.
    pub fn preview_codes(
        &mut self,
        codes: &[String],
        package: PackageCode,
        subtotal_cents: i64,
        package_cents: i64,
        now: DateTime<Utc>,
    ) -> DiscountPreview {
        let cleaned: Vec<String> = codes
            .iter()
            .map(|c| c.trim().to_ascii_uppercase())
            .filter(|c| !c.is_empty())
            .collect();
        if cleaned.is_empty() {
            return DiscountPreview {
                applied_code: None,
                applied_cents: 0,
                message_ptbr: None,
                blocking: false,
            };
        }

        if cleaned.len() > 1 {
            let all_allow_stacking = cleaned
                .iter()
                .all(|c| self.rules.get(c).is_some_and(|r| r.allow_stacking));
            if !all_allow_stacking {
                self.record_audit(
                    now,
                    &cleaned.join("+"),
                    None,
                    "stacking_rejected",
                    "multiple codes provided when stacking is not allowed",
                );
                return DiscountPreview {
                    applied_code: None,
                    applied_cents: 0,
                    message_ptbr: Some(
                        "Não é permitido acumular cupons nesta reserva. Você pode continuar sem desconto ou manter apenas um código.".to_string(),
                    ),
                    blocking: false,
                };
            }
        }

        let mut total_discount = 0i64;
        let mut applied_codes = Vec::new();
        for code in &cleaned {
            let Some(rule) = self.rules.get(code).cloned() else {
                self.record_audit(now, code, None, "preview_rejected", "code not found");
                return DiscountPreview {
                    applied_code: None,
                    applied_cents: 0,
                    message_ptbr: Some(
                        "Código promocional inválido. Você pode prosseguir com a reserva normalmente.".to_string(),
                    ),
                    blocking: false,
                };
            };
            if !rule.active || now < rule.valid_from || now > rule.valid_until {
                self.record_audit(
                    now,
                    code,
                    None,
                    "preview_rejected",
                    "code expired or inactive",
                );
                return DiscountPreview {
                    applied_code: None,
                    applied_cents: 0,
                    message_ptbr: Some(
                        "Código promocional expirado ou inativo. Você pode prosseguir com a reserva normalmente.".to_string(),
                    ),
                    blocking: false,
                };
            }
            if rule.confirmed_uses >= rule.max_uses {
                self.record_audit(
                    now,
                    code,
                    None,
                    "preview_rejected",
                    "code usage limit reached",
                );
                return DiscountPreview {
                    applied_code: None,
                    applied_cents: 0,
                    message_ptbr: Some(
                        "Limite de usos deste código promocional atingido. Você pode prosseguir com a reserva normalmente.".to_string(),
                    ),
                    blocking: false,
                };
            }
            if !rule.allowed_packages.is_empty() && !rule.allowed_packages.contains(&package) {
                self.record_audit(
                    now,
                    code,
                    None,
                    "preview_rejected",
                    "package outside code scope",
                );
                return DiscountPreview {
                    applied_code: None,
                    applied_cents: 0,
                    message_ptbr: Some(
                        "Este código não se aplica ao pacote escolhido. Você pode prosseguir normalmente.".to_string(),
                    ),
                    blocking: false,
                };
            }

            let discount_cents = match rule.kind {
                DiscountKind::PercentageTotal { bps } => {
                    (subtotal_cents * i64::from(bps.clamp(0, 10_000))) / 10_000
                }
                DiscountKind::PercentagePackageOnly { bps } => {
                    (package_cents * i64::from(bps.clamp(0, 10_000))) / 10_000
                }
                DiscountKind::FixedCents(amount) => amount.max(0),
            };
            total_discount += discount_cents;
            applied_codes.push(code.clone());
            self.record_audit(now, code, None, "preview_valid", "discount preview applied");
        }

        DiscountPreview {
            applied_code: Some(applied_codes.join("+")),
            applied_cents: total_discount.min(subtotal_cents),
            message_ptbr: None,
            blocking: false,
        }
    }

    /// Consumes a coupon slot ONLY upon confirmed payment (never merely on form submit).
    pub fn lock_on_confirmed_payment(
        &mut self,
        code: &str,
        booking_id: Uuid,
        now: DateTime<Utc>,
    ) -> Result<(), ApiError> {
        let key = code.trim().to_ascii_uppercase();
        let Some(rule) = self.rules.get_mut(&key) else {
            return Err(ApiError::BadRequest(format!(
                "discount code '{key}' not found"
            )));
        };
        if !rule.active || now < rule.valid_from || now > rule.valid_until {
            return Err(ApiError::Conflict(format!(
                "discount code '{key}' is inactive or expired"
            )));
        }
        if rule.confirmed_uses >= rule.max_uses {
            return Err(ApiError::Conflict(format!(
                "discount code '{key}' has already reached its usage limit"
            )));
        }
        rule.confirmed_uses += 1;
        self.record_audit(
            now,
            &key,
            Some(booking_id),
            "locked_on_payment",
            "coupon locked on confirmed payment",
        );
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BookingQuoteInput {
    pub package_code: PackageCode,
    pub shoot_date: NaiveDate,
    pub requested_duration_minutes: i64,
    pub distance_km: u32,
    pub people: Vec<PhotographedPerson>,
    pub is_group_shoot: bool,
    pub is_future_contract: bool,
    pub discount_codes: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BookingQuoteSummary {
    pub package_code: PackageCode,
    pub package_base_cents: i64,
    pub active_billable_people: usize,
    pub free_children_count: usize,
    pub dropped_out_count: usize,
    pub extra_people_count: usize,
    pub extra_people_cents: i64,
    pub extra_person_photos: i32,
    pub base_duration_minutes: i64,
    pub requested_duration_minutes: i64,
    pub extra_30min_blocks: i64,
    pub extra_time_cents: i64,
    pub extra_time_photos: i32,
    pub travel_fee: TravelFeeBreakdown,
    pub original_total_cents: i64,
    pub applied_discount_code: Option<String>,
    pub discount_cents: i64,
    pub discount_notice_ptbr: Option<String>,
    pub final_total_cents: i64,
    pub deposit_50_percent_cents: i64,
    pub remaining_balance_cents: i64,
    pub base_photos: i32,
    pub portfolio_bonus_photos: i32,
    pub total_photos: i32,
    pub portfolio_bonus_note_ptbr: Option<String>,
    pub is_group_shoot: bool,
}

pub fn compute_booking_quote(
    input: &BookingQuoteInput,
    discount_registry: &mut DiscountCodeRegistry,
    now: DateTime<Utc>,
) -> Result<BookingQuoteSummary, ApiError> {
    if input.requested_duration_minutes <= 0 {
        return Err(ApiError::BadRequest(
            "requested_duration_minutes must be strictly positive".to_string(),
        ));
    }
    let spec = package_spec(input.package_code);
    let signers = resolve_dynamic_signers(&input.people, input.shoot_date)?;

    let mut dropped_out_count = 0usize;
    let mut free_children_count = 0usize;
    let mut active_billable_people = 0usize;

    for person in &input.people {
        if person.dropped_out {
            dropped_out_count += 1;
            continue;
        }
        let age = calculate_age_years(person.birth_date, input.shoot_date)?;
        if age <= 2 {
            free_children_count += 1;
        } else {
            active_billable_people += 1;
        }
    }

    let extra_people_count = active_billable_people.saturating_sub(spec.included_people);
    let extra_people_cents = extra_people_count as i64 * EXTRA_PERSON_CENTS;
    let extra_person_photos = extra_people_count as i32 * EXTRA_PERSON_PHOTOS;

    let extra_minutes = (input.requested_duration_minutes - spec.base_duration_minutes).max(0);
    let extra_30min_blocks = if extra_minutes == 0 {
        0
    } else {
        (extra_minutes + 29) / 30
    };
    let extra_time_cents = extra_30min_blocks * EXTRA_30_MIN_CENTS;
    let extra_time_photos = extra_30min_blocks as i32 * EXTRA_30_MIN_PHOTOS;

    let travel_fee = compute_travel_fee(input.distance_km);

    let original_total_cents =
        spec.base_pix_cents + extra_people_cents + extra_time_cents + travel_fee.fee_cents;

    let discount_preview = discount_registry.preview_codes(
        &input.discount_codes,
        input.package_code,
        original_total_cents,
        spec.base_pix_cents,
        now,
    );
    let final_total_cents = (original_total_cents - discount_preview.applied_cents).max(0);
    let deposit_50_percent_cents = compute_50_percent_deposit_cents(final_total_cents);
    let remaining_balance_cents = final_total_cents - deposit_50_percent_cents;

    let portfolio_bonus_granted = input.is_future_contract
        && !signers.is_empty()
        && signers
            .iter()
            .all(|s| s.image_use_consent == ImageUseConsent::Yes);
    let portfolio_bonus_photos = if portfolio_bonus_granted {
        spec.portfolio_bonus_photos
    } else {
        0
    };
    let total_photos =
        spec.base_photos + extra_person_photos + extra_time_photos + portfolio_bonus_photos;
    let portfolio_bonus_note_ptbr =
        portfolio_bonus_granted.then(|| PORTFOLIO_BONUS_NOTE_PTBR.to_string());

    Ok(BookingQuoteSummary {
        package_code: input.package_code,
        package_base_cents: spec.base_pix_cents,
        active_billable_people,
        free_children_count,
        dropped_out_count,
        extra_people_count,
        extra_people_cents,
        extra_person_photos,
        base_duration_minutes: spec.base_duration_minutes,
        requested_duration_minutes: input.requested_duration_minutes,
        extra_30min_blocks,
        extra_time_cents,
        extra_time_photos,
        travel_fee,
        original_total_cents,
        applied_discount_code: discount_preview.applied_code,
        discount_cents: discount_preview.applied_cents,
        discount_notice_ptbr: discount_preview.message_ptbr,
        final_total_cents,
        deposit_50_percent_cents,
        remaining_balance_cents,
        base_photos: spec.base_photos,
        portfolio_bonus_photos,
        total_photos,
        portfolio_bonus_note_ptbr,
        is_group_shoot: input.is_group_shoot,
    })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum CancellationException {
    None,
    RainAtShootTime,
    Illness,
    Bereavement,
    ForceMajeure,
}

pub fn cancellation_tier_bps(days_before: i64) -> i32 {
    if days_before >= 30 {
        0
    } else if days_before >= 8 {
        1_500
    } else {
        3_000
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClientCancellationResult {
    pub tier_bps: i32,
    pub penalty_cents: i64,
    pub deposit_cap_cents: i64,
    pub remaining_balance_charged_cents: i64,
    pub refund_cents: i64,
    pub refund_deadline_business_days: u8,
    pub requires_simple_proof_without_cid: bool,
    pub basis_ptbr: String,
}

pub fn calculate_client_cancellation(
    final_total_cents: i64,
    deposit_paid_cents: i64,
    days_before: i64,
    exception: CancellationException,
    request_cash_refund: bool,
) -> ClientCancellationResult {
    if exception != CancellationException::None {
        return ClientCancellationResult {
            tier_bps: 0,
            penalty_cents: 0,
            deposit_cap_cents: deposit_paid_cents,
            remaining_balance_charged_cents: 0,
            refund_cents: deposit_paid_cents,
            refund_deadline_business_days: SYMMETRIC_REFUND_BUSINESS_DAYS,
            requires_simple_proof_without_cid: request_cash_refund,
            basis_ptbr: "Exceção sem multa (chuva no horário do ensaio, doença, luto ou força maior); comprovação simples sem CID exigida apenas para reembolso em dinheiro.".to_string(),
        };
    }

    let tier_bps = cancellation_tier_bps(days_before);
    let raw_penalty = (final_total_cents * i64::from(tier_bps)) / 10_000;
    let penalty_cents = raw_penalty.min(deposit_paid_cents);
    let refund_cents = deposit_paid_cents.saturating_sub(penalty_cents);

    ClientCancellationResult {
        tier_bps,
        penalty_cents,
        deposit_cap_cents: deposit_paid_cents,
        remaining_balance_charged_cents: 0,
        refund_cents,
        refund_deadline_business_days: SYMMETRIC_REFUND_BUSINESS_DAYS,
        requires_simple_proof_without_cid: false,
        basis_ptbr:
            "Perda de cliente e oportunidade decorrente do bloqueio exclusivo da data reservada."
                .to_string(),
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PhotographerCancellationResult {
    pub tier_bps: i32,
    pub penalty_cents: i64,
    pub amount_paid_refunded_cents: i64,
    pub total_refund_cents: i64,
    pub refund_deadline_business_days: u8,
    pub equivalent_photographer_promised: bool,
}

pub fn calculate_photographer_cancellation(
    final_total_cents: i64,
    amount_paid_cents: i64,
    days_before: i64,
    exception: CancellationException,
) -> PhotographerCancellationResult {
    let tier_bps = if exception != CancellationException::None {
        0
    } else {
        cancellation_tier_bps(days_before)
    };
    let penalty_cents = (final_total_cents * i64::from(tier_bps)) / 10_000;
    PhotographerCancellationResult {
        tier_bps,
        penalty_cents,
        amount_paid_refunded_cents: amount_paid_cents,
        total_refund_cents: amount_paid_cents + penalty_cents,
        refund_deadline_business_days: SYMMETRIC_REFUND_BUSINESS_DAYS,
        equivalent_photographer_promised: false,
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReschedulingResult {
    pub is_free: bool,
    pub fee_cents: i64,
    pub credit_cents: i64,
    pub credit_validity_months: u32,
    pub extra_photos_returned: i32,
    pub client_remaining_plus_fee_cents: i64,
    pub effective_shoot_date: NaiveDate,
}

pub fn calculate_rescheduling(
    final_total_cents: i64,
    deposit_paid_cents: i64,
    days_notice: i64,
    prior_reschedules_used: u8,
    new_date: NaiveDate,
) -> ReschedulingResult {
    if days_notice >= FREE_RESCHEDULE_MIN_NOTICE_DAYS
        && prior_reschedules_used < MAX_FREE_RESCHEDULES
    {
        return ReschedulingResult {
            is_free: true,
            fee_cents: 0,
            credit_cents: deposit_paid_cents,
            credit_validity_months: RESCHEDULE_CREDIT_VALIDITY_MONTHS,
            extra_photos_returned: 0,
            client_remaining_plus_fee_cents: final_total_cents.saturating_sub(deposit_paid_cents),
            effective_shoot_date: new_date,
        };
    }

    let fee_cents = (final_total_cents * i64::from(LATE_RESCHEDULE_FEE_BPS)) / 10_000;
    let extra_photos_returned = (fee_cents / STANDALONE_EXTRA_PHOTO_CENTS) as i32;
    let client_remaining_plus_fee_cents =
        final_total_cents.saturating_sub(deposit_paid_cents) + fee_cents;

    ReschedulingResult {
        is_free: false,
        fee_cents,
        credit_cents: deposit_paid_cents,
        credit_validity_months: RESCHEDULE_CREDIT_VALIDITY_MONTHS,
        extra_photos_returned,
        client_remaining_plus_fee_cents,
        effective_shoot_date: new_date,
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AncillaryExpense {
    pub description: String,
    pub amount_cents: i64,
    pub is_direct: bool,
    pub is_documented: bool,
    pub is_non_reusable: bool,
    pub contracted_solely_for_shoot: bool,
}

pub fn calculate_ancillary_expense_reimbursement(
    expenses: &[AncillaryExpense],
    tier_penalty_cents: i64,
) -> i64 {
    let eligible_sum: i64 = expenses
        .iter()
        .filter(|e| {
            e.is_direct
                && e.is_documented
                && e.is_non_reusable
                && e.contracted_solely_for_shoot
                && e.amount_cents > 0
        })
        .map(|e| e.amount_cents)
        .sum();
    eligible_sum.min(tier_penalty_cents.max(0))
}
