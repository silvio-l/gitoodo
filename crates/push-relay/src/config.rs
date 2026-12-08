//! The relay's configuration, from environment variables (a systemd unit or container sets them).
//! Keys and the grant secret come from files, never from the environment itself.
//!
//! | Variable | Meaning |
//! |---|---|
//! | `GITOODO_RELAY_LISTEN` | address to listen on, default `127.0.0.1:8787` |
//! | `GITOODO_RELAY_SECRET_FILE` | file with at least 32 bytes of secret for the grants (required) |
//! | `GITOODO_RELAY_TRUST_PROXY` | `1`: the sender address is the last `X-Forwarded-For` entry |
//! | `GITOODO_RELAY_APNS_KEY_FILE` | the `.p8` push key; with `_KEY_ID`, `_TEAM_ID`, `_TOPIC` |
//! | `GITOODO_RELAY_APNS_KEY_ID`, `GITOODO_RELAY_APNS_TEAM_ID`, `GITOODO_RELAY_APNS_TOPIC` | key id, team id, the app's bundle id |
//! | `GITOODO_RELAY_FCM_ACCOUNT_FILE` | the Firebase service account JSON file |
//! | `GITOODO_RELAY_APNS_URL`, `GITOODO_RELAY_APNS_SANDBOX_URL`, `GITOODO_RELAY_FCM_URL` | other push service addresses (local trials) |
//!
//! At least one of APNs and FCM must be configured.

use crate::apns::{self, ApnsConfig};
use crate::fcm::{self, FcmConfig, ServiceAccount};
use crate::limit::Quotas;
use std::net::SocketAddr;

pub const DEFAULT_LISTEN: &str = "127.0.0.1:8787";
const MIN_SECRET: usize = 32;

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ConfigError {
    #[error("{0} is missing")]
    Missing(&'static str),
    #[error("{0} is not valid")]
    Invalid(&'static str),
    #[error("{0} cannot be read")]
    Unreadable(&'static str),
    #[error("the grant secret is shorter than {MIN_SECRET} bytes")]
    ShortSecret,
    #[error("neither APNs nor FCM is configured")]
    NoPlatform,
    #[error("the {0} key is not valid")]
    Key(&'static str),
    #[error("no HTTP client could be built")]
    Http,
}

pub struct Config {
    pub listen: SocketAddr,
    pub secret: Vec<u8>,
    pub trust_proxy: bool,
    pub apns: Option<ApnsConfig>,
    pub fcm: Option<FcmConfig>,
    pub quotas: Quotas,
}

impl std::fmt::Debug for Config {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Config")
            .field("listen", &self.listen)
            .field("apns", &self.apns.is_some())
            .field("fcm", &self.fcm.is_some())
            .finish_non_exhaustive()
    }
}

/// Reads the configuration through `var` (the environment in `main`, a map in tests) and
/// `read` (file contents).
///
/// # Errors
/// See [`ConfigError`]; the messages name variables, never values.
pub fn from_env(
    var: impl Fn(&str) -> Option<String>,
    read: impl Fn(&str) -> Option<String>,
) -> Result<Config, ConfigError> {
    let get = |name: &str| {
        var(name)
            .map(|v| v.trim().to_owned())
            .filter(|v| !v.is_empty())
    };
    let listen = get("GITOODO_RELAY_LISTEN")
        .unwrap_or_else(|| DEFAULT_LISTEN.to_owned())
        .parse()
        .map_err(|_| ConfigError::Invalid("GITOODO_RELAY_LISTEN"))?;
    let secret_file = get("GITOODO_RELAY_SECRET_FILE")
        .ok_or(ConfigError::Missing("GITOODO_RELAY_SECRET_FILE"))?;
    let secret = read(&secret_file)
        .ok_or(ConfigError::Unreadable("GITOODO_RELAY_SECRET_FILE"))?
        .trim()
        .as_bytes()
        .to_vec();
    if secret.len() < MIN_SECRET {
        return Err(ConfigError::ShortSecret);
    }
    let apns = match get("GITOODO_RELAY_APNS_KEY_FILE") {
        None => None,
        Some(file) => Some(ApnsConfig {
            key_pem: read(&file).ok_or(ConfigError::Unreadable("GITOODO_RELAY_APNS_KEY_FILE"))?,
            key_id: get("GITOODO_RELAY_APNS_KEY_ID")
                .ok_or(ConfigError::Missing("GITOODO_RELAY_APNS_KEY_ID"))?,
            team_id: get("GITOODO_RELAY_APNS_TEAM_ID")
                .ok_or(ConfigError::Missing("GITOODO_RELAY_APNS_TEAM_ID"))?,
            topic: get("GITOODO_RELAY_APNS_TOPIC")
                .ok_or(ConfigError::Missing("GITOODO_RELAY_APNS_TOPIC"))?,
            production_url: get("GITOODO_RELAY_APNS_URL")
                .unwrap_or_else(|| apns::PRODUCTION_URL.to_owned()),
            sandbox_url: get("GITOODO_RELAY_APNS_SANDBOX_URL")
                .unwrap_or_else(|| apns::SANDBOX_URL.to_owned()),
        }),
    };
    let fcm = match get("GITOODO_RELAY_FCM_ACCOUNT_FILE") {
        None => None,
        Some(file) => {
            let text =
                read(&file).ok_or(ConfigError::Unreadable("GITOODO_RELAY_FCM_ACCOUNT_FILE"))?;
            let account: ServiceAccount = serde_json::from_str(&text)
                .map_err(|_| ConfigError::Invalid("GITOODO_RELAY_FCM_ACCOUNT_FILE"))?;
            Some(FcmConfig {
                account,
                api_url: get("GITOODO_RELAY_FCM_URL").unwrap_or_else(|| fcm::API_URL.to_owned()),
            })
        }
    };
    if apns.is_none() && fcm.is_none() {
        return Err(ConfigError::NoPlatform);
    }
    Ok(Config {
        listen,
        secret,
        trust_proxy: get("GITOODO_RELAY_TRUST_PROXY").as_deref() == Some("1"),
        apns,
        fcm,
        quotas: Quotas::default(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    fn load(vars: &[(&str, &str)], files: &[(&str, &str)]) -> Result<Config, ConfigError> {
        let vars: HashMap<String, String> = vars
            .iter()
            .map(|(k, v)| ((*k).into(), (*v).into()))
            .collect();
        let files: HashMap<String, String> = files
            .iter()
            .map(|(k, v)| ((*k).into(), (*v).into()))
            .collect();
        from_env(|k| vars.get(k).cloned(), |p| files.get(p).cloned())
    }

    const SECRET: &str = "0123456789abcdef0123456789abcdef";

    #[test]
    fn needs_a_long_secret_and_a_platform() {
        assert_eq!(
            load(&[], &[]).unwrap_err(),
            ConfigError::Missing("GITOODO_RELAY_SECRET_FILE")
        );
        let short = [("GITOODO_RELAY_SECRET_FILE", "s")];
        assert_eq!(
            load(&short, &[("s", "short")]).unwrap_err(),
            ConfigError::ShortSecret
        );
        assert_eq!(
            load(&short, &[("s", SECRET)]).unwrap_err(),
            ConfigError::NoPlatform
        );
    }

    #[test]
    fn apns_needs_all_its_fields_and_takes_other_addresses() {
        let mut vars = vec![
            ("GITOODO_RELAY_SECRET_FILE", "s"),
            ("GITOODO_RELAY_APNS_KEY_FILE", "k"),
            ("GITOODO_RELAY_APNS_KEY_ID", "KID"),
            ("GITOODO_RELAY_APNS_TEAM_ID", "TEAM"),
        ];
        let files = [("s", SECRET), ("k", "pem")];
        assert_eq!(
            load(&vars, &files).unwrap_err(),
            ConfigError::Missing("GITOODO_RELAY_APNS_TOPIC")
        );
        vars.push(("GITOODO_RELAY_APNS_TOPIC", "app.example"));
        vars.push(("GITOODO_RELAY_APNS_URL", "http://127.0.0.1:9"));
        vars.push(("GITOODO_RELAY_TRUST_PROXY", "1"));
        let config = load(&vars, &files).unwrap();
        let apns = config.apns.unwrap();
        assert_eq!(apns.production_url, "http://127.0.0.1:9");
        assert_eq!(apns.sandbox_url, apns::SANDBOX_URL);
        assert!(config.trust_proxy);
        assert_eq!(config.listen, DEFAULT_LISTEN.parse().unwrap());
    }

    #[test]
    fn fcm_reads_the_service_account_file() {
        let vars = [
            ("GITOODO_RELAY_SECRET_FILE", "s"),
            ("GITOODO_RELAY_FCM_ACCOUNT_FILE", "a"),
        ];
        assert_eq!(
            load(&vars, &[("s", SECRET), ("a", "{}")]).unwrap_err(),
            ConfigError::Invalid("GITOODO_RELAY_FCM_ACCOUNT_FILE")
        );
        let account = r#"{"project_id":"p","client_email":"c@x","private_key":"k",
            "token_uri":"https://oauth2.example/token","type":"service_account"}"#;
        let config = load(&vars, &[("s", SECRET), ("a", account)]).unwrap();
        let fcm = config.fcm.unwrap();
        assert_eq!(fcm.account.project_id, "p");
        assert_eq!(fcm.api_url, fcm::API_URL);
    }
}
