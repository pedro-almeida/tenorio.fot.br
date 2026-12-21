/*
[PT-BR]: Binário do backend mínimo em Rust + PostgreSQL configurado exclusivamente via variáveis de ambiente e cofre local.
[EN-GB]: Binary entrypoint for the minimal Rust + PostgreSQL backend configured strictly via environment variables and local vault.
[AI-CTX]:
@llm-context: Executable entrypoint at backend/src/main.rs.
@llm-invariant: Zero hardcoded secrets or database credentials; binds to 127.0.0.1:8080 by default.
@llm-security: Reads DATABASE_URL and AI_* config exclusively from environment.
*/

use std::sync::Arc;

use sqlx::postgres::PgPoolOptions;
use tenorio_zorya_backend::ai::build_provider_from_env;
use tenorio_zorya_backend::auth::middleware::LoginRateLimiter;
use tenorio_zorya_backend::auth::models::AuthConfig;
use tenorio_zorya_backend::auth::postgres::PgAuthStore;
use tenorio_zorya_backend::auth::store::bootstrap_owner_from_env;
use tenorio_zorya_backend::booking::postgres::PgBookingStore;
use tenorio_zorya_backend::catalog::models::CatalogConfig;
use tenorio_zorya_backend::catalog::postgres::PgCatalogStore;
use tenorio_zorya_backend::finance::postgres::PgFinanceStore;
use tenorio_zorya_backend::jobs::postgres::PgJobStore;
use tenorio_zorya_backend::routes::{build_router, AppState};
use tenorio_zorya_backend::store::postgres::PgGalleryStore;
use tenorio_zorya_backend::study::postgres::PgStudyStore;

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let database_url = std::env::var("DATABASE_URL")
        .map_err(|_| "DATABASE_URL environment variable is required")?;
    let bind_addr = std::env::var("BIND_ADDR").unwrap_or_else(|_| "127.0.0.1:8080".to_string());

    let pool = PgPoolOptions::new()
        .max_connections(5)
        .connect(&database_url)
        .await?;
    let store = PgGalleryStore::new(pool.clone());
    store.migrate().await?;
    let booking = PgBookingStore::new(pool.clone());
    let catalog = PgCatalogStore::new(pool.clone());
    catalog.ensure_seeded().await?;
    let finance = PgFinanceStore::new(pool.clone());
    let jobs = PgJobStore::new(pool.clone());
    let study = PgStudyStore::new(pool.clone());
    let auth = PgAuthStore::new(pool);

    let bootstrapped = bootstrap_owner_from_env(&auth).await?;
    if bootstrapped {
        println!("tenorio-zorya-backend: initial owner account bootstrapped from environment");
    }

    let auth_config = AuthConfig::from_env();
    let catalog_config = CatalogConfig::from_env();
    let login_limiter = LoginRateLimiter::new();
    let ai = build_provider_from_env()?;
    let ai_enabled = tenorio_zorya_backend::ai::ai_enabled_from_env();
    let app = build_router(AppState {
        store: Arc::new(store),
        booking: Arc::new(booking),
        catalog: Arc::new(catalog),
        catalog_config,
        finance: Arc::new(finance),
        jobs: Arc::new(jobs),
        study: Arc::new(study),
        auth: Arc::new(auth),
        auth_config,
        login_limiter,
        ai,
        ai_enabled,
    });

    let listener = tokio::net::TcpListener::bind(&bind_addr).await?;
    println!("tenorio-zorya-backend listening on {bind_addr}");
    axum::serve(listener, app).await?;
    Ok(())
}
