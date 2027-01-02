/*
[PT-BR]: Binário do backend mínimo em Rust + PostgreSQL configurado exclusivamente via variáveis de ambiente e cofre local.
[EN-GB]: Binary entrypoint for the minimal Rust + PostgreSQL backend configured strictly via environment variables and local vault.
[AI-CTX]:
@llm-context: Executable entrypoint at backend/src/main.rs.
@llm-invariant: Zero hardcoded secrets or database credentials; binds to 127.0.0.1:8080 by default.
@llm-security: Reads DATABASE_URL and AI_* config exclusively from environment.
*/

use std::sync::Arc;
use std::time::Duration;

use tenorio_zorya_backend::ai::build_provider_from_env;
use tenorio_zorya_backend::auth::middleware::LoginRateLimiter;
use tenorio_zorya_backend::auth::models::AuthConfig;
use tenorio_zorya_backend::auth::postgres::PgAuthStore;
use tenorio_zorya_backend::auth::store::bootstrap_owner_from_env;
use tenorio_zorya_backend::booking::postgres::PgBookingStore;
use tenorio_zorya_backend::catalog::models::CatalogConfig;
use tenorio_zorya_backend::catalog::postgres::PgCatalogStore;
use tenorio_zorya_backend::db::{connect_pg_pool, DbPoolConfig};
use tenorio_zorya_backend::finance::postgres::PgFinanceStore;
use tenorio_zorya_backend::inbound::postgres::PgInboundStore;
use tenorio_zorya_backend::jobs::postgres::PgJobStore;
use tenorio_zorya_backend::public_booking::models::PublicBookingConfig;
use tenorio_zorya_backend::public_booking::postgres::PgPublicBookingStore;
use tenorio_zorya_backend::public_booking::providers::autentique::AutentiqueAdapter;
use tenorio_zorya_backend::public_booking::providers::infinitepay::InfinitePayAdapter;
use tenorio_zorya_backend::public_booking::redaction::{BookingLogger, StderrBookingLogSink};
use tenorio_zorya_backend::public_booking::service::PublicBookingService;
use tenorio_zorya_backend::routes::AppState;
use tenorio_zorya_backend::store::postgres::PgGalleryStore;
use tenorio_zorya_backend::study::postgres::PgStudyStore;

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let run_sweep_once = std::env::args().any(|arg| arg == "--sweep-expired-holds");
    let database_url = std::env::var("DATABASE_URL")
        .map_err(|_| "DATABASE_URL environment variable is required")?;
    let bind_addr = std::env::var("BIND_ADDR").unwrap_or_else(|_| "127.0.0.1:8080".to_string());

    let db_config = DbPoolConfig::from_env();
    let pool = connect_pg_pool(&database_url, db_config).await?;
    let store = PgGalleryStore::new(pool.clone());
    store.migrate().await?;

    let vault_store: Arc<dyn tenorio_zorya_backend::vault::VaultStore> = Arc::new(
        tenorio_zorya_backend::vault::PgVaultStore::new(pool.clone()),
    );
    let public_booking_cfg = PublicBookingConfig::from_env();
    let public_booking_store = Arc::new(PgPublicBookingStore::new(pool.clone()));
    let signature_provider = Arc::new(
        AutentiqueAdapter::from_config(&public_booking_cfg)?
            .with_vault_store(Arc::clone(&vault_store)),
    );
    let payment_provider = Arc::new(InfinitePayAdapter::from_config(&public_booking_cfg)?);
    let booking_logger = BookingLogger::new(
        Arc::new(StderrBookingLogSink),
        public_booking_cfg.configured_secrets(),
    );
    let sweep_enabled = public_booking_cfg.expiration_sweep_enabled;
    let autentique_polling_enabled =
        public_booking_cfg.autentique_enabled && public_booking_cfg.autentique_polling_enabled;
    let public_booking = Arc::new(PublicBookingService::new(
        public_booking_cfg,
        public_booking_store,
        signature_provider,
        payment_provider,
        booking_logger,
    ));

    if run_sweep_once {
        let report = public_booking.run_expiration_sweep().await?;
        println!(
            "tenorio-zorya-backend: expired_holds_swept={}",
            report.expired_count
        );
        return Ok(());
    }

    let booking = PgBookingStore::new(pool.clone());
    let catalog = PgCatalogStore::new(pool.clone());
    catalog.ensure_seeded().await?;
    let finance = PgFinanceStore::new(pool.clone());
    let inbound = PgInboundStore::new(pool.clone());
    let jobs = PgJobStore::new(pool.clone());
    let mailflow_store =
        Arc::new(tenorio_zorya_backend::mailflow::postgres::PgMailflowStore::new(pool.clone()));
    let mailflow = Arc::new(
        tenorio_zorya_backend::mailflow::routes::MailflowService::from_env(mailflow_store),
    );
    let study = PgStudyStore::new(pool.clone());
    let whatsapp_store =
        Arc::new(tenorio_zorya_backend::whatsapp::postgres::PgWhatsAppStore::new(pool.clone()));
    let whatsapp = Arc::new(
        tenorio_zorya_backend::whatsapp::routes::WhatsAppGateway::from_env(whatsapp_store),
    );
    let auth = PgAuthStore::new(pool);

    let bootstrapped = bootstrap_owner_from_env(&auth).await?;
    if bootstrapped {
        println!("tenorio-zorya-backend: initial owner account bootstrapped from environment");
    }

    if sweep_enabled {
        let sweep_service = Arc::clone(&public_booking);
        tokio::spawn(async move {
            let mut interval = tokio::time::interval(Duration::from_secs(60));
            loop {
                interval.tick().await;
                let _ = sweep_service.run_expiration_sweep().await;
            }
        });
    }

    if autentique_polling_enabled {
        let poll_service = Arc::clone(&public_booking);
        tokio::spawn(async move {
            let mut interval = tokio::time::interval(Duration::from_secs(60));
            loop {
                interval.tick().await;
                let _ = poll_service.run_autentique_poll_cycle().await;
            }
        });
    }

    let auth_config = AuthConfig::from_env();
    let catalog_config = CatalogConfig::from_env();
    let login_limiter = LoginRateLimiter::new();
    let ai = build_provider_from_env()?;
    let ai_enabled = tenorio_zorya_backend::ai::ai_enabled_from_env();
    let app = tenorio_zorya_backend::routes::build_router_with_vault(
        AppState {
            store: Arc::new(store),
            booking: Arc::new(booking),
            public_booking,
            catalog: Arc::new(catalog),
            catalog_config,
            finance: Arc::new(finance),
            inbound: Arc::new(inbound),
            jobs: Arc::new(jobs),
            mailflow,
            study: Arc::new(study),
            whatsapp,
            auth: Arc::new(auth),
            auth_config,
            login_limiter,
            ai,
            ai_enabled,
        },
        vault_store,
    );

    let listener = tokio::net::TcpListener::bind(&bind_addr).await?;
    println!("tenorio-zorya-backend listening on {bind_addr}");
    axum::serve(listener, app).await?;
    Ok(())
}
