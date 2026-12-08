//! The end of an issue worker that sits idle at its prompt without a result (`Hub::check`,
//! [`super::IdleStep`]): its work is saved to the branch before anything else happens, then
//!
//! * at the usage limit with a far reset ([`super::Event::Limited`]) the slot is freed and the
//!   issue goes back into the queue; that agent does not start on it again before the reset, on
//!   no machine, since this dispatcher keeps the hold by issue and agent ([`LimitHold`], in
//!   memory); another agent of the pool may take it up from the branch;
//! * reminded once and idle again ([`super::Event::Idle`]) the issue stalls with "no result",
//!   which "Solve" shows; its worktree stays for whoever goes on.
//!
//! Work that could not be saved (a failed commit or push), or only in part (a new file left out
//! by its name), is never sent elsewhere: the issue stalls and the rest stays in the worktree. A satellite saves and delivers its worker's work
//! itself and reports the ending with the exit ([`gitoodo_core::dispatcher_rpc::RunEnding`],
//! `Idle` when its save failed); the main host then only does the rest.

use super::{Dispatcher, Hub, Meta};
use gitoodo_core::agent::AgentKind;
use gitoodo_core::orchestration::dispatch::worktree;
use gitoodo_core::service_rpc::Flag;
use gitoodo_core::stall::StallCause;
use std::path::Path;
use std::sync::PoisonError;

/// The commit for what an idle worker at the usage limit had not committed.
pub(crate) const WIP_LIMIT: &str = "WIP: unfinished work, saved at the usage limit";
/// The commit for what a Pi worker stuck in failed auto-compaction had not committed.
pub(crate) const WIP_COMPACTION: &str =
    "WIP: unfinished work, saved after Pi auto-compaction hit the token cap";
/// The commit for what a worker that waits for a shared resource had not committed.
pub(crate) const WIP_RESOURCE: &str =
    "WIP: unfinished work, saved while the issue waits for a busy resource";
/// The commit for what a worker that ended without a result had not committed.
pub(crate) const WIP_IDLE: &str = "WIP: unfinished work, saved when the run ended without a result";
/// The commit a satellite makes for what an orphaned worker (its main host no longer owned it)
/// had not committed. Like the others it starts with `WIP: `, which is all a main host reads.
pub(crate) const WIP_ORPHAN: &str =
    "WIP: unfinished work, saved when no main host supervised the run any more";
/// New files larger than this stay out of a `WIP:` commit (dumps, builds, data).
const UNTRACKED_MAX_BYTES: u64 = 1024 * 1024;
/// First pause of an agent on an issue whose limit reset is unknown; it doubles per release.
const HOLD_FIRST_SECS: i64 = 30 * 60;
/// Longest such pause.
const HOLD_MAX_SECS: i64 = 8 * 3600;

/// Whether a new file may hold a secret or local data by its name: it stays out of a `WIP:`
/// commit (and so off the forge) whatever the repository's `.gitignore` says. Exact names and
/// key or store formats always; words like "secret" or "token" only in configuration and data
/// files, so source such as `tokenizer.rs` or `password_reset.tsx` goes in.
fn secret_like(path: &str) -> bool {
    let name = path.rsplit('/').next().unwrap_or(path).to_ascii_lowercase();
    let ext = name.rsplit_once('.').map_or("", |(_, ext)| ext);
    let config = name.rsplit_once('.').is_none()
        || [
            "json",
            "yaml",
            "yml",
            "toml",
            "ini",
            "conf",
            "cfg",
            "txt",
            "env",
            "properties",
            "xml",
            "plist",
        ]
        .contains(&ext);
    name.starts_with(".env")
        || ["id_rsa", "id_ed25519", "id_ecdsa", "id_dsa"]
            .iter()
            .any(|key| name.starts_with(key))
        || [
            ".netrc",
            ".npmrc",
            ".pypirc",
            ".git-credentials",
            ".htpasswd",
            ".pgpass",
            "credentials.json",
        ]
        .contains(&name.as_str())
        || [
            "pem", "key", "p12", "pfx", "jks", "keystore", "kdbx", "gpg", "ovpn", "tfstate",
        ]
        .contains(&ext)
        || (config
            && [
                "secret",
                "credential",
                "password",
                "passwd",
                "token",
                "private",
            ]
            .iter()
            .any(|word| name.contains(word)))
}

/// What [`commit_wip`] did.
#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct Wip {
    /// Whether there was anything to commit.
    pub(crate) committed: bool,
    /// New files left in the worktree by their name ([`secret_like`]): the commit is only part
    /// of the work.
    pub(crate) withheld: Vec<String>,
}

/// Commits what the worker had not committed in `dir` as one commit with `message` (starting
/// with `WIP:`) on `branch`; says whether there was anything and which new files it left out
/// by name. Changed tracked files go in; new files only when small and not named like a secret
/// ([`secret_like`]), each logged; large ones (builds, dumps) stay in the worktree unreported. Hooks and signing are skipped: the work is unfinished on purpose and nobody waits at
/// a passphrase prompt.
///
/// # Errors
/// A readable git error, or a worktree not on `branch` or in the middle of a rebase, merge,
/// cherry-pick or revert: a commit there would land on the wrong history.
pub(crate) async fn commit_wip(dir: &Path, message: &str, branch: &str) -> Result<Wip, String> {
    use gitoodo_core::token_git::{local_command, local_output};
    let git = |args: &[&str]| {
        let mut command = local_command(dir);
        command.args(args);
        local_output(command)
    };
    let head = git(&["symbolic-ref", "--quiet", "--short", "HEAD"])
        .await
        .map_err(|_| format!("the worktree is not on a branch (expected {branch})"))?;
    if head.trim() != branch {
        return Err(format!(
            "the worktree is on {}, not on {branch}",
            head.trim()
        ));
    }
    for marker in [
        "rebase-merge",
        "rebase-apply",
        "MERGE_HEAD",
        "CHERRY_PICK_HEAD",
        "REVERT_HEAD",
    ] {
        let path = git(&["rev-parse", "--git-path", marker])
            .await
            .map_err(|e| e.to_string())?;
        if dir.join(path.trim()).exists() {
            return Err(format!(
                "the worktree is in the middle of a git operation ({marker})"
            ));
        }
    }
    git(&["add", "--update"]).await.map_err(|e| e.to_string())?;
    let untracked = git(&["ls-files", "--others", "--exclude-standard", "-z"])
        .await
        .map_err(|e| e.to_string())?;
    let (mut added, mut left, mut withheld) = (Vec::new(), Vec::new(), Vec::new());
    for file in untracked.split('\0').filter(|f| !f.is_empty()) {
        let small = std::fs::symlink_metadata(dir.join(file))
            .is_ok_and(|m| m.is_file() && m.len() <= UNTRACKED_MAX_BYTES);
        if secret_like(file) {
            withheld.push(file.to_owned());
        } else if small {
            added.push(file.to_owned());
        } else {
            left.push(file.to_owned());
        }
    }
    for chunk in added.chunks(100) {
        let mut args = vec!["add", "--"];
        args.extend(chunk.iter().map(String::as_str));
        git(&args).await.map_err(|e| e.to_string())?;
    }
    if !added.is_empty() || !left.is_empty() {
        tracing::info!(event = "dispatch.wip_new_files", added = ?added, left_out = ?left, "new files in the WIP commit and those left in the worktree");
    }
    if !withheld.is_empty() {
        tracing::warn!(event = "dispatch.wip_withheld", files = ?withheld, "new files named like secrets stay in the worktree; the saved work is incomplete");
    }
    let staged = git(&["diff", "--cached", "--name-only"])
        .await
        .map_err(|e| e.to_string())?;
    if staged.trim().is_empty() {
        return Ok(Wip {
            committed: false,
            withheld,
        });
    }
    git(&[
        "-c",
        "commit.gpgsign=false",
        "commit",
        "--no-verify",
        "-m",
        message,
    ])
    .await
    .map_err(|e| e.to_string())?;
    Ok(Wip {
        committed: true,
        withheld,
    })
}

/// An agent held off an issue after its idle worker there was ended at the usage limit.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct LimitHold {
    agent: AgentKind,
    /// Unix seconds the hold ends.
    until: i64,
    /// Releases at the limit so far, for the growing pause of an unknown reset.
    releases: u32,
}

impl Hub {
    /// Holds `agent` off `key` until the limit's `reset`, or, unknown, for a pause that doubles
    /// with each release (30 minutes up to 8 hours). Returns the hold's end.
    pub(super) fn hold_after_limit(
        &self,
        key: &str,
        agent: AgentKind,
        reset: Option<i64>,
        now: i64,
    ) -> i64 {
        let mut holds = self
            .limit_holds
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        let releases = holds
            .get(key)
            .filter(|h| h.agent == agent)
            .map_or(0, |h| h.releases);
        // Kept a day past their end: a release soon after still counts on.
        holds.retain(|_, h| h.until > now.saturating_sub(86_400));
        let pause = HOLD_FIRST_SECS
            .saturating_mul(1_i64 << releases.min(10))
            .min(HOLD_MAX_SECS);
        let until = reset
            .filter(|r| *r > now)
            .unwrap_or_else(|| now.saturating_add(pause));
        holds.insert(
            key.to_owned(),
            LimitHold {
                agent,
                until,
                releases: releases.saturating_add(1),
            },
        );
        until
    }

    /// Drops every hold of `agent` (#1274: it works with another account now).
    pub(super) fn clear_limit_holds(&self, agent: AgentKind) {
        self.limit_holds
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .retain(|_, h| h.agent != agent);
    }

    /// The agent currently held off `key` (see [`Self::hold_after_limit`]).
    pub(super) fn held_agent(&self, key: &str, now: i64) -> Option<AgentKind> {
        self.limit_holds
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get(key)
            .filter(|h| h.until > now)
            .map(|h| h.agent)
    }
}

impl Hub {
    /// Holds `key` off every machine for the pause of its next wait for `need` at `now`
    /// ([`gitoodo_core::resource_wait::hold`]). Returns the hold's end and all holds to save, or
    /// `None` once the issue waited [`gitoodo_core::resource_wait::MAX_WAITS`] times: it no longer
    /// waits by itself.
    pub(super) fn hold_for_resource(
        &self,
        key: &str,
        need: &gitoodo_core::resource_wait::ResourceNeed,
        now: i64,
    ) -> Option<(i64, gitoodo_core::resource_wait::Holds)> {
        let mut holds = self
            .resource_holds
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        let until = gitoodo_core::resource_wait::hold(&mut holds, key, need, now)?;
        Some((until, holds.clone()))
    }

    /// A person chose to let `key` wait (the resolver question's answer): its count of waits
    /// starts again. Returns the resource its last hold named, while that is kept.
    pub(super) fn restart_resource_waits(&self, key: &str) -> Option<String> {
        self.resource_holds
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .remove(key)
            .map(|h| h.resource)
    }

    /// The holds a dispatcher kept before its restart ([`gitoodo_core::resource_wait::load`]).
    pub(super) fn restore_resource_holds(&self, holds: gitoodo_core::resource_wait::Holds) {
        *self
            .resource_holds
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = holds;
    }

    /// The waits for a resource `key` had lately at `now` (see [`Self::hold_for_resource`]).
    pub(crate) fn resource_waits(&self, key: &str, now: i64) -> u32 {
        gitoodo_core::resource_wait::waits(
            &self
                .resource_holds
                .lock()
                .unwrap_or_else(PoisonError::into_inner),
            key,
            now,
        )
    }

    /// The resource `key` waits for at `now`, while its hold lasts.
    pub(super) fn resource_held(&self, key: &str, now: i64) -> Option<String> {
        gitoodo_core::resource_wait::held(
            &self
                .resource_holds
                .lock()
                .unwrap_or_else(PoisonError::into_inner),
            key,
            now,
        )
        .map(|h| h.resource.clone())
    }
}

impl Dispatcher {
    /// Holds `key` for its next wait for `need` now ([`Hub::hold_for_resource`]) and saves the
    /// holds in the state folder, so a restart keeps them and the board shows the wait. Returns
    /// the hold's end, or `None` at the limit of waits. A file that cannot be written is logged;
    /// the hold lasts in this process anyway.
    pub(super) fn hold_resource(
        &self,
        key: &str,
        need: &gitoodo_core::resource_wait::ResourceNeed,
    ) -> Option<i64> {
        let (until, holds) = self.hub.hold_for_resource(key, need, super::now_secs())?;
        if let Err(err) = gitoodo_core::resource_wait::save(&self.state_dir, &holds) {
            tracing::warn!(event = "dispatch.resource_waits_unsaved", issue = %key, error = %err, "the resource holds could not be saved; they last until this dispatcher restarts");
        }
        Some(until)
    }

    /// The person answered the resolver's question of `meta`'s issue with "wait until it is
    /// free" ([`gitoodo_core::resolver::Way::WaitForResource`]): instead of starting a worker
    /// that would wait in its run, the issue is held as after `gitoodo worker needs --resource`,
    /// its count of waits starting again (a person decided). Acted on once per attempt
    /// ([`gitoodo_core::resolver::Entry::waited`]). `true` when the issue is held now; the caller
    /// then ends the start.
    pub(super) async fn wait_answered(&self, config: &super::Config, meta: &Meta) -> bool {
        let Some(entry) = gitoodo_core::resolver::load(&self.state_dir)
            .get(&meta.key)
            .cloned()
            .filter(gitoodo_core::resolver::Entry::may_wait)
        else {
            return false;
        };
        let Ok(target) = self.target_for(config, &meta.account_id, &meta.repo).await else {
            return false;
        };
        let Ok(comments) = target
            .adapter
            .list_comments(&target.repo, meta.number, meta.kind())
            .await
        else {
            return false;
        };
        let trusted = gitoodo_core::orchestration::intake::trusted_people(
            &target,
            config,
            comments.iter().map(|c| c.author.as_str()),
        )
        .await;
        let way = gitoodo_core::resolver::answered_way(&comments, meta.number, &entry, &|login| {
            trusted.contains(&login.to_ascii_lowercase())
        });
        if way != Some(gitoodo_core::resolver::Way::WaitForResource) {
            return false;
        }
        let now = super::now_secs();
        let marked = gitoodo_core::resolver::update(&self.state_dir, now, |all| {
            all.get_mut(&meta.key).map(|e| e.waited = true)
        });
        if !matches!(marked, Ok(Some(()))) {
            // Unmarked, the answer would hold the issue again after every pause.
            return false;
        }
        let name = self
            .hub
            .restart_resource_waits(&meta.key)
            .or_else(|| {
                entry.detail.filter(|_| {
                    entry.no_result == Some(gitoodo_core::stall::NoResultReason::WaitLimit)
                })
            })
            .and_then(|name| gitoodo_core::resource_wait::parse_name(&name).ok())
            .unwrap_or_else(|| ANSWERED_RESOURCE.to_owned());
        let need = gitoodo_core::resource_wait::ResourceNeed {
            name,
            minutes: None,
        };
        let Some(until) = self.hold_resource(&meta.key, &need) else {
            return false;
        };
        tracing::info!(event = "dispatch.resource_wait_answered", issue = %meta.key, resource = %need.name, held_until = until, "the person chose to wait until the resource is free; the issue waits outside a run");
        true
    }
}

/// The resource a person's answer lets the issue wait for when no run named one.
const ANSWERED_RESOURCE: &str = "the resource the last run waited for";

/// How much of an idle worker's work [`Dispatcher::save_idle_work`] got onto the forge.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Saved {
    /// All of it (or there was none).
    All,
    /// All but this many new files left out by their name.
    Partly(usize),
    /// Nothing: a failed commit or push.
    Not,
}

impl Dispatcher {
    /// Commits the idle worker's unfinished work (`message`) and pushes its branch with the
    /// account, so nothing is lost when its run ends. A failure is logged and the work stays in
    /// the worktree.
    pub(super) async fn save_idle_work(&self, meta: &Meta, message: &str) -> Saved {
        if !meta.worktree.exists() {
            // Nothing there to lose.
            return Saved::All;
        }
        let withheld = match commit_wip(&meta.worktree, message, &meta.branch).await {
            Ok(wip) => {
                if wip.committed {
                    tracing::info!(event = "dispatch.idle_wip", issue = %meta.key, "unfinished work committed");
                }
                wip.withheld.len()
            }
            Err(error) => {
                tracing::warn!(event = "dispatch.idle_save_failed", issue = %meta.key, error = %error, "unfinished work not committed; it stays in the worktree");
                return Saved::Not;
            }
        };
        let path = meta.worktree.clone();
        let untouched = tokio::task::spawn_blocking(move || worktree::untouched(&path))
            .await
            .is_ok_and(|r| r.unwrap_or(false));
        if untouched {
            return Saved::All;
        }
        let pushed = match self.git_access(meta) {
            Ok(access) => gitoodo_core::worker_pr::push_assigned_branch(
                &meta.worktree,
                &access.url,
                &meta.branch,
                &access.user,
                &access.token,
                &access.askpass,
            )
            .await
            .map(drop)
            .map_err(|e| e.to_string()),
            Err(e) => Err(e),
        };
        if let Err(error) = pushed {
            tracing::warn!(event = "dispatch.idle_push_failed", issue = %meta.key, error = %error, "the branch was not pushed; the work stays in the worktree");
            return Saved::Not;
        }
        if withheld > 0 {
            Saved::Partly(withheld)
        } else {
            Saved::All
        }
    }

    /// An idle worker at the usage limit was ended ([`super::Event::Limited`]): its work is on
    /// the branch, the slot and the lease are free, the agent is held off the issue until the
    /// reset and the issue goes back into the queue. Work that could not be saved is not sent
    /// elsewhere: the issue stalls with its work in the worktree here. `remote`: a satellite
    /// saved and delivered the work itself.
    pub(super) async fn limit_released(&self, meta: &Meta, until: Option<i64>, remote: bool) {
        if !remote {
            let saved = self.save_idle_work(meta, WIP_LIMIT).await;
            if saved != Saved::All {
                self.unsaved(meta, saved).await;
                return;
            }
        }
        let held = self
            .hub
            .hold_after_limit(&meta.key, meta.agent, until, super::now_secs());
        tracing::info!(event = "dispatch.worker_limit_released", issue = %meta.key, run_id = %meta.run_id, agent = ?meta.agent, reset = ?until, held_until = held, "idle at the usage limit: work saved to the branch, slot freed, the issue goes on later");
        self.end_run(meta, "limited");
        gitoodo_core::desktop_wait::clear(&self.state_dir, &meta.key);
        self.release_lease(&meta.key);
        self.flag_meta(meta, Flag::Requeue).await;
    }

    /// The worker of `meta` on `host` handed its issue back to wait for a shared resource someone
    /// else holds (`gitoodo worker needs --resource`) and its run ended: like a limit release,
    /// its work goes to the branch (a worker machine's worker pushed it itself), the slot and
    /// the lease are free, and the issue goes back into the queue, where no machine starts it
    /// before the pause is over ([`Hub::hold_for_resource`]). Never a failed attempt. Once the
    /// issue waited [`gitoodo_core::resource_wait::MAX_WAITS`] times it stalls instead, so the
    /// resolver and then a person look at it (a worker here is refused that wait beforehand).
    pub(super) async fn resource_wait_done(
        &self,
        meta: &Meta,
        host: &str,
        resource: &gitoodo_core::resource_wait::ResourceNeed,
    ) {
        if host == super::LOCAL {
            let saved = self.save_idle_work(meta, WIP_RESOURCE).await;
            if saved != Saved::All {
                self.unsaved(meta, saved).await;
                return;
            }
        }
        gitoodo_core::desktop_wait::clear(&self.state_dir, &meta.key);
        let Some(until) = self.hold_resource(&meta.key, resource) else {
            tracing::warn!(event = "dispatch.resource_waits_exhausted", issue = %meta.key, resource = %resource.name, waits = gitoodo_core::resource_wait::MAX_WAITS, "the issue waited for busy resources often enough; it stalls");
            self.hub.mark_wait_limit(meta, &resource.name);
            self.give_up_saying(
                meta,
                StallCause::NoResult,
                None,
                "the worker kept waiting for a busy resource",
            )
            .await;
            return;
        };
        tracing::info!(event = "dispatch.worker_resource_wait", issue = %meta.key, run_id = %meta.run_id, host = %self.machine_name(host), resource = %resource.name, minutes = ?resource.minutes, held_until = until, "the worker waits for a shared resource: work on the branch, slot freed, the issue goes on after the pause");
        self.end_run(meta, "needs_resource");
        self.release_lease(&meta.key);
        self.flag_meta(meta, Flag::Requeue).await;
    }

    /// A Pi worker trapped in repeated failed auto-compaction was ended: its work is saved to the
    /// branch, the slot and lease are freed, and the issue is requeued immediately so a fresh
    /// session starts at 0% context with the existing branch state.
    pub(super) async fn compaction_requeue(&self, meta: &Meta) {
        let saved = self.save_idle_work(meta, WIP_COMPACTION).await;
        if saved != Saved::All {
            self.unsaved(meta, saved).await;
            return;
        }
        tracing::warn!(
            event = "dispatch.worker_compaction_requeued",
            issue = %meta.key,
            run_id = %meta.run_id,
            agent = ?meta.agent,
            "Pi auto-compaction failed repeatedly: work saved to branch, requeuing fresh session"
        );
        self.end_run(meta, "compaction_failed");
        gitoodo_core::desktop_wait::clear(&self.state_dir, &meta.key);
        self.release_lease(&meta.key);
        self.flag_meta(meta, Flag::Requeue).await;
    }

    /// A worker reminded once ended its turn again without a result ([`super::Event::Idle`]):
    /// its work is on the branch and the issue stalls with "no result" instead of a restart that
    /// would sit idle the same way. `remote`: a satellite saved and delivered the work itself.
    /// `named`: the one issue the worker's last words named as blocking without recording it
    /// (whispaste #1791); recorded as the dependency, the issue waits for it like after
    /// `gitoodo worker blocked` instead of stalling.
    pub(super) async fn idle_done(&self, meta: &Meta, remote: bool, named: Option<u64>) {
        if !remote {
            let saved = self.save_idle_work(meta, WIP_IDLE).await;
            // Unless its screen or a refused delivery said more: did the run change anything?
            self.note_changes(meta).await;
            if saved != Saved::All {
                self.unsaved(meta, saved).await;
                return;
            }
        }
        gitoodo_core::desktop_wait::clear(&self.state_dir, &meta.key);
        if let Some(number) = named
            && self.record_named(meta, number).await
        {
            self.blocked_done(meta).await;
            return;
        }
        self.give_up_saying(
            meta,
            StallCause::NoResult,
            None,
            "the worker ended without a result",
        )
        .await;
    }

    /// Records issue `number` (of the same repository) as the dependency the worker of `meta`
    /// named in its last words, through the one shared way
    /// ([`gitoodo_core::orchestration::blocked::record_dependency`]). `true` when it is recorded
    /// and still open; a closed one, a refusal or a forge error leaves the stall as it was.
    pub(super) async fn record_named(&self, meta: &Meta, number: u64) -> bool {
        use gitoodo_core::orchestration::blocked::{self, Source};
        let Ok(config) = self.current_config() else {
            return false;
        };
        let target = match self.target_for(&config, &meta.account_id, &meta.repo).await {
            Ok(target) => target,
            Err(err) => {
                tracing::warn!(event = "dispatch.forge_unavailable", issue = %meta.key, error = %err, "forge target unavailable");
                return false;
            }
        };
        let refs = std::iter::once((target.repo.full_name.clone(), number)).collect();
        match blocked::record_dependency(
            target.adapter.as_ref(),
            &target.repo,
            meta.number,
            &refs,
            "",
            Source::WorkerText(&meta.worker),
            // The note is in the language on the forge for the issue (#1890).
            &|text: &str| config.forge_locale(&meta.account_id, &meta.repo, text),
        )
        .await
        {
            Ok(Ok(recorded)) => {
                tracing::info!(event = "dispatch.blocked_recorded", issue = %meta.key, waits_for = %blocked::list(&recorded.open, &target.repo), written = recorded.written, noted = recorded.noted, source = "worker_text", "dependency the worker named recorded; the issue waits for it");
                true
            }
            Ok(Err(refusal)) => {
                tracing::info!(event = "dispatch.blocked_refused", issue = %meta.key, reason = refusal.code(), source = "worker_text", "named dependency not recorded");
                false
            }
            Err(err) => {
                tracing::warn!(event = "dispatch.blocked_failed", issue = %meta.key, error = %err, "named dependency not recorded");
                false
            }
        }
    }

    /// The idle worker's work could not be saved to the branch, or only in part: the issue
    /// stalls, so no run elsewhere starts without it; "Solve" opens the worktree that holds it.
    async fn unsaved(&self, meta: &Meta, saved: Saved) {
        gitoodo_core::desktop_wait::clear(&self.state_dir, &meta.key);
        let why = match saved {
            Saved::Partly(n) => format!(
                "the worker ended without a result; its work is on the branch except {n} new file(s) named like secrets, which stay in its worktree"
            ),
            _ => "the worker ended without a result; its work could not be saved to the branch and stays in its worktree".to_owned(),
        };
        self.give_up_saying(meta, StallCause::NoResult, None, &why)
            .await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn git(dir: &Path, args: &[&str]) -> String {
        let out = std::process::Command::new("git")
            .arg("-C")
            .arg(dir)
            .args(args)
            .output()
            .unwrap();
        assert!(out.status.success(), "git {args:?}: {out:?}");
        String::from_utf8_lossy(&out.stdout).into_owned()
    }

    /// A repository on branch `work` with one commit.
    fn repo() -> tempfile::TempDir {
        let dir = tempfile::tempdir().unwrap();
        let repo = dir.path();
        git(repo, &["init", "-q", "-b", "work"]);
        git(repo, &["config", "user.name", "Test"]);
        git(repo, &["config", "user.email", "test@example.invalid"]);
        git(repo, &["config", "commit.gpgsign", "true"]);
        git(repo, &["config", "gpg.program", "false"]);
        std::fs::write(repo.join("a.txt"), "one").unwrap();
        git(repo, &["add", "-A"]);
        git(
            repo,
            &["-c", "commit.gpgsign=false", "commit", "-q", "-m", "start"],
        );
        dir
    }

    /// No work is lost when an idle worker ends: what was not committed becomes one `WIP:`
    /// commit with the given message (unsigned, even where signing is on), changed and small new
    /// files alike; a clean worktree gets none.
    #[tokio::test]
    async fn unfinished_work_is_committed_with_its_reason() {
        let dir = repo();
        let repo = dir.path();
        assert_eq!(
            commit_wip(repo, WIP_LIMIT, "work").await.unwrap(),
            Wip::default()
        );
        std::fs::write(repo.join("a.txt"), "two").unwrap();
        std::fs::create_dir(repo.join("src")).unwrap();
        std::fs::write(repo.join("src/b.rs"), "new").unwrap();
        assert!(commit_wip(repo, WIP_LIMIT, "work").await.unwrap().committed);
        assert!(git(repo, &["status", "--porcelain"]).trim().is_empty());
        assert_eq!(git(repo, &["log", "-1", "--format=%s"]).trim(), WIP_LIMIT);
        let files = git(repo, &["show", "--name-only", "--format=", "HEAD"]);
        assert!(files.contains("a.txt") && files.contains("src/b.rs"));
        assert!(WIP_IDLE.starts_with("WIP: "));
    }

    /// New files that may hold a secret stay in the worktree and are reported (the save is
    /// partial), large ones stay there too; source that merely has such a word in its name, and
    /// small data, goes in.
    #[tokio::test]
    async fn secrets_and_large_new_files_stay_out_of_the_commit() {
        let dir = repo();
        let repo = dir.path();
        let secrets = [
            ".env",
            ".env.local",
            "api_token.txt",
            "id_ed25519",
            "server.pem",
        ];
        for name in secrets {
            std::fs::write(repo.join(name), "secret").unwrap();
        }
        std::fs::write(repo.join("dump.bin"), vec![0_u8; 2 * 1024 * 1024]).unwrap();
        for name in ["notes.md", "tokenizer.rs", "password_reset.tsx", "app.log"] {
            std::fs::write(repo.join(name), "work").unwrap();
        }
        let wip = commit_wip(repo, WIP_IDLE, "work").await.unwrap();
        assert!(wip.committed);
        assert_eq!(wip.withheld, secrets.map(String::from).to_vec());
        let files = git(repo, &["show", "--name-only", "--format=", "HEAD"]);
        let mut files: Vec<&str> = files.lines().collect();
        files.sort_unstable();
        assert_eq!(
            files,
            ["app.log", "notes.md", "password_reset.tsx", "tokenizer.rs"]
        );
        let left = git(repo, &["status", "--porcelain"]);
        assert!(left.contains(".env") && left.contains("dump.bin"), "{left}");
        // Only those left: nothing to commit, still reported.
        let again = commit_wip(repo, WIP_IDLE, "work").await.unwrap();
        assert!(!again.committed && again.withheld.len() == secrets.len());
        assert!(secret_like("config/credentials.json") && secret_like("deploy/private.key"));
        assert!(!secret_like("src/main.rs") && !secret_like("src/auth/token_store.go"));
        assert!(secret_like("config/secrets.yaml") && !secret_like("data.db"));
    }

    /// A worktree on another branch, detached, or in the middle of a rebase or merge gets no
    /// commit: it would land on the wrong history.
    #[tokio::test]
    async fn no_commit_off_the_branch_or_during_a_git_operation() {
        let dir = repo();
        let repo = dir.path();
        std::fs::write(repo.join("a.txt"), "two").unwrap();
        let wrong = commit_wip(repo, WIP_IDLE, "other").await.unwrap_err();
        assert!(wrong.contains("not on other"), "{wrong}");
        std::fs::create_dir_all(repo.join(".git/rebase-merge")).unwrap();
        let busy = commit_wip(repo, WIP_IDLE, "work").await.unwrap_err();
        assert!(busy.contains("rebase-merge"), "{busy}");
        std::fs::remove_dir_all(repo.join(".git/rebase-merge")).unwrap();
        std::fs::write(repo.join(".git/MERGE_HEAD"), "x").unwrap();
        assert!(commit_wip(repo, WIP_IDLE, "work").await.is_err());
        std::fs::remove_file(repo.join(".git/MERGE_HEAD")).unwrap();
        let head = git(repo, &["rev-parse", "HEAD"]);
        git(repo, &["checkout", "-q", "--detach", head.trim()]);
        assert!(commit_wip(repo, WIP_IDLE, "work").await.is_err());
        assert_eq!(git(repo, &["log", "-1", "--format=%s"]).trim(), "start");
    }

    /// An agent released at its limit is held off the issue until the reset; with the reset
    /// unknown the pause grows with each release, so no loop starts it every few minutes.
    #[test]
    fn an_agent_released_at_its_limit_is_held_off_the_issue() {
        let (hub, _rx) = Hub::new(
            gitoodo_core::orchestration::dispatch::hang::HangPolicy {
                timeout_seconds: 600,
                max_restarts: 0,
            },
            super::super::Timing::PRODUCTION,
        );
        let now = 1_000_000;
        let (key, codex, claude) = ("a/o/r#1", AgentKind::Codex, AgentKind::ClaudeCode);
        assert_eq!(hub.held_agent(key, now), None);
        assert_eq!(
            hub.hold_after_limit(key, codex, Some(now + 86_400), now),
            now + 86_400
        );
        assert_eq!(hub.held_agent(key, now + 86_399), Some(codex));
        assert_eq!(hub.held_agent(key, now + 86_400), None);
        assert_eq!(hub.held_agent("a/o/r#2", now), None);
        let other = "a/o/r#3";
        let first = hub.hold_after_limit(other, claude, None, now);
        assert_eq!(first, now + HOLD_FIRST_SECS);
        let second = hub.hold_after_limit(other, claude, None, first);
        assert_eq!(second, first + 2 * HOLD_FIRST_SECS);
        let mut at = second;
        for _ in 0..10 {
            at = hub.hold_after_limit(other, claude, None, at);
        }
        assert_eq!(
            hub.hold_after_limit(other, claude, None, at),
            at + HOLD_MAX_SECS
        );
    }

    /// whispaste #2467: an issue whose worker waits for a busy resource is held off every machine
    /// for its pause and counts its waits; a restarted hub takes the saved holds back, so neither
    /// the pause nor the count is lost.
    #[test]
    fn an_issue_waiting_for_a_resource_is_held_also_after_a_restart() {
        use gitoodo_core::resource_wait::{self, MAX_WAITS, ResourceNeed};
        let hub = || {
            Hub::new(
                gitoodo_core::orchestration::dispatch::hang::HangPolicy {
                    timeout_seconds: 600,
                    max_restarts: 0,
                },
                super::super::Timing::PRODUCTION,
            )
            .0
        };
        let first = hub();
        let (now, key) = (1_000_000, "a/o/r#1");
        let lab = ResourceNeed {
            name: "test machine slot".into(),
            minutes: Some(90),
        };
        assert_eq!(first.resource_held(key, now), None);
        let (until, holds) = first.hold_for_resource(key, &lab, now).unwrap();
        assert_eq!(until, now + 90 * 60);
        assert_eq!(
            first.resource_held(key, now + 1).as_deref(),
            Some("test machine slot")
        );
        assert_eq!(first.resource_held("a/o/r#2", now), None);
        let dir = tempfile::tempdir().unwrap();
        resource_wait::save(dir.path(), &holds).unwrap();
        let second = hub();
        second.restore_resource_holds(resource_wait::load(dir.path(), now + 60));
        assert_eq!(
            second.resource_held(key, now + 60).as_deref(),
            Some("test machine slot")
        );
        assert_eq!(second.resource_waits(key, now + 60), 1);
        let mut at = until;
        for _ in 1..MAX_WAITS {
            at = second.hold_for_resource(key, &lab, at).unwrap().0;
        }
        assert!(second.hold_for_resource(key, &lab, at).is_none());
        // A person's answer to wait starts the count again and keeps the resource's name.
        assert_eq!(
            second.restart_resource_waits(key).as_deref(),
            Some("test machine slot")
        );
        assert_eq!(second.resource_waits(key, at), 0);
        assert!(second.hold_for_resource(key, &lab, at).is_some());
    }
}
