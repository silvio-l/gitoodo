//! The worker model per machine (`gitoodo_core::agent::machine_model`): a worker starts with a
//! model its machine's agent offers, and a worker whose agent refuses its model starts once more
//! on the same machine with that machine's fallback. Nobody is asked; a second refusal is a
//! visible fault of that machine. Documented in `docs/orchestrator/dispatcher.md` ("Worker model
//! per machine").

use super::{Dispatcher, Event, Hub, LOCAL, Meta, Running, now_secs};
use crate::pty_host::{SpawnSpec, mono_ms};
use gitoodo_core::agent::machine_model::{
    self as machine_model, AgentOffer, Machine, MachineModel, Pick, Refusals, Why,
};
use gitoodo_core::agent::worker as agent_worker;
use gitoodo_core::agent::{AgentKind, AgentStep, catalog};
use gitoodo_core::logging::run::{End, Outcome};
use gitoodo_core::orchestration::config::Config;
use gitoodo_core::orchestration::dispatch::fault::FaultKind;
use std::collections::BTreeMap;
use std::sync::{MutexGuard, PoisonError};

/// Ticks of silence (or a turn end) after which a local worker's screen is read for a model
/// refusal: the agent shows it at once and waits at its prompt.
pub(super) const LOOK_TICKS: u64 = 3;

/// Seconds of silence a worker machine reports before its worker's screen is read for one.
pub(super) const REMOTE_LOOK_SECS: u64 = 5;

/// The model state of the dispatcher: refusals per machine, the runs that fell back, the
/// last logged choice per machine and the settings' note.
#[derive(Debug, Default)]
pub(super) struct Watch {
    refusals: Refusals,
    /// Issue keys whose run started again with a fallback model, with when: a second refusal
    /// within [`machine_model::REFUSED_SECS`] is a fault, never a further fallback.
    fell_back: BTreeMap<String, i64>,
    /// Per remote run: its screen was read in this silence, and the silence last reported.
    looked: BTreeMap<String, (bool, u64)>,
    /// The choice last logged per machine and agent: `(model, why)`.
    logged: BTreeMap<MachineAgent, Logged>,
    /// Machines whose workers do not run the chosen model (`status.machine_models`).
    pub(super) notes: Vec<MachineModel>,
}

/// A machine and an agent's program name.
type MachineAgent = (String, &'static str);
/// A logged choice: the model (`None`: the default) and why it is not the chosen one.
type Logged = (Option<String>, Option<Why>);

impl Watch {
    /// Whether the screen of the remote run `key`, silent `silent` seconds there, is read now:
    /// once per silence of at least [`REMOTE_LOOK_SECS`].
    pub(super) fn remote_look(&mut self, key: &str, silent: u64) -> bool {
        let entry = self.looked.entry(key.to_owned()).or_insert((false, 0));
        if silent < entry.1 {
            // Output came in between: a new silence.
            entry.0 = false;
        }
        entry.1 = silent;
        if entry.0 || silent < REMOTE_LOOK_SECS {
            return false;
        }
        entry.0 = true;
        true
    }

    /// Forgets the looks of remote runs that no longer run.
    pub(super) fn keep_looks(&mut self, running: impl Fn(&str) -> bool) {
        self.looked.retain(|key, _| running(key));
    }

    /// Whether the run `key` already fell back lately; forgets old fallbacks.
    fn fell_back(&mut self, key: &str, now: i64) -> bool {
        self.fell_back
            .retain(|_, at| now - *at < machine_model::REFUSED_SECS);
        self.fell_back.contains_key(key)
    }

    /// Whether `(model, why)` is new for `host` and `agent` and should be logged: every change,
    /// but not a first choice that is the chosen model.
    fn log_due(&mut self, host: &str, agent: AgentKind, pick: &Pick) -> bool {
        let now = (pick.model.clone(), pick.why);
        match self
            .logged
            .insert((host.to_owned(), agent.program()), now.clone())
        {
            Some(before) => before != now,
            None => pick.why.is_some(),
        }
    }
}

impl Hub {
    pub(super) fn models(&self) -> MutexGuard<'_, Watch> {
        self.models.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Whether the local issue worker `run` shows its agent refusing its model: read once per
    /// silence of [`LOOK_TICKS`] or turn end, off its visible rows and its recent output.
    pub(super) fn model_refused_here(&self, run: &mut Running, tick_ms: u64) -> bool {
        if run.used_tool {
            return false;
        }
        // The agent's failed turn named the model or the request as refused (`dispatcher_hooks`).
        if run.hooks.fault == Some(super::hook_state::HookFault::Model) {
            return true;
        }
        let silent_since = run.worker.last_output_ms().max(run.last_hook_ms);
        if run.model_checked == silent_since {
            return false;
        }
        let silent = mono_ms().saturating_sub(silent_since);
        if !(run.turn_end.is_some() || run.info.idle || silent >= LOOK_TICKS * tick_ms) {
            return false;
        }
        run.model_checked = silent_since;
        let agent = run.meta.agent;
        if machine_model::screen_refusal(agent, &run.worker.screen_rows()) {
            return true;
        }
        let backlog = run.worker.subscribe().0;
        let tail = &backlog[backlog.len().saturating_sub(16 * 1024)..];
        machine_model::screen_refusal(agent, &gitoodo_core::stall::plain_text(tail))
    }

    /// Ends the local worker `key` whose agent refused its model and hands it to
    /// [`Dispatcher::model_refused`].
    pub(super) fn end_refused(&self, map: &mut BTreeMap<String, Running>, key: &str) {
        let Some(run) = map.remove(key) else {
            return;
        };
        tracing::warn!(
            event = "dispatch.model_refused",
            issue = %key,
            host = LOCAL,
            agent = run.meta.agent.program(),
            model = machine_model::model_of(&run.spec.args).unwrap_or("default"),
            "the agent refused its model; the worker ends and starts again"
        );
        run.scope.revoke();
        run.worker.kill();
        self.forget(&run.worker);
        let _ = self.events.send(Event::ModelRefused {
            host: LOCAL.to_owned(),
            meta: run.meta,
            spec: run.spec,
            restarts: run.info.restarts,
        });
    }
}

/// The CLI version this computer's model list came from, and its recommendation.
fn here_list() -> (Option<String>, Option<String>) {
    let Some(list) = catalog::codex_snapshot() else {
        return (None, None);
    };
    let builtin = gitoodo_core::agent::recommended(AgentKind::Codex, AgentStep::Orchestrator);
    (
        Some(catalog::version_number(&list.cli_version)).filter(|v| !v.is_empty()),
        builtin.and_then(|b| catalog::follow(&list.models, b)),
    )
}

impl Dispatcher {
    /// Select once for the issue, before building either a local or an SSH launch command.
    pub(super) fn issue_model_on(
        &self,
        meta: &Meta,
        place: &str,
    ) -> gitoodo_core::agent::issue_model::Choice {
        use gitoodo_core::agent::issue_model::{self, Fallback, Rule};
        let ai = self.ai_settings();
        let worker = agent_worker::model_for(meta.agent, &ai.models, AgentStep::Orchestrator);
        let table = ai.worker_model_rules();
        let offered = self
            .offer_on(place, meta.agent)
            .and_then(|o| o.models)
            .unwrap_or_else(|| gitoodo_core::triage::plan::models(meta.agent));
        let mut choice = issue_model::select(
            meta.agent,
            worker.as_deref(),
            table.get(meta.agent),
            &meta.model_labels,
            &offered,
        );
        let (picked, _) = self.pick_on(place, meta.agent, choice.model.as_deref());
        if let Some(why) = picked.why {
            let requested = choice.model.clone().unwrap_or_default();
            // A rule unavailable on the machine first falls back to the configured worker
            // model. Only if that too is unavailable does the machine's safety fallback apply.
            choice.model = self.model_on(place, meta.agent, worker);
            choice.fallback.get_or_insert(Fallback {
                requested,
                reason: why.as_str().into(),
            });
        }
        let (source, properties) = match &choice.rule {
            Rule::Default => ("default", None),
            Rule::Table { properties } => ("table", Some(properties)),
            Rule::Label { .. } => ("label", None),
        };
        tracing::info!(event = "dispatch.issue_model", issue = %meta.key, host = %place,
            agent = meta.agent.program(), model = choice.model.as_deref().unwrap_or("default"),
            rule = source, properties = ?properties, fallback = choice.fallback.as_ref().map(|f| f.reason.as_str()), "worker model selected");
        choice
    }

    /// What `place` reported for `kind` (`None`: this computer, an older build, no report yet).
    fn offer_on(&self, place: &str, kind: AgentKind) -> Option<AgentOffer> {
        if place == LOCAL {
            return None;
        }
        self.fleet
            .snapshot()
            .get(place)?
            .agents
            .as_ref()?
            .iter()
            .find(|o| o.agent == kind)
            .cloned()
    }

    /// The model a worker of `kind` runs at `place` when `chosen` is the configured one
    /// ([`machine_model::pick`]).
    pub(super) fn pick_on(
        &self,
        place: &str,
        kind: AgentKind,
        chosen: Option<&str>,
    ) -> (Pick, Option<String>) {
        let offer = self.offer_on(place, kind);
        let (list_version, recommended) = here_list();
        let machine = if place == LOCAL {
            Machine::Here {
                recommended: recommended.as_deref(),
            }
        } else {
            Machine::Worker(offer.as_ref())
        };
        let now = now_secs();
        let refusals = self.hub.models().refusals.clone();
        let picked =
            machine_model::pick(kind, chosen, list_version.as_deref(), machine, &|model| {
                refusals.refused(place, kind, model, now)
            });
        (picked, offer.and_then(|o| o.version))
    }

    /// The model a worker of `kind` starts with at `place` for the configured `chosen`; a
    /// changed choice is logged once (`dispatch.model_adjusted`).
    pub(super) fn model_on(
        &self,
        place: &str,
        kind: AgentKind,
        chosen: Option<String>,
    ) -> Option<String> {
        let (picked, version) = self.pick_on(place, kind, chosen.as_deref());
        if self.hub.models().log_due(place, kind, &picked) {
            tracing::info!(
                event = "dispatch.model_adjusted",
                host = %place,
                agent = kind.program(),
                chosen = chosen.as_deref().unwrap_or("default"),
                model = picked.model.as_deref().unwrap_or("default"),
                reason = picked.why.map_or("offered", Why::as_str),
                version = version.as_deref().unwrap_or("unknown"),
                "the worker model for this machine"
            );
        }
        picked.model
    }

    /// The settings' note (`status.machine_models`): every machine that may run an agent and
    /// whose workers do not run its chosen worker model, with what they run. A worker machine
    /// that reports the agent neither in its usage nor in its list (not installed there) is
    /// left out.
    pub(super) fn note_models(&self, config: &Config) {
        let ai = self.ai_settings();
        let fleet = self.fleet.snapshot();
        let mut notes = Vec::new();
        for kind in AgentKind::ALL {
            let Some(chosen) = agent_worker::model_for(kind, &ai.models, AgentStep::Orchestrator)
            else {
                continue;
            };
            let places = std::iter::once(LOCAL.to_owned()).chain(
                fleet
                    .iter()
                    .filter(|(name, facts)| {
                        config.host_allows_agent(name, kind)
                            && (facts.providers.iter().any(|p| p.agent == kind)
                                || facts
                                    .agents
                                    .as_ref()
                                    .is_some_and(|a| a.iter().any(|o| o.agent == kind)))
                    })
                    .map(|(name, _)| name.clone()),
            );
            for place in places {
                let (picked, version) = self.pick_on(&place, kind, Some(&chosen));
                let Some(why) = picked.why else {
                    continue;
                };
                notes.push(MachineModel {
                    host: self.machine_name(&place),
                    local: place == LOCAL,
                    agent: kind,
                    chosen: chosen.clone(),
                    uses: picked.model,
                    why,
                    version,
                });
            }
        }
        self.hub.models().notes = notes;
    }

    /// Reads the screens of the silent runs on worker machines (`looks`: host, issue key) for
    /// their agent refusing its model; each such run is ended there and handed to
    /// [`Self::model_refused`]. Returns the keys of those runs.
    pub(super) async fn remote_refusals(
        &self,
        fleet: &BTreeMap<String, crate::fleet::SatFacts>,
        looks: Vec<(String, String)>,
    ) -> Vec<String> {
        let mut refused = Vec::new();
        for (host, key) in looks {
            let Some(link) = fleet.get(&host).map(|f| f.link.clone()) else {
                continue;
            };
            let Some(screen) = super::hosts::remote_screen(&link, &key).await else {
                continue;
            };
            let taken = {
                let mut runs = self.remote_map();
                runs.get_mut(&key)
                    .filter(|r| !r.exited && r.host == host)
                    .filter(|r| machine_model::screen_refusal(r.meta.agent, &screen))
                    .map(|r| {
                        r.exited = true;
                        (r.meta.clone(), r.spec.clone(), r.restarts)
                    })
            };
            let Some((meta, spec, restarts)) = taken else {
                continue;
            };
            tracing::warn!(
                event = "dispatch.model_refused",
                issue = %key,
                host = %host,
                agent = meta.agent.program(),
                model = machine_model::model_of(&spec.args).unwrap_or("default"),
                "the agent refused its model; the worker ends and starts again"
            );
            let kill = gitoodo_core::dispatcher_rpc::Request::Kill { issue: key.clone() };
            let _ = gitoodo_core::satellite_client::call_once(&link, &kill).await;
            self.fleet.clear_silent(&host, &key);
            refused.push(key);
            let _ = self.hub.events.send(Event::ModelRefused {
                host,
                meta,
                spec,
                restarts,
            });
        }
        refused
    }

    /// Notes that the agent of `meta`'s run on `host` refused the model of `spec`.
    pub(super) fn note_refusal(&self, host: &str, meta: &Meta, spec: &SpawnSpec) {
        if let Some(model) = machine_model::model_of(&spec.args) {
            self.hub
                .models()
                .refusals
                .note(host, meta.agent, model, now_secs());
        }
    }

    /// The worker of `meta` on `host` ended because its agent refused its model (noted by
    /// [`Self::note_refusal`]): it starts once more there with that machine's fallback (its
    /// recommendation or the agent's own default), without counting as a restart and without a
    /// question. A run that already fell back, or ran the default, is that machine's fault.
    pub(super) async fn model_refused(
        &self,
        host: &str,
        meta: Meta,
        spec: SpawnSpec,
        restarts: u32,
    ) {
        match self.current_config() {
            Ok(config) => self.fall_back(&config, host, meta, spec, restarts).await,
            Err(error) => {
                self.machine_fault(&meta, host, FaultKind::StartFailed, &error, true)
                    .await;
            }
        }
    }

    /// [`Self::model_refused`] under `config`.
    pub(super) async fn fall_back(
        &self,
        config: &Config,
        host: &str,
        meta: Meta,
        spec: SpawnSpec,
        restarts: u32,
    ) {
        self.runs.close(
            "worker.run",
            &meta.run_id,
            End::failed(Outcome::Error, "model_refused", None),
        );
        // A run taken over without its start command cannot start again: it goes back into the
        // queue the usual way.
        if spec.program.is_empty() {
            self.requeue_unrestartable(&meta).await;
            return;
        }
        let refused = machine_model::model_of(&spec.args).map(str::to_owned);
        let again = self.hub.models().fell_back(&meta.key, now_secs());
        let Some(refused) = refused.filter(|_| !again) else {
            self.hub.models().fell_back.remove(&meta.key);
            let reason = format!(
                "{} on this machine refuses the worker model, its fallback included; choose another model in the settings or update the agent there",
                meta.agent.program()
            );
            tracing::warn!(event = "dispatch.model_fallback_failed", issue = %meta.key, host = %host, agent = meta.agent.program(), "the fallback model was refused too; the machine is paused for this");
            self.machine_fault(&meta, host, FaultKind::StartFailed, &reason, true)
                .await;
            return;
        };
        let choice = gitoodo_core::agent::issue_model::Choice::from_env(&spec.env);
        let worker = choice.as_ref().and_then(|_| {
            let ai = self.ai_settings();
            agent_worker::model_for(meta.agent, &ai.models, AgentStep::Orchestrator)
        });
        let (picked, _) = self.pick_on(host, meta.agent, worker.as_deref().or(Some(&refused)));
        let mut spec = SpawnSpec {
            args: machine_model::with_model(&spec.args, picked.model.as_deref()),
            ..spec
        };
        if let Some(mut choice) = choice {
            choice.fall_back(picked.model.clone(), "refused_by_agent");
            choice.write_env(&mut spec.env);
        }
        self.hub
            .models()
            .fell_back
            .insert(meta.key.clone(), now_secs());
        tracing::info!(
            event = "dispatch.model_fallback",
            issue = %meta.key,
            host = %host,
            agent = meta.agent.program(),
            refused = %refused,
            model = picked.model.as_deref().unwrap_or("default"),
            "the worker starts again on the same machine with its fallback model"
        );
        if let Some(run) = self.remote_map().get_mut(&meta.key) {
            run.spec = spec.clone();
        }
        // The restart is the fallback, not another attempt: the count stays.
        self.restart_or_stall(config, meta, spec, restarts.saturating_sub(1))
            .await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_remote_screen_is_read_once_per_silence() {
        let mut watch = Watch::default();
        assert!(!watch.remote_look("a/o/r#1", 2));
        assert!(watch.remote_look("a/o/r#1", 6));
        assert!(!watch.remote_look("a/o/r#1", 30));
        // It drew again and fell silent once more.
        assert!(!watch.remote_look("a/o/r#1", 1));
        assert!(watch.remote_look("a/o/r#1", 7));
        watch.keep_looks(|_| false);
        assert!(watch.looked.is_empty());
    }

    /// One fallback per run: the second refusal within the hold is no further fallback.
    #[test]
    fn a_run_falls_back_once() {
        let mut watch = Watch::default();
        assert!(!watch.fell_back("a/o/r#1", 100));
        watch.fell_back.insert("a/o/r#1".into(), 100);
        assert!(watch.fell_back("a/o/r#1", 200));
        assert!(!watch.fell_back("a/o/r#1", 100 + machine_model::REFUSED_SECS));
    }

    #[test]
    fn a_choice_is_logged_when_it_changes() {
        let mut watch = Watch::default();
        let chosen = Pick {
            model: Some("gpt-6.2-astra".into()),
            why: None,
        };
        let other = Pick {
            model: Some("gpt-6-astra".into()),
            why: Some(Why::NotOffered),
        };
        assert!(!watch.log_due("hpbox", AgentKind::Codex, &chosen));
        assert!(watch.log_due("hpbox", AgentKind::Codex, &other));
        assert!(!watch.log_due("hpbox", AgentKind::Codex, &other));
        assert!(watch.log_due("hpbox", AgentKind::Codex, &chosen));
        assert!(watch.log_due("ubu", AgentKind::Codex, &other));
    }
}
