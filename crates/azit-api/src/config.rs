use std::fmt;
use std::net::SocketAddr;
use std::path::PathBuf;

/// internal 리스너 주소 기본값
pub const DEFAULT_INTERNAL_ADDR: &str = "0.0.0.0:8081";

/// 운영 설정 기본값 파일 경로 기본값. 개발 중 `cargo run`으로 띄울 때 씁니다.
pub const DEFAULT_SETTINGS_DEFAULTS_PATH: &str =
    concat!(env!("CARGO_MANIFEST_DIR"), "/defaults.toml");

/// 서비스 키 최소 길이 (바이트)
pub const MIN_SERVICE_KEY_LEN: usize = 32;

/// 시작할 때 환경변수에서 읽는 설정
#[derive(Clone)]
pub struct Config {
    pub database_url: String,
    pub internal_addr: SocketAddr,
    /// 봇이 internal API를 부를 때 쓰는 키
    pub service_key: String,
    /// 운영 설정 기본값 파일 (`defaults.toml`)
    pub settings_defaults: PathBuf,
}

/// 설정을 읽지 못한 이유
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ConfigError {
    /// 필수 환경변수가 없거나 비어 있는 경우
    Missing(&'static str),
    /// 값의 형식이 잘못된 경우
    Invalid(&'static str),
}

impl Config {
    /// 프로세스 환경변수에서 설정을 읽습니다.
    pub fn from_env() -> Result<Self, ConfigError> {
        Self::from_lookup(|name| std::env::var(name).ok())
    }

    /// `lookup`으로 환경변수를 읽어 설정을 만듭니다.
    pub fn from_lookup(lookup: impl Fn(&str) -> Option<String>) -> Result<Self, ConfigError> {
        let database_url = required(&lookup, DATABASE_URL)?;
        let internal_addr = lookup(INTERNAL_ADDR)
            .unwrap_or_else(|| DEFAULT_INTERNAL_ADDR.to_owned())
            .parse()
            .map_err(|_| ConfigError::Invalid(INTERNAL_ADDR))?;
        let service_key = required(&lookup, SERVICE_KEY)?;
        if service_key.len() < MIN_SERVICE_KEY_LEN {
            return Err(ConfigError::Invalid(SERVICE_KEY));
        }

        let settings_defaults = lookup(SETTINGS_DEFAULTS)
            .filter(|value| !value.is_empty())
            .unwrap_or_else(|| DEFAULT_SETTINGS_DEFAULTS_PATH.to_owned())
            .into();

        Ok(Config {
            database_url,
            internal_addr,
            service_key,
            settings_defaults,
        })
    }
}

impl fmt::Debug for Config {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Config")
            .field("database_url", &REDACTED)
            .field("internal_addr", &self.internal_addr)
            .field("service_key", &REDACTED)
            .field("settings_defaults", &self.settings_defaults)
            .finish()
    }
}

impl fmt::Display for ConfigError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ConfigError::Missing(name) => write!(f, "environment variable {name} is not set"),
            ConfigError::Invalid(name) => write!(f, "environment variable {name} is invalid"),
        }
    }
}

impl std::error::Error for ConfigError {}

const DATABASE_URL: &str = "AZIT_DATABASE_URL";
const INTERNAL_ADDR: &str = "AZIT_INTERNAL_ADDR";
const SERVICE_KEY: &str = "AZIT_SERVICE_KEY";
const SETTINGS_DEFAULTS: &str = "AZIT_SETTINGS_DEFAULTS";
const REDACTED: &str = "<redacted>";

fn required(
    lookup: &impl Fn(&str) -> Option<String>,
    name: &'static str,
) -> Result<String, ConfigError> {
    lookup(name)
        .filter(|value| !value.is_empty())
        .ok_or(ConfigError::Missing(name))
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use super::*;

    const URL: &str = "postgres://azit:secret@localhost/azit";
    const KEY: &str = "0123456789abcdef0123456789abcdef";

    fn load(vars: &[(&str, &str)]) -> Result<Config, ConfigError> {
        let vars: HashMap<String, String> = vars
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect();
        Config::from_lookup(|name| vars.get(name).cloned())
    }

    #[test]
    fn requires_database_url() {
        assert_eq!(
            load(&[(SERVICE_KEY, KEY)]).unwrap_err(),
            ConfigError::Missing(DATABASE_URL)
        );
        assert_eq!(
            load(&[(DATABASE_URL, ""), (SERVICE_KEY, KEY)]).unwrap_err(),
            ConfigError::Missing(DATABASE_URL)
        );
    }

    #[test]
    fn debug_hides_secrets() {
        let config = load(&[(DATABASE_URL, URL), (SERVICE_KEY, KEY)]).unwrap();
        let debug = format!("{config:?}");
        assert!(!debug.contains("secret"));
        assert!(!debug.contains(KEY));
    }

    #[test]
    fn settings_defaults_path_can_be_overridden() {
        let config = load(&[(DATABASE_URL, URL), (SERVICE_KEY, KEY)]).unwrap();
        assert_eq!(
            config.settings_defaults,
            PathBuf::from(DEFAULT_SETTINGS_DEFAULTS_PATH)
        );
        let config = load(&[
            (DATABASE_URL, URL),
            (SERVICE_KEY, KEY),
            (SETTINGS_DEFAULTS, "/etc/azit/defaults.toml"),
        ])
        .unwrap();
        assert_eq!(
            config.settings_defaults,
            PathBuf::from("/etc/azit/defaults.toml")
        );
    }
}
