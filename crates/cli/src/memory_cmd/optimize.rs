//! `gitoodo memory optimize …` (#2074): the memory optimisation from the command line. The
//! scheduled session reads `input` and hands its answer in with `submit`; a person looks at the
//! runs (`list`, `show`) and approves, rejects or undoes their changes and rule cuts (an accepted
//! cut is this installation's text of that worker rule), or removes the entries of a waiting change
//! (`remove`). `request` asks for a run now (the app's button does the same).

use super::{Context, pretty};
use gitoodo_core::memory::optimize::{self, Change, CutState, Run, State};
use gitoodo_core::memory::{MemoryError, Origin, Store};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OptimizeCommand {
    Input {
        unused_days: i64,
    },
    Submit {
        check: bool,
    },
    List,
    Show(i64),
    Apply {
        run: i64,
        change: Option<usize>,
        cut: Option<usize>,
    },
    Reject {
        run: i64,
        change: Option<usize>,
        cut: Option<usize>,
    },
    Undo {
        run: i64,
        change: Option<usize>,
        cut: Option<usize>,
    },
    /// Archives the entries of a waiting change instead of deciding it.
    Remove {
        run: i64,
        change: usize,
    },
    Request,
}

pub const USAGE: &str =
    "memory optimize needs input, submit, list, show, apply, reject, undo, remove or request";

fn number<T: std::str::FromStr>(word: Option<&str>, what: &str) -> Result<T, String> {
    let word = word.ok_or_else(|| format!("{what} needs a value"))?;
    word.trim_start_matches('#')
        .parse()
        .map_err(|_| format!("{word} is no {what}"))
}

/// Parses the words after `memory optimize`; returns the command and `--json`.
///
/// # Errors
/// A missing or unknown subcommand, a missing number, an option the subcommand does not take.
pub fn parse(words: &[&str]) -> Result<(OptimizeCommand, bool), String> {
    let Some((sub, rest)) = words.split_first() else {
        return Err(USAGE.into());
    };
    let mut json = false;
    let mut check = false;
    let mut change = None;
    let mut cut = None;
    let mut unused_days = None;
    let mut positional = Vec::new();
    let mut it = rest.iter().copied();
    let mut seen = Vec::new();
    while let Some(word) = it.next() {
        match word {
            "--json" => json = true,
            "--check" => check = true,
            "--change" => change = Some(number(it.next(), "--change")?),
            "--cut" => cut = Some(number(it.next(), "--cut")?),
            "--unused-days" => unused_days = Some(number(it.next(), "--unused-days")?),
            other if other.starts_with("--") => return Err(format!("unknown option {other}")),
            other => {
                positional.push(other);
                continue;
            }
        }
        if seen.contains(&word) {
            return Err(format!("{word} given twice"));
        }
        seen.push(word);
    }
    let allowed: &[&str] = match *sub {
        "input" => &["--unused-days"],
        "submit" => &["--check"],
        "list" | "show" => &[],
        "apply" | "undo" | "reject" => &["--change", "--cut"],
        "remove" => &["--change"],
        "request" => &[],
        other => return Err(format!("unknown memory optimize command {other}")),
    };
    if let Some(flag) = seen
        .iter()
        .find(|f| **f != "--json" && !allowed.contains(f))
    {
        return Err(format!("memory optimize {sub} takes no {flag}"));
    }
    let mut positional = positional.into_iter();
    let run = |p: Option<&str>| number::<i64>(p, &format!("memory optimize {sub} run id"));
    let command = match *sub {
        "input" => OptimizeCommand::Input {
            unused_days: unused_days.unwrap_or(optimize::UNUSED_DAYS),
        },
        "submit" => OptimizeCommand::Submit { check },
        "list" => OptimizeCommand::List,
        "show" => OptimizeCommand::Show(run(positional.next())?),
        "apply" | "reject" | "undo" if change.is_some() && cut.is_some() => {
            return Err("--change and --cut exclude each other".into());
        }
        "apply" => OptimizeCommand::Apply {
            run: run(positional.next())?,
            change,
            cut,
        },
        "reject" => OptimizeCommand::Reject {
            run: run(positional.next())?,
            change,
            cut,
        },
        "undo" => OptimizeCommand::Undo {
            run: run(positional.next())?,
            change,
            cut,
        },
        "remove" => OptimizeCommand::Remove {
            run: run(positional.next())?,
            change: change.ok_or("memory optimize remove needs --change <n>")?,
        },
        _ => OptimizeCommand::Request,
    };
    if let Some(extra) = positional.next() {
        return Err(format!("unexpected argument {extra}"));
    }
    Ok((command, json))
}

fn err(e: &MemoryError) -> String {
    e.to_string()
}

/// Runs `command` against `store`.
///
/// # Errors
/// What went wrong, for standard error.
pub fn execute(
    store: &mut Store,
    command: &OptimizeCommand,
    json: bool,
    ctx: &mut dyn Context,
) -> Result<String, String> {
    let rules = optimize::harness_rules();
    // An accepted cut whose rule this build changed goes stale before anything is shown.
    store.rule_overrides(&rules).map_err(|e| err(&e))?;
    let run = match command {
        OptimizeCommand::Input { unused_days } => {
            let input = store
                .optimization_input(rules, jiff::Timestamp::now(), *unused_days)
                .map_err(|e| err(&e))?;
            return Ok(pretty(
                &serde_json::to_value(&input).map_err(|e| e.to_string())?,
            ));
        }
        OptimizeCommand::Submit { check } => {
            let response = optimize::parse_response(&ctx.stdin()?).map_err(|e| err(&e))?;
            if *check {
                store.check_optimization(&response, &rules)
            } else {
                let run = store.submit_optimization(&response, &rules);
                if run.is_ok() {
                    optimize::clear_request(&ctx.dirs()?.1);
                }
                run
            }
        }
        OptimizeCommand::List => {
            let runs = store.optimizations(20).map_err(|e| err(&e))?;
            return Ok(if json {
                pretty(&serde_json::json!({ "runs": runs }))
            } else {
                render_list(&runs)
            });
        }
        OptimizeCommand::Show(id) => store.optimization(*id),
        OptimizeCommand::Apply {
            run,
            cut: Some(cut),
            ..
        } => {
            let after = store.apply_cut(*run, *cut, &rules).map_err(|e| err(&e))?;
            if let Some(stale) = after
                .cuts
                .iter()
                .find(|c| c.index == *cut && c.state == CutState::Stale)
            {
                return Err(format!(
                    "cut {cut} is not accepted: {}",
                    stale.note.as_deref().unwrap_or("it is stale")
                ));
            }
            Ok(after)
        }
        OptimizeCommand::Apply { run, change, .. } => {
            store.approve_optimization(*run, *change, Origin::Human)
        }
        OptimizeCommand::Reject { run, change, cut } => {
            store.reject_optimization(*run, *change, *cut)
        }
        OptimizeCommand::Undo {
            run,
            cut: Some(cut),
            ..
        } => store.undo_cut(*run, *cut),
        OptimizeCommand::Undo { run, change, .. } => {
            store.undo_optimization(*run, *change, Origin::Human)
        }
        OptimizeCommand::Remove { run, change } => {
            store.remove_change(*run, *change, Origin::Human)
        }
        OptimizeCommand::Request => {
            let (config, state) = ctx.dirs()?;
            optimize::request(&config, &state)?;
            return Ok(
                "memory optimisation requested; the background service starts it on its next pass"
                    .into(),
            );
        }
    }
    .map_err(|e| err(&e))?;
    Ok(if json {
        pretty(&serde_json::json!({ "run": run, "savings": run.savings() }))
    } else {
        render_run(&run)
    })
}

fn render_list(runs: &[Run]) -> String {
    if runs.is_empty() {
        return "no optimisation runs yet".into();
    }
    runs.iter()
        .map(|run| {
            let s = run.savings();
            let count = |state: State| run.changes.iter().filter(|c| c.state == state).count();
            format!(
                "run {} {}: {} applied ({} tokens saved), {} waiting ({} tokens), {} reported, {} rule cuts waiting, {} accepted",
                run.id,
                run.at,
                count(State::Applied),
                s.applied,
                count(State::Pending),
                s.pending,
                count(State::Reported),
                run.cuts.iter().filter(|c| c.state == CutState::Proposed).count(),
                run.cuts.iter().filter(|c| c.state == CutState::Applied).count()
            )
        })
        .collect::<Vec<_>>()
        .join("\n")
}

fn indent(text: &str) -> impl Iterator<Item = String> + '_ {
    text.lines().map(|l| format!("    {l}"))
}

fn render_change(change: &Change, out: &mut Vec<String>) {
    let ids = change
        .ids()
        .iter()
        .map(|id| format!("#{id}"))
        .collect::<Vec<_>>()
        .join(", ");
    let mut head = format!(
        "{}. {} {ids}: {}",
        change.index,
        change.action.as_str(),
        change.state.as_str()
    );
    if change.saved() != 0 {
        head.push_str(&format!(", {} tokens saved", change.saved()));
    }
    if change.protected {
        head.push_str(", protected (pinned or written by a person)");
    }
    out.push(head);
    if !change.reason.is_empty() {
        out.push(format!("   why: {}", change.reason));
    }
    if let Some(note) = &change.note {
        out.push(format!("   note: {note}"));
    }
    if let Some(review) = &change.review {
        out.push(format!("   your note: {review}"));
    }
    out.extend(indent(&change.diff));
}

fn render_run(run: &Run) -> String {
    let s = run.savings();
    let mut out = vec![if run.id == 0 {
        "checked, nothing changed:".to_owned()
    } else {
        format!("run {} {}", run.id, run.at)
    }];
    out.push(format!(
        "tokens saved: {} applied, {} waiting for approval; waiting rule cuts would save {} per worker brief",
        s.applied, s.pending, s.cuts
    ));
    for change in &run.changes {
        render_change(change, &mut out);
    }
    for cut in &run.cuts {
        let what = match cut.state {
            CutState::Applied => "in use in this installation's worker briefs",
            CutState::Proposed => "apply --cut uses it in this installation's worker briefs",
            _ => "Gitoodo's own text is in use",
        };
        out.push(format!(
            "cut {}. rule {}: {} ({} tokens instead of {}; {what})",
            cut.index,
            cut.rule,
            cut.state.as_str(),
            cut.tokens_after,
            cut.tokens_before
        ));
        if !cut.reason.is_empty() {
            out.push(format!("   why: {}", cut.reason));
        }
        if let Some(note) = &cut.note {
            out.push(format!("   note: {note}"));
        }
        out.extend(indent(&cut.diff));
    }
    if !run.skipped.is_empty() {
        out.push("skipped:".into());
        out.extend(run.skipped.iter().map(|s| format!("  {s}")));
    }
    out.join("\n")
}
