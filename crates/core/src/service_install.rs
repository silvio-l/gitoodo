//! Background services (`gitoodo service install|uninstall|start|stop`, the app's setup
//! assistant): registers the classifier and the dispatcher with the system service manager of
//! the current user, restarted after a crash and started again after a reboot (#355).
//!
//! Linux: systemd user unit (plus lingering, so it runs without a login session).
//! macOS: launchd agent (`KeepAlive`). Windows: per-user scheduled task at logon with restart on
//! failure. The dispatcher needs Unix sockets, so it has no Windows service.
//!
//! Reloading must not race the service manager: launchd tears a booted-out agent down after
//! `bootout` returns, so loading goes through [`crate::service_control::load_launchd`] (wait
//! until gone, retry 5/37 with backoff, kickstart when already loaded); `schtasks /End` likewise
//! returns early, so `/Run` waits until the task stopped. `systemctl` waits for its stop and
//! start jobs by default, so systemd needs nothing extra.
//! TODO(#355): a Windows dispatcher service once the dispatcher control channel runs on named
//! pipes.

use std::path::{Path, PathBuf};
use std::process::Command;

/// A background service of the orchestrator.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Service {
    /// `gitoodo classifier`: the queue picture and read model.
    Classifier,
    /// `gitoodo dispatcher`: starts workers for ready issues.
    Dispatcher,
}

impl Service {
    /// Both services, classifier first.
    pub const ALL: [Self; 2] = [Self::Classifier, Self::Dispatcher];

    /// Name on the command line (`gitoodo <arg>`) and in `gitoodo service install <arg>`.
    #[must_use]
    pub const fn arg(self) -> &'static str {
        match self {
            Self::Classifier => "classifier",
            Self::Dispatcher => "dispatcher",
        }
    }

    /// Parses the command line name.
    #[must_use]
    pub fn from_arg(arg: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|s| s.arg() == arg)
    }

    /// launchd label.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Classifier => concat!(crate::app_identifier!(), ".daemon"),
            Self::Dispatcher => concat!(crate::app_identifier!(), ".dispatcher"),
        }
    }

    /// systemd user unit name.
    #[must_use]
    pub const fn unit(self) -> &'static str {
        match self {
            Self::Classifier => "gitoodo.service",
            Self::Dispatcher => "gitoodo-dispatcher.service",
        }
    }

    /// Windows scheduled task name.
    #[must_use]
    pub const fn task(self) -> &'static str {
        match self {
            Self::Classifier => "Gitoodo\\Daemon",
            Self::Dispatcher => "Gitoodo\\Dispatcher",
        }
    }

    /// Name of the stderr capture inside the log folder ([`crate::paths::log_dir`]). The service
    /// logs to `<service>.jsonl` itself; this file only takes bootstrap output and is kept small
    /// by the log budget ([`crate::logging::budget`]).
    #[must_use]
    pub const fn log_name(self) -> &'static str {
        match self {
            Self::Classifier => "classifier.stderr.log",
            Self::Dispatcher => "dispatcher.stderr.log",
        }
    }

    const fn description(self) -> &'static str {
        match self {
            Self::Classifier => "Gitoodo classifier (forge queue picture and read model)",
            Self::Dispatcher => "Gitoodo dispatcher (starts workers for ready issues)",
        }
    }

    /// Whether this platform can run the service.
    #[must_use]
    pub const fn supported_here(self) -> bool {
        match self {
            Self::Classifier => true,
            Self::Dispatcher => cfg!(unix),
        }
    }
}

/// systemd user unit for `exe <service>`.
#[must_use]
pub fn systemd_unit(service: Service, exe: &Path) -> String {
    // systemd expands `%` specifiers and splits on spaces; quote and escape the path.
    let exe = exe
        .display()
        .to_string()
        .replace('\\', "\\\\")
        .replace('"', "\\\"")
        .replace('%', "%%");
    let description = service.description();
    let arg = service.arg();
    let env = crate::service_rpc::SERVICE_ENV;
    // The dispatcher's workers run under their own hosts and outlive a restart or an update
    // of the service (#965): stopping it must not take its process group along.
    let kill_mode = if matches!(service, Service::Dispatcher) {
        "KillMode=process\n"
    } else {
        ""
    };
    format!(
        "[Unit]\n\
         Description={description}\n\
         After=network-online.target\n\
         Wants=network-online.target\n\
         \n\
         [Service]\n\
         Type=simple\n\
         Environment={env}=1\n\
         ExecStart=\"{exe}\" {arg}\n\
         Restart=always\n\
         RestartSec=5\n\
         {kill_mode}\
         \n\
         [Install]\n\
         WantedBy=default.target\n"
    )
}

fn xml_escape(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&apos;")
}

/// Sends this process's stderr to `<log dir>/<service>.stderr.log` ([`Service::log_name`]) when
/// the service manager asks for it ([`crate::login_items::STDERR_ENV`]): a login item's plist is
/// sealed in the bundle and cannot name a per-user `StandardErrorPath`. Without the variable, or
/// when the file cannot be opened, stderr stays as it is.
pub fn capture_stderr(service: Service) {
    #[cfg(target_os = "macos")]
    {
        if !std::env::var(crate::login_items::STDERR_ENV).is_ok_and(|v| v == "1") {
            return;
        }
        let Ok(dir) = crate::paths::log_dir() else {
            return;
        };
        if std::fs::create_dir_all(&dir).is_err() {
            return;
        }
        if let Ok(file) = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(dir.join(service.log_name()))
        {
            let _ = nix::unistd::dup2_stderr(&file);
        }
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = service;
    }
}

/// launchd agent for `exe <service>`.
#[must_use]
pub fn launchd_plist(service: Service, exe: &Path, log: &Path) -> String {
    let exe = xml_escape(&exe.display().to_string());
    let log = xml_escape(&log.display().to_string());
    let label = service.label();
    let arg = service.arg();
    let env = crate::service_rpc::SERVICE_ENV;
    // The dispatcher's workers run under their own hosts and outlive a restart or an update
    // of the service (#965): stopping it must not take its process group along.
    let abandon = if matches!(service, Service::Dispatcher) {
        "\n  <key>AbandonProcessGroup</key><true/>"
    } else {
        ""
    };
    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>Label</key><string>{label}</string>
  <key>ProgramArguments</key>
  <array><string>{exe}</string><string>{arg}</string></array>
  <key>RunAtLoad</key><true/>
  <key>KeepAlive</key><true/>
  <key>ThrottleInterval</key><integer>5</integer>
  <key>ProcessType</key><string>Background</string>{abandon}
  <key>EnvironmentVariables</key>
  <dict><key>{env}</key><string>1</string></dict>
  <key>StandardErrorPath</key><string>{log}</string>
</dict>
</plist>
"#
    )
}

/// Task Scheduler definition for `exe <service> --service`: starts at logon of `user`, restarts
/// on failure. Task Scheduler sets no environment and redirects nothing, so the flag stands in
/// for [`crate::service_rpc::SERVICE_ENV`] and tells the service to write its own standard error
/// into `<service>.stderr.log` (#749). A per-user task at least privilege needs no admin rights.
#[must_use]
pub fn windows_task(service: Service, exe: &Path, user: &str) -> String {
    let exe = xml_escape(&exe.display().to_string());
    let user = xml_escape(user);
    let description = service.description();
    let arg = format!("{} {}", service.arg(), crate::service_rpc::SERVICE_FLAG);
    format!(
        r#"<?xml version="1.0" encoding="UTF-16"?>
<Task version="1.2" xmlns="http://schemas.microsoft.com/windows/2004/02/mit/task">
  <RegistrationInfo><Description>{description}</Description></RegistrationInfo>
  <Triggers><LogonTrigger><Enabled>true</Enabled><UserId>{user}</UserId></LogonTrigger></Triggers>
  <Principals><Principal id="Author"><UserId>{user}</UserId><LogonType>InteractiveToken</LogonType><RunLevel>LeastPrivilege</RunLevel></Principal></Principals>
  <Settings>
    <MultipleInstancesPolicy>IgnoreNew</MultipleInstancesPolicy>
    <DisallowStartIfOnBatteries>false</DisallowStartIfOnBatteries>
    <StopIfGoingOnBatteries>false</StopIfGoingOnBatteries>
    <ExecutionTimeLimit>PT0S</ExecutionTimeLimit>
    <RestartOnFailure><Interval>PT1M</Interval><Count>999</Count></RestartOnFailure>
    <Hidden>true</Hidden>
  </Settings>
  <Actions Context="Author"><Exec><Command>{exe}</Command><Arguments>{arg}</Arguments></Exec></Actions>
</Task>
"#
    )
}

fn run(program: &str, args: &[&str]) -> Result<(), String> {
    let output = Command::new(program)
        .args(args)
        .output()
        .map_err(|e| format!("{program}: {e}"))?;
    if output.status.success() {
        Ok(())
    } else {
        Err(format!(
            "{program} {}: {}",
            args.join(" "),
            String::from_utf8_lossy(&output.stderr).trim()
        ))
    }
}

#[cfg(target_os = "macos")]
fn home() -> Result<PathBuf, String> {
    std::env::var_os("HOME")
        .filter(|h| !h.is_empty())
        .map(PathBuf::from)
        .ok_or_else(|| "HOME is not set".to_owned())
}

/// The `gitoodo` CLI the service runs, without symlinks, so the definition survives a relinked PATH.
fn resolved(exe: &Path) -> PathBuf {
    std::fs::canonicalize(exe).unwrap_or_else(|_| exe.to_path_buf())
}

fn write_file(path: &Path, content: &[u8]) -> Result<(), String> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    }
    std::fs::write(path, content).map_err(|e| format!("{}: {e}", path.display()))
}

#[cfg(unix)]
fn remove_file(path: &Path) -> Result<(), String> {
    match std::fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(format!("{}: {e}", path.display())),
    }
}

#[cfg(not(any(target_os = "linux", target_os = "macos")))]
fn unsupported(service: Service) -> String {
    format!(
        "the {} service is not supported on this platform",
        service.arg()
    )
}

/// `launchctl` arguments that kill and restart a loaded agent even when it hangs (`kickstart -k`).
#[must_use]
pub fn launchd_restart_args(domain: &str, service: Service) -> Vec<String> {
    vec![
        "kickstart".to_owned(),
        "-k".to_owned(),
        format!("{domain}/{}", service.label()),
    ]
}

/// `systemctl` arguments that restart the user unit (stops a hung process, then starts it).
#[must_use]
pub fn systemd_restart_args(service: Service) -> Vec<String> {
    vec![
        "--user".to_owned(),
        "restart".to_owned(),
        service.unit().to_owned(),
    ]
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
fn run_owned(program: &str, args: &[String]) -> Result<(), String> {
    let borrowed: Vec<&str> = args.iter().map(String::as_str).collect();
    run(program, &borrowed)
}

/// What `install` / `uninstall` did, one line each, plus warnings.
pub type Notes = Vec<String>;

/// Whether the service is registered with the service manager.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Registration {
    Installed,
    Missing,
    /// No known service manager on this platform.
    Unsupported,
}

/// Folder of the systemd user units: `$XDG_CONFIG_HOME/systemd/user` or `~/.config/systemd/user`.
///
/// # Errors
/// Neither `XDG_CONFIG_HOME` nor `HOME` is set.
pub fn systemd_user_dir() -> Result<PathBuf, String> {
    let base = match std::env::var_os("XDG_CONFIG_HOME").filter(|v| !v.is_empty()) {
        Some(dir) => PathBuf::from(dir),
        None => std::env::var_os("HOME")
            .filter(|h| !h.is_empty())
            .map(PathBuf::from)
            .ok_or_else(|| "HOME is not set".to_owned())?
            .join(".config"),
    };
    Ok(base.join("systemd").join("user"))
}

#[cfg(target_os = "linux")]
fn unit_path(service: Service) -> Result<PathBuf, String> {
    Ok(systemd_user_dir()?.join(service.unit()))
}

/// Registers and starts the service.
///
/// # Errors
/// Writing the definition or calling the service manager failed.
#[cfg(target_os = "linux")]
pub fn install(service: Service, exe: &Path) -> Result<Notes, String> {
    let path = unit_path(service)?;
    write_file(&path, systemd_unit(service, &resolved(exe)).as_bytes())?;
    let unit = service.unit();
    run("systemctl", &["--user", "daemon-reload"])?;
    run("systemctl", &["--user", "enable", unit])?;
    run("systemctl", &["--user", "restart", unit])?;
    let mut notes = vec![format!(
        "systemd user unit {} enabled and started",
        path.display()
    )];
    if let Err(err) = run("loginctl", &["enable-linger"]) {
        notes.push(format!(
            "warning: lingering not enabled, the service starts only with a login session ({err})"
        ));
    }
    Ok(notes)
}

/// Stops and removes the service registration.
///
/// # Errors
/// Removing the definition failed.
#[cfg(target_os = "linux")]
pub fn uninstall(service: Service) -> Result<Notes, String> {
    let path = unit_path(service)?;
    let mut notes = Vec::new();
    if let Err(err) = run("systemctl", &["--user", "disable", "--now", service.unit()]) {
        notes.push(format!("warning: {err}"));
    }
    remove_file(&path)?;
    run("systemctl", &["--user", "daemon-reload"])?;
    notes.push(format!("systemd user unit {} removed", path.display()));
    Ok(notes)
}

/// Starts the registered service.
///
/// # Errors
/// The service manager refused.
#[cfg(target_os = "linux")]
pub fn start(service: Service) -> Result<Notes, String> {
    run("systemctl", &["--user", "start", service.unit()])?;
    Ok(vec![format!("{} started", service.unit())])
}

/// Stops the service until the next start (it stays registered).
///
/// # Errors
/// The service manager refused.
#[cfg(target_os = "linux")]
pub fn stop(service: Service) -> Result<Notes, String> {
    run("systemctl", &["--user", "stop", service.unit()])?;
    Ok(vec![format!("{} stopped", service.unit())])
}

/// Restarts the service for real: a hung process is stopped and started again.
///
/// # Errors
/// The service manager refused.
#[cfg(target_os = "linux")]
pub fn restart(service: Service) -> Result<Notes, String> {
    run_owned("systemctl", &systemd_restart_args(service))?;
    Ok(vec![format!("{} restarted", service.unit())])
}

/// Whether the unit file exists (the service manager owns whether it runs).
#[cfg(target_os = "linux")]
#[must_use]
pub fn registration(service: Service) -> Registration {
    match unit_path(service) {
        Ok(path) if path.is_file() => Registration::Installed,
        _ => Registration::Missing,
    }
}

/// Path of the old launchd agent definition (`~/Library/LaunchAgents/<label>.plist`): the
/// `launchctl` way, still used where login items are not possible (see [`crate::login_items`]).
///
/// # Errors
/// `HOME` is not set.
#[cfg(target_os = "macos")]
pub fn plist_path(service: Service) -> Result<PathBuf, String> {
    Ok(home()?
        .join("Library")
        .join("LaunchAgents")
        .join(format!("{}.plist", service.label())))
}

/// The launchd domain of the logged-in user (`gui/<uid>`).
#[cfg(target_os = "macos")]
#[must_use]
pub fn gui_domain() -> String {
    format!("gui/{}", nix::unistd::getuid())
}

#[cfg(target_os = "macos")]
fn job_id(service: Service) -> String {
    format!("{}/{}", gui_domain(), service.label())
}

/// Loads the agent from its plist through [`crate::service_control::load_launchd`]: kickstarts
/// one that is loaded already, otherwise waits out a teardown still in progress and retries
/// launchd's transient refusals (a bootstrap right after a bootout failed with error 5).
#[cfg(target_os = "macos")]
fn load(
    service: Service,
    how: crate::service_control::Load,
) -> Result<crate::service_control::Loaded, String> {
    use crate::service_control::{Agent, SystemRunner, load_launchd};
    let plist = plist_path(service)?;
    let domain = gui_domain();
    let agent = Agent {
        domain: &domain,
        label: service.label(),
        plist: &plist,
    };
    load_launchd(&SystemRunner, &agent, how, &std::thread::sleep)
}

#[cfg(target_os = "macos")]
fn bootout(service: Service) -> Result<(), String> {
    run("launchctl", &["bootout", &job_id(service)])
}

/// `launchctl print` of the job, `None` when launchd does not know it.
#[cfg(target_os = "macos")]
fn job_print(service: Service) -> Option<String> {
    let out = Command::new("launchctl")
        .args(["print", &job_id(service)])
        .stdin(std::process::Stdio::null())
        .output()
        .ok()?;
    out.status
        .success()
        .then(|| String::from_utf8_lossy(&out.stdout).into_owned())
}

/// Whether launchd runs the label as a login item of an app (seen from a process that cannot
/// ask the framework itself: the stable CLI copy, a dev build, the helper).
#[cfg(target_os = "macos")]
fn managed_job(service: Service) -> bool {
    job_print(service)
        .is_some_and(|print| crate::login_items::managed_by_service_management(&print))
}

#[cfg(target_os = "macos")]
fn legacy_plist(service: Service) -> bool {
    plist_path(service).is_ok_and(|path| path.is_file())
}

/// The framework's status of the login item, when this process runs from an app bundle that
/// ships the agents (`None` otherwise; see [`crate::login_items::system::app_here`]).
#[cfg(target_os = "macos")]
#[must_use]
pub fn login_item_status(service: Service) -> Option<crate::login_items::AgentStatus> {
    crate::login_items::system::app_here().map(|_| crate::login_items::system::status(service))
}

/// The answer when a CLI outside the app is asked to change a login item it cannot reach.
#[cfg(target_os = "macos")]
const MANAGED_BY_APP: &str = "this service is a login item of the Gitoodo app; manage it in \
    Gitoodo (Settings › Setup) or with the gitoodo command inside the app \
    (Gitoodo.app/Contents/MacOS/gitoodo service …)";

/// Registers the old way: a plist in `~/Library/LaunchAgents` running `exe`. Idempotent: an
/// agent already loaded from the same plist is restarted in place (on the freshly copied CLI)
/// instead of being booted out and loaded again.
#[cfg(target_os = "macos")]
fn install_launch_agent(service: Service, exe: &Path) -> Result<Notes, String> {
    use crate::service_control::{Load, Loaded};
    let path = plist_path(service)?;
    let log_dir = crate::paths::log_dir().map_err(|e| e.to_string())?;
    std::fs::create_dir_all(&log_dir).map_err(|e| format!("{}: {e}", log_dir.display()))?;
    let log = log_dir.join(service.log_name());
    let plist = launchd_plist(service, &resolved(exe), &log);
    let unchanged = std::fs::read_to_string(&path).is_ok_and(|old| old == plist);
    write_file(&path, plist.as_bytes())?;
    // Installing is a deliberate switch-on: lift a "Quit everything" disable (#737).
    let _ = run("launchctl", &["enable", &job_id(service)]);
    let how = if unchanged {
        Load::Restart
    } else {
        Load::Replace
    };
    Ok(vec![match load(service, how)? {
        Loaded::Kickstarted => format!("launchd agent {} restarted", path.display()),
        Loaded::Bootstrapped { attempts: 1 } => {
            format!("launchd agent {} loaded", path.display())
        }
        Loaded::Bootstrapped { attempts } => format!(
            "launchd agent {} loaded (after {attempts} attempts)",
            path.display()
        ),
    }])
}

/// Boots out an old plist agent of `service`, waits until launchd removed it (the login item has
/// the same label) and deletes the plist. Returns the plist's content for a rollback, `None`
/// when there was none.
#[cfg(target_os = "macos")]
fn retire_launch_agent(service: Service) -> Result<Option<String>, String> {
    use crate::service_control::{SystemRunner, wait_until_unloaded};
    let path = plist_path(service)?;
    let Ok(content) = std::fs::read_to_string(&path) else {
        return Ok(None);
    };
    let _ = bootout(service);
    let _ = wait_until_unloaded(&SystemRunner, &job_id(service), &std::thread::sleep);
    remove_file(&path)?;
    Ok(Some(content))
}

/// Puts a retired plist back and loads it again (a login item could not be registered).
#[cfg(target_os = "macos")]
fn restore_launch_agent(service: Service, content: &str) -> Result<(), String> {
    write_file(&plist_path(service)?, content.as_bytes())?;
    load(service, crate::service_control::Load::Start).map(|_| ())
}

/// Whether the job runs, checked a few times (launchd starts it asynchronously), and still runs
/// with the same process a moment later: a program launchd refuses (code signature) shows up as
/// running for an instant on every spawn attempt.
#[cfg(target_os = "macos")]
fn runs_soon(service: Service) -> bool {
    use crate::service_control::{Platform, ProcessState, SystemRunner, poll_until, process_state};
    let pid = || {
        let process = process_state(
            &SystemRunner,
            Platform::MacOs,
            service,
            &crate::service_control::target_here(service),
        );
        (process.state == ProcessState::Running)
            .then_some(process.pid)
            .flatten()
    };
    let mut first = None;
    poll_until(
        12,
        std::time::Duration::from_millis(250),
        &std::thread::sleep,
        || {
            first = pid();
            first.is_some()
        },
    ) && {
        std::thread::sleep(std::time::Duration::from_millis(1500));
        first.is_some() && pid() == first
    }
}

/// Restarts a registered login item on the program now in the bundle. launchd ties a
/// registration to the signature it saw; when it refuses the new program (an ad hoc rebuild, an
/// app moved elsewhere), registering afresh records the current one.
#[cfg(target_os = "macos")]
fn restart_login_item(service: Service) -> Result<Notes, String> {
    use crate::login_items::system::{register, unregister};
    if run("launchctl", &["kickstart", "-k", &job_id(service)]).is_ok() && runs_soon(service) {
        return Ok(vec![format!("{} restarted", service.label())]);
    }
    unregister(service)?;
    let _ = crate::service_control::wait_until_unloaded(
        &crate::service_control::SystemRunner,
        &job_id(service),
        &std::thread::sleep,
    );
    register(service).map_err(|e| e.to_string())?;
    Ok(vec![if runs_soon(service) {
        format!(
            "login item {} registered again and started",
            service.label()
        )
    } else {
        format!(
            "warning: login item {} registered again but not running yet",
            service.label()
        )
    }])
}

/// Why a login item could not be installed.
#[cfg(target_os = "macos")]
enum LoginItemError {
    /// This build cannot use login items: the `launchctl` way takes over.
    Unusable(String),
    Failed(String),
}

#[cfg(target_os = "macos")]
fn install_login_item(service: Service) -> Result<Notes, LoginItemError> {
    use crate::login_items::system::{RegisterError, register};
    let mut notes = Vec::new();
    let old = retire_launch_agent(service).map_err(LoginItemError::Failed)?;
    if old.is_some() {
        notes.push(format!(
            "old launchd agent {} removed",
            plist_path(service).unwrap_or_default().display()
        ));
    }
    let was_loaded = job_print(service).is_some();
    match register(service) {
        Ok(()) => {}
        // Registered, but macOS runs it only once the user allows it: the old agent stays gone
        // (the same switch under Login Items governs it), the setup shows the way there.
        Err(RegisterError::NeedsApproval) => {
            return Err(LoginItemError::Failed(
                crate::login_items::APPROVAL_NEEDED.to_owned(),
            ));
        }
        Err(RegisterError::Unusable(text)) => {
            if let Some(content) = &old {
                let _ = restore_launch_agent(service, content);
            }
            return Err(LoginItemError::Unusable(text));
        }
        Err(RegisterError::Failed(text)) => {
            // Keep the services running the old way until the next attempt.
            if let Some(content) = &old {
                let _ = restore_launch_agent(service, content);
            }
            return Err(LoginItemError::Failed(text));
        }
    }
    notes.push(format!(
        "login item {} registered (System Settings › General › Login Items)",
        service.label()
    ));
    if was_loaded {
        // A reinstall or an update: run the program now in the bundle.
        notes.extend(restart_login_item(service).map_err(LoginItemError::Failed)?);
    } else if runs_soon(service) {
        notes.push(format!("{} started", service.label()));
    } else {
        notes.extend(restart_login_item(service).map_err(LoginItemError::Failed)?);
    }
    record_program();
    Ok(notes)
}

/// Remembers which program file the login items were started on ([`crate::login_items::restart_needed`]).
#[cfg(target_os = "macos")]
fn record_program() {
    if let (Ok(stamp), Some(program)) = (
        crate::login_items::stamp_path(),
        crate::cli_install::service_exe(),
    ) && let Some(print) = crate::login_items::program_fingerprint(&program)
    {
        let _ = write_file(&stamp, print.as_bytes());
    }
}

/// Registers and starts the service. From an app that ships the agents (macOS 13+): as a login
/// item of the app, running the program inside the bundle (`exe` is not used then); an old plist
/// agent of the service is removed first. Otherwise, or when this build cannot use login items:
/// a plist agent in `~/Library/LaunchAgents` running `exe`.
///
/// # Errors
/// Writing the definition, the framework or `launchctl` failed; the login item waits for the
/// user's approval ([`crate::login_items::APPROVAL_NEEDED`]); a CLI outside the app was asked
/// to replace the app's login item.
#[cfg(target_os = "macos")]
pub fn install(service: Service, exe: &Path) -> Result<Notes, String> {
    if crate::login_items::system::app_here().is_some() {
        return match install_login_item(service) {
            Ok(notes) => Ok(notes),
            Err(LoginItemError::Failed(text)) => Err(text),
            Err(LoginItemError::Unusable(reason)) => {
                // Unsigned or otherwise unusable for the framework: the plain CLI copy, as before.
                let fallback = crate::cli_install::stable_path()?;
                let mut notes = vec![format!(
                    "warning: no login item possible ({reason}); registered as a launchd agent"
                )];
                notes.extend(install_launch_agent(service, &fallback)?);
                Ok(notes)
            }
        };
    }
    if !legacy_plist(service) && managed_job(service) {
        return Err(MANAGED_BY_APP.to_owned());
    }
    install_launch_agent(service, exe)
}

/// Stops and removes the service registration: the login item (unregistered, gone from Login
/// Items) and an old plist agent.
///
/// # Errors
/// Removing the definition or unregistering failed; a CLI outside the app was asked to remove
/// the app's login item.
#[cfg(target_os = "macos")]
pub fn uninstall(service: Service) -> Result<Notes, String> {
    let path = plist_path(service)?;
    let mut notes = Vec::new();
    let in_app = crate::login_items::system::app_here().is_some();
    if path.is_file() || !in_app {
        if !path.is_file() && managed_job(service) {
            return Err(MANAGED_BY_APP.to_owned());
        }
        if let Err(err) = bootout(service) {
            notes.push(format!("warning: {err}"));
        }
        remove_file(&path)?;
        notes.push(format!("launchd agent {} removed", path.display()));
    }
    if in_app {
        crate::login_items::system::unregister(service)?;
        notes.push(format!("login item {} removed", service.label()));
    }
    Ok(notes)
}

/// Starts the registered service (`KeepAlive` then restarts it after a crash). A login item is
/// registered again, which loads it after a stop and lifts a switch-off.
///
/// # Errors
/// The service is not registered, waits for approval, or launchd refused.
#[cfg(target_os = "macos")]
pub fn start(service: Service) -> Result<Notes, String> {
    if registration(service) != Registration::Installed {
        return Err(format!("the {} service is not installed", service.arg()));
    }
    if legacy_plist(service) {
        // Already loaded: a kickstart makes sure it runs; otherwise it is loaded (which starts it).
        load(service, crate::service_control::Load::Start)?;
    } else if crate::login_items::system::app_here().is_some() {
        crate::login_items::system::register(service).map_err(|e| e.to_string())?;
        let _ = run("launchctl", &["kickstart", &job_id(service)]);
        if !runs_soon(service) {
            // Registered but not loaded or refused: register afresh.
            return restart_login_item(service);
        }
    } else if run("launchctl", &["kickstart", &job_id(service)]).is_err() {
        return Err(MANAGED_BY_APP.to_owned());
    }
    Ok(vec![format!("{} started", service.label())])
}

/// Stops the service by unloading the job (it stays registered and loads again at the next
/// login; `KeepAlive` would otherwise restart a plain stop). The same for a login item.
///
/// # Errors
/// `launchctl` refused.
#[cfg(target_os = "macos")]
pub fn stop(service: Service) -> Result<Notes, String> {
    bootout(service)?;
    Ok(vec![format!("{} stopped", service.label())])
}

/// Restarts the service for real (`launchctl kickstart -k` kills a hung process and starts it
/// again); a job that is not loaded yet is started instead.
///
/// # Errors
/// The service is not registered or launchd refused.
#[cfg(target_os = "macos")]
pub fn restart(service: Service) -> Result<Notes, String> {
    if registration(service) != Registration::Installed {
        return Err(format!("the {} service is not installed", service.arg()));
    }
    if run_owned("launchctl", &launchd_restart_args(&gui_domain(), service)).is_err() {
        // Not loaded (after a stop, possibly still being torn down): load it, which starts it.
        if legacy_plist(service) {
            load(service, crate::service_control::Load::Restart)?;
        } else if crate::login_items::system::app_here().is_some() {
            crate::login_items::system::register(service).map_err(|e| e.to_string())?;
        } else {
            return Err(MANAGED_BY_APP.to_owned());
        }
    }
    Ok(vec![format!("{} restarted", service.label())])
}

/// Whether the service is registered: as a login item of this app, as an old plist agent, or
/// (seen from outside the app) as a login item job in launchd.
#[cfg(target_os = "macos")]
#[must_use]
pub fn registration(service: Service) -> Registration {
    let login = login_item_status(service);
    let legacy = legacy_plist(service);
    let managed = login.is_none() && !legacy && managed_job(service);
    crate::login_items::registration_of(login, legacy, managed)
}

/// How the service is registered, in words for `gitoodo doctor`.
#[cfg(target_os = "macos")]
#[must_use]
pub fn describe(service: Service) -> String {
    let login = login_item_status(service);
    let legacy = legacy_plist(service);
    let managed = login.is_none() && !legacy && managed_job(service);
    crate::login_items::describe(login, legacy, managed).to_owned()
}

/// Moves old plist agents to login items once ([`crate::login_items::migration_plan`]): boots
/// them out, removes their plists, registers the login items, keeps a switch-off, then removes
/// the helper copy in `bin/`. Logs, settings and the plain CLI copy stay. When a login item
/// cannot be registered the old agent is put back and the rest waits for the next start.
/// Nothing to do (and no note) when nothing old is left or this process cannot use login items.
/// Blocking.
#[cfg(target_os = "macos")]
#[must_use]
pub fn migrate_to_login_items() -> Notes {
    use crate::login_items::system::{RegisterError, register};
    use crate::login_items::{LegacyAgent, MigrationStep, migration_plan};
    use crate::service_control::{
        Platform, ProcessState, SystemRunner, process_state, target_here,
    };
    if crate::login_items::system::app_here().is_none() {
        return Vec::new();
    }
    let legacy: Vec<LegacyAgent> = Service::ALL
        .into_iter()
        .map(|service| {
            let plist = legacy_plist(service);
            LegacyAgent {
                service,
                plist,
                off: plist
                    && process_state(
                        &SystemRunner,
                        Platform::MacOs,
                        service,
                        &target_here(service),
                    )
                    .state
                        == ProcessState::Off,
            }
        })
        .collect();
    let helper_copy = crate::cli_install::stable_helper_path().is_ok_and(|p| p.exists());
    let mut notes = Vec::new();
    let mut saved = std::collections::BTreeMap::new();
    let mut failed = false;
    for step in migration_plan(&legacy, helper_copy) {
        if failed {
            break;
        }
        match step {
            MigrationStep::Bootout(_) => {}
            MigrationStep::RemovePlist(s) => match retire_launch_agent(s) {
                Ok(Some(content)) => {
                    saved.insert(s.arg(), content);
                }
                Ok(None) => {}
                Err(err) => {
                    notes.push(format!("warning: {} not moved: {err}", s.arg()));
                    failed = true;
                }
            },
            MigrationStep::Register(s) => match register(s) {
                Ok(()) => notes.push(format!("{} moved to a login item", s.arg())),
                Err(RegisterError::NeedsApproval) => notes.push(format!(
                    "{} moved to a login item, {}",
                    s.arg(),
                    crate::login_items::APPROVAL_NEEDED
                )),
                Err(err) => {
                    if let Some(content) = saved.get(s.arg()) {
                        let _ = restore_launch_agent(s, content);
                    }
                    notes.push(format!("warning: {} stays a launchd agent: {err}", s.arg()));
                    failed = true;
                }
            },
            MigrationStep::SwitchOffAgain(s) => {
                if let Err(err) =
                    crate::service_control::stop(&SystemRunner, Platform::MacOs, s, &target_here(s))
                {
                    notes.push(format!(
                        "warning: {} not switched off again: {err}",
                        s.arg()
                    ));
                }
            }
            MigrationStep::RemoveHelperCopy => {
                if let Ok(helper) = crate::cli_install::stable_helper_path() {
                    match std::fs::remove_dir_all(&helper) {
                        Ok(()) => notes.push(format!(
                            "old service helper copy removed from {}",
                            helper.display()
                        )),
                        Err(err) => notes.push(format!("warning: {}: {err}", helper.display())),
                    }
                }
            }
        }
    }
    if !notes.is_empty() && !failed {
        record_program();
    }
    notes
}

/// After an app update: restarts the running login items on the program now in the bundle
/// (an update replaces the file, the running process still executes the old one). Skips a
/// service the user switched off. Does nothing when the recorded program is still current.
/// Keeps the previous program stamp on failure so the next refresh can retry.
/// Blocking.
#[cfg(target_os = "macos")]
#[must_use]
pub fn refresh_login_items() -> Notes {
    use crate::login_items::{AgentStatus, program_fingerprint, restart_needed, stamp_path};
    if crate::login_items::system::app_here().is_none() {
        return Vec::new();
    }
    let Some(program) = crate::cli_install::service_exe() else {
        return Vec::new();
    };
    let Ok(stamp) = stamp_path() else {
        return Vec::new();
    };
    let recorded = std::fs::read_to_string(&stamp).ok();
    let current = program_fingerprint(&program);
    if !restart_needed(recorded.as_deref(), current.as_deref()) {
        return Vec::new();
    }
    let running = Service::ALL.into_iter().filter(|&service| {
        !legacy_plist(service)
            && login_item_status(service) == Some(AgentStatus::Enabled)
            && !crate::service_control::switched_off_here(service)
            && job_print(service).is_some()
    });
    restart_running_login_items(running, restart_login_item, record_program)
}

#[cfg(any(target_os = "macos", test))]
fn restart_running_login_items(
    services: impl IntoIterator<Item = Service>,
    mut restart: impl FnMut(Service) -> Result<Notes, String>,
    record_program: impl FnOnce(),
) -> Notes {
    let mut notes = Vec::new();
    let mut failed = false;
    for service in services {
        match restart(service) {
            Ok(done) => notes.extend(done),
            Err(err) => {
                notes.push(format!("{} restart failed: {err}", service.arg()));
                failed = true;
            }
        }
    }
    if !failed {
        record_program();
    }
    notes
}

/// Login items exist on macOS only.
#[cfg(not(target_os = "macos"))]
#[must_use]
pub const fn login_item_status(service: Service) -> Option<crate::login_items::AgentStatus> {
    let _ = service;
    None
}

/// Nothing to move outside macOS.
#[cfg(not(target_os = "macos"))]
#[must_use]
pub const fn migrate_to_login_items() -> Notes {
    Vec::new()
}

/// Nothing to refresh outside macOS: the services run the stable copy ([`crate::cli_install`]).
#[cfg(not(target_os = "macos"))]
#[must_use]
pub const fn refresh_login_items() -> Notes {
    Vec::new()
}

/// How the service is registered, in words for `gitoodo doctor`.
#[cfg(not(target_os = "macos"))]
#[must_use]
pub fn describe(service: Service) -> String {
    match registration(service) {
        Registration::Installed if cfg!(windows) => format!("scheduled task {}", service.task()),
        Registration::Installed => format!("systemd user unit {}", service.unit()),
        Registration::Missing => "not installed".to_owned(),
        Registration::Unsupported => "not supported on this system".to_owned(),
    }
}

/// Registers and starts the service.
///
/// # Errors
/// Writing the definition or calling `schtasks` failed; the dispatcher has no Windows service.
#[cfg(windows)]
pub fn install(service: Service, exe: &Path) -> Result<Notes, String> {
    if !service.supported_here() {
        return Err(unsupported(service));
    }
    let user = match (std::env::var("USERDOMAIN"), crate::paths::account_name()) {
        (Ok(domain), Some(name)) => format!("{domain}\\{name}"),
        (_, Some(name)) => name,
        _ => return Err("the account name cannot be read (USERNAME is not set)".to_owned()),
    };
    let xml = windows_task(service, &resolved(exe), &user);
    // schtasks expects the declared UTF-16 with byte order mark.
    let mut bytes = vec![0xFF, 0xFE];
    bytes.extend(xml.encode_utf16().flat_map(u16::to_le_bytes));
    let dir = crate::paths::state_dir().map_err(|e| e.to_string())?;
    let file = dir.join(format!("{}-task.xml", service.arg()));
    write_file(&file, &bytes)?;
    let file_arg = file.display().to_string();
    let task = service.task();
    // A running instance would swallow the `/Run` below (`IgnoreNew`) and keep the old binary.
    end_and_wait(service);
    let created = run(
        "schtasks",
        &["/Create", "/TN", task, "/XML", &file_arg, "/F"],
    );
    let _ = std::fs::remove_file(&file);
    created?;
    run("schtasks", &["/Run", "/TN", task])?;
    Ok(vec![format!("scheduled task {task} created and started")])
}

/// Stops and removes the service registration.
///
/// # Errors
/// Deleting the task failed.
#[cfg(windows)]
pub fn uninstall(service: Service) -> Result<Notes, String> {
    if !service.supported_here() {
        return Err(unsupported(service));
    }
    let task = service.task();
    let mut notes = Vec::new();
    if let Err(err) = run("schtasks", &["/End", "/TN", task]) {
        notes.push(format!("warning: {err}"));
    }
    run("schtasks", &["/Delete", "/TN", task, "/F"])?;
    notes.push(format!("scheduled task {task} removed"));
    Ok(notes)
}

/// Starts the registered task.
///
/// # Errors
/// `schtasks` refused.
#[cfg(windows)]
pub fn start(service: Service) -> Result<Notes, String> {
    if !service.supported_here() {
        return Err(unsupported(service));
    }
    run("schtasks", &["/Run", "/TN", service.task()])?;
    Ok(vec![format!("{} started", service.task())])
}

/// Stops the running task (it stays registered).
///
/// # Errors
/// `schtasks` refused.
#[cfg(windows)]
pub fn stop(service: Service) -> Result<Notes, String> {
    if !service.supported_here() {
        return Err(unsupported(service));
    }
    run("schtasks", &["/End", "/TN", service.task()])?;
    Ok(vec![format!("{} stopped", service.task())])
}

/// Restarts the task: ends a running instance (none running is fine), then runs it again.
///
/// # Errors
/// `schtasks` refused to run it.
#[cfg(windows)]
pub fn restart(service: Service) -> Result<Notes, String> {
    if !service.supported_here() {
        return Err(unsupported(service));
    }
    end_and_wait(service);
    run("schtasks", &["/Run", "/TN", service.task()])?;
    Ok(vec![format!("{} restarted", service.task())])
}

/// Ends a running instance and waits (about 6 s at most) until the task no longer reports
/// `Running`: `/End` returns before the process is gone, and a `/Run` in that window is ignored
/// under `MultipleInstancesPolicy` `IgnoreNew`, the same race as launchd's bootout.
#[cfg(windows)]
fn end_and_wait(service: Service) {
    use crate::service_control::{Platform, SystemRunner, Target, poll_until, process_state};
    let _ = run("schtasks", &["/End", "/TN", service.task()]);
    let _ = poll_until(
        25,
        std::time::Duration::from_millis(250),
        &std::thread::sleep,
        || {
            !process_state(
                &SystemRunner,
                Platform::Windows,
                service,
                &Target::default(),
            )
            .state
            .is_active()
        },
    );
}

/// Whether the scheduled task exists.
#[cfg(windows)]
#[must_use]
pub fn registration(service: Service) -> Registration {
    if !service.supported_here() {
        Registration::Unsupported
    } else if run("schtasks", &["/Query", "/TN", service.task()]).is_ok() {
        Registration::Installed
    } else {
        Registration::Missing
    }
}

/// No service manager is supported here.
///
/// # Errors
/// Always.
#[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
pub fn install(service: Service, exe: &Path) -> Result<Notes, String> {
    let _ = exe;
    Err(unsupported(service))
}

/// No service manager is supported here.
///
/// # Errors
/// Always.
#[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
pub fn uninstall(service: Service) -> Result<Notes, String> {
    Err(unsupported(service))
}

/// No service manager is supported here.
///
/// # Errors
/// Always.
#[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
pub fn start(service: Service) -> Result<Notes, String> {
    Err(unsupported(service))
}

/// No service manager is supported here.
///
/// # Errors
/// Always.
#[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
pub fn stop(service: Service) -> Result<Notes, String> {
    Err(unsupported(service))
}

/// No service manager is supported here.
///
/// # Errors
/// Always.
#[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
pub fn restart(service: Service) -> Result<Notes, String> {
    Err(unsupported(service))
}

#[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
#[must_use]
pub const fn registration(service: Service) -> Registration {
    let _ = service;
    Registration::Unsupported
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn refresh_login_items_records_program_only_after_all_restarts_succeed() {
        for restart_fails in [false, true] {
            let mut attempted = Vec::new();
            let mut recorded = false;
            let notes = restart_running_login_items(
                Service::ALL,
                |service| {
                    attempted.push(service);
                    if restart_fails && service == Service::Classifier {
                        Err("test failure".to_owned())
                    } else {
                        Ok(vec![format!("{} restarted", service.arg())])
                    }
                },
                || recorded = true,
            );
            assert_eq!(attempted, Service::ALL);
            assert_eq!(
                notes,
                [
                    if restart_fails {
                        "classifier restart failed: test failure"
                    } else {
                        "classifier restarted"
                    },
                    "dispatcher restarted",
                ],
            );
            assert_eq!(recorded, !restart_fails);
        }
    }

    #[test]
    fn systemd_unit_restarts_and_quotes_the_path() {
        let unit = systemd_unit(Service::Classifier, Path::new("/opt/my apps/100%/gitoodo"));
        assert!(unit.contains("ExecStart=\"/opt/my apps/100%%/gitoodo\" classifier\n"));
        assert!(unit.contains("Restart=always\n"));
        assert!(unit.contains("WantedBy=default.target\n"));
        assert!(
            !unit.contains("GITOODO_TOKEN"),
            "tokens never go into the unit"
        );
    }

    #[test]
    fn launchd_plist_keeps_alive_and_escapes() {
        let plist = launchd_plist(
            Service::Classifier,
            Path::new("/Apps/A&B/gitoodo"),
            Path::new("/l/d.log"),
        );
        assert!(
            plist.contains("<string>/Apps/A&amp;B/gitoodo</string><string>classifier</string>")
        );
        assert!(plist.contains("<key>KeepAlive</key><true/>"));
        assert!(plist.contains("<key>RunAtLoad</key><true/>"));
        assert!(
            plist.contains("<dict><key>GITOODO_SERVICE</key><string>1</string></dict>"),
            "the service knows it runs under launchd (#593)"
        );
    }

    #[test]
    fn windows_task_starts_at_logon_and_restarts() {
        let task = windows_task(
            Service::Classifier,
            Path::new(r"C:\Program Files\Gitoodo\gitoodo.exe"),
            "PC\\s<x>",
        );
        assert!(task.contains(r"<Command>C:\Program Files\Gitoodo\gitoodo.exe</Command>"));
        assert!(task.contains("<UserId>PC\\s&lt;x&gt;</UserId>"));
        assert!(task.contains("<RestartOnFailure>"));
        assert!(task.contains("<ExecutionTimeLimit>PT0S</ExecutionTimeLimit>"));
        // Task Scheduler sets no environment: the flag marks the service and its stderr capture.
        assert!(task.contains("<Arguments>classifier --service</Arguments>"));
        assert!(task.contains("<RunLevel>LeastPrivilege</RunLevel>"));
    }

    #[test]
    fn dispatcher_definitions_run_the_dispatcher_and_restart() {
        let exe = Path::new("/u/bin/gitoodo");
        let unit = systemd_unit(Service::Dispatcher, exe);
        assert!(unit.contains("ExecStart=\"/u/bin/gitoodo\" dispatcher\n"));
        assert!(unit.contains("Restart=always\n"));
        assert!(unit.contains("Environment=GITOODO_SERVICE=1\n"));
        let plist = launchd_plist(
            Service::Dispatcher,
            exe,
            Path::new("/l/dispatcher.stderr.log"),
        );
        assert!(plist.contains("<string>/u/bin/gitoodo</string><string>dispatcher</string>"));
        assert!(plist.contains("<key>Label</key><string>de.gitoodo.app.dispatcher</string>"));
        assert!(plist.contains("<key>KeepAlive</key><true/>"));
        assert!(plist.contains("/l/dispatcher.stderr.log"));
        // Its workers outlive a restart or an update of the service (#965); the classifier's
        // definitions stay as they were.
        assert!(plist.contains("<key>AbandonProcessGroup</key><true/>"));
        assert!(unit.contains("RestartSec=5\nKillMode=process\n"));
        assert!(!systemd_unit(Service::Classifier, exe).contains("KillMode"));
        assert!(
            !launchd_plist(Service::Classifier, exe, Path::new("/l")).contains("AbandonProcess")
        );
        let task = windows_task(Service::Dispatcher, exe, "u");
        assert!(task.contains("<Arguments>dispatcher --service</Arguments>"));
    }

    #[test]
    fn restart_commands_kill_a_hung_service() {
        let svc = Service::Dispatcher;
        assert_eq!(
            launchd_restart_args("gui/501", svc),
            ["kickstart", "-k", "gui/501/de.gitoodo.app.dispatcher"]
        );
        assert_eq!(
            systemd_restart_args(Service::Classifier),
            ["--user", "restart", Service::Classifier.unit()]
        );
    }

    #[test]
    fn services_never_share_a_registration_name() {
        let [a, b] = Service::ALL;
        assert_ne!(a.label(), b.label());
        assert_ne!(a.unit(), b.unit());
        assert_ne!(a.task(), b.task());
        assert_ne!(a.log_name(), b.log_name());
        assert_eq!(Service::from_arg("dispatcher"), Some(Service::Dispatcher));
        assert_eq!(Service::from_arg("classifier"), Some(Service::Classifier));
        assert_eq!(Service::from_arg("daemon"), None);
    }
}
