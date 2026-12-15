use std::fs::File;
use std::io::{self, BufWriter};
use std::process::ExitCode;

use sqlx::{Connection, PgConnection};

use azit_catalog::{export, import};

const USAGE: &str = "usage:
  azit-catalog import <file.csv> [--dry-run]
  azit-catalog export [file.csv]
DATABASE_URL must point at the database.";

#[tokio::main]
async fn main() -> ExitCode {
    let _ = dotenvy::dotenv();
    match run().await {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => {
            eprintln!("{message}");
            ExitCode::FAILURE
        }
    }
}

async fn run() -> Result<(), String> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let url = std::env::var("DATABASE_URL").map_err(|_| "DATABASE_URL is not set".to_string())?;
    match args
        .iter()
        .map(String::as_str)
        .collect::<Vec<_>>()
        .as_slice()
    {
        ["import", path] => import_file(&url, path, false).await,
        ["import", path, "--dry-run"] | ["import", "--dry-run", path] => {
            import_file(&url, path, true).await
        }
        ["export"] => export_to(&url, None).await,
        ["export", path] => export_to(&url, Some(path)).await,
        _ => Err(USAGE.to_string()),
    }
}

async fn import_file(url: &str, path: &str, dry_run: bool) -> Result<(), String> {
    let file = File::open(path).map_err(|e| format!("cannot open {path}: {e}"))?;
    let mut conn = connect(url).await?;
    let mut tx = conn.begin().await.map_err(|e| e.to_string())?;
    let summary = import(&mut tx, file).await.map_err(|e| e.to_string())?;
    if dry_run {
        tx.rollback().await.map_err(|e| e.to_string())?;
        println!(
            "dry run: would add {}, update {}",
            summary.added, summary.updated
        );
    } else {
        tx.commit().await.map_err(|e| e.to_string())?;
        println!("added {}, updated {}", summary.added, summary.updated);
    }
    Ok(())
}

async fn export_to(url: &str, path: Option<&str>) -> Result<(), String> {
    let mut conn = connect(url).await?;
    let count = match path {
        Some(path) => {
            let file = File::create(path).map_err(|e| format!("cannot create {path}: {e}"))?;
            export(&mut conn, BufWriter::new(file)).await
        }
        None => export(&mut conn, io::stdout().lock()).await,
    }
    .map_err(|e| e.to_string())?;
    eprintln!("exported {count} species");
    Ok(())
}

async fn connect(url: &str) -> Result<PgConnection, String> {
    PgConnection::connect(url)
        .await
        .map_err(|e| format!("cannot connect: {e}"))
}
