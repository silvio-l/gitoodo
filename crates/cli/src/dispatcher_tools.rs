//! Commands a worker machine lacks (`gitoodo_core::machine_tools`,
//! `docs/orchestrator/satellites.md`): the dispatcher asks each machine which of the commands
//! the open issues and repositories need it has, keeps out of the host choice the machines that
//! lack what an issue's `tool:` labels name, and takes a worker's hand-back
//! (`gitoodo worker needs`): the issue gets the labels, the machine is marked, the repository
//! remembers the need, and the issue goes back into the queue.

use super::{Dispatcher, Hub, LOCAL, Meta, now_secs};
use gitoodo_core::dispatcher_rpc::ToolNeed;
use gitoodo_core::machine_tools::{self, Probe, State};
use gitoodo_core::orchestration::read_model::ReadModel;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::PoisonError;
use std::time::{Duration, Instant};

/// How often this computer is probed again for the same commands.
const LOCAL_PROBE_EVERY: Duration = Duration::from_secs(60);

/// What the dispatcher knows of the commands machines lack.
#[derive(Default)]
pub(super) struct Tools {
    /// The state file as last read or written.
    state: Option<State>,
    /// This computer's last probe, the names it asked and when.
    local: Option<(Probe, Instant)>,
    /// The person asked to check the machines again (`Request::RecheckTools`): the next round
    /// forgets the hand-back marks and probes this computer at once.
    recheck: bool,
    /// Hand-backs of running workers, by issue key, with the machine they ran on; taken when
    /// the run ends.
    pending: BTreeMap<String, (String, ToolNeed)>,
}

impl Hub {
    /// "Check the machines again" from the app: the next push round forgets the hand-back marks
    /// and probes this computer at once; worker machines answer with their next polls.
    pub fn recheck_tools(&self) {
        self.tools
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .recheck = true;
        tracing::info!(
            event = "dispatch.tools_recheck",
            "machines to be checked again for commands"
        );
    }

    /// A worker of `key` on `host` handed its issue back for commands missing there; the
    /// dispatcher takes it up once the run ended ([`Dispatcher::take_tool_need`]).
    pub fn note_tool_need(&self, key: &str, host: &str, need: ToolNeed) {
        self.tools
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .pending
            .insert(key.to_owned(), (host.to_owned(), need));
    }
}

/// The commands the ready issues' `tool:` labels name, and those the repositories needed.
fn wanted(model: &ReadModel, state: &State) -> Vec<String> {
    let mut names: BTreeSet<String> = state.all_needed();
    for repo in model.repos.iter().filter(|r| r.state.dispatches()) {
        for issue in repo.issues.iter().filter(|i| i.startable()) {
            names.extend(machine_tools::from_labels(&issue.labels));
        }
    }
    names.into_iter().collect()
}

impl Dispatcher {
    fn tools_state(&self, tools: &mut Tools) -> State {
        tools
            .state
            .get_or_insert_with(|| State::load(&self.state_dir))
            .clone()
    }

    /// Before a push round: asks this computer (at most every minute, or at once for new names)
    /// and, with their next polls, the worker machines which commands they have of those the
    /// ready issues and the repositories need; folds the answers into the hand-backs.
    pub(super) async fn refresh_tools(&self, model: &ReadModel) {
        let (names, local_due) = {
            let mut tools = self
                .hub
                .tools
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            let mut state = self.tools_state(&mut tools);
            let recheck = std::mem::take(&mut tools.recheck);
            if recheck && state.forget_marks() {
                if let Err(err) = state.save(&self.state_dir) {
                    tracing::warn!(event = "dispatch.tools_unwritable", error = %err, "machine tools file not writable");
                }
                tools.state = Some(state.clone());
            }
            let names = wanted(model, &state);
            let due = !names.is_empty()
                && (recheck
                    || tools.local.as_ref().is_none_or(|(probe, at)| {
                        at.elapsed() >= LOCAL_PROBE_EVERY
                            || probe.asked != names.iter().cloned().collect()
                    }));
            if names.is_empty() {
                tools.local = None;
            }
            (names, due)
        };
        self.fleet.set_tool_names(names.clone());
        if local_due {
            let asked = names.clone();
            if let Ok(found) =
                tokio::task::spawn_blocking(move || machine_tools::probe(&asked)).await
            {
                self.hub
                    .tools
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .local = Some((Probe::new(&names, &found), Instant::now()));
            }
        }
        let fleet = self.fleet.snapshot();
        let mut tools = self
            .hub
            .tools
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        let mut state = self.tools_state(&mut tools);
        let now = now_secs();
        let mut changed = state.expire(now);
        if let Some((probe, _)) = &tools.local {
            changed |= state.probed(LOCAL, probe, now);
        }
        for (host, facts) in &fleet {
            if let Some(probe) = &facts.tools {
                changed |= state.probed(host, probe, now);
            }
        }
        if changed && let Err(err) = state.save(&self.state_dir) {
            tracing::warn!(event = "dispatch.tools_unwritable", error = %err, "machine tools file not writable");
        }
        tools.state = Some(state);
    }

    /// The commands `host` lacks as far as is known (its last probe and live hand-backs).
    pub(super) fn lacks_on(&self, host: &str, probe: Option<&Probe>) -> BTreeSet<String> {
        let mut tools = self
            .hub
            .tools
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        let state = self.tools_state(&mut tools);
        let probe = if host == LOCAL {
            tools.local.as_ref().map(|(p, _)| p.clone())
        } else {
            probe.cloned()
        };
        machine_tools::lacking(&state, probe.as_ref(), host, now_secs())
    }

    /// The commands `host` lacks, for the classifier's issue choice there.
    pub(super) fn lacks_of(&self, host: &str) -> Vec<String> {
        let probe = (host != LOCAL)
            .then(|| self.fleet.snapshot().remove(host).and_then(|f| f.tools))
            .flatten();
        self.lacks_on(host, probe.as_ref()).into_iter().collect()
    }

    /// The commands the workers of `account/repo` needed before (a preference of the host
    /// choice).
    pub(super) fn tools_needed_by(&self, account: &str, repo: &str) -> Vec<String> {
        let mut tools = self
            .hub
            .tools
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        self.tools_state(&mut tools)
            .needed_by(&format!("{account}/{repo}"))
            .to_vec()
    }

    /// The commands an earlier worker on `host` said were missing although the probe there finds
    /// them, with where they are when that is this computer (`machine_tools::State::hints_for`):
    /// the next worker there is told.
    pub(super) fn tool_hints(&self, host: &str) -> Vec<(String, Option<String>)> {
        let hinted = {
            let mut tools = self
                .hub
                .tools
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            self.tools_state(&mut tools).hints_for(host, now_secs())
        };
        hinted
            .into_iter()
            .map(|tool| {
                let at = (host == LOCAL)
                    .then(|| machine_tools::locate(&tool))
                    .flatten()
                    .map(|p| p.display().to_string());
                (tool, at)
            })
            .collect()
    }

    /// The commands of `tools` that are there but did not work for a worker that was told so.
    pub(super) fn unusable_tools(&self, tools: &[String]) -> Vec<String> {
        let mut state = self
            .hub
            .tools
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        self.tools_state(&mut state).unusable(tools, now_secs())
    }

    /// The hand-back of `meta`'s run, if its worker made one: taken, so it counts once.
    pub(super) fn take_tool_need(&self, meta: &Meta) -> Option<(String, ToolNeed)> {
        self.hub
            .tools
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .pending
            .remove(&meta.key)
    }

    /// Whether some machine is known to have every command of `tools`: this computer (probed
    /// afresh) or a worker machine whose last probe found it.
    async fn someone_has(&self, tools: &[String]) -> bool {
        let asked = tools.to_vec();
        let here = tokio::task::spawn_blocking(move || machine_tools::probe(&asked))
            .await
            .unwrap_or_default();
        let fleet = self.fleet.snapshot();
        tools.iter().all(|tool| {
            here.contains(tool)
                || fleet
                    .values()
                    .any(|f| f.tools.as_ref().and_then(|p| p.has(tool)) == Some(true))
        })
    }

    /// Takes up a hand-back once its run ended and returns the run's result.
    ///
    /// - Local files only this computer has (`--data`), or commands no machine is known to have,
    ///   from a worker machine: the issue goes to this computer (`host:` label), where the
    ///   person's files and setup are, and gets no `tool:` label (`needs_data`, `needs_here`). A
    ///   missing data folder must never become a command that blocks the issue.
    /// - Test desktops a worker machine cannot reach (`--desktop`): the issue goes to this
    ///   computer (`host:` label), which reaches every test desktop over SSH, and goes on there
    ///   from its branch (`needs_desktop`). The `host:` label keeps it from going back to a worker
    ///   machine, which reaches only its own desktop.
    /// - Otherwise `tool:<name>` labels on the issue (so it only goes to a machine that has the
    ///   commands), a mark on `host`, and the need remembered for the repository
    ///   (`needs_tools`). A forge that refuses the labels leaves the mark and the preference.
    pub(super) async fn record_tool_need(
        &self,
        meta: &Meta,
        host: &str,
        need: &ToolNeed,
    ) -> &'static str {
        // Its next start waits while no desktop of that system works, and starts by itself
        // once a check passes (a down Windows session, a missing permission).
        if !need.desktops.is_empty()
            && let Ok(config) = self.current_config()
        {
            self.note_desktop_hand_back(&config, &meta.key, &need.desktops);
        }
        // A command that only fetched the repository's checkout files is no command to wait
        // for: the next start has them in place (once per issue and dispatcher run).
        if need.data.is_empty()
            && need.desktops.is_empty()
            && let Ok(config) = self.current_config()
            && let Some(dests) = self
                .checkout_covers(&config, meta, &need.tools, &need.reason)
                .await
            && self.checkout_once(&format!("requeue\u{1f}{}", meta.key))
        {
            tracing::info!(event = "dispatch.needs_checkout_files", issue = %meta.key, host = %self.machine_name(host), tools = ?need.tools, files = %dests.join(","), "the worker asked for a command that only fetches checkout files; the issue starts again with them in place instead of waiting for a machine");
            return "needs_checkout_files";
        }
        let to_main = host != LOCAL && (main_only(need) || !self.someone_has(&need.tools).await);
        if to_main {
            let machine = self.machine_name(LOCAL);
            let what = need_result(need);
            let Some(number) = meta.work().issue_number() else {
                return what;
            };
            let labelled = match self.current_config() {
                Ok(config) => match self.target_for(&config, &meta.account_id, &meta.repo).await {
                    Ok(target) => gitoodo_core::orchestration::needs::apply(
                        target.adapter.as_ref(),
                        &config.profile,
                        &meta.repo,
                        number,
                        &gitoodo_core::orchestration::needs::Action::UseHost {
                            name: machine.clone(),
                        },
                    )
                    .await
                    .map(drop)
                    .map_err(|e| e.to_string()),
                    Err(err) => Err(err),
                },
                Err(err) => Err(err),
            };
            match labelled {
                Ok(()) => {
                    tracing::info!(event = "dispatch.needs_main_host", issue = %meta.key, host = %self.machine_name(host), to = %machine, tools = ?need.tools, data = ?need.data, desktops = ?need.desktops, reason = %need.reason, "the issue goes to this computer, which has the local files, the person's setup and every test desktop");
                }
                Err(err) => {
                    tracing::warn!(event = "dispatch.needs_label_failed", issue = %meta.key, to = %machine, error = %err, "the issue's host label was not set");
                }
            }
            return what;
        }
        if need.tools.is_empty() {
            // `--data` and `--desktop` from a worker here were answered in place and never end
            // a run; nothing to label.
            return need_result(need);
        }
        let repo = format!("{}/{}", meta.account_id, meta.repo);
        let machine = self.machine_name(host);
        // The worker's word is checked first: here by a fresh probe over the folders of the
        // worker's own `PATH`, on a worker machine by its last probe.
        let fresh = if host == LOCAL {
            let asked = need.tools.clone();
            tokio::task::spawn_blocking(move || {
                let found = machine_tools::probe(&asked);
                Probe::new(&asked, &found)
            })
            .await
            .ok()
        } else {
            None
        };
        let present = {
            let mut tools = self
                .hub
                .tools
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            let mut state = self.tools_state(&mut tools);
            let probe = if host == LOCAL {
                fresh.or_else(|| tools.local.as_ref().map(|(p, _)| p.clone()))
            } else {
                self.fleet
                    .snapshot()
                    .get(host)
                    .and_then(|f| f.tools.clone())
            };
            let present = state.hand_back(
                host,
                &repo,
                &need.tools,
                probe.as_ref(),
                &need.reason,
                now_secs(),
            );
            if let Err(err) = state.save(&self.state_dir) {
                tracing::warn!(event = "dispatch.tools_unwritable", error = %err, "machine tools file not writable");
            }
            tools.state = Some(state);
            present
        };
        if !present.is_empty() {
            tracing::info!(event = "dispatch.tools_present", issue = %meta.key, host = %machine, tools = ?present, reason = %need.reason, "the worker reported commands missing that are there; the machine is not marked and the next worker there is told where they are");
        }
        let Some(number) = meta.work().issue_number() else {
            return need_result(need);
        };
        let labelled = match self.current_config() {
            Ok(config) => match self.target_for(&config, &meta.account_id, &meta.repo).await {
                Ok(target) => gitoodo_core::orchestration::needs::apply(
                    target.adapter.as_ref(),
                    &config.profile,
                    &meta.repo,
                    number,
                    &gitoodo_core::orchestration::needs::Action::NeedTools {
                        tools: need.tools.clone(),
                    },
                )
                .await
                .map(|_| ())
                .map_err(|e| e.to_string()),
                Err(err) => Err(err),
            },
            Err(err) => Err(err),
        };
        match labelled {
            Ok(()) => {
                tracing::info!(event = "dispatch.tools_needed", issue = %meta.key, host = %machine, tools = ?need.tools, reason = %need.reason, "the issue goes to a machine that has the commands its worker needs");
            }
            Err(err) => {
                tracing::warn!(event = "dispatch.tools_label_failed", issue = %meta.key, host = %machine, tools = ?need.tools, error = %err, "the issue's tool labels were not set; the machine stays marked");
            }
        }
        "needs_tools"
    }
}

/// Whether a hand-back from a worker machine goes to the main host whatever the machines have:
/// for test desktops or local files only it has, or without a command named (an older worker
/// machine's hand-back for something this version does not know).
fn main_only(need: &ToolNeed) -> bool {
    !need.data.is_empty() || !need.desktops.is_empty() || need.tools.is_empty()
}

/// The run's result for a hand-back to the main host: for test desktops (`needs_desktop`), local
/// files (`needs_data`) or commands no machine is known to have (`needs_here`).
fn need_result(need: &ToolNeed) -> &'static str {
    if !need.desktops.is_empty() {
        "needs_desktop"
    } else if !need.data.is_empty() {
        "needs_data"
    } else {
        "needs_here"
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_hand_back_for_a_desktop_has_its_own_result() {
        let need = |tools: &[&str], data: &[&str], desktops: &[&str]| ToolNeed {
            tools: tools.iter().map(|s| (*s).to_owned()).collect(),
            reason: String::new(),
            data: data.iter().map(|s| (*s).to_owned()).collect(),
            desktops: desktops.iter().map(|s| (*s).to_owned()).collect(),
            resource: None,
        };
        let desktop = need(&[], &[], &["hpbox"]);
        assert!(main_only(&desktop));
        assert_eq!(need_result(&desktop), "needs_desktop");
        assert!(!main_only(&need(&["labctl"], &[], &[])));
        // The issue is pinned to the main host: its `host:` label replaces the worker machine's,
        // so it does not go back to a worker machine that reaches only its own desktop.
        let profile = gitoodo_core::orchestration::config::Profile::default();
        let labels = ["ready".to_owned(), "host:macbook-setup".to_owned()];
        let change = gitoodo_core::orchestration::needs::change(
            &labels,
            &profile,
            &gitoodo_core::orchestration::needs::Action::UseHost {
                name: "studio".into(),
            },
        )
        .unwrap();
        assert_eq!(change.add, ["host:studio"]);
        assert_eq!(change.remove, ["host:macbook-setup"]);
        // An older main host reads no `desktops`: neither commands nor data, so it sends the
        // issue to itself as well.
        let text = serde_json::to_string(&desktop).unwrap();
        let older: serde_json::Value = serde_json::from_str(&text).unwrap();
        assert_eq!(older["tools"], serde_json::json!([]));
        assert!(older.get("data").is_none());
        assert_eq!(need_result(&need(&[], &["a/b"], &[])), "needs_data");
        assert_eq!(need_result(&need(&["x"], &[], &[])), "needs_here");
    }

    #[test]
    fn the_probe_asks_for_what_ready_issues_and_repositories_need() {
        let model: ReadModel = serde_json::from_value(serde_json::json!({
            "polled_at": null,
            "repos": []
        }))
        .unwrap();
        let mut state = State::default();
        assert!(wanted(&model, &state).is_empty());
        state.hand_back("mb", "a/o/r", &["labctl".to_owned()], None, "", 1);
        assert_eq!(wanted(&model, &state), ["labctl"]);
    }
}
