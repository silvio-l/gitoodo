//! What the runs on this satellite used, for the main host's API-key budget (#1859). The main
//! host reads its own runs' tokens from the agents' session logs (`dispatcher_spend.rs`); a
//! satellite's logs stay on the satellite, so it reads them here with the same readers
//! (`agent_spend::read_tokens`) and hands the readings to the main host with each
//! [`Reply::Report`](gitoodo_core::dispatcher_rpc::Reply::Report):
//!
//! * at the end of every run (on its own, killed by the main host, closed, ended after an idle
//!   turn), and every [`SWEEP_MS`] for the runs still going, read off the service's loop;
//! * with Claude Code's own session cost from the status line hook, kept per run over restarts
//!   (`CostTrack`), and the billing of the agent's login here when the run was read;
//! * an ended run's last reading is repeated in every report for [`REPEAT_MS`], so a report the
//!   main host lost (a dropped connection) does not lose it; the main host keeps one entry per
//!   run, so the repeats count once;
//! * a run restarted later (after an answer) keeps counting from its first start.
//!
//! The report also says how each agent's login here is billed ([`billing::detect_all`], read at
//! most every [`BILLING_MS`]). Nothing here leaves the machine but model names, token counts and
//! the kind of login: no prompt, no key.

use super::Running;
use gitoodo_core::agent::AgentKind;
use gitoodo_core::agent::cleanup::Homes;
use gitoodo_core::agent_spend::billing::{self, AgentBillingInfo};
use gitoodo_core::agent_spend::{self, CostTrack, RunSpend};
use gitoodo_core::dispatcher_rpc::SpendReport;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, PoisonError};

/// How often the runs still going are read (as on the main host).
pub(super) const SWEEP_MS: i64 = 10 * 60_000;
/// How long an ended run's last reading goes along with the reports.
pub(super) const REPEAT_MS: i64 = 15 * 60_000;
/// How long a run's first start and cost are kept after its last reading.
const KEEP_MS: i64 = 2 * 86_400_000;
/// How long the logins' billing is reused before it is read again.
const BILLING_MS: i64 = 5 * 60_000;

/// One run of this machine.
struct Entry {
    agent: AgentKind,
    /// Unix milliseconds of its first start here.
    from: i64,
    owner: Option<String>,
    cost: CostTrack,
    /// Its worker runs now.
    running: bool,
    /// The latest reading and when it was taken (unix milliseconds).
    reading: Option<RunSpend>,
    read_at: i64,
}

#[derive(Default)]
struct Book {
    runs: HashMap<String, Entry>,
    swept_at: i64,
    billing: Option<(i64, Vec<AgentBillingInfo>)>,
}

/// The satellite's record of its runs' spend.
#[derive(Clone, Default)]
pub(super) struct Spend {
    book: Arc<Mutex<Book>>,
    /// Where the agents keep their logs; `None` is this user's (tests name their own).
    homes: Option<Arc<Homes>>,
}

/// The run's name in the main host's ledger: its run id, else the issue (as the main host names
/// a worker without one).
pub(super) fn run_name(issue: &str, run_id: Option<&str>) -> String {
    run_id
        .filter(|id| !id.is_empty())
        .unwrap_or(issue)
        .to_owned()
}

/// One reading, taken off the service's loop.
struct Job {
    run: String,
    agent: AgentKind,
    worktree: PathBuf,
    from: i64,
    at: i64,
    cost_micros: Option<u64>,
}

impl Spend {
    #[cfg(test)]
    pub(super) fn with_homes(homes: Homes) -> Self {
        Self {
            book: Arc::default(),
            homes: Some(Arc::new(homes)),
        }
    }

    fn book(&self) -> std::sync::MutexGuard<'_, Book> {
        self.book.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn homes(&self) -> Arc<Homes> {
        self.homes
            .clone()
            .unwrap_or_else(|| Arc::new(Homes::from_env()))
    }

    /// A worker for `run` started at `now`; a run known from before goes on from its first start.
    pub(super) fn started(&self, run: &str, agent: AgentKind, owner: Option<String>, now: i64) {
        let mut book = self.book();
        let entry = book.runs.entry(run.to_owned()).or_insert_with(|| Entry {
            agent,
            from: now,
            owner: None,
            cost: CostTrack::default(),
            running: true,
            reading: None,
            read_at: now,
        });
        entry.agent = agent;
        entry.running = true;
        if owner.is_some() {
            entry.owner = owner;
        }
    }

    /// Claude Code's status line of `run` reported `micros` as its session's cost so far.
    pub(super) fn cost(&self, run: &str, micros: u64) {
        if let Some(entry) = self.book().runs.get_mut(run) {
            entry.cost.report(micros);
        }
    }

    fn job(book: &Book, run: &str, worktree: PathBuf, now: i64) -> Option<Job> {
        let entry = book.runs.get(run)?;
        Some(Job {
            run: run.to_owned(),
            agent: entry.agent,
            worktree,
            from: entry.from,
            at: now,
            cost_micros: Some(entry.cost.total()).filter(|m| *m > 0),
        })
    }

    /// The worker `running` ended at `now`: its last reading is taken.
    pub(super) fn ended(&self, issue: &str, running: &Running, now: i64) {
        let run = run_name(issue, running.run_id.as_deref());
        let job = {
            let mut book = self.book();
            if let Some(entry) = book.runs.get_mut(&run) {
                entry.running = false;
            }
            Self::job(&book, &run, running.cwd.clone(), now)
        };
        if let Some(job) = job {
            self.read(job);
        }
    }

    /// Every [`SWEEP_MS`]: reads the runs still going (`running`: run name and worktree).
    pub(super) fn sweep(&self, running: Vec<(String, PathBuf)>, now: i64) {
        let jobs: Vec<Job> = {
            let mut book = self.book();
            if now - book.swept_at < SWEEP_MS {
                return;
            }
            book.swept_at = now;
            running
                .into_iter()
                .filter_map(|(run, worktree)| Self::job(&book, &run, worktree, now))
                .collect()
        };
        for job in jobs {
            self.read(job);
        }
    }

    /// Reads `job` on a blocking thread (inline without a runtime) and keeps it.
    fn read(&self, job: Job) {
        let this = self.clone();
        let work = move || this.take(job);
        match tokio::runtime::Handle::try_current() {
            Ok(handle) => {
                handle.spawn_blocking(work);
            }
            Err(_) => work(),
        }
    }

    fn take(&self, job: Job) {
        let homes = self.homes();
        let tokens = agent_spend::read_tokens(job.agent, &homes, &job.worktree, job.from);
        let detected = billing::detect(job.agent, &homes);
        let spend = RunSpend {
            run: job.run.clone(),
            agent: job.agent,
            from: job.from,
            at: job.at,
            tokens,
            cost_micros: job.cost_micros,
            machine: None,
            billing: Some(detected),
        };
        let mut book = self.book();
        if let Some(entry) = book.runs.get_mut(&job.run)
            && entry.reading.as_ref().is_none_or(|r| r.at <= spend.at)
        {
            entry.reading = Some(spend);
            entry.read_at = job.at;
        }
    }

    /// For the report at `now`: the readings to hand over and the logins' billing here. Runs
    /// long gone are forgotten.
    pub(super) fn report(&self, now: i64) -> (Vec<SpendReport>, Vec<AgentBillingInfo>) {
        let cached = {
            let mut book = self.book();
            book.runs
                .retain(|_, e| e.running || now - e.read_at < KEEP_MS);
            book.billing
                .as_ref()
                .filter(|(at, _)| now - *at < BILLING_MS)
                .map(|(_, b)| b.clone())
        };
        let billing = cached.unwrap_or_else(|| {
            let fresh = billing::detect_all(&self.homes());
            self.book().billing = Some((now, fresh.clone()));
            fresh
        });
        let book = self.book();
        let mut spend: Vec<SpendReport> = book
            .runs
            .values()
            .filter(|e| e.running || now - e.read_at < REPEAT_MS)
            .filter_map(|e| {
                Some(SpendReport {
                    owner: e.owner.clone(),
                    spend: e.reading.clone()?,
                })
            })
            .collect();
        spend.sort_by(|a, b| a.spend.run.cmp(&b.spend.run));
        (spend, billing)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A Codex session log of `worktree` with `input` tokens, as `logs::codex` reads it.
    fn codex_log(home: &std::path::Path, worktree: &std::path::Path, input: u64) {
        let dir = home.join("sessions/2026/11/23");
        std::fs::create_dir_all(&dir).unwrap();
        let lines = [
            serde_json::json!({"timestamp":"2026-11-23T10:00:00.000Z","type":"session_meta",
                "payload":{"cwd":worktree}}),
            serde_json::json!({"timestamp":"2026-11-23T10:00:01.000Z","type":"turn_context",
                "payload":{"model":"gpt-6-astra"}}),
            serde_json::json!({"timestamp":"2026-11-23T10:00:02.000Z","type":"event_msg",
                "payload":{"type":"token_count","info":{"total_token_usage":
                    {"input_tokens":input,"cached_input_tokens":0,"output_tokens":5}}}}),
        ];
        let text: Vec<String> = lines.iter().map(ToString::to_string).collect();
        std::fs::write(dir.join("rollout-1.jsonl"), text.join("\n")).unwrap();
    }

    fn homes(dir: &std::path::Path) -> Homes {
        Homes::in_home(dir)
    }

    #[test]
    fn a_run_name_is_its_run_id_else_the_issue() {
        assert_eq!(run_name("a/o/r#1", Some("run-9")), "run-9");
        assert_eq!(run_name("a/o/r#1", Some("")), "a/o/r#1");
        assert_eq!(run_name("a/o/r#1", None), "a/o/r#1");
    }

    #[test]
    fn an_ended_run_is_read_with_its_billing_and_repeated_for_a_while() {
        let home = tempfile::tempdir().unwrap();
        let worktree = tempfile::tempdir().unwrap();
        let hs = homes(home.path());
        std::fs::create_dir_all(home.path().join(".codex")).unwrap();
        std::fs::write(
            home.path().join(".codex/auth.json"),
            r#"{"auth_mode":"apikey"}"#,
        )
        .unwrap();
        codex_log(home.path().join(".codex").as_path(), worktree.path(), 120);
        let spend = Spend::with_homes(hs);
        let start = 1_700_000_000_000;
        spend.started("run-1", AgentKind::Codex, Some("mac-1".into()), start);
        // No reading yet: nothing to report, but the billing is.
        let (runs, billing) = spend.report(start);
        assert!(runs.is_empty());
        assert!(billing.contains(&AgentBillingInfo {
            agent: AgentKind::Codex,
            detected: billing::Billing::ApiKey,
        }));
        let job = Spend::job(&spend.book(), "run-1", worktree.path().into(), start + 1000).unwrap();
        spend.book().runs.get_mut("run-1").unwrap().running = false;
        spend.take(job);
        let (runs, _) = spend.report(start + 2000);
        assert_eq!(runs.len(), 1);
        assert_eq!(runs[0].owner.as_deref(), Some("mac-1"));
        assert_eq!(runs[0].spend.billing, Some(billing::Billing::ApiKey));
        assert_eq!(runs[0].spend.tokens[0].input, 120);
        assert_eq!(runs[0].spend.machine, None);
        // The next report repeats it, until the repeat time is over.
        assert_eq!(spend.report(start + 3000).0, runs);
        assert!(spend.report(start + 1000 + REPEAT_MS).0.is_empty());
    }

    #[test]
    fn a_restarted_run_keeps_its_first_start_and_its_cost() {
        let spend = Spend::with_homes(homes(tempfile::tempdir().unwrap().path()));
        spend.started("run-1", AgentKind::ClaudeCode, None, 100);
        spend.cost("run-1", 300);
        spend.book().runs.get_mut("run-1").unwrap().running = false;
        spend.started("run-1", AgentKind::ClaudeCode, None, 900);
        // The new process reports its own total from zero.
        spend.cost("run-1", 50);
        let job = Spend::job(&spend.book(), "run-1", PathBuf::new(), 1000).unwrap();
        assert_eq!(job.from, 100);
        assert_eq!(job.cost_micros, Some(350));
        // A cost report for a run not known here is ignored.
        spend.cost("run-2", 10);
        assert!(!spend.book().runs.contains_key("run-2"));
    }

    #[test]
    fn the_runs_still_going_are_read_every_sweep() {
        let spend = Spend::with_homes(homes(tempfile::tempdir().unwrap().path()));
        spend.started("run-1", AgentKind::Gemini, None, 0);
        spend.cost("run-1", 0);
        spend.sweep(vec![("run-1".into(), PathBuf::new())], SWEEP_MS);
        // No token and no cost: the reading is there and empty (the main host leaves it out).
        let (runs, _) = spend.report(SWEEP_MS + 1);
        assert_eq!(runs.len(), 1);
        assert!(runs[0].spend.tokens.is_empty());
        let read_at = spend.book().runs["run-1"].read_at;
        spend.sweep(vec![("run-1".into(), PathBuf::new())], SWEEP_MS + 10);
        assert_eq!(
            spend.book().runs["run-1"].read_at,
            read_at,
            "not before the next sweep"
        );
    }
}
