//! Commands that act on the forge: answer a question card, post a free comment, close an issue,
//! read all comments of an issue. Errors use the same categories as the snapshot (`CmdError::kind`).

use crate::accounts::Accounts;
use crate::commands::AppState;
use crate::error::CmdError;
use crate::sync::{AnswerAction, AnswerEvent, AnswerState, SyncHub};
use gitoodo_core::answer::{self, Answer};
use gitoodo_core::answer_lock::AnsweredBy;
use gitoodo_core::forge::ForgeAdapter;
use gitoodo_core::human_task;
use gitoodo_core::logging::question;
use gitoodo_core::model::{Comment, IssueKind};
use gitoodo_core::orchestration::dispatch::lease::issue_key;
use gitoodo_core::store::AccountConfig;
use tauri::{AppHandle, Manager as _, State};
use time::OffsetDateTime;

pub(crate) fn adapter_of(
    accounts: &Accounts,
    state: &AppState,
    account: &str,
) -> Result<Box<dyn ForgeAdapter>, CmdError> {
    let config: AccountConfig = state
        .snapshot()
        .accounts
        .into_iter()
        .find(|a| a.id == account)
        .ok_or(CmdError::UnknownAccount)?;
    accounts.adapter(&config).map_err(CmdError::ForgeFailure)
}

/// Answers one question card of `repo#number` and refreshes the account's snapshot. `files`
/// (#2196) go to the forge with the answer and are linked in its note part, checked like the
/// files of a new task.
#[tauri::command]
#[expect(
    clippy::too_many_arguments,
    reason = "flat arguments are the webview calling convention"
)]
pub async fn answer_question(
    app: AppHandle,
    account: String,
    repo: String,
    number: u64,
    kind: IssueKind,
    block_id: String,
    answers: Vec<Answer>,
    free_text: Option<String>,
    files: Option<Vec<crate::labels::TaskFileArg>>,
) -> Result<Comment, CmdError> {
    let files = crate::labels::task_files(files.unwrap_or_default())?;
    // Refused before the question leaves the list: the check needs no forge.
    gitoodo_core::task_files::check(&files)?;
    let card = Card {
        account,
        repo,
        number,
        kind,
    };
    let comment = answer_card(
        &app,
        &card,
        &block_id,
        &answers,
        free_text.as_deref(),
        &files,
        AnsweredBy::Computer,
    )
    .await?;
    app.state::<SyncHub>().changed(&card.account).await;
    Ok(comment)
}

/// The answer marks the app holds now (#1873): a window that opens late hides what a phone or
/// another window answered before it listened to the `answered` event.
#[tauri::command]
pub fn get_answer_marks(hub: State<'_, SyncHub>) -> Vec<AnswerEvent> {
    hub.answer_marks()
}

/// The issue or pull request an answer goes to.
pub(crate) struct Card {
    pub account: String,
    pub repo: String,
    pub number: u64,
    pub kind: IssueKind,
}

/// Answers one question card, from the desktop's card or a paired phone (`crate::mobile`); `by`
/// names the client, `files` are the answer's files (#2196, none from a phone). The caller nudges the account's sync afterwards (`SyncHub::changed`).
///
/// One answer per item runs at a time (#1873): a second one waits for the first and is then
/// refused with [`CmdError::AlreadyAnswered`] while the first one's mark stands; one whose fresh
/// read of the comments finds this block answered by the account is refused too, and the item is
/// marked answered for every client. Every step is told to every window (`answered` event).
pub(crate) async fn answer_card(
    app: &AppHandle,
    card: &Card,
    block_id: &str,
    answers: &[Answer],
    free_text: Option<&str>,
    files: &[gitoodo_core::task_files::NewFile],
    by: AnsweredBy,
) -> Result<Comment, CmdError> {
    let accounts = app.state::<Accounts>();
    let state = app.state::<AppState>();
    let hub = app.state::<SyncHub>();
    let (account, repo, number, kind) = (
        card.account.as_str(),
        card.repo.as_str(),
        card.number,
        card.kind,
    );
    let issue = issue_key(account, repo, number);
    let _turn = hub.answer_locks.take(&issue).await;
    if let Some(first) = hub.answered_now(account, repo, number) {
        log_refused(&issue, block_id, &first);
        return Err(CmdError::AlreadyAnswered { by: first });
    }
    // The question leaves the counts the moment the user sends, not after the forge answered:
    // otherwise it can be answered twice meanwhile (#941). A failed post opens it again.
    let previous = hub.mark_answered(account, repo, number, OffsetDateTime::now_utc(), by.clone());
    hub.publish_answer(
        app,
        &hub.answer_event(account, repo, number, AnswerState::Sending, by.clone()),
    );
    let posted = async {
        let block = hub
            .block(account, repo, number, block_id)
            .ok_or_else(|| CmdError::InvalidAnswer("the question is no longer open".into()))?;
        let login = login_of(&state, account)?;
        let adapter = adapter_of(&accounts, &state, account)?;
        let _answering = crate::rating::answering(app);
        answer::answer_block_once(
            adapter.as_ref(),
            repo,
            number,
            kind,
            &block,
            answers,
            free_text,
            &login,
            files,
        )
        .await
        .inspect_err(|_| crate::rating::record_error(app))
        .map_err(CmdError::from)
    }
    .await;
    let posted = match posted {
        Ok(answer::Answered::Posted(comment)) => Ok(comment),
        Ok(answer::Answered::Already(found)) => {
            // Answered elsewhere already: it stays hidden everywhere, and the poll catches up.
            hub.mark_answered(account, repo, number, found.created_at, AnsweredBy::Forge);
            hub.publish_answer(
                app,
                &hub.answer_event(
                    account,
                    repo,
                    number,
                    AnswerState::Answered,
                    AnsweredBy::Forge,
                ),
            );
            hub.wake(account);
            log_refused(&issue, block_id, &AnsweredBy::Forge);
            return Err(CmdError::AlreadyAnswered {
                by: AnsweredBy::Forge,
            });
        }
        Err(err) => Err(err),
    };
    log_answer(
        &issue,
        block_id,
        answers.len(),
        gitoodo_core::note::chars(free_text),
        files.len(),
        &posted,
    );
    let comment = match posted {
        Ok(comment) => comment,
        Err(err) => {
            hub.restore_answered(account, repo, number, previous);
            hub.publish_answer(
                app,
                &hub.answer_event(account, repo, number, AnswerState::Failed, by),
            );
            return Err(err);
        }
    };
    crate::rating::record_answer(app);
    hub.mark_answered(account, repo, number, comment.created_at, by.clone());
    hub.publish_answer(
        app,
        &hub.answer_event(account, repo, number, AnswerState::Answered, by),
    );
    Ok(comment)
}

/// The login the account posts under: only its own answers can refuse a second one.
fn login_of(state: &AppState, account: &str) -> Result<String, CmdError> {
    state
        .snapshot()
        .accounts
        .into_iter()
        .find(|a| a.id == account)
        .map(|a| a.login)
        .ok_or(CmdError::UnknownAccount)
}

/// `question.answer_refused` (#1873): a second answer to the same question was not posted;
/// names where the first one came from, never a device name or the answer.
fn log_refused(issue: &str, question_id: &str, by: &AnsweredBy) {
    tracing::info!(
        event = question::ANSWER_REFUSED,
        component = "question",
        issue = %issue,
        question_id = %question_id,
        answered_via = by.via(),
        "answer refused: already answered"
    );
}

/// `question.answer_posted` / `question.answer_failed` (#749): the issue, the question's id, the
/// answer's comment id or the error category, the length of the note and the number of files
/// (#2196); never the answer, the note or a file name.
fn log_answer(
    issue: &str,
    question_id: &str,
    answers: usize,
    note_chars: usize,
    files: usize,
    posted: &Result<Comment, CmdError>,
) {
    match posted {
        Ok(comment) => tracing::info!(
            event = question::ANSWER_POSTED,
            component = "question",
            issue = %issue,
            question_id = %question_id,
            comment_id = comment.id,
            answers,
            has_note = note_chars > 0,
            note_chars,
            files,
            "answer posted"
        ),
        Err(err) => tracing::warn!(
            event = question::ANSWER_FAILED,
            component = "question",
            issue = %issue,
            question_id = %question_id,
            category = err.kind(),
            files,
            "answer not posted"
        ),
    }
}

/// Posts a free comment on `repo#number` and refreshes the account's snapshot.
#[tauri::command]
pub async fn post_comment(
    app: AppHandle,
    account: String,
    repo: String,
    number: u64,
    kind: IssueKind,
    body: String,
) -> Result<Comment, CmdError> {
    let card = Card {
        account,
        repo,
        number,
        kind,
    };
    let comment = comment_card(&app, &card, &body, AnsweredBy::Computer).await?;
    app.state::<SyncHub>().changed(&card.account).await;
    Ok(comment)
}

/// Posts a free comment, from the desktop or a paired phone (`crate::mobile`); `by` names the
/// client. The caller nudges the account's sync afterwards (`SyncHub::changed`).
pub(crate) async fn comment_card(
    app: &AppHandle,
    card: &Card,
    body: &str,
    by: AnsweredBy,
) -> Result<Comment, CmdError> {
    let accounts = app.state::<Accounts>();
    let state = app.state::<AppState>();
    let hub = app.state::<SyncHub>();
    let (account, repo, number, kind) = (
        card.account.as_str(),
        card.repo.as_str(),
        card.number,
        card.kind,
    );
    let adapter = adapter_of(&accounts, &state, account)?;
    let previous = hub.mark_answered(account, repo, number, OffsetDateTime::now_utc(), by.clone());
    hub.publish_answer(
        app,
        &hub.answer_event(account, repo, number, AnswerState::Sending, by.clone()),
    );
    let comment = match answer::post_comment(adapter.as_ref(), repo, number, kind, body).await {
        Ok(comment) => comment,
        Err(err) => {
            hub.restore_answered(account, repo, number, previous);
            hub.publish_answer(
                app,
                &hub.answer_event(account, repo, number, AnswerState::Failed, by),
            );
            return Err(err.into());
        }
    };
    // A free comment can answer a question too; its id links it to the classifier's lines.
    tracing::info!(
        event = question::COMMENT_POSTED,
        component = "question",
        issue = %issue_key(account, repo, number),
        comment_id = comment.id,
        "comment posted"
    );
    hub.mark_answered(account, repo, number, comment.created_at, by.clone());
    hub.publish_answer(
        app,
        &hub.answer_event(account, repo, number, AnswerState::Answered, by),
    );
    Ok(comment)
}

/// Closes `repo#number`, posting a non-empty `reason` as a comment first, and drops it from the
/// account's questions at once. Returns the reason comment, if one was posted.
#[tauri::command]
pub async fn close_issue(
    app: AppHandle,
    account: String,
    repo: String,
    number: u64,
    kind: IssueKind,
    reason: Option<String>,
) -> Result<Option<Comment>, CmdError> {
    let card = Card {
        account,
        repo,
        number,
        kind,
    };
    let comment = close_card(&app, &card, reason.as_deref(), AnsweredBy::Computer).await?;
    app.state::<SyncHub>().changed(&card.account).await;
    Ok(comment)
}

/// Closes a card's issue, from the desktop or a paired phone (#1876): it waits for an answer to
/// the same item that is running, and once closed the item leaves every client's list at once.
/// The caller nudges the account's sync afterwards (`SyncHub::changed`).
pub(crate) async fn close_card(
    app: &AppHandle,
    card: &Card,
    reason: Option<&str>,
    by: AnsweredBy,
) -> Result<Option<Comment>, CmdError> {
    let accounts = app.state::<Accounts>();
    let state = app.state::<AppState>();
    let hub = app.state::<SyncHub>();
    let _turn = hub
        .answer_locks
        .take(&issue_key(&card.account, &card.repo, card.number))
        .await;
    let adapter = adapter_of(&accounts, &state, &card.account)?;
    let comment =
        answer::close_issue(adapter.as_ref(), &card.repo, card.number, card.kind, reason).await?;
    hub.publish_done(
        app,
        &card.account,
        &card.repo,
        card.number,
        AnswerAction::Close,
        by,
    );
    Ok(comment)
}

/// Reopens `repo#number`, e.g. to undo a close from the Leitstand; the next sync brings it back.
#[tauri::command]
pub async fn reopen_issue(
    accounts: State<'_, Accounts>,
    state: State<'_, AppState>,
    hub: State<'_, SyncHub>,
    account: String,
    repo: String,
    number: u64,
    kind: IssueKind,
) -> Result<(), CmdError> {
    let adapter = adapter_of(&accounts, &state, &account)?;
    answer::reopen_issue(adapter.as_ref(), &repo, number, kind).await?;
    hub.changed(&account).await;
    Ok(())
}

/// `repo#number` with its whole comment thread for the repo page's item view (#492).
#[tauri::command]
pub async fn issue_thread(
    accounts: State<'_, Accounts>,
    state: State<'_, AppState>,
    account: String,
    repo: String,
    number: u64,
    kind: IssueKind,
) -> Result<answer::IssueThread, CmdError> {
    let adapter = adapter_of(&accounts, &state, &account)?;
    let base = base_of(&state, &account);
    let mut thread = answer::issue_thread(adapter.as_ref(), &repo, number, kind).await?;
    thread.issue.html_url = rewrite(thread.issue.html_url, &base);
    for comment in &mut thread.comments {
        comment.html_url = rewrite(std::mem::take(&mut comment.html_url), &base);
    }
    Ok(thread)
}

/// Page `page` (from 1) of the closed issues and pulls of `repo` (#492).
#[tauri::command]
pub async fn closed_items(
    accounts: State<'_, Accounts>,
    state: State<'_, AppState>,
    account: String,
    repo: String,
    page: u32,
) -> Result<gitoodo_core::model::IssuePage, CmdError> {
    let adapter = adapter_of(&accounts, &state, &account)?;
    let base = base_of(&state, &account);
    let mut items = answer::closed_items(adapter.as_ref(), &repo, page).await?;
    for closed in &mut items.items {
        closed.issue.html_url = rewrite(std::mem::take(&mut closed.issue.html_url), &base);
    }
    Ok(items)
}

/// The done issues of `repo` (#1458): at least `pages` forge pages, and with `since` (RFC 3339)
/// every page back to it. Read only on request, kept per repository for a few minutes
/// (`gitoodo_core::done`); an unreachable forge answers the older copy, marked stale.
#[tauri::command]
pub async fn done_issues(
    accounts: State<'_, Accounts>,
    state: State<'_, AppState>,
    cache: State<'_, gitoodo_core::done::DoneCache>,
    account: String,
    repo: String,
    pages: u32,
    since: Option<String>,
) -> Result<gitoodo_core::done::DoneList, CmdError> {
    let since = since.as_deref().and_then(|s| {
        OffsetDateTime::parse(s, &time::format_description::well_known::Rfc3339).ok()
    });
    let want = gitoodo_core::done::Want { pages, since };
    let adapter = adapter_of(&accounts, &state, &account)?;
    let base = base_of(&state, &account);
    let started = std::time::Instant::now();
    let result = gitoodo_core::done::load(adapter.as_ref(), &cache, &account, &repo, want).await;
    let duration_ms = u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX);
    let mut list = match result {
        Ok(list) => list,
        Err(err) => {
            let err = CmdError::from(err);
            tracing::warn!(
                event = "done.read_failed",
                repo = %repo,
                pages,
                category = err.kind(),
                error = %err,
                duration_ms,
                "done issues not read"
            );
            return Err(err);
        }
    };
    if list.stale {
        tracing::warn!(
            event = "done.read_failed",
            repo = %repo,
            pages,
            stale = true,
            duration_ms,
            "forge unreachable; older done issues shown"
        );
    } else {
        tracing::debug!(
            event = "done.read",
            repo = %repo,
            pages = list.pages,
            items = list.items.len(),
            more = list.more,
            duration_ms,
            "done issues read"
        );
    }
    for item in &mut list.items {
        item.html_url = rewrite(std::mem::take(&mut item.html_url), &base);
        if let Some(pull) = &mut item.pull {
            pull.html_url = rewrite(std::mem::take(&mut pull.html_url), &base);
        }
    }
    Ok(list)
}

/// The account's configured origin; forge-reported links are rewritten onto it.
fn base_of(state: &AppState, account: &str) -> String {
    state
        .snapshot()
        .accounts
        .into_iter()
        .find(|a| a.id == account)
        .map(|a| a.base_url)
        .unwrap_or_default()
}

fn rewrite(url: String, base: &str) -> String {
    gitoodo_core::forge::url::rewrite_origin(&url, base).unwrap_or(url)
}

/// All comments of `repo#number`, oldest first; context for the "Mit KI klären" prompt.
#[tauri::command]
pub async fn issue_comments(
    accounts: State<'_, Accounts>,
    state: State<'_, AppState>,
    account: String,
    repo: String,
    number: u64,
    kind: IssueKind,
) -> Result<Vec<Comment>, CmdError> {
    let adapter = adapter_of(&accounts, &state, &account)?;
    Ok(answer::issue_comments(adapter.as_ref(), &repo, number, kind).await?)
}

/// Ticks (or unticks) item `index` (text `text`) of the task list of `repo#number` on the forge
/// and shows the new body at once. Returns the new checklist.
#[tauri::command]
#[expect(
    clippy::too_many_arguments,
    reason = "flat arguments are the webview calling convention"
)]
pub async fn set_task_item(
    app: AppHandle,
    accounts: State<'_, Accounts>,
    state: State<'_, AppState>,
    hub: State<'_, SyncHub>,
    account: String,
    repo: String,
    number: u64,
    kind: IssueKind,
    index: usize,
    text: String,
    checked: bool,
) -> Result<Vec<human_task::ChecklistItem>, CmdError> {
    let adapter = adapter_of(&accounts, &state, &account)?;
    let body =
        human_task::set_item(adapter.as_ref(), &repo, number, kind, index, &text, checked).await?;
    hub.replace_body(&app, &account, &repo, number, &body);
    Ok(human_task::checklist(&body))
}

/// Finishes the task `repo#number` (done, optionally closed, or back to the orchestrator) with
/// `note` as the person's comment, and drops it from the list at once.
#[tauri::command]
#[expect(
    clippy::too_many_arguments,
    reason = "flat arguments are the webview calling convention"
)]
pub async fn finish_task(
    app: AppHandle,
    account: String,
    repo: String,
    number: u64,
    kind: IssueKind,
    note: String,
    finish: human_task::Finish,
    remark: Option<String>,
    remark_label: Option<String>,
) -> Result<Comment, CmdError> {
    let card = Card {
        account,
        repo,
        number,
        kind,
    };
    let text = human_task::TaskComment {
        lead: &note,
        note: remark.as_deref(),
        label: remark_label.as_deref().unwrap_or_default(),
    };
    let comment = finish_card(&app, &card, &text, finish, AnsweredBy::Computer).await?;
    app.state::<SyncHub>().changed(&card.account).await;
    Ok(comment)
}

/// Finishes a card's task, from the desktop or a paired phone (#1876), and takes it out of every
/// client's list at once. The caller nudges the account's sync afterwards.
pub(crate) async fn finish_card(
    app: &AppHandle,
    card: &Card,
    text: &human_task::TaskComment<'_>,
    finish: human_task::Finish,
    by: AnsweredBy,
) -> Result<Comment, CmdError> {
    let accounts = app.state::<Accounts>();
    let state = app.state::<AppState>();
    let hub = app.state::<SyncHub>();
    let profile = crate::labels::orchestration(&state)?.profile;
    let _turn = hub
        .answer_locks
        .take(&issue_key(&card.account, &card.repo, card.number))
        .await;
    let adapter = adapter_of(&accounts, &state, &card.account)?;
    let comment = human_task::finish(
        adapter.as_ref(),
        &profile,
        &card.repo,
        card.number,
        card.kind,
        text,
        finish,
    )
    .await?;
    let note_chars = gitoodo_core::note::chars(text.note);
    let (task, action) = match finish {
        human_task::Finish::Done { close: false } => ("done", AnswerAction::Done),
        human_task::Finish::Done { close: true } => ("done_closed", AnswerAction::Done),
        human_task::Finish::HandBack => ("hand_back", AnswerAction::HandBack),
    };
    tracing::info!(
        event = question::COMMENT_POSTED,
        component = "question",
        issue = %issue_key(&card.account, &card.repo, card.number),
        comment_id = comment.id,
        task,
        answered_via = by.via(),
        // Whether the person added a note and how long it is; never its text.
        has_note = note_chars > 0,
        note_chars,
        "task finished"
    );
    hub.publish_done(app, &card.account, &card.repo, card.number, action, by);
    Ok(comment)
}

/// Ticks (or unticks) one checklist item of a card's task from a paired phone (#1876), as
/// [`set_task_item`] does for the window. Returns the new checklist.
pub(crate) async fn tick_card(
    app: &AppHandle,
    card: &Card,
    index: usize,
    text: &str,
    checked: bool,
) -> Result<Vec<human_task::ChecklistItem>, CmdError> {
    let accounts = app.state::<Accounts>();
    let state = app.state::<AppState>();
    let hub = app.state::<SyncHub>();
    let adapter = adapter_of(&accounts, &state, &card.account)?;
    let body = human_task::set_item(
        adapter.as_ref(),
        &card.repo,
        card.number,
        card.kind,
        index,
        text,
        checked,
    )
    .await?;
    hub.replace_body(app, &card.account, &card.repo, card.number, &body);
    Ok(human_task::checklist(&body))
}
