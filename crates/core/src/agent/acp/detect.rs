//! Detection of the chat agents: installed (binary on `PATH`, in the login shell's `PATH` or in a
//! common install folder) and logged in (existence of the CLI's own credential file; its contents
//! are never read).
//!
//! The settings and every chat start share one resolver, [`chat_readiness_at`]: the program the
//! settings call ready is the very path the chat starts, found with the program the user set for
//! the agent (#963) and the same folders the workers search. No chat starts a bare program name.

use super::profile::{Binary, credential_file, login_command, worker_binary};
use crate::agent::AgentKind;
use crate::agent::detect::{
    detect_program_in, ensure_login_dirs, home_dir, probe_version, search_dirs,
};
use crate::orchestration::config::AgentPrograms;
use serde::Serialize;
use std::path::{Path, PathBuf};

/// What is known about the login of an installed agent.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum LoginHint {
    /// The CLI's credential file exists.
    LoggedIn,
    /// No cheap check exists for this agent; the first prompt shows the truth.
    Unknown,
}

/// Whether an agent can be used, with a plain-English reason when it cannot.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum AgentReadiness {
    Ready {
        path: PathBuf,
        version: Option<String>,
        login: LoginHint,
    },
    NotInstalled {
        reason: String,
    },
    NotLoggedIn {
        path: PathBuf,
        version: Option<String>,
        reason: String,
    },
}

/// The pure part of the chat detection without a program set by the user: `dirs` are searched
/// for the program, `home` holds the CLI's credential file (existence only). `version` is called
/// with the found program.
#[must_use]
pub fn readiness_in(
    kind: AgentKind,
    dirs: &[PathBuf],
    home: Option<&Path>,
    version: impl FnOnce(&Path) -> Option<String>,
) -> AgentReadiness {
    chat_readiness_at(kind, None, dirs, home, version)
}

/// Whether `kind` can run a chat, and the program the chat starts (#338): the one resolver of the
/// settings list and of every chat start. `configured` is the program the user set for the agent
/// (#963, the one the workers start); `None` or empty finds the CLI in `dirs`.
///
/// Every agent's chat starts its own CLI, the same program its workers start: Claude Code and
/// Gemini CLI as they are, Codex as `codex app-server`. No agent needs an extra program.
#[must_use]
pub fn chat_readiness_at(
    kind: AgentKind,
    configured: Option<&str>,
    dirs: &[PathBuf],
    home: Option<&Path>,
    version: impl FnOnce(&Path) -> Option<String>,
) -> AgentReadiness {
    readiness_at(kind, worker_binary(kind), configured, dirs, home, version)
}

/// [`readiness_at`] without a program set by the user.
#[must_use]
pub fn readiness_for(
    kind: AgentKind,
    binary: Binary,
    dirs: &[PathBuf],
    home: Option<&Path>,
    version: impl FnOnce(&Path) -> Option<String>,
) -> AgentReadiness {
    readiness_at(kind, binary, None, dirs, home, version)
}

/// Whether `binary` of `kind` is installed and logged in, with the program the user set for this
/// agent (#963): a path must exist, a bare name is looked up in `dirs` instead of the agent's own
/// name. `None` or empty finds the agent's CLI by itself.
#[must_use]
pub fn readiness_at(
    kind: AgentKind,
    binary: Binary,
    configured: Option<&str>,
    dirs: &[PathBuf],
    home: Option<&Path>,
    version: impl FnOnce(&Path) -> Option<String>,
) -> AgentReadiness {
    let name = binary.name;
    let configured = configured.map(str::trim).filter(|p| !p.is_empty());
    let found = match configured {
        Some(program) if program.contains('/') || program.contains('\\') => {
            Some(PathBuf::from(program)).filter(|p| p.is_file())
        }
        Some(program) => detect_program_in(program, dirs),
        None if binary.program.is_empty() => None,
        None => detect_program_in(binary.program, dirs),
    };
    let Some(path) = found else {
        let reason = if configured.is_none() && binary.program.is_empty() {
            format!(
                "No program is set for the {name}. Enter its command in the dispatcher settings."
            )
        } else if configured.is_some() {
            format!(
                "The program set for {name} was not found. Correct its path in the dispatcher \
                 settings, or clear it so Gitoodo finds {name} by itself."
            )
        } else {
            format!(
                "{name} was not found on PATH, in the login shell's PATH or in the usual install \
                 folders. Install it with `{}`.",
                binary.install
            )
        };
        return AgentReadiness::NotInstalled { reason };
    };
    let version = version(&path);
    let login = match (credential_file(kind), home) {
        (Some(rel), Some(home)) if !home.join(rel).is_file() => {
            return AgentReadiness::NotLoggedIn {
                path,
                version,
                reason: format!(
                    "{name} is installed but not logged in. Run `{}` in a terminal and sign in.",
                    login_command(kind)
                ),
            };
        }
        (Some(_), Some(home))
            if kind == AgentKind::Gemini
                && crate::agent::login::gemini_subscription_login(home) =>
        {
            return AgentReadiness::NotLoggedIn {
                path,
                version,
                reason: GEMINI_SUBSCRIPTION_ENDED.to_owned(),
            };
        }
        (Some(_), Some(_)) => LoginHint::LoggedIn,
        _ => LoginHint::Unknown,
    };
    AgentReadiness::Ready {
        path,
        version,
        login,
    }
}

/// Why a Gemini CLI signed in with a Google account (`oauth-personal`) cannot work: Google serves
/// Gemini CLI only with an API key since 2026-06-18; a subscription runs on Antigravity.
pub const GEMINI_SUBSCRIPTION_ENDED: &str = "Google no longer serves Gemini CLI with a \
    subscription sign-in. Use Antigravity for a Google subscription, or give Gemini CLI an API \
    key.";

/// How long a verdict of `agy models` stands for the settings (a look at the list starts no CLI).
const ANTIGRAVITY_CHECK_TTL: std::time::Duration = std::time::Duration::from_secs(60);

/// The last verdict of `agy models` per program: (program, when, signed out).
static ANTIGRAVITY_CHECKED: std::sync::Mutex<Option<(PathBuf, std::time::Instant, bool)>> =
    std::sync::Mutex::new(None);

/// `found` with Antigravity's login as the CLI itself tells it (`agy models`, cached for a
/// minute): signed out is "not logged in"; a working login lists the account's models for the
/// settings. An unanswered check keeps the login unknown. Other agents pass unchanged.
async fn with_login(kind: AgentKind, found: AgentReadiness) -> AgentReadiness {
    use crate::agent::login::{AntigravityLogin, antigravity_check};
    let AgentReadiness::Ready {
        path,
        version,
        login,
    } = found
    else {
        return found;
    };
    if kind != AgentKind::Antigravity {
        return AgentReadiness::Ready {
            path,
            version,
            login,
        };
    }
    let kept = ANTIGRAVITY_CHECKED
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .clone()
        .filter(|(p, at, _)| *p == path && at.elapsed() < ANTIGRAVITY_CHECK_TTL)
        .map(|(_, _, out)| out);
    let signed_out = match kept {
        Some(out) => Some(out),
        None => match antigravity_check(&path).await {
            AntigravityLogin::Ready(_) => Some(false),
            AntigravityLogin::SignedOut => Some(true),
            AntigravityLogin::Unknown => None,
        },
    };
    if let Some(out) = signed_out {
        *ANTIGRAVITY_CHECKED
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) =
            Some((path.clone(), std::time::Instant::now(), out));
    }
    match signed_out {
        Some(true) => AgentReadiness::NotLoggedIn {
            path,
            version,
            reason: "Antigravity is installed but not signed in. Run `agy` in a terminal and \
                     sign in with your Google account."
                .to_owned(),
        },
        Some(false) => AgentReadiness::Ready {
            path,
            version,
            login: LoginHint::LoggedIn,
        },
        None => AgentReadiness::Ready {
            path,
            version,
            login,
        },
    }
}

/// Detects `kind` as a chat agent on this machine with the program the user set for it
/// (`programs`, #963): this process's `PATH`, the login shell's (read once, so an app started from
/// the Finder with a short `PATH` finds what the terminal finds) and the usual install folders.
/// Runs `--version` only; never starts a prompt. The path of a ready agent is the program the chat
/// starts.
pub async fn detect_readiness(kind: AgentKind, programs: &AgentPrograms) -> AgentReadiness {
    let _ = tokio::task::spawn_blocking(ensure_login_dirs).await;
    let found = chat_readiness_at(
        kind,
        Some(programs.get(kind)),
        &search_dirs(),
        home_dir().as_deref(),
        |_| None,
    );
    with_login(kind, with_version(found).await).await
}

/// Whether `kind` is installed and signed in on this machine, like [`detect_readiness`] without
/// running `--version` (for menus that list ready agents without showing versions, #2420).
pub async fn detect_readiness_fast(kind: AgentKind, programs: &AgentPrograms) -> AgentReadiness {
    let _ = tokio::task::spawn_blocking(ensure_login_dirs).await;
    let found = chat_readiness_at(
        kind,
        Some(programs.get(kind)),
        &search_dirs(),
        home_dir().as_deref(),
        |_| None,
    );
    with_login(kind, found).await
}

/// `found` with the `--version` of its program.
async fn with_version(found: AgentReadiness) -> AgentReadiness {
    match found {
        AgentReadiness::Ready { path, login, .. } => AgentReadiness::Ready {
            version: probe_version(&path).await,
            path,
            login,
        },
        AgentReadiness::NotLoggedIn { path, reason, .. } => AgentReadiness::NotLoggedIn {
            version: probe_version(&path).await,
            path,
            reason,
        },
        missing @ AgentReadiness::NotInstalled { .. } => missing,
    }
}

/// Every agent the chats can run on, in the order the settings list them (#425).
pub const CHAT_AGENTS: [AgentKind; 7] = AgentKind::ALL;

/// Whether an agent of the settings list can run a chat.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum RowState {
    Ready,
    NotInstalled,
    NotLoggedIn,
}

/// One agent of the settings list (#425): its state plus the command that fixes it, so the UI
/// can word the reason in the user's language. No path and no credential content.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct AgentRow {
    pub kind: AgentKind,
    pub name: &'static str,
    pub state: RowState,
    pub version: Option<String>,
    /// Only for a ready agent; `unknown` when the login cannot be checked cheaply (Claude Code).
    pub login: Option<LoginHint>,
    /// The install command (not installed) or the login command (not logged in).
    pub fix: Option<&'static str>,
    /// The same reason in plain English, for logs and as a fallback.
    pub reason: Option<String>,
    /// A state the UI words on its own: Gemini CLI's subscription sign-in no longer works.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub notice: Option<RowNotice>,
}

/// A row state beyond installed and signed in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum RowNotice {
    /// Gemini CLI is signed in with a Google account, which Google no longer serves
    /// ([`GEMINI_SUBSCRIPTION_ENDED`]): the subscription runs on Antigravity.
    SubscriptionEnded,
}

/// The settings row of `kind` for its detected chat `readiness`.
#[must_use]
pub fn agent_row(kind: AgentKind, readiness: AgentReadiness) -> AgentRow {
    agent_row_for(kind, worker_binary(kind), readiness)
}

/// [`agent_row`] for an explicit program: the install command is the one of `binary`.
#[must_use]
pub fn agent_row_for(kind: AgentKind, binary: Binary, readiness: AgentReadiness) -> AgentRow {
    let row = |state, version, login, fix, reason: Option<String>| AgentRow {
        kind,
        name: binary.name,
        state,
        version,
        login,
        fix,
        notice: (reason.as_deref() == Some(GEMINI_SUBSCRIPTION_ENDED))
            .then_some(RowNotice::SubscriptionEnded),
        reason,
    };
    match readiness {
        AgentReadiness::Ready { version, login, .. } => {
            row(RowState::Ready, version, Some(login), None, None)
        }
        AgentReadiness::NotInstalled { reason } => row(
            RowState::NotInstalled,
            None,
            None,
            Some(binary.install).filter(|fix| !fix.is_empty()),
            Some(reason),
        ),
        AgentReadiness::NotLoggedIn {
            version, reason, ..
        } => row(
            RowState::NotLoggedIn,
            version,
            None,
            Some(login_command(kind)),
            Some(reason),
        ),
    }
}

/// [`agent_row`] of every chat agent, found in `dirs` (or at the program the user set for the
/// agent, #963) with the credential files below `home`.
#[must_use]
pub fn agent_rows_in(
    programs: &AgentPrograms,
    dirs: &[PathBuf],
    home: Option<&Path>,
) -> Vec<AgentRow> {
    CHAT_AGENTS
        .iter()
        .map(|&kind| {
            let readiness = chat_readiness_at(kind, Some(programs.get(kind)), dirs, home, |_| None);
            agent_row(kind, readiness)
        })
        .collect()
}

/// The rows of the headless worker programs (#442): what the dispatcher steps (workers and
/// automations) start, found in `dirs` (or at the program the user set for the agent, #963)
/// with the credential files below `home`.
#[must_use]
pub fn worker_rows_in(
    programs: &AgentPrograms,
    dirs: &[PathBuf],
    home: Option<&Path>,
) -> Vec<AgentRow> {
    CHAT_AGENTS
        .iter()
        .map(|&kind| {
            let binary = worker_binary(kind);
            let configured = Some(programs.get(kind));
            agent_row_for(
                kind,
                binary,
                readiness_at(kind, binary, configured, dirs, home, |_| None),
            )
        })
        .collect()
}

/// [`worker_rows_in`] on this machine, with versions (`--version` only).
pub async fn detect_worker_rows(programs: &AgentPrograms) -> Vec<AgentRow> {
    let _ = tokio::task::spawn_blocking(ensure_login_dirs).await;
    let (dirs, home) = (search_dirs(), home_dir());
    let mut rows = Vec::with_capacity(CHAT_AGENTS.len());
    for kind in CHAT_AGENTS {
        let binary = worker_binary(kind);
        let configured = Some(programs.get(kind));
        let found = readiness_at(kind, binary, configured, &dirs, home.as_deref(), |_| None);
        let found = with_login(kind, with_version(found).await).await;
        rows.push(agent_row_for(kind, binary, found));
    }
    rows
}

/// [`agent_row`] of every chat agent on this machine, with versions (`--version` only); the same
/// resolver as every chat start ([`detect_readiness`]).
pub async fn detect_agent_rows(programs: &AgentPrograms) -> Vec<AgentRow> {
    let mut rows = Vec::with_capacity(CHAT_AGENTS.len());
    for kind in CHAT_AGENTS {
        rows.push(agent_row(kind, detect_readiness(kind, programs).await));
    }
    rows
}
