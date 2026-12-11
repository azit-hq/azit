use sqlx::PgConnection;

/// 운영 설정 한 줄
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Setting {
    pub key: String,
    pub value: String,
}

/// 저장된 운영 설정을 모두 읽습니다.
pub async fn load_all(conn: &mut PgConnection) -> Result<Vec<Setting>, sqlx::Error> {
    sqlx::query_as!(Setting, "SELECT key, value FROM platform_settings")
        .fetch_all(conn)
        .await
}

/// 설정 값을 저장합니다. 이미 있으면 덮어씁니다.
pub async fn upsert(conn: &mut PgConnection, key: &str, value: &str) -> Result<(), sqlx::Error> {
    sqlx::query!(
        "INSERT INTO platform_settings (key, value) VALUES ($1, $2)
         ON CONFLICT (key) DO UPDATE SET value = EXCLUDED.value",
        key,
        value
    )
    .execute(conn)
    .await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use sqlx::PgPool;

    use azit_core::settings::{
        CHECKIN_BONUS, CheckinSettings, CoinflipSettings, CurrencySettings, IdempotencySettings,
        LedgerSettings, TransferSettings,
    };

    use azit_core::fishing_settings::FishingSettings;

    use super::*;

    fn entries(rows: &[Setting]) -> impl Iterator<Item = (&str, &str)> {
        rows.iter().map(|s| (s.key.as_str(), s.value.as_str()))
    }

    fn parse(rows: &[Setting]) -> CheckinSettings {
        CheckinSettings::from_entries(entries(rows)).unwrap()
    }

    #[sqlx::test]
    async fn seeded_values_match_code_defaults(pool: PgPool) {
        let mut conn = pool.acquire().await.unwrap();
        let rows = load_all(&mut conn).await.unwrap();
        assert!(!rows.is_empty());
        assert_eq!(parse(&rows), CheckinSettings::default());
        assert_eq!(
            CoinflipSettings::from_entries(entries(&rows)),
            Ok(CoinflipSettings::default())
        );
        assert_eq!(
            CurrencySettings::from_entries(entries(&rows)),
            Ok(CurrencySettings::default())
        );
        assert_eq!(
            TransferSettings::from_entries(entries(&rows)),
            Ok(TransferSettings::default())
        );
        assert_eq!(
            LedgerSettings::from_entries(entries(&rows)),
            Ok(LedgerSettings::default())
        );
        assert_eq!(
            IdempotencySettings::from_entries(entries(&rows)),
            Ok(IdempotencySettings::default())
        );
        assert_eq!(
            FishingSettings::from_entries(entries(&rows)),
            Ok(FishingSettings::default())
        );
    }

    #[sqlx::test]
    async fn upsert_overrides_value(pool: PgPool) {
        let mut conn = pool.acquire().await.unwrap();
        upsert(&mut conn, CHECKIN_BONUS, "7").await.unwrap();
        upsert(&mut conn, "new.key", "x").await.unwrap();

        let rows = load_all(&mut conn).await.unwrap();
        assert_eq!(parse(&rows).reward.bonus, 7);
        assert!(rows.iter().any(|s| s.key == "new.key" && s.value == "x"));
    }

    #[sqlx::test]
    async fn rejects_malformed_keys(pool: PgPool) {
        let mut conn = pool.acquire().await.unwrap();
        assert!(upsert(&mut conn, "Bad Key", "1").await.is_err());
    }

    #[sqlx::test]
    async fn update_touches_updated_at(pool: PgPool) {
        let mut conn = pool.acquire().await.unwrap();
        sqlx::query("UPDATE platform_settings SET updated_at = 'epoch' WHERE key = $1")
            .bind(CHECKIN_BONUS)
            .execute(&mut *conn)
            .await
            .unwrap();
        let touched: bool = sqlx::query_scalar(
            "SELECT updated_at > 'epoch'::timestamptz FROM platform_settings WHERE key = $1",
        )
        .bind(CHECKIN_BONUS)
        .fetch_one(&mut *conn)
        .await
        .unwrap();
        assert!(touched);
    }
}
