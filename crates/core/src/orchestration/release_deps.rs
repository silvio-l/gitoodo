//! Dependencies join the release on their own (#1824): an issue in a release brings its open
//! sub-tasks and blockers along, transitively, so nobody has to add them by hand.
//!
//! A dependency is an edge of the shared dependency graph ([`super::dep_graph`], read by
//! [`reach`]) in the same repository: lines, the forge's dependencies and the open parts of a
//! split issue (#1012, #2061), exactly as the read model counts them; issues of
//! another repository never join (the release view shows them under their member, see
//! [`super::read_model`]), closed ones are done and ignored. Where a dependency
//! already is decides ([`joining`]):
//!
//! * in the same release or an earlier one: it stays (an earlier release ships it first anyway);
//! * in a later release: it is pulled forward into the release that needs it;
//! * in no release: it joins.
//!
//! The other way round (#2046, [`following`]): an issue that goes into a later release takes the
//! open issues of earlier releases that wait for it along, so a release never plans an issue
//! before what it needs.
//!
//! Two writers use this: the app's own membership change ([`super::release::assign`], when issues
//! go into a release) and the hygiene's release pass ([`super::assignment::apply`]), which adds
//! dependencies that appear later. A removal by hand sticks there like for the assignment rules.
//! Taking a member out leaves its dependencies where they are: Gitoodo does not know whether a
//! person also wanted them on their own.

use super::dep_graph::{self, Edges, Parts};
use super::release::{is_next_label, planning_order};
use crate::forge::maintenance::{ManagedIssue, Milestone};
use crate::forge::{ForgeAdapter, ForgeError};
use crate::model::{Issue, IssueKind, Repo};
use std::collections::{BTreeMap, BTreeSet};

/// The open issues reachable from `seeds` with their open dependencies in the same repository,
/// as the release view knows them ([`reach_edges`]). Pull requests, closed issues and references
/// to another repository are left out.
pub async fn reach(
    adapter: &dyn ForgeAdapter,
    repo: &Repo,
    issues: &[ManagedIssue],
    seeds: &BTreeSet<u64>,
    parts: &Parts,
) -> BTreeMap<u64, BTreeSet<u64>> {
    let open = open_issues(issues);
    reach_edges(adapter, repo, issues, seeds, parts)
        .await
        .into_iter()
        .map(|(number, edges)| {
            let deps = same_repo(edges.key_set(), repo, number, &|n| open.contains_key(&n));
            (number, deps)
        })
        .collect()
}

/// The open issues reachable from `seeds` over open dependencies in the same repository, each
/// with all its edges and their origin, read in [`super::dep_graph`] like the read model reads
/// them: dependency lines in the body and in a person's comments, the forge's own dependencies
/// and the open split `parts` of each parent ([`super::split::open_parts_by`]). An issue whose
/// comments or forge dependencies cannot be read falls back to its body's lines and its parts
/// ([`dep_graph::unread`]), so one unreadable issue never stops the release.
pub async fn reach_edges(
    adapter: &dyn ForgeAdapter,
    repo: &Repo,
    issues: &[ManagedIssue],
    seeds: &BTreeSet<u64>,
    parts: &Parts,
) -> BTreeMap<u64, Edges> {
    let open = open_issues(issues);
    let mut graph = BTreeMap::new();
    let mut queue: Vec<u64> = seeds.iter().copied().collect();
    while let Some(number) = queue.pop() {
        if graph.contains_key(&number) {
            continue;
        }
        let Some(item) = open.get(&number) else {
            continue;
        };
        let edges = match read(adapter, repo, &item.issue, parts).await {
            Ok(edges) => edges,
            Err(err) => {
                tracing::warn!(event = "release.dependencies_unread", component = "release", repo = %repo.full_name, issue = number, error = %err, "dependencies read from the body only");
                dep_graph::unread(repo, &item.issue, parts)
            }
        };
        queue.extend(same_repo(edges.key_set(), repo, number, &|n| {
            open.contains_key(&n)
        }));
        graph.insert(number, edges);
    }
    graph
}

/// The open issues (no pull requests) of `issues` by number.
fn open_issues(issues: &[ManagedIssue]) -> BTreeMap<u64, &ManagedIssue> {
    issues
        .iter()
        .filter(|i| i.issue.open && i.issue.kind == IssueKind::Issue)
        .map(|i| (i.issue.number, i))
        .collect()
}

async fn read(
    adapter: &dyn ForgeAdapter,
    repo: &Repo,
    issue: &Issue,
    parts: &Parts,
) -> Result<Edges, ForgeError> {
    let comments = if issue.comments > 0 {
        crate::forge::comment_cache::comments_of(adapter, repo, issue).await?
    } else {
        Vec::new()
    };
    dep_graph::read(adapter, repo, issue, &comments, parts).await
}

/// The references of issue `own` that are open issues (`open`) of `repo`.
fn same_repo(
    refs: BTreeSet<(String, u64)>,
    repo: &Repo,
    own: u64,
    open: &dyn Fn(u64) -> bool,
) -> BTreeSet<u64> {
    refs.into_iter()
        .filter(|(name, n)| *name == repo.full_name && *n != own && open(*n))
        .map(|(_, n)| n)
        .collect()
}

/// The order of the open releases of a repository: milestone id -> rank, the next release 0,
/// then as they come ([`planning_order`]).
#[must_use]
pub fn ranks(milestones: &[Milestone]) -> BTreeMap<u64, usize> {
    planning_order(milestones)
        .into_iter()
        .enumerate()
        .map(|(rank, m)| (m.id, rank))
        .collect()
}

/// The rank of the release an issue is in: its open release milestone, else 0 for `release:next`
/// (the next release); `None` outside every open release. `canonical` are its canonical labels.
#[must_use]
pub fn rank_of<'a>(
    milestone: Option<u64>,
    mut canonical: impl Iterator<Item = &'a str>,
    ranks: &BTreeMap<u64, usize>,
) -> Option<usize> {
    if let Some(rank) = milestone.and_then(|id| ranks.get(&id)) {
        return Some(*rank);
    }
    canonical.any(is_next_label).then_some(0)
}

/// One dependency that joins a release.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Join {
    pub number: u64,
    /// The issue that needs it (a seed or another joining dependency).
    pub via: u64,
    /// The rank of the later release it leaves; `None` when it was in no release.
    pub from: Option<usize>,
}

/// The open dependencies of `seeds` that join the release of rank `target`, transitively, by
/// number. `rank` tells where an issue is
/// now ([`rank_of`]). A dependency in that release or an earlier one stays and its own
/// dependencies are its release's business; one in a later release or in none joins and brings
/// its own. Seeds never join (they are written anyway), nor does anything outside `graph`.
#[must_use]
pub fn joining(
    graph: &BTreeMap<u64, BTreeSet<u64>>,
    rank: &dyn Fn(u64) -> Option<usize>,
    seeds: &BTreeSet<u64>,
    target: usize,
) -> Vec<Join> {
    let mut seen: BTreeSet<u64> = seeds.clone();
    let mut out = Vec::new();
    for seed in seeds {
        let mut stack = vec![*seed];
        while let Some(number) = stack.pop() {
            let Some(deps) = graph.get(&number) else {
                continue;
            };
            for dep in deps {
                if !graph.contains_key(dep) || !seen.insert(*dep) {
                    continue;
                }
                let now = rank(*dep);
                if now.is_some_and(|r| r <= target) {
                    continue;
                }
                out.push(Join {
                    number: *dep,
                    via: number,
                    from: now,
                });
                stack.push(*dep);
            }
        }
    }
    out.sort_by_key(|j| j.number);
    out
}

/// One issue that follows the issue it waits for into a later release (#2046).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Follow {
    pub number: u64,
    /// The moved issue (or another follower) it waits for.
    pub after: u64,
    /// The rank of the earlier release it leaves.
    pub from: usize,
}

/// The open issues that go along when `moved` go into the release of rank `target` (#2046): every
/// issue in an earlier release (`rank`) that waits for a moved one, directly or over another
/// follower, so nothing is planned to ship before what it needs. `graph` (number ->
/// dependencies, as [`reach`] reads it) holds the issues to check. Issues of that release or a
/// later one, in no release, outside `graph` and the moved ones themselves stay.
#[must_use]
pub fn following(
    graph: &BTreeMap<u64, BTreeSet<u64>>,
    rank: &dyn Fn(u64) -> Option<usize>,
    moved: &BTreeSet<u64>,
    target: usize,
) -> Vec<Follow> {
    let mut going: BTreeSet<u64> = moved.clone();
    let mut out = Vec::new();
    loop {
        let found: Vec<Follow> = graph
            .iter()
            .filter(|(number, _)| !going.contains(number))
            .filter_map(|(number, deps)| {
                let from = rank(*number).filter(|r| *r < target)?;
                let after = deps.iter().find(|d| going.contains(d))?;
                Some(Follow {
                    number: *number,
                    after: *after,
                    from,
                })
            })
            .collect();
        if found.is_empty() {
            break;
        }
        going.extend(found.iter().map(|f| f.number));
        out.extend(found);
    }
    out.sort_by_key(|f| f.number);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn repo() -> Repo {
        Repo {
            full_name: "owner/repo".into(),
            owner: "owner".into(),
            size_kb: None,
            forge_id: 1,
            html_url: String::new(),
        }
    }

    fn deps(pairs: &[(u64, &[u64])]) -> BTreeMap<u64, BTreeSet<u64>> {
        pairs
            .iter()
            .map(|(n, d)| (*n, d.iter().copied().collect()))
            .collect()
    }

    #[test]
    fn only_open_issues_of_the_same_repository_count() {
        let refs = [
            ("owner/repo".to_owned(), 1),
            ("owner/repo".to_owned(), 2),
            ("owner/repo".to_owned(), 3),
            ("other/repo".to_owned(), 4),
        ]
        .into();
        assert_eq!(
            same_repo(refs, &repo(), 1, &|n| n != 3),
            [2].into(),
            "itself, a closed issue (#3) and another repository (#4) are left out"
        );
    }

    #[test]
    fn dependencies_join_transitively_unless_they_are_in_that_release_or_an_earlier_one() {
        // 1 -> 2 -> 3; 1 -> 4 (in an earlier release) -> 5; 1 -> 6 (later) -> 7 (same release).
        let graph = deps(&[
            (1, &[2, 4, 6]),
            (2, &[3]),
            (3, &[]),
            (4, &[5]),
            (5, &[]),
            (6, &[7]),
            (7, &[]),
        ]);
        let place: BTreeMap<u64, usize> = [(4, 0), (6, 2), (7, 1)].into();
        let rank = |n: u64| place.get(&n).copied();
        let joins = joining(&graph, &rank, &[1].into(), 1);
        assert_eq!(
            joins,
            [
                Join {
                    number: 2,
                    via: 1,
                    from: None
                },
                Join {
                    number: 3,
                    via: 2,
                    from: None
                },
                Join {
                    number: 6,
                    via: 1,
                    from: Some(2)
                },
            ],
            "#4 stays in the earlier release and keeps #5, #7 is in the release already"
        );
    }

    #[test]
    fn seeds_cycles_and_unknown_issues_never_join() {
        let graph = deps(&[(1, &[2]), (2, &[1, 3]), (3, &[2])]);
        let joins = joining(&graph, &|_| None, &[1, 3].into(), 0);
        assert_eq!(
            joins,
            [Join {
                number: 2,
                via: 1,
                from: None
            }]
        );
        let closed = deps(&[(1, &[9])]);
        assert!(joining(&closed, &|_| None, &[1].into(), 0).is_empty());
    }

    #[test]
    fn issues_waiting_for_a_moved_one_follow_it_from_an_earlier_release() {
        // 2 -> 1 (moved), 3 -> 2, 4 -> 1 (already in the target), 5 -> 1 (later), 6 -> 1 (no
        // release), 7 -> nothing.
        let graph = deps(&[
            (1, &[]),
            (2, &[1]),
            (3, &[2]),
            (4, &[1]),
            (5, &[1]),
            (6, &[1]),
            (7, &[]),
        ]);
        let place: BTreeMap<u64, usize> = [(1, 0), (2, 0), (3, 0), (4, 1), (5, 2), (7, 0)].into();
        let rank = |n: u64| place.get(&n).copied();
        assert_eq!(
            following(&graph, &rank, &[1].into(), 1),
            [
                Follow {
                    number: 2,
                    after: 1,
                    from: 0
                },
                Follow {
                    number: 3,
                    after: 2,
                    from: 0
                },
            ],
            "#4 is there already, #5 later, #6 in no release, #7 waits for nothing"
        );
        assert!(
            following(&graph, &rank, &[1].into(), 0).is_empty(),
            "into the next release nothing is earlier"
        );
    }

    #[test]
    fn release_next_ranks_with_the_next_release() {
        let ranks: BTreeMap<u64, usize> = [(10, 0), (11, 1)].into();
        assert_eq!(rank_of(Some(11), ["kind/bug"].into_iter(), &ranks), Some(1));
        assert_eq!(rank_of(None, ["release:next"].into_iter(), &ranks), Some(0));
        assert_eq!(
            rank_of(Some(99), ["release:muss"].into_iter(), &ranks),
            Some(0)
        );
        assert_eq!(rank_of(Some(99), std::iter::empty(), &ranks), None);
    }
}
