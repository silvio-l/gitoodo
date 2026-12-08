//! The worker machine's side of "take my setup along" (`gitoodo_core::carry`): the `Setup*`
//! requests of a main host, and the overlay each worker of that main host gets here.
//!
//! The carried tree lives in this machine's state folder (`carried/<main host id>/`), the
//! credentials in its system store (`carry::vault`). The machine's own configuration, dotfiles
//! and agent settings are never written; only Gitoodo's workers see the carried setup, through
//! their environment (`GIT_CONFIG_GLOBAL`, `PATH`, the credential variables) and the agent's own
//! per-session arguments.

use gitoodo_core::agent::AgentKind;
use gitoodo_core::carry::overlay::{self, Root, Target, WorkerSecrets};
use gitoodo_core::carry::vault::Vault;
use gitoodo_core::carry::{self, TargetReport, lifetime};
use gitoodo_core::dispatcher_rpc::{Reply, Request};
use std::path::PathBuf;

fn state_dir() -> Result<PathBuf, String> {
    gitoodo_core::paths::state_dir().map_err(|e| e.to_string())
}

fn vault(source: &str, state: &std::path::Path) -> Vault {
    Vault::new(&carry::source_dir_name(source), state)
}

fn state_reply(root: &Root) -> Reply {
    let mut report: TargetReport = root.report();
    report.identity = carry::own_identity();
    Reply::SetupState(report)
}

fn error(message: impl Into<String>) -> Reply {
    Reply::Error {
        message: message.into(),
    }
}

/// Answers one `Setup*` request (file and keychain work, on a blocking thread).
pub(super) async fn handle(request: Request) -> Reply {
    tokio::task::spawn_blocking(move || handle_now(request))
        .await
        .unwrap_or_else(|_| error("the carried setup could not be handled"))
}

fn handle_now(request: Request) -> Reply {
    let state = match state_dir() {
        Ok(dir) => dir,
        Err(message) => return error(message),
    };
    // Every request but the drop is a contact of that source (`carry::lifetime`).
    if let Request::SetupState { source }
    | Request::SetupBlob { source, .. }
    | Request::SetupCommit { source, .. }
    | Request::SetupCredentials { source, .. } = &request
    {
        Root::new(&state, source).note_contact(lifetime::now_secs());
    }
    match request {
        Request::SetupState { source } => state_reply(&Root::new(&state, &source)),
        Request::SetupBlob {
            source,
            sha256,
            offset,
            data,
            last,
        } => {
            use base64::Engine as _;
            let Ok(bytes) = base64::engine::general_purpose::STANDARD.decode(data.as_bytes())
            else {
                return error("a part of the carried setup arrived damaged");
            };
            if bytes.len() > carry::BLOB_PART {
                return error("a part of the carried setup is too large");
            }
            match Root::new(&state, &source).receive(&sha256, offset, &bytes, last) {
                Ok(()) => Reply::Ok,
                Err(message) => error(message),
            }
        }
        Request::SetupCommit {
            source,
            manifest,
            prefer,
        } => {
            let root = Root::new(&state, &source);
            let env = |name: &str| std::env::var(name).ok();
            let Some(target) = Target::from_env(&env) else {
                return error("no home folder on this machine");
            };
            match root.commit(&manifest, &target, prefer) {
                Ok(applied) => {
                    tracing::info!(
                        event = "satellite.setup_applied",
                        source = %source,
                        not_used = applied.skipped.len(),
                        missing = applied.missing.len(),
                        "the carried setup is in place for Gitoodo's workers"
                    );
                    state_reply(&root)
                }
                Err(message) => error(message),
            }
        }
        Request::SetupCredentials {
            source,
            grants,
            revoke,
        } => {
            let root = Root::new(&state, &source);
            let result = root.credentials(&vault(&source, &state), &grants, &revoke);
            tracing::info!(
                event = "satellite.setup_credentials",
                source = %source,
                taken = grants.len(),
                revoked = revoke.len(),
                ok = result.is_ok(),
                "carried credentials updated"
            );
            match result {
                Ok(()) => state_reply(&root),
                Err(message) => error(message),
            }
        }
        Request::SetupDrop { source } => {
            Root::new(&state, &source).drop_all(&vault(&source, &state));
            tracing::info!(event = "satellite.setup_dropped", source = %source, "the carried setup was removed");
            Reply::Ok
        }
        _ => error("not a setup request"),
    }
}

/// Notes a contact of the main host `owner` (its claim on each poll): a source that keeps
/// polling keeps its carried setup here, also while it carries nothing new.
pub(super) fn note_contact(owner: &str) {
    let owner = owner.to_owned();
    tokio::task::spawn_blocking(move || {
        if let Ok(state) = state_dir() {
            Root::new(&state, &owner).note_contact(lifetime::now_secs());
        }
    });
}

/// Drops the carried setup of every main host that has not been in touch for
/// [`lifetime::EXPIRY_DAYS`] days: at the service's start and every
/// [`lifetime::CHECK_EVERY`] after, also when no main host ever connects again.
pub(super) async fn watch_expiry() {
    loop {
        let dropped = tokio::task::spawn_blocking(|| {
            let state = state_dir().ok()?;
            let vault = |name: &str| vault(name, &state);
            Some(lifetime::expire(
                &state,
                lifetime::now_secs(),
                lifetime::EXPIRY_SECS,
                &vault,
            ))
        })
        .await
        .ok()
        .flatten()
        .unwrap_or_default();
        for source in dropped {
            tracing::info!(
                event = "satellite.setup_expired",
                source = %source,
                days = lifetime::EXPIRY_DAYS,
                "the carried setup of a main host out of touch was removed"
            );
        }
        tokio::time::sleep(lifetime::CHECK_EVERY).await;
    }
}

/// `gitoodo satellite --drop-carried`: removes everything any main host carried to this
/// machine, credentials and the main computer's Claude Code sign-in included; prints
/// `dropped=<count>`.
pub fn drop_everything() -> std::process::ExitCode {
    let Ok(state) = state_dir() else {
        crate::err("gitoodo satellite --drop-carried: the state folder is unknown");
        return std::process::ExitCode::FAILURE;
    };
    let vault = |name: &str| vault(name, &state);
    let dropped = lifetime::drop_everything(&state, &vault);
    if let Some(store) = gitoodo_core::agent::claude_store::ClaudeStore::in_state_dir() {
        store.clear();
    }
    tracing::info!(
        event = "satellite.setup_dropped_here",
        sources = dropped.len(),
        "everything carried to this machine was removed"
    );
    crate::out(&format!("dropped={}", dropped.len()));
    std::process::ExitCode::SUCCESS
}

/// Applies the carried setup of the main host `owner` to a worker about to start here: its
/// agent's arguments, `GIT_CONFIG_GLOBAL`, the carried scripts' folders in front of `PATH` and
/// the credentials. The returned value holds the worker's private credential folder; dropping it
/// (when the worker ended) removes the folder. Nothing when that main host carried nothing.
pub(super) fn apply(
    owner: Option<&str>,
    agent: Option<AgentKind>,
    program: &str,
    args: &mut Vec<String>,
    env: &mut Vec<(String, String)>,
) -> Option<WorkerSecrets> {
    let source = owner?;
    let state = state_dir().ok()?;
    let root = Root::new(&state, source);
    let plan = root.plan()?;
    match agent {
        Some(kind) => overlay::apply_args(&plan, kind, args),
        None if super::is_claude_program(program) => {
            overlay::apply_args(&plan, AgentKind::ClaudeCode, args)
        }
        None => {}
    }
    apply_env(&plan, env);
    let has_own =
        |name: &str| env.iter().any(|(k, _)| k == name) || std::env::var_os(name).is_some();
    let secrets = match overlay::worker_secrets_for_agent(
        &plan,
        agent,
        &vault(source, &state),
        &has_own,
        env,
        plan.prefer,
    ) {
        Ok(s) => s,
        Err(message) => {
            tracing::warn!(event = "satellite.setup_credentials_failed", error = %message, "the worker starts without the carried credentials");
            return None;
        }
    };
    for (name, value) in &secrets.env {
        env.retain(|(k, _)| k != name);
        env.push((name.clone(), value.as_str().to_owned()));
    }
    Some(secrets)
}

/// `GIT_CONFIG_GLOBAL` (unless the worker has one) and the carried folders in front of `PATH`.
fn apply_env(plan: &overlay::Plan, env: &mut Vec<(String, String)>) {
    if let Some(config) = &plan.git_config
        && !env.iter().any(|(k, _)| k == "GIT_CONFIG_GLOBAL")
        && std::env::var_os("GIT_CONFIG_GLOBAL").is_none()
    {
        env.push((
            "GIT_CONFIG_GLOBAL".to_owned(),
            config.to_string_lossy().into_owned(),
        ));
    }
    if plan.path.is_empty() {
        return;
    }
    let current = env
        .iter()
        .find(|(k, _)| k == "PATH")
        .map(|(_, v)| std::ffi::OsString::from(v))
        .or_else(|| std::env::var_os("PATH"))
        .unwrap_or_default();
    let dirs: Vec<PathBuf> = plan
        .path
        .iter()
        .cloned()
        .chain(std::env::split_paths(&current))
        .collect();
    if let Ok(joined) = std::env::join_paths(dirs) {
        env.retain(|(k, _)| k != "PATH");
        env.push(("PATH".to_owned(), joined.to_string_lossy().into_owned()));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_overlay_reaches_the_worker_environment_only() {
        let plan = overlay::Plan {
            git_config: Some(PathBuf::from("/s/carried/m/gitconfig")),
            path: vec![PathBuf::from("/s/carried/m/home/bin")],
            ..overlay::Plan::default()
        };
        let mut env = vec![("PATH".to_owned(), "/usr/bin:/bin".to_owned())];
        apply_env(&plan, &mut env);
        let get = |k: &str| env.iter().find(|(n, _)| n == k).map(|(_, v)| v.clone());
        if std::env::var_os("GIT_CONFIG_GLOBAL").is_none() {
            assert_eq!(
                get("GIT_CONFIG_GLOBAL").as_deref(),
                Some("/s/carried/m/gitconfig")
            );
        }
        #[cfg(unix)]
        assert_eq!(
            get("PATH").as_deref(),
            Some("/s/carried/m/home/bin:/usr/bin:/bin")
        );
        // A worker that brings its own git configuration keeps it.
        let mut own = vec![("GIT_CONFIG_GLOBAL".to_owned(), "/own".to_owned())];
        apply_env(&plan, &mut own);
        assert_eq!(own[0].1, "/own");
        assert_eq!(
            own.iter().filter(|(k, _)| k == "GIT_CONFIG_GLOBAL").count(),
            1
        );
    }
}
