//! `gitoodo worker context|push|pr` (assigned context and branch delivery) and `gitoodo askpass` (git's credential
//! helper during that push). Managed workers use their parent's connected account for context
//! and delivery; the worker never receives a forge credential.

use gitoodo_core::forge::url::rewrite_origin;
use gitoodo_core::model::IssueKind;
use gitoodo_core::orchestration::config::Config;
use gitoodo_core::secrets::{KeyringStore, SecretStore, ServiceEnvStore};
use gitoodo_core::store::settings::load_settings;
use gitoodo_core::work_key::{WorkItem, WorkKey};
use gitoodo_core::worker_pr::{
    ASKPASS_TOKEN_ENV, ASKPASS_USER_ENV, PullText, ReplaceRequest, Replacement, WorkerPrError,
    askpass_answer, open_or_reuse_pr, push_ref, push_username, remote_url,
};
use std::process::ExitCode;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WorkerCommand {
    /// Read the assigned issue and recent comments as compact JSON.
    Context,
    Read(Vec<String>),
    /// Push the current branch.
    Push,
    /// Push, then open the pull request that closes the issue.
    Pr {
        title: Option<String>,
        body: Option<String>,
        /// `--replace` (#1644): replace the forge's branch the delivery lacks, once a person
        /// approved it on the issue (`gitoodo_core::branch_replace`).
        replace: bool,
        /// `--replies <path|->` (#1567): the answers to the review points. The parser keeps the
        /// path; [`run`] reads the file, so every later step carries its JSON text.
        replies: Option<String>,
    },
    /// Propose a follow-up issue (spec 8.3); the dispatcher creates it.
    FollowUp {
        title: String,
        /// File with the body; `-` reads standard input.
        body_file: String,
        label: Option<String>,
        /// `--size s|m|l` (#2534): the worker's estimate, so the issue needs no triage.
        size: Option<String>,
        /// `--repo <owner/name>` (#2683): another repository Gitoodo manages with the same
        /// account; the broker checks it.
        repo: Option<String>,
    },
    /// Split the assigned issue into parts (#1012); the dispatcher creates them.
    Split {
        /// File with the JSON plan; `-` reads standard input.
        plan_file: String,
    },
    /// The assigned issue cannot go on before other issues land: the dispatcher records the
    /// dependency and ends the run.
    Blocked {
        /// The issues it waits for (`#12`, `repo#12`, `owner/repo#12`; several separated by
        /// commas or spaces).
        on: String,
        reason: String,
    },
    /// The assigned issue is done without a pull request: an umbrella whose children delivered
    /// what it asks (#1816), or an issue that needs no change (#1880). The dispatcher checks the
    /// children, or that the run changes no file, posts the summary and closes the issue.
    Close {
        /// The summary, or with `file` the path of the file that holds it (`--summary-file`,
        /// `-` reads standard input); [`run`] reads it.
        summary: String,
        file: bool,
        already_delivered: bool,
    },
    /// The resolver's outcome (`docs/orchestrator/resolver.md`): its stuck issue moves again.
    Resolved {
        reason: String,
        /// The blocker passed and a normal worker simply goes on.
        requeue: bool,
        /// The base's commit that already does what the issue asks (#1574).
        obsolete: Option<String>,
    },
    /// The assigned issue cannot be done on this machine without commands missing here
    /// (`machine_tools`): the dispatcher ends the run and hands the issue to a machine that has
    /// them.
    Needs {
        /// The command names (several separated by commas or spaces); empty with `data`.
        tools: String,
        /// Local files only the main host has (`--data`), instead of commands: the issue goes
        /// to the main host (`docs/orchestrator/inputs.md`); empty with `tools`.
        data: String,
        /// Test desktops this machine cannot reach (`--desktop`), instead of commands or files:
        /// the issue goes to the main host, which reaches every test desktop.
        desktop: String,
        /// A shared resource someone else holds (`--resource`, `--minutes`), instead of the
        /// others: the run ends and the issue goes on from its branch after a pause, on any
        /// machine (`gitoodo_core::resource_wait`).
        resource: Option<gitoodo_core::resource_wait::ResourceNeed>,
        reason: String,
    },
    /// Copies a further local input the main host has into the worktree
    /// (`docs/orchestrator/inputs.md`, "Fetching more").
    Input {
        /// A path relative to the repository, or a session transcript `<id>.jsonl`.
        path: String,
    },
    /// Proposes a memory entry or disputes one (#2073, `docs/memory.md`): the dispatcher, or on
    /// a satellite the main host, writes it for the worker's issue and repository.
    Memory(gitoodo_core::memory::learn::WorkerMemory),
    /// An approved run of the repository's own app with its test account (#2083): Gitoodo builds
    /// the commit afresh and starts it with the token; the worker never gets it. `stop` ends it.
    TestRun {
        /// The commit to run (`HEAD` when empty).
        commit: String,
        stop: bool,
    },
    /// Runs the checks of the repository's promises the branch touches (#2349) without
    /// delivering; `pr` runs them too.
    Promises,
}

const USAGE: &str = "usage: gitoodo worker context | read <ref>... | push | \
                     pr [--title <t>] [--body <text>] [--replace] [--replies <path|->] | \
                     follow-up --title <t> --body-file <path|-> [--size <s|m|l>] \
                     [--label <kind>] | \
                     split --plan <path|-> | blocked --on <#n,...> --reason <text> | \
                     close [--already-delivered] (--summary <text> | --summary-file <path|->) | \
                     needs (--tool <name,...> | --data <path,...> | --desktop <name,...> | \
                     --resource <name> [--minutes <n>]) --reason <text> | \
                     input <path> | \
                     remember --scope global|repo --kind <kind> --text <t> [--from-answer] [--everywhere] | \
                     dispute <id> --reason <text> | \
                     test-run [--commit <rev> | --stop] | promises | \
                     resolved [--requeue | --obsolete <commit>] --reason <text>";

/// Reads `--flag value` pairs of `flags` for the options in `allowed`, each at most once.
fn options<'a>(
    flags: &[&'a str],
    allowed: &[&str],
) -> Result<std::collections::BTreeMap<String, &'a str>, String> {
    let mut found = std::collections::BTreeMap::new();
    let mut index = 0;
    while index < flags.len() {
        let flag = flags[index];
        if !allowed.contains(&flag) {
            return Err(format!("unknown option {flag}"));
        }
        let value = flags
            .get(index + 1)
            .ok_or_else(|| format!("missing value for {flag}"))?;
        if found.insert(flag.to_owned(), *value).is_some() {
            return Err(format!("duplicate option {flag}"));
        }
        index += 2;
    }
    Ok(found)
}

fn parse_read(refs: &[&str]) -> Result<WorkerCommand, String> {
    let refs: Vec<_> = refs.iter().map(|r| (*r).to_owned()).collect();
    crate::mcp::validate_read(&refs)?;
    Ok(WorkerCommand::Read(refs))
}

/// `pr [--title T] [--body B] [--replies R] [--replace]`, each option at most once.
fn parse_pr(flags: &[&str]) -> Result<WorkerCommand, String> {
    let (mut title, mut body, mut replies, mut replace) = (None, None, None, false);
    let mut index = 0;
    while index < flags.len() {
        if flags[index] == "--replace" {
            if replace {
                return Err("duplicate option --replace".into());
            }
            replace = true;
            index += 1;
            continue;
        }
        let slot = match flags[index] {
            "--title" => &mut title,
            "--body" => &mut body,
            "--replies" => &mut replies,
            other => return Err(format!("unknown option {other}")),
        };
        let value = flags
            .get(index + 1)
            .ok_or_else(|| format!("missing value for {}", flags[index]))?;
        if slot.replace((*value).to_owned()).is_some() {
            return Err(format!("duplicate option {}", flags[index]));
        }
        index += 2;
    }
    Ok(WorkerCommand::Pr {
        title,
        body,
        replace,
        replies,
    })
}

/// Parses what follows `worker`: `context`, `push` or
/// `pr [--title <t>] [--body <text>] [--replace] [--replies <path|->]`, and the other
/// subcommands.
///
/// # Errors
/// Unknown subcommand or option, or a missing value.
pub fn parse(words: &[&str]) -> Result<WorkerCommand, String> {
    match words {
        ["read", refs @ ..] => parse_read(refs),
        ["context"] => Ok(WorkerCommand::Context),
        ["push"] => Ok(WorkerCommand::Push),
        ["promises"] => Ok(WorkerCommand::Promises),
        ["pr", flags @ ..] => parse_pr(flags),
        ["follow-up", flags @ ..] => {
            let mut found = options(
                flags,
                &["--title", "--body-file", "--label", "--size", "--repo"],
            )?;
            let title = found.remove("--title").ok_or("--title is required")?;
            let body_file = found
                .remove("--body-file")
                .ok_or("--body-file is required")?;
            Ok(WorkerCommand::FollowUp {
                title: title.to_owned(),
                body_file: body_file.to_owned(),
                label: found.remove("--label").map(str::to_owned),
                size: found.remove("--size").map(str::to_owned),
                repo: found.remove("--repo").map(str::to_owned),
            })
        }
        ["split", flags @ ..] => {
            let mut found = options(flags, &["--plan"])?;
            let plan_file = found.remove("--plan").ok_or("--plan is required")?;
            Ok(WorkerCommand::Split {
                plan_file: plan_file.to_owned(),
            })
        }
        ["blocked", flags @ ..] => {
            let mut found = options(flags, &["--on", "--reason"])?;
            let on = found.remove("--on").ok_or("--on is required")?;
            let reason = found.remove("--reason").ok_or("--reason is required")?;
            Ok(WorkerCommand::Blocked {
                on: on.to_owned(),
                reason: reason.to_owned(),
            })
        }
        ["close", flags @ ..] => {
            let (already_delivered, flags) = match flags {
                ["--already-delivered", rest @ ..] => (true, rest),
                _ => (false, flags),
            };
            let mut found = options(flags, &["--summary", "--summary-file"])?;
            match (found.remove("--summary"), found.remove("--summary-file")) {
                (Some(summary), None) => Ok(WorkerCommand::Close {
                    summary: summary.to_owned(),
                    file: false,
                    already_delivered,
                }),
                (None, Some(path)) => Ok(WorkerCommand::Close {
                    summary: path.to_owned(),
                    file: true,
                    already_delivered,
                }),
                _ => {
                    Err("give the summary with --summary <text> or --summary-file <path|->".into())
                }
            }
        }
        ["needs", flags @ ..] => parse_needs(flags),
        ["remember", flags @ ..] => parse_remember(flags),
        ["dispute", id, flags @ ..] if !id.starts_with("--") => {
            let id = id
                .trim_start_matches('#')
                .parse::<i64>()
                .ok()
                .filter(|id| *id > 0)
                .ok_or_else(|| format!("{id} is not a memory entry number"))?;
            let mut found = options(flags, &["--reason"])?;
            let reason = found.remove("--reason").ok_or("--reason is required")?;
            Ok(WorkerCommand::Memory(
                gitoodo_core::memory::learn::WorkerMemory::Dispute {
                    id,
                    reason: reason.to_owned(),
                },
            ))
        }
        ["input", path] if !path.starts_with("--") => Ok(WorkerCommand::Input {
            path: (*path).to_owned(),
        }),
        ["test-run", "--stop"] => Ok(WorkerCommand::TestRun {
            commit: String::new(),
            stop: true,
        }),
        ["test-run", flags @ ..] => {
            let found = options(flags, &["--commit"])?;
            Ok(WorkerCommand::TestRun {
                commit: found
                    .get("--commit")
                    .map(|c| (*c).to_owned())
                    .unwrap_or_default(),
                stop: false,
            })
        }
        ["resolved", flags @ ..] => {
            let requeue = flags.contains(&"--requeue");
            let rest: Vec<&str> = flags
                .iter()
                .copied()
                .filter(|f| *f != "--requeue")
                .collect();
            let mut found = options(&rest, &["--reason", "--obsolete"])?;
            let reason = found.remove("--reason").ok_or("--reason is required")?;
            let obsolete = found.remove("--obsolete").map(str::to_owned);
            gitoodo_core::resolver::Outcome::reported(requeue, obsolete.as_deref())?;
            Ok(WorkerCommand::Resolved {
                reason: reason.to_owned(),
                requeue,
                obsolete,
            })
        }
        _ => Err(USAGE.into()),
    }
}

/// `remember --scope global|repo --kind <kind> --text <t> [--from-answer] [--everywhere]`.
/// `gitoodo worker needs`: exactly one of the commands, local files, test desktops or the shared
/// resource the issue cannot go on without, and the reason.
fn parse_needs(flags: &[&str]) -> Result<WorkerCommand, String> {
    let mut found = options(
        flags,
        &[
            "--tool",
            "--data",
            "--desktop",
            "--resource",
            "--minutes",
            "--reason",
        ],
    )?;
    let tools = found.remove("--tool").unwrap_or_default();
    let data = found.remove("--data").unwrap_or_default();
    let desktop = found.remove("--desktop").unwrap_or_default();
    let resource = found.remove("--resource");
    let named = [tools, data, desktop, resource.unwrap_or_default()]
        .iter()
        .filter(|v| !v.is_empty())
        .count();
    if named != 1 {
        return Err(
            "name one of: the missing commands (--tool), the missing local files (--data), the \
             test desktops this machine cannot reach (--desktop) or the shared resource someone \
             else holds (--resource)"
                .into(),
        );
    }
    let minutes = found.remove("--minutes");
    let resource = match resource {
        Some(name) => Some(gitoodo_core::resource_wait::ResourceNeed {
            name: gitoodo_core::resource_wait::parse_name(name)?,
            minutes: minutes
                .map(gitoodo_core::resource_wait::parse_minutes)
                .transpose()?,
        }),
        None if minutes.is_some() => return Err("--minutes goes with --resource only".into()),
        None => None,
    };
    let reason = found.remove("--reason").ok_or("--reason is required")?;
    Ok(WorkerCommand::Needs {
        tools: tools.to_owned(),
        data: data.to_owned(),
        desktop: desktop.to_owned(),
        resource,
        reason: reason.to_owned(),
    })
}

fn parse_remember(flags: &[&str]) -> Result<WorkerCommand, String> {
    use gitoodo_core::memory::{Kind, learn::LearnScope};
    const SWITCHES: [&str; 2] = ["--from-answer", "--everywhere"];
    for switch in SWITCHES {
        if flags.iter().filter(|f| **f == switch).count() > 1 {
            return Err(format!("duplicate option {switch}"));
        }
    }
    let from_answer = flags.contains(&"--from-answer");
    let everywhere = flags.contains(&"--everywhere");
    let rest: Vec<&str> = flags
        .iter()
        .copied()
        .filter(|f| !SWITCHES.contains(f))
        .collect();
    let mut found = options(&rest, &["--scope", "--kind", "--text"])?;
    let scope = found.remove("--scope").ok_or("--scope is required")?;
    let scope = LearnScope::parse(scope)
        .ok_or_else(|| format!("unknown scope {scope} (global or repo)"))?;
    let kind = found.remove("--kind").ok_or("--kind is required")?;
    let kind = Kind::parse(kind).ok_or_else(|| {
        format!(
            "unknown kind {kind} ({})",
            Kind::ALL
                .iter()
                .map(|k| k.as_str())
                .collect::<Vec<_>>()
                .join(", ")
        )
    })?;
    let text = found.remove("--text").ok_or("--text is required")?;
    Ok(WorkerCommand::Memory(
        gitoodo_core::memory::learn::WorkerMemory::Remember {
            scope,
            kind,
            text: text.to_owned(),
            from_answer,
            everywhere,
        },
    ))
}

/// The body of a follow-up from `path` (`-` is standard input), at most the allowed size.
fn read_body(path: &str) -> Result<String, String> {
    read_bounded(
        path,
        gitoodo_core::orchestration::follow_up::MAX_BODY_BYTES,
        "body",
    )
}

/// Longest file `gitoodo worker close --summary-file` reads; the close itself allows
/// [`gitoodo_core::orchestration::umbrella::MAX_SUMMARY_CHARS`] characters, or
/// [`gitoodo_core::orchestration::umbrella::MAX_REPORT_CHARS`] for the result report of result
/// work.
const MAX_SUMMARY_FILE_BYTES: usize = 4 * gitoodo_core::orchestration::umbrella::MAX_REPORT_CHARS;

/// The text of `path` (`-` is standard input), at most `max` bytes; `what` names it in errors.
fn read_bounded(path: &str, max: usize, what: &str) -> Result<String, String> {
    use std::io::Read as _;
    let limit = u64::try_from(max + 1).unwrap_or(u64::MAX);
    let mut text = String::new();
    let read = if path == "-" {
        std::io::stdin().take(limit).read_to_string(&mut text)
    } else {
        std::fs::File::open(path)
            .map_err(|e| format!("cannot read {path}: {e}"))?
            .take(limit)
            .read_to_string(&mut text)
    };
    read.map_err(|e| format!("cannot read the {what}: {e}"))?;
    if text.len() > max {
        return Err(format!("the {what} is longer than {max} bytes"));
    }
    Ok(text)
}

pub async fn run(command: WorkerCommand) -> ExitCode {
    match run_inner(command).await {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => {
            crate::err(&format!("gitoodo worker: {message}"));
            ExitCode::FAILURE
        }
    }
}

async fn current_branch(dir: &std::path::Path) -> Result<String, String> {
    let out = tokio::process::Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(["rev-parse", "--abbrev-ref", "HEAD"])
        .output()
        .await
        .map_err(|e| format!("cannot run git: {e}"))?;
    if !out.status.success() {
        return Err("not inside a git worktree".into());
    }
    Ok(String::from_utf8_lossy(&out.stdout).trim().to_owned())
}

/// `command` with its replies file read and checked (#1567): every later step carries the JSON.
fn with_replies(command: WorkerCommand) -> Result<WorkerCommand, String> {
    let WorkerCommand::Pr {
        title,
        body,
        replace,
        replies: Some(path),
    } = command
    else {
        return Ok(command);
    };
    let text = read_bounded(
        &path,
        gitoodo_core::review_feedback::MAX_REPLIES_BYTES,
        "replies",
    )?;
    gitoodo_core::review_feedback::parse_replies(&text)?;
    Ok(WorkerCommand::Pr {
        title,
        body,
        replace,
        replies: Some(text),
    })
}

async fn run_inner(command: WorkerCommand) -> Result<(), String> {
    let key = gitoodo_core::work_key::read_env_key()
        .ok_or("run this inside a worker (no work key set)")?;
    WorkKey::parse(&key).ok_or("invalid work key")?;
    let command = with_replies(command)?;
    let Some(command) = run_alone(key.clone(), command).await? else {
        return Ok(());
    };
    let cwd = std::env::current_dir().map_err(|e| e.to_string())?;
    if command == WorkerCommand::Promises {
        return crate::promise_checks::check(&cwd).await;
    }
    run_delivery(command, &key, &cwd).await
}

async fn run_delivery(
    command: WorkerCommand,
    key: &str,
    cwd: &std::path::Path,
) -> Result<(), String> {
    // The checks of the promises the branch touches run here, in the worker's own shell, before
    // anything is handed on (#2349); a failed one refuses the delivery.
    let command = match command {
        WorkerCommand::Pr {
            title,
            body,
            replace,
            replies,
        } => WorkerCommand::Pr {
            title,
            body: crate::promise_checks::with_report(cwd, body).await?,
            replace,
            replies,
        },
        other => other,
    };
    if std::env::var_os(crate::satellite::SATELLITE_ENV).is_some() {
        // A satellite holds no forge token: the main host pushes the branch and opens the PR (#582).
        let (pr, title, body, replace, replies) = match command {
            WorkerCommand::Pr {
                title,
                body,
                replace,
                replies,
            } => (true, title, body, replace, replies),
            _ => (false, None, None, false, None),
        };
        let message =
            crate::satellite::forward_deliver(key, (pr, replace), (title, body), replies).await?;
        crate::out(&message);
        return Ok(());
    }
    if crate::worker_broker::managed() {
        use gitoodo_core::dispatcher_rpc::WorkerAction;
        let action = match command {
            WorkerCommand::Read(_) | WorkerCommand::Context => {
                return Err("context is read-only and cannot be delivered".into());
            }
            WorkerCommand::Push => WorkerAction::Push {},
            WorkerCommand::Pr {
                title,
                body,
                replace,
                replies,
            } => WorkerAction::Pr {
                title,
                body,
                replace,
                replies,
            },
            WorkerCommand::FollowUp { .. }
            | WorkerCommand::Split { .. }
            | WorkerCommand::Blocked { .. }
            | WorkerCommand::Close { .. }
            | WorkerCommand::Needs { .. }
            | WorkerCommand::Input { .. }
            | WorkerCommand::Memory(_)
            | WorkerCommand::TestRun { .. }
            | WorkerCommand::Promises
            | WorkerCommand::Resolved { .. } => {
                unreachable!("handled above")
            }
        };
        let result = crate::worker_broker::request(key, action).await?;
        if let Some(message) = result.get("message").and_then(serde_json::Value::as_str) {
            crate::out(message);
        }
        return Ok(());
    }
    crate::worker_broker::refuse_unmanaged_worker()?;
    let dir = std::env::current_dir().map_err(|e| e.to_string())?;
    let message = deliver(command, key, &dir, None).await?;
    crate::out(&message);
    Ok(())
}

/// Runs the worker commands that stand on their own (reading, follow-ups, closing, needs and the
/// like); returns the command when it delivers the branch instead.
async fn run_alone(key: String, command: WorkerCommand) -> Result<Option<WorkerCommand>, String> {
    let key = key.as_str();
    if let WorkerCommand::Read(refs) = command {
        let result = if std::env::var_os(crate::satellite::SATELLITE_ENV).is_some() {
            crate::satellite::forward_read(key, refs).await?
        } else {
            crate::worker_broker::request(
                key,
                gitoodo_core::dispatcher_rpc::WorkerAction::Read { refs },
            )
            .await?
            .to_string()
        };
        crate::out(&result);
        return Ok(None);
    }
    if command == WorkerCommand::Context {
        // A satellite holds no forge token: the main host reads the context (#582).
        let context = if std::env::var_os(crate::satellite::SATELLITE_ENV).is_some() {
            crate::satellite::forward_context(key).await?
        } else {
            crate::mcp::worker_context(key).await?.to_string()
        };
        crate::out(&context);
        return Ok(None);
    }
    if let WorkerCommand::FollowUp {
        title,
        body_file,
        label,
        size,
        repo,
    } = command
    {
        return follow_up(key, title, &body_file, (label, size, repo))
            .await
            .map(|()| None);
    }
    if let WorkerCommand::Split { plan_file } = command {
        return split(key, &plan_file).await.map(|()| None);
    }
    if let WorkerCommand::Blocked { on, reason } = command {
        return blocked(key, &on, reason).await.map(|()| None);
    }
    if let WorkerCommand::Close {
        summary,
        file,
        already_delivered,
    } = command
    {
        return close(key, summary, file, already_delivered)
            .await
            .map(|()| None);
    }
    if let WorkerCommand::Resolved {
        reason,
        requeue,
        obsolete,
    } = command
    {
        return resolved(key, reason, requeue, obsolete)
            .await
            .map(|()| None);
    }
    if let WorkerCommand::Needs {
        tools,
        data,
        desktop,
        resource,
        reason,
    } = command
    {
        return needs(key, (&tools, &data, &desktop), resource, reason)
            .await
            .map(|()| None);
    }
    if let WorkerCommand::Input { path } = command {
        return input(key, &path).await.map(|()| None);
    }
    if let WorkerCommand::Memory(memory) = command {
        return memory_request(key, memory).await.map(|()| None);
    }
    if let WorkerCommand::TestRun { commit, stop } = command {
        return test_run(key, commit, stop).await.map(|()| None);
    }
    Ok(Some(command))
}

/// `gitoodo worker follow-up`: only through the dispatcher's broker, which checks and creates
/// the issue (spec 8.3). On a satellite its service asks the main host, which does the same
/// against the lease. Workers without a capability refuse. `repo` (`--repo`, #2683) names another
/// repository of the same account; the broker decides whether it may take the issue.
async fn follow_up(
    key: &str,
    title: String,
    body_file: &str,
    (label, size, repo): (Option<String>, Option<String>, Option<String>),
) -> Result<(), String> {
    if std::env::var_os(crate::satellite::SATELLITE_ENV).is_some() {
        // A satellite holds no forge token: the main host checks and creates the issue.
        let body = read_body(body_file)?;
        let forwarded = crate::satellite::Forwarded::FollowUp {
            title,
            body,
            label,
            size,
            repo,
        };
        let message = crate::satellite::forward_worker(key, forwarded).await?;
        crate::out(&message);
        return Ok(());
    }
    if !crate::worker_broker::managed() {
        crate::worker_broker::refuse_unmanaged_worker()?;
        return Err(
            "follow-up issues are proposed through the dispatcher; run this inside a \
                    worker it started"
                .into(),
        );
    }
    let body = read_body(body_file)?;
    let action = gitoodo_core::dispatcher_rpc::WorkerAction::FollowUp {
        title,
        body,
        label,
        size,
        repo,
    };
    let result = crate::worker_broker::request(key, action).await?;
    if let Some(message) = result.get("message").and_then(serde_json::Value::as_str) {
        crate::out(message);
    }
    Ok(())
}

/// `gitoodo worker split`: only through the dispatcher's broker, which checks the plan and
/// creates the parts (#1012). On a satellite its service asks the main host, which does the same
/// against the lease. Workers without a capability refuse.
async fn split(key: &str, plan_file: &str) -> Result<(), String> {
    let satellite = std::env::var_os(crate::satellite::SATELLITE_ENV).is_some();
    if !satellite && !crate::worker_broker::managed() {
        crate::worker_broker::refuse_unmanaged_worker()?;
        return Err(
            "an issue is split through the dispatcher; run this inside a worker it started".into(),
        );
    }
    let plan = read_bounded(
        plan_file,
        gitoodo_core::orchestration::split::MAX_PLAN_BYTES,
        "plan",
    )?;
    if satellite {
        // A satellite holds no forge token: the main host checks the plan and creates the parts.
        let message =
            crate::satellite::forward_worker(key, crate::satellite::Forwarded::Split { plan })
                .await?;
        crate::out(&message);
        return Ok(());
    }
    let action = gitoodo_core::dispatcher_rpc::WorkerAction::Split { plan };
    let result = crate::worker_broker::request(key, action).await?;
    if let Some(message) = result.get("message").and_then(serde_json::Value::as_str) {
        crate::out(message);
    }
    Ok(())
}

/// `gitoodo worker blocked`: only through the dispatcher's broker, which records the dependency
/// on the issue and ends the run. On a satellite its service asks the main host, which does the
/// same against the lease. Workers without a capability refuse.
async fn blocked(key: &str, on: &str, reason: String) -> Result<(), String> {
    let satellite = std::env::var_os(crate::satellite::SATELLITE_ENV).is_some();
    if !satellite && !crate::worker_broker::managed() {
        crate::worker_broker::refuse_unmanaged_worker()?;
        return Err(
            "a dependency is recorded through the dispatcher; run this inside a worker it \
             started"
                .into(),
        );
    }
    let on = on
        .split([',', ' '])
        .map(str::trim)
        .filter(|w| !w.is_empty())
        .map(str::to_owned)
        .collect();
    if satellite {
        // A satellite holds no forge token: the main host checks and records the dependency.
        let forwarded = crate::satellite::Forwarded::Blocked { on, reason };
        let message = crate::satellite::forward_worker(key, forwarded).await?;
        crate::out(&message);
        return Ok(());
    }
    let action = gitoodo_core::dispatcher_rpc::WorkerAction::Blocked { on, reason };
    let result = crate::worker_broker::request(key, action).await?;
    if let Some(message) = result.get("message").and_then(serde_json::Value::as_str) {
        crate::out(message);
    }
    Ok(())
}

/// `gitoodo worker close`: only through the dispatcher's broker, which checks that the issue is an
/// umbrella whose children are all closed (#1816), or that the run changes no file (#1880).
/// Already delivered work may leave a diff on the forge after the old PR is closed. The broker
/// posts the summary and closes the issue. On a
/// satellite its service asks the main host, which does the same against the lease. Workers
/// without a capability refuse. With `file` the summary is the path of the file that holds it
/// (`--summary-file`): a report of a task without code (a measurement, an audit) is easier
/// written to a file than quoted on the command line; the close checks its length.
async fn close(
    key: &str,
    summary: String,
    file: bool,
    already_delivered: bool,
) -> Result<(), String> {
    let summary = if file {
        read_bounded(&summary, MAX_SUMMARY_FILE_BYTES, "summary")?
    } else {
        summary
    };
    if std::env::var_os(crate::satellite::SATELLITE_ENV).is_some() {
        // A satellite holds no forge token: the main host checks and closes the issue.
        let message = crate::satellite::forward_close(key, &summary, already_delivered).await?;
        crate::out(&message);
        return Ok(());
    }
    if !crate::worker_broker::managed() {
        crate::worker_broker::refuse_unmanaged_worker()?;
        return Err(
            "an issue is closed through the dispatcher; run this inside a worker it started".into(),
        );
    }
    let action = gitoodo_core::dispatcher_rpc::WorkerAction::Close {
        summary,
        already_delivered,
    };
    let result = crate::worker_broker::request(key, action).await?;
    if let Some(message) = result.get("message").and_then(serde_json::Value::as_str) {
        crate::out(message);
    }
    Ok(())
}

/// `gitoodo worker needs`: the issue goes back because this machine lacks commands it needs
/// (`tools`), local files only the main host has (`data`) or a test desktop it cannot reach
/// (`desktop`). On a satellite its service ends the worker and tells the main host with the exit;
/// here the dispatcher's broker does. Workers without a capability refuse.
async fn needs(
    key: &str,
    (tools, data, desktop): (&str, &str, &str),
    resource: Option<gitoodo_core::resource_wait::ResourceNeed>,
    reason: String,
) -> Result<(), String> {
    if let Some(resource) = resource {
        return needs_resource(key, resource, reason).await;
    }
    let (tools, data, desktops) = if !desktop.is_empty() {
        (
            Vec::new(),
            Vec::new(),
            gitoodo_core::desktop_turn::parse_needed(desktop)?,
        )
    } else if data.is_empty() {
        (
            gitoodo_core::machine_tools::parse(tools)?,
            Vec::new(),
            Vec::new(),
        )
    } else {
        (
            Vec::new(),
            gitoodo_core::inputs::parse_data(data)?,
            Vec::new(),
        )
    };
    if reason.len() > gitoodo_core::machine_tools::MAX_REASON {
        return Err(format!(
            "the reason is longer than {} bytes",
            gitoodo_core::machine_tools::MAX_REASON
        ));
    }
    if std::env::var_os(crate::satellite::SATELLITE_ENV).is_some() {
        let message =
            crate::satellite::forward_needs(key, (tools, data, desktops), None, reason).await?;
        crate::out(&message);
        return Ok(());
    }
    if !crate::worker_broker::managed() {
        crate::worker_broker::refuse_unmanaged_worker()?;
        return Err(
            "an issue is handed back through the dispatcher; run this inside a worker it started"
                .into(),
        );
    }
    let action = gitoodo_core::dispatcher_rpc::WorkerAction::Needs {
        tools,
        reason,
        data,
        desktops,
        resource: None,
    };
    let result = crate::worker_broker::request(key, action).await?;
    if let Some(message) = result.get("message").and_then(serde_json::Value::as_str) {
        crate::out(message);
    }
    Ok(())
}

/// `gitoodo worker needs --resource`: the issue waits for a shared resource someone else holds
/// (`gitoodo_core::resource_wait`). On a satellite its service ends the worker and tells the main
/// host with the exit; here the dispatcher's broker does. Workers without a capability refuse.
async fn needs_resource(
    key: &str,
    resource: gitoodo_core::resource_wait::ResourceNeed,
    reason: String,
) -> Result<(), String> {
    if reason.len() > gitoodo_core::machine_tools::MAX_REASON {
        return Err(format!(
            "the reason is longer than {} bytes",
            gitoodo_core::machine_tools::MAX_REASON
        ));
    }
    if std::env::var_os(crate::satellite::SATELLITE_ENV).is_some() {
        let message = crate::satellite::forward_needs(
            key,
            (Vec::new(), Vec::new(), Vec::new()),
            Some(resource),
            reason,
        )
        .await?;
        crate::out(&message);
        return Ok(());
    }
    if !crate::worker_broker::managed() {
        crate::worker_broker::refuse_unmanaged_worker()?;
        return Err(
            "an issue is handed back through the dispatcher; run this inside a worker it started"
                .into(),
        );
    }
    let action = gitoodo_core::dispatcher_rpc::WorkerAction::Needs {
        tools: Vec::new(),
        reason,
        data: Vec::new(),
        desktops: Vec::new(),
        resource: Some(resource),
    };
    let result = crate::worker_broker::request(key, action).await?;
    if let Some(message) = result.get("message").and_then(serde_json::Value::as_str) {
        crate::out(message);
    }
    Ok(())
}

/// `gitoodo worker remember|dispute` (#2073): only through the dispatcher's broker, which writes
/// the memory file for the worker's issue; on a satellite its service asks the main host, which
/// holds the memory. Workers without a capability refuse.
async fn memory_request(
    key: &str,
    memory: gitoodo_core::memory::learn::WorkerMemory,
) -> Result<(), String> {
    if memory.size() > gitoodo_core::memory::MAX_TEXT_CHARS * 4 {
        return Err("the text is too long for a memory entry".into());
    }
    if std::env::var_os(crate::satellite::SATELLITE_ENV).is_some() {
        let message = crate::satellite::forward_memory(key, memory).await?;
        crate::out(&message);
        return Ok(());
    }
    if !crate::worker_broker::managed() {
        crate::worker_broker::refuse_unmanaged_worker()?;
        return Err(
            "memory is written through the dispatcher; run this inside a worker it started".into(),
        );
    }
    let action = gitoodo_core::dispatcher_rpc::WorkerAction::Memory { memory };
    let result = crate::worker_broker::request(key, action).await?;
    if let Some(message) = result.get("message").and_then(serde_json::Value::as_str) {
        crate::out(message);
    }
    Ok(())
}

/// `gitoodo worker input <path>`: a further local input the main host has, copied into this
/// worktree. On a satellite its service asks the main host; here the dispatcher's broker copies
/// it. Workers without a capability refuse.
async fn input(key: &str, path: &str) -> Result<(), String> {
    let asked = gitoodo_core::inputs::requested(path).map_or_else(
        || Err(gitoodo_core::inputs::not_requested(path)),
        |named| Ok(gitoodo_core::inputs::shown(&named)),
    )?;
    if std::env::var_os(crate::satellite::SATELLITE_ENV).is_some() {
        let message = crate::satellite::forward_input(key, &asked).await?;
        crate::out(&message);
        return Ok(());
    }
    if !crate::worker_broker::managed() {
        crate::worker_broker::refuse_unmanaged_worker()?;
        return Err(
            "local inputs come through the dispatcher; run this inside a worker it started".into(),
        );
    }
    let action = gitoodo_core::dispatcher_rpc::WorkerAction::Input { path: asked };
    let result = crate::worker_broker::request(key, action).await?;
    if let Some(message) = result.get("message").and_then(serde_json::Value::as_str) {
        crate::out(message);
    }
    Ok(())
}

/// `gitoodo worker test-run` (#2083): an approved run of the repository's app with its test
/// account, built and started by Gitoodo. On a satellite its service asks the main host for the
/// approval and starts the run; here the dispatcher's broker does. Workers without a capability
/// refuse.
async fn test_run(key: &str, commit: String, stop: bool) -> Result<(), String> {
    if std::env::var_os(crate::satellite::SATELLITE_ENV).is_some() {
        let message = crate::satellite::forward_test_run(key, commit, stop).await?;
        crate::out(&message);
        return Ok(());
    }
    if !crate::worker_broker::managed() {
        crate::worker_broker::refuse_unmanaged_worker()?;
        return Err(
            "a test run is started through the dispatcher; run this inside a worker it started"
                .into(),
        );
    }
    let action = gitoodo_core::dispatcher_rpc::WorkerAction::TestRun { commit, stop };
    let result = crate::worker_broker::request(key, action).await?;
    if let Some(message) = result.get("message").and_then(serde_json::Value::as_str) {
        crate::out(message);
    }
    Ok(())
}

/// `gitoodo worker resolved`: only for a resolver run (`docs/orchestrator/resolver.md`),
/// through the dispatcher's broker, or on a worker machine through its service, which hands the
/// outcome to the main host with the run's end.
async fn resolved(
    key: &str,
    reason: String,
    requeue: bool,
    obsolete: Option<String>,
) -> Result<(), String> {
    if std::env::var_os(crate::satellite::SATELLITE_ENV).is_some() {
        let message = crate::satellite::forward_resolved(key, reason, requeue, obsolete).await?;
        crate::out(&message);
        return Ok(());
    }
    if !crate::worker_broker::managed() {
        crate::worker_broker::refuse_unmanaged_worker()?;
        return Err(
            "a resolver's outcome is recorded through the dispatcher; run this inside the resolver \
             run it started"
                .into(),
        );
    }
    let action = gitoodo_core::dispatcher_rpc::WorkerAction::Resolved {
        reason,
        requeue,
        obsolete,
    };
    let result = crate::worker_broker::request(key, action).await?;
    if let Some(message) = result.get("message").and_then(serde_json::Value::as_str) {
        crate::out(message);
    }
    Ok(())
}

pub async fn deliver(
    command: WorkerCommand,
    key: &str,
    dir: &std::path::Path,
    assigned_branch: Option<&str>,
) -> Result<String, String> {
    deliver_from(command, key, dir, assigned_branch, None, None)
        .await
        .map_err(|f| f.message)
}

/// What a delivery of a worker machine's bundle on the main host did so far (#1491): the phase
/// it is in and how long each finished phase took. A timeout names the phase it hit, the log
/// line of each delivery the time of every phase, so a slow push can be told from a slow fetch.
#[derive(Debug, Default)]
pub struct DeliveryProgress {
    state: std::sync::Mutex<ProgressState>,
}

#[derive(Debug, Default)]
struct ProgressState {
    phase: Option<(&'static str, std::time::Instant)>,
    done: Vec<(&'static str, u128)>,
    reused_copy: bool,
}

impl DeliveryProgress {
    /// The delivery enters `phase`; the one before it is finished.
    pub fn enter(&self, phase: &'static str) {
        let mut state = self
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some((before, since)) = state.phase.take() {
            state.done.push((before, since.elapsed().as_millis()));
        }
        state.phase = Some((phase, std::time::Instant::now()));
    }

    /// The base came from this computer's copy of the repository, not the whole from the forge.
    pub fn reused_copy(&self, reused: bool) {
        self.state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .reused_copy = reused;
    }

    /// The phase running now, `None` before the first.
    pub fn phase(&self) -> Option<&'static str> {
        self.state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .phase
            .map(|(phase, _)| phase)
    }

    /// Milliseconds per phase, the running one included (`base_fetch=1200 push=800`), and
    /// whether the local copy was reused.
    pub fn summary(&self) -> (String, bool) {
        let state = self
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let running = state
            .phase
            .map(|(phase, since)| (phase, since.elapsed().as_millis()));
        let text = state
            .done
            .iter()
            .copied()
            .chain(running)
            .map(|(phase, ms)| format!("{phase}={ms}"))
            .collect::<Vec<_>>()
            .join(" ");
        (text, state.reused_copy)
    }
}

/// Main host: lends the scratch repository `dir` of a delivered bundle the objects of this
/// computer's copy of the repository and its `origin/<base>` (#1491). The base fetch from the
/// forge then brings only what the copy lacks instead of the whole history (hundreds of MB in a
/// large repository, which made deliveries time out). Only objects are read from the copy, never
/// its configuration; the token-carrying steps still run in `dir`. `false` without a usable copy
/// (none here, a partial clone, no `origin/<base>`): the fetch then brings everything, as before.
pub(crate) async fn reuse_local_copy(
    dir: &std::path::Path,
    copy: &std::path::Path,
    base: &str,
) -> bool {
    if !copy.join(".git").exists() && !copy.join("objects").is_dir() {
        return false;
    }
    if gitoodo_core::satellite_copy::is_partial(copy) {
        return false;
    }
    let tracking = format!("refs/remotes/origin/{base}");
    let Ok(head) = gitoodo_core::token_git::resolve_in(copy, &tracking).await else {
        return false;
    };
    let source = copy.to_path_buf();
    let Ok(Ok(objects)) =
        tokio::task::spawn_blocking(move || gitoodo_core::token_git::common_objects(&source)).await
    else {
        return false;
    };
    let info = dir.join("objects").join("info");
    let lent = tokio::fs::create_dir_all(&info).await.is_ok()
        && tokio::fs::write(
            info.join("alternates"),
            format!("{}\n", objects.to_string_lossy()),
        )
        .await
        .is_ok();
    lent && git_local(dir, &["update-ref", &tracking, &head])
        .await
        .is_ok()
}

/// Why a delivery did not happen.
#[derive(Debug)]
pub struct Failure {
    /// The readable, token-free reason.
    pub message: String,
    /// Set when the forge's branch has commits the delivered one lacks: the base branch, so the
    /// forge's commits can be sent to the satellite.
    forge_ahead_of: Option<String>,
}

impl From<String> for Failure {
    fn from(message: String) -> Self {
        Self {
            message,
            forge_ahead_of: None,
        }
    }
}

impl From<&str> for Failure {
    fn from(message: &str) -> Self {
        message.to_owned().into()
    }
}

/// A satellite's delivery the forge's branch is ahead of: the scratch repository holds the
/// forge's base and worker branch (`refs/remotes/origin/…`), ready to be sent to the satellite.
#[derive(Debug)]
pub struct ForgeAhead {
    pub fetched: gitoodo_core::hygiene::temp::Scratch,
    pub base: String,
}

/// The reason a delivery lacking the forge's commits is refused; the caller adds how the
/// worker gets them.
fn forge_ahead(branch: &str, head: &str) -> String {
    format!(
        "nothing was pushed: the delivery cannot automatically replace {branch} on the forge at \
         commit {head}. Fetch that head if you haven't already, and integrate its commits if they \
         belong in the delivery. \
         Otherwise, {}",
        gitoodo_core::worker_pr::replace_hint()
    )
}

/// Whether `refs/heads/<branch>` in `dir` holds the forge's branch (`refs/remotes/origin/…`).
pub(crate) async fn contains_forge_branch(
    dir: &std::path::Path,
    branch: &str,
) -> Result<bool, String> {
    let out = tokio::process::Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(["merge-base", "--is-ancestor"])
        .arg(format!("refs/remotes/origin/{branch}"))
        .arg(format!("refs/heads/{branch}"))
        .stdin(std::process::Stdio::null())
        .output()
        .await
        .map_err(|e| format!("cannot run git: {e}"))?;
    match out.status.code() {
        Some(0) => Ok(true),
        Some(1) => Ok(false),
        _ => Err(format!(
            "cannot compare {branch} with the forge: {}",
            String::from_utf8_lossy(&out.stderr)
                .lines()
                .next()
                .unwrap_or_default()
        )),
    }
}

/// Guard checked right before `push_ref` for a satellite delivery (#2345): re-checks the lease
/// and holds it across the push so a successor run cannot take over while the push runs.
pub type BeforePush<'a> = &'a (dyn Fn() -> Result<crate::fleet::DeliveryHold, String> + Sync);

/// Delivers a branch a satellite worker sent as a git bundle (#582): a scratch bare repository gets
/// the base from the forge and the commits from the bundle, then the usual push and pull request
/// run from there with this host's token. The scratch folder is removed afterwards, unless the
/// forge's branch is ahead: then it comes back with the refusal ([`ForgeAhead`]). `known` is the
/// satellite's `refs/remotes/origin/<branch>`: a rebased branch replaces the forge's one only
/// while that is the forge's head (#1565); without it the delivery is refused as before.
///
/// # Errors
/// As [`deliver`], plus an unusable bundle.
pub async fn deliver_bundle(
    command: WorkerCommand,
    key: &str,
    branch: &str,
    bundle: &[u8],
    known: Option<&str>,
    progress: &DeliveryProgress,
    before_push: Option<BeforePush<'_>>,
) -> Result<String, (String, Option<ForgeAhead>)> {
    let plain = |message: String| (message, None);
    progress.enter("prepare");
    // Below Gitoodo's temp root (#771); removed when `scratch` drops, also on an early return or
    // a cancelled delivery, and by the start-up sweep after a crash.
    let scratch = gitoodo_core::hygiene::temp::scratch("deliver")
        .map_err(|e| plain(format!("cannot create a scratch folder: {e}")))?;
    let dir = scratch.path();
    git_local(dir, &["init", "--bare", "--quiet"])
        .await
        .map_err(plain)?;
    let file = dir.join("incoming.bundle");
    tokio::fs::write(&file, bundle)
        .await
        .map_err(|e| plain(format!("cannot store the bundle: {e}")))?;
    match deliver_from(
        command,
        key,
        dir,
        Some(branch),
        Some((&file, known, progress)),
        before_push,
    )
    .await
    {
        Ok(message) => Ok(message),
        Err(Failure {
            message,
            forge_ahead_of: Some(base),
        }) => Err((
            message,
            Some(ForgeAhead {
                fetched: scratch,
                base,
            }),
        )),
        Err(failure) => Err(plain(failure.message)),
    }
}

pub(crate) async fn git_local(dir: &std::path::Path, args: &[&str]) -> Result<(), String> {
    let out = tokio::process::Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(args)
        .env("GIT_TERMINAL_PROMPT", "0")
        .stdin(std::process::Stdio::null())
        .output()
        .await
        .map_err(|e| format!("cannot run git: {e}"))?;
    if out.status.success() {
        Ok(())
    } else {
        let text = String::from_utf8_lossy(&out.stderr);
        Err(format!(
            "git failed: {}",
            text.lines().next().unwrap_or_default()
        ))
    }
}

/// Lends the delivery's scratch repository this computer's copy of the repository (`config`,
/// account id and forge address), which already holds nearly all of the base (#1491).
pub(crate) async fn borrow_local_copy(
    dir: &std::path::Path,
    (config, account_id, base_url): (Config, String, String),
    repo: String,
    base: &str,
) -> bool {
    let home = std::env::var_os("HOME").map_or_else(|| "/".into(), std::path::PathBuf::from);
    let copy = tokio::task::spawn_blocking(move || {
        config.local_copy(&home, &account_id, &base_url, &repo).path
    })
    .await;
    match copy {
        Ok(copy) => reuse_local_copy(dir, &copy, base).await,
        Err(_) => false,
    }
}

/// Refuses a command that delivers nothing (no push, no pull request).
fn delivers(command: &WorkerCommand) -> Result<(), Failure> {
    if *command == WorkerCommand::Context {
        return Err("context is read-only and cannot be delivered".into());
    }
    if matches!(
        command,
        WorkerCommand::Read(_)
            | WorkerCommand::FollowUp { .. }
            | WorkerCommand::Split { .. }
            | WorkerCommand::Blocked { .. }
            | WorkerCommand::Close { .. }
            | WorkerCommand::Memory(_)
            | WorkerCommand::Resolved { .. }
            | WorkerCommand::Promises
    ) {
        return Err(
            "a follow-up proposal, a split, a dependency, a close or a resolver's outcome is not a \
             delivery"
                .into(),
        );
    }
    Ok(())
}

/// The body without the hidden report of the checks `gitoodo worker pr` ran for the promises
/// the branch touches (#2349), the report, and the section listing them in the forge's language.
fn promise_text(
    config: &Config,
    (account, repo): (&str, &str),
    body: Option<String>,
) -> (String, Option<gitoodo_core::promises::Report>, String) {
    let (body, report) = gitoodo_core::promises::take_report(body.as_deref().unwrap_or_default());
    let section = report.as_ref().map_or_else(String::new, |report| {
        gitoodo_core::promises::pr_section(report, config.forge_locale(account, repo, ""))
    });
    (body, report, section)
}

/// Keeps the checks a delivery reported for pull request `pull`: the merge step reads them, and a
/// passed one marks its promise green on that commit.
fn record_promise_checks(
    (account, repo): (&str, &str),
    pull: u64,
    report: Option<&gitoodo_core::promises::Report>,
) {
    if let Some(report) = report
        && let Ok(state_dir) = gitoodo_core::paths::state_dir()
    {
        gitoodo_core::promises::store::record(
            &state_dir,
            &gitoodo_core::promises::store::key(account, repo),
            pull,
            report,
            time::OffsetDateTime::now_utc().unix_timestamp(),
        );
    }
}

/// Local git ref to read and push: the assigned branch ref for normal issue worktrees,
/// or `HEAD` when delivering a detached care-order pull-request worktree (so a same-named
/// local branch of the person with unpublished commits is never pushed).
fn delivery_local_ref(assigned_branch: Option<&str>, detached_pull: bool) -> String {
    if detached_pull {
        return "HEAD".to_owned();
    }
    assigned_branch.map_or_else(|| "HEAD".to_owned(), |b| format!("refs/heads/{b}"))
}

/// Resolves the target branch name and whether this is a detached care-order pull-request
/// worktree (where `HEAD` must be pushed instead of any same-named local branch).
async fn resolve_delivery_branch(
    dir: &std::path::Path,
    item: WorkItem,
    has_bundle: bool,
    assigned_branch: Option<&str>,
) -> Result<(String, bool), Failure> {
    match (has_bundle, assigned_branch) {
        (true, Some(assigned)) => Ok((assigned.to_owned(), false)),
        (true, None) => Err("a bundle needs its assigned branch".into()),
        (false, Some(assigned)) if item.is_pull() => {
            let current = current_branch(dir).await?;
            Ok(if current == "HEAD" {
                (assigned.to_owned(), true)
            } else {
                (current, false)
            })
        }
        (false, _) => Ok((current_branch(dir).await?, false)),
    }
}

/// Refuses a delivery whose commits since `base` add or change one of the repository's checkout
/// files (`gitoodo_core::checkout_files`): the configured targets resolved on this machine and
/// the files placed in `dir`. A check git cannot make is logged and lets the delivery go.
async fn refuse_checkout_files(
    dir: &std::path::Path,
    config: &Config,
    (account, repo): (&str, &str),
    base: &str,
    head: &str,
) -> Result<(), String> {
    let (dir, entries, base, head) = (
        dir.to_path_buf(),
        config.checkout_files(account, repo),
        format!("refs/remotes/origin/{base}"),
        head.to_owned(),
    );
    let found = tokio::task::spawn_blocking(move || {
        let home = std::env::var_os("HOME").map_or_else(|| "/".into(), std::path::PathBuf::from);
        let guarded = gitoodo_core::checkout_files::guarded(&entries, &home, &dir);
        gitoodo_core::checkout_files::committed(&dir, &base, &head, &guarded)
    })
    .await
    .map_err(|e| e.to_string())?;
    match found {
        Some(paths) if !paths.is_empty() => {
            tracing::warn!(event = "worker.checkout_files_refused", files = %paths.join(","), "the delivery commits checkout files; refused");
            Err(gitoodo_core::checkout_files::refusal(&paths))
        }
        Some(_) => Ok(()),
        None => {
            tracing::warn!(
                event = "worker.checkout_files_unchecked",
                "the commits could not be checked for checkout files"
            );
            Ok(())
        }
    }
}

/// Resolves the PR base, including an issue-specific target (#2762), and protects both the
/// repository's long-lived branches and the issue's target from worker pushes.
async fn delivery_base(
    target: &gitoodo_core::orchestration::Target,
    item: WorkItem,
    branch: &str,
) -> Result<(String, bool, Vec<String>), Failure> {
    let (usual, mut protected) = delivery_branches(target, branch).await?;
    match target.issue_target(item).await? {
        Some(own) => {
            gitoodo_core::worker_pr::check_branch(branch, &own).map_err(pr_failure)?;
            if !protected.contains(&own) {
                protected.push(own.clone());
            }
            Ok((own, true, protected))
        }
        None => Ok((usual, false, protected)),
    }
}

/// [`refuse_foreign_base`] against the repository's target branch, fetched into `dir` first.
async fn guard_own_target(
    target: &gitoodo_core::orchestration::Target,
    (dir, url): (&std::path::Path, &str),
    (head, base): (&str, &str),
    login: (&str, &gitoodo_core::secrets::Token, &std::path::Path),
) -> Result<(), Failure> {
    let Some(usual) = target.target_branch().await.filter(|usual| usual != base) else {
        return Ok(());
    };
    gitoodo_core::worker_pr::fetch_base(dir, url, &usual, login)
        .await
        .map_err(pr_failure)?;
    Ok(refuse_foreign_base(dir, head, base, &usual).await?)
}

/// Refuses a delivery to an issue's own target `base` (#2762) whose `head` was cut from the
/// repository's `usual` target: it would carry that branch's unreleased commits into `base`.
/// Needs both as `refs/remotes/origin/…` in `dir`.
async fn refuse_foreign_base(
    dir: &std::path::Path,
    head: &str,
    base: &str,
    usual: &str,
) -> Result<(), String> {
    let usual_ref = format!("refs/remotes/origin/{usual}");
    let out = tokio::process::Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(["merge-base", &usual_ref, head])
        .stdin(std::process::Stdio::null())
        .output()
        .await
        .map_err(|e| format!("cannot run git: {e}"))?;
    let fork = String::from_utf8_lossy(&out.stdout).trim().to_owned();
    let base_ref = format!("refs/remotes/origin/{base}");
    if out.status.success()
        && git_local(dir, &["merge-base", "--is-ancestor", &fork, &base_ref])
            .await
            .is_ok()
    {
        return Ok(());
    }
    Err(format!(
        "nothing was pushed: this issue's pull request goes into {base}, but the branch holds \
         commits of {usual} that {base} does not have. Move your own commits onto origin/{base} \
         (`git rebase --onto origin/{base} origin/{usual}`), then deliver again"
    ))
}

/// Checks the command delivers at all (`delivers`); `worker pr` from a local worktree also
/// refuses uncommitted changes (#2634), a bundle holds only what was committed already.
async fn deliverable(
    command: &WorkerCommand,
    dir: &std::path::Path,
    has_bundle: bool,
) -> Result<(), Failure> {
    delivers(command)?;
    if !has_bundle && matches!(command, WorkerCommand::Pr { .. }) {
        gitoodo_core::worker_pr::ensure_committed(dir)
            .await
            .map_err(pr_failure)?;
    }
    Ok(())
}

/// Resolves the PR base and refuses a delivery from any long-lived branch before pushing.
pub(crate) async fn delivery_branches(
    target: &gitoodo_core::orchestration::Target,
    branch: &str,
) -> Result<(String, Vec<String>), Failure> {
    let (branches, protected) = gitoodo_core::repo_branches::protected(
        target.adapter.as_ref(),
        &target.repo,
        target.config.integration_branch.as_deref(),
        target.config.release_branch.as_deref(),
    )
    .await
    .map_err(|reason| reason.text())?;
    gitoodo_core::worker_pr::check_protected(branch, &protected).map_err(pr_failure)?;
    Ok((branches.target, protected))
}

async fn deliver_from(
    command: WorkerCommand,
    key: &str,
    dir: &std::path::Path,
    assigned_branch: Option<&str>,
    bundle: Option<(&std::path::Path, Option<&str>, &DeliveryProgress)>,
    before_push: Option<BeforePush<'_>>,
) -> Result<String, Failure> {
    deliverable(&command, dir, bundle.is_some()).await?;
    let work = WorkKey::parse(key).ok_or("invalid work key")?;
    let (account_id, repo_name, item) = (work.account, work.repo, work.item);
    let (branch, detached_pull) =
        resolve_delivery_branch(dir, item, bundle.is_some(), assigned_branch).await?;
    check_assignment(&branch, assigned_branch)?;
    let config_dir = gitoodo_core::paths::config_dir().map_err(|e| e.to_string())?;
    let mut config = crate::work::load_config(&config_dir).await?;
    config
        .repos
        .retain(|r| r.account_id == account_id && r.full_name == repo_name);
    let settings = load_settings(&config_dir)
        .map_err(|e| e.to_string())?
        .settings;
    // Push and pull request are writes: the orchestrator account of the forge host (#764).
    let account = gitoodo_core::orchestration::acting::write_account(
        &config,
        &settings.accounts,
        &account_id,
    )
    .ok_or("the account of this issue is not connected")?
    .clone();
    let targets = crate::work::targets(&config, &settings).await?;
    let target = targets
        .first()
        .ok_or_else(|| format!("repository {repo_name} is not configured"))?;
    if !target.config.state.writes() {
        return Err(format!("repository {repo_name} is not writable").into());
    }
    let token = ServiceEnvStore::new(KeyringStore::new())
        .get(&account.id)
        .map_err(|e| e.to_string())?
        .ok_or("no token for the account")?;

    let (base, own_target, protected) = delivery_base(target, item, &branch).await?;
    let url = remote_url(&account.base_url, &target.repo.full_name).map_err(pr_failure)?;
    let exe = std::env::current_exe().map_err(|e| format!("own path: {e}"))?;
    let user = push_username(account.kind, &account.login);
    let login = (user.as_str(), &token, exe.as_path());
    let request = replace_request(&command, target, &config, item).await?;
    let allowance = (&request, config.dispatch.replace_rebased);
    // Pin the commit checked for replacement to the commit that will be pushed. A bundle's
    // branch is in a private scratch repository and has to be imported before it can be resolved.
    let local = delivery_local_ref(assigned_branch, detached_pull);
    let resolve_head = || async {
        gitoodo_core::token_git::resolve_in(dir, &local)
            .await
            .map_err(pr_failure)
    };
    let (head, lease) = if let Some((file, known, progress)) = bundle {
        let copy = (config.clone(), account_id.clone(), account.base_url.clone());
        progress.reused_copy(borrow_local_copy(dir, copy, repo_name.clone(), &base).await);
        let lease = bundle_lease(
            dir,
            &url,
            (&branch, &base),
            (file, known),
            (login, allowance),
            progress,
        )
        .await?;
        (resolve_head().await?, lease)
    } else {
        let head = resolve_head().await?;
        let lease = local_lease(dir, &url, (&branch, &base), (&head, allowance), login).await?;
        (head, lease)
    };
    // Re-check the lease right before pushing and hold it across the push so a successor run
    // cannot take over between bundle preparation and the push (#2345).
    let _delivery_hold = before_push.map(|guard| guard()).transpose()?;
    let progress = bundle.map(|(_, _, progress)| progress);
    if let Some(progress) = progress {
        progress.enter("push");
    }
    if let WorkItem::Pull(number) = item {
        assigned_pull_url(target, &config.profile, number, &branch).await?;
    }
    refuse_checkout_files(dir, &config, (&account_id, &repo_name), &base, &head).await?;
    if own_target {
        guard_own_target(target, (dir, &url), (&head, &base), login).await?;
    }
    let pushed = push_ref(dir, &url, &head, &branch, lease.as_deref(), login)
        .await
        .map_err(pr_failure)?;
    let replaced = replaced_note(lease.is_some(), &request);
    let message = if assigned_branch.is_some() {
        format!("pushed {branch}{replaced}")
    } else {
        format!("pushed {branch}{replaced}\n{pushed}")
    };

    let WorkerCommand::Pr {
        title,
        body,
        replies,
        ..
    } = command
    else {
        return Ok(message);
    };
    if let Some(progress) = progress {
        progress.enter("pull_request");
    }
    let (body, report, section) = promise_text(&config, (&account_id, &repo_name), body);
    let number = match item {
        WorkItem::Issue(number) => number,
        WorkItem::Pull(pull_number) => {
            return deliver_pull_update(
                (target, &config.profile, &account.base_url),
                (key, &account_id, &repo_name, pull_number),
                (&branch, &head),
                (report.as_ref(), replies.as_deref(), message),
            )
            .await;
        }
    };
    let title_given = title.is_some();
    let title = pull_title(target, number, title).await?;
    let text = PullText {
        title: &title,
        title_given,
        body: &body,
        promises: &section,
    };
    let opened = open_or_reuse_pr(
        target.adapter.as_ref(),
        &target.repo,
        number,
        &branch,
        (&base, &protected),
        text,
    )
    .await
    .map_err(pr_failure)?;
    let pull = opened.pull;
    record_promise_checks((&account_id, &repo_name), pull.number, report.as_ref());
    let message = after_delivery(
        target,
        (key, item),
        pull.number,
        replies.as_deref(),
        message,
    )
    .await;
    let shown = rewrite_origin(&pull.html_url, &account.base_url).unwrap_or(pull.html_url);
    Ok(opened_message(
        &message,
        (pull.number, &shown, &base),
        (opened.existing, &opened.adopted),
    ))
}

/// What the worker reads about the pull request of its delivery, with the branch it goes into.
fn opened_message<S: std::borrow::Borrow<str>>(
    message: &str,
    (number, shown, base): (u64, &str, &str),
    (existing, adopted): (bool, &[S]),
) -> String {
    if existing {
        let updated = if adopted.is_empty() {
            String::new()
        } else {
            format!(" (updated: {})", adopted.join(", "))
        };
        return format!(
            "{message}\npull request #{} was already open for this branch; it now has the pushed \
             commits and counts as this issue's delivery{updated}: {shown}",
            number
        );
    }
    format!(
        "{message}\nopened pull request #{} against {base}: {shown}",
        number
    )
}

async fn deliver_pull_update(
    (target, profile, base_url): (
        &gitoodo_core::orchestration::Target,
        &gitoodo_core::orchestration::config::Profile,
        &str,
    ),
    (key, account_id, repo_name, pull_number): (&str, &str, &str, u64),
    (branch, head): (&str, &str),
    (report, replies, message): (
        Option<&gitoodo_core::promises::Report>,
        Option<&str>,
        String,
    ),
) -> Result<String, Failure> {
    let url = assigned_pull_url(target, profile, pull_number, branch).await?;
    let actual = target
        .adapter
        .pull_head_sha(&target.repo, pull_number)
        .await
        .map_err(|e| e.to_string())?;
    if actual != head {
        return Err(
            format!("pull request !{pull_number} has head {actual}, expected {head}").into(),
        );
    }
    let shown = rewrite_origin(&url, base_url).unwrap_or(url);
    record_promise_checks((account_id, repo_name), pull_number, report);
    let message = after_delivery(
        target,
        (key, WorkItem::Pull(pull_number)),
        pull_number,
        replies,
        message,
    )
    .await;
    Ok(format!(
        "{message}\nupdated pull request !{pull_number}: {shown}"
    ))
}

async fn assigned_pull_url(
    target: &gitoodo_core::orchestration::Target,
    profile: &gitoodo_core::orchestration::config::Profile,
    number: u64,
    branch: &str,
) -> Result<String, Failure> {
    let pulls = target
        .adapter
        .open_pulls(&target.repo)
        .await
        .map_err(|e| e.to_string())?;
    let pull = gitoodo_core::worker_pr::assigned_pull(&pulls, number, branch).ok_or_else(|| {
        format!("expected open pull request !{number} from branch {branch} in this repository")
    })?;
    if gitoodo_core::care_order::requested(&pull.labels, profile).is_none() {
        return Err(
            format!("care order on pull request !{number} was withdrawn; push refused").into(),
        );
    }
    Ok(pull.html_url.clone())
}

/// The worker's `--replace` request and whether the dispatcher allows a content-preserving
/// rebase when the base has moved on again.
type ReplaceAllowance<'a> = (&'a ReplaceRequest, bool);

/// The pull request's title: the worker's, else the issue's title with `(#n)`.
async fn pull_title(
    target: &gitoodo_core::orchestration::Target,
    number: u64,
    title: Option<String>,
) -> Result<String, String> {
    if let Some(title) = title {
        return Ok(title);
    }
    let issue = target
        .adapter
        .get_issue(&target.repo, number, IssueKind::Issue)
        .await
        .map_err(|e| e.to_string())?;
    Ok(format!("{} (#{number})", issue.title))
}

/// What follows a delivered pull request `pull` of issue `number`: the worker's open questions
/// on the issue that nobody answered lose their cause (#1605) and are withdrawn, and the worker's
/// answers to the review points (#1567) are posted at their threads, now that the branch holds
/// the work they describe. `message` with what the answers did.
async fn after_delivery(
    target: &gitoodo_core::orchestration::Target,
    (key, item): (&str, WorkItem),
    pull: u64,
    replies: Option<&str>,
    message: String,
) -> String {
    let retracted = gitoodo_core::question_retract::retract_open_worker_questions_for(
        target.adapter.as_ref(),
        &target.repo,
        item,
        &gitoodo_core::question_retract::delivered_reason(pull),
    )
    .await;
    if retracted > 0 {
        tracing::info!(event = "question.retracted", issue = %key, count = retracted, pull, "open worker questions withdrawn after the delivery");
    }
    match replies {
        Some(text) => format!("{message}\n{}", post_replies(target, key, pull, text).await),
        None => message,
    }
}

/// Posts the worker's `replies` (JSON, checked by `gitoodo worker pr`) to the open review points
/// of `key` on pull request `pull`; the line the worker reads, also when nothing could be posted.
async fn post_replies(
    target: &gitoodo_core::orchestration::Target,
    key: &str,
    pull: u64,
    text: &str,
) -> String {
    let replies = match gitoodo_core::review_feedback::parse_replies(text) {
        Ok(replies) => replies,
        Err(reason) => return format!("review answers not posted: {reason}"),
    };
    let Ok(state_dir) = gitoodo_core::paths::state_dir() else {
        return "review answers not posted: no state folder on the main host".to_owned();
    };
    let now = time::OffsetDateTime::now_utc().unix_timestamp();
    match gitoodo_core::review_feedback::post(
        target.adapter.as_ref(),
        &target.repo,
        pull,
        (&state_dir, key),
        &replies,
        now,
    )
    .await
    {
        Ok(posted) => {
            tracing::info!(event = "review.answered", issue = %key, pull, answered = posted.answered, resolved = posted.resolved, unknown = posted.unknown.len(), failed = posted.failed.len(), "review answers posted");
            posted.summary()
        }
        Err(reason) => format!("review answers posted, but {reason}"),
    }
}

/// What the delivery's message adds when the push replaced the forge's branch (`replaced`).
fn replaced_note(replaced: bool, request: &ReplaceRequest) -> String {
    match (replaced, request) {
        (false, _) => String::new(),
        (true, ReplaceRequest::Approved(approval)) => format!(
            " (replaced its earlier state on the forge with your branch, as {} approved on the \
             issue)",
            approval.by
        ),
        (true, _) => " (replaced its earlier state on the forge with your rebased branch)".into(),
    }
}

/// What `--replace` of `command` brings (#1644): with it, whether a person approved replacing
/// the forge's branch of issue `number`, by their answer to an approval question
/// ([`gitoodo_core::branch_replace::approval`]), trusted by the rules of the brief.
async fn replace_request(
    command: &WorkerCommand,
    target: &gitoodo_core::orchestration::Target,
    config: &Config,
    item: WorkItem,
) -> Result<ReplaceRequest, String> {
    if !matches!(command, WorkerCommand::Pr { replace: true, .. }) {
        return Ok(ReplaceRequest::NotAsked);
    }
    let comments = target
        .adapter
        .list_comments(&target.repo, item.number(), item.kind())
        .await
        .map_err(|e| format!("cannot read the issue's answers: {e}"))?;
    let trusted = gitoodo_core::orchestration::intake::trusted_people(
        target,
        config,
        comments.iter().map(|c| c.author.as_str()),
    )
    .await;
    let approved = gitoodo_core::branch_replace::approval(&comments, &|login| {
        trusted.contains(&login.to_ascii_lowercase())
    });
    Ok(approved.map_or(ReplaceRequest::Unapproved, ReplaceRequest::Approved))
}

/// A satellite's bundle in the scratch `dir`: fetches the base and the bundle, then the forge's
/// branch. The forge's branch must be part of what arrived, the push never replaces commits it
/// has (someone pushed in between, or the branch was updated onto the base): the worker gets
/// them and integrates them itself. The exceptions are a content-preserving rebase (#1565, also
/// onto a base that moved on again with `dispatch.replace_rebased`, #2044) and a replace a person
/// approved (#1644): the lease on the
/// forge's head when `known` is that head ([`gitoodo_core::worker_pr::replacement`]).
async fn bundle_lease(
    dir: &std::path::Path,
    url: &str,
    (branch, base): (&str, &str),
    (file, known): (&std::path::Path, Option<&str>),
    (login, request): (
        (&str, &gitoodo_core::secrets::Token, &std::path::Path),
        ReplaceAllowance<'_>,
    ),
    progress: &DeliveryProgress,
) -> Result<Option<String>, Failure> {
    progress.enter("base_fetch");
    gitoodo_core::worker_pr::fetch_base(dir, url, base, login)
        .await
        .map_err(pr_failure)?;
    let spec = format!("refs/heads/{branch}:refs/heads/{branch}");
    let file = file.to_string_lossy();
    progress.enter("bundle_apply");
    git_local(dir, &["fetch", "--quiet", "--no-tags", &file, &spec])
        .await
        .map_err(|e| format!("the bundle does not apply to the base branch: {e}"))?;
    progress.enter("forge_branch");
    let on_forge = gitoodo_core::satellite_copy::fetch_source(dir, url, base, branch, login)
        .await
        .map_err(|e| e.to_string())?;
    if !on_forge || contains_forge_branch(dir, branch).await? {
        return Ok(None);
    }
    let resolve = |rev: String| async move {
        gitoodo_core::token_git::resolve_in(dir, &rev)
            .await
            .map_err(pr_failure)
    };
    let forge = resolve(format!("refs/remotes/origin/{branch}")).await?;
    let base_head = resolve(format!("refs/remotes/origin/{base}")).await?;
    let delivered = format!("refs/heads/{branch}");
    let ahead = |message: String| Failure {
        message,
        forge_ahead_of: Some(base.to_owned()),
    };
    match gitoodo_core::worker_pr::replacement(
        dir,
        &delivered,
        (&forge, known),
        &base_head,
        request.0,
        request.1,
    )
    .await
    {
        Replacement::Lease(head) => Ok(Some(head)),
        Replacement::Refused => Err(ahead(forge_ahead(branch, &forge))),
        Replacement::Moved => Err(ahead(gitoodo_core::worker_pr::moved_text(branch))),
        Replacement::NotNamed(head) => {
            Err(gitoodo_core::worker_pr::not_named_text(branch, &head).into())
        }
        Replacement::Unapproved => Err(gitoodo_core::worker_pr::unapproved_text(branch).into()),
    }
}

/// A worker's own checkout: the lease for a content-preserving rebase or an approved replace,
/// `None` for an ordinary push, or a refusal before pushing a divergent, fetched head.
async fn local_lease(
    dir: &std::path::Path,
    url: &str,
    (branch, base): (&str, &str),
    (delivered, request): (&str, ReplaceAllowance<'_>),
    login: (&str, &gitoodo_core::secrets::Token, &std::path::Path),
) -> Result<Option<String>, String> {
    let Some(forge) = gitoodo_core::worker_pr::forge_branch_head(url, branch, login)
        .await
        .map_err(pr_failure)?
    else {
        return Ok(None);
    };
    if is_ancestor(dir, &forge, delivered).await {
        // A fast-forward: nothing on the forge is replaced.
        return Ok(None);
    }
    let known = gitoodo_core::token_git::resolve_in(dir, &format!("refs/remotes/origin/{branch}"))
        .await
        .ok();
    if *request.0 == ReplaceRequest::NotAsked && known.as_deref() != Some(forge.as_str()) {
        return Err(forge_ahead(branch, &forge));
    }
    let base_head = gitoodo_core::worker_pr::fetch_base(dir, url, base, login)
        .await
        .map_err(pr_failure)?;
    match gitoodo_core::worker_pr::replacement(
        dir,
        delivered,
        (&forge, known.as_deref()),
        &base_head,
        request.0,
        request.1,
    )
    .await
    {
        Replacement::Lease(head) => Ok(Some(head)),
        Replacement::Refused => Err(forge_ahead(branch, &forge)),
        Replacement::Moved => Err(gitoodo_core::worker_pr::moved_text(branch)),
        Replacement::NotNamed(head) => Err(gitoodo_core::worker_pr::not_named_text(branch, &head)),
        Replacement::Unapproved => Err(gitoodo_core::worker_pr::unapproved_text(branch)),
    }
}

async fn is_ancestor(dir: &std::path::Path, ancestor: &str, of: &str) -> bool {
    git_local(dir, &["merge-base", "--is-ancestor", ancestor, of])
        .await
        .is_ok()
}

/// A delivery step's error as the failure's message. Gitoodo's own refusals
/// ([`WorkerPrError::worker_text`]: a bad branch, an empty title, changes not committed …) are
/// already the worker's reason and go through verbatim, marked as such
/// ([`crate::worker_broker::DELIVERY_REFUSED`]); git's and the forge's output is mapped to a
/// fixed reason by [`worker_reason`] later.
pub(crate) fn pr_failure(error: WorkerPrError) -> String {
    match error.worker_text() {
        Some(text) => format!("{}{text}", crate::worker_broker::DELIVERY_REFUSED),
        None => error.to_string(),
    }
}

/// What a worker reads when its `gitoodo worker push|pr` failed (#1605): a fixed reason it can act
/// on for the `message` of the failure, never the forge's or transport's own text (it can carry
/// response bodies). Only git's first line of a refused push goes along, clipped.
#[must_use]
pub fn worker_reason(message: &str) -> String {
    let lower = message.to_ascii_lowercase();
    let has = |parts: &[&str]| parts.iter().any(|p| lower.contains(p));
    // Built from fixed texts and the worker's own branch name: they say what to do already.
    if has(&[
        "worker branch does not match its assignment",
        "nothing was pushed:",
        "is not a usable branch name",
        "refusing to push or open a pull request",
        "the title is empty",
        "was withdrawn; push refused",
    ]) {
        return message.to_owned();
    }
    if lower == "worker operation timed out" {
        return "the delivery took longer than Gitoodo waits for it and may still finish; run the \
                same command again in a minute (a pull request open from your branch is taken \
                over as the delivery)"
            .into();
    }
    if has(&[
        "no commits between",
        "there are no commits",
        "has no commits",
    ]) {
        return "the branch has no commits on top of the base; commit your work (`git status`), \
                then deliver again"
            .into();
    }
    if has(&["already exists"]) || has(&["(409)"]) {
        return "the forge has a pull request from this branch open already but did not list it, \
                so it could not be taken over; your commits are pushed. Run `gitoodo worker pr` \
                once more; if it is refused again, end your turn without asking: Gitoodo takes \
                that pull request as the delivery after the run"
            .into();
    }
    if has(&["(422)", "(400)"]) {
        return "the forge refused the pull request as invalid; check that your branch has commits \
                beyond the base and the title is not empty, then deliver again"
            .into();
    }
    if has(&[
        "connected account was refused",
        "(401)",
        "(403)",
        "access denied",
        "no token for the account",
        "account of this issue is not connected",
    ]) {
        return "the forge refused the account Gitoodo delivers with (sign-in expired or no write \
                access); nothing in your branch can fix that. End your turn without asking: \
                Gitoodo reports it to the user, your commits stay in the worktree"
            .into();
    }
    if has(&["is not writable", "is not configured"]) {
        return "the repository is paused, read-only or no longer set up in Gitoodo, so nothing is \
                delivered; end your turn without asking, your commits stay in the worktree"
            .into();
    }
    if has(&[
        "non-fast-forward",
        "fetch first",
        "[rejected]",
        "stale info",
    ]) {
        return format!(
            "the forge's branch has commits yours does not have (pushed after your work started, \
             or the branch was updated onto the base); Gitoodo never overwrites them unasked. \
             Bring them in (`git fetch origin` and `git rebase origin/<your branch>`), run the \
             checks and deliver again; if fetching is refused, end your turn without asking. {}",
            gitoodo_core::worker_pr::replace_hint().replacen("if", "If", 1)
        );
    }
    if has(&["not found (404)"]) {
        return "the forge does not know the repository or the branch for the account Gitoodo \
                delivers with; check that you are on your issue branch (`git branch \
                --show-current`), then deliver again"
            .into();
    }
    if matches!(
        gitoodo_core::activity::cause_of(message),
        gitoodo_core::activity::Cause::Network | gitoodo_core::activity::Cause::ForgeServer
    ) || has(&[
        "server error",
        "rate limited",
        "rpc failed",
        "remote end hung up",
    ]) {
        return "the forge did not answer (network or server error); deliver again in a minute"
            .into();
    }
    if let Some(line) = message
        .strip_prefix("git: ")
        .or_else(|| message.strip_prefix("git failed: "))
    {
        let line: String = line
            .lines()
            .next()
            .unwrap_or_default()
            .chars()
            .take(200)
            .collect::<String>()
            .replace("<!--", "&lt;!--");
        return format!(
            "git refused the push (protected branch, a server hook or a local git problem); fix \
             what git says and deliver again. git said: {line}"
        );
    }
    "the delivery failed for a reason Gitoodo could not name (it is in the run's log); deliver \
     again once, and if it fails the same way end your turn without asking: Gitoodo takes a \
     pull request open from your branch as the delivery after the run"
        .into()
}

fn check_assignment(branch: &str, assigned: Option<&str>) -> Result<(), String> {
    if assigned.is_some_and(|assigned| assigned != branch) {
        Err("worker branch does not match its assignment".into())
    } else {
        Ok(())
    }
}

/// `gitoodo askpass <prompt>`: git's credential helper during `gitoodo worker push`. Answers from
/// the environment of that one git child, and only for the forge host that child was started
/// for; prints nothing for any other prompt.
pub fn askpass(prompt: &str) -> ExitCode {
    let (Ok(user), Ok(token)) = (
        std::env::var(ASKPASS_USER_ENV),
        std::env::var(ASKPASS_TOKEN_ENV),
    ) else {
        return ExitCode::FAILURE;
    };
    let host = std::env::var(gitoodo_core::token_git::ASKPASS_HOST_ENV).unwrap_or_default();
    match askpass_answer(prompt, &user, &token, &host) {
        Some(answer) => {
            crate::out(&answer);
            ExitCode::SUCCESS
        }
        None => ExitCode::FAILURE,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every `WorkerPrError::Invalid` site in `crates/core/src` (outside tests): the file, a fixed
    /// part of its text and a sample text. Each is Gitoodo's own words plus the worker's branch,
    /// a URL scheme or a local path, never a forge response or a token. A new site fails
    /// [`every_own_refusal_reaches_the_worker_verbatim`] until it is listed here, after checking
    /// its text carries nothing secret.
    const OWN_REFUSALS: [(&str, &str, &str); 12] = [
        (
            "worker_pr.rs",
            "is not a usable branch name (detached HEAD?)",
            "`HEAD` is not a usable branch name (detached HEAD?)",
        ),
        (
            "worker_pr.rs",
            "refusing to push or open a pull request from",
            "refusing to push or open a pull request from `dev`; use your issue branch",
        ),
        (
            "worker_pr.rs",
            "the account address is not a valid URL",
            "the account address is not a valid URL",
        ),
        (
            "worker_pr.rs",
            "the account address must be a plain http(s) origin",
            "the account address must be a plain http(s) origin",
        ),
        (
            "worker_pr.rs",
            "` is not a usable branch name\"",
            "`dev/` is not a usable branch name",
        ),
        (
            "worker_pr.rs",
            "the gitoodo binary path is empty or contains a line break",
            "the gitoodo binary path is empty or contains a line break; git cannot start it as \
             askpass helper",
        ),
        ("worker_pr.rs", "the title is empty", "the title is empty"),
        (
            "token_git.rs",
            "the remote address is not a valid URL",
            "the remote address is not a valid URL",
        ),
        (
            "token_git.rs",
            "refusing to send the account's token over",
            "refusing to send the account's token over `ssh`",
        ),
        (
            "update.rs",
            "checked out, not",
            "the worktree has `main` checked out, not `gitoodo/7-fix`",
        ),
        (
            "update.rs",
            "the local branch differs from the pull request's head",
            "the local branch differs from the pull request's head; it is not rewritten",
        ),
        (
            "update.rs",
            "the worktree has uncommitted changes",
            "the worktree has uncommitted changes",
        ),
    ];

    /// The non-test sources of `dir` and below as (file name, text).
    fn core_sources(dir: &std::path::Path, out: &mut Vec<(String, String)>) {
        for entry in std::fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                core_sources(&path, out);
            } else if path.extension().is_some_and(|e| e == "rs") {
                let text = std::fs::read_to_string(&path).unwrap();
                let code = text.split("#[cfg(test)]").next().unwrap_or_default();
                let name = path.file_name().unwrap().to_string_lossy().into_owned();
                out.push((name, code.to_owned()));
            }
        }
    }

    /// #2634 follow-up: Gitoodo's own refusals reach the worker word for word instead of "a
    /// reason Gitoodo could not name", which made workers end their turn without a pull request.
    #[test]
    fn every_own_refusal_reaches_the_worker_verbatim() {
        let mut sources = Vec::new();
        core_sources(
            &std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../core/src"),
            &mut sources,
        );
        let sites: Vec<&str> = sources
            .iter()
            .flat_map(|(name, code)| {
                std::iter::repeat_n(
                    name.as_str(),
                    code.matches("WorkerPrError::Invalid(").count(),
                )
            })
            .collect();
        let mut listed: Vec<&str> = OWN_REFUSALS.iter().map(|(file, _, _)| *file).collect();
        let mut found = sites.clone();
        listed.sort_unstable();
        found.sort_unstable();
        assert_eq!(
            found, listed,
            "a `WorkerPrError::Invalid` was added or removed: list its text in OWN_REFUSALS"
        );
        for (file, stem, sample) in OWN_REFUSALS {
            assert!(
                sources
                    .iter()
                    .any(|(name, code)| name == file && code.contains(stem)),
                "{file} has no `{stem}`"
            );
            let reason = crate::worker_broker::delivery_refused(&pr_failure(
                WorkerPrError::Invalid(sample.to_owned()),
            ));
            assert_eq!(reason, format!("not delivered: {sample}"));
        }
        // git's and the forge's own output still goes through `worker_reason`.
        let git = pr_failure(WorkerPrError::Git("remote: secret-body".into()));
        assert_eq!(git, "git: remote: secret-body");
    }

    /// Changes not committed: the worker reads the files and the fix, not the generic reason.
    #[test]
    fn uncommitted_changes_name_the_fix() {
        let error = WorkerPrError::Uncommitted {
            paths: vec!["M src/lib.rs".into(), "?? notes.txt".into()],
            more: 0,
        };
        let reason = crate::worker_broker::delivery_refused(&pr_failure(error));
        assert!(
            reason.starts_with("not delivered: the worktree has changes that are not committed")
        );
        for part in [
            "git add -A && git commit",
            "run `gitoodo worker pr` again",
            "src/lib.rs",
            "notes.txt",
        ] {
            assert!(reason.contains(part), "{part}: {reason}");
        }
        assert!(!reason.contains("could not name"), "{reason}");
    }

    /// #1605: a refused delivery always names a concrete reason the worker can act on, never
    /// the generic refusal and never the forge's own response text.
    #[test]
    fn every_delivery_failure_has_a_reason_without_forge_text() {
        let generic = "worker operation refused or failed";
        let cases = [
            (
                "rejected by the server (409): pull request already exists for these targets \
                 [id: 4137, secret-body]",
                "already",
            ),
            (
                "rejected by the server (422): Validation Failed secret-body",
                "invalid",
            ),
            ("authentication failed (401) secret-body", "account"),
            ("access denied (403) secret-body", "account"),
            ("repository o/r is not writable", "paused"),
            (
                "git: ! [rejected] gitoodo/7-fix (non-fast-forward)",
                "Gitoodo never overwrites",
            ),
            ("not found (404): secret-body", "branch"),
            ("worker operation timed out", "longer"),
            (
                "git: remote: hook declined secret",
                "git said: remote: hook declined secret",
            ),
            ("something nobody expected secret-body", "could not name"),
        ];
        for (message, expected) in cases {
            let reason = worker_reason(message);
            assert!(reason.contains(expected), "{message} -> {reason}");
            assert!(!reason.contains(generic), "{reason}");
            if !message.starts_with("git: ") {
                assert!(!reason.contains("secret"), "{message} -> {reason}");
            }
        }
        // Texts built by Gitoodo itself already say what to do and go through as they are.
        let own = "worker branch does not match its assignment";
        assert_eq!(worker_reason(own), own);
        // git's line is clipped and cannot open a marker.
        let long = format!("git: <!-- {}", "x".repeat(500));
        let reason = worker_reason(&long);
        assert!(!reason.contains("<!--") && reason.len() < 600, "{reason}");
    }

    #[test]
    fn worker_broker_branch_guard_preserves_manual_delivery() {
        assert!(check_assignment("gitoodo/1", Some("gitoodo/1")).is_ok());
        assert!(check_assignment("gitoodo/2", Some("gitoodo/1")).is_err());
        assert!(check_assignment("HEAD", Some("gitoodo/1")).is_err());
        assert!(check_assignment("manual", None).is_ok());
    }

    #[test]
    fn test_run_parses_its_commit_and_stop() {
        assert_eq!(
            parse(&["test-run"]),
            Ok(WorkerCommand::TestRun {
                commit: String::new(),
                stop: false
            })
        );
        assert_eq!(
            parse(&["test-run", "--commit", "abc1234"]),
            Ok(WorkerCommand::TestRun {
                commit: "abc1234".into(),
                stop: false
            })
        );
        assert_eq!(
            parse(&["test-run", "--stop"]),
            Ok(WorkerCommand::TestRun {
                commit: String::new(),
                stop: true
            })
        );
        assert!(parse(&["test-run", "--token", "x"]).is_err());
    }

    #[test]
    fn needs_data_and_input_parse() {
        assert_eq!(
            parse(&[
                "needs",
                "--data",
                ".work/data/",
                "--reason",
                "the transcripts"
            ]),
            Ok(WorkerCommand::Needs {
                tools: String::new(),
                data: ".work/data/".into(),
                desktop: String::new(),
                resource: None,
                reason: "the transcripts".into()
            })
        );
        assert!(parse(&["needs", "--tool", "x", "--data", "y/z", "--reason", "r"]).is_err());
        assert_eq!(
            parse(&[
                "needs",
                "--desktop",
                "hpbox",
                "--reason",
                "the Windows check"
            ]),
            Ok(WorkerCommand::Needs {
                tools: String::new(),
                data: String::new(),
                desktop: "hpbox".into(),
                resource: None,
                reason: "the Windows check".into()
            })
        );
        assert!(
            parse(&[
                "needs",
                "--desktop",
                "hpbox",
                "--tool",
                "x",
                "--reason",
                "r"
            ])
            .is_err()
        );
        assert!(
            parse(&[
                "needs",
                "--desktop",
                "hpbox",
                "--data",
                "y/z",
                "--reason",
                "r"
            ])
            .is_err()
        );
        assert!(parse(&["needs", "--desktop", "hpbox"]).is_err());
        // A shared resource someone else holds: the worker's own words and its estimate.
        assert_eq!(
            parse(&[
                "needs",
                "--resource",
                "test machine slot ubu",
                "--minutes",
                "90",
                "--reason",
                "held by another run until 06:15"
            ]),
            Ok(WorkerCommand::Needs {
                tools: String::new(),
                data: String::new(),
                desktop: String::new(),
                resource: Some(gitoodo_core::resource_wait::ResourceNeed {
                    name: "test machine slot ubu".into(),
                    minutes: Some(90),
                }),
                reason: "held by another run until 06:15".into()
            })
        );
        assert!(matches!(
            parse(&["needs", "--resource", "lab", "--reason", "busy"]),
            Ok(WorkerCommand::Needs {
                resource: Some(gitoodo_core::resource_wait::ResourceNeed { minutes: None, .. }),
                ..
            })
        ));
        for wrong in [
            &["needs", "--resource", "lab", "--tool", "x", "--reason", "r"][..],
            &[
                "needs",
                "--resource",
                "lab",
                "--minutes",
                "2",
                "--reason",
                "r",
            ],
            &["needs", "--resource", " ", "--reason", "r"],
            &["needs", "--tool", "x", "--minutes", "30", "--reason", "r"],
            &["needs", "--resource", "lab"],
        ] {
            assert!(parse(wrong).is_err(), "{wrong:?}");
        }
        assert_eq!(
            parse(&["input", ".work/data/meta.tsv"]),
            Ok(WorkerCommand::Input {
                path: ".work/data/meta.tsv".into()
            })
        );
        assert!(parse(&["input"]).is_err());
    }

    #[test]
    fn pr_takes_a_replies_file() {
        // `--replies` (#1567) names the answers file; reading it comes later.
        assert_eq!(
            parse(&["pr", "--replies", "answers.json"]),
            Ok(WorkerCommand::Pr {
                title: None,
                body: None,
                replace: false,
                replies: Some("answers.json".into()),
            })
        );
        assert!(parse(&["pr", "--replies"]).is_err());
        assert!(parse(&["push", "--replies", "a.json"]).is_err());
    }

    #[test]
    fn worker_read_subcommand_parses() {
        assert_eq!(
            parse(&["read", "#245", "repo#246"]),
            Ok(WorkerCommand::Read(vec!["#245".into(), "repo#246".into()]))
        );
        assert!(parse(&["read"]).is_err());
    }

    /// #2683: `--repo` names another repository; the broker checks it.
    #[test]
    fn a_follow_up_takes_a_target_repository() {
        assert_eq!(
            parse(&[
                "follow-up",
                "--repo",
                "o/tools",
                "--title",
                "T",
                "--body-file",
                "-",
            ]),
            Ok(WorkerCommand::FollowUp {
                title: "T".into(),
                body_file: "-".into(),
                label: None,
                size: None,
                repo: Some("o/tools".into()),
            })
        );
        assert!(parse(&["follow-up", "--title", "T", "--body-file", "-", "--repo"]).is_err());
    }

    #[test]
    fn subcommands_parse() {
        assert_eq!(parse(&["context"]), Ok(WorkerCommand::Context));
        for args in [
            vec!["context", "a/o/r#1"],
            vec!["context", "--issue", "a/o/r#1"],
            vec!["context", "--title", "T"],
        ] {
            assert!(parse(&args).is_err());
        }
        assert_eq!(parse(&["push"]), Ok(WorkerCommand::Push));
        assert_eq!(
            parse(&["pr", "--title", "T", "--body", "B"]),
            Ok(WorkerCommand::Pr {
                title: Some("T".into()),
                body: Some("B".into()),
                replace: false,
                replies: None,
            })
        );
        assert_eq!(
            parse(&["pr"]),
            Ok(WorkerCommand::Pr {
                title: None,
                body: None,
                replace: false,
                replies: None,
            })
        );
        // `--replace` takes no value and stands anywhere (#1644).
        assert_eq!(
            parse(&["pr", "--replace", "--title", "T"]),
            Ok(WorkerCommand::Pr {
                title: Some("T".into()),
                body: None,
                replace: true,
                replies: None,
            })
        );
        assert!(parse(&["pr", "--replace", "--replace"]).is_err());
        assert!(parse(&["push", "--replace"]).is_err());
        assert!(parse(&["pr", "--title"]).is_err());
        assert!(parse(&["pr", "--force"]).is_err());
        assert!(parse(&["pr", "--title", "a", "--title", "b"]).is_err());
        assert!(parse(&[]).is_err());
        assert!(parse(&["merge"]).is_err());
        assert_eq!(
            parse(&[
                "follow-up",
                "--title",
                "T",
                "--body-file",
                "-",
                "--label",
                "bug",
                "--size",
                "s"
            ]),
            Ok(WorkerCommand::FollowUp {
                title: "T".into(),
                body_file: "-".into(),
                label: Some("bug".into()),
                size: Some("s".into()),
                repo: None,
            })
        );
        assert!(parse(&["follow-up", "--title", "T"]).is_err());
        assert_eq!(
            parse(&["split", "--plan", "plan.json"]),
            Ok(WorkerCommand::Split {
                plan_file: "plan.json".into()
            })
        );
        assert!(parse(&["split"]).is_err());
        assert_eq!(
            parse(&[
                "blocked",
                "--on",
                "#361, #362",
                "--reason",
                "needs the keys"
            ]),
            Ok(WorkerCommand::Blocked {
                on: "#361, #362".into(),
                reason: "needs the keys".into()
            })
        );
        assert!(parse(&["blocked", "--on", "#361"]).is_err());
        assert!(parse(&["blocked", "--reason", "x"]).is_err());
        assert_eq!(
            parse(&["needs", "--tool", "labctl", "--reason", "the Windows check"]),
            Ok(WorkerCommand::Needs {
                tools: "labctl".into(),
                data: String::new(),
                desktop: String::new(),
                resource: None,
                reason: "the Windows check".into()
            })
        );
        assert!(parse(&["needs", "--reason", "x"]).is_err());
        assert_eq!(
            parse(&["resolved", "--reason", "rebased and fixed the test"]),
            Ok(WorkerCommand::Resolved {
                reason: "rebased and fixed the test".into(),
                requeue: false,
                obsolete: None
            })
        );
        assert_eq!(
            parse(&["resolved", "--requeue", "--reason", "the base calmed down"]),
            Ok(WorkerCommand::Resolved {
                reason: "the base calmed down".into(),
                requeue: true,
                obsolete: None
            })
        );
        assert_eq!(
            parse(&[
                "resolved",
                "--obsolete",
                "9ad2cf08",
                "--reason",
                "dev does it"
            ]),
            Ok(WorkerCommand::Resolved {
                reason: "dev does it".into(),
                requeue: false,
                obsolete: Some("9ad2cf08".into())
            })
        );
        assert!(parse(&["resolved", "--obsolete", "not-a-sha", "--reason", "x"]).is_err());
        assert!(
            parse(&[
                "resolved",
                "--requeue",
                "--obsolete",
                "9ad2cf08",
                "--reason",
                "x"
            ])
            .is_err()
        );
    }

    #[test]
    fn malformed_subcommands_are_refused() {
        assert!(parse(&["resolved"]).is_err());
        assert!(parse(&["resolved", "--requeue"]).is_err());
        assert!(parse(&["split", "--plan", "a", "--plan", "b"]).is_err());
        assert!(parse(&["follow-up", "--body-file", "b"]).is_err());
        assert!(
            parse(&[
                "follow-up",
                "--title",
                "T",
                "--body-file",
                "b",
                "--force",
                "x"
            ])
            .is_err()
        );
    }

    #[test]
    fn follow_up_body_is_read_from_a_file_and_bounded() {
        use gitoodo_core::orchestration::follow_up::MAX_BODY_BYTES;
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("body.md");
        std::fs::write(&file, "The cache never expires.").unwrap();
        let path = file.to_string_lossy();
        assert_eq!(read_body(&path).unwrap(), "The cache never expires.");
        std::fs::write(&file, "x".repeat(MAX_BODY_BYTES + 1)).unwrap();
        assert!(read_body(&path).is_err());
        assert!(read_body(&dir.path().join("missing").to_string_lossy()).is_err());
    }

    #[tokio::test]
    async fn context_cannot_enter_the_delivery_path() {
        let result = deliver(
            WorkerCommand::Context,
            "a/o/r#1",
            std::path::Path::new("/unavailable-worktree"),
            None,
        )
        .await;
        assert_eq!(
            result,
            Err("context is read-only and cannot be delivered".into())
        );
    }

    fn git(dir: &std::path::Path, args: &[&str]) -> String {
        let out = std::process::Command::new("git")
            .arg("-C")
            .arg(dir)
            .args(args)
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .output()
            .unwrap();
        assert!(out.status.success(), "{args:?}: {out:?}");
        String::from_utf8_lossy(&out.stdout).trim().to_owned()
    }

    #[tokio::test]
    async fn issue_target_preserves_repository_branch_protection() {
        use gitoodo_core::forge::gitea::GiteaAdapter;
        use gitoodo_core::orchestration::Target;
        use serde_json::json;
        use wiremock::matchers::{method, path};
        use wiremock::{Mock, MockServer, ResponseTemplate};

        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/api/v1/repos/o/r"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "default_branch": "trunk"
            })))
            .mount(&server)
            .await;
        for branch in ["develop", "stable", "hotfix"] {
            Mock::given(method("GET"))
                .and(path(format!("/api/v1/repos/o/r/branches/{branch}")))
                .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                    "commit": { "id": "abc" }
                })))
                .mount(&server)
                .await;
        }
        for (number, labels) in [(1, json!([{ "name": "target:hotfix" }])), (2, json!([]))] {
            Mock::given(method("GET"))
                .and(path(format!("/api/v1/repos/o/r/issues/{number}")))
                .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                    "number": number, "title": "Issue", "labels": labels,
                    "html_url": "", "state": "open", "updated_at": "2026-01-01T00:00:00Z"
                })))
                .mount(&server)
                .await;
        }
        let target = Target {
            adapter: std::sync::Arc::new(GiteaAdapter::new(&server.uri(), "test").unwrap()),
            repo: gitoodo_core::model::Repo {
                full_name: "o/r".into(),
                owner: "o".into(),
                forge_id: 1,
                html_url: String::new(),
                size_kb: None,
            },
            config: serde_json::from_value(json!({
                "account_id": "a", "full_name": "o/r",
                "integration_branch": "develop", "release_branch": "stable"
            }))
            .unwrap(),
            writers: Vec::new(),
            asked: None,
        };
        let hotfix = WorkItem::Issue(1);
        for branch in ["develop", "stable", "trunk", "hotfix"] {
            let failure = delivery_base(&target, hotfix, branch).await.unwrap_err();
            assert!(failure.message.contains(&format!("from `{branch}`")));
        }
        let (base, own, protected) = delivery_base(&target, hotfix, "gitoodo/1-fix")
            .await
            .unwrap();
        assert_eq!(base, "hotfix");
        assert!(own);
        assert_eq!(protected, ["develop", "stable", "trunk", "hotfix"]);

        let (base, own, protected) =
            delivery_base(&target, WorkItem::Issue(2), "gitoodo/2-feature")
                .await
                .unwrap();
        assert_eq!(base, "develop");
        assert!(!own);
        assert_eq!(protected, ["develop", "stable", "trunk"]);
    }

    /// #2762: a branch cut from `dev` is not delivered into the issue's target `main`.
    #[tokio::test]
    async fn a_hotfix_branch_must_not_carry_the_usual_target() {
        let dir = tempfile::tempdir().unwrap();
        let repo = dir.path();
        git(repo, &["init", "--quiet", "-b", "main"]);
        let commit = |message: &str| {
            let id = ["-c", "user.email=t@example.invalid", "-c", "user.name=t"];
            let args = [
                &id[..],
                &["commit", "--quiet", "--allow-empty", "-m", message],
            ]
            .concat();
            git(repo, &args);
            git(repo, &["rev-parse", "HEAD"])
        };
        let main = commit("released");
        let hotfix = commit("fix");
        git(repo, &["checkout", "--quiet", "-b", "dev", &main]);
        let dev = commit("unreleased");
        let from_dev = commit("fix on dev");
        git(repo, &["update-ref", "refs/remotes/origin/main", &main]);
        git(repo, &["update-ref", "refs/remotes/origin/dev", &dev]);
        assert_eq!(
            refuse_foreign_base(repo, &hotfix, "main", "dev").await,
            Ok(())
        );
        let why = refuse_foreign_base(repo, &from_dev, "main", "dev")
            .await
            .unwrap_err();
        assert!(why.starts_with("nothing was pushed"), "{why}");
    }

    /// #1491: a delivered bundle's scratch repository borrows the objects and `origin/<base>` of
    /// this computer's copy, so the base fetch brings only the difference instead of the whole
    /// history.
    #[tokio::test]
    async fn a_delivery_reuses_the_local_copy() {
        let root = tempfile::tempdir().unwrap();
        let forge = root.path().join("forge");
        std::fs::create_dir_all(&forge).unwrap();
        git(&forge, &["init", "--quiet", "-b", "dev"]);
        git(&forge, &["config", "user.email", "t@example.invalid"]);
        git(&forge, &["config", "user.name", "t"]);
        std::fs::write(forge.join("a.txt"), "a").unwrap();
        git(&forge, &["add", "a.txt"]);
        git(&forge, &["commit", "--quiet", "-m", "a"]);
        let head = git(&forge, &["rev-parse", "HEAD"]);
        let copy = root.path().join("copy");
        git(
            root.path(),
            &["clone", "--quiet", &forge.to_string_lossy(), "copy"],
        );
        let scratch = root.path().join("scratch");
        std::fs::create_dir_all(&scratch).unwrap();
        git(&scratch, &["init", "--bare", "--quiet"]);

        assert!(reuse_local_copy(&scratch, &copy, "dev").await);
        assert_eq!(
            git(&scratch, &["rev-parse", "refs/remotes/origin/dev"]),
            head
        );
        git(&scratch, &["cat-file", "-e", &format!("{head}^{{tree}}")]);

        // No copy here, or none with that base: the fetch brings everything, as before.
        let other = root.path().join("other");
        std::fs::create_dir_all(&other).unwrap();
        git(&other, &["init", "--bare", "--quiet"]);
        assert!(!reuse_local_copy(&other, &root.path().join("missing"), "dev").await);
        assert!(!reuse_local_copy(&other, &copy, "main").await);
        assert!(!other.join("objects/info/alternates").exists());
    }

    #[test]
    fn delivery_progress_names_the_phase_and_times_each() {
        let progress = DeliveryProgress::default();
        assert_eq!(progress.phase(), None);
        progress.enter("prepare");
        progress.enter("base_fetch");
        progress.reused_copy(true);
        assert_eq!(progress.phase(), Some("base_fetch"));
        let (text, reused) = progress.summary();
        assert!(
            text.starts_with("prepare=") && text.contains(" base_fetch="),
            "{text}"
        );
        assert!(reused);
    }

    #[test]
    fn parses_worker_memory_commands() {
        use gitoodo_core::memory::{
            Kind,
            learn::{LearnScope, WorkerMemory},
        };
        assert_eq!(
            parse(&[
                "remember",
                "--scope",
                "repo",
                "--kind",
                "fact",
                "--text",
                "a rule",
                "--from-answer"
            ]),
            Ok(WorkerCommand::Memory(WorkerMemory::Remember {
                scope: LearnScope::Repo,
                kind: Kind::Fact,
                text: "a rule".into(),
                from_answer: true,
                everywhere: false
            }))
        );
        assert!(matches!(
            parse(&[
                "remember",
                "--everywhere",
                "--scope",
                "global",
                "--kind",
                "procedure",
                "--text",
                "a rule"
            ]),
            Ok(WorkerCommand::Memory(WorkerMemory::Remember {
                everywhere: true,
                from_answer: false,
                ..
            }))
        ));
        assert_eq!(
            parse(&["dispute", "42", "--reason", "moved"]),
            Ok(WorkerCommand::Memory(WorkerMemory::Dispute {
                id: 42,
                reason: "moved".into()
            }))
        );
        assert!(parse(&["remember", "--kind", "fact", "--text", "a rule"]).is_err());
        assert!(parse(&["dispute", "0", "--reason", "moved"]).is_err());
    }

    /// #1816: `gitoodo worker close --summary <text>` for an umbrella issue.
    #[test]
    fn parses_close() {
        assert_eq!(
            parse(&["close", "--summary", "#3 and #4 delivered it"]),
            Ok(WorkerCommand::Close {
                summary: "#3 and #4 delivered it".into(),
                file: false,
                already_delivered: false,
            })
        );
        // A report of a task without code, written to a file.
        assert_eq!(
            parse(&["close", "--summary-file", "/tmp/report.md"]),
            Ok(WorkerCommand::Close {
                summary: "/tmp/report.md".into(),
                file: true,
                already_delivered: false,
            })
        );
        assert!(parse(&["close"]).is_err());
        assert!(parse(&["close", "--reason", "x"]).is_err());
        assert!(parse(&["close", "--summary", "x", "--summary-file", "-"]).is_err());
    }

    /// #2377: a worker push/PR delivery on a handed-over person's PR succeeds while `gitoodo:care`
    /// is present on the forge and is refused once the care label is removed.
    #[tokio::test]
    async fn assigned_pull_url_refuses_withdrawn_care_order() {
        use gitoodo_core::forge::RetryPolicy;
        use gitoodo_core::forge::gitea::GiteaAdapter;
        use gitoodo_core::model::Repo;
        use gitoodo_core::orchestration::Target;
        use gitoodo_core::orchestration::config::Profile;
        use serde_json::json;
        use std::sync::Arc;
        use std::time::Duration;
        use wiremock::matchers::{method, path};
        use wiremock::{Mock, MockServer, ResponseTemplate};

        const NO_RETRY: RetryPolicy = RetryPolicy {
            max_retries: 0,
            base_delay: Duration::from_millis(1),
            max_delay: Duration::from_millis(1),
        };

        let make_target = |uri: &str| Target {
            adapter: Arc::new(GiteaAdapter::new(uri, "tok").unwrap().with_retry(NO_RETRY)),
            repo: Repo {
                full_name: "o/r".into(),
                owner: "o".into(),
                forge_id: 1,
                html_url: format!("{uri}/o/r"),
                size_kb: None,
            },
            config: serde_json::from_value(json!({
                "account_id": "a",
                "full_name": "o/r",
            }))
            .unwrap(),
            writers: Vec::new(),
            asked: None,
        };

        // Active care label -> allowed.
        let active_server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/api/v1/repos/o/r/pulls"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!([{
                "number": 42,
                "title": "Person PR",
                "state": "open",
                "labels": [{"name": "gitoodo:care"}],
                "head": {"ref": "alice/fix-42", "sha": "h1", "repo_id": 1},
                "base": {"ref": "dev", "sha": "b1", "repo_id": 1},
                "html_url": "https://example/o/r/pulls/42"
            }])))
            .mount(&active_server)
            .await;
        Mock::given(method("GET"))
            .and(path("/api/v1/repos/o/r/commits/h1/status"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({"state": "success"})))
            .mount(&active_server)
            .await;
        let url = assigned_pull_url(
            &make_target(&active_server.uri()),
            &Profile::default(),
            42,
            "alice/fix-42",
        )
        .await
        .expect("active care order must be deliverable");
        assert_eq!(url, "https://example/o/r/pulls/42");

        // Withdrawn (no care label) -> refused before push.
        let withdrawn_server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/api/v1/repos/o/r/pulls"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!([{
                "number": 42,
                "title": "Person PR",
                "state": "open",
                "labels": [],
                "head": {"ref": "alice/fix-42", "sha": "h1", "repo_id": 1},
                "base": {"ref": "dev", "sha": "b1", "repo_id": 1},
                "html_url": "https://example/o/r/pulls/42"
            }])))
            .mount(&withdrawn_server)
            .await;
        Mock::given(method("GET"))
            .and(path("/api/v1/repos/o/r/commits/h1/status"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({"state": "success"})))
            .mount(&withdrawn_server)
            .await;
        let err = assigned_pull_url(
            &make_target(&withdrawn_server.uri()),
            &Profile::default(),
            42,
            "alice/fix-42",
        )
        .await
        .expect_err("withdrawn care order must refuse push");
        assert!(
            err.message.contains("was withdrawn; push refused"),
            "unexpected error: {}",
            err.message
        );
    }

    #[test]
    fn detached_pull_delivery_uses_head_not_local_branch_ref() {
        assert_eq!(
            delivery_local_ref(Some("alice/fix-42"), true),
            "HEAD",
            "detached care-order worktree must push HEAD, never the person's local refs/heads/<branch>"
        );
        assert_eq!(
            delivery_local_ref(Some("gitoodo/42-fix"), false),
            "refs/heads/gitoodo/42-fix"
        );
        assert_eq!(delivery_local_ref(None, false), "HEAD");
    }
}
