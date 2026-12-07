use std::fmt;
use std::net::SocketAddr;

/// internal 리스너 주소 기본값
pub const DEFAULT_INTERNAL_ADDR: &str = "0.0.0.0:8081";

/// 시작할 때 환경변수에서 읽는 설정
#[derive(Clone)]
pub struct Config {
    pub database_url: String,
    pub internal_addr: SocketAddr,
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

        Ok(Config {
            database_url,
            internal_addr,
        })
    }
}

impl fmt::Debug for Config {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Config")
            .field("database_url", &REDACTED)
            .field("internal_addr", &self.internal_addr)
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

    fn load(vars: &[(&str, &str)]) -> Result<Config, ConfigError> {
        let vars: HashMap<String, String> = vars
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect();
        Config::from_lookup(|name| vars.get(name).cloned())
    }

    #[test]
    fn requires_database_url() {
        assert_eq!(load(&[]).unwrap_err(), ConfigError::Missing(DATABASE_URL));
        assert_eq!(
            load(&[(DATABASE_URL, "")]).unwrap_err(),
            ConfigError::Missing(DATABASE_URL)
        );
    }

    #[test]
    fn debug_hides_database_url() {
        let config = load(&[(DATABASE_URL, "postgres://azit:secret@localhost/azit")]).unwrap();
        assert!(!format!("{config:?}").contains("secret"));
    }
}
