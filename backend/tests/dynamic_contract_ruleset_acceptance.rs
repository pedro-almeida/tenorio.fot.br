/*
[PT-BR]: Testes de aceitação do gerador dinâmico de contrato (Ajustado 6 + Cláusula 11), regras de precificação, cupons, entregas e flags default-OFF.
[EN-GB]: Acceptance tests for the dynamic contract generator (Ajustado 6 + Clause 11), pricing ruleset, discount codes, delivery log/email, and default-OFF flags.
[AI-CTX]:
@llm-context: Integration test suite at backend/tests/dynamic_contract_ruleset_acceptance.rs covering items 1-11.
@llm-invariant: Zero real PII, zero secrets, zero live external calls, zero 30% deposit, zero Fortaleza venue, zero equivalent substitute photographer promise.
@llm-workflow: Executed via cargo test --test dynamic_contract_ruleset_acceptance and in CI.
*/

use std::sync::Arc;

use chrono::{DateTime, NaiveDate, TimeZone, Utc};
use uuid::Uuid;

use tenorio_zorya_backend::public_booking::contract_generator::{
    render_dynamic_contract_html, DynamicContractInput, CONTRACT_BASELINE_ID,
};
use tenorio_zorya_backend::public_booking::delivery_email::{
    DeliveryAuditLog, DeliveryEmailKind, DeliveryEmailService, DeliveryEmailStatus,
    MockDeliveryEmailAdapter,
};
use tenorio_zorya_backend::public_booking::models::{
    ImageUseConsent, PackageCode, PublicBookingConfig, ValidatedGuardian,
};
use tenorio_zorya_backend::public_booking::ruleset::{
    calculate_ancillary_expense_reimbursement, calculate_client_cancellation,
    calculate_photographer_cancellation, calculate_rescheduling, compute_booking_quote,
    compute_travel_fee, package_spec, resolve_dynamic_signers, AncillaryExpense, BookingQuoteInput,
    CancellationException, DiscountCodeRegistry, DiscountCodeRule, DiscountKind,
    PhotographedPerson, EXTRA_30_MIN_CENTS, EXTRA_30_MIN_PHOTOS, EXTRA_PERSON_CENTS,
    EXTRA_PERSON_PHOTOS, ON_SITE_DELAY_TOLERANCE_MINUTES, STANDALONE_EXTRA_PHOTO_CENTS,
    TRAVEL_ORIGIN,
};

fn fixed_now() -> DateTime<Utc> {
    Utc.with_ymd_and_hms(2026, 12, 23, 12, 0, 0).unwrap()
}

fn adult(
    name: &str,
    birth_year: i32,
    is_lead: bool,
    dropped_out: bool,
    consent: Option<ImageUseConsent>,
) -> PhotographedPerson {
    PhotographedPerson {
        full_name: name.to_string(),
        document_id: "00000000000".to_string(),
        email: Some("synthetic@example.invalid".to_string()),
        phone: Some("88900000000".to_string()),
        birth_date: NaiveDate::from_ymd_opt(birth_year, 5, 10).unwrap(),
        is_lead,
        dropped_out,
        image_use_consent: consent,
        guardian: None,
        guardian_image_use_consent: None,
    }
}

fn minor(
    name: &str,
    birth_date: NaiveDate,
    guardian_consent: Option<ImageUseConsent>,
) -> PhotographedPerson {
    PhotographedPerson {
        full_name: name.to_string(),
        document_id: "00000000001".to_string(),
        email: None,
        phone: None,
        birth_date,
        is_lead: false,
        dropped_out: false,
        image_use_consent: None,
        guardian: Some(ValidatedGuardian {
            name: "Responsavel Sintetico".to_string(),
            cpf: "00000000002".to_string(),
            email: Some("guardian@example.invalid".to_string()),
            phone: Some("88900000001".to_string()),
            relationship: "responsavel legal".to_string(),
        }),
        guardian_image_use_consent: guardian_consent,
    }
}

#[test]
fn t01_contract_contains_all_10_ajustado6_clauses_plus_clause11_and_forbids_legacy_terms() {
    let shoot_date = NaiveDate::from_ymd_opt(2027, 2, 15).unwrap();
    let people = vec![adult(
        "Cliente Sintetico",
        1995,
        true,
        false,
        Some(ImageUseConsent::Yes),
    )];
    let mut registry = DiscountCodeRegistry::new();
    let quote = compute_booking_quote(
        &BookingQuoteInput {
            package_code: PackageCode::Essencial,
            shoot_date,
            requested_duration_minutes: 60,
            distance_km: 12,
            people: people.clone(),
            is_group_shoot: false,
            is_future_contract: true,
            discount_codes: vec![],
        },
        &mut registry,
        fixed_now(),
    )
    .expect("quote should succeed");
    let signers = resolve_dynamic_signers(&people, shoot_date).expect("signers should resolve");
    let html = render_dynamic_contract_html(&DynamicContractInput {
        order_nsu: "SYNTH-001",
        service_kind: "Retrato profissional",
        shoot_location: "Juazeiro do Norte, CE",
        schedule_label: "2027-02-15 09:00",
        quote: &quote,
        signers: &signers,
        consent_timestamp_iso: Some("2026-12-23T12:00:00Z"),
    });

    assert!(html.contains(CONTRACT_BASELINE_ID));
    for clause_idx in 1..=11 {
        assert!(
            html.contains(&format!("Cláusula {clause_idx} —")),
            "missing Cláusula {clause_idx}"
        );
    }
    assert!(html.contains("Comarca de Juazeiro do Norte, CE"));
    assert!(html.contains("Sinal de Reserva (50%)"));
    assert!(html.contains("Google Drive e/ou Microsoft OneDrive"));
    assert!(html.contains("RAW/CR3"));
    assert!(html.contains("art. 7º, V"));
    assert!(html.contains("art. 7º, I"));
    assert!(html.contains("entre o CONTRATADO e o CONTRATANTE"));
    assert!(
        !html.contains("Fortaleza"),
        "venue must never mention Fortaleza"
    );
    assert!(
        !html.to_ascii_lowercase().contains("sinal de 30%")
            && !html.to_ascii_lowercase().contains("sinal de reserva (30%)"),
        "must never contain 30% deposit wording"
    );
    assert!(
        html.contains("não promete nem garante contratação de fotógrafo substituto equivalente")
    );
}

#[test]
fn t02_cancellation_tiers_deposit_cap_no_balance_and_symmetric_refunds() {
    let total = 44_990;
    let deposit = 22_495; // 50%

    let r30 = calculate_client_cancellation(total, deposit, 30, CancellationException::None, false);
    assert_eq!(r30.tier_bps, 0);
    assert_eq!(r30.penalty_cents, 0);
    assert_eq!(r30.refund_cents, deposit);
    assert_eq!(r30.remaining_balance_charged_cents, 0);
    assert_eq!(r30.refund_deadline_business_days, 10);

    let r15 = calculate_client_cancellation(total, deposit, 15, CancellationException::None, false);
    assert_eq!(r15.tier_bps, 1_500);
    assert_eq!(r15.penalty_cents, (total * 1_500) / 10_000);
    assert!(r15.penalty_cents <= deposit);
    assert_eq!(r15.remaining_balance_charged_cents, 0);
    assert_eq!(r15.refund_cents, deposit - r15.penalty_cents);

    let r3 = calculate_client_cancellation(total, deposit, 3, CancellationException::None, false);
    assert_eq!(r3.tier_bps, 3_000);
    assert_eq!(r3.penalty_cents, (total * 3_000) / 10_000);
    assert!(r3.penalty_cents <= deposit);
    assert_eq!(r3.remaining_balance_charged_cents, 0);
    assert_eq!(r3.refund_cents, deposit - r3.penalty_cents);
}

#[test]
fn t03_photographer_cancellation_reciprocity_without_substitute_promise() {
    let total = 59_990;
    let paid = 29_995;

    let p30 = calculate_photographer_cancellation(total, paid, 30, CancellationException::None);
    assert_eq!(p30.total_refund_cents, paid);
    assert!(!p30.equivalent_photographer_promised);

    let p15 = calculate_photographer_cancellation(total, paid, 15, CancellationException::None);
    let expected_penalty_15 = (total * 1_500) / 10_000;
    assert_eq!(p15.penalty_cents, expected_penalty_15);
    assert_eq!(p15.total_refund_cents, paid + expected_penalty_15);
    assert!(!p15.equivalent_photographer_promised);

    let p2 = calculate_photographer_cancellation(total, paid, 2, CancellationException::None);
    let expected_penalty_30 = (total * 3_000) / 10_000;
    assert_eq!(p2.penalty_cents, expected_penalty_30);
    assert_eq!(p2.total_refund_cents, paid + expected_penalty_30);
    assert_eq!(p2.refund_deadline_business_days, 10);
}

#[test]
fn t04_rescheduling_rules_and_new_date_recalculation() {
    let total = 30_000;
    let deposit = 15_000;
    let new_date = NaiveDate::from_ymd_opt(2027, 4, 20).unwrap();

    let free1 = calculate_rescheduling(total, deposit, 5, 0, new_date);
    assert!(free1.is_free);
    assert_eq!(free1.fee_cents, 0);
    assert_eq!(free1.credit_cents, deposit);
    assert_eq!(free1.credit_validity_months, 12);

    let third = calculate_rescheduling(total, deposit, 10, 2, new_date);
    assert!(!third.is_free);
    assert_eq!(third.fee_cents, 9_000);
    assert_eq!(third.extra_photos_returned, 9);

    let late = calculate_rescheduling(total, deposit, 2, 0, new_date);
    assert!(!late.is_free);
    assert_eq!(late.fee_cents, 9_000);
    assert_eq!(late.extra_photos_returned, 9);
    assert_eq!(
        late.client_remaining_plus_fee_cents,
        (total - deposit) + 9_000
    );

    // Subsequent cancellation measured against the new scheduled date.
    let days_before_new =
        (late.effective_shoot_date - NaiveDate::from_ymd_opt(2027, 3, 10).unwrap()).num_days();
    let cancel_after = calculate_client_cancellation(
        total,
        deposit,
        days_before_new,
        CancellationException::None,
        false,
    );
    assert_eq!(cancel_after.penalty_cents, 0);
}

#[test]
fn t05_exceptions_without_cid_and_ancillary_expense_cap() {
    let total = 44_990;
    let deposit = 22_495;

    for exc in [
        CancellationException::RainAtShootTime,
        CancellationException::Illness,
        CancellationException::Bereavement,
        CancellationException::ForceMajeure,
    ] {
        let credit_mode = calculate_client_cancellation(total, deposit, 1, exc, false);
        assert_eq!(credit_mode.penalty_cents, 0);
        assert!(!credit_mode.requires_simple_proof_without_cid);

        let cash_mode = calculate_client_cancellation(total, deposit, 1, exc, true);
        assert_eq!(cash_mode.penalty_cents, 0);
        assert!(cash_mode.requires_simple_proof_without_cid);
    }

    let expenses = vec![
        AncillaryExpense {
            description: "Locacao exclusiva".to_string(),
            amount_cents: 10_000,
            is_direct: true,
            is_documented: true,
            is_non_reusable: true,
            contracted_solely_for_shoot: true,
        },
        AncillaryExpense {
            description: "Equipamento reaproveitavel".to_string(),
            amount_cents: 50_000,
            is_direct: true,
            is_documented: true,
            is_non_reusable: false,
            contracted_solely_for_shoot: true,
        },
    ];
    assert_eq!(
        calculate_ancillary_expense_reimbursement(&expenses, 6_000),
        6_000
    );
    assert_eq!(
        calculate_ancillary_expense_reimbursement(&expenses, 15_000),
        10_000
    );
}

#[test]
fn t06_packages_addons_and_delay_tolerance() {
    let ess = package_spec(PackageCode::Essencial);
    assert_eq!(
        (
            ess.base_pix_cents,
            ess.base_card_cents,
            ess.base_photos,
            ess.photos_with_portfolio_bonus(),
            ess.included_people,
            ess.base_duration_minutes
        ),
        (29_990, 32_990, 20, 30, 1, 60)
    );

    let com = package_spec(PackageCode::Completo);
    assert_eq!(
        (
            com.base_pix_cents,
            com.base_card_cents,
            com.base_photos,
            com.photos_with_portfolio_bonus(),
            com.included_people,
            com.base_duration_minutes
        ),
        (44_990, 49_990, 35, 45, 1, 90)
    );

    let pre = package_spec(PackageCode::Premium);
    assert_eq!(
        (
            pre.base_pix_cents,
            pre.base_card_cents,
            pre.base_photos,
            pre.photos_with_portfolio_bonus(),
            pre.included_people,
            pre.base_duration_minutes
        ),
        (59_990, 65_990, 50, 60, 2, 120)
    );

    assert_eq!(STANDALONE_EXTRA_PHOTO_CENTS, 1_000);
    assert_eq!((EXTRA_PERSON_CENTS, EXTRA_PERSON_PHOTOS), (5_000, 5));
    assert_eq!((EXTRA_30_MIN_CENTS, EXTRA_30_MIN_PHOTOS), (5_000, 5));
    assert_eq!(ON_SITE_DELAY_TOLERANCE_MINUTES, 10);
}

#[test]
fn t07_children_group_dropout_and_travel_distance() {
    let shoot_date = NaiveDate::from_ymd_opt(2027, 2, 15).unwrap();
    let toddler_1y = minor(
        "Bebe 1 ano",
        NaiveDate::from_ymd_opt(2025, 10, 1).unwrap(),
        Some(ImageUseConsent::No),
    );
    let child_3y = minor(
        "Crianca 3 anos",
        NaiveDate::from_ymd_opt(2023, 10, 1).unwrap(),
        Some(ImageUseConsent::No),
    );
    let dropped_friend = adult(
        "Amigo Desistente",
        1996,
        false,
        true,
        Some(ImageUseConsent::No),
    );
    let lead = adult(
        "Lead Sintetico",
        1994,
        true,
        false,
        Some(ImageUseConsent::No),
    );

    let mut registry = DiscountCodeRegistry::new();
    let quote = compute_booking_quote(
        &BookingQuoteInput {
            package_code: PackageCode::Essencial,
            shoot_date,
            requested_duration_minutes: 90, // +30 min
            distance_km: 25,                // 10 km excess -> R$ 20,00
            people: vec![lead, toddler_1y, child_3y, dropped_friend],
            is_group_shoot: true,
            is_future_contract: true,
            discount_codes: vec![],
        },
        &mut registry,
        fixed_now(),
    )
    .expect("quote should succeed");

    assert_eq!(quote.free_children_count, 1);
    assert_eq!(quote.dropped_out_count, 1);
    assert_eq!(quote.active_billable_people, 2); // lead + 3yo child (toddler free, dropped excluded)
    assert_eq!(quote.extra_people_count, 1);
    assert_eq!(quote.extra_people_cents, 5_000);
    assert_eq!(quote.extra_30min_blocks, 1);
    assert_eq!(quote.extra_time_cents, 5_000);
    assert_eq!(quote.travel_fee.origin, TRAVEL_ORIGIN);
    assert_eq!(quote.travel_fee.excess_km, 10);
    assert_eq!(quote.travel_fee.fee_cents, 2_000);
    assert_eq!(quote.original_total_cents, 29_990 + 5_000 + 5_000 + 2_000);
    assert_eq!(quote.total_photos, 20 + 5 + 5); // NO bonus because consent is NO

    let within_radius = compute_travel_fee(15);
    assert_eq!(within_radius.excess_km, 0);
    assert_eq!(within_radius.fee_cents, 0);
}

#[test]
fn t08_dynamic_signers_require_unpreselected_consent_and_minor_guardian() {
    let shoot_date = NaiveDate::from_ymd_opt(2027, 2, 15).unwrap();
    assert!(resolve_dynamic_signers(
        &[adult("Adulto Sem Escolha", 1990, true, false, None)],
        shoot_date
    )
    .is_err());

    let minor_no_guardian = PhotographedPerson {
        full_name: "Menor Sem Resp".to_string(),
        document_id: "00000000009".to_string(),
        email: None,
        phone: None,
        birth_date: NaiveDate::from_ymd_opt(2015, 1, 1).unwrap(),
        is_lead: false,
        dropped_out: false,
        image_use_consent: None,
        guardian: None,
        guardian_image_use_consent: None,
    };
    assert!(resolve_dynamic_signers(
        &[
            adult("Lead", 1990, true, false, Some(ImageUseConsent::Yes)),
            minor_no_guardian
        ],
        shoot_date,
    )
    .is_err());

    let resolved = resolve_dynamic_signers(
        &[
            adult("Lead", 1990, true, false, Some(ImageUseConsent::Yes)),
            adult(
                "Outro Adulto",
                1992,
                false,
                false,
                Some(ImageUseConsent::No),
            ),
            minor(
                "Menor Com Resp",
                NaiveDate::from_ymd_opt(2015, 1, 1).unwrap(),
                Some(ImageUseConsent::No),
            ),
        ],
        shoot_date,
    )
    .expect("should resolve");
    assert_eq!(resolved.len(), 3);
    assert_eq!(resolved[0].image_use_consent, ImageUseConsent::Yes);
    assert_eq!(resolved[1].image_use_consent, ImageUseConsent::No);
    assert!(resolved[2].is_minor_subject);
}

#[test]
fn t09_discount_codes_lifecycle_stacking_and_payment_lock() {
    let now = fixed_now();
    let mut reg = DiscountCodeRegistry::new();
    reg.register_rule(DiscountCodeRule {
        code: "BLACKFRIDAY".to_string(),
        kind: DiscountKind::PercentageTotal { bps: 1_000 }, // 10%
        max_uses: 10,
        confirmed_uses: 0,
        valid_from: now - chrono::Duration::days(1),
        valid_until: now + chrono::Duration::days(10),
        allowed_packages: vec![],
        allow_stacking: false,
        active: true,
    });
    reg.register_rule(DiscountCodeRule {
        code: "EXPIRED".to_string(),
        kind: DiscountKind::FixedCents(5_000),
        max_uses: 5,
        confirmed_uses: 0,
        valid_from: now - chrono::Duration::days(30),
        valid_until: now - chrono::Duration::days(1),
        allowed_packages: vec![],
        allow_stacking: false,
        active: true,
    });
    reg.register_rule(DiscountCodeRule {
        code: "USED".to_string(),
        kind: DiscountKind::FixedCents(2_000),
        max_uses: 1,
        confirmed_uses: 1,
        valid_from: now - chrono::Duration::days(1),
        valid_until: now + chrono::Duration::days(10),
        allowed_packages: vec![],
        allow_stacking: false,
        active: true,
    });

    // Valid preview does NOT decrement confirmed_uses.
    let valid = reg.preview_codes(
        &["BLACKFRIDAY".into()],
        PackageCode::Essencial,
        30_000,
        29_990,
        now,
    );
    assert_eq!(valid.applied_cents, 3_000);
    assert!(!valid.blocking);
    assert_eq!(reg.rule("BLACKFRIDAY").unwrap().confirmed_uses, 0);

    // Invalid/expired/exhausted/stacking are non-blocking.
    assert!(
        !reg.preview_codes(
            &["NOPE".into()],
            PackageCode::Essencial,
            30_000,
            29_990,
            now
        )
        .blocking
    );
    assert_eq!(
        reg.preview_codes(
            &["EXPIRED".into()],
            PackageCode::Essencial,
            30_000,
            29_990,
            now
        )
        .applied_cents,
        0
    );
    assert_eq!(
        reg.preview_codes(
            &["USED".into()],
            PackageCode::Essencial,
            30_000,
            29_990,
            now
        )
        .applied_cents,
        0
    );
    assert_eq!(
        reg.preview_codes(
            &["BLACKFRIDAY".into(), "USED".into()],
            PackageCode::Essencial,
            30_000,
            29_990,
            now
        )
        .applied_cents,
        0
    );

    // Lock happens ONLY on confirmed payment.
    reg.lock_on_confirmed_payment("BLACKFRIDAY", Uuid::new_v4(), now)
        .expect("lock ok");
    assert_eq!(reg.rule("BLACKFRIDAY").unwrap().confirmed_uses, 1);
    assert!(reg
        .lock_on_confirmed_payment("USED", Uuid::new_v4(), now)
        .is_err());
    assert!(!reg.audit_log().is_empty());
}

#[test]
fn t10_portfolio_bonus_future_contracts_only() {
    let shoot_date = NaiveDate::from_ymd_opt(2027, 2, 15).unwrap();
    let mut reg = DiscountCodeRegistry::new();

    let future_yes = compute_booking_quote(
        &BookingQuoteInput {
            package_code: PackageCode::Completo,
            shoot_date,
            requested_duration_minutes: 90,
            distance_km: 5,
            people: vec![adult("Lead", 1995, true, false, Some(ImageUseConsent::Yes))],
            is_group_shoot: false,
            is_future_contract: true,
            discount_codes: vec![],
        },
        &mut reg,
        fixed_now(),
    )
    .unwrap();
    assert_eq!(future_yes.portfolio_bonus_photos, 10);
    assert_eq!(future_yes.total_photos, 45);
    assert!(future_yes
        .portfolio_bonus_note_ptbr
        .unwrap()
        .starts_with('*'));

    let future_no = compute_booking_quote(
        &BookingQuoteInput {
            package_code: PackageCode::Completo,
            shoot_date,
            requested_duration_minutes: 90,
            distance_km: 5,
            people: vec![adult("Lead", 1995, true, false, Some(ImageUseConsent::No))],
            is_group_shoot: false,
            is_future_contract: true,
            discount_codes: vec![],
        },
        &mut reg,
        fixed_now(),
    )
    .unwrap();
    assert_eq!(future_no.portfolio_bonus_photos, 0);
    assert_eq!(future_no.total_photos, 35);
    assert!(future_no.portfolio_bonus_note_ptbr.is_none());

    let past_yes = compute_booking_quote(
        &BookingQuoteInput {
            package_code: PackageCode::Completo,
            shoot_date,
            requested_duration_minutes: 90,
            distance_km: 5,
            people: vec![adult("Lead", 1995, true, false, Some(ImageUseConsent::Yes))],
            is_group_shoot: false,
            is_future_contract: false,
            discount_codes: vec![],
        },
        &mut reg,
        fixed_now(),
    )
    .unwrap();
    assert_eq!(past_yes.portfolio_bonus_photos, 0);
    assert_eq!(past_yes.total_photos, 35);
}

#[tokio::test]
async fn t11_delivery_log_dual_guarantee_mock_email_and_all_six_flags_off() {
    let cfg = PublicBookingConfig::default();
    assert!(!cfg.booking_public_enabled);
    assert!(!cfg.autentique_enabled);
    assert!(!cfg.infinitepay_enabled);
    assert!(!cfg.google_calendar_enabled);
    assert!(!cfg.expiration_sweep_enabled);
    assert!(!cfg.delivery_email_enabled);

    let booking_id = Uuid::new_v4();
    let mut log = DeliveryAuditLog::new();

    // Default-OFF service never confirms.
    let disabled_svc = DeliveryEmailService::disabled();
    let d_rec = disabled_svc
        .deliver_proofs(
            &mut log,
            booking_id,
            "SYNTH-OFF",
            "https://example.invalid/proofs",
        )
        .await;
    assert_eq!(d_rec.status, DeliveryEmailStatus::Disabled);
    assert!(log.proofs_sent_at.is_none());

    // Failure NEVER silently marks delivery confirmed.
    let mock = Arc::new(MockDeliveryEmailAdapter::new());
    mock.set_fail_next(Some("mock smtp outage".to_string()))
        .await;
    let svc = DeliveryEmailService::new(true, mock.clone());

    let fail_rec = svc
        .deliver_proofs(
            &mut log,
            booking_id,
            "SYNTH-1",
            "https://example.invalid/proofs",
        )
        .await;
    assert_eq!(fail_rec.status, DeliveryEmailStatus::Failed);
    assert!(fail_rec.confirmed_at.is_none());
    assert!(log.proofs_sent_at.is_none());

    // Both proofs and final photos trigger dual-guarantee email and append ISO-8601 timestamps.
    let ok_proofs = svc
        .deliver_proofs(
            &mut log,
            booking_id,
            "SYNTH-1",
            "https://example.invalid/proofs",
        )
        .await;
    assert_eq!(ok_proofs.status, DeliveryEmailStatus::Confirmed);
    assert_eq!(ok_proofs.kind, DeliveryEmailKind::Proofs);
    assert!(ok_proofs.provider_message_id.is_some());
    assert!(log.proofs_sent_at.is_some());

    log.record_selection_received(fixed_now())
        .expect("selection timestamp");
    assert!(
        log.record_selection_received(fixed_now()).is_err(),
        "append-only must reject overwrite"
    );

    let ok_final = svc
        .deliver_final_photos(
            &mut log,
            booking_id,
            "SYNTH-1",
            "https://example.invalid/final",
        )
        .await;
    assert_eq!(ok_final.status, DeliveryEmailStatus::Confirmed);
    assert_eq!(ok_final.kind, DeliveryEmailKind::FinalPhotos);
    assert!(log.final_delivery_sent_at.is_some());

    log.record_delivery_link_closed(fixed_now())
        .expect("closed timestamp");
    assert_eq!(log.entries.len(), 4);
    assert_eq!(mock.recorded_requests().await.len(), 3);
}
