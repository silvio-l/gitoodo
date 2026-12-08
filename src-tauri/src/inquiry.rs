//! A reply to any inquiry (#2368): an e-mail, a chat message or the link of an issue or pull
//! request, answered with the user's AI from what the chosen repository shows, without an
//! internal issue. Reading the inquiry ([`inquiry_read`]), the research and the draft
//! ([`inquiry_draft`], live status on `reply-progress` like the reply to a reporter) and the post
//! on a forge an account reaches ([`inquiry_post`], only after the person's confirmation), and a
//! translation of the inquiry and the reply into the app language, only to read
//! ([`inquiry_translate`]). "Create as task" goes through the new task dialog and the reminder of `reply`. Pure parts live
//! in `gitoodo_core::reply::inquiry`; documented in `docs/ai-assist.md`.

use crate::accounts::Accounts;
use crate::commands::AppState;
use crate::error::CmdError;
use crate::reply::{Poster, ReplyTarget, account_config, internals, poster, refused, team};
use gitoodo_core::agent::AgentStep;
use gitoodo_core::forge::search::{FoundItem, FoundState};
use gitoodo_core::idea_interview::{Step, StepKind, step_of};
use gitoodo_core::model::IssueKind;
use gitoodo_core::reply::inquiry::{
    self, History, InquiryKind, InquiryRequest, Planned, Related, Research,
};
use gitoodo_core::reply::translate;
use gitoodo_core::reply::{self, Found, MailDraft, Origin, ReplySource, SourceComment, SourceKind};
use serde::Serialize;
use std::sync::{Mutex, PoisonError};
use std::time::Duration;
use tauri::{AppHandle, Emitter as _, State};

/// How long one draft or revision may take, the agent's own reading included.
const DRAFT_WAIT: Duration = Duration::from_secs(240);
/// How long reading the linked issue or pull request may take.
const READ_WAIT: Duration = Duration::from_secs(20);
/// How long the forge search may take in all.
const SEARCH_WAIT: Duration = Duration::from_secs(25);
/// How long reading the history of the default branch may take.
const HISTORY_WAIT: Duration = Duration::from_secs(40);
/// How long reading the release plan may take.
const PLAN_WAIT: Duration = Duration::from_secs(10);
/// Words the forge and the history are searched for.
const SEARCH_WORDS: usize = 5;
/// Numbers named in the inquiry that are read directly.
const NAMED: usize = 4;
/// Related items the AI reads.
const RELATED: usize = 8;
/// Done related issues whose work (notes, fixing pull requests, change) is read as well.
const WORK_READ: usize = 2;

/// What [`inquiry_read`] found: the kind of inquiry, where the reply goes and what the AI reads.
#[derive(Debug, Serialize)]
pub struct InquiryContext {
    pub kind: InquiryKind,
    /// A forge item or an e-mail sender; `None` for plain text.
    pub target: Option<ReplyTarget>,
    pub source: ReplySource,
    /// The pasted e-mail's subject.
    pub subject: Option<String>,
    /// The newest comment of a read thread came from outside the team: the reply answers it.
    pub latest: bool,
    /// `CmdError` kind of a failed read of the linked item; the pasted text is used instead.
    pub read_error: Option<&'static str>,
    /// The linked item is in the chosen repository on the same forge.
    pub same_repo: bool,
}

/// Whether `origin` is an item of `repo` on the forge of `account`.
fn same_repo(state: &AppState, account: &str, repo: &str, origin: &Origin) -> bool {
    let Ok(config) = account_config(state, account) else {
        return false;
    };
    let host = url::Url::parse(&config.base_url)
        .ok()
        .and_then(|u| u.host_str().map(str::to_lowercase))
        .unwrap_or_default();
    let host = if host == "api.github.com" {
        "github.com".to_owned()
    } else {
        host
    };
    origin.path.eq_ignore_ascii_case(repo) && origin.host() == host
}

/// Reads what the person put in (`input`): an e-mail, the link of an issue or pull request
/// (read with the account that reaches its forge, with its comments) or any text. Nothing leaves
/// the computer except the read of the linked item.
#[tauri::command]
pub async fn inquiry_read(
    accounts: State<'_, Accounts>,
    state: State<'_, AppState>,
    account: String,
    repo: String,
    input: String,
) -> Result<InquiryContext, CmdError> {
    if input.trim().is_empty() {
        return Err(
            gitoodo_core::answer::AnswerError::Invalid("the inquiry is empty".into()).into(),
        );
    }
    let read = inquiry::read_input(&input);
    let text_source = |from: SourceKind, reporter: Option<String>| ReplySource {
        reporter,
        text: read.text.clone(),
        comments: Vec::new(),
        from,
    };
    match read.kind {
        InquiryKind::Text => Ok(InquiryContext {
            kind: InquiryKind::Text,
            target: None,
            source: text_source(SourceKind::Text, None),
            subject: read.subject.clone(),
            latest: false,
            read_error: None,
            same_repo: false,
        }),
        InquiryKind::Mail => {
            let origin = read
                .origin
                .clone()
                .ok_or_else(|| refused("no_origin", "no sender"))?;
            let name = origin.greeting_name().map(str::to_owned);
            Ok(InquiryContext {
                kind: InquiryKind::Mail,
                source: text_source(SourceKind::Mail, name.filter(|n| !n.contains('@'))),
                target: Some(ReplyTarget {
                    origin,
                    same_issue: false,
                    poster: None,
                }),
                subject: read.subject.clone(),
                latest: false,
                read_error: None,
                same_repo: false,
            })
        }
        InquiryKind::Forge => {
            let origin = read
                .origin
                .clone()
                .ok_or_else(|| refused("no_origin", "not an issue address"))?;
            read_forge(&accounts, &state, &account, &repo, origin, &read).await
        }
    }
}

async fn read_forge(
    accounts: &Accounts,
    state: &AppState,
    account: &str,
    repo: &str,
    mut origin: Origin,
    read: &inquiry::Input,
) -> Result<InquiryContext, CmdError> {
    let all = state.snapshot().accounts;
    let found = reply::account_for(&origin, &all).map(|(a, path)| (a.clone(), path));
    let same = same_repo(state, account, repo, &origin);
    let pasted = ReplySource {
        reporter: None,
        text: read.text.clone(),
        comments: Vec::new(),
        from: SourceKind::Pasted,
    };
    let Some((config, path)) = &found else {
        if read.text.trim().is_empty() {
            return Err(refused(
                "no_account",
                "no account of the app reaches the link and no text was pasted",
            ));
        }
        return Ok(InquiryContext {
            kind: InquiryKind::Forge,
            target: Some(ReplyTarget {
                origin,
                same_issue: false,
                poster: None,
            }),
            source: pasted,
            subject: None,
            latest: false,
            read_error: None,
            same_repo: same,
        });
    };
    let item = if origin.pull {
        IssueKind::Pull
    } else {
        IssueKind::Issue
    };
    let thread = async {
        let adapter = accounts.cmd_adapter(config)?;
        tokio::time::timeout(
            READ_WAIT,
            reply::post::read_item(adapter.as_ref(), config.kind, path, origin.number, item),
        )
        .await
        .map_err(|_| CmdError::ForgeFailure("the forge did not answer in time".into()))?
        .map_err(CmdError::from)
    }
    .await;
    let target_poster: Option<Poster> = Some(poster(config));
    match thread {
        Ok((issue, comments)) => {
            let reporter = Some(issue.author.clone()).filter(|a| !a.is_empty());
            origin.reporter.clone_from(&reporter);
            let mut source =
                reply::thread_source(reporter, &issue.body, &comments, SourceKind::Origin);
            // A pasted text the thread does not hold (a reply by e-mail that has not arrived yet)
            // is the newest word.
            let extra = read.text.trim();
            if !extra.is_empty()
                && !source.comments.iter().any(|c| c.body.contains(extra))
                && !source.text.contains(extra)
            {
                source.comments.push(SourceComment {
                    author: String::new(),
                    body: extra.to_owned(),
                });
            }
            let config_file = crate::labels::orchestration(state).ok();
            let team = team(&all, config_file.as_ref(), account, repo);
            let latest = source
                .comments
                .last()
                .is_some_and(|c| !team.iter().any(|t| t.eq_ignore_ascii_case(&c.author)));
            Ok(InquiryContext {
                kind: InquiryKind::Forge,
                target: Some(ReplyTarget {
                    origin,
                    same_issue: false,
                    poster: target_poster,
                }),
                source,
                subject: None,
                latest,
                read_error: None,
                same_repo: same,
            })
        }
        Err(err) => {
            tracing::info!(
                event = "inquiry.item_unread",
                host = %origin.host(),
                kind = err.kind(),
                "the linked issue could not be read; the pasted text is used"
            );
            if read.text.trim().is_empty() {
                return Err(err);
            }
            Ok(InquiryContext {
                kind: InquiryKind::Forge,
                target: Some(ReplyTarget {
                    origin,
                    same_issue: false,
                    poster: target_poster,
                }),
                source: pasted,
                subject: None,
                latest: false,
                read_error: Some(err.kind()),
                same_repo: same,
            })
        }
    }
}

/// The live status of a draft: `reply-progress`, like the reply to a reporter.
const REPLY_PROGRESS: &str = "reply-progress";

#[derive(Serialize, Clone)]
struct ReplyProgress<'a> {
    draft: Option<u64>,
    step: &'a Step,
}

/// Issues and pull requests related to the inquiry in `repo`: the ones it names, then the ones
/// the search words find; at most [`RELATED`].
async fn related_items(
    adapter: &dyn gitoodo_core::forge::ForgeAdapter,
    repo: &str,
    words: &[String],
    named: &[u64],
    skip: Option<u64>,
) -> Vec<FoundItem> {
    let Ok(found) = gitoodo_core::answer::find_repo(adapter, repo).await else {
        return Vec::new();
    };
    let mut direct = Vec::new();
    for number in named {
        // A named number may be an issue or a pull request.
        for kind in [IssueKind::Issue, IssueKind::Pull] {
            if let Ok(issue) = adapter.get_issue(&found, *number, kind).await {
                direct.push(found_of(&issue, kind == IssueKind::Pull));
                break;
            }
        }
    }
    let mut hits = Vec::new();
    for word in words {
        match adapter.search_items(&found, word).await {
            Ok(list) => hits.extend(list.into_iter().map(|item| (word.clone(), item))),
            Err(err) => {
                tracing::info!(
                    event = "inquiry.search_failed",
                    kind = crate::accounts::map_forge(err).kind(),
                    "a forge search for the inquiry failed; the others still count"
                );
                break;
            }
        }
    }
    inquiry::rank(hits, &direct, skip, RELATED)
}

fn found_of(issue: &gitoodo_core::model::Issue, pull: bool) -> FoundItem {
    let open = issue.open;
    FoundItem {
        number: issue.number,
        pull,
        title: issue.title.clone(),
        body: issue.body.chars().take(1_500).collect(),
        state: if open {
            FoundState::Open
        } else {
            FoundState::Done
        },
        closed: None,
        milestone: None,
        due: None,
        labels: issue.labels.clone(),
    }
}

/// The repository's open releases with their due dates.
async fn release_plan(adapter: &dyn gitoodo_core::forge::ForgeAdapter, repo: &str) -> Vec<Planned> {
    let Ok(found) = gitoodo_core::answer::find_repo(adapter, repo).await else {
        return Vec::new();
    };
    let Ok(milestones) = adapter.milestones(&found).await else {
        return Vec::new();
    };
    gitoodo_core::orchestration::release::open_releases(&milestones)
        .map(|m| Planned {
            version: m.title.clone(),
            due: m.due.clone(),
        })
        .collect()
}

/// The words the forge and the history are searched for, the newest comment's first when the
/// reply answers it, and the whole text of the inquiry.
fn search_words(request: &InquiryRequest) -> (Vec<String>, String) {
    let mut words_text = request.source.text.clone();
    for comment in &request.source.comments {
        words_text.push('\n');
        words_text.push_str(&comment.body);
    }
    // The newest comment says what is asked now: its words first.
    let focus = request
        .source
        .comments
        .last()
        .filter(|_| request.latest)
        .map_or(words_text.as_str(), |c| c.body.as_str());
    let mut words = inquiry::search_words(focus, SEARCH_WORDS);
    if words.len() < SEARCH_WORDS {
        for word in inquiry::search_words(&words_text, SEARCH_WORDS) {
            if words.len() < SEARCH_WORDS && !words.contains(&word) {
                words.push(word);
            }
        }
    }
    (words, words_text)
}

/// The local history can also use terms and versions raised during editing.
fn history_query(
    request: &InquiryRequest,
    words: &[String],
    words_text: &str,
) -> (Vec<String>, String) {
    let version_context = request
        .instruction
        .iter()
        .map(String::as_str)
        .chain(
            request
                .history
                .iter()
                .rev()
                .map(|turn| turn.instruction.as_str()),
        )
        .chain([words_text])
        .chain(request.previous.as_deref())
        .collect::<Vec<_>>()
        .join("\n");
    let mut history_words =
        inquiry::search_words(request.instruction.as_deref().unwrap_or_default(), 2);
    for word in words {
        if !history_words.contains(word) {
            history_words.push(word.clone());
        }
    }
    (history_words, version_context)
}

/// The repository a draft researches, with the account that reads it.
#[derive(Clone, Copy)]
struct Target<'a> {
    account: &'a str,
    repo: &'a str,
}

/// The related issues and pull requests (with the work on the first done issues) and the release
/// plan, each bounded.
#[expect(
    clippy::too_many_arguments,
    reason = "the parts of one draft's research"
)]
async fn forge_research(
    accounts: &Accounts,
    state: &AppState,
    target: Target<'_>,
    adapter: &dyn gitoodo_core::forge::ForgeAdapter,
    words: &[String],
    named: &[u64],
    skip: Option<u64>,
    show: &(dyn Fn(StepKind, Option<String>) + Sync),
) -> (Vec<Related>, Vec<Planned>) {
    show(
        StepKind::Related,
        Some(words.join(", ")).filter(|w| !w.is_empty()),
    );
    let found = tokio::time::timeout(
        SEARCH_WAIT,
        related_items(adapter, target.repo, words, named, skip),
    )
    .await
    .unwrap_or_default();
    let mut related = Vec::new();
    let mut read_work = 0;
    for item in found {
        let work = if !item.pull && item.state == FoundState::Done && read_work < WORK_READ {
            read_work += 1;
            crate::reply::work_facts(
                accounts,
                state,
                target.account,
                target.repo,
                item.number,
                show,
            )
            .await
        } else {
            None
        };
        related.push(Related { item, work });
    }
    show(StepKind::Plan, None);
    let planned = tokio::time::timeout(PLAN_WAIT, release_plan(adapter, target.repo))
        .await
        .unwrap_or_default();
    (related, planned)
}

/// The history of the default branch in the local working copy, bounded; empty without one.
async fn history_research(
    state: &AppState,
    target: Target<'_>,
    refs: &[String],
    words: &[String],
    version_context: &str,
    show: &(dyn Fn(StepKind, Option<String>) + Sync),
) -> History {
    let working_copy = crate::repo_files::working_copy(state, Some(target.account), target.repo)
        .await
        .ok()
        .flatten()
        .filter(|dir| dir.join(".git").exists());
    match &working_copy {
        Some(dir) => {
            show(StepKind::History, None);
            tokio::time::timeout(
                HISTORY_WAIT,
                inquiry::git_history(dir, refs, words, version_context),
            )
            .await
            .unwrap_or_default()
        }
        None => History::default(),
    }
}

/// What must not reach the person. The reply may name the linked item's host and path, else the
/// repository's name (the product's name), never its owner or forge.
fn reply_internals(
    state: &AppState,
    repo: &str,
    item: Option<&Origin>,
    request: &InquiryRequest,
) -> reply::Internals {
    let settings = state.snapshot();
    let mut keep = item.cloned().unwrap_or_else(|| Origin {
        url: String::new(),
        web: String::new(),
        path: repo.rsplit('/').next().unwrap_or(repo).to_owned(),
        number: 0,
        gitlab: false,
        reporter: None,
        found: Found::ExternLine,
        email: None,
        pull: false,
    });
    keep.reporter.clone_from(&request.source.reporter);
    let config = crate::labels::orchestration(state).ok();
    let poster_login = item
        .and_then(|o| reply::account_for(o, &settings.accounts))
        .map(|(a, _)| a.login.clone());
    internals(
        &settings.accounts,
        config.as_ref(),
        repo,
        &keep,
        poster_login.as_deref(),
    )
}

/// Drafts the reply to an inquiry, or revises `request.previous` as `request.instruction` asks,
/// with the agent of the drafting step working in a folder with the files of `repo`'s default
/// branch where it can only read (the interview's setup, #2062). Before it starts, Gitoodo reads
/// the repository's profile, its history (tags, changes, changelog), related issues and pull
/// requests with what was done on the done ones, and the release plan; each step is shown live.
/// `origin_url` is the linked item or `mailto:` address, `files` the attached pictures and texts.
/// Needs the AI assist consent; refused in the store build.
#[tauri::command]
#[expect(
    clippy::too_many_arguments,
    reason = "the command's arguments as the webview names them"
)]
pub async fn inquiry_draft(
    app: AppHandle,
    accounts: State<'_, Accounts>,
    state: State<'_, AppState>,
    account: String,
    repo: String,
    origin_url: Option<String>,
    same_repo: Option<bool>,
    request: InquiryRequest,
    files: Option<Vec<gitoodo_core::idea_interview::Attachment>>,
    draft: Option<u64>,
) -> Result<MailDraft, CmdError> {
    use gitoodo_core::idea_interview::{keep_images, read_files};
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
    if request.source.text.trim().is_empty() && request.source.comments.is_empty() {
        return Err(
            gitoodo_core::answer::AnswerError::Invalid("the inquiry is empty".into()).into(),
        );
    }
    let files = read_files(files.unwrap_or_default())
        .map_err(|e| gitoodo_core::answer::AnswerError::Invalid(format!("inquiry files: {e}")))?;
    let origin_url = origin_url.unwrap_or_default();
    let item = reply::parse_item_url(&origin_url);
    let mail = item.is_none() && request.source.from == SourceKind::Mail;
    let internals = reply_internals(&state, &repo, item.as_ref(), &request);

    // The research, each part bounded: what fails or takes too long is left out.
    let (words, words_text) = search_words(&request);
    let named = inquiry::mentioned(&words_text, &repo, NAMED);
    show(StepKind::Profile, None);
    let (checkout, files_at, profile) =
        crate::labels::interview_profile(&accounts, &state, &repo).await;
    let adapter = account_config(&state, &account)
        .ok()
        .and_then(|c| accounts.cmd_adapter(&c).ok());
    let same_repo = same_repo.unwrap_or(false)
        && item
            .as_ref()
            .is_some_and(|o| self::same_repo(&state, &account, &repo, o));
    let skip = item.as_ref().filter(|_| same_repo).map(|o| o.number);
    let target = Target {
        account: &account,
        repo: &repo,
    };
    let (related, planned) = match adapter.as_deref() {
        Some(adapter) => {
            forge_research(
                &accounts, &state, target, adapter, &words, &named, skip, &show,
            )
            .await
        }
        None => (Vec::new(), Vec::new()),
    };
    let refs = item.as_ref().map(inquiry::item_refs).unwrap_or_default();
    let (history_words, version_context) = history_query(&request, &words, &words_text);
    let history = history_research(
        &state,
        target,
        &refs,
        &history_words,
        &version_context,
        &show,
    )
    .await;

    let Ok((folder, images)) = keep_images(&files.images) else {
        return Err(CmdError::Agent {
            reason: "start_failed",
            message: "the pictures could not be kept for the AI".into(),
        });
    };
    let reads_files = std::sync::atomic::AtomicBool::new(false);
    let attachments: Vec<(String, String)> = files
        .texts
        .iter()
        .map(|t| (t.name.clone(), t.text.clone()))
        .collect();
    let related_count = related.len();
    let work_read_count = related.iter().filter(|r| r.work.is_some()).count();
    let tags_count = history.tags.len();
    let history_hits_count = history.hits.len();
    let planned_count = planned.len();
    show(StepKind::Start, None);
    let watch = |event: &gitoodo_core::orchestrator_chat::ChatEvent| {
        if let Some(step) = step_of(event, checkout.as_deref()) {
            show(step.kind, step.detail);
        }
    };
    let result = crate::agent::role_ask_any(
        &state,
        AgentStep::Drafting,
        "inquiry_draft",
        Some(checkout.clone()),
        &images,
        DRAFT_WAIT,
        |config| {
            let agent_reads = config.research == gitoodo_core::agent::Research::RepoAndWeb;
            reads_files.store(agent_reads, std::sync::atomic::Ordering::Relaxed);
            show(StepKind::Start, None);
            let research = Research {
                reads_files: agent_reads,
                files_at: files_at.clone(),
                profile: profile.clone(),
                history: history.clone(),
                related: related.clone(),
                planned: planned.clone(),
                attachments: attachments.clone(),
                same_repo,
            };
            inquiry::inquiry_prompt(&request, &internals, &research)
        },
        watch,
        |_, answer, _| reply::read_draft(&answer, &internals, mail),
    )
    .await;
    drop(folder);
    let reads_files = reads_files.load(std::sync::atomic::Ordering::Relaxed);
    tracing::info!(
        event = "inquiry.drafted",
        kind = ?request.source.from,
        comments = request.source.comments.len(),
        words = words.len(),
        related = related_count,
        work_read = work_read_count,
        tags = tags_count,
        history_hits = history_hits_count,
        planned = planned_count,
        reads_files,
        images = files.images.len(),
        texts = files.texts.len(),
        ok = result.is_ok(),
        "a reply to an inquiry was drafted"
    );
    result.map(|(_, draft)| draft)
}

#[derive(Debug, Serialize)]
pub struct InquiryPosted {
    /// Web address of the posted reply.
    pub url: String,
}

/// Posts `body` on the linked issue or pull request with the account that reaches its forge,
/// after the person confirmed target and account. No note follows: there is no internal issue.
#[tauri::command]
pub async fn inquiry_post(
    accounts: State<'_, Accounts>,
    state: State<'_, AppState>,
    origin_url: String,
    body: String,
) -> Result<InquiryPosted, CmdError> {
    let origin = reply::parse_item_url(&origin_url)
        .ok_or_else(|| refused("no_origin", "not an issue address"))?;
    let all = state.snapshot().accounts;
    let Some((config, path)) = reply::account_for(&origin, &all).map(|(a, p)| (a.clone(), p))
    else {
        return Err(refused(
            "no_account",
            "no account of the app reaches the link",
        ));
    };
    let adapter = accounts.cmd_adapter(&config)?;
    let item = if origin.pull {
        IssueKind::Pull
    } else {
        IssueKind::Issue
    };
    let posted = reply::post::post_on_item(
        adapter.as_ref(),
        config.kind,
        &path,
        origin.number,
        item,
        &body,
    )
    .await;
    tracing::info!(
        event = "inquiry.posted",
        host = %origin.host(),
        pull = origin.pull,
        ok = posted.is_ok(),
        chars = body.chars().count(),
        "a reply to an inquiry was posted"
    );
    let comment = posted.map_err(CmdError::from)?;
    Ok(InquiryPosted {
        url: crate::reply::web_url(&config, &comment.html_url),
    })
}

/// How long one translation may take.
const TRANSLATE_WAIT: Duration = Duration::from_secs(90);

/// The translations of this run, per hash of text and target language.
static TRANSLATIONS: Mutex<Option<translate::TranslationCache>> = Mutex::new(None);

fn cached_translation(text: &str, target: &str) -> Option<String> {
    TRANSLATIONS
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .as_ref()
        .and_then(|cache| cache.get(text, target))
}

fn keep_translation(text: &str, target: &str, translation: &str) {
    TRANSLATIONS
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .get_or_insert_with(translate::TranslationCache::default)
        .put(text, target, translation.to_owned());
}

#[derive(Debug, Serialize)]
pub struct InquiryTranslation {
    pub text: String,
    /// It came from the cache: no agent ran.
    pub cached: bool,
}

/// Translates `text` (the inquiry or the drafted reply) from the guessed language `source` into
/// the app language `target`, only for the person to read; on the smallest model of the drafting
/// step's agents. The same text in the same language is translated once per run. Needs the AI
/// assist consent; refused in the store build.
#[tauri::command]
pub async fn inquiry_translate(
    state: State<'_, AppState>,
    text: String,
    source: Option<String>,
    target: String,
) -> Result<InquiryTranslation, CmdError> {
    let settings = state.snapshot();
    crate::agent::gate(cfg!(feature = "store"), settings.ai.agent_consent)?;
    let Some(language) = translate::language_name(&target) else {
        return Err(
            gitoodo_core::answer::AnswerError::Invalid("not an app language".into()).into(),
        );
    };
    if text.trim().is_empty() {
        return Err(gitoodo_core::answer::AnswerError::Invalid("the text is empty".into()).into());
    }
    if let Some(done) = cached_translation(&text, &target) {
        return Ok(InquiryTranslation {
            text: done,
            cached: true,
        });
    }
    let result = crate::agent::role_ask_small(
        &state,
        AgentStep::Drafting,
        "inquiry_translate",
        TRANSLATE_WAIT,
        |_| {
            translate::translate_prompt(
                &text,
                source.as_deref().and_then(translate::source_language_name),
                language,
            )
        },
        |_, answer, _| translate::clean_translation(&answer),
    )
    .await;
    tracing::info!(
        event = "inquiry.translated",
        target = %target,
        chars = text.chars().count(),
        ok = result.is_ok(),
        "an inquiry or its reply was translated for reading"
    );
    let (_, done) = result?;
    keep_translation(&text, &target, &done);
    Ok(InquiryTranslation {
        text: done,
        cached: false,
    })
}

#[cfg(test)]
mod translation_tests {
    use super::*;

    #[test]
    fn a_kept_translation_is_found_again_by_its_text() {
        let text = "Hello from the translation cache test";
        assert_eq!(cached_translation(text, "de"), None);
        keep_translation(text, "de", "Hallo aus dem Test");
        assert_eq!(
            cached_translation(&format!("{text}\n"), "de").as_deref(),
            Some("Hallo aus dem Test")
        );
        assert_eq!(cached_translation(text, "es"), None);
    }
}
