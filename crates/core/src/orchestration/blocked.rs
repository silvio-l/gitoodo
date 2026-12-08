//! A worker that finds its issue cannot go on before other issues land
//! (`gitoodo worker blocked --on #12 --reason "…"`): the dependency is recorded on the issue in the
//! one dependency syntax (`Depends on #12`, [`super::dependencies`]), a note says why, and the run
//! ends. The issue then waits like any issue with an open dependency: the dispatcher passes it
//! over and the classifier marks it `blocked` until every dependency is closed. Before this, such
//! a worker only said so in its terminal and sat idle at its prompt until the hang policy
//! restarted it, which ran the same analysis again.
//!
//! [`record_dependency`] is the one way to record such a wait, whoever finds it: the worker's
//! command, a worker that only named the dependency in its last words, a person's answer that
//! defers the issue ("zurückstellen, bis #12 in dev ist"), or the diagnosis of a stuck issue.

use super::dependencies::{self, Key};
use super::note_texts;
use crate::forge::{ForgeAdapter, ForgeError};
use crate::forge_language::Locale;
use crate::model::{IssueEdit, IssueKind, Repo};
use std::collections::BTreeSet;
use std::fmt::Write as _;

/// At most this many issues one call names.
pub const MAX_REFS: usize = 10;
/// The reason is clipped to this many characters in the note.
pub const MAX_REASON_CHARS: usize = 1000;
/// Marks the note on the issue; one per run is enough.
const NOTE_MARKER: &str = "<!-- gitoodo:blocked";

/// Why `gitoodo worker blocked` was refused; the text goes to the worker.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Refusal {
    /// No issue named, or a word that is no issue reference.
    NoReference(String),
    /// More than [`MAX_REFS`] issues.
    TooMany,
    /// The issue names itself.
    ItSelf,
    /// The reason is empty.
    NoReason,
    /// Every named issue is closed already: nothing blocks, the work goes on.
    AllClosed(String),
}

impl Refusal {
    /// Short code for the log.
    #[must_use]
    pub const fn code(&self) -> &'static str {
        match self {
            Self::NoReference(_) => "no_reference",
            Self::TooMany => "too_many",
            Self::ItSelf => "self",
            Self::NoReason => "no_reason",
            Self::AllClosed(_) => "all_closed",
        }
    }
}

impl std::fmt::Display for Refusal {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NoReference(word) if word.is_empty() => {
                f.write_str("name at least one issue with --on, for example --on #12")
            }
            Self::NoReference(word) => write!(
                f,
                "`{word}` is no issue reference; use #12, repo#12 or owner/repo#12"
            ),
            Self::TooMany => write!(f, "name at most {MAX_REFS} issues"),
            Self::ItSelf => f.write_str("an issue cannot wait for itself"),
            Self::NoReason => f.write_str("say with --reason why the issue cannot go on"),
            Self::AllClosed(list) => write!(
                f,
                "{list} is closed already, so nothing blocks this issue; go on with it"
            ),
        }
    }
}

/// The issues `on` names, checked: each word one reference (`#12`, `12`, `repo#12`,
/// `owner/repo#12`), at least one, at most [`MAX_REFS`], never the issue itself (`number` of
/// `repo`).
///
/// # Errors
/// The first [`Refusal`] that applies.
pub fn parse(on: &[String], repo: &Repo, number: u64) -> Result<BTreeSet<Key>, Refusal> {
    let mut refs = BTreeSet::new();
    for word in on
        .iter()
        .flat_map(|w| w.split([',', ' ']))
        .map(str::trim)
        .filter(|w| !w.is_empty())
    {
        let token = if word.chars().all(|c| c.is_ascii_digit()) {
            format!("#{word}")
        } else {
            word.to_owned()
        };
        let found = dependencies::references(&format!("Depends on {token}"), repo);
        let mut found = found.into_iter();
        let (Some(one), None) = (found.next(), found.next()) else {
            return Err(Refusal::NoReference(word.to_owned()));
        };
        refs.insert(one);
    }
    if refs.is_empty() {
        return Err(Refusal::NoReference(String::new()));
    }
    if refs.len() > MAX_REFS {
        return Err(Refusal::TooMany);
    }
    if refs.contains(&(repo.full_name.clone(), number)) {
        return Err(Refusal::ItSelf);
    }
    Ok(refs)
}

/// `#12 and owner/other#3`: references of `repo` short, others in full.
#[must_use]
pub fn list(refs: &BTreeSet<Key>, repo: &Repo) -> String {
    refs.iter()
        .map(|(name, n)| {
            if name == &repo.full_name {
                format!("#{n}")
            } else {
                format!("{name}#{n}")
            }
        })
        .collect::<Vec<_>>()
        .join(" and ")
}

/// [`list`] for a note in `locale`: `#12 und owner/other#3` (#1890).
#[must_use]
pub fn list_in(locale: Locale, refs: &BTreeSet<Key>, repo: &Repo) -> String {
    let items: Vec<String> = refs
        .iter()
        .map(|(name, n)| {
            if name == &repo.full_name {
                format!("#{n}")
            } else {
                format!("{name}#{n}")
            }
        })
        .collect();
    note_texts::list(locale, &items)
}

/// `body` with a `Depends on` line for the references of `refs` it does not declare yet, with
/// `reason` after them (`Depends on #12 (reason: …)`, #1605): whoever reads the description
/// later, a worker or a person, sees why without asking. `None` when it declares them all.
#[must_use]
pub fn body_with(body: &str, refs: &BTreeSet<Key>, repo: &Repo, reason: &str) -> Option<String> {
    let known = dependencies::references(body, repo);
    let missing: BTreeSet<Key> = refs.difference(&known).cloned().collect();
    if missing.is_empty() {
        return None;
    }
    let line = format!(
        "Depends on {}",
        dependencies::with_reason(&list(&missing, repo), reason)
    );
    let body = body.trim_end();
    Some(if body.is_empty() {
        line
    } else {
        format!("{body}\n\n{line}")
    })
}

/// Who found that the issue waits; decides the wording of the note ([`note_for`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Source<'a> {
    /// The worker said so with `gitoodo worker blocked` (its name).
    Worker(&'a str),
    /// The worker named the dependency in its last words but did not record it; the dispatcher
    /// read it from the terminal (its name).
    WorkerText(&'a str),
    /// A person's answer to a question deferred the issue until then (their login).
    Answer(&'a str),
    /// Gitoodo's diagnosis of a stuck issue found the dependency.
    Diagnosis,
    /// Triage of a new or changed issue found it (`crate::triage`).
    Triage,
}

impl Source<'_> {
    /// Short code for the log.
    #[must_use]
    pub const fn code(&self) -> &'static str {
        match self {
            Self::Worker(_) => "worker",
            Self::WorkerText(_) => "worker_text",
            Self::Answer(_) => "answer",
            Self::Diagnosis => "diagnosis",
            Self::Triage => "triage",
        }
    }
}

/// The note on the issue: what it waits for and the worker's reason, in English.
#[must_use]
pub fn note(open: &BTreeSet<Key>, repo: &Repo, reason: &str, worker: &str) -> String {
    note_for(Locale::En, open, repo, reason, Source::Worker(worker))
}

/// The note on the issue: what it waits for, who found it and why (`reason`, quoted as it is),
/// in `locale`, the language on the forge (#1890).
#[must_use]
pub fn note_for(
    locale: Locale,
    open: &BTreeSet<Key>,
    repo: &Repo,
    reason: &str,
    source: Source<'_>,
) -> String {
    let t = note_texts::texts(locale);
    // Foreign text cannot forge a marker of Gitoodo's in a comment Gitoodo signs.
    let reason: String = reason
        .trim()
        .chars()
        .take(MAX_REASON_CHARS)
        .collect::<String>()
        .replace("<!--", "&lt;!--");
    let why = match source {
        Source::Worker(worker) => note_texts::fill(t.why_worker, &[("worker", worker)]),
        Source::WorkerText(worker) => note_texts::fill(t.why_worker_text, &[("worker", worker)]),
        Source::Answer(login) => note_texts::fill(t.why_answer, &[("login", login)]),
        Source::Diagnosis => t.why_diagnosis.to_owned(),
        Source::Triage => t.why_triage.to_owned(),
    };
    let mut text = note_texts::fill(
        t.waits,
        &[("list", &list_in(locale, open, repo)), ("why", &why)],
    );
    if reason.is_empty() {
        text.push_str(t.period);
        text.push('\n');
    } else {
        text.push_str(t.colon);
        text.push_str("\n\n");
        for line in reason.lines() {
            writeln!(text, "> {line}").ok();
        }
    }
    write!(text, "\n{}\n{NOTE_MARKER} -->", t.recorded).ok();
    crate::authorship::mark(&text)
}

/// What [`record`] did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Recorded {
    /// The named issues that are still open (or cannot be read: they count as open).
    pub open: BTreeSet<Key>,
    /// Whether the description got a new `Depends on` line (`false`: it had them all).
    pub written: bool,
    /// Whether the note was posted.
    pub noted: bool,
}

/// [`record_dependency`] for a worker's `gitoodo worker blocked`, the note in English.
///
/// # Errors
/// As [`record_dependency`].
pub async fn record(
    adapter: &dyn ForgeAdapter,
    repo: &Repo,
    number: u64,
    refs: &BTreeSet<Key>,
    reason: &str,
    worker: &str,
) -> Result<Result<Recorded, Refusal>, ForgeError> {
    record_dependency(
        adapter,
        repo,
        number,
        refs,
        reason,
        Source::Worker(worker),
        &|_: &str| Locale::En,
    )
    .await
}

/// The one way to record that issue `number` of `repo` waits for `refs`, whoever found it
/// (`source`: a worker, its last words, a person's answer, the diagnosis of a stuck issue).
/// Refuses when all of them are closed (nothing blocks); else adds the missing ones to the
/// description as a `Depends on` line ([`super::dependencies`]) and posts a note with `reason`,
/// in the language on the forge for the issue (#1890): `locale` maps its title and body to it.
/// The issue then waits like any issue with an open dependency: the dispatcher passes it over and
/// the classifier marks it `blocked` until every dependency is closed, then `ready`. Labels are
/// not touched here; the caller ends its run or sets `blocked` itself.
///
/// # Errors
/// `Ok(Err(refusal))` for [`Refusal::AllClosed`] and [`Refusal::ItSelf`]; a [`ForgeError`] of
/// reading the dependencies, the issue or writing its description. A failed note is no error
/// (`noted` says so).
pub async fn record_dependency(
    adapter: &dyn ForgeAdapter,
    repo: &Repo,
    number: u64,
    refs: &BTreeSet<Key>,
    reason: &str,
    source: Source<'_>,
    locale: &(dyn Fn(&str) -> Locale + Sync),
) -> Result<Result<Recorded, Refusal>, ForgeError> {
    if refs.contains(&(repo.full_name.clone(), number)) {
        return Ok(Err(Refusal::ItSelf));
    }
    if refs.is_empty() {
        return Ok(Err(Refusal::NoReference(String::new())));
    }
    let open = dependencies::open_refs(adapter, repo, refs).await?;
    if open.is_empty() {
        return Ok(Err(Refusal::AllClosed(list(refs, repo))));
    }
    let issue = adapter.get_issue(repo, number, IssueKind::Issue).await?;
    let language = locale(&format!("{}\n\n{}", issue.title, issue.body));
    let written = match body_with(&issue.body, refs, repo, reason) {
        Some(body) => {
            let edit = IssueEdit {
                title: None,
                body: Some(body),
            };
            adapter
                .update_issue(repo, number, IssueKind::Issue, &edit)
                .await?;
            true
        }
        None => false,
    };
    let noted = adapter
        .post_comment(
            repo,
            number,
            IssueKind::Issue,
            &note_for(language, &open, repo, reason, source),
        )
        .await
        .is_ok();
    Ok(Ok(Recorded {
        open,
        written,
        noted,
    }))
}

/// The run result of a merge the forge took while refusing to close the issue for its open
/// dependencies: the issue moves to `blocked` instead of review, and the classifier closes it
/// once they are closed ([`merged_waiting`]).
pub const MERGED_WAITING: &str = "merged-waiting";

/// Whether the run that speaks for the issue ended merged while the forge kept the issue open
/// ([`MERGED_WAITING`]): the newest lease comment by Gitoodo (`actor` or one of `writers`) is
/// that completion. A later lease (a person reopened and readied the issue) ends it.
#[must_use]
pub fn merged_waiting(
    comments: &[crate::model::Comment],
    actor: &str,
    writers: &[String],
    repo: &Repo,
    number: u64,
) -> bool {
    let leases = super::trusted_leases(
        comments,
        actor,
        writers,
        &repo.full_name,
        crate::work_key::WorkItem::Issue(number),
    );
    leases.last().is_some_and(|(comment, lease)| {
        lease.completed
            && comment
                .body
                .trim_end()
                .ends_with(&format!("\n\n{MERGED_WAITING}"))
    })
}

/// The note after a merge the forge took while refusing to close the issue: the work is in, the
/// issue closes once `open` are closed. In `locale`, the language on the forge (#1890).
#[must_use]
pub fn merged_note(locale: Locale, open: &BTreeSet<Key>, repo: &Repo, pull: u64) -> String {
    let t = note_texts::texts(locale);
    let waits = if open.is_empty() {
        t.waits_on_forge.to_owned()
    } else {
        list_in(locale, open, repo)
    };
    crate::authorship::mark(&note_texts::fill(
        t.merged_waiting,
        &[("waits", &waits), ("pull", &pull.to_string())],
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Comment;

    fn repo() -> Repo {
        Repo {
            full_name: "owner/repo".into(),
            owner: "owner".into(),
            size_kb: None,
            forge_id: 1,
            html_url: String::new(),
        }
    }

    fn words(list: &[&str]) -> Vec<String> {
        list.iter().map(|w| (*w).to_owned()).collect()
    }

    #[test]
    fn parse_takes_short_and_long_references_and_refuses_the_rest() {
        let r = repo();
        let refs = parse(&words(&["#361", "12", "other/x#3"]), &r, 366).unwrap();
        assert_eq!(
            refs.into_iter().collect::<Vec<_>>(),
            vec![
                ("other/x".to_owned(), 3),
                ("owner/repo".to_owned(), 12),
                ("owner/repo".to_owned(), 361)
            ]
        );
        assert_eq!(
            parse(&words(&["#361, #362"]), &r, 366).unwrap().len(),
            2,
            "a list in one argument"
        );
        assert_eq!(
            parse(&words(&["soon"]), &r, 366),
            Err(Refusal::NoReference("soon".into()))
        );
        assert_eq!(
            parse(&[], &r, 366),
            Err(Refusal::NoReference(String::new()))
        );
        assert_eq!(parse(&words(&["#366"]), &r, 366), Err(Refusal::ItSelf));
        let many: Vec<String> = (1..=11).map(|n| format!("#{n}")).collect();
        assert_eq!(parse(&many, &r, 366), Err(Refusal::TooMany));
    }

    #[test]
    fn the_description_gets_only_the_missing_dependencies() {
        let r = repo();
        let refs = parse(&words(&["#361", "#362"]), &r, 366).unwrap();
        assert_eq!(
            body_with("Set up the services.", &refs, &r, "").as_deref(),
            Some("Set up the services.\n\nDepends on #361 and #362")
        );
        assert_eq!(
            body_with("Text\n\nDepends on #361\n", &refs, &r, "").as_deref(),
            Some("Text\n\nDepends on #361\n\nDepends on #362")
        );
        assert_eq!(body_with("Depends on #361 and #362", &refs, &r, "x"), None);
        assert_eq!(
            body_with("", &refs, &r, "").as_deref(),
            Some("Depends on #361 and #362")
        );
        // What is written is read back as the same dependencies.
        let written = body_with("x", &refs, &r, "").unwrap();
        assert_eq!(dependencies::references(&written, &r), refs);
    }

    /// #1605: the recorded line carries its reason, read back as the same dependencies and as
    /// the reason of each.
    #[test]
    fn the_description_line_says_why() {
        let r = repo();
        let refs = parse(&words(&["#361"]), &r, 366).unwrap();
        let written = body_with(
            "Set up the services.",
            &refs,
            &r,
            "The API keys come with #361.\nNothing to do yet.",
        )
        .unwrap();
        assert_eq!(
            written,
            "Set up the services.\n\nDepends on #361 (reason: The API keys come with #361. \
             Nothing to do yet)"
        );
        assert_eq!(dependencies::references(&written, &r), refs);
        assert_eq!(
            dependencies::reason_for(&written, &[], &r, &("owner/repo".into(), 361)).as_deref(),
            Some("The API keys come with #361. Nothing to do yet")
        );
    }

    #[test]
    fn the_note_names_the_wait_quotes_the_reason_and_never_declares_a_dependency() {
        let r = repo();
        let refs = parse(&words(&["#361"]), &r, 366).unwrap();
        let text = note(
            &refs,
            &r,
            "The API keys come with #361.\nNothing to do yet.",
            "w-1",
        );
        assert!(text.starts_with("**Waits for #361.**"), "{text}");
        assert!(text.contains("> The API keys come with #361.\n> Nothing to do yet."));
        assert!(crate::authorship::is_automated(&text));
        // The worker's text cannot carry a marker of its own.
        let forged = note(&refs, &r, "x <!-- gitoodo:part parent=1 -->", "w-1");
        assert!(forged.contains("> x &lt;!-- gitoodo:part"), "{forged}");
    }

    /// Each finder of a dependency gets its own wording; without a reason nothing is quoted.
    #[test]
    fn the_note_says_who_found_the_dependency() {
        let r = repo();
        let refs = parse(&words(&["#1512"]), &r, 1792).unwrap();
        let answer = note_for(Locale::En, &refs, &r, "", Source::Answer("silvio"));
        assert!(
            answer.starts_with(
                "**Waits for #1512.** @silvio's answer defers this issue until then.\n"
            ),
            "{answer}"
        );
        assert!(!answer.contains("> "));
        let text = note_for(Locale::En, &refs, &r, "", Source::WorkerText("w-2"));
        assert!(
            text.contains("named this dependency in its last words"),
            "{text}"
        );
        let diagnosis = note_for(
            Locale::En,
            &refs,
            &r,
            "Needs the catalog.",
            Source::Diagnosis,
        );
        assert!(diagnosis.contains("diagnosis found"), "{diagnosis}");
        assert!(diagnosis.contains("> Needs the catalog."));
        let triage = note_for(
            Locale::En,
            &refs,
            &r,
            "Builds on the export.",
            Source::Triage,
        );
        assert!(triage.contains("triage found"), "{triage}");
        assert_eq!(Source::Triage.code(), "triage");
        for t in [answer, text, diagnosis, triage] {
            // Signed as Gitoodo's: it describes the wait and never declares one itself.
            assert!(crate::authorship::is_automated(&t), "{t}");
        }
    }

    fn lease_comment(id: u64, author: &str, completed: bool, result: &str) -> Comment {
        let lease = crate::orchestration::Lease {
            id: format!("366-{id}"),
            worker: "w-1".into(),
            host: "local".into(),
            work: crate::work_key::WorkKey::issue("acc", "owner/repo", 366),
            expires_at: time::OffsetDateTime::UNIX_EPOCH,
            completed,
            withdrawn: false,
            origin: None,
        };
        let json = serde_json::to_string(&lease).unwrap();
        Comment {
            id,
            author: author.into(),
            body: format!(
                "<!-- gitoodo:lease v1\n{json}\n-->\nWorker: w-1\nLease: 366-{id}\nCompleted: \
                 {completed}\n\n{result}"
            ),
            created_at: time::OffsetDateTime::UNIX_EPOCH,
            html_url: String::new(),
        }
    }

    /// whispaste #664: the completion "merged-waiting" by Gitoodo itself marks the issue as
    /// merged; a later lease, another result or a stranger's comment does not.
    #[test]
    fn merged_waiting_is_read_from_the_newest_own_lease() {
        let r = repo();
        let waits = |comments: &[Comment]| merged_waiting(comments, "bot", &[], &r, 366);
        let claim = lease_comment(1, "bot", false, "");
        let merged = lease_comment(2, "bot", true, MERGED_WAITING);
        assert!(waits(&[claim.clone(), merged.clone()]));
        assert!(!waits(&[
            claim.clone(),
            lease_comment(2, "bot", true, "merged")
        ]));
        assert!(!waits(&[
            claim.clone(),
            lease_comment(2, "eve", true, MERGED_WAITING)
        ]));
        assert!(!waits(&[merged, lease_comment(3, "bot", false, "")]));
    }
}
