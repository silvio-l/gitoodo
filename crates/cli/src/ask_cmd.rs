//! `gitoodo ask` (a worker asks a human) and `gitoodo hook` (Claude hook ping to the dispatcher).
//!
//! `ask` reads an [`AskSpec`] as JSON from stdin, renders it in question format v2, posts it as a
//! comment on the worker's issue, asks the classifier to flag the issue `needs-human` (the single
//! label writer) and parks the worker at the dispatcher, which stops it without a restart.

use gitoodo_core::dispatcher_rpc::{HookEvent, Reply as DispatchReply, Request as DispatchRequest};
use gitoodo_core::model::IssueKind;
use gitoodo_core::orchestration::config::{Config, RepoConfig, route_for};
use gitoodo_core::question_render::{
    ADDRESSEE_UNSET, ASK_EXAMPLE, ASK_FIELDS, AskSpec, ask_help_suffix, check_self_explaining,
    readdress, render,
};
use gitoodo_core::service_rpc::{self, Flag, Reply, Request, Retry};
use gitoodo_core::store::settings::load_settings;
use std::io::Read as _;
use std::process::ExitCode;
use std::time::Duration;

/// Environment variable with the issue key of the worker, set by the dispatcher.
pub use gitoodo_core::work_key::ISSUE_ENV;

#[derive(Debug, PartialEq, Eq)]
pub struct AskArgs {
    /// Issue key `account/owner/name#n`; defaults to `GITOODO_ISSUE`.
    pub issue: Option<String>,
    /// `--check`: test the spec and print the block; nothing is posted (#1511).
    pub check: bool,
}

/// Parses `[--issue <key>] [--check]`.
///
/// # Errors
/// Unknown option or missing value.
pub fn parse_ask(flags: &[&str]) -> Result<AskArgs, String> {
    let mut issue = None;
    let mut check = false;
    let mut index = 0;
    while index < flags.len() {
        match flags[index] {
            "--check" => {
                check = true;
                index += 1;
            }
            "--issue" => {
                let value = flags
                    .get(index + 1)
                    .filter(|v| !v.starts_with("--"))
                    .ok_or("missing value for --issue")?;
                issue = Some((*value).to_owned());
                index += 2;
            }
            other => return Err(format!("unknown option {other}")),
        }
    }
    Ok(AskArgs { issue, check })
}

/// Parses the spec JSON, checks that the question explains itself (#949) and renders the block.
///
/// # Errors
/// Invalid JSON, a question the human could not decide from the card alone, or a spec that breaks
/// the format.
pub fn render_json(json: &str) -> Result<String, String> {
    render_spec(json, now_secs())
}

/// [`render_json`] at `now` (unix seconds), which names a spec without `id`. Every refusal ends
/// with the fields and a minimal valid spec ([`ask_help_suffix`]), so the worker fixes its
/// question in one step instead of guessing the shape.
fn render_spec(json: &str, now: u64) -> Result<String, String> {
    let refused = |reason: String| format!("{reason}{}", ask_help_suffix());
    let mut spec: AskSpec = serde_json::from_str(json).map_err(|e| {
        let error = e.to_string();
        refused(format!("invalid spec: {error}{}", field_hint(&error)))
    })?;
    if spec.id.trim().is_empty() {
        spec.id = format!("ask-{now}");
    }
    check_self_explaining(&spec).map_err(refused)?;
    render(&spec).map_err(refused)
}

/// A pointer for the slips workers make most: one `question` instead of the `questions` list,
/// or a question's fields at the top level.
fn field_hint(error: &str) -> &'static str {
    if error.contains("unknown field `question`") || error.contains("unknown field `text`") {
        " (the questions go in `questions`, a list of objects, each with its `text`)"
    } else if ["`options`", "`kind`", "`recommendation`"]
        .iter()
        .any(|field| error.contains(&format!("unknown field {field}")))
    {
        " (`options`, `kind` and `recommendation` belong to each object in `questions`)"
    } else {
        ""
    }
}

fn now_secs() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

/// `gitoodo ask --help` after the usage line: what the spec holds and a complete example.
#[must_use]
pub fn help() -> String {
    format!(
        "\nThe spec is one JSON object on stdin. {ASK_FIELDS}\n\
         `gitoodo ask` refuses a question the human could not decide from it alone and says what \
         to fix. Every accepted spec is posted to the issue for real: test a spec with \
         `gitoodo ask --check`, never with a real call. The repository decides who is asked.\n\nExample:\n  gitoodo ask <<'JSON'\n  {ASK_EXAMPLE}\n  JSON\n\n\
         Format: docs/question-format.md (https://gitoodo.com/spec/questions/v2/)"
    )
}

/// `block` addressed to the person who decides (#704, #1511): the first routing rule whose label
/// the issue carries, else the repo's `human`, else the account's asked login (`asked`, the
/// account setting "questions go to"). The worker's own `to` stays only when it names one of
/// these people: a guessed login (`human`, the issue's author, an agent account) would hide the
/// question from everyone. Without any of them a block that names nobody goes to the issue's
/// `author`.
///
/// # Errors
/// The block cannot be addressed again (not a single valid block), or nobody is known to ask.
pub fn routed(
    block: &str,
    repo: Option<&RepoConfig>,
    labels: &[String],
    (asked, author): (Option<&str>, &str),
) -> Result<String, String> {
    let deciders = gitoodo_core::addressee::Deciders::of(repo, labels, asked);
    let mention = gitoodo_core::question::parse_questions(block)
        .first()
        .and_then(|b| b.mention.clone())
        .filter(|m| m != ADDRESSEE_UNSET);
    if let Some(to) = route_for(repo, labels) {
        return readdress(block, &to);
    }
    match (mention, deciders.decider()) {
        (Some(mention), _) if deciders.keeps(&mention) => Ok(block.to_owned()),
        (_, Some(decider)) => readdress(block, decider),
        (Some(mention), None) if !gitoodo_core::addressee::is_placeholder(&mention) => {
            Ok(block.to_owned())
        }
        _ => match author.trim() {
            "" => Err(
                "nobody to ask: the repository names no human and the issue's author \
                       is unknown; add \"to\": \"<login>\" to the spec"
                    .into(),
            ),
            author => readdress(block, author),
        },
    }
}

/// Posts `block` as a comment on the issue `key` and flags it `needs-human`. Runs on the main
/// host only: it is the one place with the forge token (keychain). The block goes to the person
/// the repo's routing rules name (#704).
///
/// # Errors
/// Invalid key, unknown repository or a failed post.
pub async fn post_block(key: &str, block: &str) -> Result<(), String> {
    post_built(key, Built::Block(block)).await
}

/// What [`post_built`] posts: a finished block, or the dialog question it writes in the issue's
/// language.
enum Built<'a> {
    Block(&'a str),
    Dialog(&'a gitoodo_core::dialog_question::DialogFacts),
}

/// Posts the question about the dialog an issue worker waited at (`facts`) on its issue `key`
/// the way [`post_block`] does, its text in the language Gitoodo writes in there. The dispatcher
/// parks the worker once it is posted (`dispatcher_signals`).
///
/// # Errors
/// Invalid key, unknown repository, a repeated question or a failed post.
pub async fn post_dialog_question(
    key: &str,
    facts: &gitoodo_core::dialog_question::DialogFacts,
) -> Result<(), String> {
    post_built(key, Built::Dialog(facts)).await
}

/// [`post_block`] for `built`.
async fn post_built(key: &str, built: Built<'_>) -> Result<(), String> {
    let work = gitoodo_core::work_key::WorkKey::parse(key).ok_or("invalid work key")?;
    let (account, repo, item) = (work.account, work.repo, work.item);
    let (number, kind) = (item.number(), item.kind());
    let config_dir = gitoodo_core::paths::config_dir().map_err(|e| e.to_string())?;
    let mut config = Config::load(&config_dir)?;
    config
        .repos
        .retain(|r| r.account_id == account && r.full_name == repo);
    let settings = load_settings(&config_dir)
        .map_err(|e| e.to_string())?
        .settings;
    let targets = crate::work::targets(&config, &settings).await?;
    let target = targets
        .first()
        .ok_or_else(|| format!("repository {repo} is not configured"))?;
    let block = match built {
        Built::Block(block) => block.to_owned(),
        Built::Dialog(facts) => {
            let text = target
                .adapter
                .get_issue(&target.repo, number, kind)
                .await
                .map(|issue| format!("{}\n\n{}", issue.title, issue.body))
                .unwrap_or_default();
            let locale = config.forge_locale(&account, &repo, &text);
            gitoodo_core::dialog_question::question(facts, locale)?
        }
    };
    let block = post_to(target, &config, key, &block).await?;
    if kind == IssueKind::Issue {
        let flagged = match service_rpc::socket() {
            Ok(socket) => flag_needs_human(&socket, &account, &repo, number, Retry::FLAG).await,
            Err(err) => Err(FlagFailure {
                attempts: 0,
                error: err.to_string(),
            }),
        };
        if let Err(failure) = flagged {
            // The question is on the issue: failing the ask would let the worker ask again and post
            // it twice. The worker is parked as usual; the log and stderr say what is missing.
            // Anything but `Flagged` means the classifier never confirmed the queued label, even
            // when a timed-out request may have reached its outbox: report it either way (#848).
            log_flag_failed(key, &block, &failure);
            crate::err(&failure.message(key));
        }
    }
    Ok(())
}

/// Posts `block` on item `key` of `target` as `gitoodo ask` does, without the `needs-human`
/// flag: addressed by the repo's routing rules (#704), its answer hint in the language Gitoodo
/// writes in there (#1403), and refused when a block with its id is already there. Returns the
/// posted block. The dispatcher asks on pull requests with it (#2604).
///
/// # Errors
/// Invalid key, no addressee, a repeated id or a failed post.
pub async fn post_to(
    target: &gitoodo_core::orchestration::Target,
    config: &Config,
    key: &str,
    block: &str,
) -> Result<String, String> {
    let work = gitoodo_core::work_key::WorkKey::parse(key).ok_or("invalid work key")?;
    let (account, repo, item) = (work.account, work.repo, work.item);
    let (number, kind) = (item.number(), item.kind());
    let (labels, author, text) = target
        .adapter
        .get_issue(&target.repo, number, kind)
        .await
        .map(|issue| {
            let text = format!("{}\n\n{}", issue.title, issue.body);
            (issue.labels, issue.author, text)
        })
        .unwrap_or_default();
    // The target's rule: with a separate worker account its `human` is the asked login.
    let block = routed(
        block,
        Some(&target.config),
        &labels,
        (target.asked.as_deref(), &author),
    )?;
    // The hint how to answer is in the language Gitoodo writes in on this issue (#1403).
    let block = gitoodo_core::question_render::in_language(
        &block,
        config.forge_locale(&account, &repo, &text),
    )?;
    // The same question twice (a retry, a second probe, marketcrow#6) is refused, not posted.
    let comments = target
        .adapter
        .list_comments(&target.repo, number, kind)
        .await
        .map_err(|e| e.to_string())?;
    if let Some(id) = repeated_id(&block, comments.iter().map(|c| c.body.as_str())) {
        return Err(format!(
            "a question with id \"{id}\" is already on this issue: it is not posted again. \
             Wait for its answer, or ask something new with a new id"
        ));
    }
    let posted = target
        .adapter
        .post_comment(&target.repo, number, kind, &block)
        .await
        .map_err(|e| e.to_string());
    log_posted(key, &block, posted.as_ref().err());
    posted?;
    Ok(block)
}

/// The id of `block` when one of `bodies` (the issue's comments) already holds a block with it.
fn repeated_id<'a>(block: &str, mut bodies: impl Iterator<Item = &'a str>) -> Option<String> {
    let id = gitoodo_core::question::parse_questions(block)
        .into_iter()
        .next()?
        .id;
    bodies
        .any(|body| {
            gitoodo_core::question::parse_questions(body)
                .iter()
                .any(|b| b.id == id)
        })
        .then_some(id)
}

/// Why `needs-human` could not be set after the retries.
#[derive(Debug, PartialEq, Eq)]
pub struct FlagFailure {
    pub attempts: u32,
    /// Token-free: the classifier's refusal or the transport error.
    pub error: String,
}

impl FlagFailure {
    /// The text for the person reading stderr or the log.
    #[must_use]
    pub fn message(&self, key: &str) -> String {
        format!(
            "the question on {key} is posted, but the classifier did not set needs-human \
             ({} attempt{}: {}); add the label by hand so the question reaches a human",
            self.attempts,
            if self.attempts == 1 { "" } else { "s" },
            self.error
        )
    }
}

/// Asks the classifier at `socket` to flag issue `number` `needs-human`, retrying transient
/// failures (connection closed, timeout, classifier restarting, forge 5xx) as `retry` allows
/// (#848). The request is idempotent: the classifier adds the label only when it is missing.
///
/// # Errors
/// The classifier refused, or every attempt failed.
pub async fn flag_needs_human(
    socket: &std::path::Path,
    account: &str,
    repo: &str,
    number: u64,
    retry: Retry,
) -> Result<(), FlagFailure> {
    let flag = Request::Flag {
        account_id: account.to_owned(),
        repo: repo.to_owned(),
        issue: number,
        flag: Flag::NeedsHuman,
    };
    let (result, attempts) = service_rpc::request_retrying(socket, &flag, retry).await;
    let error = match result {
        Ok(Reply::Flagged) => return Ok(()),
        Ok(Reply::Rejected { code, message }) => format!("refused, {code}: {message}"),
        Ok(Reply::Error { message }) => message,
        Ok(other) => format!("unexpected reply {other:?}"),
        Err(err) => err.to_string(),
    };
    Err(FlagFailure { attempts, error })
}

/// `question.flag_failed` (#848): the block's id, never its text.
fn log_flag_failed(issue: &str, block: &str, failure: &FlagFailure) {
    use gitoodo_core::logging::question;
    let parsed = gitoodo_core::question::parse_questions(block);
    let id = parsed.first().map_or("", |b| b.id.as_str());
    tracing::warn!(
        event = question::FLAG_FAILED,
        component = "question",
        issue = %issue,
        question_id = %id,
        attempts = failure.attempts,
        error = %failure.error,
        "question posted, needs-human not set"
    );
}

/// `question.posted` / `question.post_failed` of a worker question (#749): the block's id and
/// kind, never its text. Written by the process that posts (the dispatcher or a satellite's
/// main host); a manual `gitoodo ask` outside a service has no log.
fn log_posted(issue: &str, block: &str, failed: Option<&String>) {
    use gitoodo_core::logging::question;
    let parsed = gitoodo_core::question::parse_questions(block);
    let (id, kind) = parsed
        .first()
        .map_or(("", "worker"), |b| (b.id.as_str(), b.kind.as_str()));
    match failed {
        None => tracing::info!(
            event = question::POSTED,
            component = "question",
            issue = %issue,
            question_id = %id,
            kind = %kind,
            via = "worker",
            "question posted"
        ),
        Some(err) => tracing::warn!(
            event = question::POST_FAILED,
            component = "question",
            issue = %issue,
            question_id = %id,
            kind = %kind,
            via = "worker",
            error = %err,
            "question not posted"
        ),
    }
}

pub async fn ask(args: AskArgs) -> ExitCode {
    match ask_inner(args).await {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => {
            crate::err(&format!("gitoodo ask: {message}"));
            ExitCode::FAILURE
        }
    }
}

async fn ask_inner(args: AskArgs) -> Result<(), String> {
    if args.check {
        // A dry run, also outside a worker: a probe never reaches the forge (marketcrow#6).
        let mut json = String::new();
        std::io::stdin()
            .take(64 * 1024)
            .read_to_string(&mut json)
            .map_err(|e| e.to_string())?;
        let block = render_json(&json)?;
        crate::out(&format!(
            "the spec is valid; nothing was posted. Without --check this block goes to the \
             issue (the addressee is set when it is posted):\n{block}"
        ));
        return Ok(());
    }
    let key = args
        .issue
        .or_else(gitoodo_core::work_key::read_env_key)
        .ok_or("no work item: pass --issue or run inside a worker")?;
    gitoodo_core::work_key::WorkKey::parse(&key).ok_or("invalid work key")?;
    let mut json = String::new();
    std::io::stdin()
        .take(64 * 1024)
        .read_to_string(&mut json)
        .map_err(|e| e.to_string())?;
    if crate::worker_broker::managed() {
        crate::worker_broker::request(
            &key,
            gitoodo_core::dispatcher_rpc::WorkerAction::Ask { spec: json },
        )
        .await?;
        crate::out("question posted; the worker is parked until a human answers");
        return Ok(());
    }
    let block = render_json(&json)?;

    if std::env::var_os(crate::satellite::SATELLITE_ENV).is_some() {
        // On a satellite there is no token: the service forwards the question to the main host.
        return match crate::satellite::forward_ask(&key, &block).await {
            Ok(()) => {
                crate::out("question forwarded to the main host; the worker is parked");
                Ok(())
            }
            Err(message) => Err(message),
        };
    }
    // `--issue` by a human is fine; a worker without its capability never reaches the keychain.
    crate::worker_broker::refuse_unmanaged_worker()?;
    post_block(&key, &block).await?;
    match crate::control::request(&DispatchRequest::Park { issue: key }).await {
        Ok(DispatchReply::Ok) => {
            crate::out("question posted; the worker is parked until a human answers")
        }
        other => crate::err(&format!(
            "note: dispatcher did not park the worker ({other:?})"
        )),
    }
    Ok(())
}

/// How long a live-state hook (#1427) waits for the dispatcher before it lets the agent go on.
pub const LIVE_HOOK_LIMIT: Duration = Duration::from_secs(2);

/// Hook events that only report the live state (#1427), sent on every tool call.
fn live_only(event: HookEvent) -> bool {
    matches!(
        event,
        HookEvent::ToolStart | HookEvent::ToolEnd | HookEvent::NeedsYou | HookEvent::Activity
    )
}

/// Largest hook input read; the status line JSON is a few KiB.
const HOOK_INPUT_MAX: u64 = 64 * 1024;

/// The JSON a hook gets on stdin, if it arrives soon. Every hook reads it, so an agent that writes
/// it (Codex sends each hook event a payload, #934) never waits on a full pipe.
async fn hook_input() -> Option<String> {
    use std::io::IsTerminal;
    if std::io::stdin().is_terminal() {
        return None;
    }
    let read = tokio::task::spawn_blocking(|| {
        let mut text = String::new();
        std::io::stdin()
            .lock()
            .take(HOOK_INPUT_MAX)
            .read_to_string(&mut text)
            .ok()
            .map(|_| text)
    });
    tokio::time::timeout(Duration::from_secs(2), read)
        .await
        .ok()?
        .ok()?
}

/// `gitoodo hook <status-line|stop|stop-failure|activity|tool-start|tool-end|needs-you|session-start|session-end|subagent-start|subagent-stop>`: reports a Claude Code or Codex hook
/// to the dispatcher, on a satellite to its service. Never fails the hook and prints nothing (an
/// agent may read the output as a hook decision): a missing dispatcher or service is silent. What the input says beyond that goes along (`hook_payload::parse`). The status line hook passes the usage
/// windows of its input on.
pub async fn hook(event: HookEvent) -> ExitCode {
    if let Some(issue) = gitoodo_core::work_key::read_env_key() {
        let input = hook_input().await;
        // A background job of the agent inherited the worker's settings: its turns are not the
        // worker's, and its Stop must not end the worker's turn.
        if gitoodo_core::agent::hook_payload::in_background_job(
            std::env::var_os(gitoodo_core::agent::hook_payload::JOB_DIR_ENV).as_deref(),
        ) {
            return ExitCode::SUCCESS;
        }
        // A tool an Antigravity worker may not call is refused before anything else (#2251).
        if event == HookEvent::ToolStart
            && let Some(reply) = input.as_deref().and_then(|input| {
                use gitoodo_core::agent::worker::{
                    DENIED_TOOLS_ENV, WORKER_MCP_ENV, antigravity_refusal,
                };
                let denied = std::env::var(DENIED_TOOLS_ENV).ok();
                let mcp = std::env::var(WORKER_MCP_ENV).ok();
                antigravity_refusal(input, denied.as_deref(), mcp.as_deref())
            })
        {
            use std::io::Write as _;
            let mut out = std::io::stdout();
            let _ = writeln!(out, "{reply}");
            let _ = out.flush();
        }
        // A question to the user through a tool is the agent waiting for a person (#1427).
        let event = if event == HookEvent::ToolStart {
            gitoodo_core::agent::live::tool_start(input.as_deref())
        } else {
            event
        };
        let usage = if event == HookEvent::StatusLine {
            input
                .as_deref()
                .and_then(gitoodo_core::orchestration::dispatch::usage::parse_status_line)
        } else {
            None
        };
        // Claude Code's own cost of the session (#1713): the API-key budget prefers it to an
        // estimate from the tokens.
        let cost_micros = if event == HookEvent::StatusLine {
            input
                .as_deref()
                .and_then(gitoodo_core::agent_spend::status_line_cost)
        } else {
            None
        };
        // What the input says beyond the event: background work, the last message, why a turn
        // failed, how the session started or ended (`agent::hook_payload`).
        let detail = input
            .as_deref()
            .and_then(|input| gitoodo_core::agent::hook_payload::parse(event, input))
            .map(Box::new);
        if std::env::var_os(crate::satellite::SATELLITE_ENV).is_some() {
            // A satellite has no dispatcher: its service applies the event and the main host
            // learns the result with its next poll, Claude Code's cost with the run's spend
            // (#1859).
            crate::satellite::forward_hook(issue, event, usage, cost_micros, detail).await;
        } else {
            let hook = DispatchRequest::Hook {
                issue,
                event,
                usage,
                cost_micros,
                detail,
            };
            let request = crate::control::request(&hook);
            // The live-state hooks run on every tool call: a busy dispatcher must not hold the
            // agent up. The others report a turn's end and may take the usual time.
            if live_only(event) {
                let _ = tokio::time::timeout(LIVE_HOOK_LIMIT, request).await;
            } else {
                let _ = request.await;
            }
        }
    }
    ExitCode::SUCCESS
}

#[cfg(test)]
mod tests {
    use super::*;
    use gitoodo_core::question::{BlockKind, parse_questions};

    #[test]
    fn spec_renders_as_a_valid_v2_worker_block() {
        let json = r#"{"id":"cache","to":"silvio","context":["The issue list takes 9 s with 5,000 issues."],"questions":[
            {"text":"Cache how?","options":[{"label":"Memory","consequence":"fast"},{"label":"Disk","consequence":"survives restarts"}],"recommendation":"a"},
            {"text":"Why?","kind":"text"}]}"#;
        let block = render_json(json).expect("renders");
        let parsed = parse_questions(&block);
        let found = parsed.first().expect("one block");
        assert_eq!(found.id, "cache");
        assert_eq!(found.kind, BlockKind::Worker);
        assert_eq!(found.questions.len(), 2);
    }

    #[test]
    fn a_routing_rule_or_the_human_receives_the_question() {
        let json = r#"{"id":"c","to":"worker-guess","context":["The release branch is ready; the store review takes a day."],"questions":[{"text":"Go?","kind":"yesno"}]}"#;
        let block = render_json(json).unwrap();
        let mut config = Config::default();
        config
            .set_repo_routes(
                "a",
                "o/r",
                &[gitoodo_core::orchestration::config::Route {
                    label: "area:design".into(),
                    to: "maik".into(),
                }],
            )
            .unwrap();
        let mention = |text: &str| parse_questions(text)[0].mention.clone();
        let repo = config.repo("a", "o/r");
        let design = routed(&block, repo, &["area:design".into()], (None, "ann")).unwrap();
        assert_eq!(mention(&design).as_deref(), Some("maik"));
        let other = routed(&block, repo, &["bug".into()], (None, "ann")).unwrap();
        assert_eq!(mention(&other).as_deref(), Some("worker-guess"));
        config
            .set_repo_options("a", "o/r", Some("silvio"), true, false)
            .unwrap();
        let fallback = routed(&block, config.repo("a", "o/r"), &[], (None, "ann")).unwrap();
        assert_eq!(mention(&fallback).as_deref(), Some("silvio"));
        assert_eq!(routed(&block, None, &[], (None, "ann")).unwrap(), block);
    }

    /// A classifier that answers connection `n` with `replies[n]`, `None` closing it unanswered
    /// (the e2e failure of #848). Returns the requests it read.
    #[cfg(unix)]
    fn classifier_mock(
        socket: &std::path::Path,
        replies: Vec<Option<Reply>>,
    ) -> std::sync::Arc<std::sync::Mutex<Vec<Request>>> {
        use gitoodo_core::service_rpc::{MAX_REQUEST, read_message, write_message};
        let listener = tokio::net::UnixListener::bind(socket).unwrap();
        let seen = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let log = seen.clone();
        tokio::spawn(async move {
            for reply in replies {
                let (stream, _) = listener.accept().await.unwrap();
                let (read, mut write) = tokio::io::split(stream);
                let mut reader = tokio::io::BufReader::new(read);
                let request: Request = read_message(&mut reader, MAX_REQUEST)
                    .await
                    .unwrap()
                    .unwrap();
                log.lock().unwrap().push(request);
                if let Some(reply) = reply {
                    write_message(&mut write, &reply).await.unwrap();
                }
            }
        });
        seen
    }

    #[cfg_attr(windows, expect(dead_code, reason = "only Unix tests use it"))]
    fn quick() -> Retry {
        Retry {
            attempts: 3,
            first_wait: Duration::from_millis(5),
            attempt_limit: Duration::from_millis(500),
            budget: Duration::from_secs(5),
        }
    }

    /// #848: a closed connection is retried with the same request until the label is set.
    #[cfg(unix)]
    #[tokio::test]
    async fn needs_human_is_retried_after_a_dropped_connection() {
        let dir = tempfile::tempdir().unwrap();
        let socket = dir.path().join("c.sock");
        let seen = classifier_mock(&socket, vec![None, Some(Reply::Flagged)]);
        flag_needs_human(&socket, "a", "o/r", 7, quick())
            .await
            .expect("flagged on the second attempt");
        let seen = seen.lock().unwrap();
        assert_eq!(seen.len(), 2);
        assert_eq!(seen[0], seen[1], "the retry repeats the idempotent request");
        assert!(matches!(
            &seen[0],
            Request::Flag {
                flag: Flag::NeedsHuman,
                issue: 7,
                ..
            }
        ));
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn persistently_full_outbox_requires_manual_label_after_retries() {
        let dir = tempfile::tempdir().unwrap();
        let socket = dir.path().join("full.sock");
        let retry = quick();
        let full = Reply::Rejected {
            code: "outbox_full".into(),
            message: "queue is full".into(),
        };
        let seen = classifier_mock(&socket, vec![Some(full); retry.attempts as usize]);
        let failure = flag_needs_human(&socket, "a", "o/r", 7, retry)
            .await
            .unwrap_err();
        assert_eq!(seen.lock().unwrap().len(), retry.attempts as usize);
        assert!(failure.message("a/o/r#7").contains("add the label by hand"));
    }

    /// After the last attempt the failure names the issue, the attempts and the cause; a refusal
    /// is not retried.
    #[cfg(unix)]
    #[tokio::test]
    async fn a_final_flag_failure_is_explained() {
        let dir = tempfile::tempdir().unwrap();
        let socket = dir.path().join("c.sock");
        let seen = classifier_mock(&socket, vec![None, None, None]);
        let failure = flag_needs_human(&socket, "a", "o/r", 7, quick())
            .await
            .unwrap_err();
        assert_eq!(failure.attempts, 3);
        assert_eq!(seen.lock().unwrap().len(), 3);
        // A closed connection is unconfirmed: the label may be missing, so it is reported.
        let message = failure.message("a/o/r#7");
        assert!(message.contains("3 attempts"), "{message}");
        assert!(message.contains("closed the connection"), "{message}");
        assert!(message.contains("add the label by hand"), "{message}");
        let refused = dir.path().join("r.sock");
        let seen = classifier_mock(
            &refused,
            vec![Some(Reply::Rejected {
                code: "status_changed".into(),
                message: "status changed".into(),
            })],
        );
        let failure = flag_needs_human(&refused, "a", "o/r", 7, quick())
            .await
            .unwrap_err();
        assert_eq!(failure.attempts, 1);
        assert_eq!(seen.lock().unwrap().len(), 1);
        let message = failure.message("a/o/r#7");
        assert!(message.contains("a/o/r#7") && message.contains("add the label by hand"));
        assert!(failure.error.contains("status_changed"));
    }

    /// marketcrow#6: a second post of the same id (a probe run twice) is refused.
    #[test]
    fn a_question_id_already_on_the_issue_is_not_posted_again() {
        let block = render_spec(ASK_EXAMPLE, 7).unwrap();
        assert_eq!(
            repeated_id(&block, [block.as_str(), "a remark"].into_iter()).as_deref(),
            Some("ask-7")
        );
        let other = render_spec(ASK_EXAMPLE, 8).unwrap();
        assert_eq!(repeated_id(&other, [block.as_str()].into_iter()), None);
        assert_eq!(repeated_id("no block", [block.as_str()].into_iter()), None);
    }

    #[test]
    fn broken_specs_are_refused() {
        assert!(render_json("{").is_err());
        assert!(render_json(r#"{"id":"x","to":"s","questions":[]}"#).is_err());
        assert_eq!(
            parse_ask(&["--issue", "a/o/r#1"]).map(|a| a.issue),
            Ok(Some("a/o/r#1".into()))
        );
        assert_eq!(
            parse_ask(&["--check"]),
            Ok(AskArgs {
                issue: None,
                check: true
            })
        );
        assert!(parse_ask(&["--bogus"]).is_err());
    }

    /// The example the prompt, the help and every refusal show is a spec `gitoodo ask` takes as
    /// it is: no `id`, no `to`, one question with options, consequences and a recommendation.
    #[test]
    fn the_minimal_example_is_accepted_as_it_is() {
        let block = render_spec(ASK_EXAMPLE, 1_795_000_000).expect("the example renders");
        let parsed = parse_questions(&block);
        let found = parsed.first().expect("one block");
        assert_eq!(found.id, "ask-1795000000", "an id is made up");
        assert_eq!(found.mention.as_deref(), Some(ADDRESSEE_UNSET));
        assert_eq!(found.questions.len(), 1);
        assert!(help().contains(ASK_EXAMPLE));
        assert!(help().contains("`questions`"));
    }

    /// The two refusals a worker met (marketcrow#2): each names the slip and shows the fields and
    /// a valid spec to copy.
    #[test]
    fn a_refusal_shows_the_fields_and_a_valid_spec() {
        let single = r#"{"id":"q","question":"Which store?","context":["x"]}"#;
        let err = render_json(single).unwrap_err();
        assert!(err.contains("unknown field `question`"), "{err}");
        assert!(err.contains("the questions go in `questions`"), "{err}");
        assert!(err.contains(ASK_EXAMPLE), "{err}");
        assert!(err.contains("Fields:"), "{err}");

        let flat = r#"{"text":"Which store?"}"#;
        assert!(
            render_json(flat)
                .unwrap_err()
                .contains("each with its `text`")
        );

        let vague = r#"{"context":["Short."],"questions":[{"text":"Store","kind":"yesno"}]}"#;
        let err = render_json(vague).unwrap_err();
        assert!(err.contains("context missing"), "{err}");
        assert!(err.contains(ASK_EXAMPLE), "{err}");
    }

    /// A spec without `to` goes where the routing says, else to the issue's author; it never
    /// leaves with the placeholder.
    #[test]
    fn a_question_without_addressee_goes_to_the_author() {
        let block = render_spec(ASK_EXAMPLE, 1).unwrap();
        let mention = |text: &str| parse_questions(text)[0].mention.clone();
        let to_author = routed(&block, None, &[], (None, "ann")).unwrap();
        assert_eq!(mention(&to_author).as_deref(), Some("ann"));
        assert!(!to_author.contains(ADDRESSEE_UNSET));
        assert!(
            routed(&block, None, &[], (None, " "))
                .unwrap_err()
                .contains("\"to\"")
        );
        let mut config = Config::default();
        config
            .set_repo_options("a", "o/r", Some("silvio"), true, false)
            .unwrap();
        let human = routed(&block, config.repo("a", "o/r"), &[], (None, "ann")).unwrap();
        assert_eq!(mention(&human).as_deref(), Some("silvio"));
        // The account's asked login wins over the author (#1511), and a guessed `to` (a
        // placeholder, an agent account) never stays.
        let asked = routed(&block, None, &[], (Some("silvio"), "claude-code-agent")).unwrap();
        assert_eq!(mention(&asked).as_deref(), Some("silvio"));
        for guess in ["human", "x", "claude-code-agent"] {
            let json = ASK_EXAMPLE.replacen('{', &format!(r#"{{"to":"{guess}","#), 1);
            let block = render_json(&json).unwrap();
            let ours = config.repo("a", "o/r").cloned().map(|mut r| {
                r.human = None;
                r
            });
            let sent = routed(&block, ours.as_ref(), &[], (Some("silvio"), "ann")).unwrap();
            assert_eq!(mention(&sent).as_deref(), Some("silvio"), "{guess}");
            let placeholder = routed(&block, None, &[], (None, "ann")).unwrap();
            if guess == "claude-code-agent" {
                assert_eq!(mention(&placeholder).as_deref(), Some(guess));
            } else {
                assert_eq!(mention(&placeholder).as_deref(), Some("ann"), "{guess}");
            }
        }
        // A `to` naming the asked person stays.
        let json = ASK_EXAMPLE.replacen('{', r#"{"to":"Silvio","#, 1);
        let kept = routed(
            &render_json(&json).unwrap(),
            None,
            &[],
            (Some("silvio"), "ann"),
        );
        assert_eq!(mention(&kept.unwrap()).as_deref(), Some("Silvio"));
        // An `@` before the login is taken off.
        let json = ASK_EXAMPLE.replacen('{', r#"{"to":"@maik","#, 1);
        assert_eq!(
            mention(&render_json(&json).unwrap()).as_deref(),
            Some("maik")
        );
    }

    /// gitoodo#1403: the resolver asked in German without `to` on an issue an agent account
    /// opened and both the worker and that account are assigned. The question goes to the
    /// asked person, never to an assignee or the author, and its answer hint is German, the
    /// language Gitoodo writes in there.
    #[test]
    fn a_resolver_question_on_an_agent_issue_asks_the_person_in_the_forge_language() {
        let spec = r#"{"context":["Die Abnahme umfasst sechs Abläufe in hell und dunkel; jeder Lauf endete bisher ohne Pull-Request."],"questions":[{"text":"Wie soll die Abnahme weitergehen?","options":[{"label":"In drei Teil-Issues aufteilen","consequence":"jeder Teil schafft einen Lauf"},{"label":"Selbst in der App abnehmen","consequence":"der Autopilot wartet auf dich"}],"recommendation":"a"}]}"#;
        let block = render_json(spec).unwrap();
        let mut config = Config::default();
        config
            .set_repo_options("a", "o/gitoodo", None, true, false)
            .unwrap();
        let sent = routed(
            &block,
            config.repo("a", "o/gitoodo"),
            &["needs-human".into()],
            (Some("silvio"), "claude-code-agent"),
        )
        .unwrap();
        let german = gitoodo_core::question_render::in_language(
            &sent,
            gitoodo_core::forge_language::Locale::De,
        )
        .unwrap();
        let card = parse_questions(&german).remove(0);
        assert_eq!(card.mention.as_deref(), Some("silvio"), "{german}");
        assert!(!german.contains("claude-code-agent"), "{german}");
        assert!(!german.contains("gitoodo-worker"), "{german}");
        assert!(!german.contains("answer like"), "{german}");
        assert_eq!(card.questions.len(), 1);
    }
}
