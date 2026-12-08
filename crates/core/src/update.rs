//! Update check for direct (non-store) builds: compares the running version with the latest
//! published release. Store builds have no own update mechanism and never call into this.

use serde::{Deserialize, Serialize};
use url::Url;

/// Central build configuration: where the latest release is published. A distributor can replace
/// it at build time with the `GITOODO_UPDATE_URL` environment variable.
pub const LATEST_RELEASE_API: &str = match option_env!("GITOODO_UPDATE_URL") {
    Some(url) => url,
    None => "https://api.github.com/repos/silvio-l/gitoodo/releases/latest",
};

/// Result of one check, as the frontend consumes it (`kind` discriminates).
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum UpdateOutcome {
    UpToDate,
    Available {
        version: String,
        url: String,
    },
    /// No network or server not reachable; a calm message, not an error.
    Offline,
    /// The answer was unusable (rate limit, unexpected body, no release yet).
    Failed,
}

/// Whether the check exists in this build: only direct builds, never the store builds.
#[must_use]
pub const fn update_check_available(store: bool) -> bool {
    !store
}

#[derive(Deserialize)]
struct Release {
    tag_name: String,
    html_url: String,
}

/// Numeric `major.minor.patch` (leading `v` and any `-pre`/`+build` suffix ignored).
pub(crate) fn parse_version(text: &str) -> Option<[u64; 3]> {
    let core = text.trim().trim_start_matches(['v', 'V']);
    let core = core.split(['-', '+']).next()?;
    let mut parts = core.split('.');
    let mut out = [0_u64; 3];
    for slot in &mut out {
        *slot = match parts.next() {
            Some(part) => part.parse().ok()?,
            None => 0,
        };
    }
    if parts.next().is_some() {
        return None;
    }
    Some(out)
}

/// True when `latest` is a strictly higher version than `current`; unparsable input is never newer.
#[must_use]
pub fn is_newer(current: &str, latest: &str) -> bool {
    match (parse_version(current), parse_version(latest)) {
        (Some(cur), Some(new)) => new > cur,
        _ => false,
    }
}

/// Reads the release document and decides. The download link must be `https`.
#[must_use]
pub fn evaluate(current: &str, body: &[u8]) -> UpdateOutcome {
    let Ok(release) = serde_json::from_slice::<Release>(body) else {
        return UpdateOutcome::Failed;
    };
    let Some(version) = parse_version(&release.tag_name) else {
        return UpdateOutcome::Failed;
    };
    let https = Url::parse(&release.html_url).is_ok_and(|url| url.scheme() == "https");
    if !https {
        return UpdateOutcome::Failed;
    }
    if !is_newer(current, &release.tag_name) {
        return UpdateOutcome::UpToDate;
    }
    UpdateOutcome::Available {
        version: format!("{}.{}.{}", version[0], version[1], version[2]),
        url: release.html_url,
    }
}

/// Fetches the latest release and compares it with the running version.
pub async fn check(current: &str) -> UpdateOutcome {
    let Ok(client) = crate::forge::http::build_client() else {
        return UpdateOutcome::Failed;
    };
    let response = match client
        .get(LATEST_RELEASE_API)
        .header("Accept", "application/json")
        .send()
        .await
    {
        Ok(response) => response,
        Err(err) if err.is_connect() || err.is_timeout() || err.is_request() => {
            return UpdateOutcome::Offline;
        }
        Err(_) => return UpdateOutcome::Failed,
    };
    if !response.status().is_success() {
        return UpdateOutcome::Failed;
    }
    match response.bytes().await {
        Ok(body) => evaluate(current, &body),
        Err(_) => UpdateOutcome::Offline,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compares_numerically_not_lexically() {
        assert!(is_newer("0.1.9", "0.1.10"));
        assert!(is_newer("0.9.0", "v1.0.0"));
        assert!(!is_newer("1.2.3", "1.2.3"));
        assert!(!is_newer("1.2.3", "1.2.2"));
        assert!(is_newer("1.2", "1.2.1"));
    }

    #[test]
    fn ignores_suffixes_and_rejects_garbage() {
        assert!(!is_newer("1.0.0", "1.0.0-beta.1"));
        assert!(!is_newer("1.0.0", "latest"));
        assert!(!is_newer("x", "2.0.0"));
        assert!(!is_newer("1.0.0", "1.0.0.1"));
    }

    #[test]
    fn evaluates_release_documents() {
        let body = br#"{"tag_name":"v0.3.0","html_url":"https://example.org/r/v0.3.0"}"#;
        assert_eq!(
            evaluate("0.2.0", body),
            UpdateOutcome::Available {
                version: "0.3.0".into(),
                url: "https://example.org/r/v0.3.0".into()
            }
        );
        assert_eq!(evaluate("0.3.0", body), UpdateOutcome::UpToDate);
        assert_eq!(evaluate("0.3.0", b"<html>"), UpdateOutcome::Failed);
        let http = br#"{"tag_name":"v9.0.0","html_url":"http://example.org/x"}"#;
        assert_eq!(evaluate("0.1.0", http), UpdateOutcome::Failed);
    }

    #[test]
    fn store_builds_have_no_update_check() {
        assert!(update_check_available(false));
        assert!(!update_check_available(true));
    }
}
