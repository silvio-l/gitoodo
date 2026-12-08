//! An approved test run of a repository's own app with a real test account (#2083).
//!
//! A worker that has to measure or check its repository's app against a real forge
//! (`gitoodo worker test-run`) never sees the account's token. Gitoodo starts the run itself:
//!
//! 1. A person approves it on the issue, once per issue, machine and commit: the answer `yes` to
//!    question 1 of a block whose id is [`APPROVAL_ID`] (or starts with `test-run-`), a yes/no
//!    question that names the machine and the commit. The rules of who may approve are those of
//!    a branch replace (`crate::branch_replace`): a trusted person's newest answer counts, a
//!    choice never approves, and a later `no` withdraws it.
//! 2. The main host reads the token of the repository's test account (`test_account` in
//!    `orchestration.json`) from its own store and hands it, with the account's settings entry,
//!    to the service of the machine that runs the worker ([`TestGrant`]); never to the worker.
//! 3. That service ([`start`]) clones the approved commit afresh from the worker's worktree into
//!    a private folder of its state folder, builds it with the repository's own build command
//!    (without the token) and starts its start command with the token in that process's
//!    environment only ([`grant_env`]). Both commands come from [`SPEC_FILE`] of the approved
//!    commit. Output goes to log files with the token blanked out.
//! 4. The run ends with `gitoodo worker test-run --stop`, a new run of the issue, the end of the
//!    worker's run or after [`MAX_LIFETIME`]: the start command's process group is ended.
//!
//! The person chose to trust the machine's operating system account for such a run (other
//! processes of the same user may read the started processes' environment, `docs/security.md`).

use crate::branch_replace::newest_decision;
use crate::model::Comment;
use crate::store::settings::AccountConfig;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::io::{BufRead as _, Write as _};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, LazyLock, Mutex, PoisonError};
use std::time::{Duration, Instant};

/// The `id` of the question block whose answer approves a test run.
pub const APPROVAL_ID: &str = "test-run";

/// The repository's file that names its build and start command, read from the approved commit.
pub const SPEC_FILE: &str = ".gitoodo/test-run.json";

/// The test account's settings entry as JSON (id, kind, label, base URL, login; no token).
pub const ACCOUNT_ENV: &str = "GITOODO_TEST_ACCOUNT";
/// The name of the variable that holds the test account's token (`GITOODO_TOKEN_<ID>`).
pub const TOKEN_VAR_ENV: &str = "GITOODO_TEST_TOKEN_VAR";
/// The run's private folder; the commands may keep their profile, state and logs below it.
pub const RUN_DIR_ENV: &str = "GITOODO_TEST_RUN_DIR";

/// The longest a test run lives before Gitoodo ends it.
pub const MAX_LIFETIME: Duration = Duration::from_secs(4 * 60 * 60);

/// Most arguments of one command in [`SPEC_FILE`], and their total length.
const MAX_ARGS: usize = 32;
const MAX_ARGS_BYTES: usize = 4096;

/// Whether `id` is an approval block's id: [`APPROVAL_ID`] itself or `test-run-…`.
#[must_use]
pub fn is_approval_id(id: &str) -> bool {
    id == APPROVAL_ID
        || id
            .strip_prefix(APPROVAL_ID)
            .is_some_and(|rest| rest.starts_with('-'))
}

/// Why a test run is not approved.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Refusal {
    /// No trusted person answered `yes` to an approval block (or the newest answer refuses).
    NotApproved,
    /// The approved block names neither this commit nor another one of the run.
    OtherCommit,
    /// The approved block does not name the machine the run is for.
    OtherMachine,
}

/// The approval of a test run of `commit` (a full id) on the machine with one of `machines` (its
/// names) in `comments` (oldest first): the login of the person who approved it.
///
/// # Errors
/// What is missing for the approval.
pub fn approved(
    comments: &[Comment],
    trusted: &dyn Fn(&str) -> bool,
    machines: &[String],
    commit: &str,
) -> Result<(String, u64), Refusal> {
    let (yes, by, block, answer_id) =
        newest_decision(comments, trusted, &is_approval_id).ok_or(Refusal::NotApproved)?;
    let question = block
        .questions
        .iter()
        .find(|q| q.number == 1 && q.kind == crate::question::QuestionKind::Yesno && yes)
        .ok_or(Refusal::NotApproved)?;
    if !matches!(commit.len(), 40 | 64)
        || !commit.bytes().all(|b| b.is_ascii_hexdigit())
        || !question
            .text
            .split(|c: char| !c.is_alphanumeric())
            .any(|w| w.eq_ignore_ascii_case(commit))
    {
        return Err(Refusal::OtherCommit);
    }
    if !names_machine(&question.text, machines) {
        return Err(Refusal::OtherMachine);
    }
    Ok((by, answer_id))
}

/// Whether the approved question names this machine.
fn names_machine(question: &str, machines: &[String]) -> bool {
    question
        .split(|c: char| !(c.is_alphanumeric() || matches!(c, '-' | '_' | '.')))
        .map(|w| w.trim_matches('.'))
        .filter(|w| !w.is_empty())
        .any(|word| {
            machines
                .iter()
                .any(|m| !m.is_empty() && m.eq_ignore_ascii_case(word))
        })
}

/// What a worker reads when its test run is not approved: how to ask for the approval.
#[must_use]
pub fn ask_hint(refusal: &Refusal, machine: &str, commit: &str, account: &str) -> String {
    let why = match refusal {
        Refusal::NotApproved => "no person approved it on the issue",
        Refusal::OtherCommit => "the approval names another commit",
        Refusal::OtherMachine => "the approval names another machine",
    };
    format!(
        "{why}. Ask with `gitoodo ask`, id `{APPROVAL_ID}`, and make question 1 a yes/no question \
         whether Gitoodo may build commit {commit} freshly on {machine} and start it there with \
         the test account {account} (with all of that account's permissions); name the commit \
         {commit} and the machine {machine} in question 1. After a yes run `gitoodo worker \
         test-run` again."
    )
}

/// The build and start command of a repository's test run ([`SPEC_FILE`]): argument lists, the
/// program first. A program with a path is relative to the checkout.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Spec {
    /// Builds the checkout; runs without the token. Absent: nothing is built.
    #[serde(default)]
    pub build: Vec<String>,
    /// Starts the app and its test services with the token; required.
    pub start: Vec<String>,
}

impl Spec {
    /// Reads and checks the text of [`SPEC_FILE`].
    ///
    /// # Errors
    /// Not JSON of that shape, an empty start command or arguments out of bounds.
    pub fn parse(text: &str) -> Result<Self, String> {
        let spec: Self =
            serde_json::from_str(text).map_err(|e| format!("{SPEC_FILE} is not valid: {e}"))?;
        if spec.start.is_empty() {
            return Err(format!("{SPEC_FILE} names no start command"));
        }
        for command in [&spec.build, &spec.start] {
            if command.len() > MAX_ARGS
                || command.iter().map(String::len).sum::<usize>() > MAX_ARGS_BYTES
                || command.iter().any(|a| a.contains('\0'))
                || command.first().is_some_and(|p| p.trim().is_empty())
            {
                return Err(format!("{SPEC_FILE} has a command out of bounds"));
            }
        }
        Ok(spec)
    }
}

/// What the main host hands the service of the worker's machine for one approved run: the test
/// account's settings entry and its token. Its `Debug` never shows the token.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TestGrant {
    pub account: AccountConfig,
    pub token: String,
}

impl std::fmt::Debug for TestGrant {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TestGrant")
            .field("account", &self.account.id)
            .field("token", &"<redacted>")
            .finish()
    }
}

/// The environment the start command gets on top of the service's own: the account entry, the
/// name of its token variable, the token under that name and the run's folder.
#[must_use]
pub fn grant_env(grant: &TestGrant, dir: &Path) -> Vec<(String, String)> {
    let var = crate::secrets::service_token_env(&grant.account.id);
    vec![
        (
            ACCOUNT_ENV.to_owned(),
            serde_json::to_string(&grant.account).unwrap_or_default(),
        ),
        (TOKEN_VAR_ENV.to_owned(), var.clone()),
        (var, grant.token.clone()),
        (RUN_DIR_ENV.to_owned(), dir.display().to_string()),
    ]
}

/// The full id of `rev` in the git checkout `worktree`.
///
/// # Errors
/// git fails or `rev` is no commit there.
pub fn full_commit(worktree: &Path, rev: &str) -> Result<String, String> {
    if rev.starts_with('-') || rev.is_empty() || rev.len() > 256 {
        return Err(format!("`{rev}` is no commit"));
    }
    let out = Command::new("git")
        .arg("-C")
        .arg(worktree)
        .args(["rev-parse", "--verify", "--quiet", "--end-of-options"])
        .arg(format!("{rev}^{{commit}}"))
        .stdin(Stdio::null())
        .output()
        .map_err(|e| format!("cannot run git: {e}"))?;
    let id = String::from_utf8_lossy(&out.stdout).trim().to_owned();
    if !out.status.success() || id.is_empty() {
        return Err(format!("`{rev}` is no commit of this worktree"));
    }
    Ok(id)
}

/// The folder of the test run of `issue` below `root` (`<state>/test-runs`).
#[must_use]
pub fn run_dir(root: &Path, issue: &str) -> PathBuf {
    let slug: String = issue
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect();
    root.join(slug)
}

/// Where a started run lives: its folder and the files a worker reads.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Started {
    pub dir: PathBuf,
}

impl Started {
    /// What the worker is told.
    #[must_use]
    pub fn message(&self, commit: &str) -> String {
        let short = &commit[..commit.len().min(12)];
        format!(
            "test run of {short} started in {dir}: Gitoodo builds the commit afresh, then starts \
             it with the test account. Follow `status.json` there (preparing, building, \
             starting, running, failed, stopped); the output is in `build.log` and `start.log`. \
             The token is only in the started processes. End the run with `gitoodo worker \
             test-run --stop` when you are done.",
            dir = self.dir.display()
        )
    }
}

/// One run in progress: how to end it.
struct Handle {
    cancel: Arc<AtomicBool>,
    child: Arc<Mutex<Option<u32>>>,
}

static RUNS: LazyLock<Mutex<HashMap<String, Handle>>> = LazyLock::new(Mutex::default);

fn runs() -> std::sync::MutexGuard<'static, HashMap<String, Handle>> {
    RUNS.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Ends the test run of `issue`, if one runs: its build or its start command's process group.
/// `true` when there was one.
pub fn stop(issue: &str) -> bool {
    let Some(handle) = runs().remove(issue) else {
        return false;
    };
    handle.cancel.store(true, Ordering::SeqCst);
    let pid = *handle.child.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some(pid) = pid {
        end_group(pid);
    }
    tracing::info!(event = "test_run.stopped", issue = %issue, "test run ended");
    true
}

/// Starts the test run of `issue`: the approved `commit` of `worktree`, cloned afresh below
/// `root`, built and started with `grant` on a thread of its own. An earlier run of the issue
/// ends first.
///
/// # Errors
/// The run's folder cannot be made.
pub fn start(
    root: &Path,
    issue: &str,
    worktree: &Path,
    commit: &str,
    grant: TestGrant,
) -> Result<Started, String> {
    // A token that came over the wire from the main host is scrubbed from this machine's logs too.
    crate::logging::register_secret(&grant.token);
    stop(issue);
    let parent = run_dir(root, issue);
    private_dir(&parent).map_err(|e| format!("cannot make the run folder: {e}"))?;
    let dir = tempfile::Builder::new()
        .prefix("run-")
        .tempdir_in(parent)
        .map_err(|e| format!("cannot make the run folder: {e}"))?
        .keep();
    write_status(&dir, "preparing", commit, None);
    let handle = Handle {
        cancel: Arc::new(AtomicBool::new(false)),
        child: Arc::new(Mutex::new(None)),
    };
    let job = Job {
        dir: dir.clone(),
        worktree: worktree.to_path_buf(),
        commit: commit.to_owned(),
        grant,
        cancel: Arc::clone(&handle.cancel),
        child: Arc::clone(&handle.child),
    };
    runs().insert(issue.to_owned(), handle);
    let issue = issue.to_owned();
    std::thread::Builder::new()
        .name("test-run".into())
        .spawn(move || {
            let cancel = Arc::clone(&job.cancel);
            let result = job.run();
            let (state, message) = match &result {
                Ok(()) => ("stopped", None),
                Err(e) if cancel.load(Ordering::SeqCst) => ("stopped", Some(e.as_str())),
                Err(e) => ("failed", Some(e.as_str())),
            };
            write_status(&job.dir, state, &job.commit, message);
            if let Err(error) = &result {
                tracing::info!(event = "test_run.ended", issue = %issue, error = %error, "test run ended");
            }
            // Only this run's own handle goes; a newer run of the issue keeps its.
            let mut runs = runs();
            if runs
                .get(&issue)
                .is_some_and(|h| Arc::ptr_eq(&h.cancel, &cancel))
            {
                runs.remove(&issue);
            }
        })
        .map_err(|e| format!("cannot start the test run: {e}"))?;
    Ok(Started { dir })
}

/// The work of one run, on its own thread.
struct Job {
    dir: PathBuf,
    worktree: PathBuf,
    commit: String,
    grant: TestGrant,
    cancel: Arc<AtomicBool>,
    child: Arc<Mutex<Option<u32>>>,
}

impl Job {
    fn run(&self) -> Result<(), String> {
        let scratch =
            tempfile::tempdir_in(&self.dir).map_err(|e| format!("cannot create checkout: {e}"))?;
        let checkout = scratch.path().join("checkout");
        self.git(&[
            "clone",
            "--quiet",
            "--no-hardlinks",
            "--no-checkout",
            "--",
            &self.worktree.display().to_string(),
            &checkout.display().to_string(),
        ])?;
        self.git(&[
            "-C",
            &checkout.display().to_string(),
            "-c",
            "advice.detachedHead=false",
            "checkout",
            "--quiet",
            "--detach",
            &self.commit,
        ])?;
        let text = std::fs::read_to_string(checkout.join(SPEC_FILE))
            .map_err(|_| format!("the commit has no {SPEC_FILE}"))?;
        let spec = Spec::parse(&text)?;
        if !spec.build.is_empty() {
            write_status(&self.dir, "building", &self.commit, None);
            let mut build = self.command(&checkout, &spec.build)?;
            build.env(RUN_DIR_ENV, &self.dir);
            let child = self.spawn(build, "build.log", None)?;
            let status = self.wait(child, Instant::now() + MAX_LIFETIME)?;
            if !status {
                return Err("the build failed; see build.log".into());
            }
        }
        write_status(&self.dir, "starting", &self.commit, None);
        let mut start = self.command(&checkout, &spec.start)?;
        // Darwin limits UNIX socket addresses to 104 bytes. The service state below the
        // profile must fit even when the dispatcher state lives deep in Application Support.
        #[cfg(target_os = "macos")]
        let profile = tempfile::Builder::new()
            .prefix("gitoodo-test-")
            .tempdir_in("/tmp")
            .map_err(|e| format!("cannot create the isolated test profile: {e}"))?;
        #[cfg(target_os = "macos")]
        start.env(crate::paths::TEST_PROFILE_ENV, profile.path());
        start.envs(grant_env(&self.grant, &self.dir));
        let child = self.spawn(start, "start.log", Some(&self.grant.token))?;
        write_status(&self.dir, "running", &self.commit, None);
        let deadline = Instant::now() + MAX_LIFETIME;
        if !self.wait(child, deadline)? {
            self.end();
            return Err("the start command failed; see start.log".into());
        }
        // The start command may leave the app and its services running in its process group:
        // they live until the run is stopped or its time is up.
        while !self.cancel.load(Ordering::SeqCst) && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(500));
        }
        self.end();
        Ok(())
    }

    fn git(&self, args: &[&str]) -> Result<(), String> {
        let out = Command::new("git")
            .args(args)
            .stdin(Stdio::null())
            .output()
            .map_err(|e| format!("cannot run git: {e}"))?;
        if out.status.success() {
            Ok(())
        } else {
            Err(format!(
                "git {} failed: {}",
                args.iter().find(|a| !a.starts_with('-')).unwrap_or(&""),
                String::from_utf8_lossy(&out.stderr)
                    .lines()
                    .next()
                    .unwrap_or_default()
            ))
        }
    }

    /// The command of `args` in `checkout`, without any forge token of the service's own
    /// environment.
    fn command(&self, checkout: &Path, args: &[String]) -> Result<Command, String> {
        let program = program_in(checkout, &args[0])?;
        let mut command = Command::new(program);
        command.args(&args[1..]).current_dir(checkout);
        for (key, _) in std::env::vars_os() {
            if key
                .to_str()
                .is_some_and(|k| k.starts_with(crate::secrets::SERVICE_TOKEN_ENV_PREFIX))
            {
                command.env_remove(key);
            }
        }
        Ok(command)
    }

    /// Starts `command` in a process group of its own, its output into `log` (with `secret`
    /// blanked out).
    fn spawn(
        &self,
        mut command: Command,
        log: &str,
        secret: Option<&str>,
    ) -> Result<Child, String> {
        command
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        own_group(&mut command);
        if self.cancel.load(Ordering::SeqCst) {
            return Err("the run was stopped".into());
        }
        let file = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(self.dir.join(log))
            .map_err(|e| format!("cannot write {log}: {e}"))?;
        let file = Arc::new(Mutex::new(file));
        let mut child = command
            .spawn()
            .map_err(|e| format!("cannot start `{log}`'s command: {e}"))?;
        *self.child.lock().unwrap_or_else(PoisonError::into_inner) = Some(child.id());
        let secret = secret.map(str::to_owned);
        if let Some(out) = child.stdout.take() {
            copy_redacted(out, Arc::clone(&file), secret.clone());
        }
        if let Some(err) = child.stderr.take() {
            copy_redacted(err, file, secret);
        }
        Ok(child)
    }

    /// Waits for `child` until `deadline` or a stop; `true` when it ended successfully.
    fn wait(&self, mut child: Child, deadline: Instant) -> Result<bool, String> {
        loop {
            if self.cancel.load(Ordering::SeqCst) {
                self.end();
                let _ = child.wait();
                return Err("the run was stopped".into());
            }
            if Instant::now() >= deadline {
                self.end();
                let _ = child.wait();
                return Err("the run's time is up".into());
            }
            match child.try_wait() {
                Ok(Some(status)) => return Ok(status.success()),
                Ok(None) => std::thread::sleep(Duration::from_millis(500)),
                Err(e) => return Err(format!("cannot watch the command: {e}")),
            }
        }
    }

    fn end(&self) {
        let pid = *self.child.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(pid) = pid {
            end_group(pid);
        }
    }
}

/// The program `name` of a command: a relative path inside `checkout` (no `..`), else a name on
/// `PATH`.
fn program_in(checkout: &Path, name: &str) -> Result<PathBuf, String> {
    let path = Path::new(name);
    if path.is_absolute() || !name.contains(['/', '\\']) {
        return Ok(path.to_path_buf());
    }
    if path.components().any(|c| {
        !matches!(
            c,
            std::path::Component::Normal(_) | std::path::Component::CurDir
        )
    }) {
        return Err(format!("{SPEC_FILE} names a program outside the checkout"));
    }
    Ok(checkout.join(path))
}

/// Copies `from` line by line into `to`, every `secret` replaced, on a thread of its own.
fn copy_redacted(
    from: impl std::io::Read + Send + 'static,
    to: Arc<Mutex<std::fs::File>>,
    secret: Option<String>,
) {
    let _ = std::thread::Builder::new()
        .name("test-run-log".into())
        .spawn(move || {
            let mut reader = std::io::BufReader::new(from);
            let mut line = Vec::new();
            loop {
                line.clear();
                match reader.read_until(b'\n', &mut line) {
                    Ok(0) | Err(_) => return,
                    Ok(_) => {}
                }
                let text = String::from_utf8_lossy(&line);
                let text = redact(&text, secret.as_deref());
                let mut file = to.lock().unwrap_or_else(PoisonError::into_inner);
                let _ = file.write_all(text.as_bytes());
            }
        });
}

/// `text` with every occurrence of `secret` replaced.
fn redact(text: &str, secret: Option<&str>) -> String {
    match secret {
        Some(secret) if !secret.is_empty() => text.replace(secret, "<redacted>"),
        _ => text.to_owned(),
    }
}

/// Writes the run's `status.json`.
fn write_status(dir: &Path, state: &str, commit: &str, message: Option<&str>) {
    let status = serde_json::json!({
        "state": state,
        "commit": commit,
        "message": message,
    });
    let tmp = dir.join("status.json.tmp");
    if std::fs::write(&tmp, status.to_string()).is_ok() {
        let _ = std::fs::rename(&tmp, dir.join("status.json"));
    }
}

/// Makes `dir` readable for this user only (where the system has such modes).
fn private_dir(dir: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(dir)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700))?;
    }
    Ok(())
}

fn own_group(command: &mut Command) {
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt as _;
        command.process_group(0);
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt as _;
        // CREATE_NEW_PROCESS_GROUP | CREATE_NO_WINDOW
        command.creation_flags(0x0000_0200 | 0x0800_0000);
    }
}

/// Ends the process group (Windows: the process tree) led by `pid`.
fn end_group(pid: u32) {
    #[cfg(unix)]
    {
        let _ = Command::new("kill")
            .args(["-KILL", "--", &format!("-{pid}")])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt as _;
        let _ = Command::new("taskkill")
            .args(["/PID", &pid.to_string(), "/T", "/F"])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .creation_flags(0x0800_0000)
            .status();
    }
}

#[cfg(test)]
mod tests;
