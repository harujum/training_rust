use std::{
    collections::HashSet, env, net::SocketAddr, num::ParseIntError, path::PathBuf, str::FromStr,
    time::Duration,
};

use thiserror::Error;

use crate::security::parse_authority_host;

const MIB: u64 = 1024 * 1024;

#[derive(Debug, Error, Eq, PartialEq)]
pub enum ConfigError {
    #[error("BIND_ADDR の値「{0}」は有効なソケットアドレスではありません")]
    InvalidBindAddress(String),
    #[error("ALLOWED_HOSTS に無効なホスト「{0}」が含まれています")]
    InvalidAllowedHost(String),
    #[error("環境変数 {0} の値がUTF-8ではありません")]
    NonUnicodeEnvironment(String),
    #[error("環境変数 {name} には {min} から {max} までの整数を指定してください")]
    InvalidNumber {
        name: &'static str,
        min: u64,
        max: u64,
    },
    #[error("TEMP_DIR が空です")]
    EmptyTempDir,
}

#[derive(Clone, Debug)]
pub struct Config {
    pub bind_addr: SocketAddr,
    pub allowed_hosts: HashSet<String>,
    pub max_upload_bytes: u64,
    pub max_pixels: u64,
    pub max_decode_bytes: u64,
    pub max_concurrent_jobs: usize,
    /// Uploads in progress plus jobs waiting for a conversion slot.
    pub max_queued_jobs: usize,
    /// Uploading, waiting and running jobs of a single client address.
    pub max_jobs_per_client: usize,
    pub max_storage_bytes: u64,
    pub result_ttl: Duration,
    pub upload_idle_timeout: Duration,
    pub temp_dir: PathBuf,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            bind_addr: SocketAddr::from(([0, 0, 0, 0], 3000)),
            allowed_hosts: default_hosts(),
            max_upload_bytes: 100 * MIB,
            max_pixels: 50_000_000,
            max_decode_bytes: 512 * MIB,
            max_concurrent_jobs: 2,
            max_queued_jobs: 20,
            max_jobs_per_client: 10,
            max_storage_bytes: 5 * 1024 * MIB,
            result_ttl: Duration::from_secs(30 * 60),
            upload_idle_timeout: Duration::from_secs(30),
            temp_dir: env::temp_dir(),
        }
    }
}

impl Config {
    pub fn from_env() -> Result<Self, ConfigError> {
        Self::from_lookup(|name| match env::var(name) {
            Ok(value) => Ok(Some(value)),
            Err(env::VarError::NotPresent) => Ok(None),
            Err(env::VarError::NotUnicode(_)) => {
                Err(ConfigError::NonUnicodeEnvironment(name.to_owned()))
            }
        })
    }

    pub fn from_lookup(
        lookup: impl Fn(&str) -> Result<Option<String>, ConfigError>,
    ) -> Result<Self, ConfigError> {
        let defaults = Self::default();
        let number = |name: &'static str, default: u64, max: u64| {
            parse_number(name, lookup(name)?.as_deref(), default, max)
        };
        // Bounded by small maxima, so these always fit in usize.
        let count = |name: &'static str, default: usize, max: u64| {
            number(name, default as u64, max).map(|value| value as usize)
        };
        Ok(Self {
            bind_addr: parse_bind_addr(lookup("BIND_ADDR")?.as_deref())?,
            allowed_hosts: parse_allowed_hosts(lookup("ALLOWED_HOSTS")?.as_deref())?,
            max_upload_bytes: number("MAX_UPLOAD_BYTES", defaults.max_upload_bytes, 4096 * MIB)?,
            max_pixels: number("MAX_PIXELS", defaults.max_pixels, 10_000_000_000)?,
            max_decode_bytes: number(
                "MAX_DECODE_BYTES",
                defaults.max_decode_bytes,
                1024 * 1024 * MIB,
            )?,
            max_concurrent_jobs: count("MAX_CONCURRENT_JOBS", defaults.max_concurrent_jobs, 64)?,
            max_queued_jobs: count("MAX_QUEUED_JOBS", defaults.max_queued_jobs, 10_000)?,
            max_jobs_per_client: count(
                "MAX_JOBS_PER_CLIENT",
                defaults.max_jobs_per_client,
                10_000,
            )?,
            max_storage_bytes: number(
                "MAX_STORAGE_BYTES",
                defaults.max_storage_bytes,
                1024 * 1024 * 1024 * MIB,
            )?,
            result_ttl: Duration::from_secs(number(
                "RESULT_TTL_SECONDS",
                defaults.result_ttl.as_secs(),
                7 * 24 * 60 * 60,
            )?),
            upload_idle_timeout: defaults.upload_idle_timeout,
            temp_dir: match lookup("TEMP_DIR")? {
                Some(value) if value.is_empty() => return Err(ConfigError::EmptyTempDir),
                Some(value) => PathBuf::from(value),
                None => defaults.temp_dir,
            },
        })
    }
}

fn parse_number(
    name: &'static str,
    value: Option<&str>,
    default: u64,
    max: u64,
) -> Result<u64, ConfigError> {
    let parsed: Result<u64, ParseIntError> = value.map_or(Ok(default), |raw| raw.trim().parse());
    parsed
        .ok()
        .filter(|number| (1..=max).contains(number))
        .ok_or(ConfigError::InvalidNumber { name, min: 1, max })
}

pub fn parse_bind_addr(value: Option<&str>) -> Result<SocketAddr, ConfigError> {
    let raw = value.unwrap_or("0.0.0.0:3000");
    SocketAddr::from_str(raw).map_err(|_| ConfigError::InvalidBindAddress(raw.to_owned()))
}

fn default_hosts() -> HashSet<String> {
    HashSet::from(["localhost".to_owned(), "127.0.0.1".to_owned()])
}

pub fn parse_allowed_hosts(value: Option<&str>) -> Result<HashSet<String>, ConfigError> {
    let mut hosts = default_hosts();
    if let Some(value) = value {
        for item in value
            .split(',')
            .map(str::trim)
            .filter(|item| !item.is_empty())
        {
            let host = parse_authority_host(item)
                .ok_or_else(|| ConfigError::InvalidAllowedHost(item.to_owned()))?;
            hosts.insert(host.to_ascii_lowercase());
        }
    }
    Ok(hosts)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn from_pairs(pairs: &[(&str, &str)]) -> Result<Config, ConfigError> {
        Config::from_lookup(|name| {
            Ok(pairs
                .iter()
                .find(|(key, _)| *key == name)
                .map(|(_, value)| (*value).to_owned()))
        })
    }

    #[test]
    fn parses_environment_values_without_process_environment() {
        assert_eq!(
            parse_bind_addr(None).expect("default"),
            "0.0.0.0:3000".parse().expect("socket address")
        );
        assert!(parse_bind_addr(Some("nope")).is_err());
        assert!(parse_allowed_hosts(Some("bad host")).is_err());
        let hosts = parse_allowed_hosts(Some("EXAMPLE.test, [::1]")).expect("hosts");
        assert!(hosts.contains("example.test"));
        assert!(hosts.contains("::1"));
        assert!(hosts.contains("localhost"));
    }

    #[test]
    fn defaults_match_the_design_document() {
        let config = from_pairs(&[]).expect("defaults");
        assert_eq!(config.max_upload_bytes, 104_857_600);
        assert_eq!(config.max_pixels, 50_000_000);
        assert_eq!(config.max_decode_bytes, 536_870_912);
        assert_eq!(config.max_concurrent_jobs, 2);
        assert_eq!(config.max_queued_jobs, 20);
        assert_eq!(config.max_jobs_per_client, 10);
        assert_eq!(config.max_storage_bytes, 5_368_709_120);
        assert_eq!(config.result_ttl, Duration::from_secs(1800));
    }

    #[test]
    fn rejects_zero_negative_huge_and_non_numeric_limits() {
        for name in [
            "MAX_UPLOAD_BYTES",
            "MAX_PIXELS",
            "MAX_DECODE_BYTES",
            "MAX_CONCURRENT_JOBS",
            "MAX_QUEUED_JOBS",
            "MAX_JOBS_PER_CLIENT",
            "MAX_STORAGE_BYTES",
            "RESULT_TTL_SECONDS",
        ] {
            for value in ["0", "-1", "abc", "", "18446744073709551615"] {
                assert!(
                    matches!(
                        from_pairs(&[(name, value)]),
                        Err(ConfigError::InvalidNumber { name: reported, .. }) if reported == name
                    ),
                    "{name}={value}"
                );
            }
        }
        assert_eq!(
            from_pairs(&[("TEMP_DIR", "")]).err(),
            Some(ConfigError::EmptyTempDir)
        );
        let config = from_pairs(&[("MAX_CONCURRENT_JOBS", "3"), ("TEMP_DIR", "/work")])
            .expect("valid overrides");
        assert_eq!(config.max_concurrent_jobs, 3);
        assert_eq!(config.temp_dir, PathBuf::from("/work"));
    }
}
