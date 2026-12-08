//! Flaky checks (#2137): a failed job is started once more instead of a worker when it failed
//! before a test ran, when it was green on the same commit before, or when the repository's house
//! rules mark it flaky ([`crate::pr_care`]). Every other failure is real and goes to the worker as
//! before (spec 7.8).
//!
//! [`decide`] is the pure decision. A job is started again at most once per head
//! ([`record`], `<state dir>/flaky-reruns.json`, keyed like the leases): a second failure on the
//! same commit is real, whatever the reason was. Such a start is no worker restart and uses up
//! none of the restarts.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

pub const FILE_NAME: &str = "flaky-reruns.json";

/// Records older than this are dropped on the next write.
const KEEP_SECS: i64 = 14 * 24 * 3600;

/// Why a failed job is started again.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Reason {
    /// The house rules mark the check flaky.
    Marked,
    /// The job failed before a test ran (runner, network, set-up).
    BeforeTests,
    /// The check was green on the same commit before.
    GreenBefore,
}

impl Reason {
    /// Stable name for the log.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Marked => "marked_flaky",
            Self::BeforeTests => "before_tests",
            Self::GreenBefore => "green_before",
        }
    }
}

/// What is known of one failed check on the pull request's head.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Failed<'a> {
    pub name: &'a str,
    /// The redacted end of its job's log, when the forge let Gitoodo read it.
    pub log: Option<&'a str>,
    /// It reported success on this head before.
    pub green_before: bool,
    /// The house rules mark it flaky.
    pub marked: bool,
    /// It was started again for this head already.
    pub rerun_before: bool,
}

/// What [`decide`] decided.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Decision {
    /// Start CI for the head once more; each failed check with its reason.
    Rerun(Vec<(String, Reason)>),
    /// A real failure: the worker is restarted for it. `real` names the checks without a
    /// reason, `spent` the ones started again on this head already.
    Worker {
        real: Vec<String>,
        spent: Vec<String>,
    },
}

/// The reason to start the failed check `failed` again, if any.
#[must_use]
pub fn reason(failed: &Failed<'_>) -> Option<Reason> {
    if failed.marked {
        Some(Reason::Marked)
    } else if failed.green_before {
        Some(Reason::GreenBefore)
    } else if failed.log.is_some_and(failed_before_tests) {
        Some(Reason::BeforeTests)
    } else {
        None
    }
}

/// Starts CI again only when every failed check has a reason and none was started again on this
/// head yet: one real failure needs the worker anyway, and its push runs every check again. A
/// failure the forge did not name is real.
#[must_use]
pub fn decide(failed: &[Failed<'_>]) -> Decision {
    let mut rerun = Vec::new();
    let mut real = Vec::new();
    let mut spent = Vec::new();
    for check in failed {
        if check.rerun_before {
            spent.push(check.name.to_owned());
        } else if let Some(reason) = reason(check) {
            rerun.push((check.name.to_owned(), reason));
        } else {
            real.push(check.name.to_owned());
        }
    }
    if rerun.is_empty() || !real.is_empty() || !spent.is_empty() {
        return Decision::Worker { real, spent };
    }
    Decision::Rerun(rerun)
}

/// Words of a job that failed in its set-up: the runner, the network, a registry, the disk.
const INFRA: [&str; 30] = [
    "could not resolve host",
    "temporary failure in name resolution",
    "name or service not known",
    "connection reset by peer",
    "connection timed out",
    "connection refused",
    "network is unreachable",
    "tls handshake timeout",
    "i/o timeout",
    "early eof",
    "the remote end hung up unexpectedly",
    "unable to access 'http",
    "failed to connect to",
    "no space left on device",
    "the runner has received a shutdown signal",
    "lost communication with the server",
    "runner is offline",
    "the operation was canceled",
    "the job was not acquired by runner",
    "error response from daemon",
    "failed to pull image",
    "pull access denied",
    "toomanyrequests",
    "rate limit exceeded",
    "api rate limit",
    "503 service unavailable",
    "502 bad gateway",
    "504 gateway time",
    "failed to download",
    "cannot connect to the docker daemon",
];

/// Words a job prints once its own work ran: test runners, compilers, linters, assertions.
const WORK: [&str; 20] = [
    "test result:",
    "running 1 test",
    "running tests",
    "tests passed",
    "tests failed",
    "test suites:",
    "tests:",
    "panicked at",
    "assertion",
    "assert_eq",
    "expected:",
    "--- fail",
    "=== run",
    "collected ",
    "error[e",
    "warning[",
    "failures:",
    "✕",
    " passing",
    " failing",
];

/// Whether the log end `log` shows a job that failed before a test ran: it names a fault of the
/// runner, the network or the set-up, and nothing a test, a compiler or a linter prints. Without
/// such a fault the failure counts as real; an empty log says nothing.
#[must_use]
pub fn failed_before_tests(log: &str) -> bool {
    let text = log.to_lowercase();
    INFRA.iter().any(|w| text.contains(w)) && !WORK.iter().any(|w| text.contains(w))
}

/// The jobs started again for one issue's pull request, on one head.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Entry {
    pub pull: u64,
    pub head: String,
    /// The checks started again on `head`.
    pub checks: Vec<String>,
    /// Unix seconds of the last start.
    pub at: i64,
}

pub type Entries = BTreeMap<String, Entry>;

#[must_use]
pub fn path_in(state_dir: &Path) -> PathBuf {
    state_dir.join(FILE_NAME)
}

/// Reads the file; a missing or broken one holds no entry.
#[must_use]
pub fn load(state_dir: &Path) -> Entries {
    std::fs::read_to_string(path_in(state_dir))
        .ok()
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or_default()
}

fn save(state_dir: &Path, entries: &Entries) -> std::io::Result<()> {
    std::fs::create_dir_all(state_dir)?;
    let path = path_in(state_dir);
    let tmp = path.with_extension("json.tmp");
    std::fs::write(
        &tmp,
        serde_json::to_vec_pretty(entries).map_err(std::io::Error::other)?,
    )?;
    std::fs::rename(&tmp, &path)
}

/// Whether `check` was started again for `head` of the pull request of `key`.
#[must_use]
pub fn rerun_before(entries: &Entries, key: &str, head: &str, check: &str) -> bool {
    entries
        .get(key)
        .is_some_and(|e| e.head == head && e.checks.iter().any(|c| c == check))
}

/// Notes that `checks` were started again on `head`; a new head starts a new record.
///
/// # Errors
/// The file cannot be written.
pub fn record(
    state_dir: &Path,
    key: &str,
    pull: u64,
    head: &str,
    checks: &[String],
    now: i64,
) -> std::io::Result<()> {
    let mut entries = load(state_dir);
    let entry = entries.entry(key.to_owned()).or_insert_with(|| Entry {
        pull,
        head: head.to_owned(),
        checks: Vec::new(),
        at: now,
    });
    if entry.head != head || entry.pull != pull {
        *entry = Entry {
            pull,
            head: head.to_owned(),
            checks: Vec::new(),
            at: now,
        };
    }
    for check in checks {
        if !entry.checks.contains(check) {
            entry.checks.push(check.clone());
        }
    }
    entry.at = now;
    entries.retain(|_, e| now - e.at <= KEEP_SECS);
    save(state_dir, &entries)
}

/// Drops the record of `key` (its pull request merged or closed).
///
/// # Errors
/// The file cannot be written.
pub fn clear(state_dir: &Path, key: &str) -> std::io::Result<()> {
    let mut entries = load(state_dir);
    if entries.remove(key).is_some() {
        save(state_dir, &entries)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn failed<'a>(name: &'a str, log: Option<&'a str>) -> Failed<'a> {
        Failed {
            name,
            log,
            green_before: false,
            marked: false,
            rerun_before: false,
        }
    }

    const RUNNER: &str = "Run actions/checkout@v4\nfatal: unable to access 'https://git.example.org/o/r/': \
         Could not resolve host: git.example.org\nError: Process completed with exit code 128.";
    const TESTS: &str = "running 12 tests\ntest it_works ... FAILED\n\nfailures:\n\
         thread 'it_works' panicked at src/lib.rs:3:5\ntest result: FAILED. 11 passed; 1 failed";

    /// Contract (#2137): a job that failed before a test ran is started again.
    #[test]
    fn a_job_that_failed_before_the_tests_is_started_again() {
        assert!(failed_before_tests(RUNNER));
        assert!(failed_before_tests(
            "Error response from daemon: toomanyrequests"
        ));
        assert_eq!(
            decide(&[failed("ci / test", Some(RUNNER))]),
            Decision::Rerun(vec![("ci / test".into(), Reason::BeforeTests)])
        );
    }

    /// Contract (#2137): a check that was green on the same commit before is started again.
    #[test]
    fn a_check_green_on_the_same_commit_is_started_again() {
        let check = Failed {
            green_before: true,
            ..failed("ci / test", Some(TESTS))
        };
        assert_eq!(
            decide(&[check]),
            Decision::Rerun(vec![("ci / test".into(), Reason::GreenBefore)])
        );
        let marked = Failed {
            marked: true,
            ..failed("e2e", None)
        };
        assert_eq!(
            decide(&[marked]),
            Decision::Rerun(vec![("e2e".into(), Reason::Marked)])
        );
    }

    /// Contract (#2137): a real failure goes to the worker; so does one failure among others
    /// worth a start, a check started again on this head already, and a failure without a name.
    #[test]
    fn a_real_failure_goes_to_the_worker() {
        assert!(!failed_before_tests(TESTS));
        // A network fault inside a test run is the tests' own failure.
        assert!(!failed_before_tests(&format!(
            "{TESTS}\nconnection refused"
        )));
        assert!(!failed_before_tests(""));
        assert_eq!(
            decide(&[failed("ci / test", Some(TESTS))]),
            Decision::Worker {
                real: vec!["ci / test".into()],
                spent: Vec::new()
            }
        );
        assert_eq!(
            decide(&[failed("ci / lint", None), failed("ci / test", Some(RUNNER))]),
            Decision::Worker {
                real: vec!["ci / lint".into()],
                spent: Vec::new()
            }
        );
        let again = Failed {
            rerun_before: true,
            marked: true,
            ..failed("e2e", None)
        };
        assert_eq!(
            decide(&[again]),
            Decision::Worker {
                real: Vec::new(),
                spent: vec!["e2e".into()]
            }
        );
        assert_eq!(
            decide(&[]),
            Decision::Worker {
                real: Vec::new(),
                spent: Vec::new()
            }
        );
    }

    #[test]
    fn one_start_per_job_and_head_is_remembered() {
        let dir = tempfile::tempdir().unwrap();
        let checks = ["e2e".to_owned()];
        record(dir.path(), "a/o/r#1", 7, "abc", &checks, 100).unwrap();
        let entries = load(dir.path());
        assert!(rerun_before(&entries, "a/o/r#1", "abc", "e2e"));
        assert!(!rerun_before(&entries, "a/o/r#1", "def", "e2e"));
        assert!(!rerun_before(&entries, "a/o/r#1", "abc", "lint"));
        // A new head starts afresh.
        record(dir.path(), "a/o/r#1", 7, "def", &["lint".to_owned()], 200).unwrap();
        let entries = load(dir.path());
        assert!(!rerun_before(&entries, "a/o/r#1", "abc", "e2e"));
        assert!(rerun_before(&entries, "a/o/r#1", "def", "lint"));
        clear(dir.path(), "a/o/r#1").unwrap();
        assert!(load(dir.path()).is_empty());
    }
}
