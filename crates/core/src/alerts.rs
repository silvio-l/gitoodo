//! Events the maintainer should hear about without looking (#568): a question waits for a
//! human, a worker is stuck after every retry, a merge needs a person. The dispatcher appends
//! them as JSON lines to `<state dir>/activity/alerts.jsonl`; the app polls [`read_after`] and
//! shows each one through its desktop notification. Texts are redacted like the forge-write log;
//! the file is bounded.
//!
//! The rule (`docs/counters.md`, "Which events notify"): an alert only when the person has to do
//! something. What Gitoodo heals by itself (failed checks the worker fixes, a busy or failing
//! forge, a branch to update, a conflict before the retries ran out) writes no alert; the app
//! shows it in its status and activity only.

use crate::logging::redact::clean_field;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

const MAX_BYTES: u64 = 64 * 1024;
const FILE_NAME: &str = "alerts.jsonl";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AlertKind {
    /// An issue carries a question for a human (`needs-human`).
    Question,
    /// An issue is stuck after every retry and the resolver (`stalled`): it needs a person.
    Stalled,
    /// A merge needs a person: the forge refused the access, or a setting of the repository
    /// refuses it ([`emit_merge_failed`], [`emit_merge_blocked`]).
    MergeFailed,
    /// An issue has waited too long for a host that matches its `os:`/`host:` labels (#565).
    HostWait,
    /// `orchestration.json` cannot be used (release-gate review M9): the dispatcher keeps the
    /// last valid configuration for running work and starts nothing new until it is fixed.
    ConfigInvalid,
    /// A machine could not start a worker (#982): it takes no new start until a retry succeeds;
    /// the issue went back into the queue.
    MachineFault,
    /// The source of a checkout file of the repository (`crate::checkout_files`) is missing on
    /// the main machine: workers start without it until the path is fixed.
    CheckoutMissing,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Alert {
    /// Strictly increasing per file (unix milliseconds, bumped on a tie); poll with it.
    pub id: u64,
    pub kind: AlertKind,
    /// Account the repository belongs to, so a click on the notification opens the item in the
    /// right place (#939); absent for [`AlertKind::ConfigInvalid`] and in older files.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub account: Option<String>,
    pub repo: String,
    pub item: Option<u64>,
    pub message: String,
    /// What a [`AlertKind::HostWait`] waits for, so the app words it in the UI language (#735);
    /// absent for the other kinds and in older files.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target: Option<HostTarget>,
    /// Why a [`AlertKind::MergeFailed`] merge call failed, so the app words it in the UI language;
    /// absent for the other kinds and in older files.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cause: Option<MergeCause>,
    /// File and position of a [`AlertKind::ConfigInvalid`], so the app words it in the UI
    /// language; absent for the other kinds and in older files.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub config: Option<crate::orchestration::config::ConfigProblem>,
    /// Which machine a [`AlertKind::MachineFault`] paused and why, so the app words it in the UI
    /// language; absent for the other kinds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub machine: Option<MachineTarget>,
    /// The diagnosed cause of a merge the branch protection refused (#942), so the app names it
    /// and what to do; absent for the other kinds and in older files.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub block: Option<crate::merge_block::Block>,
    /// The checkout files of a [`AlertKind::CheckoutMissing`] (as configured, `~/…`; paths
    /// only); empty for the other kinds.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub files: Vec<String>,
}

/// The machine of a [`AlertKind::MachineFault`] (#982).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MachineTarget {
    /// The machine's name as people know it (this machine's name, or the satellite's).
    pub host: String,
    /// This machine, not a satellite.
    pub local: bool,
    pub kind: crate::orchestration::dispatch::fault::FaultKind,
    /// A worker machine Gitoodo could not update by itself (#1181): what failed
    /// (`satellite_update::Notice::reason`, e.g. `download_failed`, `no_build`); absent for the
    /// other faults and in older files.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub update: Option<String>,
}

/// Category of a failed merge call, for the user: never the forge's raw answer or a token.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MergeCause {
    /// 401/403: the token was rejected or lacks the right to merge.
    Auth,
    /// The branch protection (required checks or reviews, merge rights) refused the merge.
    Protection,
    /// The branch conflicts with its base or is behind it.
    Conflict,
    /// The forge does not accept the merge in this state (406, GitLab).
    NotAcceptable,
    /// The forge or the network failed (5xx, rate limit, unreachable).
    Server,
    /// Anything else.
    Other,
}

impl MergeCause {
    /// English wording for the alert file and the log.
    #[must_use]
    pub const fn describe(self) -> &'static str {
        match self {
            Self::Auth => "the merge failed: the forge refused the access (401/403)",
            Self::Protection => "the merge failed: the branch protection refused it",
            Self::Conflict => "the merge failed: the branch conflicts with its base or is behind",
            Self::NotAcceptable => "the merge failed: the forge does not accept it yet (406)",
            Self::Server => "the merge failed: the forge or the network is not available",
            Self::Other => "the merge failed",
        }
    }

    /// Whether only a person can end it, so it is worth a notification: a refused access.
    /// Everything else is retried with back-off, and once the attempts run out the issue stalls,
    /// which notifies by itself.
    #[must_use]
    pub const fn needs_person(self) -> bool {
        matches!(self, Self::Auth)
    }
}

/// The host a waiting issue needs (`host:` and `os:` label values), whether such a host is set
/// up on this machine at all (`false`: none is) and why it does not take the issue (#750).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HostTarget {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub host: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub os: Option<String>,
    pub known: bool,
    /// Absent in alerts written before #750; `known` then decides the wording.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<crate::host_wait::WaitReason>,
    /// The machines whose own state is the reason (`HostWait::held_by`, #1643), so the
    /// notification names the machine instead of the label; absent in alerts written before.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub machines: Vec<String>,
    /// The wait has become a lasting blockade (`host_wait::Watch::escalate`, #2532): told once
    /// per reason and repository in a dispatcher run, and the app points to "Asked of me".
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub escalated: bool,
    /// With an offline machine: why it was not reached (`HostWait::cause`, #2538), so the
    /// notification names the step; absent when it did not say.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cause: Option<crate::ssh_failure::Cause>,
    /// With a missing command (`WaitReason::ToolMissing`): the commands the issue waits for, so
    /// the notification names them and points to checkout files; absent otherwise.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tools: Vec<String>,
}

#[must_use]
pub fn path_in(state_dir: &Path) -> PathBuf {
    state_dir.join("activity").join(FILE_NAME)
}

fn now_ms() -> u64 {
    u64::try_from(time::OffsetDateTime::now_utc().unix_timestamp_nanos() / 1_000_000)
        .unwrap_or_default()
}

/// Where an alert happened: the account, the repository (`owner/name`) and the issue.
#[derive(Debug, Clone, Copy)]
pub struct Place<'a> {
    pub account: &'a str,
    pub repo: &'a str,
    pub item: u64,
}

/// Appends one alert; a failure is reported on stderr only.
pub fn emit(state_dir: &Path, kind: AlertKind, place: Place<'_>, message: &str) {
    write(state_dir, kind, place, message, None, None);
}

/// Queues the notification that a merge failed, with its cause category; only a cause a person
/// must end ([`MergeCause::needs_person`]) is queued.
pub fn emit_merge_failed(state_dir: &Path, place: Place<'_>, cause: MergeCause) {
    if !cause.needs_person() {
        return;
    }
    write(
        state_dir,
        AlertKind::MergeFailed,
        place,
        cause.describe(),
        None,
        Some(cause),
    );
}

/// Queues the notification that the branch protection refused a merge, with its diagnosed cause
/// (#942). The dispatcher calls it once per pull request and cause
/// ([`crate::merge_block::record`]). A cause Gitoodo ends by itself
/// ([`crate::merge_block::BlockCause::notifies`]) keeps its card but is not queued.
pub fn emit_merge_blocked(state_dir: &Path, place: Place<'_>, block: crate::merge_block::Block) {
    if !block.cause.notifies() {
        return;
    }
    append(
        state_dir,
        Alert {
            id: 0,
            kind: AlertKind::MergeFailed,
            account: Some(place.account.to_owned()),
            repo: place.repo.to_owned(),
            item: Some(place.item),
            message: block.cause.describe().to_owned(),
            target: None,
            cause: Some(MergeCause::Protection),
            config: None,
            machine: None,
            block: Some(block),
            files: Vec::new(),
        },
    );
}

/// Queues the notification that `orchestration.json` cannot be used (M9). The message names the
/// file and the position, never the file's content.
pub fn emit_config_invalid(
    state_dir: &Path,
    problem: &crate::orchestration::config::ConfigProblem,
) {
    let alert = Alert {
        id: 0,
        kind: AlertKind::ConfigInvalid,
        account: None,
        repo: String::new(),
        item: None,
        message: problem.to_string(),
        target: None,
        cause: None,
        config: Some(problem.clone()),
        machine: None,
        block: None,
        files: Vec::new(),
    };
    append(state_dir, alert);
}

/// Queues the notification that a machine takes no new worker after a failed start (#982); once
/// per pause, not per retry. `reason` is the readable, token-free error.
pub fn emit_machine_fault(
    state_dir: &Path,
    machine: MachineTarget,
    reason: &str,
    repo: Option<&str>,
) {
    use crate::orchestration::dispatch::fault::FaultKind;
    let what = match machine.kind {
        FaultKind::AgentMissing => "coding agent not found",
        FaultKind::AgentLogin => "coding agent not signed in",
        FaultKind::StartFailed => "workers cannot start",
        FaultKind::NoCheckout => "no copy of the repository",
        FaultKind::Unreachable => "not reachable",
        FaultKind::Outdated => "outdated Gitoodo build",
    };
    let alert = Alert {
        id: 0,
        kind: AlertKind::MachineFault,
        account: None,
        repo: repo.unwrap_or_default().to_owned(),
        item: None,
        message: format!("{what} on {}: {reason}", machine.host),
        target: None,
        cause: None,
        config: None,
        machine: Some(machine),
        block: None,
        files: Vec::new(),
    };
    append(state_dir, alert);
}

/// Queues the one notification that a worker machine could not be updated automatically
/// (#1181): `notice` says what failed in plain words; "Update" in the settings retries.
pub fn emit_machine_update(state_dir: &Path, host: &str, notice: &crate::satellite_update::Notice) {
    use crate::orchestration::dispatch::fault::FaultKind;
    let alert = Alert {
        id: 0,
        kind: AlertKind::MachineFault,
        account: None,
        repo: String::new(),
        item: None,
        message: notice.message.clone(),
        target: None,
        cause: None,
        config: None,
        machine: Some(MachineTarget {
            host: host.to_owned(),
            local: false,
            kind: FaultKind::Outdated,
            update: Some(notice.reason.to_owned()),
        }),
        block: None,
        files: Vec::new(),
    };
    append(state_dir, alert);
}

/// Queues the notification that the sources of the checkout files `files` (as configured) are
/// missing on the main machine. Names paths only.
pub fn emit_checkout_missing(state_dir: &Path, place: Place<'_>, files: &[String]) {
    let alert = Alert {
        id: 0,
        kind: AlertKind::CheckoutMissing,
        account: Some(place.account.to_owned()),
        repo: place.repo.to_owned(),
        item: Some(place.item),
        message: format!(
            "source of checkout file {} missing on the main machine; workers start without it",
            files.join(", ")
        ),
        target: None,
        cause: None,
        config: None,
        machine: None,
        block: None,
        files: files.to_vec(),
    };
    append(state_dir, alert);
}

/// Queues the notification that an issue waits for a host, with the reason (#735, #750).
pub fn emit_host_wait(state_dir: &Path, place: Place<'_>, target: HostTarget) {
    use crate::host_wait::WaitReason;
    let offline = target
        .cause
        .and_then(crate::ssh_failure::Cause::step)
        .map(|step| format!("the matching host does not answer: {step}"));
    let message = match target.reason {
        Some(WaitReason::UnknownHost) => "no host with that name is set up on this device",
        Some(WaitReason::NoPlatform) => "no worker machine with that operating system is set up",
        Some(WaitReason::OsMismatch) => "the host runs another operating system",
        Some(WaitReason::TestMachine) => {
            "the matching host is a test machine: it runs no AI workers"
        }
        Some(WaitReason::AgentMissing) => "the coding agent is missing on the matching host",
        Some(WaitReason::UsageGate) => "the agent's usage limit is reached on the matching host",
        Some(WaitReason::LoginExpired) => {
            "the agent's login on the matching host no longer works; sign in again there"
        }
        Some(WaitReason::LowMemory) => "the matching host has too little free memory",
        Some(WaitReason::AtCapacity) => "every slot of the matching host is taken",
        Some(WaitReason::HostLimit) => "the matching host runs the most workers set for it",
        Some(WaitReason::GlobalLimit) => "the worker limit over all hosts is reached",
        Some(WaitReason::ToolMissing) => {
            "no machine that would take it has a command it needs; install it on one of them"
        }
        Some(WaitReason::Sleeping) => "the host needs to wake up",
        Some(WaitReason::RepoShare) => "the repository is at its fair share of the worker slots",
        Some(WaitReason::Offline) => offline
            .as_deref()
            .unwrap_or("the matching host does not answer"),
        Some(WaitReason::MachinePaused) => {
            "the matching host is paused after a failed start until its retry"
        }
        Some(WaitReason::DiskLow) => "the disk of the matching host is nearly full",
        Some(WaitReason::BuildBudget) => {
            "the build of a new worker of this repository does not fit on the matching host without eating into what stays free for you"
        }
        Some(WaitReason::UpdatePending) => {
            "the matching worker machine runs an older Gitoodo build and is being updated"
        }
        None if target.known => "the matching host is offline",
        None => "no matching host is set up on this device",
    };
    write(
        state_dir,
        AlertKind::HostWait,
        place,
        message,
        Some(target),
        None,
    );
}

fn write(
    state_dir: &Path,
    kind: AlertKind,
    place: Place<'_>,
    message: &str,
    target: Option<HostTarget>,
    cause: Option<MergeCause>,
) {
    append(
        state_dir,
        Alert {
            id: 0,
            kind,
            account: Some(place.account.to_owned()),
            repo: place.repo.to_owned(),
            item: Some(place.item),
            message: message.to_owned(),
            target,
            cause,
            config: None,
            machine: None,
            block: None,
            files: Vec::new(),
        },
    );
}

/// Gives `alert` the next id, redacts its texts and appends it.
fn append(state_dir: &Path, alert: Alert) {
    let path = path_in(state_dir);
    let last = read_after(state_dir, 0).last().map_or(0, |a| a.id);
    let alert = Alert {
        id: now_ms().max(last + 1),
        account: alert.account.as_deref().map(clean_field),
        repo: clean_field(&alert.repo),
        message: clean_field(&alert.message),
        target: alert.target.map(|t| HostTarget {
            host: t.host.as_deref().map(clean_field),
            os: t.os.as_deref().map(clean_field),
            known: t.known,
            reason: t.reason,
            machines: t.machines.iter().map(|m| clean_field(m)).collect(),
            escalated: t.escalated,
            cause: t.cause,
            tools: t.tools.iter().map(|m| clean_field(m)).collect(),
        }),
        machine: alert.machine.map(|m| MachineTarget {
            host: clean_field(&m.host),
            update: m.update.as_deref().map(clean_field),
            ..m
        }),
        block: alert.block.map(|b| crate::merge_block::Block {
            branch: clean_field(&b.branch),
            rule: b.rule.as_deref().map(clean_field),
            login: clean_field(&b.login),
            checks: b.checks.iter().map(|c| clean_field(c)).collect(),
            settings_url: clean_field(&b.settings_url),
            ..b
        }),
        files: alert.files.iter().map(|f| clean_field(f)).collect(),
        ..alert
    };
    let result = serde_json::to_string(&alert)
        .map_err(std::io::Error::other)
        .and_then(|line| crate::forge_log::append_line(&path, &line, MAX_BYTES));
    if let Err(err) = result {
        tracing::warn!(event = "activity.alert_not_written", error = %err, "alert not recorded");
    }
}

/// Alerts with an id above `after`, oldest first.
#[must_use]
pub fn read_after(state_dir: &Path, after: u64) -> Vec<Alert> {
    let Ok(text) = std::fs::read_to_string(path_in(state_dir)) else {
        return Vec::new();
    };
    text.lines()
        .filter_map(|line| serde_json::from_str::<Alert>(line).ok())
        .filter(|a| a.id > after)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn alerts_come_back_in_order_after_a_cursor_without_secrets() {
        let dir = tempfile::tempdir().unwrap();
        let token = concat!("ghp", "_abcdefghijklmnopqrstuvwxyz0123456789");
        let place = |item| Place {
            account: "acc",
            repo: "o/n",
            item,
        };
        emit(dir.path(), AlertKind::Question, place(1), "asks");
        emit(
            dir.path(),
            AlertKind::MergeFailed,
            place(2),
            &format!("Bearer {token}"),
        );
        let all = read_after(dir.path(), 0);
        assert_eq!(all.len(), 2);
        assert!(all[0].id < all[1].id);
        let rest = read_after(dir.path(), all[0].id);
        assert_eq!(rest.len(), 1);
        assert_eq!(rest[0].kind, AlertKind::MergeFailed);
        assert_eq!(rest[0].account.as_deref(), Some("acc"));
        assert_eq!(rest[0].item, Some(2));
        let raw = std::fs::read_to_string(path_in(dir.path())).unwrap();
        assert!(!raw.contains(token));
    }

    #[test]
    fn a_failed_merge_carries_its_cause() {
        let dir = tempfile::tempdir().unwrap();
        emit_merge_failed(
            dir.path(),
            Place {
                account: "acc",
                repo: "o/n",
                item: 4,
            },
            MergeCause::Auth,
        );
        let all = read_after(dir.path(), 0);
        assert_eq!(all[0].kind, AlertKind::MergeFailed);
        assert_eq!(all[0].cause, Some(MergeCause::Auth));
        assert!(all[0].message.contains("401/403"));
        // Older lines without a cause still read.
        let old: Alert = serde_json::from_str(
            r#"{"id":1,"kind":"merge_failed","repo":"o/n","item":4,"message":"the merge failed"}"#,
        )
        .unwrap();
        assert_eq!(old.cause, None);
        assert_eq!(old.account, None);
    }

    /// Only what a person must end notifies: a refused access, a setting that refuses the merge.
    /// What Gitoodo retries by itself, and a server error the card shows, writes no alert.
    #[test]
    fn only_merge_problems_a_person_must_end_are_queued() {
        use crate::merge_block::{Block, BlockCause};
        let dir = tempfile::tempdir().unwrap();
        let place = |item| Place {
            account: "acc",
            repo: "o/n",
            item,
        };
        for cause in [
            MergeCause::Protection,
            MergeCause::Conflict,
            MergeCause::NotAcceptable,
            MergeCause::Server,
            MergeCause::Other,
        ] {
            assert!(!cause.needs_person(), "{cause:?}");
            emit_merge_failed(dir.path(), place(1), cause);
        }
        let block = |cause: BlockCause| -> Block {
            serde_json::from_value(serde_json::json!({
                "cause": cause, "forge": "gitea", "branch": "dev", "login": "bot",
                "settings_url": "", "pull_url": "",
            }))
            .unwrap()
        };
        for cause in [
            BlockCause::Server,
            BlockCause::Outdated,
            BlockCause::CheckFailing,
        ] {
            assert!(!cause.notifies(), "{cause:?}");
            emit_merge_blocked(dir.path(), place(2), block(cause));
        }
        assert!(read_after(dir.path(), 0).is_empty());
        emit_merge_failed(dir.path(), place(3), MergeCause::Auth);
        emit_merge_blocked(dir.path(), place(4), block(BlockCause::Approvals));
        let items: Vec<_> = read_after(dir.path(), 0).iter().map(|a| a.item).collect();
        assert_eq!(items, [Some(3), Some(4)]);
        // Lines of kinds that no longer exist are skipped, not fatal.
        let old = r#"{"id":1,"kind":"merge_vetoed","repo":"o/n","item":4,"message":"vetoed"}"#;
        assert!(serde_json::from_str::<Alert>(old).is_err());
    }

    #[test]
    fn a_machine_fault_names_the_machine_and_the_kind_without_secrets() {
        use crate::orchestration::dispatch::fault::FaultKind;
        let dir = tempfile::tempdir().unwrap();
        let token = concat!("ghp", "_abcdefghijklmnopqrstuvwxyz0123456789");
        emit_machine_fault(
            dir.path(),
            MachineTarget {
                host: "studio".into(),
                local: true,
                kind: FaultKind::AgentMissing,
                update: None,
            },
            &format!("cannot start claude (token {token})"),
            None,
        );
        let all = read_after(dir.path(), 0);
        assert_eq!(all[0].kind, AlertKind::MachineFault);
        assert_eq!(all[0].item, None);
        let machine = all[0].machine.as_ref().unwrap();
        assert_eq!(machine.host, "studio");
        assert!(machine.local);
        assert_eq!(machine.kind, FaultKind::AgentMissing);
        assert!(
            all[0]
                .message
                .starts_with("coding agent not found on studio")
        );
        let raw = std::fs::read_to_string(path_in(dir.path())).unwrap();
        assert!(!raw.contains(token));
    }

    /// #1181: the one notice of a failed automatic update names the machine and what failed.
    #[test]
    fn a_failed_machine_update_names_what_failed() {
        use crate::orchestration::dispatch::fault::FaultKind;
        let dir = tempfile::tempdir().unwrap();
        emit_machine_update(
            dir.path(),
            "nas",
            &crate::satellite_update::Notice {
                reason: "download_failed",
                message: "Gitoodo could not update nas automatically: the matching Gitoodo build could not be downloaded. 503".into(),
            },
        );
        let all = read_after(dir.path(), 0);
        let machine = all[0].machine.as_ref().unwrap();
        assert_eq!(machine.kind, FaultKind::Outdated);
        assert!(!machine.local);
        assert_eq!(machine.update.as_deref(), Some("download_failed"));
        assert!(all[0].message.contains("could not be downloaded"));
    }
}
