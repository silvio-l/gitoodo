//! The release focus for restarts (`docs/orchestrator/release.md`, "Release focus"): a worker
//! that runs outside the focus may finish its current run, but every start after its run ended
//! is a new start and passes the focus like a claim. That covers the restart after an end
//! without a result (a crash, a hang, a host that went away, a review round, failed checks),
//! the restart that waited for a host or a slot, the run a new dispatcher takes over, the
//! resume after a worker machine's update, after its sign-in screen and at another account's
//! limit. An issue the focus leaves out is not started again: its restart waits among the
//! deferred restarts without a slot, its lease, branch, worktree and pull request stay as they
//! are and its labels unchanged, until the focus lets it in (the release is closed, the person
//! chooses "All issues", it joins the release, or the overflow option lets it in), logged once
//! as `dispatch.restart_held` (`reason = outside_focus`).
//!
//! The focus comes from the read model each dispatch round reads (`outside_focus`, which
//! counts the overflow option as let in, `Focus::admits_restart`); before the first round, from
//! the model the classifier kept for the next start. Without either, a restart goes on as
//! before. The resolver of stuck issues runs in a system slot and is not held.

use super::{Dispatcher, Meta, SpawnSpec};
use gitoodo_core::orchestration::read_model::ReadModel;
use std::collections::{BTreeSet, HashMap};
use std::path::Path;
use std::sync::{Mutex, PoisonError};

/// Logs `dispatch.focus_held` for each dispatching repository of `model` whose release focus
/// holds `ready` issues back, so the waiting shows; once per dispatch round.
pub(super) fn log_held(model: &ReadModel) {
    for repo in model.repos.iter().filter(|r| r.state.dispatches()) {
        if let Some((release, held)) = repo.focus_held() {
            tracing::info!(event = "dispatch.focus_held", repo = %repo.full_name, account = %repo.account_id, release, held = held.len(), "ready issues wait outside the release focus");
        }
    }
}

/// The classifier's kept model in the state folder (`classifier::KEPT_MODEL_FILE`).
const KEPT_MODEL_FILE: &str = "dispatch-model.json";

/// Why a restart waits; the `reason` of `dispatch.restart_held`.
pub(super) const OUTSIDE_FOCUS: &str = "outside_focus";

/// The issues outside the release focus, as last read, and the restarts held for it.
#[derive(Default)]
pub(super) struct Holds {
    /// `account/owner/repo` -> the numbers its focus leaves out; `None` until a model was read.
    outside: Mutex<Option<HashMap<String, BTreeSet<u64>>>>,
    /// Issue keys whose restart waits for the focus (logged once each).
    held: Mutex<BTreeSet<String>>,
}

impl Holds {
    /// Notes which issues the focus of each repository in `model` leaves out.
    pub(super) fn note(&self, model: &ReadModel) {
        *self.outside.lock().unwrap_or_else(PoisonError::into_inner) = Some(outside_of(model));
    }

    /// Whether the focus leaves the issue `number` of `account`/`repo` out; before any model
    /// was noted, the kept one in `state_dir` decides; without one, nothing is left out.
    fn leaves_out(&self, state_dir: &Path, account: &str, repo: &str, number: u64) -> bool {
        let mut outside = self.outside.lock().unwrap_or_else(PoisonError::into_inner);
        if outside.is_none() {
            *outside = kept(state_dir).map(|m| outside_of(&m));
        }
        outside
            .as_ref()
            .and_then(|o| o.get(&format!("{account}/{repo}")))
            .is_some_and(|numbers| numbers.contains(&number))
    }

    /// Notes `key` as held; `true` the first time (then the hold is logged).
    fn hold(&self, key: &str) -> bool {
        self.held
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(key.to_owned())
    }

    /// Notes that the focus of `repo` (`account/owner/repo`) leaves out `numbers` (the Unix tests).
    #[cfg(all(test, unix))]
    pub(super) fn leave_out(&self, repo: &str, numbers: &[u64]) {
        let mut outside = self.outside.lock().unwrap_or_else(PoisonError::into_inner);
        outside
            .get_or_insert_with(HashMap::new)
            .insert(repo.to_owned(), numbers.iter().copied().collect());
    }

    /// Forgets the hold of `key`: the focus lets it in again.
    fn release(&self, key: &str) -> bool {
        self.held
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .remove(key)
    }
}

fn outside_of(model: &ReadModel) -> HashMap<String, BTreeSet<u64>> {
    model
        .repos
        .iter()
        .map(|repo| {
            (
                format!("{}/{}", repo.account_id, repo.full_name),
                repo.issues
                    .iter()
                    .filter(|i| i.outside_focus)
                    .map(|i| i.number)
                    .collect(),
            )
        })
        .collect()
}

fn kept(state_dir: &Path) -> Option<ReadModel> {
    let text = std::fs::read_to_string(state_dir.join(KEPT_MODEL_FILE)).ok()?;
    serde_json::from_str(&text).ok()
}

impl Dispatcher {
    /// Whether the restart of `meta`'s worker waits for the release focus (module docs). The
    /// resolver's runs never do.
    pub(super) fn restart_outside_focus(&self, meta: &Meta) -> bool {
        let out = !self.is_resolver(meta)
            && meta.work().issue_number().is_some_and(|number| {
                self.focus
                    .leaves_out(&self.state_dir, &meta.account_id, &meta.repo, number)
            });
        if !out && self.focus.release(&meta.key) {
            tracing::info!(event = "dispatch.restart_admitted", issue = %meta.key, "the release focus lets the issue in again; its worker starts again");
        }
        out
    }

    /// Holds the restart of `meta` for the release focus: among the deferred restarts, without
    /// a slot, its lease kept, until the focus lets it in (`retry_deferred`).
    pub(super) fn hold_for_focus(&self, meta: Meta, spec: SpawnSpec, restarts: u32) {
        if self.focus.hold(&meta.key) {
            tracing::info!(event = "dispatch.restart_held", issue = %meta.key, reason = OUTSIDE_FOCUS, "the worker ended outside the release focus; it does not start again, the issue waits");
        }
        self.deferred
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push((meta, spec, restarts));
    }

    /// Whether `key`'s restart is held for the focus right now (the Unix tests).
    #[cfg(all(test, unix))]
    pub(super) fn held_for_focus(&self, key: &str) -> bool {
        self.focus
            .held
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .contains(key)
    }
}

#[cfg(test)]
#[cfg(unix)]
mod tests {
    use super::super::tests::{bare_dispatcher, fast, meta, sh};
    use super::*;
    use gitoodo_core::agent::AgentKind;
    use gitoodo_core::orchestration::config::{Config, RepoState};
    use gitoodo_core::orchestration::read_model::{IssueModel, Readiness, RepoModel};

    /// The read model of `a`/`o/r` with issues 1 to 3, those in `outside` outside the focus.
    fn model(outside: &[u64]) -> ReadModel {
        let issue = |number: u64| IssueModel {
            number,
            title: "t".into(),
            html_url: String::new(),
            labels: vec![],
            readiness: Readiness::InProgress,
            dependencies: vec![],
            cycle: false,
            cycle_parts: Vec::new(),
            score: 0,
            milestone: None,
            boosted: false,
            reason: None,
            author: None,
            lease: None,
            host_wait: None,
            desktop_wait: None,
            overlap_wait: None,
            resource_wait: None,
            desktop_moved: None,
            emergency_stop: None,
            stall: None,
            resolver: None,
            passing: false,
            resolved_by: None,
            triage_waiting: None,
            pull: None,
            ready: None,
            release: None,
            next_release: false,
            release_title: None,
            created_at: None,
            outside_focus: outside.contains(&number),
        };
        let mut repo: RepoModel = serde_json::from_value(serde_json::json!({
            "account_id": "a", "full_name": "o/r", "state": "active", "issues": []
        }))
        .unwrap();
        repo.issues = (1..=3).map(issue).collect();
        ReadModel {
            release_only: Vec::new(),
            polled_at: None,
            repos: vec![repo],
        }
    }

    fn deferred(d: &Dispatcher) -> Vec<(String, u32)> {
        d.deferred
            .lock()
            .unwrap()
            .iter()
            .map(|(m, _, r)| (m.key.clone(), *r))
            .collect()
    }

    /// whispaste #1843: a worker outside the focus ended (code 143) and was started again. Its
    /// restart is a new start: it waits without a slot, its lease and count kept, round after
    /// round, and starts again once the focus lets the issue in. Other issues restart as before.
    #[tokio::test]
    async fn a_restart_outside_the_focus_waits_until_the_focus_lets_it_in() {
        let dir = tempfile::tempdir().unwrap();
        let (hub, _rx) = fast(6000, 3);
        let d = bare_dispatcher(dir.path(), hub);
        let config = Config::default();
        config.save(&d.config_dir).unwrap();
        d.focus.note(&model(&[1]));
        let key = "a/o/r#1";
        d.restart_or_stall(&config, meta(key), sh("sleep 30"), 1)
            .await;
        assert!(!d.hub.is_running(key));
        assert!(d.held_for_focus(key));
        assert_eq!(deferred(&d), [(key.to_owned(), 1)]);
        assert!(d.has_active_work(key), "its worktree and lease stay");
        assert!(d.requeue.lock().unwrap().is_empty());
        d.retry_deferred().await;
        assert!(!d.hub.is_running(key));
        assert_eq!(deferred(&d), [(key.to_owned(), 1)]);

        // Inside the focus (another issue): no hold.
        let other = Meta {
            number: 2,
            ..meta("a/o/r#2")
        };
        assert!(!d.restart_outside_focus(&other));

        // The focus lets it in (the release closed, it joined it, or the overflow option):
        // the restart goes on, counted.
        d.focus.note(&model(&[]));
        d.retry_deferred().await;
        assert!(!d.held_for_focus(key));
        assert!(deferred(&d).is_empty(), "{:?}", deferred(&d));
        assert!(d.hub.is_running(key));
        assert_eq!(
            d.hub
                .list()
                .into_iter()
                .find(|w| w.issue == key)
                .unwrap()
                .restarts,
            2
        );
        d.hub.kill_all();
    }

    /// #2992: each round names, per repository, the release and how many `ready` issues wait
    /// for it; nothing when none does, and nothing for a repository whose autopilot is off.
    #[test]
    fn a_round_logs_the_ready_issues_the_focus_holds_back() {
        let mut waiting = model(&[1, 2]);
        let repo = &mut waiting.repos[0];
        repo.release.focus.title = Some("0.1.0".into());
        repo.issues[0].readiness = Readiness::Ready;
        repo.issues[2].readiness = Readiness::Ready;
        let mut paused = repo.clone();
        paused.full_name = "o/paused".into();
        paused.state = RepoState::Paused;
        waiting.repos.push(paused);
        let lines = gitoodo_core::logging::capture_json("dispatcher", || log_held(&waiting));
        assert_eq!(lines.len(), 1, "{lines:?}");
        assert_eq!(lines[0]["event"], "dispatch.focus_held");
        assert_eq!(lines[0]["ctx"]["repo"], "o/r");
        assert_eq!(lines[0]["ctx"]["release"], "0.1.0");
        assert_eq!(lines[0]["ctx"]["held"], 1);

        let none = model(&[1]);
        let lines = gitoodo_core::logging::capture_json("dispatcher", || log_held(&none));
        assert!(lines.is_empty(), "{lines:?}");
    }

    /// Before its first round the dispatcher reads the model the classifier kept; without one
    /// it holds nothing.
    #[test]
    fn before_the_first_round_the_kept_model_decides() {
        let dir = tempfile::tempdir().unwrap();
        let (hub, _rx) = fast(6000, 1);
        let d = bare_dispatcher(dir.path(), hub);
        let key = meta("a/o/r#1");
        let fresh = bare_dispatcher(dir.path(), fast(6000, 1).0);
        assert!(!fresh.restart_outside_focus(&key));
        std::fs::write(
            d.state_dir.join(KEPT_MODEL_FILE),
            serde_json::to_vec(&model(&[1])).unwrap(),
        )
        .unwrap();
        assert!(d.restart_outside_focus(&key));
        // The round's own model replaces it.
        d.focus.note(&model(&[]));
        assert!(!d.restart_outside_focus(&key));
    }

    /// A resume is a new start too: after a worker machine's update or its sign-in screen, the
    /// run outside the focus waits among the deferred restarts instead of being resumed there.
    #[tokio::test]
    async fn a_resume_outside_the_focus_waits() {
        let dir = tempfile::tempdir().unwrap();
        let (hub, _rx) = fast(6000, 3);
        let d = bare_dispatcher(dir.path(), hub);
        d.focus.leave_out("a/o/r", &[1]);
        let key = "a/o/r#1";
        d.restart_remote("sat", &meta(key), sh("true"), 2, true)
            .await;
        assert!(d.held_for_focus(key));
        assert_eq!(deferred(&d), [(key.to_owned(), 2)]);
    }

    /// A worker paused at its account's limit on a worker machine is resumed with this
    /// computer's free account (#1274) only inside the focus; outside it, it is not ended and
    /// started again: its run ends where it is.
    #[tokio::test]
    async fn a_limited_worker_outside_the_focus_is_not_resumed_with_another_account() {
        let dir = tempfile::tempdir().unwrap();
        let (hub, _rx) = fast(6000, 3);
        let d = bare_dispatcher(dir.path(), hub);
        d.focus.leave_out("a/o/r", &[1]);
        let key = "a/o/r#1";
        d.remote_map().insert(
            key.to_owned(),
            super::super::RemoteRun {
                host: "sat".into(),
                meta: meta(key),
                spec: sh("true"),
                cwd: "~/wt".into(),
                restarts: 0,
                exited: false,
                started_at: 0,
                adopted_at: 0,
            },
        );
        d.fleet.set_for_test(
            "sat",
            crate::fleet::SatFacts {
                online: true,
                issues: std::iter::once(key.to_owned()).collect(),
                workers: std::iter::once((
                    key.to_owned(),
                    super::super::resume_runs::tests::info(key, true, false),
                ))
                .collect(),
                ..crate::fleet::SatFacts::default()
            },
        );
        d.restart_remote_limited("sat", AgentKind::ClaudeCode).await;
        assert!(!d.remote_map()[key].exited, "not ended");
        assert!(deferred(&d).is_empty());
        assert!(!d.held_for_focus(key));
    }
}
