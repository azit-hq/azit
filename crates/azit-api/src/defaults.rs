use std::collections::{BTreeMap, BTreeSet};
use std::error::Error;
use std::fmt;
use std::path::{Path, PathBuf};

use sqlx::PgPool;
use toml::{Table, Value};

use azit_core::settings::validate_all;
use azit_core::settings_defaults::plan_defaults;
use azit_db::settings;

/// 기본값 파일을 읽지 못한 이유
#[derive(Debug)]
pub enum DefaultsFileError {
    Read {
        path: PathBuf,
        source: std::io::Error,
    },
    Parse(toml::de::Error),
    /// 정수·문자열·참거짓이나 그 목록이 아닌 값
    UnsupportedValue {
        key: String,
    },
}

impl fmt::Display for DefaultsFileError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            DefaultsFileError::Read { path, source } => {
                write!(
                    f,
                    "failed to read defaults file {}: {source}",
                    path.display()
                )
            }
            DefaultsFileError::Parse(err) => write!(f, "defaults file is not valid TOML: {err}"),
            DefaultsFileError::UnsupportedValue { key } => {
                write!(f, "defaults file has an unsupported value at {key}")
            }
        }
    }
}

impl Error for DefaultsFileError {}

/// 기본값 파일을 읽어 `키 → DB에 저장할 값`으로 펼칩니다.
pub fn load(path: &Path) -> Result<BTreeMap<String, String>, DefaultsFileError> {
    let text = std::fs::read_to_string(path).map_err(|source| DefaultsFileError::Read {
        path: path.to_owned(),
        source,
    })?;
    parse(&text)
}

/// TOML 표를 펼칩니다. `[checkin] reward_min = 1`은 `checkin.reward_min = "1"`이 되고,
/// 목록은 쉼표로 이어 붙입니다.
pub fn parse(text: &str) -> Result<BTreeMap<String, String>, DefaultsFileError> {
    let table: Table = text.parse().map_err(DefaultsFileError::Parse)?;
    let mut out = BTreeMap::new();
    flatten("", &table, &mut out)?;
    Ok(out)
}

/// DB에 없는 설정을 기본값으로 채웁니다.
///
/// 코드가 읽는 키가 DB와 기본값 어디에도 없거나 기본값 파일에 모르는 키가 있으면 오류를
/// 돌려줍니다. DB에 남은 모르는 키와 쓸 수 없는 값은 경고만 남깁니다.
pub async fn sync(
    pool: &PgPool,
    defaults: &BTreeMap<String, String>,
) -> Result<(), Box<dyn Error>> {
    let mut conn = pool.acquire().await?;
    let stored: BTreeSet<String> = settings::load_all(&mut conn)
        .await?
        .into_iter()
        .map(|s| s.key)
        .collect();
    let plan = plan_defaults(defaults, &stored)?;

    for key in plan.stale {
        tracing::warn!(key, "platform setting is not used by this version");
    }
    for (key, value) in plan.to_insert {
        if settings::insert_if_absent(&mut conn, key, value).await? {
            tracing::info!(key, value, "platform setting filled from defaults");
        }
    }

    let rows = settings::load_all(&mut conn).await?;
    let entries: Vec<(&str, &str)> = rows
        .iter()
        .map(|s| (s.key.as_str(), s.value.as_str()))
        .collect();
    for err in validate_all(&entries) {
        tracing::warn!(error = %err, "platform setting cannot be used");
    }
    Ok(())
}

fn flatten(
    prefix: &str,
    table: &Table,
    out: &mut BTreeMap<String, String>,
) -> Result<(), DefaultsFileError> {
    for (name, value) in table {
        let key = if prefix.is_empty() {
            name.clone()
        } else {
            format!("{prefix}.{name}")
        };
        match value {
            Value::Table(inner) => flatten(&key, inner, out)?,
            Value::Array(items) => {
                let items = items
                    .iter()
                    .map(scalar)
                    .collect::<Option<Vec<_>>>()
                    .ok_or_else(|| DefaultsFileError::UnsupportedValue { key: key.clone() })?;
                out.insert(key, items.join(","));
            }
            other => {
                let value = scalar(other)
                    .ok_or_else(|| DefaultsFileError::UnsupportedValue { key: key.clone() })?;
                out.insert(key, value);
            }
        }
    }
    Ok(())
}

fn scalar(value: &Value) -> Option<String> {
    match value {
        Value::String(s) => Some(s.clone()),
        Value::Integer(n) => Some(n.to_string()),
        Value::Boolean(b) => Some(b.to_string()),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use azit_core::settings::known_keys;

    use super::*;
    use crate::config::DEFAULT_SETTINGS_DEFAULTS_PATH;

    #[test]
    fn flattens_tables_and_lists() {
        let parsed = parse(
            r#"
            [checkin]
            reward_min = 1
            day_offset = "+09:00"
            [fishing]
            storage_names = ["양동이", "수조"]
            grade_values = [5, 12]
            "#,
        )
        .unwrap();
        assert_eq!(
            parsed,
            BTreeMap::from([
                ("checkin.day_offset".to_owned(), "+09:00".to_owned()),
                ("checkin.reward_min".to_owned(), "1".to_owned()),
                ("fishing.grade_values".to_owned(), "5,12".to_owned()),
                ("fishing.storage_names".to_owned(), "양동이,수조".to_owned()),
            ])
        );
    }

    #[test]
    fn rejects_unsupported_values() {
        assert!(matches!(
            parse("[fishing]\nwindow_ms = 1.5"),
            Err(DefaultsFileError::UnsupportedValue { key }) if key == "fishing.window_ms"
        ));
        assert!(matches!(
            parse("[fishing]\nx = [[1]]"),
            Err(DefaultsFileError::UnsupportedValue { .. })
        ));
        assert!(matches!(
            parse("[fishing"),
            Err(DefaultsFileError::Parse(_))
        ));
    }

    #[test]
    fn shipped_defaults_cover_every_key_and_are_valid() {
        let defaults = load(Path::new(DEFAULT_SETTINGS_DEFAULTS_PATH)).unwrap();
        let mut keys: Vec<&str> = defaults.keys().map(String::as_str).collect();
        let mut known: Vec<&str> = known_keys().collect();
        keys.sort_unstable();
        known.sort_unstable();
        assert_eq!(keys, known);

        let stored = BTreeSet::new();
        let plan = plan_defaults(&defaults, &stored).unwrap();
        assert_eq!(plan.to_insert.len(), defaults.len());
        assert_eq!(validate_all(&plan.to_insert), vec![]);
    }
}
