//! Commands a worker needs that a machine may lack (`docs/orchestrator/satellites.md`, "Commands
//! a worker machine lacks"). A worker runs under the setup of the machine it is on; the helper
//! commands, global hooks and skills the user keeps on one computer are often absent on another.
//! Such a gap is no bug of the repository, so a worker that cannot do its issue without a command
//! first installs it on that machine and continues. Only if installation is unavailable or
//! fails does it hand the issue back (`gitoodo worker needs --tool NAME`). The dispatcher then
//!
//! - puts a `tool:<name>` label on the issue, so it only goes to machines that have the command
//!   (the user may set the label by hand as well);
//! - remembers that the repository's workers needed it, so its other issues prefer machines that
//!   have it;
//! - marks the machine the worker ran on as lacking it, until a probe there finds it.
//!
//! Each machine is probed for the commands the open issues and repositories need: this computer
//! in process, worker machines over the satellite link (`Request::Tools`). A probe looks for the
//! command on exactly the folders of the `PATH` a worker there gets ([`worker_dirs`]). Nothing
//! here names a particular tool: the names come from the labels and the hand-backs.
//!
//! A worker's word that a command is missing is checked before the machine is marked: when the
//! probe there finds the command, the machine is not marked; the next worker there is told where
//! the command is ([`State::hints_for`]) and to report its error output if it fails. Only a worker
//! that was told and still cannot use it marks the machine ([`Mark::confirmed`]), and the app then
//! says that the command is there but does not work, instead of asking to install it.

use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

/// The label prefix of a command an issue needs (`tool:labctl`).
pub const LABEL_PREFIX: &str = "tool:";
/// The colour of `tool:` labels (as `host:` and `os:` labels).
pub const LABEL_COLOR: &str = "bfd4f2";
/// The state file of the hand-backs and the commands each repository needed.
pub const FILE_NAME: &str = "machine-tools.json";
/// Longest command name.
pub const MAX_NAME: usize = 64;
/// Most commands one hand-back names, and most a repository keeps.
pub const MAX_TOOLS: usize = 8;
/// Longest reason a worker gives for a hand-back.
pub const MAX_REASON: usize = 1000;
/// How long a hand-back marks a machine as lacking a command while no probe there says
/// otherwise (an older worker machine that cannot be probed, or a command the probe finds but
/// a worker that was told so still could not use), and how long the hint to the next worker
/// there holds.
pub const MARK_SECS: i64 = 24 * 60 * 60;

/// Whether `name` can be a command name: letters, digits, `.`, `_`, `+` and `-`, not starting
/// with `.` or `-`, at most [`MAX_NAME`] characters. No path, no spaces, no shell syntax.
#[must_use]
pub fn valid_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= MAX_NAME
        && !name.starts_with(['.', '-'])
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '+' | '-'))
}

/// The command names of a worker's `--tool` value as stored: split at commas and spaces,
/// trimmed, lower case, each once.
///
/// # Errors
/// No name, a name with other characters (named), or more than [`MAX_TOOLS`].
pub fn parse(value: &str) -> Result<Vec<String>, String> {
    let mut out: Vec<String> = Vec::new();
    for name in value
        .split([',', ' '])
        .map(str::trim)
        .filter(|n| !n.is_empty())
    {
        let name = name.to_ascii_lowercase();
        if !valid_name(&name) {
            let shown: String = name.chars().take(MAX_NAME).collect();
            return Err(format!(
                "`{shown}` is no command name (letters, digits, `.`, `_`, `+` and `-` only, no path)"
            ));
        }
        if !out.contains(&name) {
            out.push(name);
        }
    }
    if out.is_empty() {
        return Err("name the missing command with --tool NAME".into());
    }
    if out.len() > MAX_TOOLS {
        return Err(format!("at most {MAX_TOOLS} commands"));
    }
    Ok(out)
}

/// The commands an issue's `tool:` labels name (valid names only, lower case, each once).
#[must_use]
pub fn from_labels<S: AsRef<str>>(labels: &[S]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for label in labels {
        let Some(name) = label
            .as_ref()
            .get(..LABEL_PREFIX.len())
            .filter(|p| p.eq_ignore_ascii_case(LABEL_PREFIX))
            .map(|_| {
                label.as_ref()[LABEL_PREFIX.len()..]
                    .trim()
                    .to_ascii_lowercase()
            })
        else {
            continue;
        };
        if valid_name(&name) && !out.contains(&name) {
            out.push(name);
        }
    }
    out
}

/// The label of command `name`.
#[must_use]
pub fn label(name: &str) -> String {
    format!("{LABEL_PREFIX}{name}")
}

/// Whether the command `name` is a program in one of `dirs`. On Windows `extensions` (from
/// `PATHEXT`, e.g. `.EXE;.CMD`) are tried as well; elsewhere the file must be executable.
#[must_use]
pub fn found_in(name: &str, dirs: &[PathBuf], extensions: &[String]) -> bool {
    locate_in(name, dirs, extensions).is_some()
}

/// Where the command `name` is in `dirs`, the first hit as a shell would take it ([`found_in`]).
#[must_use]
pub fn locate_in(name: &str, dirs: &[PathBuf], extensions: &[String]) -> Option<PathBuf> {
    if !valid_name(name) {
        return None;
    }
    dirs.iter().filter(|d| d.is_absolute()).find_map(|dir| {
        std::iter::once(String::new())
            .chain(extensions.iter().cloned())
            .map(|ext| dir.join(format!("{name}{ext}")))
            .find(|path| runnable(path))
    })
}

/// Where a worker on this computer finds the command `name` ([`worker_dirs`]), if anywhere.
#[must_use]
pub fn locate(name: &str) -> Option<PathBuf> {
    locate_in(name, &worker_dirs(), &path_extensions())
}

#[cfg(unix)]
fn runnable(path: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt as _;
    std::fs::metadata(path).is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
}

#[cfg(not(unix))]
fn runnable(path: &Path) -> bool {
    std::fs::metadata(path).is_ok_and(|m| m.is_file())
}

/// The folders a worker on this computer searches: exactly those of the `PATH` the worker gets
/// (`detect::worker_dirs`: this process's `PATH`, the login shell's, the known install folders
/// such as Homebrew's). The login shell's are read once, blocking up to a few seconds the first
/// time. A probe over other folders than the worker's own `PATH` found commands the worker then
/// did not find.
#[must_use]
pub fn worker_dirs() -> Vec<PathBuf> {
    use crate::agent::detect;
    detect::ensure_login_dirs();
    detect::worker_dirs(
        std::env::var_os("PATH").as_deref(),
        &detect::login_dirs(),
        detect::home_dir().as_deref(),
    )
}

/// `PATHEXT` as a list (Windows); empty elsewhere.
#[must_use]
pub fn path_extensions() -> Vec<String> {
    if !cfg!(windows) {
        return Vec::new();
    }
    std::env::var("PATHEXT")
        .unwrap_or_else(|_| ".COM;.EXE;.BAT;.CMD".into())
        .split(';')
        .map(str::trim)
        .filter(|e| e.starts_with('.'))
        .map(str::to_owned)
        .collect()
}

/// Which of `names` this computer has where a worker looks ([`worker_dirs`]). Invalid names are
/// never found.
#[must_use]
pub fn probe(names: &[String]) -> Vec<String> {
    let dirs = worker_dirs();
    let extensions = path_extensions();
    names
        .iter()
        .filter(|n| found_in(n, &dirs, &extensions))
        .cloned()
        .collect()
}

/// What a probe of one machine found: the commands asked for and those it has.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Probe {
    pub asked: BTreeSet<String>,
    pub found: BTreeSet<String>,
}

impl Probe {
    #[must_use]
    pub fn new(asked: &[String], found: &[String]) -> Self {
        Self {
            asked: asked.iter().cloned().collect(),
            found: found
                .iter()
                .filter(|f| asked.contains(f))
                .cloned()
                .collect(),
        }
    }

    /// The commands the probe looked for and did not find.
    #[must_use]
    pub fn missing(&self) -> BTreeSet<String> {
        self.asked.difference(&self.found).cloned().collect()
    }

    /// `Some(true)` when the probe found `name`, `Some(false)` when it looked and did not,
    /// `None` when it did not look for it.
    #[must_use]
    pub fn has(&self, name: &str) -> Option<bool> {
        self.asked.contains(name).then(|| self.found.contains(name))
    }
}

/// One hand-back: the machine `host` lacks `tool`, until `until` (unix seconds) unless a probe
/// there settles it first.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Mark {
    pub host: String,
    pub tool: String,
    pub until: i64,
    /// A probe there found the command anyway. Such a mark holds only when it is
    /// [`Self::confirmed`]; an older file's settled mark without it is a worker's word the probe
    /// contradicts and becomes a hint at the next probe ([`State::probed`]).
    #[serde(default)]
    pub settled: bool,
    /// The worker had been told where the command is ([`Hint`]) and still could not use it: the
    /// command is there but does not work for a worker. Holds until `until`.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub confirmed: bool,
    /// What the worker said (its error output, at most [`MAX_REASON`] characters).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}

impl Mark {
    /// Whether the mark keeps the machine from issues that need the command: a mark no probe has
    /// looked at yet, or a confirmed one; never a worker's word the probe contradicts.
    #[must_use]
    pub const fn holds(&self) -> bool {
        !self.settled || self.confirmed
    }
}

/// A worker on `host` said `tool` was missing, but the probe there finds it: the next worker
/// there is told where it is and to report its error output if it fails, until `until`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Hint {
    pub host: String,
    pub tool: String,
    pub until: i64,
}

/// The state file: hand-backs per machine and the commands each repository's workers needed.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct State {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub marks: Vec<Mark>,
    /// Hand-backs the probe contradicted ([`Hint`]).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub hints: Vec<Hint>,
    /// `<account>/<owner/repo>` → commands its workers needed, the first first.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub repos: BTreeMap<String, Vec<String>>,
}

/// `reason` cut to [`MAX_REASON`] characters; `None` when empty.
fn short_reason(reason: &str) -> Option<String> {
    let reason = reason.trim();
    (!reason.is_empty()).then(|| reason.chars().take(MAX_REASON).collect())
}

impl State {
    /// Reads the file; a missing or broken one is empty.
    #[must_use]
    pub fn load(state_dir: &Path) -> Self {
        std::fs::read_to_string(state_dir.join(FILE_NAME))
            .ok()
            .and_then(|text| serde_json::from_str(&text).ok())
            .unwrap_or_default()
    }

    /// Writes the file atomically (temp file, rename).
    ///
    /// # Errors
    /// The file cannot be written.
    pub fn save(&self, state_dir: &Path) -> std::io::Result<()> {
        std::fs::create_dir_all(state_dir)?;
        let path = state_dir.join(FILE_NAME);
        let tmp = path.with_extension("json.tmp");
        std::fs::write(
            &tmp,
            serde_json::to_vec_pretty(self).map_err(std::io::Error::other)?,
        )?;
        std::fs::rename(&tmp, &path)
    }

    fn hinted(&self, host: &str, tool: &str, now: i64) -> bool {
        self.hints
            .iter()
            .any(|h| h.host == host && h.tool == tool && h.until > now)
    }

    fn hint(&mut self, host: &str, tool: &str, now: i64) {
        self.hints.retain(|h| !(h.host == host && h.tool == tool));
        self.hints.push(Hint {
            host: host.to_owned(),
            tool: tool.to_owned(),
            until: now.saturating_add(MARK_SECS),
        });
    }

    /// Records a hand-back at `now`: the worker on `host` said it lacks `tools` (`reason`, its
    /// words), and the workers of `repo` (`<account>/<owner/repo>`) need them. `probe` is a probe
    /// of that machine over the worker's own folders, as fresh as can be had; the worker's word
    /// is checked against it:
    ///
    /// - the probe looked and did not find the command: no mark, the probe covers it;
    /// - the probe finds it: no mark, the next worker there is told where it is ([`Hint`]); only
    ///   when a worker that was told says it again is the machine marked ([`Mark::confirmed`]);
    /// - no probe looked for it (an older worker machine): a mark until a probe looks.
    ///
    /// Returns the commands the probe found although the worker said they were missing (those
    /// it hinted, not marked).
    pub fn hand_back(
        &mut self,
        host: &str,
        repo: &str,
        tools: &[String],
        probe: Option<&Probe>,
        reason: &str,
        now: i64,
    ) -> Vec<String> {
        let mut present = Vec::new();
        for tool in tools {
            self.marks.retain(|m| !(m.host == host && m.tool == *tool));
            match probe.and_then(|p| p.has(tool)) {
                Some(false) => {}
                Some(true) if !self.hinted(host, tool, now) => {
                    self.hint(host, tool, now);
                    present.push(tool.clone());
                }
                found => {
                    // Told and still unusable (`Some(true)`), or nobody looked yet (`None`).
                    let confirmed = found == Some(true);
                    if confirmed {
                        self.hints.retain(|h| !(h.host == host && h.tool == *tool));
                    }
                    self.marks.push(Mark {
                        host: host.to_owned(),
                        tool: tool.clone(),
                        until: now.saturating_add(MARK_SECS),
                        settled: confirmed,
                        confirmed,
                        reason: short_reason(reason),
                    });
                }
            }
        }
        let needed = self.repos.entry(repo.to_owned()).or_default();
        for tool in tools {
            if !needed.contains(tool) {
                needed.push(tool.clone());
            }
        }
        if needed.len() > MAX_TOOLS {
            let extra = needed.len() - MAX_TOOLS;
            needed.drain(..extra);
        }
        present
    }

    /// Takes in a fresh probe of `host` at `now`: a mark the probe looked at for the first time is
    /// dropped when the command is missing (the probe covers it) and turned into a hint when it
    /// is there (the worker's word did not hold: the next worker is told where it is). A
    /// confirmed mark stays. Returns whether anything changed.
    pub fn probed(&mut self, host: &str, probe: &Probe, now: i64) -> bool {
        let before = (self.marks.clone(), self.hints.clone());
        let mut found: Vec<String> = Vec::new();
        self.marks.retain(|m| {
            if m.host != host || m.confirmed {
                return true;
            }
            match probe.has(&m.tool) {
                Some(false) => false,
                Some(true) => {
                    found.push(m.tool.clone());
                    false
                }
                None => true,
            }
        });
        for tool in found {
            self.hint(host, &tool, now);
        }
        before != (self.marks.clone(), self.hints.clone())
    }

    /// The person asked to check the machines again (they installed or repaired a command): every
    /// hand-back mark goes, also a confirmed one; the next probes decide alone. Hints stay, so a
    /// worker is still told where a command is. Returns whether any went.
    pub fn forget_marks(&mut self) -> bool {
        let had = !self.marks.is_empty();
        self.marks.clear();
        had
    }

    /// Drops marks and hints past their time; returns whether any went.
    pub fn expire(&mut self, now: i64) -> bool {
        let before = self.marks.len() + self.hints.len();
        self.marks.retain(|m| m.until > now);
        self.hints.retain(|h| h.until > now);
        before != self.marks.len() + self.hints.len()
    }

    /// The commands a worker on `host` said were missing although the probe there finds them:
    /// the next worker there is told ([`Hint`]).
    #[must_use]
    pub fn hints_for(&self, host: &str, now: i64) -> Vec<String> {
        self.hints
            .iter()
            .filter(|h| h.host == host && h.until > now)
            .map(|h| h.tool.clone())
            .collect()
    }

    /// The commands of `tools` that are there but did not work for a worker that was told so
    /// ([`Mark::confirmed`]), on any machine, at `now`.
    #[must_use]
    pub fn unusable(&self, tools: &[String], now: i64) -> Vec<String> {
        tools
            .iter()
            .filter(|t| {
                self.marks
                    .iter()
                    .any(|m| m.tool == **t && m.confirmed && m.until > now)
            })
            .cloned()
            .collect()
    }

    /// The commands the workers of `repo` needed so far.
    #[must_use]
    pub fn needed_by(&self, repo: &str) -> &[String] {
        self.repos.get(repo).map_or(&[], Vec::as_slice)
    }

    /// Forgets that `repo`'s workers needed `tools` (the user let the issue run without them).
    pub fn forget(&mut self, repo: &str, tools: &[String]) {
        if let Some(needed) = self.repos.get_mut(repo) {
            needed.retain(|t| !tools.contains(t));
            if needed.is_empty() {
                self.repos.remove(repo);
            }
        }
    }

    /// Every command any repository needed (for the probes).
    #[must_use]
    pub fn all_needed(&self) -> BTreeSet<String> {
        self.repos.values().flatten().cloned().collect()
    }
}

/// The commands `host` lacks, as far as is known at `now`: those its last probe looked for and
/// did not find, and those a live hand-back there names ([`Mark::holds`]).
#[must_use]
pub fn lacking(state: &State, probe: Option<&Probe>, host: &str, now: i64) -> BTreeSet<String> {
    let mut out = probe.map(Probe::missing).unwrap_or_default();
    out.extend(
        state
            .marks
            .iter()
            .filter(|m| m.host == host && m.until > now && m.holds())
            .map(|m| m.tool.clone()),
    );
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(items: &[&str]) -> Vec<String> {
        items.iter().map(|s| (*s).to_owned()).collect()
    }

    #[test]
    fn command_names_are_plain_names_never_paths_or_shell() {
        for ok in [
            "labctl",
            "gh",
            "node",
            "clang-format",
            "g++",
            "python3.12",
            "x_y",
        ] {
            assert!(valid_name(ok), "{ok}");
        }
        for bad in [
            "", "-rf", ".hidden", "a/b", "..", "a b", "$(x)", "a;b", "C:\\x", "~/bin/x",
        ] {
            assert!(!valid_name(bad), "{bad:?}");
        }
        assert!(!valid_name(&"a".repeat(MAX_NAME + 1)));
    }

    #[test]
    fn a_tool_value_is_split_lowered_and_deduplicated() {
        assert_eq!(parse("labctl, GH gh").unwrap(), names(&["labctl", "gh"]));
        assert!(parse("  ,").unwrap_err().contains("--tool"));
        assert!(parse("labctl ../x").unwrap_err().contains("`../x`"));
        let many = (0..=MAX_TOOLS)
            .map(|i| format!("t{i}"))
            .collect::<Vec<_>>()
            .join(",");
        assert!(parse(&many).is_err());
    }

    #[test]
    fn tool_labels_name_the_commands_an_issue_needs() {
        let labels = [
            "ready",
            "tool:labctl",
            "Tool:GH",
            "tool:",
            "tool:a/b",
            "tool:labctl",
        ];
        assert_eq!(from_labels(&labels), names(&["labctl", "gh"]));
        assert_eq!(label("labctl"), "tool:labctl");
    }

    #[cfg(unix)]
    #[test]
    fn a_probe_finds_executables_on_the_given_folders_only() {
        use std::os::unix::fs::PermissionsExt as _;
        let dir = tempfile::tempdir().unwrap();
        let tool = dir.path().join("labctl");
        std::fs::write(&tool, "#!/bin/sh\n").unwrap();
        let plain = dir.path().join("notes");
        std::fs::write(&plain, "text").unwrap();
        let dirs = vec![dir.path().to_path_buf()];
        assert!(!found_in("labctl", &dirs, &[]), "not executable yet");
        std::fs::set_permissions(&tool, std::fs::Permissions::from_mode(0o755)).unwrap();
        assert!(found_in("labctl", &dirs, &[]));
        assert!(!found_in("notes", &dirs, &[]));
        assert!(!found_in("gh", &dirs, &[]));
        assert!(!found_in("labctl", &[PathBuf::from("relative")], &[]));
    }

    #[test]
    fn a_probe_reports_what_it_looked_for() {
        let probe = Probe::new(&names(&["labctl", "gh"]), &names(&["gh", "other"]));
        assert_eq!(probe.has("gh"), Some(true));
        assert_eq!(probe.has("labctl"), Some(false));
        assert_eq!(probe.has("node"), None);
        assert_eq!(probe.missing(), BTreeSet::from(["labctl".to_owned()]));
    }

    #[test]
    fn a_hand_back_marks_the_machine_and_remembers_the_repository_need() {
        let mut state = State::default();
        state.hand_back("hpbox", "a/o/r", &names(&["labctl"]), None, "", 100);
        assert_eq!(state.needed_by("a/o/r"), names(&["labctl"]).as_slice());
        assert_eq!(
            lacking(&state, None, "hpbox", 101),
            BTreeSet::from(["labctl".to_owned()])
        );
        assert!(lacking(&state, None, "local", 101).is_empty());
        // The mark ends by itself.
        assert!(lacking(&state, None, "hpbox", 100 + MARK_SECS).is_empty());
        assert!(state.expire(100 + MARK_SECS));
        assert!(state.marks.is_empty());
    }

    #[test]
    fn a_probe_that_finds_the_command_missing_takes_over_and_ends_the_wait_once_installed() {
        let mut state = State::default();
        state.hand_back("mb", "a/o/r", &names(&["labctl"]), None, "", 100);
        // The next probe looks and does not find it: the probe covers it from now on.
        let missing = Probe::new(&names(&["labctl"]), &[]);
        assert!(state.probed("mb", &missing, 100));
        assert!(state.marks.is_empty());
        assert!(state.hints.is_empty());
        assert_eq!(
            lacking(&state, Some(&missing), "mb", 101),
            BTreeSet::from(["labctl".to_owned()])
        );
        // Installed there: the next probe finds it and nothing holds the machine back.
        let found = Probe::new(&names(&["labctl"]), &names(&["labctl"]));
        assert!(lacking(&state, Some(&found), "mb", 102).is_empty());
    }

    /// The worker said `pod` was missing, but it was only not on the worker's `PATH`: the probe
    /// finds it, so the machine is not marked and the next worker there is told where it is.
    /// Only a worker that was told and still cannot use it marks the machine, with its words.
    #[test]
    fn a_worker_claim_the_probe_contradicts_leaves_no_mark_but_a_hint() {
        let mut state = State::default();
        let found = Probe::new(&names(&["pod"]), &names(&["pod"]));
        let present = state.hand_back(
            "local",
            "a/o/r",
            &names(&["pod"]),
            Some(&found),
            "build stops without pod",
            100,
        );
        assert_eq!(present, names(&["pod"]));
        assert!(state.marks.is_empty());
        assert!(lacking(&state, Some(&found), "local", 101).is_empty());
        assert_eq!(state.hints_for("local", 101), names(&["pod"]));
        assert!(state.hints_for("mb", 101).is_empty());
        assert!(state.unusable(&names(&["pod"]), 101).is_empty());
        // Told, and still unusable: now the machine is marked, with the worker's error output.
        let present = state.hand_back(
            "local",
            "a/o/r",
            &names(&["pod"]),
            Some(&found),
            "pod: bad interpreter",
            200,
        );
        assert!(present.is_empty());
        assert!(state.hints.is_empty());
        assert!(state.marks[0].confirmed && state.marks[0].holds());
        assert_eq!(
            state.marks[0].reason.as_deref(),
            Some("pod: bad interpreter")
        );
        assert_eq!(lacking(&state, Some(&found), "local", 201).len(), 1);
        assert_eq!(state.unusable(&names(&["pod", "x"]), 201), names(&["pod"]));
        // A later probe keeps a confirmed mark; it ends with its time.
        assert!(!state.probed("local", &found, 300));
        assert!(state.expire(200 + MARK_SECS));
        assert!(state.marks.is_empty());
    }

    /// A worker machine probed after the hand-back: the probe that finds the command turns the
    /// mark into a hint, so the machine takes the issue again.
    #[test]
    fn a_later_probe_that_finds_the_command_turns_the_mark_into_a_hint() {
        let mut state = State::default();
        state.hand_back("mb", "a/o/r", &names(&["labctl"]), None, "", 100);
        let found = Probe::new(&names(&["labctl"]), &names(&["labctl"]));
        assert!(state.probed("mb", &found, 150));
        assert!(state.marks.is_empty());
        assert!(lacking(&state, Some(&found), "mb", 200).is_empty());
        assert_eq!(state.hints_for("mb", 200), names(&["labctl"]));
        assert!(state.hints_for("mb", 150 + MARK_SECS).is_empty());
    }

    /// The file an older build wrote: a settled mark (the probe found the command, the worker's
    /// word was taken anyway). It no longer holds the machine back and becomes a hint at the
    /// next probe, so an issue waiting only for it is dispatched again.
    #[test]
    fn an_older_settled_mark_no_longer_holds_and_becomes_a_hint() {
        let old: State = serde_json::from_str(
            r#"{"marks":[{"host":"local","tool":"pod","until":1000,"settled":true}],
                "repos":{"a/o/r":["flutter","dart","pod"]}}"#,
        )
        .unwrap();
        assert!(!old.marks[0].holds());
        assert!(lacking(&old, None, "local", 10).is_empty());
        let mut state = old;
        let found = Probe::new(&names(&["pod"]), &names(&["pod"]));
        assert!(state.probed("local", &found, 10));
        assert!(state.marks.is_empty());
        assert_eq!(state.hints_for("local", 11), names(&["pod"]));
    }

    #[test]
    fn a_hand_back_the_probe_already_covers_leaves_no_mark() {
        let mut state = State::default();
        let missing = Probe::new(&names(&["labctl"]), &[]);
        state.hand_back("mb", "a/o/r", &names(&["labctl"]), Some(&missing), "", 100);
        assert!(state.marks.is_empty());
        assert!(state.hints.is_empty());
        assert_eq!(state.all_needed(), BTreeSet::from(["labctl".to_owned()]));
        state.forget("a/o/r", &names(&["labctl"]));
        assert!(state.repos.is_empty());
    }

    #[test]
    fn the_state_file_round_trips_and_a_broken_one_is_empty() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(State::load(dir.path()), State::default());
        let mut state = State::default();
        state.hand_back("mb", "a/o/r", &names(&["labctl"]), None, "why", 100);
        let found = Probe::new(&names(&["gh"]), &names(&["gh"]));
        state.hand_back("mb", "a/o/r", &names(&["gh"]), Some(&found), "", 100);
        state.save(dir.path()).unwrap();
        assert_eq!(State::load(dir.path()), state);
        std::fs::write(dir.path().join(FILE_NAME), "{broken").unwrap();
        assert_eq!(State::load(dir.path()), State::default());
    }

    #[cfg(unix)]
    #[test]
    fn locate_names_the_first_folder_that_has_the_command() {
        use std::os::unix::fs::PermissionsExt as _;
        let (a, b) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        for dir in [&a, &b] {
            let tool = dir.path().join("pod");
            std::fs::write(&tool, "#!/bin/sh\n").unwrap();
            std::fs::set_permissions(&tool, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        let dirs = vec![b.path().to_path_buf(), a.path().to_path_buf()];
        assert_eq!(locate_in("pod", &dirs, &[]), Some(b.path().join("pod")));
        assert_eq!(locate_in("gh", &dirs, &[]), None);
        assert_eq!(locate_in("../pod", &dirs, &[]), None);
    }
}
