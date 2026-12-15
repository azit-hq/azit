use std::collections::HashSet;
use std::fmt;
use std::io::{Read, Write};

use serde::{Deserialize, Serialize};
use sqlx::PgConnection;

/// 어종 CSV 한 줄입니다. 길이는 0.1cm, 가격은 1cm당 가격 × 1000 단위로 DB 값 그대로입니다.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, sqlx::FromRow)]
pub struct FishRow {
    pub key: String,
    pub name: String,
    #[serde(default)]
    pub description: String,
    pub spot: String,
    pub grade: String,
    pub min_length: i32,
    pub max_length: i32,
    pub price_per_cm_milli: i64,
    #[serde(default = "default_weight")]
    pub weight: i32,
    /// 비우면 운영 설정의 기본 지수를 씁니다.
    #[serde(default)]
    pub length_exponent: Option<i32>,
    /// 변종이면 원본 어종의 key입니다.
    #[serde(default)]
    pub variant_of: Option<String>,
    #[serde(default)]
    pub is_junk: bool,
    #[serde(default)]
    pub steals: bool,
}

/// 가져오기 결과 개수입니다.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct ImportSummary {
    pub added: usize,
    pub updated: usize,
}

/// 가져오기 실패 사유입니다. `line`은 헤더를 1로 센 CSV 줄 번호입니다.
#[derive(Debug)]
pub enum CatalogError {
    Csv(csv::Error),
    Invalid {
        line: usize,
        key: String,
        reason: String,
    },
    Db {
        line: usize,
        key: String,
        source: sqlx::Error,
    },
    Sql(sqlx::Error),
}

impl fmt::Display for CatalogError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Csv(e) => write!(f, "csv error: {e}"),
            Self::Invalid { line, key, reason } => {
                write!(f, "line {line} ({key}): {reason}")
            }
            Self::Db { line, key, source } => write!(f, "line {line} ({key}): {source}"),
            Self::Sql(e) => write!(f, "database error: {e}"),
        }
    }
}

impl std::error::Error for CatalogError {}

impl From<sqlx::Error> for CatalogError {
    fn from(e: sqlx::Error) -> Self {
        Self::Sql(e)
    }
}

impl From<csv::Error> for CatalogError {
    fn from(e: csv::Error) -> Self {
        Self::Csv(e)
    }
}

/// CSV를 읽고 검사한 뒤 같은 key의 어종은 고치고 없는 어종은 추가합니다.
/// 파일에 없는 어종은 건드리지 않습니다. 호출하는 쪽이 트랜잭션을 확정하거나 되돌립니다.
pub async fn import<R: Read>(
    conn: &mut PgConnection,
    reader: R,
) -> Result<ImportSummary, CatalogError> {
    let rows = parse(reader)?;
    let mut summary = ImportSummary::default();
    for (line, row) in &rows {
        validate(row, &rows).map_err(|reason| CatalogError::Invalid {
            line: *line,
            key: row.key.clone(),
            reason,
        })?;
    }
    for (line, row) in sorted_for_insert(&rows) {
        let inserted = upsert(conn, row).await.map_err(|source| CatalogError::Db {
            line,
            key: row.key.clone(),
            source,
        })?;
        if inserted {
            summary.added += 1;
        } else {
            summary.updated += 1;
        }
    }
    Ok(summary)
}

/// 지금 DB에 있는 모든 어종을 key 순서로 CSV에 씁니다.
pub async fn export<W: Write>(conn: &mut PgConnection, writer: W) -> Result<usize, CatalogError> {
    let rows = fetch_all(conn).await?;
    let mut out = csv::Writer::from_writer(writer);
    for row in &rows {
        out.serialize(row)?;
    }
    out.flush().map_err(csv::Error::from)?;
    Ok(rows.len())
}

pub fn parse<R: Read>(reader: R) -> Result<Vec<(usize, FishRow)>, CatalogError> {
    let mut rows = Vec::new();
    let mut csv = csv::ReaderBuilder::new()
        .trim(csv::Trim::All)
        .from_reader(reader);
    for (index, record) in csv.deserialize::<FishRow>().enumerate() {
        let mut row = record?;
        row.variant_of = row.variant_of.filter(|key| !key.is_empty());
        rows.push((index + 2, row));
    }
    Ok(rows)
}

const GRADES: [&str; 6] = ["common", "uncommon", "rare", "epic", "legendary", "mythic"];

fn default_weight() -> i32 {
    100
}

fn validate(row: &FishRow, rows: &[(usize, FishRow)]) -> Result<(), String> {
    if !is_key(&row.key) {
        return Err("key must match [a-z0-9_]{1,64}".into());
    }
    if row.name.is_empty() || row.name.chars().count() > 100 {
        return Err("name must be 1 to 100 characters".into());
    }
    if row.description.chars().count() > 1000 {
        return Err("description must be at most 1000 characters".into());
    }
    if !GRADES.contains(&row.grade.as_str()) {
        return Err(format!("grade must be one of {}", GRADES.join(", ")));
    }
    if row.min_length <= 0 || row.min_length > row.max_length {
        return Err("lengths must satisfy 0 < min_length <= max_length".into());
    }
    if row.price_per_cm_milli < 0 || row.weight < 0 {
        return Err("price_per_cm_milli and weight must not be negative".into());
    }
    if row.length_exponent.is_some_and(|k| !(1..=5).contains(&k)) {
        return Err("length_exponent must be between 1 and 5".into());
    }
    if let Some(origin) = &row.variant_of
        && origin == &row.key
    {
        return Err("variant_of must not point at itself".into());
    }
    if rows
        .iter()
        .filter(|(_, other)| other.key == row.key)
        .count()
        > 1
    {
        return Err("duplicate key in file".into());
    }
    Ok(())
}

fn is_key(key: &str) -> bool {
    (1..=64).contains(&key.len())
        && key
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
}

/// 변종이 원본보다 먼저 들어가지 않도록 원본이 파일 안에 있으면 원본을 앞에 둡니다.
fn sorted_for_insert(rows: &[(usize, FishRow)]) -> Vec<(usize, &FishRow)> {
    let in_file: HashSet<&str> = rows.iter().map(|(_, r)| r.key.as_str()).collect();
    let mut sorted: Vec<_> = rows.iter().map(|(line, row)| (*line, row)).collect();
    sorted.sort_by_key(|(_, row)| {
        row.variant_of
            .as_deref()
            .is_some_and(|origin| in_file.contains(origin))
    });
    sorted
}

/// 새로 추가했으면 true, 고쳤으면 false입니다.
async fn upsert(conn: &mut PgConnection, row: &FishRow) -> Result<bool, sqlx::Error> {
    let item_id: i64 = sqlx::query_scalar(
        "INSERT INTO items (key, name, description) VALUES ($1, $2, $3)
         ON CONFLICT (key) DO UPDATE
             SET name = EXCLUDED.name, description = EXCLUDED.description, is_active = TRUE
         RETURNING id",
    )
    .bind(&row.key)
    .bind(&row.name)
    .bind(&row.description)
    .fetch_one(&mut *conn)
    .await?;
    let inserted: Option<bool> = sqlx::query_scalar(
        "INSERT INTO fish_species
             (item_id, spot_id, grade, min_length, max_length, price_per_cm_milli, weight,
              length_exponent, variant_of, is_junk, steals)
         SELECT $1, s.id, $3, $4, $5, $6, $7, $8, o.id, $10, $11
         FROM fishing_spots s
         LEFT JOIN items o ON o.key = $9
         WHERE s.key = $2 AND ($9::TEXT IS NULL OR o.id IS NOT NULL)
         ON CONFLICT (item_id) DO UPDATE SET
             spot_id = EXCLUDED.spot_id, grade = EXCLUDED.grade,
             min_length = EXCLUDED.min_length, max_length = EXCLUDED.max_length,
             price_per_cm_milli = EXCLUDED.price_per_cm_milli, weight = EXCLUDED.weight,
             length_exponent = EXCLUDED.length_exponent, variant_of = EXCLUDED.variant_of,
             is_junk = EXCLUDED.is_junk, steals = EXCLUDED.steals
         RETURNING (xmax = 0)",
    )
    .bind(item_id)
    .bind(&row.spot)
    .bind(&row.grade)
    .bind(row.min_length)
    .bind(row.max_length)
    .bind(row.price_per_cm_milli)
    .bind(row.weight)
    .bind(row.length_exponent)
    .bind(&row.variant_of)
    .bind(row.is_junk)
    .bind(row.steals)
    .fetch_optional(&mut *conn)
    .await?;
    inserted.ok_or_else(|| sqlx::Error::Protocol("unknown spot or variant_of origin".into()))
}

async fn fetch_all(conn: &mut PgConnection) -> Result<Vec<FishRow>, sqlx::Error> {
    sqlx::query_as(
        "SELECT i.key, i.name, i.description, s.key AS spot, f.grade, f.min_length, f.max_length,
                f.price_per_cm_milli, f.weight, f.length_exponent, o.key AS variant_of,
                f.is_junk, f.steals
         FROM fish_species f
         JOIN items i ON i.id = f.item_id
         JOIN fishing_spots s ON s.id = f.spot_id
         LEFT JOIN items o ON o.id = f.variant_of
         ORDER BY i.key",
    )
    .fetch_all(conn)
    .await
}
