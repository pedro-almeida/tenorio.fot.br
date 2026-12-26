/*
[PT-BR]: Configuração endurecida de pool de conexões PostgreSQL (SQLx) com limites explícitos de conexões, aquisição, ociosidade, tempo de vida e timeouts de sessão (statement, lock e idle-in-transaction).
[EN-GB]: Hardened PostgreSQL (SQLx) connection pool builder enforcing bounded pool sizes, acquire/idle/lifetime limits, and parameterized session timeouts (statement, lock, and idle-in-transaction).
[AI-CTX]:
@llm-context: Shared PostgreSQL pool and timeout module at backend/src/db.rs.
@llm-invariant: Never permits zero/infinite PostgreSQL statement, lock, or idle-in-transaction timeouts; never logs or formats DATABASE_URL or credentials in errors or Debug output.
@llm-security: Configures session timeouts via parameterized set_config() calls on after_connect and clamps all environment overrides to safe operational bounds.
*/

use std::fmt;
use std::str::FromStr;
use std::time::Duration;

use sqlx::postgres::{PgConnectOptions, PgPoolOptions};
use sqlx::{Executor, PgPool};

use crate::error::ApiError;

pub const DEFAULT_DB_MAX_CONNECTIONS: u32 = 10;
pub const MIN_DB_MAX_CONNECTIONS: u32 = 1;
pub const MAX_DB_MAX_CONNECTIONS: u32 = 50;

pub const DEFAULT_DB_MIN_CONNECTIONS: u32 = 1;

pub const DEFAULT_DB_ACQUIRE_TIMEOUT_MS: u64 = 5_000;
pub const MIN_DB_ACQUIRE_TIMEOUT_MS: u64 = 50;
pub const MAX_DB_ACQUIRE_TIMEOUT_MS: u64 = 30_000;

pub const DEFAULT_DB_IDLE_TIMEOUT_SECS: u64 = 300;
pub const MIN_DB_IDLE_TIMEOUT_SECS: u64 = 10;
pub const MAX_DB_IDLE_TIMEOUT_SECS: u64 = 3_600;

pub const DEFAULT_DB_MAX_LIFETIME_SECS: u64 = 1_800;
pub const MIN_DB_MAX_LIFETIME_SECS: u64 = 60;
pub const MAX_DB_MAX_LIFETIME_SECS: u64 = 7_200;

pub const DEFAULT_DB_STATEMENT_TIMEOUT_MS: u64 = 10_000;
pub const MIN_DB_STATEMENT_TIMEOUT_MS: u64 = 25;
pub const MAX_DB_STATEMENT_TIMEOUT_MS: u64 = 60_000;

pub const DEFAULT_DB_LOCK_TIMEOUT_MS: u64 = 3_000;
pub const MIN_DB_LOCK_TIMEOUT_MS: u64 = 25;
pub const MAX_DB_LOCK_TIMEOUT_MS: u64 = 30_000;

pub const DEFAULT_DB_IDLE_IN_TX_TIMEOUT_MS: u64 = 10_000;
pub const MIN_DB_IDLE_IN_TX_TIMEOUT_MS: u64 = 50;
pub const MAX_DB_IDLE_IN_TX_TIMEOUT_MS: u64 = 60_000;

pub const DB_APPLICATION_NAME: &str = "tenorio-zorya-backend";

#[derive(Clone, Copy, PartialEq, Eq)]
pub struct DbPoolConfig {
    pub max_connections: u32,
    pub min_connections: u32,
    pub acquire_timeout_ms: u64,
    pub idle_timeout_secs: u64,
    pub max_lifetime_secs: u64,
    pub statement_timeout_ms: u64,
    pub lock_timeout_ms: u64,
    pub idle_in_tx_timeout_ms: u64,
}

impl fmt::Debug for DbPoolConfig {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("DbPoolConfig")
            .field("max_connections", &self.max_connections)
            .field("min_connections", &self.min_connections)
            .field("acquire_timeout_ms", &self.acquire_timeout_ms)
            .field("idle_timeout_secs", &self.idle_timeout_secs)
            .field("max_lifetime_secs", &self.max_lifetime_secs)
            .field("statement_timeout_ms", &self.statement_timeout_ms)
            .field("lock_timeout_ms", &self.lock_timeout_ms)
            .field("idle_in_tx_timeout_ms", &self.idle_in_tx_timeout_ms)
            .finish()
    }
}

impl Default for DbPoolConfig {
    fn default() -> Self {
        Self {
            max_connections: DEFAULT_DB_MAX_CONNECTIONS,
            min_connections: DEFAULT_DB_MIN_CONNECTIONS,
            acquire_timeout_ms: DEFAULT_DB_ACQUIRE_TIMEOUT_MS,
            idle_timeout_secs: DEFAULT_DB_IDLE_TIMEOUT_SECS,
            max_lifetime_secs: DEFAULT_DB_MAX_LIFETIME_SECS,
            statement_timeout_ms: DEFAULT_DB_STATEMENT_TIMEOUT_MS,
            lock_timeout_ms: DEFAULT_DB_LOCK_TIMEOUT_MS,
            idle_in_tx_timeout_ms: DEFAULT_DB_IDLE_IN_TX_TIMEOUT_MS,
        }
    }
}

fn parse_env_u32(name: &str) -> Option<u32> {
    std::env::var(name)
        .ok()
        .and_then(|raw| raw.trim().parse::<u32>().ok())
}

fn parse_env_u64(name: &str) -> Option<u64> {
    std::env::var(name)
        .ok()
        .and_then(|raw| raw.trim().parse::<u64>().ok())
}

impl DbPoolConfig {
    pub fn from_env() -> Self {
        let raw = Self {
            max_connections: parse_env_u32("DB_MAX_CONNECTIONS")
                .unwrap_or(DEFAULT_DB_MAX_CONNECTIONS),
            min_connections: parse_env_u32("DB_MIN_CONNECTIONS")
                .unwrap_or(DEFAULT_DB_MIN_CONNECTIONS),
            acquire_timeout_ms: parse_env_u64("DB_ACQUIRE_TIMEOUT_MS")
                .unwrap_or(DEFAULT_DB_ACQUIRE_TIMEOUT_MS),
            idle_timeout_secs: parse_env_u64("DB_IDLE_TIMEOUT_SECS")
                .unwrap_or(DEFAULT_DB_IDLE_TIMEOUT_SECS),
            max_lifetime_secs: parse_env_u64("DB_MAX_LIFETIME_SECS")
                .unwrap_or(DEFAULT_DB_MAX_LIFETIME_SECS),
            statement_timeout_ms: parse_env_u64("DB_STATEMENT_TIMEOUT_MS")
                .unwrap_or(DEFAULT_DB_STATEMENT_TIMEOUT_MS),
            lock_timeout_ms: parse_env_u64("DB_LOCK_TIMEOUT_MS")
                .unwrap_or(DEFAULT_DB_LOCK_TIMEOUT_MS),
            idle_in_tx_timeout_ms: parse_env_u64("DB_IDLE_IN_TX_TIMEOUT_MS")
                .unwrap_or(DEFAULT_DB_IDLE_IN_TX_TIMEOUT_MS),
        };
        raw.validated()
    }

    /// Clamps every pool size and timeout parameter into safe, non-zero bounded intervals.
    /// Guarantees PostgreSQL timeouts can never be `0` (which disables timeouts in PostgreSQL).
    pub fn validated(self) -> Self {
        let max_connections = self
            .max_connections
            .clamp(MIN_DB_MAX_CONNECTIONS, MAX_DB_MAX_CONNECTIONS);
        let min_connections = self.min_connections.min(max_connections);
        let acquire_timeout_ms = self
            .acquire_timeout_ms
            .clamp(MIN_DB_ACQUIRE_TIMEOUT_MS, MAX_DB_ACQUIRE_TIMEOUT_MS);
        let idle_timeout_secs = self
            .idle_timeout_secs
            .clamp(MIN_DB_IDLE_TIMEOUT_SECS, MAX_DB_IDLE_TIMEOUT_SECS);
        let max_lifetime_secs = self
            .max_lifetime_secs
            .clamp(MIN_DB_MAX_LIFETIME_SECS, MAX_DB_MAX_LIFETIME_SECS)
            .max(idle_timeout_secs);
        let statement_timeout_ms = self
            .statement_timeout_ms
            .clamp(MIN_DB_STATEMENT_TIMEOUT_MS, MAX_DB_STATEMENT_TIMEOUT_MS);
        let lock_timeout_ms = self
            .lock_timeout_ms
            .clamp(MIN_DB_LOCK_TIMEOUT_MS, MAX_DB_LOCK_TIMEOUT_MS)
            .min(statement_timeout_ms);
        let idle_in_tx_timeout_ms = self
            .idle_in_tx_timeout_ms
            .clamp(MIN_DB_IDLE_IN_TX_TIMEOUT_MS, MAX_DB_IDLE_IN_TX_TIMEOUT_MS);

        Self {
            max_connections,
            min_connections,
            acquire_timeout_ms,
            idle_timeout_secs,
            max_lifetime_secs,
            statement_timeout_ms,
            lock_timeout_ms,
            idle_in_tx_timeout_ms,
        }
    }

    fn build_pool_options(&self) -> PgPoolOptions {
        let cfg = self.validated();
        let stmt_timeout = format!("{}ms", cfg.statement_timeout_ms);
        let lock_timeout = format!("{}ms", cfg.lock_timeout_ms);
        let idle_tx_timeout = format!("{}ms", cfg.idle_in_tx_timeout_ms);

        PgPoolOptions::new()
            .max_connections(cfg.max_connections)
            .min_connections(cfg.min_connections)
            .acquire_timeout(Duration::from_millis(cfg.acquire_timeout_ms))
            .idle_timeout(Some(Duration::from_secs(cfg.idle_timeout_secs)))
            .max_lifetime(Some(Duration::from_secs(cfg.max_lifetime_secs)))
            .test_before_acquire(true)
            .after_connect(move |conn, _meta| {
                let stmt_timeout = stmt_timeout.clone();
                let lock_timeout = lock_timeout.clone();
                let idle_tx_timeout = idle_tx_timeout.clone();
                Box::pin(async move {
                    conn.execute(
                        sqlx::query(
                            r#"
                            SELECT
                                set_config('statement_timeout', $1, false),
                                set_config('lock_timeout', $2, false),
                                set_config('idle_in_transaction_session_timeout', $3, false),
                                set_config('application_name', $4, false)
                            "#,
                        )
                        .bind(&stmt_timeout)
                        .bind(&lock_timeout)
                        .bind(&idle_tx_timeout)
                        .bind(DB_APPLICATION_NAME),
                    )
                    .await?;
                    Ok(())
                })
            })
    }
}

fn parse_connect_options_sanitized(database_url: &str) -> Result<PgConnectOptions, ApiError> {
    let trimmed = database_url.trim();
    if trimmed.is_empty() {
        return Err(ApiError::Internal(
            "database connection URL is empty".to_string(),
        ));
    }
    if !(trimmed.starts_with("postgres://") || trimmed.starts_with("postgresql://")) {
        return Err(ApiError::Internal(
            "database connection URL must use postgres:// or postgresql:// scheme".to_string(),
        ));
    }
    PgConnectOptions::from_str(trimmed)
        .map_err(|_| ApiError::Internal("invalid database connection configuration".to_string()))
}

/// Connects a hardened PostgreSQL pool without leaking `DATABASE_URL` on failure.
pub async fn connect_pg_pool(database_url: &str, config: DbPoolConfig) -> Result<PgPool, ApiError> {
    let connect_opts = parse_connect_options_sanitized(database_url)?;
    let pool_opts = config.build_pool_options();
    pool_opts.connect_with(connect_opts).await.map_err(|_| {
        ApiError::ServiceUnavailable("failed to connect to PostgreSQL pool".to_string())
    })
}

/// Builds a lazy hardened PostgreSQL pool (connects on first acquire) with sanitized options.
pub fn connect_pg_pool_lazy(database_url: &str, config: DbPoolConfig) -> Result<PgPool, ApiError> {
    let connect_opts = parse_connect_options_sanitized(database_url)?;
    let pool_opts = config.build_pool_options();
    Ok(pool_opts.connect_lazy_with(connect_opts))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pool_config_clamps_zero_and_oversized_values_to_safe_non_zero_bounds() {
        let unsafe_cfg = DbPoolConfig {
            max_connections: 0,
            min_connections: 999,
            acquire_timeout_ms: 0,
            idle_timeout_secs: 0,
            max_lifetime_secs: 1,
            statement_timeout_ms: 0,
            lock_timeout_ms: 999_999,
            idle_in_tx_timeout_ms: 0,
        }
        .validated();

        assert_eq!(unsafe_cfg.max_connections, MIN_DB_MAX_CONNECTIONS);
        assert_eq!(unsafe_cfg.min_connections, MIN_DB_MAX_CONNECTIONS);
        assert_eq!(unsafe_cfg.acquire_timeout_ms, MIN_DB_ACQUIRE_TIMEOUT_MS);
        assert_eq!(unsafe_cfg.idle_timeout_secs, MIN_DB_IDLE_TIMEOUT_SECS);
        assert!(unsafe_cfg.max_lifetime_secs >= unsafe_cfg.idle_timeout_secs);
        assert_eq!(unsafe_cfg.statement_timeout_ms, MIN_DB_STATEMENT_TIMEOUT_MS);
        assert_eq!(unsafe_cfg.lock_timeout_ms, unsafe_cfg.statement_timeout_ms);
        assert_eq!(
            unsafe_cfg.idle_in_tx_timeout_ms,
            MIN_DB_IDLE_IN_TX_TIMEOUT_MS
        );
    }

    #[test]
    fn invalid_database_url_never_leaks_credentials_in_error_output() {
        for bad_url in [
            "not-a-scheme://syn_secret_user:syn_SuperSecretPass99@127.0.0.1:5432/db",
            "postgres://syn_secret_user:syn_SuperSecretPass99@127.0.0.1:notaport/db",
            "   ",
        ] {
            let err = connect_pg_pool_lazy(bad_url, DbPoolConfig::default())
                .expect_err("invalid URL must fail");
            let display = format!("{err} {err:?}");
            assert!(!display.contains("syn_secret_user"));
            assert!(!display.contains("syn_SuperSecretPass99"));
        }
    }
}
