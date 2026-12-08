use std::error::Error;
use std::process::ExitCode;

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

async fn run() -> Result<(), Box<dyn Error>> {
    let config = Config::from_env()?;
    let pool = azit_db::connect(&config.database_url).await?;
    azit_db::MIGRATOR.run(&pool).await?;
    let app = internal_router(AppState { pool });

    let listener = TcpListener::bind(config.internal_addr).await?;
    tracing::info!(addr = %config.internal_addr, "internal listener started");
    axum::serve(listener, app)
        .with_graceful_shutdown(shutdown_signal())
        .await?;
    Ok(())
}

async fn shutdown_signal() {
    if let Err(err) = tokio::signal::ctrl_c().await {
        tracing::error!(error = %err, "failed to listen for shutdown signal");
    }
}
