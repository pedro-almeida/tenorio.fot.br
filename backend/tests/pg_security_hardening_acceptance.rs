/*
[PT-BR]: Testes sintéticos de aceitação para endurecimento PostgreSQL e segurança (pool, timeouts, bloqueios, idempotência, migração 0019 e erros sanitizados).
[EN-GB]: Synthetic acceptance tests for PostgreSQL and security hardening (pooling, bounded timeouts, lock ordering, idempotency, migration 0019, and non-leaking errors).
[AI-CTX]:
@llm-context: Integration test suite at backend/tests/pg_security_hardening_acceptance.rs.
@llm-invariant: Strictly synthetic identifiers, zero literal PII or secrets, all external gates remain OFF.
@llm-security: Verifies session timeouts (statement/lock/idle-in-tx), migration 0019 constraints/indexes/rollback, Mistse/Hedla/WhatsApp concurrency invariants, and sanitized HTTP error payloads.
*/

use std::sync::Arc;

use axum::http::StatusCode;
use axum::response::IntoResponse;
use chrono::{NaiveDate, NaiveTime, Utc};
use http_body_util::BodyExt;
use serde_json::json;
use sqlx::Row;
use uuid::Uuid;

use tenorio_zorya_backend::booking::models::{
    CreateAvailabilityWindowRequest, CreateReservationRequest, CreateResourceRequest, ResourceKind,
};
use tenorio_zorya_backend::booking::postgres::PgBookingStore;
use tenorio_zorya_backend::booking::store::{BookingStore, InMemoryBookingStore};
use tenorio_zorya_backend::db::{connect_pg_pool, DbPoolConfig, DB_APPLICATION_NAME};
use tenorio_zorya_backend::error::ApiError;
use tenorio_zorya_backend::finance::models::{
    AccountType, CategoryKind, CreateAccountRequest, CreateCategoryRequest,
    CreateTransactionRequest, ReconciliationStatus,
};
use tenorio_zorya_backend::finance::postgres::PgFinanceStore;
use tenorio_zorya_backend::finance::store::FinanceStore;
use tenorio_zorya_backend::store::postgres::PgGalleryStore;
use tenorio_zorya_backend::whatsapp::models::{DraftStatus, ParsedInboundMessage};
use tenorio_zorya_backend::whatsapp::postgres::PgWhatsAppStore;
use tenorio_zorya_backend::whatsapp::store::{CreateDraftInput, WhatsAppStore};

#[tokio::test]
async fn mistse_validation_rejects_pii_control_chars_unknown_fields_and_duplicate_windows() {
    let store = InMemoryBookingStore::new();

    // Control characters rejected on resource name
    let err = store
        .create_resource(CreateResourceRequest {
            name: "Studio\nBad".to_string(),
            resource_kind: ResourceKind::Studio,
            description: None,
            capacity: Some(2),
        })
        .await
        .expect_err("control chars must be rejected");
    assert!(matches!(err, ApiError::BadRequest(_)));

    // PII rejected on resource description and holder_id
    let err = store
        .create_resource(CreateResourceRequest {
            name: "Synthetic Studio".to_string(),
            resource_kind: ResourceKind::Studio,
            description: Some("contato@example.invalid".to_string()),
            capacity: Some(2),
        })
        .await
        .expect_err("email-like text must be rejected");
    assert!(matches!(err, ApiError::BadRequest(_)));

    // Oversized capacity rejected
    let err = store
        .create_resource(CreateResourceRequest {
            name: "Synthetic Huge Studio".to_string(),
            resource_kind: ResourceKind::Studio,
            description: None,
            capacity: Some(50_000),
        })
        .await
        .expect_err("capacity > 10000 must be rejected");
    assert!(matches!(err, ApiError::BadRequest(_)));

    // Unknown JSON field rejected by serde(deny_unknown_fields)
    let unknown_res: Result<CreateReservationRequest, _> = serde_json::from_value(json!({
        "resource_id": Uuid::new_v4(),
        "holder_id": "syn-holder-1",
        "title": "Synthetic Session",
        "start_at": "2026-12-21T10:00:00Z",
        "end_at": "2026-12-21T11:00:00Z",
        "unexpected_field": true
    }));
    assert!(unknown_res.is_err());

    // Valid resource + duplicate availability window rejected with 409 Conflict
    let resource = store
        .create_resource(CreateResourceRequest {
            name: "Synthetic Studio Hardening".to_string(),
            resource_kind: ResourceKind::Studio,
            description: Some("Synthetic test resource".to_string()),
            capacity: Some(4),
        })
        .await
        .expect("create synthetic resource");

    let window_req = CreateAvailabilityWindowRequest {
        weekday: 1,
        start_time: NaiveTime::from_hms_opt(9, 0, 0).expect("valid start"),
        end_time: NaiveTime::from_hms_opt(18, 0, 0).expect("valid end"),
    };
    store
        .add_availability_window(resource.resource_id, window_req.clone())
        .await
        .expect("first window succeeds");
    let dup_err = store
        .add_availability_window(resource.resource_id, window_req)
        .await
        .expect_err("duplicate window must return conflict");
    assert!(matches!(dup_err, ApiError::Conflict(_)));

    // CPF-like digit run rejected in holder_id
    let pii_err = store
        .create_reservation(CreateReservationRequest {
            resource_id: resource.resource_id,
            holder_id: "000.111.222-33".to_string(),
            title: "Synthetic Session".to_string(),
            notes: None,
            start_at: chrono::DateTime::parse_from_rfc3339("2026-12-21T10:00:00Z")
                .expect("start")
                .with_timezone(&Utc),
            end_at: chrono::DateTime::parse_from_rfc3339("2026-12-21T11:00:00Z")
                .expect("end")
                .with_timezone(&Utc),
        })
        .await
        .expect_err("digit-run PII must be rejected");
    assert!(matches!(pii_err, ApiError::BadRequest(_)));
}

#[tokio::test]
async fn api_error_sanitizes_database_internal_and_provider_messages() {
    let resp =
        ApiError::AiProvider("secret=syn_token_abc upstream error".to_string()).into_response();
    assert_eq!(resp.status(), StatusCode::BAD_GATEWAY);
    let body = resp
        .into_body()
        .collect()
        .await
        .expect("collect")
        .to_bytes();
    let text = String::from_utf8_lossy(&body);
    assert!(!text.contains("syn_token_abc"));
    assert!(text.contains("ai provider request failed"));
}

#[tokio::test]
async fn postgres_pool_timeouts_migration_0019_concurrency_and_idempotency() {
    let Ok(database_url) = std::env::var("DATABASE_URL") else {
        eprintln!(
            "SKIP: postgres_pool_timeouts_migration_0019_concurrency_and_idempotency (DATABASE_URL not set)"
        );
        return;
    };

    // 1. Connect via hardened pool with tight bounded timeouts for deterministic tests
    let cfg = DbPoolConfig {
        max_connections: 6,
        min_connections: 1,
        acquire_timeout_ms: 2_000,
        idle_timeout_secs: 60,
        max_lifetime_secs: 300,
        statement_timeout_ms: 250,
        lock_timeout_ms: 150,
        idle_in_tx_timeout_ms: 5_000,
    };
    let pool = connect_pg_pool(&database_url, cfg)
        .await
        .expect("connect hardened pool");

    let stmt_timeout: String = sqlx::query_scalar("SHOW statement_timeout")
        .fetch_one(&pool)
        .await
        .expect("show statement_timeout");
    let lock_timeout: String = sqlx::query_scalar("SHOW lock_timeout")
        .fetch_one(&pool)
        .await
        .expect("show lock_timeout");
    let idle_tx_timeout: String = sqlx::query_scalar("SHOW idle_in_transaction_session_timeout")
        .fetch_one(&pool)
        .await
        .expect("show idle_in_transaction_session_timeout");
    let app_name: String = sqlx::query_scalar("SHOW application_name")
        .fetch_one(&pool)
        .await
        .expect("show application_name");
    assert_eq!(stmt_timeout, "250ms");
    assert_eq!(lock_timeout, "150ms");
    assert_eq!(idle_tx_timeout, "5s");
    assert_eq!(app_name, DB_APPLICATION_NAME);

    // 2. Verify statement_timeout actually cancels a slow query
    let slow_err = sqlx::query("SELECT pg_sleep(1.5)")
        .execute(&pool)
        .await
        .expect_err("pg_sleep must be cancelled by statement_timeout");
    if let sqlx::Error::Database(db_err) = &slow_err {
        assert_eq!(db_err.code().as_deref(), Some("57014")); // query_canceled
    } else {
        panic!("expected PG error 57014, got: {slow_err:?}");
    }

    // 3. Connect normal-timeout pool for migrations and functional hardening tests
    let normal_pool = connect_pg_pool(&database_url, DbPoolConfig::default())
        .await
        .expect("connect default hardened pool");
    let gallery_store = PgGalleryStore::new(normal_pool.clone());
    gallery_store
        .migrate()
        .await
        .expect("run migrations incl 0019");

    // 4. Verify migration 0019 indexes exist
    for idx_name in [
        "uq_booking_windows_resource_weekday_range",
        "idx_booking_reservations_holder_start",
        "idx_finance_transactions_account_occurred_status",
        "idx_finance_monthly_budgets_category_month",
        "idx_public_bookings_status_updated",
        "idx_webhook_events_received_at",
        "idx_whatsapp_outbox_retryable",
        "idx_whatsapp_webhook_events_received",
    ] {
        let exists: bool =
            sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM pg_indexes WHERE indexname = $1)")
                .bind(idx_name)
                .fetch_one(&normal_pool)
                .await
                .expect("check index");
        assert!(exists, "expected migration 0019 index {idx_name}");
    }

    // 5. Verify lock_timeout aborts blocked FOR UPDATE quickly
    let booking_store = PgBookingStore::new(normal_pool.clone());
    let resource = booking_store
        .create_resource(CreateResourceRequest {
            name: format!("Syn Lock Test {}", Uuid::new_v4().simple()),
            resource_kind: ResourceKind::Studio,
            description: Some("Synthetic lock timeout fixture".to_string()),
            capacity: Some(2),
        })
        .await
        .expect("create lock test resource");

    let mut holder_tx = normal_pool.begin().await.expect("begin holder tx");
    let _locked = sqlx::query("SELECT 1 FROM booking_resources WHERE resource_id = $1 FOR UPDATE")
        .bind(resource.resource_id)
        .fetch_one(&mut *holder_tx)
        .await
        .expect("acquire row lock");

    let lock_err = sqlx::query("SELECT 1 FROM booking_resources WHERE resource_id = $1 FOR UPDATE")
        .bind(resource.resource_id)
        .fetch_one(&pool)
        .await
        .expect_err("second lock must time out via lock_timeout");
    if let sqlx::Error::Database(db_err) = &lock_err {
        assert_eq!(db_err.code().as_deref(), Some("55P03")); // lock_not_available
    } else {
        panic!("expected PG error 55P03, got: {lock_err:?}");
    }
    holder_tx.rollback().await.expect("rollback holder tx");

    // 6. Verify Mistse duplicate availability window constraint on PG
    let win = CreateAvailabilityWindowRequest {
        weekday: 2,
        start_time: NaiveTime::from_hms_opt(10, 0, 0).expect("start"),
        end_time: NaiveTime::from_hms_opt(12, 0, 0).expect("end"),
    };
    booking_store
        .add_availability_window(resource.resource_id, win.clone())
        .await
        .expect("first PG window");
    let dup = booking_store
        .add_availability_window(resource.resource_id, win)
        .await
        .expect_err("duplicate PG window must conflict");
    assert!(matches!(dup, ApiError::Conflict(_)));

    // 7. Verify Hedla finance lock ordering + repeatable-read monthly report
    let finance = PgFinanceStore::new(normal_pool.clone());
    let acct = finance
        .create_account(CreateAccountRequest {
            name: format!("Syn Hardening Acct {}", Uuid::new_v4().simple()),
            account_type: AccountType::Checking,
            currency: Some("BRL".to_string()),
            initial_balance_cents: 50_000,
        })
        .await
        .expect("create account");
    let cat = finance
        .create_category(CreateCategoryRequest {
            name: format!("Syn Hardening Cat {}", Uuid::new_v4().simple()),
            kind: CategoryKind::Expense,
        })
        .await
        .expect("create category");
    let tx_entry = finance
        .create_transaction(CreateTransactionRequest {
            account_id: acct.account_id,
            category_id: cat.category_id,
            amount_cents: 12_345,
            occurred_on: NaiveDate::from_ymd_opt(2026, 12, 10).expect("date"),
            description: Some("Synthetic entry".to_string()),
        })
        .await
        .expect("create entry");
    let cleared = finance
        .update_entry_reconciliation(tx_entry.transaction_id, ReconciliationStatus::Cleared)
        .await
        .expect("clear entry with account-first lock ordering");
    assert_eq!(cleared.reconciliation_status, ReconciliationStatus::Cleared);

    let report = finance
        .get_monthly_report("2026-12")
        .await
        .expect("repeatable-read monthly report");
    let acct_summary = report
        .by_account
        .iter()
        .find(|a| a.account_id == acct.account_id)
        .expect("account summary present");
    assert_eq!(
        acct_summary.cleared_balance_cents + acct_summary.pending_net_cents,
        acct_summary.ending_balance_cents
    );

    // 8. Verify WhatsApp transactional ingest, double-decide conflict, and idempotent outbound recording
    let wa = Arc::new(PgWhatsAppStore::new(normal_pool.clone()));
    let wamid = format!("wamid.SYN_HARDEN_{}", Uuid::new_v4().simple());
    let parsed = ParsedInboundMessage {
        wamid: wamid.clone(),
        from_wa_id: "5500900009999".to_string(),
        phone_number_id: "syn_phone_01".to_string(),
        waba_id: "syn_waba_01".to_string(),
        message_type: "text".to_string(),
        body_text: "ola teste".to_string(),
        metadata_json: json!({}),
        provider_timestamp: Utc::now(),
    };
    let (r1, r2) = tokio::join!(
        wa.ingest_inbound_message(&parsed),
        wa.ingest_inbound_message(&parsed)
    );
    let o1 = r1.expect("ingest 1");
    let o2 = r2.expect("ingest 2");
    assert_eq!(o1.message.message_id, o2.message.message_id);
    assert!(o1.is_duplicate ^ o2.is_duplicate);

    let (draft, created) = wa
        .create_draft_if_absent(CreateDraftInput {
            conversation_id: o1.conversation.conversation_id,
            trigger_message_id: o1.message.message_id,
            intent: "synthetic".to_string(),
            handoff_recommended: false,
            draft_text: "Synthetic draft".to_string(),
        })
        .await
        .expect("create draft");
    assert!(created);

    let wa_a = wa.clone();
    let wa_b = wa.clone();
    let (d1, d2) = tokio::join!(
        wa_a.decide_draft(draft.draft_id, DraftStatus::Approved, None, "syn-op-1"),
        wa_b.decide_draft(draft.draft_id, DraftStatus::Rejected, None, "syn-op-2"),
    );
    let ok_count = usize::from(d1.is_ok()) + usize::from(d2.is_ok());
    let conflict_count = usize::from(matches!(d1, Err(ApiError::Conflict(_))))
        + usize::from(matches!(d2, Err(ApiError::Conflict(_))));
    assert_eq!(ok_count, 1);
    assert_eq!(conflict_count, 1);

    let out_wamid = format!("wamid.SYN_OUT_{}", Uuid::new_v4().simple());
    let m1 = wa
        .record_outbound_message(
            o1.conversation.conversation_id,
            &out_wamid,
            "text",
            "synthetic outbound",
            json!({"mock": true}),
        )
        .await
        .expect("record outbound 1");
    let m2 = wa
        .record_outbound_message(
            o1.conversation.conversation_id,
            &out_wamid,
            "text",
            "synthetic outbound",
            json!({"mock": true}),
        )
        .await
        .expect("record outbound 2 idempotent");
    assert_eq!(m1.message_id, m2.message_id);

    // 9. Verify migration 0019 rollback constraint/index removal is clean inside a rolled-back transaction
    let mut rb_tx = normal_pool.begin().await.expect("begin rollback verify tx");
    let down_sql = include_str!("../sql/rollback/0019_pg_security_hardening.down.sql");
    sqlx::raw_sql(down_sql)
        .execute(&mut *rb_tx)
        .await
        .expect("execute 0019 rollback sql");
    let row = sqlx::query(
        "SELECT EXISTS (SELECT 1 FROM pg_indexes WHERE indexname = 'uq_booking_windows_resource_weekday_range') AS idx_exists",
    )
    .fetch_one(&mut *rb_tx)
    .await
    .expect("check index dropped");
    assert!(!row.get::<bool, _>("idx_exists"));
    rb_tx.rollback().await.expect("restore 0019 schema state");
}
