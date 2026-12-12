use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

use crate::settings::known_keys;

/// 기본값 파일과 저장된 설정을 맞춰 본 결과
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DefaultsPlan<'a> {
    /// 저장되어 있지 않아 기본값으로 채울 `(키, 값)`
    pub to_insert: Vec<(&'a str, &'a str)>,
    /// 저장되어 있지만 코드가 읽지 않는 키
    pub stale: Vec<&'a str>,
}

/// 기본값 파일과 저장된 설정으로는 시작할 수 없는 이유
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DefaultsError {
    /// 코드가 읽지만 저장된 값도 기본값도 없는 키
    pub unset: Vec<String>,
    /// 기본값 파일에 있지만 코드가 모르는 키
    pub unknown: Vec<String>,
}

impl fmt::Display for DefaultsError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut parts = Vec::new();
        if !self.unset.is_empty() {
            parts.push(format!(
                "platform settings have no stored value or default: {}",
                self.unset.join(", ")
            ));
        }
        if !self.unknown.is_empty() {
            parts.push(format!(
                "defaults file has unknown keys: {}",
                self.unknown.join(", ")
            ));
        }
        f.write_str(&parts.join("; "))
    }
}

impl std::error::Error for DefaultsError {}

/// 기본값 파일과 저장된 키를 코드가 읽는 키와 맞춰 봅니다.
///
/// 코드가 읽는 키가 어디에도 없거나, 기본값 파일에 코드가 모르는 키가 있으면 오류입니다.
/// 저장된 값이 기본값과 다른 것은 운영에서 바꾼 값이므로 건드리지 않습니다.
///
/// # Arguments
///
/// * `defaults` - 기본값 파일의 `(키, 값)`
/// * `stored` - DB에 저장된 키
pub fn plan_defaults<'a>(
    defaults: &'a BTreeMap<String, String>,
    stored: &'a BTreeSet<String>,
) -> Result<DefaultsPlan<'a>, DefaultsError> {
    let known: BTreeSet<&str> = known_keys().collect();
    let unknown: Vec<String> = defaults
        .keys()
        .filter(|key| !known.contains(key.as_str()))
        .cloned()
        .collect();
    let unset: Vec<String> = known
        .iter()
        .filter(|key| !stored.contains(**key) && !defaults.contains_key(**key))
        .map(|key| (*key).to_owned())
        .collect();
    if !unknown.is_empty() || !unset.is_empty() {
        return Err(DefaultsError { unset, unknown });
    }

    Ok(DefaultsPlan {
        to_insert: defaults
            .iter()
            .filter(|(key, _)| !stored.contains(*key))
            .map(|(key, value)| (key.as_str(), value.as_str()))
            .collect(),
        stale: stored
            .iter()
            .map(String::as_str)
            .filter(|key| !known.contains(key))
            .collect(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixtures::SETTINGS;
    use crate::settings::{CHECKIN_BONUS, CURRENCY_NAME};

    fn defaults(skip: &[&str]) -> BTreeMap<String, String> {
        SETTINGS
            .iter()
            .filter(|(key, _)| !skip.contains(key))
            .map(|(key, value)| ((*key).to_owned(), (*value).to_owned()))
            .collect()
    }

    fn stored(keys: &[&str]) -> BTreeSet<String> {
        keys.iter().map(|key| (*key).to_owned()).collect()
    }

    #[test]
    fn fills_keys_missing_from_db() {
        let defaults = defaults(&[]);
        let stored: BTreeSet<String> = defaults
            .keys()
            .filter(|key| *key != CHECKIN_BONUS)
            .cloned()
            .collect();
        let plan = plan_defaults(&defaults, &stored).unwrap();
        assert_eq!(plan.to_insert, vec![(CHECKIN_BONUS, "1000")]);
        assert!(plan.stale.is_empty());
    }

    #[test]
    fn stored_values_are_left_alone() {
        let defaults = defaults(&[]);
        let stored: BTreeSet<String> = defaults.keys().cloned().collect();
        let plan = plan_defaults(&defaults, &stored).unwrap();
        assert!(plan.to_insert.is_empty());
    }

    #[test]
    fn defaults_may_omit_keys_already_stored() {
        let defaults = defaults(&[CURRENCY_NAME]);
        let stored = stored(&[CURRENCY_NAME]);
        let plan = plan_defaults(&defaults, &stored).unwrap();
        assert!(!plan.to_insert.iter().any(|(key, _)| *key == CURRENCY_NAME));
    }

    #[test]
    fn key_with_no_value_anywhere_is_an_error() {
        let defaults = defaults(&[CURRENCY_NAME]);
        assert_eq!(
            plan_defaults(&defaults, &stored(&[])),
            Err(DefaultsError {
                unset: vec![CURRENCY_NAME.to_owned()],
                unknown: vec![],
            })
        );
    }

    #[test]
    fn unknown_default_key_is_an_error() {
        let mut defaults = defaults(&[]);
        defaults.insert("checkin.bonnus".to_owned(), "1".to_owned());
        let err = plan_defaults(&defaults, &stored(&[])).unwrap_err();
        assert_eq!(err.unknown, vec!["checkin.bonnus".to_owned()]);
        assert!(err.to_string().contains("checkin.bonnus"));
    }

    #[test]
    fn unknown_stored_key_is_reported_as_stale() {
        let defaults = defaults(&[]);
        let stored = stored(&["old.key"]);
        let plan = plan_defaults(&defaults, &stored).unwrap();
        assert_eq!(plan.stale, vec!["old.key"]);
    }
}
