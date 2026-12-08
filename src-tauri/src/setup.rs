//! Guided orchestrator setup (#276). Every step is derived from a real check, never from a stored
//! flag: the service registration and the classifier's ping and status (the `gitoodo doctor`
//! backbone), the repository labels against the catalog, the repo states in
//! `orchestration.json` and the dispatcher's control socket. Each action is also possible by hand
//! (`docs/orchestrator/setup.md`); the assistant only calls the same core functions.

use crate::accounts::{Accounts, map_forge};
use crate::answer::adapter_of;
use crate::commands::AppState;
use crate::error::CmdError;
use crate::labels::{CONFIG_WRITE, orchestration};
use crate::orchestrator::{cli, error};
use crate::service_access::{self, AccountAccess};
use gitoodo_core::agent::AgentKind;
use gitoodo_core::cli_install;
use gitoodo_core::orchestration::activation::activation_preview;
use gitoodo_core::orchestration::config::{Config, RepoState};
use gitoodo_core::repo_clone::{self, CloneState, CopySource};
use gitoodo_core::service_install::{self, Registration, Service};
use gitoodo_core::service_rpc::{self, Reply, Request};
use gitoodo_core::worker_pr::{push_username, remote_url};
use serde::Serialize;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::Duration;
use tauri::State;

const WAIT_STEP: Duration = Duration::from_millis(250);
/// A freshly registered service gets this long to open its socket.
const SERVICE_WAIT: Duration = Duration::from_secs(10);
const DISPATCHER_WAIT: Duration = Duration::from_secs(6);
/// How long the setup checks wait for the classifier's status.
const STATUS_WAIT: Duration = Duration::from_secs(3);

/// What the classifier reports about itself (ping and status).
#[derive(Debug, Serialize)]
pub struct Classifier {
    version: String,
    /// Where the daemon takes tokens from; empty from an older daemon.
    secret_backend: String,
    /// Accounts the last poll could not read (account id and error text, never a token).
    errors: Vec<String>,
    /// Accounts whose token needs keychain approval before the daemon can poll them (#521).
    approvals_needed: Vec<String>,
    /// `false` while the first poll still runs.
    polled: bool,
}

#[derive(Debug, Serialize)]
pub struct ActiveRepo {
    account_id: String,
    full_name: String,
    /// The working copy the dispatcher uses (#427): the repo's own path, a copy found in the
    /// projects folders, else `<dispatch.clone_root>/<name>`.
    clone_path: String,
    /// Where `clone_path` comes from: `override`, `found` or `clone_root`.
    copy_source: CopySource,
    /// The path set for this repo, if any (what the override field shows).
    local_path: Option<String>,
    /// What is there (#365); only `missing` may be cloned from the assistant.
    clone: CloneState,
}

fn home() -> PathBuf {
    std::env::var_os("HOME").map_or_else(|| PathBuf::from("/"), PathBuf::from)
}

/// The working copy of one repo, where it comes from and what is there; blocking (runs git).
fn copy_of(config: &Config, home: &Path, account: &str, base: &str, repo: &str) -> ActiveRepo {
    let copy = config.local_copy(home, account, base, repo);
    let dir = copy.path;
    ActiveRepo {
        copy_source: copy.source,
        local_path: config
            .repos
            .iter()
            .find(|r| r.account_id == account && r.full_name == repo)
            .and_then(|r| r.local_path.clone()),
        account_id: account.to_owned(),
        full_name: repo.to_owned(),
        clone: repo_clone::decide(&repo_clone::inspect(&dir), base, repo),
        clone_path: dir.display().to_string(),
    }
}

/// The clone folder of every active repo and its state; blocking (runs git).
fn active_repos(config: &Config, bases: &BTreeMap<String, String>) -> Vec<ActiveRepo> {
    let home = home();
    config
        .repos
        .iter()
        .filter(|r| r.state == RepoState::Active)
        .map(|r| {
            let base = bases.get(&r.account_id).map_or("", String::as_str);
            copy_of(config, &home, &r.account_id, base, &r.full_name)
        })
        .collect()
}

/// The checks the assistant derives its steps from.
#[derive(Debug, Serialize)]
pub struct SetupStatus {
    /// The CLI the service runs; `None` when it is found neither next to the app nor on `PATH`.
    cli: Option<String>,
    service: Registration,
    /// `None` while the classifier does not answer.
    classifier: Option<Classifier>,
    /// Repos the dispatcher may start workers in.
    active_repos: Vec<ActiveRepo>,
    /// The label that marks an issue as ready for a worker, as configured.
    ready_label: String,
    /// Whether this platform can run the dispatcher (Unix socket or, on Windows, named pipe).
    dispatcher_supported: bool,
    /// Whether this build may install services: `false` in the sandboxed store builds (#355),
    /// which cannot run a background process outside the app.
    services_supported: bool,
    /// Registration of the dispatcher service.
    dispatcher_service: Registration,
    /// The classifier / dispatcher service was switched off by the user until the next app
    /// start ("Quit everything", "Stop services", #737): not answering is then no fault.
    service_off: bool,
    dispatcher_service_off: bool,
    /// Whether the dispatcher answers on its control socket.
    dispatcher_running: bool,
    /// The stable per-user CLI copy the services run; `None` while not installed.
    installed_cli: Option<String>,
    /// This app's version.
    app_version: String,
    /// Version of the installed CLI copy; `None` while not installed or not runnable.
    installed_cli_version: Option<String>,
    /// App against installed CLI and running classifier; a mismatch offers a reinstall.
    version_state: cli_install::VersionState,
    /// Per account: can the services read the token without a keychain prompt (#369). Empty while
    /// the stable CLI copy is not installed.
    token_access: Vec<AccountAccess>,
    /// A service is registered as a login item but macOS waits for the user to allow it in
    /// System Settings › General › Login Items (#594); the setup offers to open it.
    login_items_approval: bool,
    /// Windows: this direct build runs from the MSIX package. Removing that package under
    /// Settings → Apps cannot remove a registered service, settings or tokens (no uninstall
    /// hooks, #1351), so the service step says so.
    msix_package: bool,
}

/// Whether this is the direct build running from the MSIX package (see `msix_package`).
fn msix_package() -> bool {
    #[cfg(windows)]
    {
        !cfg!(feature = "store") && crate::packaged::is_packaged()
    }
    #[cfg(not(windows))]
    {
        false
    }
}

/// Stable CLI copy and its version, `(path, version)`; blocking (runs the CLI).
fn installed_cli() -> (Option<String>, Option<String>) {
    let Ok(path) = cli_install::stable_path() else {
        return (None, None);
    };
    if !path.is_file() {
        return (None, None);
    }
    let version = cli_install::installed_version(&path);
    (Some(path.display().to_string()), version)
}

async fn dispatcher_running() -> bool {
    {
        match gitoodo_core::dispatcher_rpc::socket_path() {
            Ok(socket) => gitoodo_core::dispatcher_client::status(&socket)
                .await
                .is_ok(),
            Err(_) => false,
        }
    }
}

async fn classifier() -> Option<Classifier> {
    let version = service_rpc::ping().await.ok()?;
    // The classifier holds a status request until its first poll is done, which takes minutes
    // with many repos (#337). The checks do not wait for it: meanwhile the classifier answers as
    // "not polled yet", without the errors of an earlier process.
    let status = match tokio::time::timeout(
        STATUS_WAIT,
        service_rpc::request_at(&service_rpc::socket().ok()?, &Request::Status),
    )
    .await
    {
        Ok(Ok(Reply::Status(status))) => Some(status),
        _ => None,
    };
    Some(Classifier {
        version,
        secret_backend: status
            .as_ref()
            .map(|s| s.secret_backend.clone())
            .unwrap_or_default(),
        polled: status.as_ref().is_some_and(|s| s.polled_at.is_some()),
        approvals_needed: status
            .as_ref()
            .map(|s| s.approvals_needed.clone())
            .unwrap_or_default(),
        errors: status.map(|s| s.errors).unwrap_or_default(),
    })
}

/// Runs every check once. Never fails on a failed check; only an unreadable config is an error.
#[tauri::command]
pub async fn setup_status(state: State<'_, AppState>) -> Result<SetupStatus, CmdError> {
    let config = orchestration(&state)?;
    #[cfg(feature = "test-access")]
    if crate::test_showcase::current().is_some() {
        return Ok(showcase_status(&state, &config));
    }
    let (installed_cli, installed_cli_version) = tokio::task::spawn_blocking(installed_cli)
        .await
        .unwrap_or((None, None));
    let registration = |service| async move {
        tokio::task::spawn_blocking(move || service_install::registration(service))
            .await
            .unwrap_or(Registration::Unsupported)
    };
    let switched_off = |service| async move {
        !cfg!(feature = "store")
            && tokio::task::spawn_blocking(move || {
                gitoodo_core::service_control::switched_off_here(service)
            })
            .await
            .unwrap_or(false)
    };
    let classifier = classifier().await;
    let version_state = cli_install::compare(
        gitoodo_core::version(),
        installed_cli_version.as_deref(),
        classifier.as_ref().map(|c| c.version.as_str()),
    );
    let ready_label = config.profile.name("ready").to_owned();
    let account_ids: Vec<String> = state
        .snapshot()
        .accounts
        .iter()
        .map(|a| a.id.clone())
        .collect();
    let token_access = tokio::task::spawn_blocking(move || service_access::status_of(&account_ids))
        .await
        .unwrap_or_default();
    let bases: BTreeMap<String, String> = state
        .snapshot()
        .accounts
        .into_iter()
        .map(|a| (a.id, a.base_url))
        .collect();
    let active_repos = tokio::task::spawn_blocking(move || active_repos(&config, &bases))
        .await
        .unwrap_or_default();
    Ok(SetupStatus {
        cli: cli().ok().map(|path| path.display().to_string()),
        service: registration(Service::Classifier).await,
        dispatcher_service: registration(Service::Dispatcher).await,
        service_off: switched_off(Service::Classifier).await,
        dispatcher_service_off: switched_off(Service::Dispatcher).await,
        dispatcher_running: dispatcher_running().await,
        services_supported: !cfg!(feature = "store"),
        installed_cli,
        app_version: gitoodo_core::version().to_owned(),
        installed_cli_version,
        version_state,
        token_access,
        login_items_approval: !cfg!(feature = "store")
            && tokio::task::spawn_blocking(|| {
                Service::ALL.into_iter().any(|service| {
                    gitoodo_core::login_items::awaiting_approval(
                        service_install::login_item_status(service),
                    )
                })
            })
            .await
            .unwrap_or(false),
        msix_package: msix_package(),
        classifier,
        active_repos,
        ready_label,
        dispatcher_supported: true,
    })
}

/// A healthy installation for the showcase (`GITOODO_TEST_FIXTURE_LANG`): services installed and
/// running, versions equal, every token readable, a working copy for each active repo. Nothing on
/// this machine is inspected.
#[cfg(feature = "test-access")]
fn showcase_status(state: &AppState, config: &Config) -> SetupStatus {
    let version = gitoodo_core::version().to_owned();
    let cli = "/Applications/Gitoodo.app/Contents/MacOS/gitoodo".to_owned();
    let accounts: Vec<String> = state
        .snapshot()
        .accounts
        .into_iter()
        .map(|a| a.id)
        .collect();
    SetupStatus {
        cli: Some(cli.clone()),
        service: Registration::Installed,
        classifier: Some(Classifier {
            version: version.clone(),
            secret_backend: "keychain".to_owned(),
            errors: Vec::new(),
            approvals_needed: Vec::new(),
            polled: true,
        }),
        active_repos: config
            .repos
            .iter()
            .filter(|r| r.state == RepoState::Active)
            .map(|r| showcase_copy(&r.account_id, &r.full_name))
            .collect(),
        ready_label: config.profile.name("ready").to_owned(),
        dispatcher_supported: true,
        services_supported: true,
        dispatcher_service: Registration::Installed,
        service_off: false,
        dispatcher_service_off: false,
        dispatcher_running: true,
        installed_cli: Some(cli),
        app_version: version.clone(),
        installed_cli_version: Some(version),
        version_state: cli_install::VersionState::Match,
        login_items_approval: false,
        msix_package: false,
        token_access: accounts
            .into_iter()
            .map(|account| AccountAccess {
                account,
                access: gitoodo_core::secrets::ServiceTokenAccess::Readable,
            })
            .collect(),
    }
}

/// The showcase's working copy of `repo`: a ready clone under `~/Code`.
#[cfg(feature = "test-access")]
fn showcase_copy(account: &str, repo: &str) -> ActiveRepo {
    ActiveRepo {
        account_id: account.to_owned(),
        full_name: repo.to_owned(),
        clone_path: format!("~/Code/{}", repo.rsplit('/').next().unwrap_or_default()),
        copy_source: CopySource::Found,
        local_path: None,
        clone: CloneState::Ready,
    }
}

/// Copies the bundled CLI to the stable per-user folder and registers the classifier there as a
/// background service (`gitoodo service install`); waits until it answers. Also the reinstall
/// after a version mismatch. Returns the service manager's notes.
#[tauri::command]
pub async fn setup_install_service(
    state: State<'_, AppState>,
    accounts: State<'_, crate::accounts::Accounts>,
) -> Result<Vec<String>, CmdError> {
    setup_service_action(
        state,
        accounts,
        "classifier".to_owned(),
        "install".to_owned(),
    )
    .await
}

/// Install, start, stop or remove one background service (`classifier` or `dispatcher`), the
/// same as `gitoodo service <action> <service>`. `install` first copies the CLI beside the app to
/// the stable folder and stops the services holding the old copy, so an update replaces it (and
/// restarts them on the new version).
#[tauri::command]
pub async fn setup_service_action(
    state: State<'_, AppState>,
    accounts: State<'_, crate::accounts::Accounts>,
    service: String,
    action: String,
) -> Result<Vec<String>, CmdError> {
    if cfg!(feature = "store") {
        return Err(error(
            "start_failed",
            "the store build is sandboxed and cannot install background services".to_owned(),
        ));
    }
    let service = Service::from_arg(&service)
        .ok_or_else(|| error("start_failed", format!("unknown service {service}")))?;
    let install = action == "install";
    let restarted = action == "restart";
    let brought_up = install || restarted || action == "start";
    // The bundled CLI beside the app (or on PATH); failing that, an earlier stable copy.
    let source = if install {
        match cli() {
            Ok(found) => Some(found),
            Err(missing) => Some(
                cli_install::stable_path()
                    .ok()
                    .filter(|path| path.is_file())
                    .ok_or(missing)?,
            ),
        }
    } else {
        None
    };
    // Which service a failure belongs to: installing the dispatcher also reloads the classifier,
    // and the setup checklist shows the failure on the row of the service that failed.
    let named = |service: Service| move |err: String| format!("{}: {err}", service.arg());
    let notes = tokio::task::spawn_blocking(move || -> Result<Vec<String>, String> {
        match (action.as_str(), source) {
            ("install", Some(source)) => {
                // The plain CLI copy plus, in a build with the keychain profile, the service
                // helper whose executable reads the tokens without a prompt (#594).
                // Login items (macOS 13+): old plist agents move first, once.
                let mut notes = service_install::migrate_to_login_items();
                let login_items = cli_install::bundle_program_here().is_some();
                let binary = cli_install::install_service(&source)?;
                notes.extend(binary.notes);
                notes.extend(
                    service_install::install(service, &binary.exe).map_err(named(service))?,
                );
                // The other service, when registered, keeps running the replaced file: restart it.
                // Login items run the program inside the app, which installing did not replace.
                for other in Service::ALL
                    .into_iter()
                    .filter(|s| *s != service && !login_items)
                {
                    if service_install::registration(other) == Registration::Installed {
                        notes.extend(
                            service_install::install(other, &binary.exe).map_err(named(other))?,
                        );
                    }
                }
                Ok(notes)
            }
            ("uninstall", _) => service_install::uninstall(service),
            // An explicit start also lifts a "Quit everything" switch-off (#737).
            ("start", _) if gitoodo_core::service_control::switched_off_here(service) => {
                gitoodo_core::service_control::resume_here(service)
                    .map(|()| vec![format!("{} started", service.arg())])
            }
            ("start", _) => service_install::start(service),
            ("stop", _) => service_install::stop(service),
            ("restart", _) => service_install::restart(service),
            (other, _) => Err(format!("unknown service action {other}")),
        }
    })
    .await
    .map_err(|e| error("start_failed", e.to_string()))?
    .map_err(|e| error("start_failed", e))?;
    // The classifier was (re)loaded: this action's own service, or reloaded beside the dispatcher.
    let classifier_loaded = if service == Service::Classifier {
        install || restarted || notes.iter().any(|n| n.ends_with("started"))
    } else {
        install
            && tokio::task::spawn_blocking(|| {
                service_install::registration(Service::Classifier) == Registration::Installed
            })
            .await
            .unwrap_or(false)
    };
    if classifier_loaded && !service_rpc::wait_until_reachable(SERVICE_WAIT, WAIT_STEP).await {
        return Err(error(
            "no_answer",
            "classifier: the service is registered but the classifier did not answer in time"
                .to_owned(),
        ));
    }
    // launchd accepts a start even when the process dies at once (wrong signature, bad config):
    // only an answering dispatcher counts as done.
    if service == Service::Dispatcher && brought_up && !dispatcher_answers().await {
        return Err(error(
            "no_answer",
            "dispatcher: the service is registered but the dispatcher did not answer in time"
                .to_owned(),
        ));
    }
    if install {
        // The freshly installed service CLI reads every token without a keychain step (#594).
        crate::service_access::spawn_grant(
            accounts.secrets(),
            state
                .snapshot()
                .accounts
                .iter()
                .map(|a| a.id.clone())
                .collect(),
        );
    }
    Ok(notes)
}

/// Whether the dispatcher answers within [`SERVICE_WAIT`].
async fn dispatcher_answers() -> bool {
    answers_within(SERVICE_WAIT, WAIT_STEP, || async {
        matches!(
            crate::dispatcher::dispatcher_status().await.state,
            crate::dispatcher::Availability::Running
        )
    })
    .await
}

/// Asks `probe` every `step` until it says yes or `wait` has passed.
async fn answers_within<F, Fut>(wait: Duration, step: Duration, mut probe: F) -> bool
where
    F: FnMut() -> Fut,
    Fut: std::future::Future<Output = bool>,
{
    let start = std::time::Instant::now();
    loop {
        if probe().await {
            return true;
        }
        if start.elapsed() >= wait {
            return false;
        }
        tokio::time::sleep(step).await;
    }
}

/// Restarts every registered background service so it picks up a new token grant or binary.
/// Blocking; services that are not registered are skipped, failures are returned as notes.
pub fn restart_registered() -> Vec<String> {
    if cfg!(feature = "store") {
        return Vec::new();
    }
    let mut notes = Vec::new();
    for service in Service::ALL {
        // A service the user switched off (#737) picks the change up when it starts again.
        if service_install::registration(service) != Registration::Installed
            || gitoodo_core::service_control::switched_off_here(service)
        {
            continue;
        }
        match service_install::restart(service) {
            Ok(done) => notes.extend(done),
            Err(err) => notes.push(format!("{} restart failed: {err}", service.arg())),
        }
    }
    notes
}

/// After an app update: when the installed service binary differs from the app's (other version
/// or, with the same version, other content, or another service helper or profile, #594), copies
/// the bundled CLI and helper again and re-registers and
/// restarts the registered services (#529). Blocking. Does nothing in the store build, without a
/// stable copy or when the copy already matches the bundled CLI. Returns whether it restarted a
/// service (the start dialog then waits for the new run, #1421).
pub fn refresh_outdated_services() -> bool {
    if cfg!(feature = "store") {
        return false;
    }
    // Services of the former identifier, stopped at start (#595): registered again first, so the
    // steps below find them under the new labels.
    if !cfg!(feature = "test-access")
        && let Ok(config) = gitoodo_core::paths::config_dir()
    {
        for note in gitoodo_core::identity_migration::adopt_pending(&config, cli().ok().as_deref())
        {
            tracing::info!(event = "identity_migration", note = %note, "services registered again");
        }
    }
    // The test build shares the labels with an installed release: it never moves or restarts
    // that release's services on its own (`gitoodo service install` from its bundle does).
    if !cfg!(feature = "test-access") && cli_install::bundle_program_here().is_some() {
        // Login items (macOS 13+): move old plist agents once, refresh the terminal copy, then
        // restart the login items when the update replaced the program they run (#594).
        for note in service_install::migrate_to_login_items() {
            tracing::info!(event = "login_items_migration", note = %note, "services moved");
        }
        refresh_cli_copy();
        let notes = service_install::refresh_login_items();
        for note in &notes {
            tracing::info!(event = "login_items_refresh", note = %note, "services restarted");
        }
        return !notes.is_empty();
    }
    let (path, version) = installed_cli();
    let Some(path) = path else { return false };
    let Ok(source) = cli() else { return false };
    let mismatch = matches!(
        cli_install::compare(gitoodo_core::version(), version.as_deref(), None),
        cli_install::VersionState::Mismatch
    );
    if !mismatch
        && !cli_install::differs(&source, std::path::Path::new(&path))
        && !cli_install::helper_differs(&source)
    {
        return false;
    }
    let Ok(binary) = cli_install::install_service(&source) else {
        return false;
    };
    let mut restarted = false;
    for service in Service::ALL {
        if service_install::registration(service) == Registration::Installed {
            restarted |= service_install::install(service, &binary.exe).is_ok();
        }
    }
    restarted
}

/// Replaces an outdated plain CLI copy for the terminal (login items do not run it).
fn refresh_cli_copy() {
    let (Some(path), version) = installed_cli() else {
        return;
    };
    let Ok(source) = cli() else { return };
    let mismatch = matches!(
        cli_install::compare(gitoodo_core::version(), version.as_deref(), None),
        cli_install::VersionState::Mismatch
    );
    if mismatch || cli_install::differs(&source, std::path::Path::new(&path)) {
        let _ = cli_install::install(&source);
    }
}

/// Opens System Settings › General › Login Items, where the user approves the services when
/// macOS asks for it (`SMAppService.Status.requiresApproval`, #594).
#[tauri::command]
pub fn open_login_items() -> Result<(), CmdError> {
    #[cfg(target_os = "macos")]
    {
        gitoodo_core::login_items::system::open_settings();
        Ok(())
    }
    #[cfg(not(target_os = "macos"))]
    {
        Err(error(
            "unsupported",
            "login items exist on macOS only".to_owned(),
        ))
    }
}

/// Opens a terminal window running `claude /login`, so an expired or missing Claude login is
/// renewed by the user in the CLI's own flow. Never an API key, never `claude -p`.
#[tauri::command]
pub fn claude_login() -> Result<(), CmdError> {
    open_login(AgentKind::ClaudeCode)
}

/// Opens a terminal window running `agent`'s own sign-in (`claude /login`, `codex login`): at a
/// usage limit the user signs in with another account there. The dispatcher sees the switch in
/// its next usage round, drops the old account's limit and resumes the workers paused at it
/// (#1274). Never an API key.
#[tauri::command]
pub fn agent_login(agent: AgentKind) -> Result<(), CmdError> {
    open_login(agent)
}

fn open_login(agent: AgentKind) -> Result<(), CmdError> {
    let command = sign_in_command(agent).ok_or_else(|| {
        error(
            "unsupported",
            format!("{} has no sign-in Gitoodo can open", agent.program()),
        )
    })?;
    let (program, args) = login_command(command);
    std::process::Command::new(program)
        .args(&args)
        .spawn()
        .map(|_| ())
        .map_err(|e| error("start_failed", format!("could not open a terminal: {e}")))
}

/// The command line of `agent`'s own sign-in, `None` for an agent Gitoodo does not open one for.
fn sign_in_command(agent: AgentKind) -> Option<&'static str> {
    match agent {
        AgentKind::ClaudeCode => Some("claude /login"),
        AgentKind::Codex => Some("codex login"),
        _ => None,
    }
}

/// Program and arguments that open a terminal running `command` on this system.
fn login_command(command: &str) -> (&'static str, Vec<String>) {
    if cfg!(target_os = "macos") {
        (
            "osascript",
            vec![
                "-e".to_owned(),
                "tell application \"Terminal\" to activate".to_owned(),
                "-e".to_owned(),
                format!("tell application \"Terminal\" to do script \"{command}\""),
            ],
        )
    } else if cfg!(windows) {
        (
            "cmd",
            ["/c", "start", "cmd", "/k", command]
                .map(str::to_owned)
                .to_vec(),
        )
    } else {
        let mut args = vec!["-e".to_owned()];
        args.extend(command.split(' ').map(str::to_owned));
        ("x-terminal-emulator", args)
    }
}

/// Uses existing repository labels for catalog roles: `mapping` is catalog label (as shown in
/// the activation preview) to existing label, an empty value restores the catalog name. Writes
/// only Gitoodo's own `orchestration.json`; the forge is not touched.
#[tauri::command]
pub fn setup_map_labels(
    state: State<'_, AppState>,
    mapping: BTreeMap<String, String>,
) -> Result<(), CmdError> {
    let _guard = CONFIG_WRITE
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let mut config = orchestration(&state)?;
    for (catalog, existing) in &mapping {
        let existing = Some(existing.as_str()).filter(|name| !name.is_empty());
        config
            .profile
            .map_label(catalog, existing)
            .map_err(CmdError::Store)?;
    }
    config.save(state.dir()).map_err(CmdError::Store)
}

/// Creates the catalog labels `repo` is missing (after the user confirmed the preview). Returns
/// how many were created.
#[tauri::command]
pub async fn setup_create_labels(
    accounts: State<'_, Accounts>,
    state: State<'_, AppState>,
    account: String,
    repo: String,
) -> Result<u32, CmdError> {
    let adapter = adapter_of(&accounts, &state, &account)?;
    let found = adapter
        .list_repos()
        .await
        .map_err(map_forge)?
        .into_iter()
        .find(|r| r.full_name == repo)
        .ok_or(CmdError::NotFound)?;
    let held: Vec<String> = adapter
        .repo_labels(&found)
        .await
        .map_err(map_forge)?
        .into_iter()
        .map(|l| l.spec.name)
        .collect();
    let profile = orchestration(&state)?.profile;
    let missing = activation_preview(&held, &profile).to_create;
    let mut created = 0;
    for spec in profile
        .catalog()
        .into_iter()
        .filter(|spec| missing.contains(&spec.name))
    {
        adapter
            .put_repo_label(&found, None, &spec)
            .await
            .map_err(map_forge)?;
        created += 1;
    }
    Ok(created)
}

/// Clones the active `repo` into the dispatcher's clone folder (#365). Only a missing clone is
/// created; anything already at that path is left alone (`clone_exists`). The token reaches the
/// one `git clone` child through `GIT_ASKPASS` (the CLI, like `gitoodo worker push`), so `origin`
/// stays the plain account URL and no file holds it.
#[tauri::command]
pub async fn setup_clone_repo(
    accounts: State<'_, Accounts>,
    state: State<'_, AppState>,
    account: String,
    repo: String,
) -> Result<(), CmdError> {
    let config = orchestration(&state)?;
    if !config
        .repos
        .iter()
        .any(|r| r.account_id == account && r.full_name == repo && r.state == RepoState::Active)
    {
        return Err(CmdError::NotFound);
    }
    let found = state
        .snapshot()
        .accounts
        .into_iter()
        .find(|a| a.id == account)
        .ok_or(CmdError::UnknownAccount)?;
    let dir = config
        .local_copy(&home(), &account, &found.base_url, &repo)
        .path;
    let (base, name, inspected) = (found.base_url.clone(), repo.clone(), dir.clone());
    let now = tokio::task::spawn_blocking(move || {
        repo_clone::decide(&repo_clone::inspect(&inspected), &base, &name)
    })
    .await
    .map_err(|e| error("clone_failed", e.to_string()))?;
    if now != CloneState::Missing {
        return Err(error(
            "clone_exists",
            format!("{} already holds something; left as it is", dir.display()),
        ));
    }
    let askpass = cli()?;
    let url =
        remote_url(&found.base_url, &repo).map_err(|e| error("clone_failed", e.to_string()))?;
    let token = accounts.token(&found).map_err(CmdError::ForgeFailure)?;
    let user = push_username(found.kind, &found.login);
    repo_clone::clone(&url, &dir, &user, &token, &askpass)
        .await
        .map_err(|e| error("clone_failed", e.to_string()))
}

/// The working copy of any repo of a known account (#430), active or not; changes nothing.
#[tauri::command]
pub async fn setup_local_copy(
    state: State<'_, AppState>,
    account: String,
    repo: String,
) -> Result<ActiveRepo, CmdError> {
    let config = orchestration(&state)?;
    #[cfg(feature = "test-access")]
    if crate::test_showcase::current().is_some() {
        return Ok(showcase_copy(&account, &repo));
    }
    let found = state
        .snapshot()
        .accounts
        .into_iter()
        .find(|a| a.id == account)
        .ok_or(CmdError::UnknownAccount)?;
    tokio::task::spawn_blocking(move || copy_of(&config, &home(), &account, &found.base_url, &repo))
        .await
        .map_err(|e| error("copy_failed", e.to_string()))
}

/// The folder of `repo`'s local copy when it is a clone of that repo (#569), else `no_copy`.
async fn ready_copy(
    state: &State<'_, AppState>,
    account: String,
    repo: String,
) -> Result<PathBuf, CmdError> {
    let copy = setup_local_copy(state.clone(), account, repo).await?;
    if copy.clone != CloneState::Ready {
        return Err(error(
            "no_copy",
            "the local copy is not a clone of this repository".to_owned(),
        ));
    }
    Ok(PathBuf::from(copy.clone_path))
}

/// State of the Gitoodo section in the `AGENTS.md` of `repo`'s local copy (#569); changes nothing.
#[tauri::command]
pub async fn setup_agents_md_status(
    state: State<'_, AppState>,
    account: String,
    repo: String,
) -> Result<crate::skill::AgentsMdState, CmdError> {
    let dir = ready_copy(&state, account, repo).await?;
    tokio::task::spawn_blocking(move || crate::skill::agents_status(&dir))
        .await
        .map_err(|e| error("copy_failed", e.to_string()))?
}

/// Writes the Gitoodo section into the `AGENTS.md` of `repo`'s local copy (#569). Only the marked
/// section is replaced; nothing is committed or pushed. Called only after the user asked for it.
#[tauri::command]
pub async fn setup_write_agents_md(
    state: State<'_, AppState>,
    account: String,
    repo: String,
) -> Result<(), CmdError> {
    let dir = ready_copy(&state, account, repo).await?;
    tokio::task::spawn_blocking(move || crate::skill::write_agents(&dir))
        .await
        .map_err(|e| error("copy_failed", e.to_string()))?
}

/// Sets or (empty or `None`) clears the explicit working copy of `repo` (#427). A path is checked
/// first (#592): a clone of this repo or a missing/empty folder (which the assistant then offers
/// to clone into) is saved; a folder holding something else is refused with `path_foreign`,
/// `path_no_origin` or `path_not_repo` and nothing is saved.
#[tauri::command]
pub async fn setup_set_local_path(
    state: State<'_, AppState>,
    account: String,
    repo: String,
    path: Option<String>,
) -> Result<(), CmdError> {
    let path = path.map(|p| p.trim().to_owned()).filter(|p| !p.is_empty());
    if let Some(chosen) = path.clone() {
        let base = state
            .snapshot()
            .accounts
            .into_iter()
            .find(|a| a.id == account)
            .ok_or(CmdError::UnknownAccount)?
            .base_url;
        let name = repo.clone();
        let found = tokio::task::spawn_blocking(move || {
            let dir =
                gitoodo_core::orchestration::dispatch::worktree::expand_home(&chosen, &home());
            repo_clone::decide(&repo_clone::inspect(&dir), &base, &name)
        })
        .await
        .map_err(|e| error("copy_failed", e.to_string()))?;
        let refused = match found {
            CloneState::Ready | CloneState::Missing => None,
            CloneState::Foreign { remote } => Some((
                "path_foreign",
                format!("the folder is a clone of another repository ({remote})"),
            )),
            CloneState::NoOrigin => Some((
                "path_no_origin",
                "the folder is a repository without origin".to_owned(),
            )),
            CloneState::NotRepo => Some((
                "path_not_repo",
                "the folder holds files but is no repository".to_owned(),
            )),
        };
        if let Some((reason, message)) = refused {
            return Err(error(reason, message));
        }
    }
    let _guard = CONFIG_WRITE
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let mut config = orchestration(&state)?;
    config.set_local_path(&account, &repo, path.as_deref());
    config.save(state.dir()).map_err(CmdError::Store)
}

/// Starts `gitoodo dispatcher` in the background unless one already answers, and waits until
/// its control socket does. It logs to `dispatcher.jsonl` in the log folder.
#[tauri::command]
pub async fn setup_start_dispatcher() -> Result<(), CmdError> {
    {
        static STARTING: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
        let _guard = STARTING.lock().await;
        let socket =
            gitoodo_core::dispatcher_rpc::socket_path().map_err(|e| error("start_failed", e))?;
        let reachable = || async {
            gitoodo_core::dispatcher_client::status(&socket)
                .await
                .is_ok()
        };
        if reachable().await {
            return Ok(());
        }
        let registered = !cfg!(feature = "store")
            && tokio::task::spawn_blocking(|| {
                service_install::registration(Service::Dispatcher) == Registration::Installed
            })
            .await
            .unwrap_or(false);
        if registered
            && tokio::task::spawn_blocking(|| {
                gitoodo_core::service_control::switched_off_here(Service::Dispatcher)
            })
            .await
            .unwrap_or(false)
        {
            // Switched off by the user (#737): stays off until the next app start.
            return Err(error(
                "services_off",
                "the background services are switched off".to_owned(),
            ));
        }
        if registered {
            // A registered service restarts on its own (#355); just ask the manager to start it.
            tokio::task::spawn_blocking(|| service_install::start(Service::Dispatcher))
                .await
                .map_err(|e| error("start_failed", e.to_string()))?
                .map_err(|e| error("start_failed", e))?;
        } else {
            let cli = cli()?;
            tracing::info!(cli = %cli.display(), "starting the dispatcher");
            service_rpc::spawn_dispatcher(&cli)
                .map_err(|e| error("start_failed", e.to_string()))?;
        }
        let start = std::time::Instant::now();
        while start.elapsed() < DISPATCHER_WAIT {
            if reachable().await {
                return Ok(());
            }
            tokio::time::sleep(WAIT_STEP).await;
        }
        Err(error(
            "start_failed",
            "the dispatcher was started but did not answer in time; see dispatcher.jsonl"
                .to_owned(),
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn claude_code_and_codex_open_their_own_sign_in_the_others_none() {
        assert_eq!(
            sign_in_command(AgentKind::ClaudeCode),
            Some("claude /login")
        );
        assert_eq!(sign_in_command(AgentKind::Codex), Some("codex login"));
        assert_eq!(sign_in_command(AgentKind::Gemini), None);
        assert_eq!(sign_in_command(AgentKind::Acp), None);
    }

    #[test]
    fn the_terminal_runs_the_whole_sign_in_command() {
        let (_, args) = login_command("codex login");
        let joined = args.join(" ");
        assert!(joined.contains("codex login"), "{joined}");
    }

    #[tokio::test]
    async fn a_service_that_never_answers_is_reported_after_the_wait() {
        let mut asked = 0;
        let answered = answers_within(Duration::from_millis(30), Duration::from_millis(5), || {
            asked += 1;
            async { false }
        })
        .await;
        assert!(!answered);
        assert!(asked > 1, "it asks again until the wait is over");
    }

    #[tokio::test]
    async fn a_service_that_answers_late_counts_as_started() {
        let mut asked = 0;
        let answered = answers_within(Duration::from_secs(5), Duration::from_millis(1), || {
            asked += 1;
            let now = asked;
            async move { now >= 3 }
        })
        .await;
        assert!(answered);
        assert_eq!(asked, 3);
    }
}
