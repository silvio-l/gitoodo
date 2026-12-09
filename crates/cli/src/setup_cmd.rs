//! `gitoodo worker-setup --stdio` (the app's one-click worker setup, #995) and `gitoodo desktop`
//! (Agent Desktop as that setup installed it). Both move into the signed-in user's desktop
//! session when started over SSH: on macOS through launchd, on Windows through a one-off
//! scheduled task.

use crate::{err, out};
use std::process::ExitCode;
use std::time::Duration;

/// Reads the setup request from stdin and prints exactly one JSON reply line.
pub async fn worker_setup() -> ExitCode {
    use gitoodo_core::worker_setup::{self as setup, StageError};
    use std::io::Read;
    let mut payload = zeroize::Zeroizing::new(Vec::new());
    if std::io::stdin()
        .take(setup::PAYLOAD_LIMIT as u64 + 1)
        .read_to_end(&mut payload)
        .is_err()
    {
        out(&setup::reply_line(&Err(StageError::input())));
        return ExitCode::FAILURE;
    }
    // macOS over SSH: the keychain and privacy approvals live in the desktop session.
    if gitoodo_core::gui_session::needed()
        && let Ok(exe) = std::env::current_exe()
    {
        let moved = gitoodo_core::gui_session::run(
            &exe,
            &["worker-setup".to_owned(), "--stdio".to_owned()],
            Some(&payload),
            Duration::from_secs(1450),
        );
        drop(payload);
        return match moved {
            Ok((code, reply)) => {
                out(String::from_utf8_lossy(&reply).trim_end());
                if code == 0 {
                    ExitCode::SUCCESS
                } else {
                    ExitCode::FAILURE
                }
            }
            Err(e) => {
                out(&setup::reply_line(&Err(StageError::session(
                    &e.to_string(),
                ))));
                ExitCode::FAILURE
            }
        };
    }
    let result = setup::receive(&payload).await;
    drop(payload);
    // One JSON line for the app: the stage and a fixed, token-free reason.
    out(&setup::reply_line(&result));
    if result.is_ok() {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}

/// Exit code when the desktop is taken or someone works there (`EX_TEMPFAIL`).
const BUSY_EXIT: u8 = 75;

fn now() -> i64 {
    time::OffsetDateTime::now_utc().unix_timestamp()
}

/// The worker's session label; `None` outside a worker (then there is no line to keep).
fn worker_session() -> Option<String> {
    std::env::var(gitoodo_core::desktop_turn::SESSION_ENV)
        .ok()
        .filter(|v| !v.is_empty())
}

/// Whether this process runs in a worker of the dispatcher (here or on a worker computer).
fn in_worker() -> bool {
    gitoodo_core::work_key::in_worker_env()
}

/// Splits a leading `--on NAME` off `args`.
fn split_on(args: &[String]) -> Result<(Option<&str>, &[String]), String> {
    match args {
        [flag, name, rest @ ..] if flag == "--on" => {
            if name.is_empty() || name.starts_with('-') {
                Err("--on needs a machine name".to_owned())
            } else {
                Ok((Some(name.as_str()), rest))
            }
        }
        [flag] if flag == "--on" => Err("--on needs a machine name".to_owned()),
        _ => Ok((None, args)),
    }
}

/// The desktop a worker's command means: `--on NAME` or its own machine's.
///
/// The dispatcher's list is fixed when the worker starts (#1159): a machine that did not answer
/// then, or whose desktop tests were allowed or set up later, is missing for the whole run. A
/// name not in the list is therefore looked up in this computer's current settings, which only
/// the computer running the dispatcher has (a worker computer knows no other machine).
///
/// A worker on a worker computer never looks a name up: it reaches only that computer's own
/// desktop. Its refusal says that the other test desktops of this Gitoodo are registered and
/// how the issue is handed over to the main machine, which reaches them
/// (`gitoodo worker needs --desktop`), so the worker never asks a person to register one.
fn worker_desktop(on: Option<&str>) -> Result<gitoodo_core::desktop_turn::Desktop, String> {
    let desktops = gitoodo_core::desktop_turn::desktops_from_env();
    let elsewhere = gitoodo_core::desktop_turn::elsewhere_from_env();
    let satellite = std::env::var_os(crate::satellite::SATELLITE_ENV).is_some();
    pick_desktop(&desktops, &elsewhere, on, satellite, configured_desktop)
}

/// [`worker_desktop`] with its sources passed in: `satellite` says the worker runs on a worker
/// computer, `configured` looks a name up in the current settings here.
fn pick_desktop(
    desktops: &[gitoodo_core::desktop_turn::Desktop],
    elsewhere: &gitoodo_core::desktop_turn::Elsewhere,
    on: Option<&str>,
    satellite: bool,
    configured: impl FnOnce(&str) -> Option<Result<gitoodo_core::desktop_turn::Desktop, String>>,
) -> Result<gitoodo_core::desktop_turn::Desktop, String> {
    let listed = match gitoodo_core::desktop_turn::pick(desktops, elsewhere, on) {
        Ok(desktop) => return Ok(desktop.clone()),
        Err(listed) => listed,
    };
    let Some(name) = on else {
        return Err(listed);
    };
    let unreachable = elsewhere
        .desktops
        .iter()
        .any(|d| d.name.eq_ignore_ascii_case(name));
    if unreachable {
        return Err(listed);
    }
    if satellite {
        // A list from an older dispatcher names no other desktop: the name may still be one of
        // this Gitoodo's, which only the main machine reaches.
        return Err(format!(
            "{listed}. This worker runs on a worker computer and reaches only its own desktop; if \
             {name} is a test desktop of this Gitoodo, commit and run `gitoodo worker push`, then \
             hand the issue over with `gitoodo worker needs --desktop {name} --reason \"why\"` \
             and stop. Never ask a person to register a desktop"
        ));
    }
    match configured(name) {
        Some(Ok(desktop)) => Ok(desktop),
        Some(Err(why)) => Err(format!("{listed} ({why})")),
        None => Err(listed),
    }
}

/// Whether the test desktop `name`, a worker computer of this machine, does not work now: its
/// record names a Windows session fault (nobody signed in, locked, or a session that starts no
/// programs; `gitoodo_core::desktop_session`).
pub(crate) fn desktop_down_here(name: &str) -> bool {
    let Ok(dir) = gitoodo_core::paths::config_dir() else {
        return false;
    };
    gitoodo_core::desktop_rollout::load_records(&dir)
        .iter()
        .find(|(host, _)| host.eq_ignore_ascii_case(name))
        .is_some_and(|(_, record)| {
            record.needs_permission && session_fault(&record.missing).is_some()
        })
}

/// What a worker on this computer, the main machine, is told about the test desktop `name` when
/// it asks to hand its issue over for it (`gitoodo worker needs --desktop`): how to reach it from
/// here, or why it cannot be used now.
pub(crate) fn desktop_status_here(name: &str) -> String {
    let local = gitoodo_core::paths::config_dir()
        .ok()
        .and_then(|dir| gitoodo_core::orchestration::config::Config::load(&dir).ok())
        .filter(|config| config.local_name().eq_ignore_ascii_case(name));
    if let Some(config) = local {
        return if config.local_host.desktop.guard().is_some() {
            format!("{name} is this computer: use `gitoodo desktop <command>` without --on.")
        } else {
            format!(
                "{name} is this computer, whose desktop tests are off: do the work that needs no \
                 desktop and say in your result which check is left."
            )
        };
    }
    match configured_desktop(name) {
        Some(Ok(_)) => format!(
            "{name}: reach it from here with `gitoodo desktop-turn --on {name} \"WHAT\"` and \
             `gitoodo desktop --on {name} <command>`."
        ),
        Some(Err(why)) => format!(
            "{name} cannot be used now ({why}); Gitoodo shows that to the person in its app. Do \
             the work that needs no desktop and say in your result which check is left."
        ),
        None => format!("{name} is no machine of this Gitoodo."),
    }
}

/// The test desktop of the worker computer `name` from the current settings here; `None` when
/// this computer has no such worker computer (or no readable settings).
fn configured_desktop(name: &str) -> Option<Result<gitoodo_core::desktop_turn::Desktop, String>> {
    let dir = gitoodo_core::paths::config_dir().ok()?;
    let config = gitoodo_core::orchestration::config::Config::load(&dir).ok()?;
    let host = config
        .hosts
        .iter()
        .find(|h| h.name.eq_ignore_ascii_case(name))?;
    let records = gitoodo_core::desktop_rollout::load_records(&dir);
    Some(desktop_of_host(host, &records))
}

/// [`configured_desktop`] for one entry: the system the last check there reported stands in for
/// the dispatcher's live answer; whether it answers now shows at the turn over SSH.
fn desktop_of_host(
    host: &gitoodo_core::orchestration::config::HostConfig,
    records: &std::collections::BTreeMap<String, gitoodo_core::desktop_rollout::HostRecord>,
) -> Result<gitoodo_core::desktop_turn::Desktop, String> {
    if host.setup_pending {
        return Err(format!("{} is still being set up", host.name));
    }
    let os = host.platform.as_deref().unwrap_or_default();
    crate::dispatcher::host_desktop(host, records, os, false)
}

/// How to reach the worker computer `name` (outside a worker too).
fn link_of(name: &str) -> Result<gitoodo_core::orchestration::dispatch::satellite::Link, String> {
    let config = gitoodo_core::paths::config_dir()
        .map_err(|e| e.to_string())
        .and_then(|dir| gitoodo_core::orchestration::config::Config::load(&dir))?;
    config
        .hosts
        .iter()
        .find(|h| h.name.eq_ignore_ascii_case(name))
        .map(gitoodo_core::orchestration::config::HostConfig::link)
        .ok_or_else(|| format!("{name} is not a worker computer of this Gitoodo"))
}

/// The command line that runs `gitoodo <sub> <flag> <base64 payload>` on a worker computer
/// reached through `link`; also used by the dispatcher's look at another desktop.
pub(crate) fn remote_gitoodo(
    link: &gitoodo_core::orchestration::dispatch::satellite::Link,
    sub: &str,
    flag: &str,
    payload: &[u8],
) -> String {
    use base64::{Engine as _, engine::general_purpose::STANDARD};
    let encoded = STANDARD.encode(payload);
    if link.shell.is_windows() {
        format!(".local\\bin\\gitoodo.exe {sub} {flag} {encoded}")
    } else {
        format!("exec \"$HOME/.local/bin/gitoodo\" {sub} {flag} {encoded}")
    }
}

/// `gitoodo <sub> --<flag> <base64 JSON>` on the worker computer `name` over SSH; the payload
/// travels as base64 JSON, so no remote shell can change it. `capture` keeps stdout for the
/// caller instead of passing it through.
fn run_remote(
    name: &str,
    sub: &str,
    flag: &str,
    payload: &[u8],
    capture: bool,
    wake: bool,
) -> Result<(i32, Vec<u8>), String> {
    let link = link_of(name)?;
    let command = remote_gitoodo(&link, sub, flag, payload);
    let tools = gitoodo_core::satellite_host::Tools::from_env();
    if wake {
        wake_remote_desktop(name, &link, &tools.ssh)?;
    }
    let link = gitoodo_core::last_address::reach_blocking(&tools.ssh, &link);
    let mut ssh = std::process::Command::new(&tools.ssh);
    ssh.args(gitoodo_core::orchestration::dispatch::satellite::ssh_exec_args(&link, &command))
        .envs(link.env())
        .stdin(std::process::Stdio::null());
    let result = if capture {
        ssh.stderr(std::process::Stdio::inherit())
            .output()
            .map(|o| (o.status.code().unwrap_or(1), o.stdout))
    } else {
        ssh.status().map(|s| (s.code().unwrap_or(1), Vec::new()))
    };
    result.map_err(|e| format!("cannot reach {name}: {e}"))
}

/// Uses the dispatcher's shared wake round. A standalone CLI can still reach its configured host
/// when no dispatcher is listening, or when it predates the wake request.
fn wake_remote_desktop(
    name: &str,
    link: &gitoodo_core::orchestration::dispatch::satellite::Link,
    ssh: &str,
) -> Result<(), String> {
    use gitoodo_core::dispatcher_rpc::{Reply, Request};
    use gitoodo_core::satellite_client::{HelloError, handshake};

    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|e| e.to_string())?;
    runtime.block_on(async {
        let request = Request::WakeDesktop {
            host: name.to_owned(),
        };
        match crate::control::request(&request).await {
            Ok(Reply::Ok) => return Ok(()),
            Ok(Reply::Error { message }) if message == "bad request" => {}
            Err(error) if error.starts_with(crate::control::UNREACHABLE) => {}
            Ok(Reply::Error { message }) | Err(message) => return Err(message),
            Ok(reply) => {
                return Err(format!(
                    "unexpected dispatcher reply while waking {name}: {reply:?}"
                ));
            }
        }
        // A running SSH server may serve the desktop even when its satellite build differs.
        match handshake(ssh, link).await {
            Err(error @ HelloError::Unreachable { .. }) => Err(error.to_string()),
            _ => Ok(()),
        }
    })
}

/// Sends a turn request to the machine that owns `desktop` and reads its one reply line.
fn remote_turn(
    desktop: &gitoodo_core::desktop_turn::Desktop,
    request: &gitoodo_core::desktop_turn::RemoteRequest,
) -> Result<Option<gitoodo_core::desktop_turn::Turn>, String> {
    let payload = serde_json::to_vec(request).map_err(|e| e.to_string())?;
    let (code, reply) = run_remote(
        &desktop.name,
        "desktop-turn",
        "--remote",
        &payload,
        true,
        !request.done,
    )?;
    let line = String::from_utf8_lossy(&reply);
    let line = line
        .lines()
        .rev()
        .find(|l| !l.trim().is_empty())
        .unwrap_or("");
    if code == SSH_FAILED {
        return Err(unreachable(&desktop.name));
    }
    if code != 0 {
        return Err(format!(
            "the desktop of {} did not answer (exit {code}); update Gitoodo there",
            desktop.name
        ));
    }
    if request.done {
        return Ok(None);
    }
    serde_json::from_str(line).map(Some).map_err(|_| {
        format!(
            "unreadable answer from {}; update Gitoodo there",
            desktop.name
        )
    })
}

/// One request for `desktop`; reports a wait in the worker's wait file. The lease lives on the
/// machine that owns the desktop: here for the own one, there (over SSH) for another.
fn request_turn(
    session: &str,
    desktop: &gitoodo_core::desktop_turn::Desktop,
    what: &str,
    since: i64,
) -> Result<gitoodo_core::desktop_turn::Turn, String> {
    use gitoodo_core::desktop_turn as turn;
    let result = if desktop.own {
        let state = gitoodo_core::paths::state_dir().map_err(|e| e.to_string())?;
        if let Some(refused) = permission_turn(&state) {
            refused
        } else {
            take_and_note(&state, session, what, desktop.guard)
                .map_err(|e| format!("cannot keep the desktop line: {e}"))?
        }
    } else {
        let request = turn::RemoteRequest {
            session: session.to_owned(),
            what: what.to_owned(),
            guard: desktop.guard,
            done: false,
            probe: false,
        };
        let result = remote_turn(desktop, &request)?
            .ok_or_else(|| format!("no turn from {}", desktop.name))?;
        if let Ok(dir) = gitoodo_core::paths::config_dir() {
            record_remote_turn(&dir, &desktop.name, &result);
        }
        result
    };
    if let Some(file) = std::env::var_os(gitoodo_core::desktop_wait::ENV) {
        turn::report_wait(
            std::path::Path::new(&file),
            &desktop.name,
            &result,
            since,
            now(),
        );
    }
    Ok(result)
}

/// Publishes the session fault returned by a remote turn before telling the worker to hand back
/// its issue. The broker reads this same rollout record to distinguish an outage from a usable
/// desktop the worker can already reach.
fn record_remote_turn(
    dir: &std::path::Path,
    name: &str,
    result: &gitoodo_core::desktop_turn::Turn,
) {
    use gitoodo_core::desktop_session::{Health, SIGNED_OUT, STUCK};
    use gitoodo_core::desktop_turn::Turn;

    if let Turn::Permission { missing } = result {
        let health = match session_fault(missing) {
            Some(STUCK) => Health::Stuck,
            Some(SIGNED_OUT) => Health::SignedOut,
            _ => return,
        };
        save_host_session(dir, name, health);
    }
}

fn turn_message(name: &str, result: &gitoodo_core::desktop_turn::Turn) -> String {
    use gitoodo_core::desktop_turn::Turn;
    match result {
        Turn::Granted => format!(
            "OK: you have the desktop of {name}; give it back with `gitoodo desktop-turn --on {name} --done`"
        ),
        Turn::Busy { holder, what } => format!(
            "BUSY: {holder} uses the desktop of {name}{}; do other work and run `gitoodo desktop-turn --on {name} \"WHAT\"` again within 90 s",
            if what.is_empty() {
                String::new()
            } else {
                format!(" ({what})")
            }
        ),
        Turn::Person => format!(
            "PERSON: someone works at {name}; the desktop is theirs (a turn you had there has ended); do other work and run `gitoodo desktop-turn --on {name} \"WHAT\"` again within 90 s"
        ),
        Turn::Permission { missing } if session_fault(missing).is_some() => {
            gitoodo_core::desktop_session::down_message(
                name,
                session_fault(missing).unwrap_or_default(),
            )
        }
        Turn::Permission { missing } => format!(
            "PERMISSION: macOS does not allow desktop control on {name} yet ({} missing for Gitoodo Service, the program the workers run under). Gitoodo asks the person in the app itself: do not ask about it, do not open or change security settings. Do the work that needs no desktop; check without the desktop where you can, and try `gitoodo desktop-turn --on {name} \"WHAT\"` again later",
            permission_names(missing)
        ),
    }
}

/// The Windows session fault among `missing` (`session_stuck` first), if any.
fn session_fault(missing: &[String]) -> Option<&'static str> {
    use gitoodo_core::desktop_session::{SIGNED_OUT, STUCK};
    [STUCK, SIGNED_OUT]
        .into_iter()
        .find(|fault| missing.iter().any(|m| m == fault))
}

/// `accessibility, screen_recording` as the names macOS shows.
fn permission_names(missing: &[String]) -> String {
    let names: Vec<&str> = missing
        .iter()
        .map(|name| match name.as_str() {
            "accessibility" => "Accessibility",
            "screen_recording" => "Screen Recording",
            other => other,
        })
        .collect();
    if names.is_empty() {
        "a permission".to_owned()
    } else {
        names.join(" and ")
    }
}

/// The missing permissions of this machine's desktop control, as a turn; `None` when nothing
/// is missing (or nothing could be read).
fn permission_turn(state: &std::path::Path) -> Option<gitoodo_core::desktop_turn::Turn> {
    use gitoodo_core::desktop_access as access;
    // Windows from SSH: a session that answered no task (and that its own repair did not fix)
    // holds the desktop like a missing permission until a check passes.
    if let Some(missing) = gitoodo_core::desktop_session::missing_here(state, now()) {
        return Some(gitoodo_core::desktop_turn::Turn::Permission {
            missing: vec![missing.to_owned()],
        });
    }
    let missing = access::missing_here(state, now(), access::TURN_RECHECK_SECS, || None);
    (!missing.is_empty()).then_some(gitoodo_core::desktop_turn::Turn::Permission { missing })
}

/// Takes this machine's desktop for `session` ([`gitoodo_core::desktop_turn::take`]); on a grant
/// it closes what a session whose turn ran out left open and notes the apps that run now, so the
/// ones this turn opens are closed at its end (#2824).
fn take_and_note(
    state: &std::path::Path,
    session: &str,
    what: &str,
    guard: u32,
) -> std::io::Result<gitoodo_core::desktop_turn::Turn> {
    use gitoodo_core::desktop_turn as turn;
    let previous = turn::last_lease(state, turn::OWN);
    let result = turn::take(
        state,
        turn::OWN,
        session,
        what,
        now(),
        turn::idle_seconds,
        guard,
    )?;
    if result == turn::Turn::Granted {
        match gitoodo_core::desktop_tidy::begin(
            state,
            turn::OWN,
            session,
            previous.as_ref(),
            now(),
            turn::idle_seconds,
            &mut |args| native_output(args),
        ) {
            Ok(Some(outcome)) => log_tidy(&outcome, "turn_ran_out"),
            Ok(None) => {}
            Err(error) => {
                tracing::warn!(event = "desktop_tidy.note_failed", %error, "apps at the start of a desktop turn not noted");
            }
        }
    }
    Ok(result)
}

/// Gives this machine's desktop back for `session` and closes the apps its turn opened (#2824).
fn give_back(state: &std::path::Path, session: &str) -> std::io::Result<bool> {
    use gitoodo_core::desktop_turn as turn;
    let (held, outcome) = gitoodo_core::desktop_tidy::finish(
        state,
        turn::OWN,
        session,
        now(),
        turn::idle_seconds,
        &mut |args| native_output(args),
    )?;
    if let Some(outcome) = outcome {
        log_tidy(&outcome, "given_back");
        // On stderr: a remote request's stdout carries only its reply line.
        if let Some(text) = tidy_message(&outcome) {
            err(&text);
        }
    }
    Ok(held)
}

/// What the closing at the end of a turn tells the worker; `None` when it closed nothing.
fn tidy_message(outcome: &gitoodo_core::desktop_tidy::Outcome) -> Option<String> {
    let mut parts = Vec::new();
    let closed: Vec<&str> = outcome
        .closed
        .iter()
        .chain(&outcome.forced)
        .map(String::as_str)
        .collect();
    if !closed.is_empty() {
        parts.push(format!(
            "closed the apps your turn opened: {}",
            closed.join(", ")
        ));
    }
    let open: Vec<&str> = outcome
        .left
        .iter()
        .chain(&outcome.failed)
        .map(String::as_str)
        .collect();
    if !open.is_empty() {
        parts.push(format!(
            "still open (close their windows yourself next time before `--done`): {}",
            open.join(", ")
        ));
    }
    (!parts.is_empty()).then(|| format!("gitoodo: {}", parts.join("; ")))
}

fn log_tidy(outcome: &gitoodo_core::desktop_tidy::Outcome, why: &str) {
    if outcome == &gitoodo_core::desktop_tidy::Outcome::default() {
        return;
    }
    tracing::info!(
        event = "desktop_tidy.closed",
        why,
        closed = ?outcome.closed,
        forced = ?outcome.forced,
        left = ?outcome.left,
        failed = ?outcome.failed,
        "apps a worker opened on this desktop closed at the end of its turn"
    );
}

/// The satellite's round: closes what a worker left open on this machine's desktop when its turn
/// ran out and nobody took the desktop since (#2824).
pub(crate) fn tidy_ran_out() {
    use gitoodo_core::desktop_turn as turn;
    let Ok(state) = gitoodo_core::paths::state_dir() else {
        return;
    };
    // Nothing noted: no turn to tidy, and no Agent Desktop command needed.
    if gitoodo_core::desktop_tidy::load(&state, turn::OWN).is_none() {
        return;
    }
    match gitoodo_core::desktop_tidy::sweep(
        &state,
        turn::OWN,
        now(),
        turn::idle_seconds,
        &mut |args| native_output(args),
    ) {
        Ok(Some(outcome)) => log_tidy(&outcome, "turn_ran_out"),
        Ok(None) => {}
        Err(error) => {
            tracing::warn!(event = "desktop_tidy.sweep_failed", %error, "desktop not tidied");
        }
    }
}

/// Runs one Agent Desktop command in this machine's desktop session, the way `gitoodo desktop`
/// does, and returns its stdout when it succeeded.
fn native_output(args: &[&str]) -> Option<Vec<u8>> {
    let native = gitoodo_core::agent_desktop::installed()?;
    let args: Vec<String> = args.iter().map(|&a| a.to_owned()).collect();
    if gitoodo_core::gui_session::needed() {
        let (program, job_args) = match gitoodo_core::desktop_access::service_client() {
            Some(client) => {
                let mut all = vec!["desktop".to_owned()];
                all.extend(args);
                (client, all)
            }
            None => (native, args),
        };
        let (code, stdout) =
            gitoodo_core::gui_session::run(&program, &job_args, None, Duration::from_secs(60))
                .ok()?;
        return (code == 0).then_some(stdout);
    }
    if gitoodo_core::agent_desktop::needs_bridge() {
        return gitoodo_core::agent_desktop::interactive_output(&native, &args, 60);
    }
    let output = gitoodo_core::agent_desktop::session_command(&native)
        .args(&args)
        .stdin(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .output()
        .ok()?;
    output.status.success().then_some(output.stdout)
}

/// `gitoodo desktop-turn --remote <base64 JSON>` on the machine that owns the desktop: one
/// request of a worker elsewhere, answered with one JSON line.
fn remote_turn_here(encoded: &str) -> ExitCode {
    use base64::{Engine as _, engine::general_purpose::STANDARD};
    use gitoodo_core::desktop_turn as turn;
    let Some(request) = STANDARD
        .decode(encoded)
        .ok()
        .and_then(|bytes| serde_json::from_slice::<turn::RemoteRequest>(&bytes).ok())
    else {
        err("gitoodo: unreadable desktop turn; update Gitoodo on both computers");
        return ExitCode::from(2);
    };
    let result = gitoodo_core::paths::state_dir()
        .map_err(|e| e.to_string())
        .and_then(|state| {
            if request.done {
                give_back(&state, &request.session)
                    .map(|_| "{}".to_owned())
                    .map_err(|e| e.to_string())
            } else if let Some(refused) = permission_turn(&state) {
                serde_json::to_string(&refused).map_err(|e| e.to_string())
            } else if request.probe {
                turn::peek(
                    &state,
                    turn::OWN,
                    &request.session,
                    now(),
                    turn::idle_seconds,
                    request.guard,
                )
                .map_err(|e| e.to_string())
                .and_then(|t| serde_json::to_string(&t).map_err(|e| e.to_string()))
            } else {
                take_and_note(&state, &request.session, &request.what, request.guard)
                    .map_err(|e| e.to_string())
                    .and_then(|t| serde_json::to_string(&t).map_err(|e| e.to_string()))
            }
        });
    match result {
        Ok(line) => {
            out(&line);
            ExitCode::SUCCESS
        }
        Err(e) => {
            err(&format!("gitoodo: cannot keep the desktop line: {e}"));
            ExitCode::FAILURE
        }
    }
}

/// Gives `desktop` back for `session`, here or on the machine that owns it.
fn release_turn(
    session: &str,
    desktop: &gitoodo_core::desktop_turn::Desktop,
) -> Result<(), String> {
    if desktop.own {
        let state = gitoodo_core::paths::state_dir().map_err(|e| e.to_string())?;
        give_back(&state, session).map_err(|e| e.to_string())?;
    } else {
        let request = gitoodo_core::desktop_turn::RemoteRequest {
            session: session.to_owned(),
            what: String::new(),
            guard: 0,
            done: true,
            probe: false,
        };
        remote_turn(desktop, &request)?;
    }
    Ok(())
}

/// `gitoodo desktop-turn [--on NAME] "WHAT"`: waits up to 100 s for a test desktop (the worker's
/// own without `--on`); `--done` gives it back.
pub fn desktop_turn(args: &[String]) -> ExitCode {
    use gitoodo_core::desktop_turn::Turn;
    if let [flag, encoded] = args
        && flag == "--remote"
    {
        return remote_turn_here(encoded);
    }
    let Some(session) = worker_session() else {
        err("gitoodo: desktop-turn is for workers; outside a worker the desktop needs no turn");
        return ExitCode::from(2);
    };
    let picked = split_on(args).and_then(|(on, rest)| Ok((worker_desktop(on)?, rest)));
    let (desktop, rest) = match picked {
        Ok(picked) => picked,
        Err(e) => {
            err(&format!("gitoodo: {e}"));
            return ExitCode::from(2);
        }
    };
    if rest.first().map(String::as_str) == Some("--done") {
        let released = release_turn(&session, &desktop);
        if let Some(file) = std::env::var_os(gitoodo_core::desktop_wait::ENV) {
            let _ = std::fs::remove_file(file);
        }
        return match released {
            Ok(()) => {
                out(&format!(
                    "OK: the desktop of {} is free again",
                    desktop.name
                ));
                ExitCode::SUCCESS
            }
            Err(e) => {
                err(&format!("gitoodo: {e}"));
                ExitCode::FAILURE
            }
        };
    }
    let what = rest.first().map(String::as_str).unwrap_or_default();
    let since = now();
    let deadline = std::time::Instant::now() + Duration::from_secs(100);
    // A request over SSH costs a connection; ask a remote desktop less often.
    let pause = Duration::from_secs(if desktop.own { 2 } else { 5 });
    loop {
        let result = match request_turn(&session, &desktop, what, since) {
            Ok(result) => result,
            Err(e) => {
                err(&format!("gitoodo: {e}"));
                return ExitCode::FAILURE;
            }
        };
        // Waiting helps against a holder or a person, not against a missing permission.
        let waits = matches!(result, Turn::Busy { .. } | Turn::Person);
        if !waits || std::time::Instant::now() >= deadline {
            out(&turn_message(&desktop.name, &result));
            return if result == Turn::Granted {
                ExitCode::SUCCESS
            } else {
                ExitCode::from(BUSY_EXIT)
            };
        }
        std::thread::sleep(pause);
    }
}

/// The exit code of `ssh` itself when it cannot connect (the remote command never ran).
const SSH_FAILED: i32 = 255;

/// Why a remote desktop step did not run: the connection, not Gitoodo there.
fn unreachable(name: &str) -> String {
    format!(
        "cannot reach {name} over SSH right now (asleep, switched off or on another network); \
         its desktop is not usable until it is back"
    )
}

/// Runs one Agent Desktop command on the worker computer `name` over SSH.
fn remote_desktop(name: &str, args: &[String]) -> ExitCode {
    let payload = serde_json::to_vec(args).unwrap_or_default();
    match run_remote(name, "desktop", "--encoded", &payload, true, true) {
        Ok((SSH_FAILED, _)) => {
            err(&format!("gitoodo: {}", unreachable(name)));
            ExitCode::FAILURE
        }
        Ok((code, stdout)) => {
            use std::io::Write as _;
            let _ = std::io::stdout().write_all(&stdout);
            if let Some(health) = session_health(code) {
                // That computer checked and repaired its session itself; here the record learns
                // it at once, so the dispatcher holds desktop work for it and the app guides the
                // person there until a check passes.
                note_host_session(name, health);
            } else if gitoodo_core::desktop_access::denied(&stdout) {
                // That machine notes the refusal itself; here the dispatcher's record of it
                // learns at once, so no further desktop work goes there until it is granted.
                note_host_denial(name);
            }
            ExitCode::from(u8::try_from(code).unwrap_or(1))
        }
        Err(e) => {
            err(&format!("gitoodo: {e}"));
            ExitCode::FAILURE
        }
    }
}

/// What the exit code of `gitoodo desktop` on a Windows worker computer says about its session:
/// nobody signed in or locked, or a session that starts nothing even after its repair.
fn session_health(code: i32) -> Option<gitoodo_core::desktop_session::Health> {
    use gitoodo_core::desktop_session::{Health, NO_SESSION_EXIT, STUCK_EXIT};
    match code {
        NO_SESSION_EXIT => Some(Health::SignedOut),
        STUCK_EXIT => Some(Health::Stuck),
        _ => None,
    }
}

/// Marks the worker computer `name` in this machine's records with its session fault (the app
/// shows the recovery card, the dispatcher holds desktop work for it) and tells the worker not to
/// ask about it.
fn note_host_session(name: &str, health: gitoodo_core::desktop_session::Health) {
    let missing = health.missing().unwrap_or_default();
    err(&format!(
        "gitoodo: {}",
        gitoodo_core::desktop_session::down_message(name, missing)
    ));
    tracing::warn!(
        event = "desktop_session.host_down",
        host = %name,
        missing = %missing,
        "a worker's desktop command found the Windows session of another computer not working"
    );
    if let Ok(dir) = gitoodo_core::paths::config_dir() {
        save_host_session(&dir, name, health);
    }
}

fn save_host_session(
    dir: &std::path::Path,
    name: &str,
    health: gitoodo_core::desktop_session::Health,
) {
    use gitoodo_core::desktop_rollout as rollout;

    let records = rollout::load_records(dir);
    if let Some((host, record)) = records
        .iter()
        .find(|(host, _)| host.eq_ignore_ascii_case(name))
        && let Some(updated) =
            rollout::with_permissions(record, &gitoodo_core::desktop_session::permissions(health))
        && let Err(error) = rollout::save_record(dir, host, Some(updated))
    {
        tracing::warn!(event = "desktop_rollout", host, %error, "session fault not recorded");
    }
}

/// Marks the worker computer `name` as waiting for a desktop permission in this machine's
/// records (the app shows it and the dispatcher holds desktop work for it).
fn note_host_denial(name: &str) {
    use gitoodo_core::desktop_rollout as rollout;
    let records = gitoodo_core::paths::config_dir()
        .ok()
        .map(|state| (rollout::load_records(&state), state));
    let record = records.as_ref().and_then(|(all, _)| all.get(name));
    let missing = match record {
        Some(record) if !record.missing.is_empty() => record.missing.clone(),
        _ => vec!["accessibility".to_owned()],
    };
    err(&format!(
        "gitoodo: macOS refused desktop control on {name}: {} is missing for Gitoodo there. Gitoodo asks the person in the app itself; do not ask about it and do not open or change security settings. Do the work that needs no desktop and check without it where you can.",
        permission_names(&missing)
    ));
    let (Some(record), Some((_, state))) = (record, records.as_ref()) else {
        return;
    };
    let permissions: Vec<gitoodo_core::agent_desktop::Permission> = missing
        .iter()
        .map(|name| gitoodo_core::agent_desktop::Permission {
            name: name.clone(),
            state: "denied".to_owned(),
        })
        .collect();
    if let Some(updated) = rollout::with_permissions(record, &permissions) {
        let _ = rollout::save_record(state, name, Some(updated));
    }
    tracing::warn!(
        event = "desktop_access.denied",
        host = %name,
        missing = %missing.join(","),
        "a worker's desktop command on another computer was refused for a missing macOS permission"
    );
}

/// After Agent Desktop refused a command for a missing permission: reads the grants in the same
/// context, notes them for the app and the dispatcher, and tells the worker not to ask.
fn report_denial(machine: &str) {
    use gitoodo_core::desktop_access as access;
    let Ok(state) = gitoodo_core::paths::state_dir() else {
        return;
    };
    let permissions = access::read_blocking().unwrap_or_else(|| {
        vec![gitoodo_core::agent_desktop::Permission {
            name: "accessibility".to_owned(),
            state: "denied".to_owned(),
        }]
    });
    // As a job of the service's program (from SSH) this process is the client itself.
    let identity = std::env::var_os(gitoodo_core::gui_session::MARK_ENV)
        .is_some()
        .then(access::identity_here)
        .flatten();
    let record = access::note(
        &state,
        permissions,
        identity.as_ref(),
        access::Source::Denial,
        now(),
    );
    let missing = record.missing();
    if missing.is_empty() {
        return;
    }
    err(&format!(
        "gitoodo: macOS refused desktop control on {machine}: {} is missing for Gitoodo Service, the program the workers run under. Gitoodo asks the person in the app itself; do not ask about it and do not open or change security settings. Do the work that needs no desktop and check without it where you can.",
        permission_names(&missing)
    ));
}

/// Parses `desktop-access [--request] [--reset accessibility,screen_recording]`.
pub(crate) fn parse_access(rest: &[&str]) -> Result<crate::Command, String> {
    let mut request = false;
    let mut reset = Vec::new();
    let mut words = rest.iter();
    while let Some(word) = words.next() {
        match *word {
            "--request" => request = true,
            "--reset" => {
                let list = words.next().ok_or("--reset needs permission names")?;
                reset.extend(
                    list.split(',')
                        .filter(|n| gitoodo_core::desktop_access::tcc_service(n).is_some())
                        .map(str::to_owned),
                );
            }
            other => return Err(format!("desktop-access: unknown argument {other}")),
        }
    }
    Ok(crate::Command::DesktopAccess { request, reset })
}

/// `gitoodo desktop-access`: the grants of the workers' desktop control as this program sees
/// them (the app starts it as a job of the service's program, so they are the workers'); with
/// `--request` the system asks for the missing ones first. Prints the record as one JSON line.
pub fn desktop_access(request: bool, reset: &[String]) -> ExitCode {
    use gitoodo_core::desktop_access as access;
    let Ok(state) = gitoodo_core::paths::state_dir() else {
        err("gitoodo: no state folder");
        return ExitCode::FAILURE;
    };
    if request {
        access::request_blocking(reset);
    }
    let Some(permissions) = access::read_blocking() else {
        err("gitoodo: Agent Desktop does not answer here");
        return ExitCode::FAILURE;
    };
    let record = access::note(
        &state,
        permissions,
        access::identity_here().as_ref(),
        access::Source::Check,
        now(),
    );
    match serde_json::to_string(&record) {
        Ok(line) => {
            out(&line);
            ExitCode::SUCCESS
        }
        Err(e) => {
            err(&format!("gitoodo: {e}"));
            ExitCode::FAILURE
        }
    }
}

/// Decodes `--encoded <base64 JSON>` arguments sent by [`remote_desktop`].
fn decode_args(encoded: &str) -> Option<Vec<String>> {
    use base64::{Engine as _, engine::general_purpose::STANDARD};
    serde_json::from_slice(&STANDARD.decode(encoded).ok()?).ok()
}

/// Runs Agent Desktop with `args` (`[--on NAME] <command> ...`), in the desktop session when this
/// is an SSH session. In a worker it first takes its turn at that desktop; another machine's
/// desktop is reached over SSH.
pub fn desktop(args: &[String]) -> ExitCode {
    if args == ["guide"] {
        use gitoodo_core::desktop_turn::{desktops_from_env, elsewhere_from_env};
        out(&gitoodo_core::orchestration::brief::desktop_rule(
            &desktops_from_env(),
            &elsewhere_from_env().desktops,
        ));
        return ExitCode::SUCCESS;
    }
    // Whether this command runs inside a worker's turn at this machine's desktop: its end is
    // then noted, so input after it counts as a person's and ends the turn.
    let mut in_turn = false;
    let args = match args {
        [flag, encoded] if flag == "--encoded" => match decode_args(encoded) {
            Some(args) => {
                // A worker elsewhere took its turn here first (`desktop-turn --remote`).
                in_turn = true;
                args
            }
            None => {
                err("gitoodo: unreadable desktop command; update Gitoodo on both computers");
                return ExitCode::from(2);
            }
        },
        _ => {
            let (on, rest) = match split_on(args) {
                Ok(split) => split,
                Err(e) => {
                    err(&format!("gitoodo: {e}"));
                    return ExitCode::from(2);
                }
            };
            if worker_session().is_none() && in_worker() {
                err(
                    "gitoodo: no desktop is open to this worker (desktop use is off on the computers it can reach); ask instead",
                );
                return ExitCode::from(2);
            }
            if let Some(session) = worker_session() {
                let desktop = match worker_desktop(on) {
                    Ok(desktop) => desktop,
                    Err(e) => {
                        err(&format!("gitoodo: {e}"));
                        return ExitCode::from(2);
                    }
                };
                match request_turn(&session, &desktop, "", now()) {
                    Ok(gitoodo_core::desktop_turn::Turn::Granted) => {}
                    Ok(other) => {
                        err(&turn_message(&desktop.name, &other));
                        return ExitCode::from(BUSY_EXIT);
                    }
                    Err(e) => {
                        err(&format!("gitoodo: {e}"));
                        return ExitCode::FAILURE;
                    }
                }
                if !desktop.own {
                    return remote_desktop(&desktop.name, rest);
                }
                in_turn = true;
            } else if let Some(name) = on {
                return remote_desktop(name, rest);
            }
            rest.to_vec()
        }
    };
    let args = args.as_slice();
    let Some(native) = gitoodo_core::agent_desktop::installed() else {
        err(
            "gitoodo: Agent Desktop is not installed here; press Install for this computer in Gitoodo's worker settings",
        );
        return ExitCode::from(127);
    };
    let mut refused = false;
    let code = if gitoodo_core::gui_session::needed() {
        // From SSH the command runs as a job of the service's program in the desktop session:
        // macOS then checks the grants of the program the workers run under, not of Agent
        // Desktop itself. That job notes a refusal; here it is only passed on.
        let (program, job_args) = match gitoodo_core::desktop_access::service_client() {
            Some(client) => {
                let mut all = vec!["desktop".to_owned()];
                all.extend(args.iter().cloned());
                (client, all)
            }
            None => (native.clone(), args.to_vec()),
        };
        gitoodo_core::gui_session::run(&program, &job_args, None, Duration::from_secs(300)).map(
            |(code, stdout)| {
                use std::io::Write as _;
                let _ = std::io::stdout().write_all(&stdout);
                code
            },
        )
    } else if gitoodo_core::agent_desktop::needs_bridge() {
        bridged(&native, args, !in_turn || worker_session().is_some())
    } else if cfg!(target_os = "macos")
        && let Some(answered) = explained_permissions(&native, args)
    {
        Ok(answered)
    } else if cfg!(target_os = "macos") {
        // The reply is read for a refusal (`PERM_DENIED`) and passed on unchanged.
        std::process::Command::new(&native)
            .args(args)
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::inherit())
            .output()
            .map(|o| {
                use std::io::Write as _;
                let _ = std::io::stdout().write_all(&o.stdout);
                let _ = std::io::stdout().flush();
                refused = gitoodo_core::desktop_access::denied(&o.stdout);
                o.status.code().unwrap_or(1)
            })
    } else {
        gitoodo_core::agent_desktop::session_command(&native)
            .args(args)
            .status()
            .map(|s| s.code().unwrap_or(1))
    };
    if in_turn && let Ok(state) = gitoodo_core::paths::state_dir() {
        let _ = gitoodo_core::desktop_turn::acted(&state, gitoodo_core::desktop_turn::OWN, now());
    }
    if refused {
        report_denial("this computer");
    }
    match code {
        Ok(code) => ExitCode::from(u8::try_from(code).unwrap_or(1)),
        Err(e) => {
            err(&format!("gitoodo: cannot run Agent Desktop: {e}"));
            ExitCode::FAILURE
        }
    }
}

/// Windows from SSH: Agent Desktop in the interactive session through the bridge, with the
/// session's self-check (`desktop_session`). `status`, the main computer's check of this one,
/// checks and repairs the session first and ends with its exit code when it does not work
/// (124 nobody signed in or locked, 125 signed in but starting nothing). A command no session
/// answered checks and repairs at once: once it works again the exit code is 75 (try again after
/// looking, delivery unknown), else the session's. `tell` prints the worker's reason here; a
/// command from the main computer leaves that to it, which knows this computer's name.
fn bridged(native: &std::path::Path, args: &[String], tell: bool) -> std::io::Result<i32> {
    use gitoodo_core::desktop_session as session;
    let check = || match gitoodo_core::paths::state_dir() {
        Ok(state) => session::check_here(&state, now()),
        Err(_) => session::check(&mut session::Windows).health,
    };
    let here = || {
        gitoodo_core::desktop_turn::desktops_from_env()
            .into_iter()
            .find(|d| d.own)
            .map_or_else(|| "this computer".to_owned(), |d| d.name)
    };
    let status = args.len() == 1 && args[0] == "status";
    if status {
        let health = check();
        if let (Some(code), Some(missing)) = (health.exit_code(), health.missing()) {
            err(&format!(
                "gitoodo: {}",
                session::down_message(&here(), missing)
            ));
            return Ok(code);
        }
    }
    let code = gitoodo_core::agent_desktop::interactive(native, args)?;
    // A successful session probe followed by a slow status command is not a sign-out.
    if status && code == session::NO_SESSION_EXIT {
        return Ok(i32::from(BUSY_EXIT));
    }
    if code != session::NO_SESSION_EXIT {
        return Ok(code);
    }
    let health = check();
    match (health.exit_code(), health.missing()) {
        (Some(code), Some(missing)) => {
            if tell {
                err(&format!(
                    "gitoodo: {}",
                    session::down_message(&here(), missing)
                ));
            }
            Ok(code)
        }
        _ => {
            err(
                "gitoodo: the desktop session had hung; Gitoodo ended its own stuck helpers and it \
                 runs commands again. Whether your command arrived is unknown: look (for example \
                 `gitoodo desktop snapshot`) before you repeat it. Do not ask anyone about it.",
            );
            Ok(i32::from(BUSY_EXIT))
        }
    }
}

/// `permissions --request` and `permissions --guide` in the desktop session of a Mac (#1487):
/// before the system asks for a missing grant, a window of Gitoodo's own tells the person here
/// what it is for and which entry to switch on; only "Open System Settings" lets the system ask
/// and opens the pane. After "Later" or no answer the request only reads the state, and the
/// guide that follows leaves System Settings closed. `None` for every other command, and when
/// nothing is missing (Agent Desktop then runs as usual). Returns the exit code.
fn explained_permissions(native: &std::path::Path, args: &[String]) -> Option<i32> {
    use gitoodo_core::{desktop_access as access, desktop_explain as explain};
    let [command, flag] = args else {
        return None;
    };
    if command != "permissions" {
        return None;
    }
    let state = gitoodo_core::paths::state_dir().ok()?;
    match flag.as_str() {
        "--guide" => {
            let held = explain::load(&state).is_some_and(|a| a.holds_guide(now()));
            if held {
                tracing::info!(
                    event = "desktop_access.guide_held",
                    "the person here chose Later; System Settings stay closed"
                );
                out("{}");
                return Some(0);
            }
            None
        }
        "--request" => {
            let reply = access::run_blocking(native, &["permissions"], Duration::from_secs(30))?;
            let missing: Vec<String> = gitoodo_core::agent_desktop::parse_permissions(&reply)?
                .iter()
                .filter(|p| gitoodo_core::agent_desktop::blocking(p))
                .filter(|p| access::tcc_service(&p.name).is_some())
                .map(|p| p.name.clone())
                .collect();
            if missing.is_empty() {
                return None;
            }
            let entry = access::identity_here().map_or_else(
                || gitoodo_core::service_launcher::FILE_NAME.to_owned(),
                |i| explain::entry_name(&i.client),
            );
            let texts = explain::texts(explain::locale_here(), &missing, &entry);
            let choice = explain::ask_blocking(&texts);
            explain::save(&state, explain::Answer { choice, at: now() });
            tracing::info!(
                event = "desktop_access.explained",
                choice = ?choice,
                missing = %missing.join(","),
                "the person here saw why the workers need desktop permissions"
            );
            if choice != explain::Choice::Open {
                use std::io::Write as _;
                let _ = std::io::stdout().write_all(&reply);
                let _ = std::io::stdout().flush();
                return Some(0);
            }
            let asked = std::process::Command::new(native)
                .args(["permissions", "--request"])
                .stdout(std::process::Stdio::piped())
                .stderr(std::process::Stdio::inherit())
                .output();
            explain::open_settings(&missing[0]);
            match asked {
                Ok(o) => {
                    use std::io::Write as _;
                    let _ = std::io::stdout().write_all(&o.stdout);
                    let _ = std::io::stdout().flush();
                    Some(o.status.code().unwrap_or(1))
                }
                Err(e) => {
                    err(&format!("gitoodo: cannot run Agent Desktop: {e}"));
                    Some(1)
                }
            }
        }
        _ => None,
    }
}

/// Prints the assistant lines of the machine check; on macOS over SSH measured in the desktop
/// session, where workers run and the keychain is open.
pub async fn worker_check() -> ExitCode {
    if gitoodo_core::gui_session::needed()
        && let Ok(exe) = std::env::current_exe()
    {
        return match gitoodo_core::gui_session::run(
            &exe,
            &["worker-check".to_owned()],
            None,
            Duration::from_secs(120),
        ) {
            Ok((0, lines)) => {
                out(String::from_utf8_lossy(&lines).trim_end());
                ExitCode::SUCCESS
            }
            _ => ExitCode::FAILURE,
        };
    }
    let lines = gitoodo_core::worker_setup::check_lines().await;
    if lines.is_empty() {
        return ExitCode::FAILURE;
    }
    out(lines.trim_end());
    ExitCode::SUCCESS
}

#[cfg(test)]
mod desktop_tests {
    use super::*;

    #[test]
    fn an_unreachable_machine_is_not_reported_as_outdated() {
        let text = unreachable("macbook");
        assert!(text.contains("cannot reach macbook"));
        assert!(!text.contains("update Gitoodo"));
    }

    /// A worker on a worker computer never reaches another machine's desktop, not even through
    /// the settings fallback; it is told the desktop is registered and how to hand over.
    #[test]
    fn a_worker_computer_never_looks_another_desktop_up() {
        use gitoodo_core::desktop_turn::{Desktop, Elsewhere};
        let desktop = |name: &str, platform: &str, own: bool| Desktop {
            name: name.into(),
            platform: platform.into(),
            guard: 0,
            own,
            needs_permission: false,
        };
        let own = [desktop("macbook-setup", "macos", true)];
        let elsewhere = Elsewhere {
            here: "macbook-setup".into(),
            desktops: vec![desktop("hpbox", "windows", false)],
        };
        let found = |_: &str| Some(Ok(desktop("hpbox", "windows", false)));
        let refused = pick_desktop(&own, &elsewhere, Some("hpbox"), true, found).unwrap_err();
        assert!(
            refused.contains("hpbox is a test desktop of this Gitoodo"),
            "{refused}"
        );
        assert!(refused.contains("needs --desktop hpbox"), "{refused}");
        // A list from an older dispatcher: no other desktop named, still the hand-over.
        let older =
            pick_desktop(&own, &Elsewhere::default(), Some("hpbox"), true, found).unwrap_err();
        assert!(older.contains("needs --desktop hpbox"), "{older}");
        // On the main machine the settings fallback still finds a machine missing from the list.
        assert_eq!(
            pick_desktop(&own, &Elsewhere::default(), Some("hpbox"), false, found)
                .unwrap()
                .name,
            "hpbox"
        );
        assert_eq!(
            pick_desktop(&own, &elsewhere, None, true, found)
                .unwrap()
                .name,
            "macbook-setup"
        );
    }

    #[test]
    fn on_is_split_off_the_front_only() {
        let words = |list: &[&str]| list.iter().map(|w| (*w).to_owned()).collect::<Vec<_>>();
        let args = words(&["--on", "winpc", "snapshot", "-i"]);
        let (on, rest) = split_on(&args).unwrap();
        assert_eq!(on, Some("winpc"));
        assert_eq!(rest, &args[2..]);
        let args = words(&["click", "--on", "x"]);
        assert_eq!(split_on(&args).unwrap(), (None, &args[..]));
        assert!(split_on(&words(&["--on"])).is_err());
        assert!(split_on(&words(&["--on", "--done"])).is_err());
    }

    /// #1159: a machine missing from the list a worker got at its start is read from the
    /// current settings: allowed and set up there counts, with the system its check noted.
    #[test]
    fn a_machine_set_up_after_the_start_is_found_in_the_settings() {
        use gitoodo_core::desktop_rollout::HostRecord;
        use gitoodo_core::orchestration::config::{DesktopUse, HostConfig};
        let host = HostConfig {
            name: "hpbox".into(),
            ssh: "hpbox".into(),
            platform: Some("windows".into()),
            desktop: DesktopUse::WhenIdle { idle_seconds: 600 },
            ..HostConfig::default()
        };
        let ready = HostRecord {
            asked_at: None,
            version: Some("0.4.0".into()),
            error: None,
            needs_permission: false,
            missing: Vec::new(),
            at: 1,
        };
        let records = [("hpbox".to_owned(), ready.clone())].into_iter().collect();
        let desktop = desktop_of_host(&host, &records).unwrap();
        assert_eq!(
            (
                desktop.name.as_str(),
                desktop.platform.as_str(),
                desktop.guard,
                desktop.own
            ),
            ("hpbox", "windows", 600, false)
        );
        let why = |host: &HostConfig, records: &std::collections::BTreeMap<_, _>| {
            desktop_of_host(host, records).unwrap_err()
        };
        let none = std::collections::BTreeMap::new();
        assert!(why(&host, &none).contains("not set up on hpbox"));
        let off = HostConfig {
            desktop: DesktopUse::Off,
            ..host.clone()
        };
        assert!(why(&off, &records).contains("not allowed on hpbox"));
        let pending = HostConfig {
            setup_pending: true,
            ..host.clone()
        };
        assert!(why(&pending, &records).contains("being set up"));
        let unknown = HostConfig {
            platform: None,
            ..host
        };
        assert!(why(&unknown, &records).contains("not known yet"));
    }

    #[test]
    fn messages_name_the_machine() {
        use gitoodo_core::desktop_turn::Turn;
        assert!(turn_message("winpc", &Turn::Granted).contains("desktop of winpc"));
        assert!(turn_message("mac", &Turn::Person).contains("someone works at mac"));
    }

    /// #1451: a missing permission is an instruction to go on, never to ask or open settings.
    #[test]
    fn a_missing_permission_says_go_on_without_asking() {
        use gitoodo_core::desktop_turn::Turn;
        let text = turn_message(
            "mac",
            &Turn::Permission {
                missing: vec!["accessibility".into(), "screen_recording".into()],
            },
        );
        assert!(text.starts_with("PERMISSION:"));
        assert!(text.contains("on mac"));
        assert!(text.contains("Accessibility and Screen Recording"));
        assert!(text.contains("do not ask about it"));
        assert!(text.contains("Gitoodo Service"));
        let none = turn_message("mac", &Turn::Permission { missing: vec![] });
        assert!(none.contains("a permission missing"));
    }

    /// A Windows session that starts nothing is Gitoodo's fault to handle: the worker gets the
    /// `DESKTOP_DOWN` reason with the hand-back, never a question to ask.
    #[test]
    fn a_broken_windows_session_is_reported_as_down_not_asked() {
        use gitoodo_core::desktop_session::Health;
        use gitoodo_core::desktop_turn::Turn;
        let text = turn_message(
            "hpbox",
            &Turn::Permission {
                missing: vec!["session_stuck".into()],
            },
        );
        assert!(text.starts_with("DESKTOP_DOWN: desktop control on hpbox"));
        assert!(text.contains("Never ask anyone about it"));
        assert!(text.contains("gitoodo worker needs --desktop hpbox"));
        let signed_out = turn_message(
            "hpbox",
            &Turn::Permission {
                missing: vec!["interactive_session".into()],
            },
        );
        assert!(signed_out.starts_with("DESKTOP_DOWN:"));
        assert_eq!(session_health(124), Some(Health::SignedOut));
        assert_eq!(session_health(125), Some(Health::Stuck));
        assert_eq!(session_health(75), None);
        assert_eq!(session_health(0), None);
    }

    #[test]
    fn remote_turn_session_fault_updates_the_record_used_for_hand_back() {
        use gitoodo_core::desktop_rollout::{self as rollout, HostRecord};
        use gitoodo_core::desktop_session::{Health, SIGNED_OUT, STUCK, permissions};
        use gitoodo_core::desktop_turn::Turn;

        let dir = tempfile::tempdir().unwrap();
        let ready = HostRecord {
            version: Some("1.0.0".into()),
            error: None,
            needs_permission: false,
            missing: Vec::new(),
            at: 1,
            asked_at: None,
        };
        rollout::save_record(dir.path(), "WinPC", Some(ready.clone())).unwrap();
        let record = || rollout::load_records(dir.path()).remove("WinPC").unwrap();

        record_remote_turn(
            dir.path(),
            "winpc",
            &Turn::Permission {
                missing: vec!["accessibility".into()],
            },
        );
        assert_eq!(record(), ready);

        for fault in [SIGNED_OUT, STUCK] {
            record_remote_turn(
                dir.path(),
                "winpc",
                &Turn::Permission {
                    missing: vec![fault.into()],
                },
            );
            let down = record();
            assert!(down.needs_permission);
            assert_eq!(session_fault(&down.missing), Some(fault));
            assert_eq!(
                rollout::with_permissions(&down, &permissions(Health::Ok)),
                Some(ready.clone()),
            );
        }
    }

    #[test]
    fn desktop_access_reads_request_and_known_resets_only() {
        let parsed = |args: &[&str]| match parse_access(args) {
            Ok(crate::Command::DesktopAccess { request, reset }) => (request, reset),
            other => panic!("{:?}", other.err()),
        };
        assert_eq!(parsed(&[]), (false, vec![]));
        assert_eq!(parsed(&["--request"]), (true, vec![]));
        assert_eq!(
            parsed(&[
                "--request",
                "--reset",
                "accessibility,bogus,screen_recording"
            ]),
            (
                true,
                vec!["accessibility".to_owned(), "screen_recording".to_owned()]
            )
        );
        assert!(parse_access(&["--reset"]).is_err());
        assert!(parse_access(&["--now"]).is_err());
    }
}
