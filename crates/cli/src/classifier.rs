//! Classifier daemon (spec 6): polls the forges of the app's accounts, keeps the queue snapshots
//! in the volatile SQLite state, builds the read model and answers local requests.
//!
//! Settings are read again before every poll, so account or view changes in the app apply
//! without a restart. Tokens come from the service environment (`GITOODO_TOKEN_<ACCOUNT>`) or
//! the system keychain, never from a file.

mod question_outbox;

use crate::state::StateDb;
use gitoodo_core::activity::{self, Component, Record};
use gitoodo_core::forge::ForgeError;
use gitoodo_core::model::Repo;
use gitoodo_core::orchestration::config::RepoState;
use gitoodo_core::orchestration::dispatch::lease;
use gitoodo_core::orchestration::read_model::{self, PollProblem, ReadModel, Readiness, RepoModel};
use gitoodo_core::paths;
use gitoodo_core::queue::{self, RepoSnapshot};
use gitoodo_core::secrets::{KeyringStore, SecretError, SecretStore, ServiceEnvStore, Token};
use gitoodo_core::service_install;
use gitoodo_core::service_rpc::{self as rpc, MAX_REQUEST, PollTimes, Reply, Request, StatusReply};
use gitoodo_core::store::settings::{AccountConfig, Settings, load_settings};
use gitoodo_core::sync::dashboard::dashboard_view;
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;
use time::OffsetDateTime;
use tokio::io::{AsyncRead, AsyncWrite, BufReader};
use tokio::sync::{Notify, watch};

/// Newest forge writes read after a poll to list the labels it set (#735).
const LABEL_WRITES_READ: usize = 400;
/// How long a status request waits for the first poll after a start.
const FIRST_POLL_WAIT: Duration = Duration::from_secs(120);
/// How long a client may take to send its request line.
const REQUEST_TIMEOUT: Duration = Duration::from_secs(10);

struct Inner {
    outbox: question_outbox::Outbox,
    db: StateDb,
    db_path: PathBuf,
    polled_at: Option<OffsetDateTime>,
    errors: Vec<String>,
    /// Accounts the last poll could not read, counted in the status summary (#1381).
    not_read: usize,
    /// Accounts waiting for keychain approval; rebuilt by every poll (#521).
    approvals_needed: Vec<String>,
    /// Token sources of the last poll (`gitoodo doctor`).
    secret_backend: String,
    model: ReadModel,
    /// The model of the last poll before this start ([`KEPT_MODEL_FILE`]), served to the
    /// dispatcher's placement until the first poll finished.
    kept: Option<ReadModel>,
    /// How far the running poll is (#1421), for the start dialog's count.
    pass: rpc::PassProgress,
    /// When the last poll ran and the next one comes ([`Request::PollTimes`]).
    clock: PollTimes,
    /// Per account: the repositories its last listing left out of the poll (switched on, but no
    /// autopilot and not in the dashboard view), read for the release view only
    /// ([`ReadModel::release_only`]).
    left_out: BTreeMap<String, Vec<String>>,
}

/// The model of the last finished poll, kept for the next start (state folder, no secrets).
const KEPT_MODEL_FILE: &str = "dispatch-model.json";

/// The kept model of an earlier run, without its `polled_at`: it is not a fresh poll, so the
/// cleanup passes that need one (orphans, stalled runs) still wait for the first poll.
fn load_kept(state_dir: &Path) -> Option<ReadModel> {
    let text = std::fs::read_to_string(state_dir.join(KEPT_MODEL_FILE)).ok()?;
    let mut model: ReadModel = serde_json::from_str(&text).ok()?;
    model.polled_at = None;
    model.release_only.clear();
    for repo in &mut model.repos {
        repo.polled_at = None;
    }
    Some(model)
}

/// Keeps the model of a finished poll for the next start; written atomically.
fn save_kept(state_dir: &Path, model: &ReadModel) {
    let path = state_dir.join(KEPT_MODEL_FILE);
    let tmp = path.with_extension("json.tmp");
    let written = serde_json::to_vec(model)
        .map_err(std::io::Error::other)
        .and_then(|bytes| std::fs::write(&tmp, bytes))
        .and_then(|()| std::fs::rename(&tmp, &path));
    if let Err(err) = written {
        tracing::debug!(event = "classifier.model_not_kept", error = %err, "read model not kept");
    }
}

#[derive(Clone)]
pub struct Shared {
    question_ready: Arc<Notify>,
    writer: Arc<gitoodo_core::orchestration::Writer>,
    config_dir: PathBuf,
    /// Activity records go to `<state_dir>/activity` (#519).
    state_dir: PathBuf,
    inner: Arc<Mutex<Inner>>,
    /// Number of finished polls; requests wait for the first one.
    polls: watch::Receiver<u64>,
    /// Ends the wait between two polls (`Request::Poll`, after a keychain grant, #337). A wake
    /// during a poll is kept, so the next poll follows right after it.
    wake: Arc<Notify>,
}

/// The daemon's writer, with triage calls through the user's agent CLIs (`docs/orchestrator/
/// triage.md`). `GITOODO_TRIAGE_AGENT=off` leaves triage out (end-to-end tests that must not call
/// a model).
fn triage_writer(state_dir: PathBuf) -> gitoodo_core::orchestration::Writer {
    let writer = gitoodo_core::orchestration::Writer::for_state_dir(state_dir);
    if std::env::var("GITOODO_TRIAGE_AGENT").is_ok_and(|v| v.trim().eq_ignore_ascii_case("off")) {
        return writer;
    }
    writer.with_triage(Arc::new(gitoodo_core::triage::agent::CliAgent::new()))
}

fn lock(inner: &Mutex<Inner>) -> MutexGuard<'_, Inner> {
    inner.lock().unwrap_or_else(PoisonError::into_inner)
}

// Logging: `tracing` events with stable dotted `classifier.*` names into `classifier.jsonl`
// (`gitoodo_core::logging::init_service`, `docs/logging.md`); error texts are redacted centrally.

/// Runs the daemon until SIGTERM / Ctrl-C.
///
/// # Errors
/// Paths, state file or socket cannot be set up.
pub async fn run() -> Result<(), String> {
    measure_own_build();
    let config_dir = paths::config_dir().map_err(|e| e.to_string())?;
    let state_dir = paths::state_dir().map_err(|e| e.to_string())?;
    let socket = paths::socket_path().map_err(|e| e.to_string())?;
    create_private_dir(&config_dir)?;
    // Held until shutdown, released by the OS on crash. Acquire before touching SQLite or
    // a stale socket so two simultaneous startups cannot both become writers. Under a service
    // manager a held lock is waited for instead of exiting, which the manager would answer with a
    // restart every few seconds (#593); the app's own classifier hands over within seconds.
    let _ownership = if rpc::under_service_manager() {
        let waiting = wait_for_lock(&config_dir);
        tokio::pin!(waiting);
        tokio::select! {
            lock = &mut waiting => lock?,
            () = shutdown_signal() => return Ok(()),
        }
    } else {
        writer_lock(&config_dir)?
    };
    create_private_dir(&state_dir)?;
    let db_path = state_dir.join("daemon.sqlite");
    let db =
        StateDb::open(&db_path).map_err(|e| format!("state file {}: {e}", db_path.display()))?;
    let (tx, rx) = watch::channel(0_u64);
    let shared = Shared {
        question_ready: Arc::default(),
        writer: Arc::new(triage_writer(state_dir.clone())),
        config_dir: config_dir.clone(),
        state_dir: state_dir.clone(),
        inner: Arc::new(Mutex::new(Inner {
            outbox: question_outbox::Outbox::open(&state_dir).map_err(|e| e.to_string())?,
            db,
            db_path,
            polled_at: None,
            errors: Vec::new(),
            not_read: 0,
            approvals_needed: Vec::new(),
            secret_backend: String::new(),
            model: ReadModel::default(),
            kept: load_kept(&state_dir),
            pass: rpc::PassProgress::default(),
            clock: PollTimes::default(),
            left_out: BTreeMap::new(),
        })),
        polls: rx,
        wake: Arc::new(Notify::new()),
    };
    let listener = listen(&socket)?;
    tracing::info!(
        event = "classifier.started",
        config = %config_dir.display(),
        socket = %socket.display(),
        "classifier listening"
    );
    activity::record_in(
        &state_dir,
        &Record::new(Component::Classifier, activity::Event::Started),
    );
    let own_config = config_dir.clone();
    // A poll loop that stops finishing polls is hung: the service exits and its manager restarts
    // it (#871). The longest interval is 15 minutes, a slow poll of many repos a few more.
    let heartbeat = gitoodo_core::watchdog::Heartbeat::new();
    gitoodo_core::watchdog::watch(
        "classifier",
        Arc::clone(&heartbeat),
        CLASSIFIER_HANG,
        rpc::under_service_manager(),
    );
    let poller = tokio::spawn(poll_loop(config_dir, shared.clone(), tx, heartbeat));
    let delivery = tokio::spawn(question_outbox::run(shared.clone()));
    tokio::select! {
        result = serve(listener, shared) => result?,
        _ = shutdown_signal() => tracing::info!(event = "classifier.stopping", "stopping"),
        () = service_took_over(&own_config) => tracing::info!(
            event = "classifier.handover",
            "the classifier service is registered; handing over to it"
        ),
        // Ends like a stop of the service: the state is rebuilt by the next poll anyway.
        () = binary_replaced("classifier") => {},
    }
    delivery.abort();
    poller.abort();
    #[cfg(unix)]
    let _ = std::fs::remove_file(&socket);
    Ok(())
}

/// How often a service looks at its own executable ([`binary_replaced`]): one `stat`, no hash.
const BINARY_LOOK: Duration = Duration::from_secs(5);

/// Whether a service watches its own executable for a replacement ([`binary_replaced`]): only
/// on macOS and only under the service manager. macOS refuses local-network access to the git
/// processes of a program whose file was replaced under it (#2068), and launchd's `KeepAlive`
/// starts the service again from the new file. Elsewhere it is neither needed nor safe: Linux
/// keeps running the old image with full network access, and the Windows scheduled task
/// restarts a service only after a failure (a running `.exe` cannot be replaced there anyway). A
/// process the app or a terminal started has nobody to start it again.
fn watches_binary() -> bool {
    cfg!(target_os = "macos") && rpc::under_service_manager()
}

/// Measures the build this service runs, first thing at its start, before anything could replace
/// the program ([`binary_replaced`]).
pub(crate) fn measure_own_build() {
    if watches_binary() {
        let _ = gitoodo_core::build_id::running();
    }
}

/// Resolves once the executable this service was started from is replaced by another build on
/// disk (an app reinstall or update the service was not restarted for, #2068): changed, unchanged
/// for [`gitoodo_core::build_id::SETTLE`], and its hash differs from the one measured at the
/// start ([`measure_own_build`]). The
/// caller then ends at its next safe point and the service manager starts the new file. Never
/// resolves where that is not wanted ([`watches_binary`]) or nothing can be measured.
pub(crate) async fn binary_replaced(service: &'static str) {
    let (true, Ok(path), Some(running)) = (
        watches_binary(),
        std::env::current_exe(),
        gitoodo_core::build_id::running(),
    ) else {
        return std::future::pending().await;
    };
    let began = tokio::time::Instant::now();
    let mut settle = gitoodo_core::build_id::Settle::new(gitoodo_core::build_id::stamp(&path));
    loop {
        tokio::time::sleep(BINARY_LOOK).await;
        if !settle.look(gitoodo_core::build_id::stamp(&path), began.elapsed()) {
            continue;
        }
        let file = path.clone();
        let Ok(Some(build)) =
            tokio::task::spawn_blocking(move || gitoodo_core::build_id::of_file(&file)).await
        else {
            continue;
        };
        if build != running {
            tracing::info!(
                event = "service.binary_replaced",
                component = service,
                installed = gitoodo_core::build_id::short(&build),
                running = gitoodo_core::build_id::short(running),
                "another build replaced this service's program; ending so the service manager starts the new one"
            );
            return;
        }
    }
}

/// SIGTERM, Ctrl-C, or (for a process the app started) the app is gone (#600).
pub(crate) async fn shutdown_signal() {
    tokio::select! {
        () = signal_received() => {},
        () = parent_gone() => tracing::info!(
            event = "classifier.parent_gone",
            "the app that started this process is gone; stopping"
        ),
    }
}

async fn signal_received() {
    #[cfg(unix)]
    {
        use tokio::signal::unix::{SignalKind, signal};
        if let Ok(mut term) = signal(SignalKind::terminate()) {
            tokio::select! {
                _ = term.recv() => {},
                _ = tokio::signal::ctrl_c() => {},
            }
            return;
        }
    }
    let _ = tokio::signal::ctrl_c().await;
}

/// Decides once, as early as possible, which app this process watches ([`app_parent`]). Call
/// it before slower start-up work (logging, settings): an app that quits within that time would
/// otherwise no longer be the parent at the first check, and the child would watch nothing.
pub(crate) fn capture_app_parent() {
    let _ = app_parent();
}

/// The app that started this process, decided at the first call ([`capture_app_parent`]).
fn app_parent() -> Option<u32> {
    static PARENT: std::sync::OnceLock<Option<u32>> = std::sync::OnceLock::new();
    *PARENT.get_or_init(detect_app_parent)
}

/// The app that started this process, from [`rpc::PARENT_ENV`] ([`rpc::parent_to_watch`]): while
/// it is still the direct parent, or when it is gone already because it quit during this
/// process's start-up (then the first check stops it). A grandchild that only inherited the
/// variable (a worker of an app-started dispatcher) gets `None` and watches nothing. Windows
/// keeps no re-parenting: there the child holds a handle on the app's process and asks it
/// ([`windows_app`], #1331).
fn detect_app_parent() -> Option<u32> {
    let watched = rpc::watched_parent(std::env::var(rpc::PARENT_ENV).ok().as_deref())?;
    #[cfg(unix)]
    {
        rpc::parent_to_watch(
            watched,
            std::os::unix::process::parent_id(),
            process_alive(watched),
        )
    }
    #[cfg(windows)]
    {
        let watch = gitoodo_pipe_security::ProcessWatch::open_older(watched);
        let alive = watch
            .as_ref()
            .is_some_and(gitoodo_pipe_security::ProcessWatch::is_alive);
        let parent = gitoodo_pipe_security::parent_process_id().unwrap_or(0);
        let chosen = rpc::parent_to_watch(watched, parent, alive);
        if chosen.is_some() {
            let _ = WINDOWS_APP.set(watch);
        }
        chosen
    }
    #[cfg(not(any(unix, windows)))]
    {
        let _ = watched;
        None
    }
}

/// The held handle on the app this process watches on Windows ([`detect_app_parent`]); `None`
/// inside when the app was gone already at the start (the first check then stops this process).
#[cfg(windows)]
static WINDOWS_APP: std::sync::OnceLock<Option<gitoodo_pipe_security::ProcessWatch>> =
    std::sync::OnceLock::new();

/// Whether the app this process watches on Windows still runs.
#[cfg(windows)]
fn windows_app() -> bool {
    WINDOWS_APP
        .get()
        .and_then(Option::as_ref)
        .is_some_and(gitoodo_pipe_security::ProcessWatch::is_alive)
}

/// Whether a process with this id still exists (`kill(pid, 0)`; a permission refusal means it
/// does).
#[cfg(unix)]
pub(crate) fn process_alive(pid: u32) -> bool {
    let Ok(pid) = i32::try_from(pid) else {
        return false;
    };
    !matches!(
        nix::sys::signal::kill(nix::unistd::Pid::from_raw(pid), None),
        Err(nix::errno::Errno::ESRCH)
    )
}

/// Resolves once the app that started this process is no longer its parent (quit, crash or
/// update of the app, #600); never for a process the app did not start.
async fn parent_gone() {
    #[cfg(unix)]
    if let Some(watched) = app_parent() {
        loop {
            tokio::time::sleep(PARENT_CHECK).await;
            if rpc::parent_gone(watched, std::os::unix::process::parent_id()) {
                return;
            }
        }
    }
    #[cfg(windows)]
    if app_parent().is_some() {
        loop {
            tokio::time::sleep(PARENT_CHECK).await;
            if !windows_app() {
                return;
            }
        }
    }
    std::future::pending::<()>().await;
}

/// How often a child started by the app checks that the app is still there, and an app-started
/// classifier whether the service took over.
const PARENT_CHECK: Duration = Duration::from_secs(2);

/// Resolves once a classifier the app started finds the classifier service registered (#593):
/// it then stops and the service, waiting for the lock, takes over without a gap. Never for the
/// service itself, a classifier started by hand, or one with its own configuration
/// ([`paths::is_service_config`]): the service would not serve that one.
async fn service_took_over(config_dir: &Path) {
    if app_parent().is_none() || !paths::is_service_config(config_dir) {
        std::future::pending::<()>().await;
    }
    loop {
        let registered = tokio::task::spawn_blocking(|| {
            service_install::registration(service_install::Service::Classifier)
                == service_install::Registration::Installed
        })
        .await
        .unwrap_or(false);
        if registered {
            return;
        }
        tokio::time::sleep(PARENT_CHECK).await;
    }
}

/// The writer lock, waited for while another classifier (the app's own) holds it (#593).
async fn wait_for_lock(config_dir: &Path) -> Result<std::fs::File, String> {
    let mut told = false;
    loop {
        match writer_lock(config_dir) {
            Ok(file) => {
                if told {
                    tracing::info!(
                        event = "classifier.lock_taken",
                        "took over the classifier lock"
                    );
                }
                return Ok(file);
            }
            Err(err) if !told => {
                tracing::info!(
                    event = "classifier.lock_wait",
                    error = %err,
                    "classifier lock held; waiting until it is free"
                );
                told = true;
            }
            Err(_) => {}
        }
        tokio::time::sleep(PARENT_CHECK).await;
    }
}

fn writer_lock(config_dir: &Path) -> Result<std::fs::File, String> {
    let file = std::fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(config_dir.join("daemon.lock"))
        .map_err(|e| format!("daemon lock: {e}"))?;
    file.try_lock().map_err(|_| {
        "another classifier owns this configuration (or its lock is unavailable)".to_owned()
    })?;
    Ok(file)
}

pub(crate) fn create_private_dir(dir: &Path) -> Result<(), String> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::{DirBuilderExt as _, PermissionsExt as _};
        std::fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(dir)
            .map_err(|e| format!("folder {}: {e}", dir.display()))?;
        if let Some(parent) = dir.parent()
            && parent.file_name() == Some(std::ffi::OsStr::new(paths::SHORT_SOCKET_DIR_NAME))
        {
            let _ = std::fs::set_permissions(parent, std::fs::Permissions::from_mode(0o700));
        }
        std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700))
            .map_err(|e| format!("folder {}: {e}", dir.display()))
    }
    #[cfg(not(unix))]
    {
        std::fs::create_dir_all(dir).map_err(|e| format!("folder {}: {e}", dir.display()))
    }
}

/// How long the classifier may go without a finished poll before the watchdog counts it as hung.
const CLASSIFIER_HANG: Duration = Duration::from_secs(45 * 60);

async fn poll_loop(
    config_dir: PathBuf,
    shared: Shared,
    done: watch::Sender<u64>,
    heartbeat: Arc<gitoodo_core::watchdog::Heartbeat>,
) {
    loop {
        let settings = match load_settings(&config_dir) {
            Ok(outcome) => outcome.settings,
            Err(err) => {
                tracing::warn!(event = "classifier.settings_error", error = %err, "settings not readable; using defaults");
                Settings::default()
            }
        };
        lock(&shared.inner).clock.start(OffsetDateTime::now_utc());
        poll_once(&settings, &shared).await;
        lock(&shared.inner)
            .clock
            .finish(OffsetDateTime::now_utc(), settings.poll_interval());
        heartbeat.beat();
        done.send_modify(|n| *n += 1);
        tokio::select! {
            () = tokio::time::sleep(settings.poll_interval()) => {}
            () = shared.wake.notified() => {
                tracing::info!(event = "classifier.poll_requested", "polling now on request");
            }
        }
    }
}

async fn poll_once(settings: &Settings, shared: &Shared) {
    // A fresh store every cycle: nothing caches a refused read between polls.
    let store = ServiceEnvStore::new(KeyringStore::new());
    let secret_backend = store.describe();
    poll_with(settings, shared, &store, secret_backend).await;
}

async fn poll_with(
    settings: &Settings,
    shared: &Shared,
    store: &dyn SecretStore,
    secret_backend: String,
) {
    let cycle = std::time::Instant::now();
    let mut errors = Vec::new();
    // Accounts whose poll failed as a whole; the errors also hold ones of no account.
    let mut not_read = 0;
    let mut approvals_needed = Vec::new();
    // Accounts that already waited for keychain approval in the previous poll (#755).
    let waited: Vec<String> = lock(&shared.inner).approvals_needed.clone();
    let mut results = Vec::new();
    let mut models: Vec<RepoModel> = Vec::new();
    let mut timing = PollTiming::default();
    let hints = PollHints::of(shared);
    // How long the first repository took to reach the dispatcher.
    let first_publish: std::sync::OnceLock<Duration> = std::sync::OnceLock::new();
    // Label changes come from the forge-write log after the poll (#735); the rules' notes
    // ("… more questions pending") go to `notes` (#337).
    let started = OffsetDateTime::now_utc();
    let mut notes = Vec::new();
    // Errors that concern no single account; recorded as activity like the account errors, so
    // the app shows the error the classifier has now, not an older one (#337).
    let mut general = Vec::new();
    let orchestration = match gitoodo_core::orchestration::config::Config::load(&shared.config_dir)
    {
        Ok(config) => config,
        Err(err) => {
            general.push(err);
            gitoodo_core::orchestration::config::Config::default()
        }
    };
    let host = orchestration.local_host.name.clone();
    let publish = |fresh: Vec<RepoModel>| {
        publish_repos(shared, host.as_deref(), fresh);
        let _ = first_publish.set(cycle.elapsed());
    };
    let noted = |step: PassStep| note_pass(shared, step);
    let progress = Progress {
        hints: &hints,
        // Read for the release view in this poll (one lock, released at once).
        release_due: &release_only::due_in(&lock(&shared.inner)),
        publish: &publish,
        noted: &noted,
    };
    let polled = polled_accounts(settings, &orchestration);
    let mut release_round = release_only::Round::new(&polled);
    lock(&shared.inner).pass = rpc::PassProgress::begin(polled.len());
    for account in polled {
        // An account that ends without listing its repositories leaves the plan.
        let listed_before = lock(&shared.inner).pass.unlisted;
        // The token is read again every cycle (nothing caches a refusal), so an account that
        // needed approval is picked up by the next poll once the user granted it. A refused
        // account only skips itself; the other accounts keep being polled.
        let outcome = match read_token(store, &account.id) {
            // One read scope per account and poll: the reconcile pass, the snapshot and the read
            // model share their reads instead of asking the forge again.
            Ok(token) => {
                gitoodo_core::forge::read_cache::scoped(poll_account(
                    account,
                    token,
                    settings,
                    &shared.writer,
                    &orchestration,
                    &mut notes,
                    progress,
                ))
                .await
            }
            Err(failure) => {
                if failure.needs_approval {
                    approvals_needed.push(account.id.clone());
                    // Right after the service install the app asks the user for the grant
                    // (#755): the first poll that finds no grant waits for it instead of
                    // reporting an error; still waiting one poll later is an error.
                    if !waited.contains(&account.id) {
                        tracing::info!(event = "classifier.keychain_wait", account = %account.id, "waiting for keychain approval");
                        lock(&shared.inner).pass.skipped();
                        continue;
                    }
                }
                Err(failure.message)
            }
        };
        skip_unlisted(shared, listed_before);
        match outcome {
            Ok(poll) => {
                // A failing repo shows at that repo (its model's `poll_problem`), with the cause
                // and the way out; it is no fault of the classifier. Only when every repo failed
                // for a reason outside the repos is the account reported (docs/robustness.md).
                if let Some(reason) = &poll.all_failed {
                    tracing::warn!(event = "classifier.account_error", account = %account.id, error = %reason, "every repo of the account failed");
                    activity::record_in(
                        &shared.state_dir,
                        &Record::error(Component::Classifier, Some(&account.id), reason),
                    );
                    errors.push(format!("{}: {reason}", account.id));
                    not_read += 1;
                }
                results.push((account.id.clone(), poll.snapshots));
                models.extend(poll.models);
                timing.add(&poll.timing);
                release_round.add(&account.id, poll.left_out, poll.release_reads);
            }
            Err(err) => {
                tracing::warn!(event = "classifier.account_error", account = %account.id, error = %err, "account poll failed");
                activity::record_in(
                    &shared.state_dir,
                    &Record::error(Component::Classifier, Some(&account.id), &err),
                );
                errors.push(format!("{}: {err}", account.id));
                not_read += 1;
            }
        }
    }
    let mut inner = lock(&shared.inner);
    inner.pass.finish_reads();
    let snapshots = store_snapshots(&mut inner, settings, &results, &mut general);
    let now = OffsetDateTime::now_utc();
    // A poll's errors are written before its poll record: an error record directly before a
    // poll belongs to that poll, a poll without one before it was clean (src/views/status).
    for err in &general {
        tracing::warn!(event = "classifier.poll_error", error = %err, "poll error");
        activity::record_in(
            &shared.state_dir,
            &Record::error(Component::Classifier, None, err),
        );
    }
    errors.extend(general);
    if let Ok(snapshots) = snapshots {
        let labels_set = gitoodo_core::forge_log::label_changes(
            &gitoodo_core::forge_log::read_recent(&shared.state_dir, LABEL_WRITES_READ),
            "classifier",
            started,
        );
        activity::record_in(
            &shared.state_dir,
            &Record::new(
                Component::Classifier,
                activity::poll_event(&queue::picture(&snapshots, now), labels_set, notes),
            ),
        );
    }
    inner.polled_at = Some(now);
    log_ready_decisions(&inner.model.repos, &mut models, now);
    // The release focus with every dependency the model found, for the claims until the next
    // poll (#1442).
    note_focus(&shared.writer, &inner.model.repos, &models);
    // Which leases this machine's dispatcher took, so the board counts them as work only while
    // that dispatcher runs their worker (#337). An unreadable lease file marks none.
    let leases = lease::LeaseStore::load(&lease::file_path(&shared.state_dir)).unwrap_or_default();
    gitoodo_core::orchestration::orphans::mark_ours(
        &mut models,
        &leases,
        orchestration.local_host.name.as_deref(),
    );
    log_cycle(
        cycle.elapsed(),
        results.len(),
        models.len(),
        errors.len(),
        &CycleTiming {
            poll: timing,
            first_publish: first_publish.get().copied(),
        },
    );
    inner.model = ReadModel {
        release_only: release_round.finish(&mut inner),
        polled_at: Some(now),
        repos: models,
    };
    inner.kept = None;
    inner.pass.end();
    save_kept(&shared.state_dir, &inner.model);
    inner.errors = errors;
    inner.not_read = not_read;
    inner.approvals_needed = approvals_needed;
    inner.secret_backend = secret_backend;
}

/// The accounts a poll reads: every account the app lists repositories of, also one whose
/// repositories all run without autopilot (they are read for the release view,
/// [`release_only`]); a pure worker account (#764) only writes for the user's accounts.
fn polled_accounts<'a>(
    settings: &'a Settings,
    orchestration: &gitoodo_core::orchestration::config::Config,
) -> Vec<&'a AccountConfig> {
    settings
        .accounts
        .iter()
        .filter(|account| !orchestration.worker_only(&account.id))
        .collect()
}

/// An account that ended without listing its repositories leaves the pass's plan (#1421).
fn skip_unlisted(shared: &Shared, before: u32) {
    let mut inner = lock(&shared.inner);
    if inner.pass.unlisted == before {
        inner.pass.skipped();
    }
}

/// Notes a step of the running poll in its pass count (#1421).
fn note_pass(shared: &Shared, step: PassStep) {
    let pass = &mut lock(&shared.inner).pass;
    match step {
        PassStep::Listed(repos) => pass.listed(repos),
        PassStep::Read => pass.read(1),
    }
}

/// Opens the state file again when it was deleted or replaced while open.
fn reopen_state_if_lost(inner: &mut Inner) -> rusqlite::Result<()> {
    if inner.db.is_lost() {
        tracing::warn!(
            event = "classifier.state_rebuild",
            "state file was removed or replaced; opening it again, the next polls refill it from the forge"
        );
        inner.db = StateDb::open(&inner.db_path)?;
    }
    Ok(())
}

/// Writes the poll's snapshots into the state file (opened again when it was removed) and reads
/// them all back; failures go to `general`.
fn store_snapshots(
    inner: &mut Inner,
    settings: &Settings,
    results: &[(String, Vec<RepoSnapshot>)],
    general: &mut Vec<String>,
) -> Result<Vec<RepoSnapshot>, ()> {
    if let Err(err) = reopen_state_if_lost(inner) {
        general.push(format!("state file: {err}"));
    }
    let ids: Vec<&str> = settings.accounts.iter().map(|a| a.id.as_str()).collect();
    if let Err(err) = inner.db.retain_accounts(&ids) {
        general.push(format!("state file: {err}"));
    }
    for (account_id, snapshots) in results {
        if let Err(err) = inner.db.replace_account(account_id, snapshots) {
            general.push(format!("state file: {err}"));
        }
    }
    inner.db.snapshots().map_err(|err| {
        general.push(format!("state file: {err}"));
    })
}

/// Hands repositories read in this poll to the dispatcher and the app at once (#1422): each
/// replaces its own entry in the model (and, before the first poll ended, in the kept model the
/// dispatcher plans with), so no other repository vanishes or shows empty meanwhile. Their ready
/// decisions are made here, so the end of the poll carries them.
fn publish_repos(shared: &Shared, host: Option<&str>, mut fresh: Vec<RepoModel>) {
    let leases = lease::LeaseStore::load(&lease::file_path(&shared.state_dir)).unwrap_or_default();
    gitoodo_core::orchestration::orphans::mark_ours(&mut fresh, &leases, host);
    let mut inner = lock(&shared.inner);
    log_ready_decisions(&inner.model.repos, &mut fresh, OffsetDateTime::now_utc());
    if inner.polled_at.is_none() {
        inner
            .kept
            .get_or_insert_with(ReadModel::default)
            .replace_repos(fresh.clone());
    }
    inner.model.replace_repos(fresh);
}

/// The timing parts of `classifier.cycle` (#1422).
#[derive(Debug, Default)]
struct CycleTiming {
    poll: PollTiming,
    /// From the start of the poll until the first repository was published.
    first_publish: Option<Duration>,
}

/// One line per poll (#749): how long it took, what it covered and what the forge cost; with
/// the time per step (summed over the repositories) and the slowest repository (#1422).
fn log_cycle(took: Duration, accounts: usize, repos: usize, errors: usize, timing: &CycleTiming) {
    let forge = gitoodo_core::forge::stats::take();
    let phases = &timing.poll.phases;
    let (slowest_repo, slowest_ms) = timing
        .poll
        .slowest
        .as_ref()
        .map_or((String::new(), 0), |(repo, t)| (repo.clone(), millis(*t)));
    tracing::info!(
        event = "classifier.cycle",
        duration_ms = millis(took),
        accounts,
        repos,
        errors,
        first_publish_ms = timing.first_publish.map(millis),
        triage_ms = millis(phases.triage),
        reconcile_ms = millis(phases.reconcile),
        fetch_ms = millis(phases.fetch),
        collect_ms = millis(phases.collect),
        model_ms = millis(timing.poll.model),
        slowest_repo = %slowest_repo,
        slowest_ms,
        forge_requests = forge.requests,
        forge_cached = forge.cached,
        forge_not_modified = forge.not_modified,
        forge_failures = forge.failures,
        forge_not_found = forge.not_found,
        forge_rate_limited = forge.rate_limited,
        forge_retry_wait_ms = forge.retry_wait_ms,
        forge_p50_ms = forge.p50_ms,
        forge_p95_ms = forge.p95_ms,
        forge_max_ms = forge.max_ms,
        "poll finished"
    );
}

/// Hands the release focus of the fresh `next` models to the claims (#1442) and logs each
/// change once: `classifier.focus` with the release the autopilot works on now (or `all`), and
/// whether a chosen release that is gone made it fall back to the next one. A repository seen
/// for the first time logs its focus too.
fn note_focus(
    writer: &gitoodo_core::orchestration::Writer,
    previous: &[RepoModel],
    next: &[RepoModel],
) {
    writer.note_focus(next);
    for model in next {
        let focus = &model.release.focus;
        let before = previous
            .iter()
            .find(|p| p.account_id == model.account_id && p.full_name == model.full_name)
            .map(|p| &p.release.focus);
        let same = before.is_some_and(|b| {
            b.active == focus.active
                && b.release_id == focus.release_id
                && b.fallback == focus.fallback
                && b.unknown == focus.unknown
                && b.held == focus.held
                && b.overflow == focus.overflow
        });
        if same || (before.is_none() && !focus.active) {
            continue;
        }
        let release = if focus.active {
            focus.title.as_deref().unwrap_or("next")
        } else {
            "all"
        };
        tracing::info!(
            event = "classifier.focus",
            repo = %model.full_name,
            release,
            issues = model.issues.iter().filter(|i| !i.outside_focus).count(),
            outside = model.issues.iter().filter(|i| i.outside_focus).count(),
            fallback = focus.fallback,
            unknown = focus.unknown,
            held = focus.held,
            overflow = focus.overflow,
            "release focus"
        );
    }
}

/// Gives every issue that just became ready a decision with its own `cid` and logs it as
/// `classifier.ready` (#749); the dispatcher links its run to that `cid` and times the queue
/// wait from it. Issues that stay ready keep their decision.
///
/// An issue the classifier had not seen before (the first poll after a start, a repo switched
/// on) did not *become* ready now: its decision is logged at debug, and one
/// `classifier.ready_seen` line per poll counts them, so a start does not flood the log with
/// hundreds of lines. A real transition (`previous` is a state) stays one info line each.
fn log_ready_decisions(previous: &[RepoModel], next: &mut [RepoModel], now: OffsetDateTime) {
    let made = read_model::track_ready(
        previous,
        next,
        gitoodo_core::logging::run::unix_ms(now),
        || gitoodo_core::logging::new_correlation_id("ready"),
    );
    let mut first_seen = 0_usize;
    let mut repos = std::collections::BTreeSet::new();
    let mut by_label = 0_usize;
    let mut by_author = 0_usize;
    for (issue, decision, before, via) in made {
        let Some(before) = before
            .and_then(|r| serde_json::to_value(r).ok())
            .and_then(|v| v.as_str().map(str::to_owned))
        else {
            first_seen += 1;
            match via {
                read_model::ReadyVia::Label => by_label += 1,
                read_model::ReadyVia::TrustedAuthor => by_author += 1,
            }
            if let Some((repo, _)) = issue.rsplit_once('#') {
                repos.insert(repo.to_owned());
            }
            tracing::debug!(
                event = "classifier.ready",
                cid = %decision.cid,
                issue = %issue,
                previous = "unseen",
                via = via.as_str(),
                "issue ready when first seen"
            );
            continue;
        };
        tracing::info!(
            event = "classifier.ready",
            cid = %decision.cid,
            issue = %issue,
            previous = %before,
            via = via.as_str(),
            "issue became ready"
        );
    }
    if first_seen > 0 {
        tracing::info!(
            event = "classifier.ready_seen",
            count = first_seen,
            repos = repos.len(),
            label = by_label,
            trusted_author = by_author,
            "issues ready when first seen"
        );
    }
}

/// Cache parsed overlay data, not derived UI values: expiry still runs on every request.
/// Paths and types keep independent state directories and test fixtures apart.
fn cached_overlay<T: Clone + Default + Send + Sync + 'static>(
    path: std::path::PathBuf,
    read: impl FnOnce() -> Option<T>,
) -> T {
    use std::{
        any::{Any, TypeId},
        collections::HashMap,
        sync::{Mutex, OnceLock},
        time::SystemTime,
    };
    type Stamp = (SystemTime, u64, Option<SystemTime>);
    type Entries =
        HashMap<(std::path::PathBuf, TypeId), (Option<Stamp>, Box<dyn Any + Send + Sync>)>;
    static CACHE: OnceLock<Mutex<Entries>> = OnceLock::new();
    let stamp = std::fs::metadata(&path)
        .ok()
        .and_then(|m| Some((m.modified().ok()?, m.len(), m.created().ok())));
    let key = (path, TypeId::of::<T>());
    let mut cache = CACHE
        .get_or_init(Mutex::default)
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if let Some((known, value)) = cache.get(&key)
        && stamp.is_some()
        && *known == stamp
        && let Some(value) = value.downcast_ref::<T>()
    {
        return value.clone();
    }
    let Some(value) = read() else {
        cache.remove(&key);
        return T::default();
    };
    // Bound memory even when the daemon visits many repositories or worker wait files.
    if cache.len() >= 4096 {
        cache.clear();
    }
    cache.insert(key, (stamp, Box::new(value.clone())));
    value
}

fn cached_json<T: serde::de::DeserializeOwned + Clone + Default + Send + Sync + 'static>(
    path: std::path::PathBuf,
) -> T {
    cached_overlay(path.clone(), || {
        serde_json::from_slice(&std::fs::read(&path).ok()?).ok()
    })
}

fn cached_resolvers(path: std::path::PathBuf) -> gitoodo_core::resolver::Resolvers {
    let mut all = cached_json::<gitoodo_core::resolver::Resolvers>(path);
    all.retain(|_, e| {
        !(e.state == gitoodo_core::resolver::State::Skipped
            && e.reason.as_deref() == Some(gitoodo_core::resolver::MOVED_ON))
    });
    all
}

/// Marks the issues the dispatcher reports as waiting for a host (#565), keyed like its leases.
fn overlay_host_waits(model: &mut ReadModel, state_dir: &std::path::Path) {
    let waits =
        cached_json::<gitoodo_core::host_wait::Waits>(gitoodo_core::host_wait::path_in(state_dir));
    if waits.is_empty() {
        return;
    }
    for repo in &mut model.repos {
        for issue in &mut repo.issues {
            let key = format!("{}/{}#{}", repo.account_id, repo.full_name, issue.number);
            issue.host_wait = waits.get(&key).map(|e| e.wait.clone());
        }
    }
}

/// Fills `stall` of the stalled issues from the dispatcher's record of why it gave up on them.
/// Issues stalled before that record existed get the cause read once from the log lines of their
/// last run (`gitoodo_core::stall::infer`); the answer, also "nothing found", is kept for the
/// life of the process, so the logs are read once per such issue.
fn overlay_stalls(
    model: &mut ReadModel,
    state_dir: &std::path::Path,
    config_dir: &std::path::Path,
) {
    use std::sync::{Mutex, OnceLock, PoisonError};
    type Inferred = std::collections::BTreeMap<String, Option<gitoodo_core::stall::Stall>>;
    static INFERRED: OnceLock<Mutex<Inferred>> = OnceLock::new();
    let mut stalls =
        cached_json::<gitoodo_core::stall::Stalls>(gitoodo_core::stall::path_in(state_dir));
    // What the resolver goes by: the recorded stalls only (inferred ones are for the row's text).
    let recorded = stalls.clone();
    let key_of = |account: &str, repo: &str, number: u64| format!("{account}/{repo}#{number}");
    let missing: std::collections::BTreeSet<String> = model
        .repos
        .iter()
        .flat_map(|repo| {
            repo.issues
                .iter()
                .filter(|i| i.readiness == Readiness::Stalled)
                .map(|i| key_of(&repo.account_id, &repo.full_name, i.number))
        })
        .filter(|key| !stalls.contains_key(key))
        .collect();
    if !missing.is_empty() {
        let mut inferred = INFERRED
            .get_or_init(Mutex::default)
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        let unread: std::collections::BTreeSet<String> = missing
            .iter()
            .filter(|key| !inferred.contains_key(*key))
            .cloned()
            .collect();
        if !unread.is_empty()
            && let Ok(log_dir) = gitoodo_core::paths::log_dir()
        {
            let found = gitoodo_core::stall::infer(&log_dir, &unread);
            for key in unread {
                let stall = found.get(&key).cloned();
                inferred.insert(key, stall);
            }
        }
        for key in &missing {
            if let Some(Some(stall)) = inferred.get(key) {
                stalls.insert(key.clone(), stall.clone());
            }
        }
    }
    // The resolver's attempt in progress (`docs/orchestrator/resolver.md`), on the stuck row, and
    // one it is sure to queue (`resolver::takes`): such an issue is nobody's to look at yet, so
    // the app counts it nowhere (docs/counters.md).
    let resolvers = cached_resolvers(gitoodo_core::resolver::path_in(state_dir));
    let config = gitoodo_core::orchestration::config::Config::load(config_dir).ok();
    let sessions =
        gitoodo_core::own_session::manual_issues(&gitoodo_core::own_session::dir(state_dir));
    let now = crate::dispatcher::now_secs();
    for repo in &mut model.repos {
        for issue in &mut repo.issues {
            let key = key_of(&repo.account_id, &repo.full_name, issue.number);
            let stalled = issue.readiness == Readiness::Stalled;
            issue.stall = if stalled {
                stalls.get(&key).cloned()
            } else {
                None
            };
            let prior = resolvers.get(&key);
            // Only what the resolver could not solve is the person's (#1493,
            // `resolver::stuck`): what moves again by itself shows nowhere.
            let stuck = stalled.then(|| {
                let enabled = config.as_ref().is_some_and(|config| {
                    crate::dispatcher::resolver_runs::hands(
                        &key,
                        &config.profile.labels(&issue.labels),
                        &sessions,
                    ) == crate::dispatcher::resolver_runs::Hands::Free
                        && config.resolver_on(&repo.account_id, &repo.full_name)
                });
                let stall = recorded.get(&key);
                (
                    gitoodo_core::resolver::stuck(prior, stall, enabled, now),
                    stall.map_or(now, |s| s.at),
                )
            });
            issue.passing = matches!(stuck, Some((gitoodo_core::resolver::Stuck::Nobody, _)));
            issue.resolver = match stuck {
                Some((gitoodo_core::resolver::Stuck::Resolver, since)) => Some(
                    prior
                        .and_then(gitoodo_core::resolver::view)
                        .unwrap_or_else(|| gitoodo_core::resolver::pending_view(since)),
                ),
                _ => None,
            };
            // What the resolver did, on an issue that moves again.
            issue.resolved_by = if stalled {
                None
            } else {
                prior.and_then(gitoodo_core::resolver::done_view)
            };
        }
    }
}

/// Fills `triage_waiting` of the issues triage would still take up after its last pass, with
/// their place in its line, so the app's queue shows what triage looks at next. An issue that is
/// busy meanwhile (a worker, a question, stuck) no longer waits for triage.
fn overlay_triage(model: &mut ReadModel, state_dir: &std::path::Path) {
    let store = cached_json::<gitoodo_core::triage::store::Store>(
        state_dir.join(gitoodo_core::triage::store::FILE),
    );
    if store.pending.is_empty() {
        return;
    }
    let places = gitoodo_core::triage::store::pending_places(&store, crate::dispatcher::now_secs());
    apply_triage(model, &places);
}

fn apply_triage(model: &mut ReadModel, places: &std::collections::BTreeMap<(String, u64), u32>) {
    for repo in &mut model.repos {
        let key = format!("{}/{}", repo.account_id, repo.full_name);
        for issue in &mut repo.issues {
            let free = matches!(
                issue.readiness,
                Readiness::Ready | Readiness::NeedsClarification | Readiness::NeedsApproval
            ) && issue.lease.is_none();
            issue.triage_waiting = if free {
                places.get(&(key.clone(), issue.number)).copied()
            } else {
                None
            };
        }
    }
}

/// Fills `overlap_wait` of the ready issues that wait for a running branch with the same files
/// (#1576), for the queue row's hover text.
fn overlay_overlap_waits(model: &mut ReadModel, state_dir: &std::path::Path) {
    let waits = cached_json::<gitoodo_core::orchestration::dispatch::overlap::Waits>(
        state_dir.join("overlap-waits.json"),
    );
    if waits.waits.is_empty() {
        return;
    }
    let now = crate::dispatcher::now_secs();
    for repo in &mut model.repos {
        for issue in &mut repo.issues {
            if issue.lease.is_some() {
                continue;
            }
            let key = format!("{}/{}#{}", repo.account_id, repo.full_name, issue.number);
            issue.overlap_wait = waits.current(&key, now);
        }
    }
}

/// Fills `resource_wait` of the issues the dispatcher holds while their worker waits for a busy
/// shared resource (`gitoodo_core::resource_wait`): the board shows them waiting until then, not
/// ready. A running issue (with a lease) is past its hold.
fn overlay_resource_waits(model: &mut ReadModel, state_dir: &std::path::Path) {
    let holds = cached_json::<gitoodo_core::resource_wait::Holds>(
        gitoodo_core::resource_wait::path_in(state_dir),
    );
    if holds.is_empty() {
        return;
    }
    let now = crate::dispatcher::now_secs();
    for repo in &mut model.repos {
        for issue in &mut repo.issues {
            if issue.lease.is_some() {
                continue;
            }
            let key = format!("{}/{}#{}", repo.account_id, repo.full_name, issue.number);
            issue.resource_wait =
                gitoodo_core::resource_wait::held(&holds, &key, now).map(Into::into);
        }
    }
}

/// Fills `desktop_wait` of the issues whose worker waits for the test desktop (#986). Only issues
/// with a lease can have a running worker, so only those files are read.
fn overlay_desktop_waits(model: &mut ReadModel, state_dir: &std::path::Path) {
    if !state_dir.join(gitoodo_core::desktop_wait::DIR).is_dir() {
        return;
    }
    let now = crate::dispatcher::now_secs();
    for repo in &mut model.repos {
        for issue in &mut repo.issues {
            if issue.lease.is_none() {
                continue;
            }
            let key = format!("{}/{}#{}", repo.account_id, repo.full_name, issue.number);
            let path = gitoodo_core::desktop_wait::path_for(state_dir, &key);
            let wait: Option<gitoodo_core::desktop_wait::DesktopWait> = cached_json(path.clone());
            issue.desktop_wait = wait
                .filter(|wait| now - wait.updated <= gitoodo_core::desktop_wait::STALE_AFTER_SECS);
            apply_elsewhere(
                issue,
                cached_json(path.with_extension("elsewhere.json")),
                now,
            );
        }
    }
}

/// Fills `emergency_stop` of the issues whose run the emergency brake ended a process of (#2997).
fn overlay_emergency_stops(model: &mut ReadModel, state_dir: &std::path::Path) {
    if !state_dir.join("emergency-stops").is_dir() {
        return;
    }
    let now = crate::dispatcher::now_secs();
    for repo in &mut model.repos {
        for issue in &mut repo.issues {
            if issue.lease.is_none() {
                continue;
            }
            let key = format!("{}/{}#{}", repo.account_id, repo.full_name, issue.number);
            issue.emergency_stop = gitoodo_core::emergency_stop::load(state_dir, &key, now);
        }
    }
}

/// The dispatcher's note on a desktop wait: no other machine fits (while its look is fresh and
/// the worker still waits), or the run was moved to another machine for its desktop tests
/// (while its lease is held there).
fn apply_elsewhere(
    issue: &mut gitoodo_core::orchestration::read_model::IssueModel,
    elsewhere: Option<gitoodo_core::desktop_move::Elsewhere>,
    now: i64,
) {
    use gitoodo_core::desktop_move::{Elsewhere, NO_OTHER_FRESH_SECS};
    match elsewhere {
        Some(Elsewhere::NoOther { at }) if now - at <= NO_OTHER_FRESH_SECS => {
            if let Some(wait) = issue.desktop_wait.as_mut() {
                wait.no_other = true;
            }
        }
        Some(Elsewhere::Moved { to, .. })
            if issue.desktop_wait.is_none()
                && issue
                    .lease
                    .as_ref()
                    .is_some_and(|l| l.active && l.host == to) =>
        {
            issue.desktop_moved = Some(to);
        }
        _ => {}
    }
}

/// Marks the linked pull requests whose auto-merge the dispatcher enabled at the forge (#583).
fn overlay_auto_merge(model: &mut ReadModel, state_dir: &std::path::Path) {
    let keys = cached_json::<std::collections::BTreeSet<String>>(
        state_dir.join(gitoodo_core::control::AUTO_MERGE_FILE),
    );
    if keys.is_empty() {
        return;
    }
    for repo in &mut model.repos {
        for issue in &mut repo.issues {
            if let Some(pull) = issue.pull.as_mut() {
                let key =
                    gitoodo_core::control::pull_key(&repo.account_id, &repo.full_name, pull.number);
                pull.auto_merge = keys.contains(&key);
            }
        }
    }
}

/// Fills `wait` of the linked pull requests the dispatcher's merge waits for, with the reason
/// of its last merge round (review slot, update turn, checks, ...), for the board row.
fn overlay_pr_waits(model: &mut ReadModel, state_dir: &std::path::Path) {
    use gitoodo_core::orchestration::dispatch::pr_queue;
    let waits = cached_json::<pr_queue::Waits>(pr_queue::path_in(state_dir));
    if waits.is_empty() {
        return;
    }
    apply_pr_waits(model, &waits);
}

fn apply_pr_waits(
    model: &mut ReadModel,
    waits: &gitoodo_core::orchestration::dispatch::pr_queue::Waits,
) {
    for repo in &mut model.repos {
        for issue in &mut repo.issues {
            // Keyed by the issue the pull request closes (the dispatcher's work key).
            let key = format!("{}/{}#{}", repo.account_id, repo.full_name, issue.number);
            if let Some(pull) = issue.pull.as_mut() {
                pull.wait = waits.get(&key).cloned();
            }
        }
    }
}

/// Why an account's token could not be read; `message` carries no token.
struct TokenFailure {
    message: String,
    /// The keychain wants the user's approval (or the user declined), which a background read
    /// cannot obtain. Surfaced to the app as an actionable state instead of a blind retry.
    needs_approval: bool,
}

fn read_token(store: &dyn SecretStore, account_id: &str) -> Result<Token, TokenFailure> {
    match store.get(account_id) {
        Ok(Some(token)) => Ok(token),
        Ok(None) => Err(TokenFailure {
            message: format!(
                "no token (keychain or {})",
                gitoodo_core::secrets::service_token_env(account_id)
            ),
            needs_approval: false,
        }),
        Err(err) => Err(TokenFailure {
            needs_approval: matches!(err, SecretError::AccessNeeded | SecretError::Denied),
            message: err.to_string(),
        }),
    }
}

async fn poll_account(
    account: &AccountConfig,
    token: Token,
    settings: &Settings,
    writer: &gitoodo_core::orchestration::Writer,
    orchestration: &gitoodo_core::orchestration::config::Config,
    notes: &mut Vec<String>,
    progress: Progress<'_>,
) -> Result<AccountPoll, String> {
    let adapter: Arc<dyn gitoodo_core::forge::ForgeAdapter> = Arc::from(
        gitoodo_core::forge::audited_adapter_for(
            account.kind,
            &account.base_url,
            token.expose(),
            "classifier",
        )
        .map_err(|e| e.to_string())?,
    );
    // Writes go through the orchestrator account of this forge host (#764); reads stay here.
    let acting = gitoodo_core::orchestration::acting::write_account(
        orchestration,
        &settings.accounts,
        &account.id,
    )
    .unwrap_or(account);
    let write_adapter = if acting.id == account.id {
        adapter.clone()
    } else {
        let store =
            gitoodo_core::secrets::ServiceEnvStore::new(gitoodo_core::secrets::KeyringStore::new());
        crate::work::adapter_of(&store, acting, "classifier")?
    };
    // Leases written before an account switch stay readable (#764).
    let writers = gitoodo_core::orchestration::acting::known_writers(orchestration, account);
    let dashboard = dashboard_view(&settings.views);
    let repos = adapter.list_repos().await.map_err(|e| e.to_string())?;
    let mut selected: Vec<(Repo, RepoState)> = Vec::new();
    // Switched on but without autopilot and outside the dashboard view: the release view still
    // lists them, so they are read for it at a slower pace (`release_only`).
    let mut left_out: Vec<Repo> = Vec::new();
    for repo in &repos {
        let rule = orchestration
            .repos
            .iter()
            .find(|r| r.account_id == account.id && r.full_name == repo.full_name);
        let disabled = settings
            .disabled_repos
            .iter()
            .any(|d| d.account_id == account.id && d.full_name == repo.full_name);
        let state = RepoState::resolve(disabled, rule);
        if reads(
            dashboard.as_ref(),
            &account.id,
            &repo.full_name,
            rule.is_some(),
            state,
        ) {
            selected.push((repo.clone(), state));
        } else if state == RepoState::Observed {
            left_out.push(repo.clone());
        }
    }
    let asked = gitoodo_core::addressee::asked_login(settings, account);
    let scope = RepoScope {
        adapter: &adapter,
        write_adapter: &write_adapter,
        account,
        acting,
        asked: &asked,
        writers: &writers,
        writer,
        orchestration,
        ai: &settings.ai,
        parallel: PARALLEL_REPOS,
    };
    (progress.noted)(PassStep::Listed(
        selected
            .iter()
            .filter(|(_, state)| *state != RepoState::Off)
            .count(),
    ));
    let mut poll = poll_repos(&scope, &selected, &repos, notes, progress).await;
    // After the board's repositories, so they reach the dispatcher and the app first.
    let due: Vec<Repo> = left_out
        .iter()
        .filter(|r| {
            progress
                .release_due
                .contains(&format!("{}/{}", account.id, r.full_name))
        })
        .cloned()
        .collect();
    if !due.is_empty() {
        poll.release_reads = release_only::read(&scope, &due, &repos).await;
    }
    poll.left_out = left_out.into_iter().map(|r| r.full_name).collect();
    Ok(poll)
}

/// Whether the classifier reads `full_name`: every repo Gitoodo works on (active or paused; one
/// switched off only shows as off), plus what the agent dashboard view covers. Without that
/// view the repos the account merely can see are not read at all (#337: 36 repos, 3.5 min).
fn reads(
    dashboard: Option<&gitoodo_core::store::views::DashboardConfig>,
    account_id: &str,
    full_name: &str,
    has_rule: bool,
    state: RepoState,
) -> bool {
    (has_rule && (state == RepoState::Off || state.writes()))
        || dashboard.is_some_and(|d| d.repos.covers(account_id, full_name))
}

/// What one account needs to poll its repos.
struct RepoScope<'a> {
    adapter: &'a Arc<dyn gitoodo_core::forge::ForgeAdapter>,
    write_adapter: &'a Arc<dyn gitoodo_core::forge::ForgeAdapter>,
    account: &'a AccountConfig,
    acting: &'a AccountConfig,
    /// Who the account's questions go to (#1511).
    asked: &'a str,
    writers: &'a [String],
    writer: &'a gitoodo_core::orchestration::Writer,
    orchestration: &'a gitoodo_core::orchestration::config::Config,
    /// The AI settings, for triage's models and budget.
    ai: &'a gitoodo_core::store::settings::AiConfig,
    /// Repositories polled at once: [`PARALLEL_REPOS`] (other values only in measurements).
    parallel: usize,
}

/// What one account's poll produced. A repo that failed is listed in `failed` (repo, reason)
/// and carries the reason in its model; the other repos of the account are polled as usual.
#[derive(Default)]
struct AccountPoll {
    snapshots: Vec<RepoSnapshot>,
    models: Vec<RepoModel>,
    failed: Vec<(String, String)>,
    /// Set when every repo read this poll failed for a reason outside the repos themselves
    /// (forge down, server errors): then the account is in trouble, not a repo, and the app
    /// reports it as a classifier error. Otherwise a failing repo shows only at that repo.
    all_failed: Option<String>,
    timing: PollTiming,
    /// The repositories the listing left out of the poll, read for the release view only.
    left_out: Vec<String>,
    /// What this poll read of them ([`release_only::due`]).
    release_reads: release_only::Reads,
}

/// Repositories of one account the classifier polls at once (#1422, docs/robustness.md); triage
/// still takes one repository at a time.
const PARALLEL_REPOS: usize = 4;
/// A repository whose part of a poll took longer gets its own `classifier.repo_slow` line.
const SLOW_REPO: Duration = Duration::from_secs(10);

/// Where the poll hands each repository's model as soon as it is read (#1422).
type Publish<'a> = dyn Fn(Vec<RepoModel>) + Send + Sync + 'a;

/// What a poll goes by besides the repositories: their order and where models go early.
#[derive(Clone, Copy)]
struct Progress<'a> {
    hints: &'a PollHints,
    /// Repositories (`account/owner/name`) this poll reads for the release view only, if its
    /// listing still leaves them out ([`release_only::due`]).
    release_due: &'a BTreeSet<String>,
    publish: &'a Publish<'a>,
    /// How far the poll is, for [`rpc::PassProgress`].
    noted: &'a Noted<'a>,
}

/// One step of a poll that the pass count follows (#1421).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PassStep {
    /// An account listed its repositories: this many are read in this poll.
    Listed(usize),
    /// One repository's read ended, with or without a model.
    Read,
}

/// Where a poll tells its [`PassStep`]s.
type Noted<'a> = dyn Fn(PassStep) + Send + Sync + 'a;

/// What the state says about the repositories (`account/owner/name`) before a poll: those with
/// a resolver attempt waiting go first (the attempt starts once its repo was read in this run,
/// `docs/orchestrator/resolver.md`), those with ready issues or issues waiting for triage early.
#[derive(Debug, Default)]
struct PollHints {
    resolver: std::collections::BTreeSet<String>,
    busy: std::collections::BTreeSet<String>,
}

impl PollHints {
    /// The hints from the model the dispatcher plans with now and the state folder.
    fn of(shared: &Shared) -> Self {
        let inner = lock(&shared.inner);
        Self::load(
            &shared.state_dir,
            inner.kept.as_ref().unwrap_or(&inner.model),
        )
    }

    fn load(state_dir: &Path, model: &ReadModel) -> Self {
        let mut hints = Self::from_state(
            model,
            &cached_json::<gitoodo_core::triage::store::Store>(
                state_dir.join(gitoodo_core::triage::store::FILE),
            ),
        );
        hints.resolver = cached_resolvers(gitoodo_core::resolver::path_in(state_dir))
            .iter()
            .filter(|(_, e)| e.state.active())
            .filter_map(|(key, _)| key.rsplit_once('#').map(|(repo, _)| repo.to_owned()))
            .collect();
        hints
    }

    fn from_state(model: &ReadModel, triage: &gitoodo_core::triage::store::Store) -> Self {
        let mut busy: std::collections::BTreeSet<String> = model
            .repos
            .iter()
            .filter(|r| r.issues.iter().any(|i| i.readiness == Readiness::Ready))
            .map(RepoModel::key)
            .collect();
        busy.extend(
            triage
                .pending
                .iter()
                .filter(|(_, p)| !p.issues.is_empty())
                .map(|(repo, _)| repo.clone()),
        );
        Self {
            resolver: std::collections::BTreeSet::new(),
            busy,
        }
    }
}

/// The order the repositories of `account_id` are polled in (#1422): those with a waiting
/// resolver attempt first, then Autopilot on, then those with ready issues or issues waiting for
/// triage, then the rest; otherwise as listed.
fn poll_order(account_id: &str, repos: &[(Repo, RepoState)], hints: &PollHints) -> Vec<usize> {
    let mut order: Vec<usize> = (0..repos.len()).collect();
    order.sort_by_key(|&index| {
        let (repo, state) = &repos[index];
        let key = format!("{account_id}/{}", repo.full_name);
        (
            !hints.resolver.contains(&key),
            !state.dispatches(),
            !hints.busy.contains(&key),
        )
    });
    order
}

/// How long the steps of a poll took (summed over repositories, so above the wall time when
/// they ran at once).
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
struct Phases {
    triage: Duration,
    reconcile: Duration,
    fetch: Duration,
    collect: Duration,
}

impl Phases {
    fn total(&self) -> Duration {
        self.triage + self.reconcile + self.fetch + self.collect
    }

    fn add(&mut self, other: &Self) {
        self.triage += other.triage;
        self.reconcile += other.reconcile;
        self.fetch += other.fetch;
        self.collect += other.collect;
    }
}

/// How one poll went in time, for `classifier.cycle`.
#[derive(Debug, Default, Clone)]
struct PollTiming {
    phases: Phases,
    /// The whole-model read after the repositories (cross-repository dependencies).
    model: Duration,
    /// The slowest repository and its time.
    slowest: Option<(String, Duration)>,
    /// Each repository's time, steps and requests, in the order they ended (for
    /// `measure_one_poll`).
    #[cfg(test)]
    repos: Vec<RepoTime>,
}

/// One repository's part of a poll in time and requests (#1456).
#[cfg(test)]
#[derive(Debug, Clone)]
struct RepoTime {
    repo: String,
    phases: Phases,
    requests: gitoodo_core::forge::stats::Count,
}

impl PollTiming {
    fn add(&mut self, other: &Self) {
        self.phases.add(&other.phases);
        self.model += other.model;
        if let Some((repo, took)) = &other.slowest
            && self.slowest.as_ref().is_none_or(|(_, t)| took > t)
        {
            self.slowest = Some((repo.clone(), *took));
        }
        #[cfg(test)]
        self.repos.extend(other.repos.iter().cloned());
    }
}

/// The turns of one account's poll: triage one repository at a time (its store and its model
/// calls are not shared), and every step one repository at a time once the forge asked to slow
/// down (a rate limit that outlasted the HTTP layer's own waits).
#[derive(Default)]
struct Turns {
    triage: tokio::sync::Mutex<()>,
    slow: std::sync::atomic::AtomicBool,
    single: tokio::sync::Mutex<()>,
}

/// Runs the triage `step` in the poll's one triage turn; how long it took once its turn came.
async fn triage_turn<F: std::future::Future>(turns: &Turns, step: F) -> Duration {
    let _turn = turns.triage.lock().await;
    let started = std::time::Instant::now();
    step.await;
    started.elapsed()
}

/// One repository's part of a poll.
struct RepoDone {
    index: usize,
    snapshot: Option<RepoSnapshot>,
    /// Its model; `None` when it could not be read.
    model: Option<RepoModel>,
    failed: Option<(String, PollProblem)>,
    notices: Vec<String>,
    phases: Phases,
    rate_limited: bool,
    /// The forge requests its steps sent (#1456).
    requests: gitoodo_core::forge::stats::Count,
}

/// [`poll_steps`] with the requests they sent.
async fn poll_repo(
    scope: &RepoScope<'_>,
    all: &[Repo],
    repo: (usize, &Repo, RepoState),
    turns: &Turns,
) -> RepoDone {
    let (mut done, requests) =
        gitoodo_core::forge::stats::counted(poll_steps(scope, all, repo, turns)).await;
    done.requests = requests;
    done
}

/// Triage, reconcile, snapshot and model of one repository; a failing step is recorded and the
/// next goes on.
async fn poll_steps(
    scope: &RepoScope<'_>,
    all: &[Repo],
    (index, repo, state): (usize, &Repo, RepoState),
    turns: &Turns,
) -> RepoDone {
    use std::sync::atomic::Ordering;
    let _single = if turns.slow.load(Ordering::Relaxed) {
        Some(turns.single.lock().await)
    } else {
        None
    };
    let account = scope.account;
    let mut done = RepoDone {
        index,
        snapshot: None,
        model: None,
        failed: None,
        notices: Vec::new(),
        phases: Phases::default(),
        rate_limited: false,
        requests: gitoodo_core::forge::stats::Count::default(),
    };
    let rule = scope
        .orchestration
        .repos
        .iter()
        .find(|r| r.account_id == account.id && r.full_name == repo.full_name);
    if let Some(rule) = rule {
        let target = gitoodo_core::orchestration::Target {
            adapter: scope.write_adapter.clone(),
            repo: repo.clone(),
            config: crate::work::acting_rule(rule, account, scope.acting, scope.asked),
            writers: scope.writers.to_vec(),
            asked: Some(scope.asked.to_owned()),
        };
        // Triage first: a new issue gets its labels and questions before the intake marks it
        // ready and the dispatcher sees it (`docs/orchestrator/triage.md`). One repository at a
        // time, also while the other steps run for several.
        done.phases.triage = triage_turn(
            turns,
            scope.writer.triage(&target, scope.orchestration, scope.ai),
        )
        .await;
        // A failed write pass still lets the repo be read and shown.
        let started = std::time::Instant::now();
        match scope.writer.reconcile(&target, scope.orchestration).await {
            Ok(notices) => done.notices = notices,
            Err(err) => {
                let separate_writer = scope.acting.id != account.id;
                let problem = match &err {
                    // The repo reads fine with the user's account but the worker account
                    // that writes for it cannot reach it: it lacks access to this repo.
                    gitoodo_core::orchestration::Error::Forge(
                        ForgeError::NotFound | ForgeError::Forbidden { .. },
                    ) if separate_writer => PollProblem::WorkerAccess {
                        account_id: scope.acting.id.clone(),
                        login: scope.acting.login.clone(),
                    },
                    gitoodo_core::orchestration::Error::Forge(err) => problem_of(err),
                    _ => PollProblem::Other,
                };
                done.rate_limited |= matches!(
                    err,
                    gitoodo_core::orchestration::Error::Forge(ForgeError::RateLimited { .. })
                );
                done.failed = Some((err.to_string(), problem));
            }
        }
        done.phases.reconcile = started.elapsed();
    }
    let started = std::time::Instant::now();
    // What the read shows is as of its start (#1493): a label set while it ran may be missing,
    // so a later stamp would let the dispatcher take stale labels for news.
    let read_from = OffsetDateTime::now_utc();
    match queue::fetch_repo(scope.adapter.as_ref(), &account.id, repo, &account.login).await {
        Ok(snapshot) => done.snapshot = Some(snapshot),
        Err(err) => {
            done.rate_limited |= matches!(err, ForgeError::RateLimited { .. });
            done.failed
                .get_or_insert_with(|| (err.to_string(), problem_of(&err)));
        }
    }
    done.phases.fetch = started.elapsed();
    let started = std::time::Instant::now();
    match collect_models(scope, &[(repo.clone(), state)], all).await {
        Ok(mut models) if models.len() == 1 => {
            let mut model = models.remove(0);
            model.polled_at = Some(read_from);
            done.model = Some(model);
        }
        Ok(_) => {}
        Err(err) => {
            done.rate_limited |= matches!(err, ForgeError::RateLimited { .. });
            done.failed
                .get_or_insert_with(|| (err.to_string(), problem_of(&err)));
        }
    }
    done.phases.collect = started.elapsed();
    done
}

/// [`read_model::collect`] of `repos` with the scope's account.
async fn collect_models(
    scope: &RepoScope<'_>,
    repos: &[(Repo, RepoState)],
    all: &[Repo],
) -> Result<Vec<RepoModel>, ForgeError> {
    read_model::collect(
        scope.adapter.as_ref(),
        &scope.account.id,
        &scope.acting.login,
        scope.writers,
        repos,
        all,
        scope.orchestration,
        OffsetDateTime::now_utc(),
    )
    .await
}

/// Marks a model with its repository's failure, if any.
fn with_failure(mut model: RepoModel, failed: Option<&(String, PollProblem)>) -> RepoModel {
    if let Some((reason, problem)) = failed {
        model.poll_error = Some(reason.clone());
        model.poll_problem = Some(problem.clone());
    }
    model
}

/// Independent repositories already have complete models. Only cross-repository edges
/// need the joint pass (cycles and release dependency propagation).
fn needs_joint_model(done: &[RepoDone]) -> bool {
    done.iter()
        .filter_map(|repo| repo.model.as_ref())
        .any(|model| {
            model.issues.iter().any(|issue| {
                issue.dependencies.iter().any(|key| {
                    key.rsplit_once('#')
                        .is_some_and(|(repo, _)| repo != model.full_name)
                })
            })
        })
}

/// Polls `selected` (docs/robustness.md): up to [`PARALLEL_REPOS`] repositories at once in the
/// order of [`poll_order`], triage one at a time. Each repository's model goes to `publish` as
/// soon as it is read, so the dispatcher can plan with it before the poll ends (#1422); a
/// repository that could not be read is not published, its last model stays until the poll
/// ends. A failing step of one repo is logged with the repo's name, recorded in its model and
/// never stops the others. The next poll tries it again.
async fn poll_repos(
    scope: &RepoScope<'_>,
    selected: &[(Repo, RepoState)],
    all: &[Repo],
    notes: &mut Vec<String>,
    Progress {
        hints,
        publish,
        noted,
        ..
    }: Progress<'_>,
) -> AccountPoll {
    use futures_util::StreamExt;
    let account = scope.account;
    let mut poll = AccountPoll::default();
    let off: Vec<RepoModel> = selected
        .iter()
        .filter(|(_, state)| *state == RepoState::Off)
        .map(|(repo, state)| empty_model(&account.id, repo, *state))
        .collect();
    if !off.is_empty() {
        publish(off);
    }
    // The account's own reads every repository needs, once before they go at once: the read
    // cache answers a repeated read, not one still on its way (`forge::read_cache`).
    let _ = scope.adapter.current_user().await;
    if !Arc::ptr_eq(scope.adapter, scope.write_adapter) {
        let _ = scope.write_adapter.current_user().await;
    }
    let turns = Turns::default();
    let order: Vec<usize> = poll_order(&account.id, selected, hints)
        .into_iter()
        .filter(|&index| selected[index].1 != RepoState::Off)
        .collect();
    let mut done: Vec<RepoDone> = Vec::with_capacity(order.len());
    {
        let mut running = futures_util::stream::iter(order.iter().copied().map(|index| {
            let (repo, state) = &selected[index];
            poll_repo(scope, all, (index, repo, *state), &turns)
        }))
        .buffer_unordered(scope.parallel.max(1));
        while let Some(repo) = running.next().await {
            if repo.rate_limited && !turns.slow.swap(true, std::sync::atomic::Ordering::Relaxed) {
                tracing::info!(event = "classifier.slow_down", account = %account.id, repo = %selected[repo.index].0.full_name, "the forge asked to slow down: the rest of the poll goes one repository at a time");
            }
            for notice in &repo.notices {
                tracing::info!(event = "classifier.reconciled", note = %notice, "repo reconciled");
            }
            notes.extend(repo.notices.iter().cloned());
            let took = repo.phases.total();
            let name = &selected[repo.index].0.full_name;
            if took >= SLOW_REPO {
                tracing::info!(
                    event = "classifier.repo_slow",
                    account = %account.id,
                    repo = %name,
                    duration_ms = millis(took),
                    triage_ms = millis(repo.phases.triage),
                    reconcile_ms = millis(repo.phases.reconcile),
                    fetch_ms = millis(repo.phases.fetch),
                    collect_ms = millis(repo.phases.collect),
                    requests = repo.requests.requests,
                    cached = repo.requests.cached,
                    "repo poll took long"
                );
            }
            poll.timing.phases.add(&repo.phases);
            #[cfg(test)]
            poll.timing.repos.push(RepoTime {
                repo: name.clone(),
                phases: repo.phases,
                requests: repo.requests,
            });
            if poll.timing.slowest.as_ref().is_none_or(|(_, t)| took > *t) {
                poll.timing.slowest = Some((name.clone(), took));
            }
            if let Some(model) = &repo.model {
                publish(vec![with_failure(model.clone(), repo.failed.as_ref())]);
            }
            noted(PassStep::Read);
            done.push(repo);
        }
    }
    // Only cross-repository dependencies require the joint model (cycles and release items).
    // Independent repositories reuse their completed models without collecting a second time.
    // If the joint read fails, keep the single-repository models.
    let read: Vec<(Repo, RepoState)> = order
        .iter()
        .filter(|&&index| done.iter().any(|d| d.index == index && d.model.is_some()))
        .map(|&index| selected[index].clone())
        .collect();
    let started = std::time::Instant::now();
    let mut whole: std::collections::BTreeMap<String, RepoModel> =
        if read.len() > 1 && needs_joint_model(&done) {
            collect_models(scope, &read, all)
                .await
                .map(|models| {
                    models
                        .into_iter()
                        .map(|m| (m.full_name.clone(), m))
                        .collect()
                })
                .unwrap_or_default()
        } else {
            std::collections::BTreeMap::new()
        };
    poll.timing.model = started.elapsed();
    let mut failed: std::collections::BTreeMap<String, (String, PollProblem)> =
        std::collections::BTreeMap::new();
    done.sort_by_key(|d| d.index);
    let mut done = done.into_iter().peekable();
    for (index, (repo, state)) in selected.iter().enumerate() {
        if *state == RepoState::Off {
            poll.models.push(empty_model(&account.id, repo, *state));
            continue;
        }
        let Some(repo_done) = done.next_if(|d| d.index == index) else {
            continue;
        };
        if let Some(snapshot) = repo_done.snapshot {
            poll.snapshots.push(snapshot);
        }
        let model = match (whole.remove(&repo.full_name), repo_done.model) {
            (Some(mut model), Some(single)) => {
                model.polled_at = single.polled_at;
                model
            }
            (_, Some(single)) => single,
            (_, None) => empty_model(&account.id, repo, *state),
        };
        poll.models
            .push(with_failure(model, repo_done.failed.as_ref()));
        if let Some(failure) = repo_done.failed {
            failed.insert(repo.full_name.clone(), failure);
        }
    }
    let polled = selected
        .iter()
        .filter(|(_, state)| *state != RepoState::Off)
        .count();
    let repo_bound = |p: &PollProblem| {
        matches!(
            p,
            PollProblem::WorkerAccess { .. } | PollProblem::RepoAccess
        )
    };
    if polled > 0 && failed.len() == polled && !failed.values().any(|(_, p)| repo_bound(p)) {
        poll.all_failed = failed.values().next().map(|(reason, _)| reason.clone());
    }
    for (repo, (reason, problem)) in failed {
        tracing::warn!(event = "classifier.repo_error", account = %account.id, repo = %repo, error = %reason, problem = ?problem, "repo poll failed");
        poll.failed.push((repo, reason));
    }
    poll
}

fn millis(took: Duration) -> u64 {
    u64::try_from(took.as_millis()).unwrap_or(u64::MAX)
}

/// What a repo's failed read means for the user (the write pass names a worker account itself).
fn problem_of(err: &ForgeError) -> PollProblem {
    match err {
        ForgeError::NotFound | ForgeError::Forbidden { .. } => PollProblem::RepoAccess,
        ForgeError::Server { .. } => PollProblem::ForgeServer,
        ForgeError::Unreachable | ForgeError::Tls | ForgeError::RateLimited { .. } => {
            PollProblem::Network
        }
        _ => PollProblem::Other,
    }
}

fn empty_model(account_id: &str, repo: &Repo, state: RepoState) -> RepoModel {
    RepoModel {
        account_id: account_id.to_owned(),
        full_name: repo.full_name.clone(),
        state,
        issues: Vec::new(),
        release: Default::default(),
        findings: Vec::new(),
        poll_error: None,
        poll_problem: None,
        polled_at: None,
    }
}

/// The question just flagged on issue `number` of `account`/`repo` shows at once (#1535): until
/// the next poll reads the labels again, the served model still says `stalled` (or `ready`), and
/// the app showed the issue as stuck with "Solve" while it only waited for an answer. The next
/// poll replaces the issue with what the forge says.
fn mark_asked(model: &mut ReadModel, account: &str, repo: &str, number: u64) {
    if let Some(issue) = model
        .repos
        .iter_mut()
        .filter(|r| r.account_id == account && r.full_name == repo)
        .flat_map(|r| r.issues.iter_mut())
        .find(|i| i.number == number)
    {
        issue.readiness = Readiness::NeedsHuman;
    }
}

/// Reflects a status transition the classifier just wrote in the served read model (#2415) so
/// the app shows `in-review` / `in-progress` / `stalled` right away instead of flashing stale
/// `in-progress` without a worker until the next poll. The next poll replaces the issue from the
/// forge.
fn mark_flag(model: &mut ReadModel, account: &str, repo: &str, number: u64, flag: rpc::Flag) {
    let Some(issue) = model
        .repos
        .iter_mut()
        .filter(|r| r.account_id == account && r.full_name == repo)
        .flat_map(|r| r.issues.iter_mut())
        .find(|i| i.number == number)
    else {
        return;
    };
    let swap = |labels: &mut Vec<String>, from: &str, to: &str| {
        labels.retain(|l| gitoodo_core::orchestration::catalog::alias(l) != from);
        if !labels
            .iter()
            .any(|l| gitoodo_core::orchestration::catalog::alias(l) == to)
        {
            labels.push(to.to_owned());
        }
    };
    match flag {
        rpc::Flag::InReview if issue.readiness == Readiness::InProgress => {
            issue.readiness = Readiness::InReview;
            swap(
                &mut issue.labels,
                gitoodo_core::orchestration::catalog::IN_PROGRESS,
                gitoodo_core::orchestration::catalog::IN_REVIEW,
            );
        }
        rpc::Flag::InProgress if issue.readiness == Readiness::InReview => {
            issue.readiness = Readiness::InProgress;
            swap(
                &mut issue.labels,
                gitoodo_core::orchestration::catalog::IN_REVIEW,
                gitoodo_core::orchestration::catalog::IN_PROGRESS,
            );
        }
        rpc::Flag::Stalled
            if matches!(issue.readiness, Readiness::InProgress | Readiness::InReview) =>
        {
            issue.readiness = Readiness::Stalled;
            issue.labels.retain(|l| {
                let c = gitoodo_core::orchestration::catalog::alias(l);
                c != gitoodo_core::orchestration::catalog::IN_PROGRESS
                    && c != gitoodo_core::orchestration::catalog::IN_REVIEW
            });
            if !issue.labels.iter().any(|l| {
                gitoodo_core::orchestration::catalog::alias(l)
                    == gitoodo_core::orchestration::catalog::STALLED
            }) {
                issue
                    .labels
                    .push(gitoodo_core::orchestration::catalog::STALLED.to_owned());
            }
        }
        rpc::Flag::Requeue if issue.readiness == Readiness::InProgress => {
            issue.readiness = Readiness::Ready;
            swap(
                &mut issue.labels,
                gitoodo_core::orchestration::catalog::IN_PROGRESS,
                gitoodo_core::orchestration::catalog::READY,
            );
        }
        _ => {}
    }
}

fn mark_flag_in(inner: &mut Inner, account: &str, repo: &str, number: u64, flag: rpc::Flag) {
    mark_flag(&mut inner.model, account, repo, number, flag);
    if let Some(model) = &mut inner.kept {
        mark_flag(model, account, repo, number, flag);
    }
}

/// Answers one request from the current state.
pub async fn answer(request: Request, shared: &Shared) -> Reply {
    match request {
        Request::Flag {
            account_id,
            repo,
            issue,
            flag: rpc::Flag::NeedsHuman,
        } => question_outbox::accept(shared, &account_id, &repo, issue),
        request @ (Request::Next { .. } | Request::Done { .. } | Request::Flag { .. }) => {
            let model_flag = match &request {
                Request::Flag {
                    account_id,
                    repo,
                    issue,
                    flag,
                } if matches!(
                    flag,
                    rpc::Flag::InReview
                        | rpc::Flag::InProgress
                        | rpc::Flag::Stalled
                        | rpc::Flag::Requeue
                ) =>
                {
                    Some((account_id.clone(), repo.clone(), *issue, *flag))
                }
                _ => None,
            };
            let done_review = matches!(
                &request,
                Request::Done { result, .. }
                    if crate::work::done_enters_review(result)
            );
            let reply = crate::work::answer(request, &shared.config_dir, &shared.writer).await;
            if matches!(reply, Reply::Flagged)
                && let Some((account, repo, number, flag)) = model_flag
            {
                let mut inner = lock(&shared.inner);
                mark_flag_in(&mut inner, &account, &repo, number, flag);
            } else if done_review
                && let Reply::Completed { lease } = &reply
                && let Some(number) = lease.work.issue_number()
            {
                let mut inner = lock(&shared.inner);
                mark_flag_in(
                    &mut inner,
                    lease.account_id(),
                    lease.repo(),
                    number,
                    rpc::Flag::InReview,
                );
            }
            reply
        }
        Request::Ping => Reply::Pong {
            full_disk_access: gitoodo_core::full_disk_access::probe(),
            version: env!("CARGO_PKG_VERSION").to_owned(),
        },
        Request::Pass => Reply::Pass(lock(&shared.inner).pass.clone()),
        Request::Poll => {
            lock(&shared.inner).clock.request(OffsetDateTime::now_utc());
            shared.wake.notify_one();
            Reply::PollScheduled
        }
        Request::PollTimes => Reply::PollTimes(lock(&shared.inner).clock.clone()),
        request @ (Request::ReadModel { .. } | Request::DispatchModel) => {
            // The app asks `immediate`, so a long first poll (minutes over many repos) never keeps
            // its views waiting; the model then has no `polled_at` yet (#337). The dispatcher asks
            // for the kept model of the last run, so its first round after a start places work at
            // once instead of after the first poll.
            let use_kept = request == Request::DispatchModel
                && *shared.polls.borrow() == 0
                && lock(&shared.inner).kept.is_some();
            let wait = matches!(request, Request::ReadModel { immediate: false })
                || (request == Request::DispatchModel && !use_kept);
            if wait {
                let mut polls = shared.polls.clone();
                let _ = tokio::time::timeout(FIRST_POLL_WAIT, polls.wait_for(|n| *n > 0)).await;
            }
            let mut model = {
                let mut inner = lock(&shared.inner);
                inner.outbox.reopen_if_lost();
                let mut model = if use_kept {
                    inner.kept.as_ref().unwrap_or(&inner.model)
                } else {
                    &inner.model
                }
                .clone();
                if let Err(err) = inner.outbox.overlay(&mut model) {
                    return Reply::Error {
                        message: err.to_string(),
                    };
                }
                model
            };
            if request == Request::DispatchModel {
                // Nothing is planned with the repositories read for the release view only.
                model.release_only.clear();
            }
            overlay_host_waits(&mut model, &shared.state_dir);
            overlay_stalls(&mut model, &shared.state_dir, &shared.config_dir);
            overlay_triage(&mut model, &shared.state_dir);
            overlay_desktop_waits(&mut model, &shared.state_dir);
            overlay_emergency_stops(&mut model, &shared.state_dir);
            overlay_overlap_waits(&mut model, &shared.state_dir);
            overlay_resource_waits(&mut model, &shared.state_dir);
            overlay_auto_merge(&mut model, &shared.state_dir);
            overlay_pr_waits(&mut model, &shared.state_dir);
            Reply::ReadModel(Box::new(model))
        }
        Request::Status | Request::Ack => {
            let mut polls = shared.polls.clone();
            let _ = tokio::time::timeout(FIRST_POLL_WAIT, polls.wait_for(|n| *n > 0)).await;
            let mut inner = lock(&shared.inner);
            let _ = reopen_state_if_lost(&mut inner);
            let snapshots = match inner.db.snapshots() {
                Ok(s) => s,
                Err(err) => {
                    return Reply::Error {
                        message: format!("state file: {err}"),
                    };
                }
            };
            let mut picture = queue::picture_with_focus(
                &snapshots,
                &inner.model.repos,
                OffsetDateTime::now_utc(),
            );
            picture.summary.not_read = inner.not_read;
            let digest = picture.wake_digest();
            if request == Request::Ack {
                return match inner.db.set_ack(&digest) {
                    Ok(()) => Reply::Acked { digest },
                    Err(err) => Reply::Error {
                        message: format!("state file: {err}"),
                    },
                };
            }
            let ack = inner.db.ack().ok().flatten();
            Reply::Status(StatusReply {
                changed: picture.changed_since(ack.as_deref()),
                picture,
                digest,
                polled_at: inner.polled_at,
                errors: inner.errors.clone(),
                approvals_needed: inner.approvals_needed.clone(),
                secret_backend: inner.secret_backend.clone(),
            })
        }
    }
}

async fn handle<S: AsyncRead + AsyncWrite + Unpin>(stream: S, shared: Shared) {
    let (read, mut write) = tokio::io::split(stream);
    let mut reader = BufReader::new(read);
    let request = tokio::time::timeout(
        REQUEST_TIMEOUT,
        rpc::read_message::<Request, _>(&mut reader, MAX_REQUEST),
    )
    .await;
    let reply = match request {
        Ok(Ok(Some(request))) => answer(request, &shared).await,
        Ok(Ok(None)) => return,
        Ok(Err(err)) => Reply::Error {
            message: format!("bad request: {err}"),
        },
        Err(_) => Reply::Error {
            message: "request timed out".to_owned(),
        },
    };
    let _ = rpc::write_message(&mut write, &reply).await;
}

#[cfg(unix)]
type Listener = tokio::net::UnixListener;

#[cfg(unix)]
fn listen(socket: &Path) -> Result<Listener, String> {
    use std::os::unix::fs::PermissionsExt as _;
    if let Some(dir) = socket.parent() {
        create_private_dir(dir)?;
    }
    if std::os::unix::net::UnixStream::connect(socket).is_ok() {
        return Err(format!(
            "another daemon already listens on {}",
            socket.display()
        ));
    }
    let _ = std::fs::remove_file(socket);
    let listener = tokio::net::UnixListener::bind(socket)
        .map_err(|e| format!("socket {}: {e}", socket.display()))?;
    // The folder is 0700 already, so nobody else can reach the socket in between.
    std::fs::set_permissions(socket, std::fs::Permissions::from_mode(0o600))
        .map_err(|e| format!("socket {}: {e}", socket.display()))?;
    Ok(listener)
}

#[cfg(unix)]
async fn serve(listener: Listener, shared: Shared) -> Result<(), String> {
    loop {
        let (stream, _) = listener.accept().await.map_err(|e| e.to_string())?;
        tokio::spawn(handle(stream, shared.clone()));
    }
}

#[cfg(windows)]
type Listener = (PathBuf, tokio::net::windows::named_pipe::NamedPipeServer);

#[cfg(windows)]
fn listen(socket: &Path) -> Result<Listener, String> {
    use tokio::net::windows::named_pipe::ServerOptions;
    // Default pipe security: the creating user, SYSTEM and administrators; remote clients are
    // refused. A dedicated DACL is an open point (docs/daemon.md).
    let server = ServerOptions::new()
        .first_pipe_instance(true)
        .reject_remote_clients(true)
        .create(socket)
        .map_err(|e| format!("pipe {}: {e}", socket.display()))?;
    Ok((socket.to_owned(), server))
}

#[cfg(windows)]
async fn serve(listener: Listener, shared: Shared) -> Result<(), String> {
    use tokio::net::windows::named_pipe::ServerOptions;
    let (path, mut server) = listener;
    loop {
        server.connect().await.map_err(|e| e.to_string())?;
        let next = ServerOptions::new()
            .reject_remote_clients(true)
            .create(&path)
            .map_err(|e| e.to_string())?;
        let connected = std::mem::replace(&mut server, next);
        tokio::spawn(handle(connected, shared.clone()));
    }
}

#[cfg(test)]
mod poll_cost;
mod release_only;

#[cfg(test)]
mod tests {
    use super::*;
    use gitoodo_core::model::ChecksState;
    use gitoodo_core::model::{Mergeable, PullStatus};

    struct Fixed(Result<Option<&'static str>, fn() -> SecretError>);

    impl SecretStore for Fixed {
        fn get(&self, _: &str) -> Result<Option<Token>, SecretError> {
            self.0.map(|t| t.map(Token::new)).map_err(|e| e())
        }
        fn set(&self, _: &str, _: &Token) -> Result<(), SecretError> {
            Ok(())
        }
        fn delete(&self, _: &str) -> Result<(), SecretError> {
            Ok(())
        }
    }

    #[test]
    fn a_refused_keychain_read_is_a_state_and_the_next_read_recovers() {
        let refused = read_token(&Fixed(Err(|| SecretError::AccessNeeded)), "a");
        let failure = refused.err().unwrap();
        assert!(failure.needs_approval);
        assert_eq!(failure.message, "keychain access needs approval");
        let missing = read_token(&Fixed(Ok(None)), "a").err().unwrap();
        assert!(
            !missing.needs_approval,
            "a missing token is not an approval"
        );
        let other = read_token(&Fixed(Err(|| SecretError::Keychain("x".into()))), "a");
        assert!(!other.err().unwrap().needs_approval);
        // Nothing is cached: once the access is granted the very next read succeeds.
        assert!(read_token(&Fixed(Ok(Some("t"))), "a").is_ok());
    }

    /// The board learns that no other machine can take the desktop tests (while the look is
    /// fresh) and where a run went for them.
    #[test]
    fn the_dispatchers_desktop_note_reaches_the_issue() {
        use gitoodo_core::desktop_move::Elsewhere;
        use gitoodo_core::desktop_wait::{DesktopWait, DesktopWaitReason};
        use gitoodo_core::orchestration::read_model::{IssueModel, Readiness};
        let wait = DesktopWait {
            target: "studio".into(),
            reason: DesktopWaitReason::Person,
            position: None,
            holder: None,
            since: 0,
            updated: 100,
            no_other: false,
        };
        let issue = IssueModel {
            number: 1,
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
            desktop_wait: Some(wait),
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
            outside_focus: false,
        };
        let mut waiting = issue.clone();
        apply_elsewhere(&mut waiting, Some(Elsewhere::NoOther { at: 90 }), 100);
        assert!(waiting.desktop_wait.as_ref().unwrap().no_other);
        let mut stale = issue.clone();
        apply_elsewhere(&mut stale, Some(Elsewhere::NoOther { at: 0 }), 1000);
        assert!(!stale.desktop_wait.as_ref().unwrap().no_other);
        let moved = Elsewhere::Moved {
            from: "studio".into(),
            to: "laptop".into(),
            at: 5,
        };
        let held = |host: &str| gitoodo_core::orchestration::read_model::LeaseHolder {
            worker: "w".into(),
            host: host.into(),
            expires_at: time::OffsetDateTime::UNIX_EPOCH,
            active: true,
            origin: None,
            ours: true,
            id: String::new(),
        };
        let mut running = IssueModel {
            desktop_wait: None,
            overlap_wait: None,
            resource_wait: None,
            lease: Some(held("laptop")),
            ..issue.clone()
        };
        apply_elsewhere(&mut running, Some(moved.clone()), 100);
        assert_eq!(running.desktop_moved.as_deref(), Some("laptop"));
        // A later run elsewhere (or none) is no longer the moved one.
        let mut later = IssueModel {
            desktop_wait: None,
            overlap_wait: None,
            resource_wait: None,
            lease: Some(held("studio")),
            ..issue.clone()
        };
        apply_elsewhere(&mut later, Some(moved.clone()), 100);
        assert!(later.desktop_moved.is_none());
        // While a wait is shown, the wait says it.
        let mut still = issue;
        apply_elsewhere(&mut still, Some(moved), 100);
        assert!(still.desktop_moved.is_none());
    }

    /// The queue learns which issues wait for triage and in which order; a busy issue does not.
    #[test]
    fn issues_waiting_for_triage_get_their_place() {
        use gitoodo_core::orchestration::read_model::{IssueModel, Readiness, RepoModel};
        let issue = |number: u64, readiness: Readiness| IssueModel {
            number,
            title: "t".into(),
            html_url: String::new(),
            labels: vec![],
            readiness,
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
            outside_focus: false,
        };
        let mut model = ReadModel::default();
        let mut repo: RepoModel = serde_json::from_value(serde_json::json!({
            "account_id": "a", "full_name": "o/r", "state": "active", "issues": []
        }))
        .unwrap();
        repo.issues = vec![
            issue(1, Readiness::Ready),
            issue(2, Readiness::NeedsClarification),
            issue(3, Readiness::InProgress),
        ];
        model.repos.push(repo);
        let places = [
            (("a/o/r".to_owned(), 2), 0),
            (("a/o/r".to_owned(), 3), 1),
            (("a/o/r".to_owned(), 1), 2),
        ]
        .into_iter()
        .collect();
        apply_triage(&mut model, &places);
        let got: Vec<Option<u32>> = model.repos[0]
            .issues
            .iter()
            .map(|i| i.triage_waiting)
            .collect();
        assert_eq!(got, vec![Some(2), Some(0), None]);
    }

    /// "Asked of me" shows only what the resolver could not solve (#1493): a working copy our own
    /// run held and a solved stall whose outcome is on its way are nobody's; a resolver that gave
    /// up is the person's; an issue that moves again carries what the resolver did.
    #[test]
    fn only_what_the_resolver_could_not_solve_is_stuck() {
        use gitoodo_core::orchestration::read_model::{IssueModel, Readiness, RepoModel};
        use gitoodo_core::resolver::{Entry, State};
        use gitoodo_core::stall::{Stall, StallCause};
        let state = tempfile::tempdir().unwrap();
        let config = tempfile::tempdir().unwrap();
        let now = crate::dispatcher::now_secs();
        let key = |n: u64| format!("a/o/r#{n}");
        // 1: a claim refused by the resolver run's own lease.
        gitoodo_core::stall::record(
            state.path(),
            &key(1),
            Stall::new(StallCause::LeaseRefused, None, now - 30),
        )
        .unwrap();
        // 2: the resolver gave up and asked.
        let conflict = Stall::new(StallCause::Conflict, None, now - 600);
        gitoodo_core::stall::record(state.path(), &key(2), conflict.clone()).unwrap();
        // 3: the resolver solved it; the issue is ready again.
        gitoodo_core::resolver::update(state.path(), now, |s| {
            let mut asked = Entry::queued(&conflict, None, now - 60);
            asked.state = State::Asked;
            s.insert(key(2), asked);
            let mut solved = Entry::queued(&conflict, None, now - 60);
            solved.state = State::Resolved;
            solved.reason = Some("Merged dev.".to_owned());
            s.insert(key(3), solved);
        })
        .unwrap();
        let issue = |number: u64, readiness: Readiness| IssueModel {
            number,
            title: "t".into(),
            html_url: String::new(),
            labels: vec![],
            readiness,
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
            outside_focus: false,
        };
        let mut model = ReadModel::default();
        let mut repo: RepoModel = serde_json::from_value(serde_json::json!({
            "account_id": "a", "full_name": "o/r", "state": "active", "issues": []
        }))
        .unwrap();
        repo.issues = vec![
            issue(1, Readiness::Stalled),
            issue(2, Readiness::Stalled),
            issue(3, Readiness::Ready),
        ];
        model.repos.push(repo);
        overlay_stalls(&mut model, state.path(), config.path());
        let [own, gave_up, moved] = &model.repos[0].issues[..] else {
            panic!("three issues");
        };
        assert!(own.passing && own.resolver.is_none(), "own lease: nobody's");
        assert!(
            !gave_up.passing && gave_up.resolver.is_none(),
            "gave up: the person's"
        );
        assert!(gave_up.resolved_by.is_none());
        let done = moved.resolved_by.as_ref().expect("what the resolver did");
        assert_eq!(done.cause, StallCause::Conflict);
        assert_eq!(done.reason.as_deref(), Some("Merged dev."));
        // Stuck again later for something else: the old outcome no longer shows.
        model.repos[0].issues[2].readiness = Readiness::Stalled;
        overlay_stalls(&mut model, state.path(), config.path());
        assert!(model.repos[0].issues[2].resolved_by.is_none());
    }

    /// A parked resolver run whose question is posted (#1535): the issue waits for the person's
    /// answer under "Asked of me", it is never stuck and carries no stall, also before the next
    /// poll reads that `stalled` went, and also while `stalled` stayed beside `needs-human`.
    #[test]
    fn a_parked_resolver_question_waits_for_the_person_and_is_not_stuck() {
        use gitoodo_core::orchestration::dependencies::Resolution;
        use gitoodo_core::resolver::{Entry, State};
        use gitoodo_core::stall::{Stall, StallCause};
        let state = tempfile::tempdir().unwrap();
        let config = tempfile::tempdir().unwrap();
        let now = crate::dispatcher::now_secs();
        let stall = Stall::new(StallCause::NoResult, Some(3), now - 240);
        gitoodo_core::stall::record(state.path(), "a/o/r#1", stall.clone()).unwrap();
        gitoodo_core::stall::record(state.path(), "a/o/r#2", stall.clone()).unwrap();
        gitoodo_core::resolver::update(state.path(), now, |s| {
            for n in [1, 2] {
                let mut parked = Entry::queued(&stall, None, now - 120);
                parked.state = State::Asked;
                s.insert(format!("a/o/r#{n}"), parked);
            }
        })
        .unwrap();
        // 1: the forge still lists `stalled` beside the new `needs-human`.
        let labels: std::collections::BTreeSet<String> =
            ["stalled", "needs-human"].map(str::to_owned).into();
        let both = read_model::readiness(&labels, Resolution::Clear, true);
        assert_eq!(both, Readiness::NeedsHuman);
        let mut model = ReadModel::default();
        let mut repo: RepoModel = serde_json::from_value(serde_json::json!({
            "account_id": "a", "full_name": "o/r", "state": "active", "issues": [
                {"number": 1, "title": "t", "html_url": "", "labels": ["stalled", "needs-human"],
                 "readiness": "needs-human", "dependencies": [], "cycle": false, "score": 0, "boosted": false},
                {"number": 2, "title": "t", "html_url": "", "labels": ["stalled"],
                 "readiness": "stalled", "dependencies": [], "cycle": false, "score": 0, "boosted": false}
            ]
        }))
        .unwrap();
        repo.issues[0].readiness = both;
        model.repos.push(repo);
        // 2: the question was flagged just now; the last poll still read `stalled`.
        mark_asked(&mut model, "a", "o/r", 2);
        overlay_stalls(&mut model, state.path(), config.path());
        for issue in &model.repos[0].issues {
            assert_eq!(issue.readiness, Readiness::NeedsHuman, "#{}", issue.number);
            assert!(
                issue.stall.is_none(),
                "#{}: no stall, no Solve",
                issue.number
            );
            assert!(
                issue.resolver.is_none() && !issue.passing,
                "#{}",
                issue.number
            );
        }
        // Another repository's issue of the same number stays as it was.
        let mut other = model.clone();
        other.repos[0].full_name = "o/x".into();
        other.repos[0].issues[1].readiness = Readiness::Stalled;
        mark_asked(&mut other, "a", "o/r", 2);
        assert_eq!(other.repos[0].issues[1].readiness, Readiness::Stalled);
    }

    #[test]
    fn only_one_writer_owns_a_configuration_until_it_exits() {
        let dir = tempfile::tempdir().unwrap();
        let first = writer_lock(dir.path()).unwrap();
        assert!(writer_lock(dir.path()).is_err());
        drop(first);
        assert!(writer_lock(dir.path()).is_ok());
    }

    fn shared_with(snapshots: &[RepoSnapshot]) -> (tempfile::TempDir, Shared, watch::Sender<u64>) {
        let dir = tempfile::tempdir().unwrap();
        let db_path = dir.path().join("d.sqlite");
        let mut db = StateDb::open(&db_path).unwrap();
        db.replace_account("a", snapshots).unwrap();
        let (tx, rx) = watch::channel(1);
        let shared = Shared {
            question_ready: Arc::default(),
            writer: Arc::default(),
            config_dir: dir.path().to_owned(),
            state_dir: dir.path().to_owned(),
            inner: Arc::new(Mutex::new(Inner {
                outbox: question_outbox::Outbox::open(dir.path()).unwrap(),
                db,
                db_path,
                polled_at: None,
                errors: vec!["b: no token".into()],
                not_read: 1,
                approvals_needed: Vec::new(),
                secret_backend: String::new(),
                model: ReadModel {
                    release_only: Vec::new(),
                    polled_at: None,
                    repos: vec![RepoModel {
                        account_id: "a".into(),
                        full_name: "o/r".into(),
                        state: RepoState::Observed,
                        issues: vec![],
                        release: Default::default(),
                        findings: Vec::new(),
                        poll_error: None,
                        poll_problem: None,
                        polled_at: None,
                    }],
                },
                kept: None,
                pass: rpc::PassProgress::default(),
                clock: PollTimes::default(),
                left_out: BTreeMap::new(),
            })),
            polls: rx,
            wake: Arc::new(Notify::new()),
        };
        (dir, shared, tx)
    }

    async fn expect_one_question_label(server: &wiremock::MockServer) {
        use serde_json::json;
        use wiremock::{
            Mock, ResponseTemplate,
            matchers::{method, path},
        };

        for (endpoint, body) in [
            (
                "/api/v1/repos/o/r/issues",
                json!([{"number":7,"title":"question","state":"open","updated_at":"2026-01-01T00:00:00Z","html_url":""}]),
            ),
            ("/api/v1/repos/o/r/issues/7/comments", json!([])),
            (
                "/api/v1/repos/o/r/labels",
                json!([{"id":1,"name":"needs-human"}]),
            ),
            ("/api/v1/orgs/o/labels", json!([])),
        ] {
            Mock::given(method("GET"))
                .and(path(endpoint))
                .respond_with(ResponseTemplate::new(200).set_body_json(body))
                .mount(server)
                .await;
        }
        Mock::given(method("POST"))
            .and(path("/api/v1/repos/o/r/issues/7/labels"))
            .respond_with(ResponseTemplate::new(200))
            .expect(1)
            .mount(server)
            .await;
    }

    fn question_config(dir: &Path) -> gitoodo_core::orchestration::config::Config {
        use gitoodo_core::orchestration::config::Config;
        let config: Config = serde_json::from_value(serde_json::json!({"repos":[
            {"account_id":"a","full_name":"o/r","state":"active"}
        ]}))
        .unwrap();
        config.save(dir).unwrap();
        let mut settings = Settings::default();
        settings.accounts.push(flaky_account("a", "me"));
        gitoodo_core::store::settings::save_settings(dir, &settings).unwrap();
        config
    }

    fn add_question_issue(shared: &Shared) {
        lock(&shared.inner).model.repos[0].issues.push(
            serde_json::from_value(serde_json::json!({
                "number":7, "title":"question", "html_url":"", "labels":[], "readiness":"ready",
                "dependencies":[], "cycle":false, "score":0, "boosted":false
            }))
            .unwrap(),
        );
    }

    #[cfg(unix)]
    #[test]
    fn outbox_and_state_file_open_again_after_the_folder_was_emptied() {
        let (dir, shared, _tx) = shared_with(&[]);
        question_config(dir.path()).save(dir.path()).unwrap();
        assert_eq!(
            question_outbox::accept(&shared, "a", "o/r", 1),
            Reply::Flagged
        );
        for name in ["question-outbox.sqlite", "d.sqlite"] {
            let _ = std::fs::remove_file(dir.path().join(name));
        }
        // A replacement file of another kind, as a restore or a tool might leave it.
        std::fs::write(
            dir.path().join("question-outbox.sqlite"),
            b"garbage not sqlite",
        )
        .unwrap();
        std::fs::remove_file(dir.path().join("question-outbox.sqlite")).unwrap();
        assert_eq!(
            question_outbox::accept(&shared, "a", "o/r", 2),
            Reply::Flagged
        );
        let mut inner = lock(&shared.inner);
        let pending = inner.outbox.pending().unwrap();
        assert_eq!(
            pending.len(),
            1,
            "only the label queued after the loss is in the new file"
        );
        assert!(inner.db.is_lost());
        reopen_state_if_lost(&mut inner).unwrap();
        assert!(!inner.db.is_lost());
        assert!(inner.db.snapshots().unwrap().is_empty());
    }

    #[test]
    fn full_question_outbox_still_accepts_duplicates_and_other_repositories() {
        let (dir, shared, _tx) = shared_with(&[]);
        let mut config = question_config(dir.path());
        let mut other = config.repos[0].clone();
        other.full_name = "o/s".into();
        config.repos.push(other);
        config.save(dir.path()).unwrap();
        for number in 1..=u64::from(question_outbox::MAX_PENDING_PER_REPO) {
            assert_eq!(
                question_outbox::accept(&shared, "a", "o/r", number),
                Reply::Flagged
            );
        }
        let full = question_outbox::accept(&shared, "a", "o/r", u64::MAX);
        assert!(matches!(&full, Reply::Rejected { code, .. } if code == "outbox_full"));
        assert!(rpc::transient(&Ok(full)));
        assert_eq!(
            question_outbox::accept(&shared, "a", "o/s", 1),
            Reply::Flagged
        );
        assert_eq!(
            question_outbox::accept(&shared, "a", "o/r", 1),
            Reply::Flagged
        );
    }

    #[tokio::test]
    async fn rejection_preserves_question_accepted_during_delivery() {
        let (dir, shared, _tx) = shared_with(&[]);
        question_config(dir.path());
        add_question_issue(&shared);
        let accept = || question_outbox::accept(&shared, "a", "o/r", 7);
        assert_eq!(accept(), Reply::Flagged);
        question_outbox::drain(&shared, |_| async {
            assert_eq!(accept(), Reply::Flagged);
            Reply::Rejected {
                code: "status_changed".into(),
                message: String::new(),
            }
        })
        .await
        .unwrap();
        for delivered in [false, true] {
            if delivered {
                let calls = std::cell::Cell::new(0);
                question_outbox::drain(&shared, |_| async {
                    calls.set(calls.get() + 1);
                    Reply::Flagged
                })
                .await
                .unwrap();
                assert_eq!(calls.get(), 1);
            }
            let Reply::ReadModel(model) =
                answer(Request::ReadModel { immediate: true }, &shared).await
            else {
                panic!("expected model")
            };
            assert_eq!(model.repos[0].issues[0].readiness, Readiness::NeedsHuman);
        }
    }

    #[tokio::test]
    async fn question_delivery_retries_until_final_rejection() {
        let (dir, shared, _tx) = shared_with(&[]);
        question_config(dir.path());
        add_question_issue(&shared);
        assert_eq!(
            question_outbox::accept(&shared, "a", "o/r", 7),
            Reply::Flagged
        );
        // configuration_error while the repository is still writable: a forge or keychain fault.
        for code in ["forge_unavailable", "configuration_error", "status_changed"] {
            let calls = std::cell::Cell::new(0);
            question_outbox::drain(&shared, |_| {
                calls.set(calls.get() + 1);
                std::future::ready(Reply::Rejected {
                    code: code.into(),
                    message: code.into(),
                })
            })
            .await
            .unwrap();
            assert_eq!(calls.get(), 1);
            let Reply::ReadModel(model) =
                answer(Request::ReadModel { immediate: true }, &shared).await
            else {
                panic!("expected model")
            };
            assert_eq!(
                model.repos[0].issues[0].readiness,
                if code == "status_changed" {
                    Readiness::Ready
                } else {
                    Readiness::NeedsHuman
                }
            );
        }
        lock(&shared.inner).outbox = question_outbox::Outbox::open(dir.path()).unwrap();
        question_outbox::drain(&shared, |_| async { panic!("retried a final rejection") })
            .await
            .unwrap();

        // Once the repository is no longer writable, configuration_error is final.
        assert_eq!(
            question_outbox::accept(&shared, "a", "o/r", 7),
            Reply::Flagged
        );
        gitoodo_core::orchestration::config::Config::default()
            .save(dir.path())
            .unwrap();
        question_outbox::drain(&shared, |_| async {
            Reply::Rejected {
                code: "configuration_error".into(),
                message: "repository o/r is not configured".into(),
            }
        })
        .await
        .unwrap();
        question_outbox::drain(&shared, |_| async { panic!("retried a final rejection") })
            .await
            .unwrap();
    }

    #[tokio::test]
    async fn question_delivery_gives_up_after_the_deferral_limit() {
        let (dir, shared, _tx) = shared_with(&[]);
        question_config(dir.path());
        add_question_issue(&shared);
        assert_eq!(
            question_outbox::accept(&shared, "a", "o/r", 7),
            Reply::Flagged
        );
        // The repository is still writable in the configuration, but the forge no longer lists it.
        let inaccessible = || async {
            Reply::Rejected {
                code: "configuration_error".into(),
                message: "repository o/r is not configured".into(),
            }
        };
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_secs()
            .cast_signed();
        question_outbox::drain_at(&shared, now, |_| inaccessible())
            .await
            .unwrap();
        let later = now + question_outbox::MAX_DEFERRAL_SECS + 60;
        question_outbox::drain_at(&shared, later, |_| inaccessible())
            .await
            .unwrap();
        question_outbox::drain_at(&shared, later, |_| async {
            panic!("retried past the deferral limit")
        })
        .await
        .unwrap();
        let Reply::ReadModel(model) = answer(Request::ReadModel { immediate: true }, &shared).await
        else {
            panic!("expected model")
        };
        assert_eq!(model.repos[0].issues[0].readiness, Readiness::Ready);
    }

    #[tokio::test]
    async fn questions_survive_a_blocked_writer_and_restart() {
        use gitoodo_core::forge::{ForgeAdapter, gitea::GiteaAdapter, host_gate::MAX_PER_HOST};
        use gitoodo_core::orchestration::Target;
        use wiremock::MockServer;

        let server = MockServer::start().await;
        let adapter = Arc::new(GiteaAdapter::new(&server.uri(), "test").unwrap());
        let (dir, shared, _tx) = shared_with(&[]);
        let config = question_config(dir.path());
        let target = Target {
            repo: repo("o/r"),
            config: config.repos[0].clone(),
            adapter: adapter.clone(),
            asked: None,
            writers: Vec::new(),
        };
        add_question_issue(&shared);

        {
            // Poll each HTTP read up to its first network wait, keeping every host permit.
            let reads =
                futures_util::future::join_all((0..MAX_PER_HOST).map(|_| adapter.list_repos()));
            tokio::pin!(reads);
            assert!(futures_util::poll!(&mut reads).is_pending());
            // next holds all while it tries to read managed issues through the full host gate.
            let claim = shared
                .writer
                .next(std::slice::from_ref(&target), &config, "w", "h");
            tokio::pin!(claim);
            assert!(futures_util::poll!(&mut claim).is_pending());
            let synchronous = shared.writer.flag(&target, &config, 7, "needs-human");
            tokio::pin!(synchronous);
            assert!(futures_util::poll!(&mut synchronous).is_pending());

            let start = std::time::Instant::now();
            for _ in 0..3 {
                let request = Request::Flag {
                    account_id: "a".into(),
                    repo: "o/r".into(),
                    issue: 7,
                    flag: rpc::Flag::NeedsHuman,
                };
                let reply = tokio::time::timeout(Duration::from_secs(1), answer(request, &shared))
                    .await
                    .unwrap();
                assert_eq!(reply, Reply::Flagged);
            }
            assert!(start.elapsed() < Duration::from_secs(1));
            let Reply::ReadModel(model) =
                answer(Request::ReadModel { immediate: true }, &shared).await
            else {
                panic!("expected model")
            };
            assert_eq!(model.repos[0].issues[0].readiness, Readiness::NeedsHuman);
        }
        drop(shared);

        let (_fresh, restarted, _tx) = shared_with(&[]);
        lock(&restarted.inner).outbox = question_outbox::Outbox::open(dir.path()).unwrap();
        expect_one_question_label(&server).await;
        let writer = &restarted.writer;
        let target = &target;
        let config = &config;
        for _ in 0..2 {
            question_outbox::drain(&restarted, |request| async move {
                let Request::Flag { issue, flag, .. } = request else {
                    panic!("expected flag")
                };
                writer
                    .flag(target, config, issue, flag.label())
                    .await
                    .unwrap();
                Reply::Flagged
            })
            .await
            .unwrap();
        }
        server.verify().await;
    }

    /// Fails with "needs approval" until `granted` is set, then hands out a token.
    struct Grantable(std::sync::atomic::AtomicBool);

    impl SecretStore for Grantable {
        fn get(&self, _: &str) -> Result<Option<Token>, SecretError> {
            if self.0.load(std::sync::atomic::Ordering::SeqCst) {
                Ok(Some(Token::new("t")))
            } else {
                Err(SecretError::AccessNeeded)
            }
        }
        fn set(&self, _: &str, _: &Token) -> Result<(), SecretError> {
            Ok(())
        }
        fn delete(&self, _: &str) -> Result<(), SecretError> {
            Ok(())
        }
    }

    fn records(dir: &Path) -> Vec<activity::Event> {
        activity::read_recent(&activity::path_in(dir, Component::Classifier), 100)
            .into_iter()
            .map(|r| r.event)
            .collect()
    }

    /// #337: keychain approval needed, the user grants access, the running classifier reads the
    /// account again on its next poll and its status no longer asks for approval.
    #[tokio::test]
    async fn an_account_that_needed_approval_is_read_again_once_granted() {
        let (dir, shared, _tx) = shared_with(&[]);
        let mut settings = Settings::default();
        settings.accounts.push(AccountConfig {
            id: "acc".into(),
            kind: gitoodo_core::model::ForgeKind::Gitea,
            label: "nas".into(),
            // Nothing listens there: the read after the grant fails fast with a network error.
            base_url: "http://127.0.0.1:9".into(),
            login: "me".into(),
        });
        // A dashboard view makes the account worth reading without an orchestrated repo.
        settings
            .views
            .push(gitoodo_core::store::views::ViewConfig::agent_dashboard(
                "d",
                "Dashboard",
            ));
        let store = Grantable(std::sync::atomic::AtomicBool::new(false));
        poll_with(&settings, &shared, &store, String::new()).await;
        let Reply::Status(waiting) = answer(Request::Status, &shared).await else {
            panic!("status reply expected");
        };
        assert_eq!(waiting.approvals_needed, ["acc"]);
        // #755: the first poll without a grant waits for it; no error yet.
        assert!(waiting.errors.is_empty(), "{:?}", waiting.errors);
        assert_eq!(waiting.picture.summary.not_read, 0);
        assert!(
            !records(dir.path())
                .iter()
                .any(|e| matches!(e, activity::Event::Error { .. })),
            "no error while the grant may still come"
        );
        // Still no grant one poll later: now it is an error.
        poll_with(&settings, &shared, &store, String::new()).await;
        let Reply::Status(waiting) = answer(Request::Status, &shared).await else {
            panic!("status reply expected");
        };
        assert_eq!(waiting.approvals_needed, ["acc"]);
        assert_eq!(waiting.picture.summary.not_read, 1);
        assert!(matches!(
            records(dir.path()).as_slice(),
            [
                activity::Event::Poll { .. },
                activity::Event::Error {
                    cause: activity::Cause::KeychainApproval,
                    ..
                },
                activity::Event::Poll { .. }
            ]
        ));

        store.0.store(true, std::sync::atomic::Ordering::SeqCst);
        poll_with(&settings, &shared, &store, String::new()).await;
        let Reply::Status(granted) = answer(Request::Status, &shared).await else {
            panic!("status reply expected");
        };
        assert!(
            granted.approvals_needed.is_empty(),
            "the grant is picked up without a restart"
        );
        assert!(
            granted.errors.iter().all(|e| !e.contains("approval")),
            "{:?}",
            granted.errors
        );
        // Nothing listens at the server: the account counts as not read, so the summary differs
        // from an empty but reachable forge (#1381).
        assert_eq!(granted.errors.len(), 1, "{:?}", granted.errors);
        assert_eq!(granted.picture.summary.not_read, 1);
        assert!(
            granted
                .picture
                .summary
                .line()
                .ends_with(", 0 repos, 1 account not read"),
            "{}",
            granted.picture.summary.line()
        );
    }

    /// Forge where `o/broken` cannot be read and `o/active` fails like the adapter default of
    /// #337 (501); `o/fine` reads normally. As the separate worker account (`worker`) it cannot
    /// see `o/new`, a repository created after the worker account was set up.
    #[derive(Default)]
    struct Flaky {
        worker: bool,
        /// Repos whose issue reads wait this long (#1422).
        slow: Vec<(&'static str, Duration)>,
        /// Issue reads going on now and the most at once.
        reads: std::sync::atomic::AtomicUsize,
        total_reads: std::sync::atomic::AtomicUsize,
        most: std::sync::atomic::AtomicUsize,
        /// Repository reads the poll counted as through (#1421).
        counted: std::sync::atomic::AtomicUsize,
    }

    impl Flaky {
        async fn read(&self, repo: &Repo) {
            use std::sync::atomic::Ordering;
            self.total_reads.fetch_add(1, Ordering::SeqCst);
            let now = self.reads.fetch_add(1, Ordering::SeqCst) + 1;
            self.most.fetch_max(now, Ordering::SeqCst);
            let wait = self
                .slow
                .iter()
                .find(|(name, _)| *name == repo.full_name)
                .map_or(Duration::from_millis(20), |(_, wait)| *wait);
            tokio::time::sleep(wait).await;
            self.reads.fetch_sub(1, Ordering::SeqCst);
        }
    }

    #[async_trait::async_trait]
    impl gitoodo_core::forge::ForgeAdapter for Flaky {
        async fn managed_issues(
            &self,
            repo: &Repo,
        ) -> Result<Vec<gitoodo_core::forge::maintenance::ManagedIssue>, ForgeError> {
            self.read(repo).await;
            if repo.full_name == "o/active" {
                return Err(ForgeError::Rejected {
                    status: 501,
                    message: "not supported by this adapter".into(),
                });
            }
            if repo.full_name == "o/broken" {
                return Err(ForgeError::Decode("garbled reply".into()));
            }
            if self.worker && repo.full_name == "o/new" {
                return Err(ForgeError::NotFound);
            }
            Ok(Vec::new())
        }
        async fn current_user(&self) -> Result<gitoodo_core::model::User, ForgeError> {
            Ok(gitoodo_core::model::User {
                login: "me".into(),
                display_name: None,
                avatar_url: None,
            })
        }
        async fn missing_scopes(&self) -> Result<Vec<String>, ForgeError> {
            Ok(Vec::new())
        }
        async fn list_repos(&self) -> Result<Vec<Repo>, ForgeError> {
            Ok(vec![
                repo("o/fine"),
                repo("o/broken"),
                repo("o/active"),
                repo("o/new"),
                repo("o/slow"),
            ])
        }
        async fn list_issues(
            &self,
            repo: &Repo,
            _: &gitoodo_core::model::IssueQuery,
        ) -> Result<Vec<gitoodo_core::model::Issue>, ForgeError> {
            self.read(repo).await;
            if repo.full_name == "o/broken" {
                return Err(ForgeError::Decode("garbled reply".into()));
            }
            Ok(Vec::new())
        }
        async fn get_issue(
            &self,
            _: &Repo,
            _: u64,
            _: gitoodo_core::model::IssueKind,
        ) -> Result<gitoodo_core::model::Issue, ForgeError> {
            Err(ForgeError::Decode("unused".into()))
        }
        async fn list_comments(
            &self,
            _: &Repo,
            _: u64,
            _: gitoodo_core::model::IssueKind,
        ) -> Result<Vec<gitoodo_core::model::Comment>, ForgeError> {
            Ok(Vec::new())
        }
        async fn post_comment(
            &self,
            _: &Repo,
            _: u64,
            _: gitoodo_core::model::IssueKind,
            _: &str,
        ) -> Result<gitoodo_core::model::Comment, ForgeError> {
            Err(ForgeError::Decode("unused".into()))
        }
        async fn close_issue(
            &self,
            _: &Repo,
            _: u64,
            _: gitoodo_core::model::IssueKind,
        ) -> Result<(), ForgeError> {
            Err(ForgeError::Decode("unused".into()))
        }
        async fn label_counts(
            &self,
            _: &Repo,
            _: &[String],
        ) -> Result<Vec<gitoodo_core::model::LabelCount>, ForgeError> {
            Ok(Vec::new())
        }
    }

    fn repo(name: &str) -> Repo {
        Repo {
            full_name: name.into(),
            owner: "o".into(),
            size_kb: None,
            forge_id: 1,
            html_url: format!("http://x/{name}"),
        }
    }

    fn flaky_account(id: &str, login: &str) -> AccountConfig {
        AccountConfig {
            id: id.into(),
            kind: gitoodo_core::model::ForgeKind::Gitea,
            label: "nas".into(),
            base_url: "http://127.0.0.1:9".into(),
            login: login.into(),
        }
    }

    /// Polls `selected` against [`Flaky`]; `worker` writes through a separate worker account.
    async fn flaky_poll(selected: &[(&str, RepoState)], worker: bool) -> AccountPoll {
        flaky_poll_with(selected, worker, Flaky::default()).await.0
    }

    /// [`flaky_poll`] reading through `read`; also what was published, in order.
    async fn flaky_poll_with(
        selected: &[(&str, RepoState)],
        worker: bool,
        read: Flaky,
    ) -> (AccountPoll, Vec<RepoModel>, Arc<Flaky>) {
        let read = Arc::new(read);
        let adapter: Arc<dyn gitoodo_core::forge::ForgeAdapter> = read.clone();
        let write_adapter: Arc<dyn gitoodo_core::forge::ForgeAdapter> = Arc::new(Flaky {
            worker,
            ..Flaky::default()
        });
        let account = flaky_account("acc", "me");
        let acting = if worker {
            flaky_account("bot", "the-worker")
        } else {
            account.clone()
        };
        let rules: Vec<serde_json::Value> = selected
            .iter()
            .filter(|(_, state)| *state == RepoState::Active)
            .map(|(name, _)| serde_json::json!({"account_id": "acc", "full_name": name, "state": "active"}))
            .collect();
        let orchestration: gitoodo_core::orchestration::config::Config =
            serde_json::from_value(serde_json::json!({ "repos": rules })).unwrap();
        let writer = gitoodo_core::orchestration::Writer::default();
        let scope = RepoScope {
            adapter: &adapter,
            write_adapter: &write_adapter,
            account: &account,
            acting: &acting,
            asked: "me",
            writers: &[],
            writer: &writer,
            orchestration: &orchestration,
            ai: &gitoodo_core::store::settings::AiConfig::default(),
            parallel: PARALLEL_REPOS,
        };
        let selected: Vec<(Repo, RepoState)> = selected
            .iter()
            .map(|(name, state)| (repo(name), *state))
            .collect();
        let all: Vec<Repo> = selected.iter().map(|(r, _)| r.clone()).collect();
        let mut notes = Vec::new();
        let published = Mutex::new(Vec::new());
        let publish = |fresh: Vec<RepoModel>| published.lock().unwrap().extend(fresh);
        let hints = PollHints::default();
        let poll = poll_repos(
            &scope,
            &selected,
            &all,
            &mut notes,
            Progress {
                hints: &hints,
                release_due: &BTreeSet::new(),
                publish: &publish,
                noted: &|step| {
                    assert_eq!(step, PassStep::Read, "poll_repos only counts reads");
                    read.counted
                        .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                },
            },
        )
        .await;
        (poll, published.into_inner().unwrap(), read)
    }

    #[test]
    fn cross_repository_dependencies_still_require_a_joint_model() {
        let mut done = RepoDone {
            index: 0,
            snapshot: None,
            model: Some(model_with(&[1], &[]).remove(0)),
            failed: None,
            notices: Vec::new(),
            phases: Phases::default(),
            rate_limited: false,
            requests: Default::default(),
        };
        assert!(!needs_joint_model(std::slice::from_ref(&done)));
        done.model.as_mut().unwrap().issues[0].dependencies = vec!["o/r#2".into()];
        assert!(!needs_joint_model(std::slice::from_ref(&done)));
        done.model.as_mut().unwrap().issues[0]
            .dependencies
            .push("o/other#3".into());
        assert!(needs_joint_model(&[done]));
    }

    #[tokio::test]
    async fn independent_repos_do_not_repeat_model_reads() {
        let (_, _, single) =
            flaky_poll_with(&[("o/fine", RepoState::Observed)], false, Flaky::default()).await;
        let (poll, published, pair) = flaky_poll_with(
            &[
                ("o/fine", RepoState::Observed),
                ("o/new", RepoState::Observed),
            ],
            false,
            Flaky::default(),
        )
        .await;
        assert_eq!(poll.models.len(), 2);
        assert_eq!(published.len(), 2);
        assert!(poll.failed.is_empty());
        let one = single.total_reads.load(std::sync::atomic::Ordering::SeqCst);
        assert!(one > 0);
        assert_eq!(
            pair.total_reads.load(std::sync::atomic::Ordering::SeqCst),
            2 * one
        );
    }

    /// A repository without autopilot is read for the release view only: read-only, as
    /// `Observed`, stamped with its read time; one that fails is reported, not dropped silently.
    #[tokio::test]
    async fn repos_without_autopilot_are_read_for_the_release_view() {
        let adapter: Arc<dyn gitoodo_core::forge::ForgeAdapter> = Arc::new(Flaky::default());
        let account = flaky_account("acc", "me");
        let orchestration = gitoodo_core::orchestration::config::Config::default();
        let writer = gitoodo_core::orchestration::Writer::default();
        let scope = RepoScope {
            adapter: &adapter,
            write_adapter: &adapter,
            account: &account,
            acting: &account,
            asked: "me",
            writers: &[],
            writer: &writer,
            orchestration: &orchestration,
            ai: &gitoodo_core::store::settings::AiConfig::default(),
            parallel: PARALLEL_REPOS,
        };
        let repos = [repo("o/fine"), repo("o/broken")];
        let before = OffsetDateTime::now_utc();
        let reads = release_only::read(&scope, &repos, &repos).await;
        assert_eq!(reads.models.len(), 1, "{:?}", reads.failed);
        let fine = &reads.models[0];
        assert_eq!(fine.full_name, "o/fine");
        assert_eq!(fine.state, RepoState::Observed);
        assert!(fine.polled_at.is_some_and(|at| at >= before));
        assert_eq!(reads.failed.len(), 1);
        assert_eq!(reads.failed[0].0, "acc/o/broken");
    }

    /// #1422: Autopilot on first, then repos with ready issues or waiting triage, then the
    /// rest; otherwise as the forge lists them.
    #[test]
    fn repos_are_polled_autopilot_first_then_busy_ones() {
        let repos: Vec<(Repo, RepoState)> = [
            ("o/seen", RepoState::Observed),
            ("o/paused-busy", RepoState::Paused),
            ("o/active", RepoState::Active),
            ("o/observed-busy", RepoState::Observed),
            ("o/active-busy", RepoState::Active),
        ]
        .iter()
        .map(|(name, state)| (repo(name), *state))
        .collect();
        let hints = PollHints {
            resolver: std::iter::once("acc/o/seen".to_owned()).collect(),
            busy: [
                "acc/o/paused-busy",
                "acc/o/observed-busy",
                "acc/o/active-busy",
            ]
            .iter()
            .map(|k| (*k).to_owned())
            .collect(),
        };
        let names: Vec<&str> = poll_order("acc", &repos, &hints)
            .into_iter()
            .map(|i| repos[i].0.full_name.as_str())
            .collect();
        assert_eq!(
            names,
            [
                "o/seen",
                "o/active-busy",
                "o/active",
                "o/paused-busy",
                "o/observed-busy"
            ]
        );
        // The hints: a ready issue in the last model, or issues waiting for triage.
        let mut model = ReadModel::default();
        let mut ready = empty_model("acc", &repo("o/a"), RepoState::Active);
        ready
            .issues
            .push(gitoodo_core::orchestration::read_model::IssueModel {
                number: 1,
                title: "t".into(),
                html_url: String::new(),
                labels: vec![],
                readiness: Readiness::Ready,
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
                outside_focus: false,
            });
        model.repos.push(ready);
        model
            .repos
            .push(empty_model("acc", &repo("o/b"), RepoState::Active));
        let mut triage = gitoodo_core::triage::store::Store::default();
        triage.pending.insert(
            "acc/o/c".into(),
            gitoodo_core::triage::store::Pending {
                at: 1,
                issues: vec![4],
                since: 1,
                held: String::new(),
            },
        );
        let hints = PollHints::from_state(&model, &triage);
        assert_eq!(
            hints.busy.iter().map(String::as_str).collect::<Vec<_>>(),
            ["acc/o/a", "acc/o/c"]
        );
    }

    /// #1422: several repos are read at once; a slow and a failing repo hold up no other: the
    /// others are published while the slow one is still read, the one that cannot be read is
    /// not published (its last model stays until the poll ends), and the poll's result keeps
    /// the forge's order.
    #[tokio::test]
    async fn repos_go_at_once_and_each_is_published_when_read() {
        let read = Flaky {
            slow: vec![("o/slow", Duration::from_millis(400))],
            ..Flaky::default()
        };
        let started = std::time::Instant::now();
        let (poll, published, read) = flaky_poll_with(
            &[
                ("o/slow", RepoState::Observed),
                ("o/broken", RepoState::Observed),
                ("o/fine", RepoState::Observed),
                ("o/new", RepoState::Observed),
            ],
            false,
            read,
        )
        .await;
        let took = started.elapsed();
        let order: Vec<&str> = published.iter().map(|m| m.full_name.as_str()).collect();
        assert_eq!(order.last(), Some(&"o/slow"), "{order:?}");
        assert!(!order.contains(&"o/broken"), "{order:?}");
        assert_eq!(order.len(), 3, "{order:?}");
        assert!(
            published.iter().all(|m| m.polled_at.is_some()),
            "a published repo says when it was read"
        );
        assert!(
            read.most.load(std::sync::atomic::Ordering::SeqCst) > 1,
            "repos are read at once"
        );
        // Serially the slow repo alone takes 2 × 400 ms (snapshot and model).
        assert!(took < Duration::from_millis(1500), "{took:?}");
        let names: Vec<&str> = poll.models.iter().map(|m| m.full_name.as_str()).collect();
        assert_eq!(names, ["o/slow", "o/broken", "o/fine", "o/new"]);
        let broken = poll
            .models
            .iter()
            .find(|m| m.full_name == "o/broken")
            .unwrap();
        assert!(broken.poll_error.is_some());
        assert_eq!(broken.polled_at, None);
        assert_eq!(poll.failed.len(), 1);
        assert_eq!(poll.all_failed, None);
        assert!(
            poll.timing
                .slowest
                .as_ref()
                .is_some_and(|(r, _)| r == "o/slow")
        );
    }

    /// #1422: never more than [`PARALLEL_REPOS`] repos at once.
    #[tokio::test]
    async fn at_most_the_bound_of_repos_go_at_once() {
        let names = ["o/a", "o/b", "o/c", "o/d", "o/e", "o/f", "o/g"];
        let selected: Vec<(&str, RepoState)> =
            names.iter().map(|n| (*n, RepoState::Observed)).collect();
        let (poll, published, read) = flaky_poll_with(&selected, false, Flaky::default()).await;
        assert_eq!(published.len(), names.len());
        assert_eq!(poll.models.len(), names.len());
        let most = read.most.load(std::sync::atomic::Ordering::SeqCst);
        assert!((2..=PARALLEL_REPOS).contains(&most), "{most}");
        // #1421: every repository read is counted once, for the start dialog's pass count.
        let counted = read.counted.load(std::sync::atomic::Ordering::SeqCst);
        assert_eq!(counted, names.len());
    }

    /// #1421: the pass count follows the poll and is reset when it ends; an account left out
    /// (no token yet) leaves the plan instead of holding the total open.
    #[tokio::test]
    async fn the_pass_count_follows_the_poll_and_ends_with_it() {
        let (_dir, shared, _tx) = shared_with(&[]);
        let Reply::Pass(before) = answer(Request::Pass, &shared).await else {
            panic!("pass reply expected");
        };
        assert_eq!(before, rpc::PassProgress::default());
        let mut settings = Settings::default();
        settings.accounts.push(AccountConfig {
            id: "acc".into(),
            kind: gitoodo_core::model::ForgeKind::Gitea,
            label: "nas".into(),
            base_url: "http://127.0.0.1:9".into(),
            login: "me".into(),
        });
        settings
            .views
            .push(gitoodo_core::store::views::ViewConfig::agent_dashboard(
                "d",
                "Dashboard",
            ));
        let store = Grantable(std::sync::atomic::AtomicBool::new(false));
        // Mid-poll the count is visible: begun for the one account, nothing read.
        lock(&shared.inner).pass = rpc::PassProgress::begin(1);
        let Reply::Pass(running) = answer(Request::Pass, &shared).await else {
            panic!("pass reply expected");
        };
        assert!(running.running);
        assert_eq!(running.total(), None);
        poll_with(&settings, &shared, &store, String::new()).await;
        let Reply::Pass(after) = answer(Request::Pass, &shared).await else {
            panic!("pass reply expected");
        };
        assert_eq!(after, rpc::PassProgress::default(), "the poll ended");
    }

    /// #1422: triage takes one repository at a time while the other steps run for several.
    #[tokio::test]
    async fn triage_takes_one_repository_at_a_time() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        let turns = Turns::default();
        let (now, most) = (AtomicUsize::new(0), AtomicUsize::new(0));
        let step = || async {
            let n = now.fetch_add(1, Ordering::SeqCst) + 1;
            most.fetch_max(n, Ordering::SeqCst);
            tokio::time::sleep(Duration::from_millis(20)).await;
            now.fetch_sub(1, Ordering::SeqCst);
        };
        let took =
            futures_util::future::join_all((0..4).map(|_| triage_turn(&turns, step()))).await;
        assert_eq!(most.load(Ordering::SeqCst), 1);
        assert!(took.iter().all(|t| *t >= Duration::from_millis(20)));
    }

    /// #1422: a repo read in the middle of a poll replaces only its own entry, in the model the
    /// app reads and, before the first poll ended, in the kept model the dispatcher plans with;
    /// no other repo vanishes or shows empty meanwhile.
    #[test]
    fn a_repo_read_mid_poll_replaces_only_its_own_entry() {
        let (_dir, shared, _tx) = shared_with(&[]);
        let old = |name: &str| {
            let mut model = empty_model("a", &repo(name), RepoState::Active);
            model.findings.clear();
            model
        };
        {
            let mut inner = lock(&shared.inner);
            inner.kept = Some(ReadModel {
                release_only: Vec::new(),
                polled_at: None,
                repos: vec![old("o/r"), old("o/other")],
            });
        }
        let mut fresh = empty_model("a", &repo("o/r"), RepoState::Paused);
        fresh.polled_at = Some(OffsetDateTime::now_utc());
        publish_repos(&shared, None, vec![fresh.clone()]);
        let inner = lock(&shared.inner);
        let kept = inner.kept.as_ref().unwrap();
        assert_eq!(kept.repos.len(), 2);
        assert_eq!(kept.repos[0].state, RepoState::Paused);
        assert!(kept.repos[0].polled_at.is_some());
        assert_eq!(kept.repos[1].full_name, "o/other");
        assert_eq!(kept.polled_at, None, "the poll has not ended yet");
        assert_eq!(inner.model.repos.len(), 1, "o/r replaced in place");
        assert_eq!(inner.model.repos[0].state, RepoState::Paused);
        drop(inner);
        // After the first poll the kept model is gone and only the model changes.
        {
            let mut inner = lock(&shared.inner);
            inner.kept = None;
            inner.polled_at = Some(OffsetDateTime::now_utc());
        }
        publish_repos(
            &shared,
            None,
            vec![empty_model("a", &repo("o/new"), RepoState::Active)],
        );
        let inner = lock(&shared.inner);
        assert!(inner.kept.is_none());
        let names: Vec<&str> = inner
            .model
            .repos
            .iter()
            .map(|r| r.full_name.as_str())
            .collect();
        assert_eq!(names, ["o/r", "o/new"]);
    }

    /// A kept model says nothing about this run: no repo in it counts as read.
    #[test]
    fn the_kept_model_counts_as_read_by_no_repo() {
        let dir = tempfile::tempdir().unwrap();
        let mut repo_model = empty_model("a", &repo("o/r"), RepoState::Active);
        repo_model.polled_at = Some(OffsetDateTime::now_utc());
        save_kept(
            dir.path(),
            &ReadModel {
                release_only: Vec::new(),
                polled_at: Some(OffsetDateTime::now_utc()),
                repos: vec![repo_model],
            },
        );
        let kept = load_kept(dir.path()).unwrap();
        assert_eq!(kept.polled_at, None);
        assert_eq!(kept.repos[0].polled_at, None);
        assert!(!kept.any_fresh());
    }

    /// #337: one repo whose write pass fails (501) and one whose read fails must not stop the
    /// other repos of the account; both failures are reported per repo, not for the account.
    #[tokio::test]
    async fn a_failing_repo_never_stops_the_other_repos_of_its_account() {
        let poll = flaky_poll(
            &[
                ("o/active", RepoState::Active),
                ("o/broken", RepoState::Observed),
                ("o/fine", RepoState::Observed),
            ],
            false,
        )
        .await;
        let failed: Vec<&str> = poll.failed.iter().map(|(r, _)| r.as_str()).collect();
        assert_eq!(failed, ["o/active", "o/broken"], "{:?}", poll.failed);
        assert!(poll.failed[0].1.contains("501"), "{:?}", poll.failed);
        // One good repo: no account error, so no classifier banner.
        assert_eq!(poll.all_failed, None);
        let names: Vec<&str> = poll
            .snapshots
            .iter()
            .map(|s| s.full_name.as_str())
            .collect();
        assert!(
            names.contains(&"o/fine") && names.contains(&"o/active"),
            "{names:?}"
        );
        let model = |name: &str| poll.models.iter().find(|m| m.full_name == name).unwrap();
        assert_eq!(model("o/fine").poll_error, None);
        assert_eq!(model("o/fine").poll_problem, None);
        assert!(model("o/broken").poll_error.is_some());
        assert_eq!(model("o/broken").poll_problem, Some(PollProblem::Other));
        assert!(
            model("o/active")
                .poll_error
                .as_deref()
                .unwrap()
                .contains("501")
        );
        assert_eq!(model("o/active").state, RepoState::Active);
    }

    /// A repository the separate worker account cannot see (404 on its write pass) is that
    /// repo's problem, named with the worker's login so the app can offer to grant access; it
    /// never becomes a classifier error, even as the account's only repo.
    #[tokio::test]
    async fn a_repo_the_worker_account_cannot_see_names_the_missing_access() {
        let poll = flaky_poll(&[("o/new", RepoState::Active)], true).await;
        let model = &poll.models[0];
        assert_eq!(
            model.poll_problem,
            Some(PollProblem::WorkerAccess {
                account_id: "bot".into(),
                login: "the-worker".into()
            })
        );
        assert_eq!(poll.all_failed, None);
        // Through the user's own account the repo is visible: no worker access is missing.
        let own = flaky_poll(
            &[
                ("o/new", RepoState::Active),
                ("o/fine", RepoState::Observed),
            ],
            false,
        )
        .await;
        assert!(
            !own.models
                .iter()
                .any(|m| matches!(m.poll_problem, Some(PollProblem::WorkerAccess { .. })))
        );
    }

    /// Only when every repo read fails for a reason outside the repos is the account reported.
    #[tokio::test]
    async fn only_every_repo_failing_reports_the_account() {
        let poll = flaky_poll(&[("o/broken", RepoState::Observed)], false).await;
        assert!(
            poll.all_failed
                .as_deref()
                .is_some_and(|r| r.contains("garbled"))
        );
        let off = flaky_poll(&[("o/broken", RepoState::Off)], false).await;
        assert_eq!(off.all_failed, None);
    }

    /// Without an agent dashboard view only Gitoodo's own repos are read; the view adds its
    /// repos (#337).
    #[test]
    fn without_a_dashboard_view_only_active_or_paused_repos_are_read() {
        use gitoodo_core::store::views::{DashboardConfig, RepoScope};
        assert!(reads(None, "a", "o/r", true, RepoState::Active));
        assert!(reads(None, "a", "o/r", true, RepoState::Paused));
        assert!(reads(None, "a", "o/r", true, RepoState::Off));
        assert!(!reads(None, "a", "o/r", true, RepoState::Observed));
        assert!(!reads(None, "a", "o/other", false, RepoState::Observed));
        let all = DashboardConfig {
            repos: RepoScope::All,
            ..DashboardConfig::default()
        };
        assert!(reads(
            Some(&all),
            "a",
            "o/other",
            false,
            RepoState::Observed
        ));
        assert!(!reads(
            Some(&DashboardConfig::default()),
            "a",
            "o/other",
            false,
            RepoState::Observed
        ));
    }

    /// #749: every poll leaves one timed line with the forge numbers of that poll.
    #[test]
    fn a_poll_logs_its_duration_and_forge_numbers() {
        let lines = gitoodo_core::logging::capture_json("classifier", || {
            log_cycle(
                Duration::from_millis(1234),
                2,
                5,
                1,
                &CycleTiming {
                    poll: PollTiming {
                        phases: Phases {
                            triage: Duration::from_millis(10),
                            reconcile: Duration::from_millis(400),
                            fetch: Duration::from_millis(300),
                            collect: Duration::from_millis(500),
                        },
                        model: Duration::from_millis(20),
                        slowest: Some(("o/r".into(), Duration::from_millis(900))),
                        repos: Vec::new(),
                    },
                    first_publish: Some(Duration::from_millis(321)),
                },
            );
        });
        let cycle = lines
            .iter()
            .find(|l| l["event"] == "classifier.cycle")
            .expect("cycle line");
        assert_eq!(cycle["ctx"]["duration_ms"], 1234);
        assert_eq!(cycle["ctx"]["accounts"], 2);
        assert_eq!(cycle["ctx"]["repos"], 5);
        assert_eq!(cycle["ctx"]["errors"], 1);
        assert_eq!(cycle["ctx"]["first_publish_ms"], 321);
        assert_eq!(cycle["ctx"]["reconcile_ms"], 400);
        assert_eq!(cycle["ctx"]["model_ms"], 20);
        assert_eq!(cycle["ctx"]["slowest_repo"], "o/r");
        assert_eq!(cycle["ctx"]["slowest_ms"], 900);
        for key in [
            "forge_requests",
            "forge_p95_ms",
            "forge_rate_limited",
            "forge_cached",
            "forge_not_modified",
            "forge_not_found",
        ] {
            assert!(cycle["ctx"][key].is_u64(), "{key}: {cycle}");
        }
    }

    #[tokio::test]
    async fn a_poll_request_ends_the_wait_between_polls() {
        let (_dir, shared, _tx) = shared_with(&[]);
        assert_eq!(answer(Request::Poll, &shared).await, Reply::PollScheduled);
        // The wake is kept until the poll loop waits, so a request during a poll is not lost.
        tokio::time::timeout(Duration::from_secs(1), shared.wake.notified())
            .await
            .expect("the poll loop is woken");
    }

    #[tokio::test]
    async fn poll_times_tell_the_running_poll_and_a_request_after_it() {
        let (_dir, shared, _tx) = shared_with(&[]);
        let Reply::PollTimes(idle) = answer(Request::PollTimes, &shared).await else {
            panic!("poll times expected");
        };
        assert_eq!(idle, PollTimes::default());
        lock(&shared.inner).clock.start(OffsetDateTime::now_utc());
        assert_eq!(answer(Request::Poll, &shared).await, Reply::PollScheduled);
        let Reply::PollTimes(running) = answer(Request::PollTimes, &shared).await else {
            panic!("poll times expected");
        };
        assert!(running.running_since.is_some());
        assert!(running.requested, "the request waits for the running poll");
        // The loop waiting out its interval wakes at once: the request left its permit.
        tokio::time::timeout(Duration::from_millis(200), shared.wake.notified())
            .await
            .expect("the poll loop wakes on a request");
    }

    #[tokio::test]
    async fn errors_without_an_account_are_recorded_before_the_poll() {
        let (dir, shared, _tx) = shared_with(&[]);
        std::fs::write(dir.path().join("orchestration.json"), "{ not json").unwrap();
        poll_with(
            &Settings::default(),
            &shared,
            &Fixed(Ok(None)),
            String::new(),
        )
        .await;
        let events = records(dir.path());
        assert!(
            matches!(
                events.as_slice(),
                [
                    activity::Event::Error { account: None, .. },
                    activity::Event::Poll { .. }
                ]
            ),
            "{events:?}"
        );
        assert_eq!(lock(&shared.inner).errors.len(), 1);
    }

    /// #2992: a `ready` issue the release focus holds back says so in `gitoodo status`.
    #[tokio::test]
    async fn status_names_the_issues_the_release_focus_holds_back() {
        let issue = |number: u64| gitoodo_core::queue::QueueIssue {
            number,
            title: "t".into(),
            labels: vec!["ready".into()],
            updated_at: OffsetDateTime::now_utc(),
            html_url: String::new(),
            human: None,
        };
        let snapshot = RepoSnapshot {
            account_id: "a".into(),
            full_name: "o/r".into(),
            issues: vec![issue(1), issue(2)],
            pulls: vec![],
        };
        let (_dir, shared, _tx) = shared_with(&[snapshot]);
        let mut model: RepoModel = serde_json::from_value(serde_json::json!({
            "account_id": "a", "full_name": "o/r", "state": "active",
            "issues": [
                {"number": 1, "title": "t", "html_url": "", "labels": [], "readiness": "ready",
                 "dependencies": [], "cycle": false, "score": 0, "outside_focus": true},
                {"number": 2, "title": "t", "html_url": "", "labels": [], "readiness": "ready",
                 "dependencies": [], "cycle": false, "score": 0}
            ]
        }))
        .unwrap();
        model.release.focus.title = Some("0.1.0".into());
        lock(&shared.inner).model.repos = vec![model];
        let Reply::Status(status) = answer(Request::Status, &shared).await else {
            panic!("status reply expected");
        };
        let rows = &status.picture.rows;
        assert_eq!(rows[0].extras, ["outside focus (0.1.0)"]);
        assert_eq!(
            rows[0].line,
            "  r issue#1 ready outside focus (0.1.0) <1h | t"
        );
        assert_eq!(rows[1].line, "  r issue#2 ready <1h | t");
    }

    #[tokio::test]
    async fn status_reports_changed_until_acknowledged() {
        let snapshot = RepoSnapshot {
            account_id: "a".into(),
            full_name: "o/r".into(),
            issues: vec![],
            pulls: vec![PullStatus {
                head_branch: String::new(),
                body: String::new(),
                labels: Vec::new(),
                author: String::new(),
                by_orchestrator: false,
                author_gone: false,
                outside_care: false,
                orphan: None,
                number: 3,
                title: "PR".into(),
                html_url: String::new(),
                linked_issues: vec![],
                checks: ChecksState::Failure,
                failed_checks: Vec::new(),
                mergeable: Mergeable::Yes,
                updated_at: None,
                draft: false,
                fork: false,
            }],
        };
        let (_dir, shared, _tx) = shared_with(&[snapshot]);
        let Reply::Status(first) = answer(Request::Status, &shared).await else {
            panic!("status reply expected");
        };
        assert!(first.changed);
        assert_eq!(first.picture.summary.prs, 1);
        assert_eq!(first.errors, ["b: no token"]);
        // The account that was not read shows in the summary, not only on stderr (#1381).
        assert_eq!(first.picture.summary.not_read, 1);
        assert!(first.picture.text().contains(", 1 account not read"));
        let Reply::Acked { digest } = answer(Request::Ack, &shared).await else {
            panic!("ack reply expected");
        };
        assert_eq!(digest, first.digest);
        let Reply::Status(second) = answer(Request::Status, &shared).await else {
            panic!("status reply expected");
        };
        assert!(!second.changed);
    }

    /// During a long first poll the app's `immediate` request is answered at once with a model that
    /// has no `polled_at` yet; a plain request still waits for the poll (#337).
    #[tokio::test]
    async fn an_immediate_read_model_does_not_wait_for_the_first_poll() {
        let (_dir, shared, _tx) = shared_with(&[]);
        let (_first_poll, polls) = watch::channel(0_u64);
        let shared = Shared { polls, ..shared };
        let wait = Duration::from_millis(300);
        let reply = tokio::time::timeout(
            wait,
            answer(Request::ReadModel { immediate: true }, &shared),
        )
        .await
        .expect("an immediate request answers during the first poll");
        let Reply::ReadModel(model) = reply else {
            panic!("read model reply expected");
        };
        assert_eq!(model.polled_at, None);
        assert!(
            tokio::time::timeout(
                wait,
                answer(Request::ReadModel { immediate: false }, &shared)
            )
            .await
            .is_err(),
            "a plain request waits for the first poll"
        );
    }

    /// After a restart the dispatcher's placement gets the model of the last poll at once, without
    /// `polled_at`, instead of waiting the minutes a first poll over many repos takes; once the
    /// first poll is done it gets the fresh one. Without a kept model it waits like before.
    #[tokio::test]
    async fn the_dispatch_model_serves_the_kept_model_before_the_first_poll() {
        let (dir, shared, _tx) = shared_with(&[]);
        let wait = Duration::from_millis(300);
        let (_first_poll, polls) = watch::channel(0_u64);
        let waiting = Shared {
            polls,
            ..shared.clone()
        };
        assert!(
            tokio::time::timeout(wait, answer(Request::DispatchModel, &waiting))
                .await
                .is_err(),
            "without a kept model the dispatcher waits for the first poll"
        );
        let mut model = lock(&shared.inner).model.clone();
        model.polled_at = Some(OffsetDateTime::now_utc());
        model.repos[0].full_name = "o/kept".into();
        save_kept(dir.path(), &model);
        lock(&shared.inner).kept = load_kept(dir.path());
        let reply = tokio::time::timeout(wait, answer(Request::DispatchModel, &waiting))
            .await
            .expect("a kept model is served at once");
        let Reply::ReadModel(served) = reply else {
            panic!("read model reply expected");
        };
        assert_eq!(served.repos[0].full_name, "o/kept");
        assert_eq!(served.polled_at, None, "a kept model is not a fresh poll");
        // After the first poll the current model counts.
        let Reply::ReadModel(served) = answer(Request::DispatchModel, &shared).await else {
            panic!("read model reply expected");
        };
        assert_eq!(served.repos[0].full_name, "o/r");
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn socket_is_private_and_answers_over_ndjson() {
        use std::os::unix::fs::PermissionsExt as _;
        let (dir, shared, _tx) = shared_with(&[]);
        let socket = dir.path().join("run").join("daemon.sock");
        let listener = listen(&socket).unwrap();
        let mode = |p: &Path| std::fs::metadata(p).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode(&socket), 0o600);
        assert_eq!(mode(socket.parent().unwrap()), 0o700);
        tokio::spawn(serve(listener, shared));
        let reply = gitoodo_core::service_rpc::request_at(&socket, &Request::Ping)
            .await
            .unwrap();
        assert!(matches!(reply, Reply::Pong { .. }));
        let reply = gitoodo_core::service_rpc::request_at(
            &socket,
            &Request::ReadModel { immediate: false },
        )
        .await
        .unwrap();
        let Reply::ReadModel(model) = reply else {
            panic!("read model reply expected");
        };
        assert_eq!(model.repos[0].full_name, "o/r");
        assert_eq!(model.repos[0].state, RepoState::Observed);
        assert!(
            listen(&socket).is_err(),
            "a second daemon must not steal the socket"
        );
    }

    fn model_with(ready: &[u64], other: &[u64]) -> Vec<RepoModel> {
        let issue = |number: &u64, readiness: &str| {
            serde_json::json!({"number": number, "title": "t", "html_url": "u", "labels": [],
                "readiness": readiness, "dependencies": [], "cycle": false, "score": 0})
        };
        let issues: Vec<serde_json::Value> = ready
            .iter()
            .map(|n| issue(n, "ready"))
            .chain(other.iter().map(|n| issue(n, "blocked")))
            .collect();
        vec![
            serde_json::from_value(serde_json::json!({
                "account_id": "a", "full_name": "o/r", "state": "active", "issues": issues
            }))
            .unwrap(),
        ]
    }

    /// A ready issue the dispatcher holds for a busy resource is served with what it waits for
    /// and until when, while the hold lasts; other issues carry nothing.
    #[test]
    fn a_held_issue_is_served_with_its_resource_wait() {
        let state = tempfile::tempdir().unwrap();
        let now = crate::dispatcher::now_secs();
        let mut holds = gitoodo_core::resource_wait::Holds::new();
        let need = |name: &str| gitoodo_core::resource_wait::ResourceNeed {
            name: name.into(),
            minutes: Some(60),
        };
        gitoodo_core::resource_wait::hold(&mut holds, "a/o/r#1", &need("test machine"), now);
        gitoodo_core::resource_wait::hold(&mut holds, "a/o/r#2", &need("old"), now - 7_200);
        gitoodo_core::resource_wait::save(state.path(), &holds).unwrap();
        let mut model = ReadModel {
            repos: model_with(&[1, 2, 3], &[]),
            ..ReadModel::default()
        };
        overlay_resource_waits(&mut model, state.path());
        let waits: Vec<_> = model.repos[0]
            .issues
            .iter()
            .map(|i| i.resource_wait.clone())
            .collect();
        let first = waits[0].as_ref().expect("held");
        assert_eq!(first.resource, "test machine");
        assert!(first.until > now);
        assert_eq!(waits[1], None, "the hold ended");
        assert_eq!(waits[2], None);
    }

    /// The first poll finds many ready issues: one summary line instead of one line each; a later
    /// transition is still logged one by one.
    #[test]
    fn ready_issues_seen_first_are_summarised_and_transitions_stay_single_lines() {
        let lines = gitoodo_core::logging::capture_json("classifier", || {
            let mut first = model_with(&[1, 2, 3, 4], &[5]);
            log_ready_decisions(&[], &mut first, OffsetDateTime::now_utc());
            let mut second = model_with(&[1, 2, 3, 4, 5], &[]);
            log_ready_decisions(&first, &mut second, OffsetDateTime::now_utc());
        });
        let at = |level: &str, event: &str| {
            lines
                .iter()
                .filter(|l| l["level"] == level && l["event"] == event)
                .collect::<Vec<_>>()
        };
        let summary = at("info", "classifier.ready_seen");
        assert_eq!(summary.len(), 1, "{lines:#?}");
        assert_eq!(summary[0]["ctx"]["count"], 4);
        assert_eq!(summary[0]["ctx"]["repos"], 1);
        assert_eq!(at("debug", "classifier.ready").len(), 4);
        let became = at("info", "classifier.ready");
        assert_eq!(became.len(), 1);
        assert_eq!(became[0]["issue"], "a/o/r#5");
        assert_eq!(became[0]["ctx"]["previous"], "blocked");
    }

    /// #1422: one read-only poll of every repository the account sees, with
    /// `GITOODO_MEASURE_PARALLEL` repositories at once (default [`PARALLEL_REPOS`]). Nothing is
    /// written: no repository has a rule, so the write pass and triage stay out. One process per
    /// run, so the forge's entity tags (kept per process) start empty as after a cold start;
    /// `GITOODO_MEASURE_POLLS=N` polls N times in that process, the later ones like a poll
    /// without changes. Each poll prints its five slowest repositories with their requests:
    ///
    /// `GITOODO_E2E_FORGEJO_URL=… GITOODO_E2E_FORGEJO_TOKEN=… GITOODO_MEASURE_PARALLEL=1 cargo
    /// test -p gitoodo-cli measure_one_poll -- --ignored --nocapture`
    #[tokio::test(flavor = "multi_thread")]
    #[ignore = "needs a real Forgejo: GITOODO_E2E_FORGEJO_URL / GITOODO_E2E_FORGEJO_TOKEN"]
    async fn measure_one_poll() {
        let (Ok(url), Ok(token)) = (
            std::env::var("GITOODO_E2E_FORGEJO_URL"),
            std::env::var("GITOODO_E2E_FORGEJO_TOKEN"),
        ) else {
            panic!("GITOODO_E2E_FORGEJO_URL and GITOODO_E2E_FORGEJO_TOKEN are needed");
        };
        let parallel: usize = std::env::var("GITOODO_MEASURE_PARALLEL")
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(PARALLEL_REPOS);
        let kind = gitoodo_core::model::ForgeKind::Gitea;
        let adapter: Arc<dyn gitoodo_core::forge::ForgeAdapter> = Arc::from(
            gitoodo_core::forge::audited_adapter_for(kind, &url, &token, "classifier").unwrap(),
        );
        let account = AccountConfig {
            base_url: url.clone(),
            kind,
            ..flaky_account("acc", "measure")
        };
        let orchestration = gitoodo_core::orchestration::config::Config::default();
        let writer = gitoodo_core::orchestration::Writer::default();
        let scope = RepoScope {
            adapter: &adapter,
            write_adapter: &adapter,
            account: &account,
            acting: &account,
            asked: "me",
            writers: &[],
            writer: &writer,
            orchestration: &orchestration,
            ai: &gitoodo_core::store::settings::AiConfig::default(),
            parallel,
        };
        let polls: usize = std::env::var("GITOODO_MEASURE_POLLS")
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(1);
        for run in 1..=polls {
            let _ = gitoodo_core::forge::stats::take();
            let started = std::time::Instant::now();
            let first: std::sync::OnceLock<Duration> = std::sync::OnceLock::new();
            let poll = gitoodo_core::forge::read_cache::scoped(async {
                let all = adapter.list_repos().await.unwrap();
                let selected: Vec<(Repo, RepoState)> = all
                    .iter()
                    .map(|r| (r.clone(), RepoState::Observed))
                    .collect();
                let publish = |_: Vec<RepoModel>| {
                    let _ = first.set(started.elapsed());
                };
                let hints = PollHints::default();
                let mut notes = Vec::new();
                poll_repos(
                    &scope,
                    &selected,
                    &all,
                    &mut notes,
                    Progress {
                        hints: &hints,
                        publish: &publish,
                        noted: &|_| {},
                        release_due: &BTreeSet::new(),
                    },
                )
                .await
            })
            .await;
            let took = started.elapsed();
            let forge = gitoodo_core::forge::stats::take();
            println!(
                "MEASURE poll={run} parallel={parallel} repos={} failed={} total_ms={} \
                 first_publish_ms={} requests={} cached={} rate_limited={} failures={} p50_ms={} \
                 p95_ms={} slowest={:?}",
                poll.models.len(),
                poll.failed.len(),
                took.as_millis(),
                first.get().map_or(0, Duration::as_millis),
                forge.requests,
                forge.cached,
                forge.rate_limited,
                forge.failures,
                forge.p50_ms,
                forge.p95_ms,
                poll.timing
                    .slowest
                    .as_ref()
                    .map(|(r, t)| (r, t.as_millis())),
            );
            let mut repos = poll.timing.repos.clone();
            repos.sort_by_key(|r| std::cmp::Reverse(r.phases.total()));
            for r in repos.iter().take(5) {
                println!(
                    "MEASURE   {} total_ms={} fetch_ms={} collect_ms={} requests={} cached={}",
                    r.repo,
                    r.phases.total().as_millis(),
                    r.phases.fetch.as_millis(),
                    r.phases.collect.as_millis(),
                    r.requests.requests,
                    r.requests.cached,
                );
            }
            assert!(poll.failed.is_empty(), "{:?}", poll.failed);
        }
    }

    #[test]
    fn mark_flag_updates_read_model_between_polls() {
        let mut model = ReadModel {
            polled_at: None,
            repos: vec![RepoModel {
                account_id: "acc".into(),
                full_name: "o/r".into(),
                state: RepoState::Active,
                issues: vec![gitoodo_core::orchestration::read_model::IssueModel {
                    number: 2321,
                    title: "bug".into(),
                    html_url: String::new(),
                    labels: vec!["gitoodo".into(), "in-progress".into()],
                    readiness: Readiness::InProgress,
                    dependencies: Vec::new(),
                    cycle: false,
                    cycle_parts: Vec::new(),
                    score: 500,
                    milestone: None,
                    boosted: false,
                    reason: None,
                    author: None,
                    lease: None,
                    host_wait: None,
                    desktop_wait: None,
                    overlap_wait: None,
                    resource_wait: None,
                    stall: None,
                    resolver: None,
                    passing: false,
                    resolved_by: None,
                    triage_waiting: None,
                    desktop_moved: None,
                    emergency_stop: None,
                    ready: None,
                    release: None,
                    next_release: false,
                    release_title: None,
                    created_at: None,
                    outside_focus: false,
                    pull: None,
                }],
                release: Default::default(),
                findings: Vec::new(),
                poll_error: None,
                poll_problem: None,
                polled_at: None,
            }],
            release_only: Vec::new(),
        };

        mark_flag(&mut model, "acc", "o/r", 2321, rpc::Flag::InReview);
        let issue = &model.repos[0].issues[0];
        assert_eq!(issue.readiness, Readiness::InReview);
        assert_eq!(issue.labels, ["gitoodo", "in-review"]);

        mark_flag(&mut model, "acc", "o/r", 2321, rpc::Flag::InProgress);
        let issue = &model.repos[0].issues[0];
        assert_eq!(issue.readiness, Readiness::InProgress);
        assert_eq!(issue.labels, ["gitoodo", "in-progress"]);

        mark_flag(&mut model, "acc", "o/r", 2321, rpc::Flag::Requeue);
        let issue = &model.repos[0].issues[0];
        assert_eq!(issue.readiness, Readiness::Ready);
        assert_eq!(issue.labels, ["gitoodo", "ready"]);

        model.repos[0].issues[0].readiness = Readiness::InProgress;
        model.repos[0].issues[0].labels = vec!["gitoodo".into(), "in-progress".into()];
        mark_flag(&mut model, "acc", "o/r", 2321, rpc::Flag::InReview);
        mark_flag(&mut model, "acc", "o/r", 2321, rpc::Flag::Stalled);
        let issue = &model.repos[0].issues[0];
        assert_eq!(issue.readiness, Readiness::Stalled);
        assert_eq!(issue.labels, ["gitoodo", "stalled"]);
    }
}

#[cfg(test)]
mod overlay_cache_tests {
    use super::*;
    #[test]
    fn transient_read_failure_is_retried_with_unchanged_metadata() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("overlay.json");
        std::fs::write(&path, "[1]").unwrap();
        let before = std::fs::metadata(&path).unwrap().modified().unwrap();
        assert!(cached_overlay::<Vec<u32>>(path.clone(), || None).is_empty());
        assert_eq!(cached_json::<Vec<u32>>(path.clone()), vec![1]);
        assert_eq!(std::fs::metadata(path).unwrap().modified().unwrap(), before);
    }

    #[test]
    fn unchanged_files_are_read_once_and_changes_and_deletions_are_seen() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("overlay.json");
        std::fs::write(&path, "1").unwrap();
        let reads = std::cell::Cell::new(0);
        let read = || {
            reads.set(reads.get() + 1);
            std::fs::read_to_string(&path).ok().map(Some)
        };
        assert_eq!(cached_overlay(path.clone(), read), Some("1".into()));
        assert_eq!(cached_overlay(path.clone(), read), Some("1".into()));
        assert_eq!(reads.get(), 1);
        std::fs::write(&path, "22").unwrap();
        assert_eq!(cached_overlay(path.clone(), read), Some("22".into()));
        std::fs::remove_file(&path).unwrap();
        assert_eq!(cached_overlay(path.clone(), read), None);
        std::fs::write(&path, "333").unwrap();
        assert_eq!(cached_overlay(path.clone(), read), Some("333".into()));
        assert_eq!(reads.get(), 4);
    }
}
