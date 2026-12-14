use chrono::{DateTime, NaiveDate, Utc};
use sqlx::PgConnection;

use azit_core::checkin::{checkin_day, next_day_start};
use azit_core::fishing_settings::FishingSettings;
use azit_core::settings::{
    AdminSettings, CheckinSettings, CoinflipSettings, CurrencySettings, IdempotencySettings,
    LedgerSettings, TransferSettings,
};
use azit_db::settings::{self, Setting};

use crate::error::ApiError;

// 운영 설정은 요청마다 DB에서 읽습니다. DB 툴로 값을 바꾸면 재시작 없이 다음 요청부터 반영됩니다.

pub(crate) async fn checkin(conn: &mut PgConnection) -> Result<CheckinSettings, ApiError> {
    let rows = settings::load_all(conn).await?;
    Ok(CheckinSettings::from_entries(entries(&rows))?)
}

pub(crate) async fn coinflip(conn: &mut PgConnection) -> Result<CoinflipSettings, ApiError> {
    let rows = settings::load_all(conn).await?;
    Ok(CoinflipSettings::from_entries(entries(&rows))?)
}

pub(crate) async fn currency(conn: &mut PgConnection) -> Result<CurrencySettings, ApiError> {
    let rows = settings::load_all(conn).await?;
    Ok(CurrencySettings::from_entries(entries(&rows))?)
}

pub(crate) async fn transfer(conn: &mut PgConnection) -> Result<TransferSettings, ApiError> {
    let rows = settings::load_all(conn).await?;
    Ok(TransferSettings::from_entries(entries(&rows))?)
}

pub(crate) async fn ledger(conn: &mut PgConnection) -> Result<LedgerSettings, ApiError> {
    let rows = settings::load_all(conn).await?;
    Ok(LedgerSettings::from_entries(entries(&rows))?)
}

pub(crate) async fn idempotency(conn: &mut PgConnection) -> Result<IdempotencySettings, ApiError> {
    let rows = settings::load_all(conn).await?;
    Ok(IdempotencySettings::from_entries(entries(&rows))?)
}

pub(crate) async fn admin(conn: &mut PgConnection) -> Result<AdminSettings, ApiError> {
    let rows = settings::load_all(conn).await?;
    Ok(AdminSettings::from_entries(entries(&rows))?)
}

pub(crate) async fn fishing(conn: &mut PgConnection) -> Result<FishingSettings, ApiError> {
    let rows = settings::load_all(conn).await?;
    Ok(FishingSettings::from_entries(entries(&rows))?)
}

/// 출석과 같은 하루 경계로 오늘 날짜를 구합니다.
pub(crate) async fn today(
    conn: &mut PgConnection,
    now: DateTime<Utc>,
) -> Result<NaiveDate, ApiError> {
    Ok(checkin_day(now, checkin(conn).await?.day_offset))
}

/// 출석과 같은 하루 경계로 오늘 날짜와 다음 날이 시작되는 시각을 구합니다.
pub(crate) async fn day_bounds(
    conn: &mut PgConnection,
    now: DateTime<Utc>,
) -> Result<(NaiveDate, DateTime<Utc>), ApiError> {
    let offset = checkin(conn).await?.day_offset;
    Ok((checkin_day(now, offset), next_day_start(now, offset)))
}

fn entries(rows: &[Setting]) -> impl Iterator<Item = (&str, &str)> {
    rows.iter().map(|s| (s.key.as_str(), s.value.as_str()))
}
