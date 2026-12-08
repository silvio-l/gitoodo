//! `gitoodo release-rules --repo <owner/name> [--account <id>] [--json]` (#1143): the release
//! assignment rules of a repository in effect, their problems and the suggestions waiting for
//! approval. Read only and without the forge; the rules are edited in the app.

use gitoodo_core::orchestration::assignment::{self, AssignmentRule, RuleProblem, Suggestion};
use gitoodo_core::orchestration::config::Config;
use gitoodo_core::store::settings::load_settings;
use std::io::Write as _;
use std::process::ExitCode;

#[derive(Debug, PartialEq, Eq)]
pub struct RulesArgs {
    pub repo: String,
    pub account: Option<String>,
    pub json: bool,
}

/// # Errors
/// A missing `--repo`, a flag without its value or an unknown option.
pub fn parse(flags: &[&str]) -> Result<RulesArgs, String> {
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
    Ok(RulesArgs {
        repo: repo.ok_or("release-rules needs --repo owner/name")?,
        account,
        json,
    })
}

struct Report {
    rules: Vec<AssignmentRule>,
    defaults: bool,
    problems: Vec<RuleProblem>,
    suggestions: Vec<Suggestion>,
}

fn report(args: &RulesArgs) -> Result<Report, String> {
    let dir = gitoodo_core::paths::config_dir().map_err(|e| e.to_string())?;
    let config = Config::load(&dir)?;
    let settings = load_settings(&dir).map_err(|e| e.to_string())?.settings;
    let account = crate::version_cmd::account_of(
        &config,
        &settings.accounts,
        &args.repo,
        args.account.as_deref(),
    )?;
    let rules = config.release_rules(&account.id, &args.repo);
    let defaults = config
        .repo(&account.id, &args.repo)
        .is_none_or(|r| r.release_rules.is_none());
    let state = gitoodo_core::paths::state_dir().map_err(|e| e.to_string())?;
    let suggestions = assignment::suggestions(&state, Some(&account.id), Some(&args.repo))
        .into_iter()
        .flat_map(|r| r.suggestions)
        .collect();
    Ok(Report {
        problems: assignment::validate(&rules),
        rules,
        defaults,
        suggestions,
    })
}

pub fn run(args: &RulesArgs) -> ExitCode {
    match report(args) {
        Ok(report) => {
            let text = if args.json {
                let value = serde_json::json!({
                    "rules": report.rules,
                    "defaults": report.defaults,
                    "problems": report.problems,
                    "suggestions": report.suggestions,
                });
                serde_json::to_string_pretty(&value).unwrap_or_else(|e| e.to_string())
            } else {
                assignment::render(&report.rules, &report.problems, &report.suggestions)
            };
            let _ = writeln!(std::io::stdout(), "{}", text.trim_end());
            ExitCode::SUCCESS
        }
        Err(e) => {
            let _ = writeln!(std::io::stderr(), "{e}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn flags_parse() {
        assert_eq!(
            parse(&["--repo", "o/r", "--json", "--account", "a1"]),
            Ok(RulesArgs {
                repo: "o/r".into(),
                account: Some("a1".into()),
                json: true,
            })
        );
        assert!(parse(&[]).is_err());
        assert!(parse(&["--repo"]).is_err());
        assert!(parse(&["--repo", "o/r", "--check"]).is_err());
    }
}
