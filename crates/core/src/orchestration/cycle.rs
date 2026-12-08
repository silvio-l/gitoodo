//! Dependency cycles (#2109, spec 5.5): the classifier settles the ones it can and asks a person
//! about the others.
//!
//! * A cycle through a split ([`dep_graph::settle_parts`]): the parent's wait for its open part
//!   is Gitoodo's own edge, so it does not count; the parent may start, the part waits for it as
//!   the person declared. Logged and noted on the parent once, without a question.
//! * Any other cycle gets one question (`docs/question-format.md`, kind `clarification`) on its
//!   issue with the smallest number, to the maintainer: its context names every edge with its
//!   origin, each option takes one edge out. The format allows four options, so a larger cycle is
//!   asked in steps: three edges and "another edge", which asks again with the rest. The question
//!   is not repeated while it is open; it is asked there also when that issue is a foreign
//!   contribution, once it was approved (an exception to spec 5.3).
//! * After the answer Gitoodo removes the chosen edge itself: a line in the description by
//!   editing it, a forge dependency through the forge, a line in a person's comment by passing
//!   over it from then on ([`dep_graph::skip_note`]).
//!
//! The question carries the edges of its options in a hidden marker ([`Step`]), so the answer
//! takes out the edge that was offered, even after the cycle changed.

use super::Target;
use super::catalog;
use super::config::Config;
use super::cycle_texts::{Texts, fill, texts};
use super::dep_graph::{self, Edge, Node, Origin, Parts};
use super::dependencies::{self, Key};
use super::intake::{self, Intake};
use crate::answer::{Answer, parse_marker_answer, parse_plain_answer};
use crate::forge::ForgeError;
use crate::forge::maintenance::ManagedIssue;
use crate::forge_language::Locale;
use crate::model::{Comment, Issue, IssueEdit, IssueKind, Repo};
use crate::question::{BlockKind, QuestionBlock, parse_questions};
use crate::question_render::{AskOption, AskQuestion, AskSpec, render_in};
use std::collections::{BTreeMap, BTreeSet};

/// The id of a cycle question: this and its count on the issue.
const ID: &str = "dep-cycle-";
/// The hidden marker of a question's step: `<!-- gitoodo:dep-cycle step=1 shown=a>b,c>d rest=… -->`.
const STEP: &str = "<!-- gitoodo:dep-cycle ";
/// The hidden marker of the note after an answer was carried out.
const DONE: &str = "<!-- gitoodo:dep-cycle-done ";
/// The hidden marker of the note on a parent whose wait for a part does not count.
const PART: &str = "<!-- gitoodo:cycle-part ";
/// The options of one question at most (`docs/question-format.md`).
pub const MAX_OPTIONS: usize = 4;

/// One edge: (the issue that waits, the issue it waits for).
pub type Pair = (Key, Key);

fn token(key: &Key) -> String {
    format!("{}#{}", key.0, key.1)
}

fn parse_key(text: &str) -> Option<Key> {
    let (name, number) = text.rsplit_once('#')?;
    (!name.is_empty()).then_some(())?;
    Some((name.to_owned(), number.parse().ok()?))
}

fn pair_token((from, to): &Pair) -> String {
    format!("{}>{}", token(from), token(to))
}

fn parse_pair(text: &str) -> Option<Pair> {
    let (from, to) = text.split_once('>')?;
    Some((parse_key(from)?, parse_key(to)?))
}

/// One step of a cycle question: the edges it offers and the ones a later step offers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Step {
    /// 1 for the first question of a cycle.
    pub number: usize,
    pub shown: Vec<Pair>,
    pub rest: Vec<Pair>,
}

impl Step {
    /// Step `number` over `edges`: all of them when they fit the options, else the first three
    /// and "another edge" for the rest.
    #[must_use]
    pub fn of(number: usize, edges: &[Pair]) -> Self {
        let shown = if edges.len() <= MAX_OPTIONS {
            edges.len()
        } else {
            MAX_OPTIONS - 1
        };
        Self {
            number,
            shown: edges[..shown].to_vec(),
            rest: edges[shown..].to_vec(),
        }
    }

    fn marker(&self) -> String {
        let list = |pairs: &[Pair]| pairs.iter().map(pair_token).collect::<Vec<_>>().join(",");
        format!(
            "{STEP}step={} shown={} rest={} -->",
            self.number,
            list(&self.shown),
            list(&self.rest)
        )
    }

    fn parse(body: &str) -> Option<Self> {
        let line = body
            .lines()
            .find_map(|l| l.trim().strip_prefix(STEP)?.strip_suffix("-->"))?;
        let mut step = Self {
            number: 0,
            shown: Vec::new(),
            rest: Vec::new(),
        };
        for part in line.split_whitespace() {
            let (name, value) = part.split_once('=')?;
            let pairs = || -> Option<Vec<Pair>> {
                value
                    .split(',')
                    .filter(|t| !t.is_empty())
                    .map(parse_pair)
                    .collect()
            };
            match name {
                "step" => step.number = value.parse().ok()?,
                "shown" => step.shown = pairs()?,
                "rest" => step.rest = pairs()?,
                _ => {}
            }
        }
        (step.number > 0 && !step.shown.is_empty()).then_some(step)
    }
}

/// What the cycle question on an issue asks for now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Ask {
    /// No question yet, or the last one was carried out: ask the first step; `count` questions
    /// were asked before.
    New { count: usize },
    /// The question waits for its answer: nothing is asked again.
    Open,
    /// The person `login` chose to take out `edge` (question `id`).
    Remove {
        id: String,
        edge: Pair,
        login: String,
    },
    /// The person asked for the other edges: ask `step` next.
    Next { count: usize, step: Step },
    /// An answer that is no option (own text, a request to explain): ask again from the start.
    Again { count: usize },
}

/// Reads the cycle questions of an issue's `comments`: only questions Gitoodo asked (`ours`) and
/// answers of trusted people count.
#[must_use]
pub fn state(
    comments: &[Comment],
    ours: &dyn Fn(&str) -> bool,
    trusted: &dyn Fn(&str) -> bool,
) -> Ask {
    let mut count = 0;
    let mut latest: Option<(usize, QuestionBlock, Step)> = None;
    let mut done: BTreeSet<String> = BTreeSet::new();
    for (index, comment) in comments.iter().enumerate() {
        if !ours(&comment.author) {
            continue;
        }
        for line in comment.body.lines() {
            if let Some(id) = line
                .trim()
                .strip_prefix(DONE)
                .and_then(|rest| rest.strip_suffix("-->"))
                .and_then(|rest| rest.trim().strip_prefix("id="))
            {
                done.insert(id.trim().to_owned());
            }
        }
        for block in parse_questions(&comment.body) {
            if block.id.starts_with(ID) {
                count += 1;
                if let Some(step) = Step::parse(&comment.body) {
                    latest = Some((index, block, step));
                }
            }
        }
    }
    let Some((index, block, step)) = latest.filter(|(_, b, _)| !done.contains(&b.id)) else {
        return Ask::New { count };
    };
    let reply = comments[index + 1..]
        .iter()
        .filter(|c| trusted(&c.author) && !crate::authorship::is_automated(&c.body))
        .find_map(|c| {
            let answers = match parse_marker_answer(&c.body) {
                Some((id, answers)) => (id == block.id).then_some(answers),
                None => parse_plain_answer(&c.body, &block),
            }?;
            Some((c.author.clone(), answers))
        });
    let Some((login, answers)) = reply else {
        return Ask::Open;
    };
    let chosen = answers.iter().find_map(|a| match a {
        Answer::Choice { number: 1, keys } if keys.len() == 1 => {
            let key = keys[0].to_ascii_lowercase();
            let mut chars = key.chars();
            let first = chars.next().filter(|_| chars.next().is_none())?;
            ('a'..='d').position(|k| k == first)
        }
        _ => None,
    });
    match chosen {
        Some(at) if at < step.shown.len() => Ask::Remove {
            id: block.id,
            edge: step.shown[at].clone(),
            login,
        },
        Some(at) if at == step.shown.len() && !step.rest.is_empty() => Ask::Next {
            count,
            step: Step::of(step.number + 1, &step.rest),
        },
        _ => Ask::Again { count },
    }
}

/// The edges of `cycle` as pairs, in its order.
#[must_use]
pub fn pairs(cycle: &[Edge]) -> Vec<Pair> {
    cycle
        .iter()
        .map(|e| (e.from.clone(), e.to.clone()))
        .collect()
}

fn origin_name(t: &Texts, origin: Origin) -> &'static str {
    match origin {
        Origin::Body => t.origin_body,
        Origin::Comment => t.origin_comment,
        Origin::Forge => t.origin_forge,
        Origin::Part => t.origin_part,
    }
}

/// An issue as the texts name it after their `#`: its number in `repo` (a cycle runs through the
/// repository's own open issues), else `owner/name#12`.
fn shown(key: &Key, repo: &Repo) -> String {
    if key.0 == repo.full_name {
        key.1.to_string()
    } else {
        token(key)
    }
}

/// The question of `step` about `cycle` (its edges with their origins), the `count`-th cycle
/// question of the issue, to `to`, in `locale`. Never recommends an option: which dependency is
/// wrong is the person's call.
#[must_use]
pub fn spec(
    count: usize,
    to: String,
    step: &Step,
    cycle: &[Edge],
    repo: &Repo,
    locale: Locale,
) -> AskSpec {
    let t = texts(locale);
    let issues: Vec<String> = cycle
        .iter()
        .map(|e| format!("#{}", shown(&e.from, repo)))
        .collect();
    let edges: Vec<String> = cycle
        .iter()
        .map(|e| {
            let origins: Vec<&str> = e.origins.iter().map(|o| origin_name(t, *o)).collect();
            fill(
                t.edge,
                &[
                    ("from", &shown(&e.from, repo)),
                    ("to", &shown(&e.to, repo)),
                    ("origins", &origins.join(", ")),
                ],
            )
        })
        .collect();
    let after = if step.number == 1 {
        t.after.to_owned()
    } else {
        fill(t.after_step, &[("step", &step.number.to_string())])
    };
    let origins_of = |pair: &Pair| {
        cycle
            .iter()
            .find(|e| e.from == pair.0 && e.to == pair.1)
            .map(|e| e.origins.clone())
            .unwrap_or_default()
    };
    let mut options: Vec<AskOption> = step
        .shown
        .iter()
        .map(|pair| {
            let from = shown(&pair.0, repo);
            let does: Vec<String> = origins_of(pair)
                .into_iter()
                .map(|o| {
                    let text = match o {
                        Origin::Body => t.does_body,
                        Origin::Comment => t.does_comment,
                        Origin::Forge => t.does_forge,
                        Origin::Part => t.does_part,
                    };
                    fill(text, &[("from", &from)])
                })
                .collect();
            AskOption {
                label: fill(t.option, &[("from", &from), ("to", &shown(&pair.1, repo))]),
                consequence: (!does.is_empty()).then(|| does.join(t.does_sep)),
            }
        })
        .collect();
    if !step.rest.is_empty() {
        options.push(AskOption {
            label: t.more.to_owned(),
            consequence: Some(t.more_does.to_owned()),
        });
    }
    AskSpec {
        id: format!("{ID}{}", count + 1),
        to,
        name: None,
        context: vec![
            fill(
                t.circle,
                &[("issues", &super::note_texts::list(locale, &issues))],
            ),
            format!("{} {}", t.edges, edges.join(t.edge_sep)),
            after,
        ],
        deadline: None,
        questions: vec![AskQuestion {
            text: t.question.to_owned(),
            kind: "single".into(),
            options,
            recommendation: None,
        }],
    }
}

/// The comment that asks `spec` with the edges of `step` in its hidden marker.
///
/// # Errors
/// The spec breaks the question format.
pub fn question(spec: &AskSpec, step: &Step, locale: Locale) -> Result<String, String> {
    Ok(format!(
        "{}{}\n",
        render_in(spec, BlockKind::Clarification, locale)?,
        step.marker()
    ))
}

/// What the classifier reads of one repository for its cycles: the open issues, their comments
/// and the graph between them.
struct Read {
    issues: BTreeMap<u64, Issue>,
    comments: BTreeMap<u64, Vec<Comment>>,
    graph: BTreeMap<Key, Node>,
}

async fn read(target: &Target, issues: &[ManagedIssue], parts: &Parts) -> Read {
    let adapter = target.adapter.as_ref();
    let repo = &target.repo;
    let mut read = Read {
        issues: BTreeMap::new(),
        comments: BTreeMap::new(),
        graph: BTreeMap::new(),
    };
    for item in issues
        .iter()
        .filter(|m| m.issue.open && m.issue.kind == IssueKind::Issue)
    {
        let issue = &item.issue;
        let comments = if issue.comments > 0 {
            crate::forge::comment_cache::comments_of(adapter, repo, issue).await
        } else {
            Ok(Vec::new())
        };
        // An issue that cannot be read stays out of the graph: no cycle is found through it.
        let Ok(comments) = comments else { continue };
        let Ok(deps) = dep_graph::read(adapter, repo, issue, &comments, parts).await else {
            continue;
        };
        read.graph.insert(
            (repo.full_name.clone(), issue.number),
            Node { open: true, deps },
        );
        read.comments.insert(issue.number, comments);
        read.issues.insert(issue.number, issue.clone());
    }
    read
}

/// Settles and asks about the dependency cycles of `target`'s open `issues` (`parts`: the open
/// parts of each split parent). The questions share the intake's budget per run. Returns the
/// (parent, part) pairs whose wait does not count.
///
/// # Errors
/// A [`ForgeError`] of a write.
pub(super) async fn settle(
    target: &Target,
    config: &Config,
    intake: &mut Intake,
    issues: &[ManagedIssue],
    parts: &Parts,
    hold: &super::hygiene::Hold<'_>,
) -> Result<Vec<(u64, u64)>, ForgeError> {
    let mut read = read(target, issues, parts).await;
    let mut settled = Vec::new();
    let split = dep_graph::settle_parts(&mut read.graph);
    let cycles = dep_graph::cycles(&read.graph);
    if split.is_empty() && cycles.is_empty() {
        return Ok(settled);
    }
    // Read without the writer's gate, written under it (#2316): an issue another writer changed
    // since the read waits for the next pass.
    let guard = hold.take().await;
    for (parent, part) in split {
        if hold.overtaken(&guard, parent.1) {
            continue;
        }
        note_part(target, config, &read, parent.1, &part).await?;
        hold.wrote(&guard, parent.1);
        settled.push((parent.1, part.1));
    }
    let bot = intake.bot.clone();
    let ours = |login: &str| super::wrote_as_gitoodo(login, &bot, &target.writers);
    let mut asked: BTreeSet<u64> = BTreeSet::new();
    for cycle in cycles {
        let anchor = cycle[0].from.1;
        // One question at a time per issue, also where two cycles share their smallest issue.
        if !asked.insert(anchor) {
            continue;
        }
        if hold.overtaken(&guard, anchor) {
            continue;
        }
        let Some(issue) = read.issues.get(&anchor) else {
            continue;
        };
        // An issue still in the intake gets its approval first (spec 5.3); the cycle question
        // follows once it was let through, also on a foreign contribution.
        if !config
            .profile
            .labels(&issue.labels)
            .iter()
            .any(|l| catalog::is_status(l))
        {
            continue;
        }
        let comments = read.comments.get(&anchor).cloned().unwrap_or_default();
        let set = intake
            .trusted_among(target, config, comments.iter().map(|c| c.author.as_str()))
            .await;
        let trusted = |login: &str| set.contains(&login.to_ascii_lowercase());
        let locale = intake::locale_for(config, target, issue);
        let step = match state(&comments, &ours, &trusted) {
            Ask::Open => continue,
            Ask::Remove { id, edge, login } => {
                // The edge's own issue may have a description edited since the read.
                let here = (edge.0.0 == target.repo.full_name).then_some(edge.0.1);
                if here.is_some_and(|from| hold.overtaken(&guard, from)) {
                    continue;
                }
                remove(target, config, &read, &edge, (&login, anchor)).await?;
                for number in here.into_iter().chain([anchor]) {
                    hold.wrote(&guard, number);
                }
                let t = texts(locale);
                let text = fill(
                    t.done,
                    &[
                        ("login", &login),
                        ("from", &shown(&edge.0, &target.repo)),
                        ("to", &shown(&edge.1, &target.repo)),
                    ],
                );
                post(
                    target,
                    anchor,
                    &crate::authorship::mark(&format!("{text}\n\n{DONE}id={id} -->")),
                )
                .await?;
                intake::log_intake_answer(
                    &intake::log_key(target, anchor),
                    &id,
                    &pair_token(&edge),
                    Some("dependency_removed"),
                );
                continue;
            }
            Ask::New { count } | Ask::Again { count } => (count, Step::of(1, &pairs(&cycle))),
            Ask::Next { count, step } => {
                // Only the edges still in the cycle; none left starts over.
                let now = pairs(&cycle);
                let rest: Vec<Pair> = step
                    .shown
                    .iter()
                    .chain(&step.rest)
                    .filter(|p| now.contains(p))
                    .cloned()
                    .collect();
                if rest.is_empty() {
                    (count, Step::of(1, &now))
                } else {
                    (count, Step::of(step.number, &rest))
                }
            }
        };
        let (count, step) = step;
        if !intake.take_post() {
            continue;
        }
        let to = intake::addressee(target, &bot);
        let spec = spec(count, to, &step, &cycle, &target.repo, locale);
        let body = question(&spec, &step, locale).map_err(ForgeError::Decode)?;
        let posted = post(target, anchor, &body).await;
        intake::log_posted(
            &intake::log_key(target, anchor),
            &spec.id,
            BlockKind::Clarification.as_str(),
            posted.as_ref().err(),
        );
        posted?;
        hold.wrote(&guard, anchor);
        tracing::info!(
            event = "orchestrator.cycle_asked",
            repo = %target.repo.full_name,
            issue = anchor,
            edges = %pairs(&cycle).iter().map(pair_token).collect::<Vec<_>>().join(" "),
            step = step.number,
            "dependency cycle asked about"
        );
    }
    Ok(settled)
}

async fn post(target: &Target, number: u64, body: &str) -> Result<(), ForgeError> {
    target
        .adapter
        .post_comment(&target.repo, number, IssueKind::Issue, body)
        .await
        .map(|_| ())
}

/// Notes on `parent` once that its wait for `part` does not count, and logs it.
async fn note_part(
    target: &Target,
    config: &Config,
    read: &Read,
    parent: u64,
    part: &Key,
) -> Result<(), ForgeError> {
    let marker = format!("{PART}{} -->", token(part));
    let comments = read.comments.get(&parent).map_or(&[][..], Vec::as_slice);
    if comments.iter().any(|c| c.body.contains(&marker)) {
        return Ok(());
    }
    let Some(issue) = read.issues.get(&parent) else {
        return Ok(());
    };
    let locale = intake::locale_for(config, target, issue);
    let text = fill(
        texts(locale).part_ignored,
        &[("part", &shown(part, &target.repo))],
    );
    post(
        target,
        parent,
        &crate::authorship::mark(&format!("{text}\n\n{marker}")),
    )
    .await?;
    tracing::info!(
        event = "orchestrator.cycle_part_ignored",
        repo = %target.repo.full_name,
        issue = parent,
        part = %token(part),
        "a part that waits for its parent no longer holds the parent back"
    );
    Ok(())
}

/// Takes `edge` out where it comes from now: the waiting issue's description, the forge's
/// dependency, a person's comment (passed over from now on). An edge already gone changes
/// nothing; the split's own edge goes by itself once no person declares it as well.
/// `answer`: who chose the edge and the issue the question was on.
async fn remove(
    target: &Target,
    config: &Config,
    read: &Read,
    (from, to): &Pair,
    (login, anchor): (&str, u64),
) -> Result<(), ForgeError> {
    let origins = read
        .graph
        .get(from)
        .map(|n| n.deps.origins(to))
        .unwrap_or_default();
    let Some(issue) = read.issues.get(&from.1) else {
        return Ok(());
    };
    for origin in &origins {
        match origin {
            Origin::Body => {
                if let Some(body) = dependencies::without(&issue.body, &target.repo, to) {
                    let edit = IssueEdit {
                        title: None,
                        body: Some(body),
                    };
                    target
                        .adapter
                        .update_issue(&target.repo, from.1, IssueKind::Issue, &edit)
                        .await?;
                }
            }
            Origin::Forge => {
                target
                    .adapter
                    .remove_issue_blocker(&target.repo, from.1, to)
                    .await?;
            }
            Origin::Comment => {
                let locale = intake::locale_for(config, target, issue);
                let text = fill(
                    texts(locale).skipped,
                    &[
                        ("to", &shown(to, &target.repo)),
                        ("login", login),
                        ("anchor", &anchor.to_string()),
                    ],
                );
                post(
                    target,
                    from.1,
                    &crate::authorship::mark(&format!("{text}\n\n{}", dep_graph::skip_note(to))),
                )
                .await?;
            }
            Origin::Part => {}
        }
    }
    tracing::info!(
        event = "orchestrator.cycle_edge_removed",
        repo = %target.repo.full_name,
        issue = from.1,
        waits_for = %token(to),
        origins = ?origins,
        "dependency of a cycle removed after a person's answer"
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::question::QuestionKind;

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

    fn pair(a: u64, b: u64) -> Pair {
        (key(a), key(b))
    }

    fn edge(a: u64, b: u64, origins: &[Origin]) -> Edge {
        Edge {
            from: key(a),
            to: key(b),
            origins: origins.iter().copied().collect(),
        }
    }

    fn said(author: &str, body: &str) -> Comment {
        Comment {
            id: 1,
            author: author.into(),
            body: body.into(),
            created_at: time::OffsetDateTime::UNIX_EPOCH,
            html_url: String::new(),
        }
    }

    fn cycle() -> Vec<Edge> {
        vec![
            edge(1, 2, &[Origin::Body]),
            edge(2, 3, &[Origin::Comment, Origin::Forge]),
            edge(3, 1, &[Origin::Body, Origin::Part]),
        ]
    }

    #[test]
    fn a_step_shows_at_most_four_options_and_keeps_the_rest() {
        let edges: Vec<Pair> = (1..=6).map(|n| pair(n, n % 6 + 1)).collect();
        let first = Step::of(1, &edges);
        assert_eq!(first.shown, edges[..3]);
        assert_eq!(first.rest, edges[3..]);
        let last = Step::of(2, &first.rest);
        assert_eq!(last.shown, edges[3..]);
        assert!(last.rest.is_empty());
        assert_eq!(Step::of(1, &edges[..4]).shown.len(), 4);
        assert_eq!(Step::parse(&first.marker()), Some(first));
    }

    /// The question names every edge with its origins, offers each edge of its step with what
    /// taking it out does, recommends nothing, and keeps the format in every forge language.
    #[test]
    fn the_question_names_the_edges_in_every_language() {
        let step = Step::of(1, &pairs(&cycle()));
        let spec = spec(0, "human".into(), &step, &cycle(), &repo(), Locale::En);
        assert_eq!(spec.id, "dep-cycle-1");
        assert_eq!(
            spec.context[1],
            "Edges: #1 waits for #2 (line in the description); #2 waits for #3 (comment, forge); \
             #3 waits for #1 (line in the description, part)"
        );
        let consequences: Vec<&str> = spec.questions[0]
            .options
            .iter()
            .filter_map(|o| o.consequence.as_deref())
            .collect();
        assert_eq!(
            consequences,
            [
                "Gitoodo removes the line from the description of #1",
                "Gitoodo passes over the comment line on #2; Gitoodo removes the dependency on \
                 the forge",
                "Gitoodo removes the line from the description of #3; the wait for the part then \
                 no longer counts",
            ]
        );
        for locale in Locale::ALL {
            let spec = super::spec(2, "human".into(), &step, &cycle(), &repo(), locale);
            let body = question(&spec, &step, locale).unwrap();
            let blocks = parse_questions(&body);
            assert_eq!(blocks.len(), 1, "{locale:?}");
            let block = &blocks[0];
            assert_eq!(block.id, "dep-cycle-3");
            assert_eq!(block.kind, BlockKind::Clarification);
            assert_eq!(block.questions[0].kind, QuestionKind::Single);
            assert_eq!(block.questions[0].options.as_ref().unwrap().len(), 3);
            assert!(block.questions[0].recommended.is_empty());
            assert!(
                block
                    .context
                    .iter()
                    .any(|c| c.contains("#2") && c.contains("#3"))
            );
            assert_eq!(Step::parse(&body), Some(step.clone()), "{locale:?}");
            assert!(crate::authorship::is_automated(&body));
        }
    }

    #[test]
    fn the_answer_decides_what_happens_next() {
        let edges: Vec<Pair> = (1..=5).map(|n| pair(n, n % 5 + 1)).collect();
        let step = Step::of(1, &edges);
        let edges5: Vec<Edge> = edges
            .iter()
            .map(|(a, b)| edge(a.1, b.1, &[Origin::Body]))
            .collect();
        let spec = spec(0, "human".into(), &step, &edges5, &repo(), Locale::De);
        let asked = said("bot", &question(&spec, &step, Locale::De).unwrap());
        let ours = |login: &str| login == "bot";
        let trusted = |login: &str| login == "human";
        assert_eq!(
            state(&[], &ours, &trusted),
            Ask::New { count: 0 },
            "nothing asked yet"
        );
        assert_eq!(
            state(std::slice::from_ref(&asked), &ours, &trusted),
            Ask::Open
        );
        let with = |reply: Comment| state(&[asked.clone(), reply], &ours, &trusted);
        assert_eq!(with(said("stranger", "1a")), Ask::Open, "untrusted");
        assert_eq!(
            with(said("human", "1b")),
            Ask::Remove {
                id: "dep-cycle-1".into(),
                edge: pair(2, 3),
                login: "human".into()
            }
        );
        assert_eq!(
            with(said("human", "1d")),
            Ask::Next {
                count: 1,
                step: Step::of(2, &edges[3..])
            }
        );
        assert_eq!(
            with(said("human", "1 other \"Drop all of them\"")),
            Ask::Again { count: 1 }
        );
        // A question someone else posted is not Gitoodo's.
        let mut fake = asked.clone();
        fake.author = "stranger".into();
        assert_eq!(state(&[fake], &ours, &trusted), Ask::New { count: 0 });
        // Carried out: the next question is a new one.
        let done = said("bot", &format!("Done.\n\n{DONE}id=dep-cycle-1 -->"));
        assert_eq!(
            state(&[asked.clone(), said("human", "1a"), done], &ours, &trusted),
            Ask::New { count: 1 }
        );
    }
}
