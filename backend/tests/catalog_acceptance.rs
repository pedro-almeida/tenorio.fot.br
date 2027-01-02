/*
[PT-BR]: Testes de aceitação do módulo de catálogo público como fonte única (JSON público, CSV Meta, CORS, cache, RBAC owner-only, auditoria e PostgreSQL).
[EN-GB]: Acceptance tests for the public catalog single-source-of-truth module (public JSON, Meta CSV, CORS, cache headers, owner-only RBAC, audit history, and PostgreSQL).
[AI-CTX]:
@llm-context: Integration test suite at backend/tests/catalog_acceptance.rs.
@llm-invariant: Verifies exact approved seed data, integer-cent prices, Meta CSV with only the 3 packages and Pedro-approved photos, owner-only writes with CSRF and audit, and idempotent PostgreSQL seeding.
@llm-workflow: Covers both InMemoryCatalogStore and PgCatalogStore (runs when DATABASE_URL is set, skips gracefully otherwise).
*/

use std::collections::BTreeSet;
use std::sync::Arc;

use axum::body::Body;
use axum::http::{header, Method, Request, StatusCode};
use http_body_util::BodyExt;
use serde_json::{json, Value};
use sqlx::postgres::PgPoolOptions;
use tower::ServiceExt;

use tenorio_zorya_backend::ai::local_noop::LocalDeterministicProvider;
use tenorio_zorya_backend::auth::middleware::LoginRateLimiter;
use tenorio_zorya_backend::auth::models::{AuthConfig, Role};
use tenorio_zorya_backend::auth::password::hash_session_token;
use tenorio_zorya_backend::auth::postgres::PgAuthStore;
use tenorio_zorya_backend::auth::store::{AuthStore, InMemoryAuthStore};
use tenorio_zorya_backend::booking::store::InMemoryBookingStore;
use tenorio_zorya_backend::catalog::models::CatalogConfig;
use tenorio_zorya_backend::catalog::postgres::PgCatalogStore;
use tenorio_zorya_backend::catalog::routes::{
    PUBLIC_CATALOG_CACHE_CONTROL, PUBLIC_CATALOG_JSON_PATH, PUBLIC_CATALOG_META_CSV_PATH,
};
use tenorio_zorya_backend::catalog::store::{
    CatalogStore, InMemoryCatalogStore, SEED_BRAND, SEED_COMMERCIAL_PHONE, SEED_DESCRIPTION,
    SEED_HOURS, SEED_INSTAGRAM, SEED_SERVICES, SEED_SERVICE_AREAS, SEED_SITE,
};
use tenorio_zorya_backend::finance::store::InMemoryFinanceStore;
use tenorio_zorya_backend::jobs::store::InMemoryJobStore;
use tenorio_zorya_backend::routes::{build_router, AppState};
use tenorio_zorya_backend::store::postgres::PgGalleryStore;
use tenorio_zorya_backend::store::InMemoryGalleryStore;
use tenorio_zorya_backend::study::store::InMemoryStudyStore;

const OWNER_TOKEN: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
const MEMBER_TOKEN: &str = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";
const VIEWER_TOKEN: &str = "cccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccc";
const DUMMY_HASH: &str = "$argon2id$v=19$m=19456,t=2,p=1$YWFhYWFhYWFhYWFhYWFhYQ$AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA";

async fn seed_auth_users(auth: &dyn AuthStore) {
    let owner = auth
        .create_user("syn-catalog-owner", DUMMY_HASH, Role::Owner)
        .await
        .expect("create owner");
    let member = auth
        .create_user("syn-catalog-member", DUMMY_HASH, Role::Member)
        .await
        .expect("create member");
    let viewer = auth
        .create_user("syn-catalog-viewer", DUMMY_HASH, Role::Viewer)
        .await
        .expect("create viewer");

    let expires_at = chrono::Utc::now() + chrono::Duration::hours(1);
    auth.create_session(owner.user_id, &hash_session_token(OWNER_TOKEN), expires_at)
        .await
        .expect("create owner session");
    auth.create_session(
        member.user_id,
        &hash_session_token(MEMBER_TOKEN),
        expires_at,
    )
    .await
    .expect("create member session");
    auth.create_session(
        viewer.user_id,
        &hash_session_token(VIEWER_TOKEN),
        expires_at,
    )
    .await
    .expect("create viewer session");
}

async fn build_test_app(catalog: Arc<dyn CatalogStore>, auth: Arc<dyn AuthStore>) -> axum::Router {
    build_router(AppState {
        store: Arc::new(InMemoryGalleryStore::new()),
        booking: Arc::new(InMemoryBookingStore::new()),
        public_booking: Arc::new(
            tenorio_zorya_backend::public_booking::service::PublicBookingService::default_disabled(
            ),
        ),
        catalog,
        catalog_config: CatalogConfig::default(),
        finance: Arc::new(InMemoryFinanceStore::new()),
        inbound: Arc::new(tenorio_zorya_backend::inbound::store::InMemoryInboundStore::new()),
        jobs: Arc::new(InMemoryJobStore::new()),
        study: Arc::new(InMemoryStudyStore::new()),
        whatsapp: Arc::new(
            tenorio_zorya_backend::whatsapp::routes::WhatsAppGateway::default_mock(),
        ),
        mailflow: Arc::new(
            tenorio_zorya_backend::mailflow::routes::MailflowService::default_mock(),
        ),
        auth,
        auth_config: AuthConfig::default(),
        login_limiter: LoginRateLimiter::new(),
        ai: Arc::new(LocalDeterministicProvider),
        ai_enabled: false,
    })
}

async fn send_request(
    app: &axum::Router,
    method: Method,
    uri: &str,
    cookie_token: Option<&str>,
    with_csrf: bool,
    origin: Option<&str>,
    raw_body: Option<String>,
) -> (StatusCode, axum::http::HeaderMap, String) {
    let mut builder = Request::builder().method(method).uri(uri);
    if let Some(token) = cookie_token {
        builder = builder.header(header::COOKIE, format!("tenorio_session={token}"));
    }
    if with_csrf {
        builder = builder.header("x-requested-with", "tenorio-test");
    }
    if let Some(orig) = origin {
        builder = builder.header(header::ORIGIN, orig);
    } else {
        builder = builder
            .header(header::ORIGIN, "https://tenorio.fot.br")
            .header("sec-fetch-site", "same-origin");
    }
    let req = match raw_body {
        Some(body) => builder
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(body))
            .expect("build request"),
        None => builder.body(Body::empty()).expect("build request"),
    };
    let resp = app.clone().oneshot(req).await.expect("oneshot");
    let status = resp.status();
    let headers = resp.headers().clone();
    let bytes = resp
        .into_body()
        .collect()
        .await
        .expect("collect body")
        .to_bytes();
    let text = String::from_utf8(bytes.to_vec()).expect("utf8 body");
    (status, headers, text)
}

async fn run_catalog_flow_assertions(app: &axum::Router) {
    // 1. Public JSON read without auth: exact seed values, integer cents, exact top-level key set, cache + public CORS.
    let (status, headers, body_text) = send_request(
        app,
        Method::GET,
        PUBLIC_CATALOG_JSON_PATH,
        None,
        false,
        Some("https://tenorio.fot.br"),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        headers
            .get(header::CACHE_CONTROL)
            .and_then(|v| v.to_str().ok()),
        Some(PUBLIC_CATALOG_CACHE_CONTROL)
    );
    assert_eq!(
        headers.get(header::ETAG).and_then(|v| v.to_str().ok()),
        Some("\"catalogo-v1\"")
    );
    assert_eq!(
        headers
            .get(header::ACCESS_CONTROL_ALLOW_ORIGIN)
            .and_then(|v| v.to_str().ok()),
        Some("*")
    );
    assert!(
        headers
            .get(header::ACCESS_CONTROL_ALLOW_CREDENTIALS)
            .is_none(),
        "public catalog CORS must never send Access-Control-Allow-Credentials"
    );

    let catalog: Value = serde_json::from_str(&body_text).expect("valid catalog JSON");
    let keys: BTreeSet<String> = catalog
        .as_object()
        .expect("catalog object")
        .keys()
        .cloned()
        .collect();
    let expected_keys: BTreeSet<String> = [
        "brand",
        "description",
        "extra_photo",
        "hours",
        "instagram",
        "packages",
        "service_areas",
        "services",
        "site",
        "updated_at",
        "version",
    ]
    .into_iter()
    .map(String::from)
    .collect();
    assert_eq!(
        keys, expected_keys,
        "public catalog JSON must expose exact approved top-level keys only"
    );

    assert_eq!(catalog["brand"], SEED_BRAND);
    assert!(
        catalog.get("commercial_phone").is_none(),
        "public catalog JSON must not serialize commercial_phone"
    );
    assert!(
        headers
            .get("x-content-type-options")
            .and_then(|v| v.to_str().ok())
            == Some("nosniff"),
        "public catalog must send X-Content-Type-Options: nosniff"
    );
    assert!(
        headers.get("referrer-policy").and_then(|v| v.to_str().ok()) == Some("no-referrer"),
        "public catalog must send Referrer-Policy: no-referrer"
    );
    assert!(
        headers.get("x-frame-options").and_then(|v| v.to_str().ok()) == Some("DENY"),
        "public catalog must send X-Frame-Options: DENY"
    );
    assert!(
        !body_text.contains(SEED_COMMERCIAL_PHONE),
        "public catalog JSON body must not contain commercial phone value"
    );
    assert!(
        !body_text.contains("/0001-"),
        "public catalog JSON body must not contain a formatted CNPJ pattern"
    );
    let body_without_handle = body_text.replace(SEED_INSTAGRAM, "");
    assert!(
        !body_without_handle.contains('@'),
        "public catalog JSON body must not contain an email address"
    );
    assert_eq!(catalog["site"], SEED_SITE);
    assert_eq!(catalog["instagram"], SEED_INSTAGRAM);
    assert_eq!(catalog["hours"], SEED_HOURS);
    assert_eq!(catalog["description"], SEED_DESCRIPTION);
    assert_eq!(catalog["service_areas"], json!(SEED_SERVICE_AREAS));
    assert_eq!(catalog["services"], json!(SEED_SERVICES));
    assert_eq!(catalog["version"], 1);
    assert!(catalog["updated_at"].as_str().is_some());

    let packages = catalog["packages"].as_array().expect("packages array");
    assert_eq!(packages.len(), 3);

    assert_eq!(packages[0]["item_id"], "pacote-essencial");
    assert_eq!(packages[0]["name"], "Essencial");
    assert_eq!(packages[0]["treated_photos"], 20);
    assert_eq!(packages[0]["pix_price_cents"].as_i64(), Some(29_990));
    assert_eq!(packages[0]["card_price_cents"].as_i64(), Some(32_990));

    assert_eq!(packages[1]["item_id"], "pacote-completo");
    assert_eq!(packages[1]["name"], "Completo");
    assert_eq!(packages[1]["treated_photos"], 35);
    assert_eq!(packages[1]["pix_price_cents"].as_i64(), Some(44_990));
    assert_eq!(packages[1]["card_price_cents"].as_i64(), Some(49_990));

    assert_eq!(packages[2]["item_id"], "pacote-premium");
    assert_eq!(packages[2]["name"], "Premium");
    assert_eq!(packages[2]["treated_photos"], 50);
    assert_eq!(packages[2]["pix_price_cents"].as_i64(), Some(59_990));
    assert_eq!(packages[2]["card_price_cents"].as_i64(), Some(65_990));

    assert_eq!(catalog["extra_photo"]["item_id"], "foto-extra-tratada");
    assert_eq!(catalog["extra_photo"]["name"], "Foto extra tratada");
    assert_eq!(catalog["extra_photo"]["price_cents"].as_i64(), Some(1_000));

    // 2. Public Meta CSV read without auth: exact header with additional_image_link,
    //    only the 3 packages, exact Pix prices, full approved descriptions with the
    //    extra photo price inside, Pedro-approved photos per package, brand plural.
    let (csv_status, csv_headers, csv_text) = send_request(
        app,
        Method::GET,
        PUBLIC_CATALOG_META_CSV_PATH,
        None,
        false,
        Some("https://tenorio.fot.br"),
        None,
    )
    .await;
    assert_eq!(csv_status, StatusCode::OK);
    assert_eq!(
        csv_headers
            .get(header::CACHE_CONTROL)
            .and_then(|v| v.to_str().ok()),
        Some(PUBLIC_CATALOG_CACHE_CONTROL)
    );
    assert_eq!(
        csv_headers.get(header::ETAG).and_then(|v| v.to_str().ok()),
        Some("\"catalogo-meta-v1\"")
    );
    assert!(
        !csv_text.contains("foto-extra-tratada"),
        "extra photo must not be its own Meta CSV row"
    );
    // Descriptions carry quoted line breaks, so count records by item id at line start.
    let record_starts: Vec<&str> = csv_text
        .lines()
        .filter(|line| line.starts_with("pacote-"))
        .collect();
    assert_eq!(record_starts.len(), 3);
    assert!(record_starts[0].starts_with("pacote-essencial,Pacote Essencial,"));
    assert!(record_starts[1].starts_with("pacote-completo,Pacote Completo,"));
    assert!(record_starts[2].starts_with("pacote-premium,Pacote Premium,"));
    let header = csv_text.lines().next().expect("csv header");
    assert_eq!(
        header,
        "id,title,description,availability,condition,price,link,image_link,additional_image_link,brand"
    );

    // Only the 10 Pedro-approved portfolio photos may appear in the feed.
    let approved_photos = [
        "a01.webp", "a03.webp", "a05.webp", "a06.webp", "a07.webp", "a08.webp", "a09.webp",
        "a10.webp", "a11.webp", "a12.webp",
    ];
    for token in csv_text.split([',', '"', '/', '\n']) {
        if token.ends_with(".webp") {
            assert!(
                approved_photos.contains(&token),
                "unapproved photo in Meta CSV: {token}"
            );
        }
    }

    // Exact approved descriptions, values assembled from catalog data.
    assert!(csv_text.contains(
        "1 hora · 1 pessoa · 20 fotos tratadas\n\nUm ensaio tranquilo e sem pressa para você ter fotos bonitas e com a sua cara, mesmo que não tenha costume de posar. Durante a sessão, eu conduzo a luz, a postura e as expressões de um jeito simples e respeitoso.\n\nO tratamento cuida da luz, das cores reais e de um aspecto natural de pele. Você recebe as fotos em alta resolução, em formato digital, prontas para baixar e compartilhar.\n\nValor: R$ 299,90 no Pix ou R$ 329,90 no cartão.\nBônus de portfólio: com autorização de uso das fotos no meu portfólio, você ganha 10 fotos a mais (total de 30 fotos tratadas).\n\nAdicionais opcionais:\n- Foto extra tratada: R$ 10,00 cada\n- Pessoa a mais: R$ 50,00 (ganha 5 fotos)\n- 30 minutos a mais: R$ 50,00 (ganha 5 fotos)"
    ));
    assert!(csv_text.contains(",in stock,new,299.90 BRL,https://tenorio.fot.br/#pacotes,"));
    assert!(csv_text.contains(
        "https://tenorio.fot.br/assets/img/portfolio/a01.webp,\"https://tenorio.fot.br/assets/img/portfolio/a03.webp,https://tenorio.fot.br/assets/img/portfolio/a09.webp\",Tenório Fotografias"
    ));

    assert!(csv_text.contains(
        "1 hora e meia · 1 pessoa · 35 fotos tratadas\n\nIndicado para quem quer mais respiro durante o ensaio, testar poses e ângulos diferentes e sair com uma seleção mais variada. Você não precisa saber posar: eu vou orientando a luz e os movimentos ao longo de toda a sessão.\n\nO tratamento cuida da luz, das cores reais e da textura natural da sua pele. Você recebe todas as fotos em alta resolução, em entrega digital.\n\nValor: R$ 449,90 no Pix ou R$ 499,90 no cartão.\nBônus de portfólio: com autorização de uso das fotos no meu portfólio, você ganha 10 fotos a mais (total de 45 fotos tratadas).\n\nAdicionais opcionais:\n- Foto extra tratada: R$ 10,00 cada\n- Pessoa a mais: R$ 50,00 (ganha 5 fotos)\n- 30 minutos a mais: R$ 50,00 (ganha 5 fotos)"
    ));
    assert!(csv_text.contains(",in stock,new,449.90 BRL,https://tenorio.fot.br/#pacotes,"));
    assert!(csv_text.contains(
        "https://tenorio.fot.br/assets/img/portfolio/a07.webp,\"https://tenorio.fot.br/assets/img/portfolio/a10.webp,https://tenorio.fot.br/assets/img/portfolio/a05.webp\",Tenório Fotografias"
    ));

    assert!(csv_text.contains(
        "2 horas · 2 pessoas · 50 fotos tratadas\n\nFeito para duplas, formaturas, pequenas equipes ou para quem quer um ensaio completo sem olhar o relógio. A condução é tranquila do início ao fim, respeitando o jeito e o tempo de cada pessoa.\n\nO tratamento cuida da luz, das cores reais e da pele natural, sem artificialidade. A entrega é digital, em alta resolução, pronta para guardar e usar como quiser.\n\nValor: R$ 599,90 no Pix ou R$ 659,90 no cartão.\nBônus de portfólio: com autorização de uso das fotos no meu portfólio, você ganha 10 fotos a mais (total de 60 fotos tratadas).\n\nAdicionais opcionais:\n- Foto extra tratada: R$ 10,00 cada\n- Pessoa a mais: R$ 50,00 (ganha 5 fotos)\n- 30 minutos a mais: R$ 50,00 (ganha 5 fotos)"
    ));
    assert!(csv_text.contains(",in stock,new,599.90 BRL,https://tenorio.fot.br/#pacotes,"));
    assert!(csv_text.contains(
        "https://tenorio.fot.br/assets/img/portfolio/a11.webp,\"https://tenorio.fot.br/assets/img/portfolio/a12.webp,https://tenorio.fot.br/assets/img/portfolio/a06.webp,https://tenorio.fot.br/assets/img/portfolio/a08.webp\",Tenório Fotografias"
    ));

    // 3. RBAC & CSRF enforcement on catalog writes and audit reads.
    // Unauthenticated -> 401
    let (status, _, _) = send_request(
        app,
        Method::PUT,
        "/api/v1/catalogo/itens/pacote-essencial",
        None,
        true,
        None,
        Some(json!({ "pix_price_cents": 30_990 }).to_string()),
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);

    let (status, _, _) = send_request(
        app,
        Method::GET,
        "/api/v1/catalogo/auditoria",
        None,
        false,
        None,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);

    // Member -> 403 on write and audit read
    let (status, _, _) = send_request(
        app,
        Method::PUT,
        "/api/v1/catalogo/itens/pacote-essencial",
        Some(MEMBER_TOKEN),
        true,
        None,
        Some(json!({ "pix_price_cents": 30_990 }).to_string()),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);

    let (status, _, _) = send_request(
        app,
        Method::GET,
        "/api/v1/catalogo/auditoria",
        Some(MEMBER_TOKEN),
        false,
        None,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);

    // Viewer -> 403 on write and audit read
    let (status, _, _) = send_request(
        app,
        Method::PUT,
        "/api/v1/catalogo/itens/pacote-essencial",
        Some(VIEWER_TOKEN),
        true,
        None,
        Some(json!({ "pix_price_cents": 30_990 }).to_string()),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);

    let (status, _, _) = send_request(
        app,
        Method::GET,
        "/api/v1/catalogo/auditoria",
        Some(VIEWER_TOKEN),
        false,
        None,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);

    // Owner without CSRF header -> 403
    let (status, _, _) = send_request(
        app,
        Method::PUT,
        "/api/v1/catalogo/itens/pacote-essencial",
        Some(OWNER_TOKEN),
        false,
        None,
        Some(json!({ "pix_price_cents": 30_990 }).to_string()),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);

    // 4. Invalid payloads rejected without changing version or audit history.
    for (uri, payload, expected) in [
        (
            "/api/v1/catalogo/itens/pacote-essencial",
            json!({ "pix_price_cents": 0 }).to_string(),
            StatusCode::BAD_REQUEST,
        ),
        (
            "/api/v1/catalogo/itens/pacote-essencial",
            json!({ "pix_price_cents": -500 }).to_string(),
            StatusCode::BAD_REQUEST,
        ),
        (
            "/api/v1/catalogo/itens/pacote-essencial",
            json!({ "treated_photos": -1 }).to_string(),
            StatusCode::BAD_REQUEST,
        ),
        (
            "/api/v1/catalogo/itens/item-inexistente",
            json!({ "pix_price_cents": 30_000 }).to_string(),
            StatusCode::NOT_FOUND,
        ),
        (
            "/api/v1/catalogo/itens/pacote-essencial",
            json!({ "unknown_field": 123 }).to_string(),
            StatusCode::UNPROCESSABLE_ENTITY,
        ),
        (
            "/api/v1/catalogo/itens/pacote-essencial",
            "{malformed json".to_string(),
            StatusCode::BAD_REQUEST,
        ),
    ] {
        let (st, _, _) = send_request(
            app,
            Method::PUT,
            uri,
            Some(OWNER_TOKEN),
            true,
            None,
            Some(payload),
        )
        .await;
        assert_eq!(st, expected, "unexpected status for {uri}");
    }

    // Verify version is still 1 and audit is still empty.
    let (_, _, audit_empty_text) = send_request(
        app,
        Method::GET,
        "/api/v1/catalogo/auditoria",
        Some(OWNER_TOKEN),
        false,
        None,
        None,
    )
    .await;
    let audit_empty: Value = serde_json::from_str(&audit_empty_text).expect("audit json");
    assert!(audit_empty["entries"].as_array().unwrap().is_empty());

    // 5. No-op write returns 200 OK unchanged with version still 1 and zero audit rows.
    let (noop_status, _, noop_text) = send_request(
        app,
        Method::PUT,
        "/api/v1/catalogo/itens/pacote-essencial",
        Some(OWNER_TOKEN),
        true,
        None,
        Some(json!({ "pix_price_cents": 29_990 }).to_string()),
    )
    .await;
    assert_eq!(noop_status, StatusCode::OK);
    let noop_val: Value = serde_json::from_str(&noop_text).expect("noop json");
    assert_eq!(noop_val["version"], 1);
    let (_, _, audit_after_noop) = send_request(
        app,
        Method::GET,
        "/api/v1/catalogo/auditoria",
        Some(OWNER_TOKEN),
        false,
        None,
        None,
    )
    .await;
    let audit_after_noop_val: Value =
        serde_json::from_str(&audit_after_noop).expect("audit noop json");
    assert!(audit_after_noop_val["entries"]
        .as_array()
        .unwrap()
        .is_empty());

    // 6. Accepted owner write increments version, updates updated_at, updates public JSON & Meta CSV, and writes audit history.
    let before_updated_at = catalog["updated_at"].as_str().unwrap().to_string();
    let (put_status, _, put_text) = send_request(
        app,
        Method::PUT,
        "/api/v1/catalogo/itens/pacote-essencial",
        Some(OWNER_TOKEN),
        true,
        None,
        Some(json!({ "pix_price_cents": 31_500, "card_price_cents": 34_500 }).to_string()),
    )
    .await;
    assert_eq!(put_status, StatusCode::OK);
    let updated: Value = serde_json::from_str(&put_text).expect("updated json");
    assert_eq!(updated["version"], 2);
    assert!(updated["updated_at"].as_str().unwrap() >= before_updated_at.as_str());
    assert_eq!(updated["packages"][0]["pix_price_cents"], 31_500);
    assert_eq!(updated["packages"][0]["card_price_cents"], 34_500);

    // Public JSON & Meta CSV reflect v2 immediately.
    let (pub_status, pub_headers, pub_text) = send_request(
        app,
        Method::GET,
        PUBLIC_CATALOG_JSON_PATH,
        None,
        false,
        None,
        None,
    )
    .await;
    assert_eq!(pub_status, StatusCode::OK);
    assert_eq!(
        pub_headers.get(header::ETAG).and_then(|v| v.to_str().ok()),
        Some("\"catalogo-v2\"")
    );
    let pub_val: Value = serde_json::from_str(&pub_text).expect("pub json");
    assert_eq!(pub_val["packages"][0]["pix_price_cents"], 31_500);

    let (csv2_status, csv2_headers, csv2_text) = send_request(
        app,
        Method::GET,
        PUBLIC_CATALOG_META_CSV_PATH,
        None,
        false,
        None,
        None,
    )
    .await;
    assert_eq!(csv2_status, StatusCode::OK);
    assert_eq!(
        csv2_headers.get(header::ETAG).and_then(|v| v.to_str().ok()),
        Some("\"catalogo-meta-v2\"")
    );
    assert!(csv2_text.contains("315.00 BRL"));
    assert!(csv2_text.contains("R$ 345,00"));

    // Owner audit read records actor, item fields, old/new values, and timestamp.
    let (audit_status, _, audit_text) = send_request(
        app,
        Method::GET,
        "/api/v1/catalogo/auditoria",
        Some(OWNER_TOKEN),
        false,
        None,
        None,
    )
    .await;
    assert_eq!(audit_status, StatusCode::OK);
    let audit_val: Value = serde_json::from_str(&audit_text).expect("audit json");
    let entries = audit_val["entries"].as_array().expect("entries array");
    assert_eq!(entries.len(), 2);
    assert!(entries
        .iter()
        .all(|e| e["actor_username"] == "syn-catalog-owner" && e["created_at"].is_string()));
    assert!(entries.iter().any(|e| {
        e["target"] == "item:pacote-essencial.pix_price_cents"
            && e["old_value"] == "29990"
            && e["new_value"] == "31500"
    }));
    assert!(entries.iter().any(|e| {
        e["target"] == "item:pacote-essencial.card_price_cents"
            && e["old_value"] == "32990"
            && e["new_value"] == "34500"
    }));

    // 7. Extra photo update + profile update also work cleanly.
    let (extra_status, _, extra_text) = send_request(
        app,
        Method::PUT,
        "/api/v1/catalogo/itens/foto-extra-tratada",
        Some(OWNER_TOKEN),
        true,
        None,
        Some(json!({ "price_cents": 1_200 }).to_string()),
    )
    .await;
    assert_eq!(extra_status, StatusCode::OK);
    let extra_val: Value = serde_json::from_str(&extra_text).expect("extra json");
    assert_eq!(extra_val["version"], 3);
    assert_eq!(extra_val["extra_photo"]["price_cents"], 1_200);

    // The Meta CSV description follows the extra photo price from catalog data.
    let (csv3_status, _, csv3_text) = send_request(
        app,
        Method::GET,
        PUBLIC_CATALOG_META_CSV_PATH,
        None,
        false,
        None,
        None,
    )
    .await;
    assert_eq!(csv3_status, StatusCode::OK);
    assert!(csv3_text.contains("- Foto extra tratada: R$ 12,00 cada"));
    assert!(!csv3_text.contains("foto-extra-tratada"));

    let (prof_status, _, prof_text) = send_request(
        app,
        Method::PUT,
        "/api/v1/catalogo/perfil",
        Some(OWNER_TOKEN),
        true,
        None,
        Some(
            json!({ "hours": "Segunda a sábado, 09:00-19:00, com agendamento. Domingo fechado." })
                .to_string(),
        ),
    )
    .await;
    assert_eq!(prof_status, StatusCode::OK);
    let prof_val: Value = serde_json::from_str(&prof_text).expect("profile json");
    assert_eq!(prof_val["version"], 4);
    assert_eq!(
        prof_val["hours"],
        "Segunda a sábado, 09:00-19:00, com agendamento. Domingo fechado."
    );
}

#[tokio::test]
async fn in_memory_catalog_acceptance_flow() {
    let auth = Arc::new(InMemoryAuthStore::new());
    seed_auth_users(auth.as_ref()).await;
    let catalog = Arc::new(InMemoryCatalogStore::new());
    let app = build_test_app(catalog, auth).await;
    run_catalog_flow_assertions(&app).await;
}

#[tokio::test]
async fn meta_csv_needs_no_image_configuration() {
    // Package images are the fixed Pedro-approved portfolio photos in code,
    // so the CSV serves with no CATALOG_META_IMAGE_URL configured at all.
    let auth = Arc::new(InMemoryAuthStore::new());
    let app = build_test_app(Arc::new(InMemoryCatalogStore::new()), auth).await;
    let (status, _, body) = send_request(
        &app,
        Method::GET,
        PUBLIC_CATALOG_META_CSV_PATH,
        None,
        false,
        None,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        body.lines()
            .filter(|line| line.starts_with("pacote-"))
            .count(),
        3
    );
    assert!(body.contains("additional_image_link"));
    assert!(!body.contains("foto-extra-tratada"));
}

#[tokio::test]
async fn cors_stays_restricted_on_protected_routes_while_public_catalog_allows_non_credentialed_cors(
) {
    let auth = Arc::new(InMemoryAuthStore::new());
    let app = build_test_app(Arc::new(InMemoryCatalogStore::new()), auth).await;

    // External origin on public catalog OPTIONS preflight -> allowed without credentials
    let (opt_status, opt_headers, _) = send_request(
        &app,
        Method::OPTIONS,
        PUBLIC_CATALOG_JSON_PATH,
        None,
        false,
        Some("https://tenorio.fot.br"),
        None,
    )
    .await;
    assert_eq!(opt_status, StatusCode::NO_CONTENT);
    assert_eq!(
        opt_headers
            .get(header::ACCESS_CONTROL_ALLOW_ORIGIN)
            .and_then(|v| v.to_str().ok()),
        Some("*")
    );
    assert!(opt_headers
        .get(header::ACCESS_CONTROL_ALLOW_CREDENTIALS)
        .is_none());

    // External origin on /health (non-catalog) -> no CORS header
    let (health_status, health_headers, _) = send_request(
        &app,
        Method::GET,
        "/health",
        None,
        false,
        Some("https://evil.example"),
        None,
    )
    .await;
    assert_eq!(health_status, StatusCode::OK);
    assert!(health_headers
        .get(header::ACCESS_CONTROL_ALLOW_ORIGIN)
        .is_none());
}

#[tokio::test]
async fn postgres_catalog_flow() {
    let Ok(database_url) = std::env::var("DATABASE_URL") else {
        eprintln!("SKIP: postgres_catalog_flow (DATABASE_URL not set)");
        return;
    };
    let pool = PgPoolOptions::new()
        .max_connections(3)
        .connect(&database_url)
        .await
        .expect("connect to postgres");
    let gallery_store = PgGalleryStore::new(pool.clone());
    gallery_store.migrate().await.expect("run migrations");

    sqlx::query(
        "TRUNCATE TABLE catalog_audit_log, catalog_items, catalog_services, catalog_service_areas, catalog_profile, sessions, users CASCADE",
    )
    .execute(&pool)
    .await
    .expect("truncate catalog and auth tables");

    let catalog_store = PgCatalogStore::new(pool.clone());
    catalog_store.ensure_seeded().await.expect("initial seed");

    let auth_store = Arc::new(PgAuthStore::new(pool.clone()));
    seed_auth_users(auth_store.as_ref()).await;

    let app = build_test_app(Arc::new(catalog_store.clone()), auth_store).await;
    run_catalog_flow_assertions(&app).await;

    // Seed idempotency check: re-running ensure_seeded() after owner edits MUST NOT overwrite edits or duplicate rows.
    catalog_store
        .ensure_seeded()
        .await
        .expect("idempotent re-seed");
    let after_reseed = catalog_store
        .get_public_catalog()
        .await
        .expect("read after re-seed");
    assert_eq!(after_reseed.version, 4);
    assert_eq!(after_reseed.packages.len(), 3);
    assert_eq!(after_reseed.packages[0].pix_price_cents, 31_500);
    assert_eq!(after_reseed.extra_photo.price_cents, 1_200);
    assert_eq!(after_reseed.service_areas.len(), 3);
    assert_eq!(after_reseed.services.len(), 5);
}
