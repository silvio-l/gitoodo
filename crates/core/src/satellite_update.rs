//! Automatic updates of worker machines (#1181): the dispatcher sees in every poll whether a
//! machine runs another build than its own and installs the matching one there by itself, with
//! the verified install path of [`crate::remote_version::update`] (this build's CLI on the same
//! system and processor, the release build checked against its SHA-256 elsewhere). The service
//! there takes up the new build only once it is idle (`gitoodo satellite --restart-idle`), so
//! running workers are never stopped.
//!
//! [`Updater`] holds what is known per machine and decides; it is pure apart from the clock its
//! callers pass in. A failed attempt waits the machine-fault back-off (1 to 15 minutes); after
//! [`NOTICE_AFTER`] failures in a row one notice names what failed, and Settings → Worker
//! machines offers "Update" as a manual retry. A machine no build exists for is named once and
//! not tried again while the dispatcher runs. A machine with a newer version is never
//! replaced by an older build.

use std::collections::BTreeMap;
use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::orchestration::dispatch::fault::backoff_secs;
use crate::orchestration::dispatch::satellite::{Link, remote_is_newer};
use crate::remote_build::BuildProgress;
use crate::satellite_client::{HelloError, HostFacts};
use crate::satellite_host::{HostError, HostErrorKind, HostState, Tools};

/// Failed attempts in a row before the one notice (1 + 2 + 5 minutes of back-off before it).
pub const NOTICE_AFTER: u32 = 3;

/// Seconds before a machine that waits for its workers is looked at again when its handshake
/// cannot tell that the update waits there (another system: the installed release build is not
/// this build). The next attempt finds the version installed and only asks the idle service to
/// switch; nothing is copied again.
pub const WAIT_RECHECK_SECS: i64 = 300;

/// Reason of an install that went through while the machine still reports another build.
pub const STILL_OUTDATED: &str = "still_outdated";

/// Seconds between two requests to a machine that waits for its workers to take up the
/// installed build (#1464): its service does so by itself when the last worker ends, this is
/// the safety net for an older service and a missed moment.
pub const SWITCH_SECS: i64 = 60;

/// How long a restart waits for its machine's update before it goes on (#1463): on the build
/// the machine runs, when it speaks this protocol, else on another machine.
pub const HOLD_SECS: i64 = 30 * 60;

/// The hard upper bound of that wait while the update provably goes on ([`Updater::progressing`]):
/// the longest build there, and the switch after it.
pub const HOLD_MAX_SECS: i64 = 2 * 60 * 60 + 15 * 60;

/// A build there that compiled nothing new for this long no longer counts as going on (the
/// final link of a slow machine takes minutes without a new crate).
pub const BUILD_STALL_SECS: i64 = 20 * 60;

/// An installed build that waits this long for its switch no longer counts as going on: the
/// dispatcher drains its workers after ten minutes (`dispatcher_resume::FORCE_SECS`).
pub const SWITCH_MAX_SECS: i64 = 15 * 60;

/// How long the dispatcher hears nothing of a running build before it counts as stopped: two
/// looks at it ([`crate::remote_build`] polls every 30 seconds) and some slack.
const BEAT_MAX_SECS: i64 = 2 * 60;

/// Whether a restart that waited `held` seconds for its machine's update stops waiting (pure,
/// #1466): after [`HOLD_SECS`], unless the update provably goes on (`progressing`), and always
/// after [`HOLD_MAX_SECS`].
#[must_use]
pub const fn hold_over(held: i64, progressing: bool) -> bool {
    held >= HOLD_MAX_SECS || (held >= HOLD_SECS && !progressing)
}

/// What a poll's handshake says about a machine's build.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Need {
    /// Runs this build (or this version on another system).
    Current,
    /// Updated already; the service takes up the new build once its workers are done.
    Waiting,
    /// Runs another build or an older version: install this one.
    Update,
    /// Runs a newer version than this one (`message` names it): left alone.
    Newer(String),
    /// Not reached, not installed or not understood: nothing to decide.
    Unknown,
}

/// Reads a handshake (pure).
#[must_use]
pub fn need_of(hello: Result<&HostFacts, &HelloError>) -> Need {
    match hello {
        Ok(facts) if facts.updating => Need::Waiting,
        Ok(facts) if facts.outdated.is_some() => Need::Update,
        Ok(_) => Need::Current,
        Err(HelloError::Mismatch { updating: true, .. }) => Need::Waiting,
        Err(HelloError::Mismatch {
            remote, message, ..
        }) if remote_is_newer(crate::version(), remote) => Need::Newer(message.clone()),
        Err(HelloError::Mismatch { .. }) => Need::Update,
        Err(_) => Need::Unknown,
    }
}

/// Where the automatic update of one machine stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Phase {
    /// An install runs or is about to.
    Updating,
    /// Installed; the service takes it up once the workers running there are done.
    Waiting,
    /// An attempt failed; the next one follows after the back-off, no notice yet.
    Retrying,
    /// [`NOTICE_AFTER`] attempts failed: noticed once, still retried after the back-off;
    /// "Update" in the settings tries at once.
    Failed,
    /// No build exists for the machine's system (an Intel Mac, a missing release asset): named
    /// once, not tried again by itself.
    NoBuild,
    /// The machine runs a newer version than this app: left alone.
    Newer,
}

/// One machine's automatic update as the dispatcher's status reports it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MachineUpdate {
    pub host: String,
    pub phase: Phase,
    /// Stable name of what failed (`HostErrorKind::as_str`, or [`STILL_OUTDATED`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    /// The last error, readable and token-free.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
    /// Failed attempts in a row.
    #[serde(default)]
    pub failures: u32,
    /// Unix seconds of the next automatic attempt, while one is due.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub retry_at: Option<i64>,
    /// This build's source is being built on the machine (another system, #1465): an update
    /// that takes minutes, said calmly in the settings.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub building: bool,
    /// Crates compiled so far by that build (#1466), once it has compiled one: the settings say
    /// "builds (step X)".
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub build_step: Option<u32>,
}

impl MachineUpdate {
    /// Gitoodo updates the machine by itself: nothing for the user to do (the settings say
    /// "updating automatically", an outdated-build fault of it raises no notice).
    #[must_use]
    pub const fn automatic(&self) -> bool {
        matches!(
            self.phase,
            Phase::Updating | Phase::Waiting | Phase::Retrying
        )
    }
}

/// The one notice of a machine whose automatic update needs the user.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Notice {
    /// Stable name of what failed (`no_build`, `download_failed`, ...).
    pub reason: &'static str,
    /// What failed, in plain words, with the readable error.
    pub message: String,
}

/// What [`Updater::observe`] decided.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Observed {
    Idle,
    /// Install now ([`install`]), then report with [`Updater::finish`].
    Install,
    /// The machine runs this build again after an update of it: its pause can end.
    Resolved,
    /// An install that reported success did not hold (the machine runs another build again):
    /// counted as a failure, and this one is the one to notice.
    Notice(Notice),
}

/// What [`Updater::finish`] made of an attempt.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Finished {
    /// The machine runs this build now.
    Done,
    /// Installed; the service switches once its workers are done.
    Waiting,
    /// Failed; retried after the back-off without a notice.
    Retry,
    /// Failed again, or no build exists: notice once.
    Notice(Notice),
}

#[derive(Debug, Clone)]
struct Entry {
    phase: Phase,
    in_flight: bool,
    failures: u32,
    retry_at: i64,
    reason: Option<String>,
    message: Option<String>,
    noticed: bool,
    building: bool,
    /// The last step its build reported, when it last reported, and when that step changed.
    build_step: u32,
    beat_at: i64,
    progress_at: i64,
    /// When the installed build began to wait for its switch.
    waiting_since: i64,
    /// When the waiting machine is asked to switch next ([`Updater::switch_due`]).
    switch_at: i64,
    /// The machine was unreachable after a failed attempt (#1166): once it answers again it is
    /// tried at once instead of after the rest of the back-off.
    came_back: bool,
}

impl Entry {
    const fn new() -> Self {
        Self {
            phase: Phase::Updating,
            in_flight: false,
            failures: 0,
            retry_at: 0,
            reason: None,
            message: None,
            noticed: false,
            building: false,
            build_step: 0,
            beat_at: 0,
            progress_at: 0,
            waiting_since: 0,
            switch_at: 0,
            came_back: false,
        }
    }
}

/// The automatic updates by machine name. In memory: a restarted dispatcher (after an app
/// update, with a new build) looks at every machine again.
#[derive(Debug, Default, Clone)]
pub struct Updater {
    hosts: BTreeMap<String, Entry>,
    /// Machines whose last install reported success, with the failures before it, until a poll
    /// confirms the build. Another build seen first is a failure, never a fresh install in a
    /// loop.
    unconfirmed: BTreeMap<String, (u32, bool)>,
}

impl Updater {
    /// Takes in what a poll of `host` found at `now`: whether an install is due.
    pub fn observe(&mut self, host: &str, need: &Need, now: i64) -> Observed {
        if *need == Need::Current {
            // The last install held.
            self.unconfirmed.remove(host);
        }
        match need {
            Need::Unknown => {
                if let Some(entry) = self.hosts.get_mut(host)
                    && matches!(entry.phase, Phase::Retrying | Phase::Failed)
                {
                    entry.came_back = true;
                }
                Observed::Idle
            }
            Need::Current => match self.hosts.remove(host) {
                Some(entry) if entry.in_flight => {
                    // The attempt reports for itself; keep it until then.
                    self.hosts.insert(host.to_owned(), entry);
                    Observed::Idle
                }
                Some(_) => Observed::Resolved,
                None => Observed::Idle,
            },
            Need::Waiting => {
                let entry = self.hosts.entry(host.to_owned()).or_insert_with(Entry::new);
                if !entry.in_flight && entry.phase != Phase::Waiting {
                    entry.phase = Phase::Waiting;
                    entry.waiting_since = now;
                }
                Observed::Idle
            }
            Need::Newer(message) => {
                let entry = self.hosts.entry(host.to_owned()).or_insert_with(Entry::new);
                entry.phase = Phase::Newer;
                entry.message = Some(message.clone());
                entry.reason = None;
                Observed::Idle
            }
            Need::Update => {
                if let Some((failures, noticed)) = self.unconfirmed.remove(host) {
                    let entry = self.hosts.entry(host.to_owned()).or_insert_with(Entry::new);
                    entry.failures = failures;
                    entry.noticed = noticed;
                    let message = "the machine still runs another build after the update";
                    return match self.fail(host, STILL_OUTDATED, message.to_owned(), now) {
                        Finished::Notice(notice) => Observed::Notice(notice),
                        _ => Observed::Idle,
                    };
                }
                let entry = self.hosts.entry(host.to_owned()).or_insert_with(Entry::new);
                let due = !entry.in_flight
                    && match entry.phase {
                        Phase::NoBuild => false,
                        Phase::Retrying | Phase::Failed => now >= entry.retry_at || entry.came_back,
                        Phase::Waiting => now >= entry.retry_at,
                        Phase::Updating | Phase::Newer => true,
                    };
                if !due {
                    return Observed::Idle;
                }
                entry.in_flight = true;
                entry.came_back = false;
                if !matches!(entry.phase, Phase::Retrying | Phase::Failed) {
                    entry.phase = Phase::Updating;
                }
                Observed::Install
            }
        }
    }

    /// The attempt for `host` builds this build's source there (#1465) and reports how it goes
    /// on at `now` (#1466). Returns whether it is the first report of the attempt.
    pub fn note_build(&mut self, host: &str, progress: BuildProgress, now: i64) -> bool {
        let Some(entry) = self.hosts.get_mut(host) else {
            return false;
        };
        let first = !entry.building;
        let (BuildProgress::Building { steps } | BuildProgress::Waiting { steps }) = progress;
        if first || steps != entry.build_step {
            entry.progress_at = now;
        }
        entry.building = true;
        entry.build_step = steps;
        entry.beat_at = now;
        first
    }

    /// Whether the update of `host` provably goes on at `now` (#1466): its build reported within
    /// the last two minutes and compiled something new within [`BUILD_STALL_SECS`], or the
    /// installed build waits for its switch for less than [`SWITCH_MAX_SECS`].
    #[must_use]
    pub fn progressing(&self, host: &str, now: i64) -> bool {
        self.hosts.get(host).is_some_and(|entry| {
            let building = entry.in_flight
                && entry.building
                && now - entry.beat_at <= BEAT_MAX_SECS
                && now - entry.progress_at <= BUILD_STALL_SECS;
            let switching = !entry.in_flight
                && entry.phase == Phase::Waiting
                && now - entry.waiting_since <= SWITCH_MAX_SECS;
            building || switching
        })
    }

    /// Whether `host`, which waits to take up the installed build, is to be asked to switch at
    /// `now` (#1464): at once when it starts waiting, then every [`SWITCH_SECS`]. Its service
    /// switches only when no worker runs there, so asking never stops one.
    pub fn switch_due(&mut self, host: &str, now: i64) -> bool {
        let Some(entry) = self.hosts.get_mut(host) else {
            return false;
        };
        if entry.phase != Phase::Waiting || entry.in_flight || now < entry.switch_at {
            return false;
        }
        entry.switch_at = now + SWITCH_SECS;
        true
    }

    /// Records the end of the attempt [`Updater::observe`] started for `host` at `now`.
    pub fn finish(
        &mut self,
        host: &str,
        result: Result<HostState, HostError>,
        now: i64,
    ) -> Finished {
        if let Some(entry) = self.hosts.get_mut(host) {
            entry.building = false;
            entry.build_step = 0;
        }
        let failure = match result {
            Ok(HostState::Online { .. }) => {
                let before = self
                    .hosts
                    .remove(host)
                    .map_or((0, false), |entry| (entry.failures, entry.noticed));
                self.unconfirmed.insert(host.to_owned(), before);
                return Finished::Done;
            }
            Ok(HostState::VersionMismatch { updating: true, .. }) => {
                let entry = self.hosts.entry(host.to_owned()).or_insert_with(Entry::new);
                entry.in_flight = false;
                entry.phase = Phase::Waiting;
                entry.waiting_since = now;
                entry.retry_at = now + WAIT_RECHECK_SECS;
                entry.failures = 0;
                entry.reason = None;
                entry.message = None;
                entry.switch_at = now + SWITCH_SECS;
                return Finished::Waiting;
            }
            Ok(HostState::VersionMismatch { message, .. }) => (STILL_OUTDATED, message),
            Ok(
                HostState::Unreachable { message, .. }
                | HostState::Protocol { message }
                | HostState::Missing { message },
            ) => (STILL_OUTDATED, message),
            Err(err) => (err.kind.as_str(), err.message),
        };
        let (reason, message) = failure;
        self.fail(host, reason, message, now)
    }

    /// Records a failed attempt for `host` at `now`: back-off, and one notice from the
    /// [`NOTICE_AFTER`]th on.
    fn fail(&mut self, host: &str, reason: &str, message: String, now: i64) -> Finished {
        let entry = self.hosts.entry(host.to_owned()).or_insert_with(Entry::new);
        entry.in_flight = false;
        entry.reason = Some(reason.to_owned());
        entry.message = Some(message.clone());
        if reason == HostErrorKind::NoBuild.as_str() {
            entry.phase = Phase::NoBuild;
            return if std::mem::replace(&mut entry.noticed, true) {
                Finished::Retry
            } else {
                Finished::Notice(Notice {
                    reason: HostErrorKind::NoBuild.as_str(),
                    message: format!(
                        "no Gitoodo build fits {host}, so it cannot be updated automatically: {message}"
                    ),
                })
            };
        }
        entry.failures = entry.failures.saturating_add(1);
        entry.retry_at = now + backoff_secs(entry.failures);
        if entry.failures < NOTICE_AFTER {
            entry.phase = Phase::Retrying;
            return Finished::Retry;
        }
        entry.phase = Phase::Failed;
        if std::mem::replace(&mut entry.noticed, true) {
            return Finished::Retry;
        }
        Finished::Notice(Notice {
            reason: static_reason(reason),
            message: format!(
                "Gitoodo could not update {host} automatically: {}. {message}",
                plain(reason)
            ),
        })
    }

    /// The state of `host`, `None` while nothing is known or to do.
    #[must_use]
    pub fn get(&self, host: &str) -> Option<MachineUpdate> {
        self.hosts.get(host).map(|entry| view(host, entry))
    }

    /// Every machine with an automatic update under way or stuck, for the status.
    #[must_use]
    pub fn views(&self) -> Vec<MachineUpdate> {
        self.hosts
            .iter()
            .map(|(host, entry)| view(host, entry))
            .collect()
    }

    /// Whether an outdated build of `host` is in Gitoodo's hands (or not looked at yet): then
    /// its outdated-build fault needs no notice of its own.
    #[must_use]
    pub fn handles(&self, host: &str) -> bool {
        self.hosts
            .get(host)
            .is_none_or(|entry| view(host, entry).automatic())
    }
}

fn view(host: &str, entry: &Entry) -> MachineUpdate {
    MachineUpdate {
        host: host.to_owned(),
        phase: entry.phase,
        reason: entry.reason.clone(),
        message: entry.message.clone(),
        failures: entry.failures,
        retry_at: matches!(entry.phase, Phase::Retrying | Phase::Failed).then_some(entry.retry_at),
        building: entry.building && entry.in_flight,
        build_step: (entry.building && entry.in_flight && entry.build_step > 0)
            .then_some(entry.build_step),
    }
}

const REASONS: [&str; 14] = [
    "tool_missing",
    "unreachable",
    "platform_mismatch",
    "binary_missing",
    "upload_failed",
    "checksum_mismatch",
    "activate_failed",
    "no_build",
    "command_failed",
    "download_failed",
    "no_toolchain",
    "build_failed",
    "no_source",
    STILL_OUTDATED,
];

fn static_reason(reason: &str) -> &'static str {
    REASONS
        .into_iter()
        .find(|known| *known == reason)
        .unwrap_or(STILL_OUTDATED)
}

/// What failed, in plain words (pure).
#[must_use]
pub fn plain(reason: &str) -> &'static str {
    match reason {
        "unreachable" => "the machine did not answer over ssh",
        "tool_missing" => "ssh or scp could not be started on this computer",
        "download_failed" => "the matching Gitoodo build could not be downloaded",
        "checksum_mismatch" => {
            "the copy did not match its published checksum, so nothing was installed"
        }
        "upload_failed" => "the build could not be copied to the machine",
        "activate_failed" => "the copied build could not replace the installed one",
        "binary_missing" => "this computer's Gitoodo program could not be read",
        "platform_mismatch" | "no_build" => "no Gitoodo build exists for that machine's system",
        "command_failed" => "a command failed on the machine",
        "no_toolchain" => {
            "the machine has no Rust toolchain to build this Gitoodo build there (install it with rustup)"
        }
        "build_failed" => "building this Gitoodo build on the machine failed",
        "no_source" => {
            "neither a release nor the source of this Gitoodo build is available for that machine"
        }
        _ => "the machine still reports its previous build after the install",
    }
}

/// Installs this build on the machine: [`crate::remote_version::update_with`] with `cli` (this
/// process's own executable, `None` when it changed on disk) and the release builds below
/// `base`; `on_build` runs when it builds this build's source there instead (#1465). The
/// service there switches when it is idle.
///
/// # Errors
/// The failed step; [`HostErrorKind::NoBuild`] when no build fits the machine.
pub async fn install(
    tools: &Tools,
    link: &Link,
    cli: Option<&Path>,
    base: &str,
    on_build: &(dyn Fn(BuildProgress) + Send + Sync),
) -> Result<HostState, HostError> {
    crate::remote_version::update_with(tools, link, cli, base, on_build).await
}

#[cfg(test)]
mod tests;
