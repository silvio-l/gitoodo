//! What the dispatcher's own runs used, for the API-key budget (#1713,
//! `gitoodo_core::agent_spend`): at the end of each local run, and every [`SWEEP_MS`] for the
//! runs still going, the tokens are read from the agent's session log in the run's worktree and
//! kept in `agent-spend.json`, with the cost Claude Code's status line reported. Reading and
//! writing happen off the main loop; a failure only leaves the figure out.
//!
//! Workers on satellites (#1859): their logs stay there, so each satellite reads them with the
//! same readers and hands the readings over with its report (`satellite_spend.rs`). They are
//! recorded here with the machine's name and the billing of its login, only those of this main
//! host's own runs; the satellites' billing per agent goes into the ledger's `machines`, and one
//! that reports none (an older build) is kept without, so the app can say its spend is missing.

use super::{Dispatcher, Hub, Meta};
use gitoodo_core::agent::AgentKind;
use gitoodo_core::agent::cleanup::Homes;
use gitoodo_core::agent_spend::{self, CostTrack, MachineBilling, RunSpend, budget};
use gitoodo_core::dispatcher_rpc::SpendReport;
use gitoodo_core::store::settings::load_settings;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex, PoisonError};

/// How often the budget stops (#2373) are read anew: settings, ledger and the logins' billing.
pub(super) const BUDGET_READ_SECS: i64 = 60;
/// How often the runs still going are read.
pub(super) const SWEEP_MS: i64 = 10 * 60_000;
/// A cost report this old belongs to a run long gone.
const COST_KEEP_MS: i64 = 2 * 86_400_000;

/// Claude Code's cost reports per run and when the running runs were last read.
#[derive(Default)]
pub(super) struct SpendBook {
    costs: HashMap<String, (CostTrack, i64)>,
    swept_at: i64,
    /// The satellites' billing as last written to the ledger.
    machines: Option<Vec<MachineBilling>>,
}

/// Serialises the writes of `agent-spend.json`.
static FILE: Mutex<()> = Mutex::new(());

/// The ledger's name of a run: its run id, else the worker's key (automation sessions).
fn run_name(meta: &Meta) -> String {
    if meta.run_id.is_empty() {
        meta.key.clone()
    } else {
        meta.run_id.clone()
    }
}

/// One reading of a run, done off the main loop.
struct Reading {
    dir: PathBuf,
    agent: AgentKind,
    worktree: PathBuf,
    run: String,
    from: i64,
    at: i64,
    cost_micros: Option<u64>,
}

impl Reading {
    fn run(self) {
        let homes = Homes::from_env();
        let tokens = agent_spend::read_tokens(self.agent, &homes, &self.worktree, self.from);
        let _guard = FILE.lock().unwrap_or_else(PoisonError::into_inner);
        let mut ledger = agent_spend::load(&self.dir);
        ledger.record(RunSpend {
            run: self.run,
            agent: self.agent,
            from: self.from,
            at: self.at,
            tokens,
            cost_micros: self.cost_micros,
            machine: None,
            billing: None,
        });
        ledger.prune(self.at);
        write(&self.dir, &ledger);
    }
}

fn write(dir: &std::path::Path, ledger: &agent_spend::Ledger) {
    if let Err(err) = agent_spend::save(dir, ledger) {
        tracing::warn!(event = "dispatch.spend_write_failed", error = %err, "could not write the agents' token use");
    }
}

/// The satellites' readings of this main host's runs (`own` is its id), each with the machine's
/// name; another main host's runs are left out. A worker an older main host started has no
/// owner and counts.
pub(super) fn remote_runs(reports: Vec<(String, SpendReport)>, own: &str) -> Vec<RunSpend> {
    reports
        .into_iter()
        .filter(|(_, r)| r.owner.as_deref().is_none_or(|o| o == own))
        .map(|(machine, r)| RunSpend {
            machine: Some(machine),
            ..r.spend
        })
        .collect()
}

/// Records the satellites' `runs` and `machines` in the ledger in `dir`; writes only on a change.
pub(super) fn record_remote(
    dir: &std::path::Path,
    runs: Vec<RunSpend>,
    machines: Option<Vec<MachineBilling>>,
    now: i64,
) {
    let _guard = FILE.lock().unwrap_or_else(PoisonError::into_inner);
    let mut ledger = agent_spend::load(dir);
    let before = ledger.clone();
    for run in runs {
        ledger.record(run);
    }
    if let Some(machines) = machines {
        ledger.machines = machines;
    }
    if ledger != before {
        ledger.prune(now);
        write(dir, &ledger);
    }
}

impl Hub {
    fn spend_book(&self) -> std::sync::MutexGuard<'_, SpendBook> {
        self.spend.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Claude Code's status line of worker `key` reported `micros` as its session's cost so far.
    pub fn note_cost(&self, key: &str, micros: u64) {
        let Some(run) = self.map().get(key).map(|r| run_name(&r.meta)) else {
            return;
        };
        let now = crate::run_trace::now_ms();
        let mut book = self.spend_book();
        let entry = book.costs.entry(run).or_insert((CostTrack::default(), now));
        entry.0.report(micros);
        entry.1 = now;
    }

    /// Reads what the run `meta` used so far and records it (off the main loop).
    pub(super) fn record_spend(&self, meta: &Meta) {
        let Some(dir) = self.state_dir() else {
            return;
        };
        let run = run_name(meta);
        let cost_micros = self
            .spend_book()
            .costs
            .get(&run)
            .map(|(track, _)| track.total())
            .filter(|m| *m > 0);
        let reading = Reading {
            dir,
            agent: meta.agent,
            worktree: meta.worktree.clone(),
            run,
            from: meta.run_started_ms,
            at: crate::run_trace::now_ms(),
            cost_micros,
        };
        match tokio::runtime::Handle::try_current() {
            Ok(handle) => {
                handle.spawn_blocking(move || reading.run());
            }
            Err(_) => reading.run(),
        }
    }

    /// Every [`SWEEP_MS`]: records what the runs still going used so far, and forgets cost
    /// reports of runs long gone.
    pub(super) fn sweep_spend(&self, now: i64) {
        {
            let mut book = self.spend_book();
            if now - book.swept_at < SWEEP_MS {
                return;
            }
            book.swept_at = now;
            book.costs.retain(|_, (_, at)| now - *at < COST_KEEP_MS);
        }
        let metas: Vec<Meta> = self.map().values().map(|r| r.meta.clone()).collect();
        for meta in &metas {
            self.record_spend(meta);
        }
    }
}

impl Dispatcher {
    /// Records what the satellites reported since the last round (#1859): the readings of this
    /// main host's runs, and each satellite's billing when it changed (off the main loop).
    pub(super) fn record_remote_spend(&self) {
        let runs = remote_runs(self.fleet.take_spend(), &self.main_host_id());
        let machines: Vec<MachineBilling> = self
            .fleet
            .snapshot()
            .into_iter()
            .filter(|(_, f)| f.online || f.billing.is_some())
            .map(|(name, f)| MachineBilling {
                name,
                billing: f.billing,
            })
            .collect();
        let machines = {
            let mut book = self.hub.spend_book();
            (book.machines.as_ref() != Some(&machines)).then(|| {
                book.machines = Some(machines.clone());
                machines
            })
        };
        if runs.is_empty() && machines.is_none() {
            return;
        }
        let dir = self.state_dir.clone();
        let now = crate::run_trace::now_ms();
        let work = move || record_remote(&dir, runs, machines, now);
        match tokio::runtime::Handle::try_current() {
            Ok(handle) => {
                handle.spawn_blocking(work);
            }
            Err(_) => work(),
        }
    }
}

/// The agents stopped at their monthly API-key budget (#2373), from the settings in
/// `config_dir`, the ledger in `state_dir` and the logins' billing on this computer.
pub(super) fn read_budget_holds(config_dir: &Path, state_dir: &Path) -> budget::Holds {
    let settings = load_settings(config_dir)
        .map(|o| o.settings.agent_billing)
        .unwrap_or_default();
    if !settings.values().any(|b| b.stop_at_budget) {
        return budget::Holds::default();
    }
    let ledger = {
        let _guard = FILE.lock().unwrap_or_else(PoisonError::into_inner);
        agent_spend::load(state_dir)
    };
    let detected = agent_spend::billing::detect_all(&Homes::from_env());
    budget::holds(
        &settings,
        &ledger,
        &detected,
        crate::run_trace::now_ms(),
        &jiff::tz::TimeZone::system(),
    )
}

impl Dispatcher {
    /// Every [`BUDGET_READ_SECS`]: reads the budget stops anew (off the main loop). A stop takes
    /// effect within that time of the run that reached the budget being recorded.
    pub(super) fn refresh_budget(&self, now: i64) {
        let last = self.hub.budget_read.load(Ordering::Relaxed);
        if now - last < BUDGET_READ_SECS {
            return;
        }
        self.hub.budget_read.store(now, Ordering::Relaxed);
        let hub = Arc::clone(&self.hub);
        let config_dir = self.config_dir.clone();
        let state_dir = self.state_dir.clone();
        let work = move || {
            let holds = read_budget_holds(&config_dir, &state_dir);
            let before = hub.budget_holds();
            if holds != before {
                tracing::info!(
                    event = "dispatch.budget_holds",
                    held = holds.len(),
                    "the agents stopped at their monthly API-key budget changed"
                );
            }
            *hub.budget.lock().unwrap_or_else(PoisonError::into_inner) = holds;
        };
        match tokio::runtime::Handle::try_current() {
            Ok(handle) => {
                handle.spawn_blocking(work);
            }
            Err(_) => work(),
        }
    }
}

impl Hub {
    /// A copy of the current budget stops.
    pub(super) fn budget_holds(&self) -> budget::Holds {
        self.budget
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gitoodo_core::agent_spend::Tokens;
    use gitoodo_core::agent_spend::billing::{AgentBillingInfo, Billing};

    fn report(owner: Option<&str>, run: &str, input: u64, at: i64) -> SpendReport {
        SpendReport {
            owner: owner.map(str::to_owned),
            spend: RunSpend {
                run: run.into(),
                agent: AgentKind::ClaudeCode,
                from: at - 100,
                at,
                tokens: vec![Tokens {
                    model: "claude-opus-5-5".into(),
                    input,
                    ..Tokens::default()
                }],
                cost_micros: None,
                machine: None,
                billing: Some(Billing::ApiKey),
            },
        }
    }

    #[test]
    fn only_this_main_hosts_runs_are_taken_with_the_machine() {
        let runs = remote_runs(
            vec![
                ("hpbox".into(), report(Some("mac-1"), "r1", 5, 1000)),
                ("hpbox".into(), report(Some("other-2"), "r2", 5, 1000)),
                ("macbook-setup".into(), report(None, "r3", 5, 1000)),
            ],
            "mac-1",
        );
        let names: Vec<(&str, Option<&str>)> = runs
            .iter()
            .map(|r| (r.run.as_str(), r.machine.as_deref()))
            .collect();
        assert_eq!(
            names,
            [("r1", Some("hpbox")), ("r3", Some("macbook-setup"))]
        );
    }

    #[test]
    fn a_repeated_report_is_recorded_once_and_machines_only_on_change() {
        let dir = tempfile::tempdir().unwrap();
        let now = 1_800_000_000_000;
        let runs = || remote_runs(vec![("hpbox".into(), report(None, "r1", 7, now))], "mac-1");
        record_remote(dir.path(), runs(), None, now);
        record_remote(dir.path(), runs(), None, now + 10);
        let ledger = agent_spend::load(dir.path());
        assert_eq!(ledger.runs.len(), 1);
        assert_eq!(ledger.runs[0].machine.as_deref(), Some("hpbox"));
        assert_eq!(ledger.runs[0].billing, Some(Billing::ApiKey));
        let machines = vec![
            MachineBilling {
                name: "hpbox".into(),
                billing: Some(vec![AgentBillingInfo {
                    agent: AgentKind::ClaudeCode,
                    detected: Billing::ApiKey,
                }]),
            },
            // An older satellite: no billing, no spend.
            MachineBilling {
                name: "old-box".into(),
                billing: None,
            },
        ];
        record_remote(dir.path(), Vec::new(), Some(machines.clone()), now + 20);
        let ledger = agent_spend::load(dir.path());
        assert_eq!(ledger.machines, machines);
        assert_eq!(ledger.runs.len(), 1, "the runs stay");
        // Nothing new: no file is written.
        let fresh = tempfile::tempdir().unwrap();
        record_remote(fresh.path(), Vec::new(), None, now);
        assert!(!fresh.path().join(agent_spend::FILE_NAME).exists());
    }
}
