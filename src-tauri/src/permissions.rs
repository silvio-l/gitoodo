//! System permissions: where the user can change them, which build this is, and when a hint
//! about the local network applies. The decisions per platform are in `docs/permissions.md`.
//!
//! The mapping functions are pure so they can be tested; the commands only call them.

use crate::error::CmdError;
use serde::{Deserialize, Serialize};
use std::net::IpAddr;
use tauri::AppHandle;
use tauri_plugin_opener::OpenerExt as _;
use url::{Host, Url};

/// Operating systems with their own permission model.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Platform {
    Mac,
    Windows,
    Other,
}

impl Platform {
    #[must_use]
    pub const fn current() -> Self {
        if cfg!(target_os = "macos") {
            Self::Mac
        } else if cfg!(target_os = "windows") {
            Self::Windows
        } else {
            Self::Other
        }
    }

    pub(crate) const fn name(self) -> &'static str {
        match self {
            Self::Mac => "macos",
            Self::Windows => "windows",
            Self::Other => "other",
        }
    }
}

/// The system settings page a hint sends the user to.
#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Pane {
    Notifications,
    LoginItems,
    LocalNetwork,
}

/// Deep link to the pane; `None` when the platform has no such page.
#[must_use]
pub const fn settings_url(os: Platform, pane: Pane) -> Option<&'static str> {
    match (os, pane) {
        (Platform::Mac, Pane::Notifications) => {
            Some("x-apple.systempreferences:com.apple.Notifications-Settings.extension")
        }
        (Platform::Mac, Pane::LoginItems) => {
            Some("x-apple.systempreferences:com.apple.LoginItems-Settings.extension")
        }
        (Platform::Mac, Pane::LocalNetwork) => {
            Some("x-apple.systempreferences:com.apple.preference.security?Privacy_LocalNetwork")
        }
        (Platform::Windows, Pane::Notifications) => Some("ms-settings:notifications"),
        (Platform::Windows, Pane::LoginItems) => Some("ms-settings:startupapps"),
        // Windows asks nothing for the local network; the firewall prompt is the system's own.
        (Platform::Windows, Pane::LocalNetwork) | (Platform::Other, _) => None,
    }
}

/// True for hosts the system treats as local network: private and link-local addresses (also
/// IPv4-mapped IPv6), single-label names and the usual local suffixes. Loopback (`localhost`,
/// `127.0.0.1`, `::1`) is not: macOS never asks for it. No name resolution happens here.
#[must_use]
pub fn is_local_host(host: &Host<&str>) -> bool {
    match host {
        Host::Ipv4(ip) => is_local_ip(IpAddr::V4(*ip)),
        Host::Ipv6(ip) => is_local_ip(IpAddr::V6(*ip)),
        Host::Domain(name) => {
            let name = name.trim_end_matches('.').to_ascii_lowercase();
            if name.is_empty() || name == "localhost" || name.ends_with(".localhost") {
                return false;
            }
            !name.contains('.')
                || [".local", ".lan", ".home.arpa", ".internal"]
                    .iter()
                    .any(|suffix| name.ends_with(suffix))
        }
    }
}

fn is_local_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => v4.is_private() || v4.is_link_local(),
        IpAddr::V6(v6) => {
            if let Some(v4) = v6.to_ipv4_mapped() {
                return is_local_ip(IpAddr::V4(v4));
            }
            let first = v6.segments()[0];
            (first & 0xfe00) == 0xfc00 || (first & 0xffc0) == 0xfe80
        }
    }
}

/// Whether a slow or failed connection to `base_url` is worth a local-network hint on `os`: only
/// macOS holds local connections while its "Local Network" prompt is open and refuses them after
/// "Don't Allow", and only for local hosts.
#[must_use]
pub fn local_network_hint_applies(os: Platform, base_url: &str) -> bool {
    if os != Platform::Mac {
        return false;
    }
    let typed = base_url.trim();
    // The wizard's address step also checks a host typed without scheme (`nas.local:3300`).
    let parsed = if typed.contains("://") {
        Url::parse(typed)
    } else {
        Url::parse(&format!("http://{typed}"))
    };
    let Ok(url) = parsed else {
        return false;
    };
    url.host().is_some_and(|host| is_local_host(&host))
}

/// Build type and platform, so the UI can adapt (for example the folder explanation of the
/// Mac App Store build).
#[derive(Clone, Copy, Debug, Serialize, PartialEq, Eq)]
pub struct BuildInfo {
    /// Store build: sandboxed, `~/.claude` only through a folder the user picks.
    pub store: bool,
    pub os: &'static str,
}

/// `store` is set by the Cargo feature of the same name.
#[must_use]
pub const fn build_info(os: Platform, store: bool) -> BuildInfo {
    BuildInfo {
        store,
        os: os.name(),
    }
}

#[tauri::command]
#[must_use]
pub const fn build_variant() -> BuildInfo {
    build_info(Platform::current(), cfg!(feature = "store"))
}

/// Whether to show the local-network hint for a forge address that answers slowly or not at all.
#[tauri::command]
#[must_use]
pub fn local_network_hint(base_url: String) -> bool {
    local_network_hint_applies(Platform::current(), &base_url)
}

/// Opens the system settings page for `pane`; fails when the platform has none.
///
/// # Errors
/// No such page on this platform, or the system could not open it.
#[tauri::command]
pub fn open_system_settings(app: AppHandle, pane: Pane) -> Result<(), CmdError> {
    let url = settings_url(Platform::current(), pane)
        .ok_or_else(|| CmdError::Window("no settings page on this platform".to_owned()))?;
    app.opener().open_url(url, None::<&str>).map_err(|err| {
        tracing::warn!(
            event = "integration_error",
            integration = "system_settings",
            error = %err,
            "opening the system settings failed"
        );
        CmdError::Window(err.to_string())
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hint(os: Platform, url: &str) -> bool {
        local_network_hint_applies(os, url)
    }

    #[test]
    fn every_pane_has_a_page_on_mac_and_windows_except_local_network_there() {
        for pane in [Pane::Notifications, Pane::LoginItems, Pane::LocalNetwork] {
            assert!(settings_url(Platform::Mac, pane).is_some());
        }
        assert!(settings_url(Platform::Windows, Pane::Notifications).is_some());
        assert!(settings_url(Platform::Windows, Pane::LoginItems).is_some());
        assert!(settings_url(Platform::Windows, Pane::LocalNetwork).is_none());
        assert!(settings_url(Platform::Other, Pane::Notifications).is_none());
    }

    #[test]
    fn settings_urls_use_the_platform_scheme() {
        for pane in [Pane::Notifications, Pane::LoginItems, Pane::LocalNetwork] {
            let mac = settings_url(Platform::Mac, pane).unwrap();
            assert!(mac.starts_with("x-apple.systempreferences:"));
        }
        let win = settings_url(Platform::Windows, Pane::Notifications).unwrap();
        assert!(win.starts_with("ms-settings:"));
    }

    #[test]
    fn hint_only_on_mac_for_local_hosts() {
        assert!(hint(Platform::Mac, "http://192.168.1.20:3000"));
        assert!(hint(Platform::Mac, "https://10.1.2.3"));
        assert!(hint(Platform::Mac, "http://172.16.0.5"));
        assert!(hint(Platform::Mac, "https://forge.local"));
        assert!(hint(Platform::Mac, "http://nas"));
        assert!(hint(Platform::Mac, "http://[fd00::1]:3000"));
        assert!(!hint(Platform::Windows, "http://192.168.1.20:3000"));
        assert!(!hint(Platform::Other, "http://nas"));
    }

    #[test]
    fn local_addresses_are_recognised() {
        for url in [
            "http://nas.local:3300",
            "http://forge.local.:3300",
            "https://Forge.LOCAL",
            "http://git.lan",
            "http://git.home.arpa",
            "http://git.corp.internal",
            "http://192.0.2.10:3300",
            "http://169.254.10.1",
            "http://[fe80::1]:3000",
            "http://[fc00::5]",
            "http://[::ffff:192.0.2.10]:3300",
            "nas.local:3300",
            " 192.0.2.10 ",
        ] {
            assert!(hint(Platform::Mac, url), "{url} is local");
        }
    }

    #[test]
    fn loopback_needs_no_permission() {
        for url in [
            "http://localhost:3000",
            "http://LOCALHOST.",
            "http://forge.localhost",
            "http://127.0.0.1:3000",
            "http://[::1]:3000",
            "http://[::ffff:127.0.0.1]",
        ] {
            assert!(!hint(Platform::Mac, url), "{url} is loopback");
        }
    }

    #[test]
    fn no_hint_for_public_or_unparsable_hosts() {
        assert!(!hint(Platform::Mac, "http://[::ffff:8.8.8.8]"));
        assert!(!hint(Platform::Mac, "https://localforge.example"));
        assert!(!hint(Platform::Mac, "https://codeberg.org"));
        assert!(!hint(Platform::Mac, "https://8.8.8.8"));
        assert!(!hint(Platform::Mac, "http://172.32.0.1"));
        assert!(!hint(Platform::Mac, "http://[2001:db8::1]"));
        assert!(!hint(Platform::Mac, "not a url"));
        assert!(!hint(Platform::Mac, "codeberg.org"));
        assert!(!hint(Platform::Mac, ""));
    }

    #[test]
    fn build_info_carries_store_flag_and_platform() {
        assert_eq!(
            build_info(Platform::Mac, true),
            BuildInfo {
                store: true,
                os: "macos"
            }
        );
        assert_eq!(build_info(Platform::Windows, false).os, "windows");
        assert!(!build_info(Platform::Windows, false).store);
    }

    #[test]
    fn pane_names_match_the_frontend() {
        let pane: Pane = serde_json::from_str("\"login_items\"").unwrap();
        assert_eq!(pane, Pane::LoginItems);
        let pane: Pane = serde_json::from_str("\"local_network\"").unwrap();
        assert_eq!(pane, Pane::LocalNetwork);
    }
}
