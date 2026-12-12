use std::error::Error;
use std::io::{Read, Write};
use std::net::{Ipv4Addr, Ipv6Addr, SocketAddr, TcpStream};
use std::process::ExitCode;
use std::time::Duration;

use sqlx::PgPool;
use tokio::net::TcpListener;
use tracing_subscriber::EnvFilter;

use azit_api::config::Config;
use azit_api::internal_router;
use azit_api::state::AppState;
use azit_core::settings::IdempotencySettings;

#[tokio::main]
async fn main() -> ExitCode {
    if std::env::args().nth(1).as_deref() == Some(HEALTHCHECK_COMMAND) {
        return healthcheck();
    }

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
const HEALTHCHECK_COMMAND: &str = "healthcheck";
const HEALTHCHECK_TIMEOUT: Duration = Duration::from_secs(3);
/// "HTTP/1.1 200"의 길이입니다.
const STATUS_LINE_PREFIX: usize = 12;

async fn run() -> Result<(), Box<dyn Error>> {
    let config = Config::from_env()?;
    let defaults = azit_api::defaults::load(&config.settings_defaults)?;
    let pool = azit_db::connect(&config.database_url).await?;
    azit_db::MIGRATOR.run(&pool).await?;
    azit_api::defaults::sync(&pool, &defaults).await?;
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
        match purge_expired(&pool).await {
            Ok(0) => {}
            Ok(count) => tracing::info!(count, "expired idempotency keys purged"),
            Err(err) => tracing::warn!(error = %err, "failed to purge expired idempotency keys"),
        }
    }
}

/// 운영 설정의 보존 기간으로 멱등키를 지웁니다. 설정이 잘못되면 지우지 않습니다.
async fn purge_expired(pool: &PgPool) -> Result<u64, Box<dyn Error>> {
    let mut conn = pool.acquire().await?;
    let rows = azit_db::settings::load_all(&mut conn).await?;
    drop(conn);
    let entries = rows.iter().map(|s| (s.key.as_str(), s.value.as_str()));
    let retention_hours = IdempotencySettings::from_entries(entries)?.retention_hours;
    Ok(azit_db::idempotency::purge_expired(pool, retention_hours).await?)
}

/// Ctrl+C 또는 SIGTERM(`docker stop`)을 받으면 끝납니다.
async fn shutdown_signal() {
    let ctrl_c = async {
        if let Err(err) = tokio::signal::ctrl_c().await {
            tracing::error!(error = %err, "failed to listen for ctrl-c");
            std::future::pending::<()>().await;
        }
    };

    #[cfg(unix)]
    let terminate = async {
        use tokio::signal::unix::{SignalKind, signal};
        match signal(SignalKind::terminate()) {
            Ok(mut sigterm) => {
                sigterm.recv().await;
            }
            Err(err) => {
                tracing::error!(error = %err, "failed to listen for SIGTERM");
                std::future::pending::<()>().await;
            }
        }
    };
    #[cfg(not(unix))]
    let terminate = std::future::pending::<()>();

    tokio::select! {
        () = ctrl_c => {}
        () = terminate => {}
    }
    tracing::info!("shutdown signal received");
}

/// 컨테이너 healthcheck: 같은 컨테이너의 internal 리스너에서 `/ready`가 200이면 성공합니다.
/// 런타임 이미지에 curl이 없어 바이너리가 직접 확인합니다.
fn healthcheck() -> ExitCode {
    match probe_ready() {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::FAILURE,
        Err(err) => {
            eprintln!("healthcheck failed: {err}");
            ExitCode::FAILURE
        }
    }
}

fn probe_ready() -> Result<bool, Box<dyn Error>> {
    let mut addr: SocketAddr = Config::from_env()?.internal_addr;
    if addr.ip().is_unspecified() {
        addr.set_ip(match addr {
            SocketAddr::V4(_) => Ipv4Addr::LOCALHOST.into(),
            SocketAddr::V6(_) => Ipv6Addr::LOCALHOST.into(),
        });
    }

    let mut stream = TcpStream::connect_timeout(&addr, HEALTHCHECK_TIMEOUT)?;
    stream.set_read_timeout(Some(HEALTHCHECK_TIMEOUT))?;
    stream.write_all(
        b"GET /ready HTTP/1.1
Host: localhost
Connection: close

",
    )?;
    let mut status_line = [0; STATUS_LINE_PREFIX];
    stream.read_exact(&mut status_line)?;
    Ok(status_line.ends_with(b" 200"))
}
