//! Issues that wait for a host (#565): a ready issue whose `os:`/`host:` labels no reachable host
//! with a free slot satisfies. The dispatcher records them in `<state dir>/host-wait.json` with
//! the concrete reason (#750); the classifier shows them in the read model. The dispatcher raises
//! one notification per issue and reason, for reasons only the user can end
//! ([`WaitReason::needs_user`]), once the reason has held longer than [`NOTIFY_AFTER_SECS`]. An
//! issue leaves the file as soon as a host can take it, so a later wait is a new wait period with
//! its own notifications.
//!
//! Reasons that do not end by themselves (a missing command, an expired login, a full disk, a
//! machine that stays away) turn into a lasting blockade after a fixed time per reason
//! ([`escalate_after`], #2532): the wait is marked [`HostWait::escalated`], so "Asked of me"
//! lists it and the repository card counts it, and the dispatcher tells the user once per
//! reason and repository in its run ([`Watch`]).
//!
//! Before that, what Gitoodo can end by itself it ends ([`remedy`], #2533): a lasting full disk
//! or build budget of this machine gets one clean-up pass right away, past its back-off, once per
//! cause ([`Watch::escalate_with`], [`Repair`]). The wait escalates only when that pass did not
//! end it within [`REMEDY_GRACE_SECS`]. What only a person can end (a sign-in, a
//! command or agent to install, a machine to switch on) escalates as before.

pub use crate::orchestration::dispatch::host::{WaitLimit, WaitLogin, WaitReason};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

pub const FILE_NAME: &str = "host-wait.json";

/// How long an issue waits for its host before the maintainer is told.
pub const NOTIFY_AFTER_SECS: i64 = 600;

/// How long this dispatcher process must have watched a wait itself before it may count as a
/// lasting blockade, as for the label relief (#2520): right after a start the worker machines
/// have not reported yet, and a wait recorded long before would escalate on stale facts.
pub const ESCALATE_SETTLE_SECS: i64 = 15 * 60;

/// A missing command or coding agent, or an expired sign-in: nothing on the machine changes
/// it until a person installs or signs in, and every minute of waiting is lost, so it is
/// called a blockade after half an hour.
pub const ESCALATE_SETUP_SECS: i64 = 30 * 60;

/// A machine that does not answer, is paused after failed starts or is out of disk space: it
/// often comes back by itself (woken, retried, cleaned up by Gitoodo or a running worker), so
/// two hours pass before it counts as lasting.
pub const ESCALATE_MACHINE_SECS: i64 = 2 * 60 * 60;

/// A build that does not fit the build budget: running workers' build output shrinks as they
/// finish and Gitoodo cleans up for it first (#1804), which can take a few long runs, so only six
/// hours without room count as lasting.
pub const ESCALATE_BUILD_SECS: i64 = 6 * 60 * 60;

/// How long `reason` may hold before the wait counts as a lasting blockade, or `None` when it
/// never does by time: it ends by itself (a full machine, a limit, the usage window, an update,
/// the repository's share), or Gitoodo removes its labels (`label_relief`, #2520) and it
/// escalates only when that does not take hold ([`Watch::escalate`]).
#[must_use]
pub const fn escalate_after(reason: WaitReason) -> Option<i64> {
    match reason {
        WaitReason::LoginExpired
        | WaitReason::ToolMissing
        | WaitReason::AgentMissing
        | WaitReason::TestMachine => Some(ESCALATE_SETUP_SECS),
        WaitReason::DiskLow | WaitReason::Offline | WaitReason::MachinePaused => {
            Some(ESCALATE_MACHINE_SECS)
        }
        WaitReason::BuildBudget => Some(ESCALATE_BUILD_SECS),
        WaitReason::UnknownHost
        | WaitReason::NoPlatform
        | WaitReason::OsMismatch
        | WaitReason::UpdatePending
        | WaitReason::UsageGate
        | WaitReason::LowMemory
        | WaitReason::AtCapacity
        | WaitReason::HostLimit
        | WaitReason::GlobalLimit
        | WaitReason::Sleeping
        | WaitReason::RepoShare => None,
    }
}

/// What Gitoodo can do by itself about a lasting blockade before it tells the user (#2533).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Remedy {
    /// One clean-up pass on this machine right away, past the back-off of the passes for a low
    /// disk (`hygiene.md`, "Build output"): the build output of every worktree no worker, lease,
    /// tracked work or own session holds (ended runs, closed or merged issues), then that of
    /// waiting workers, the incremental caches of running ones and the tier B cleanup, with a
    /// fresh measurement that also drops expected builds past their time. It removes only what
    /// git ignores as whole folders, nothing tracked, no sources and nothing outside the
    /// worktrees but the tool caches the automatic cleanup owns (`storage-cleanup.md`). It runs
    /// also when only the cap from the file (`dispatch.build_budget_gb`) holds the build, where
    /// the regular pass does not: the build output of ended runs counts against that cap.
    FreeSpace,
}

impl Remedy {
    /// Stable name for the log.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::FreeSpace => "free_space",
        }
    }
}

/// What Gitoodo can end by itself of a wait for `reason` that escalates ([`escalate_after`]),
/// or `None` when only a person can (#2533):
///
/// | Reason | Remedy |
/// | --- | --- |
/// | `disk_low`, `build_budget` | [`Remedy::FreeSpace`], on this machine only (a worker machine cleans its own disk, `hygiene.md` "On a satellite") |
/// | `login_expired`, `agent_missing` | none: a person signs in or installs the agent |
/// | `test_machine` | none: a person points the `host:` label at a worker machine or makes the machine one |
/// | `tool_missing` | none: a person installs the command |
/// | `offline` | none: a person switches the machine on or connects it |
/// | `machine_paused` | none: Gitoodo retries the start by itself already; a fault that stays is the person's |
/// | every other reason | never escalates by time ([`escalate_after`]); the label relief (#2520) is its own remedy |
#[must_use]
pub const fn remedy(reason: WaitReason) -> Option<Remedy> {
    match reason {
        WaitReason::DiskLow | WaitReason::BuildBudget => Some(Remedy::FreeSpace),
        WaitReason::LoginExpired
        | WaitReason::AgentMissing
        | WaitReason::TestMachine
        | WaitReason::ToolMissing
        | WaitReason::Offline
        | WaitReason::MachinePaused
        | WaitReason::UnknownHost
        | WaitReason::NoPlatform
        | WaitReason::OsMismatch
        | WaitReason::UpdatePending
        | WaitReason::UsageGate
        | WaitReason::LowMemory
        | WaitReason::AtCapacity
        | WaitReason::HostLimit
        | WaitReason::GlobalLimit
        | WaitReason::Sleeping
        | WaitReason::RepoShare => None,
    }
}

/// How long a wait whose remedy ran ([`Repair`]) is given to end before it escalates after all
/// (#2533): a clean-up pass on a full disk walks every worktree and the tool caches, and the next
/// placement needs a fresh disk reading and measurement.
pub const REMEDY_GRACE_SECS: i64 = 15 * 60;

/// What an issue waits for; part of the read model.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HostWait {
    /// Required operating system (`os:` label), if any.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub os: Option<String>,
    /// Required host name (`host:` label), if any.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub host: Option<String>,
    /// Unix seconds when the wait began.
    pub since: i64,
    /// Why no host takes it right now (#750); absent in files written before.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<WaitReason>,
    /// With [`WaitReason::HostLimit`]: the machine and the maximum the user set for it (#967).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub limit: Option<WaitLimit>,
    /// With [`WaitReason::LoginExpired`]: the machine whose agent login no longer works.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub login: Option<WaitLogin>,
    /// With [`WaitReason::UnknownHost`], [`WaitReason::LoginExpired`] and
    /// [`WaitReason::ToolMissing`]: the configured machines
    /// (names for people) the issue could run on instead, so the app offers them; for an expired
    /// login only those that answer and can work now, for a missing command those that would
    /// take it but for the command (`host::tool_hosts`), closest first.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub machines: Vec<String>,
    /// With [`WaitReason::ToolMissing`]: the commands the issue needs (its `tool:` labels) that
    /// no machine taking it has.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tools: Vec<String>,
    /// Of [`Self::tools`]: those that are installed but did not work for a worker that was told
    /// where they are (`machine_tools::Mark::confirmed`): a problem of their setup, not a
    /// missing install.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub unusable: Vec<String>,
    /// With [`WaitReason::Offline`], [`WaitReason::MachinePaused`], [`WaitReason::DiskLow`] and
    /// [`WaitReason::BuildBudget`]: the matching machines (names for people) whose own state is the reason, so the log, the
    /// notification and the app name the machine (#1643).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub held_by: Vec<String>,
    /// With [`WaitReason::Offline`]: why the first of [`Self::held_by`] was not reached (#2538),
    /// so the app names the step (wake it up, turn on its ssh server, ...) instead of the
    /// general "check the connection"; absent when it did not say.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cause: Option<crate::ssh_failure::Cause>,
    /// With [`WaitReason::RepoShare`]: the release due soon whose repository takes the slots
    /// beyond the equal share (#1850), so the app names it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub release: Option<WaitRelease>,
    /// With [`WaitReason::RepoShare`] and no [`Self::release`]: the repository (`owner/repo`) of a
    /// higher weight (`repos[].weight`) that takes the slot (#2363), so the app names it. Never one
    /// of low weight.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub favored: Option<String>,
    /// The wait has held past its reason's time ([`escalate_after`]) under this dispatcher's
    /// watch, or its labels came back or could not be removed (#2532): a lasting blockade only
    /// the user ends, listed in "Asked of me".
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub escalated: bool,
}

/// A release due soon that takes more than its repository's equal share of the slots (#1850).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WaitRelease {
    /// `owner/repo` of the release.
    pub repo: String,
    /// The release milestone's title, a version.
    pub title: String,
    /// Its due date as `YYYY-MM-DD`.
    pub due: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Entry {
    #[serde(flatten)]
    pub wait: HostWait,
    /// Written before #750: the one notification of this wait period has been sent. Read once
    /// and folded into `notified_reasons`.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub notified: bool,
    /// Reasons of this wait period that have been notified (each at most once).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub notified_reasons: Vec<WaitReason>,
    /// Unix seconds since the current reason holds; absent = since the wait began.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason_since: Option<i64>,
}

/// One issue that waits now, as the dispatcher sees it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Waiting {
    /// `<account>/<owner/repo>#<number>`.
    pub key: String,
    pub os: Option<String>,
    pub host: Option<String>,
    pub reason: WaitReason,
    /// The machine whose own maximum holds the issue back ([`WaitReason::HostLimit`], #967).
    pub limit: Option<WaitLimit>,
    /// The machine whose agent login expired ([`WaitReason::LoginExpired`]).
    pub login: Option<WaitLogin>,
    /// The machines the issue could run on instead ([`HostWait::machines`]).
    pub machines: Vec<String>,
    /// The commands it needs ([`HostWait::tools`]).
    pub tools: Vec<String>,
    /// Of them, those that are there but do not work ([`HostWait::unusable`]).
    pub unusable: Vec<String>,
    /// The machines whose own state is the reason ([`HostWait::held_by`]).
    pub held_by: Vec<String>,
    /// Why the first of them was not reached ([`HostWait::cause`]).
    pub cause: Option<crate::ssh_failure::Cause>,
}

/// Waiting issues by key `<account>/<owner/repo>#<number>`.
pub type Waits = BTreeMap<String, Entry>;

#[must_use]
pub fn path_in(state_dir: &Path) -> PathBuf {
    state_dir.join(FILE_NAME)
}

/// Reads the file; a missing or broken one means nothing waits.
#[must_use]
pub fn load(state_dir: &Path) -> Waits {
    std::fs::read_to_string(path_in(state_dir))
        .ok()
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or_default()
}

/// Writes the file atomically (temp file, rename).
///
/// # Errors
/// The file cannot be written.
pub fn save(state_dir: &Path, waits: &Waits) -> std::io::Result<()> {
    std::fs::create_dir_all(state_dir)?;
    let path = path_in(state_dir);
    let tmp = path.with_extension("json.tmp");
    std::fs::write(
        &tmp,
        serde_json::to_vec_pretty(waits).map_err(std::io::Error::other)?,
    )?;
    std::fs::rename(&tmp, &path)
}

/// Folds the issues that wait now into the recorded ones at `now`. Issues no longer waiting are
/// dropped; a changed reason keeps the wait period but restarts the reason's clock. The returned
/// keys need the user and their current reason has held longer than `threshold_secs` for the
/// first time in this wait period; that reason is marked as notified.
#[must_use]
pub fn advance(
    previous: &Waits,
    current: &[Waiting],
    now: i64,
    threshold_secs: i64,
) -> (Waits, Vec<String>) {
    let mut next = Waits::new();
    let mut due = Vec::new();
    for w in current {
        let mut entry = match previous.get(&w.key) {
            Some(old) if old.wait.os == w.os && old.wait.host == w.host => old.clone(),
            _ => Entry {
                wait: HostWait {
                    os: w.os.clone(),
                    host: w.host.clone(),
                    since: now,
                    reason: Some(w.reason),
                    limit: None,
                    login: None,
                    machines: Vec::new(),
                    tools: Vec::new(),
                    unusable: Vec::new(),
                    held_by: Vec::new(),
                    cause: None,
                    release: None,
                    favored: None,
                    escalated: false,
                },
                notified: false,
                notified_reasons: Vec::new(),
                reason_since: None,
            },
        };
        if std::mem::take(&mut entry.notified) && entry.notified_reasons.is_empty() {
            // The old file's one notification was about this wait; do not repeat it.
            entry.notified_reasons.push(w.reason);
        }
        if entry.wait.reason != Some(w.reason) {
            entry.wait.reason = Some(w.reason);
            entry.reason_since = Some(now);
        }
        entry.wait.limit.clone_from(&w.limit);
        entry.wait.login.clone_from(&w.login);
        entry.wait.machines.clone_from(&w.machines);
        entry.wait.tools.clone_from(&w.tools);
        entry.wait.unusable.clone_from(&w.unusable);
        entry.wait.held_by.clone_from(&w.held_by);
        entry.wait.cause = w.cause;
        let held = now - entry.reason_since.unwrap_or(entry.wait.since);
        if w.reason.needs_user()
            && !entry.notified_reasons.contains(&w.reason)
            && held >= threshold_secs
        {
            entry.notified_reasons.push(w.reason);
            due.push(w.key.clone());
        }
        next.insert(w.key.clone(), entry);
    }
    (next, due)
}

/// Holds back the notifications of [`advance`] for `reason` (`due` loses those keys) and keeps
/// them owed (the reason leaves the entry's `notified_reasons`), so a later round sends them:
/// builds that wait for room are announced only after the clean-up for them ran (#1804).
pub fn hold_back(next: &mut Waits, due: &mut Vec<String>, reason: WaitReason) {
    due.retain(|key| {
        let Some(entry) = next.get_mut(key) else {
            return true;
        };
        if entry.wait.reason != Some(reason) {
            return true;
        }
        entry.notified_reasons.retain(|r| *r != reason);
        false
    });
}

/// Waits of one repository that became a lasting blockade for one reason (#2532).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Escalation {
    /// `<account>/<owner/repo>`.
    pub repo: String,
    pub reason: WaitReason,
    /// The escalated issue keys, as in [`Waits`].
    pub keys: Vec<String>,
}

/// A remedy due for a lasting blockade (#2533): `reason` on the machine `machine` (as in
/// [`HostWait::held_by`]) holds the issues `keys` past its time, and Gitoodo runs `remedy` once
/// for that cause before it tells the user.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Repair {
    pub reason: WaitReason,
    pub machine: String,
    pub remedy: Remedy,
    /// The issue keys it holds, as in [`Waits`].
    pub keys: Vec<String>,
}

/// What one dispatcher run has seen of the waits (#2532): since when it watches each with its
/// reason, which reasons of which repository it already told the user, and when it ran the
/// remedy of each cause (#2533). Held in memory only, so a restart starts all of it afresh.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Watch {
    seen: BTreeMap<String, (WaitReason, i64)>,
    told: BTreeSet<(String, WaitReason)>,
    remedied: BTreeMap<(WaitReason, String), i64>,
}

impl Watch {
    /// [`Self::escalate_with`] without remedies: every lasting wait escalates.
    pub fn escalate(
        &mut self,
        waits: &mut Waits,
        now: i64,
        unrelieved: &BTreeSet<String>,
    ) -> Vec<Escalation> {
        self.escalate_with(waits, now, unrelieved, None).0
    }

    /// Marks the waits of `waits` that are a lasting blockade at `now` ([`HostWait::escalated`])
    /// and clears the mark of the others. `unrelieved` are the issue keys whose labels Gitoodo
    /// removes (`label_relief`) where that did not take hold: put back, or the removal failed.
    ///
    /// A lasting wait held by `local` (this machine, as [`HostWait::held_by`] names it) for a
    /// reason with a [`remedy`] first gets that remedy, once per reason and machine while the
    /// cause lasts: it is returned as a [`Repair`] and escalates only once [`REMEDY_GRACE_SECS`]
    /// passed since. A cause that no wait has any more
    /// is forgotten, so a later one is remedied again.
    ///
    /// Returns the repositories and reasons escalated for the first time in this run, for one
    /// notification each, and the remedies due now.
    pub fn escalate_with(
        &mut self,
        waits: &mut Waits,
        now: i64,
        unrelieved: &BTreeSet<String>,
        local: Option<&str>,
    ) -> (Vec<Escalation>, Vec<Repair>) {
        self.seen.retain(|key, _| waits.contains_key(key));
        let mut groups: BTreeMap<(String, WaitReason), Vec<String>> = BTreeMap::new();
        let mut due: BTreeMap<(WaitReason, String), Vec<String>> = BTreeMap::new();
        let mut causes = BTreeSet::new();
        for (key, entry) in waits.iter_mut() {
            let Some(reason) = entry.wait.reason else {
                entry.wait.escalated = false;
                continue;
            };
            let seen = self.seen.entry(key.clone()).or_insert((reason, now));
            if seen.0 != reason {
                *seen = (reason, now);
            }
            let watched = now - seen.1 >= ESCALATE_SETTLE_SECS;
            let held = now - entry.reason_since.unwrap_or(entry.wait.since);
            let lasting = match escalate_after(reason) {
                Some(after) => held >= after,
                None => {
                    crate::orchestration::label_relief::relievable(reason)
                        && unrelieved.contains(key)
                }
            };
            let cause = local
                .filter(|_| remedy(reason).is_some())
                .filter(|local| entry.wait.held_by.iter().any(|h| h == local))
                .map(|local| (reason, local.to_owned()));
            if let Some(cause) = &cause {
                causes.insert(cause.clone());
            }
            let mut escalated = watched && lasting;
            if escalated && let Some(cause) = cause {
                match self.remedied.get(&cause) {
                    None => {
                        due.entry(cause).or_default().push(key.clone());
                        escalated = false;
                    }
                    Some(at) if now - at < REMEDY_GRACE_SECS => escalated = false,
                    Some(_) => {}
                }
            }
            entry.wait.escalated = escalated;
            if escalated && let Some((repo, _)) = key.rsplit_once('#') {
                groups
                    .entry((repo.to_owned(), reason))
                    .or_default()
                    .push(key.clone());
            }
        }
        self.remedied.retain(|cause, _| causes.contains(cause));
        let repairs = due
            .into_iter()
            .filter_map(|((reason, machine), keys)| {
                let remedy = remedy(reason)?;
                self.remedied.insert((reason, machine.clone()), now);
                Some(Repair {
                    reason,
                    machine,
                    remedy,
                    keys,
                })
            })
            .collect();
        let told = groups
            .into_iter()
            .filter(|(group, _)| self.told.insert(group.clone()))
            .map(|((repo, reason), keys)| Escalation { repo, reason, keys })
            .collect();
        (told, repairs)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn waiting(key: &str, os: &str) -> Waiting {
        because(key, os, WaitReason::OsMismatch)
    }

    fn because(key: &str, os: &str, reason: WaitReason) -> Waiting {
        Waiting {
            key: key.to_owned(),
            os: Some(os.to_owned()),
            host: None,
            reason,
            limit: None,
            login: None,
            machines: Vec::new(),
            tools: Vec::new(),
            unusable: Vec::new(),
            held_by: Vec::new(),
            cause: None,
        }
    }

    /// #2538: the wait keeps why its machine was not reached, follows a new cause and drops a
    /// cleared one, and the saved file reads it back.
    #[test]
    fn an_offline_wait_carries_why_its_machine_was_not_reached() {
        use crate::ssh_failure::Cause;
        let asleep = Waiting {
            held_by: vec!["ubu".to_owned()],
            cause: Some(Cause::NoAnswer),
            ..because("a/o/r#1", "linux", WaitReason::Offline)
        };
        let (waits, _) = advance(&Waits::new(), std::slice::from_ref(&asleep), 100, 600);
        assert_eq!(waits["a/o/r#1"].wait.cause, Some(Cause::NoAnswer));
        let refused = Waiting {
            cause: Some(Cause::LoginRefused),
            ..asleep.clone()
        };
        let (waits, _) = advance(&waits, &[refused], 200, 600);
        assert_eq!(waits["a/o/r#1"].wait.cause, Some(Cause::LoginRefused));
        let dir = tempfile::tempdir().unwrap();
        save(dir.path(), &waits).unwrap();
        assert_eq!(
            load(dir.path())["a/o/r#1"].wait.cause,
            Some(Cause::LoginRefused)
        );
        let unsaid = Waiting {
            cause: None,
            ..asleep
        };
        let (waits, _) = advance(&waits, &[unsaid], 300, 600);
        assert_eq!(waits["a/o/r#1"].wait.cause, None);
    }

    #[test]
    fn notifies_once_per_wait_period_and_again_after_a_break() {
        let dir = tempfile::tempdir().unwrap();
        let now = 1_000;
        let w = [waiting("a/o/r#1", "windows")];
        let (waits, due) = advance(&Waits::new(), &w, now, 600);
        assert!(due.is_empty(), "no notification at the start");
        save(dir.path(), &waits).unwrap();
        let waits = load(dir.path());
        assert_eq!(waits["a/o/r#1"].wait.since, now);

        let (waits, due) = advance(&waits, &w, now + 599, 600);
        assert!(due.is_empty());
        let (waits, due) = advance(&waits, &w, now + 600, 600);
        assert_eq!(due, ["a/o/r#1"]);
        let (waits, due) = advance(&waits, &w, now + 5_000, 600);
        assert!(due.is_empty(), "one notification per period, not per tick");

        let (waits, _) = advance(&waits, &[], now + 5_001, 600);
        assert!(waits.is_empty(), "a host took it: the wait ends");
        let (waits, _) = advance(&waits, &w, now + 6_000, 600);
        let (_, due) = advance(&waits, &w, now + 6_600, 600);
        assert_eq!(due, ["a/o/r#1"], "a new period notifies again");
    }

    #[test]
    fn a_build_that_waits_is_announced_once_its_clean_up_ran() {
        let w = [
            because("a/o/r#1", "macos", WaitReason::BuildBudget),
            waiting("a/o/r#2", "windows"),
        ];
        let (waits, _) = advance(&Waits::new(), &w, 0, 600);
        // Due, but the clean-up for the build did not run yet: only the other wait is sent,
        let (mut waits, mut due) = advance(&waits, &w, 600, 600);
        hold_back(&mut waits, &mut due, WaitReason::BuildBudget);
        assert_eq!(due, ["a/o/r#2"]);
        // and the held one stays owed until the pass ran.
        let (mut waits, mut due) = advance(&waits, &w, 700, 600);
        hold_back(&mut waits, &mut due, WaitReason::BuildBudget);
        assert!(due.is_empty());
        let (waits, due) = advance(&waits, &w, 800, 600);
        assert_eq!(due, ["a/o/r#1"]);
        let (_, due) = advance(&waits, &w, 900, 600);
        assert!(due.is_empty(), "once");
    }

    #[test]
    fn a_changed_constraint_starts_a_new_wait() {
        let (waits, _) = advance(&Waits::new(), &[waiting("k", "windows")], 0, 600);
        let (waits, due) = advance(&waits, &[waiting("k", "linux")], 700, 600);
        assert!(due.is_empty());
        assert_eq!(waits["k"].wait.since, 700);
    }

    #[test]
    fn one_notification_per_reason_and_only_for_reasons_the_user_must_end() {
        let k = "a/o/r#2";
        let (waits, due) = advance(
            &Waits::new(),
            &[because(k, "linux", WaitReason::AtCapacity)],
            0,
            600,
        );
        assert!(due.is_empty());
        let (waits, due) = advance(
            &waits,
            &[because(k, "linux", WaitReason::AtCapacity)],
            5_000,
            600,
        );
        assert!(due.is_empty(), "a full host ends the wait by itself");
        assert_eq!(waits[k].wait.reason, Some(WaitReason::AtCapacity));

        let (waits, due) = advance(
            &waits,
            &[because(k, "linux", WaitReason::Offline)],
            5_100,
            600,
        );
        assert!(due.is_empty(), "the new reason's clock starts now");
        assert_eq!(waits[k].wait.since, 0, "same wait period");
        let (waits, due) = advance(
            &waits,
            &[because(k, "linux", WaitReason::Offline)],
            5_700,
            600,
        );
        assert_eq!(due, [k]);
        let (waits, _) = advance(
            &waits,
            &[because(k, "linux", WaitReason::AgentMissing)],
            5_800,
            600,
        );
        let (waits, due) = advance(
            &waits,
            &[because(k, "linux", WaitReason::AgentMissing)],
            6_400,
            600,
        );
        assert_eq!(due, [k], "another reason notifies once too");
        let (waits, _) = advance(
            &waits,
            &[because(k, "linux", WaitReason::Offline)],
            6_500,
            600,
        );
        let (_, due) = advance(
            &waits,
            &[because(k, "linux", WaitReason::Offline)],
            9_000,
            600,
        );
        assert!(due.is_empty(), "a reason already told is not told again");
    }

    #[test]
    fn an_old_file_loads_and_its_notification_is_not_repeated() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            path_in(dir.path()),
            r#"{"a/o/r#1":{"host":"mac","since":10,"notified":true}}"#,
        )
        .unwrap();
        let old = load(dir.path());
        assert!(old["a/o/r#1"].notified);
        assert_eq!(old["a/o/r#1"].wait.reason, None);
        let now = [Waiting {
            key: "a/o/r#1".into(),
            os: None,
            host: Some("mac".into()),
            reason: WaitReason::UnknownHost,
            limit: None,
            login: None,
            machines: Vec::new(),
            tools: Vec::new(),
            unusable: Vec::new(),
            held_by: Vec::new(),
            cause: None,
        }];
        let (waits, due) = advance(&old, &now, 5_000, 600);
        assert!(due.is_empty());
        let entry = &waits["a/o/r#1"];
        assert_eq!(entry.wait.since, 10);
        assert_eq!(entry.notified_reasons, [WaitReason::UnknownHost]);
        let text = serde_json::to_string(&waits).unwrap();
        assert!(text.contains(r#""reason":"unknown_host""#), "{text}");
        assert!(!text.contains(r#""notified":"#), "{text}");
    }

    #[test]
    fn a_host_limit_wait_names_the_machine_and_follows_its_maximum() {
        let limited = |max: u32| Waiting {
            key: "a/o/r#2".into(),
            os: None,
            host: Some("studio".into()),
            reason: WaitReason::HostLimit,
            limit: Some(WaitLimit {
                host: "studio".into(),
                max,
            }),
            login: None,
            machines: Vec::new(),
            tools: Vec::new(),
            unusable: Vec::new(),
            held_by: Vec::new(),
            cause: None,
        };
        let (waits, due) = advance(&Waits::new(), &[limited(2)], 100, 600);
        assert!(due.is_empty());
        let text = serde_json::to_string(&waits).unwrap();
        assert!(
            text.contains(r#""reason":"host_limit","limit":{"host":"studio","max":2}"#),
            "{text}"
        );
        // The user raises the maximum while the issue still waits: the file follows.
        let (waits, due) = advance(&waits, &[limited(3)], 100_000, 600);
        assert!(
            due.is_empty(),
            "a full machine ends by itself, nobody is told"
        );
        assert_eq!(waits["a/o/r#2"].wait.limit.as_ref().map(|l| l.max), Some(3));
        assert_eq!(waits["a/o/r#2"].wait.since, 100);
    }

    fn waits_at(current: &[Waiting], since: i64) -> Waits {
        advance(&Waits::new(), current, since, NOTIFY_AFTER_SECS).0
    }

    #[test]
    fn a_wait_escalates_once_its_reason_held_past_its_time() {
        let current = [because("a/o/r#1", "macos", WaitReason::ToolMissing)];
        let mut watch = Watch::default();
        let mut waits = waits_at(&current, 0);
        assert!(watch.escalate(&mut waits, 0, &BTreeSet::new()).is_empty());
        let mut waits = advance(&waits, &current, ESCALATE_SETUP_SECS - 1, 600).0;
        assert!(
            watch
                .escalate(&mut waits, ESCALATE_SETUP_SECS - 1, &BTreeSet::new())
                .is_empty()
        );
        assert!(!waits["a/o/r#1"].wait.escalated, "short of its time");
        let mut waits = advance(&waits, &current, ESCALATE_SETUP_SECS, 600).0;
        let told = watch.escalate(&mut waits, ESCALATE_SETUP_SECS, &BTreeSet::new());
        assert!(waits["a/o/r#1"].wait.escalated);
        assert_eq!(
            told,
            [Escalation {
                repo: "a/o/r".into(),
                reason: WaitReason::ToolMissing,
                keys: vec!["a/o/r#1".into()],
            }]
        );
        let text = serde_json::to_string(&waits).unwrap();
        assert!(text.contains(r#""escalated":true"#), "{text}");
        // Still escalated a round later, but told once per run, also for a second issue.
        let more = [
            because("a/o/r#1", "macos", WaitReason::ToolMissing),
            because("a/o/r#2", "macos", WaitReason::ToolMissing),
        ];
        let mut waits = advance(&waits, &more, 10 * ESCALATE_SETUP_SECS, 600).0;
        assert!(
            watch
                .escalate(&mut waits, 10 * ESCALATE_SETUP_SECS, &BTreeSet::new())
                .is_empty()
        );
        assert!(waits["a/o/r#1"].wait.escalated);
        assert!(!waits["a/o/r#2"].wait.escalated, "its own time starts now");
        let at = 10 * ESCALATE_SETUP_SECS + ESCALATE_SETUP_SECS;
        let mut waits = advance(&waits, &more, at, 600).0;
        assert!(watch.escalate(&mut waits, at, &BTreeSet::new()).is_empty());
        assert!(waits["a/o/r#2"].wait.escalated);
    }

    #[test]
    fn each_reason_has_its_own_time_and_calm_reasons_never_escalate() {
        assert_eq!(escalate_after(WaitReason::LoginExpired), Some(30 * 60));
        assert_eq!(escalate_after(WaitReason::ToolMissing), Some(30 * 60));
        assert_eq!(escalate_after(WaitReason::DiskLow), Some(2 * 60 * 60));
        assert_eq!(escalate_after(WaitReason::Offline), Some(2 * 60 * 60));
        assert_eq!(escalate_after(WaitReason::MachinePaused), Some(2 * 60 * 60));
        assert_eq!(escalate_after(WaitReason::BuildBudget), Some(6 * 60 * 60));
        let calm = [because("a/o/r#1", "macos", WaitReason::AtCapacity)];
        let mut watch = Watch::default();
        let mut waits = waits_at(&calm, 0);
        watch.escalate(&mut waits, 0, &BTreeSet::new());
        let late = 100 * ESCALATE_BUILD_SECS;
        let mut waits = advance(&waits, &calm, late, 600).0;
        assert!(
            watch
                .escalate(&mut waits, late, &BTreeSet::new())
                .is_empty()
        );
        assert!(!waits["a/o/r#1"].wait.escalated);
        // A machine that is away escalates after two hours, a build only after six.
        let away = [
            because("a/o/r#1", "macos", WaitReason::Offline),
            because("a/o/r#2", "macos", WaitReason::BuildBudget),
        ];
        let mut watch = Watch::default();
        let mut waits = waits_at(&away, 0);
        watch.escalate(&mut waits, 0, &BTreeSet::new());
        let mut waits = advance(&waits, &away, ESCALATE_MACHINE_SECS, 600).0;
        let told = watch.escalate(&mut waits, ESCALATE_MACHINE_SECS, &BTreeSet::new());
        assert_eq!(told.len(), 1);
        assert_eq!(told[0].reason, WaitReason::Offline);
        assert!(!waits["a/o/r#2"].wait.escalated);
    }

    #[test]
    fn a_restart_watches_an_old_wait_afresh_before_it_escalates() {
        let current = [because("a/o/r#1", "linux", WaitReason::DiskLow)];
        // Recorded long ago by an earlier run.
        let old = waits_at(&current, 0);
        let now = 10 * ESCALATE_MACHINE_SECS;
        let mut watch = Watch::default();
        let mut waits = advance(&old, &current, now, 600).0;
        assert!(watch.escalate(&mut waits, now, &BTreeSet::new()).is_empty());
        assert!(!waits["a/o/r#1"].wait.escalated, "not watched long enough");
        let later = now + ESCALATE_SETTLE_SECS;
        let mut waits = advance(&waits, &current, later, 600).0;
        assert_eq!(watch.escalate(&mut waits, later, &BTreeSet::new()).len(), 1);
        assert!(waits["a/o/r#1"].wait.escalated);
        // Another restart: the escalation from the file does not stand on its own.
        let mut restarted = Watch::default();
        let again = later + 60;
        let mut waits = advance(&waits, &current, again, 600).0;
        assert!(
            restarted
                .escalate(&mut waits, again, &BTreeSet::new())
                .is_empty()
        );
        assert!(!waits["a/o/r#1"].wait.escalated);
        // A changed reason is watched afresh too.
        let changed = [because("a/o/r#1", "linux", WaitReason::Offline)];
        let at = again + ESCALATE_SETTLE_SECS;
        let mut waits = advance(&waits, &changed, at, 600).0;
        restarted.escalate(&mut waits, at, &BTreeSet::new());
        assert!(!waits["a/o/r#1"].wait.escalated);
    }

    #[test]
    fn a_relieved_wait_escalates_only_when_the_relief_did_not_take_hold() {
        let current = [because("a/o/r#1", "linux", WaitReason::NoPlatform)];
        let mut watch = Watch::default();
        let mut waits = waits_at(&current, 0);
        watch.escalate(&mut waits, 0, &BTreeSet::new());
        let late = 100 * ESCALATE_BUILD_SECS;
        let mut waits = advance(&waits, &current, late, 600).0;
        assert!(
            watch
                .escalate(&mut waits, late, &BTreeSet::new())
                .is_empty()
        );
        assert!(
            !waits["a/o/r#1"].wait.escalated,
            "Gitoodo removes the labels"
        );
        let stuck = BTreeSet::from(["a/o/r#1".to_owned()]);
        let told = watch.escalate(&mut waits, late, &stuck);
        assert_eq!(told.len(), 1);
        assert!(waits["a/o/r#1"].wait.escalated);
    }

    fn held(key: &str, reason: WaitReason, machine: &str) -> Waiting {
        Waiting {
            held_by: vec![machine.to_owned()],
            ..because(key, "macos", reason)
        }
    }

    #[test]
    fn only_a_full_disk_or_build_budget_has_a_remedy_of_its_own() {
        for reason in WaitReason::ALL {
            let expected = matches!(reason, WaitReason::DiskLow | WaitReason::BuildBudget)
                .then_some(Remedy::FreeSpace);
            assert_eq!(remedy(reason), expected, "{reason:?}");
            // A remedy only ever runs for a wait that escalates by time.
            if remedy(reason).is_some() {
                assert!(escalate_after(reason).is_some(), "{reason:?}");
            }
        }
        // What only a person can end stays with the escalation.
        for reason in [
            WaitReason::LoginExpired,
            WaitReason::ToolMissing,
            WaitReason::AgentMissing,
            WaitReason::Offline,
        ] {
            assert_eq!(remedy(reason), None, "{reason:?}");
        }
        assert_eq!(Remedy::FreeSpace.as_str(), "free_space");
    }

    #[test]
    fn a_lasting_full_disk_here_is_remedied_once_before_it_escalates() {
        let current = [
            held("a/o/r#1", WaitReason::DiskLow, "mac"),
            held("a/o/r#2", WaitReason::DiskLow, "mac"),
        ];
        let none = BTreeSet::new();
        let mut watch = Watch::default();
        let mut waits = waits_at(&current, 0);
        let (told, repairs) = watch.escalate_with(&mut waits, 0, &none, Some("mac"));
        assert!(told.is_empty() && repairs.is_empty(), "short of its time");
        // Past its time: one remedy for the cause, nothing escalated or told yet.
        let at = ESCALATE_MACHINE_SECS;
        let mut waits = advance(&waits, &current, at, 600).0;
        let (told, repairs) = watch.escalate_with(&mut waits, at, &none, Some("mac"));
        assert!(told.is_empty());
        assert_eq!(
            repairs,
            [Repair {
                reason: WaitReason::DiskLow,
                machine: "mac".into(),
                remedy: Remedy::FreeSpace,
                keys: vec!["a/o/r#1".into(), "a/o/r#2".into()],
            }]
        );
        assert!(!waits["a/o/r#1"].wait.escalated && !waits["a/o/r#2"].wait.escalated);
        // Within its grace: neither a second remedy nor an escalation.
        let at = at + REMEDY_GRACE_SECS - 1;
        let mut waits = advance(&waits, &current, at, 600).0;
        let (told, repairs) = watch.escalate_with(&mut waits, at, &none, Some("mac"));
        assert!(told.is_empty() && repairs.is_empty());
        assert!(!waits["a/o/r#1"].wait.escalated);
        // It did not end the wait: the escalation comes, told once, and no remedy again.
        let at = at + 1;
        let mut waits = advance(&waits, &current, at, 600).0;
        let (told, repairs) = watch.escalate_with(&mut waits, at, &none, Some("mac"));
        assert!(repairs.is_empty());
        assert_eq!(told.len(), 1);
        assert_eq!(told[0].reason, WaitReason::DiskLow);
        assert!(waits["a/o/r#1"].wait.escalated && waits["a/o/r#2"].wait.escalated);
        let at = at + 10 * ESCALATE_MACHINE_SECS;
        let mut waits = advance(&waits, &current, at, 600).0;
        let (told, repairs) = watch.escalate_with(&mut waits, at, &none, Some("mac"));
        assert!(told.is_empty() && repairs.is_empty(), "once per cause");
        assert!(
            waits["a/o/r#1"].wait.escalated,
            "the escalation stays visible"
        );
        // The wait ends; a disk that fills up again later is a new cause, remedied again.
        let mut waits = advance(&waits, &[], at + 1, 600).0;
        watch.escalate_with(&mut waits, at + 1, &none, Some("mac"));
        let again = [held("a/o/r#3", WaitReason::DiskLow, "mac")];
        let start = at + 2;
        let mut waits = advance(&waits, &again, start, 600).0;
        watch.escalate_with(&mut waits, start, &none, Some("mac"));
        let late = start + ESCALATE_MACHINE_SECS;
        let mut waits = advance(&waits, &again, late, 600).0;
        let (told, repairs) = watch.escalate_with(&mut waits, late, &none, Some("mac"));
        assert!(told.is_empty());
        assert_eq!(repairs.len(), 1);
        assert_eq!(repairs[0].keys, ["a/o/r#3"]);
    }

    #[test]
    fn another_machine_or_a_cause_only_a_person_ends_escalates_without_a_remedy() {
        let current = [
            // A worker machine cleans its own disk; this dispatcher cannot.
            held("a/o/r#1", WaitReason::DiskLow, "mini"),
            held("a/o/r#2", WaitReason::Offline, "mac"),
        ];
        let none = BTreeSet::new();
        let mut watch = Watch::default();
        let mut waits = waits_at(&current, 0);
        watch.escalate_with(&mut waits, 0, &none, Some("mac"));
        let at = ESCALATE_MACHINE_SECS;
        let mut waits = advance(&waits, &current, at, 600).0;
        let (told, repairs) = watch.escalate_with(&mut waits, at, &none, Some("mac"));
        assert!(repairs.is_empty());
        assert_eq!(told.len(), 2);
        assert!(waits["a/o/r#1"].wait.escalated && waits["a/o/r#2"].wait.escalated);
    }
}
