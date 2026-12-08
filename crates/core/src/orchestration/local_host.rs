//! The name of the machine that runs the dispatcher (#750). Its host id stays `local` (leases,
//! worker lists); `host:` labels may also name it by its own name or by an alias the user added
//! ("treat `host:studio` as this machine"). The name defaults to the machine's short host name,
//! made safe for a label, and is written into `orchestration.json` the first time the app starts
//! after this field existed, so a later rename of the computer does not move labels silently.

use super::config::{
    Config, DesktopUse, normalize_host_name, validate_host_name, validate_ssh_target,
};
use super::dispatch::host::{LOCAL_ID, names_host, normalize_os, platform_of};
use serde::{Deserialize, Serialize};
use std::path::Path;

/// Fallback when the system reports no usable host name.
pub const FALLBACK_NAME: &str = "this-machine";

/// Names of this machine besides the fixed id `local`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LocalHost {
    /// The machine's name for `host:` labels; `None` in configs written before #750 (filled by
    /// [`Config::migrate_local_host`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// Further names that mean this machine (labels inherited from older setups).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub aliases: Vec<String>,
    /// The most workers this machine runs at once (#967), at least 1; `None` = automatic (one
    /// per `dispatch.cores_per_worker` cores).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_workers: Option<u32>,
    /// Whether workers may use this machine's desktop for checks in native apps (#995); absent
    /// while it is the default.
    #[serde(default, skip_serializing_if = "DesktopUse::is_default")]
    pub desktop: DesktopUse,
}

impl LocalHost {
    #[must_use]
    pub fn is_unset(&self) -> bool {
        self.name.is_none()
            && self.aliases.is_empty()
            && self.max_workers.is_none()
            && self.desktop.is_default()
    }
}

/// A raw host name as a label-safe name: lowercase ASCII letters, digits and single dashes, at
/// most 32 characters, only the part before the first dot (`Alexs-Mac.fritz.box` →
/// `alexs-mac`). Empty when nothing usable is left.
#[must_use]
pub fn sanitize(raw: &str) -> String {
    let short = raw.trim().split('.').next().unwrap_or_default();
    let mut out = String::new();
    for c in short.chars() {
        let c = c.to_ascii_lowercase();
        if c.is_ascii_lowercase() || c.is_ascii_digit() {
            out.push(c);
        } else if !out.is_empty() && !out.ends_with('-') {
            out.push('-');
        }
    }
    out.truncate(32);
    out.trim_matches('-').to_owned()
}

/// The machine's host name as the system reports it, if any. No process is started: macOS asks
/// `gethostname`, Windows reads `COMPUTERNAME`, Linux the kernel's host name.
#[must_use]
pub fn system_host_name() -> Option<String> {
    #[cfg(target_os = "macos")]
    let raw = nix::unistd::gethostname()
        .ok()
        .and_then(|h| h.into_string().ok());
    #[cfg(windows)]
    let raw = std::env::var("COMPUTERNAME").ok();
    #[cfg(all(unix, not(target_os = "macos")))]
    let raw = std::fs::read_to_string("/proc/sys/kernel/hostname")
        .or_else(|_| std::fs::read_to_string("/etc/hostname"))
        .ok();
    #[cfg(not(any(unix, windows)))]
    let raw: Option<String> = None;
    raw.filter(|h| !h.trim().is_empty())
}

/// The default name for this machine from its host name: [`sanitize`]d, [`FALLBACK_NAME`] when
/// nothing usable is left, and with `-2`, `-3`, ... when a satellite already has it.
#[must_use]
pub fn default_name(host_name: Option<&str>, taken: &[String]) -> String {
    let base = host_name
        .map(sanitize)
        .filter(|n| validate_host_name(n).is_ok())
        .unwrap_or_else(|| FALLBACK_NAME.to_owned());
    let free = |n: &str| !taken.iter().any(|t| t.eq_ignore_ascii_case(n));
    if free(&base) {
        return base;
    }
    (2..)
        .map(|i| {
            let suffix = format!("-{i}");
            let mut stem = base.clone();
            stem.truncate(32 - suffix.len());
            format!("{}{suffix}", stem.trim_end_matches('-'))
        })
        .find(|n| free(n))
        .unwrap_or(base)
}

/// Why `name` may not name a machine running `os`: it is the platform alias of another system
/// (`win` on a Mac would take every `host:win` issue meant for a Windows machine).
fn foreign_platform(
    name: &str,
    extra: &std::collections::BTreeMap<String, String>,
    os: &str,
) -> Option<String> {
    let own = normalize_os(os);
    platform_of(name, extra)
        .filter(|platform| *platform != own)
        .map(|platform| format!("{name} stands for any {platform} machine; this one runs {own}"))
}

/// Why a name cannot be this machine's name or alias.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NameError {
    /// Not 1-32 lowercase letters, digits or dashes, or `local`.
    Invalid(String),
    /// A satellite has this name.
    Satellite(String),
}

impl NameError {
    /// Stable reason for the app (`invalid_name`, `duplicate`).
    #[must_use]
    pub const fn reason(&self) -> &'static str {
        match self {
            Self::Invalid(_) => "invalid_name",
            Self::Satellite(_) => "duplicate",
        }
    }

    #[must_use]
    pub fn message(&self) -> &str {
        match self {
            Self::Invalid(m) | Self::Satellite(m) => m,
        }
    }
}

impl Config {
    /// This machine's name (after [`Config::migrate_local_host`], always set; before, the default
    /// from the system's host name).
    #[must_use]
    pub fn local_name(&self) -> String {
        self.local_host
            .name
            .clone()
            .unwrap_or_else(|| default_name(system_host_name().as_deref(), &self.satellite_names()))
    }

    /// Every name of this machine for `host:` labels: its name, its aliases, then `local`.
    #[must_use]
    pub fn local_names(&self) -> Vec<String> {
        let mut names = vec![self.local_name()];
        names.extend(self.local_host.aliases.iter().cloned());
        names.push(LOCAL_ID.to_owned());
        names
    }

    /// The names a `host:` label may use for the host with this id besides the id itself: this
    /// machine's names for `local`, a satellite's former names (#2549). Shared by the dispatcher
    /// and the daemon's `next`, so both match a label the same way (#750).
    #[must_use]
    pub fn host_aliases(&self, id: &str) -> Vec<String> {
        if id == LOCAL_ID {
            self.local_names()
        } else {
            self.hosts
                .iter()
                .find(|h| h.name == id)
                .map(|h| h.aliases.clone())
                .unwrap_or_default()
        }
    }

    /// The user's worker maximum for the host with this id (#967): this machine's for `local`,
    /// the satellite's otherwise; `None` = automatic.
    #[must_use]
    pub fn host_max_workers(&self, id: &str) -> Option<u32> {
        if id == LOCAL_ID {
            self.local_host.max_workers
        } else {
            self.hosts
                .iter()
                .find(|h| h.name == id)
                .and_then(|h| h.max_workers)
        }
    }

    /// Points the satellite `name` to another SSH target and port (#2550); the name and every
    /// other setting stay. A port of `None` leaves it to the user's ssh config.
    ///
    /// # Errors
    /// An unsafe or empty target, port 0, or no satellite with this name; nothing changes then.
    pub fn set_host_target(
        &mut self,
        name: &str,
        ssh: &str,
        port: Option<u16>,
    ) -> Result<(), String> {
        let ssh = ssh.trim();
        validate_ssh_target(ssh)?;
        if port == Some(0) {
            return Err("ssh port must be between 1 and 65535".into());
        }
        let host = self
            .hosts
            .iter_mut()
            .find(|h| h.name == name)
            .ok_or_else(|| format!("unknown host {name}"))?;
        ssh.clone_into(&mut host.ssh);
        host.port = port;
        Ok(())
    }

    /// Sets or clears (`None` = automatic) the worker maximum of the host with this id (#967).
    ///
    /// # Errors
    /// A maximum of zero, or no satellite with this id.
    pub fn set_host_max_workers(&mut self, id: &str, max: Option<u32>) -> Result<(), String> {
        super::config::check_max_workers(max)?;
        if id == LOCAL_ID {
            self.local_host.max_workers = max;
            return Ok(());
        }
        let host = self
            .hosts
            .iter_mut()
            .find(|h| h.name == id)
            .ok_or_else(|| format!("unknown host {id}"))?;
        host.max_workers = max;
        Ok(())
    }

    /// How workers may use the desktop of the host with this id (#995): this machine's for
    /// `local`, the satellite's otherwise; [`DesktopUse::Off`] for an unknown id.
    #[must_use]
    pub fn desktop_use(&self, id: &str) -> DesktopUse {
        if id == LOCAL_ID {
            self.local_host.desktop
        } else {
            self.hosts
                .iter()
                .find(|h| h.name == id)
                .map_or(DesktopUse::Off, |h| h.desktop)
        }
    }

    /// Sets how workers may use the desktop of the host with this id (#995).
    ///
    /// # Errors
    /// An idle time outside 30-3600 s, or no satellite with this id.
    pub fn set_desktop_use(&mut self, id: &str, desktop: DesktopUse) -> Result<(), String> {
        desktop.validate()?;
        if id == LOCAL_ID {
            self.local_host.desktop = desktop;
            return Ok(());
        }
        let host = self
            .hosts
            .iter_mut()
            .find(|h| h.name == id)
            .ok_or_else(|| format!("unknown host {id}"))?;
        host.desktop = desktop;
        Ok(())
    }

    /// Moves the former single test desktop (#986) to the machine it named (`None` = this
    /// machine); a name that is no longer a machine is dropped. Returns whether there was one.
    pub fn migrate_test_desktop(&mut self) -> bool {
        let Some(legacy) = self.legacy_test_desktop.take() else {
            return false;
        };
        let id = legacy.target.as_deref().unwrap_or(LOCAL_ID);
        if self.set_desktop_use(id, legacy.desktop_use()).is_err() {
            tracing::info!(
                event = "config_migration",
                "former test desktop names no machine; dropped"
            );
        }
        true
    }

    /// Whether workers of `agent` may run on the host with this id (#957): this machine always
    /// (its agent comes from the agent settings), a satellite unless the user switched the agent
    /// off for it.
    #[must_use]
    pub fn host_allows_agent(&self, id: &str, agent: crate::agent::AgentKind) -> bool {
        id == LOCAL_ID
            || self
                .hosts
                .iter()
                .find(|h| h.name == id)
                .is_some_and(|h| !h.setup_pending && h.allows(agent))
    }

    /// Sets the role of the satellite with this id (worker or test machine,
    /// [`super::config::HostRole`]); a new test machine whose desktop use is still the default
    /// gets "any time".
    ///
    /// # Errors
    /// No satellite with this id.
    pub fn set_host_role(&mut self, id: &str, role: super::config::HostRole) -> Result<(), String> {
        self.hosts
            .iter_mut()
            .find(|h| h.name == id)
            .ok_or_else(|| format!("unknown host {id}"))?
            .set_role(role);
        Ok(())
    }

    /// Whether the satellite with this id is a test machine (never an AI worker); this machine
    /// and unknown ids are not.
    #[must_use]
    pub fn is_test_machine(&self, id: &str) -> bool {
        self.hosts.iter().any(|h| h.name == id && h.is_test())
    }

    /// Sets the agents switched off on the satellite with this id (#957); sorted, without
    /// repeats.
    ///
    /// # Errors
    /// No satellite with this id.
    pub fn set_host_agents_off(
        &mut self,
        id: &str,
        mut off: Vec<crate::agent::AgentKind>,
    ) -> Result<(), String> {
        let host = self
            .hosts
            .iter_mut()
            .find(|h| h.name == id)
            .ok_or_else(|| format!("unknown host {id}"))?;
        off.sort_by_key(|a| a.program());
        off.dedup();
        host.agents_off = off;
        Ok(())
    }

    /// Sets the agents for which the satellite with this id does not get this computer's
    /// sign-in (#1259); sorted, without repeats.
    ///
    /// # Errors
    /// No satellite with this id.
    pub fn set_host_login_transfer_off(
        &mut self,
        id: &str,
        mut off: Vec<crate::agent::AgentKind>,
    ) -> Result<(), String> {
        let host = self
            .hosts
            .iter_mut()
            .find(|h| h.name == id)
            .ok_or_else(|| format!("unknown host {id}"))?;
        off.sort_by_key(|a| a.program());
        off.dedup();
        host.login_transfer_off = off;
        Ok(())
    }

    /// Sets "take my setup along" for the satellite with this id: `on` (`None` = by the same
    /// person, `carry::identity`), whether the carried setup wins over the machine's own, and the
    /// credentials switched off (sorted, without repeats).
    ///
    /// # Errors
    /// No satellite with this id.
    pub fn set_host_carry(
        &mut self,
        id: &str,
        on: Option<bool>,
        prefer: bool,
        mut off: Vec<String>,
    ) -> Result<(), String> {
        let host = self
            .hosts
            .iter_mut()
            .find(|h| h.name == id)
            .ok_or_else(|| format!("unknown host {id}"))?;
        off.retain(|id| !id.trim().is_empty() && id.len() <= 512);
        off.sort();
        off.dedup();
        host.carry = on;
        host.carry_prefer = prefer;
        host.carry_off = off;
        Ok(())
    }

    /// Whether the satellite `id` may use this computer's sign-in of `agent` (#1259).
    #[must_use]
    pub fn host_transfers_login(&self, id: &str, agent: crate::agent::AgentKind) -> bool {
        id != LOCAL_ID
            && self
                .hosts
                .iter()
                .find(|h| h.name == id)
                .is_some_and(|h| h.transfers_login(agent))
    }

    /// Names of the configured satellites.
    #[must_use]
    pub fn satellite_names(&self) -> Vec<String> {
        self.hosts.iter().map(|h| h.name.clone()).collect()
    }

    /// Whether a `host:` label value names this machine or a satellite (case ignored).
    #[must_use]
    pub fn knows_host(&self, label: &str) -> bool {
        names_host(label, LOCAL_ID, &self.local_names())
            || self
                .hosts
                .iter()
                .any(|h| names_host(label, &h.name, &h.aliases))
    }

    /// Whether `name` is one of this machine's names (a new satellite may not take it).
    #[must_use]
    pub fn names_this_machine(&self, name: &str) -> bool {
        names_host(name, LOCAL_ID, &self.local_names())
    }

    /// Fills in this machine's name in a config written before #750: the default from
    /// `host_name`. Returns whether anything changed.
    pub fn migrate_local_host(&mut self, host_name: Option<&str>) -> bool {
        if self.local_host.name.is_some() {
            return false;
        }
        let mut taken = self.satellite_names();
        taken.extend(self.local_host.aliases.iter().cloned());
        self.local_host.name = Some(default_name(host_name, &taken));
        true
    }

    fn check_local(&self, name: &str) -> Result<(), NameError> {
        validate_host_name(name).map_err(NameError::Invalid)?;
        if let Some(owner) = self.satellite_named(name) {
            return Err(NameError::Satellite(if owner.eq_ignore_ascii_case(name) {
                format!("a remote machine is already called {name}")
            } else {
                format!("{name} is a former name of the remote machine {owner}")
            }));
        }
        if let Some(problem) = foreign_platform(name, &self.platform_aliases, std::env::consts::OS)
        {
            return Err(NameError::Invalid(problem));
        }
        Ok(())
    }

    /// Renames this machine. A former alias with the new name is dropped (it is the name now).
    ///
    /// # Errors
    /// The name is invalid or a satellite has it.
    pub fn set_local_name(&mut self, name: &str) -> Result<(), NameError> {
        let name = normalize_host_name(name);
        let name = name.as_str();
        self.check_local(name)?;
        self.local_host
            .aliases
            .retain(|a| !a.eq_ignore_ascii_case(name));
        self.local_host.name = Some(name.to_owned());
        Ok(())
    }

    /// Adds an alias for this machine; one it already has is fine. Returns whether it was new.
    ///
    /// # Errors
    /// The alias is invalid or a satellite has it.
    pub fn add_local_alias(&mut self, alias: &str) -> Result<bool, NameError> {
        let alias = normalize_host_name(alias);
        self.check_local(&alias)?;
        if self.names_this_machine(&alias) {
            return Ok(false);
        }
        self.local_host.aliases.push(alias);
        Ok(true)
    }

    /// Removes an alias; returns whether it was there.
    pub fn remove_local_alias(&mut self, alias: &str) -> bool {
        let before = self.local_host.aliases.len();
        self.local_host
            .aliases
            .retain(|a| !a.eq_ignore_ascii_case(alias.trim()));
        before != self.local_host.aliases.len()
    }

    /// Checks this machine's names: valid, distinct, no satellite with one of them.
    pub(super) fn validate_local_host(&self) -> Result<(), String> {
        let mut seen: Vec<&str> = Vec::new();
        for name in self.local_host.name.iter().chain(&self.local_host.aliases) {
            self.check_local(name).map_err(|e| e.message().to_owned())?;
            if seen.iter().any(|s| s.eq_ignore_ascii_case(name)) {
                return Err(format!("this machine has the name {name} twice"));
            }
            seen.push(name);
        }
        Ok(())
    }

    /// Writes this machine's default name into an existing `orchestration.json` that has none
    /// yet (#750), so the name stays when the computer is renamed later, and moves a former
    /// single test desktop to its machine (#995) and the former single worker program to Claude
    /// Code's own program path (#963). Only the app calls this, under its config-write lock; the
    /// dispatcher never writes the file. A missing file stays missing. Returns whether the file
    /// was written.
    ///
    /// # Errors
    /// The file cannot be read, is invalid or cannot be written.
    pub fn migrate_file(dir: &Path) -> Result<bool, String> {
        let path = dir.join("orchestration.json");
        let bytes = match std::fs::read(&path) {
            Ok(bytes) => bytes,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(false),
            Err(_) => return Err("cannot read orchestration.json".into()),
        };
        let mut stored: Self =
            serde_json::from_slice(&bytes).map_err(|_| "invalid orchestration.json".to_owned())?;
        let program = stored.dispatch.migrate_worker_program(Path::is_file);
        if stored.local_host.name.is_some()
            && stored.legacy_test_desktop.is_none()
            && program.is_none()
        {
            return Ok(false);
        }
        if let Some(outcome) = program {
            // The outcome only; the path itself stays out of the log.
            tracing::info!(
                event = "config.worker_program_migrated",
                outcome = outcome.as_str(),
                "the former worker program now belongs to Claude Code"
            );
        }
        let config = Self::load(dir)?;
        config.save(dir)?;
        Ok(true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::orchestration::config::HostConfig;

    fn satellite(name: &str) -> HostConfig {
        HostConfig {
            name: name.into(),
            ssh: format!("me@{name}"),
            ..HostConfig::default()
        }
    }

    /// #2550: a new target changes only `ssh` and `port`; a bad one changes nothing.
    #[test]
    fn a_new_target_keeps_the_name_and_every_other_setting() {
        let mut config = Config::default();
        let mut host = satellite("box");
        host.port = Some(22);
        host.max_workers = Some(3);
        host.password = true;
        host.platform = Some("linux".into());
        host.setup_pending = true;
        config.hosts.push(host.clone());
        config.hosts.push(satellite("other"));
        config
            .set_host_target("box", " me@new-box ", Some(2222))
            .unwrap();
        let expected = HostConfig {
            ssh: "me@new-box".into(),
            port: Some(2222),
            ..host
        };
        assert_eq!(config.hosts[0], expected);
        assert_eq!(config.hosts[1], satellite("other"));
        config.set_host_target("box", "me@new-box", None).unwrap();
        assert_eq!(config.hosts[0].port, None);

        let before = config.hosts.clone();
        for (name, ssh, port) in [
            ("box", "", None),
            ("box", "   ", None),
            ("box", "-oProxyCommand=x", None),
            ("box", "me@bo x", None),
            ("box", "me:pw@box", None),
            ("box", "me@box", Some(0)),
            ("nope", "me@box", None),
        ] {
            assert!(config.set_host_target(name, ssh, port).is_err(), "{ssh:?}");
            assert_eq!(config.hosts, before);
        }
    }

    #[test]
    fn incomplete_setup_never_receives_workers_and_survives_restart() {
        use crate::agent::AgentKind;
        let mut config = Config::default();
        let mut host = satellite("box");
        host.setup_pending = true;
        config.hosts.push(host);
        let mut restored: Config =
            serde_json::from_str(&serde_json::to_string(&config).unwrap()).unwrap();
        assert!(!restored.host_allows_agent("box", AgentKind::Codex));
        assert!(!restored.host_allows_agent("unknown", AgentKind::Codex));
        assert!(restored.host_allows_agent(LOCAL_ID, AgentKind::Codex));
        restored.hosts[0].setup_pending = false;
        assert!(restored.host_allows_agent("box", AgentKind::Codex));
    }

    /// #1259: a machine gets this computer's sign-ins unless the user took them back (Gemini
    /// CLI's too since #1408), this computer itself never.
    #[test]
    fn login_transfer_per_machine() {
        use crate::agent::AgentKind;
        let mut config = Config::default();
        config.hosts.push(satellite("box"));
        assert!(config.host_transfers_login("box", AgentKind::ClaudeCode));
        assert!(config.host_transfers_login("box", AgentKind::Codex));
        assert!(config.host_transfers_login("box", AgentKind::Gemini));
        assert!(!config.host_transfers_login(LOCAL_ID, AgentKind::Codex));
        config
            .set_host_login_transfer_off("box", vec![AgentKind::Codex, AgentKind::Codex])
            .unwrap();
        assert_eq!(config.hosts[0].login_transfer_off, vec![AgentKind::Codex]);
        assert!(!config.host_transfers_login("box", AgentKind::Codex));
        assert!(config.host_transfers_login("box", AgentKind::ClaudeCode));
        let back: Config = serde_json::from_str(&serde_json::to_string(&config).unwrap()).unwrap();
        assert_eq!(back.hosts[0].login_transfer_off, vec![AgentKind::Codex]);
        assert!(
            config
                .set_host_login_transfer_off("nope", Vec::new())
                .is_err()
        );
    }

    /// A test machine never allows an agent, whatever is switched on there; the role
    /// round-trips, is left out for worker machines, and a new test machine's default desktop
    /// use becomes "any time" while a chosen one stays.
    #[test]
    fn test_machines_allow_no_agent_and_keep_their_desktop() {
        use super::super::config::HostRole;
        use crate::agent::AgentKind;
        let mut config = Config::default();
        config.hosts.push(satellite("lab"));
        config.hosts.push(satellite("box"));
        config.hosts[1].desktop = DesktopUse::Off;
        assert!(!config.is_test_machine("lab"));
        config.set_host_role("lab", HostRole::Test).unwrap();
        config.set_host_role("box", HostRole::Test).unwrap();
        assert!(config.is_test_machine("lab"));
        assert!(!config.is_test_machine(LOCAL_ID));
        assert_eq!(config.desktop_use("lab"), DesktopUse::Always);
        assert_eq!(
            config.desktop_use("box"),
            DesktopUse::Off,
            "chosen use stays"
        );
        for agent in AgentKind::ALL {
            assert!(!config.host_allows_agent("lab", agent), "{agent:?}");
            assert!(!config.host_transfers_login("lab", agent), "{agent:?}");
            assert!(config.host_allows_agent(LOCAL_ID, agent));
        }
        assert_eq!(config.hosts[0].login_transfer_blocked(), AgentKind::ALL);
        assert_eq!(config.hosts[0].carry_choice(), Some(false));
        let value = serde_json::to_value(&config).unwrap();
        assert_eq!(value["hosts"][0]["role"], "test");
        let back: Config = serde_json::from_value(value).unwrap();
        assert_eq!(back.hosts[0].role, HostRole::Test);
        config.set_host_role("lab", HostRole::Worker).unwrap();
        assert!(config.host_allows_agent("lab", AgentKind::Codex));
        assert!(
            serde_json::to_value(&config).unwrap()["hosts"][0]
                .get("role")
                .is_none()
        );
        assert!(config.set_host_role("nope", HostRole::Test).is_err());
    }

    /// #957: an agent switched off for a machine keeps workers of that agent off it only.
    #[test]
    fn agents_switched_off_per_machine() {
        use crate::agent::AgentKind;
        let mut config = Config::default();
        config.hosts.push(satellite("box"));
        assert!(config.host_allows_agent("box", AgentKind::Codex));
        config
            .set_host_agents_off(
                "box",
                vec![AgentKind::Codex, AgentKind::Gemini, AgentKind::Codex],
            )
            .unwrap();
        assert_eq!(
            config.hosts[0].agents_off,
            [AgentKind::Codex, AgentKind::Gemini]
        );
        assert!(!config.host_allows_agent("box", AgentKind::Codex));
        assert!(config.host_allows_agent("box", AgentKind::ClaudeCode));
        assert!(config.host_allows_agent(LOCAL_ID, AgentKind::Codex));
        let back: Config = serde_json::from_str(&serde_json::to_string(&config).unwrap()).unwrap();
        assert_eq!(back.hosts[0].agents_off, config.hosts[0].agents_off);
        assert!(config.set_host_agents_off("nope", Vec::new()).is_err());
        config.set_host_agents_off("box", Vec::new()).unwrap();
        assert!(
            serde_json::to_value(&config).unwrap()["hosts"][0]
                .get("agents_off")
                .is_none()
        );
    }

    #[test]
    fn worker_maximums_round_trip_validate_and_stay_out_when_automatic() {
        let mut config = Config::default();
        config.hosts.push(satellite("box"));
        // Automatic everywhere: nothing new in the file.
        let plain = serde_json::to_value(&config).unwrap();
        assert!(plain.get("local_host").is_none());
        assert!(plain["hosts"][0].get("max_workers").is_none());
        assert_eq!(config.host_max_workers(LOCAL_ID), None);

        config.set_host_max_workers("box", Some(2)).unwrap();
        config.set_host_max_workers(LOCAL_ID, Some(3)).unwrap();
        assert_eq!(config.host_max_workers("box"), Some(2));
        assert_eq!(config.host_max_workers(LOCAL_ID), Some(3));
        assert!(config.validate().is_ok());
        let text = serde_json::to_string(&config).unwrap();
        let back: Config = serde_json::from_str(&text).unwrap();
        assert_eq!(back.hosts[0].max_workers, Some(2));
        assert_eq!(back.local_host.max_workers, Some(3));
        assert!(!back.local_host.is_unset());

        assert!(config.set_host_max_workers("box", Some(0)).is_err());
        assert!(config.set_host_max_workers("nope", Some(1)).is_err());
        assert_eq!(
            config.host_max_workers("box"),
            Some(2),
            "a refused value changes nothing"
        );
        config.set_host_max_workers("box", None).unwrap();
        assert_eq!(config.host_max_workers("box"), None);

        // A zero written by hand is refused when the file is checked.
        config.hosts[0].max_workers = Some(0);
        assert!(config.validate().unwrap_err().contains("max_workers"));
        config.hosts[0].max_workers = None;
        config.local_host.max_workers = Some(0);
        assert!(config.validate().unwrap_err().contains("max_workers"));
    }

    #[test]
    fn host_names_become_label_safe() {
        for (raw, want) in [
            ("Alexs-MacBook-Pro.local", "alexs-macbook-pro"),
            ("mac", "mac"),
            ("DESKTOP-4F2K9", "desktop-4f2k9"),
            ("Alex's  Mac Studio", "alex-s-mac-studio"),
            ("--x--", "x"),
            ("Überrechner", "berrechner"),
            ("", ""),
            ("...", ""),
            (
                "a-very-long-host-name-that-goes-on-and-on",
                "a-very-long-host-name-that-goes",
            ),
        ] {
            assert_eq!(sanitize(raw), want, "{raw}");
        }
    }

    #[test]
    fn the_default_avoids_satellite_names_and_falls_back() {
        assert_eq!(default_name(Some("Mac.fritz.box"), &[]), "mac");
        assert_eq!(default_name(Some("mac"), &["mac".into()]), "mac-2");
        assert_eq!(
            default_name(Some("mac"), &["mac".into(), "mac-2".into()]),
            "mac-3"
        );
        assert_eq!(default_name(None, &[]), FALLBACK_NAME);
        assert_eq!(default_name(Some("¿?"), &[]), FALLBACK_NAME);
        assert_eq!(default_name(Some("local"), &[]), FALLBACK_NAME);
    }

    #[test]
    fn an_old_config_gets_a_name_once_and_keeps_loading() {
        let mut config: Config = serde_json::from_str(r#"{"hosts":[]}"#).unwrap();
        assert!(config.local_host.is_unset());
        assert!(config.migrate_local_host(Some("Mac")));
        assert_eq!(config.local_host.name.as_deref(), Some("mac"));
        assert!(!config.migrate_local_host(Some("Other")), "only once");
        assert_eq!(config.local_name(), "mac");
        let text = serde_json::to_string(&config).unwrap();
        assert!(text.contains(r#""local_host":{"name":"mac"}"#), "{text}");
        let unset = serde_json::to_string(&Config::default()).unwrap();
        assert!(!unset.contains("local_host"), "unset is not written");
    }

    #[test]
    fn the_file_migration_writes_the_name_once() {
        let dir = tempfile::tempdir().unwrap();
        assert!(
            !Config::migrate_file(dir.path()).unwrap(),
            "no file, no write"
        );
        assert!(!dir.path().join("orchestration.json").exists());
        std::fs::write(
            dir.path().join("orchestration.json"),
            r#"{"hosts":[{"name":"ubu","ssh":"me@ubu"}]}"#,
        )
        .unwrap();
        assert!(Config::migrate_file(dir.path()).unwrap());
        let stored = std::fs::read_to_string(dir.path().join("orchestration.json")).unwrap();
        let config: Config = serde_json::from_str(&stored).unwrap();
        let name = config.local_host.name.clone().expect("written");
        assert_ne!(name, "ubu");
        assert!(validate_host_name(&name).is_ok());
        assert!(!Config::migrate_file(dir.path()).unwrap(), "only once");
    }

    /// The former worker program (#963): moved to Claude Code once, then never written again.
    #[test]
    fn the_file_migration_moves_the_worker_program_to_claude_code_once() {
        let dir = tempfile::tempdir().unwrap();
        let wrapper = dir.path().join("claude-wrapper");
        std::fs::write(&wrapper, "#!/bin/sh\n").unwrap();
        let file = dir.path().join("orchestration.json");
        let write = |program: &str| {
            let text = serde_json::json!({
                "local_host": {"name": "box"},
                "dispatch": {"worker_program": program},
            });
            std::fs::write(&file, text.to_string()).unwrap();
        };
        let read = || -> serde_json::Value {
            serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap()
        };
        let path = wrapper.display().to_string();
        write(&path);
        assert!(Config::migrate_file(dir.path()).unwrap());
        let stored = read();
        assert!(stored["dispatch"].get("worker_program").is_none());
        assert_eq!(
            stored["dispatch"]["agent_programs"]["claude_code"],
            path.as_str()
        );
        assert!(!Config::migrate_file(dir.path()).unwrap(), "only once");
        // The old default and a path to a missing file leave Claude Code found automatically.
        for program in ["claude", "/no/such/claude"] {
            write(program);
            assert!(Config::migrate_file(dir.path()).unwrap(), "{program}");
            let stored = read();
            assert!(stored["dispatch"].get("worker_program").is_none());
            assert!(
                stored["dispatch"].get("agent_programs").is_none(),
                "{program}"
            );
            assert!(!Config::migrate_file(dir.path()).unwrap(), "only once");
        }
        // An empty value needs no write.
        write("");
        assert!(!Config::migrate_file(dir.path()).unwrap());
    }

    #[test]
    fn local_names_include_alias_and_local_and_clash_with_no_satellite() {
        let mut config = Config::default();
        config.hosts.push(satellite("ubu"));
        // Set directly: `mac` is a platform alias, which only a Mac may take as its name.
        config.local_host.name = Some("mac".into());
        assert_eq!(config.add_local_alias("Studio"), Ok(true));
        assert_eq!(config.add_local_alias("studio"), Ok(false));
        assert_eq!(config.local_names(), ["mac", "studio", "local"]);
        assert_eq!(config.host_aliases(LOCAL_ID), config.local_names());
        assert!(config.host_aliases("ubu").is_empty());
        for label in ["mac", "STUDIO", "local", "ubu", "Ubu"] {
            assert!(config.knows_host(label), "{label}");
        }
        assert!(!config.knows_host("win"));
        assert_eq!(
            config.set_local_name("ubu").unwrap_err().reason(),
            "duplicate"
        );
        assert_eq!(
            config.add_local_alias("ubu").unwrap_err().reason(),
            "duplicate"
        );
        assert_eq!(
            config.set_local_name("local").unwrap_err().reason(),
            "invalid_name"
        );
        assert_eq!(
            config.set_local_name("Mac Book").unwrap_err().reason(),
            "invalid_name"
        );
        config.set_local_name(" PC840-Windows ").unwrap();
        assert_eq!(config.local_name(), "pc840-windows", "stored lower-cased");
        config.set_local_name("studio").unwrap();
        assert_eq!(
            config.local_names(),
            ["studio", "local"],
            "the alias became the name"
        );
        assert!(config.validate().is_ok());
        assert!(config.remove_local_alias("nope").eq(&false));
    }

    #[test]
    fn a_platform_alias_of_another_system_is_no_name_for_this_machine() {
        let none = std::collections::BTreeMap::new();
        assert_eq!(foreign_platform("mac", &none, "macos"), None);
        assert_eq!(foreign_platform("studio2", &none, "macos"), None);
        assert_eq!(
            foreign_platform("ubu", &none, "macos").as_deref(),
            Some("ubu stands for any linux machine; this one runs macos")
        );
        assert!(foreign_platform("win", &none, "macos").is_some());
        assert!(foreign_platform("mac", &none, "windows").is_some());
        let extra = std::collections::BTreeMap::from([("nixbox".to_owned(), "linux".to_owned())]);
        assert!(foreign_platform("nixbox", &extra, "macos").is_some());
        assert_eq!(foreign_platform("nixbox", &extra, "linux"), None);
        // The guard runs on every rename and alias.
        let mut config = Config::default();
        let foreign = if cfg!(windows) { "mac" } else { "win" };
        assert_eq!(
            config.add_local_alias(foreign).unwrap_err().reason(),
            "invalid_name"
        );
        assert_eq!(
            config.set_local_name(foreign).unwrap_err().reason(),
            "invalid_name"
        );
    }

    #[test]
    fn a_stored_clash_fails_validation() {
        let mut config = Config::default();
        config.local_host.name = Some("ubu".into());
        config.hosts.push(satellite("ubu"));
        assert!(config.validate().is_err());
        // A name of no system: `mac`, `ubu` and `win` stand for one, valid only on it.
        config.local_host.name = Some("desk".into());
        config.local_host.aliases = vec!["desk".into()];
        assert!(config.validate().is_err(), "a name twice");
        config.local_host.aliases = vec!["local".into()];
        assert!(config.validate().is_err(), "local is implicit");
        config.local_host.aliases.clear();
        assert!(config.validate().is_ok());
    }
}
