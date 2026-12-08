//! The app's memory page (#2075, part of #2070): one request in, the memory as the page shows it
//! out. Every change goes through the same [`Store`] and checks as `gitoodo memory`, made by a
//! person ([`Origin::Human`]). A refusal comes back as a code with its values, which the app words
//! in the user's language; it never quotes the refused text.

use super::batch::BatchChange;
use super::documents::{Document, DocumentInput};
use super::guard::SecretKind;
use super::optimize::{self, Run, Savings};
use super::{Edit, Entry, Filter, Kind, MemoryError, NewEntry, Origin, Scope, Status, Store};
use super::{MAX_TEXT_CHARS, Version};
use crate::automations::prompt::AutomationsConfig;
use crate::knowledge::{discover, scan};
use serde::{Deserialize, Serialize};
use std::path::Path;

/// Optimisation runs the page lists, newest first.
pub const RUNS_SHOWN: usize = 10;

/// What the page asks for.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum Request {
    List,
    Add {
        scope: Scope,
        kind: Kind,
        text: String,
        #[serde(default)]
        pinned: bool,
    },
    /// `None` keeps a field.
    Edit {
        id: i64,
        #[serde(default)]
        scope: Option<Scope>,
        #[serde(default)]
        kind: Option<Kind>,
        #[serde(default)]
        text: Option<String>,
        #[serde(default)]
        status: Option<Status>,
        #[serde(default)]
        pinned: Option<bool>,
    },
    /// One change for the entries in `ids` (the selection, or a single entry): Remember,
    /// Remove (archive) and its undo, Change scope ([`BatchChange`]).
    Batch {
        ids: Vec<i64>,
        #[serde(flatten)]
        change: BatchChange,
    },
    /// Deletes archived entries and their history for good; any other entry is refused.
    Delete {
        ids: Vec<i64>,
    },
    /// The entry's versions, newest first, in [`Reply::history`].
    History {
        id: i64,
    },
    /// Sets the entry back to `version` as a new version; the reply carries the history again.
    Revert {
        id: i64,
        version: i64,
    },
    /// "Optimise with AI": asks the background service for a run ([`optimize::request`]).
    Optimize,
    /// Approves waiting changes of a run: `change` names one, `None` all; `cut` instead accepts
    /// one rule cut for this installation's worker briefs.
    Approve {
        run: i64,
        #[serde(default)]
        change: Option<usize>,
        #[serde(default)]
        cut: Option<usize>,
    },
    /// Rejects waiting changes (`None`: all) or, with `cut`, a proposed rule cut.
    Reject {
        run: i64,
        #[serde(default)]
        change: Option<usize>,
        #[serde(default)]
        cut: Option<usize>,
    },
    /// Undoes applied changes (`None`: all of the run), one removal, or with `cut` an accepted
    /// rule cut.
    Undo {
        run: i64,
        #[serde(default)]
        change: Option<usize>,
        #[serde(default)]
        cut: Option<usize>,
    },
    /// "Delete entry" on a waiting change: its entries are archived with their history and the
    /// change is settled ([`Store::remove_change`]); [`Request::Undo`] of it brings them back.
    RemoveEntries {
        run: i64,
        change: usize,
    },
    /// A person's note on entries for the next optimisation run ([`Store::review_entries`]);
    /// an empty `text` withdraws it.
    Review {
        ids: Vec<i64>,
        text: String,
    },
    /// Adds a reference document (`id` none) or replaces one's fields
    /// ([`super::documents`]). `replaces` names a pointer entry the document takes the place
    /// of: it is archived in the same request ("Target not readable – take the content over?").
    SaveDocument {
        #[serde(default)]
        id: Option<i64>,
        document: DocumentInput,
        #[serde(default)]
        replaces: Option<i64>,
    },
    /// Archives (`active: false`) or restores a document.
    DocumentStatus {
        id: i64,
        active: bool,
    },
    /// Deletes an archived document and its history for good.
    DeleteDocument {
        id: i64,
    },
    /// The text of a PDF the person picked, base64 encoded, in [`Reply::extracted`].
    ReadPdf {
        data: String,
    },
    /// The one-time scan of the user-level instruction files and the documents they reference:
    /// proposals in [`Reply::proposals`], nothing is stored.
    Scan,
    /// The person went through the scan's proposals or does not want it: it is offered no more.
    ScanDone,
    /// "Find proposals": files and folders the instruction files lead to
    /// ([`crate::knowledge::discover`]), in [`Reply::discovered`]; nothing is stored.
    Discover,
    /// Adopts the file or folder at `path` (`~/…` or absolute) as a reference document, as the
    /// person confirmed it; the proposals afterwards are in [`Reply::discovered`].
    Adopt {
        path: String,
        #[serde(default)]
        title: Option<String>,
        #[serde(default)]
        aliases: Vec<String>,
    },
    /// Dismisses the proposal for `path` for good; the proposals afterwards are in
    /// [`Reply::discovered`].
    Dismiss {
        path: String,
    },
}

/// Where the person's home folder is and how its environment names the agents' folders, for
/// the pointer check and the scan. Without it neither is done.
#[derive(Clone, Copy)]
pub struct Home<'a> {
    pub dir: &'a Path,
    pub env: &'a dyn Fn(&str) -> Option<String>,
}

/// A memory entry that only points to a file this computer cannot read.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Pointer {
    pub id: i64,
    /// The file as the entry names it.
    pub target: String,
}

/// Why a request was refused.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "code", rename_all = "snake_case")]
pub enum Refusal {
    Empty,
    TooLong {
        chars: usize,
        max: usize,
    },
    Secret {
        kind: SecretKind,
    },
    InvalidScope,
    NotFound {
        id: i64,
    },
    /// Only an archived entry is deleted for good; a restore only undoes a removal.
    NotArchived {
        id: i64,
    },
    NoVersion {
        id: i64,
        version: i64,
    },
    /// The file is damaged; it is left untouched.
    Corrupt,
    /// The file was written by a newer build.
    NewerSchema,
    NoRun {
        run: i64,
    },
    NoChange {
        run: i64,
        index: usize,
    },
    /// The change is no longer in the state the action needs (applied, stale, …).
    ChangeState {
        index: usize,
        state: &'static str,
    },
    /// An entry the change wrote was changed since, so it keeps that change (the run notes why).
    NotUndone {
        indexes: Vec<usize>,
    },
    /// The optimisation automation is switched off; it is switched on in Settings → Automations.
    JobOff,
    /// Only an active or proposed entry takes a note for the optimisation.
    NotInUse {
        id: i64,
    },
    NoteTooLong {
        chars: usize,
        max: usize,
    },
    /// The rule cut is no longer in the state the action needs.
    CutState {
        index: usize,
        state: &'static str,
    },
    /// Gitoodo's own text of the rule changed since the cut was proposed (or the cut lost a
    /// placeholder): it was not accepted; the run says why.
    CutStale {
        index: usize,
    },
    /// The proposed entry was decided already, elsewhere (the memory page, another window, the
    /// phone): it waits for no decision any more (#2236).
    Decided {
        id: i64,
    },
    /// A reference document without a title.
    NoTitle,
    TitleTooLong {
        chars: usize,
        max: usize,
    },
    /// A reference document without a one-line summary.
    NoSummary,
    SummaryTooLong {
        chars: usize,
        max: usize,
    },
    TooManyAliases {
        max: usize,
    },
    AliasTooLong {
        chars: usize,
        max: usize,
    },
    /// Another active document answers to `name` already.
    DuplicateDocument {
        name: String,
    },
    /// The picked PDF has no text that can be read (a scan, an encrypted file).
    NoPdfText,
    /// The file or folder cannot become a reference document. `rule` says why a path looks like a
    /// secret (the rule and what it matched); `choices` are subfolders to pick instead of a folder
    /// too broad.
    NotAdoptable {
        reason: crate::knowledge::discover::AdoptProblem,
        #[serde(skip_serializing_if = "Option::is_none")]
        rule: Option<crate::knowledge::discover::SecretRule>,
        #[serde(skip_serializing_if = "Vec::is_empty")]
        choices: Vec<String>,
    },
    /// Anything else (a file that cannot be written); `detail` is for the log, in English.
    Failed {
        detail: String,
    },
}

impl From<MemoryError> for Refusal {
    fn from(error: MemoryError) -> Self {
        match error {
            MemoryError::Empty => Self::Empty,
            MemoryError::TooLong { chars } => Self::TooLong {
                chars,
                max: MAX_TEXT_CHARS,
            },
            MemoryError::Secret(kind) => Self::Secret { kind },
            MemoryError::InvalidScope(_) => Self::InvalidScope,
            MemoryError::NotFound(id) => Self::NotFound { id },
            MemoryError::NotArchived(id) => Self::NotArchived { id },
            MemoryError::NoVersion { id, version } => Self::NoVersion { id, version },
            MemoryError::Corrupt => Self::Corrupt,
            MemoryError::NewerSchema { .. } => Self::NewerSchema,
            MemoryError::NoRun(run) => Self::NoRun { run },
            MemoryError::NoChange { run, index } => Self::NoChange { run, index },
            MemoryError::ChangeState { index, state } => Self::ChangeState { index, state },
            MemoryError::NotInUse(id) => Self::NotInUse { id },
            MemoryError::NoteTooLong { chars } => Self::NoteTooLong {
                chars,
                max: optimize::MAX_NOTE_CHARS,
            },
            MemoryError::CutState { index, state } => Self::CutState { index, state },
            MemoryError::Document(error) => {
                use super::documents::{self as d, DocumentError as E};
                match error {
                    E::NoTitle => Self::NoTitle,
                    E::TitleTooLong(chars) => Self::TitleTooLong {
                        chars,
                        max: d::MAX_TITLE_CHARS,
                    },
                    E::NoSummary => Self::NoSummary,
                    E::SummaryTooLong(chars) => Self::SummaryTooLong {
                        chars,
                        max: d::MAX_SUMMARY_CHARS,
                    },
                    E::TooManyAliases => Self::TooManyAliases {
                        max: d::MAX_ALIASES,
                    },
                    E::AliasTooLong(chars) => Self::AliasTooLong {
                        chars,
                        max: d::MAX_ALIAS_CHARS,
                    },
                    E::Duplicate(name) => Self::DuplicateDocument { name },
                    E::Folder(error) => {
                        use crate::knowledge::discover::AdoptProblem as P;
                        use crate::knowledge::folder::FolderError as F;
                        Self::NotAdoptable {
                            reason: match error {
                                F::Missing => P::Missing,
                                F::Empty => P::EmptyFolder,
                            },
                            rule: None,
                            choices: Vec::new(),
                        }
                    }
                }
            }
            other => Self::Failed {
                detail: other.to_string(),
            },
        }
    }
}

/// One optimisation run with its savings.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct RunView {
    #[serde(flatten)]
    pub run: Run,
    pub savings: Savings,
}

/// The memory as the page shows it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct View {
    /// Every entry, archived and disputed ones included: pinned first, then oldest first.
    pub entries: Vec<Entry>,
    /// The newest [`RUNS_SHOWN`] optimisation runs, newest first.
    pub runs: Vec<RunView>,
    /// A run was asked for and has not happened yet.
    pub requested: bool,
    /// The optimisation automation exists and is switched off: the button cannot start a run.
    pub job_off: bool,
    /// Repositories an entry can apply to: the configured ones, then those entries name.
    pub repos: Vec<Scope>,
    /// The reference documents, active ones first.
    pub documents: Vec<Document>,
    /// Entries in use that only point to a file this computer cannot read.
    pub pointers: Vec<Pointer>,
    /// The scan of the instruction files is offered: not done or dismissed yet, and there is an
    /// instruction file to read.
    pub scan_offered: bool,
}

/// The page after a request: `refused` says why the request did nothing. `view` is absent only
/// when the memory file cannot be opened.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Reply {
    pub view: Option<View>,
    pub refused: Option<Refusal>,
    /// The entry's versions, newest first, after [`Request::History`] and [`Request::Revert`].
    pub history: Option<Vec<Version>>,
    /// The text of the PDF after [`Request::ReadPdf`].
    #[serde(skip_serializing_if = "Option::is_none")]
    pub extracted: Option<String>,
    /// The proposed documents after [`Request::Scan`].
    #[serde(skip_serializing_if = "Option::is_none")]
    pub proposals: Option<Vec<scan::Proposal>>,
    /// The discovered files and folders after [`Request::Discover`], [`Request::Adopt`] and
    /// [`Request::Dismiss`].
    #[serde(skip_serializing_if = "Option::is_none")]
    pub discovered: Option<Vec<discover::Proposal>>,
    /// The document [`Request::Adopt`] added, with what it left out.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub adopted: Option<Adopted>,
}

/// The document [`Request::Adopt`] added: which one, and what of the folder it left out because
/// it looks like a secret (relative paths, folders ending in `/`; never their content).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Adopted {
    pub id: i64,
    pub title: String,
    pub left_out: Vec<String>,
}

/// What a request gives back besides the view.
#[derive(Default)]
struct Extra {
    history: Option<Vec<Version>>,
    extracted: Option<String>,
    proposals: Option<Vec<scan::Proposal>>,
    discovered: Option<Vec<discover::Proposal>>,
    adopted: Option<Adopted>,
}

/// Handles `request` against the memory in `config_dir` (the automation job file is there too)
/// and the optimisation markers in `state_dir`. `repos` are the configured repositories.
/// Without the home folder: no pointer check and no scan ([`handle_at`]).
#[must_use]
pub fn handle(config_dir: &Path, state_dir: &Path, repos: &[Scope], request: Request) -> Reply {
    handle_at(config_dir, state_dir, repos, None, request)
}

/// [`handle`] with the person's home folder: entries that only point to a file it cannot read
/// are flagged, and the instruction files there are scanned on request.
#[must_use]
pub fn handle_at(
    config_dir: &Path,
    state_dir: &Path,
    repos: &[Scope],
    home: Option<Home<'_>>,
    request: Request,
) -> Reply {
    let mut store = match Store::open_in(config_dir) {
        Ok(store) => store,
        Err(error) => {
            return Reply {
                view: None,
                refused: Some(error.into()),
                history: None,
                extracted: None,
                proposals: None,
                discovered: None,
                adopted: None,
            };
        }
    };
    // An accepted rule cut whose rule Gitoodo changed since goes stale before the page shows it.
    if let Err(error) = store.rule_overrides(&optimize::harness_rules()) {
        tracing::warn!(event = "memory.rule_overrides_unreadable", error = %error);
    }
    let (refused, extra) = match apply(&mut store, config_dir, state_dir, home, request) {
        Ok(extra) => (None, extra),
        Err(refusal) => (Some(refusal), Extra::default()),
    };
    match view(&store, config_dir, state_dir, repos, home) {
        Ok(view) => Reply {
            view: Some(view),
            refused,
            history: extra.history,
            extracted: extra.extracted,
            proposals: extra.proposals,
            discovered: extra.discovered,
            adopted: extra.adopted,
        },
        Err(error) => Reply {
            view: None,
            refused: Some(refused.unwrap_or_else(|| error.into())),
            history: extra.history,
            extracted: extra.extracted,
            proposals: extra.proposals,
            discovered: extra.discovered,
            adopted: extra.adopted,
        },
    }
}

/// A document's refusals name its own limits.
fn document_refusal(error: MemoryError) -> Refusal {
    match error {
        MemoryError::TooLong { chars } => Refusal::TooLong {
            chars,
            max: super::documents::MAX_DOCUMENT_CHARS,
        },
        other => other.into(),
    }
}

/// The documents and other sources the scan already knows: what existing documents came from.
fn known_sources(store: &Store) -> Result<Vec<String>, MemoryError> {
    Ok(store
        .documents()?
        .into_iter()
        .filter_map(|d| d.source)
        .collect())
}

fn newest_first(store: &Store, id: i64) -> Result<Vec<Version>, MemoryError> {
    let mut versions = store.history(id)?;
    versions.reverse();
    Ok(versions)
}

/// The requests about reference documents (`internal-notes`).
fn document_request(
    store: &mut Store,
    config_dir: &Path,
    home: Option<Home<'_>>,
    request: Request,
) -> Result<Extra, Refusal> {
    let person = Origin::Human;
    match request {
        Request::SaveDocument {
            id,
            document,
            replaces,
        } => {
            match id {
                Some(id) => store.edit_document(id, &document, person),
                None => store.add_document(&document, person),
            }
            .map_err(document_refusal)?;
            if let Some(entry) = replaces {
                store.archive(entry, person)?;
            }
        }
        Request::DocumentStatus { id, active } => {
            let status = if active {
                Status::Active
            } else {
                Status::Archived
            };
            store.set_document_status(id, status, person)?;
        }
        Request::DeleteDocument { id } => store.delete_document(id)?,
        Request::ReadPdf { data } => {
            use base64::Engine as _;
            let bytes = base64::engine::general_purpose::STANDARD
                .decode(data.trim())
                .map_err(|_| Refusal::NoPdfText)?;
            let text = scan::pdf_text(&bytes).ok_or(Refusal::NoPdfText)?;
            return Ok(Extra {
                extracted: Some(text),
                ..Extra::default()
            });
        }
        Request::Scan => {
            let proposals = home.map_or_else(Vec::new, |home| {
                known_sources(store)
                    .map(|known| scan::scan(home.dir, home.env, &known))
                    .unwrap_or_default()
            });
            return Ok(Extra {
                proposals: Some(proposals),
                ..Extra::default()
            });
        }
        Request::ScanDone => store.set_knowledge_mark(scan::MARK)?,
        Request::Discover => return discovered(store, config_dir, home),
        Request::Adopt {
            path,
            title,
            aliases,
        } => {
            let Some(home_ref) = home else {
                return Err(Refusal::NotAdoptable {
                    reason: discover::AdoptProblem::Missing,
                    rule: None,
                    choices: Vec::new(),
                });
            };
            let ctx = discover_context(config_dir, home_ref);
            let doc = discover::adopt(store, &ctx, &path, title.as_deref(), &aliases).map_err(
                |e| match e {
                    discover::AdoptError::Problem(refused) => Refusal::NotAdoptable {
                        reason: refused.problem,
                        rule: refused.rule,
                        choices: refused.choices,
                    },
                    discover::AdoptError::Memory(error) => document_refusal(error),
                },
            )?;
            let mut extra = discovered(store, config_dir, home)?;
            extra.adopted = Some(Adopted {
                id: doc.id,
                title: doc.title.clone(),
                left_out: doc
                    .files
                    .iter()
                    .filter(|f| f.secret())
                    .map(|f| f.path.clone())
                    .collect(),
            });
            return Ok(extra);
        }
        Request::Dismiss { path } => {
            discover::dismiss(store, &path)?;
            return discovered(store, config_dir, home);
        }
        _ => {}
    }
    Ok(Extra::default())
}

/// Where discovery starts on this computer; Gitoodo's state folder is never entered either.
fn discover_context(config_dir: &Path, home: Home<'_>) -> discover::Context {
    let state_dir = crate::paths::state_dir().ok();
    discover::context(config_dir, state_dir.as_deref(), home.dir, home.env)
}

/// The discovered proposals; none without the home folder.
fn discovered(store: &Store, config_dir: &Path, home: Option<Home<'_>>) -> Result<Extra, Refusal> {
    let list = match home {
        Some(home) => discover::proposals(store, &discover_context(config_dir, home))?,
        None => Vec::new(),
    };
    Ok(Extra {
        discovered: Some(list),
        ..Extra::default()
    })
}

fn apply(
    store: &mut Store,
    config_dir: &Path,
    state_dir: &Path,
    home: Option<Home<'_>>,
    request: Request,
) -> Result<Extra, Refusal> {
    let person = Origin::Human;
    match request {
        Request::List => {}
        Request::Add {
            scope,
            kind,
            text,
            pinned,
        } => {
            store.add(NewEntry {
                scope,
                kind,
                text,
                origin: person,
                status: Status::Active,
                pinned,
            })?;
        }
        Request::Edit {
            id,
            scope,
            kind,
            text,
            status,
            pinned,
        } => {
            let edit = Edit {
                scope,
                kind,
                text,
                status,
                pinned,
            };
            store.edit(id, edit, person)?;
        }
        Request::Batch { ids, change } => {
            store.change_many(&ids, &change, person)?;
        }
        Request::Delete { ids } => store.delete_archived(&ids)?,
        Request::History { id } => {
            return Ok(Extra {
                history: Some(newest_first(store, id)?),
                ..Extra::default()
            });
        }
        Request::Revert { id, version } => {
            store.revert(id, version, person)?;
            return Ok(Extra {
                history: Some(newest_first(store, id)?),
                ..Extra::default()
            });
        }
        request @ (Request::SaveDocument { .. }
        | Request::DocumentStatus { .. }
        | Request::DeleteDocument { .. }
        | Request::ReadPdf { .. }
        | Request::Scan
        | Request::ScanDone
        | Request::Discover
        | Request::Adopt { .. }
        | Request::Dismiss { .. }) => return document_request(store, config_dir, home, request),
        Request::Optimize => {
            if job_off(config_dir) {
                return Err(Refusal::JobOff);
            }
            optimize::request(config_dir, state_dir)
                .map_err(|detail| Refusal::Failed { detail })?;
        }
        Request::Approve {
            run,
            cut: Some(cut),
            ..
        } => {
            let after = store.apply_cut(run, cut, &optimize::harness_rules())?;
            if after
                .cuts
                .iter()
                .any(|c| c.index == cut && c.state == optimize::CutState::Stale)
            {
                return Err(Refusal::CutStale { index: cut });
            }
        }
        Request::Approve { run, change, .. } => {
            store.approve_optimization(run, change, person)?;
        }
        Request::Reject { run, change, cut } => {
            store.reject_optimization(run, change, cut)?;
        }
        Request::Undo {
            run,
            cut: Some(cut),
            ..
        } => {
            store.undo_cut(run, cut)?;
        }
        Request::RemoveEntries { run, change } => {
            store.remove_change(run, change, person)?;
        }
        Request::Review { ids, text } => store.review_entries(&ids, &text)?,
        Request::Undo { run, change, .. } => {
            let asked: Vec<usize> = store
                .optimization(run)?
                .changes
                .iter()
                .filter(|c| matches!(c.state, optimize::State::Applied | optimize::State::Removed))
                .filter(|c| change.is_none_or(|i| i == c.index))
                .map(|c| c.index)
                .collect();
            let after = store.undo_optimization(run, change, person)?;
            let indexes: Vec<usize> = after
                .changes
                .iter()
                .filter(|c| {
                    matches!(c.state, optimize::State::Applied | optimize::State::Removed)
                        && asked.contains(&c.index)
                })
                .map(|c| c.index)
                .collect();
            if !indexes.is_empty() {
                return Err(Refusal::NotUndone { indexes });
            }
        }
    }
    Ok(Extra::default())
}

/// The job is in the job file and switched off. A missing job is added by a request.
fn job_off(config_dir: &Path) -> bool {
    AutomationsConfig::load(config_dir)
        .ok()
        .and_then(|config| config.find(optimize::JOB_ID).map(|job| !job.enabled))
        .unwrap_or(false)
}

fn view(
    store: &Store,
    config_dir: &Path,
    state_dir: &Path,
    configured: &[Scope],
    home: Option<Home<'_>>,
) -> Result<View, MemoryError> {
    let entries = store.list(&Filter {
        statuses: Vec::new(),
        ..Filter::default()
    })?;
    let runs = store
        .optimizations(RUNS_SHOWN)?
        .into_iter()
        .map(|run| RunView {
            savings: run.savings(),
            run,
        })
        .collect();
    let mut repos: Vec<Scope> = Vec::new();
    for scope in configured
        .iter()
        .chain(entries.iter().map(|e| &e.scope))
        .filter(|s| **s != Scope::Global)
    {
        if !repos.contains(scope) {
            repos.push(scope.clone());
        }
    }
    let pointers = home.map_or_else(Vec::new, |home| {
        entries
            .iter()
            .filter_map(|e| {
                crate::knowledge::unreadable_target(e, home.dir)
                    .map(|target| Pointer { id: e.id, target })
            })
            .collect()
    });
    let scan_offered = home
        .is_some_and(|home| !scan::instruction_files(home.dir, home.env).is_empty())
        && store.knowledge_mark(scan::MARK)?.is_none();
    Ok(View {
        entries,
        runs,
        requested: optimize::requested(state_dir),
        job_off: job_off(config_dir),
        repos,
        documents: store.documents()?,
        pointers,
        scan_offered,
    })
}

#[cfg(test)]
mod tests;
