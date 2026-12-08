//! `gitoodo context …` (#2241): the per-repository context optimisation from the command line.
//! The scheduled session reads `optimize input` and hands its answer in with `optimize submit`;
//! a person asks for a run of one repository with `optimize request`, and reads a repository's
//! waiting notes and its runs with `notes` and `runs`.

use crate::memory_cmd::{Context, Live};
use gitoodo_core::memory::Store;
use gitoodo_core::repo_context::{job, plan};
use std::io::Write as _;
use std::process::ExitCode;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ContextCommand {
    Input,
    Submit {
        check: bool,
    },
    Request {
        repo: String,
        account: Option<String>,
    },
    Notes {
        repo: String,
        account: Option<String>,
        all: bool,
    },
    Runs {
        repo: String,
        account: Option<String>,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ContextArgs {
    pub command: ContextCommand,
    pub json: bool,
}

pub const USAGE: &str = "context needs optimize input|submit|request, notes or runs";

/// Parses the words after `context`.
///
/// # Errors
/// A missing or unknown subcommand, a missing repository or an option the subcommand does not
/// take.
pub fn parse(words: &[&str]) -> Result<ContextArgs, String> {
    let (sub, rest) = match words {
        ["optimize", sub, rest @ ..] => (*sub, rest),
        [sub @ ("notes" | "runs"), rest @ ..] => (*sub, rest),
        _ => return Err(USAGE.into()),
    };
    let mut json = false;
    let mut check = false;
    let mut all = false;
    let mut account = None;
    let mut positional = Vec::new();
    let mut it = rest.iter().copied();
    while let Some(word) = it.next() {
        match word {
            "--json" => json = true,
            "--check" if sub == "submit" => check = true,
            "--all" if sub == "notes" => all = true,
            "--account" if matches!(sub, "request" | "notes" | "runs") => {
                account = Some(it.next().ok_or("--account needs a value")?.to_owned());
            }
            other if other.starts_with("--") => {
                return Err(format!("unknown option {other} for {sub}"));
            }
            other => positional.push(other.to_owned()),
        }
    }
    let mut positional = positional.into_iter();
    let mut repo = || {
        positional
            .next()
            .filter(|r| r.contains('/'))
            .ok_or_else(|| format!("{sub} needs a repository (owner/name)"))
    };
    let command = match sub {
        "input" => ContextCommand::Input,
        "submit" => ContextCommand::Submit { check },
        "request" => ContextCommand::Request {
            repo: repo()?,
            account,
        },
        "notes" => ContextCommand::Notes {
            repo: repo()?,
            account,
            all,
        },
        "runs" => ContextCommand::Runs {
            repo: repo()?,
            account,
        },
        other => return Err(format!("unknown subcommand optimize {other}; {USAGE}")),
    };
    if let Some(extra) = positional.next() {
        return Err(format!("unexpected argument {extra}"));
    }
    Ok(ContextArgs { command, json })
}

fn pretty(
    value: impl Into<Result<serde_json::Value, serde_json::Error>>,
) -> Result<String, String> {
    value
        .into()
        .and_then(|v| serde_json::to_string_pretty(&v))
        .map_err(|e| e.to_string())
}

fn plan_text(plan: &plan::Plan, written: bool) -> String {
    let mut out = vec![format!(
        "{} changes, {} → {} tokens{}",
        plan.changes.len(),
        plan.tokens_before,
        plan.tokens_after,
        if written {
            "; Gitoodo opens the pull request on its next pass"
        } else {
            " (checked only)"
        }
    )];
    for change in &plan.changes {
        out.push(format!(
            "  {}. {} {} ({} → {}): {}",
            change.index,
            change.op.as_str(),
            change.file,
            change.tokens_before,
            change.tokens_after,
            change.reason
        ));
    }
    for conflict in &plan.conflicts {
        let items: Vec<String> = conflict
            .items
            .iter()
            .map(|i| format!("{}#{}", i.file, i.item))
            .collect();
        out.push(format!(
            "  contradiction for a person ({}): {}",
            items.join(", "),
            conflict.reason
        ));
    }
    for why in &plan.skipped {
        out.push(format!("  refused: {why}"));
    }
    out.join("\n")
}

/// Runs `args` against `store`.
///
/// # Errors
/// What the command reports to the person.
pub fn execute(
    store: &mut Store,
    args: &ContextArgs,
    ctx: &mut dyn Context,
) -> Result<String, String> {
    let account_of = |repo: &str, account: &Option<String>, ctx: &dyn Context| match account {
        Some(account) => Ok(account.clone()),
        None => ctx.account_for(repo),
    };
    match &args.command {
        ContextCommand::Input => {
            let (_, state) = ctx.dirs()?;
            pretty(serde_json::to_value(job::input(store, &state)?))
        }
        ContextCommand::Submit { check } => {
            let response = plan::parse_response(&ctx.stdin()?).map_err(|e| e.to_string())?;
            let (_, state) = ctx.dirs()?;
            let plan = job::submit(store, &state, &response, !check)?;
            if args.json {
                pretty(serde_json::to_value(&plan))
            } else {
                Ok(plan_text(&plan, !check))
            }
        }
        ContextCommand::Request { repo, account } => {
            let account = account_of(repo, account, ctx)?;
            let (config, state) = ctx.dirs()?;
            job::request(&config, &state, &account, repo)?;
            Ok(format!(
                "context optimisation of {repo} requested; it runs on the dispatcher's next pass \
                 below the usage threshold, unless its context pull request is open or its switch \
                 is off"
            ))
        }
        ContextCommand::Notes { repo, account, all } => {
            let account = account_of(repo, account, ctx)?;
            let notes = store
                .notes(&account, repo, !all)
                .map_err(|e| e.to_string())?;
            if args.json {
                return pretty(serde_json::to_value(&notes));
            }
            if notes.is_empty() {
                return Ok(format!("no notes for {repo}"));
            }
            Ok(notes
                .iter()
                .map(|n| {
                    let state = n
                        .run_id
                        .map_or_else(|| "waiting".to_owned(), |r| format!("run {r}"));
                    format!(
                        "#{} [{}] {} ({} tokens, seen {}, {state})",
                        n.id,
                        n.kind.as_str(),
                        n.text,
                        n.tokens,
                        n.seen
                    )
                })
                .collect::<Vec<_>>()
                .join("\n"))
        }
        ContextCommand::Runs { repo, account } => {
            let account = account_of(repo, account, ctx)?;
            let runs = store
                .context_runs(&account, repo)
                .map_err(|e| e.to_string())?;
            let size = store
                .context_size(&account, repo)
                .map_err(|e| e.to_string())?;
            if args.json {
                return pretty(Ok(serde_json::json!({ "size": size, "runs": runs })));
            }
            let mut out = vec![size.map_or_else(
                || format!("{repo}: not measured yet"),
                |s| {
                    format!(
                        "{repo}: {} tokens in its context files ({})",
                        s.tokens, s.at
                    )
                },
            )];
            for run in &runs {
                out.push(format!(
                    "  run {} {} {}: {} → {} tokens, {} changes{}",
                    run.id,
                    run.at,
                    run.state.as_str(),
                    run.record.tokens_before,
                    run.record.tokens_after,
                    run.record.changes,
                    run.record
                        .url
                        .as_deref()
                        .map(|u| format!(", {u}"))
                        .unwrap_or_default()
                ));
            }
            Ok(out.join("\n"))
        }
    }
}

pub fn run(args: &ContextArgs) -> ExitCode {
    let result = gitoodo_core::paths::config_dir()
        .map_err(|e| e.to_string())
        .and_then(|dir| Store::open_in(&dir).map_err(|e| e.to_string()))
        .and_then(|mut store| execute(&mut store, args, &mut Live));
    match result {
        Ok(text) => {
            let _ = writeln!(std::io::stdout(), "{}", text.trim_end());
            ExitCode::SUCCESS
        }
        Err(e) => {
            let _ = writeln!(std::io::stderr(), "gitoodo context: {e}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    struct Fake {
        dir: PathBuf,
        input: String,
    }

    impl Context for Fake {
        fn account_for(&self, _: &str) -> Result<String, String> {
            Ok("forge".into())
        }
        fn stdin(&mut self) -> Result<String, String> {
            Ok(self.input.clone())
        }
        fn dirs(&self) -> Result<(PathBuf, PathBuf), String> {
            Ok((self.dir.clone(), self.dir.clone()))
        }
    }

    #[test]
    fn words_parse_into_commands() {
        assert_eq!(
            parse(&["optimize", "submit", "--check", "--json"]).unwrap(),
            ContextArgs {
                command: ContextCommand::Submit { check: true },
                json: true
            }
        );
        assert_eq!(
            parse(&["notes", "acme/app", "--all", "--account", "lab"])
                .unwrap()
                .command,
            ContextCommand::Notes {
                repo: "acme/app".into(),
                account: Some("lab".into()),
                all: true
            }
        );
        assert!(parse(&["optimize", "request"]).is_err());
        assert!(parse(&["optimize", "input", "--check"]).is_err());
        assert!(parse(&["runs"]).is_err());
        assert!(parse(&[]).is_err());
    }

    #[test]
    fn without_a_running_session_input_and_submit_say_so() {
        let dir = tempfile::tempdir().unwrap();
        let mut store = Store::open_in(dir.path()).unwrap();
        let mut ctx = Fake {
            dir: dir.path().into(),
            input: "{}".into(),
        };
        let input = parse(&["optimize", "input"]).unwrap();
        let err = execute(&mut store, &input, &mut ctx).unwrap_err();
        assert!(err.contains("no context optimisation is running"), "{err}");
        let notes = parse(&["notes", "acme/app"]).unwrap();
        assert_eq!(
            execute(&mut store, &notes, &mut ctx).unwrap(),
            "no notes for acme/app"
        );
    }
}
