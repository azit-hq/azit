use std::error::Error;
use std::process::ExitCode;
use std::time::Duration;

use sqlx::PgPool;
use tokio::net::TcpListener;
use tracing_subscriber::EnvFilter;

use azit_api::config::Config;
use azit_api::internal_router;
use azit_api::state::AppState;

#[tokio::main]
async fn main() -> ExitCode {
    #[cfg(debug_assertions)]
    let _ = dotenvy::dotenv();

    tracing_subscriber::fmt()
        .with_env_filter(
            EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new(DEFAULT_LOG)),
        )
        .init();

    match run().await {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            tracing::error!(error = %err, "failed to start server");
            ExitCode::FAILURE
        }
    }
}

const DEFAULT_LOG: &str = "info";
const PURGE_INTERVAL: Duration = Duration::from_secs(60 * 60);

async fn run() -> Result<(), Box<dyn Error>> {
    let config = Config::from_env()?;
    let pool = azit_db::connect(&config.database_url).await?;
    azit_db::MIGRATOR.run(&pool).await?;
    tokio::spawn(purge_idempotency_keys(pool.clone()));
    let app = internal_router(AppState {
        pool,
        service_key: config.service_key.into(),
    });

    let listener = TcpListener::bind(config.internal_addr).await?;
    tracing::info!(addr = %config.internal_addr, "internal listener started");
    axum::serve(listener, app)
        .with_graceful_shutdown(shutdown_signal())
        .await?;
    Ok(())
}

/// 보존 기간이 지난 멱등키를 주기적으로 지웁니다.
async fn purge_idempotency_keys(pool: PgPool) {
    let mut interval = tokio::time::interval(PURGE_INTERVAL);
    loop {
        interval.tick().await;
        match azit_db::idempotency::purge_expired(&pool).await {
            Ok(0) => {}
            Ok(count) => tracing::info!(count, "expired idempotency keys purged"),
            Err(err) => tracing::warn!(error = %err, "failed to purge expired idempotency keys"),
        }
    }
}

async fn shutdown_signal() {
    if let Err(err) = tokio::signal::ctrl_c().await {
        tracing::error!(error = %err, "failed to listen for shutdown signal");
    }
}
