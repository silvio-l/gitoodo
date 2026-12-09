//! Umbrella issues (#1816): an issue that collects child issues instead of being implemented
//! itself. It waits for its children through the one dependency mechanism (`Depends on #N` lines
//! or the forge's own dependencies, [`super::dependencies`]; for a split issue its open parts,
//! [`super::split::open_parts`]), so while a child is open it is `blocked` ("braucht #…") like
//! any issue. Once every child is closed it becomes ready, and its worker checks the issue's goals
//! against what the children delivered instead of implementing it again: it closes the issue with
//! a short summary (`gitoodo worker close`, [`close`]), does a small remainder with a pull request,
//! or opens follow-ups and waits for them.
//!
//! `gitoodo worker close` also closes an issue that is no umbrella (#1880): a worker that finds
//! nothing to change (the issue was delivered already, or is obsolete) closes it with its summary
//! instead of opening a pull request without a change. That close is refused while the worker's
//! branch or worktree changes a file against the base ([`RunChanges`]): changes go through a pull
//! request.
//!
//! An issue is an umbrella when
//! - it was split into parts (`gitoodo worker split`, parts written by Gitoodo's account), or
//! - it says so, with the [`MARKER`] in its body or the legacy [`LEGACY_LABEL`] `prd`, and it has
//!   at least one dependency: those are its children.
//!
//! `prd` is no hold any more: a `prd` issue without dependencies is a normal issue and goes
//! through the intake and triage like any other. Gitoodo no longer creates the label.

use super::close_texts;
use super::config::Profile;
use super::dependencies::{self, Key};
use super::follow_up;
use super::split::{self, PartState};
use crate::forge::{ForgeAdapter, ForgeError};
use crate::forge_language::Locale;
use crate::model::{Issue, IssueKind, Repo};
use std::collections::BTreeSet;
use std::fmt::Write as _;

/// The label planning sessions put on umbrella issues before #1816 (then a hold, "Epic: index
/// over child issues"). Read as the umbrella mark, never created, never a hold.
pub const LEGACY_LABEL: &str = "prd";

/// The body marker that makes an issue with dependencies an umbrella, for whoever plans one
/// outside `gitoodo worker split` (a planning session, a person).
pub const MARKER: &str = "<!-- gitoodo:umbrella -->";

/// Longest summary of `gitoodo worker close`, in characters.
pub const MAX_SUMMARY_CHARS: usize = 2000;

/// Longest result report of `gitoodo worker close` on result work
/// ([`super::brief::is_result_work`]), in characters: a measurement or an audit reports more than
/// a summary says.
pub const MAX_REPORT_CHARS: usize = 8000;

/// Whether an issue with `canonical` labels and `body` says it collects child issues: the
/// [`MARKER`] or the legacy label. Its dependencies are then its children.
#[must_use]
pub fn marked(canonical: &BTreeSet<String>, body: &str) -> bool {
    canonical.contains(LEGACY_LABEL) || body.contains(MARKER)
}

/// One child of an umbrella as the brief and the closing note name it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Child {
    /// `#12`, or `owner/repo#12` in another repository.
    pub reference: String,
    /// Empty when it could not be read (another repository).
    pub title: String,
    pub open: bool,
}

impl From<&PartState> for Child {
    fn from(part: &PartState) -> Self {
        Self {
            reference: format!("#{}", part.number),
            title: part.title.clone(),
            open: part.open,
        }
    }
}

/// `#12 \`Title\`, owner/repo#3` for texts; an open child is marked as such in `locale` (the
/// language on the forge for a note, English for the brief; #1890).
#[must_use]
pub fn child_list(locale: Locale, children: &[Child]) -> String {
    children
        .iter()
        .map(|c| {
            let mut text = c.reference.clone();
            if !c.title.is_empty() {
                write!(text, " `{}`", c.title.replace('`', "'")).ok();
            }
            if c.open {
                text.push_str(super::note_texts::texts(locale).open);
            }
            text
        })
        .collect::<Vec<_>>()
        .join(", ")
}

/// The children named by `refs` (an issue's dependencies), with title and state: issues of `repo`
/// are read one by one; another repository's are named by reference and count as open unless
/// [`dependencies::open_refs`] finds them closed (fail closed).
///
/// # Errors
/// A [`ForgeError`] other than not found / forbidden.
pub async fn children_of(
    adapter: &dyn ForgeAdapter,
    repo: &Repo,
    refs: &BTreeSet<Key>,
) -> Result<Vec<Child>, ForgeError> {
    let open = dependencies::open_refs(adapter, repo, refs).await?;
    let mut out = Vec::with_capacity(refs.len());
    for key in refs {
        let (name, number) = key;
        let title = if name == &repo.full_name {
            match adapter.get_issue(repo, *number, IssueKind::Issue).await {
                Ok(issue) => issue.title,
                Err(ForgeError::NotFound | ForgeError::Forbidden { .. }) => String::new(),
                Err(err) => return Err(err),
            }
        } else {
            String::new()
        };
        out.push(Child {
            reference: super::blocked::list(&BTreeSet::from([key.clone()]), repo),
            title,
            open: open.contains(key),
        });
    }
    Ok(out)
}

/// The children of `issue` beyond its split parts: its dependencies when it is [`marked`], else
/// none (an issue that merely depends on another is no umbrella).
///
/// # Errors
/// A [`ForgeError`] of reading the dependencies or their states.
pub async fn marked_children(
    adapter: &dyn ForgeAdapter,
    repo: &Repo,
    profile: &Profile,
    issue: &Issue,
    comments: &[crate::model::Comment],
) -> Result<Vec<Child>, ForgeError> {
    if !marked(&profile.labels(&issue.labels), &issue.body) {
        return Ok(Vec::new());
    }
    let refs = dependencies::all(adapter, issue, comments, repo).await?;
    children_of(adapter, repo, &refs).await
}

/// The brief's section for an umbrella whose children are all closed: check, then close, finish
/// or wait for follow-ups. `follow_ups`: the worker may propose follow-up issues here.
#[must_use]
pub fn brief_section(children: &[Child], follow_ups: bool) -> String {
    let larger = if follow_ups {
        "- If larger work is missing, do not start it here: propose each missing piece with \
         `gitoodo worker follow-up`, then record that this issue waits for them with `gitoodo \
         worker blocked --on <#n,#m> --reason <text>`. It comes back to a worker once they are \
         closed."
    } else {
        "- If larger work is missing, ask with `gitoodo ask` instead of starting it here."
    };
    format!(
        "## Umbrella issue: check the children, then close\nThis issue collects child issues, and \
         all of them are closed: {}. Do not implement this issue again. Check its goals and \
         acceptance criteria against what the children delivered: their merged pull requests and \
         the code on the base branch (a child closed without a merged change delivered \
         nothing).\n- If everything is met, close it with `gitoodo worker close --summary \
         <text>`: a few sentences on what the children delivered, naming them. Open no pull \
         request.\n- If only a small remainder is missing, do it in this run and deliver it as \
         usual with a pull request that closes this issue.\n{larger}",
        child_list(Locale::En, children)
    )
}

/// Why `gitoodo worker close` was refused; the text goes to the worker.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum Refusal {
    #[error(
        "write a summary with --summary or --summary-file (at most {0} characters for this issue)"
    )]
    Summary(usize),
    #[error("the issue is closed already")]
    Closed,
    #[error(
        "your local worktree changes files against the base branch; deliver them with \
         `gitoodo worker pr`, or undo them if they are not needed and close again"
    )]
    LocalChanges,
    #[error(
        "your branch on the forge changes files against the base branch; if the work already \
         landed elsewhere, verify it on the base branch and retry with `gitoodo worker close \
         --already-delivered --summary <text>`"
    )]
    ForgeChanges,
    #[error(
        "your branch on the forge has open pull requests: {0}. If the work already landed \
         elsewhere, verify it on the base branch and retry with `gitoodo worker close \
         --already-delivered --summary <text>` after they are closed"
    )]
    OpenPulls(String),
    #[error("Gitoodo could not verify your local worktree has no changes against the base branch")]
    WorktreeUnverified,
    #[error("Gitoodo could not check that your branch changes no file; try again in a few minutes")]
    Unverified,
    #[error(
        "{0} still open; the issue waits for them. Stop now: open no pull request for this issue"
    )]
    OpenChildren(String),
    #[error("the forge is rate limiting requests; try again in a few minutes")]
    RateLimited,
    #[error("the forge refused or could not be reached; the issue is still open")]
    Forge,
}

impl Refusal {
    /// Stable snake_case name for logs.
    #[must_use]
    pub const fn code(&self) -> &'static str {
        match self {
            Self::Summary(_) => "summary",
            Self::Closed => "closed",
            Self::LocalChanges => "local_changes",
            Self::ForgeChanges => "forge_changes",
            Self::OpenPulls(_) => "open_pulls",
            Self::WorktreeUnverified => "worktree_unverified",
            Self::Unverified => "unverified",
            Self::OpenChildren(_) => "open_children",
            Self::RateLimited => "rate_limited",
            Self::Forge => "forge",
        }
    }

    fn from_forge(err: &ForgeError) -> Self {
        if matches!(err, ForgeError::RateLimited { .. }) {
            Self::RateLimited
        } else {
            Self::Forge
        }
    }
}

/// The summary as it goes into the note: whitespace kept per line, Gitoodo markers defused.
///
/// # Errors
/// [`Refusal::Summary`] when it is empty or longer than `max` characters.
pub fn clean_summary(summary: &str, max: usize) -> Result<String, Refusal> {
    let text = summary.trim();
    if text.is_empty() || text.chars().count() > max {
        return Err(Refusal::Summary(max));
    }
    Ok(text.replace("<!--", "&lt;!--"))
}

/// The note that closes an umbrella: who checked it, its children and the worker's summary as
/// it is, in `locale`, the language on the forge (#1889).
#[must_use]
pub fn close_note(locale: Locale, children: &[Child], summary: &str, worker: &str) -> String {
    let head = close_texts::fill(
        close_texts::texts(locale).umbrella_closed,
        &[
            ("worker", &follow_up::safe_worker(worker)),
            ("children", &child_list(locale, children)),
        ],
    );
    crate::authorship::mark(&format!("{head}\n\n{summary}"))
}

/// The note that closes an issue a worker found nothing to change for (#1880), in `locale`
/// (#1889), the worker's summary as it is.
#[must_use]
pub fn done_note(locale: Locale, summary: &str, worker: &str) -> String {
    let head = close_texts::fill(
        close_texts::texts(locale).nothing_to_change,
        &[("worker", &follow_up::safe_worker(worker))],
    );
    crate::authorship::mark(&format!("{head}\n\n{summary}"))
}

/// The note that closes result work ([`super::brief::is_result_work`]) a worker reported on
/// without a code change, in `locale`: a result report, the worker's report as it is.
#[must_use]
pub fn report_note(locale: Locale, report: &str, worker: &str) -> String {
    let head = close_texts::fill(
        close_texts::texts(locale).result_report,
        &[("worker", &follow_up::safe_worker(worker))],
    );
    crate::authorship::mark(&format!("{head}\n\n{report}"))
}

/// What the closing worker's run changed (#1880), for an issue that is no umbrella.
#[derive(Debug, Clone, Copy)]
pub struct RunChanges<'a> {
    /// Whether the branch on the forge changes a file against its merge base with the base,
    /// read with git (#3001); `None` when git could not tell, then the forge's comparison says.
    pub net: Option<bool>,
    /// The run's branch on the forge.
    pub branch: &'a str,
    /// The base branch it was cut from.
    pub base: &'a str,
    /// What the worktree check found. `Ok(None)` preserves a forge-only check.
    pub local: Result<Option<bool>, LocalCheckFailed>,
    /// The worker verified that the work already landed on the base branch.
    pub already_delivered: bool,
}

/// The worktree was available for checking, but could not be verified against a fresh base.
#[derive(Debug, Clone, Copy)]
pub struct LocalCheckFailed;

/// What [`close`] closed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Closed {
    /// An umbrella, after its children.
    Umbrella(Vec<Child>),
    /// An issue the worker found nothing to change for (#1880).
    NothingToChange,
    /// Result work the worker reported on without a code change, with [`report_note`].
    Report,
}

/// Whether the branch on the forge changes a file against the base. If the forge cannot compare,
/// a verified clean worktree is enough for a regular close.
async fn forge_changes(
    adapter: &dyn ForgeAdapter,
    repo: &Repo,
    (branch, base): (&str, &str),
    (local, net): (Option<bool>, Option<bool>),
) -> Result<bool, Refusal> {
    if let Some(net) = net {
        return Ok(net);
    }
    let on_forge = async {
        let Some(head) = adapter.branch_head(repo, branch).await? else {
            return Ok(Some(false));
        };
        let Some(base) = adapter.branch_head(repo, base).await? else {
            return Ok(None);
        };
        Ok::<_, ForgeError>(
            adapter
                .changed_files(repo, &base, &head)
                .await?
                .map(|files| !files.is_empty()),
        )
    };
    match (on_forge.await, local) {
        (Ok(Some(changed)), _) => Ok(changed),
        (_, Some(local)) => Ok(local),
        (Err(ForgeError::RateLimited { .. }), None) => Err(Refusal::RateLimited),
        (Ok(None) | Err(_), None) => Err(Refusal::Unverified),
    }
}

/// An already delivered issue can leave a diff on the forge branch once its pull requests are
/// closed. Require an affirmative worktree check before allowing that diff.
async fn check_run_changes(
    adapter: &dyn ForgeAdapter,
    repo: &Repo,
    run: RunChanges<'_>,
) -> Result<(), Refusal> {
    use crate::forge::branches::PullOpen;

    let local = run.local.map_err(|_| Refusal::WorktreeUnverified)?;
    if local == Some(true) {
        return Err(Refusal::LocalChanges);
    }
    if run.already_delivered {
        if local.is_none() {
            return Err(Refusal::WorktreeUnverified);
        }
    } else if !forge_changes(adapter, repo, (run.branch, run.base), (local, run.net)).await? {
        return Ok(());
    }

    let open: Vec<String> = adapter
        .branch_pulls(repo)
        .await
        .map_err(|e| Refusal::from_forge(&e))?
        .into_iter()
        .filter(|p| p.state == PullOpen::Open && p.branch == run.branch)
        .map(|p| format!("#{}", p.number))
        .collect();
    if !open.is_empty() {
        return Err(Refusal::OpenPulls(open.join(", ")));
    }
    if run.already_delivered {
        Ok(())
    } else {
        Err(Refusal::ForgeChanges)
    }
}

/// Closes issue `number` of `repo` for the worker's `gitoodo worker close`, after checking
/// afresh what it is.
///
/// - An umbrella closes once every child is closed: its split parts (written by Gitoodo's account
///   now or an `earlier` one, [`split::is_ours`]) and, when it is [`marked`], its dependencies,
///   with [`close_note`].
/// - Any other issue, a split part too, closes as "nothing to change" (#1880) with [`done_note`],
///   unless the run changes a file against its base ([`RunChanges`]). For work already delivered
///   elsewhere, a verified clean worktree and no open pull from that branch allow the close.
///
/// The note comes first, so the reason is there even when the close fails. It is written in the
/// language on the forge for the issue (#1889): `locale` maps its title and body to it.
///
/// # Errors
/// A [`Refusal`]; the forge's own text is never part of it.
pub async fn close(
    adapter: &dyn ForgeAdapter,
    repo: &Repo,
    profile: &Profile,
    (number, worker): (u64, &str),
    summary: &str,
    (earlier, run): (&[String], RunChanges<'_>),
    locale: &(dyn Fn(&str) -> Locale + Sync),
) -> Result<Closed, Refusal> {
    let forge = |e: ForgeError| Refusal::from_forge(&e);
    let me = adapter.current_user().await.map_err(forge)?.login;
    let ours = |login: &str| split::is_ours(login, &me, earlier);
    let issue = adapter
        .get_issue(repo, number, IssueKind::Issue)
        .await
        .map_err(forge)?;
    if !issue.open {
        return Err(Refusal::Closed);
    }
    let locale = locale(&format!("{}\n\n{}", issue.title, issue.body));
    let report =
        super::brief::is_result_work(&issue.title, issue.labels.iter().map(String::as_str));
    let summary = clean_summary(
        summary,
        if report {
            MAX_REPORT_CHARS
        } else {
            MAX_SUMMARY_CHARS
        },
    )?;
    let children = if split::part_of(&issue.body).is_some() {
        Vec::new()
    } else {
        children(adapter, repo, profile, &issue, &ours).await?
    };
    if children.is_empty() || run.already_delivered {
        check_run_changes(adapter, repo, run).await?;
    }
    if children.is_empty() {
        let note = if report {
            report_note(locale, &summary, worker)
        } else {
            done_note(locale, &summary, worker)
        };
        adapter
            .post_comment(repo, number, IssueKind::Issue, &note)
            .await
            .map_err(forge)?;
        adapter
            .close_issue(repo, number, IssueKind::Issue)
            .await
            .map_err(forge)?;
        return Ok(if report {
            Closed::Report
        } else {
            Closed::NothingToChange
        });
    }
    let open: Vec<&str> = children
        .iter()
        .filter(|c| c.open)
        .map(|c| c.reference.as_str())
        .collect();
    if !open.is_empty() {
        return Err(Refusal::OpenChildren(open.join(", ")));
    }
    adapter
        .post_comment(
            repo,
            number,
            IssueKind::Issue,
            &close_note(locale, &children, &summary, worker),
        )
        .await
        .map_err(forge)?;
    adapter
        .close_issue(repo, number, IssueKind::Issue)
        .await
        .map_err(forge)?;
    Ok(Closed::Umbrella(children))
}

/// The children of `issue`: its split parts by Gitoodo's accounts (`ours`) and, when marked, its
/// dependencies.
async fn children(
    adapter: &dyn ForgeAdapter,
    repo: &Repo,
    profile: &Profile,
    issue: &Issue,
    ours: &(dyn Fn(&str) -> bool + Sync),
) -> Result<Vec<Child>, Refusal> {
    let forge = |e: ForgeError| Refusal::from_forge(&e);
    let number = issue.number;
    let managed = adapter.managed_issues(repo).await.map_err(forge)?;
    let mut children: Vec<Child> = split::parts_of(managed.iter().map(|m| &m.issue), number, ours)
        .values()
        .map(|i| Child {
            reference: format!("#{}", i.number),
            title: i.title.clone(),
            open: i.open,
        })
        .collect();
    let comments = adapter
        .list_comments(repo, number, IssueKind::Issue)
        .await
        .map_err(forge)?;
    for child in marked_children(adapter, repo, profile, issue, &comments)
        .await
        .map_err(forge)?
    {
        if !children.iter().any(|c| c.reference == child.reference) {
            children.push(child);
        }
    }
    Ok(children)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn labels(names: &[&str]) -> BTreeSet<String> {
        names.iter().map(|n| (*n).to_owned()).collect()
    }

    #[test]
    fn marked_by_the_legacy_label_or_the_body_marker() {
        assert!(marked(&labels(&["prd"]), "Plan"));
        assert!(marked(&labels(&[]), &format!("Plan\n{MARKER}\n")));
        assert!(!marked(&labels(&["ready", "extern"]), "Depends on #3"));
    }

    #[test]
    fn the_brief_says_check_and_close_never_implement_again() {
        let children = [
            Child {
                reference: "#3".into(),
                title: "Export `csv`".into(),
                open: false,
            },
            Child {
                reference: "o/other#9".into(),
                title: String::new(),
                open: false,
            },
        ];
        let text = brief_section(&children, true);
        for part in [
            "#3 `Export 'csv'`, o/other#9",
            "Do not implement this issue again",
            "merged pull requests",
            "`gitoodo worker close --summary <text>`",
            "small remainder",
            "`gitoodo worker follow-up`",
            "`gitoodo worker blocked --on <#n,#m>",
        ] {
            assert!(text.contains(part), "missing {part}: {text}");
        }
        let without = brief_section(&children, false);
        assert!(!without.contains("worker follow-up"), "{without}");
        assert!(without.contains("`gitoodo ask`"), "{without}");
    }

    #[test]
    fn the_summary_is_bounded_and_defused() {
        assert_eq!(
            clean_summary("  ", MAX_SUMMARY_CHARS),
            Err(Refusal::Summary(MAX_SUMMARY_CHARS))
        );
        assert_eq!(
            clean_summary(&"x".repeat(MAX_SUMMARY_CHARS + 1), MAX_SUMMARY_CHARS),
            Err(Refusal::Summary(MAX_SUMMARY_CHARS))
        );
        assert_eq!(
            clean_summary(" Done <!-- gitoodo:auto --> ", MAX_SUMMARY_CHARS).unwrap(),
            "Done &lt;!-- gitoodo:auto -->"
        );
        let note = close_note(
            Locale::En,
            &[Child {
                reference: "#3".into(),
                title: "A".into(),
                open: false,
            }],
            "All goals met.",
            "w1",
        );
        assert!(
            note.contains("(#3 `A`)") && note.contains("All goals met."),
            "{note}"
        );
        assert!(crate::authorship::is_automated(&note), "{note}");
    }
}
