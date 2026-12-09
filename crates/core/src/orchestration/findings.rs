//! Repository states that break Gitoodo's own assumptions (#477). Each check turns forge facts
//! into a [`Finding`] with concrete repair options (one recommended, plus "leave as is"); a repair
//! is applied only by [`apply`], which re-reads the forge and refuses when the state has changed
//! since the finding was shown. A finding carries a fingerprint of the state it describes, so a
//! dismissal holds exactly until that state changes. New checks add a [`Kind`] and one arm in
//! [`detect`] and [`apply`].

use std::collections::BTreeSet;

use super::release::planning_order;
use crate::forge::{ForgeAdapter, ForgeError, maintenance::Milestone};
use crate::model::Repo;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    /// Open release milestones tie for "next" (same due date and version): Gitoodo cannot tell
    /// which release comes first. The name stays for stored dismissals.
    MultipleOpenMilestones,
    /// A published release (tagged, or its milestone closed) still has open issues (#2994): they
    /// wait in a release that will never ship them.
    PublishedRelease,
}

/// What a finding talks about, e.g. one of the open milestones.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Subject {
    pub id: u64,
    pub title: String,
    /// Due date as `YYYY-MM-DD`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub due: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Action {
    /// Keep `subject` open and close the other subjects.
    KeepOpen,
    /// Move the open issues of the published release to `subject` (no milestone without one) and
    /// close its milestone.
    MoveOpen,
    /// Change nothing on the forge.
    Leave,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RepairOption {
    /// Stable identifier, passed back to [`apply`].
    pub id: String,
    pub action: Action,
    /// The subject the action keeps (`KeepOpen`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub subject: Option<Subject>,
    pub recommended: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Finding {
    pub kind: Kind,
    /// Changes whenever the described state changes; dismissals are keyed by it.
    pub fingerprint: String,
    pub subjects: Vec<Subject>,
    pub options: Vec<RepairOption>,
    /// The open issues the finding is about ([`Kind::PublishedRelease`]).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub issues: Vec<u64>,
}

#[derive(Debug, thiserror::Error)]
pub enum ApplyError {
    /// The repository no longer is in the state the finding described.
    #[error("the repository changed since the finding was shown")]
    Stale,
    #[error("unknown repair option")]
    UnknownOption,
    #[error(transparent)]
    Forge(#[from] ForgeError),
}

pub const LEAVE: &str = "leave";

/// All findings for the milestones of one repository.
#[must_use]
pub fn detect(milestones: &[Milestone]) -> Vec<Finding> {
    multiple_open_milestones(milestones).into_iter().collect()
}

/// Order of preference among open milestones: nearest due date, else lowest version, else oldest.
pub(super) fn rank(m: &Milestone) -> (bool, Option<String>, bool, Vec<u64>, u64) {
    let version = version(&m.title);
    (
        m.due.is_none(),
        m.due.clone(),
        version.is_empty(),
        version,
        m.id,
    )
}

/// The numbers in a title (`v1.10.2` -> `[1, 10, 2]`), compared numerically.
fn version(title: &str) -> Vec<u64> {
    title
        .split(|c: char| !c.is_ascii_digit())
        .filter(|part| !part.is_empty())
        .filter_map(|part| part.parse().ok())
        .collect()
}

fn subject(m: &Milestone) -> Subject {
    Subject {
        id: m.id,
        title: m.title.clone(),
        due: m.due.clone(),
    }
}

/// The open milestone release planning allocates to when several are open.
///
/// Rule (same order as the repair recommendation): the earliest due date wins; without due
/// dates the lowest semantic version in the title wins (numerically, `v1.9` before `v1.10`);
/// milestones with neither fall back to the oldest one (lowest id) so the choice is stable
/// between polls. `Err` carries the reason when the choice would be a guess: the two best
/// candidates tie on due date and version although at least one of them is set.
///
/// # Errors
/// The best two open milestones cannot be told apart by due date or version.
pub fn planning_milestone(milestones: &[Milestone]) -> Result<Option<&Milestone>, String> {
    let mut open: Vec<&Milestone> = milestones.iter().filter(|m| m.open).collect();
    open.sort_by_key(|m| rank(m));
    let [first, second, ..] = open.as_slice() else {
        return Ok(open.first().copied());
    };
    let key = |m: &Milestone| (m.due.clone(), version(&m.title));
    if key(first) == key(second) && (first.due.is_some() || !version(&first.title).is_empty()) {
        return Err(format!(
            "milestones {} and {} have the same due date and version",
            first.title, second.title
        ));
    }
    Ok(Some(first))
}

/// Open release milestones (titled with a version) that tie for "next": same due date and the
/// same version, so nobody can tell which release comes first. Several planned releases are
/// normal and sprints or other milestones never count (release management rule 2); only this
/// tie is a finding. The recommendation keeps the oldest of the tied ones.
#[must_use]
pub fn multiple_open_milestones(milestones: &[Milestone]) -> Option<Finding> {
    let mut open: Vec<&Milestone> = milestones
        .iter()
        .filter(|m| m.open && crate::forge::release::is_release_title(&m.title))
        .collect();
    if open.len() < 2 {
        return None;
    }
    open.sort_by_key(|m| rank(m));
    let key = |m: &Milestone| (m.due.clone(), version(&m.title));
    let best = key(open[0]);
    let tied: Vec<&Milestone> = open.into_iter().filter(|m| key(m) == best).collect();
    if tied.len() < 2 {
        return None;
    }
    let subjects: Vec<Subject> = tied.iter().map(|m| subject(m)).collect();
    let mut state: Vec<String> = subjects
        .iter()
        .map(|s| format!("{}={}@{}", s.id, s.title, s.due.as_deref().unwrap_or("")))
        .collect();
    state.sort();
    let mut options: Vec<RepairOption> = subjects
        .iter()
        .enumerate()
        .map(|(index, s)| RepairOption {
            id: format!("keep:{}", s.id),
            action: Action::KeepOpen,
            subject: Some(s.clone()),
            recommended: index == 0,
        })
        .collect();
    options.push(RepairOption {
        id: LEAVE.into(),
        action: Action::Leave,
        subject: None,
        recommended: false,
    });
    Some(Finding {
        kind: Kind::MultipleOpenMilestones,
        fingerprint: format!("multiple-open-milestones:{}", state.join("|")),
        subjects,
        options,
        issues: Vec::new(),
    })
}

/// The id of the option that moves the open issues to no milestone.
pub const MOVE_NONE: &str = "move:none";

/// The published releases that still hold open issues (#2994), one finding each. A release is
/// published when its milestone is closed or its version is in `published` (the open milestones
/// with a tag, [`super::published::published`]). `open` lists (milestone id, issue number) of
/// every open issue. The recommended target is the next release among the unpublished open ones;
/// without one the issues go to no milestone.
#[must_use]
pub fn published_releases(
    milestones: &[Milestone],
    published: &BTreeSet<u64>,
    open: &[(u64, u64)],
) -> Vec<Finding> {
    let upcoming: Vec<Milestone> = milestones
        .iter()
        .filter(|m| !published.contains(&m.id))
        .cloned()
        .collect();
    let targets: Vec<&Milestone> = planning_order(&upcoming);
    let mut out = Vec::new();
    for m in milestones {
        let done = !m.open || published.contains(&m.id);
        if !done || m.group_id.is_some() || !crate::forge::release::is_release_title(&m.title) {
            continue;
        }
        let mut issues: Vec<u64> = open
            .iter()
            .filter(|(milestone, _)| *milestone == m.id)
            .map(|(_, number)| *number)
            .collect();
        if issues.is_empty() {
            continue;
        }
        issues.sort_unstable();
        let mut options: Vec<RepairOption> = targets
            .iter()
            .enumerate()
            .map(|(index, t)| RepairOption {
                id: format!("move:{}", t.id),
                action: Action::MoveOpen,
                subject: Some(subject(t)),
                recommended: index == 0,
            })
            .collect();
        options.push(RepairOption {
            id: MOVE_NONE.into(),
            action: Action::MoveOpen,
            subject: None,
            recommended: options.is_empty(),
        });
        options.push(RepairOption {
            id: LEAVE.into(),
            action: Action::Leave,
            subject: None,
            recommended: false,
        });
        let numbers: Vec<String> = issues.iter().map(u64::to_string).collect();
        out.push(Finding {
            kind: Kind::PublishedRelease,
            fingerprint: format!(
                "published-release:{}={}@{}:{}",
                m.id,
                m.title,
                if m.open { "open" } else { "closed" },
                numbers.join(",")
            ),
            subjects: vec![subject(m)],
            options,
            issues,
        });
    }
    out
}

/// Applies `option` of the finding of `kind` after re-reading the forge. `fingerprint` is the one
/// the user saw; a different current state is [`ApplyError::Stale`] and nothing is written.
/// `prefix` is the repository's tag prefix, for the published releases. Returns the number of
/// milestones closed, for [`Kind::PublishedRelease`] the number of issues moved.
///
/// # Errors
/// [`ApplyError`] for a changed state, an unknown option or the first failing forge call.
pub async fn apply(
    adapter: &dyn ForgeAdapter,
    repo: &Repo,
    kind: Kind,
    fingerprint: &str,
    option: &str,
    prefix: &str,
) -> Result<usize, ApplyError> {
    let milestones = adapter.milestones(repo).await?;
    let finding = match kind {
        Kind::MultipleOpenMilestones => detect(&milestones),
        Kind::PublishedRelease => {
            let published = super::published::published(adapter, repo, prefix, &milestones).await;
            let open: Vec<(u64, u64)> = adapter
                .managed_issues(repo)
                .await?
                .iter()
                .filter(|i| i.issue.open && i.issue.kind == crate::model::IssueKind::Issue)
                .filter_map(|i| Some((i.milestone?, i.issue.number)))
                .collect();
            published_releases(&milestones, &published, &open)
        }
    }
    .into_iter()
    .find(|f| f.kind == kind && f.fingerprint == fingerprint)
    .ok_or(ApplyError::Stale)?;
    let chosen = finding
        .options
        .iter()
        .find(|o| o.id == option)
        .ok_or(ApplyError::UnknownOption)?;
    match (kind, chosen.action, &chosen.subject) {
        (_, Action::Leave, _) => Ok(0),
        (Kind::MultipleOpenMilestones, Action::KeepOpen, Some(keep)) => {
            keep_one_milestone(adapter, repo, keep.id, &finding.subjects).await
        }
        (Kind::PublishedRelease, Action::MoveOpen, to) => {
            let from = &finding.subjects[0];
            let open = milestones.iter().any(|m| m.id == from.id && m.open);
            move_published(adapter, repo, from.id, to.as_ref().map(|t| t.id), open).await
        }
        _ => Err(ApplyError::UnknownOption),
    }
}

/// Moves the open issues of the published release `from` to `to` (no milestone when `None`),
/// then closes its milestone when it is still open. The issues move first, so a failure in
/// between strands nothing and a second try finishes the rest.
async fn move_published(
    adapter: &dyn ForgeAdapter,
    repo: &Repo,
    from: u64,
    to: Option<u64>,
    open: bool,
) -> Result<usize, ApplyError> {
    let issues = adapter.managed_issues(repo).await?;
    let mut moved = 0;
    for item in issues
        .iter()
        .filter(|i| i.issue.open && i.milestone == Some(from))
    {
        adapter.set_milestone(repo, item.issue.number, to).await?;
        moved += 1;
    }
    if open {
        adapter.close_milestone(repo, from).await?;
    }
    Ok(moved)
}

/// Moves the open issues of the other open milestones into `keep`, then closes those milestones,
/// so closing never strands an issue in the backlog.
async fn keep_one_milestone(
    adapter: &dyn ForgeAdapter,
    repo: &Repo,
    keep: u64,
    open: &[Subject],
) -> Result<usize, ApplyError> {
    let others: Vec<u64> = open.iter().map(|s| s.id).filter(|id| *id != keep).collect();
    let issues = adapter.managed_issues(repo).await?;
    for item in issues
        .iter()
        .filter(|i| i.issue.open && i.milestone.is_some_and(|m| others.contains(&m)))
    {
        adapter
            .set_milestone(repo, item.issue.number, Some(keep))
            .await?;
    }
    for id in &others {
        adapter.close_milestone(repo, *id).await?;
    }
    Ok(others.len())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ms(id: u64, title: &str, open: bool, due: Option<&str>) -> Milestone {
        Milestone {
            id,
            title: title.into(),
            open,
            due: due.map(str::to_owned),
            ..Milestone::default()
        }
    }

    #[test]
    fn needs_two_open_milestones() {
        assert!(detect(&[]).is_empty());
        assert!(detect(&[ms(1, "v1", true, None), ms(2, "v0", false, None)]).is_empty());
    }

    #[test]
    fn planning_follows_due_date_then_version_then_age() {
        let pick = |list: &[Milestone]| planning_milestone(list).unwrap().map(|m| m.id);
        assert_eq!(pick(&[]), None);
        assert_eq!(pick(&[ms(1, "x", false, None)]), None);
        assert_eq!(pick(&[ms(1, "v1.10.0", true, None)]), Some(1));
        // Due date beats version; a dated milestone beats an undated one.
        assert_eq!(
            pick(&[
                ms(1, "v1.0.0", true, None),
                ms(2, "v9.0.0", true, Some("2026-12-01")),
                ms(3, "v8.0.0", true, Some("2026-11-20")),
            ]),
            Some(3)
        );
        // Versions compare numerically.
        assert_eq!(
            pick(&[ms(1, "v1.10.0", true, None), ms(2, "v1.9.0", true, None)]),
            Some(2)
        );
        // Neither date nor version: the oldest (lowest id) wins deterministically.
        assert_eq!(
            pick(&[ms(7, "next", true, None), ms(4, "later", true, None)]),
            Some(4)
        );
        // Same date and version cannot be decided.
        assert!(
            planning_milestone(&[
                ms(1, "v1", true, Some("2026-11-20")),
                ms(2, "v1", true, Some("2026-11-20")),
            ])
            .is_err()
        );
    }

    #[test]
    fn several_planned_releases_and_sprints_are_normal() {
        assert!(
            detect(&[
                ms(1, "v1.10.0", true, None),
                ms(2, "v1.9.0", true, None),
                ms(3, "v2.0.0", true, Some("2026-12-01")),
                ms(4, "Sprint 12", true, None),
                ms(5, "Sprint 13", true, None),
            ])
            .is_empty()
        );
        assert!(detect(&[ms(1, "v1.0.0", true, None), ms(2, "Backlog", true, None)]).is_empty());
    }

    #[test]
    fn a_tie_for_the_next_release_is_a_finding() {
        let f = multiple_open_milestones(&[
            ms(3, "1.4.0", true, None),
            ms(1, "v1.4.0", true, None),
            ms(2, "v1.5.0", true, None),
            ms(4, "Sprint 12", true, None),
        ])
        .unwrap();
        let ids: Vec<_> = f.options.iter().map(|o| o.id.as_str()).collect();
        assert_eq!(ids, ["keep:1", "keep:3", LEAVE], "only the tied releases");
        assert_eq!(f.options.iter().filter(|o| o.recommended).count(), 1);
        assert!(f.options[0].recommended);
        assert_eq!(f.subjects.len(), 2);
    }

    #[test]
    fn a_published_release_with_open_issues_is_a_finding() {
        let all = [
            ms(1, "v1.0.0", true, None),
            ms(2, "v1.1.0", true, None),
            ms(3, "v0.9.0", false, None),
            ms(4, "Sprint 3", false, None),
        ];
        let published = BTreeSet::from([1]);
        let open = [(1, 7), (1, 5), (2, 8), (3, 9), (4, 10)];
        let found = published_releases(&all, &published, &open);
        let titles: Vec<_> = found.iter().map(|f| f.subjects[0].title.as_str()).collect();
        assert_eq!(titles, ["v1.0.0", "v0.9.0"], "a sprint is no release");
        assert_eq!(found[0].issues, [5, 7]);
        let ids: Vec<_> = found[0].options.iter().map(|o| o.id.as_str()).collect();
        assert_eq!(
            ids,
            ["move:2", MOVE_NONE, LEAVE],
            "only unpublished targets"
        );
        assert!(found[0].options[0].recommended);
        // Nothing open, nothing to decide; an unpublished release is the normal case.
        assert!(published_releases(&all, &published, &[(2, 8)]).is_empty());
        assert!(published_releases(&all, &BTreeSet::new(), &[(1, 7)]).is_empty());
        // The state is part of the print: another issue or a closed milestone changes it.
        let more = published_releases(&all, &published, &[(1, 5), (1, 6), (1, 7)]);
        assert_ne!(found[0].fingerprint, more[0].fingerprint);
    }

    #[test]
    fn fingerprint_follows_the_state_not_the_order() {
        let a = ms(1, "v1", true, None);
        let b = ms(2, "1", true, None);
        let first = multiple_open_milestones(&[a.clone(), b.clone()]).unwrap();
        let swapped = multiple_open_milestones(&[b, a.clone()]).unwrap();
        assert_eq!(first.fingerprint, swapped.fingerprint);
        let renamed = multiple_open_milestones(&[a, ms(2, "v01", true, None)]).unwrap();
        assert_ne!(first.fingerprint, renamed.fingerprint);
    }
}
