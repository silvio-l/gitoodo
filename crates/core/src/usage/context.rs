//! The visit dimensions: coarse facts about the install, each from a closed set or a bucket. They
//! are derived from the settings here, so no account label, login, host or repo name can reach the
//! payload: hosts are reduced to "cloud" or "self", counts to buckets.

use super::taxonomy::{Forge, Mode, RepoBucket};
use crate::agent::AgentKind;
use crate::model::ForgeKind;
use crate::store::{Language, Settings};
use std::collections::{BTreeMap, BTreeSet};
use time::OffsetDateTime;

/// How this build was shipped.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Variant {
    DirectMac,
    /// Mac App Store.
    Mas,
    WinInstaller,
    /// Microsoft Store.
    Msix,
    DirectLinux,
}

impl Variant {
    /// The variant of this platform; `store` = built with the `store` feature.
    #[must_use]
    pub const fn current(store: bool) -> Self {
        if cfg!(target_os = "macos") {
            if store { Self::Mas } else { Self::DirectMac }
        } else if cfg!(windows) {
            if store {
                Self::Msix
            } else {
                Self::WinInstaller
            }
        } else {
            Self::DirectLinux
        }
    }

    #[must_use]
    pub const fn id(self) -> &'static str {
        match self {
            Self::DirectMac => "direct-mac",
            Self::Mas => "mas",
            Self::WinInstaller => "win-installer",
            Self::Msix => "msix",
            Self::DirectLinux => "direct-linux",
        }
    }
}

/// Where the connected forges run: public cloud services, own servers, or both.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HostClass {
    None,
    Cloud,
    SelfHosted,
    Mixed,
}

impl HostClass {
    #[must_use]
    pub const fn id(self) -> &'static str {
        match self {
            Self::None => "none",
            Self::Cloud => "cloud",
            Self::SelfHosted => "self",
            Self::Mixed => "mixed",
        }
    }
}

/// Public forge services; any other host counts as self-hosted.
const CLOUD_HOSTS: &[&str] = &["github.com", "gitlab.com", "codeberg.org", "gitea.com"];

/// Hosts known to run Forgejo, so no probe is needed.
const FORGEJO_HOSTS: &[&str] = &["codeberg.org"];

fn host_of(base_url: &str) -> Option<String> {
    url::Url::parse(base_url)
        .ok()?
        .host_str()
        .map(str::to_ascii_lowercase)
}

/// Whether `base_url` is one of the public services.
#[must_use]
pub fn is_cloud(base_url: &str) -> bool {
    host_of(base_url).is_some_and(|h| CLOUD_HOSTS.contains(&h.as_str()))
}

/// The forge type of an account: GitHub and GitLab by kind; Gitea-API servers are Forgejo when a
/// probe found it (`flavors`) or the host is known to run it, Gitea otherwise.
#[must_use]
pub fn forge_of(kind: ForgeKind, base_url: &str, flavor: Option<Forge>) -> Forge {
    match kind {
        ForgeKind::GitHub => Forge::GitHub,
        ForgeKind::GitLab => Forge::GitLab,
        ForgeKind::Gitea => match flavor {
            Some(found) => found,
            None if host_of(base_url).is_some_and(|h| FORGEJO_HOSTS.contains(&h.as_str())) => {
                Forge::Forgejo
            }
            None => Forge::Gitea,
        },
    }
}

/// Account count bucket.
#[must_use]
pub const fn accounts_bucket(count: usize) -> &'static str {
    match count {
        0 => "0",
        1 => "1",
        2 => "2",
        3..=5 => "3_5",
        _ => "gt5",
    }
}

/// Days since the install's consent, as a bucket.
#[must_use]
pub const fn age_bucket(days: i64) -> &'static str {
    match days {
        ..=0 => "0",
        1..=6 => "1_6",
        7..=29 => "7_29",
        30..=89 => "30_89",
        90..=179 => "90_179",
        _ => "gt180",
    }
}

const fn language_id(language: Language) -> Option<&'static str> {
    match language {
        Language::De => Some("de"),
        Language::En => Some("en"),
        Language::Es => Some("es"),
        Language::Ar => Some("ar"),
        Language::Hi => Some("hi"),
        Language::ZhHans => Some("zh-hans"),
        Language::System => None,
    }
}

const fn agent_id(kind: AgentKind) -> &'static str {
    kind.id()
}

/// The facts sent with every request. Built only through [`Context::from_settings`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Context {
    variant: Variant,
    mode: Mode,
    language: &'static str,
    forges: BTreeSet<Forge>,
    hosts: HostClass,
    agent: &'static str,
    accounts: usize,
    repos: u32,
}

impl Context {
    /// `ui_language` is the language the window resolved "system" to; `repos` the enabled repos
    /// over all accounts; `flavors` the probed forge type per account id.
    #[must_use]
    pub fn from_settings(
        settings: &Settings,
        variant: Variant,
        ui_language: Option<Language>,
        repos: u32,
        flavors: &BTreeMap<String, Forge>,
    ) -> Self {
        let language = language_id(settings.language)
            .or_else(|| ui_language.and_then(language_id))
            .unwrap_or("other");
        let forges = settings
            .accounts
            .iter()
            .map(|a| forge_of(a.kind, &a.base_url, flavors.get(&a.id).copied()))
            .collect();
        let cloud = settings
            .accounts
            .iter()
            .filter(|a| is_cloud(&a.base_url))
            .count();
        let hosts = match (cloud, settings.accounts.len() - cloud) {
            (0, 0) => HostClass::None,
            (_, 0) => HostClass::Cloud,
            (0, _) => HostClass::SelfHosted,
            _ => HostClass::Mixed,
        };
        let mode = match settings.app_mode {
            crate::store::settings::AppMode::Direct => Mode::Direct,
            crate::store::settings::AppMode::Orchestrator => Mode::Orchestrator,
        };
        Self {
            variant,
            mode,
            language,
            forges,
            hosts,
            agent: agent_id(settings.ai.agents.orchestrator),
            accounts: settings.accounts.len(),
            repos,
        }
    }

    /// `(index, value)` of every visit dimension (Matomo custom dimensions 1–12).
    #[must_use]
    pub fn dimensions(&self, installed: OffsetDateTime, now: OffsetDateTime) -> Vec<(u8, String)> {
        let forges = if self.forges.is_empty() {
            "none".to_owned()
        } else {
            self.forges
                .iter()
                .map(|f| f.id())
                .collect::<Vec<_>>()
                .join("+")
        };
        let (year, week, _) = installed.to_iso_week_date();
        let days = (now - installed).whole_days();
        vec![
            (1, crate::version().to_owned()),
            (2, self.variant.id().to_owned()),
            (
                3,
                format!("{}-{}", std::env::consts::OS, std::env::consts::ARCH),
            ),
            (4, self.mode.id().to_owned()),
            (5, self.language.to_owned()),
            (6, forges),
            (7, self.hosts.id().to_owned()),
            (8, self.agent.to_owned()),
            (9, accounts_bucket(self.accounts).to_owned()),
            (10, RepoBucket::of(self.repos).id().to_owned()),
            (11, format!("{year}-w{week:02}")),
            (12, age_bucket(days).to_owned()),
        ]
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::AccountConfig;

    fn account(id: &str, kind: ForgeKind, url: &str) -> AccountConfig {
        AccountConfig {
            id: id.to_owned(),
            kind,
            label: format!("label of {id}"),
            base_url: url.to_owned(),
            login: format!("login-{id}"),
        }
    }

    #[test]
    fn forges_and_hosts_are_classes_never_names() {
        let s = Settings {
            accounts: vec![
                account("a", ForgeKind::GitHub, "https://github.com"),
                account("b", ForgeKind::Gitea, "https://git.acme-secret.example"),
                account("c", ForgeKind::Gitea, "https://codeberg.org"),
            ],
            ..Settings::default()
        };
        let flavors = BTreeMap::from([("b".to_owned(), Forge::Forgejo)]);
        let ctx = Context::from_settings(&s, Variant::DirectMac, None, 7, &flavors);
        let at = OffsetDateTime::UNIX_EPOCH;
        let dims = ctx.dimensions(at, at);
        let get = |i: u8| dims.iter().find(|(n, _)| *n == i).unwrap().1.clone();
        assert_eq!(get(6), "forgejo+github");
        assert_eq!(get(7), "mixed");
        assert_eq!(get(9), "3_5");
        assert_eq!(get(10), "6_20");
        let all = format!("{dims:?}");
        for secret in ["acme", "label of", "login-", "codeberg"] {
            assert!(!all.contains(secret), "{secret} leaked: {all}");
        }
    }

    #[test]
    fn system_language_uses_the_resolved_one() {
        let s = Settings {
            language: Language::System,
            ..Settings::default()
        };
        let none = BTreeMap::new();
        let at = OffsetDateTime::UNIX_EPOCH;
        let ctx = Context::from_settings(&s, Variant::Msix, Some(Language::Hi), 0, &none);
        assert_eq!(ctx.dimensions(at, at)[4].1, "hi");
        let unknown = Context::from_settings(&s, Variant::Msix, None, 0, &none);
        assert_eq!(unknown.dimensions(at, at)[4].1, "other");
    }

    #[test]
    fn variants_name_the_channel() {
        let ids: Vec<&str> = [false, true].map(|s| Variant::current(s).id()).to_vec();
        if cfg!(target_os = "macos") {
            assert_eq!(ids, ["direct-mac", "mas"]);
        } else if cfg!(windows) {
            assert_eq!(ids, ["win-installer", "msix"]);
        }
    }

    #[test]
    fn install_age_and_week_are_coarse() {
        let installed = time::macros::datetime!(2026-11-16 10:00 UTC);
        let ctx = Context::from_settings(
            &Settings::default(),
            Variant::DirectMac,
            None,
            0,
            &BTreeMap::new(),
        );
        let dims = ctx.dimensions(installed, installed + time::Duration::days(12));
        assert_eq!(dims[10].1, "2026-w47");
        assert_eq!(dims[11].1, "7_29");
        assert_eq!(age_bucket(0), "0");
        assert_eq!(age_bucket(400), "gt180");
    }
}
