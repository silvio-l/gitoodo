//! Renaming a worker machine (#2549, #2551). The name is what `host:` labels, the dispatcher and
//! the stored observations know a machine by; the SSH target is a field of its own and stays.
//! A rename keeps every setting of the machine and keeps its former name as an alias, so open
//! issues labelled `host:<former name>` still go to the same machine. The alias goes once no
//! open issue carries it any more ([`Config::drop_unused_host_aliases`]), or the user moves the
//! labels to the new name (`host_labels::relabel`).

use super::config::{Config, normalize_host_name, validate_host_name};
use super::dispatch::host::{normalize_os, platform_of};
use crate::store::StoreError;
use std::path::Path;

/// Why a machine cannot take a name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RenameError {
    /// No worker machine has the old name.
    UnknownHost(String),
    /// Not 1-32 lowercase letters, digits or dashes, or `local`.
    Invalid(String),
    /// Another worker machine has the name, now or as a former name.
    Duplicate(String),
    /// This computer has the name or the alias.
    LocalName(String),
    /// The name stands for every machine of another system (`win`, `mac`, …).
    Platform(String),
}

impl RenameError {
    /// Stable reason for the app.
    #[must_use]
    pub const fn reason(&self) -> &'static str {
        match self {
            Self::UnknownHost(_) => "unknown_host",
            Self::Invalid(_) => "invalid_name",
            Self::Duplicate(_) => "duplicate",
            Self::LocalName(_) => "local_name",
            Self::Platform(_) => "platform_name",
        }
    }

    #[must_use]
    pub fn message(&self) -> &str {
        match self {
            Self::UnknownHost(m)
            | Self::Invalid(m)
            | Self::Duplicate(m)
            | Self::LocalName(m)
            | Self::Platform(m) => m,
        }
    }
}

impl std::fmt::Display for RenameError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.message())
    }
}

impl std::error::Error for RenameError {}

impl Config {
    /// The worker machine whose name or former name is `name` (case ignored).
    #[must_use]
    pub fn satellite_named(&self, name: &str) -> Option<&str> {
        let name = name.trim();
        self.hosts
            .iter()
            .find(|h| {
                h.name.eq_ignore_ascii_case(name)
                    || h.aliases.iter().any(|a| a.eq_ignore_ascii_case(name))
            })
            .map(|h| h.name.as_str())
    }

    /// Checks the former names of the worker machines: each one names a single machine.
    pub(super) fn validate_host_aliases(&self) -> Result<(), String> {
        let mut seen: Vec<&str> = self.hosts.iter().map(|h| h.name.as_str()).collect();
        for host in &self.hosts {
            for alias in &host.aliases {
                if seen.iter().any(|s| s.eq_ignore_ascii_case(alias)) {
                    return Err(format!(
                        "host {}: the former name {alias} names another machine too",
                        host.name
                    ));
                }
                seen.push(alias);
            }
        }
        Ok(())
    }

    /// Renames the worker machine `old` to `new` and keeps `old` as its alias. The SSH target and
    /// every other setting stay. Checked like a new machine: valid for `host:` labels, no other
    /// machine's name or former name, not this computer's name or alias, and no platform alias
    /// of another system. Returns the stored (normalised) name; the same name changes nothing.
    ///
    /// # Errors
    /// See [`RenameError`]; nothing changes then.
    pub fn rename_host(&mut self, old: &str, new: &str) -> Result<String, RenameError> {
        let new = normalize_host_name(new);
        let index = self
            .hosts
            .iter()
            .position(|h| h.name == old)
            .ok_or_else(|| RenameError::UnknownHost(format!("unknown host {old}")))?;
        if new == old {
            return Ok(new);
        }
        validate_host_name(&new).map_err(RenameError::Invalid)?;
        if let Some(owner) = self.satellite_named(&new)
            && owner != old
        {
            return Err(RenameError::Duplicate(format!(
                "the remote machine {owner} is already called {new}"
            )));
        }
        if self.names_this_machine(&new) {
            return Err(RenameError::LocalName(format!(
                "{new} is this machine's name"
            )));
        }
        if let Some(platform) = platform_of(&new, &self.platform_aliases) {
            let own = self.hosts[index].platform.as_deref().map(normalize_os);
            if own.as_deref() != Some(platform) {
                return Err(RenameError::Platform(format!(
                    "{new} stands for any {platform} machine"
                )));
            }
        }
        let host = &mut self.hosts[index];
        host.aliases.retain(|a| !a.eq_ignore_ascii_case(&new));
        if !host.aliases.iter().any(|a| a.eq_ignore_ascii_case(old)) {
            host.aliases.push(old.to_owned());
        }
        host.name.clone_from(&new);
        Ok(new)
    }

    /// Drops the former names no open issue uses any more (`in_use` says whether one does).
    /// Returns `(machine, former name)` for each one dropped.
    pub fn drop_unused_host_aliases(
        &mut self,
        in_use: impl Fn(&str) -> bool,
    ) -> Vec<(String, String)> {
        let mut dropped = Vec::new();
        for host in &mut self.hosts {
            host.aliases.retain(|alias| {
                let keep = in_use(alias);
                if !keep {
                    dropped.push((host.name.clone(), alias.clone()));
                }
                keep
            });
        }
        dropped
    }
}

/// Moves what the state folder keeps under a machine's name (the last agent check and the
/// desktop rollout) to its new name.
///
/// # Errors
/// A file cannot be written; what moved before stays moved.
pub fn move_records(dir: &Path, old: &str, new: &str) -> Result<(), StoreError> {
    crate::host_checks::rename(dir, old, new)?;
    crate::desktop_rollout::rename_record(dir, old, new).map_err(StoreError::from)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::orchestration::config::{DesktopUse, HostConfig};

    fn config() -> Config {
        let mut config = Config::default();
        config.local_host.name = Some("studio".into());
        config.local_host.aliases = vec!["old-studio".into()];
        config.hosts.push(HostConfig {
            name: "alt".into(),
            ssh: "me@alt.local".into(),
            port: Some(2222),
            password: true,
            max_workers: Some(3),
            agents_off: vec![crate::agent::AgentKind::Codex],
            carry: Some(false),
            carry_prefer: true,
            carry_off: vec!["x".into()],
            desktop: DesktopUse::default(),
            platform: Some("macos".into()),
            ..HostConfig::default()
        });
        config.hosts.push(HostConfig {
            name: "pc".into(),
            ssh: "me@pc".into(),
            aliases: vec!["box".into()],
            platform: Some("windows".into()),
            ..HostConfig::default()
        });
        config
    }

    #[test]
    fn a_rename_keeps_every_setting_and_the_target_and_keeps_the_old_name_as_alias() {
        let mut config = config();
        let before = config.hosts[0].clone();
        assert_eq!(config.rename_host("alt", " Air ").unwrap(), "air");
        let after = &config.hosts[0];
        assert_eq!(after.name, "air");
        assert_eq!(after.aliases, vec!["alt".to_owned()]);
        let mut same = after.clone();
        same.name = before.name.clone();
        same.aliases.clear();
        assert_eq!(same, before);
        config.validate().unwrap();
    }

    #[test]
    fn an_issue_with_the_old_label_goes_to_the_same_machine() {
        let mut config = config();
        assert!(config.host_aliases("alt").is_empty());
        config.rename_host("alt", "air").unwrap();
        assert_eq!(config.host_aliases("air"), vec!["alt".to_owned()]);
        assert!(config.knows_host("alt"));
        assert!(config.knows_host("AIR"));
        assert!(crate::orchestration::dispatch::host::names_host(
            "alt",
            "air",
            &config.host_aliases("air")
        ));
    }

    #[test]
    fn renaming_back_drops_the_alias() {
        let mut config = config();
        config.rename_host("alt", "air").unwrap();
        config.rename_host("air", "alt").unwrap();
        assert_eq!(config.hosts[0].name, "alt");
        assert_eq!(config.hosts[0].aliases, vec!["air".to_owned()]);
        assert_eq!(config.rename_host("alt", "alt").unwrap(), "alt");
    }

    #[test]
    fn invalid_taken_local_and_platform_names_are_refused_and_change_nothing() {
        for (new, reason) in [
            ("", "invalid_name"),
            ("Has Space", "invalid_name"),
            ("local", "invalid_name"),
            ("pc", "duplicate"),
            ("PC", "duplicate"),
            ("box", "duplicate"),
            ("studio", "local_name"),
            ("old-studio", "local_name"),
            ("win", "platform_name"),
        ] {
            let mut config = config();
            let before = config.hosts.clone();
            let err = config.rename_host("alt", new).unwrap_err();
            assert_eq!(err.reason(), reason, "{new}");
            assert_eq!(config.hosts, before, "{new}");
        }
        let mut config = config();
        assert_eq!(
            config.rename_host("nope", "x").unwrap_err().reason(),
            "unknown_host"
        );
        // The platform alias of its own system is fine.
        assert_eq!(config.rename_host("alt", "mac").unwrap(), "mac");
    }

    #[test]
    fn a_former_name_cannot_become_this_machines_name_or_a_new_machine() {
        let mut config = config();
        assert_eq!(
            config.set_local_name("box").unwrap_err().reason(),
            "duplicate"
        );
        assert_eq!(config.satellite_named("BOX"), Some("pc"));
        config.hosts[0].aliases.push("box".into());
        assert!(config.validate().is_err());
    }

    #[test]
    fn unused_aliases_are_dropped() {
        let mut config = config();
        config.rename_host("alt", "air").unwrap();
        let dropped = config.drop_unused_host_aliases(|a| a == "box");
        assert_eq!(dropped, vec![("air".to_owned(), "alt".to_owned())]);
        assert!(config.hosts[0].aliases.is_empty());
        assert_eq!(config.hosts[1].aliases, vec!["box".to_owned()]);
    }

    #[test]
    fn checks_and_rollout_move_to_the_new_name() {
        let dir = tempfile::tempdir().unwrap();
        crate::host_checks::record(dir.path(), "alt", Vec::new()).unwrap();
        crate::host_checks::record(dir.path(), "pc", Vec::new()).unwrap();
        let record = crate::desktop_rollout::HostRecord::failed(None, "x".into(), 7);
        crate::desktop_rollout::save_record(dir.path(), "alt", Some(record.clone())).unwrap();
        move_records(dir.path(), "alt", "air").unwrap();
        let checks = crate::host_checks::load(dir.path());
        assert!(checks.contains_key("air") && checks.contains_key("pc"));
        assert!(!checks.contains_key("alt"));
        let rollout = crate::desktop_rollout::load_records(dir.path());
        assert_eq!(rollout.get("air"), Some(&record));
        assert!(!rollout.contains_key("alt"));
        // Nothing stored under the name is fine.
        move_records(dir.path(), "gone", "new").unwrap();
    }
}
