//! "Add remote machine" assistant (#429): scan and confirm the host key, sign in with a key or a
//! password, check the machine and save it. The work is `gitoodo_core::remote_machine`; the app
//! keeps passwords only in the system keychain and serves them to `ssh` through itself as askpass
//! helper ([`askpass`]), so a password never reaches a command line, file, log or message.

use std::path::PathBuf;

use gitoodo_core::agent::detect::home_dir;
use gitoodo_core::discovery::ssh_files::config_hosts;
use gitoodo_core::orchestration::config::{
    Config, HostConfig, HostRole, normalize_host_name, validate_host_name,
};
use gitoodo_core::remote_machine::{
    HostKey, KeyTest, KnownState, RemoteError, RemoteTools, Report, SignIn, Target,
    askpass_serve_from, check, default_known_hosts, find_alias, install_key, key_test,
    local_public_key, password_account, scan, transient_password_account, trust,
};
use gitoodo_core::secrets::{SecretStore as _, Token};
use serde::{Deserialize, Serialize};
use tauri::State;

use crate::commands::AppState;
use crate::error::CmdError;
use crate::hosts::{check_new, ensure_supported, error};
use crate::labels::{CONFIG_WRITE, orchestration};

impl From<RemoteError> for CmdError {
    fn from(err: RemoteError) -> Self {
        error(err.kind.as_str(), err.message)
    }
}

/// When the app runs as `SSH_ASKPASS` (the env names a keychain account), prints that password to
/// `ssh` on stdout and returns the exit code; otherwise `None` and the app starts normally.
#[must_use]
pub fn askpass() -> Option<std::process::ExitCode> {
    askpass_serve_from(&crate::keychain::store()).map(|ok| {
        if ok {
            std::process::ExitCode::SUCCESS
        } else {
            std::process::ExitCode::FAILURE
        }
    })
}

/// The typed machine, through the user's ssh config alias when it names one (the alias itself,
/// or its `HostName` with port and user), so `ssh` applies that whole `Host` block.
fn target(host: &str, port: u16, user: &str) -> Result<Target, CmdError> {
    let typed = Target::new(host, port, user)?;
    let alias = home_dir().and_then(|home| {
        let hosts = config_hosts(&home.join(".ssh").join("config"), &home);
        find_alias(&hosts, &typed.host, typed.port, &typed.user)
    });
    Ok(typed.via(alias))
}

fn known_hosts() -> Result<PathBuf, CmdError> {
    default_known_hosts().ok_or_else(|| error("tool_missing", "no home folder for known_hosts"))
}

/// The host key on first contact, or why it cannot be trusted.
#[derive(Debug, Serialize)]
pub struct ScanReply {
    pub algorithm: String,
    pub fingerprint: String,
    pub state: KnownState,
    /// The ssh config alias the machine is reached through, if any.
    pub alias: Option<String>,
    /// What that alias resolves to (`user@HostName`), for the note in the assistant.
    pub resolved: Option<String>,
}

/// Asks the machine for its host key (no sign-in) and compares it with `known_hosts`.
#[tauri::command]
pub async fn remote_scan(host: String, port: u16, user: String) -> Result<ScanReply, CmdError> {
    ensure_supported()?;
    let target = target(&host, port, &user)?;
    let (key, state): (HostKey, KnownState) =
        scan(&RemoteTools::from_env(), &target, &known_hosts()?).await?;
    Ok(ScanReply {
        algorithm: key.algorithm,
        fingerprint: key.fingerprint,
        state,
        alias: target.alias.as_ref().map(|a| a.alias.clone()),
        resolved: target
            .alias
            .as_ref()
            .map(|a| format!("{}@{}", target.effective_user(), a.host_name)),
    })
}

/// What the key test found; `message` is `ssh`'s own line for the technical details.
#[derive(Debug, Serialize)]
pub struct KeyTestReply {
    pub result: KeyTest,
    pub message: String,
}

/// Tries the user's keys once without any prompt and without saving anything, so the assistant
/// can preselect the sign-in method. `fingerprint` is the host key the user confirmed; a
/// different one now ends the test as `host_key_changed`.
#[tauri::command]
pub async fn remote_key_test(
    host: String,
    port: u16,
    user: String,
    fingerprint: String,
) -> Result<KeyTestReply, CmdError> {
    ensure_supported()?;
    let target = target(&host, port, &user)?;
    let tools = RemoteTools::from_env();
    let known_hosts = known_hosts()?;
    let (key, state) = scan(&tools, &target, &known_hosts).await?;
    if key.fingerprint != fingerprint || state == KnownState::Changed {
        return Ok(KeyTestReply {
            result: KeyTest::HostKeyChanged,
            message: String::new(),
        });
    }
    let (result, message) = key_test(&tools, &target, &key, &known_hosts).await;
    Ok(KeyTestReply { result, message })
}

/// How the user signs in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Method {
    Key,
    /// The password installs a key once and is forgotten (default for passwords).
    PasswordOnce,
    /// The password stays in the keychain and is used on every connection.
    PasswordKeep,
}

#[derive(Debug, Deserialize)]
pub struct ConnectRequest {
    pub name: String,
    pub host: String,
    pub port: u16,
    pub user: String,
    /// The fingerprint the user confirmed; must still be the one the host offers.
    pub fingerprint: String,
    pub method: Method,
    /// Only for the password methods; goes straight into the keychain.
    pub password: Option<String>,
    /// Worker machine (AI agents run there) or test machine (tests only, never an AI agent);
    /// absent: a worker machine, or the role the same machine had when added again.
    #[serde(default)]
    pub role: Option<HostRole>,
}

fn helper() -> Result<PathBuf, CmdError> {
    std::env::current_exe().map_err(|e| error("tool_missing", e.to_string()))
}

/// Stores the password under `account` and returns the sign-in that reads it from there.
fn password_sign_in(account: String, password: Option<String>) -> Result<SignIn, CmdError> {
    let password = password
        .filter(|p| !p.is_empty())
        .ok_or_else(|| error("auth_failed", "a password is needed for this sign-in"))?;
    crate::keychain::store()
        .set(&account, &Token::new(password))
        .map_err(|e| error("keychain", e.to_string()))?;
    Ok(SignIn::Password {
        helper: helper()?,
        account,
    })
}

/// Signs in the chosen way; a one-time password becomes a key login and is deleted again.
async fn sign_in(
    tools: &RemoteTools,
    target: &Target,
    known_hosts: &std::path::Path,
    request: &mut ConnectRequest,
) -> Result<SignIn, CmdError> {
    match request.method {
        Method::Key => Ok(SignIn::Key),
        Method::PasswordKeep => {
            password_sign_in(password_account(&request.name), request.password.take())
        }
        Method::PasswordOnce => {
            let account = transient_password_account(&request.name);
            let once = password_sign_in(account.clone(), request.password.take())?;
            let ssh_dir = known_hosts
                .parent()
                .map(std::path::Path::to_path_buf)
                .unwrap_or_default();
            let result = match local_public_key(tools, &ssh_dir).await {
                Ok(public) => install_key(tools, target, &once, known_hosts, &public).await,
                Err(e) => Err(e),
            };
            let _ = crate::keychain::store().delete(&account);
            result?;
            Ok(SignIn::Key)
        }
    }
}

/// Saves the machine with its shell (or keeps an identical entry from an earlier run of the
/// assistant).
fn save(
    state: &AppState,
    request: &ConnectRequest,
    target: &Target,
    report: &Report,
) -> Result<(), CmdError> {
    let _guard = CONFIG_WRITE
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let mut config = orchestration(state)?;
    let ssh = target.ssh_target();
    // The same machine added again keeps the worker maximum (#967) and the agents the user
    // switched off for it (#957).
    let earlier = config
        .hosts
        .iter()
        .find(|h| h.name == request.name && h.ssh == ssh);
    let max_workers = earlier.and_then(|h| h.max_workers);
    let agents_off = earlier.map(|h| h.agents_off.clone()).unwrap_or_else(|| {
        gitoodo_core::remote_machine::Agent::ALL
            .into_iter()
            .filter(|agent| !gitoodo_core::worker_setup::has_subscription(*agent))
            .map(|agent| agent.kind())
            .collect()
    });
    let setup_pending = earlier.is_none_or(|h| h.setup_pending);
    // Set up again: its desktop use stays as the user chose it (#995).
    let desktop = earlier.map(|h| h.desktop).unwrap_or_default();
    let role = request
        .role
        .or_else(|| earlier.map(|h| h.role))
        .unwrap_or_default();
    let mut entry = HostConfig {
        name: request.name.clone(),
        ssh,
        port: target.stored_port(),
        password: request.method == Method::PasswordKeep,
        max_workers,
        shell: report.shell,
        agents_off,
        // Set up again: what the user took back stays taken back (#1259).
        login_transfer_off: earlier
            .map(|h| h.login_transfer_off.clone())
            .unwrap_or_default(),
        // Likewise the choices about taking this computer's setup along.
        carry: earlier.and_then(|h| h.carry),
        carry_prefer: earlier.is_some_and(|h| h.carry_prefer),
        carry_off: earlier.map(|h| h.carry_off.clone()).unwrap_or_default(),
        setup_pending,
        desktop,
        platform: earlier.and_then(|h| h.platform.clone()),
        // Set up again: its former names keep meaning it (#2549).
        aliases: earlier.map(|h| h.aliases.clone()).unwrap_or_default(),
        role: HostRole::Worker,
        // Set up again: a CI runner set up there stays recorded, so it can still be removed.
        ci_runner: earlier.and_then(|h| h.ci_runner.clone()),
    };
    // A new test machine's desktop is free for checks at any time, unless chosen otherwise.
    entry.set_role(role);
    entry.note_platform(&report.os);
    config
        .hosts
        .retain(|h| !(h.name == entry.name && h.ssh == entry.ssh));
    check_new(&config, &entry.name, &entry.ssh)?;
    config.hosts.push(entry);
    config.save(state.dir()).map_err(CmdError::Store)
}

/// [`check_new`] as [`save`] will run it: the same machine under the same name may be added
/// again (it replaces itself).
fn check_free(config: &Config, name: &str, ssh: &str) -> Result<(), CmdError> {
    let mut config = config.clone();
    config.hosts.retain(|h| !(h.name == name && h.ssh == ssh));
    check_new(&config, name, ssh)
}

/// Trusts the confirmed host key, signs in, checks the machine (its shell and every coding agent,
/// #957, #958) and saves it. Missing pieces (git, agents, logins) do not block saving; the reply lists them with their next steps. The
/// assistant then checks the Gitoodo version of the saved machine (`host_version`, #441) and
/// offers `host_install` as its own step.
#[tauri::command]
pub async fn remote_connect(
    state: State<'_, AppState>,
    mut request: ConnectRequest,
) -> Result<Report, CmdError> {
    ensure_supported()?;
    // Names are label values the dispatcher matches without case: `PC840` is stored as `pc840`.
    request.name = normalize_host_name(&request.name);
    validate_host_name(&request.name).map_err(|m| error("invalid_name", m))?;
    let target = target(&request.host, request.port, &request.user)?;
    if orchestration(&state)?.names_this_machine(&request.name) {
        return Err(error(
            "local_name",
            format!("{} is this machine's name", request.name),
        ));
    }
    // Before any SSH work: a name another machine has fails here, not after the sign-in.
    check_free(&orchestration(&state)?, &request.name, &target.ssh_target())?;
    let tools = RemoteTools::from_env();
    let known_hosts = known_hosts()?;
    let (key, _) = scan(&tools, &target, &known_hosts).await?;
    trust(&target, &key, &request.fingerprint, &known_hosts)?;
    let sign_in = sign_in(&tools, &target, &known_hosts, &mut request).await?;
    let mut report = check(&tools, &target, &sign_in, &known_hosts).await?;
    if request.role == Some(HostRole::Test) {
        // A test machine runs no coding agent, so none missing there is a gap.
        report
            .missing
            .retain(|m| *m != gitoodo_core::remote_machine::Missing::NoAgent);
    }
    save(&state, &request, &target, &report)?;
    // The machine list shows the agents from this check until the next one (#957).
    if let Err(err) =
        gitoodo_core::host_checks::record(state.dir(), &request.name, report.agents.clone())
    {
        tracing::warn!(event = "host_check_record", "not kept: {err}");
    }
    Ok(report)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn methods_use_the_wire_names() {
        let m: Method = serde_json::from_str("\"password_once\"").unwrap();
        assert_eq!(m, Method::PasswordOnce);
    }
}
