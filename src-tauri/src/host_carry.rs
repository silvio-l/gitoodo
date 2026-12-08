//! "Take my setup along" in the settings (`gitoodo_core::carry`): what this computer would carry
//! to its worker machines (names only: files, credentials by name, what stays here and why,
//! the programs the machines need of their own), and the choice per machine. The dispatcher
//! does the carrying; no file content or credential value ever reaches the frontend.

use crate::commands::AppState;
use crate::error::CmdError;
use crate::hosts::error;
use crate::labels::{CONFIG_WRITE, orchestration};
use gitoodo_core::carry::{CredentialKind, Discovered, Program, Skipped};
use serde::Serialize;
use tauri::State;

/// One credential the carried setup references, by name.
#[derive(Debug, Serialize, PartialEq, Eq)]
pub struct CarryCredential {
    pub id: String,
    pub kind: CredentialKind,
    /// The variable the worker gets.
    pub env: String,
    /// The env file it comes from, home-relative.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub file: Option<String>,
    /// The CLI whose login it is.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub program: Option<String>,
}

/// What this computer carries, for the list on demand.
#[derive(Debug, Serialize, Default, PartialEq, Eq)]
pub struct CarryList {
    /// Home-relative paths of the carried files.
    pub files: Vec<String>,
    /// Git hooks configured by name (`hook.<name>`) besides the hook folder.
    pub git_hooks: Vec<String>,
    /// Whether the agents' own instructions and hooks are carried, per agent id.
    pub agents: Vec<&'static str>,
    pub credentials: Vec<CarryCredential>,
    /// What stays here, and why.
    pub skipped: Vec<Skipped>,
    /// Programs the setup calls that each machine needs of its own.
    pub programs: Vec<Program>,
}

fn list_of(found: &Discovered) -> CarryList {
    let m = &found.manifest;
    let mut agents = Vec::new();
    if m.claude.is_some() {
        agents.push("claude");
    }
    if m.codex.is_some() {
        agents.push("codex");
    }
    CarryList {
        files: m.files.iter().map(|f| f.rel.clone()).collect(),
        git_hooks: m.git.hooks.iter().map(|h| h.name.clone()).collect(),
        agents,
        credentials: m
            .credentials
            .iter()
            .map(|c| CarryCredential {
                id: c.id.clone(),
                kind: c.kind,
                env: c.env.clone(),
                file: c.file.clone(),
                program: c.program.clone(),
            })
            .collect(),
        skipped: m.skipped.clone(),
        programs: m.programs.clone(),
    }
}

/// What this computer would carry to its worker machines, read now (no value is read).
#[tauri::command]
pub async fn host_carry_list() -> Result<CarryList, CmdError> {
    tauri::async_runtime::spawn_blocking(|| {
        let env = |name: &str| std::env::var(name).ok();
        let run = gitoodo_core::carry::discover::run_program;
        let src = gitoodo_core::carry::discover::from_env(&env, &run, false)
            .ok_or_else(|| error("no_home", "this computer's home folder is unknown"))?;
        Ok(list_of(&gitoodo_core::carry::discover::discover(&src)))
    })
    .await
    .map_err(|e| error("carry_failed", e.to_string()))?
}

/// Whether worker machine `name` gets this computer's setup (`on`: `None` = the default, on
/// for the same person's machines), whether the carried setup wins over the machine's own
/// (`prefer`), and the credentials switched off for it (`off`, by id). Takes effect with a
/// round started at once.
#[tauri::command]
pub fn host_carry_set(
    state: State<'_, AppState>,
    name: String,
    on: Option<bool>,
    prefer: bool,
    off: Vec<String>,
) -> Result<(), CmdError> {
    {
        let _guard = CONFIG_WRITE
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let mut config = orchestration(&state)?;
        config
            .set_host_carry(&name, on, prefer, off)
            .map_err(|m| error("unknown_host", m))?;
        config.save(state.dir()).map_err(CmdError::Store)?;
    }
    tauri::async_runtime::spawn(async {
        // A usage round started at once also discovers again; the next poll carries the change.
        crate::dispatcher::dispatcher_recheck(gitoodo_core::agent::AgentKind::ClaudeCode).await;
    });
    Ok(())
}

/// A machine removed from the list that has not yet confirmed the drop of what this computer
/// gave it (`carry::revoke`); the card says it goes at the next contact.
#[derive(Debug, Serialize, PartialEq, Eq)]
pub struct CarryLeaving {
    pub name: String,
    /// When it was removed (seconds since the epoch).
    pub since: i64,
}

/// The removed machines that still hold this computer's setup or sign-ins.
pub fn leaving(config: &gitoodo_core::orchestration::config::Config) -> Vec<CarryLeaving> {
    let Ok(state_dir) = gitoodo_core::paths::state_dir() else {
        return Vec::new();
    };
    gitoodo_core::carry::revoke::load(&state_dir)
        .into_iter()
        .filter(|r| !config.hosts.iter().any(|h| r.is(h)))
        .map(|r| CarryLeaving {
            name: r.name,
            since: r.since,
        })
        .collect()
}

/// [`leaving`], read now (after the dispatcher confirmed a drop).
#[tauri::command]
pub fn host_carry_leaving(state: State<'_, AppState>) -> Result<Vec<CarryLeaving>, CmdError> {
    Ok(leaving(&orchestration(&state)?))
}

/// Drops what this computer carried to a machine that is being removed from the list (setup,
/// credentials, handed-on sign-ins). The drop is recorded first (`carry::revoke`), then tried
/// at once; a machine that cannot be reached now gets it from the dispatcher at its next
/// contact, and drops it by itself after `carry::lifetime::EXPIRY_DAYS` days without one.
pub fn drop_on(host: &gitoodo_core::orchestration::config::HostConfig) {
    use gitoodo_core::carry::{lifetime, revoke};
    let Ok(state_dir) = gitoodo_core::paths::state_dir() else {
        return;
    };
    let revocation = revoke::Revocation::of(host, lifetime::now_secs());
    if let Err(err) = revoke::add(&state_dir, revocation.clone()) {
        tracing::warn!(
            event = "host_carry_revoke",
            "the drop was not recorded: {err}"
        );
    }
    let machine = gitoodo_core::orchestration::local_host::system_host_name().unwrap_or_default();
    let source = gitoodo_core::dispatcher_rpc::main_host_id(&machine, &state_dir);
    tauri::async_runtime::spawn(async move {
        let result = revoke::deliver(&revocation.link(), &source).await;
        if result.is_ok()
            && let Err(err) = revoke::settle(&state_dir, &revocation.name, revocation.since)
        {
            tracing::warn!(
                event = "host_carry_revoke",
                "the drop was not settled: {err}"
            );
        }
        tracing::info!(
            event = "host_carry_dropped",
            dropped = result.is_ok(),
            "carried setup and sign-ins of the machine that left the list: removed, or at its next contact"
        );
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use gitoodo_core::agent::login_transfer::Secret;
    use gitoodo_core::carry::{CredentialRef, Manifest};

    #[test]
    fn the_list_names_credentials_and_never_holds_a_value() {
        let found = Discovered {
            manifest: Manifest {
                credentials: vec![CredentialRef {
                    id: "FORGE_TOKEN".into(),
                    kind: CredentialKind::Env,
                    env: "FORGE_TOKEN".into(),
                    file: None,
                    program: None,
                }],
                ..Manifest::default()
            },
            blobs: std::collections::BTreeMap::new(),
            values: vec![("FORGE_TOKEN".into(), Secret::new("very-secret-value"))],
        };
        let json = serde_json::to_string(&list_of(&found)).unwrap();
        assert!(json.contains("FORGE_TOKEN"));
        assert!(!json.contains("very-secret-value"));
    }
}
