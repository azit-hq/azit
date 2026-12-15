use sqlx::PgPool;

use azit_catalog::{CatalogError, export, import};

const HEADER: &str = "key,name,description,spot,grade,min_length,max_length,price_per_cm_milli,weight,length_exponent,variant_of,is_junk,steals\n";

async fn run_import(pool: &PgPool, csv: &str) -> Result<azit_catalog::ImportSummary, CatalogError> {
    let mut tx = pool.begin().await.unwrap();
    let result = import(&mut tx, csv.as_bytes()).await;
    if result.is_ok() {
        tx.commit().await.unwrap();
    }
    result
}

#[sqlx::test(migrator = "azit_db::MIGRATOR")]
async fn import_adds_updates_and_exports_round_trip(pool: PgPool) {
    let csv = format!(
        "{HEADER}carp,붕어,\"강에 사는 물고기.\n흔하다.\",river,common,100,500,12000,100,,,false,false\n\
         golden_carp,금붕어,,river,rare,100,500,12000,50,,carp,false,false\n"
    );

    let summary = run_import(&pool, &csv).await.unwrap();
    assert_eq!((summary.added, summary.updated), (2, 0));

    let again = csv.replace("12000,100", "13000,100");
    let summary = run_import(&pool, &again).await.unwrap();
    assert_eq!((summary.added, summary.updated), (0, 2));

    let mut out = Vec::new();
    let mut conn = pool.acquire().await.unwrap();
    assert_eq!(export(&mut conn, &mut out).await.unwrap(), 2);
    let text = String::from_utf8(out).unwrap();
    assert!(text.contains("golden_carp,금붕어,,river,rare,100,500,12000,50,,carp,false,false"));
    assert!(text.contains("13000,100"));
}

#[sqlx::test(migrator = "azit_db::MIGRATOR")]
async fn import_accepts_variant_listed_before_its_origin(pool: PgPool) {
    let csv = format!(
        "{HEADER}golden_carp,금붕어,,river,rare,100,500,12000,50,,carp,false,false\n\
         carp,붕어,,river,common,100,500,12000,100,,,false,false\n"
    );

    let summary = run_import(&pool, &csv).await.unwrap();

    assert_eq!(summary.added, 2);
}

#[sqlx::test(migrator = "azit_db::MIGRATOR")]
async fn import_rejects_bad_rows_with_line_number_and_changes_nothing(pool: PgPool) {
    let csv = format!(
        "{HEADER}carp,붕어,,river,common,100,500,12000,100,,,false,false\n\
         bad,나쁨,,river,godlike,100,500,12000,100,,,false,false\n"
    );

    let error = run_import(&pool, &csv).await.unwrap_err();

    assert!(
        error
            .to_string()
            .starts_with("line 3 (bad): grade must be one of")
    );
    let count: i64 = sqlx::query_scalar("SELECT count(*) FROM fish_species")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(count, 0);
}

#[sqlx::test(migrator = "azit_db::MIGRATOR")]
async fn import_rejects_unknown_spot_and_rolls_back(pool: PgPool) {
    let csv = format!("{HEADER}carp,붕어,,nowhere,common,100,500,12000,100,,,false,false\n");

    let error = run_import(&pool, &csv).await.unwrap_err();

    assert!(error.to_string().contains("unknown spot"), "{error}");
}
