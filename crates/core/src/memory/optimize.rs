//! Memory optimisation (#2074, part of #2070): an agent consolidates the memory for token
//! efficiency and usefulness, on a schedule or on request.
//!
//! The agent never writes the store itself. It reads [`Input`] (`gitoodo memory optimize input`:
//! the entries with their token estimates, which ones are protected or long unused, earlier
//! refused proposals and the harness's own rule texts) and answers one [`Response`] (`gitoodo
//! memory optimize submit`). Gitoodo checks every proposed change, computes its diff and token
//! saving and keeps the run ([`Run`]) in the memory file:
//!
//! - a change to entries nobody protects is applied at once, as a new version of each entry;
//! - a change that touches a pinned entry or one a person wrote waits as a proposal until a person
//!   approves it ([`Store::approve_optimization`]) or rejects it;
//! - a contradiction the agent cannot resolve is reported, not applied;
//! - every applied change can be undone ([`Store::undo_optimization`]), which writes the former
//!   versions back as new versions (nothing is lost);
//! - a cut to one of the harness's rule texts waits for a person; accepted, it replaces that
//!   rule in this installation's worker briefs ([`Store::apply_cut`], [`Store::rule_overrides`])
//!   until it is undone or Gitoodo's own text of the rule changes;
//! - a person's note on an entry ([`Store::review_entries`]) sets its waiting proposals aside and
//!   goes into the next run's input, which must answer it with a new proposal for that entry.
//!
//! The scheduled run is a prompt automation ([`job`]) with its own precheck
//! ([`Store::optimization_due`]): it starts a session only when the memory changed since the last
//! run, a week passed, the rule texts changed, or a person asked for a run ([`request`]).

use super::{
    Change as VersionChange, Entry, Filter, MemoryError, Origin, Status, Store, estimate_tokens,
    guard, total_tokens, validate_text,
};
use crate::automations::prompt::{AutomationsConfig, JobConfig, Precheck};
use crate::automations::schedule::{CronExpr, Schedule};
use rusqlite::{OptionalExtension, params};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use std::path::Path;

/// Id of the scheduled job in `automation-jobs.json`.
pub const JOB_ID: &str = "memory-optimization";
/// When the job is added: Mondays at 04:00 local time.
pub const JOB_CRON: &str = "0 4 * * 1";
/// Marker in the state folder: a person asked for a run; the next precheck hits.
pub const REQUEST_FILE: &str = "memory-optimization-requested";
/// Marker in the state folder: the job was added once; a person who removes it keeps it removed.
pub const JOB_MARKER: &str = "memory-optimization-job.json";
/// An active entry not used for this many days is offered for the archive.
pub const UNUSED_DAYS: i64 = 90;
/// Changes taken from one answer; more are skipped and named.
pub const MAX_CHANGES: usize = 40;
/// Cuts to rule texts taken from one answer.
pub const MAX_CUTS: usize = 5;
/// Longest reason kept per change, in characters.
pub const MAX_REASON_CHARS: usize = 500;
/// Earlier runs whose refused proposals the input lists.
const EARLIER_RUNS: usize = 5;
/// Longest note a person leaves on an entry for the next run, in characters.
pub const MAX_NOTE_CHARS: usize = 500;

/// What the session is told: read the input, answer once, change nothing else.
pub const PROMPT: &str = "Optimise Gitoodo's memory for token efficiency and usefulness. Run \
     `gitoodo memory optimize input`: it prints the memory entries, Gitoodo's worker rule texts \
     and the answer format as JSON. Memory holds only lessons for Gitoodo's workers in every \
     repository, as few tokens as possible: merge duplicates and near duplicates, shorten wordy \
     texts without losing a fact, archive entries that are long unused or outdated, and archive \
     an entry that holds only for some repositories (their code, stack, tools or tests) or names \
     a person. Report every contradiction as a conflict; never pick one side yourself. An entry \
     with a `review` carries a person's note: check the entry against it and answer it with one \
     change for that entry (rewrite, archive or keep). Then propose shorter versions of rule \
     texts where that keeps their meaning. Write your answer as one JSON object in the format the \
     input describes, check it with `gitoodo memory optimize submit --check` and hand it in with \
     `gitoodo memory optimize submit` (both read it on standard input). Change nothing else: no \
     files, no other memory command. Then stop.";

/// The answer format, as the input tells the agent.
pub const FORMAT: &str = "Answer one JSON object: {\"changes\": [...], \"cuts\": [...]}. A change \
     is {\"action\": \"merge\"|\"shorten\"|\"archive\"|\"conflict\", \"ids\": [entry ids], \
     \"text\": \"new text\", \"reason\": \"why\"}. merge: two or more entries of the same scope \
     become one with `text` (the others are archived). shorten: one entry gets the shorter \
     `text`. archive: one entry is put aside (no text). conflict: entries that contradict each \
     other (no text; the reason says what contradicts); a person decides, so report every \
     contradiction instead of merging or archiving one side. Every \
     entry appears in at most one change besides conflicts; merge and shorten must need fewer \
     tokens. A cut is {\"rule\": \"rule name\", \"text\": \"shorter rule text\", \"reason\": \
     \"why the meaning stays\"}. Entries marked protected only change after a person approves; \
     propose for them anyway when it helps. An entry with a `review` carries a person's note \
     (for example that a fact no longer holds): answer every such note with exactly one change \
     for that entry, protected or not: merge or shorten when that fits, {\"action\": \
     \"rewrite\", \"ids\": [id], \"text\": \"corrected text\", \"reason\": \"why\"} for a \
     corrected text (it may be longer), archive when the entry no longer holds, or \
     {\"action\": \"keep\", \"ids\": [id], \"reason\": \"why it stays\"}; rewrite and keep \
     only answer such a note. A rule in `rules` with `local` runs here with that accepted \
     shorter text instead. `documents` are the person's reference documents: protected and \
     read-only, never part of a change (their ids are no entry ids); an entry that only repeats \
     a document or points to it may be archived. Never put a secret into a text. Leave out what you \
     would not change; an empty answer is {\"changes\": [], \"cuts\": []}.";

/// One rule text of the harness with its token estimate.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Rule {
    pub name: String,
    pub text: String,
    pub tokens: usize,
    /// The shorter text a person accepted for this installation, which briefs here carry instead.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub local: Option<String>,
}

/// The worker rule texts of this build ([`crate::orchestration::brief::rule_texts`]).
#[must_use]
pub fn harness_rules() -> Vec<Rule> {
    rules(crate::orchestration::brief::rule_texts())
}

/// `(name, text)` pairs as [`Rule`]s.
#[must_use]
pub fn rules(texts: Vec<(&str, String)>) -> Vec<Rule> {
    texts
        .into_iter()
        .map(|(name, text)| Rule {
            name: name.to_owned(),
            tokens: estimate_tokens(&text),
            text,
            local: None,
        })
        .collect()
}

/// A digest of one rule text: what an accepted cut was based on.
#[must_use]
pub fn text_digest(text: &str) -> String {
    use sha2::{Digest as _, Sha256};
    Sha256::digest(text.as_bytes())
        .iter()
        .take(8)
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// A digest of the rule texts: a new build with changed rules makes the next run due.
#[must_use]
pub fn rules_digest(rules: &[Rule]) -> String {
    use sha2::{Digest as _, Sha256};
    let mut hash = Sha256::new();
    for rule in rules {
        hash.update(rule.name.as_bytes());
        hash.update([0]);
        hash.update(rule.text.as_bytes());
        hash.update([0]);
    }
    hash.finalize()
        .iter()
        .take(8)
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// One entry as the agent sees it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct InputEntry {
    #[serde(flatten)]
    pub entry: Entry,
    /// Pinned or written by a person: a change waits for a person's approval.
    pub protected: bool,
    /// Active, not pinned and not used for [`Input::unused_days`] days.
    pub unused: bool,
}

/// A proposal a person refused or undid in an earlier run, so the agent does not repeat it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Earlier {
    pub what: String,
    pub ids: Vec<i64>,
    pub text: Option<String>,
    pub state: String,
}

/// A reference document as the agent sees it ([`super::documents`]): protected and read-only,
/// for spotting entries that repeat or point to it. Its text stays out (the glossary is enough).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct InputDocument {
    pub id: i64,
    pub title: String,
    pub aliases: Vec<String>,
    pub summary: String,
    pub tokens: usize,
    /// Always true: only a person changes or archives a document.
    pub protected: bool,
}

/// What `gitoodo memory optimize input` prints.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Input {
    pub format: &'static str,
    pub unused_days: i64,
    /// Token estimate of all listed entries.
    pub tokens: usize,
    pub entries: Vec<InputEntry>,
    /// The active reference documents, protected: no change of the run touches them.
    pub documents: Vec<InputDocument>,
    pub rules: Vec<Rule>,
    pub earlier: Vec<Earlier>,
}

/// What a change does.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Action {
    Merge,
    Shorten,
    Archive,
    Conflict,
    /// A corrected text for an entry a person left a note on; it may need more tokens.
    Rewrite,
    /// The entry a person left a note on stays as it is; the reason answers the note.
    Keep,
}

impl Action {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Merge => "merge",
            Self::Shorten => "shorten",
            Self::Archive => "archive",
            Self::Conflict => "conflict",
            Self::Rewrite => "rewrite",
            Self::Keep => "keep",
        }
    }
}

/// One change as the agent proposes it.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Proposal {
    pub action: Action,
    pub ids: Vec<i64>,
    #[serde(default)]
    pub text: Option<String>,
    #[serde(default)]
    pub reason: String,
}

/// A shorter rule text as the agent proposes it.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CutProposal {
    pub rule: String,
    pub text: String,
    #[serde(default)]
    pub reason: String,
}

/// The agent's answer.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Response {
    #[serde(default)]
    pub changes: Vec<Proposal>,
    #[serde(default)]
    pub cuts: Vec<CutProposal>,
}

/// Reads the agent's answer: the JSON object alone, or the last fenced `json` block of a longer
/// text.
///
/// # Errors
/// No JSON object of the answer format.
pub fn parse_response(text: &str) -> Result<Response, MemoryError> {
    let text = text.trim();
    let json = if text.starts_with('{') {
        text
    } else {
        last_json_block(text)
            .ok_or_else(|| MemoryError::Response("no JSON object in the answer".into()))?
    };
    serde_json::from_str(json).map_err(|e| MemoryError::Response(e.to_string()))
}

fn last_json_block(text: &str) -> Option<&str> {
    let start = text.rfind("```json")? + "```json".len();
    let rest = &text[start..];
    let end = rest.find("```")?;
    Some(rest[..end].trim())
}

/// Where a change stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum State {
    /// Written to the entries.
    Applied,
    /// Touches a protected entry: waits for a person.
    Pending,
    /// A person refused it.
    Rejected,
    /// Applied, then undone.
    Undone,
    /// A contradiction, reported only.
    Reported,
    /// An entry changed since the proposal; it can no longer be applied.
    Stale,
    /// A person left a note on it: set aside, the next run answers the note with a new proposal.
    Revisit,
    /// A person removed its entries instead (archived, with their history).
    Removed,
}

impl State {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Applied => "applied",
            Self::Pending => "pending",
            Self::Rejected => "rejected",
            Self::Undone => "undone",
            Self::Reported => "reported",
            Self::Stale => "stale",
            Self::Revisit => "revisit",
            Self::Removed => "removed",
        }
    }
}

/// An entry as it was when the change was proposed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Before {
    pub id: i64,
    pub version: i64,
    pub text: String,
    pub status: Status,
    pub pinned: bool,
    /// A person wrote it (created or edited it).
    pub human: bool,
}

/// One entry an applied change wrote: its version before and after.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Applied {
    pub id: i64,
    pub before: i64,
    pub after: i64,
}

/// One checked change of a run.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Change {
    /// 1-based number within the run.
    pub index: usize,
    pub action: Action,
    pub entries: Vec<Before>,
    /// The new text (merge, shorten).
    pub text: Option<String>,
    pub reason: String,
    pub tokens_before: usize,
    pub tokens_after: usize,
    /// Touches a pinned entry or one a person wrote.
    pub protected: bool,
    pub state: State,
    /// Why the change could not be applied or undone, when it could not.
    pub note: Option<String>,
    /// Line diff: `- ` before, `+ ` after, two spaces for lines that stay.
    pub diff: String,
    #[serde(default)]
    pub applied: Vec<Applied>,
    /// The person's note this change answers (or, set aside, waits for an answer to).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub review: Option<String>,
    /// Where a removed change stood before, so undoing the removal puts it back.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub was: Option<State>,
}

impl Change {
    /// Tokens the change saves (negative: costs).
    #[must_use]
    pub fn saved(&self) -> i64 {
        signed(self.tokens_before) - signed(self.tokens_after)
    }

    #[must_use]
    pub fn ids(&self) -> Vec<i64> {
        self.entries.iter().map(|e| e.id).collect()
    }
}

fn signed(n: usize) -> i64 {
    i64::try_from(n).unwrap_or(i64::MAX)
}

/// Where a proposed cut of a rule text stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CutState {
    /// Waits for a person; nothing was changed.
    Proposed,
    /// A person refused it.
    Rejected,
    /// A person accepted it: briefs on this installation carry the shorter text.
    Applied,
    /// Accepted, then undone (or replaced by a later cut of the same rule).
    Undone,
    /// Gitoodo's own text of the rule changed since: the cut no longer applies.
    Stale,
}

impl CutState {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Proposed => "proposed",
            Self::Rejected => "rejected",
            Self::Applied => "applied",
            Self::Undone => "undone",
            Self::Stale => "stale",
        }
    }
}

/// A shorter rule text: a proposal until a person accepts it for this installation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Cut {
    pub index: usize,
    pub rule: String,
    pub text: String,
    pub reason: String,
    pub tokens_before: usize,
    pub tokens_after: usize,
    pub diff: String,
    pub state: CutState,
    /// [`text_digest`] of Gitoodo's own rule text the cut was made from; runs before it was kept
    /// have none and are compared by the diff's former lines.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub base: Option<String>,
    /// Why it was undone or went stale.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
}

impl Cut {
    /// Whether the cut was made from `rule`'s current text.
    #[must_use]
    pub fn made_from(&self, rule: &Rule) -> bool {
        match &self.base {
            Some(base) => *base == text_digest(&rule.text),
            None => {
                let old: Vec<&str> = self
                    .diff
                    .lines()
                    .filter_map(|l| l.strip_prefix("  ").or_else(|| l.strip_prefix("- ")))
                    .collect();
                old == rule.text.lines().collect::<Vec<_>>()
            }
        }
    }
}

/// One optimisation run.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Run {
    /// 0 for a run that was only checked.
    pub id: i64,
    pub at: String,
    pub rules_digest: String,
    pub changes: Vec<Change>,
    pub cuts: Vec<Cut>,
    /// Proposals that were refused while checking, with the reason.
    pub skipped: Vec<String>,
}

/// Token savings of a run.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
pub struct Savings {
    /// Saved by the applied changes.
    pub applied: i64,
    /// Would be saved by the changes that wait for a person.
    pub pending: i64,
    /// Would be saved in every worker brief by the proposed rule cuts.
    pub cuts: i64,
}

impl Run {
    #[must_use]
    pub fn savings(&self) -> Savings {
        let sum = |state: State| {
            self.changes
                .iter()
                .filter(|c| c.state == state)
                .map(Change::saved)
                .sum()
        };
        Savings {
            applied: sum(State::Applied),
            pending: sum(State::Pending),
            cuts: self
                .cuts
                .iter()
                .filter(|c| c.state == CutState::Proposed)
                .map(|c| signed(c.tokens_before) - signed(c.tokens_after))
                .sum(),
        }
    }

    fn change_mut(&mut self, index: usize) -> Result<&mut Change, MemoryError> {
        let run = self.id;
        self.changes
            .iter_mut()
            .find(|c| c.index == index)
            .ok_or(MemoryError::NoChange { run, index })
    }
}

/// Line diff of `old` and `new` (longest common subsequence of lines).
#[must_use]
pub fn diff(old: &str, new: &str) -> String {
    let a: Vec<&str> = if old.is_empty() {
        Vec::new()
    } else {
        old.lines().collect()
    };
    let b: Vec<&str> = if new.is_empty() {
        Vec::new()
    } else {
        new.lines().collect()
    };
    // lcs[i][j]: common lines of a[i..] and b[j..].
    let mut lcs = vec![vec![0_usize; b.len() + 1]; a.len() + 1];
    for i in (0..a.len()).rev() {
        for j in (0..b.len()).rev() {
            lcs[i][j] = if a[i] == b[j] {
                lcs[i + 1][j + 1] + 1
            } else {
                lcs[i + 1][j].max(lcs[i][j + 1])
            };
        }
    }
    let (mut i, mut j, mut out) = (0, 0, Vec::new());
    while i < a.len() || j < b.len() {
        if i < a.len() && j < b.len() && a[i] == b[j] {
            out.push(format!("  {}", a[i]));
            i += 1;
            j += 1;
        } else if i < a.len() && (j == b.len() || lcs[i + 1][j] >= lcs[i][j + 1]) {
            out.push(format!("- {}", a[i]));
            i += 1;
        } else {
            out.push(format!("+ {}", b[j]));
            j += 1;
        }
    }
    out.join("\n")
}

fn clip(text: &str, max: usize) -> String {
    let text = text.trim();
    match text.char_indices().nth(max) {
        Some((at, _)) => format!("{}…", &text[..at]),
        None => text.to_owned(),
    }
}

/// A reason as kept: trimmed, clipped, never a secret.
fn reason_of(text: &str) -> Result<String, String> {
    guard::check(text).map_err(|kind| {
        format!(
            "the reason looks like it contains {}; it is not kept",
            kind.describe()
        )
    })?;
    Ok(clip(text, MAX_REASON_CHARS))
}

fn unused(entry: &Entry, now: jiff::Timestamp, days: i64) -> bool {
    if entry.status != Status::Active || entry.pinned {
        return false;
    }
    let since = entry.last_used.as_deref().unwrap_or(&entry.created);
    since
        .parse::<jiff::Timestamp>()
        .is_ok_and(|t: jiff::Timestamp| {
            now.as_second() - t.as_second() >= days.saturating_mul(86_400)
        })
}

impl Store {
    /// Whether a person created or edited the entry.
    fn written_by_human(&self, id: i64) -> Result<bool, MemoryError> {
        Ok(self.history(id)?.iter().any(|v| {
            v.origin == Origin::Human
                && matches!(v.change, VersionChange::Created | VersionChange::Edited)
        }))
    }

    fn protected(&self, entry: &Entry) -> Result<bool, MemoryError> {
        Ok(entry.pinned || self.written_by_human(entry.id)?)
    }

    /// What the agent reads: every active and proposed entry, the rule texts and the proposals
    /// refused or undone in the last runs.
    ///
    /// # Errors
    /// The read fails.
    pub fn optimization_input(
        &self,
        mut rules: Vec<Rule>,
        now: jiff::Timestamp,
        unused_days: i64,
    ) -> Result<Input, MemoryError> {
        let local = self.rule_overrides(&rules)?;
        for rule in &mut rules {
            rule.local = local.get(&rule.name).cloned();
        }
        let entries = self.list(&Filter::default())?;
        let tokens = total_tokens(&entries);
        let mut listed = Vec::with_capacity(entries.len());
        for entry in entries {
            listed.push(InputEntry {
                protected: self.protected(&entry)?,
                unused: unused(&entry, now, unused_days),
                entry,
            });
        }
        let mut earlier = Vec::new();
        for run in self.optimizations(EARLIER_RUNS)? {
            for c in run
                .changes
                .iter()
                .filter(|c| matches!(c.state, State::Rejected | State::Undone))
            {
                earlier.push(Earlier {
                    what: c.action.as_str().to_owned(),
                    ids: c.ids(),
                    text: c.text.clone(),
                    state: c.state.as_str().to_owned(),
                });
            }
            for cut in run.cuts.iter().filter(|c| c.state == CutState::Rejected) {
                earlier.push(Earlier {
                    what: format!("cut of rule {}", cut.rule),
                    ids: Vec::new(),
                    text: Some(cut.text.clone()),
                    state: "rejected".into(),
                });
            }
        }
        let documents = self
            .active_documents()?
            .into_iter()
            .map(|d| InputDocument {
                id: d.id,
                title: d.title,
                aliases: d.aliases,
                summary: d.summary,
                tokens: d.tokens,
                protected: true,
            })
            .collect();
        Ok(Input {
            format: FORMAT,
            unused_days,
            tokens,
            entries: listed,
            documents,
            rules,
            earlier,
        })
    }

    /// Checks an answer against the store without changing anything: the run as it would be
    /// recorded (id 0, nothing applied yet).
    ///
    /// # Errors
    /// The read fails.
    pub fn check_optimization(
        &self,
        response: &Response,
        rules: &[Rule],
    ) -> Result<Run, MemoryError> {
        let mut used = BTreeSet::new();
        let mut changes = Vec::new();
        let mut skipped = Vec::new();
        for (n, proposal) in response.changes.iter().enumerate() {
            if n == MAX_CHANGES {
                skipped.push(format!(
                    "changes {} to {}: at most {MAX_CHANGES} changes per run",
                    n + 1,
                    response.changes.len()
                ));
                break;
            }
            match self.plan_change(proposal, changes.len() + 1, &mut used)? {
                Ok(change) => changes.push(change),
                Err(why) => skipped.push(format!("change {}: {why}", n + 1)),
            }
        }
        let mut cuts: Vec<Cut> = Vec::new();
        for (n, cut) in response.cuts.iter().enumerate() {
            if n == MAX_CUTS {
                skipped.push(format!("cuts from {}: at most {MAX_CUTS} per run", n + 1));
                break;
            }
            match plan_cut(cut, cuts.len() + 1, rules, &cuts) {
                Ok(cut) => cuts.push(cut),
                Err(why) => skipped.push(format!("cut {}: {why}", n + 1)),
            }
        }
        // Every note a person left asks for an answer; one the answer leaves out waits on.
        for entry in self.noted()? {
            let answered = changes
                .iter()
                .any(|c| c.action != Action::Conflict && c.ids().contains(&entry.id));
            if !answered {
                skipped.push(format!(
                    "entry #{}: the person's note got no answer; it waits for the next run",
                    entry.id
                ));
            }
        }
        Ok(Run {
            id: 0,
            at: super::now(),
            rules_digest: rules_digest(rules),
            changes,
            cuts,
            skipped,
        })
    }

    /// One proposal checked: `Ok(Err(why))` when it is refused.
    fn plan_change(
        &self,
        p: &Proposal,
        index: usize,
        used: &mut BTreeSet<i64>,
    ) -> Result<Result<Change, String>, MemoryError> {
        let mut ids = Vec::new();
        for id in &p.ids {
            if !ids.contains(id) {
                ids.push(*id);
            }
        }
        let mut entries = Vec::new();
        for id in &ids {
            let Some(entry) = self.get(*id)? else {
                return Ok(Err(format!("there is no entry #{id}")));
            };
            if matches!(entry.status, Status::Archived | Status::Disputed) {
                return Ok(Err(format!("entry #{id} is archived or disputed")));
            }
            if p.action != Action::Conflict && used.contains(id) {
                return Ok(Err(format!("entry #{id} is in an earlier change")));
            }
            entries.push(entry);
        }
        let reason = match reason_of(&p.reason) {
            Ok(reason) => reason,
            Err(why) => return Ok(Err(why)),
        };
        let text = match shape(p, &entries) {
            Ok(text) => text,
            Err(why) => return Ok(Err(why)),
        };
        if p.action == Action::Rewrite
            && text.as_deref() == entries.first().map(|e| e.text.as_str())
        {
            return Ok(Err(
                "the rewrite is the entry's own text; keep says that".into()
            ));
        }
        // Rewrite and keep answer a person's note; nothing else asks for them.
        if matches!(p.action, Action::Rewrite | Action::Keep)
            && let Some(e) = entries.iter().find(|e| e.review.is_none())
        {
            return Ok(Err(format!(
                "{} answers a person's note, and entry #{} has none",
                p.action.as_str(),
                e.id
            )));
        }
        let review = entries
            .iter()
            .filter_map(|e| e.review.as_deref())
            .collect::<Vec<_>>()
            .join("\n");
        let review = (p.action != Action::Conflict && !review.is_empty()).then_some(review);
        let tokens_before = total_tokens(&entries);
        let tokens_after = match (p.action, &text) {
            (Action::Conflict | Action::Keep, _) => tokens_before,
            (_, Some(text)) => estimate_tokens(text),
            (_, None) => 0,
        };
        if matches!(p.action, Action::Merge | Action::Shorten) && tokens_after >= tokens_before {
            return Ok(Err(format!(
                "it saves no tokens ({tokens_before} before, {tokens_after} after)"
            )));
        }
        let mut before = Vec::new();
        let mut protected = false;
        for entry in &entries {
            let human = self.written_by_human(entry.id)?;
            protected |= human || entry.pinned;
            before.push(Before {
                id: entry.id,
                version: entry.version,
                text: entry.text.clone(),
                status: entry.status,
                pinned: entry.pinned,
                human,
            });
        }
        if p.action != Action::Conflict {
            used.extend(ids.iter().copied());
        }
        let old = entries
            .iter()
            .map(|e| e.text.as_str())
            .collect::<Vec<_>>()
            .join("\n");
        let diff = match (p.action, &text) {
            (Action::Conflict | Action::Keep, _) => String::new(),
            (_, text) => diff(&old, text.as_deref().unwrap_or_default()),
        };
        // An answer to a person's note waits for that person, like a protected change.
        let protected =
            (protected || review.is_some()) && !matches!(p.action, Action::Conflict | Action::Keep);
        Ok(Ok(Change {
            index,
            action: p.action,
            entries: before,
            text,
            reason,
            tokens_before,
            tokens_after,
            protected,
            state: State::Pending,
            note: None,
            diff,
            applied: Vec::new(),
            review,
            was: None,
        }))
    }

    /// Checks an answer, records the run and applies what needs no person: changes to entries
    /// nobody protects. Protected changes wait, contradictions are reported, rule cuts are kept
    /// as proposals.
    ///
    /// # Errors
    /// The read or a write fails.
    pub fn submit_optimization(
        &mut self,
        response: &Response,
        rules: &[Rule],
    ) -> Result<Run, MemoryError> {
        self.optimization_transaction(|store| store.submit_optimization_inner(response, rules))
    }

    fn submit_optimization_inner(
        &mut self,
        response: &Response,
        rules: &[Rule],
    ) -> Result<Run, MemoryError> {
        let mut run = self.check_optimization(response, rules)?;
        self.conn.execute(
            "INSERT INTO optimizations (at, run) VALUES (?1, '{}')",
            [&run.at],
        )?;
        run.id = self.conn.last_insert_rowid();
        for change in &mut run.changes {
            if matches!(change.action, Action::Conflict | Action::Keep) {
                change.state = State::Reported;
            } else if !change.protected {
                self.apply_change(change, Origin::Optimization)?;
            }
        }
        // A note is used up once a proposal answered it; the change shows it from now on.
        for change in run.changes.iter().filter(|c| c.review.is_some()) {
            for id in change.ids() {
                self.conn
                    .execute("UPDATE entries SET review = NULL WHERE id = ?1", [id])?;
            }
        }
        self.save_run(&run)?;
        Ok(run)
    }

    /// The entries in use that carry a person's note for the next run.
    fn noted(&self) -> Result<Vec<Entry>, MemoryError> {
        Ok(self
            .list(&Filter::default())?
            .into_iter()
            .filter(|e| e.review.is_some())
            .collect())
    }

    /// A person's note on entries for the next optimisation run (`text` empty: withdraws it).
    /// Waiting changes of earlier runs that touch them are set aside ([`State::Revisit`]) with the
    /// note; the next run gets the note with the entry and answers it with a new proposal.
    ///
    /// # Errors
    /// The note is too long or looks like a secret, an entry is missing or not in use (active or
    /// proposed), or a write fails. Nothing is changed then.
    pub fn review_entries(&mut self, ids: &[i64], text: &str) -> Result<(), MemoryError> {
        let note = text.trim();
        let chars = note.chars().count();
        if chars > MAX_NOTE_CHARS {
            return Err(MemoryError::NoteTooLong { chars });
        }
        guard::check(note).map_err(MemoryError::Secret)?;
        let note = (!note.is_empty()).then_some(note);
        self.conn.execute_batch("BEGIN IMMEDIATE")?;
        let result = self.review_inner(ids, note);
        match result {
            Ok(()) => self.conn.execute_batch("COMMIT")?,
            Err(_) => self.conn.execute_batch("ROLLBACK")?,
        }
        result
    }

    fn review_inner(&self, ids: &[i64], note: Option<&str>) -> Result<(), MemoryError> {
        for id in ids {
            let entry = self.existing(*id)?;
            if note.is_some() && !matches!(entry.status, Status::Active | Status::Proposed) {
                return Err(MemoryError::NotInUse(*id));
            }
            self.conn.execute(
                "UPDATE entries SET review = ?2 WHERE id = ?1",
                params![id, note],
            )?;
        }
        let Some(note) = note else {
            return Ok(());
        };
        for mut run in self.optimizations(usize::MAX)? {
            let mut touched = false;
            for change in run
                .changes
                .iter_mut()
                .filter(|c| c.state == State::Pending && c.ids().iter().any(|i| ids.contains(i)))
            {
                change.state = State::Revisit;
                change.review = Some(note.to_owned());
                touched = true;
            }
            if touched {
                self.save_run(&run)?;
            }
        }
        Ok(())
    }

    /// A person removes the entries of a waiting change instead of deciding it: each is archived
    /// (kept with its history, no longer given to workers) and the change is [`State::Removed`].
    /// [`Store::undo_optimization`] of that change restores them and puts the change back.
    ///
    /// # Errors
    /// No such run or change, the change neither waits nor answered a note with keep, or a write
    /// fails.
    pub fn remove_change(
        &mut self,
        id: i64,
        index: usize,
        origin: Origin,
    ) -> Result<Run, MemoryError> {
        self.optimization_transaction(|store| store.remove_change_inner(id, index, origin))
    }

    fn remove_change_inner(
        &mut self,
        id: i64,
        index: usize,
        origin: Origin,
    ) -> Result<Run, MemoryError> {
        let mut run = self.optimization(id)?;
        let change = run.change_mut(index)?;
        let removable = match change.state {
            State::Pending | State::Revisit => true,
            State::Reported => change.action == Action::Keep,
            _ => false,
        };
        if !removable {
            return Err(MemoryError::ChangeState {
                index,
                state: change.state.as_str(),
            });
        }
        let mut change = change.clone();
        change.applied.clear();
        for before in &change.entries {
            let Some(now) = self.get(before.id)? else {
                continue;
            };
            if now.status == Status::Archived {
                continue;
            }
            let written = self.edit_in_transaction(
                before.id,
                super::Edit {
                    status: Some(Status::Archived),
                    ..super::Edit::default()
                },
                origin,
            )?;
            change.applied.push(Applied {
                id: before.id,
                before: now.version,
                after: written.version,
            });
        }
        change.was = Some(change.state);
        change.state = State::Removed;
        change.note = None;
        *run.change_mut(index)? = change;
        self.save_run(&run)?;
        Ok(run)
    }

    // The write lock covers validation, entry versions and the saved run together. Individual
    // entry writes share this transaction so a failed merge or undo rolls it all back.
    fn optimization_transaction(
        &mut self,
        operation: impl FnOnce(&mut Self) -> Result<Run, MemoryError>,
    ) -> Result<Run, MemoryError> {
        self.conn.execute_batch("BEGIN IMMEDIATE")?;
        let result = operation(self).and_then(|run| {
            self.conn.execute_batch("COMMIT")?;
            Ok(run)
        });
        if result.is_err() {
            self.conn.execute_batch("ROLLBACK")?;
        }
        result
    }

    fn save_run(&self, run: &Run) -> Result<(), MemoryError> {
        let json = serde_json::to_string(run).map_err(|e| MemoryError::Io(e.to_string()))?;
        self.conn.execute(
            "UPDATE optimizations SET run = ?2 WHERE id = ?1",
            params![run.id, json],
        )?;
        Ok(())
    }

    /// One run.
    ///
    /// # Errors
    /// No such run or the read fails.
    pub fn optimization(&self, id: i64) -> Result<Run, MemoryError> {
        let json: Option<String> = self
            .conn
            .query_row("SELECT run FROM optimizations WHERE id = ?1", [id], |r| {
                r.get(0)
            })
            .optional()?;
        let json = json.ok_or(MemoryError::NoRun(id))?;
        serde_json::from_str(&json).map_err(|_| MemoryError::UnknownValue(format!("run {id}")))
    }

    /// The newest `limit` runs, newest first.
    ///
    /// # Errors
    /// The read fails.
    pub fn optimizations(&self, limit: usize) -> Result<Vec<Run>, MemoryError> {
        let mut stmt = self
            .conn
            .prepare("SELECT id FROM optimizations ORDER BY id DESC LIMIT ?1")?;
        let ids = stmt
            .query_map([signed(limit)], |r| r.get::<_, i64>(0))?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        ids.into_iter().map(|id| self.optimization(id)).collect()
    }

    /// Writes one change to its entries; an entry that changed since the proposal makes it stale.
    fn apply_change(&mut self, change: &mut Change, origin: Origin) -> Result<(), MemoryError> {
        for before in &change.entries {
            let why = match self.get(before.id)? {
                None => Some(format!("entry #{} was removed", before.id)),
                Some(now) if now.version != before.version => {
                    Some(format!("entry #{} changed since the proposal", before.id))
                }
                Some(_) => None,
            };
            if let Some(why) = why {
                change.state = State::Stale;
                change.note = Some(why);
                return Ok(());
            }
        }
        // A merge keeps the first active entry (else the first) and archives the others.
        let keep = change
            .entries
            .iter()
            .find(|e| e.status == Status::Active)
            .or_else(|| change.entries.first())
            .map(|e| e.id);
        for before in &change.entries {
            let written = match (change.action, &change.text) {
                (Action::Merge | Action::Shorten | Action::Rewrite, Some(text))
                    if Some(before.id) == keep =>
                {
                    let edit = super::Edit {
                        text: Some(text.clone()),
                        ..super::Edit::default()
                    };
                    self.edit_in_transaction(before.id, edit, origin)?
                }
                _ => self.edit_in_transaction(
                    before.id,
                    super::Edit {
                        status: Some(Status::Archived),
                        ..super::Edit::default()
                    },
                    origin,
                )?,
            };
            change.applied.push(Applied {
                id: before.id,
                before: before.version,
                after: written.version,
            });
        }
        change.state = State::Applied;
        change.note = None;
        Ok(())
    }

    /// A person approves waiting changes: `index` names one, `None` takes every waiting one.
    ///
    /// # Errors
    /// No such run or change, the change does not wait, or a write fails.
    pub fn approve_optimization(
        &mut self,
        id: i64,
        index: Option<usize>,
        origin: Origin,
    ) -> Result<Run, MemoryError> {
        self.optimization_transaction(|store| store.approve_optimization_inner(id, index, origin))
    }

    fn approve_optimization_inner(
        &mut self,
        id: i64,
        index: Option<usize>,
        origin: Origin,
    ) -> Result<Run, MemoryError> {
        let mut run = self.optimization(id)?;
        let indexes = chosen(&run, index, State::Pending)?;
        for i in indexes {
            let mut change = run.change_mut(i)?.clone();
            self.apply_change(&mut change, origin)?;
            *run.change_mut(i)? = change;
        }
        self.save_run(&run)?;
        Ok(run)
    }

    /// A person refuses waiting changes (`None`: all of them and every proposed rule cut) and, with
    /// `cut`, one proposed rule cut.
    ///
    /// # Errors
    /// No such run, change or cut, or the change does not wait.
    pub fn reject_optimization(
        &mut self,
        id: i64,
        index: Option<usize>,
        cut: Option<usize>,
    ) -> Result<Run, MemoryError> {
        self.optimization_transaction(|store| store.reject_optimization_inner(id, index, cut))
    }

    fn reject_optimization_inner(
        &mut self,
        id: i64,
        index: Option<usize>,
        cut: Option<usize>,
    ) -> Result<Run, MemoryError> {
        let mut run = self.optimization(id)?;
        if let Some(n) = cut {
            let found = run
                .cuts
                .iter_mut()
                .find(|c| c.index == n)
                .ok_or(MemoryError::NoChange { run: id, index: n })?;
            // An accepted cut is undone first, so its text never stays in use unseen.
            if !matches!(found.state, CutState::Proposed | CutState::Undone) {
                return Err(MemoryError::CutState {
                    index: n,
                    state: found.state.as_str(),
                });
            }
            found.state = CutState::Rejected;
        } else {
            for i in chosen(&run, index, State::Pending)? {
                run.change_mut(i)?.state = State::Rejected;
            }
            if index.is_none() {
                // "Discard all" leaves nothing waiting: the rule cuts go with the changes.
                for c in run
                    .cuts
                    .iter_mut()
                    .filter(|c| c.state == CutState::Proposed)
                {
                    c.state = CutState::Rejected;
                }
            }
        }
        self.save_run(&run)?;
        Ok(run)
    }

    /// Undoes applied changes (`None`: all of the run): every entry gets its former version back,
    /// as a new version. An entry changed since keeps its change, with a note why.
    ///
    /// # Errors
    /// No such run or change, the change is not applied, or a write fails.
    pub fn undo_optimization(
        &mut self,
        id: i64,
        index: Option<usize>,
        origin: Origin,
    ) -> Result<Run, MemoryError> {
        self.optimization_transaction(|store| store.undo_optimization_inner(id, index, origin))
    }

    fn undo_optimization_inner(
        &mut self,
        id: i64,
        index: Option<usize>,
        origin: Origin,
    ) -> Result<Run, MemoryError> {
        let mut run = self.optimization(id)?;
        // A removal is undone one change at a time; "undo all" takes the applied changes.
        let removed = index
            .and_then(|i| run.changes.iter().find(|c| c.index == i))
            .is_some_and(|c| c.state == State::Removed);
        let indexes = if removed {
            index.into_iter().collect()
        } else {
            chosen(&run, index, State::Applied)?
        };
        for i in indexes {
            let applied = run.change_mut(i)?.applied.clone();
            let mut why = None;
            for a in &applied {
                match self.get(a.id)? {
                    None => why = Some(format!("entry #{} was removed", a.id)),
                    Some(now) if now.version != a.after => {
                        why = Some(format!("entry #{} changed since", a.id));
                    }
                    Some(_) => {}
                }
            }
            if let Some(why) = why {
                run.change_mut(i)?.note = Some(format!("not undone: {why}"));
                continue;
            }
            // An entry the change left as it was (the kept entry of a merge with its own text)
            // needs no version back.
            let mut back = Vec::new();
            for a in applied.iter().filter(|a| a.before != a.after) {
                let now = self.revert_in_transaction(a.id, a.before, origin)?.version;
                back.push((a.id, a.before, now));
            }
            let change = run.change_mut(i)?;
            change.note = None;
            if change.state == State::Removed {
                // The entries are as the change found them, at a new version: it waits again.
                change.state = change.was.take().unwrap_or(State::Pending);
                change.applied.clear();
                // Only an entry the removal found as proposed counts as unchanged since.
                for (id, was, now) in back {
                    if let Some(before) = change.entries.iter_mut().find(|e| e.id == id)
                        && before.version == was
                    {
                        before.version = now;
                    }
                }
            } else {
                change.state = State::Undone;
            }
        }
        self.save_run(&run)?;
        Ok(run)
    }

    /// A person accepts a proposed (or undone) rule cut: worker briefs on this installation carry
    /// its text instead of Gitoodo's own from now on ([`Store::rule_overrides`]). An accepted cut
    /// of the same rule from another run is undone by it. A cut whose rule text changed in this
    /// build, or that lost a placeholder the brief fills in, becomes [`CutState::Stale`] instead;
    /// the run then says why.
    ///
    /// # Errors
    /// No such run or cut, the cut is neither proposed nor undone, or a write fails.
    pub fn apply_cut(&mut self, id: i64, index: usize, rules: &[Rule]) -> Result<Run, MemoryError> {
        self.optimization_transaction(|store| store.apply_cut_inner(id, index, rules))
    }

    fn apply_cut_inner(
        &mut self,
        id: i64,
        index: usize,
        rules: &[Rule],
    ) -> Result<Run, MemoryError> {
        let mut run = self.optimization(id)?;
        let cut = run
            .cuts
            .iter()
            .find(|c| c.index == index)
            .ok_or(MemoryError::NoChange { run: id, index })?
            .clone();
        if !matches!(cut.state, CutState::Proposed | CutState::Undone) {
            return Err(MemoryError::CutState {
                index,
                state: cut.state.as_str(),
            });
        }
        let rule = rules.iter().find(|r| r.name == cut.rule);
        let why = match rule {
            None => Some(format!("Gitoodo has no rule {} any more", cut.rule)),
            Some(rule) if !cut.made_from(rule) => Some(format!(
                "Gitoodo's own text of rule {} changed since the proposal",
                cut.rule
            )),
            Some(_) => crate::orchestration::brief::missing_placeholder(&cut.rule, &cut.text)
                .map(|p| format!("the text lacks {p}, which the brief fills in")),
        };
        let found = cut_mut(&mut run, index)?;
        if let Some(why) = why {
            found.state = CutState::Stale;
            found.note = Some(why);
            self.save_run(&run)?;
            return Ok(run);
        }
        let base = rule.map(|r| text_digest(&r.text)).unwrap_or_default();
        found.state = CutState::Applied;
        found.note = None;
        found.base = Some(base.clone());
        let earlier: Option<(i64, usize)> = self
            .conn
            .query_row(
                "SELECT run_id, cut FROM rule_overrides WHERE rule = ?1",
                [&cut.rule],
                |r| Ok((r.get(0)?, usize::try_from(r.get::<_, i64>(1)?).unwrap_or(0))),
            )
            .optional()?;
        self.conn.execute(
            "INSERT OR REPLACE INTO rule_overrides (rule, text, base, run_id, cut, at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![cut.rule, cut.text, base, id, signed(index), super::now()],
        )?;
        self.save_run(&run)?;
        if let Some((other, n)) = earlier.filter(|e| *e != (id, index)) {
            let note = format!("replaced by cut {index} of run {id}");
            self.mark_cut(other, n, CutState::Undone, &note)?;
        }
        Ok(run)
    }

    /// Undoes an accepted rule cut: briefs carry Gitoodo's own text of the rule again.
    ///
    /// # Errors
    /// No such run or cut, the cut is not applied, or a write fails.
    pub fn undo_cut(&mut self, id: i64, index: usize) -> Result<Run, MemoryError> {
        self.optimization_transaction(|store| {
            let mut run = store.optimization(id)?;
            let cut = cut_mut(&mut run, index)?;
            if cut.state != CutState::Applied {
                return Err(MemoryError::CutState {
                    index,
                    state: cut.state.as_str(),
                });
            }
            cut.state = CutState::Undone;
            cut.note = None;
            store.conn.execute(
                "DELETE FROM rule_overrides WHERE rule = ?1 AND run_id = ?2 AND cut = ?3",
                params![cut.rule, id, signed(index)],
            )?;
            store.save_run(&run)?;
            Ok(run)
        })
    }

    fn mark_cut(
        &self,
        id: i64,
        index: usize,
        state: CutState,
        note: &str,
    ) -> Result<(), MemoryError> {
        let Ok(mut run) = self.optimization(id) else {
            return Ok(());
        };
        if let Ok(cut) = cut_mut(&mut run, index) {
            cut.state = state;
            cut.note = Some(note.to_owned());
            self.save_run(&run)?;
        }
        Ok(())
    }

    /// The accepted rule texts in effect, by rule name, for this build's `rules`. An accepted
    /// text whose rule Gitoodo changed (or dropped) since is removed here and its cut marked
    /// [`CutState::Stale`]: a new built-in rule is never masked by an old shortening.
    ///
    /// # Errors
    /// The read or a write fails.
    pub fn rule_overrides(
        &self,
        rules: &[Rule],
    ) -> Result<std::collections::BTreeMap<String, String>, MemoryError> {
        let rows = {
            let mut stmt = self
                .conn
                .prepare("SELECT rule, text, base, run_id, cut FROM rule_overrides")?;
            stmt.query_map([], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, i64>(3)?,
                    r.get::<_, i64>(4)?,
                ))
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?
        };
        let mut out = std::collections::BTreeMap::new();
        let mut stale = Vec::new();
        for (name, text, base, run, cut) in rows {
            match rules.iter().find(|r| r.name == name) {
                Some(rule) if text_digest(&rule.text) == base => {
                    out.insert(name, text);
                }
                _ => stale.push((name, run, usize::try_from(cut).unwrap_or(0))),
            }
        }
        if !stale.is_empty() {
            let tx = self.begin_write()?;
            for (name, run, cut) in stale {
                tx.execute("DELETE FROM rule_overrides WHERE rule = ?1", [&name])?;
                self.mark_cut(
                    run,
                    cut,
                    CutState::Stale,
                    &format!("Gitoodo's own text of rule {name} changed; its new text is in use"),
                )?;
            }
            tx.commit()?;
        }
        Ok(out)
    }

    /// The scheduled run is due initially, on request, after memory or rule changes, or after
    /// a week so unused entries are reconsidered. Harness rules are reviewed even with no entries.
    ///
    /// # Errors
    /// The read fails.
    pub fn optimization_due(
        &self,
        rules_digest: &str,
        requested: bool,
    ) -> Result<bool, MemoryError> {
        if requested || !self.noted()?.is_empty() {
            return Ok(true);
        }
        let Some(last) = self.optimizations(1)?.into_iter().next() else {
            return Ok(true);
        };
        if last.rules_digest != rules_digest {
            return Ok(true);
        }
        // Time alone makes entries eligible for archival. Revisit unchanged memory weekly,
        // including rejected archival candidates whose usefulness may have changed.
        let elapsed = last
            .at
            .parse::<jiff::Timestamp>()
            .is_ok_and(|at| jiff::Timestamp::now().as_second() - at.as_second() >= 7 * 86_400);
        if elapsed {
            return Ok(true);
        }
        let changed: i64 = self.conn.query_row(
            "SELECT count(*) FROM history WHERE at > ?1 AND origin != ?2",
            params![last.at, Origin::Optimization.as_str()],
            |r| r.get(0),
        )?;
        Ok(changed > 0)
    }
}

/// The new text a proposal brings, checked against its action.
fn shape(p: &Proposal, entries: &[Entry]) -> Result<Option<String>, String> {
    let text = p.text.as_deref().map(str::trim).filter(|t| !t.is_empty());
    match p.action {
        Action::Merge if entries.len() < 2 => Err("a merge needs two entries or more".into()),
        Action::Merge if entries.iter().any(|e| e.scope != entries[0].scope) => {
            Err("entries of different scopes are not merged".into())
        }
        Action::Shorten | Action::Archive | Action::Rewrite | Action::Keep
            if entries.len() != 1 =>
        {
            Err(format!("{} takes exactly one entry", p.action.as_str()))
        }
        Action::Conflict if entries.is_empty() => Err("a conflict names its entries".into()),
        Action::Conflict if p.reason.trim().is_empty() => {
            Err("a conflict says in its reason what contradicts".into())
        }
        Action::Keep if p.reason.trim().is_empty() => {
            Err("keep says in its reason why the entry stays".into())
        }
        Action::Merge | Action::Shorten | Action::Rewrite => {
            let text = text.ok_or_else(|| format!("{} needs a text", p.action.as_str()))?;
            validate_text(text).map(Some).map_err(|e| e.to_string())
        }
        Action::Archive | Action::Conflict | Action::Keep if text.is_some() => {
            Err(format!("{} takes no text", p.action.as_str()))
        }
        Action::Archive | Action::Conflict | Action::Keep => Ok(None),
    }
}

fn plan_cut(p: &CutProposal, index: usize, rules: &[Rule], cuts: &[Cut]) -> Result<Cut, String> {
    let rule = rules
        .iter()
        .find(|r| r.name == p.rule)
        .ok_or_else(|| format!("there is no rule {:?}", p.rule))?;
    if cuts.iter().any(|c| c.rule == rule.name) {
        return Err(format!("rule {} has a cut already", rule.name));
    }
    let text = p.text.trim();
    if text.is_empty() {
        return Err("a cut needs a text".into());
    }
    guard::check(text)
        .map_err(|kind| format!("the text looks like it contains {}", kind.describe()))?;
    if let Some(p) = crate::orchestration::brief::missing_placeholder(&rule.name, text) {
        return Err(format!("the text lacks {p}, which the brief fills in"));
    }
    let tokens_after = estimate_tokens(text);
    if tokens_after >= rule.tokens {
        return Err(format!(
            "it saves no tokens ({} before, {tokens_after} after)",
            rule.tokens
        ));
    }
    Ok(Cut {
        index,
        rule: rule.name.clone(),
        text: text.to_owned(),
        reason: reason_of(&p.reason)?,
        tokens_before: rule.tokens,
        tokens_after,
        diff: diff(&rule.text, text),
        state: CutState::Proposed,
        base: Some(text_digest(&rule.text)),
        note: None,
    })
}

fn cut_mut(run: &mut Run, index: usize) -> Result<&mut Cut, MemoryError> {
    let id = run.id;
    run.cuts
        .iter_mut()
        .find(|c| c.index == index)
        .ok_or(MemoryError::NoChange { run: id, index })
}

/// The changes of `run` an action takes: `index`, which must be in `state`, or all in `state`.
fn chosen(run: &Run, index: Option<usize>, state: State) -> Result<Vec<usize>, MemoryError> {
    match index {
        Some(i) => {
            let change =
                run.changes
                    .iter()
                    .find(|c| c.index == i)
                    .ok_or(MemoryError::NoChange {
                        run: run.id,
                        index: i,
                    })?;
            if change.state != state {
                return Err(MemoryError::ChangeState {
                    index: i,
                    state: change.state.as_str(),
                });
            }
            Ok(vec![i])
        }
        None => Ok(run
            .changes
            .iter()
            .filter(|c| c.state == state)
            .map(|c| c.index)
            .collect()),
    }
}

/// The scheduled job as it is added to `automation-jobs.json`.
#[must_use]
pub fn job() -> JobConfig {
    JobConfig {
        id: JOB_ID.to_owned(),
        enabled: true,
        schedule: CronExpr::try_from(JOB_CRON.to_owned()).map_or(
            Schedule::Interval {
                every_minutes: 7 * 24 * 60,
                window: None,
            },
            |expr| Schedule::Cron { expr },
        ),
        precheck: Precheck::MemoryOptimization,
        prompt: PROMPT.to_owned(),
        directory: "~".to_owned(),
    }
}

/// Adds the scheduled job once per installation: when the marker [`JOB_MARKER`] is missing and the
/// job file has no job of this id. A person who removes the job keeps it removed. Returns whether
/// the job was added.
///
/// # Errors
/// The job file is broken or cannot be written, or the marker cannot be written.
pub fn ensure_job(config_dir: &Path, state_dir: &Path) -> Result<bool, String> {
    let marker = state_dir.join(JOB_MARKER);
    if marker.exists() {
        return Ok(false);
    }
    let added = add_job(config_dir)?;
    std::fs::create_dir_all(state_dir)
        .and_then(|()| std::fs::write(&marker, br#"{"added":true}"#))
        .map_err(|e| format!("{JOB_MARKER}: {e}"))?;
    Ok(added)
}

fn add_job(config_dir: &Path) -> Result<bool, String> {
    let mut config = AutomationsConfig::load(config_dir).map_err(|e| e.to_string())?;
    if config.find(JOB_ID).is_some() {
        return Ok(false);
    }
    config.jobs.push(job());
    config.save(config_dir).map_err(|e| e.to_string())?;
    Ok(true)
}

/// A run on request (the app's button, `gitoodo memory optimize request`): the job is added when
/// it is missing, the next precheck hits and the dispatcher takes the job on its next pass,
/// through the usage gate like a due run.
///
/// # Errors
/// The job is switched off, the job file is broken, or a file cannot be written.
pub fn request(config_dir: &Path, state_dir: &Path) -> Result<(), String> {
    add_job(config_dir)?;
    let config = AutomationsConfig::load(config_dir).map_err(|e| e.to_string())?;
    if !config.find(JOB_ID).is_some_and(|j| j.enabled) {
        return Err(format!(
            "the automation {JOB_ID} is switched off; switch it on in Settings → Automations"
        ));
    }
    std::fs::create_dir_all(state_dir)
        .and_then(|()| std::fs::write(state_dir.join(REQUEST_FILE), b""))
        .map_err(|e| format!("{REQUEST_FILE}: {e}"))?;
    crate::automations::overview::request_run_now(state_dir, JOB_ID)
        .map_err(|e| format!("run now: {e}"))
}

/// A person asked for a run that has not happened yet.
#[must_use]
pub fn requested(state_dir: &Path) -> bool {
    state_dir.join(REQUEST_FILE).exists()
}

/// The requested run happened (an answer was handed in).
pub fn clear_request(state_dir: &Path) {
    let _ = std::fs::remove_file(state_dir.join(REQUEST_FILE));
}

#[cfg(test)]
mod tests;
