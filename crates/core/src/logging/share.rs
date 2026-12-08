//! `link_shared`: the user copied an issue link or handed it to the system share sheet.
//!
//! The payload comes from the frontend and is untrusted. The URL is used only to tell a public
//! forge host from a private one: the log keeps the host of a well-known public forge and
//! `private` for everything else. Path, query and fragment are never written.

use serde::Deserialize;

/// Public forge hosts whose name may appear in the log.
const PUBLIC_HOSTS: &[&str] = &["github.com", "gitlab.com", "codeberg.org", "gitea.com"];

/// How the link left the app.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ShareVia {
    /// Written to the clipboard.
    Copy,
    /// Handed to the system share sheet.
    Share,
}

impl ShareVia {
    const fn as_str(self) -> &'static str {
        match self {
            Self::Copy => "copy",
            Self::Share => "share",
        }
    }
}

/// Which card the link came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ShareSource {
    Question,
    Board,
    Release,
}

impl ShareSource {
    const fn as_str(self) -> &'static str {
        match self {
            Self::Question => "question",
            Self::Board => "board",
            Self::Release => "release",
        }
    }
}

/// One share action as the frontend reports it.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LinkShared {
    pub via: ShareVia,
    pub source: ShareSource,
    /// The shared link; only its host class reaches the log.
    pub url: String,
}

/// Host as logged: the name of a public forge, `private` otherwise (also for unparsable URLs).
#[must_use]
pub fn host_class(url: &str) -> &'static str {
    let host = url::Url::parse(url.trim())
        .ok()
        .and_then(|parsed| parsed.host_str().map(str::to_ascii_lowercase));
    let host = host.as_deref().map(|h| h.strip_prefix("www.").unwrap_or(h));
    host.and_then(|h| PUBLIC_HOSTS.iter().copied().find(|public| *public == h))
        .unwrap_or("private")
}

/// Writes the `link_shared` event (info).
pub fn record(report: &LinkShared) {
    tracing::info!(
        event = "link_shared",
        component = "frontend",
        via = report.via.as_str(),
        source = report.source.as_str(),
        host = host_class(&report.url),
        "issue link shared"
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn public_hosts_are_named() {
        assert_eq!(host_class("https://github.com/o/r/issues/1"), "github.com");
        assert_eq!(
            host_class("https://www.GitHub.com/o/r/issues/1"),
            "github.com"
        );
        assert_eq!(
            host_class("https://codeberg.org/o/r/issues/2"),
            "codeberg.org"
        );
    }

    #[test]
    fn private_and_invalid_hosts_are_hidden() {
        assert_eq!(
            host_class("http://192.168.1.20:3000/o/r/issues/1"),
            "private"
        );
        assert_eq!(
            host_class("https://git.example.com/o/r/issues/1"),
            "private"
        );
        assert_eq!(
            host_class("https://github.com.evil.test/o/r/issues/1"),
            "private"
        );
        assert_eq!(host_class("not a url"), "private");
    }

    #[test]
    fn payload_rejects_unknown_fields() {
        let ok = r#"{"via":"copy","source":"question","url":"https://github.com/o/r/issues/1"}"#;
        assert!(serde_json::from_str::<LinkShared>(ok).is_ok());
        let extra = r#"{"via":"copy","source":"question","url":"x","title":"secret"}"#;
        assert!(serde_json::from_str::<LinkShared>(extra).is_err());
        for source in ["board", "release"] {
            let json = format!(r#"{{"via":"copy","source":"{source}","url":"x"}}"#);
            assert!(
                serde_json::from_str::<LinkShared>(&json).is_ok(),
                "{source}"
            );
        }
        let bad_via = r#"{"via":"mail","source":"question","url":"x"}"#;
        assert!(serde_json::from_str::<LinkShared>(bad_via).is_err());
    }
}
