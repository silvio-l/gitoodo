//! Workers learn (#2073, part of #2070): `gitoodo worker remember` proposes an entry,
//! `gitoodo worker dispute` reports one as wrong or outdated.
//!
//! - A proposal that says what an entry already says (the same words, or nearly: see
//!   [`similar`]) is merged into it: the entry counts the issue as a sighting and no second entry
//!   is made.
//! - A proposed entry becomes active when a person approves it (`gitoodo memory edit --status
//!   active`) or when workers of [`CONFIRMING_ISSUES`] different issues proposed it. Runs of the
//!   same issue count once, so a worker started again on its issue cannot confirm its own note.
//!   An archived or disputed entry stays as it is: a person put it aside.
//! - A disputed entry is kept with the worker's reason and is no longer given to workers until a
//!   person restores it (`--status active`) or archives it.
//! - Texts and reasons go through the same secret check as every entry ([`super::guard`]).
//! - Proposals are few and short (#2236): at most [`MAX_PROPOSAL_WORDS`] words and
//!   [`MAX_PROPOSAL_TOKENS`] tokens, and a run makes at most [`MAX_PROPOSALS_PER_RUN`] new entry. A
//!   proposal that only repeats an entry is merged into it as before and counts toward nothing.
//!   What is refused says why, so the worker can shorten or drop it.
//! - Memory keeps only lessons for every repository (#2241). `--scope repo` writes a note of the
//!   worker's repository ([`crate::repo_context::notes`]): no memory entry, no card under "Asked of
//!   me"; the context optimisation takes it into the repository's context files. A proposal for
//!   every repository goes through [`crate::repo_context::scope::classify`] first: when it names
//!   the repository, its code, its tests or its libraries it becomes that repository's note; when
//!   the rules cannot tell, the worker (its model) decides and sends it again with
//!   `--everywhere` or with `--scope repo`.

use super::{
    Change, Entry, Filter, Kind, MemoryError, NewEntry, Origin, Scope, ScopeFilter, Status, Store,
    validate_text,
};
use crate::repo_context::notes::NoteOutcome;
use crate::repo_context::scope::{Verdict, classify};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

/// The number of different issues whose workers must propose an entry before it becomes active
/// without a person's approval.
pub const CONFIRMING_ISSUES: i64 = 3;
/// The longest reason a dispute takes, in characters.
pub const MAX_REASON_CHARS: usize = 500;
/// The most words a worker's proposal takes (#2236): one sentence a later run needs.
pub const MAX_PROPOSAL_WORDS: usize = 40;
/// The most tokens a worker's proposal takes ([`super::estimate_tokens`]): 40 plain words fit with
/// room to spare, a text of long paths or identifiers does not.
pub const MAX_PROPOSAL_TOKENS: usize = 80;
/// The most new entries one worker run proposes (#2236); merges into an existing entry do not
/// count.
pub const MAX_PROPOSALS_PER_RUN: i64 = 1;
/// How much of their words two texts must share to count as the same entry ([`similar`]).
const NEAR: f64 = 0.7;

/// Where a worker's proposal applies: everywhere, or in its own repository.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LearnScope {
    Global,
    Repo,
}

impl LearnScope {
    /// `global` or `repo`, as `gitoodo worker remember --scope` spells it.
    #[must_use]
    pub fn parse(word: &str) -> Option<Self> {
        match word {
            "global" => Some(Self::Global),
            "repo" => Some(Self::Repo),
            _ => None,
        }
    }
}

/// What a worker asks of the memory: the request `gitoodo worker remember|dispute` hands to the
/// dispatcher (or, on a satellite, to the main host), which knows the worker's issue.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
pub enum WorkerMemory {
    /// Propose an entry.
    Remember {
        scope: LearnScope,
        kind: Kind,
        text: String,
        /// It is what a person answered to a question, which holds beyond the issue.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        from_answer: bool,
        /// The worker confirms that a global proposal holds in every repository, where the rules
        /// of [`crate::repo_context::scope::classify`] cannot tell (#2241).
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        everywhere: bool,
    },
    /// Report entry `id` as wrong or outdated.
    Dispute { id: i64, reason: String },
    /// Read the person's reference documents (`gitoodo knowledge list|show|search`): only
    /// reads, and the answer is the text the worker prints ([`crate::knowledge::answer`]).
    Knowledge {
        query: crate::knowledge::Query,
        /// The answer as JSON (`--json`).
        #[serde(default)]
        json: bool,
    },
}

impl WorkerMemory {
    /// The size of the worker's own input, for the request limits.
    #[must_use]
    pub fn size(&self) -> usize {
        match self {
            Self::Remember { text, .. } => text.len(),
            Self::Dispute { reason, .. } => reason.len(),
            Self::Knowledge { query, .. } => query.size(),
        }
    }
}

/// A worker's proposal.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Proposal {
    pub scope: Scope,
    pub kind: Kind,
    pub text: String,
    /// The issue key of the worker's run (`account/owner/repo#n`).
    pub issue: String,
    /// The worker run (its run id, #749): its new entries are limited and share one card.
    /// `None` where no run is known (tests, older callers): no per-run limit then.
    pub run: Option<String>,
    pub from_answer: bool,
}

/// Checks the size of a worker's proposal (#2236): at most [`MAX_PROPOSAL_WORDS`] words and
/// [`MAX_PROPOSAL_TOKENS`] tokens.
///
/// # Errors
/// [`MemoryError::TooManyWords`] or [`MemoryError::TooManyTokens`].
pub fn check_proposal_size(text: &str) -> Result<(), MemoryError> {
    let words = text.split_whitespace().count();
    if words > MAX_PROPOSAL_WORDS {
        return Err(MemoryError::TooManyWords { words });
    }
    let tokens = super::estimate_tokens(text);
    if tokens > MAX_PROPOSAL_TOKENS {
        return Err(MemoryError::TooManyTokens { tokens });
    }
    Ok(())
}

/// What a proposal did.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Outcome {
    /// A new proposed entry.
    New,
    /// Merged into an entry that says the same; its status did not change.
    Known,
    /// Merged into a proposed entry, which workers of enough issues have now proposed: active.
    Confirmed,
}

/// The entry a proposal made or was merged into.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Learned {
    pub entry: Entry,
    pub outcome: Outcome,
}

/// Words that turn a statement around: two texts that differ in one never say the same.
const NEGATIONS: &[&str] = &[
    "not", "never", "no", "don't", "dont", "doesn't", "isn't", "can't", "cannot", "without",
    "nicht", "nie", "niemals", "kein", "keine", "keinen", "ohne",
];
/// Filler words that do not tell two notes apart.
const STOPWORDS: &[&str] = &[
    "a", "an", "the", "of", "to", "in", "on", "at", "for", "and", "or", "is", "are", "be", "it",
    "its", "this", "that", "with", "by", "from", "as", "der", "die", "das", "ein", "eine", "und",
    "oder", "ist", "im", "am", "zu", "mit", "von", "für", "den", "dem", "des", "auf",
];

/// The words of `text`: lower case, without the punctuation around them. Identifiers (with a
/// digit or one of `-_/.:@\=`, such as names, paths and numbers) and negations are `markers`,
/// which must agree exactly; the other words, without filler, are `words`.
fn words(text: &str) -> (Vec<String>, BTreeSet<String>, BTreeSet<String>) {
    let mut all = Vec::new();
    let (mut markers, mut plain) = (BTreeSet::new(), BTreeSet::new());
    for raw in text.split_whitespace() {
        let token = raw
            .trim_matches(|c: char| ",;:!?()[]{}\"'`«»„“”‘’*<>.".contains(c))
            .to_lowercase();
        if token.is_empty() {
            continue;
        }
        all.push(token.clone());
        if NEGATIONS.contains(&token.as_str())
            || token
                .chars()
                .any(|c| c.is_ascii_digit() || "-_/.:@\\=".contains(c))
        {
            markers.insert(token);
        } else if !STOPWORDS.contains(&token.as_str()) {
            plain.insert(token);
        }
    }
    (all, markers, plain)
}

/// How alike two texts are, from 0 (not the same entry) to 1 (the same words). Texts say the same
/// when their identifiers and negations agree and they share at least [`NEAR`] of their other
/// words; wording, order, case and punctuation do not matter.
#[must_use]
pub fn similarity(a: &str, b: &str) -> f64 {
    let (all_a, markers_a, words_a) = words(a);
    let (all_b, markers_b, words_b) = words(b);
    if all_a == all_b {
        return 1.0;
    }
    if markers_a != markers_b {
        return 0.0;
    }
    let union = words_a.union(&words_b).count();
    if union == 0 {
        // Identifiers only, and they agree.
        return if markers_a.is_empty() { 0.0 } else { 1.0 };
    }
    let shared = words_a.intersection(&words_b).count();
    #[expect(clippy::cast_precision_loss, reason = "word counts of short notes")]
    let score = shared as f64 / union as f64;
    if score >= NEAR { score } else { 0.0 }
}

/// Whether `a` and `b` say the same ([`similarity`]).
#[must_use]
pub fn similar(a: &str, b: &str) -> bool {
    similarity(a, b) > 0.0
}

/// Checks and normalises a dispute's reason: trimmed, not empty, not too long, no secret.
///
/// # Errors
/// See [`MemoryError::Empty`], [`MemoryError::ReasonTooLong`], [`MemoryError::Secret`].
pub fn validate_reason(reason: &str) -> Result<String, MemoryError> {
    let reason = reason.trim();
    if reason.is_empty() {
        return Err(MemoryError::Empty);
    }
    let chars = reason.chars().count();
    if chars > MAX_REASON_CHARS {
        return Err(MemoryError::ReasonTooLong { chars });
    }
    super::guard::check(reason).map_err(MemoryError::Secret)?;
    Ok(reason.to_owned())
}

/// Whether `entry` applies in `repo` of `account`: global, or that repository's own.
fn applies(entry: &Entry, account: &str, repo: &str) -> bool {
    match &entry.scope {
        Scope::Global => true,
        Scope::Repo {
            account: a,
            repo: r,
        } => a == account && r.eq_ignore_ascii_case(repo),
    }
}

impl Store {
    /// The entry that says what `text` says ([`similar`]) among those a proposal for `scope`
    /// would duplicate: the global ones and, for a repository, its own (a global proposal also
    /// meets its proposer's repository through `near`). Every status counts; the most alike wins.
    ///
    /// # Errors
    /// The read fails.
    pub fn find_similar(
        &self,
        scope: &Scope,
        near: Option<(&str, &str)>,
        text: &str,
    ) -> Result<Option<Entry>, MemoryError> {
        let filter_scope = match (scope, near) {
            (Scope::Repo { account, repo }, _) => ScopeFilter::AppliesTo {
                account: account.clone(),
                repo: repo.clone(),
            },
            (Scope::Global, Some((account, repo))) => ScopeFilter::AppliesTo {
                account: account.to_owned(),
                repo: repo.to_owned(),
            },
            (Scope::Global, None) => ScopeFilter::Global,
        };
        let entries = self.list(&Filter {
            scope: filter_scope,
            statuses: Vec::new(),
            kind: None,
        })?;
        Ok(entries
            .into_iter()
            .map(|e| (similarity(&e.text, text), e))
            .filter(|(score, _)| *score > 0.0)
            .max_by(|(a, x), (b, y)| a.total_cmp(b).then(y.id.cmp(&x.id)))
            .map(|(_, e)| e))
    }

    /// A worker's proposal (#2073): merged into the entry that says the same, else a new proposed
    /// entry. Either way the proposal's issue counts as a sighting; a proposed entry that workers
    /// of [`CONFIRMING_ISSUES`] issues proposed becomes active.
    ///
    /// # Errors
    /// The text is refused ([`validate_text`], [`check_proposal_size`]), the run already made
    /// its new entry ([`MemoryError::RunLimit`]) or the read or write fails.
    pub fn propose(&mut self, proposal: Proposal) -> Result<Learned, MemoryError> {
        let text = validate_text(&proposal.text)?;
        check_proposal_size(&text)?;
        let near = match &proposal.scope {
            Scope::Repo { .. } => None,
            Scope::Global => proposal.issue_repo(),
        };
        let tx = self.begin_write()?;
        let found = self.find_similar(
            &proposal.scope,
            near.as_ref().map(|(a, r)| (a.as_str(), r.as_str())),
            &text,
        )?;
        let Some(entry) = found else {
            if let Some(run) = proposal.run.as_deref() {
                let made = self.proposed_in_run(run)?;
                if i64::try_from(made.len()).unwrap_or(i64::MAX) >= MAX_PROPOSALS_PER_RUN
                    && let Some(&entry) = made.first()
                {
                    return Err(MemoryError::RunLimit { entry });
                }
            }
            let note = if proposal.from_answer {
                format!("from a person's answer on {}", proposal.issue)
            } else {
                format!("proposed on {}", proposal.issue)
            };
            let entry = self.add_noted(
                &tx,
                NewEntry {
                    scope: proposal.scope,
                    kind: proposal.kind,
                    text,
                    origin: Origin::Worker,
                    status: Status::Proposed,
                    pinned: false,
                },
                Some(&note),
            )?;
            self.sighted(entry.id, &proposal.issue)?;
            if let Some(run) = proposal.run.as_deref() {
                self.conn.execute(
                    "UPDATE entries SET run = ?2 WHERE id = ?1",
                    rusqlite::params![entry.id, run],
                )?;
            }
            let entry = self.existing(entry.id)?;
            tx.commit()?;
            return Ok(Learned {
                entry,
                outcome: Outcome::New,
            });
        };
        self.sighted(entry.id, &proposal.issue)?;
        let entry = self.existing(entry.id)?;
        if entry.status != Status::Proposed || entry.seen_in < CONFIRMING_ISSUES {
            tx.commit()?;
            return Ok(Learned {
                entry,
                outcome: Outcome::Known,
            });
        }
        let note = format!("proposed by workers of {} issues", entry.seen_in);
        let entry = self.write(
            &tx,
            entry.id,
            (
                &entry.scope,
                entry.kind,
                &entry.text,
                Status::Active,
                entry.pinned,
            ),
            (Change::Confirmed, Origin::Worker),
            (None, Some(&note)),
        )?;
        tx.commit()?;
        Ok(Learned {
            entry,
            outcome: Outcome::Confirmed,
        })
    }

    /// The entries worker run `run` created, oldest first.
    fn proposed_in_run(&self, run: &str) -> Result<Vec<i64>, MemoryError> {
        let mut stmt = self
            .conn
            .prepare("SELECT id FROM entries WHERE run = ?1 ORDER BY id")?;
        let ids = stmt
            .query_map([run], |r| r.get(0))?
            .collect::<rusqlite::Result<Vec<i64>>>()?;
        Ok(ids)
    }

    /// Counts `issue` as a sighting of entry `id` (once per issue).
    fn sighted(&self, id: i64, issue: &str) -> Result<(), MemoryError> {
        self.conn.execute(
            "INSERT OR IGNORE INTO sightings (entry_id, issue, at) VALUES (?1, ?2, ?3)",
            rusqlite::params![id, issue, super::now()],
        )?;
        Ok(())
    }

    /// A worker of `issue` in `repo` of `account` reports entry `id` as wrong or outdated
    /// (#2073): it is disputed with the `reason` (kept, not given to workers) until a person
    /// looks; its note names the issue and the reason. Only an entry that applies there can be
    /// disputed; an archived or already disputed
    /// one stays as it is (`false`).
    ///
    /// # Errors
    /// No such entry there, the reason is refused ([`validate_reason`]) or the write fails.
    pub fn dispute(
        &mut self,
        id: i64,
        reason: &str,
        (account, repo): (&str, &str),
        issue: &str,
    ) -> Result<(Entry, bool), MemoryError> {
        let reason = validate_reason(reason)?;
        let tx = self.begin_write()?;
        let entry = self
            .get(id)?
            .filter(|e| applies(e, account, repo))
            .ok_or(MemoryError::NotFound(id))?;
        if matches!(entry.status, Status::Archived | Status::Disputed) {
            return Ok((entry, false));
        }
        let change_note = format!("{issue}: {reason}");
        let entry = self.write(
            &tx,
            id,
            (
                &entry.scope,
                entry.kind,
                &entry.text,
                Status::Disputed,
                entry.pinned,
            ),
            (Change::Disputed, Origin::Worker),
            (Some(&change_note), Some(&change_note)),
        )?;
        tx.commit()?;
        Ok((entry, true))
    }
}

impl Proposal {
    /// The account and repository of the proposal's issue key (`account/owner/repo#n`).
    fn issue_repo(&self) -> Option<(String, String)> {
        let (path, _) = self.issue.rsplit_once('#')?;
        let (account, repo) = path.split_once('/')?;
        Some((account.to_owned(), repo.to_owned()))
    }
}

/// Start of every refused memory request a worker reads; the rest is built from fixed texts and
/// the worker's own input.
pub const REFUSED: &str = "memory: ";

/// What a worker reads of `error`: what it can fix, or that the memory file failed.
fn worker_error(error: &MemoryError) -> String {
    match error {
        MemoryError::Empty
        | MemoryError::TooLong { .. }
        | MemoryError::ReasonTooLong { .. }
        | MemoryError::InvalidScope(_)
        | MemoryError::TooManyWords { .. }
        | MemoryError::TooManyTokens { .. }
        | MemoryError::RunLimit { .. }
        | MemoryError::Secret(_)
        | MemoryError::NotFound(_) => format!("{REFUSED}{error}"),
        _ => format!("{REFUSED}the memory file could not be read or written; go on without it"),
    }
}

/// Carries out a worker's memory `request` for its `run` (the run id; empty when none is known)
/// on `issue` in `repo` of `account`, on the memory file in `config_dir` (created when missing).
/// Returns the message the worker reads.
///
/// # Errors
/// What the worker reads: always starts with [`REFUSED`].
pub fn apply(
    config_dir: &std::path::Path,
    (account, repo): (&str, &str),
    (issue, run): (&str, &str),
    request: &WorkerMemory,
) -> Result<String, String> {
    if let WorkerMemory::Knowledge { query, json } = request {
        // Only reads: no memory file is created, and a name no document has is said as such.
        return crate::knowledge::answer(config_dir, query, *json).map_err(|e| {
            if e.starts_with(crate::knowledge::NOT_FOUND) {
                format!("{REFUSED}{e}")
            } else {
                format!("{REFUSED}the memory file could not be read; go on without it")
            }
        });
    }
    let mut store = Store::open_in(config_dir).map_err(|e| worker_error(&e))?;
    match request {
        WorkerMemory::Remember {
            scope,
            kind,
            text,
            from_answer,
            everywhere,
        } => {
            check_proposal_size(text).map_err(|e| worker_error(&e))?;
            let scope = match scope {
                LearnScope::Repo => {
                    return note(&mut store, (account, repo), issue, *kind, text, None);
                }
                LearnScope::Global => {
                    let checked = classify(text, &[repo]);
                    match checked.verdict {
                        Verdict::Repo => {
                            return note(
                                &mut store,
                                (account, repo),
                                issue,
                                *kind,
                                text,
                                Some(checked.why),
                            );
                        }
                        Verdict::Unsure if !everywhere => {
                            return Err(format!(
                                "{REFUSED}it is not clear whether this holds in every repository \
                                 ({}). If it is about {repo}, its code, its tests or its \
                                 libraries, send it with --scope repo; if it holds for workers in \
                                 any repository, send it again with --everywhere",
                                checked.why
                            ));
                        }
                        Verdict::Harness | Verdict::Unsure => Scope::Global,
                    }
                }
            };
            let learned = store
                .propose(Proposal {
                    scope,
                    kind: *kind,
                    text: text.clone(),
                    issue: issue.to_owned(),
                    run: (!run.is_empty()).then(|| run.to_owned()),
                    from_answer: *from_answer,
                })
                .map_err(|e| worker_error(&e))?;
            Ok(remembered(&learned))
        }
        WorkerMemory::Dispute { id, reason } => {
            let (entry, changed) = store
                .dispute(*id, reason, (account, repo), issue)
                .map_err(|e| worker_error(&e))?;
            Ok(if changed {
                format!(
                    "memory #{} is disputed now: workers no longer get it until a person looks \
                     at it",
                    entry.id
                )
            } else {
                format!(
                    "memory #{} is {} already: workers do not get it; nothing changed",
                    entry.id,
                    entry.status.as_str()
                )
            })
        }
        // Answered above, before the store is opened.
        WorkerMemory::Knowledge { .. } => Err(format!("{REFUSED}nothing to change")),
    }
}

/// Writes a worker's lesson about its repository as a note of `repo` (#2241); `rerouted` is why a
/// proposal for every repository was found to be about this one.
fn note(
    store: &mut Store,
    (account, repo): (&str, &str),
    issue: &str,
    kind: Kind,
    text: &str,
    rerouted: Option<&str>,
) -> Result<String, String> {
    let (note, outcome) = store
        .add_note((account, repo), kind, text, issue)
        .map_err(|e| worker_error(&e))?;
    let what = match outcome {
        NoteOutcome::New => format!("noted for {repo} as note #{}", note.id),
        NoteOutcome::Known => format!(
            "merged into note #{} of {repo}, which workers of {} issues wrote",
            note.id, note.seen
        ),
    };
    let why = rerouted.map_or_else(String::new, |why| {
        format!(" (not a memory entry: memory keeps lessons for every repository, and {why})")
    });
    Ok(format!(
        "{what}{why}; the context optimisation takes it into {repo}'s context files"
    ))
}

/// The message for a worker's proposal.
fn remembered(learned: &Learned) -> String {
    let entry = &learned.entry;
    match learned.outcome {
        Outcome::New => format!(
            "proposed as memory #{}: it becomes active once a person approves it or workers of \
             {CONFIRMING_ISSUES} issues proposed it",
            entry.id
        ),
        Outcome::Confirmed => format!(
            "merged into memory #{}, which workers of {} issues proposed: it is active now",
            entry.id, entry.seen_in
        ),
        Outcome::Known => match entry.status {
            Status::Proposed => format!(
                "merged into memory #{}, which says the same (proposed by workers of {} of \
                 {CONFIRMING_ISSUES} issues needed)",
                entry.id, entry.seen_in
            ),
            Status::Active => format!(
                "memory #{} already says the same and is in use; nothing new was added",
                entry.id
            ),
            Status::Archived | Status::Disputed => format!(
                "memory #{} already says the same and is {} (a person decides about it); nothing \
                 new was added",
                entry.id,
                entry.status.as_str()
            ),
        },
    }
}

#[cfg(test)]
mod tests;
