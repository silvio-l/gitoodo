//! Serializable command errors. They carry a stable `kind` and a message; never secrets.

use serde::Serialize;

#[derive(Debug, Clone, thiserror::Error)]
pub enum CmdError {
    #[error("only http and https links can be opened")]
    UnsupportedUrl,
    #[error("invalid shortcut: {0}")]
    InvalidShortcut(String),
    /// Another application owns the shortcut, or the OS refused it.
    #[error("shortcut could not be registered: {0}")]
    ShortcutConflict(String),
    #[error("autostart failed: {0}")]
    Autostart(String),
    #[error("settings storage failed: {0}")]
    Store(String),
    #[error("window operation failed: {0}")]
    Window(String),
    #[error("the token must not be empty")]
    EmptyToken,
    /// 401 from the forge.
    #[error("the token was rejected by the server (401)")]
    TokenRejected,
    /// 403 from the forge; names the scope where the forge reveals it.
    #[error("the token lacks a permission (403){}", scope_suffix(.missing_scope))]
    TokenForbidden { missing_scope: Option<String> },
    #[error("the server is unreachable")]
    ForgeUnreachable,
    #[error("TLS error: the server certificate or handshake was rejected")]
    Tls,
    /// The forge redirected to another origin; not followed, so the token stayed put.
    #[error("the forge redirected to another host; check the server URL")]
    ForgeRedirected,
    /// 404 from the forge: wrong address, or not a Gitea/Forgejo/GitHub/GitLab API.
    #[error("the address was not found on the server (404)")]
    NotFound,
    #[error("the server reported an error ({status})")]
    ServerError { status: u16 },
    /// The answer was no valid API response (e.g. an HTML page or other JSON).
    #[error("the server sent an unexpected response")]
    UnexpectedResponse,
    #[error("the forge request failed: {0}")]
    ForgeFailure(String),
    #[error("rate limited{}", retry_suffix(.retry_after_secs))]
    RateLimited { retry_after_secs: Option<u64> },
    #[error("invalid answer: {0}")]
    InvalidAnswer(String),
    /// Another client answered this question first, or the forge already has the answer (#1873).
    #[error("the question is already answered ({})", .by.via())]
    AlreadyAnswered {
        by: gitoodo_core::answer_lock::AnsweredBy,
    },
    #[error("the forge prerequisites for closing are not met")]
    CloseBlocked,
    #[error("unknown account")]
    UnknownAccount,
    /// Not a forge login a question can go to (blank, a placeholder, a system account, #1511).
    #[error("not a login a question can go to")]
    InvalidLogin,
    #[error("this account is already added")]
    DuplicateAccount,
    #[error("keychain error: {0}")]
    Keychain(String),
    /// The keychain waits for the user's approval (`denied: false`) or the user declined its
    /// prompt; kind `keychain` with reason `access_needed` or `denied`.
    #[error("keychain error: {}", if *.denied { "keychain access was denied" } else { "keychain access needs approval" })]
    KeychainLocked { denied: bool },
    #[error("skill operation failed: {0}")]
    Skill(String),
    /// Chat webhook problem; the text is only the failure category, never the URL.
    #[error("{0}")]
    Chat(String),
    /// A settings file was refused; `reason` is a stable code (`not_json`, `foreign_file`,
    /// `newer_version`, `invalid_content`, `too_large`, `no_backup`, `io`).
    #[error("{message}")]
    ImportRejected {
        reason: &'static str,
        message: String,
    },
    /// Feedback the relay would never accept, or a bad relay setting (#206); nothing was sent.
    #[error("feedback not sent: {0}")]
    InvalidFeedback(String),
    /// Orchestrator mode could not reach the classifier (#305); `reason` is `unreachable`,
    /// `cli_missing`, `start_failed`, `protocol` or `busy` (no answer in time, #337); the setup clone (#365) adds `clone_exists` and
    /// `clone_failed`.
    #[error("{message}")]
    Orchestrator {
        reason: &'static str,
        message: String,
    },
    /// A steering action from the overview was refused (#352); `reason` is `direct_mode`,
    /// `dispatcher_offline`, `refused` (the dispatcher named a cause in the message),
    /// `invalid_state` (the repo is not in a state the action applies to) or `protocol`.
    #[error("{message}")]
    Steering {
        reason: &'static str,
        message: String,
    },
    /// The live terminal could not attach (#306); `reason` is `offline`, `protocol` or
    /// `unsupported`.
    #[error("{message}")]
    Terminal {
        reason: &'static str,
        message: String,
    },
    /// The question-card agent chat is not usable (#338); `reason` is `store_build`,
    /// `consent_missing`, `not_installed`, `start_failed`, `not_running` or `send_failed`.
    #[error("{message}")]
    Agent {
        reason: &'static str,
        message: String,
    },
    /// A chat's agent cannot start (#338), for the orchestrator chat (`area` `orchestrator`) or the
    /// question card's (`agent`): `reason` as in those kinds (`agent_not_installed`,
    /// `agent_not_logged_in`, `chat_start_failed`, … resp. `not_installed`, `not_logged_in`,
    /// `start_failed`, …), plus what the UI names: the agent, the program it tried to start and
    /// the command that fixes it.
    #[error("{message}")]
    ChatAgent {
        area: &'static str,
        reason: &'static str,
        agent: gitoodo_core::agent::AgentKind,
        program: Option<String>,
        fix: Option<&'static str>,
        message: String,
    },
    /// A satellite host command failed (#357); `reason` is `unsupported`, `invalid_name`,
    /// `invalid_target`, `duplicate`, `unknown_host`, `cli_missing`, `cli_version`, a handshake
    /// state (`unreachable`, `version_mismatch`, `protocol`) or a
    /// `gitoodo_core::satellite_host::HostErrorKind`.
    #[error("{message}")]
    Host {
        reason: &'static str,
        message: String,
    },
    /// A question could not be forwarded (#704); `reason` is `nothing`, `invalid_login`,
    /// `same_person`, `not_trusted`, `cap` or `format` (forge failures use their own kinds).
    #[error("{message}")]
    Forward {
        reason: &'static str,
        message: String,
    },
    /// The automatic worker-account setup (#764) refused or the forge failed; `message` never
    /// holds a token or password.
    #[error("{message}")]
    WorkerSetup {
        reason: &'static str,
        message: String,
    },
    /// A reply to an external reporter was refused (#1853): `reason` is `no_origin` (the issue
    /// has no external reporter), `no_account` (no account of the app reaches the origin) or
    /// `origin_changed` (the issue now names another origin than the one confirmed).
    #[error("{message}")]
    Reply {
        reason: &'static str,
        message: String,
    },
    /// A new task's (#1459) or an answer's (#2196) files: `reason` as `TaskFileError::reason` (`too_large`,
    /// `total_too_large`, `too_many`, `unsupported_type`, `forge_unsupported`, `unreachable`,
    /// `forbidden`, `rate_limited`, `failed`), the file it is about and the issue a retry
    /// continues (created, not ready).
    #[error("{message}")]
    Attachment {
        reason: &'static str,
        message: String,
        file: Option<String>,
        issue: Option<u64>,
    },
}

impl From<gitoodo_core::task_files::TaskFileError> for CmdError {
    fn from(err: gitoodo_core::task_files::TaskFileError) -> Self {
        use gitoodo_core::task_files::TaskFileError as E;
        match err {
            E::Empty => Self::InvalidAnswer("the description is empty".into()),
            // Nothing was created and no file is at fault: the forge's own categories.
            E::Create(inner) => inner.into(),
            other => Self::Attachment {
                reason: other.reason(),
                message: other.to_string(),
                file: other.file().map(str::to_owned),
                issue: other.issue().map(|i| i.number),
            },
        }
    }
}

impl From<&gitoodo_core::store::transfer::TransferError> for CmdError {
    fn from(err: &gitoodo_core::store::transfer::TransferError) -> Self {
        Self::ImportRejected {
            reason: err.reason(),
            message: err.to_string(),
        }
    }
}

impl From<gitoodo_core::store::transfer::TransferError> for CmdError {
    fn from(err: gitoodo_core::store::transfer::TransferError) -> Self {
        Self::from(&err)
    }
}

fn scope_suffix(scope: &Option<String>) -> String {
    scope
        .as_deref()
        .map(|s| format!(", missing scope: {s}"))
        .unwrap_or_default()
}

fn retry_suffix(secs: &Option<u64>) -> String {
    secs.map(|s| format!(", retry after {s} s"))
        .unwrap_or_default()
}

impl From<gitoodo_core::sync::SnapshotError> for CmdError {
    fn from(err: gitoodo_core::sync::SnapshotError) -> Self {
        use gitoodo_core::sync::SnapshotError as E;
        match err {
            E::InvalidToken => Self::TokenRejected,
            E::MissingScope(scope) => Self::TokenForbidden {
                missing_scope: Some(scope),
            },
            E::Unreachable => Self::ForgeUnreachable,
            E::Tls => Self::Tls,
            E::RateLimited(after) => Self::RateLimited {
                retry_after_secs: after.map(|d| d.as_secs()),
            },
            E::Other(text) => Self::ForgeFailure(text),
        }
    }
}

impl From<gitoodo_core::forward::ForwardError> for CmdError {
    fn from(err: gitoodo_core::forward::ForwardError) -> Self {
        use gitoodo_core::forward::ForwardError as E;
        match err {
            E::Forge(inner) => inner.into(),
            other => Self::Forward {
                reason: other.reason(),
                message: other.to_string(),
            },
        }
    }
}

impl From<gitoodo_core::answer::AnswerError> for CmdError {
    fn from(err: gitoodo_core::answer::AnswerError) -> Self {
        use gitoodo_core::answer::AnswerError as E;
        match err {
            E::Invalid(text) => Self::InvalidAnswer(text),
            E::CloseBlocked => Self::CloseBlocked,
            E::Forge(inner) => inner.into(),
            E::Files { reason, file } => Self::Attachment {
                reason,
                message: "a file of the answer could not be attached".into(),
                file,
                issue: None,
            },
        }
    }
}

impl CmdError {
    pub(crate) fn kind(&self) -> &'static str {
        match self {
            Self::UnsupportedUrl => "unsupported_url",
            Self::InvalidShortcut(_) => "invalid_shortcut",
            Self::ShortcutConflict(_) => "shortcut_conflict",
            Self::Autostart(_) => "autostart",
            Self::Store(_) => "store",
            Self::Window(_) => "window",
            Self::EmptyToken => "empty_token",
            Self::TokenRejected => "token_rejected",
            Self::TokenForbidden { .. } => "token_forbidden",
            Self::ForgeUnreachable => "forge_unreachable",
            Self::Tls => "tls",
            Self::ForgeRedirected => "forge_redirected",
            Self::NotFound => "not_found",
            Self::ServerError { .. } => "server_error",
            Self::UnexpectedResponse => "unexpected_response",
            Self::ForgeFailure(_) => "forge_failure",
            Self::RateLimited { .. } => "rate_limited",
            Self::InvalidAnswer(_) => "invalid_answer",
            Self::AlreadyAnswered { .. } => "already_answered",
            Self::CloseBlocked => "close_blocked",
            Self::UnknownAccount => "unknown_account",
            Self::InvalidLogin => "invalid_login",
            Self::DuplicateAccount => "duplicate_account",
            Self::Keychain(_) | Self::KeychainLocked { .. } => "keychain",
            Self::Skill(_) => "skill",
            Self::Chat(_) => "chat",
            Self::InvalidFeedback(_) => "invalid_feedback",
            Self::ImportRejected { .. } => "import_rejected",
            Self::Orchestrator { .. } => "orchestrator",
            Self::Terminal { .. } => "terminal",
            Self::Steering { .. } => "steering",
            Self::Agent { .. } => "agent",
            Self::Host { .. } => "host",
            Self::Forward { .. } => "forward",
            Self::WorkerSetup { .. } => "worker_setup",
            Self::Attachment { .. } => "attachment",
            Self::Reply { .. } => "reply",
            Self::ChatAgent { area, .. } => area,
        }
    }

    fn reason(&self) -> Option<&'static str> {
        match self {
            Self::ImportRejected { reason, .. }
            | Self::ChatAgent { reason, .. }
            | Self::Orchestrator { reason, .. }
            | Self::Terminal { reason, .. }
            | Self::Steering { reason, .. }
            | Self::Agent { reason, .. }
            | Self::Host { reason, .. }
            | Self::Forward { reason, .. }
            | Self::WorkerSetup { reason, .. }
            | Self::Attachment { reason, .. }
            | Self::Reply { reason, .. } => Some(reason),
            Self::AlreadyAnswered { by } => Some(by.via()),
            Self::KeychainLocked { denied: false } => Some("access_needed"),
            Self::KeychainLocked { denied: true } => Some("denied"),
            _ => None,
        }
    }

    fn missing_scope(&self) -> Option<&str> {
        match self {
            Self::TokenForbidden { missing_scope } => missing_scope.as_deref(),
            _ => None,
        }
    }
}

#[derive(Serialize)]
struct Wire<'a> {
    kind: &'a str,
    message: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    missing_scope: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    reason: Option<&'a str>,
    /// A chat agent that cannot start (#338): which one, the program and the fixing command.
    #[serde(skip_serializing_if = "Option::is_none")]
    agent: Option<gitoodo_core::agent::AgentKind>,
    #[serde(skip_serializing_if = "Option::is_none")]
    program: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    fix: Option<&'a str>,
    /// A task file's name and the issue a retry continues (#1459).
    #[serde(skip_serializing_if = "Option::is_none")]
    file: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    issue: Option<u64>,
    /// The wait a rate-limited forge named (`Retry-After`), so the UI can say when to try again.
    #[serde(skip_serializing_if = "Option::is_none")]
    retry_after_secs: Option<u64>,
    /// `already_answered` from a paired phone (#1873): the name it paired under.
    #[serde(skip_serializing_if = "Option::is_none")]
    device: Option<&'a str>,
}

impl Serialize for CmdError {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let (agent, program, fix) = match self {
            Self::ChatAgent {
                agent,
                program,
                fix,
                ..
            } => (Some(*agent), program.as_deref(), *fix),
            _ => (None, None, None),
        };
        let (file, issue) = match self {
            Self::Attachment { file, issue, .. } => (file.as_deref(), *issue),
            _ => (None, None),
        };
        Wire {
            kind: self.kind(),
            message: self.to_string(),
            missing_scope: self.missing_scope(),
            reason: self.reason(),
            agent,
            program,
            fix,
            file,
            issue,
            retry_after_secs: match self {
                Self::RateLimited { retry_after_secs } => *retry_after_secs,
                _ => None,
            },
            device: match self {
                Self::AlreadyAnswered {
                    by: gitoodo_core::answer_lock::AnsweredBy::Phone { name },
                } => Some(name.as_str()),
                _ => None,
            },
        }
        .serialize(serializer)
    }
}

impl From<gitoodo_core::store::StoreError> for CmdError {
    fn from(err: gitoodo_core::store::StoreError) -> Self {
        Self::Store(err.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gitoodo_core::answer_lock::AnsweredBy;

    /// #1873: the refused client learns where the first answer came from, never more.
    #[test]
    fn already_answered_names_its_origin() {
        let phone = CmdError::AlreadyAnswered {
            by: AnsweredBy::Phone {
                name: "Phone · Browser".into(),
            },
        };
        let wire = serde_json::to_value(&phone).unwrap();
        assert_eq!(wire["kind"], "already_answered");
        assert_eq!(wire["reason"], "phone");
        assert_eq!(wire["device"], "Phone · Browser");
        let forge = serde_json::to_value(CmdError::AlreadyAnswered {
            by: AnsweredBy::Forge,
        })
        .unwrap();
        assert_eq!(forge["reason"], "forge");
        assert!(forge.get("device").is_none());
    }
}
