use chrono::{DateTime, Utc};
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

/// 설명과 수정 시각까지 포함한 운영 설정 한 줄
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SettingDetail {
    pub key: String,
    pub value: String,
    pub description: String,
    pub updated_at: DateTime<Utc>,
}

/// 저장된 운영 설정을 키 순서로 모두 읽습니다.
pub async fn list_details(conn: &mut PgConnection) -> Result<Vec<SettingDetail>, sqlx::Error> {
    sqlx::query_as!(
        SettingDetail,
        "SELECT key, value, description, updated_at FROM platform_settings ORDER BY key"
    )
    .fetch_all(conn)
    .await
}

/// 설정이 없을 때만 저장합니다. 저장했으면 `true`를 돌려줍니다.
pub async fn insert_if_absent(
    conn: &mut PgConnection,
    key: &str,
    value: &str,
) -> Result<bool, sqlx::Error> {
    let result = sqlx::query!(
        "INSERT INTO platform_settings (key, value) VALUES ($1, $2)
         ON CONFLICT (key) DO NOTHING",
        key,
        value
    )
    .execute(conn)
    .await?;
    Ok(result.rows_affected() == 1)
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

    use azit_core::settings::{CHECKIN_BONUS, CheckinSettings};

    use super::*;

    fn entries(rows: &[Setting]) -> impl Iterator<Item = (&str, &str)> {
        rows.iter().map(|s| (s.key.as_str(), s.value.as_str()))
    }

    fn value_of<'a>(rows: &'a [Setting], key: &str) -> Option<&'a str> {
        rows.iter().find(|s| s.key == key).map(|s| s.value.as_str())
    }

    #[sqlx::test]
    async fn upsert_overrides_value(pool: PgPool) {
        let mut conn = pool.acquire().await.unwrap();
        upsert(&mut conn, CHECKIN_BONUS, "7").await.unwrap();
        upsert(&mut conn, "new.key", "x").await.unwrap();

        let rows = load_all(&mut conn).await.unwrap();
        let checkin = CheckinSettings::from_entries(entries(&rows)).unwrap();
        assert_eq!(checkin.reward.bonus, 7);
        assert_eq!(value_of(&rows, "new.key"), Some("x"));
    }

    #[sqlx::test]
    async fn insert_if_absent_keeps_stored_value(pool: PgPool) {
        let mut conn = pool.acquire().await.unwrap();
        upsert(&mut conn, CHECKIN_BONUS, "7").await.unwrap();

        assert!(
            !insert_if_absent(&mut conn, CHECKIN_BONUS, "9")
                .await
                .unwrap()
        );
        assert!(insert_if_absent(&mut conn, "new.key", "x").await.unwrap());

        let rows = load_all(&mut conn).await.unwrap();
        assert_eq!(value_of(&rows, CHECKIN_BONUS), Some("7"));
        assert_eq!(value_of(&rows, "new.key"), Some("x"));
    }

    #[sqlx::test]
    async fn list_details_is_sorted_by_key(pool: PgPool) {
        let mut conn = pool.acquire().await.unwrap();
        upsert(&mut conn, "a.first", "1").await.unwrap();

        let rows = list_details(&mut conn).await.unwrap();
        assert_eq!(rows[0].key, "a.first");
        assert!(rows.windows(2).all(|w| w[0].key < w[1].key));
        assert!(rows.iter().any(|s| s.key == CHECKIN_BONUS));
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
