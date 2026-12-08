//! `gitoodo release-runs [--repo <owner/name>] [--account <id>] [--json]` (#1145): the
//! completed releases and the progress of their automation steps. Read only and without the
//! forge; completing a release, retrying and skipping steps happen in the app, where steps that
//! cannot be undone need the user's confirmation.

use gitoodo_core::orchestration::release_run;
use std::io::Write as _;
use std::process::ExitCode;

#[derive(Debug, PartialEq, Eq)]
pub struct RunsArgs {
    pub repo: Option<String>,
    pub account: Option<String>,
    pub json: bool,
}

/// # Errors
/// A flag without its value or an unknown option.
pub fn parse(flags: &[&str]) -> Result<RunsArgs, String> {
    let (mut repo, mut account, mut json) = (None, None, false);
    let mut flags = flags.iter();
    while let Some(flag) = flags.next() {
        match *flag {
            "--json" => json = true,
            "--repo" => repo = Some(flags.next().ok_or("--repo needs owner/name")?.to_string()),
            "--account" => {
                account = Some(flags.next().ok_or("--account needs an id")?.to_string());
            }
            other => return Err(format!("unknown option {other}")),
        }
    }
    Ok(RunsArgs {
        repo,
        account,
        json,
    })
}

pub fn run(args: &RunsArgs) -> ExitCode {
    let state = match gitoodo_core::paths::state_dir() {
        Ok(dir) => dir,
        Err(e) => {
            let _ = writeln!(std::io::stderr(), "{e}");
            return ExitCode::FAILURE;
        }
    };
    let runs = release_run::runs(&state, args.account.as_deref(), args.repo.as_deref());
    let text = if args.json {
        serde_json::to_string_pretty(&serde_json::json!({ "runs": runs }))
            .unwrap_or_else(|e| e.to_string())
    } else {
        release_run::render(&runs)
    };
    let _ = writeln!(std::io::stdout(), "{}", text.trim_end());
    ExitCode::SUCCESS
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn flags_parse() {
        assert_eq!(
            parse(&["--repo", "o/r", "--json", "--account", "a1"]),
            Ok(RunsArgs {
                repo: Some("o/r".into()),
                account: Some("a1".into()),
                json: true,
            })
        );
        assert_eq!(
            parse(&[]),
            Ok(RunsArgs {
                repo: None,
                account: None,
                json: false,
            })
        );
        assert!(parse(&["--repo"]).is_err());
        assert!(parse(&["--retry"]).is_err(), "the CLI only reads");
    }
}
