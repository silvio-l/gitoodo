//! What the optimisation session reads and answers, and the checked edits Gitoodo makes of the
//! answer (#2241).
//!
//! The session never writes a file. It reads [`Input`] (`gitoodo context optimize input`: the
//! repository's context files as numbered items, the waiting notes, the rules and the answer
//! format) and answers one [`Response`] (`gitoodo context optimize submit`). [`plan`] checks every
//! change against the files and the rules, applies the ones that hold item by item and measures
//! the tokens before and after. Refused changes are named with the reason.

use super::items::{self, Item, ItemKind};
use super::notes::Note;
use crate::memory::{MemoryError, estimate_tokens, guard};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

/// Changes taken from one answer; more are skipped and named.
pub const MAX_CHANGES: usize = 30;
/// Contradictions taken from one answer; more are skipped and named.
pub const MAX_CONFLICTS: usize = 10;
/// The longest text one change brings, in characters.
pub const MAX_TEXT_CHARS: usize = 2000;
/// The longest reason kept, in characters.
pub const MAX_REASON_CHARS: usize = 500;
/// A run changes (replaces, merges, removes) at most this share of a file's items, in percent,
/// and never fewer than [`MIN_CHANGED_ITEMS`]: point by point, never a rewrite.
pub const MAX_CHANGED_PERCENT: usize = 50;
/// See [`MAX_CHANGED_PERCENT`].
pub const MIN_CHANGED_ITEMS: usize = 3;

/// What the session is told: read the input, answer once, change nothing else.
pub const PROMPT: &str = "Curate one repository's agent context files (AGENTS.md, CLAUDE.md and \
     the like) for token efficiency and usefulness. Run `gitoodo context optimize input`: it \
     prints the files as numbered items, the repository notes workers collected, the rules and \
     the answer format as JSON. Take a note only when a later worker could not read it from the \
     code; to save tokens, merge duplicates, shorten wordy items without losing a fact and \
     remove what is outdated, item by item. Report items that contradict each other or are \
     inconsistent as a conflict and leave them as they are: a person decides which holds. Write your answer as one JSON object in the format the input \
     describes, check it with `gitoodo context optimize submit --check` and hand it in with \
     `gitoodo context optimize submit` (both read it on standard input). Change nothing else: no \
     files, no git, no other command. Then stop.";

/// The rules the input repeats; Gitoodo enforces them when it checks the answer.
pub const RULES: &str = "Change files item by item; never rewrite a file. Never change, add or \
     remove a security, trust, permission, approval, review or check rule: items marked protected \
     and everything in their sections stay as they are. Never write a secret, only where it is \
     found (keychain entry, file, variable name). Take a note only when the code does not show \
     it. Keep the repository's language and style. Headings stay; add under them.";

/// The answer format, as the input tells the agent.
pub const FORMAT: &str = "Answer one JSON object: {\"changes\": [...], \"skipped_notes\": \
     [...], \"conflicts\": [...]}. A change is {\"op\": \"add\"|\"replace\"|\"merge\"|\"remove\", \"file\": \"path\", \
     \"items\": [item ids], \"after\": item id, \"text\": \"markdown\", \"notes\": [note ids], \
     \"reason\": \"why\"}. add: new `text` after item `after` (left out: at the end of the file; \
     a file that does not exist yet is created); it names the notes it takes. replace: one item \
     gets `text`. merge: two or more items of one file become `text` (in the place of the \
     first). remove: the items go (no text). replace and merge must need fewer tokens unless they \
     take a note. Every change has a reason; write every `reason` in `language`. An item appears in at most one change. A skipped \
     note is {\"note\": id, \"reason\": \"why it is not taken\"}. A conflict is {\"items\": \
     [\"file#item id\", ...], \"reason\": \"what contradicts\"}: two items or more that contradict \
     each other; they stay unchanged and a person decides, so no change may touch them. An \
     empty answer is {\"changes\": [], \"skipped_notes\": [], \"conflicts\": []}.";

/// A context file as read from the repository's default branch; `content` is `None` for a file
/// that does not exist there yet (it may be created).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SourceFile {
    pub path: String,
    pub content: Option<String>,
    /// The blob id on the base branch, for the commit.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sha: Option<String>,
}

/// One file as the agent sees it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct InputFile {
    pub path: String,
    pub exists: bool,
    pub tokens: usize,
    pub items: Vec<Item>,
}

/// What `gitoodo context optimize input` prints.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Input {
    pub repo: String,
    /// The language Gitoodo writes in on this repository's forge: reasons in it.
    pub language: String,
    pub rules: &'static str,
    pub format: &'static str,
    /// Token estimate of the existing files together.
    pub tokens: usize,
    pub files: Vec<InputFile>,
    pub notes: Vec<Note>,
}

/// The input for `files` and `notes`.
#[must_use]
pub fn input(repo: &str, language: &str, files: &[SourceFile], notes: Vec<Note>) -> Input {
    let files: Vec<InputFile> = files
        .iter()
        .map(|f| {
            let text = f.content.as_deref().unwrap_or_default();
            InputFile {
                path: f.path.clone(),
                exists: f.content.is_some(),
                tokens: tokens_of(text),
                items: items::parse(text),
            }
        })
        .collect();
    Input {
        repo: repo.to_owned(),
        language: language.to_owned(),
        rules: RULES,
        format: FORMAT,
        tokens: files.iter().map(|f| f.tokens).sum(),
        files,
        notes,
    }
}

/// The token estimate of a file's text (`memory::estimate_tokens`); an empty file has none.
#[must_use]
pub fn tokens_of(text: &str) -> usize {
    if text.trim().is_empty() {
        0
    } else {
        estimate_tokens(text)
    }
}

/// What a change does.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Op {
    Add,
    Replace,
    Merge,
    Remove,
}

impl Op {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Add => "add",
            Self::Replace => "replace",
            Self::Merge => "merge",
            Self::Remove => "remove",
        }
    }
}

/// One change as the agent proposes it.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Proposal {
    pub op: Op,
    pub file: String,
    #[serde(default)]
    pub items: Vec<usize>,
    #[serde(default)]
    pub after: Option<usize>,
    #[serde(default)]
    pub text: Option<String>,
    #[serde(default)]
    pub notes: Vec<i64>,
    #[serde(default)]
    pub reason: String,
}

/// A note the agent did not take, and why.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Skip {
    pub note: i64,
    #[serde(default)]
    pub reason: String,
}

/// Items that contradict each other, as the agent reports them (`file#item`).
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ConflictProposal {
    pub items: Vec<String>,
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
    pub skipped_notes: Vec<Skip>,
    #[serde(default)]
    pub conflicts: Vec<ConflictProposal>,
}

/// One item of a contradiction, with its text as it is.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ConflictItem {
    pub file: String,
    pub item: usize,
    pub text: String,
}

/// A checked contradiction: nothing of it changes, a person decides (#2241).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Conflict {
    pub items: Vec<ConflictItem>,
    pub reason: String,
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
        let start = text
            .rfind("```json")
            .ok_or_else(|| MemoryError::Response("no JSON object in the answer".into()))?
            + "```json".len();
        let rest = &text[start..];
        let end = rest
            .find("```")
            .ok_or_else(|| MemoryError::Response("the JSON block is not closed".into()))?;
        rest[..end].trim()
    };
    serde_json::from_str(json).map_err(|e| MemoryError::Response(e.to_string()))
}

/// One checked change.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Change {
    /// 1-based number within the run.
    pub index: usize,
    pub op: Op,
    pub file: String,
    /// The items it changes (add: none).
    pub items: Vec<usize>,
    /// The changed items' text before (add: empty).
    pub before: String,
    /// The new text (remove: none).
    pub after: Option<String>,
    pub reason: String,
    /// The notes it takes.
    pub notes: Vec<i64>,
    pub tokens_before: usize,
    pub tokens_after: usize,
}

/// One file after the run.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FilePlan {
    pub path: String,
    /// Whether it existed on the base branch.
    pub existed: bool,
    pub sha: Option<String>,
    pub tokens_before: usize,
    pub tokens_after: usize,
    /// The new content (the old one when nothing changed).
    pub content: String,
    pub changed: bool,
}

/// The checked answer: what the pull request carries.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Plan {
    pub changes: Vec<Change>,
    /// Proposals refused while checking, with the reason.
    pub skipped: Vec<String>,
    pub files: Vec<FilePlan>,
    pub tokens_before: usize,
    pub tokens_after: usize,
    /// Notes a change takes.
    pub notes_taken: Vec<i64>,
    /// Notes the agent left out, with its reason.
    pub notes_skipped: Vec<Skip>,
    /// Contradictions left to a person.
    #[serde(default)]
    pub conflicts: Vec<Conflict>,
}

impl Plan {
    /// Whether any file changes.
    #[must_use]
    pub fn changes_files(&self) -> bool {
        self.files.iter().any(|f| f.changed)
    }
}

fn clip(text: &str, max: usize) -> String {
    let text = text.trim();
    match text.char_indices().nth(max) {
        Some((at, _)) => format!("{}…", &text[..at]),
        None => text.to_owned(),
    }
}

fn reason_of(text: &str) -> Result<String, String> {
    guard::check(text).map_err(|kind| {
        format!(
            "the reason looks like it contains {}; it is not kept",
            kind.describe()
        )
    })?;
    Ok(clip(text, MAX_REASON_CHARS))
}

/// A new text: trimmed, not empty, not too long, no secret, no security, trust or check rule.
fn new_text(text: Option<&str>, op: Op) -> Result<String, String> {
    let text = text
        .map(str::trim)
        .filter(|t| !t.is_empty())
        .ok_or_else(|| format!("{} needs a text", op.as_str()))?;
    let chars = text.chars().count();
    if chars > MAX_TEXT_CHARS {
        return Err(format!(
            "the text has {chars} characters, at most {MAX_TEXT_CHARS} are allowed"
        ));
    }
    guard::check(text)
        .map_err(|kind| format!("the text looks like it contains {}", kind.describe()))?;
    if items::guarded(text) {
        return Err(
            "the text touches a security, trust or check rule, which the optimisation never \
             changes"
                .into(),
        );
    }
    Ok(text.to_owned())
}

/// What happens to one file's items.
#[derive(Default)]
struct Edits {
    /// Item id → its new text (`None`: removed).
    replaced: BTreeMap<usize, Option<String>>,
    /// Item id → texts inserted after it.
    after: BTreeMap<usize, Vec<String>>,
    /// Texts added at the end.
    end: Vec<String>,
    /// Items replaced, merged or removed so far.
    changed: usize,
}

struct FileState<'a> {
    source: &'a SourceFile,
    items: Vec<Item>,
    edits: Edits,
}

impl FileState<'_> {
    fn limit(&self) -> usize {
        let body = self
            .items
            .iter()
            .filter(|i| i.kind != ItemKind::Heading)
            .count();
        (body * MAX_CHANGED_PERCENT / 100).max(MIN_CHANGED_ITEMS)
    }
}

/// Checks `response` against `files` and `notes` and applies what holds, item by item.
#[must_use]
pub fn plan(files: &[SourceFile], notes: &[Note], response: &Response) -> Plan {
    let mut states: Vec<FileState<'_>> = files
        .iter()
        .map(|source| FileState {
            items: items::parse(source.content.as_deref().unwrap_or_default()),
            source,
            edits: Edits::default(),
        })
        .collect();
    let known_notes: BTreeSet<i64> = notes.iter().map(|n| n.id).collect();
    let mut used: BTreeSet<(String, usize)> = BTreeSet::new();
    let mut changes = Vec::new();
    let mut skipped = Vec::new();
    // Contradictions first: their items stay as they are, so no change may pick one side.
    let mut conflicts = Vec::new();
    for (n, proposal) in response.conflicts.iter().enumerate() {
        if n == MAX_CONFLICTS {
            skipped.push(format!(
                "conflicts {} to {}: at most {MAX_CONFLICTS} per run",
                n + 1,
                response.conflicts.len()
            ));
            break;
        }
        match conflict(proposal, &states) {
            Ok(found) => {
                for item in &found.items {
                    used.insert((item.file.clone(), item.item));
                }
                conflicts.push(found);
            }
            Err(why) => skipped.push(format!("conflict {}: {why}", n + 1)),
        }
    }
    for (n, proposal) in response.changes.iter().enumerate() {
        if n == MAX_CHANGES {
            skipped.push(format!(
                "changes {} to {}: at most {MAX_CHANGES} changes per run",
                n + 1,
                response.changes.len()
            ));
            break;
        }
        match check(
            proposal,
            &mut states,
            &known_notes,
            &mut used,
            changes.len() + 1,
        ) {
            Ok(change) => changes.push(change),
            Err(why) => skipped.push(format!("change {}: {why}", n + 1)),
        }
    }
    let files: Vec<FilePlan> = states.iter().map(render).collect();
    let mut taken: Vec<i64> = changes.iter().flat_map(|c| c.notes.clone()).collect();
    taken.sort_unstable();
    taken.dedup();
    // Every note the session saw is handled: taken, skipped with its reason, or (not named)
    // skipped without one, so a note the agent passes over does not start run after run.
    let mut notes_skipped: Vec<Skip> = Vec::new();
    for note in notes {
        if taken.contains(&note.id) || notes_skipped.iter().any(|s| s.note == note.id) {
            continue;
        }
        let reason = response
            .skipped_notes
            .iter()
            .find(|s| s.note == note.id)
            .map(|s| reason_of(&s.reason).unwrap_or_default())
            .unwrap_or_default();
        notes_skipped.push(Skip {
            note: note.id,
            reason,
        });
    }
    Plan {
        tokens_before: files.iter().map(|f| f.tokens_before).sum(),
        tokens_after: files.iter().map(|f| f.tokens_after).sum(),
        changes,
        skipped,
        files,
        notes_taken: taken,
        notes_skipped,
        conflicts,
    }
}

/// Checks a reported contradiction: two distinct items or more of the context files, and a reason.
fn conflict(p: &ConflictProposal, states: &[FileState<'_>]) -> Result<Conflict, String> {
    let reason = reason_of(&p.reason)?;
    if reason.is_empty() {
        return Err("a conflict needs a reason".into());
    }
    let mut items: Vec<ConflictItem> = Vec::new();
    for reference in &p.items {
        let (file, id) = reference
            .rsplit_once('#')
            .and_then(|(file, id)| Some((file, id.parse::<usize>().ok()?)))
            .ok_or_else(|| format!("{reference:?} is no item (file#id)"))?;
        let state = states
            .iter()
            .find(|s| s.source.path == file)
            .ok_or_else(|| format!("{file:?} is not one of the context files"))?;
        let item = state
            .items
            .iter()
            .find(|i| i.id == id)
            .ok_or_else(|| format!("{file} has no item {id}"))?;
        if !items.iter().any(|i| i.file == file && i.item == id) {
            items.push(ConflictItem {
                file: file.to_owned(),
                item: id,
                text: item.text.clone(),
            });
        }
    }
    if items.len() < 2 {
        return Err("a conflict names two items or more".into());
    }
    Ok(Conflict { items, reason })
}

/// Whether `p` has the shape of its operation with `count` distinct items; its new text.
fn shaped(p: &Proposal, count: usize) -> Result<Option<String>, String> {
    let shape = match (p.op, count) {
        (Op::Add, 0) => Ok(()),
        (Op::Add, _) => Err("add takes no items (it names `after`)"),
        (Op::Replace, 1) => Ok(()),
        (Op::Replace, _) => Err("replace takes exactly one item"),
        (Op::Merge, n) if n >= 2 => Ok(()),
        (Op::Merge, _) => Err("merge takes two items or more"),
        (Op::Remove, n) if n >= 1 => Ok(()),
        (Op::Remove, _) => Err("remove names its items"),
    };
    shape.map_err(str::to_owned)?;
    if p.op != Op::Add && p.after.is_some() {
        return Err(format!("{} takes no `after`", p.op.as_str()));
    }
    match p.op {
        Op::Remove => {
            if p.text.as_deref().is_some_and(|t| !t.trim().is_empty()) {
                return Err("remove takes no text".into());
            }
            Ok(None)
        }
        op => Ok(Some(new_text(p.text.as_deref(), op)?)),
    }
}

fn check(
    p: &Proposal,
    states: &mut [FileState<'_>],
    known_notes: &BTreeSet<i64>,
    used: &mut BTreeSet<(String, usize)>,
    index: usize,
) -> Result<Change, String> {
    let state = states
        .iter_mut()
        .find(|s| s.source.path == p.file)
        .ok_or_else(|| format!("{:?} is not one of the context files", p.file))?;
    if let Some(id) = p.notes.iter().find(|id| !known_notes.contains(id)) {
        return Err(format!("there is no waiting note {id}"));
    }
    let reason = reason_of(&p.reason)?;
    if reason.is_empty() {
        return Err("a change needs a reason".into());
    }
    let mut ids: Vec<usize> = Vec::new();
    for id in &p.items {
        if !ids.contains(id) {
            ids.push(*id);
        }
    }
    let mut picked: Vec<&Item> = Vec::new();
    for id in &ids {
        let item = state
            .items
            .iter()
            .find(|i| i.id == *id)
            .ok_or_else(|| format!("{} has no item {id}", p.file))?;
        if item.protected {
            return Err(format!(
                "item {id} of {} is a security, trust or check rule (protected)",
                p.file
            ));
        }
        if item.kind == ItemKind::Heading {
            return Err(format!(
                "item {id} of {} is a heading; headings stay",
                p.file
            ));
        }
        if used.contains(&(p.file.clone(), *id)) {
            return Err(format!(
                "item {id} of {} is in an earlier change or a reported conflict",
                p.file
            ));
        }
        picked.push(item);
    }
    let after = shaped(p, ids.len())?;
    let before = picked
        .iter()
        .map(|i| i.text.as_str())
        .collect::<Vec<_>>()
        .join("\n\n");
    let tokens_before = if before.is_empty() {
        0
    } else {
        estimate_tokens(&before)
    };
    let tokens_after = after.as_deref().map_or(0, estimate_tokens);
    match p.op {
        Op::Add => {
            if p.notes.is_empty() {
                return Err("add names the notes it takes".into());
            }
            if let Some(anchor) = p.after {
                let item = state
                    .items
                    .iter()
                    .find(|i| i.id == anchor)
                    .ok_or_else(|| format!("{} has no item {anchor}", p.file))?;
                if item.protected {
                    return Err(format!(
                        "item {anchor} of {} is a security, trust or check rule or in such a \
                         section; nothing is added there",
                        p.file
                    ));
                }
            }
        }
        Op::Replace | Op::Merge if p.notes.is_empty() && tokens_after >= tokens_before => {
            return Err(format!(
                "it saves no tokens ({tokens_before} before, {tokens_after} after)"
            ));
        }
        _ => {}
    }
    if p.op != Op::Add && state.edits.changed + ids.len() > state.limit() {
        return Err(format!(
            "{} would change more than {} of its items in one run (point by point, never a \
             rewrite)",
            p.file,
            state.limit()
        ));
    }
    // Recorded only now that the change holds.
    match (p.op, &after) {
        (Op::Add, Some(text)) => match p.after {
            Some(anchor) => state
                .edits
                .after
                .entry(anchor)
                .or_default()
                .push(text.clone()),
            None => state.edits.end.push(text.clone()),
        },
        (Op::Replace | Op::Merge, Some(text)) => {
            state.edits.replaced.insert(ids[0], Some(text.clone()));
            for id in &ids[1..] {
                state.edits.replaced.insert(*id, None);
            }
        }
        _ => {
            for id in &ids {
                state.edits.replaced.insert(*id, None);
            }
        }
    }
    if p.op != Op::Add {
        state.edits.changed += ids.len();
    }
    for id in &ids {
        used.insert((p.file.clone(), *id));
    }
    let mut notes = p.notes.clone();
    notes.sort_unstable();
    notes.dedup();
    Ok(Change {
        index,
        op: p.op,
        file: p.file.clone(),
        items: ids,
        before,
        after,
        reason,
        notes,
        tokens_before,
        tokens_after,
    })
}

fn is_list(text: &str) -> bool {
    let first = text.lines().next().unwrap_or_default();
    items::parse(first)
        .first()
        .is_some_and(|i| i.kind == ItemKind::ListItem)
}

/// Pushes `text` after the output so far: right below a list item when both are list items,
/// else after one blank line.
fn push_block(out: &mut Vec<String>, text: &str, prev_list: bool) {
    let tight = prev_list && is_list(text);
    if !tight && out.last().is_some_and(|l| !l.trim().is_empty()) {
        out.push(String::new());
    }
    out.extend(text.lines().map(str::to_owned));
}

/// The file after its edits.
fn render(state: &FileState<'_>) -> FilePlan {
    let old = state.source.content.as_deref().unwrap_or_default();
    let lines: Vec<&str> = old.lines().collect();
    let edits = &state.edits;
    let mut out: Vec<String> = Vec::new();
    let mut cursor = 0;
    let mut dropped = false;
    for item in &state.items {
        let (start, end) = item.lines;
        for line in &lines[cursor..start] {
            // After a removed item, the blank lines that separated it go with it.
            if dropped && line.trim().is_empty() && out.last().is_none_or(|l| l.trim().is_empty()) {
                continue;
            }
            out.push((*line).to_owned());
        }
        dropped = false;
        let mut prev_list = item.kind == ItemKind::ListItem;
        match edits.replaced.get(&item.id) {
            None => out.extend(lines[start..end].iter().map(|l| (*l).to_owned())),
            Some(Some(text)) => {
                out.extend(text.lines().map(str::to_owned));
                prev_list = is_list(text);
            }
            Some(None) => {
                dropped = true;
                // A removed item between two blank lines leaves one.
                while out.last().is_some_and(|l| l.trim().is_empty())
                    && lines.get(end).is_some_and(|l| l.trim().is_empty())
                {
                    out.pop();
                }
            }
        }
        if let Some(added) = edits.after.get(&item.id) {
            for text in added {
                push_block(&mut out, text, prev_list);
                prev_list = is_list(text);
            }
            // The next item starts on the next line: keep the blank line it had, or add one.
            let next_blank = lines.get(end).is_none_or(|l| l.trim().is_empty());
            if !next_blank && !(prev_list && lines.get(end).is_some_and(|l| is_list(l))) {
                out.push(String::new());
            }
        }
        cursor = end;
    }
    for line in &lines[cursor.min(lines.len())..] {
        if dropped && line.trim().is_empty() && out.last().is_none_or(|l| l.trim().is_empty()) {
            continue;
        }
        out.push((*line).to_owned());
    }
    while out.last().is_some_and(|l| l.trim().is_empty()) {
        out.pop();
    }
    let last_list = state
        .items
        .last()
        .is_some_and(|i| i.kind == ItemKind::ListItem && !edits.replaced.contains_key(&i.id));
    let mut prev_list = last_list;
    for text in &edits.end {
        push_block(&mut out, text, prev_list);
        prev_list = is_list(text);
    }
    while out.first().is_some_and(|l| l.trim().is_empty()) {
        out.remove(0);
    }
    let mut content = out.join("\n");
    if !content.is_empty() {
        content.push('\n');
    }
    let changed = !edits.replaced.is_empty() || !edits.after.is_empty() || !edits.end.is_empty();
    let content = if changed { content } else { old.to_owned() };
    FilePlan {
        path: state.source.path.clone(),
        existed: state.source.content.is_some(),
        sha: state.source.sha.clone(),
        tokens_before: tokens_of(old),
        tokens_after: tokens_of(&content),
        changed: changed && content != old,
        content,
    }
}

#[cfg(test)]
mod tests;
