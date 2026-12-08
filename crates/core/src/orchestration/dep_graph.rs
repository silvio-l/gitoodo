//! The dependency graph of a repository, built in one place (#2108): what an issue waits for and
//! where each edge comes from.
//!
//! An edge `a -> b` (issue `a` waits for `b`) has one or more origins ([`Origin`]):
//!
//! * [`Origin::Body`]: a dependency line in `a`'s description ([`super::dependencies::references`]);
//! * [`Origin::Comment`]: a dependency line in a comment a person wrote on `a` (Gitoodo's own
//!   comments only describe, see [`crate::authorship::is_automated`]);
//! * [`Origin::Forge`]: the forge's own dependency feature ([`ForgeAdapter::issue_blockers`]);
//! * [`Origin::Part`]: `b` is an open part of the split issue `a` ([`super::split::open_parts`]),
//!   an edge Gitoodo wrote itself, not a person.
//!
//! The read model ([`super::read_model`]: queue, release view and the release focus the writer
//! notes, [`super::Writer::note_focus`]) and the release pull ([`super::release_deps::reach`]) read
//! their edges here ([`read`]), and the dispatcher's lookup ([`super::dependencies::all`]) does as
//! well, so all of them see the same graph for the same issues. [`resolve`] walks it and names the
//! edges of a cycle with their origins.

use super::dependencies::{self, Key, Resolution};
use crate::forge::{ForgeAdapter, ForgeError};
use crate::model::{Comment, Issue, Repo};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet, VecDeque};

/// Where an edge comes from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Origin {
    /// A dependency line in the issue's description.
    Body,
    /// A dependency line in a comment a person wrote.
    Comment,
    /// The forge's own dependency feature.
    Forge,
    /// An open part of the split issue (written by Gitoodo).
    Part,
}

impl Origin {
    /// Whether a person declared the edge (line or forge), not Gitoodo's split.
    #[must_use]
    pub fn by_person(self) -> bool {
        self != Self::Part
    }
}

/// The open parts of each split parent, by parent number ([`super::split::open_parts`]).
pub type Parts = BTreeMap<u64, BTreeSet<u64>>;

/// The outgoing edges of one issue: each dependency with its origins.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Edges(BTreeMap<Key, BTreeSet<Origin>>);

impl Edges {
    /// Adds the edge to `to` with `origin`.
    pub fn add(&mut self, to: Key, origin: Origin) {
        self.0.entry(to).or_default().insert(origin);
    }

    /// Adds every reference of `refs` with `origin`.
    pub fn add_all(&mut self, refs: impl IntoIterator<Item = Key>, origin: Origin) {
        for to in refs {
            self.add(to, origin);
        }
    }

    /// Drops the edge to `to` (a self-reference).
    pub fn remove(&mut self, to: &Key) {
        self.0.remove(to);
    }

    /// Drops `origin` from the edge to `to`, and the edge once it has no origin left.
    pub fn remove_origin(&mut self, to: &Key, origin: Origin) {
        if let Some(origins) = self.0.get_mut(to) {
            origins.remove(&origin);
            if origins.is_empty() {
                self.0.remove(to);
            }
        }
    }

    /// The dependencies, without their origins.
    pub fn keys(&self) -> impl Iterator<Item = &Key> {
        self.0.keys()
    }

    /// The dependencies as a set.
    #[must_use]
    pub fn key_set(&self) -> BTreeSet<Key> {
        self.0.keys().cloned().collect()
    }

    /// Each dependency with its origins.
    pub fn iter(&self) -> impl Iterator<Item = (&Key, &BTreeSet<Origin>)> {
        self.0.iter()
    }

    /// The origins of the edge to `to`; empty without such an edge.
    #[must_use]
    pub fn origins(&self, to: &Key) -> BTreeSet<Origin> {
        self.0.get(to).cloned().unwrap_or_default()
    }

    #[must_use]
    pub fn contains(&self, to: &Key) -> bool {
        self.0.contains_key(to)
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// The numbers of the dependencies in repository `full_name`.
    #[must_use]
    pub fn in_repo(&self, full_name: &str) -> BTreeSet<u64> {
        self.0
            .keys()
            .filter(|(name, _)| name == full_name)
            .map(|(_, n)| *n)
            .collect()
    }
}

impl FromIterator<(Key, Origin)> for Edges {
    fn from_iter<T: IntoIterator<Item = (Key, Origin)>>(iter: T) -> Self {
        let mut edges = Self::default();
        for (to, origin) in iter {
            edges.add(to, origin);
        }
        edges
    }
}

/// The edges of `issue`'s description only (a closed issue, or one whose comments and forge
/// dependencies cannot be read); a self-reference is dropped.
#[must_use]
pub fn body(issue: &Issue, repo: &Repo) -> Edges {
    let mut edges = Edges::default();
    edges.add_all(dependencies::references(&issue.body, repo), Origin::Body);
    edges.remove(&(repo.full_name.clone(), issue.number));
    edges
}

/// The dependency lines of `issue`: its description and the comments a person wrote; a
/// self-reference is dropped. A comment line Gitoodo passes over after a person's answer to a
/// cycle question (#2109, [`skip_note`]) counts no more, unless a person names the issue again in
/// a later comment.
#[must_use]
pub fn lines(issue: &Issue, comments: &[Comment], repo: &Repo) -> Edges {
    let mut edges = body(issue, repo);
    // Per dependency of a person's comment: the position of the last comment that names it.
    let mut named: BTreeMap<Key, usize> = BTreeMap::new();
    let mut skipped: BTreeMap<Key, usize> = BTreeMap::new();
    for (at, comment) in comments.iter().enumerate() {
        if crate::authorship::is_automated(&comment.body) {
            for key in skips(&comment.body, repo) {
                skipped.insert(key, at);
            }
            continue;
        }
        for key in dependencies::references(&comment.body, repo) {
            named.insert(key.clone(), at);
            edges.add(key, Origin::Comment);
        }
    }
    for (key, at) in skipped {
        if named.get(&key).is_some_and(|last| *last < at) {
            edges.remove_origin(&key, Origin::Comment);
        }
    }
    edges.remove(&(repo.full_name.clone(), issue.number));
    edges
}

/// The marker of the note with which Gitoodo passes over a comment's dependency line (#2109).
const SKIP: &str = "<!-- gitoodo:dep-skip ";

/// The hidden part of the note that passes over the comment lines naming `dep`: Gitoodo may not
/// edit a person's comment, so the line stays and counts no more ([`lines`]).
#[must_use]
pub fn skip_note(dep: &Key) -> String {
    format!("{SKIP}{}#{} -->", dep.0, dep.1)
}

/// The dependencies a Gitoodo note passes over ([`skip_note`]).
fn skips(body: &str, repo: &Repo) -> BTreeSet<Key> {
    body.lines()
        .filter_map(|line| line.trim().strip_prefix(SKIP)?.strip_suffix("-->"))
        .filter_map(|token| {
            let (name, number) = token.trim().rsplit_once('#')?;
            let name = if name.is_empty() {
                repo.full_name.clone()
            } else {
                name.to_owned()
            };
            Some((name, number.parse().ok()?))
        })
        .collect()
}

/// The dependency lines of `issue` ([`lines`]) and the forge's dependencies
/// ([`super::dependencies::all`] reuses them inside a classifier poll).
///
/// # Errors
/// A [`ForgeError`] of reading the forge's dependencies.
pub async fn declared(
    adapter: &dyn ForgeAdapter,
    issue: &Issue,
    comments: &[Comment],
    repo: &Repo,
) -> Result<Edges, ForgeError> {
    let mut edges = lines(issue, comments, repo);
    edges.add_all(
        dependencies::blockers(adapter, repo, issue).await?,
        Origin::Forge,
    );
    edges.remove(&(repo.full_name.clone(), issue.number));
    Ok(edges)
}

/// Adds the open `parts` of issue `number` of `repo` to its `edges` ([`Origin::Part`]).
pub fn add_parts(edges: &mut Edges, repo: &Repo, number: u64, parts: &Parts) {
    for part in parts.get(&number).into_iter().flatten() {
        if *part != number {
            edges.add((repo.full_name.clone(), *part), Origin::Part);
        }
    }
}

/// Every edge of `issue`: its lines, the forge's dependencies and its open split `parts`. The one
/// read of the read model and the release pull.
///
/// # Errors
/// As [`declared`].
pub async fn read(
    adapter: &dyn ForgeAdapter,
    repo: &Repo,
    issue: &Issue,
    comments: &[Comment],
    parts: &Parts,
) -> Result<Edges, ForgeError> {
    let mut edges = declared(adapter, issue, comments, repo).await?;
    add_parts(&mut edges, repo, issue.number, parts);
    Ok(edges)
}

/// What [`read`] falls back to where the comments or the forge's dependencies cannot be read:
/// the description's lines and the open split `parts`.
#[must_use]
pub fn unread(repo: &Repo, issue: &Issue, parts: &Parts) -> Edges {
    let mut edges = body(issue, repo);
    add_parts(&mut edges, repo, issue.number, parts);
    edges
}

/// The open split parts of `issues` that an account `ours` accepts opened
/// ([`super::split::open_parts`]).
pub fn parts<'a>(
    issues: impl IntoIterator<Item = &'a Issue>,
    ours: &dyn Fn(&str) -> bool,
) -> Parts {
    super::split::open_parts(issues, ours)
}

/// The open split parts of `issues` that the account of `adapter` or one of `writers` opened
/// ([`super::split::open_parts_by`]): the parts of the release pull and the membership change.
pub async fn parts_by(
    adapter: &dyn ForgeAdapter,
    issues: &[crate::forge::maintenance::ManagedIssue],
    writers: &[String],
) -> Parts {
    super::split::open_parts_by(adapter, issues, writers).await
}

/// One edge of the graph with its origins.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Edge {
    /// The issue that waits.
    pub from: Key,
    /// The issue it waits for.
    pub to: Key,
    pub origins: BTreeSet<Origin>,
}

/// What [`resolve`] knows about one issue.
#[derive(Debug, Clone, Default)]
pub struct Node {
    pub open: bool,
    pub deps: Edges,
}

/// How the dependencies of an issue resolve ([`resolve`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Verdict {
    /// No open dependency.
    Clear,
    /// An open, unknown or inaccessible dependency (fails closed).
    Blocked,
    /// The issue depends on itself, directly or through open issues (spec 5.5): the edges of the
    /// shortest such cycle, from the issue back to it, each with its origins.
    Cycle(Vec<Edge>),
}

impl Verdict {
    /// The verdict without the cycle's edges.
    #[must_use]
    pub fn resolution(&self) -> Resolution {
        match self {
            Self::Clear => Resolution::Clear,
            Self::Blocked => Resolution::Blocked,
            Self::Cycle(_) => Resolution::Cycle,
        }
    }
}

/// Resolves the dependencies of `key` against `graph`. Closed issues end the walk; issues
/// missing from the graph are unknown and block; an issue missing itself is clear.
#[must_use]
pub fn resolve(graph: &BTreeMap<Key, Node>, key: &Key) -> Verdict {
    let Some(node) = graph.get(key) else {
        return Verdict::Clear;
    };
    // Breadth first, so the cycle found is a shortest one; `came` holds each issue's predecessor.
    let mut came: BTreeMap<&Key, &Key> = BTreeMap::new();
    let mut queue: VecDeque<&Key> = VecDeque::from([key]);
    while let Some(at) = queue.pop_front() {
        let Some(open) = graph.get(at).filter(|n| at == key || n.open) else {
            continue;
        };
        for dep in open.deps.keys() {
            if dep == key {
                return Verdict::Cycle(cycle(graph, &came, key, at));
            }
            if !came.contains_key(dep) {
                came.insert(dep, at);
                queue.push_back(dep);
            }
        }
    }
    if node
        .deps
        .keys()
        .any(|dep| graph.get(dep).is_none_or(|n| n.open))
    {
        Verdict::Blocked
    } else {
        Verdict::Clear
    }
}

/// Whether the edge has no origin but the split (a part Gitoodo wrote, no person declared it).
fn only_part(origins: &BTreeSet<Origin>) -> bool {
    !origins.is_empty() && origins.iter().all(|o| *o == Origin::Part)
}

/// Settles the cycles that run through a split (#2109): a parent waits for its open part, and the
/// part waits (directly or through other open issues) for the parent. The parent's wait for that
/// part is Gitoodo's own edge, not a person's, so it does not count: it is taken out of `graph`
/// and the parent may start, while the part waits on for the parent as the person declared. An
/// edge a person declared as well (a dependency line next to the split) stays and is asked about
/// like any other. Returns the edges taken out, as (parent, part), in the order found.
pub fn settle_parts(graph: &mut BTreeMap<Key, Node>) -> Vec<(Key, Key)> {
    let mut dropped = Vec::new();
    loop {
        let open: Vec<Key> = graph
            .iter()
            .filter(|(_, n)| n.open)
            .map(|(k, _)| k.clone())
            .collect();
        let found = open.iter().find_map(|key| match resolve(graph, key) {
            Verdict::Cycle(edges) => edges
                .into_iter()
                .find(|e| only_part(&e.origins))
                .map(|e| (e.from, e.to)),
            _ => None,
        });
        let Some((parent, part)) = found else {
            return dropped;
        };
        if let Some(node) = graph.get_mut(&parent) {
            node.deps.remove(&part);
        }
        dropped.push((parent, part));
    }
}

/// The distinct cycles among the open issues of `graph`, each once, starting at its smallest
/// issue ([`Edge::from`] of the first edge), in the order of that issue.
#[must_use]
pub fn cycles(graph: &BTreeMap<Key, Node>) -> Vec<Vec<Edge>> {
    let mut seen: BTreeSet<BTreeSet<Key>> = BTreeSet::new();
    let mut out = Vec::new();
    for (key, node) in graph {
        if !node.open {
            continue;
        }
        let Verdict::Cycle(edges) = resolve(graph, key) else {
            continue;
        };
        let members: BTreeSet<Key> = edges.iter().map(|e| e.from.clone()).collect();
        // `graph` is walked in key order, so the first issue of a new cycle is its smallest.
        if members.first() == Some(key) && seen.insert(members) {
            out.push(edges);
        }
    }
    out
}

/// The edges from `key` over the predecessors `came` to `last` and back to `key`.
fn cycle(
    graph: &BTreeMap<Key, Node>,
    came: &BTreeMap<&Key, &Key>,
    key: &Key,
    last: &Key,
) -> Vec<Edge> {
    let mut path = vec![last];
    let mut at = last;
    while at != key {
        at = came[at];
        path.push(at);
    }
    path.reverse();
    path.push(key);
    path.windows(2)
        .map(|pair| Edge {
            from: pair[0].clone(),
            to: pair[1].clone(),
            origins: graph
                .get(pair[0])
                .map(|n| n.deps.origins(pair[1]))
                .unwrap_or_default(),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::IssueKind;

    fn repo() -> Repo {
        Repo {
            full_name: "o/r".into(),
            owner: "o".into(),
            size_kb: None,
            forge_id: 1,
            html_url: String::new(),
        }
    }

    fn key(n: u64) -> Key {
        ("o/r".into(), n)
    }

    fn issue(number: u64, body: &str) -> Issue {
        Issue {
            repo: "o/r".into(),
            number,
            kind: IssueKind::Issue,
            title: String::new(),
            body: body.into(),
            labels: vec![],
            assignees: vec![],
            author: "user".into(),
            last_commenter: None,
            comments: 0,
            open: true,
            updated_at: time::OffsetDateTime::UNIX_EPOCH,
            html_url: String::new(),
        }
    }

    fn comment(body: &str) -> Comment {
        Comment {
            id: 1,
            author: "person".into(),
            body: body.into(),
            created_at: time::OffsetDateTime::UNIX_EPOCH,
            html_url: String::new(),
        }
    }

    #[test]
    fn lines_tell_the_body_from_a_persons_comment() {
        let own = issue(1, "Depends on #2, #1\nWartet auf #3");
        let comments = [
            comment("Blocked by #3 and #4"),
            comment(&crate::authorship::mark("Depends on #5")),
        ];
        let edges = lines(&own, &comments, &repo());
        assert_eq!(edges.origins(&key(2)), [Origin::Body].into());
        assert_eq!(
            edges.origins(&key(3)),
            [Origin::Body, Origin::Comment].into()
        );
        assert_eq!(edges.origins(&key(4)), [Origin::Comment].into());
        assert!(!edges.contains(&key(1)), "a self-reference is dropped");
        assert!(
            !edges.contains(&key(5)),
            "Gitoodo's own comment declares nothing"
        );
    }

    #[test]
    fn parts_are_edges_of_their_parent_only() {
        let parts: Parts = [(1, [2, 3, 1].into())].into();
        let mut edges = unread(&repo(), &issue(1, "Depends on #2"), &parts);
        assert_eq!(edges.origins(&key(2)), [Origin::Body, Origin::Part].into());
        assert_eq!(edges.origins(&key(3)), [Origin::Part].into());
        assert!(!edges.contains(&key(1)));
        assert!(!Origin::Part.by_person() && Origin::Forge.by_person());
        add_parts(&mut edges, &repo(), 9, &parts);
        assert_eq!(edges.key_set().len(), 2, "parts of another parent stay out");
    }

    /// One issue: its number, whether it is open, and its edges (dependency, origin).
    type Spec<'a> = (u64, bool, &'a [(u64, Origin)]);

    fn graph(nodes: &[Spec<'_>]) -> BTreeMap<Key, Node> {
        nodes
            .iter()
            .map(|(n, open, deps)| {
                (
                    key(*n),
                    Node {
                        open: *open,
                        deps: deps.iter().map(|(d, o)| (key(*d), *o)).collect(),
                    },
                )
            })
            .collect()
    }

    #[test]
    fn a_cycle_names_its_edges_with_their_origins() {
        // 1 -> 2 (body) -> 3 (forge) -> 1 (part); 1 -> 4 (comment) is no part of it.
        let g = graph(&[
            (1, true, &[(2, Origin::Body), (4, Origin::Comment)]),
            (2, true, &[(3, Origin::Forge)]),
            (3, true, &[(1, Origin::Part)]),
            (4, true, &[]),
        ]);
        let edge = |from, to, origin| Edge {
            from: key(from),
            to: key(to),
            origins: [origin].into(),
        };
        assert_eq!(
            resolve(&g, &key(1)),
            Verdict::Cycle(vec![
                edge(1, 2, Origin::Body),
                edge(2, 3, Origin::Forge),
                edge(3, 1, Origin::Part),
            ])
        );
        assert_eq!(
            resolve(&g, &key(3)),
            Verdict::Cycle(vec![
                edge(3, 1, Origin::Part),
                edge(1, 2, Origin::Body),
                edge(2, 3, Origin::Forge),
            ])
        );
        assert_eq!(resolve(&g, &key(4)), Verdict::Clear);
        let me = graph(&[(1, true, &[(1, Origin::Forge)])]);
        assert_eq!(
            resolve(&me, &key(1)),
            Verdict::Cycle(vec![edge(1, 1, Origin::Forge)])
        );
        assert_eq!(resolve(&me, &key(1)).resolution(), Resolution::Cycle);
    }

    /// #2109: a split's own edge in a cycle goes, the parent is clear and the part waits for it;
    /// an edge a person declared next to the split stays and keeps the cycle.
    #[test]
    fn a_cycle_through_a_split_drops_only_the_splits_own_edge() {
        let mut g = graph(&[
            (10, true, &[(11, Origin::Part), (12, Origin::Part)]),
            (11, true, &[(10, Origin::Body)]),
            (12, true, &[]),
        ]);
        assert_eq!(settle_parts(&mut g), [(key(10), key(11))]);
        assert_eq!(resolve(&g, &key(10)), Verdict::Blocked, "#12 still open");
        assert_eq!(resolve(&g, &key(11)), Verdict::Blocked);
        assert!(g[&key(10)].deps.contains(&key(12)));
        // Through another issue as well: 20 -> 21 (part) -> 22 -> 20.
        let mut longer = graph(&[
            (20, true, &[(21, Origin::Part)]),
            (21, true, &[(22, Origin::Forge)]),
            (22, true, &[(20, Origin::Comment)]),
        ]);
        assert_eq!(settle_parts(&mut longer), [(key(20), key(21))]);
        assert_eq!(resolve(&longer, &key(20)), Verdict::Clear);
        let mut declared = graph(&[
            (1, true, &[(2, Origin::Part), (2, Origin::Body)]),
            (2, true, &[(1, Origin::Body)]),
        ]);
        assert!(settle_parts(&mut declared).is_empty());
        assert_eq!(resolve(&declared, &key(1)).resolution(), Resolution::Cycle);
    }

    #[test]
    fn each_cycle_is_named_once_from_its_smallest_issue() {
        let g = graph(&[
            (5, true, &[(3, Origin::Body)]),
            (3, true, &[(4, Origin::Body)]),
            (4, true, &[(5, Origin::Body)]),
            (7, true, &[(8, Origin::Body)]),
            (8, true, &[(7, Origin::Forge)]),
            (9, true, &[(7, Origin::Body)]),
        ]);
        let found = cycles(&g);
        let starts: Vec<u64> = found.iter().map(|c| c[0].from.1).collect();
        assert_eq!(starts, [3, 7]);
        assert_eq!(found[0].len(), 3);
        assert_eq!(found[1][1].origins, [Origin::Forge].into());
    }

    /// #2109: Gitoodo's note passes over a person's comment line from then on; the description and
    /// a person naming the issue again later still count.
    #[test]
    fn a_skip_note_passes_over_earlier_comment_lines_only() {
        let skip = crate::authorship::mark(&format!("Passed over.\n\n{}", skip_note(&key(2))));
        let own = issue(1, "");
        let edges = lines(
            &own,
            &[comment("Depends on #2 and #3"), comment(&skip)],
            &repo(),
        );
        assert!(!edges.contains(&key(2)));
        assert!(edges.contains(&key(3)));
        let again = [
            comment("Depends on #2"),
            comment(&skip),
            comment("Blocked by #2"),
        ];
        assert!(lines(&own, &again, &repo()).contains(&key(2)));
        let in_body = issue(1, "Depends on #2");
        let edges = lines(
            &in_body,
            &[comment("Depends on #2"), comment(&skip)],
            &repo(),
        );
        assert_eq!(edges.origins(&key(2)), [Origin::Body].into());
        // A note that is not Gitoodo's passes over nothing.
        let forged = format!("Depends on #4\n{}", skip_note(&key(2)));
        let edges = lines(&own, &[comment("Depends on #2"), comment(&forged)], &repo());
        assert!(edges.contains(&key(2)));
    }

    #[test]
    fn a_closed_issue_breaks_a_cycle_and_an_unknown_one_blocks() {
        let closed = graph(&[
            (1, true, &[(2, Origin::Body)]),
            (2, false, &[(1, Origin::Body)]),
        ]);
        assert_eq!(resolve(&closed, &key(1)), Verdict::Clear);
        let unknown = graph(&[(1, true, &[(9, Origin::Forge)])]);
        assert_eq!(resolve(&unknown, &key(1)), Verdict::Blocked);
        assert_eq!(resolve(&unknown, &key(7)), Verdict::Clear);
    }
}
