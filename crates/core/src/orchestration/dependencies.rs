//! Dependency lines: an issue waits for another issue or pull request only where a line says so
//! explicitly (#962). One parser for the classifier, the read model, the hygiene pass and the
//! release scope, and one lookup of a dependency's state, so the app's queue and the dispatcher
//! reach the same verdict.

use crate::forge::{ForgeAdapter, ForgeError};
use crate::model::{Comment, Issue, IssueKind, Repo};
use std::collections::{BTreeMap, BTreeSet};

/// The phrases that start a dependency line, lowercase; longer variants before their prefixes.
/// Kept small on purpose: anything else in a line (status notes, "noch offen", a mention in the
/// middle of a sentence) is never a dependency.
const KEYWORDS: [&str; 10] = [
    "depends on",
    "blocked by",
    "waits for",
    "wartet auf",
    "abhängig von",
    "blockiert bis",
    "abhängigkeiten",
    "abhängigkeit",
    "depende de",
    "bloqueado por",
];

/// Words allowed between two references.
const JOINERS: [&str; 4] = ["and", "und", "y", "&"];

/// `line` without a leading list bullet (`-`, `*`, `+`, `1.`, `1)`) and surrounding spaces.
fn strip_bullet(line: &str) -> &str {
    let line = line.trim_start();
    if let Some(rest) = line
        .strip_prefix(['-', '*', '+'])
        .filter(|r| r.starts_with([' ', '\t']))
    {
        return rest.trim_start();
    }
    let digits = line.len() - line.trim_start_matches(|c: char| c.is_ascii_digit()).len();
    if digits > 0
        && let Some(rest) = line[digits..]
            .strip_prefix(['.', ')'])
            .filter(|r| r.starts_with([' ', '\t']))
    {
        return rest.trim_start();
    }
    line
}

/// What follows the dependency keyword at the start of `line`, or `None` for any other line.
fn after_keyword(line: &str) -> Option<&str> {
    let rest = strip_bullet(line);
    let rest = rest.strip_prefix("**").unwrap_or(rest).trim_start();
    KEYWORDS.iter().find_map(|keyword| {
        let head = rest.get(..keyword.len())?;
        if head.to_lowercase() != *keyword {
            return None;
        }
        let tail = &rest[keyword.len()..];
        // A whole phrase: "Abhängigkeitsgraph" or "blocked byte" are no keyword.
        tail.chars()
            .next()
            .is_none_or(|c| c == ':' || c == '*' || c.is_whitespace())
            .then(|| tail.trim_start_matches(|c: char| c == ':' || c == '*' || c.is_whitespace()))
    })
}

/// One reference token (`#12`, `repo#12`, `owner/repo#12`, nested namespaces allowed).
fn reference(token: &str, repo: &Repo) -> Option<(String, u64)> {
    reference_in(token, &repo.full_name, &repo.owner)
}

/// Resolves a forge reference relative to the assigned repository.
pub fn reference_in(token: &str, repo: &str, owner: &str) -> Option<(String, u64)> {
    let (prefix, digits) = token.rsplit_once('#')?;
    let number = digits
        .parse::<u64>()
        .ok()
        .filter(|_| digits.chars().all(|c| c.is_ascii_digit()))?;
    if !prefix
        .chars()
        .all(|c| c.is_alphanumeric() || "_./-".contains(c))
    {
        return None;
    }
    let full_name = if prefix.is_empty() {
        repo.to_owned()
    } else if prefix.contains('/') {
        prefix.to_owned()
    } else {
        format!("{owner}/{prefix}")
    };
    Some((full_name, number))
}

/// The dependencies `text` declares: references right after a dependency keyword at the start of
/// a line (after an optional list bullet and bold marker), separated by commas, spaces, "and" or
/// "und". The list ends at the first word that is no reference, so `Wartet auf: #12 (Basis)`
/// names #12 and `Worker fertig: PR #1382, wartet auf gate/nas.` names nothing.
pub fn references(text: &str, repo: &Repo) -> BTreeSet<(String, u64)> {
    let mut out = BTreeSet::new();
    for rest in text.lines().filter_map(after_keyword) {
        for token in rest.split(|c: char| c == ',' || c.is_whitespace()) {
            let token = token
                .trim_start_matches(['(', '`', '*'])
                .trim_end_matches(['.', ';', ':', '!', ')', '`', '*']);
            if token.is_empty() || JOINERS.iter().any(|j| token.eq_ignore_ascii_case(j)) {
                continue;
            }
            let Some(found) = reference(token, repo) else {
                break;
            };
            out.insert(found);
        }
    }
    out
}

/// `line` without the reference to `dep`, when it is a dependency line naming it (#2109): `None`
/// for any other line, `Some(None)` when `dep` was its only reference (the line goes), else the
/// line with the other references kept in their order and the text after them unchanged.
fn line_without(line: &str, repo: &Repo, dep: &Key) -> Option<Option<String>> {
    let rest = after_keyword(line)?;
    let head = &line[..line.len() - rest.len()];
    let mut kept: Vec<&str> = Vec::new();
    let mut found = false;
    let mut at = rest;
    loop {
        let trimmed = at.trim_start_matches(|c: char| c == ',' || c.is_whitespace());
        let end = trimmed
            .find(|c: char| c == ',' || c.is_whitespace())
            .unwrap_or(trimmed.len());
        let raw = &trimmed[..end];
        if raw.is_empty() {
            at = trimmed;
            break;
        }
        let token = raw
            .trim_start_matches(['(', '`', '*'])
            .trim_end_matches(['.', ';', ':', '!', ')', '`', '*']);
        if token.is_empty() || JOINERS.iter().any(|j| token.eq_ignore_ascii_case(j)) {
            at = &trimmed[end..];
            continue;
        }
        let Some(reference) = reference(token, repo) else {
            at = trimmed;
            break;
        };
        if &reference == dep {
            found = true;
        } else {
            kept.push(token);
        }
        at = &trimmed[end..];
    }
    if !found {
        return None;
    }
    if kept.is_empty() {
        return Some(None);
    }
    let tail = if at.is_empty() {
        String::new()
    } else {
        format!(" {at}")
    };
    Some(Some(format!("{head}{}{tail}", kept.join(", "))))
}

/// `body` without its dependency on `dep` (#2109: the answer to a cycle question takes the edge
/// out): every dependency line naming it loses that reference, a line naming only it goes.
/// `None` when no line names it.
#[must_use]
pub fn without(body: &str, repo: &Repo, dep: &Key) -> Option<String> {
    let mut changed = false;
    let mut out: Vec<String> = Vec::new();
    for line in body.split('\n') {
        match line_without(line, repo, dep) {
            None => out.push(line.to_owned()),
            Some(kept) => {
                changed = true;
                out.extend(kept);
            }
        }
    }
    changed.then(|| out.join("\n"))
}

/// The dependencies of `issue`: its body and the comments a person wrote. Gitoodo's own comments
/// (status notes, leases, worker reports, see [`crate::authorship::is_automated`]) only describe
/// and never declare one; a self-reference is dropped. The edges with their origin:
/// [`super::dep_graph::lines`].
pub fn dependencies(issue: &Issue, comments: &[Comment], repo: &Repo) -> BTreeSet<(String, u64)> {
    super::dep_graph::lines(issue, comments, repo).key_set()
}

/// Words that put an issue off until something else is done, in the app's languages; lowercase.
/// A sentence with one of them and an issue reference defers ([`deferral`]).
const DEFER_WORDS: &[&str] = &[
    // en
    "defer",
    "postpone",
    "put off",
    "put on hold",
    "hold off",
    "wait until",
    "wait till",
    "wait for",
    "until after",
    "not before",
    // de
    "zurückstell",
    "zurueckstell",
    "verschieb",
    "warten bis",
    "warten, bis",
    "warte, bis",
    "warte bis",
    "abwarten",
    "erst nach",
    "erst wenn",
    "erst, wenn",
    "nicht vor",
    // es
    "aplaz",
    "pospon",
    "esperar a",
    "esperar hasta",
    "hasta que",
    // hi
    "तक रोक",
    "तक प्रतीक्षा",
    "के बाद",
    // ar
    "تأجيل",
    "أجّل",
    "انتظر حتى",
    "حتى يتم",
    // zh-Hans
    "推迟",
    "延后",
    "暂缓",
    "等到",
];

/// The issues a person's answer defers the issue until (#1792): references in a sentence that
/// also says "defer until", "zurückstellen, bis", "warten bis", "erst nach" or the like
/// ([`DEFER_WORDS`]), e.g. `Zurückstellen, bis #1512 in dev ist, dann hier neu starten`.
/// Sentences end at a line break or a full stop followed by a space; a reference elsewhere in
/// the text ("as in #12") defers nothing.
#[must_use]
pub fn deferral(text: &str, repo: &Repo) -> BTreeSet<Key> {
    let mut out = BTreeSet::new();
    for sentence in text
        .lines()
        .flat_map(|l| l.split(". "))
        .flat_map(|s| s.split(['。', '؛', '।']))
    {
        let lower = sentence.to_lowercase();
        if !DEFER_WORDS.iter().any(|w| lower.contains(w)) {
            continue;
        }
        for token in sentence.split(|c: char| c == ',' || c.is_whitespace()) {
            let token = token
                .trim_start_matches(['(', '`', '*', '"', '\'', '„', '“'])
                .trim_end_matches(['.', ';', ':', '!', '?', ')', '`', '*', '"', '\'', '“', '”']);
            if let Some(found) = reference(token, repo) {
                out.insert(found);
            }
        }
    }
    out
}

/// Words with which a worker says, in its own words, that another issue must land first.
const BLOCKING_WORDS: &[&str] = &[
    "blocked by",
    "blocked on",
    "is blocked until",
    "depends on",
    "dependent on",
    "waits for",
    "waiting for",
    "waiting on",
    "must land first",
    "has to land first",
    "needs to land first",
    "must be merged first",
    "lands first",
    "prerequisite",
    "blockiert durch",
    "blockiert von",
    "abhängig von",
    "hängt von",
    "wartet auf",
    "muss zuerst",
    "voraussetzung",
];

/// The one issue a worker's last words name as blocking its issue `own` without recording it
/// (whispaste #1791: "Blocked by #1789, no PR"): the screen's lines that pair a blocking word
/// ([`BLOCKING_WORDS`]) with an issue reference. `None` unless exactly one issue other than `own`
/// is named that way, so a summary that mentions several issues never records a guess. Only
/// `#N` of the worker's own repository counts.
#[must_use]
pub fn named_blocker(screen: &str, own: u64) -> Option<(u64, String)> {
    let mut found: Option<(u64, String)> = None;
    for line in screen.lines() {
        let lower = line.to_lowercase();
        if !BLOCKING_WORDS.iter().any(|w| lower.contains(w)) {
            continue;
        }
        for token in line.split(|c: char| c == ',' || c.is_whitespace()) {
            let token = token
                .trim_start_matches(['(', '`', '*', '"', '\''])
                .trim_end_matches(['.', ';', ':', '!', '?', ')', '`', '*', '"', '\'']);
            let Some(digits) = token.strip_prefix('#') else {
                continue;
            };
            let Ok(number) = digits.parse::<u64>() else {
                continue;
            };
            if number == own || !digits.chars().all(|c| c.is_ascii_digit()) {
                continue;
            }
            match &found {
                Some((seen, _)) if *seen != number => return None,
                Some(_) => {}
                None => found = Some((number, line.trim().to_owned())),
            }
        }
    }
    found
}

/// Every dependency of `issue`: its dependency lines ([`dependencies`]) and the issues the forge's
/// own dependency feature records as blocking it ([`ForgeAdapter::issue_blockers`]), as
/// [`super::dep_graph::declared`] builds them. One lookup for the dispatcher and the hygiene pass
/// (the read model and the release pull read the edges with their origin there), so a dependency set on the forge holds
/// the issue back like a `Depends on` line (a merge would otherwise succeed and leave the issue
/// open, because the forge refuses to close it). Inside a classifier poll the forge's answer is
/// reused while the issue is unchanged, for at most [`BLOCKERS_MAX_AGE`], spread per issue up to
/// twice that so the issues read together at launch do not all expire in one poll (#1950).
///
/// # Errors
/// A [`ForgeError`] of reading the forge's dependencies (not found or forbidden count as none).
pub async fn all(
    adapter: &dyn ForgeAdapter,
    issue: &Issue,
    comments: &[Comment],
    repo: &Repo,
) -> Result<BTreeSet<Key>, ForgeError> {
    Ok(super::dep_graph::declared(adapter, issue, comments, repo)
        .await?
        .key_set())
}

/// Reuse of the forge's dependencies of an unchanged issue inside a classifier poll, at least:
/// each issue's own limit lies between this and twice this
/// ([`crate::forge::comment_cache::staggered`]).
pub const BLOCKERS_MAX_AGE: std::time::Duration = std::time::Duration::from_secs(30 * 60);

type BlockerEntries =
    std::collections::HashMap<String, (time::OffsetDateTime, std::time::Instant, Vec<Key>)>;

fn blockers_fresh(key: &str, age: std::time::Duration) -> bool {
    age < crate::forge::comment_cache::staggered(BLOCKERS_MAX_AGE, key)
}

fn trim_blockers(entries: &mut BlockerEntries, now: std::time::Instant) {
    if entries.len() >= 20_000 {
        entries.retain(|key, (_, at, _)| blockers_fresh(key, now.saturating_duration_since(*at)));
    }
}

/// The forge's dependencies of `issue`; see [`all`] for the reuse.
pub(super) async fn blockers(
    adapter: &dyn ForgeAdapter,
    repo: &Repo,
    issue: &Issue,
) -> Result<Vec<Key>, ForgeError> {
    static KEPT: std::sync::Mutex<Option<BlockerEntries>> = std::sync::Mutex::new(None);
    let cached = crate::forge::read_cache::active();
    let key = format!("{}#{}", repo.html_url, issue.number);
    let now = std::time::Instant::now();
    if cached {
        let kept = KEPT
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .get_or_insert_with(std::collections::HashMap::new)
            .get(&key)
            .filter(|(updated, at, _)| {
                *updated == issue.updated_at
                    && blockers_fresh(&key, now.saturating_duration_since(*at))
            })
            .map(|(_, _, refs)| refs.clone());
        if let Some(refs) = kept {
            return Ok(refs);
        }
    }
    let refs = adapter.issue_blockers(repo, issue.number).await?;
    if cached {
        let mut guard = KEPT
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let map = guard.get_or_insert_with(std::collections::HashMap::new);
        trim_blockers(map, now);
        map.insert(key, (issue.updated_at, now, refs.clone()));
    }
    Ok(refs)
}

/// Whether issue or pull request `number` of `target` is open: `Some(open)`, or `None` when it
/// cannot be known (repository not among the account's, missing, no access). The one lookup the
/// classifier and the read model share; both treat `None` as blocking (fail closed).
///
/// # Errors
/// Any other [`ForgeError`] of the lookup.
pub async fn state_of(
    adapter: &dyn ForgeAdapter,
    target: Option<&Repo>,
    number: u64,
) -> Result<Option<bool>, ForgeError> {
    let Some(target) = target else {
        return Ok(None);
    };
    match adapter.get_issue(target, number, IssueKind::Issue).await {
        Ok(issue) => Ok(Some(issue.open)),
        Err(ForgeError::NotFound | ForgeError::Forbidden { .. }) => Ok(None),
        Err(err) => Err(err),
    }
}

/// The references of `refs` that still block: open, or unknown/inaccessible (fail closed,
/// including a missing cross-repo target). Empty when every dependency is closed or merged.
///
/// # Errors
/// A [`ForgeError`] other than not found / forbidden while reading a dependency.
pub async fn open_refs(
    adapter: &dyn ForgeAdapter,
    repo: &Repo,
    refs: &BTreeSet<(String, u64)>,
) -> Result<BTreeSet<Key>, ForgeError> {
    let others = if refs.iter().any(|(name, _)| name != &repo.full_name) {
        adapter.list_repos().await?
    } else {
        Vec::new()
    };
    let mut open = BTreeSet::new();
    for (name, number) in refs {
        let target = (name == &repo.full_name)
            .then_some(repo)
            .or_else(|| others.iter().find(|r| &r.full_name == name));
        if state_of(adapter, target, *number).await? != Some(false) {
            open.insert((name.clone(), *number));
        }
    }
    Ok(open)
}

/// Unknown/inaccessible dependencies fail closed, including a missing cross-repo target.
///
/// # Errors
/// See [`open_refs`].
pub async fn all_closed(
    adapter: &dyn ForgeAdapter,
    repo: &Repo,
    refs: &BTreeSet<(String, u64)>,
) -> Result<bool, ForgeError> {
    Ok(open_refs(adapter, repo, refs).await?.is_empty())
}

/// `owner/repo#n, ...` for log lines and the app.
#[must_use]
fn list(refs: &BTreeSet<Key>) -> String {
    refs.iter()
        .map(|(r, n)| format!("{r}#{n}"))
        .collect::<Vec<_>>()
        .join(", ")
}

/// Logs that the dispatcher passed over a ready issue (`dispatch.skip`), once per issue and
/// verdict for the lifetime of the process: a new line only when the reason or the blocking
/// references change, so `gitoodo trace` explains the wait without a line per tick. Returns
/// whether it logged.
pub fn note_skip(issue: &str, reason: &str, refs: &BTreeSet<Key>) -> bool {
    static SEEN: std::sync::Mutex<BTreeMap<String, String>> =
        std::sync::Mutex::new(BTreeMap::new());
    let refs = list(refs);
    let verdict = format!("{reason} {refs}");
    let fresh = {
        let mut seen = SEEN
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        seen.insert(issue.to_owned(), verdict.clone()).as_ref() != Some(&verdict)
    };
    if fresh {
        tracing::info!(
            event = "dispatch.skip",
            issue = %issue,
            reason = %reason,
            refs = %refs,
            "ready issue passed over"
        );
    }
    fresh
}

/// `(full repo name, issue number)`.
pub type Key = (String, u64);

/// How the dependencies of an issue resolve, without a cycle's edges
/// ([`super::dep_graph::resolve`] names them).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Resolution {
    /// No open dependency.
    Clear,
    /// An open, unknown or inaccessible dependency (fails closed).
    Blocked,
    /// The issue depends on itself, directly or through open issues (spec 5.5).
    Cycle,
}

/// The longest reason [`reason_for`] gives.
pub const MAX_REASON_CHARS: usize = 300;

/// The references a dependency line names and the text after them (its reason, `(Basis)` in
/// `Wartet auf: #12 (Basis)`); `None` for a line that is no dependency line.
fn line_with_reason(line: &str, repo: &Repo) -> Option<(BTreeSet<Key>, String)> {
    let mut rest = after_keyword(line)?;
    let mut refs = BTreeSet::new();
    loop {
        rest = rest.trim_start_matches(|c: char| c == ',' || c.is_whitespace());
        let end = rest
            .find(|c: char| c == ',' || c.is_whitespace())
            .unwrap_or(rest.len());
        let raw = &rest[..end];
        let token = raw
            .trim_start_matches(['(', '`', '*'])
            .trim_end_matches(['.', ';', ':', '!', ')', '`', '*']);
        if raw.is_empty() {
            break;
        }
        if token.is_empty() || JOINERS.iter().any(|j| token.eq_ignore_ascii_case(j)) {
            rest = &rest[end..];
            continue;
        }
        let Some(found) = reference(token, repo) else {
            break;
        };
        refs.insert(found);
        rest = &rest[end..];
    }
    let reason = rest
        .trim()
        .trim_start_matches(['(', '-', '–', '—', ':'])
        .trim_end_matches([')', '.'])
        .trim();
    // `(reason: …)` as Gitoodo writes it, and the German form.
    let reason = ["reason:", "grund:"]
        .iter()
        .find_map(|p| {
            reason
                .get(..p.len())
                .filter(|head| head.eq_ignore_ascii_case(p))
                .map(|_| reason[p.len()..].trim())
        })
        .unwrap_or(reason);
    (!refs.is_empty()).then(|| (refs, reason.to_owned()))
}

/// `text` as one line of at most [`MAX_REASON_CHARS`] characters, no Gitoodo marker.
fn one_line(text: &str) -> String {
    let one = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut out: String = one.chars().take(MAX_REASON_CHARS).collect();
    if one.chars().count() > MAX_REASON_CHARS {
        out.push('…');
    }
    out.replace("<!--", "&lt;!--")
}

/// Whether `text` mentions `dep` (`#12` for `repo`, else `owner/name#12`) as a whole reference.
fn mentions(text: &str, dep: &Key, repo: &Repo) -> bool {
    let needle = if dep.0 == repo.full_name {
        format!("#{}", dep.1)
    } else {
        format!("{}#{}", dep.0, dep.1)
    };
    text.match_indices(&needle).any(|(at, _)| {
        let after = text[at + needle.len()..].chars().next();
        let before = text[..at].chars().next_back();
        !after.is_some_and(|c| c.is_ascii_digit())
            && (dep.0 != repo.full_name || !before.is_some_and(|c| c.is_alphanumeric() || c == '/'))
    })
}

/// Why issue `body` (with its `comments`, oldest first) waits for `dep` (#1605), so a worker or
/// a person never has to ask: the text after the reference on its dependency line (`Wartet auf:
/// #205 (Leit-Issue, Entscheid 5a)`), else the reason Gitoodo's note quoted when it recorded the
/// dependency, else the paragraph of the newest comment of a person that names it. `None` when
/// nothing on the issue says why (a dependency set on the forge without a word).
#[must_use]
pub fn reason_for(body: &str, comments: &[Comment], repo: &Repo, dep: &Key) -> Option<String> {
    let people: Vec<&Comment> = comments
        .iter()
        .filter(|c| !crate::authorship::is_automated(&c.body))
        .collect();
    let texts = std::iter::once(body).chain(people.iter().rev().map(|c| c.body.as_str()));
    for text in texts {
        for line in text.lines() {
            if let Some((refs, reason)) = line_with_reason(line, repo)
                && refs.contains(dep)
                && !reason.is_empty()
            {
                return Some(one_line(&reason));
            }
        }
    }
    let note = comments.iter().rev().find_map(|c| {
        let head = c.body.lines().next().unwrap_or_default();
        (c.body.contains("<!-- gitoodo:blocked") && mentions(head, dep, repo)).then(|| {
            c.body
                .lines()
                .filter_map(|l| l.strip_prefix("> "))
                .collect::<Vec<_>>()
                .join(" ")
        })
    });
    if let Some(reason) = note.filter(|r| !r.trim().is_empty()) {
        return Some(one_line(&reason));
    }
    people.iter().rev().find_map(|c| {
        c.body
            .split("\n\n")
            .find(|paragraph| {
                // A bare `Depends on #12` says nothing about why.
                mentions(paragraph, dep, repo)
                    && !paragraph.lines().all(|l| {
                        l.trim().is_empty()
                            || line_with_reason(l, repo).is_some_and(|(_, why)| why.is_empty())
                    })
            })
            .map(one_line)
    })
}

/// A dependency as a worker and the app show it: the issue, whether it still blocks and why.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct Explained {
    /// `#12` in the same repository, else `owner/name#12`.
    pub issue: String,
    /// `Some(false)`: closed, it no longer holds the issue back; `None`: unknown (counts as
    /// open).
    pub open: Option<bool>,
    pub reason: String,
}

/// What a dependency without any reason on the issue is shown with.
pub const NO_REASON: &str = "set on the forge without a reason on the issue; Gitoodo only follows \
     it: the issue waits while it is open and not once it is closed";

/// [`Explained`] for `dep` of the issue (`body`, `comments`) in `repo`, with its state `open`.
#[must_use]
pub fn explain(
    body: &str,
    comments: &[Comment],
    repo: &Repo,
    dep: &Key,
    open: Option<bool>,
) -> Explained {
    let issue = if dep.0 == repo.full_name {
        format!("#{}", dep.1)
    } else {
        format!("{}#{}", dep.0, dep.1)
    };
    Explained {
        issue,
        open,
        reason: reason_for(body, comments, repo, dep).unwrap_or_else(|| NO_REASON.to_owned()),
    }
}

/// `#205 (reason: …)`: a dependency with its reason in one line, as Gitoodo writes and shows it.
#[must_use]
pub fn with_reason(issue: &str, reason: &str) -> String {
    let reason = one_line(reason.trim().trim_end_matches('.'));
    if reason.is_empty() {
        issue.to_owned()
    } else {
        format!("{issue} (reason: {reason})")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// #2109: the answer to a cycle question takes one reference out of the description's
    /// dependency lines; the other references and the reason stay, a line naming only it goes.
    #[test]
    fn without_takes_one_reference_out_of_the_lines() {
        let r = repo();
        let dep = ("o/r".to_owned(), 2);
        assert_eq!(
            without("Text\nDepends on #2 and #3 (shared index)\nMore", &r, &dep).as_deref(),
            Some("Text\nDepends on #3 (shared index)\nMore")
        );
        assert_eq!(
            without("- **Wartet auf:** #3, #2, o/x#4", &r, &dep).as_deref(),
            Some("- **Wartet auf:** #3, o/x#4")
        );
        assert_eq!(
            without("Intro\nBlocked by #2.\nOutro", &r, &dep).as_deref(),
            Some("Intro\nOutro")
        );
        assert_eq!(
            without("Depends on #2\nAbhängig von #2 – Grund: Basis", &r, &dep).as_deref(),
            Some("")
        );
        assert_eq!(without("See #2.\nDepends on #20", &r, &dep), None);
        let kept = without("Depends on #3 and #2 (x)", &r, &dep).unwrap();
        assert_eq!(references(&kept, &r), keys(&[3]));
    }

    #[test]
    fn a_skip_is_logged_once_per_verdict() {
        let refs: BTreeSet<Key> = [("o/r".to_owned(), 2)].into();
        let issue = "a/o/r#962001";
        assert!(note_skip(issue, "dependencies_open", &refs));
        assert!(!note_skip(issue, "dependencies_open", &refs));
        let more: BTreeSet<Key> = [("o/r".to_owned(), 2), ("o/r".to_owned(), 3)].into();
        assert!(note_skip(issue, "dependencies_open", &more));
        assert!(!note_skip(issue, "dependencies_open", &more));
        assert!(note_skip("a/o/r#962002", "dependencies_open", &more));
    }

    fn repo() -> Repo {
        Repo {
            full_name: "o/r".into(),
            owner: "o".into(),
            size_kb: None,
            forge_id: 1,
            html_url: String::new(),
        }
    }

    fn keys(list: &[u64]) -> BTreeSet<Key> {
        list.iter().map(|n| ("o/r".to_owned(), *n)).collect()
    }

    /// #1792: the chosen option "Zurückstellen, bis #1512 in dev ist" defers the issue; a
    /// reference without a deferral word, or in another sentence, does not.
    #[test]
    fn a_deferral_names_the_issues_it_waits_for() {
        let r = repo();
        assert_eq!(
            deferral(
                "Zurückstellen, bis #1512 in dev ist, dann hier neu starten",
                &r
            ),
            keys(&[1512])
        );
        assert_eq!(
            deferral("Defer until #12 and #13 are merged.", &r),
            keys(&[12, 13])
        );
        assert_eq!(deferral("Warten, bis o/lib#3 fertig ist", &r).len(), 1);
        assert_eq!(deferral("Erst nach #7 weitermachen", &r), keys(&[7]));
        assert_eq!(deferral("Aplazar hasta #8.", &r), keys(&[8]));
        assert_eq!(deferral("推迟到 #9 完成", &r), keys(&[9]));
        assert!(deferral("Go ahead like in #12.", &r).is_empty());
        assert!(deferral("Defer it. The fix in #12 is fine.", &r).is_empty());
        assert!(deferral("Zurückstellen", &r).is_empty());
    }

    /// whispaste #1791: "Blocked by #1789, no PR" names one blocker; a summary naming several,
    /// or only the issue itself, names none.
    #[test]
    fn named_blocker_takes_only_one_unambiguous_issue() {
        let screen = "• Implemented nothing yet.\n• Blocked by #1789, no PR.\n› ";
        assert_eq!(
            named_blocker(screen, 1791),
            Some((1789, "• Blocked by #1789, no PR.".to_owned()))
        );
        assert_eq!(
            named_blocker("Depends on #12.\nStill waits for #12 to land.", 5).map(|f| f.0),
            Some(12)
        );
        assert_eq!(
            named_blocker("Wartet auf #12 und #13", 5),
            None,
            "two issues"
        );
        assert_eq!(
            named_blocker("Blocked by #4\nwaiting on #9", 5),
            None,
            "two lines, two issues"
        );
        assert_eq!(named_blocker("Fixed #12, opened PR #14", 5), None);
        assert_eq!(named_blocker("Blocked by #5", 5), None, "itself");
        assert_eq!(
            named_blocker("if other issues must land first, run it --on #N", 5),
            None
        );
    }

    fn said(id: u64, body: &str) -> Comment {
        Comment {
            id,
            author: "p".into(),
            body: body.into(),
            created_at: time::OffsetDateTime::UNIX_EPOCH,
            html_url: String::new(),
        }
    }

    /// #1605 (whispaste #628): the reason after the reference on a dependency line, from the
    /// description first, then the newest comment of a person.
    #[test]
    fn a_dependency_line_gives_its_reason() {
        let r = repo();
        let dep = ("o/r".to_owned(), 205);
        let comments = vec![said(
            1,
            "Wartet auf: #205 (Leit-Issue, Entscheid 5a; siehe Koordinator-Kommentar oben).",
        )];
        assert_eq!(
            reason_for("Teil von #627", &comments, &r, &dep).as_deref(),
            Some("Leit-Issue, Entscheid 5a; siehe Koordinator-Kommentar oben")
        );
        assert_eq!(
            reason_for(
                "Depends on #205 and #7 (reason: the shared index)",
                &[],
                &r,
                &dep
            )
            .as_deref(),
            Some("the shared index")
        );
        assert_eq!(
            reason_for("Abhängig von #205 – Grund: Reihenfolge 5a", &[], &r, &dep).as_deref(),
            Some("Reihenfolge 5a")
        );
        // A line without a word after the reference: the paragraph of a person that names it.
        let comments = vec![
            said(
                1,
                "Decision: #205 leads; #628 waits for its overlay chain.\n\nOther text.",
            ),
            said(2, "Depends on #205"),
        ];
        assert_eq!(
            reason_for("", &comments, &r, &dep).as_deref(),
            Some("Decision: #205 leads; #628 waits for its overlay chain.")
        );
        // #2050 is no mention of #205.
        assert_eq!(
            reason_for("See #2050.", &[said(1, "#2050 too")], &r, &dep),
            None
        );
    }

    #[test]
    fn gitoodos_note_gives_the_reason_it_recorded() {
        let r = repo();
        let dep = ("o/r".to_owned(), 361);
        let refs: BTreeSet<Key> = [dep.clone()].into();
        let note = super::super::blocked::note(&refs, &r, "The API keys come with it.", "w-1");
        let comments = vec![said(1, &note)];
        assert_eq!(
            reason_for("", &comments, &r, &dep).as_deref(),
            Some("The API keys come with it.")
        );
    }

    #[test]
    fn a_dependency_without_any_word_says_so_and_shows_its_state() {
        let r = repo();
        let dep = ("o/r".to_owned(), 205);
        let shown = explain("Body.", &[], &r, &dep, Some(false));
        assert_eq!(shown.issue, "#205");
        assert_eq!(shown.open, Some(false));
        assert_eq!(shown.reason, NO_REASON);
        let other = explain("", &[], &r, &("x/y".to_owned(), 3), None);
        assert_eq!(other.issue, "x/y#3");
        assert_eq!(
            with_reason("#205", "Leit-Issue."),
            "#205 (reason: Leit-Issue)"
        );
        assert_eq!(with_reason("#205", " "), "#205");
    }
    #[test]
    fn dependency_bullets_and_mentions_have_boundaries() {
        let r = repo();
        assert!(references(". Depends on #4", &r).is_empty());
        let dep = ("o/r".to_owned(), 4);
        for wrong_repo in ["see x/y#4", "see nested/#4"] {
            assert!(!mentions(wrong_repo, &dep, &r));
        }
        let unrelated = said(
            1,
            "Blocked by #8
> Not the reason for four.
<!-- gitoodo:blocked -->",
        );
        assert_eq!(reason_for("", &[unrelated], &r, &dep), None);
    }

    #[test]
    fn only_truncated_reasons_end_in_an_ellipsis() {
        let exact = "ä".repeat(MAX_REASON_CHARS);
        assert_eq!(one_line(&exact), exact);
        assert_eq!(one_line(&format!("{exact}x")), format!("{exact}…"));
    }
    #[test]
    fn blocker_cache_expires_at_its_staggered_deadline() {
        use std::time::{Duration, Instant};
        assert_eq!(BLOCKERS_MAX_AGE, Duration::from_secs(1800));
        let ttl = crate::forge::comment_cache::staggered(BLOCKERS_MAX_AGE, "repo#1");
        assert!(blockers_fresh("repo#1", ttl - Duration::from_nanos(1)));
        assert!(!blockers_fresh("repo#1", ttl));

        let old = Instant::now();
        let now = old + 2 * BLOCKERS_MAX_AGE;
        let entry = |at| (time::OffsetDateTime::UNIX_EPOCH, at, Vec::new());
        let mut entries: BlockerEntries =
            (0..19_999).map(|i| (i.to_string(), entry(old))).collect();
        trim_blockers(&mut entries, now);
        assert_eq!(entries.len(), 19_999);
        entries.insert("fresh".into(), entry(now));
        trim_blockers(&mut entries, now);
        assert_eq!(entries.len(), 1);
        assert!(entries.contains_key("fresh"));
    }
}
