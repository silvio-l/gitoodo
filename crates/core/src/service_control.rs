//! Stopping and resuming the background services as a whole (#737): what "Quit" does with them,
//! the real process state per service, and the commands that stop a service for real.
//!
//! A plain stop is not enough: launchd restarts a `KeepAlive` agent and loads it again at the
//! next login, systemd starts an enabled unit again at the next boot and the scheduled task runs
//! again at the next logon. "Stop" therefore also switches the service off in its service manager
//! until the app (or the user) switches it on again:
//!
//! * macOS: `launchctl disable gui/<uid>/<label>` (a persistent override, survives a login) and
//!   `launchctl bootout`; on again with `launchctl enable` and `launchctl bootstrap`.
//! * Linux: `systemctl --user disable --now <unit>`; on again with `enable --now`.
//! * Windows: `schtasks /Change /DISABLE` and `/End`; on again with `/ENABLE` and `/Run`.
//!
//! Store builds have no services: the App Store build's only login entry is the
//! app itself (`SMAppService.mainApp`), the MSIX build's the manifest's `StartupTask`; neither is
//! a background service, so quitting there never asks and touches neither.
//!
//! Everything that decides is pure and takes a [`Runner`], so the service control is tested
//! with a fake `launchctl`, `systemctl` and `schtasks`.

use crate::service_install::Service;
use crate::store::settings::AppMode;
use serde::{Deserialize, Serialize};

/// What "Quit" does with running background services; stored in the settings.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum QuitChoice {
    /// Ask every time (the default).
    #[default]
    Ask,
    /// Quit only the app; the services keep distributing and merging work.
    KeepRunning,
    /// Quit the app and stop the services until the next app start.
    StopAll,
}

/// What a quit request leads to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum QuitPlan {
    /// Nothing keeps running in the background, or the user chose to keep it running: quit.
    Exit,
    /// Show the choice.
    Ask,
    /// Stop the services, then quit.
    StopThenExit,
}

/// The quit decision: only running services make quitting a question.
#[must_use]
pub const fn quit_plan(choice: QuitChoice, services_running: bool) -> QuitPlan {
    if !services_running {
        return QuitPlan::Exit;
    }
    match choice {
        QuitChoice::Ask => QuitPlan::Ask,
        QuitChoice::KeepRunning => QuitPlan::Exit,
        QuitChoice::StopAll => QuitPlan::StopThenExit,
    }
}

/// Whether the background services belong to this setup: they do in orchestrator mode (#305).
///
/// The orchestrator's on/off switch is not read here: it is `paused` in the control state
/// (`crate::control`, #735), which the dispatcher reads before every round, so a switched-off
/// orchestrator dispatches and notifies nothing while its service still runs and answers the
/// status. Stopping the process for it would turn "off" into "not reachable".
#[must_use]
pub const fn services_wanted(mode: AppMode) -> bool {
    matches!(mode, AppMode::Orchestrator)
}

/// Real process state of one service in its service manager.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ProcessState {
    /// The process runs.
    Running,
    /// Not running right now; the service manager starts it again (crash, throttled restart).
    Restarting,
    /// Not running, but starts again at the next login (or by the app).
    Stopped,
    /// Stopped and switched off until the app or the user switches it on again.
    Off,
    /// Not registered with the service manager.
    NotInstalled,
    /// The service manager could not be asked.
    Unknown,
}

impl ProcessState {
    /// Whether something runs or comes back on its own: what "Quit" must ask about.
    #[must_use]
    pub const fn is_active(self) -> bool {
        matches!(self, Self::Running | Self::Restarting)
    }
}

/// One service with its process state, for the status window and the quit dialog.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ServiceProcess {
    pub service: Service,
    pub state: ProcessState,
    /// Process id while running, where the service manager names it.
    pub pid: Option<u32>,
}

/// The platform's service manager.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Platform {
    MacOs,
    Linux,
    Windows,
}

impl Platform {
    /// The service manager of this build, `None` where none is supported.
    #[must_use]
    pub const fn current() -> Option<Self> {
        if cfg!(target_os = "macos") {
            Some(Self::MacOs)
        } else if cfg!(target_os = "linux") {
            Some(Self::Linux)
        } else if cfg!(windows) {
            Some(Self::Windows)
        } else {
            None
        }
    }
}

/// Where a service is registered: the launchd domain (`gui/<uid>`) and the agent's plist path,
/// or (macOS 13+, `login_item`) a login item of the app, which loads by registering again
/// instead of from a plist ([`crate::login_items`]). Unused parts stay empty on the other
/// platforms.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Target {
    pub domain: String,
    pub plist: std::path::PathBuf,
    pub login_item: bool,
}

/// Result of one command.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Output {
    pub success: bool,
    pub stdout: String,
    pub stderr: String,
}

/// Runs a service manager command; injected so tests use a fake.
pub trait Runner {
    /// Runs `program` with `args`.
    ///
    /// # Errors
    /// The program could not be started.
    fn run(&self, program: &str, args: &[String]) -> std::io::Result<Output>;

    /// Registers the login item of `service` (`SMAppService.register()`), which loads and starts
    /// it and lifts a `launchctl disable`.
    ///
    /// # Errors
    /// Not possible here, or the framework refused (waiting for approval included).
    fn register_login_item(&self, service: Service) -> Result<(), String> {
        Err(format!(
            "the {} login item cannot be registered from here",
            service.arg()
        ))
    }
}

/// The real system commands.
#[derive(Debug, Clone, Copy, Default)]
pub struct SystemRunner;

impl Runner for SystemRunner {
    fn run(&self, program: &str, args: &[String]) -> std::io::Result<Output> {
        let out = std::process::Command::new(program)
            .args(args)
            .stdin(std::process::Stdio::null())
            .output()?;
        Ok(Output {
            success: out.status.success(),
            stdout: String::from_utf8_lossy(&out.stdout).into_owned(),
            stderr: String::from_utf8_lossy(&out.stderr).into_owned(),
        })
    }

    #[cfg(target_os = "macos")]
    fn register_login_item(&self, service: Service) -> Result<(), String> {
        crate::login_items::system::register(service).map_err(|e| e.to_string())
    }
}

/// One step of a stop or resume: the program, its arguments and whether a failure stops the run.
/// Tolerated steps cover "already stopped" and "already loaded"; the state read afterwards tells
/// whether the result is right.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Step {
    pub program: &'static str,
    pub args: Vec<String>,
    pub required: bool,
}

fn step(program: &'static str, args: &[&str], required: bool) -> Step {
    Step {
        program,
        args: args.iter().map(|a| (*a).to_owned()).collect(),
        required,
    }
}

/// The steps that stop `service` until it is switched on again.
#[must_use]
pub fn stop_steps(platform: Platform, service: Service, target: &Target) -> Vec<Step> {
    match platform {
        Platform::MacOs => {
            let id = format!("{}/{}", target.domain, service.label());
            vec![
                // Disabled first: launchd never loads or restarts a disabled label again.
                step("launchctl", &["disable", &id], true),
                // Not loaded is fine (exit 3 / 113).
                step("launchctl", &["bootout", &id], false),
            ]
        }
        Platform::Linux => vec![step(
            "systemctl",
            &["--user", "disable", "--now", service.unit()],
            true,
        )],
        Platform::Windows => vec![
            step(
                "schtasks",
                &["/Change", "/TN", service.task(), "/DISABLE"],
                true,
            ),
            // Not running is fine.
            step("schtasks", &["/End", "/TN", service.task()], false),
        ],
    }
}

/// The steps that switch `service` on again and start it.
#[must_use]
pub fn resume_steps(platform: Platform, service: Service, target: &Target) -> Vec<Step> {
    match platform {
        Platform::MacOs => {
            // Loading follows in [`resume`] through [`load_launchd`], which waits out a
            // teardown still in progress and retries launchd's transient refusals.
            let id = format!("{}/{}", target.domain, service.label());
            vec![step("launchctl", &["enable", &id], true)]
        }
        Platform::Linux => vec![step(
            "systemctl",
            &["--user", "enable", "--now", service.unit()],
            true,
        )],
        Platform::Windows => vec![
            step(
                "schtasks",
                &["/Change", "/TN", service.task(), "/ENABLE"],
                true,
            ),
            step("schtasks", &["/Run", "/TN", service.task()], true),
        ],
    }
}

fn run_steps(runner: &dyn Runner, steps: &[Step]) -> Result<(), String> {
    for step in steps {
        let result = runner.run(step.program, &step.args);
        let failure = match result {
            Ok(out) if out.success => None,
            Ok(out) => Some(out.stderr.trim().to_owned()),
            Err(err) => Some(err.to_string()),
        };
        if let Some(reason) = failure
            && step.required
        {
            return Err(format!(
                "{} {}: {reason}",
                step.program,
                step.args.first().map_or("", String::as_str)
            ));
        }
    }
    Ok(())
}

/// The commands that read a service's state: the state itself and, on macOS, the disabled list.
#[must_use]
pub fn state_steps(platform: Platform, service: Service, target: &Target) -> Vec<Step> {
    match platform {
        Platform::MacOs => vec![
            step(
                "launchctl",
                &["print", &format!("{}/{}", target.domain, service.label())],
                false,
            ),
            step("launchctl", &["print-disabled", &target.domain], false),
        ],
        Platform::Linux => vec![step(
            "systemctl",
            &[
                "--user",
                "show",
                "--property=ActiveState,SubState,MainPID,UnitFileState",
                service.unit(),
            ],
            false,
        )],
        Platform::Windows => vec![step(
            "schtasks",
            &["/Query", "/TN", service.task(), "/FO", "CSV", "/NH"],
            false,
        )],
    }
}

/// `launchctl print-disabled` lists `"label" => disabled` (older systems: `=> true`).
#[must_use]
pub fn launchd_disabled(print_disabled: &str, label: &str) -> bool {
    let quoted = format!("\"{label}\"");
    print_disabled.lines().any(|line| {
        let line = line.trim();
        line.starts_with(&quoted) && {
            let value = line.rsplit("=>").next().unwrap_or_default().trim();
            value == "disabled" || value == "true"
        }
    })
}

/// State of a loaded launchd agent from `launchctl print`. Our agents keep alive, so a loaded
/// agent that does not run is restarted by launchd.
#[must_use]
pub fn parse_launchd_print(print: &str) -> (ProcessState, Option<u32>) {
    let field = |name: &str| {
        print.lines().find_map(|line| {
            let (key, value) = line.trim().split_once(" = ")?;
            (key == name).then(|| value.trim().to_owned())
        })
    };
    let pid = field("pid").and_then(|p| p.parse().ok());
    match field("state").as_deref() {
        Some("running") => (ProcessState::Running, pid),
        _ => (ProcessState::Restarting, None),
    }
}

/// State from `systemctl --user show` (`Key=value` lines).
#[must_use]
pub fn parse_systemd_show(show: &str) -> (ProcessState, Option<u32>) {
    let field = |name: &str| {
        show.lines()
            .find_map(|line| {
                line.trim()
                    .strip_prefix(&format!("{name}="))
                    .map(str::to_owned)
            })
            .unwrap_or_default()
    };
    let pid = field("MainPID").parse().ok().filter(|p| *p != 0);
    let active = field("ActiveState");
    let sub = field("SubState");
    let file = field("UnitFileState");
    if file.is_empty() || file == "not-found" {
        return (ProcessState::NotInstalled, None);
    }
    match (active.as_str(), sub.as_str()) {
        ("active", "running") => (ProcessState::Running, pid),
        ("activating" | "reloading", _) | (_, "auto-restart") => (ProcessState::Restarting, None),
        _ if file == "disabled" => (ProcessState::Off, None),
        _ => (ProcessState::Stopped, None),
    }
}

/// State from `schtasks /Query /FO CSV /NH`: `"\Gitoodo\Daemon","N/A","Running"`. The status
/// word is localized on non-English Windows; unknown words read as unknown, never as running.
#[must_use]
pub fn parse_schtasks_query(query: &str) -> ProcessState {
    let Some(line) = query.lines().find(|l| !l.trim().is_empty()) else {
        return ProcessState::Unknown;
    };
    let status = line
        .rsplit(',')
        .next()
        .unwrap_or_default()
        .trim()
        .trim_matches('"');
    match status {
        "Running" => ProcessState::Running,
        "Queued" => ProcessState::Restarting,
        "Ready" => ProcessState::Stopped,
        "Disabled" => ProcessState::Off,
        _ => ProcessState::Unknown,
    }
}

/// Reads the real process state of a registered service.
#[must_use]
pub fn process_state(
    runner: &dyn Runner,
    platform: Platform,
    service: Service,
    target: &Target,
) -> ServiceProcess {
    let steps = state_steps(platform, service, target);
    let read = |i: usize| {
        steps
            .get(i)
            .and_then(|s| runner.run(s.program, &s.args).ok())
    };
    let (state, pid) = match platform {
        Platform::MacOs => match read(0) {
            Some(out) if out.success => parse_launchd_print(&out.stdout),
            // Not loaded: off when disabled, otherwise it loads again at the next login.
            Some(_) => match read(1) {
                Some(list) if list.success && launchd_disabled(&list.stdout, service.label()) => {
                    (ProcessState::Off, None)
                }
                Some(list) if list.success => (ProcessState::Stopped, None),
                _ => (ProcessState::Unknown, None),
            },
            None => (ProcessState::Unknown, None),
        },
        Platform::Linux => match read(0) {
            Some(out) if out.success => parse_systemd_show(&out.stdout),
            _ => (ProcessState::Unknown, None),
        },
        Platform::Windows => match read(0) {
            Some(out) if out.success => (parse_schtasks_query(&out.stdout), None),
            Some(_) => (ProcessState::NotInstalled, None),
            None => (ProcessState::Unknown, None),
        },
    };
    ServiceProcess {
        service,
        state,
        pid,
    }
}

/// Stops `service` until it is switched on again and checks that it is really gone.
///
/// # Errors
/// A required step failed, or the service still runs afterwards.
pub fn stop(
    runner: &dyn Runner,
    platform: Platform,
    service: Service,
    target: &Target,
) -> Result<(), String> {
    run_steps(runner, &stop_steps(platform, service, target))?;
    // `bootout`/`/End` return before the process has finished terminating (launchd sends
    // SIGTERM and waits for the exit), so give it a few seconds before calling it a failure.
    let gone = poll_until(
        STOP_SETTLE_CHECKS,
        STOP_SETTLE_PAUSE,
        &std::thread::sleep,
        || {
            !process_state(runner, platform, service, target)
                .state
                .is_active()
        },
    );
    if gone {
        Ok(())
    } else {
        Err(format!("the {} service still runs", service.arg()))
    }
}

/// Asks `done` up to `checks` times with `pause` (through `sleep`) in between; whether it ever
/// said yes. The one wait of the service control: a stopped process, a torn-down agent.
pub fn poll_until(
    checks: u32,
    pause: std::time::Duration,
    sleep: &dyn Fn(std::time::Duration),
    mut done: impl FnMut() -> bool,
) -> bool {
    for attempt in 0..checks {
        if done() {
            return true;
        }
        if attempt + 1 < checks {
            sleep(pause);
        }
    }
    false
}

/// How often [`stop`] looks whether the process is gone, and the pause between two looks
/// (together about 6 s).
const STOP_SETTLE_CHECKS: u32 = 25;
const STOP_SETTLE_PAUSE: std::time::Duration = if cfg!(test) {
    std::time::Duration::ZERO
} else {
    std::time::Duration::from_millis(250)
};

/// Switches `service` on again and starts it.
///
/// # Errors
/// A required step failed.
pub fn resume(
    runner: &dyn Runner,
    platform: Platform,
    service: Service,
    target: &Target,
) -> Result<(), String> {
    run_steps(runner, &resume_steps(platform, service, target))?;
    if platform == Platform::MacOs && target.login_item {
        // A login item has no plist launchctl could load: registering again loads it.
        runner.register_login_item(service)?;
    } else if platform == Platform::MacOs {
        load_launchd(
            runner,
            &Agent::of(service, target),
            Load::Start,
            &std::thread::sleep,
        )?;
    }
    Ok(())
}

/// One launchd agent: its domain (`gui/<uid>`), label and plist path.
#[derive(Debug, Clone, Copy)]
pub struct Agent<'a> {
    pub domain: &'a str,
    pub label: &'a str,
    pub plist: &'a std::path::Path,
}

impl<'a> Agent<'a> {
    #[must_use]
    pub fn of(service: Service, target: &'a Target) -> Self {
        Self {
            domain: &target.domain,
            label: service.label(),
            plist: &target.plist,
        }
    }

    fn id(&self) -> String {
        format!("{}/{}", self.domain, self.label)
    }
}

/// What [`load_launchd`] does with an agent that is already loaded from the same plist.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Load {
    /// Make sure it runs (`kickstart`); a running process stays.
    Start,
    /// Restart it on the current binary (`kickstart -k`).
    Restart,
    /// The plist changed: boot it out and load it again from the new file.
    Replace,
}

/// How [`load_launchd`] got the agent running.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Loaded {
    /// It was loaded already from the same plist and was (re)started in place.
    Kickstarted,
    /// It was bootstrapped; `attempts` counts the bootstrap calls (more than one after retries).
    Bootstrapped { attempts: u32 },
}

/// How long [`load_launchd`] waits for launchd to finish removing a booted-out agent
/// (100 looks, 100 ms apart: about 10 s).
const UNLOAD_CHECKS: u32 = 100;
const UNLOAD_PAUSE: std::time::Duration = std::time::Duration::from_millis(100);
/// Bootstrap attempts before a transient refusal counts as a failure.
pub const BOOTSTRAP_TRIES: u32 = 5;

/// Pause before bootstrap retry `attempt` (0 = after the first failure): 250 ms, doubling, at
/// most 2 s, so all retries together take under 4 s.
#[must_use]
pub fn bootstrap_backoff(attempt: u32) -> std::time::Duration {
    std::time::Duration::from_millis(250u64 << attempt.min(3))
}

/// launchctl's error number from its message (`Bootstrap failed: 5: Input/output error`).
#[must_use]
pub fn launchctl_error(stderr: &str) -> Option<i32> {
    stderr.lines().find_map(|line| {
        let (_, rest) = line.split_once("failed: ")?;
        rest.split(':').next()?.trim().parse().ok()
    })
}

/// launchd refusals that go away by themselves: 5 (`Input/output error`, e.g. the previous
/// instance is still being removed) and 37 (`Operation already in progress`).
#[must_use]
pub fn bootstrap_retryable(stderr: &str) -> bool {
    matches!(launchctl_error(stderr), Some(5 | 37))
}

/// `launchctl print` of a loaded agent; `None` when launchd does not know it (or could not be
/// asked).
fn launchd_print(runner: &dyn Runner, id: &str) -> Option<String> {
    let out = runner
        .run("launchctl", &["print".to_owned(), id.to_owned()])
        .ok()?;
    out.success.then_some(out.stdout)
}

/// The plist a loaded agent was bootstrapped from (`path = ...` in `launchctl print`).
#[must_use]
pub fn launchd_loaded_path(print: &str) -> Option<&str> {
    print
        .lines()
        .find_map(|line| line.trim().strip_prefix("path = "))
}

/// Waits until launchd no longer knows `id`: `bootout` returns while launchd still tears the
/// agent down, and a bootstrap in that window fails with error 5. `false` after about 10 s.
pub fn wait_until_unloaded(
    runner: &dyn Runner,
    id: &str,
    sleep: &dyn Fn(std::time::Duration),
) -> bool {
    poll_until(UNLOAD_CHECKS, UNLOAD_PAUSE, sleep, || {
        launchd_print(runner, id).is_none()
    })
}

/// Loads a launchd agent without racing launchd: an agent already loaded from the same plist is
/// kickstarted in place (idempotent); otherwise a loaded one is booted out, launchd's
/// asynchronous teardown is waited out, and the bootstrap is retried with backoff while launchd
/// refuses with 5 or 37. `sleep` is injected so the tests do not wait.
///
/// # Errors
/// The bootstrap failed for good: the last refusal, as launchctl worded it.
pub fn load_launchd(
    runner: &dyn Runner,
    agent: &Agent<'_>,
    load: Load,
    sleep: &dyn Fn(std::time::Duration),
) -> Result<Loaded, String> {
    let id = agent.id();
    let plist = agent.plist.display().to_string();
    let kickstart = |restart: bool| {
        let mut args = vec!["kickstart".to_owned()];
        if restart {
            args.push("-k".to_owned());
        }
        args.push(id.clone());
        runner.run("launchctl", &args).is_ok_and(|out| out.success)
    };
    let loaded_here = |print: &str| launchd_loaded_path(print) == Some(plist.as_str());
    if let Some(print) = launchd_print(runner, &id) {
        if loaded_here(&print) && load != Load::Replace && kickstart(load == Load::Restart) {
            return Ok(Loaded::Kickstarted);
        }
        // Another plist, a changed one, or an agent launchd cannot start: load it afresh.
        let _ = runner.run("launchctl", &["bootout".to_owned(), id.clone()]);
    }
    // Also after an earlier bootout (a stop, an uninstall): launchd may still be removing it.
    let _ = wait_until_unloaded(runner, &id, sleep);
    let args = [
        "bootstrap".to_owned(),
        agent.domain.to_owned(),
        plist.clone(),
    ];
    let mut last = String::new();
    for attempt in 0..BOOTSTRAP_TRIES {
        let reason = match runner.run("launchctl", &args) {
            Ok(out) if out.success => {
                return Ok(Loaded::Bootstrapped {
                    attempts: attempt + 1,
                });
            }
            Ok(out) => out.stderr.trim().to_owned(),
            Err(err) => return Err(format!("launchctl bootstrap: {err}")),
        };
        let retry = bootstrap_retryable(&reason);
        last = reason;
        if !retry {
            break;
        }
        if attempt + 1 < BOOTSTRAP_TRIES {
            sleep(bootstrap_backoff(attempt));
        }
    }
    // A concurrent load (the CLI, a second app) may have won: then the agent is there already.
    if launchd_print(runner, &id).is_some_and(|p| loaded_here(&p)) && kickstart(false) {
        return Ok(Loaded::Kickstarted);
    }
    Err(format!(
        "launchctl bootstrap {} {plist}: {last}",
        agent.domain
    ))
}

/// What the app does with one registered service when it starts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LaunchAction {
    Nothing,
    /// Switch it on again and start it (it was stopped, e.g. by "Quit everything").
    Resume,
}

/// At app start a stopped service comes back while the services belong to the setup
/// ([`services_wanted`]); whether the orchestrator then dispatches is the `paused` switch,
/// which the dispatcher itself follows. A running service is never stopped here.
#[must_use]
pub const fn launch_action(wanted: bool, state: ProcessState) -> LaunchAction {
    match (wanted, state) {
        (true, ProcessState::Stopped | ProcessState::Off) => LaunchAction::Resume,
        _ => LaunchAction::Nothing,
    }
}

/// Where `service` is registered on this machine.
#[must_use]
pub fn target_here(service: Service) -> Target {
    #[cfg(target_os = "macos")]
    {
        let plist = crate::service_install::plist_path(service).unwrap_or_default();
        Target {
            domain: crate::service_install::gui_domain(),
            login_item: !plist.is_file() && crate::login_items::system::app_here().is_some(),
            plist,
        }
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = service;
        Target::default()
    }
}

/// Process state of every service this platform supports; blocking (asks the service manager).
#[must_use]
pub fn processes() -> Vec<ServiceProcess> {
    use crate::service_install::{Registration, registration};
    Service::ALL
        .into_iter()
        .filter(|s| s.supported_here())
        .map(
            |service| match (registration(service), Platform::current()) {
                (Registration::Installed, Some(platform)) => {
                    process_state(&SystemRunner, platform, service, &target_here(service))
                }
                (Registration::Missing, _) => ServiceProcess {
                    service,
                    state: ProcessState::NotInstalled,
                    pid: None,
                },
                _ => ServiceProcess {
                    service,
                    state: ProcessState::Unknown,
                    pid: None,
                },
            },
        )
        .collect()
}

/// Whether the user switched `service` off ("Quit everything", "Stop services"). The app's
/// automatic starts (classifier on demand, dispatcher, restarts after a token grant) leave such a
/// service alone: only the next app start or an explicit "Start services" brings it back.
/// Blocking.
#[must_use]
pub fn switched_off_here(service: Service) -> bool {
    use crate::service_install::{Registration, registration};
    let Some(platform) = Platform::current() else {
        return false;
    };
    registration(service) == Registration::Installed
        && process_state(&SystemRunner, platform, service, &target_here(service)).state
            == ProcessState::Off
}

/// Switches `service` on again and starts it here; for an explicit start by the user.
///
/// # Errors
/// A required step failed, or the platform has no service manager.
pub fn resume_here(service: Service) -> Result<(), String> {
    let platform = Platform::current().ok_or_else(|| "no service manager here".to_owned())?;
    resume(&SystemRunner, platform, service, &target_here(service))
}

/// Whether any registered service runs or is about to restart.
#[must_use]
pub fn any_active(processes: &[ServiceProcess]) -> bool {
    processes.iter().any(|p| p.state.is_active())
}

/// Stops every registered service until the next app start; dispatcher first, so no new work
/// starts while the classifier goes down. Blocking.
///
/// # Errors
/// The first service that could not be stopped; the others are still attempted.
pub fn stop_all_here() -> Result<(), String> {
    let Some(platform) = Platform::current() else {
        return Ok(());
    };
    let mut first_error = None;
    for process in processes().into_iter().rev() {
        if matches!(
            process.state,
            ProcessState::NotInstalled | ProcessState::Off
        ) {
            continue;
        }
        let service = process.service;
        if let Err(err) = stop(&SystemRunner, platform, service, &target_here(service)) {
            first_error.get_or_insert(err);
        }
    }
    first_error.map_or(Ok(()), Err)
}

/// Brings stopped services back at app start (see [`launch_action`]). Blocking; returns one
/// note per change (or failure) for the log.
#[must_use]
pub fn apply_launch_here(wanted: bool) -> Vec<String> {
    let Some(platform) = Platform::current() else {
        return Vec::new();
    };
    let mut notes = Vec::new();
    for process in processes() {
        let service = process.service;
        let target = target_here(service);
        if launch_action(wanted, process.state) == LaunchAction::Nothing {
            continue;
        }
        notes.push(match resume(&SystemRunner, platform, service, &target) {
            Ok(()) => format!("{} resumed", service.arg()),
            Err(err) => format!("{} not resumed: {err}", service.arg()),
        });
    }
    notes
}

/// Switches every registered, stopped service on again and starts it. Blocking.
///
/// # Errors
/// The first service that could not be started.
pub fn resume_all_here() -> Result<(), String> {
    let Some(platform) = Platform::current() else {
        return Ok(());
    };
    let mut first_error = None;
    for process in processes() {
        if !matches!(process.state, ProcessState::Stopped | ProcessState::Off) {
            continue;
        }
        let service = process.service;
        if let Err(err) = resume(&SystemRunner, platform, service, &target_here(service)) {
            first_error.get_or_insert(err);
        }
    }
    first_error.map_or(Ok(()), Err)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;
    use std::collections::BTreeSet;

    #[test]
    fn quit_asks_only_while_services_run() {
        for choice in [
            QuitChoice::Ask,
            QuitChoice::KeepRunning,
            QuitChoice::StopAll,
        ] {
            assert_eq!(quit_plan(choice, false), QuitPlan::Exit, "{choice:?}");
        }
        assert_eq!(quit_plan(QuitChoice::Ask, true), QuitPlan::Ask);
        assert_eq!(quit_plan(QuitChoice::KeepRunning, true), QuitPlan::Exit);
        assert_eq!(quit_plan(QuitChoice::StopAll, true), QuitPlan::StopThenExit);
    }

    #[test]
    fn the_choice_is_stored_by_name_and_asks_by_default() {
        assert_eq!(QuitChoice::default(), QuitChoice::Ask);
        assert_eq!(
            serde_json::to_string(&QuitChoice::StopAll).unwrap(),
            "\"stop_all\""
        );
        let keep: QuitChoice = serde_json::from_str("\"keep_running\"").unwrap();
        assert_eq!(keep, QuitChoice::KeepRunning);
    }

    #[test]
    fn active_states_are_running_or_restarting() {
        assert!(ProcessState::Running.is_active());
        assert!(ProcessState::Restarting.is_active());
        for idle in [
            ProcessState::Stopped,
            ProcessState::Off,
            ProcessState::NotInstalled,
            ProcessState::Unknown,
        ] {
            assert!(!idle.is_active(), "{idle:?}");
        }
    }

    #[test]
    fn launch_brings_stopped_services_back_and_never_stops_one() {
        use LaunchAction::{Nothing, Resume};
        assert_eq!(launch_action(true, ProcessState::Off), Resume);
        assert_eq!(launch_action(true, ProcessState::Stopped), Resume);
        assert_eq!(launch_action(true, ProcessState::Running), Nothing);
        assert_eq!(launch_action(true, ProcessState::Restarting), Nothing);
        assert_eq!(launch_action(true, ProcessState::NotInstalled), Nothing);
        assert_eq!(launch_action(true, ProcessState::Unknown), Nothing);
        // Direct mode: whatever the user set up by hand stays as it is.
        for state in [
            ProcessState::Off,
            ProcessState::Running,
            ProcessState::Restarting,
        ] {
            assert_eq!(launch_action(false, state), Nothing);
        }
        assert!(services_wanted(AppMode::Orchestrator));
        assert!(!services_wanted(AppMode::Direct));
    }

    const PRINT_RUNNING: &str = "gui/501/de.gitoodo.app.dispatcher = {\n\
        \tactive count = 1\n\
        \tpath = /Users/x/Library/LaunchAgents/de.gitoodo.app.dispatcher.plist\n\
        \ttype = LaunchAgent\n\
        \tstate = running\n\
        \tprogram = /Users/x/Library/Application Support/de.gitoodo.app/bin/gitoodo\n\
        \tpid = 4711\n\
        \tlast exit code = (never exited)\n\
        }\n";

    const PRINT_WAITING: &str = "gui/501/de.gitoodo.app.daemon = {\n\
        \tstate = spawn scheduled\n\
        \tlast exit code = 1\n\
        }\n";

    #[test]
    fn launchd_print_tells_running_from_restarting() {
        assert_eq!(
            parse_launchd_print(PRINT_RUNNING),
            (ProcessState::Running, Some(4711))
        );
        assert_eq!(
            parse_launchd_print(PRINT_WAITING),
            (ProcessState::Restarting, None)
        );
        // Nested dictionaries also hold `state = ...` lines; only the agent's own counts first.
        assert_eq!(
            parse_launchd_print("x = {\n\tstate = not running\n}\n"),
            (ProcessState::Restarting, None)
        );
    }

    #[test]
    fn launchd_disabled_list_is_read_for_the_exact_label() {
        let list = "disabled services = {\n\
            \t\"de.gitoodo.app.dispatcher\" => disabled\n\
            \t\"de.gitoodo.app.daemon\" => enabled\n\
            \t\"com.example.other\" => true\n\
            }\n";
        assert!(launchd_disabled(list, "de.gitoodo.app.dispatcher"));
        assert!(!launchd_disabled(list, "de.gitoodo.app.daemon"));
        assert!(launchd_disabled(list, "com.example.other"));
        assert!(!launchd_disabled(list, "de.gitoodo.app"));
    }

    #[test]
    fn systemd_show_maps_every_state() {
        let show = |active: &str, sub: &str, file: &str| {
            format!("ActiveState={active}\nSubState={sub}\nMainPID=42\nUnitFileState={file}\n")
        };
        assert_eq!(
            parse_systemd_show(&show("active", "running", "enabled")),
            (ProcessState::Running, Some(42))
        );
        assert_eq!(
            parse_systemd_show(&show("activating", "auto-restart", "enabled")).0,
            ProcessState::Restarting
        );
        assert_eq!(
            parse_systemd_show(&show("inactive", "dead", "enabled")).0,
            ProcessState::Stopped
        );
        assert_eq!(
            parse_systemd_show(&show("inactive", "dead", "disabled")).0,
            ProcessState::Off
        );
        assert_eq!(
            parse_systemd_show(&show("failed", "failed", "disabled")).0,
            ProcessState::Off
        );
        assert_eq!(
            parse_systemd_show("ActiveState=inactive\nUnitFileState=\n").0,
            ProcessState::NotInstalled
        );
    }

    #[test]
    fn schtasks_query_maps_the_status_column() {
        assert_eq!(
            parse_schtasks_query("\"\\Gitoodo\\Daemon\",\"N/A\",\"Running\"\r\n"),
            ProcessState::Running
        );
        assert_eq!(
            parse_schtasks_query("\"\\Gitoodo\\Daemon\",\"N/A\",\"Ready\""),
            ProcessState::Stopped
        );
        assert_eq!(
            parse_schtasks_query("\"\\Gitoodo\\Daemon\",\"N/A\",\"Disabled\""),
            ProcessState::Off
        );
        assert_eq!(
            parse_schtasks_query("\"\\Gitoodo\\Daemon\",\"N/A\",\"Wird ausgeführt\""),
            ProcessState::Unknown
        );
        assert_eq!(parse_schtasks_query(""), ProcessState::Unknown);
    }

    /// A fake `launchctl` with launchd's behaviour: `disable` keeps a label from loading,
    /// `bootout` unloads (and the `KeepAlive` restart never comes), `bootstrap` loads and starts
    /// unless disabled.
    #[derive(Default)]
    struct FakeLaunchd {
        loaded: RefCell<BTreeSet<String>>,
        disabled: RefCell<BTreeSet<String>>,
        calls: RefCell<Vec<String>>,
        /// How many `print` calls still see a booted-out process running (launchd terminates
        /// it after `bootout` returns).
        slow_exit: std::cell::Cell<u32>,
        /// How many `print` calls launchd still spends removing a booted-out agent after
        /// `bootout` returned; a `bootstrap` in that window fails with 5 (the onboarding bug).
        teardown: std::cell::Cell<u32>,
        /// Set by `bootout` from `teardown`: `print` calls left until the agent is gone.
        removing: std::cell::Cell<u32>,
        /// Refusals the next `bootstrap` calls answer with, in order.
        refusals: RefCell<std::collections::VecDeque<&'static str>>,
    }

    impl FakeLaunchd {
        fn label_of(path: &str) -> String {
            std::path::Path::new(path)
                .file_stem()
                .map(|s| s.to_string_lossy().into_owned())
                .unwrap_or_default()
        }
    }

    fn ok(stdout: String) -> Output {
        Output {
            success: true,
            stdout,
            stderr: String::new(),
        }
    }

    fn fail(stderr: &str) -> Output {
        Output {
            success: false,
            stdout: String::new(),
            stderr: stderr.to_owned(),
        }
    }

    impl Runner for FakeLaunchd {
        fn run(&self, program: &str, args: &[String]) -> std::io::Result<Output> {
            assert_eq!(program, "launchctl");
            self.calls.borrow_mut().push(args.join(" "));
            let label = |id: &str| id.rsplit('/').next().unwrap_or_default().to_owned();
            let arg = |i: usize| args.get(i).map(String::as_str).unwrap_or_default();
            Ok(match arg(0) {
                "disable" => {
                    self.disabled.borrow_mut().insert(label(arg(1)));
                    ok(String::new())
                }
                "enable" => {
                    self.disabled.borrow_mut().remove(&label(arg(1)));
                    ok(String::new())
                }
                "bootout" => {
                    if self.loaded.borrow_mut().remove(&label(arg(1))) {
                        self.removing.set(self.teardown.get());
                        ok(String::new())
                    } else {
                        fail("Boot-out failed: 3: No such process")
                    }
                }
                "bootstrap" => {
                    let l = Self::label_of(arg(2));
                    if self.removing.get() > 0 {
                        fail("Bootstrap failed: 5: Input/output error")
                    } else if let Some(refusal) = self.refusals.borrow_mut().pop_front() {
                        fail(refusal)
                    } else if self.disabled.borrow().contains(&l) {
                        fail("Bootstrap failed: 119: Service is disabled")
                    } else if !self.loaded.borrow_mut().insert(l) {
                        fail("Bootstrap failed: 5: Input/output error")
                    } else {
                        ok(String::new())
                    }
                }
                "kickstart" => {
                    if self
                        .loaded
                        .borrow()
                        .contains(&label(args.last().map(String::as_str).unwrap_or_default()))
                    {
                        ok(String::new())
                    } else {
                        fail("Could not find service")
                    }
                }
                "print" => {
                    let lingering = self.slow_exit.get() > 0;
                    if lingering {
                        self.slow_exit.set(self.slow_exit.get() - 1);
                    }
                    let l = label(arg(1));
                    if self.removing.get() > 0 {
                        self.removing.set(self.removing.get() - 1);
                        ok("x = {\n\tstate = not running\n}\n".to_owned())
                    } else if lingering || self.loaded.borrow().contains(&l) {
                        ok(format!(
                            "x = {{\n\tpath = /Users/x/Library/LaunchAgents/{l}.plist\n\
                             \tstate = running\n\tpid = 99\n}}\n"
                        ))
                    } else {
                        fail("Could not find service in domain for user gui: 501")
                    }
                }
                "print-disabled" => {
                    let lines: String = self
                        .disabled
                        .borrow()
                        .iter()
                        .map(|l| format!("\t\"{l}\" => disabled\n"))
                        .collect();
                    ok(format!("disabled services = {{\n{lines}}}\n"))
                }
                other => fail(&format!("unknown subcommand {other}")),
            })
        }

        /// `SMAppService.register()` as measured on macOS 27: lifts the disable and loads the
        /// job; registering a loaded job changes nothing.
        fn register_login_item(&self, service: Service) -> Result<(), String> {
            self.calls
                .borrow_mut()
                .push(format!("register {}", service.label()));
            self.disabled.borrow_mut().remove(service.label());
            self.loaded.borrow_mut().insert(service.label().to_owned());
            Ok(())
        }
    }

    fn mac_target(service: Service) -> Target {
        Target {
            domain: "gui/501".to_owned(),
            plist: format!("/Users/x/Library/LaunchAgents/{}.plist", service.label()).into(),
            login_item: false,
        }
    }

    #[test]
    fn a_login_item_is_stopped_with_launchctl_and_resumed_by_registering() {
        let fake = FakeLaunchd::default();
        let svc = Service::Classifier;
        let target = Target {
            domain: "gui/501".to_owned(),
            plist: std::path::PathBuf::new(),
            login_item: true,
        };
        fake.register_login_item(svc).unwrap();
        stop(&fake, Platform::MacOs, svc, &target).unwrap();
        assert_eq!(
            process_state(&fake, Platform::MacOs, svc, &target).state,
            ProcessState::Off,
            "disabled and booted out, as a plist agent"
        );
        resume(&fake, Platform::MacOs, svc, &target).unwrap();
        assert_eq!(
            process_state(&fake, Platform::MacOs, svc, &target).state,
            ProcessState::Running
        );
        let calls = fake.calls.borrow();
        assert!(
            !calls.iter().any(|c| c.starts_with("bootstrap")),
            "no plist to bootstrap: {calls:?}"
        );
        assert!(calls.iter().any(|c| c == "register de.gitoodo.app.daemon"));
    }

    #[test]
    fn without_the_framework_a_login_item_cannot_be_resumed() {
        struct NoFramework;
        impl Runner for NoFramework {
            fn run(&self, _: &str, _: &[String]) -> std::io::Result<Output> {
                Ok(ok(String::new()))
            }
        }
        let target = Target {
            login_item: true,
            ..Target::default()
        };
        let err = resume(&NoFramework, Platform::MacOs, Service::Dispatcher, &target).unwrap_err();
        assert!(err.contains("dispatcher login item"), "{err}");
    }

    #[test]
    fn stopping_a_launchd_agent_disables_and_boots_it_out() {
        let fake = FakeLaunchd::default();
        let svc = Service::Dispatcher;
        let target = mac_target(svc);
        fake.loaded.borrow_mut().insert(svc.label().to_owned());
        let before = process_state(&fake, Platform::MacOs, svc, &target);
        assert_eq!(
            (before.state, before.pid),
            (ProcessState::Running, Some(99))
        );
        fake.calls.borrow_mut().clear();

        stop(&fake, Platform::MacOs, svc, &target).unwrap();
        assert_eq!(
            fake.calls.borrow()[..2],
            [
                "disable gui/501/de.gitoodo.app.dispatcher",
                "bootout gui/501/de.gitoodo.app.dispatcher"
            ]
        );
        assert_eq!(
            process_state(&fake, Platform::MacOs, svc, &target).state,
            ProcessState::Off
        );
        // A login (or KeepAlive) cannot bring it back while it is disabled.
        let plist = target.plist.display().to_string();
        let relogin = fake
            .run("launchctl", &["bootstrap".into(), "gui/501".into(), plist])
            .unwrap();
        assert!(!relogin.success);
    }

    #[test]
    fn stopping_waits_until_the_booted_out_process_is_gone() {
        let fake = FakeLaunchd::default();
        let svc = Service::Classifier;
        let target = mac_target(svc);
        fake.loaded.borrow_mut().insert(svc.label().to_owned());
        fake.slow_exit.set(2);
        stop(&fake, Platform::MacOs, svc, &target).unwrap();
        assert_eq!(
            process_state(&fake, Platform::MacOs, svc, &target).state,
            ProcessState::Off
        );
    }

    #[test]
    fn stopping_an_agent_that_is_not_loaded_is_fine() {
        let fake = FakeLaunchd::default();
        let svc = Service::Classifier;
        stop(&fake, Platform::MacOs, svc, &mac_target(svc)).unwrap();
        assert_eq!(
            process_state(&fake, Platform::MacOs, svc, &mac_target(svc)).state,
            ProcessState::Off
        );
    }

    #[test]
    fn resuming_enables_and_loads_the_agent_again() {
        let fake = FakeLaunchd::default();
        let svc = Service::Classifier;
        let target = mac_target(svc);
        fake.disabled.borrow_mut().insert(svc.label().to_owned());
        assert_eq!(
            process_state(&fake, Platform::MacOs, svc, &target).state,
            ProcessState::Off
        );
        resume(&fake, Platform::MacOs, svc, &target).unwrap();
        assert_eq!(
            process_state(&fake, Platform::MacOs, svc, &target).state,
            ProcessState::Running
        );
        // Resuming a running agent changes nothing and does not fail.
        resume(&fake, Platform::MacOs, svc, &target).unwrap();
        assert_eq!(
            process_state(&fake, Platform::MacOs, svc, &target).state,
            ProcessState::Running
        );
    }

    #[test]
    fn a_loaded_but_not_disabled_agent_reads_as_stopped() {
        let fake = FakeLaunchd::default();
        let svc = Service::Dispatcher;
        assert_eq!(
            process_state(&fake, Platform::MacOs, svc, &mac_target(svc)).state,
            ProcessState::Stopped
        );
    }

    /// Records the pauses instead of sleeping.
    #[derive(Default)]
    struct Pauses(RefCell<Vec<std::time::Duration>>);

    impl Pauses {
        fn sleep(&self) -> impl Fn(std::time::Duration) + '_ {
            |d| self.0.borrow_mut().push(d)
        }
        fn millis(&self) -> Vec<u128> {
            self.0
                .borrow()
                .iter()
                .map(std::time::Duration::as_millis)
                .collect()
        }
    }

    fn calls_starting(fake: &FakeLaunchd, verb: &str) -> usize {
        fake.calls
            .borrow()
            .iter()
            .filter(|c| c.starts_with(verb))
            .count()
    }

    #[test]
    fn launchctl_errors_are_read_by_number() {
        let eio = "Bootstrap failed: 5: Input/output error";
        assert_eq!(launchctl_error(eio), Some(5));
        assert!(bootstrap_retryable(eio));
        assert!(bootstrap_retryable(
            "Bootstrap failed: 37: Operation already in progress"
        ));
        assert!(!bootstrap_retryable(
            "Bootstrap failed: 119: Service is disabled"
        ));
        assert!(!bootstrap_retryable("something else entirely"));
        let waits: Vec<u128> = (0..5).map(|a| bootstrap_backoff(a).as_millis()).collect();
        assert_eq!(waits, [250, 500, 1000, 2000, 2000]);
    }

    #[test]
    fn reinstalling_waits_until_launchd_has_removed_the_old_agent() {
        // The onboarding failure: bootout returned, launchd was still "removing service" when
        // the bootstrap came, and the bootstrap failed with 5.
        let fake = FakeLaunchd::default();
        let svc = Service::Classifier;
        let target = mac_target(svc);
        fake.loaded.borrow_mut().insert(svc.label().to_owned());
        fake.teardown.set(3);
        let pauses = Pauses::default();
        let loaded = load_launchd(
            &fake,
            &Agent::of(svc, &target),
            Load::Replace,
            &pauses.sleep(),
        )
        .unwrap();
        assert_eq!(loaded, Loaded::Bootstrapped { attempts: 1 });
        let calls = fake.calls.borrow();
        let bootout = calls.iter().position(|c| c.starts_with("bootout")).unwrap();
        let bootstrap = calls
            .iter()
            .position(|c| c.starts_with("bootstrap"))
            .unwrap();
        // Three looks still see the teardown, the fourth sees it gone; only then the bootstrap.
        assert_eq!(bootstrap - bootout, 5, "{calls:?}");
        assert!(
            calls[bootout + 1..bootstrap]
                .iter()
                .all(|c| c.starts_with("print"))
        );
        assert_eq!(pauses.millis(), [100, 100, 100]);
        drop(calls);
        assert_eq!(
            process_state(&fake, Platform::MacOs, svc, &target).state,
            ProcessState::Running
        );
    }

    #[test]
    fn transient_bootstrap_refusals_are_retried_with_backoff() {
        let fake = FakeLaunchd::default();
        let svc = Service::Classifier;
        let target = mac_target(svc);
        fake.refusals.borrow_mut().extend([
            "Bootstrap failed: 5: Input/output error",
            "Bootstrap failed: 37: Operation already in progress",
            "Bootstrap failed: 5: Input/output error",
        ]);
        let pauses = Pauses::default();
        let loaded = load_launchd(
            &fake,
            &Agent::of(svc, &target),
            Load::Replace,
            &pauses.sleep(),
        )
        .unwrap();
        assert_eq!(loaded, Loaded::Bootstrapped { attempts: 4 });
        assert_eq!(pauses.millis(), [250, 500, 1000]);
    }

    #[test]
    fn bootstrap_gives_up_after_five_tries_and_keeps_launchctls_words() {
        let fake = FakeLaunchd::default();
        let svc = Service::Classifier;
        let target = mac_target(svc);
        fake.refusals
            .borrow_mut()
            .extend(["Bootstrap failed: 5: Input/output error"; 9]);
        let pauses = Pauses::default();
        let err = load_launchd(
            &fake,
            &Agent::of(svc, &target),
            Load::Replace,
            &pauses.sleep(),
        )
        .unwrap_err();
        assert_eq!(calls_starting(&fake, "bootstrap"), BOOTSTRAP_TRIES as usize);
        assert_eq!(pauses.millis(), [250, 500, 1000, 2000]);
        assert!(
            err.contains("Bootstrap failed: 5: Input/output error"),
            "{err}"
        );
        assert!(err.starts_with("launchctl bootstrap gui/501 "), "{err}");
    }

    #[test]
    fn a_lasting_refusal_is_not_retried() {
        let fake = FakeLaunchd::default();
        let svc = Service::Dispatcher;
        let target = mac_target(svc);
        fake.disabled.borrow_mut().insert(svc.label().to_owned());
        let pauses = Pauses::default();
        let err = load_launchd(
            &fake,
            &Agent::of(svc, &target),
            Load::Start,
            &pauses.sleep(),
        )
        .unwrap_err();
        assert!(err.contains("119"), "{err}");
        assert_eq!(calls_starting(&fake, "bootstrap"), 1);
        assert!(pauses.millis().is_empty());
    }

    #[test]
    fn an_agent_loaded_from_the_same_plist_is_kickstarted_not_reloaded() {
        let fake = FakeLaunchd::default();
        let svc = Service::Dispatcher;
        let target = mac_target(svc);
        fake.loaded.borrow_mut().insert(svc.label().to_owned());
        let pauses = Pauses::default();
        let agent = Agent::of(svc, &target);
        // Reinstall with an unchanged plist: restarted in place on the new binary.
        assert_eq!(
            load_launchd(&fake, &agent, Load::Restart, &pauses.sleep()),
            Ok(Loaded::Kickstarted)
        );
        // A start leaves a running process alone.
        assert_eq!(
            load_launchd(&fake, &agent, Load::Start, &pauses.sleep()),
            Ok(Loaded::Kickstarted)
        );
        assert_eq!(
            fake.calls
                .borrow()
                .iter()
                .filter(|c| c.starts_with("kickstart"))
                .cloned()
                .collect::<Vec<_>>(),
            [
                "kickstart -k gui/501/de.gitoodo.app.dispatcher",
                "kickstart gui/501/de.gitoodo.app.dispatcher"
            ]
        );
        assert_eq!(calls_starting(&fake, "bootout"), 0);
        assert_eq!(calls_starting(&fake, "bootstrap"), 0);
    }

    #[test]
    fn install_reinstall_reinstall_never_hits_the_teardown() {
        let fake = FakeLaunchd::default();
        let svc = Service::Classifier;
        let target = mac_target(svc);
        fake.teardown.set(4);
        let pauses = Pauses::default();
        let agent = Agent::of(svc, &target);
        for _ in 0..3 {
            load_launchd(&fake, &agent, Load::Replace, &pauses.sleep()).unwrap();
        }
        assert_eq!(
            calls_starting(&fake, "bootstrap"),
            3,
            "no bootstrap was refused"
        );
        assert_eq!(
            process_state(&fake, Platform::MacOs, svc, &target).state,
            ProcessState::Running
        );
    }

    #[test]
    fn poll_until_stops_at_the_first_yes_and_pauses_between_looks() {
        let pauses = Pauses::default();
        let mut looks = 0;
        let ms = std::time::Duration::from_millis(7);
        assert!(poll_until(5, ms, &pauses.sleep(), || {
            looks += 1;
            looks == 3
        }));
        assert_eq!(pauses.millis(), [7, 7]);
        let pauses = Pauses::default();
        assert!(!poll_until(3, ms, &pauses.sleep(), || false));
        assert_eq!(pauses.millis(), [7, 7], "no pause after the last look");
    }

    /// Records commands and answers each with the scripted output; for the other platforms.
    struct Script {
        answers: Vec<(String, Output)>,
        calls: RefCell<Vec<String>>,
    }

    impl Runner for Script {
        fn run(&self, program: &str, args: &[String]) -> std::io::Result<Output> {
            let line = format!("{program} {}", args.join(" "));
            self.calls.borrow_mut().push(line.clone());
            Ok(self
                .answers
                .iter()
                .find(|(prefix, _)| line.starts_with(prefix.as_str()))
                .map_or_else(|| ok(String::new()), |(_, out)| out.clone()))
        }
    }

    #[test]
    fn systemd_stop_disables_the_unit_until_resumed() {
        let script = Script {
            answers: vec![(
                "systemctl --user show".to_owned(),
                ok(
                    "ActiveState=inactive\nSubState=dead\nMainPID=0\nUnitFileState=disabled\n"
                        .to_owned(),
                ),
            )],
            calls: RefCell::default(),
        };
        let svc = Service::Dispatcher;
        stop(&script, Platform::Linux, svc, &Target::default()).unwrap();
        assert_eq!(
            script.calls.borrow()[0],
            "systemctl --user disable --now gitoodo-dispatcher.service"
        );
        resume(&script, Platform::Linux, svc, &Target::default()).unwrap();
        assert_eq!(
            script.calls.borrow().last().unwrap(),
            "systemctl --user enable --now gitoodo-dispatcher.service"
        );
    }

    #[test]
    fn a_unit_that_keeps_running_is_reported() {
        let script = Script {
            answers: vec![(
                "systemctl --user show".to_owned(),
                ok(
                    "ActiveState=active\nSubState=running\nMainPID=7\nUnitFileState=enabled\n"
                        .to_owned(),
                ),
            )],
            calls: RefCell::default(),
        };
        let err = stop(
            &script,
            Platform::Linux,
            Service::Classifier,
            &Target::default(),
        )
        .unwrap_err();
        assert!(err.contains("still runs"), "{err}");
    }

    #[test]
    fn windows_stop_disables_and_ends_the_task() {
        let script = Script {
            answers: vec![
                ("schtasks /End".to_owned(), fail("not running")),
                (
                    "schtasks /Query".to_owned(),
                    ok("\"\\Gitoodo\\Daemon\",\"N/A\",\"Disabled\"".to_owned()),
                ),
            ],
            calls: RefCell::default(),
        };
        let svc = Service::Classifier;
        stop(&script, Platform::Windows, svc, &Target::default()).unwrap();
        assert_eq!(
            script.calls.borrow()[..2],
            [
                "schtasks /Change /TN Gitoodo\\Daemon /DISABLE",
                "schtasks /End /TN Gitoodo\\Daemon"
            ]
        );
        resume(&script, Platform::Windows, svc, &Target::default()).unwrap();
        let calls = script.calls.borrow();
        assert_eq!(
            calls[calls.len() - 2..],
            [
                "schtasks /Change /TN Gitoodo\\Daemon /ENABLE",
                "schtasks /Run /TN Gitoodo\\Daemon"
            ]
        );
    }

    #[test]
    fn a_refused_required_step_is_an_error() {
        let script = Script {
            answers: vec![(
                "launchctl disable".to_owned(),
                fail("Operation not permitted"),
            )],
            calls: RefCell::default(),
        };
        let svc = Service::Dispatcher;
        let err = stop(&script, Platform::MacOs, svc, &mac_target(svc)).unwrap_err();
        assert!(err.contains("Operation not permitted"), "{err}");
        assert_eq!(
            script.calls.borrow().len(),
            1,
            "nothing runs after a refusal"
        );
    }
}
