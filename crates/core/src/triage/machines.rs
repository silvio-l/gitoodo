//! What the worker machines can do, for triage: their system, whether they answer, the agent
//! CLIs ready there and whether workers may use their desktop. The dispatcher, which polls the
//! machines, writes them to `<state dir>/worker-machines.json`; triage reads the file, or, before
//! the dispatcher wrote one, takes what the configuration knows. With it the model knows that a
//! check on a real Windows, macOS or Linux machine is a worker's job wherever such a machine is
//! set up, not something only a person can do.

use crate::agent::AgentKind;
use crate::orchestration::config::{Config, DesktopUse};
use crate::orchestration::dispatch::host::{LOCAL_ID, PLATFORMS, normalize_os};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

pub const FILE_NAME: &str = "worker-machines.json";

/// At most this many machines are listed in the prompt.
pub const MAX_LISTED: usize = 8;

/// One machine workers run on: this computer or a worker machine reached over SSH.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Machine {
    /// Its name for people and `host:` labels.
    pub name: String,
    /// `macos`, `linux` or `windows`.
    pub os: String,
    /// Its last poll succeeded; `None` when not known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub online: Option<bool>,
    /// The agent CLIs ready for workers there; empty when not known.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub agents: Vec<AgentKind>,
    /// Workers may use its desktop for checks in native apps; `None` when not known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub desktop: Option<bool>,
}

#[must_use]
pub fn path_in(state_dir: &Path) -> PathBuf {
    state_dir.join(FILE_NAME)
}

/// The machines the dispatcher wrote last; `None` without a readable file.
#[must_use]
pub fn load(state_dir: &Path) -> Option<Vec<Machine>> {
    let text = std::fs::read_to_string(path_in(state_dir)).ok()?;
    serde_json::from_str(&text).ok()
}

/// Writes the file atomically (temp file, rename).
///
/// # Errors
/// The file cannot be written.
pub fn save(state_dir: &Path, machines: &[Machine]) -> std::io::Result<()> {
    std::fs::create_dir_all(state_dir)?;
    let path = path_in(state_dir);
    let tmp = path.with_extension("json.tmp");
    std::fs::write(
        &tmp,
        serde_json::to_vec_pretty(machines).map_err(std::io::Error::other)?,
    )?;
    std::fs::rename(&tmp, &path)
}

/// What the configuration alone knows: this computer and every set-up worker machine whose
/// system was seen, without status or agents.
#[must_use]
pub fn from_config(config: &Config) -> Vec<Machine> {
    let mut machines = vec![Machine {
        name: config.local_name(),
        os: std::env::consts::OS.to_owned(),
        online: Some(true),
        agents: Vec::new(),
        desktop: Some(config.desktop_use(LOCAL_ID) != DesktopUse::Off),
    }];
    machines.extend(
        config
            .hosts
            .iter()
            .filter(|h| !h.setup_pending)
            .filter_map(|h| {
                Some(Machine {
                    name: h.name.clone(),
                    os: h.platform.clone()?,
                    online: None,
                    agents: Vec::new(),
                    desktop: Some(h.desktop != DesktopUse::Off),
                })
            }),
    );
    machines
}

/// The machines triage tells the model about: the dispatcher's view, else the configuration's.
#[must_use]
pub fn known(state_dir: &Path, config: &Config) -> Vec<Machine> {
    load(state_dir).unwrap_or_else(|| from_config(config))
}

/// The systems workers can check on: every machine's, also one offline now (the check waits for
/// it instead of a person).
#[must_use]
pub fn systems(machines: &[Machine]) -> BTreeSet<String> {
    machines
        .iter()
        .map(|m| normalize_os(&m.os))
        .filter(|os| PLATFORMS.contains(&os.as_str()))
        .collect()
}

/// One line per machine for the prompt, e.g. `- build-box: windows, online, agents claude,
/// codex, desktop usable`; unknown parts are left out.
#[must_use]
pub fn summary(machines: &[Machine]) -> String {
    let mut out = String::new();
    for machine in machines.iter().take(MAX_LISTED) {
        let name: String = machine
            .name
            .chars()
            .filter(|c| !c.is_control() && *c != '`')
            .take(40)
            .collect();
        let mut parts = vec![normalize_os(&machine.os)];
        match machine.online {
            Some(true) => parts.push("online".to_owned()),
            Some(false) => parts.push("offline now".to_owned()),
            None => {}
        }
        if !machine.agents.is_empty() {
            let agents: Vec<&str> = machine.agents.iter().map(|a| a.program()).collect();
            parts.push(format!("agents {}", agents.join(", ")));
        }
        match machine.desktop {
            Some(true) => parts.push("desktop usable".to_owned()),
            Some(false) => parts.push("no desktop use".to_owned()),
            None => {}
        }
        out.push_str(&format!("- {name}: {}\n", parts.join(", ")));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::orchestration::config::HostConfig;

    fn windows() -> Machine {
        Machine {
            name: "test-laptop".to_owned(),
            os: "Windows".to_owned(),
            online: Some(true),
            agents: vec![AgentKind::ClaudeCode, AgentKind::Codex],
            desktop: Some(true),
        }
    }

    #[test]
    fn the_summary_names_system_status_agents_and_desktop() {
        let text = summary(&[
            windows(),
            Machine {
                name: "box`\nx".to_owned(),
                os: "linux".to_owned(),
                online: Some(false),
                agents: Vec::new(),
                desktop: None,
            },
        ]);
        assert_eq!(
            text,
            "- test-laptop: windows, online, agents claude, codex, desktop usable\n\
             - boxx: linux, offline now\n"
        );
    }

    #[test]
    fn systems_count_offline_machines_and_skip_unknown_ones() {
        let mut offline = windows();
        offline.online = Some(false);
        let odd = Machine {
            os: "plan9".to_owned(),
            ..windows()
        };
        assert_eq!(
            systems(&[offline, odd]),
            BTreeSet::from(["windows".to_owned()])
        );
    }

    #[test]
    fn the_file_wins_over_the_configuration() {
        let dir = tempfile::tempdir().unwrap();
        let mut config = Config::default();
        config.hosts.push(HostConfig {
            name: "linux-box".to_owned(),
            platform: Some("linux".to_owned()),
            ..HostConfig::default()
        });
        config.hosts.push(HostConfig {
            name: "unseen".to_owned(),
            ..HostConfig::default()
        });
        let from_config = known(dir.path(), &config);
        assert_eq!(from_config.len(), 2, "this computer and the seen machine");
        assert_eq!(from_config[1].os, "linux");
        assert_eq!(from_config[1].online, None);
        save(dir.path(), &[windows()]).unwrap();
        assert_eq!(known(dir.path(), &config), vec![windows()]);
    }
}
