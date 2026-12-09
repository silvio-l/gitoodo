//! One review run: the finders look at the change from their angles, every candidate is checked
//! by a call that tries to refute it, and what survives is returned with what the run used.
//!
//! Each call is the user's own agent CLI, non-interactive, in the review checkout with read-only
//! tools only (Claude Code: `Read`, `Grep`, `Glob`; Codex: its read-only sandbox; Gemini CLI:
//! no approval for anything that writes), no MCP servers, no session kept, and the allowlisted
//! environment of every agent start ([`crate::agent::env`]: no token, no API key).

use super::diff::Diff;
use super::findings::{Candidate, merge, parse_candidates};
use super::prompt::{self, Plan, Subject, Verdict};
use super::report::Failure;
use super::store::Spent;
use super::{Lens, Level};
use crate::agent::AgentKind;
use crate::triage::agent::{CallError, Reply};
use async_trait::async_trait;
use futures_util::StreamExt;
use std::path::{Path, PathBuf};
use std::time::Duration;
use tokio::io::AsyncWriteExt;

/// Agent calls of one review that run at the same time.
const PARALLEL_CALLS: usize = 4;

/// Parallel agent calls per review: always bounded by the caller's configured worker slot budget
/// (`max_parallel`), with no agent-specific hardcoded cap.
const fn parallel_calls(max_parallel: usize) -> usize {
    let cap = if max_parallel == 0 { 1 } else { max_parallel };
    if cap < PARALLEL_CALLS {
        cap
    } else {
        PARALLEL_CALLS
    }
}
/// Longest answer read from one call.
const MAX_OUTPUT_BYTES: usize = 1024 * 1024;
/// Longest error output read from one call.
const MAX_ERROR_BYTES: usize = 16 * 1024;

/// Who answers the review's calls: the CLI agents in the dispatcher, a script in tests.
#[async_trait]
pub trait Reviewer: Send + Sync {
    /// Whether `kind` can be called on this machine.
    fn installed(&self, kind: AgentKind) -> bool;

    /// One call in the checkout `dir`: `system` holds the rules, `user` the task.
    async fn ask(
        &self,
        kind: AgentKind,
        model: &str,
        dir: &Path,
        (system, user): (&str, &str),
        wait: Duration,
    ) -> Result<Reply, CallError>;
}

/// The failure a call's error stands for.
#[must_use]
pub const fn failure_of(err: &CallError) -> Failure {
    match err {
        CallError::Missing => Failure::Missing,
        CallError::SignedOut | CallError::Model | CallError::Unsupported => Failure::Login,
        CallError::Limit { .. } => Failure::Limit,
        CallError::Start | CallError::Timeout | CallError::Failed | CallError::Output => {
            Failure::Agent
        }
    }
}

/// The arguments of a review call for `kind` (the prompt goes on stdin).
#[must_use]
pub fn args(kind: AgentKind, model: &str, system: &str, dir: &str) -> Vec<String> {
    let owned = |list: &[&str]| list.iter().map(|a| (*a).to_owned()).collect::<Vec<_>>();
    let mut out = match kind {
        // The agent's own system prompt stays (it knows its tools); the rules are appended.
        AgentKind::ClaudeCode => {
            let mut a = owned(&[
                "-p",
                "--output-format",
                "json",
                "--no-session-persistence",
                "--tools",
                "Read,Grep,Glob",
                "--allowedTools",
                "Read,Grep,Glob",
                "--disable-slash-commands",
                "--strict-mcp-config",
                "--mcp-config",
                r#"{"mcpServers":{}}"#,
                "--settings",
                r#"{"autoMemoryEnabled":false}"#,
            ]);
            a.extend(crate::agent::worker::claude_effort_args(Some(model)));
            a.push("--append-system-prompt".to_owned());
            a.push(system.to_owned());
            a
        }
        // Read-only sandbox in the checkout, no session file, no user config.
        AgentKind::Codex => owned(&[
            "exec",
            "--skip-git-repo-check",
            "--ephemeral",
            "--ignore-user-config",
            "-c",
            crate::agent::worker::CODEX_REASONING_EFFORT_MEDIUM,
            "-s",
            "read-only",
            "--json",
            "-C",
            dir,
        ]),
        // Non-interactive with the default approval mode: a tool that writes would need an
        // approval nobody gives, so only the reading ones run.
        AgentKind::Gemini => owned(&["--output-format", "json"]),
        AgentKind::Pi => {
            return crate::triage::agent::pi_print_args(model, Some("read,grep,find,ls"));
        }
        AgentKind::Antigravity | AgentKind::OpenCode | AgentKind::Acp => Vec::new(),
    };
    if !model.is_empty() && !out.is_empty() {
        let flag = if kind == AgentKind::Codex {
            "-m"
        } else {
            "--model"
        };
        let at = usize::from(kind == AgentKind::Codex);
        out.splice(at..at, [flag.to_owned(), model.to_owned()]);
    }
    match kind {
        AgentKind::Codex => out.push("-".to_owned()),
        AgentKind::Gemini => out.extend([
            "-p".to_owned(),
            "Answer as the instructions above say.".to_owned(),
        ]),
        _ => {}
    }
    out
}

/// The installed agent CLIs, found like every agent start finds them.
pub struct CliReviewer {
    dirs: Vec<PathBuf>,
}

impl CliReviewer {
    #[must_use]
    pub fn new() -> Self {
        Self {
            dirs: crate::agent::detect::search_dirs(),
        }
    }

    fn locate(&self, kind: AgentKind) -> Option<PathBuf> {
        let program = crate::triage::agent::program(kind);
        if program.is_empty() {
            return None;
        }
        crate::agent::detect::detect_program_in(program, &self.dirs)
    }
}

impl Default for CliReviewer {
    fn default() -> Self {
        Self::new()
    }
}

#[async_trait]
impl Reviewer for CliReviewer {
    fn installed(&self, kind: AgentKind) -> bool {
        super::can_review(kind) && self.locate(kind).is_some()
    }

    async fn ask(
        &self,
        kind: AgentKind,
        model: &str,
        dir: &Path,
        (system, user): (&str, &str),
        wait: Duration,
    ) -> Result<Reply, CallError> {
        let program = self.locate(kind).ok_or(CallError::Missing)?;
        let dir_text = dir.to_string_lossy().into_owned();
        let shim = crate::agent::win_shim::direct(&program);
        let mut command = tokio::process::Command::new(&shim.program);
        command
            .args(&shim.args)
            .args(args(kind, model, system, &dir_text))
            .current_dir(dir)
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped())
            .kill_on_drop(true);
        crate::agent::env::apply(
            &mut command,
            crate::agent::detect::launch_env(&program, &self.dirs),
        );
        if kind == AgentKind::Pi
            && let Some(ca) = crate::agent::pi_rpc::paired_ca()
        {
            command.env("NODE_EXTRA_CA_CERTS", ca);
        }
        shim.set_path(command.as_std_mut());
        #[cfg(windows)]
        {
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            command.creation_flags(CREATE_NO_WINDOW);
        }
        let mut child = command.spawn().map_err(|_| CallError::Start)?;
        let input = crate::triage::agent::stdin(kind, system, user);
        let mut pipe = child.stdin.take().ok_or(CallError::Start)?;
        let run = async move {
            pipe.write_all(input.as_bytes())
                .await
                .map_err(|_| CallError::Start)?;
            drop(pipe);
            child
                .wait_with_output()
                .await
                .map_err(|_| CallError::Output)
        };
        let output = tokio::time::timeout(wait, run)
            .await
            .map_err(|_| CallError::Timeout)??;
        let mut bytes = output.stdout;
        bytes.truncate(MAX_OUTPUT_BYTES);
        let mut errors = output.stderr;
        errors.truncate(MAX_ERROR_BYTES);
        crate::triage::agent::settle(
            kind,
            &String::from_utf8_lossy(&bytes),
            &String::from_utf8_lossy(&errors),
            output.status.success(),
        )
    }
}

/// What one review run is about and runs on.
#[derive(Clone, Copy)]
pub struct Job<'a> {
    pub kind: AgentKind,
    pub model: &'a str,
    pub level: Level,
    pub subject: &'a Subject,
    pub diff: &'a Diff,
    /// The review checkout.
    pub dir: &'a Path,
    /// Maximum concurrent agent calls this review may run (respects `dispatch.max_workers`).
    pub max_parallel: usize,
    /// The person's reference documents for this pull request (`crate::knowledge`), added to
    /// every call; empty without documents.
    pub knowledge: &'a str,
}

/// What a run found and used.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Ran {
    /// The candidates that survived every check, merged and ordered.
    pub confirmed: Vec<Candidate>,
    /// Candidates the finders reported (after merging duplicates).
    pub candidates: usize,
    /// Candidates the checks refuted (or that were beyond the level's cap).
    pub refuted: usize,
    pub spent: Spent,
}

async fn call(
    reviewer: &dyn Reviewer,
    job: Job<'_>,
    user: String,
    wait: Duration,
) -> Result<Reply, CallError> {
    let user = crate::knowledge::with_section(user, job.knowledge);
    reviewer
        .ask(job.kind, job.model, job.dir, (prompt::SYSTEM, &user), wait)
        .await
}

/// Runs the review of `job`.
///
/// # Errors
/// The [`Failure`] when the agent is missing, or when every finder call or any verifier call
/// failed (a review that read nothing must not pass as clean), with what the calls that did
/// answer used (#2386: they count too).
pub async fn review(reviewer: &dyn Reviewer, job: Job<'_>) -> Result<Ran, (Failure, Spent)> {
    if !reviewer.installed(job.kind) {
        return Err((Failure::Missing, Spent::default()));
    }
    let profile = prompt::classify(job.diff, job.subject.cut);
    let plan = prompt::plan_for(job.level, job.diff, job.subject.cut);
    tracing::debug!(
        event = "review.plan",
        level = ?job.level,
        profile = ?profile,
        finders = plan.finders.len(),
        check_batch_size = plan.check_batch_size,
        checks = plan.checks,
        "selected pull request review plan"
    );
    let mut ran = Ran::default();
    let finders: Vec<(Vec<Lens>, String)> = plan
        .finders
        .iter()
        .map(|lenses| (lenses.clone(), prompt::finder(job.subject, lenses)))
        .collect();
    let answers: Vec<(Vec<Lens>, Result<Reply, CallError>)> =
        futures_util::stream::iter(finders.into_iter().map(|(lenses, text)| async move {
            (lenses, call(reviewer, job, text, plan.call_timeout).await)
        }))
        .buffered(parallel_calls(job.max_parallel))
        .collect()
        .await;
    let mut first_error = None;
    let mut answered = 0;
    let mut found = Vec::new();
    for (lenses, answer) in answers {
        match answer {
            Ok(reply) => {
                answered += 1;
                ran.spent.add(&reply.usage);
                found.extend(parse_candidates(&reply.text, &lenses, job.diff));
            }
            Err(err) => {
                tracing::info!(
                    event = "review.finder_failed",
                    agent = job.kind.program(),
                    model = job.model,
                    code = err.code(),
                    "a finder of the review gave no answer"
                );
                first_error.get_or_insert(err);
            }
        }
    }
    if answered == 0 {
        let failure = first_error.as_ref().map_or(Failure::Agent, failure_of);
        return Err((failure, ran.spent));
    }
    // Deterministic weakened-checks pass (#2350): candidates join the LLM finders before
    // deduplication and the counter-check (which refutes only if the issue asked for the change).
    let locale = super::weakened::locale_of(&job.subject.language);
    found.extend(super::weakened::scan(&job.subject.diff, locale));
    let merged = merge(found);
    ran.candidates = merged.len();
    let checked: Vec<Candidate> = merged.into_iter().take(plan.max_candidates).collect();
    ran.refuted = ran.candidates - checked.len();
    if checked.is_empty() {
        return Ok(ran);
    }
    let verdicts = match check(reviewer, job, &plan, &checked, &mut ran.spent).await {
        Ok(verdicts) => verdicts,
        Err(failure) => return Err((failure, ran.spent)),
    };
    for (candidate, severity) in checked.into_iter().zip(verdicts) {
        match severity {
            Some(severity) => ran.confirmed.push(Candidate {
                severity,
                ..candidate
            }),
            None => ran.refuted += 1,
        }
    }
    ran.confirmed = merge(ran.confirmed);
    Ok(ran)
}

/// Groups candidate indices into file-aligned batches of at most `batch_size`, using at most
/// `ceil(candidates.len() / batch_size)` batches so candidates in the same file stay together
/// whenever possible.
#[must_use]
pub(crate) fn batch_candidates(candidates: &[Candidate], batch_size: usize) -> Vec<Vec<usize>> {
    if candidates.is_empty() {
        return Vec::new();
    }
    let cap = batch_size.max(1);
    if cap == 1 {
        return (0..candidates.len()).map(|i| vec![i]).collect();
    }
    if candidates.len() <= cap {
        return vec![(0..candidates.len()).collect()];
    }
    let max_batches = candidates.len().div_ceil(cap);
    let mut by_file: std::collections::BTreeMap<&str, Vec<usize>> =
        std::collections::BTreeMap::new();
    for (i, candidate) in candidates.iter().enumerate() {
        by_file.entry(candidate.path.as_str()).or_default().push(i);
    }
    let mut groups: Vec<(&str, Vec<usize>)> = Vec::new();
    for (path, indices) in by_file {
        for chunk in indices.chunks(cap) {
            groups.push((path, chunk.to_vec()));
        }
    }
    groups.sort_by(|(pa, a), (pb, b)| b.len().cmp(&a.len()).then_with(|| pa.cmp(pb)));
    let mut batches: Vec<Vec<usize>> = Vec::with_capacity(max_batches);
    for (_, mut group) in groups {
        if let Some(batch) = batches.iter_mut().find(|b| b.len() + group.len() <= cap) {
            batch.extend(group);
        } else if batches.len() < max_batches {
            batches.push(group);
        } else {
            for batch in &mut batches {
                let room = cap.saturating_sub(batch.len());
                if room == 0 {
                    continue;
                }
                let take = room.min(group.len());
                batch.extend(group.drain(..take));
                if group.is_empty() {
                    break;
                }
            }
            if !group.is_empty() {
                batches.push(group);
            }
        }
    }
    batches
}

/// The checks of `candidates`: per candidate the severity it keeps, `None` when refuted.
async fn check(
    reviewer: &dyn Reviewer,
    job: Job<'_>,
    plan: &Plan,
    candidates: &[Candidate],
    spent: &mut Spent,
) -> Result<Vec<Option<super::Severity>>, Failure> {
    let batches = batch_candidates(candidates, plan.check_batch_size);
    let passes = usize::from(plan.checks.max(1));
    let calls: Vec<(Vec<usize>, String)> = batches
        .into_iter()
        .flat_map(|indices| {
            let text = if indices.len() == 1 && job.level != Level::Quick {
                prompt::check(job.subject, &candidates[indices[0]])
            } else {
                let slice: Vec<Candidate> =
                    indices.iter().map(|&i| candidates[i].clone()).collect();
                prompt::check_all(job.subject, &slice)
            };
            (0..passes).map(move |_| (indices.clone(), text.clone()))
        })
        .collect();
    let answers: Vec<(Vec<usize>, Result<Reply, CallError>)> =
        futures_util::stream::iter(calls.into_iter().map(|(indices, text)| async move {
            (indices, call(reviewer, job, text, plan.call_timeout).await)
        }))
        .buffered(parallel_calls(job.max_parallel))
        .collect()
        .await;
    let mut verdicts: Vec<Vec<Verdict>> = vec![Vec::new(); candidates.len()];
    let mut first_error = None;
    for (indices, answer) in answers {
        match answer {
            Ok(reply) => {
                spent.add(&reply.usage);
                if indices.len() == 1 && job.level != Level::Quick {
                    let i = indices[0];
                    verdicts[i].push(prompt::parse_check(&reply.text, candidates[i].severity));
                } else {
                    let slice: Vec<Candidate> =
                        indices.iter().map(|&i| candidates[i].clone()).collect();
                    for (i, verdict) in indices
                        .into_iter()
                        .zip(prompt::parse_check_all(&reply.text, &slice))
                    {
                        match verdict {
                            Some(v) => verdicts[i].push(v),
                            None if job.level == Level::Quick => verdicts[i].push(Verdict::Refuted),
                            None => {
                                first_error.get_or_insert(CallError::Output);
                            }
                        }
                    }
                }
            }
            Err(err) => {
                tracing::info!(
                    event = "review.check_failed",
                    agent = job.kind.program(),
                    model = job.model,
                    code = err.code(),
                    "a check of the review gave no answer"
                );
                first_error.get_or_insert(err);
            }
        }
    }
    if (job.level != Level::Thorough || verdicts.iter().all(Vec::is_empty))
        && let Some(error) = first_error
    {
        return Err(failure_of(&error));
    }
    Ok(verdicts
        .iter()
        .map(|v| {
            if v.len() == passes {
                prompt::decide(v)
            } else {
                None
            }
        })
        .collect())
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::pr_review::Severity;
    use std::sync::Mutex;

    /// A reviewer that answers from a script: finders by the angle named in the prompt, checks
    /// by the title of the candidate.
    type Script = Box<dyn Fn(&str) -> Result<String, CallError> + Send + Sync>;

    pub(crate) struct Scripted {
        pub(crate) finder: Script,
        pub(crate) checker: Script,
        pub(crate) calls: Mutex<Vec<String>>,
    }

    #[async_trait]
    impl Reviewer for Scripted {
        fn installed(&self, _kind: AgentKind) -> bool {
            true
        }

        async fn ask(
            &self,
            _kind: AgentKind,
            _model: &str,
            _dir: &Path,
            (_system, user): (&str, &str),
            _wait: Duration,
        ) -> Result<Reply, CallError> {
            self.calls.lock().unwrap().push(user.to_owned());
            let text = if user.contains("Your task is to refute it") {
                (self.checker)(user)?
            } else {
                (self.finder)(user)?
            };
            Ok(Reply {
                text,
                usage: crate::triage::agent::Usage {
                    input: 10,
                    cached: 0,
                    output: 2,
                    cost_usd: None,
                },
            })
        }
    }

    pub(crate) const DIFF: &str = "diff --git a/src/a.rs b/src/a.rs
--- a/src/a.rs
+++ b/src/a.rs
@@ -1,2 +1,4 @@
 fn a(items: &[u8]) -> usize {
+    let n = items.len() - 1;
+    n
 }
";

    fn subject() -> Subject {
        Subject {
            repo: "o/r".into(),
            pull: 3,
            title: "Count items".into(),
            base: "dev".into(),
            diff: DIFF.into(),
            language: "English".into(),
            ..Subject::default()
        }
    }

    pub(crate) fn bug_finder(user: &str) -> Result<String, CallError> {
        Ok(
            if user.contains("edge cases:") || user.contains("logic errors") {
                r#"[{"path":"src/a.rs","line":2,"severity":"important","title":"Underflow on an empty list","detail":"items.len() - 1 panics for an empty slice."},
                {"path":"src/a.rs","line":3,"severity":"note","title":"Style of the return","detail":"prefer an expression"}]"#.to_owned()
            } else {
                "[]".to_owned()
            },
        )
    }

    pub(crate) fn refute_style(user: &str) -> Result<String, CallError> {
        if user.contains("For each candidate") {
            let verdicts: Vec<_> = user
                .split("\nCandidate ")
                .skip(1)
                .map(|block| {
                    let (index, rest) = block.split_once(" at `").unwrap();
                    let index: usize = index.parse().unwrap();
                    let title = rest.lines().nth(2).unwrap();
                    let confirmed = title == "Underflow on an empty list";
                    serde_json::json!({
                        "index": index,
                        "verdict": if confirmed { "confirmed" } else { "refuted" },
                        "severity": "important",
                        "reason": if confirmed { "len() - 1 on 0" } else { "a preference" }
                    })
                })
                .collect();
            return Ok(serde_json::to_string(&verdicts).unwrap());
        }
        Ok(if user.contains("Style of the return") {
            r#"{"verdict":"refuted","reason":"a preference"}"#.to_owned()
        } else {
            r#"{"verdict":"confirmed","severity":"important","reason":"len() - 1 on 0"}"#.to_owned()
        })
    }

    fn job<'a>(level: Level, subject: &'a Subject, diff: &'a Diff) -> Job<'a> {
        Job {
            kind: AgentKind::ClaudeCode,
            model: "m",
            level,
            subject,
            diff,
            dir: Path::new("."),
            max_parallel: PARALLEL_CALLS,
            knowledge: "",
        }
    }

    /// Contract (#2134, #2422): what several angles report once is one finding; what the check
    /// refutes is not reported; small diffs in Standard stay within <= 2 calls.
    #[tokio::test]
    async fn only_what_survives_the_check_is_reported() {
        let reviewer = Scripted {
            finder: Box::new(bug_finder),
            checker: Box::new(refute_style),
            calls: Mutex::new(Vec::new()),
        };
        let (subject, diff) = (subject(), Diff::parse(DIFF));
        let ran = review(&reviewer, job(Level::Standard, &subject, &diff))
            .await
            .unwrap();
        assert_eq!(ran.confirmed.len(), 1);
        assert_eq!(ran.confirmed[0].title, "Underflow on an empty list");
        assert_eq!(ran.confirmed[0].severity, Severity::Important);
        assert_eq!(ran.candidates, 2);
        assert_eq!(ran.refuted, 1);
        // Small diff in Standard: one combined finder, one batched check of both candidates.
        assert_eq!(reviewer.calls.lock().unwrap().len(), 2);
        assert_eq!(ran.spent.calls, 2);
    }

    #[tokio::test]
    async fn test_and_ci_guidance_reports_notes_and_respects_a_local_exception() {
        use crate::forge_language::Locale;
        use crate::repository_instructions::{Instructions, Source};

        let diff = "diff --git a/tests/e2e/cart.spec.ts b/tests/e2e/cart.spec.ts\n\
--- a/tests/e2e/cart.spec.ts\n+++ b/tests/e2e/cart.spec.ts\n@@ -1 +1,2 @@\n existingTest();\n\
+test('rejects negative quantities', () => checkout(-1));\n\
diff --git a/.github/workflows/check.yml b/.github/workflows/check.yml\n\
--- /dev/null\n+++ b/.github/workflows/check.yml\n@@ -0,0 +1,7 @@\n\
+on: push\n+jobs:\n+  check:\n+    runs-on: ubuntu-latest\n+    steps:\n+      - run: npm ci\n+      - run: npm test\n";
        let candidates = r#"[
            {"path":"tests/e2e/cart.spec.ts","line":2,"severity":"important","guidance":true,
             "title":"Duplicate E2E coverage","detail":"cart.unit.ts already checks negative quantities."},
            {"path":".github/workflows/check.yml","line":1,"severity":"important","guidance":true,
             "title":"Missing path filters","detail":"Documentation-only pushes run npm test."},
            {"path":".github/workflows/check.yml","line":6,"severity":"important","guidance":true,
             "title":"Missing dependency cache","detail":"Each run downloads the dependencies again."}
        ]"#;
        let exception =
            "Run check.yml for documentation pushes because npm test validates the docs examples.";
        let reviewer = Scripted {
            finder: Box::new(move |prompt| {
                assert!(prompt.contains("Cover each behaviour at the lowest suitable level"));
                assert!(prompt.contains("redundant end-to-end coverage"));
                assert!(prompt.contains("missing path filters or caches"));
                assert!(prompt.contains("on: push"));
                assert!(prompt.contains("checkout(-1)"));
                Ok(candidates.to_owned())
            }),
            checker: Box::new(move |prompt| {
                assert!(
                    prompt.contains("refute guidance findings covered by a repository exception")
                );
                Ok(prompt
                    .split("\nCandidate ")
                    .skip(1)
                    .map(|block| {
                        let (index, _) = block.split_once(" at `").unwrap();
                        serde_json::json!({
                            "index": index.parse::<usize>().unwrap(),
                            "verdict": if prompt.contains(exception) && block.contains("Missing path filters") {
                                "refuted"
                            } else {
                                "confirmed"
                            },
                            "severity": "important"
                        })
                    })
                    .collect::<serde_json::Value>()
                    .to_string())
            }),
            calls: Mutex::new(Vec::new()),
        };
        let parsed = Diff::parse(diff);
        let mut instructions = Instructions::default();
        for expected in [3, 2] {
            let subject = Subject {
                diff: diff.into(),
                repository_guidance: instructions.prompt(Locale::En),
                ..subject()
            };
            let ran = review(&reviewer, job(Level::Quick, &subject, &parsed))
                .await
                .unwrap();
            assert_eq!(ran.confirmed.len(), expected);
            assert!(ran.confirmed.iter().all(|c| c.severity == Severity::Note));
            instructions.sources = vec![Source {
                path: "CLAUDE.local.md".into(),
                text: exception.into(),
                local: true,
            }];
        }
    }

    #[tokio::test]
    async fn docs_diff_skips_irrelevant_lenses_and_high_risk_keeps_full_depth() {
        let docs_diff_text = "diff --git a/manual/guide.md b/manual/guide.md\n\
--- a/manual/guide.md\n\
+++ b/manual/guide.md\n\
@@ -1,1 +1,3 @@\n\
 # Guide\n\
+Updated text\n\
+More text\n";
        let docs_subject = Subject {
            diff: docs_diff_text.into(),
            ..subject()
        };
        let docs_diff = Diff::parse(docs_diff_text);
        let docs_reviewer = Scripted {
            finder: Box::new(|_| Ok("[]".to_owned())),
            checker: Box::new(|_| Ok("[]".to_owned())),
            calls: Mutex::new(Vec::new()),
        };
        let ran = review(
            &docs_reviewer,
            job(Level::Standard, &docs_subject, &docs_diff),
        )
        .await
        .unwrap();
        assert_eq!(ran.spent.calls, 1);
        {
            let calls = docs_reviewer.calls.lock().unwrap();
            assert_eq!(calls.len(), 1);
            assert!(calls[0].contains("contracts and APIs:"));
            assert!(calls[0].contains("logic errors:"));
            assert!(!calls[0].contains("security: injection"));
            assert!(!calls[0].contains("edge cases:"));
        }

        // High-risk 2-line diff still runs all 5 separate finders in Standard.
        let risky_diff_text = DIFF.replace("src/a.rs", "src/auth/token.rs");
        let risky_subject = Subject {
            diff: risky_diff_text.clone(),
            ..subject()
        };
        let risky_diff = Diff::parse(&risky_diff_text);
        let risky_reviewer = Scripted {
            finder: Box::new(|_| Ok("[]".to_owned())),
            checker: Box::new(|_| Ok("[]".to_owned())),
            calls: Mutex::new(Vec::new()),
        };
        let ran = review(
            &risky_reviewer,
            job(Level::Standard, &risky_subject, &risky_diff),
        )
        .await
        .unwrap();
        assert_eq!(ran.spent.calls, 5);
    }

    #[test]
    fn review_parallel_calls_follow_configured_worker_limit() {
        assert_eq!(parallel_calls(0), 1);
        assert_eq!(parallel_calls(1), 1);
        assert_eq!(parallel_calls(2), 2);
        assert_eq!(parallel_calls(PARALLEL_CALLS), PARALLEL_CALLS);
        assert_eq!(parallel_calls(8), PARALLEL_CALLS);
    }

    #[tokio::test]
    async fn incomplete_standard_batch_fails_and_counts_the_reply() {
        let reviewer = Scripted {
            finder: Box::new(bug_finder),
            checker: Box::new(|_| Ok(r#"[{"index":0,"verdict":"refuted"}]"#.to_owned())),
            calls: Mutex::new(Vec::new()),
        };
        let (failure, spent) = review(
            &reviewer,
            job(Level::Standard, &subject(), &Diff::parse(DIFF)),
        )
        .await
        .unwrap_err();
        assert_eq!(failure, Failure::Agent);
        assert_eq!(spent.calls, 2);
    }

    #[tokio::test]
    async fn standard_batch_timeout_fails_the_review_and_preserves_usage() {
        // Large diff (> 200 lines) across 3 files so Standard uses Full profile (5 finders,
        // check_batch_size = 4).
        let mut big = String::new();
        for file in ["src/a.rs", "src/b.rs", "src/c.rs"] {
            big.push_str(&format!(
                "diff --git a/{file} b/{file}\n--- a/{file}\n+++ b/{file}\n@@ -1,1 +1,81 @@\n"
            ));
            for i in 1..=80 {
                big.push_str(&format!("+let v{i} = {i};\n"));
            }
        }
        let big_subject = Subject {
            diff: big.clone(),
            ..subject()
        };
        let big_diff = Diff::parse(&big);
        let reviewer = Scripted {
            finder: Box::new(|user| {
                if user.contains("logic errors:") {
                    Ok(r#"[
                        {"path":"src/a.rs","line":1,"severity":"important","title":"Missing input validation","detail":"d"},
                        {"path":"src/a.rs","line":10,"severity":"important","title":"Offset overflows on append","detail":"d"},
                        {"path":"src/b.rs","line":1,"severity":"important","title":"Missing input validation","detail":"d"},
                        {"path":"src/b.rs","line":10,"severity":"important","title":"Offset overflows on append","detail":"d"},
                        {"path":"src/c.rs","line":1,"severity":"important","title":"Missing input validation","detail":"d"},
                        {"path":"src/c.rs","line":10,"severity":"important","title":"Offset overflows on append","detail":"d"}
                    ]"#.to_owned())
                } else {
                    Ok("[]".to_owned())
                }
            }),
            checker: Box::new(|user| {
                // Fail the batch containing src/c.rs, confirm the other batch.
                if user.contains("at `src/c.rs:") {
                    Err(CallError::Timeout)
                } else {
                    Ok(r#"[
                        {"index":0,"verdict":"confirmed","severity":"important","reason":"ok"},
                        {"index":1,"verdict":"confirmed","severity":"important","reason":"ok"},
                        {"index":2,"verdict":"confirmed","severity":"important","reason":"ok"},
                        {"index":3,"verdict":"refuted","reason":"handled"}
                    ]"#
                    .to_owned())
                }
            }),
            calls: Mutex::new(Vec::new()),
        };
        let (failure, spent) = review(&reviewer, job(Level::Standard, &big_subject, &big_diff))
            .await
            .unwrap_err();
        assert_eq!(failure, Failure::Agent);
        // Five finders and two verifier calls, one of which timed out.
        assert_eq!(reviewer.calls.lock().unwrap().len(), 7);
        assert_eq!(spent.calls, 6);
    }

    #[test]
    fn batch_candidates_groups_by_file_with_minimal_batches() {
        let mk = |path: &str, line: u64| Candidate {
            path: path.into(),
            line: Some(line),
            end_line: None,
            severity: Severity::Important,
            title: format!("{path}:{line}"),
            detail: String::new(),
            lenses: [Lens::Logic].into(),
        };
        let list = vec![
            mk("a.rs", 1),
            mk("a.rs", 2),
            mk("b.rs", 1),
            mk("b.rs", 2),
            mk("b.rs", 3),
            mk("c.rs", 1),
            mk("c.rs", 2),
        ];
        let batches = batch_candidates(&list, 4);
        assert_eq!(batches.len(), 2, "ceil(7/4) == 2 batches");
        assert!(batches.iter().all(|b| b.len() <= 4));
        // Every file stays in a single batch without being split.
        for file in ["a.rs", "b.rs", "c.rs"] {
            let in_batches = batches
                .iter()
                .filter(|b| b.iter().any(|&i| list[i].path == file))
                .count();
            assert_eq!(in_batches, 1, "{file} should stay together");
        }
        assert_eq!(batch_candidates(&list, 1).len(), 7);
    }

    #[tokio::test]
    async fn thorough_fails_when_all_verifiers_time_out() {
        let reviewer = Scripted {
            finder: Box::new(bug_finder),
            checker: Box::new(|_| Err(CallError::Timeout)),
            calls: Mutex::new(Vec::new()),
        };
        let (subject, diff) = (subject(), Diff::parse(DIFF));
        let (failure, spent) = review(&reviewer, job(Level::Thorough, &subject, &diff))
            .await
            .expect_err("total verifier failure must not produce a clean review");
        assert_eq!(failure, failure_of(&CallError::Timeout));
        assert_eq!(spent.calls, 5);
    }

    #[tokio::test]
    async fn thorough_keeps_complete_confirmations_after_another_check_times_out() {
        let calls = Mutex::new(0);
        let reviewer = Scripted {
            finder: Box::new(bug_finder),
            checker: Box::new(move |user| {
                if user.contains("Style of the return") {
                    let mut count = calls.lock().unwrap();
                    *count += 1;
                    if *count == 1 {
                        return Err(CallError::Timeout);
                    }
                }
                Ok(r#"{"verdict":"confirmed","severity":"important"}"#.into())
            }),
            calls: Mutex::new(Vec::new()),
        };
        let (subject, diff) = (subject(), Diff::parse(DIFF));
        let ran = review(&reviewer, job(Level::Thorough, &subject, &diff))
            .await
            .unwrap();
        assert_eq!(ran.confirmed.len(), 1);
        assert_eq!(ran.confirmed[0].title, "Underflow on an empty list");
        assert_eq!(ran.refuted, 1);
        assert_eq!(ran.spent.calls, 8);
    }

    #[test]
    fn batch_fixture_follows_candidate_content_and_order() {
        let candidates = super::super::findings::parse_candidates(
            &bug_finder("logic errors").unwrap(),
            &[Lens::Logic],
            &Diff::parse(DIFF),
        );
        let reversed: Vec<_> = candidates.into_iter().rev().collect();
        let reply = refute_style(&prompt::check_all(&subject(), &reversed)).unwrap();
        assert_eq!(
            prompt::parse_check_all(&reply, &reversed),
            vec![
                Some(Verdict::Refuted),
                Some(Verdict::Confirmed(Severity::Important))
            ]
        );
        let empty = refute_style(&prompt::check_all(&subject(), &[])).unwrap();
        assert_eq!(empty, "[]");
    }

    #[tokio::test]
    async fn full_profile_merges_duplicates_from_multiple_finders() {
        let reviewer = Scripted {
            finder: Box::new(bug_finder),
            checker: Box::new(refute_style),
            calls: Mutex::new(Vec::new()),
        };
        let mut subject = subject();
        subject
            .diff
            .push_str("diff --git a/ci b/ci\nold mode 100644\nnew mode 100755\n");
        let diff = Diff::parse(&subject.diff);
        let ran = review(&reviewer, job(Level::Standard, &subject, &diff))
            .await
            .unwrap();
        assert_eq!(ran.candidates, 2);
        assert_eq!(ran.confirmed.len(), 1);
        assert!(ran.confirmed[0].lenses.contains(&Lens::Logic));
        assert!(ran.confirmed[0].lenses.contains(&Lens::EdgeCases));
        assert_eq!(ran.spent.calls, 6);
    }

    #[tokio::test]
    async fn thorough_needs_both_checks_and_quick_checks_once() {
        let flip = Mutex::new(false);
        let reviewer = Scripted {
            finder: Box::new(bug_finder),
            checker: Box::new(move |user| {
                let mut f = flip.lock().unwrap();
                *f = !*f;
                if *f {
                    refute_style(user)
                } else {
                    Ok(r#"{"verdict":"refuted"}"#.to_owned())
                }
            }),
            calls: Mutex::new(Vec::new()),
        };
        let (subject, diff) = (subject(), Diff::parse(DIFF));
        let ran = review(&reviewer, job(Level::Thorough, &subject, &diff))
            .await
            .unwrap();
        assert!(ran.confirmed.is_empty(), "one of the two checks refuted it");
        // Quick: one finder over all angles, one check of all candidates (a list answer).
        let quick = Scripted {
            finder: Box::new(bug_finder),
            checker: Box::new(|_| Ok(String::new())),
            calls: Mutex::new(Vec::new()),
        };
        let ran = review(&quick, job(Level::Quick, &subject, &diff))
            .await
            .unwrap();
        let calls = quick.calls.lock().unwrap();
        assert_eq!(calls.len(), 2);
        assert!(calls[1].contains("For each candidate"));
        assert!(ran.confirmed.is_empty(), "an empty check answer refutes");
    }

    #[tokio::test]
    async fn a_review_that_read_nothing_fails() {
        let reviewer = Scripted {
            finder: Box::new(|_| Err(CallError::Limit { until: None })),
            checker: Box::new(refute_style),
            calls: Mutex::new(Vec::new()),
        };
        let (subject, diff) = (subject(), Diff::parse(DIFF));
        assert_eq!(
            review(&reviewer, job(Level::Standard, &subject, &diff)).await,
            Err((Failure::Limit, Spent::default()))
        );
        let checks_fail = Scripted {
            finder: Box::new(bug_finder),
            checker: Box::new(|_| Err(CallError::SignedOut)),
            calls: Mutex::new(Vec::new()),
        };
        // The finders answered: what they used counts although the review failed (#2386).
        let Err((failure, spent)) =
            review(&checks_fail, job(Level::Standard, &subject, &diff)).await
        else {
            panic!("the checks failed");
        };
        assert_eq!(failure, Failure::Login);
        assert_eq!((spent.calls, spent.input, spent.uncosted), (1, 10, 1));
        assert_eq!(spent.cost(), None, "no agent reported a cost");
    }

    /// Acceptance (#2350): weakened checks in fixture diffs become important findings in the
    /// review pipeline unless the counter-check refutes them; a harmless diff produces none.
    #[tokio::test]
    async fn review_catches_weakened_checks_and_leaves_harmless_diffs_clean() {
        let confirm_all =
            || Scripted {
                finder: Box::new(|_| Ok("[]".to_owned())),
                checker: Box::new(|_| {
                    Ok(r#"{"verdict":"confirmed","severity":"important","reason":"weakens check"}"#
                    .to_owned())
                }),
                calls: Mutex::new(Vec::new()),
            };
        let fixtures = [
            (
                "deleted assertion",
                "diff --git a/src/a.rs b/src/a.rs\n--- a/src/a.rs\n+++ b/src/a.rs\n\
                 @@ -1,4 +1,3 @@ fn t() {\n let x = run();\n-assert_eq!(x, 1);\n }\n",
            ),
            (
                "ignored test",
                "diff --git a/src/a.rs b/src/a.rs\n--- a/src/a.rs\n+++ b/src/a.rs\n\
                 @@ -1,2 +1,3 @@\n #[test]\n+#[ignore]\n fn t() { assert_eq!(1, 1); }\n",
            ),
            (
                "skipped js test",
                "diff --git a/src/a.test.ts b/src/a.test.ts\n--- a/src/a.test.ts\n+++ b/src/a.test.ts\n\
                 @@ -1,2 +1,2 @@\n-test(\"ok\", () => {\n+test.skip(\"ok\", () => {\n expect(run()).toBe(1);\n",
            ),
            (
                "loosened rule",
                "diff --git a/.gitoodo/promises.md b/.gitoodo/promises.md\n\
                 --- a/.gitoodo/promises.md\n+++ b/.gitoodo/promises.md\n\
                 @@ -1,2 +1,2 @@\n-- merge: hold\n+- merge: allow\n",
            ),
        ];
        for (label, raw) in fixtures {
            let reviewer = confirm_all();
            let subj = Subject {
                diff: raw.into(),
                ..subject()
            };
            let diff = Diff::parse(raw);
            let ran = review(&reviewer, job(Level::Standard, &subj, &diff))
                .await
                .unwrap();
            assert_eq!(ran.confirmed.len(), 1, "{label}: {:?}", ran.confirmed);
            assert_eq!(ran.confirmed[0].severity, Severity::Important, "{label}");
            assert!(
                ran.confirmed[0].lenses.contains(&Lens::WeakenedChecks),
                "{label}"
            );
        }
        // Harmless diff -> no finding.
        let reviewer = confirm_all();
        let (subj, diff) = (subject(), Diff::parse(DIFF));
        let ran = review(&reviewer, job(Level::Standard, &subj, &diff))
            .await
            .unwrap();
        assert!(ran.confirmed.is_empty(), "{:?}", ran.confirmed);
    }

    #[test]
    fn review_calls_read_only() {
        let claude = args(AgentKind::ClaudeCode, "opus", "rules", "/w");
        assert!(
            claude
                .windows(2)
                .any(|w| w == ["--tools", "Read,Grep,Glob"])
        );
        assert!(claude.windows(2).any(|w| w == ["--model", "opus"]));
        assert!(claude.windows(2).any(|w| w == ["--effort", "medium"]));
        assert_eq!(claude.last().map(String::as_str), Some("rules"));
        let codex = args(AgentKind::Codex, "gpt", "rules", "/w");
        assert_eq!(&codex[..3], ["exec", "-m", "gpt"]);
        assert!(
            codex
                .windows(2)
                .any(|w| w == ["-c", crate::agent::worker::CODEX_REASONING_EFFORT_MEDIUM])
        );
        assert!(codex.windows(2).any(|w| w == ["-s", "read-only"]));
        assert_eq!(codex.last().map(String::as_str), Some("-"));
        let gemini = args(AgentKind::Gemini, "", "rules", "/w");
        assert_eq!(gemini[0], "--output-format");
        assert!(!gemini.contains(&"--model".to_owned()));
        assert!(args(AgentKind::Pi, "x", "r", "/w").contains(&"read,grep,find,ls".to_owned()));
    }
}
