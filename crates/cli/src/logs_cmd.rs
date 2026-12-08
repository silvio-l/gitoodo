//! `gitoodo logs audit …` (#2558): the log audit from the command line. The scheduled session
//! reads `input` and hands its answer in with `submit`; a person reads the waiting findings with
//! `findings` and drops one they handled with `dismiss <signature>`.

use gitoodo_core::log_audit;
use std::io::Read as _;
use std::process::ExitCode;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LogsCommand {
    Input,
    Submit { check: bool },
    Findings { json: bool },
    Dismiss { signature: String },
}

pub const USAGE: &str =
    "logs needs audit input|submit [--check]|findings [--json]|dismiss <signature>";

/// Parses the words after `logs`.
///
/// # Errors
/// A missing or unknown subcommand or option.
pub fn parse(words: &[&str]) -> Result<LogsCommand, String> {
    match words {
        ["audit", "input"] => Ok(LogsCommand::Input),
        ["audit", "submit"] => Ok(LogsCommand::Submit { check: false }),
        ["audit", "submit", "--check"] => Ok(LogsCommand::Submit { check: true }),
        ["audit", "findings"] => Ok(LogsCommand::Findings { json: false }),
        ["audit", "findings", "--json"] => Ok(LogsCommand::Findings { json: true }),
        ["audit", "dismiss", rest @ ..] if !rest.is_empty() => Ok(LogsCommand::Dismiss {
            signature: rest.join(" "),
        }),
        _ => Err(USAGE.into()),
    }
}

fn execute(command: &LogsCommand, state_dir: &std::path::Path) -> Result<String, String> {
    match command {
        LogsCommand::Input => log_audit::input(state_dir),
        LogsCommand::Submit { check } => {
            let mut text = String::new();
            std::io::stdin()
                .read_to_string(&mut text)
                .map_err(|e| format!("standard input: {e}"))?;
            let response: log_audit::Response = serde_json::from_str(&text)
                .map_err(|e| format!("the answer is no valid JSON: {e}"))?;
            let found = log_audit::submit(state_dir, &response, !check)?;
            Ok(if *check {
                format!("The answer is valid: {} finding(s).", found.len())
            } else {
                format!("Handed in: {} finding(s).", found.len())
            })
        }
        LogsCommand::Findings { json } => {
            let all = log_audit::findings(state_dir)?;
            if *json {
                serde_json::to_string_pretty(&all).map_err(|e| e.to_string())
            } else {
                Ok(log_audit::render_findings(&all))
            }
        }
        LogsCommand::Dismiss { signature } => {
            if log_audit::dismiss(state_dir, signature)? {
                Ok(format!("Dismissed: {signature}"))
            } else {
                Err(format!("no finding for {signature}"))
            }
        }
    }
}

pub fn run(command: &LogsCommand) -> ExitCode {
    let result = gitoodo_core::paths::state_dir()
        .map_err(|e| e.to_string())
        .and_then(|dir| execute(command, &dir));
    match result {
        Ok(text) => {
            crate::out(text.trim_end());
            ExitCode::SUCCESS
        }
        Err(e) => {
            crate::err(&format!("gitoodo logs: {e}"));
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn words_parse_into_commands() {
        assert_eq!(parse(&["audit", "input"]).unwrap(), LogsCommand::Input);
        assert_eq!(
            parse(&["audit", "submit", "--check"]).unwrap(),
            LogsCommand::Submit { check: true }
        );
        assert_eq!(
            parse(&["audit", "dismiss", "dispatcher", "warn", "x.y"]).unwrap(),
            LogsCommand::Dismiss {
                signature: "dispatcher warn x.y".into()
            }
        );
        assert!(parse(&["audit"]).is_err());
        assert!(parse(&["audit", "dismiss"]).is_err());
        assert!(parse(&[]).is_err());
    }

    #[test]
    fn without_a_running_audit_input_says_so() {
        let dir = tempfile::tempdir().unwrap();
        let err = execute(&LogsCommand::Input, dir.path()).unwrap_err();
        assert!(err.contains("no log audit is running"), "{err}");
        assert_eq!(
            execute(&LogsCommand::Findings { json: false }, dir.path()).unwrap(),
            "No log audit findings."
        );
    }
}
