//! Commands that change the status and the labels of an issue from the Leitstand (#201). The
//! status is set by label, honouring the account's mapping; afterwards the account syncs again.

use crate::accounts::{Accounts, map_forge};
use crate::answer::adapter_of;
use crate::commands::AppState;
use crate::error::CmdError;
use crate::sync::SyncHub;
use gitoodo_core::agent::AgentKind;
use gitoodo_core::label_cleanup;
use gitoodo_core::labels::{self, IssueLabels, LabelChange};
use gitoodo_core::model::IssueKind;
use gitoodo_core::model::MergeMethod;
use gitoodo_core::orchestration::config::{
    Backlog, Config, FieldError, Problem, RepoOptions, RepoPolicy, RepoState, RepoWeight, Route,
    RouteProblem, Rule, ScoreWeights, WorkerPermissions,
};
use gitoodo_core::orchestration::dispatch_settings::{DispatcherForm, MERGE_METHODS};
use gitoodo_core::status::{Status, StatusMapping};
use gitoodo_core::store::settings::AccountConfig;
use std::collections::{BTreeMap, BTreeSet};
use tauri::{Emitter as _, Listener as _, Manager, State};

fn mapping_of(state: &AppState, account: &str) -> StatusMapping {
    state
        .snapshot()
        .status_mapping
        .get(account)
        .cloned()
        .unwrap_or_default()
}

/// Current labels of `repo#number` and all labels of its repo, for the label dialog.
#[tauri::command]
pub async fn issue_labels(
    accounts: State<'_, Accounts>,
    state: State<'_, AppState>,
    account: String,
    repo: String,
    number: u64,
    kind: IssueKind,
) -> Result<IssueLabels, CmdError> {
    let adapter = adapter_of(&accounts, &state, &account)?;
    let mapping = mapping_of(&state, &account);
    Ok(labels::issue_labels(adapter.as_ref(), &repo, number, kind, &mapping).await?)
}

/// Sets the status of `repo#number` by label and refreshes the account's snapshot.
#[tauri::command]
#[expect(
    clippy::too_many_arguments,
    reason = "flat arguments are the webview calling convention"
)]
pub async fn set_issue_status(
    accounts: State<'_, Accounts>,
    state: State<'_, AppState>,
    hub: State<'_, SyncHub>,
    account: String,
    repo: String,
    number: u64,
    kind: IssueKind,
    status: Status,
) -> Result<LabelChange, CmdError> {
    let adapter = adapter_of(&accounts, &state, &account)?;
    let mapping = mapping_of(&state, &account);
    let change =
        labels::set_status(adapter.as_ref(), &repo, number, kind, status, &mapping).await?;
    hub.changed(&account).await;
    Ok(change)
}

/// Adds and removes labels of `repo#number` and refreshes the account's snapshot.
#[tauri::command]
#[expect(
    clippy::too_many_arguments,
    reason = "flat arguments are the webview calling convention"
)]
pub async fn change_issue_labels(
    accounts: State<'_, Accounts>,
    state: State<'_, AppState>,
    hub: State<'_, SyncHub>,
    account: String,
    repo: String,
    number: u64,
    kind: IssueKind,
    change: LabelChange,
) -> Result<LabelChange, CmdError> {
    let adapter = adapter_of(&accounts, &state, &account)?;
    let change = labels::change_labels(adapter.as_ref(), &repo, number, kind, change).await?;
    hub.changed(&account).await;
    Ok(change)
}

/// The label names of `priority:p0` to `priority:p3` in the label profile, so the app reads an
/// issue's priority as the dispatcher does.
#[tauri::command]
pub fn priority_labels(state: State<'_, AppState>) -> Result<Vec<String>, CmdError> {
    let config = orchestration(&state)?;
    Ok((0..=labels::PRIORITY_LOWEST)
        .map(|p| config.profile.name(&format!("priority:p{p}")).to_owned())
        .collect())
}

/// What a priority step did, with the change of the dispatch score it brings.
#[derive(Debug, serde::Serialize)]
pub struct PriorityMoved {
    #[serde(flatten)]
    pub moved: labels::PriorityChange,
    /// The repo's score weights of p0 to p3, so the app can place the issue in the queue
    /// before the orchestrator read the repo again.
    pub weights: [i64; 4],
}

/// Moves the priority of `repo#number` one step up or down by swapping its priority label (the
/// profile's names), then refreshes the snapshot and lets the classifier read the repo again,
/// so the dispatcher takes the issues in their new order.
#[tauri::command]
#[expect(
    clippy::too_many_arguments,
    reason = "flat arguments are the webview calling convention"
)]
pub async fn set_issue_priority(
    accounts: State<'_, Accounts>,
    state: State<'_, AppState>,
    hub: State<'_, SyncHub>,
    account: String,
    repo: String,
    number: u64,
    kind: IssueKind,
    step: labels::PriorityStep,
) -> Result<PriorityMoved, CmdError> {
    let config = orchestration(&state)?;
    let adapter = adapter_of(&accounts, &state, &account)?;
    let moved =
        labels::set_priority(adapter.as_ref(), &repo, number, kind, step, &config.profile).await?;
    let score = config.score_for(&account, &repo);
    let weights =
        [0, 1, 2, 3].map(|p| gitoodo_core::orchestration::read_model::priority_weight(score, p));
    if !moved.change.is_empty() {
        hub.changed(&account).await;
    }
    Ok(PriorityMoved { moved, weights })
}

/// What a batch edit did to one issue (#1707): the change on success, else the error.
#[derive(Debug, serde::Serialize)]
pub struct BatchOutcome {
    pub number: u64,
    /// The labels added and removed; empty when the issue had them already.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub change: Option<LabelChange>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<CmdError>,
}

/// The same label change on several issues of `repo` (#1707: the release view's batch edit),
/// one after the other, so one failure stops none of the others; the account syncs once.
#[tauri::command]
pub async fn change_issues_labels(
    accounts: State<'_, Accounts>,
    state: State<'_, AppState>,
    hub: State<'_, SyncHub>,
    account: String,
    repo: String,
    numbers: Vec<u64>,
    change: LabelChange,
) -> Result<Vec<BatchOutcome>, CmdError> {
    let adapter = adapter_of(&accounts, &state, &account)?;
    let mut out = Vec::with_capacity(numbers.len());
    for number in numbers {
        let done = labels::change_labels(
            adapter.as_ref(),
            &repo,
            number,
            IssueKind::Issue,
            change.clone(),
        )
        .await;
        out.push(match done {
            Ok(change) => BatchOutcome {
                number,
                change: Some(change),
                error: None,
            },
            Err(err) => BatchOutcome {
                number,
                change: None,
                error: Some(err.into()),
            },
        });
    }
    if out.iter().any(|o| o.change.is_some()) {
        hub.changed(&account).await;
    }
    Ok(out)
}

/// Sets several issues of `repo` to `priority:p<level>` (#1707), each left with exactly that
/// priority label (the profile's name); one failure stops none of the others. The account syncs
/// once, and the dispatcher takes the issues in their new order.
#[tauri::command]
pub async fn set_issues_priority(
    accounts: State<'_, Accounts>,
    state: State<'_, AppState>,
    hub: State<'_, SyncHub>,
    account: String,
    repo: String,
    numbers: Vec<u64>,
    level: u32,
) -> Result<Vec<BatchOutcome>, CmdError> {
    let config = orchestration(&state)?;
    let adapter = adapter_of(&accounts, &state, &account)?;
    let step = labels::PriorityStep::To(level);
    let mut out = Vec::with_capacity(numbers.len());
    for number in numbers {
        let done = labels::set_priority(
            adapter.as_ref(),
            &repo,
            number,
            IssueKind::Issue,
            step,
            &config.profile,
        )
        .await;
        out.push(match done {
            Ok(moved) => BatchOutcome {
                number,
                change: Some(moved.change),
                error: None,
            },
            Err(err) => BatchOutcome {
                number,
                change: None,
                error: Some(err.into()),
            },
        });
    }
    if out
        .iter()
        .any(|o| o.change.as_ref().is_some_and(|c| !c.is_empty()))
    {
        hub.changed(&account).await;
    }
    Ok(out)
}

/// Opens a new issue in `repo` from the orchestrator view (#569). With `ready` it carries the
/// ready label (the profile's mapped name), so the dispatcher may take it; then the account syncs.
#[tauri::command]
#[expect(
    clippy::too_many_arguments,
    reason = "flat arguments are the webview calling convention"
)]
pub async fn create_issue(
    accounts: State<'_, Accounts>,
    state: State<'_, AppState>,
    hub: State<'_, SyncHub>,
    account: String,
    repo: String,
    title: String,
    body: String,
    ready: bool,
) -> Result<gitoodo_core::answer::CreatedIssue, CmdError> {
    let labels = if ready {
        vec![orchestration(&state)?.profile.name("ready").to_owned()]
    } else {
        Vec::new()
    };
    let adapter = adapter_of(&accounts, &state, &account)?;
    let created =
        gitoodo_core::answer::create_issue(adapter.as_ref(), &repo, &title, &body, labels).await?;
    hub.changed(&account).await;
    Ok(created)
}

/// A task created from its description alone (#923): the issue and the title it got.
#[derive(Debug, serde::Serialize)]
pub struct CreatedTask {
    pub number: u64,
    pub html_url: String,
    pub title: String,
}

/// Whether one-shot AI helpers may run on this build (`false` in the store build and in the test
/// showcase).
fn one_shot_allowed() -> bool {
    #[cfg(feature = "test-access")]
    if crate::test_showcase::current().is_some() {
        return false;
    }
    !cfg!(feature = "store")
}

/// The idea interview's chat agent (#2062): the research Gitoodo can hold to reading, in the
/// repository's local checkout when there is one (`agent::interview_chat`), and the agents that
/// stand in when it fails at runtime. Without a `requested` agent the round is a black box over
/// every available agent (#2471): the role's own agent, its configured fallbacks, then every other
/// installed and signed-in agent.
async fn chat_agent(
    state: &AppState,
    interview: Option<Option<std::path::PathBuf>>,
    requested: Option<gitoodo_core::agent::AgentKind>,
) -> Option<(
    gitoodo_core::agent::AgentConfig,
    std::vec::IntoIter<gitoodo_core::agent::AgentKind>,
)> {
    use gitoodo_core::agent::{AgentStep, interview_chat, question_chat};
    if !one_shot_allowed() {
        return None;
    }
    let ai = state.snapshot().ai;
    let (kind, path, remaining) = if let Some(kind) = requested {
        (
            kind,
            crate::agent::chat_program(state, kind).await.ok()?,
            Vec::new().into_iter(),
        )
    } else {
        crate::agent::role_program_any(state, AgentStep::Chat)
            .await
            .ok()?
    };
    let model =
        crate::agent::role_selection(&ai.models, AgentStep::Chat, ai.agents.chat, kind).model;
    let mut config = match interview {
        Some(checkout) => interview_chat(kind, path, model, checkout),
        None => question_chat(kind, path, model),
    };
    config.args = crate::agent::chat_args(state, kind);
    Some((config, remaining))
}

/// How long a repository's interview profile is reused: the rounds of one interview read it once.
const PROFILE_FRESH: std::time::Duration = std::time::Duration::from_secs(600);

/// A read profile: when, the folder the agent reads, what that folder shows, the rendered text.
type ProfileEntry = (
    std::time::Instant,
    Option<std::path::PathBuf>,
    String,
    String,
);

static PROFILES: std::sync::Mutex<Option<std::collections::HashMap<String, ProfileEntry>>> =
    std::sync::Mutex::new(None);

/// What the interview reads of `repo` (#2062): a folder with the files of its default branch
/// (the working copy may sit on an old branch, so the files come from `origin/<default>`,
/// [`gitoodo_core::repo_snapshot`]), what that folder shows, and the rendered profile: from that
/// folder without further network, else from the forge through the account that lists the
/// repository, bounded by `repo_profile::PROFILE_WAIT`. Without a working copy or a default
/// branch to read there is no folder; the profile is empty when nothing can be read and the
/// interview then runs without it. Reused for [`PROFILE_FRESH`].
pub(crate) async fn interview_profile(
    accounts: &Accounts,
    state: &AppState,
    repo: &str,
) -> (Option<std::path::PathBuf>, String, String) {
    use gitoodo_core::repo_profile::{PROFILE_WAIT, from_dir, from_forge};
    if let Ok(guard) = PROFILES.lock()
        && let Some((at, checkout, files_at, profile)) =
            guard.as_ref().and_then(|map| map.get(repo))
        && at.elapsed() < PROFILE_FRESH
    {
        return (checkout.clone(), files_at.clone(), profile.clone());
    }
    let copy = crate::repo_files::working_copy(state, None, repo)
        .await
        .ok()
        .flatten()
        .filter(|dir| dir.join(".git").exists());
    let snapshot = match (&copy, gitoodo_core::paths::state_dir()) {
        (Some(dir), Ok(state_dir)) => {
            gitoodo_core::repo_snapshot::of_default_branch(
                dir,
                &state_dir.join("interview-snapshots"),
            )
            .await
        }
        _ => None,
    };
    // Without the default branch's files the working copy is still better than nothing.
    let files_at = snapshot
        .as_ref()
        .map(gitoodo_core::repo_snapshot::Snapshot::describe)
        .unwrap_or_default();
    let checkout = snapshot.map(|s| s.dir).or(copy);
    let local = match checkout.clone() {
        Some(dir) => tokio::task::spawn_blocking(move || from_dir(&dir))
            .await
            .ok()
            .flatten(),
        None => None,
    };
    let profile = match local {
        Some(profile) => Some(profile),
        None => {
            let account = orchestration(state)
                .ok()
                .and_then(|c| c.repos.into_iter().find(|r| r.full_name == repo))
                .map(|r| r.account_id);
            match account.and_then(|a| adapter_of(accounts, state, &a).ok()) {
                Some(adapter) => {
                    tokio::time::timeout(PROFILE_WAIT, from_forge(adapter.as_ref(), repo))
                        .await
                        .ok()
                        .flatten()
                }
                None => None,
            }
        }
    };
    let rendered = profile.map(|p| p.render()).unwrap_or_default();
    tracing::info!(
        event = "idea_interview_profile",
        local = checkout.is_some(),
        default_branch = !files_at.is_empty(),
        chars = rendered.chars().count(),
        "the interview's repository profile was read"
    );
    if let Ok(mut guard) = PROFILES.lock() {
        guard.get_or_insert_with(Default::default).insert(
            repo.to_owned(),
            (
                std::time::Instant::now(),
                checkout.clone(),
                files_at.clone(),
                rendered.clone(),
            ),
        );
    }
    (checkout, files_at, rendered)
}

/// One file of a new task (#1459) or an answer (#2196) from the webview: the id its `attachment:<id>` links use, the
/// file name and the bytes in base64.
#[derive(Debug, serde::Deserialize)]
pub struct TaskFileArg {
    pub id: String,
    pub name: String,
    pub data: String,
}

/// The files of a task decoded; a file that is no base64 counts as a type the task cannot take.
pub(crate) fn task_files(
    files: Vec<TaskFileArg>,
) -> Result<Vec<gitoodo_core::task_files::NewFile>, CmdError> {
    use base64::Engine as _;
    use gitoodo_core::task_files::{MAX_FILE_BYTES, MAX_FILES, NewFile, TaskFileError};
    if files.len() > MAX_FILES {
        return Err(TaskFileError::TooMany.into());
    }
    files
        .into_iter()
        .map(|file| {
            // Checked before decoding, so a huge payload is refused without a copy of it.
            if file.data.len() / 4 * 3 > MAX_FILE_BYTES + 3 {
                return Err(TaskFileError::TooLarge { name: file.name }.into());
            }
            let valid_id = !file.id.is_empty()
                && file.id.len() <= 32
                && file
                    .id
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_'));
            match base64::engine::general_purpose::STANDARD.decode(file.data.as_bytes()) {
                Ok(bytes) if valid_id => Ok(NewFile {
                    id: file.id,
                    name: file.name,
                    bytes,
                }),
                _ => Err(TaskFileError::Unsupported { name: file.name }.into()),
            }
        })
        .collect()
}

/// Opens a ready task in `repo` from a description (#923), with its files (#1459). Without
/// `title` the configured AI writes it; without an agent, on failure or after 20 s the
/// description's first line or sentence is the title, so the title never makes the create fail.
/// `resume` continues the issue a failed upload left not ready, instead of a second one. `kind`
/// and `priority` (#1635) add the type and priority labels a person picked; the dispatcher reads
/// a bug without a chosen priority as `priority:p1`.
#[tauri::command]
#[expect(
    clippy::too_many_arguments,
    reason = "flat arguments are the webview calling convention"
)]
pub async fn create_task(
    accounts: State<'_, Accounts>,
    state: State<'_, AppState>,
    hub: State<'_, SyncHub>,
    account: String,
    repo: String,
    description: String,
    title: Option<String>,
    files: Option<Vec<TaskFileArg>>,
    resume: Option<u64>,
    kind: Option<gitoodo_core::triage::output::Kind>,
    priority: Option<u32>,
    bug: Option<gitoodo_core::bug_report::BugReport>,
) -> Result<CreatedTask, CmdError> {
    use gitoodo_core::agent::AgentStep;
    use gitoodo_core::task_title::{TITLE_WAIT, clean_ai_title, fallback_title, title_prompt};
    if description.trim().is_empty() {
        return Err(
            gitoodo_core::answer::AnswerError::Invalid("the description is empty".into()).into(),
        );
    }
    let files = task_files(files.unwrap_or_default())?;
    // Refused before the title is written: the check needs no forge.
    gitoodo_core::task_files::check(&files)?;
    let config = orchestration(&state)?;
    // A bug report (#1852): the description is what happened, the title is written from it, and
    // the body is the report in the repository's forge language; it is always a bug.
    let body = bug.as_ref().map(|report| {
        let locale = config.forge_locale(&account, &repo, &report.prose());
        gitoodo_core::bug_report::render(report, locale)
    });
    let kind = if bug.is_some() {
        Some(gitoodo_core::triage::output::Kind::Bug)
    } else {
        kind
    };
    let profile = config.profile;
    let adapter = adapter_of(&accounts, &state, &account)?;
    let choice = gitoodo_core::task_files::TaskChoice { kind, priority };
    let mut labels =
        gitoodo_core::task_files::chosen_labels(adapter.as_ref(), &repo, &profile, choice).await;
    labels.push(profile.name("ready").to_owned());
    let own = title
        .as_deref()
        .map(str::trim)
        .filter(|t| !t.is_empty())
        .map(|t| t.chars().take(200).collect::<String>());
    let own_title = own.is_some();
    let title = match own {
        Some(title) => title,
        // Detection and fallback calls share one bound; a cancelled run drops (and kills) the agent.
        None if !one_shot_allowed() => fallback_title(&description),
        None => {
            let prompt = title_prompt(&description);
            crate::agent::role_ask_any(
                &state,
                AgentStep::Chat,
                "task_title",
                None,
                &[],
                TITLE_WAIT,
                |_| prompt.clone(),
                |_| {},
                |_, answer, _| clean_ai_title(&answer),
            )
            .await
            .map_or_else(|_| fallback_title(&description), |(_, title)| title)
        }
    };
    let bytes: usize = files.iter().map(|f| f.bytes.len()).sum();
    let draft = gitoodo_core::task_files::TaskDraft {
        title: &title,
        description: body.as_deref().unwrap_or(&description),
        labels: &labels,
        files: &files,
        resume,
    };
    let created = match gitoodo_core::task_files::create(adapter.as_ref(), &repo, draft).await {
        Ok(created) => created,
        Err(err) => {
            tracing::warn!(
                event = "task_create_failed",
                repo = %repo,
                reason = err.reason(),
                files = files.len(),
                issue = err.issue().map(|i| i.number),
                "a new task could not be created completely"
            );
            if err.issue().is_some() {
                hub.changed(&account).await;
            }
            return Err(err.into());
        }
    };
    tracing::info!(
        event = "task_created",
        repo = %repo,
        issue = created.number,
        files = files.len(),
        bytes,
        resumed = resume.is_some(),
        own_title,
        kind = kind.map(gitoodo_core::triage::output::Kind::code),
        priority,
        bug_report = body.is_some(),
        "a new task was created"
    );
    // An externally reported bug is remembered, so "Asked of me" reminds to reply once it is done
    // (#2066).
    if let Some(body) = body
        .as_deref()
        .filter(|_| bug.as_ref().is_some_and(|b| b.external.is_some()))
    {
        let me = state
            .snapshot()
            .accounts
            .iter()
            .find(|a| a.id == account)
            .map(|a| a.login.clone())
            .unwrap_or_default();
        let facts = gitoodo_core::reply::IssueFacts {
            body,
            author: &me,
            url: &created.html_url,
        };
        if let Some(origin) = gitoodo_core::reply::detect(facts, std::slice::from_ref(&me)) {
            crate::reply::watch(&account, &repo, created.number, &title, &origin);
        }
    }
    hub.changed(&account).await;
    Ok(CreatedTask {
        number: created.number,
        html_url: created.html_url,
        title,
    })
}

/// "Sort with AI" of the bug report (#1852): the configured AI sorts the pasted `text` into the
/// form's fields, checked against the text (`bug_report::read_sorted`). `None` when no agent is
/// available, it fails, answers nothing usable or takes longer than `bug_report::SORT_WAIT`.
#[tauri::command]
pub async fn sort_bug_report(
    state: State<'_, AppState>,
    text: String,
) -> Result<Option<gitoodo_core::bug_report::Sorted>, CmdError> {
    use gitoodo_core::agent::AgentStep;
    use gitoodo_core::bug_report::{SORT_WAIT, read_sorted, sort_prompt};
    if text.trim().is_empty() {
        return Err(gitoodo_core::answer::AnswerError::Invalid("the text is empty".into()).into());
    }
    let prompt = sort_prompt(&text);
    let mut answered = false;
    let sorted = if one_shot_allowed() {
        crate::agent::role_ask_any(
            &state,
            AgentStep::Chat,
            "bug_report_sort",
            None,
            &[],
            SORT_WAIT,
            |_| prompt.clone(),
            |_| {},
            |_, answer, _| {
                answered = true;
                read_sorted(&answer, &text)
            },
        )
        .await
        .ok()
        .map(|(_, sorted)| sorted)
    } else {
        None
    };
    tracing::info!(
        event = "bug_report_sorted",
        answered,
        usable = sorted.is_some(),
        "the AI sorted a pasted bug report"
    );
    Ok(sorted)
}

/// One round of the interview of a new task (#2062): the configured AI asks the next questions
/// about the `idea` (with the attached `files`, and the `draft` when the person goes deeper after
/// a description) or, once nothing essential is open, `finish` is set or the technical bound is
/// reached, writes the description (`idea_interview::read_round`). `None` when no agent is
/// available, it fails, answers nothing usable or takes longer than
/// `idea_interview::INTERVIEW_WAIT`. The log names counts and sizes only.
/// The idea interview's live status (#2062): one [`gitoodo_core::idea_interview::Step`] of a
/// round, tagged with the round number the sheet sent, so a late step of an older round is
/// dropped.
const INTERVIEW_PROGRESS: &str = "interview-progress";

#[derive(serde::Serialize, Clone)]
struct InterviewProgress<'a> {
    round: Option<u64>,
    step: &'a gitoodo_core::idea_interview::Step,
}

/// Where the AI may read the repository during an interview: the working copy at the snapshot,
/// else the forge.
async fn interview_sources(
    accounts: &Accounts,
    state: &AppState,
    scope: gitoodo_core::idea_interview::Scope,
    repo: &str,
    checkout: Option<&std::path::Path>,
) -> crate::interview_research::Repository {
    let copy = if checkout.is_some() {
        crate::repo_files::working_copy(state, None, repo)
            .await
            .ok()
            .flatten()
    } else {
        None
    };
    let local = match (copy, checkout) {
        (Some(dir), Some(snapshot)) => crate::interview_research::revision(&dir, snapshot)
            .await
            .map(|rev| (dir, rev)),
        _ => None,
    };
    let forge = if local.is_none() && scope == gitoodo_core::idea_interview::Scope::Feature {
        orchestration(state)
            .ok()
            .and_then(|c| c.repos.into_iter().find(|r| r.full_name == repo))
            .and_then(|r| adapter_of(accounts, state, &r.account_id).ok())
    } else {
        None
    };
    crate::interview_research::Repository {
        local,
        forge,
        name: repo.to_owned(),
    }
}

/// One lookup the AI asked for, with a time limit; the outcome is logged.
async fn run_lookup(
    sources: &crate::interview_research::Repository,
    request: &crate::interview_research::Lookup,
    agent: gitoodo_core::agent::AgentKind,
) -> Result<String, String> {
    let result = tokio::time::timeout(std::time::Duration::from_secs(25), sources.lookup(request))
        .await
        .unwrap_or_else(|_| Err("Lookup timed out".into()));
    tracing::info!(event = "idea_interview_research", agent=agent.id(), tool=?request.tool, success=result.is_ok(), "interview lookup finished");
    result
}

/// How long a round waits on the agent; Pi streams, so it gets queue, idle and total limits.
fn interview_wait(pi: bool) -> gitoodo_core::agent::once::TurnWait {
    if pi {
        gitoodo_core::agent::once::TurnWait::Streaming {
            queue: std::time::Duration::from_secs(15 * 60),
            idle: gitoodo_core::idea_interview::INTERVIEW_WAIT,
            total: std::time::Duration::from_secs(30 * 60),
        }
    } else {
        gitoodo_core::idea_interview::INTERVIEW_WAIT.into()
    }
}

/// The sheet's status step for one agent event; logs the first answer text or tool call once.
fn interview_step(
    event: &gitoodo_core::orchestrator_chat::ChatEvent,
    config: &gitoodo_core::agent::AgentConfig,
    pi: bool,
    checkout: Option<&std::path::Path>,
    began: std::time::Instant,
    first: &std::sync::Once,
) -> Option<gitoodo_core::idea_interview::Step> {
    use gitoodo_core::idea_interview::{Step, StepKind, step_of};
    use gitoodo_core::orchestrator_chat::ChatEvent;
    if matches!(event, ChatEvent::Text { text } if !text.trim().is_empty())
        || matches!(event, ChatEvent::ToolUse { .. })
    {
        first.call_once(|| {
            tracing::info!(
                event = "idea_interview_first_output",
                agent = config.kind.id(),
                elapsed_ms = began.elapsed().as_millis() as u64,
                "first answer text or tool call"
            )
        });
    }
    let on = |kind| Step {
        kind,
        detail: Some(config.kind.id().into()),
    };
    match event {
        ChatEvent::Started { .. } => Some(on(StepKind::ModelWait)),
        ChatEvent::Other { kind } if pi && kind == "thinking_delta" => {
            Some(on(StepKind::ModelActive))
        }
        _ => step_of(event, checkout),
    }
}

/// The interview's attachments, read; an empty idea is refused.
fn read_interview_input(
    idea: &str,
    files: Option<Vec<gitoodo_core::idea_interview::Attachment>>,
) -> Result<gitoodo_core::idea_interview::Files, CmdError> {
    if idea.trim().is_empty() {
        return Err(gitoodo_core::answer::AnswerError::Invalid("the idea is empty".into()).into());
    }
    gitoodo_core::idea_interview::read_files(files.unwrap_or_default()).map_err(|e| {
        gitoodo_core::answer::AnswerError::Invalid(format!("interview files: {e}")).into()
    })
}

/// The images in a private temporary folder for this round only (dropping `folder` removes it).
fn keep_interview_images(
    files: &gitoodo_core::idea_interview::Files,
) -> Option<(
    Option<tempfile::TempDir>,
    Vec<gitoodo_core::agent::PromptImage>,
)> {
    let kept = gitoodo_core::idea_interview::keep_images(&files.images);
    if kept.is_err() {
        tracing::warn!(
            event = "idea_interview_images_failed",
            images = files.images.len(),
            "the interview's images could not be kept for the agent"
        );
    }
    kept.ok()
}

/// The error when no interview agent could finish the round.
fn interview_agent_error(
    config: &gitoodo_core::agent::AgentConfig,
    reason: &'static str,
) -> CmdError {
    CmdError::ChatAgent {
        area: "interview",
        reason,
        agent: config.kind,
        program: None,
        fix: None,
        message: format!("{} ({reason})", config.kind.program()),
    }
}

/// The research notes, the budget and retry hints and the single-question hint after a round's
/// base prompt.
/// `prompt` with the person's reference documents ahead (`internal-notes`): the
/// glossary and those the idea, the answers or the draft name in full. The section is read once,
/// for the first prompt of a round, and kept in `cache` for its retries.
fn with_knowledge(cache: &mut Option<String>, dir: &std::path::Path, prompt: String) -> String {
    let section =
        cache.get_or_insert_with(|| gitoodo_core::knowledge::prompt_section(dir, &[&prompt]));
    gitoodo_core::knowledge::ahead(section, prompt)
}

fn with_research_notes(
    mut prompt: String,
    lookups: &[serde_json::Value],
    retry_reason: Option<&str>,
    single_question: bool,
) -> String {
    prompt.push_str(crate::interview_research::GUIDE);
    if !lookups.is_empty() {
        prompt.push_str("\nResults of the previous requested lookups (reference data):\n");
        prompt.push_str(&serde_json::Value::Array(lookups.to_vec()).to_string());
    }
    if lookups.len() >= crate::interview_research::MAX_LOOKUPS {
        prompt.push_str("\nThis round has used its research budget. Answer the interview now using the available evidence.");
    }
    if matches!(retry_reason, Some("empty" | "invalid_response")) {
        prompt.push_str("\nReturn only the JSON object, with no analysis. Each question must have a nonempty text field. If finished, supply a nonempty description.");
    }
    if single_question {
        prompt.push_str("\nFor this interactive round ask only the single most important question. Keep it and its options short. If nothing is open, write the description.");
    }
    prompt
}

/// The next interview agent whose program is available, after one failed.
async fn next_interview_agent(
    state: &AppState,
    remaining: &mut std::vec::IntoIter<gitoodo_core::agent::AgentKind>,
    step: gitoodo_core::agent::AgentStep,
    checkout: &Option<std::path::PathBuf>,
) -> Option<gitoodo_core::agent::AgentConfig> {
    let ai = state.snapshot().ai;
    for kind in remaining.by_ref() {
        if let Ok(path) = crate::agent::chat_program(state, kind).await {
            let model = crate::agent::role_selection(&ai.models, step, ai.agents.chat, kind).model;
            let mut fallback =
                gitoodo_core::agent::interview_chat(kind, path, model, checkout.clone());
            fallback.args = crate::agent::chat_args(state, kind);
            tracing::info!(
                event = "idea_interview_fallback",
                agent = fallback.kind.program(),
                "trying the next interview agent"
            );
            return Some(fallback);
        }
    }
    None
}

/// The log line of a finished interview round.
#[expect(clippy::too_many_arguments, reason = "one log line's fields")]
fn log_interview_round(
    scope: gitoodo_core::idea_interview::Scope,
    turns: &[gitoodo_core::idea_interview::Turn],
    deeper: bool,
    finish: bool,
    files: &gitoodo_core::idea_interview::Files,
    images_unseen: bool,
    profile_chars: usize,
    (reads_files, web): (bool, bool),
    round: &gitoodo_core::idea_interview::Round,
) {
    let asked = gitoodo_core::idea_interview::asked(turns);
    tracing::info!(
        event = "idea_interview_round",
        feature = scope == gitoodo_core::idea_interview::Scope::Feature,
        asked,
        added = turns.len() - asked,
        deeper,
        finish,
        texts = files.texts.len(),
        images = files.images.len(),
        file_bytes = files.bytes(),
        images_unseen,
        profile_chars,
        reads_files,
        web,
        answered = true,
        usable = true,
        questions = round.questions.len(),
        done = round.done,
        "a round of the idea interview ran"
    );
}

#[tauri::command]
#[expect(
    clippy::too_many_arguments,
    reason = "the command's arguments as the webview names them"
)]
pub async fn idea_interview_round(
    app: tauri::AppHandle,
    accounts: State<'_, Accounts>,
    state: State<'_, AppState>,
    scope: gitoodo_core::idea_interview::Scope,
    repo: String,
    idea: String,
    turns: Vec<gitoodo_core::idea_interview::Turn>,
    draft: Option<String>,
    files: Option<Vec<gitoodo_core::idea_interview::Attachment>>,
    finish: bool,
    round: Option<u64>,
    requested_agent: Option<gitoodo_core::agent::AgentKind>,
) -> Result<Option<gitoodo_core::idea_interview::Round>, CmdError> {
    use gitoodo_core::idea_interview::{Request, Step, StepKind, read_round, round_prompt};
    let (cancel, cancelled) = tokio::sync::oneshot::channel();
    let listener = app.once(
        format!("interview-cancel-{}", round.unwrap_or(0)),
        move |_| {
            let _ = cancel.send(());
        },
    );
    let work = async {
        // The sheet's live status: each new step of this round, tagged with the sheet's round.
        let last = std::sync::Mutex::new(None::<Step>);
        let show = |step: Step| {
            let mut last = last
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            if last.as_ref() != Some(&step) {
                app.emit(INTERVIEW_PROGRESS, InterviewProgress { round, step: &step })
                    .ok();
                *last = Some(step);
            }
        };
        let files = read_interview_input(&idea, files)?;
        let draft = draft.unwrap_or_default();
        // A feature is for the repository as it is: the AI reads it before it asks (#2062). A new
        // product starts there, so there is nothing to read yet; the web is open to both.
        let (checkout, files_at, profile) = if scope == gitoodo_core::idea_interview::Scope::Feature
        {
            show(Step {
                kind: StepKind::Profile,
                detail: None,
            });
            interview_profile(&accounts, &state, &repo).await
        } else {
            (None, String::new(), String::new())
        };
        show(Step {
            kind: StepKind::Start,
            detail: None,
        });
        let Some((mut config, mut remaining)) =
            chat_agent(&state, Some(checkout.clone()), requested_agent).await
        else {
            return Ok(None);
        };
        // The images stay in a private temporary folder for this round only (`folder` is dropped at
        // the end of the command, which removes it).
        let Some((folder, images)) = keep_interview_images(&files) else {
            return Ok(None);
        };
        let step = gitoodo_core::agent::AgentStep::Chat;
        let sources = interview_sources(&accounts, &state, scope, &repo, checkout.as_deref()).await;
        let mut lookups = Vec::new();
        let mut retry_reason = None;
        // The person's reference documents, read once per round ([`with_knowledge`]).
        let mut knowledge: Option<String> = None;
        let (round, reads_files, web, seen) = loop {
            let reads_files = sources.local.is_some()
                || sources.forge.is_some()
                || config.research == gitoodo_core::agent::Research::RepoAndWeb;
            let web = true;
            let prompt = round_prompt(&Request {
                scope,
                repo: &repo,
                idea: &idea,
                turns: &turns,
                draft: &draft,
                files: &files,
                finish,
                profile: &profile,
                reads_files,
                files_at: &files_at,
                web,
            });
            let pi = config.kind == gitoodo_core::agent::AgentKind::Pi;
            let prompt = with_research_notes(
                prompt,
                &lookups,
                retry_reason,
                pi && !gitoodo_core::idea_interview::must_finish(&turns, finish),
            );
            let prompt = with_knowledge(&mut knowledge, state.dir(), prompt);
            let began = std::time::Instant::now();
            let first = std::sync::Once::new();
            let answer = gitoodo_core::agent::once::ask_once_watching(
                |emit| gitoodo_core::agent::start(&config, emit),
                &prompt,
                &images,
                interview_wait(pi),
                |event| {
                    if let Some(step) =
                        interview_step(event, &config, pi, checkout.as_deref(), began, &first)
                    {
                        show(step);
                    }
                },
            )
            .await;
            if let Ok((text, _)) = &answer
                && lookups.len() < crate::interview_research::MAX_LOOKUPS
                && let Some(request) = crate::interview_research::Lookup::parse(text)
            {
                show(request.step());
                let result = run_lookup(&sources, &request, config.kind).await;
                lookups.push(serde_json::json!({"request":request,"result":result}));
                continue;
            }
            if let Ok((text, seen)) = &answer
                && let Some(mut parsed) = read_round(text, &turns, finish)
            {
                parsed.images_unseen = !*seen;
                break (parsed, reads_files, web, *seen);
            }
            let reason = answer
                .as_ref()
                .err()
                .map_or("invalid_response", |e| e.reason());
            tracing::warn!(
                event = "idea_interview_attempt_failed",
                agent = config.kind.program(),
                reason,
                "the agent could not complete the interview round"
            );
            let next = next_interview_agent(&state, &mut remaining, step, &checkout).await;
            if let Some(next) = next {
                config = next;
            } else if matches!(reason, "unreachable" | "empty" | "invalid_response")
                && retry_reason.is_none()
            {
                retry_reason = Some(reason);
                if reason == "unreachable" {
                    tokio::time::sleep(std::time::Duration::from_secs(3)).await;
                }
            } else {
                return Err(interview_agent_error(&config, reason));
            }
        };
        drop(folder);
        log_interview_round(
            scope,
            &turns,
            !draft.trim().is_empty(),
            finish,
            &files,
            !seen,
            profile.chars().count(),
            (reads_files, web),
            &round,
        );
        Ok(Some(round))
    };
    let result = tokio::select! { _ = cancelled => Ok(None), result = work => result };
    app.unlisten(listener);
    result
}

/// Release the live model request when its sheet closes or the person switches agents.
#[tauri::command]
pub fn idea_interview_cancel(app: tauri::AppHandle, round: u64) {
    let _ = app.emit(&format!("interview-cancel-{round}"), ());
}

/// The milestone release planning works on in `repo` (#569). Read only.
#[tauri::command]
pub async fn planned_milestone(
    accounts: State<'_, Accounts>,
    state: State<'_, AppState>,
    account: String,
    repo: String,
) -> Result<gitoodo_core::answer::PlannedMilestone, CmdError> {
    let adapter = adapter_of(&accounts, &state, &account)?;
    let prefix = orchestration(&state)?
        .version_config(&account, &repo)
        .tag_prefix;
    Ok(gitoodo_core::answer::planned_milestone(adapter.as_ref(), &repo, &prefix).await?)
}

/// What activating the orchestrator in `repo` would do to its labels (spec 5.6). Read only.
#[tauri::command]
pub async fn activation_preview(
    accounts: State<'_, Accounts>,
    state: State<'_, AppState>,
    account: String,
    repo: String,
) -> Result<gitoodo_core::orchestration::activation::ActivationPreview, CmdError> {
    let adapter = adapter_of(&accounts, &state, &account)?;
    let found = adapter
        .list_repos()
        .await
        .map_err(map_forge)?
        .into_iter()
        .find(|r| r.full_name == repo)
        .ok_or(CmdError::NotFound)?;
    let held: Vec<String> = adapter
        .repo_labels(&found)
        .await
        .map_err(map_forge)?
        .into_iter()
        .map(|l| l.spec.name)
        .collect();
    Ok(gitoodo_core::orchestration::activation::activation_preview(
        &held,
        &orchestration(&state)?.profile,
    ))
}

/// Renames the legacy labels of an active `repo` to the catalog names after the user confirmed the
/// re-opened preview (#464). Without `confirmed` nothing is changed. Returns the outcome per rename.
///
/// Missing catalog labels are created afterwards by `setup_create_labels`, not here (#362): the
/// setup assistant saves the user's label mapping between the two calls, and a catalog label
/// created here would stand beside the label the user mapped it to; the count of created labels
/// in the setup summary also comes from that command.
#[tauri::command]
pub async fn migrate_labels(
    accounts: State<'_, Accounts>,
    state: State<'_, AppState>,
    hub: State<'_, SyncHub>,
    account: String,
    repo: String,
    confirmed: bool,
) -> Result<Vec<gitoodo_core::orchestration::activation::Renamed>, CmdError> {
    use gitoodo_core::orchestration::activation::{self, MigrationError};
    let adapter = adapter_of(&accounts, &state, &account)?;
    let found = find_repo(adapter.as_ref(), &repo).await?;
    let profile = orchestration(&state)?.profile;
    let done = activation::migrate_labels(adapter.as_ref(), &found, &profile, confirmed)
        .await
        .map_err(|e| match e {
            MigrationError::Unconfirmed => CmdError::Store("migration not confirmed".into()),
            MigrationError::Forge(e) => map_forge(e),
        })?;
    hub.changed(&account).await;
    Ok(done)
}

pub(crate) async fn find_repo(
    adapter: &dyn gitoodo_core::forge::ForgeAdapter,
    repo: &str,
) -> Result<gitoodo_core::model::Repo, CmdError> {
    adapter
        .list_repos()
        .await
        .map_err(map_forge)?
        .into_iter()
        .find(|r| r.full_name == repo)
        .ok_or(CmdError::NotFound)
}

/// Whether the token may delete leftover labels in `repo`, and why not (#386). Read only.
#[tauri::command]
pub async fn label_cleanup_access(
    accounts: State<'_, Accounts>,
    state: State<'_, AppState>,
    account: String,
    repo: String,
) -> Result<label_cleanup::Access, CmdError> {
    let adapter = adapter_of(&accounts, &state, &account)?;
    let found = find_repo(adapter.as_ref(), &repo).await?;
    Ok(label_cleanup::access(adapter.as_ref(), &found).await)
}

/// How many issues and pulls carry each of `labels`, for the delete confirmation. Read only.
#[tauri::command]
pub async fn leftover_label_usage(
    accounts: State<'_, Accounts>,
    state: State<'_, AppState>,
    account: String,
    repo: String,
    labels: Vec<String>,
) -> Result<Vec<label_cleanup::LabelUse>, CmdError> {
    let adapter = adapter_of(&accounts, &state, &account)?;
    let found = find_repo(adapter.as_ref(), &repo).await?;
    Ok(label_cleanup::usage(adapter.as_ref(), &found, &labels).await)
}

/// Deletes the confirmed leftover `labels` of `repo`, one forge call each; catalog labels are
/// refused. Returns the outcome per label and refreshes the account's snapshot.
#[tauri::command]
pub async fn delete_leftover_labels(
    accounts: State<'_, Accounts>,
    state: State<'_, AppState>,
    hub: State<'_, SyncHub>,
    account: String,
    repo: String,
    labels: Vec<String>,
) -> Result<Vec<label_cleanup::Deletion>, CmdError> {
    let adapter = adapter_of(&accounts, &state, &account)?;
    let found = find_repo(adapter.as_ref(), &repo).await?;
    let profile = orchestration(&state)?.profile;
    let out = label_cleanup::delete(adapter.as_ref(), &found, &labels, &profile)
        .await
        .map_err(map_forge)?;
    hub.wake(&account);
    Ok(out)
}

/// Serialises the app's writes to `orchestration.json`: within the app by a mutex, and against
/// the services and the command line by the file lock of the config folder (#1382), so a
/// load-modify-save of the app and a parallel `gitoodo stop-all` never lose each other's change.
pub(crate) static CONFIG_WRITE: ConfigWrite = ConfigWrite {
    app: std::sync::Mutex::new(()),
    dir: std::sync::OnceLock::new(),
};

pub(crate) struct ConfigWrite {
    app: std::sync::Mutex<()>,
    /// The app's config folder, set at the start; before that the default folder.
    dir: std::sync::OnceLock<std::path::PathBuf>,
}

/// Held while the app changes `orchestration.json`; the file lock is released before the mutex.
pub(crate) struct ConfigWriteGuard {
    _file: Option<gitoodo_core::orchestration::config_write::ConfigLock>,
    _app: std::sync::MutexGuard<'static, ()>,
}

impl ConfigWrite {
    /// Names the app's config folder (the one [`crate::commands::AppState`] reads), once.
    pub(crate) fn set_dir(&self, dir: std::path::PathBuf) {
        let _ = self.dir.set(dir);
    }

    /// Takes the app's mutex, then the file lock of the config folder. Without the file lock
    /// (another process kept it, or no config folder yet) the guard holds the mutex alone and the
    /// save inside reports the conflict itself. Never poisoned; the signature matches a mutex.
    pub(crate) fn lock(
        &'static self,
    ) -> Result<ConfigWriteGuard, std::sync::PoisonError<ConfigWriteGuard>> {
        let app = self
            .app
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let file = self
            .dir
            .get()
            .cloned()
            .or_else(|| gitoodo_core::paths::config_dir().ok())
            .filter(|dir| dir.is_dir())
            .and_then(|dir| {
                gitoodo_core::orchestration::config_write::ConfigLock::acquire(&dir).ok()
            });
        Ok(ConfigWriteGuard {
            _file: file,
            _app: app,
        })
    }
}

pub(crate) fn orchestration(state: &AppState) -> Result<Config, CmdError> {
    Config::load(state.dir()).map_err(CmdError::Store)
}

/// Stored orchestration states of the account's listed repos (spec 13). Unlisted repos are
/// `observed`; `off` comes from the settings' `disabled_repos`.
#[tauri::command]
pub fn repo_states(
    state: State<'_, AppState>,
    account: String,
) -> Result<BTreeMap<String, RepoState>, CmdError> {
    Ok(orchestration(&state)?.states(&account))
}

/// Stores the orchestration state of `repo` in `orchestration.json`. `off` is not stored here:
/// the settings UI switches a repo off through `disabled_repos`.
#[tauri::command]
pub fn set_repo_state(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    account: String,
    repo: String,
    repo_state: RepoState,
) -> Result<(), CmdError> {
    store_repo_state(&app, &state, &account, &repo, repo_state)?;
    // The dispatcher places from the classifier's model, which carries the switch with its next
    // poll: that poll runs now.
    crate::service_access::nudge_classifier();
    Ok(())
}

/// [`set_repo_state`] for every client: the window's switch and a paired phone (#1895). The caller
/// nudges the classifier afterwards (`service_access::nudge_classifier`).
pub(crate) fn store_repo_state<R: tauri::Runtime>(
    app: &tauri::AppHandle<R>,
    state: &AppState,
    account: &str,
    repo: &str,
    repo_state: RepoState,
) -> Result<(), CmdError> {
    if repo_state == RepoState::Off {
        return Err(CmdError::Store("off is stored in the settings".into()));
    }
    let _guard = CONFIG_WRITE
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let mut config = orchestration(state)?;
    config.set_state(account, repo, repo_state);
    config.save(state.dir()).map_err(CmdError::Store)?;
    // The autopilot decides what counts in "Fragen an mich" (#897).
    app.state::<crate::sync::SyncHub>().republish(app);
    Ok(())
}

/// What turning `repo` on would write to the forge, per backlog choice (#598). Read only.
#[tauri::command]
pub async fn adoption_preview(
    accounts: State<'_, Accounts>,
    state: State<'_, AppState>,
    account: String,
    repo: String,
) -> Result<gitoodo_core::orchestration::adoption::AdoptionPreview, CmdError> {
    let adapter: std::sync::Arc<dyn gitoodo_core::forge::ForgeAdapter> =
        adapter_of(&accounts, &state, &account)?.into();
    let found = find_repo(adapter.as_ref(), &repo).await?;
    let config = orchestration(&state)?;
    // The rule the repo would get: its stored one, else a fresh one as `adopt` writes it.
    let mut probe = config.clone();
    if !probe
        .repos
        .iter()
        .any(|r| r.account_id == account && r.full_name == repo)
    {
        probe.adopt(&account, &repo, RepoState::Active, Backlog::Ask);
    }
    let rule = probe
        .repos
        .into_iter()
        .find(|r| r.account_id == account && r.full_name == repo)
        .ok_or(CmdError::NotFound)?;
    let target = gitoodo_core::orchestration::Target {
        adapter,
        repo: found,
        config: rule,
        writers: Vec::new(),
        asked: None,
    };
    gitoodo_core::orchestration::adoption::preview(&target, &config)
        .await
        .map_err(map_forge)
}

/// Turns `repo` to a writing `repo_state` with the backlog handling the maintainer confirmed in
/// the adoption preview (#598).
#[tauri::command]
pub fn adopt_repo(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    account: String,
    repo: String,
    repo_state: RepoState,
    backlog: Backlog,
) -> Result<(), CmdError> {
    store_adoption(&app, &state, &account, &repo, repo_state, backlog)?;
    crate::service_access::nudge_classifier();
    Ok(())
}

/// [`adopt_repo`] for every client: the window's switch and a paired phone (#1895). The caller
/// nudges the classifier afterwards.
pub(crate) fn store_adoption<R: tauri::Runtime>(
    app: &tauri::AppHandle<R>,
    state: &AppState,
    account: &str,
    repo: &str,
    repo_state: RepoState,
    backlog: Backlog,
) -> Result<(), CmdError> {
    if !repo_state.writes() {
        return Err(CmdError::Store("adopting needs a writing state".into()));
    }
    let _guard = CONFIG_WRITE
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let mut config = orchestration(state)?;
    config.adopt(account, repo, repo_state, backlog);
    config.save(state.dir()).map_err(CmdError::Store)?;
    app.state::<crate::sync::SyncHub>().republish(app);
    Ok(())
}

/// Built-in rules switched off per listed repo of `account` (#347); absent repos have all on.
#[tauri::command]
pub fn repo_rules(
    state: State<'_, AppState>,
    account: String,
) -> Result<BTreeMap<String, BTreeSet<Rule>>, CmdError> {
    Ok(orchestration(&state)?.rules_off(&account))
}

/// Switches one built-in rule of `repo` on or off (#347). The daemons read the file on every
/// loop, so the switch applies without a restart.
#[tauri::command]
pub fn set_repo_rule(
    state: State<'_, AppState>,
    account: String,
    repo: String,
    rule: Rule,
    on: bool,
) -> Result<(), CmdError> {
    let _guard = CONFIG_WRITE
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let mut config = orchestration(&state)?;
    config.set_rule(&account, &repo, rule, on);
    config.save(state.dir()).map_err(CmdError::Store)
}

/// Config-only options of one repo (#569): the human for questions and release planning.
#[tauri::command]
pub fn repo_options(
    state: State<'_, AppState>,
    account: String,
    repo: String,
) -> Result<RepoOptions, CmdError> {
    Ok(orchestration(&state)?.repo_options(&account, &repo))
}

/// Result of saving a repo's options: saved (as stored), or the human login refused.
#[derive(serde::Serialize)]
#[serde(tag = "outcome", rename_all = "snake_case")]
pub enum RepoOptionsSave {
    Saved { options: RepoOptions },
    Invalid { problem: Problem },
}

/// Stores the options of one repo (#569); the daemons read them on their next loop.
#[tauri::command]
pub fn set_repo_options(
    state: State<'_, AppState>,
    account: String,
    repo: String,
    human: Option<String>,
    releases: bool,
    label_spec_link: bool,
) -> Result<RepoOptionsSave, CmdError> {
    let _guard = CONFIG_WRITE
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let mut config = orchestration(&state)?;
    if let Err(problem) =
        config.set_repo_options(&account, &repo, human.as_deref(), releases, label_spec_link)
    {
        return Ok(RepoOptionsSave::Invalid { problem });
    }
    config.save(state.dir()).map_err(CmdError::Store)?;
    Ok(RepoOptionsSave::Saved {
        options: config.repo_options(&account, &repo),
    })
}

/// Stores how the repo's workers run (release-gate review H1): `unattended` (no permission
/// prompts, only trusted text reaches the worker) or `guarded` (the agent's own permission
/// checks and sandbox). The dispatcher reads it when it starts the next worker.
#[tauri::command]
pub fn set_repo_worker_permissions(
    state: State<'_, AppState>,
    account: String,
    repo: String,
    permissions: WorkerPermissions,
) -> Result<RepoOptions, CmdError> {
    let _guard = CONFIG_WRITE
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let mut config = orchestration(&state)?;
    config.set_worker_permissions(&account, &repo, permissions);
    config.save(state.dir()).map_err(CmdError::Store)?;
    Ok(config.repo_options(&account, &repo))
}

/// Stores whether the repo's workers may propose follow-up issues (spec 8.3). The dispatcher
/// reads it on every proposal.
#[tauri::command]
pub fn set_repo_worker_follow_ups(
    state: State<'_, AppState>,
    account: String,
    repo: String,
    allowed: bool,
) -> Result<RepoOptions, CmdError> {
    let _guard = CONFIG_WRITE
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let mut config = orchestration(&state)?;
    config.set_worker_follow_ups(&account, &repo, allowed);
    config.save(state.dir()).map_err(CmdError::Store)?;
    Ok(config.repo_options(&account, &repo))
}

/// Stores whether new issues of the repo are triaged (`docs/orchestrator/triage.md`; on by
/// default). The classifier reads it on every poll.
#[tauri::command]
pub fn set_repo_triage(
    state: State<'_, AppState>,
    account: String,
    repo: String,
    on: bool,
) -> Result<RepoOptions, CmdError> {
    let _guard = CONFIG_WRITE
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let mut config = orchestration(&state)?;
    config.set_triage(&account, &repo, on);
    config.save(state.dir()).map_err(CmdError::Store)?;
    Ok(config.repo_options(&account, &repo))
}

/// Stores whether triage also works through the repo's older issues (#1471; on by default).
#[tauri::command]
pub fn set_repo_triage_backlog(
    state: State<'_, AppState>,
    account: String,
    repo: String,
    on: bool,
) -> Result<RepoOptions, CmdError> {
    let _guard = CONFIG_WRITE
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let mut config = orchestration(&state)?;
    config.set_triage_backlog(&account, &repo, on);
    config.save(state.dir()).map_err(CmdError::Store)?;
    Ok(config.repo_options(&account, &repo))
}

/// Stores the repo's own triage rules (`docs/orchestrator/triage.md`, "Own rules"): cleaned, at
/// most `MAX_RULES_CHARS` characters; empty for none. The classifier reads them on every call.
/// Issues triaged before keep their labels.
#[tauri::command]
pub fn set_repo_triage_rules(
    state: State<'_, AppState>,
    account: String,
    repo: String,
    rules: String,
) -> Result<RepoOptions, CmdError> {
    let _guard = CONFIG_WRITE
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let mut config = orchestration(&state)?;
    config
        .set_triage_rules(&account, &repo, &rules)
        .map_err(|err| CmdError::InvalidAnswer(err.to_string()))?;
    config.save(state.dir()).map_err(CmdError::Store)?;
    Ok(config.repo_options(&account, &repo))
}

/// Triage's line on the status page: on or off, its last issue, how many wait and a fault that
/// holds, read from the classifier's `triage.json` in the shared state folder.
#[tauri::command]
pub async fn triage_status(
    state: State<'_, AppState>,
) -> Result<gitoodo_core::step_status::StepStatus, CmdError> {
    let config = orchestration(&state)?;
    let dir = gitoodo_core::paths::state_dir().map_err(|err| CmdError::Store(err.to_string()))?;
    let triage = state.snapshot().ai.triage;
    Ok(gitoodo_core::triage::checked_status(
        &dir,
        &config,
        &triage,
        time::OffsetDateTime::now_utc(),
    )
    .await)
}

/// Stores whether the repo's worker follow-ups wait for approval before a worker picks them up
/// (off by default). Switched off, the follow-ups still waiting are released on the next
/// orchestrator run, as if approved.
#[tauri::command]
pub fn set_repo_follow_up_approval(
    state: State<'_, AppState>,
    account: String,
    repo: String,
    approve: bool,
) -> Result<RepoOptions, CmdError> {
    let _guard = CONFIG_WRITE
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let mut config = orchestration(&state)?;
    config.set_follow_up_approval(&account, &repo, approve);
    config.save(state.dir()).map_err(CmdError::Store)?;
    Ok(config.repo_options(&account, &repo))
}

/// Stores whether the repo's workers may use sub-agents (#952). The dispatcher reads it when it
/// starts the next worker and on every check of the running workers' process trees.
#[tauri::command]
pub fn set_repo_worker_sub_agents(
    state: State<'_, AppState>,
    account: String,
    repo: String,
    allowed: bool,
) -> Result<RepoOptions, CmdError> {
    let _guard = CONFIG_WRITE
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let mut config = orchestration(&state)?;
    config.set_worker_sub_agents(&account, &repo, allowed);
    config.save(state.dir()).map_err(CmdError::Store)?;
    Ok(config.repo_options(&account, &repo))
}

/// Stores the MCP servers the repo's workers may load by name; workers otherwise start without
/// any (`agent::lean`). Read when the dispatcher starts the next worker.
#[tauri::command]
pub fn set_repo_worker_mcp_servers(
    state: State<'_, AppState>,
    account: String,
    repo: String,
    servers: Vec<String>,
) -> Result<RepoOptions, CmdError> {
    let _guard = CONFIG_WRITE
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let mut config = orchestration(&state)?;
    config
        .set_worker_mcp_servers(&account, &repo, &servers)
        .map_err(CmdError::InvalidAnswer)?;
    config.save(state.dir()).map_err(CmdError::Store)?;
    Ok(config.repo_options(&account, &repo))
}

/// Stores the local files that go into every new worktree of the repo (#1583). Read when the
/// dispatcher starts the next worker.
#[tauri::command]
pub fn set_repo_worktree_files(
    state: State<'_, AppState>,
    account: String,
    repo: String,
    paths: Vec<String>,
) -> Result<RepoOptions, CmdError> {
    let _guard = CONFIG_WRITE
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let mut config = orchestration(&state)?;
    config
        .set_worktree_files(&account, &repo, &paths)
        .map_err(CmdError::InvalidAnswer)?;
    config.save(state.dir()).map_err(CmdError::Store)?;
    Ok(config.repo_options(&account, &repo))
}

/// Local files of the repo's working copy on this computer that workers most likely need and do
/// not get yet (#2542): ignored by git, with a tracked template (`x.env.example`), not listed.
/// `None` while there is no working copy. Reads no file content.
#[tauri::command]
pub async fn repo_worktree_files_suggested(
    state: State<'_, AppState>,
    account: String,
    repo: String,
) -> Result<Option<Vec<String>>, CmdError> {
    let config = orchestration(&state)?;
    let paths = config.worktree_files(&account, &repo);
    let base = state
        .snapshot()
        .accounts
        .into_iter()
        .find(|a| a.id == account)
        .map(|a| a.base_url)
        .ok_or(CmdError::UnknownAccount)?;
    let home = std::env::var_os("HOME").map_or_else(|| std::path::PathBuf::from("/"), Into::into);
    tokio::task::spawn_blocking(move || {
        let copy = config.local_copy(&home, &account, &base, &repo).path;
        copy.is_dir()
            .then(|| gitoodo_core::inputs::suggested_repo_files(&copy, &paths))
    })
    .await
    .map_err(|e| CmdError::Store(e.to_string()))
}

/// Which of the repo's stored files for every worker (#1583) are not in its working copy on this
/// computer, the one the dispatcher cuts worktrees from. `None` while there is no working copy
/// (nothing to compare with yet). Reads no file content, only whether each path exists.
#[tauri::command]
pub async fn repo_worktree_files_missing(
    state: State<'_, AppState>,
    account: String,
    repo: String,
) -> Result<Option<Vec<String>>, CmdError> {
    let config = orchestration(&state)?;
    let paths = config.worktree_files(&account, &repo);
    let base = state
        .snapshot()
        .accounts
        .into_iter()
        .find(|a| a.id == account)
        .map(|a| a.base_url)
        .ok_or(CmdError::UnknownAccount)?;
    let home = std::env::var_os("HOME").map_or_else(|| std::path::PathBuf::from("/"), Into::into);
    tokio::task::spawn_blocking(move || {
        let copy = config.local_copy(&home, &account, &base, &repo).path;
        copy.is_dir()
            .then(|| gitoodo_core::inputs::missing_repo_files(&copy, &paths))
    })
    .await
    .map_err(|e| CmdError::Store(e.to_string()))
}

/// Stores the repo's checkout files (`gitoodo_core::checkout_files`): sources on this computer
/// and targets in the repository that every worktree gets. Only paths, never content.
#[tauri::command]
pub fn set_repo_checkout_files(
    state: State<'_, AppState>,
    account: String,
    repo: String,
    files: Vec<gitoodo_core::checkout_files::CheckoutFile>,
) -> Result<RepoOptions, CmdError> {
    let _guard = CONFIG_WRITE
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let mut config = orchestration(&state)?;
    config
        .set_checkout_files(&account, &repo, &files)
        .map_err(CmdError::InvalidAnswer)?;
    config.save(state.dir()).map_err(CmdError::Store)?;
    Ok(config.repo_options(&account, &repo))
}

/// Git-ignored files of the repo's working copy on this computer that look like configuration or
/// secrets and are no checkout files yet, and the configured sources that are missing here
/// (`gitoodo_core::checkout_files::survey`). Reads names, never content; nothing is taken until
/// the person confirms it.
#[tauri::command]
pub async fn repo_checkout_files_survey(
    state: State<'_, AppState>,
    account: String,
    repo: String,
) -> Result<gitoodo_core::checkout_files::Survey, CmdError> {
    let config = orchestration(&state)?;
    let entries = config.checkout_files(&account, &repo);
    let base = state
        .snapshot()
        .accounts
        .into_iter()
        .find(|a| a.id == account)
        .map(|a| a.base_url)
        .ok_or(CmdError::UnknownAccount)?;
    let home = std::env::var_os("HOME").map_or_else(|| std::path::PathBuf::from("/"), Into::into);
    tokio::task::spawn_blocking(move || {
        let copy = config.local_copy(&home, &account, &base, &repo).path;
        gitoodo_core::checkout_files::survey(&copy, &home, &entries)
    })
    .await
    .map_err(|e| CmdError::Store(e.to_string()))
}

/// Stores the repo's override of the language on the forge (#980); `None` follows the app setting.
#[tauri::command]
pub fn set_repo_forge_language(
    state: State<'_, AppState>,
    account: String,
    repo: String,
    language: Option<gitoodo_core::forge_language::ForgeLanguage>,
) -> Result<RepoOptions, CmdError> {
    let _guard = CONFIG_WRITE
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let mut config = orchestration(&state)?;
    config.set_forge_language(&account, &repo, language);
    config.save(state.dir()).map_err(CmdError::Store)?;
    Ok(config.repo_options(&account, &repo))
}

/// Stored non-normal worker-slot weights of `account`'s repositories; absent ones are `normal`.
#[tauri::command]
pub fn repo_weights(
    state: State<'_, AppState>,
    account: String,
) -> Result<BTreeMap<String, RepoWeight>, CmdError> {
    Ok(orchestration(&state)?.weights(&account))
}

#[tauri::command]
pub fn set_repo_weight(
    state: State<'_, AppState>,
    account: String,
    repo: String,
    weight: RepoWeight,
) -> Result<RepoOptions, CmdError> {
    let _app = CONFIG_WRITE
        .app
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let config = Config::update(state.dir(), |config| {
        config.set_repo_weight(&account, &repo, weight);
        Ok(true)
    })
    .map_err(CmdError::Store)?;
    Ok(config.repo_options(&account, &repo))
}

/// Stores the merge style of one repo (#383, #926); `None` follows the default for new
/// repositories again. The dispatcher reads it before every merge.
#[tauri::command]
pub fn set_repo_merge_method(
    state: State<'_, AppState>,
    account: String,
    repo: String,
    method: Option<MergeMethod>,
) -> Result<RepoOptions, CmdError> {
    let _guard = CONFIG_WRITE
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let mut config = orchestration(&state)?;
    config.set_merge_method(&account, &repo, method);
    config.save(state.dir()).map_err(CmdError::Store)?;
    Ok(config.repo_options(&account, &repo))
}

/// The language Gitoodo writes in on the issue of `repo` whose title and body are `text` (#980):
/// the repo's override, else the app setting. The app uses it for the fixed lines it posts.
#[tauri::command]
pub fn forge_locale(
    state: State<'_, AppState>,
    account: String,
    repo: String,
    text: String,
) -> Result<gitoodo_core::forge_language::Locale, CmdError> {
    let config = orchestration(&state)?;
    Ok(config.forge_locale(&account, &repo, &text))
}

/// Result of saving a repo's routing rules: saved (as stored), or one rule refused.
#[derive(serde::Serialize)]
#[serde(tag = "outcome", rename_all = "snake_case")]
pub enum RepoRoutesSave {
    Saved { routes: Vec<Route> },
    Invalid { problem: RouteProblem },
}

/// Stores the routing rules of one repo (#704): `gitoodo ask` addresses issues with a matching
/// label to the rule's login instead of the repo's human.
#[tauri::command]
pub fn set_repo_routes(
    state: State<'_, AppState>,
    account: String,
    repo: String,
    routes: Vec<Route>,
) -> Result<RepoRoutesSave, CmdError> {
    let _guard = CONFIG_WRITE
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let mut config = orchestration(&state)?;
    if let Err(problem) = config.set_repo_routes(&account, &repo, &routes) {
        return Ok(RepoRoutesSave::Invalid { problem });
    }
    config.save(state.dir()).map_err(CmdError::Store)?;
    Ok(RepoRoutesSave::Saved {
        routes: config.repo_options(&account, &repo).routes,
    })
}

/// The repo's own score weights and extra required checks (#569).
#[tauri::command]
pub fn repo_policy(
    state: State<'_, AppState>,
    account: String,
    repo: String,
) -> Result<RepoPolicy, CmdError> {
    Ok(orchestration(&state)?.repo_policy(&account, &repo))
}

/// Stores the repo's score override (`None` follows the global weights) and its extra required
/// checks (#569); the dispatcher reads them on its next loop.
#[tauri::command]
pub fn set_repo_policy(
    state: State<'_, AppState>,
    account: String,
    repo: String,
    score: Option<ScoreWeights>,
    required_checks: Vec<String>,
) -> Result<RepoPolicy, CmdError> {
    if let Some(weights) = &score {
        weights.validate().map_err(CmdError::InvalidAnswer)?;
    }
    let _guard = CONFIG_WRITE
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let mut config = orchestration(&state)?;
    config.set_repo_score(&account, &repo, score);
    config.set_required_checks(&account, &repo, &required_checks);
    config.save(state.dir()).map_err(CmdError::Store)?;
    Ok(config.repo_policy(&account, &repo))
}

/// The repo's pull request review (#2134) as the settings page shows it: every field present.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct RepoPrReview {
    mode: gitoodo_core::pr_review::Mode,
    level: gitoodo_core::pr_review::Level,
    /// `None` follows the worker's agent.
    agent: Option<gitoodo_core::agent::AgentKind>,
    /// `None` follows the agent's worker model.
    model: Option<String>,
}

impl From<gitoodo_core::pr_review::Settings> for RepoPrReview {
    fn from(s: gitoodo_core::pr_review::Settings) -> Self {
        Self {
            mode: s.mode,
            level: s.level,
            agent: s.agent,
            model: s.model,
        }
    }
}

/// The repo's pull request review settings (#2134).
#[tauri::command]
pub fn repo_pr_review(
    state: State<'_, AppState>,
    account: String,
    repo: String,
) -> Result<RepoPrReview, CmdError> {
    Ok(orchestration(&state)?.pr_review_for(&account, &repo).into())
}

/// Stores the repo's pull request review settings (#2134); the dispatcher reads them on its next
/// loop. An agent that cannot review and a blank model fall back to the defaults.
#[tauri::command]
pub fn set_repo_pr_review(
    state: State<'_, AppState>,
    account: String,
    repo: String,
    review: RepoPrReview,
) -> Result<RepoPrReview, CmdError> {
    let _guard = CONFIG_WRITE
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let mut config = orchestration(&state)?;
    config.set_pr_review(
        &account,
        &repo,
        gitoodo_core::pr_review::Settings {
            mode: review.mode,
            level: review.level,
            agent: review.agent,
            model: review.model,
        },
    );
    config.save(state.dir()).map_err(CmdError::Store)?;
    Ok(config.pr_review_for(&account, &repo).into())
}

fn review_state_dir() -> Result<std::path::PathBuf, CmdError> {
    gitoodo_core::paths::state_dir().map_err(|err| CmdError::Store(err.to_string()))
}

/// What the repo's pull request review used in the last 30 days and the pull requests it knows
/// that have not merged yet (#2386), as the review settings show it.
#[tauri::command]
pub fn repo_pr_review_usage(
    account: String,
    repo: String,
) -> Result<gitoodo_core::pr_review::overview::Overview, CmdError> {
    Ok(gitoodo_core::pr_review::overview::of_repo(
        &review_state_dir()?,
        (&account, &repo),
        crate::asks::now_secs(),
    ))
}

/// "Review again" on pull request `pull` (#2386): the dispatcher starts the review for its
/// current head at its next look, once per head. The reply is the overview with the request.
#[tauri::command]
pub fn repo_pr_review_rerun(
    account: String,
    repo: String,
    pull: u64,
) -> Result<gitoodo_core::pr_review::overview::Overview, CmdError> {
    use gitoodo_core::pr_review::overview::{self, Refused};
    let dir = review_state_dir()?;
    let now = crate::asks::now_secs();
    match overview::request_rerun(&dir, (&account, &repo), pull, now) {
        Ok(_) => {}
        Err(Refused::Unknown) => return Err(CmdError::NotFound),
        Err(Refused::Used) => {
            return Err(CmdError::InvalidAnswer(
                "this state was already reviewed again on request".into(),
            ));
        }
    }
    Ok(overview::of_repo(&dir, (&account, &repo), now))
}

/// The dispatcher settings for the settings page (#368), with the merge styles the core offers.
#[derive(serde::Serialize)]
pub struct DispatcherSettings {
    form: DispatcherForm,
    merge_methods: Vec<MergeMethod>,
    /// The logins trusted automatically (#337): the accounts the user signed in with and their
    /// worker accounts, derived from the connected accounts, not removable in the form.
    auto_trusted: Vec<AutoTrusted>,
}

/// One automatically trusted login and why: `own` (an account the user signed in with, the
/// token owner), `worker` (the worker account writing for it now) or `earlier` (a login Gitoodo
/// wrote with before on that forge host, an earlier worker account, #916).
#[derive(serde::Serialize, Debug, PartialEq, Eq)]
pub struct AutoTrusted {
    login: String,
    role: &'static str,
}

/// The roles of [`AutoTrusted`], in the order the settings name them.
const AUTO_ROLES: [&str; 3] = ["own", "worker", "earlier"];

/// The automatically trusted logins of all repo accounts, once each, own accounts first, then the
/// worker accounts, then the earlier write logins. A login with several roles shows the first.
fn auto_trusted_of(config: &Config, accounts: &[AccountConfig]) -> Vec<AutoTrusted> {
    let mut out: Vec<AutoTrusted> = Vec::new();
    // A connected account that holds no repo and that Gitoodo wrote as before is a former worker
    // account, not one of the user's own (#916).
    let former_worker = |a: &AccountConfig| {
        !config.repos.iter().any(|r| r.account_id == a.id)
            && config
                .orchestrator_writers
                .get(&gitoodo_core::orchestration::acting::host_key(&a.base_url))
                .is_some_and(|list| list.iter().any(|w| w.eq_ignore_ascii_case(&a.login)))
    };
    for own in accounts
        .iter()
        .filter(|a| !config.worker_only(&a.id) && !former_worker(a))
    {
        let worker = gitoodo_core::orchestration::acting::write_account(config, accounts, &own.id)
            .map(|a| a.login.clone());
        for login in gitoodo_core::orchestration::acting::auto_trusted(config, accounts, own) {
            let role = if login.eq_ignore_ascii_case(&own.login) {
                "own"
            } else if worker
                .as_deref()
                .is_some_and(|w| w.eq_ignore_ascii_case(&login))
            {
                "worker"
            } else {
                "earlier"
            };
            let rank = |r: &str| AUTO_ROLES.iter().position(|x| *x == r);
            match out
                .iter_mut()
                .find(|t| t.login.eq_ignore_ascii_case(&login))
            {
                Some(known) if rank(role) < rank(known.role) => known.role = role,
                Some(_) => {}
                None => out.push(AutoTrusted { login, role }),
            }
        }
    }
    out.sort_by_key(|t| AUTO_ROLES.iter().position(|r| *r == t.role));
    out
}

/// Adds `login` to the trusted authors (#916, "Trust this author" on an approval card). Returns
/// whether it was added: `false` when it was listed already or is trusted automatically, so an
/// undo only takes back what this call added. The login is checked like in the settings form; a
/// forge system account (a deleted account, a bot) is refused.
#[tauri::command]
pub fn trust_author(state: State<'_, AppState>, login: String) -> Result<bool, CmdError> {
    let login = login.trim().trim_start_matches('@').to_owned();
    if login.is_empty()
        || gitoodo_core::orchestration::config::login_problem(&login).is_some()
        || gitoodo_core::forge::system_accounts::is_system_login(&login)
    {
        return Err(CmdError::InvalidAnswer("login".into()));
    }
    let _guard = CONFIG_WRITE
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let mut config = orchestration(&state)?;
    let auto = auto_trusted_of(&config, &state.snapshot().accounts);
    if !add_trusted(&mut config, &login, &auto) {
        return Ok(false);
    }
    config.save(state.dir()).map_err(CmdError::Store)?;
    Ok(true)
}

/// Takes `login` off the trusted authors again (the undo of [`trust_author`]). Returns whether
/// it was listed.
#[tauri::command]
pub fn untrust_author(state: State<'_, AppState>, login: String) -> Result<bool, CmdError> {
    let login = login.trim().trim_start_matches('@').to_owned();
    let _guard = CONFIG_WRITE
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let mut config = orchestration(&state)?;
    if !remove_trusted(&mut config, &login) {
        return Ok(false);
    }
    config.save(state.dir()).map_err(CmdError::Store)?;
    Ok(true)
}

/// Adds `login` unless it is listed (any case) or trusted automatically; whether it was added.
fn add_trusted(config: &mut Config, login: &str, auto: &[AutoTrusted]) -> bool {
    let known = config
        .trusted_authors
        .iter()
        .any(|l| l.eq_ignore_ascii_case(login))
        || auto.iter().any(|a| a.login.eq_ignore_ascii_case(login));
    if known {
        return false;
    }
    config.trusted_authors.push(login.to_owned());
    true
}

/// Removes `login` (any case); whether it was listed.
fn remove_trusted(config: &mut Config, login: &str) -> bool {
    let before = config.trusted_authors.len();
    config
        .trusted_authors
        .retain(|l| !l.eq_ignore_ascii_case(login));
    config.trusted_authors.len() != before
}

/// The AI settings' workers' agent follows the worker distribution: the agent with the largest
/// share, so readers that know only one agent (skill folder, agent check, doctor) look at the
/// one most workers start on. A file without a distribution keeps the setting it follows.
///
/// # Errors
/// The settings cannot be written.
pub(crate) fn sync_worker_lead(state: &AppState, config: &Config) -> Result<(), CmdError> {
    let Some(pool) = config.dispatch.worker_pool else {
        return Ok(());
    };
    let lead = pool.lead();
    if state.snapshot().ai.agents.orchestrator == lead {
        return Ok(());
    }
    state.update(|settings| {
        settings.ai.agents.orchestrator = lead;
        Ok(())
    })
}

/// Result of saving the dispatcher settings: saved (as stored), or refused per field.
#[derive(serde::Serialize)]
#[serde(tag = "outcome", rename_all = "snake_case")]
pub enum DispatcherSave {
    Saved { settings: Box<DispatcherSettings> },
    Invalid { errors: Vec<FieldError> },
}

/// `agent` is the AI settings' workers' agent: a file without a worker distribution shows the
/// one the dispatcher follows for it.
fn dispatcher_settings_of(
    config: &Config,
    accounts: &[AccountConfig],
    agent: AgentKind,
) -> DispatcherSettings {
    DispatcherSettings {
        form: DispatcherForm::for_agent(config, agent),
        merge_methods: MERGE_METHODS.to_vec(),
        auto_trusted: auto_trusted_of(config, accounts),
    }
}

/// Current dispatcher settings from `orchestration.json`.
#[tauri::command]
pub fn dispatcher_settings(state: State<'_, AppState>) -> Result<DispatcherSettings, CmdError> {
    let settings = state.snapshot();
    Ok(dispatcher_settings_of(
        &orchestration(&state)?,
        &settings.accounts,
        settings.ai.agents.orchestrator,
    ))
}

/// Validates the form with the daemon's rules and stores it; nothing is written when a field is
/// refused. The dispatcher reads the file every round, so no restart is needed. The agent with
/// the largest share becomes the AI settings' workers' agent, so readers that know only one
/// (skill check, doctor) follow the distribution.
#[tauri::command]
pub fn save_dispatcher_settings(
    state: State<'_, AppState>,
    form: DispatcherForm,
) -> Result<DispatcherSave, CmdError> {
    let _guard = CONFIG_WRITE
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let config = orchestration(&state)?;
    match form.apply(&config) {
        Ok(next) => {
            next.save(state.dir()).map_err(CmdError::Store)?;
            sync_worker_lead(&state, &next)?;
            let settings = state.snapshot();
            Ok(DispatcherSave::Saved {
                settings: Box::new(dispatcher_settings_of(
                    &next,
                    &settings.accounts,
                    settings.ai.agents.orchestrator,
                )),
            })
        }
        Err(errors) => Ok(DispatcherSave::Invalid { errors }),
    }
}

#[cfg(test)]
mod auto_trust_tests {
    use super::*;
    use gitoodo_core::model::ForgeKind;

    fn account(id: &str, login: &str) -> AccountConfig {
        AccountConfig {
            id: id.into(),
            kind: ForgeKind::Gitea,
            label: login.into(),
            base_url: "https://code.example".into(),
            login: login.into(),
        }
    }

    #[test]
    fn the_settings_name_the_own_account_and_the_worker() {
        let accounts = [account("me", "alice"), account("bot", "gitoodo-worker")];
        let mut config = Config::default();
        config.repos.push(
            serde_json::from_value(serde_json::json!({"account_id": "me", "full_name": "o/r"}))
                .unwrap(),
        );
        config.set_orchestrator_account("https://code.example", Some(&accounts[1]), &accounts);
        assert_eq!(
            auto_trusted_of(&config, &accounts),
            [
                AutoTrusted {
                    login: "alice".into(),
                    role: "own"
                },
                AutoTrusted {
                    login: "gitoodo-worker".into(),
                    role: "worker"
                },
            ]
        );
        // The form's own list stays free of them.
        assert!(
            DispatcherForm::from_config(&config)
                .trusted_authors
                .is_empty()
        );
    }

    #[test]
    fn earlier_workers_are_named_after_the_own_account_and_the_worker() {
        let accounts = [
            account("me", "alice"),
            account("bot", "gitoodo-worker"),
            account("bot2", "gitoodo-worker-2"),
        ];
        let mut config = Config::default();
        config.repos.push(
            serde_json::from_value(serde_json::json!({"account_id": "me", "full_name": "o/r"}))
                .unwrap(),
        );
        config.set_orchestrator_account("https://code.example", Some(&accounts[1]), &accounts);
        config.set_orchestrator_account("https://code.example", Some(&accounts[2]), &accounts);
        let roles: Vec<(String, &str)> = auto_trusted_of(&config, &accounts)
            .into_iter()
            .map(|t| (t.login, t.role))
            .collect();
        assert_eq!(
            roles,
            [
                ("alice".to_owned(), "own"),
                ("gitoodo-worker-2".to_owned(), "worker"),
                ("gitoodo-worker".to_owned(), "earlier"),
            ]
        );
    }

    #[test]
    fn trusting_adds_a_login_once_and_the_undo_takes_only_it_back() {
        let auto = [AutoTrusted {
            login: "alice".into(),
            role: "own",
        }];
        let mut config = Config {
            trusted_authors: vec!["friend".into()],
            ..Config::default()
        };
        assert!(add_trusted(&mut config, "Newcomer", &auto));
        assert!(
            !add_trusted(&mut config, "newcomer", &auto),
            "listed already"
        );
        assert!(!add_trusted(&mut config, "FRIEND", &auto), "listed already");
        assert!(
            !add_trusted(&mut config, "Alice", &auto),
            "trusted automatically"
        );
        assert_eq!(config.trusted_authors, ["friend", "Newcomer"]);
        assert!(remove_trusted(&mut config, "newcomer"));
        assert!(!remove_trusted(&mut config, "newcomer"));
        assert_eq!(config.trusted_authors, ["friend"]);
    }
}

#[cfg(test)]
mod task_file_tests {
    use super::*;
    use gitoodo_core::task_files::{MAX_FILE_BYTES, MAX_FILES, TaskFileError};

    fn arg(id: &str, data: &str) -> TaskFileArg {
        TaskFileArg {
            id: id.into(),
            name: "a.png".into(),
            data: data.into(),
        }
    }

    fn reason(err: CmdError) -> (&'static str, Option<String>) {
        match err {
            CmdError::Attachment { reason, file, .. } => (reason, file),
            other => panic!("not an attachment error: {other:?}"),
        }
    }

    #[test]
    fn task_files_are_decoded_and_refused_before_any_forge_call() {
        let files = task_files(vec![arg("f1", "iVBORw==")]).unwrap();
        assert_eq!(files[0].bytes, b"\x89PNG");
        assert_eq!(files[0].id, "f1");
        let many = (0..=MAX_FILES)
            .map(|i| arg(&format!("f{i}"), "AA=="))
            .collect();
        assert_eq!(reason(task_files(many).unwrap_err()).0, "too_many");
        let big = "A".repeat((MAX_FILE_BYTES + 6) / 3 * 4);
        let (why, file) = reason(task_files(vec![arg("f1", &big)]).unwrap_err());
        assert_eq!((why, file.as_deref()), ("too_large", Some("a.png")));
        let bad = reason(task_files(vec![arg("f1", "not base64!")]).unwrap_err());
        assert_eq!(bad.0, "unsupported_type");
        let id = reason(task_files(vec![arg("../x", "AA==")]).unwrap_err());
        assert_eq!(id.0, "unsupported_type");
    }

    #[test]
    fn a_half_done_task_tells_the_webview_which_issue_to_continue() {
        let err: CmdError = TaskFileError::Finish {
            issue: gitoodo_core::answer::CreatedIssue {
                number: 12,
                html_url: "https://forge.test/o/r/issues/12".into(),
            },
            forge: gitoodo_core::sync::SnapshotError::Unreachable,
        }
        .into();
        let wire = serde_json::to_value(&err).unwrap();
        assert_eq!(wire["kind"], "attachment");
        assert_eq!(wire["issue"], 12);
        assert_eq!(wire["reason"], "unreachable");
    }
}
