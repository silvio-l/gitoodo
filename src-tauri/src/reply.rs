//! Replying to an external reporter (#1853): the origin of an issue and the account that can write
//! there, the reporter's text, the AI draft over the user's own agent (the drafting step of AI
//! assist, one prompt per draft or revision, after the one-time consent) and the post after the
//! user's explicit confirmation, with a note on the internal issue. A reporter known only by an
//! e-mail address (#2066) gets the reply as an e-mail the person sends from their own mail
//! program; once they say it is sent, the same note records it. Done issues whose reporter got
//! no reply yet come back as a reminder in "Asked of me" (`reply::reminder`). See
//! `docs/ai-assist.md`.

use crate::accounts::Accounts;
use crate::commands::AppState;
use crate::error::CmdError;
use crate::sync::SyncHub;
use gitoodo_core::agent::AgentStep;
use gitoodo_core::forge_language::Locale;
use gitoodo_core::idea_interview::{Step, StepKind, step_of};
use gitoodo_core::model::{ForgeKind, IssueKind};
use gitoodo_core::orchestration::config::Config;
use gitoodo_core::reply::reminder::{self, Ledger, Watch, Watched};
use gitoodo_core::reply::{
    self, DraftRequest, Found, Internals, IssueFacts, MailDraft, Origin, ReplySource, SourceKind,
};
use gitoodo_core::store::AccountConfig;
use serde::Serialize;
use std::sync::{Mutex, PoisonError};
use std::time::Duration;
use tauri::{AppHandle, Emitter as _, State};
use tauri_plugin_opener::OpenerExt as _;

/// How long one draft or revision may take, agent start included.
const DRAFT_WAIT: Duration = Duration::from_secs(120);

pub(crate) fn refused(reason: &'static str, message: &str) -> CmdError {
    CmdError::Reply {
        reason,
        message: message.to_owned(),
    }
}

/// The account a reply is posted with.
#[derive(Debug, Clone, Serialize)]
pub struct Poster {
    pub account: String,
    pub label: String,
    pub login: String,
    pub kind: ForgeKind,
}

/// Where a reply to the reporter goes and who can post it.
#[derive(Debug, Clone, Serialize)]
pub struct ReplyTarget {
    pub origin: Origin,
    /// The issue is its own origin: the reply is a comment on it, no note follows.
    pub same_issue: bool,
    /// The app's account that reaches the origin; `None`: copy the reply and open the origin.
    pub poster: Option<Poster>,
}

/// The issue's origin with the account that posts there, and the repository path that account's
/// API uses.
struct Resolved {
    target: ReplyTarget,
    account: Option<(AccountConfig, String)>,
}

pub(crate) fn poster(account: &AccountConfig) -> Poster {
    Poster {
        account: account.id.clone(),
        label: account.label.clone(),
        login: account.login.clone(),
        kind: account.kind,
    }
}

/// Logins that are not external reporters: the app's accounts, the trusted authors and the repo's
/// human.
pub(crate) fn team(
    accounts: &[AccountConfig],
    config: Option<&Config>,
    account: &str,
    repo: &str,
) -> Vec<String> {
    let mut team: Vec<String> = accounts.iter().map(|a| a.login.clone()).collect();
    if let Some(config) = config {
        team.extend(config.trusted_authors.iter().cloned());
        if let Some(human) = config.repo(account, repo).and_then(|r| r.human.clone()) {
            team.push(human);
        }
    }
    team
}

/// The web address of an issue as the user reaches it (forges report their own root URL).
pub(crate) fn web_url(account: &AccountConfig, html_url: &str) -> String {
    if account.kind == ForgeKind::GitHub {
        return html_url.to_owned();
    }
    gitoodo_core::forge::url::rewrite_origin(html_url, &account.base_url)
        .unwrap_or_else(|_| html_url.to_owned())
}

fn resolve(
    accounts: &[AccountConfig],
    config: Option<&Config>,
    internal: &AccountConfig,
    repo: &str,
    issue: IssueFacts<'_>,
) -> Option<Resolved> {
    let team = team(accounts, config, &internal.id, repo);
    let origin = reply::detect(issue, &team)?;
    if origin.found == Found::Email {
        // The person sends it from their own mail program: no account, no post.
        return Some(Resolved {
            target: ReplyTarget {
                origin,
                same_issue: false,
                poster: None,
            },
            account: None,
        });
    }
    if origin.found == Found::OwnIssue {
        return Some(Resolved {
            target: ReplyTarget {
                origin,
                same_issue: true,
                poster: Some(poster(internal)),
            },
            account: Some((internal.clone(), repo.to_owned())),
        });
    }
    let account = reply::account_for(&origin, accounts).map(|(a, path)| (a.clone(), path));
    Some(Resolved {
        target: ReplyTarget {
            origin,
            same_issue: false,
            poster: account.as_ref().map(|(a, _)| poster(a)),
        },
        account,
    })
}

pub(crate) fn account_config(state: &AppState, account: &str) -> Result<AccountConfig, CmdError> {
    state
        .snapshot()
        .accounts
        .into_iter()
        .find(|a| a.id == account)
        .ok_or(CmdError::UnknownAccount)
}

/// The origin of an issue the app already read (`url`, `body` and `author` of its thread), with
/// the account that can post there; `None` when the issue has no external reporter. Local only.
/// An open issue with an origin (`number`, `title`, `open` given) is watched for the reminder to
/// reply at the end (#2066).
#[tauri::command]
#[expect(
    clippy::too_many_arguments,
    reason = "flat arguments are the webview calling convention"
)]
pub fn reply_target(
    state: State<'_, AppState>,
    account: String,
    repo: String,
    url: String,
    body: String,
    author: String,
    number: Option<u64>,
    title: Option<String>,
    open: Option<bool>,
) -> Result<Option<ReplyTarget>, CmdError> {
    let internal = account_config(&state, &account)?;
    let accounts = state.snapshot().accounts;
    let config = crate::labels::orchestration(&state).ok();
    let issue = IssueFacts {
        body: &body,
        author: &author,
        url: &web_url(&internal, &url),
    };
    let target = resolve(&accounts, config.as_ref(), &internal, &repo, issue).map(|r| r.target);
    if let (Some(target), Some(number), Some(true)) = (&target, number, open) {
        watch(
            &account,
            &repo,
            number,
            title.as_deref().unwrap_or_default(),
            &target.origin,
        );
    }
    Ok(target)
}

// --- The reminder to reply at the end (#2066) ---------------------------------------------

/// One look-modify-write of the ledger at a time; never held across a forge request.
static LEDGER: Mutex<()> = Mutex::new(());

fn unix_now() -> i64 {
    time::OffsetDateTime::now_utc().unix_timestamp()
}

fn with_ledger<T>(change: impl FnOnce(&mut Ledger, i64) -> T) -> Option<T> {
    let dir = gitoodo_core::paths::state_dir().ok()?;
    let _guard = LEDGER.lock().unwrap_or_else(PoisonError::into_inner);
    let mut ledger = Ledger::load(&dir);
    let now = unix_now();
    let out = change(&mut ledger, now);
    ledger.save(now);
    Some(out)
}

/// Watches an externally reported issue for the reminder to reply once it is done.
pub(crate) fn watch(account: &str, repo: &str, number: u64, title: &str, origin: &Origin) {
    let entry = Watched {
        account: account.to_owned(),
        repo: repo.to_owned(),
        number,
        title: title.chars().take(200).collect(),
        reporter: origin.reporter.clone(),
        mail: origin.found == Found::Email,
        state: Watch::Open,
        checked_at: 0,
        since: 0,
    };
    with_ledger(|ledger, now| ledger.watch(entry, now));
}

/// Ends the reminder of one issue (a reply went out, or none is needed).
fn settle(account: &str, repo: &str, number: u64) {
    with_ledger(|ledger, now| ledger.settle(account, repo, number, now));
}

/// Issue keys (`account/owner/name#n`) the classifier's read model lists as open; empty when the
/// classifier does not answer (then the throttle alone bounds the requests).
async fn open_in_read_model() -> std::collections::HashSet<String> {
    let Ok(model) = gitoodo_core::service_rpc::read_model_now().await else {
        return std::collections::HashSet::new();
    };
    model
        .repos
        .iter()
        .flat_map(|r| {
            r.issues.iter().map(move |i| {
                format!(
                    "{}/{}#{}",
                    r.account_id,
                    r.full_name.to_lowercase(),
                    i.number
                )
            })
        })
        .collect()
}

/// Externally reported issues that are done while their reporter got no reply yet, oldest
/// first: the reminders of "Asked of me". Looks at a watched issue on the forge at most every
/// half hour and not while the read model lists it as open (`reply::reminder`).
#[tauri::command]
pub async fn reply_reminders(
    accounts: State<'_, Accounts>,
    state: State<'_, AppState>,
) -> Result<Vec<Watched>, CmdError> {
    let dir = gitoodo_core::paths::state_dir().map_err(|err| CmdError::Store(err.to_string()))?;
    let checks = {
        let ledger = {
            let _guard = LEDGER.lock().unwrap_or_else(PoisonError::into_inner);
            Ledger::load(&dir)
        };
        if ledger.watched.iter().all(|w| w.state == Watch::Settled) {
            return Ok(Vec::new());
        }
        let open = open_in_read_model().await;
        reminder::due_checks(&ledger, unix_now(), |w| {
            open.contains(&format!(
                "{}/{}#{}",
                w.account,
                w.repo.to_lowercase(),
                w.number
            ))
        })
    };
    let known = state.snapshot().accounts;
    let mut verdicts = Vec::new();
    for (account, repo, number) in checks {
        let Some(config) = known.iter().find(|a| a.id == account) else {
            continue;
        };
        let Ok(adapter) = accounts.cmd_adapter(config) else {
            continue;
        };
        match reminder::check(adapter.as_ref(), config.kind, &repo, number).await {
            Ok(verdict) => verdicts.push((account, repo, number, verdict)),
            Err(err) => tracing::info!(
                event = "reply.reminder_unchecked",
                kind = CmdError::from(err).kind(),
                "a watched issue could not be looked at; the next look tries again"
            ),
        }
    }
    let due = with_ledger(|ledger, now| {
        for (account, repo, number, verdict) in &verdicts {
            ledger.record(account, repo, *number, *verdict, now);
        }
        // Only accounts the app still has.
        ledger
            .due()
            .into_iter()
            .filter(|w| known.iter().any(|a| a.id == w.account))
            .collect()
    });
    Ok(due.unwrap_or_default())
}

/// "No reply needed" on a reminder: a note on the issue says so (so it holds everywhere), then the
/// reminder ends. The note is written in the forge language of the repository.
#[tauri::command]
pub async fn reply_dismiss(
    accounts: State<'_, Accounts>,
    state: State<'_, AppState>,
    hub: State<'_, SyncHub>,
    account: String,
    repo: String,
    number: u64,
    title: String,
) -> Result<(), CmdError> {
    let internal = account_config(&state, &account)?;
    let locale = crate::labels::orchestration(&state).map_or(Locale::En, |config| {
        config.forge_locale(&account, &repo, &title)
    });
    let adapter = accounts.cmd_adapter(&internal)?;
    gitoodo_core::answer::post_comment(
        adapter.as_ref(),
        &repo,
        number,
        IssueKind::Issue,
        &reply::post::no_reply_body(locale),
    )
    .await?;
    settle(&account, &repo, number);
    tracing::info!(
        event = "reply.not_needed",
        issue = %format!("{account}/{repo}#{number}"),
        "no reply to the reporter needed"
    );
    hub.changed(&account).await;
    Ok(())
}

/// The longest `mailto:` address the app hands to the system; the sheet keeps far below it.
const MAX_MAILTO: usize = 8_000;

/// Opens the person's mail program with a prepared e-mail (#2066). Only `mailto:` addresses; the
/// app sends nothing itself.
#[tauri::command]
pub fn reply_open_mail(app: AppHandle, url: String) -> Result<(), CmdError> {
    let url = url.trim();
    let parsed = url::Url::parse(url).map_err(|_| CmdError::UnsupportedUrl)?;
    let address = parsed.path().to_owned();
    if parsed.scheme() != "mailto"
        || url.len() > MAX_MAILTO
        || !reply::origin::is_email(&address.replace("%40", "@"))
    {
        return Err(CmdError::UnsupportedUrl);
    }
    // The opener's error may repeat the link, which holds the address and the reply: neither the
    // log nor the answer carries it.
    app.opener().open_url(url, None::<&str>).map_err(|_| {
        tracing::warn!(
            event = "integration_error",
            integration = "open_mail",
            "opening the mail program failed"
        );
        CmdError::Window("the mail program did not open".to_owned())
    })
}

/// The person sent the reply themselves (#2066): by e-mail, or on a forge origin no account of the
/// app reaches, where they pasted it after "Copy and open origin". A note on the internal issue
/// records it (the reply folded away; for an e-mail the reporter by name, never the address; for a
/// forge the origin's address) and the reminder ends. The origin is found again and must still be
/// `origin_url`; a forge origin an account reaches is posted by the app instead (`reply_post`).
#[tauri::command]
#[expect(
    clippy::too_many_arguments,
    reason = "flat arguments are the webview calling convention"
)]
pub async fn reply_mail_sent(
    accounts: State<'_, Accounts>,
    state: State<'_, AppState>,
    hub: State<'_, SyncHub>,
    account: String,
    repo: String,
    number: u64,
    origin_url: String,
    body: String,
) -> Result<(), CmdError> {
    let (resolved, thread, internal) =
        read_resolved(&accounts, &state, &account, &repo, number).await?;
    let origin = &resolved.target.origin;
    // A reply written on the forge directly is marked without a text; an e-mail always has one.
    if origin.found == Found::Email && body.trim().is_empty() {
        return Err(gitoodo_core::answer::AnswerError::Invalid("the reply is empty".into()).into());
    }
    if !origin.url.eq_ignore_ascii_case(origin_url.trim()) {
        return Err(refused("origin_changed", "the issue's origin has changed"));
    }
    let mail = origin.found == Found::Email;
    if !mail && (resolved.account.is_some() || resolved.target.same_issue) {
        return Err(refused(
            "origin_changed",
            "an account of the app posts this reply itself",
        ));
    }
    let locale = crate::labels::orchestration(&state).map_or(Locale::En, |config| {
        config.forge_locale(
            &account,
            &repo,
            &format!("{}\n\n{}", thread.issue.title, thread.issue.body),
        )
    });
    let note = if mail {
        reply::post::mail_note_body(locale, origin.greeting_name(), &body)
    } else {
        reply::post::note_body(locale, origin.reporter.as_deref(), &origin.url, &body)
    };
    let adapter = accounts.cmd_adapter(&internal)?;
    let noted = gitoodo_core::answer::post_comment(
        adapter.as_ref(),
        &repo,
        number,
        IssueKind::Issue,
        &note,
    )
    .await;
    tracing::info!(
        event = "reply.mailed",
        issue = %format!("{account}/{repo}#{number}"),
        mail,
        ok = noted.is_ok(),
        chars = body.chars().count(),
        "the person sent a reply to the reporter themselves"
    );
    noted?;
    settle(&account, &repo, number);
    hub.changed(&account).await;
    Ok(())
}

/// The reply's target and what the AI reads of the reporter: the origin's report and comments
/// read with the account, else the text pasted into the issue (`read_error` names why the origin
/// could not be read).
#[derive(Debug, Serialize)]
pub struct ReplyContext {
    pub target: ReplyTarget,
    pub source: ReplySource,
    /// `CmdError` kind of a failed origin read.
    pub read_error: Option<&'static str>,
}

/// Reads the internal issue fresh and finds its origin.
async fn read_resolved(
    accounts: &Accounts,
    state: &AppState,
    account: &str,
    repo: &str,
    number: u64,
) -> Result<(Resolved, gitoodo_core::answer::IssueThread, AccountConfig), CmdError> {
    let internal = account_config(state, account)?;
    let adapter = accounts.cmd_adapter(&internal)?;
    let thread =
        gitoodo_core::answer::issue_thread(adapter.as_ref(), repo, number, IssueKind::Issue)
            .await?;
    let all = state.snapshot().accounts;
    let config = crate::labels::orchestration(state).ok();
    let url = web_url(&internal, &thread.issue.html_url);
    let issue = IssueFacts {
        body: &thread.issue.body,
        author: &thread.issue.author,
        url: &url,
    };
    let resolved = resolve(&all, config.as_ref(), &internal, repo, issue)
        .ok_or_else(|| refused("no_origin", "the issue has no external reporter"))?;
    Ok((resolved, thread, internal))
}

#[tauri::command]
pub async fn reply_context(
    accounts: State<'_, Accounts>,
    state: State<'_, AppState>,
    account: String,
    repo: String,
    number: u64,
) -> Result<ReplyContext, CmdError> {
    let (resolved, thread, _) = read_resolved(&accounts, &state, &account, &repo, number).await?;
    let origin = &resolved.target.origin;
    if resolved.target.same_issue {
        let source = reply::thread_source(
            Some(thread.issue.author.clone()),
            &thread.issue.body,
            &thread.comments,
            SourceKind::Issue,
        );
        return Ok(ReplyContext {
            target: resolved.target,
            source,
            read_error: None,
        });
    }
    if origin.found == Found::Email {
        let source = reply::mail_source(
            &thread.issue.body,
            origin.greeting_name().map(str::to_owned),
        );
        return Ok(ReplyContext {
            target: resolved.target.clone(),
            source,
            read_error: None,
        });
    }
    let pasted = || reply::pasted_source(&thread.issue.body, origin.reporter.clone());
    let Some((poster, path)) = &resolved.account else {
        return Ok(ReplyContext {
            source: pasted(),
            target: resolved.target.clone(),
            read_error: None,
        });
    };
    let read = async {
        let adapter = accounts.cmd_adapter(poster)?;
        reply::post::read_origin(adapter.as_ref(), poster.kind, path, origin.number)
            .await
            .map_err(CmdError::from)
    }
    .await;
    let (source, read_error) = match read {
        Ok((issue, comments)) => {
            let reporter = Some(issue.author.clone()).filter(|a| !a.is_empty());
            (
                reply::thread_source(
                    reporter.or_else(|| origin.reporter.clone()),
                    &issue.body,
                    &comments,
                    SourceKind::Origin,
                ),
                None,
            )
        }
        Err(err) => {
            tracing::info!(
                event = "reply.origin_unread",
                host = %origin.host(),
                kind = err.kind(),
                "the origin issue could not be read; the pasted text is used"
            );
            (pasted(), Some(err.kind()))
        }
    };
    Ok(ReplyContext {
        target: resolved.target.clone(),
        source,
        read_error,
    })
}

/// Host part of an ssh target (`user@host`, `host`).
fn ssh_host(ssh: &str) -> &str {
    let host = ssh.rsplit_once('@').map_or(ssh, |(_, h)| h);
    host.split(':').next().unwrap_or(host)
}

/// What must not reach the reporter: the app's forge hosts, the machines, the repositories the
/// app works on with their owners, and the logins of the other accounts.
pub(crate) fn internals(
    accounts: &[AccountConfig],
    config: Option<&Config>,
    repo: &str,
    origin: &Origin,
    poster: Option<&str>,
) -> Internals {
    let mut hosts: Vec<String> = accounts
        .iter()
        .filter_map(|a| url::Url::parse(&a.base_url).ok())
        .filter_map(|u| u.host_str().map(str::to_owned))
        .collect();
    let mut terms: Vec<String> = vec![repo.to_owned()];
    terms.extend(repo.split_once('/').map(|(owner, _)| owner.to_owned()));
    terms.extend(
        accounts
            .iter()
            .filter(|a| Some(a.login.as_str()) != poster)
            .map(|a| a.login.clone()),
    );
    if let Some(config) = config {
        for listed in &config.repos {
            terms.push(listed.full_name.clone());
            terms.extend(listed.full_name.split_once('/').map(|(o, _)| o.to_owned()));
        }
        for host in &config.hosts {
            terms.push(host.name.clone());
            hosts.push(ssh_host(&host.ssh).to_owned());
            terms.push(ssh_host(&host.ssh).to_owned());
        }
        terms.extend(config.local_host.name.iter().cloned());
        terms.extend(config.local_host.aliases.iter().cloned());
    }
    Internals::new(&hosts, &terms, origin)
}

/// How long reading what was done on the issue may take (forge listing, fetch and diff).
/// How long each read of the work on the issue may take: the issue with its notes, the search
/// for the pull requests that fixed it, and their change from the local working copy. A part
/// that takes longer is left out; the others still reach the draft.
const ISSUE_WAIT: Duration = Duration::from_secs(15);
const FIXES_WAIT: Duration = Duration::from_secs(25);
const CHANGES_WAIT: Duration = Duration::from_secs(30);

/// The reply draft's live status: one [`Step`] tagged with the dialog's draft number, so a late
/// step of an earlier draft is dropped.
const REPLY_PROGRESS: &str = "reply-progress";

#[derive(Serialize, Clone)]
struct ReplyProgress<'a> {
    draft: Option<u64>,
    step: &'a Step,
}

/// What was done on `repo#number` ([`reply::work`]): the notes on the issue, the merged pull
/// requests that fixed it and their diff from the local working copy. A security matter carries
/// only that mark. `None` when the issue cannot be read; parts that cannot be read stay empty.
pub(crate) async fn work_facts(
    accounts: &Accounts,
    state: &AppState,
    account: &str,
    repo: &str,
    number: u64,
    show: &(dyn Fn(StepKind, Option<String>) + Sync),
) -> Option<reply::work::WorkFacts> {
    use reply::work;
    let internal = account_config(state, account).ok()?;
    let adapter = accounts.cmd_adapter(&internal).ok()?;
    show(StepKind::Issue, None);
    let thread = tokio::time::timeout(
        ISSUE_WAIT,
        gitoodo_core::answer::issue_thread(adapter.as_ref(), repo, number, IssueKind::Issue),
    )
    .await
    .ok()?
    .ok()?;
    if work::is_sensitive(&thread.issue.labels) {
        return Some(work::WorkFacts {
            sensitive: true,
            ..work::WorkFacts::default()
        });
    }
    let notes = work::notes(&thread.comments);
    let mentioned = work::mentioned(&notes, number);
    show(StepKind::Fixes, None);
    let pulls = tokio::time::timeout(FIXES_WAIT, async {
        match gitoodo_core::answer::find_repo(adapter.as_ref(), repo).await {
            Ok(found) => adapter
                .fixing_pulls(&found, number, &mentioned)
                .await
                .unwrap_or_default(),
            Err(_) => Vec::new(),
        }
    })
    .await
    .unwrap_or_default();
    let checkout = crate::repo_files::working_copy(state, Some(account), repo)
        .await
        .ok()
        .flatten()
        .filter(|dir| dir.join(".git").exists());
    let changes = match &checkout {
        Some(dir) if !pulls.is_empty() => {
            let numbers: Vec<String> = pulls.iter().map(|p| format!("#{}", p.number)).collect();
            show(StepKind::Changes, Some(numbers.join(", ")));
            tokio::time::timeout(CHANGES_WAIT, work::changes(dir, &pulls))
                .await
                .unwrap_or_default()
        }
        _ => String::new(),
    };
    Some(work::WorkFacts {
        sensitive: false,
        notes,
        pulls: pulls.iter().map(|p| work::pull_text(p, number)).collect(),
        changes,
    })
}

/// Drafts the reply, or revises `request.previous` as `request.instruction` asks, with the agent
/// of the drafting step. With the internal issue (`account`, `number`) the AI also reads what was
/// done on it ([`work_facts`]). Needs the AI assist consent; refused in the store build.
#[tauri::command]
#[expect(
    clippy::too_many_arguments,
    reason = "the command's arguments as the webview names them"
)]
pub async fn reply_draft(
    app: AppHandle,
    accounts: State<'_, Accounts>,
    state: State<'_, AppState>,
    account: Option<String>,
    repo: String,
    number: Option<u64>,
    origin_url: String,
    request: DraftRequest,
    draft: Option<u64>,
) -> Result<MailDraft, CmdError> {
    // The dialog's live status: each new step of this draft.
    let last = Mutex::new(None::<Step>);
    let show = |kind: StepKind, detail: Option<String>| {
        let step = Step { kind, detail };
        let mut last = last.lock().unwrap_or_else(PoisonError::into_inner);
        if last.as_ref() != Some(&step) {
            app.emit(REPLY_PROGRESS, ReplyProgress { draft, step: &step })
                .ok();
            *last = Some(step);
        }
    };
    let settings = state.snapshot();
    crate::agent::gate(cfg!(feature = "store"), settings.ai.agent_consent)?;
    let mut origin = reply::parse_issue_url(&origin_url)
        .or_else(|| reply::mail_origin(&origin_url, None))
        .ok_or_else(|| refused("no_origin", "not an issue address"))?;
    origin.reporter.clone_from(&request.source.reporter);
    let config = crate::labels::orchestration(&state).ok();
    let poster = reply::account_for(&origin, &settings.accounts).map(|(a, _)| a.login.clone());
    let internals = internals(
        &settings.accounts,
        config.as_ref(),
        &repo,
        &origin,
        poster.as_deref(),
    );
    let work = match (account.as_deref(), number) {
        (Some(account), Some(number)) => {
            work_facts(&accounts, &state, account, &repo, number, &show).await
        }
        _ => None,
    };
    tracing::info!(
        event = "reply.work_read",
        sensitive = work.as_ref().is_some_and(|w| w.sensitive),
        notes = work.as_ref().map_or(0, |w| w.notes.len()),
        pulls = work.as_ref().map_or(0, |w| w.pulls.len()),
        change_chars = work.as_ref().map_or(0, |w| w.changes.chars().count()),
        "what was done on the issue was read for the reply"
    );
    let prompt = reply::reply_prompt_with(&request, &internals, work.as_ref());
    show(StepKind::Start, None);
    let watch = |event: &gitoodo_core::orchestrator_chat::ChatEvent| {
        if let Some(step) = step_of(event, None) {
            show(step.kind, step.detail);
        }
    };
    let mail = origin.found == Found::Email;
    crate::agent::role_ask_any(
        &state,
        AgentStep::Drafting,
        "reply_draft",
        None,
        &[],
        DRAFT_WAIT,
        |_| {
            show(StepKind::Start, None);
            prompt.clone()
        },
        watch,
        |_, answer, _| reply::read_draft(&answer, &internals, mail),
    )
    .await
    .map(|(_, draft)| draft)
    .inspect_err(|err| {
        tracing::warn!(
            event = "reply.draft_failed",
            reason = match err {
                CmdError::Agent { reason, .. } => reason,
                other => other.kind(),
            },
            "the AI wrote no reply draft"
        );
    })
}

/// What happened to the note on the internal issue after the reply was posted.
#[derive(Debug, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum NoteOutcome {
    Posted,
    /// The reply is out, the note could not be written (`note_error` names why).
    Failed,
    /// The issue is its own origin: the reply is already in it.
    Skipped,
}

#[derive(Debug, Serialize)]
pub struct PostedReply {
    /// Web address of the posted reply.
    pub url: String,
    pub note: NoteOutcome,
    pub note_error: Option<&'static str>,
}

/// Posts `body` on the issue's origin with the account that reaches it, after the user confirmed
/// target and account. The origin is found again from the issue as the forge has it now and must
/// still be `origin_url`; then a note linking the reply goes on the internal issue.
#[tauri::command]
#[expect(
    clippy::too_many_arguments,
    reason = "flat arguments are the webview calling convention"
)]
pub async fn reply_post(
    accounts: State<'_, Accounts>,
    state: State<'_, AppState>,
    hub: State<'_, SyncHub>,
    account: String,
    repo: String,
    number: u64,
    origin_url: String,
    body: String,
) -> Result<PostedReply, CmdError> {
    let (resolved, thread, internal) =
        read_resolved(&accounts, &state, &account, &repo, number).await?;
    let origin = &resolved.target.origin;
    if !origin.url.eq_ignore_ascii_case(origin_url.trim()) {
        return Err(refused("origin_changed", "the issue's origin has changed"));
    }
    let Some((poster, path)) = &resolved.account else {
        return Err(refused(
            "no_account",
            "no account of the app reaches the origin",
        ));
    };
    let adapter = accounts.cmd_adapter(poster)?;
    let posted =
        reply::post::post_reply(adapter.as_ref(), poster.kind, path, origin.number, &body).await;
    tracing::info!(
        event = "reply.posted",
        issue = %format!("{account}/{repo}#{number}"),
        host = %origin.host(),
        same_issue = resolved.target.same_issue,
        ok = posted.is_ok(),
        chars = body.chars().count(),
        "a reply to the reporter was posted"
    );
    let comment = posted.map_err(CmdError::from)?;
    settle(&account, &repo, number);
    let url = web_url(poster, &comment.html_url);
    if resolved.target.same_issue {
        hub.changed(&account).await;
        return Ok(PostedReply {
            url,
            note: NoteOutcome::Skipped,
            note_error: None,
        });
    }
    let locale = crate::labels::orchestration(&state).map_or(Locale::En, |config| {
        config.forge_locale(
            &account,
            &repo,
            &format!("{}\n\n{}", thread.issue.title, thread.issue.body),
        )
    });
    let note = reply::post::note_body(locale, origin.reporter.as_deref(), &url, &body);
    let noted = async {
        let adapter = accounts.cmd_adapter(&internal)?;
        gitoodo_core::answer::post_comment(adapter.as_ref(), &repo, number, IssueKind::Issue, &note)
            .await
            .map_err(CmdError::from)
    }
    .await;
    hub.changed(&account).await;
    Ok(match noted {
        Ok(_) => PostedReply {
            url,
            note: NoteOutcome::Posted,
            note_error: None,
        },
        Err(err) => {
            tracing::warn!(
                event = "reply.note_failed",
                kind = err.kind(),
                "the reply is posted, the note on the internal issue failed"
            );
            PostedReply {
                url,
                note: NoteOutcome::Failed,
                note_error: Some(err.kind()),
            }
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn account(id: &str, kind: ForgeKind, base: &str, login: &str) -> AccountConfig {
        AccountConfig {
            id: id.into(),
            kind,
            label: id.into(),
            base_url: base.into(),
            login: login.into(),
        }
    }

    const PASTED: &str = "octo-reporter created an issue (acme/widget#164)\n\nKey lost.";

    #[test]
    fn a_mirrored_issue_posts_with_the_account_on_the_origin_forge_or_none() {
        let nas = account("nas", ForgeKind::Gitea, "http://forge.lan:3000", "alex");
        let gh = account("gh", ForgeKind::GitHub, "https://github.com", "alex-gh");
        let issue = IssueFacts {
            body: PASTED,
            author: "alex",
            url: "http://forge.lan:3000/team/widget/issues/2121",
        };
        let with = resolve(&[nas.clone(), gh], None, &nas, "team/widget", issue).unwrap();
        assert!(!with.target.same_issue);
        assert_eq!(with.target.poster.unwrap().account, "gh");
        assert_eq!(with.account.unwrap().1, "acme/widget");
        let without =
            resolve(std::slice::from_ref(&nas), None, &nas, "team/widget", issue).unwrap();
        assert!(without.target.poster.is_none());
        assert_eq!(
            without.target.origin.url,
            "https://github.com/acme/widget/issues/164"
        );
    }

    #[test]
    fn an_outside_issue_is_answered_in_place_with_its_own_account() {
        let gh = account("gh", ForgeKind::GitHub, "https://github.com", "alex-gh");
        let issue = IssueFacts {
            body: "Crash",
            author: "stranger",
            url: "https://github.com/acme/widget/issues/7",
        };
        let own = resolve(std::slice::from_ref(&gh), None, &gh, "acme/widget", issue).unwrap();
        assert!(own.target.same_issue);
        assert_eq!(own.account.unwrap().1, "acme/widget");
        let mine = IssueFacts {
            author: "alex-gh",
            ..issue
        };
        assert!(resolve(std::slice::from_ref(&gh), None, &gh, "acme/widget", mine).is_none());
    }

    #[test]
    fn an_e_mail_origin_has_no_poster_and_no_account() {
        let nas = account("nas", ForgeKind::Gitea, "http://forge.lan:3000", "alex");
        let issue = IssueFacts {
            body: "Extern gemeldet von Ana Lima <ana@example.org>.\nExtern: mailto:ana@example.org",
            author: "alex",
            url: "http://forge.lan:3000/team/widget/issues/9",
        };
        let mail = resolve(std::slice::from_ref(&nas), None, &nas, "team/widget", issue).unwrap();
        assert_eq!(mail.target.origin.found, Found::Email);
        assert!(mail.target.poster.is_none() && mail.account.is_none());
        assert!(!mail.target.same_issue);
    }

    #[test]
    fn the_internals_name_hosts_repositories_and_other_logins() {
        let nas = account("nas", ForgeKind::Gitea, "http://forge.lan:3000", "alex");
        let gh = account("gh", ForgeKind::GitHub, "https://github.com", "alex-gh");
        let origin = reply::parse_issue_url("https://github.com/acme/widget/issues/164").unwrap();
        let internals = internals(&[nas, gh], None, "team/widget", &origin, Some("alex-gh"));
        let out =
            internals.strip("see http://forge.lan:3000/team/widget/issues/1 by alex, team/widget");
        assert!(
            !out.contains("forge.lan") && !out.contains("team/widget"),
            "{out}"
        );
        assert!(!out.contains("alex,"), "{out}");
        assert_eq!(ssh_host("me@buildbox:22"), "buildbox");
    }
}
