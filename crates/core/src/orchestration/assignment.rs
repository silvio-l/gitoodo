//! Release assignment rules (release management rules 4, 5 and 6, #1143).
//!
//! Every repository has an ordered list of [`AssignmentRule`]s in the app's configuration
//! (`RepoConfig::release_rules`, never in the repository). A rule has [`Condition`]s on an
//! issue's attributes, combined with [`Combine::All`] or [`Combine::Any`], a [`Target`] (the next
//! release, a named release or the release of the issue's parent) and an [`Effect`]: it assigns
//! or only suggests.
//!
//! - **Attributes** ([`Condition::attribute`]): `label` (`value` = a label name, compared without
//!   regard to case, under its configured or its catalog name), `state` (`open` or `closed`),
//!   `author` (a login), `origin` (`follow_up`: a worker follow-up, by its marker, or a body that
//!   names its parent as "Follow-up of #n", "Follow-up from #n" or "Folge von #n";
//!   `follow_up_in_release`: and that parent is in a release), `age` (days since
//!   the issue was opened, `at_least`/`at_most`), `priority` (`value` `p0`…`p9`, or
//!   `at_least`/`at_most` on the level, 0 is the most urgent) and `issue_type` (the forge's
//!   native type: GitHub's organisation types, GitLab's `issue`/`incident`/`task`; Forgejo/Gitea
//!   has none).
//! - **Which issues**: issues (never pull requests) in no milestone at all and without
//!   `release:next`. A rule acts on open issues; closed ones only when it has a `state`
//!   condition. The first enabled rule that matches decides; later rules do not see the issue.
//! - **Assign** writes the release: the milestone of a release with a version, or `release:next`
//!   while the next release has none yet (spec rule 2). **Suggest** keeps a [`Suggestion`] in the
//!   app's state; approving writes like an assigning rule, dismissing counts as a removal by
//!   hand.
//! - **A removal by hand sticks** (spec rule 6): every pass remembers where each issue was
//!   ([`RepoMemory::members`]); an issue that left a release since the last pass without
//!   Gitoodo taking it out was removed by a person (in the app or on the forge), and a
//!   [`Removal`] keyed by repository, issue and release keeps every rule from putting it back
//!   into that release. A removal from `release:next` also holds for the milestone that later
//!   takes over the next release; removals of closed or deleted milestones are dropped.
//! - **Evaluation** runs in the hygiene pass ([`apply`]) with release planning or the milestone rule on on every poll, writes at
//!   most [`MAX_WRITES_PER_RUN`] releases per repository and pass, and is idempotent: an issue
//!   in a release is never touched again.
//! - **Dependencies** (#1824, [`super::release_deps`]): after the rules, the open dependencies
//!   of every issue in an open release join that release; a removal by hand sticks here too.
//!   One in a later release is pulled forward only when a pass of Gitoodo put it there
//!   ([`RepoMemory::placed`]); one a person put into a later release (in the app or on the
//!   forge) stays where they put it (#2061). These writes share the [`MAX_WRITES_PER_RUN`].
//! - **Templates** ([`Template`]): follow-ups join their parent's release, urgent issues
//!   (`priority:p0`) join the next release, bugs join the next release. A repository without its
//!   own list uses [`default_rules`]: the first, and with release planning on the second, which
//!   is exactly the earlier fixed behaviour.
//! - **Validation** ([`validate`], [`check_releases`]) refuses an empty condition list, an
//!   unknown attribute, a value an attribute cannot use and a named release that does not exist.
//!   A stored rule that became invalid is skipped with a notice, never a crash.
//!
//! The memory lives in `release-rules.json` in the state folder; it holds issue numbers, rule
//! ids and release titles, never a token.

use super::catalog;
use super::config::Profile;
use crate::answer::{AnswerError, find_repo};
use crate::forge::maintenance::{ManagedIssue, Milestone};
use crate::forge::release::is_release_title;
use crate::forge::{ForgeAdapter, ForgeError};
use crate::model::{IssueKind, Repo};
use crate::sync::SnapshotError;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use time::OffsetDateTime;

/// Most rules per repository.
pub const MAX_RULES: usize = 50;
/// Most conditions per rule.
pub const MAX_CONDITIONS: usize = 20;
/// Longest id, name, value or release title.
pub const MAX_TEXT_CHARS: usize = 200;
/// Releases the rules write per repository and pass; the rest follows on the next passes.
pub const MAX_WRITES_PER_RUN: usize = 10;
/// The memory of removals, suggestions and members in the state folder.
pub const STATE_FILE: &str = "release-rules.json";
/// The attributes a condition can look at.
pub const ATTRIBUTES: [&str; 7] = [
    "label",
    "state",
    "author",
    "origin",
    "age",
    "priority",
    "issue_type",
];

// ---------------------------------------------------------------------------------------------
// Model
// ---------------------------------------------------------------------------------------------

/// How the conditions of a rule combine.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Combine {
    /// Every condition holds.
    #[default]
    All,
    /// At least one condition holds.
    Any,
}

/// Which release a rule puts an issue into.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Target {
    /// The next release: its milestone, or `release:next` while it has no version.
    Next,
    /// The release the issue's parent is in (an open release milestone or the next release).
    Parent,
    /// The open release milestone with this title.
    Named { title: String },
}

/// What a matching rule does.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Effect {
    /// Writes the release on the forge.
    Assign,
    /// Keeps a suggestion the maintainer approves or dismisses in the app.
    Suggest,
}

/// One condition. The attribute is a word, not a closed type, so a config with an attribute
/// this version does not know still loads; [`validate`] names it and the rule is skipped.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Condition {
    /// One of [`ATTRIBUTES`].
    pub attribute: String,
    /// Label, state, author, origin, priority (`p1`) or issue type.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub value: Option<String>,
    /// Lower bound for `age` (days) and `priority` (level).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub at_least: Option<u32>,
    /// Upper bound for `age` (days) and `priority` (level).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub at_most: Option<u32>,
}

impl Condition {
    fn of(attribute: &str, value: &str) -> Self {
        Self {
            attribute: attribute.to_owned(),
            value: Some(value.to_owned()),
            ..Self::default()
        }
    }
}

/// A ready-made rule.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Template {
    /// Follow-ups join their parent's release (assigns).
    FollowUps,
    /// Urgent issues (`priority:p0`) join the next release (assigns).
    Urgent,
    /// Bugs (labels `bug`, `kind/bug`, … or the native type `Bug`) join the next release
    /// (suggests, so nothing lands without a look).
    Bugs,
}

impl Template {
    pub const ALL: [Self; 3] = [Self::FollowUps, Self::Urgent, Self::Bugs];

    /// English name for the terminal and the logs. The app names a rule of this template by the
    /// template (in its language) while the rule's name is empty or this one.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::FollowUps => "Follow-ups join their parent's release",
            Self::Urgent => "Urgent issues join the next release",
            Self::Bugs => "Bugs join the next release",
        }
    }

    /// The template as a rule; its id is the template's name.
    #[must_use]
    pub fn rule(self) -> AssignmentRule {
        let (id, combine, conditions, target, effect) = match self {
            Self::FollowUps => (
                "follow_ups",
                Combine::All,
                vec![Condition::of("origin", "follow_up_in_release")],
                Target::Parent,
                Effect::Assign,
            ),
            Self::Urgent => (
                "urgent",
                Combine::All,
                vec![Condition {
                    attribute: "priority".into(),
                    at_most: Some(0),
                    ..Condition::default()
                }],
                Target::Next,
                Effect::Assign,
            ),
            Self::Bugs => (
                "bugs",
                Combine::Any,
                BUG_LABELS
                    .iter()
                    .map(|l| Condition::of("label", l))
                    .chain(std::iter::once(Condition::of("issue_type", "Bug")))
                    .collect(),
                Target::Next,
                Effect::Suggest,
            ),
        };
        AssignmentRule {
            id: id.into(),
            name: self.name().into(),
            enabled: true,
            combine,
            conditions,
            target,
            effect,
            template: Some(self),
        }
    }
}

/// Bug labels of the common conventions (the version presets' words and prefixes).
const BUG_LABELS: [&str; 7] = [
    "bug",
    "type:bug",
    "type::bug",
    "type/bug",
    "typ:bug",
    "kind/bug",
    "kind:bug",
];

/// One rule of a repository.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AssignmentRule {
    /// Stable within the repository; suggestions and logs name it.
    pub id: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub name: String,
    #[serde(default = "yes", skip_serializing_if = "is_yes")]
    pub enabled: bool,
    #[serde(default)]
    pub combine: Combine,
    #[serde(default)]
    pub conditions: Vec<Condition>,
    pub target: Target,
    pub effect: Effect,
    /// The template the rule was adopted from, if any.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub template: Option<Template>,
}

const fn yes() -> bool {
    true
}

#[expect(
    clippy::trivially_copy_pass_by_ref,
    reason = "serde's skip_serializing_if"
)]
const fn is_yes(value: &bool) -> bool {
    *value
}

/// The rules of a repository without its own list: follow-ups join their parent's release, and
/// with release planning on urgent issues join the next release. This reproduces the earlier
/// fixed behaviour (the hygiene's follow-up assignment and the `priority:p0` release scope), so
/// existing configs change nothing by not naming rules.
#[must_use]
pub fn default_rules(releases: bool) -> Vec<AssignmentRule> {
    let mut rules = vec![Template::FollowUps.rule()];
    if releases {
        rules.push(Template::Urgent.rule());
    }
    rules
}

/// Every template as a rule, for the settings to offer.
#[must_use]
pub fn templates() -> Vec<AssignmentRule> {
    Template::ALL.iter().map(|t| t.rule()).collect()
}

// ---------------------------------------------------------------------------------------------
// Validation
// ---------------------------------------------------------------------------------------------

/// Why a rule list was refused or a rule is skipped. `field` names the place (`rules[1].id`,
/// `rules[0].conditions[2].attribute`, `rules[3].target.title`); `code` is stable for the app's
/// texts.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RuleProblem {
    pub field: String,
    pub code: String,
    pub message: String,
}

fn problem(field: impl Into<String>, code: &str, message: impl Into<String>) -> RuleProblem {
    RuleProblem {
        field: field.into(),
        code: code.to_owned(),
        message: message.into(),
    }
}

/// A condition as the evaluation reads it.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Test {
    Label(String),
    Open(bool),
    Author(String),
    FollowUp { in_release: bool },
    Age { min: Option<u32>, max: Option<u32> },
    Priority { min: Option<u32>, max: Option<u32> },
    IssueType(String),
}

fn too_long(text: &str) -> bool {
    text.chars().count() > MAX_TEXT_CHARS
}

/// The condition as a test, or why it cannot be one (field relative to the condition).
fn parse(condition: &Condition) -> Result<Test, (&'static str, &'static str, String)> {
    let value = condition
        .value
        .as_deref()
        .map(str::trim)
        .filter(|v| !v.is_empty());
    let attribute = condition.attribute.trim().to_ascii_lowercase();
    let text = |make: fn(String) -> Test| match value {
        None => Err((
            "value",
            "missing_value",
            format!("{attribute} needs a value"),
        )),
        Some(v) if too_long(v) => Err((
            "value",
            "too_long",
            format!("the value is longer than {MAX_TEXT_CHARS} characters"),
        )),
        Some(v) => Ok(make(v.to_owned())),
    };
    let bounds = |unit: &str| {
        let (min, max) = (condition.at_least, condition.at_most);
        if min.is_none() && max.is_none() {
            return Err((
                "at_least",
                "missing_value",
                format!("{attribute} needs at_least or at_most ({unit})"),
            ));
        }
        if let (Some(a), Some(b)) = (min, max)
            && a > b
        {
            return Err((
                "at_least",
                "invalid_value",
                "at_least is above at_most".to_owned(),
            ));
        }
        Ok((min, max))
    };
    match attribute.as_str() {
        "label" => text(Test::Label),
        "author" => text(Test::Author),
        "issue_type" => text(Test::IssueType),
        "state" => match value.map(str::to_ascii_lowercase).as_deref() {
            Some("open") => Ok(Test::Open(true)),
            Some("closed") => Ok(Test::Open(false)),
            None => Err((
                "value",
                "missing_value",
                "state needs open or closed".into(),
            )),
            Some(_) => Err(("value", "invalid_value", "state is open or closed".into())),
        },
        "origin" => match value.map(str::to_ascii_lowercase).as_deref() {
            Some("follow_up") => Ok(Test::FollowUp { in_release: false }),
            Some("follow_up_in_release") => Ok(Test::FollowUp { in_release: true }),
            None => Err((
                "value",
                "missing_value",
                "origin needs follow_up or follow_up_in_release".into(),
            )),
            Some(_) => Err((
                "value",
                "invalid_value",
                "origin is follow_up or follow_up_in_release".into(),
            )),
        },
        "age" => bounds("days").map(|(min, max)| Test::Age { min, max }),
        "priority" => {
            if let Some(v) = value {
                let level = v
                    .strip_prefix(['p', 'P'])
                    .and_then(|n| n.parse::<u32>().ok())
                    .filter(|n| *n <= 9);
                return level.map_or_else(
                    || Err(("value", "invalid_value", "priority is p0 to p9".to_owned())),
                    |n| {
                        Ok(Test::Priority {
                            min: Some(n),
                            max: Some(n),
                        })
                    },
                );
            }
            bounds("level, 0 is the most urgent").map(|(min, max)| Test::Priority { min, max })
        }
        "" => Err((
            "attribute",
            "missing_attribute",
            "the attribute is empty".into(),
        )),
        _ => Err((
            "attribute",
            "unknown_attribute",
            format!(
                "unknown attribute {attribute}; known are {}",
                ATTRIBUTES.join(", ")
            ),
        )),
    }
}

/// The problems of one rule at position `index`.
fn rule_problems(index: usize, rule: &AssignmentRule) -> Vec<RuleProblem> {
    let at = |field: &str| format!("rules[{index}].{field}");
    let mut problems = Vec::new();
    let id = rule.id.trim();
    if id.is_empty() {
        problems.push(problem(at("id"), "empty", "the rule has no id"));
    } else if too_long(id) {
        problems.push(problem(
            at("id"),
            "too_long",
            format!("the id is longer than {MAX_TEXT_CHARS} characters"),
        ));
    }
    if too_long(&rule.name) {
        problems.push(problem(
            at("name"),
            "too_long",
            format!("the name is longer than {MAX_TEXT_CHARS} characters"),
        ));
    }
    if rule.conditions.is_empty() {
        problems.push(problem(
            at("conditions"),
            "empty",
            "the rule has no condition",
        ));
    } else if rule.conditions.len() > MAX_CONDITIONS {
        problems.push(problem(
            at("conditions"),
            "too_many",
            format!("more than {MAX_CONDITIONS} conditions"),
        ));
    }
    for (c, condition) in rule.conditions.iter().enumerate() {
        if let Err((field, code, message)) = parse(condition) {
            problems.push(problem(
                at(&format!("conditions[{c}].{field}")),
                code,
                message,
            ));
        }
    }
    if let Target::Named { title } = &rule.target {
        if title.trim().is_empty() {
            problems.push(problem(
                at("target.title"),
                "empty",
                "the release has no name",
            ));
        } else if too_long(title) {
            problems.push(problem(
                at("target.title"),
                "too_long",
                format!("the name is longer than {MAX_TEXT_CHARS} characters"),
            ));
        } else if !is_release_title(title.trim()) {
            problems.push(problem(
                at("target.title"),
                "not_a_release",
                format!("{} is no version, so no release", title.trim()),
            ));
        }
    }
    problems
}

/// Every problem of `rules`; empty when they can be stored. Whether a named release exists is
/// [`check_releases`], which needs the forge's milestones.
#[must_use]
pub fn validate(rules: &[AssignmentRule]) -> Vec<RuleProblem> {
    let mut problems = Vec::new();
    if rules.len() > MAX_RULES {
        problems.push(problem(
            "rules",
            "too_many",
            format!("more than {MAX_RULES} rules"),
        ));
    }
    let mut ids = BTreeSet::new();
    for (index, rule) in rules.iter().enumerate() {
        problems.extend(rule_problems(index, rule));
        let id = rule.id.trim().to_ascii_lowercase();
        if !id.is_empty() && !ids.insert(id) {
            problems.push(problem(
                format!("rules[{index}].id"),
                "duplicate",
                format!("another rule already has the id {}", rule.id.trim()),
            ));
        }
    }
    problems
}

/// The open release milestone titled `title` (compared without regard to case).
fn named_release<'a>(milestones: &'a [Milestone], title: &str) -> Option<&'a Milestone> {
    super::release::open_releases(milestones)
        .find(|m| m.title.trim().eq_ignore_ascii_case(title.trim()))
}

/// The enabled rules whose named release is no open release milestone of `milestones`.
#[must_use]
pub fn check_releases(rules: &[AssignmentRule], milestones: &[Milestone]) -> Vec<RuleProblem> {
    rules
        .iter()
        .enumerate()
        .filter(|(_, r)| r.enabled)
        .filter_map(|(index, rule)| match &rule.target {
            Target::Named { title }
                if !title.trim().is_empty() && named_release(milestones, title).is_none() =>
            {
                Some(problem(
                    format!("rules[{index}].target.title"),
                    "unknown_release",
                    format!("there is no open release {}", title.trim()),
                ))
            }
            _ => None,
        })
        .collect()
}

// ---------------------------------------------------------------------------------------------
// Releases and places
// ---------------------------------------------------------------------------------------------

/// Where an issue is: in the next release by `release:next` (no version yet) or in a release
/// milestone.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Place {
    Next,
    Milestone { id: u64 },
}

/// The releases of one repository as one pass reads them.
pub struct Releases<'a> {
    milestones: &'a [Milestone],
    /// The next release milestone; `Err` on a tie (the findings name it), then no rule targets
    /// the next release this pass.
    next: Result<Option<&'a Milestone>, String>,
    /// Only `release:next` may be written (the milestone rule is off): the next release is the
    /// label, and a rule whose release is a milestone does not act.
    labels_only: bool,
    /// Open releases that are tagged already ([`super::published`]): no rule's target.
    published: BTreeSet<u64>,
}

impl<'a> Releases<'a> {
    #[must_use]
    pub fn new(milestones: &'a [Milestone]) -> Self {
        Self {
            milestones,
            next: super::release::next_release_milestone(milestones),
            labels_only: false,
            published: BTreeSet::new(),
        }
    }

    /// The releases when no milestone may be written (the milestone rule is off): the next
    /// release is `release:next`, milestones are only read to recognise where issues are.
    #[must_use]
    pub fn labels_only(milestones: &'a [Milestone]) -> Self {
        Self {
            milestones,
            next: Ok(None),
            labels_only: true,
            published: BTreeSet::new(),
        }
    }

    /// These releases without the `published` ones as targets (#3009); issues already in one are
    /// still recognised there.
    #[must_use]
    pub fn without_published(mut self, published: &BTreeSet<u64>) -> Self {
        self.published = published.clone();
        if !self.labels_only {
            let upcoming = super::published::upcoming(self.milestones, published);
            let milestones = self.milestones;
            self.next = super::release::next_release_milestone(&upcoming)
                .map(|next| next.and_then(|n| milestones.iter().find(|m| m.id == n.id)));
        }
        self
    }

    /// An open release that is not published: a rule may put issues into it.
    fn is_target(&self, id: u64) -> bool {
        self.is_open_release(id) && !self.published.contains(&id)
    }

    fn next_id(&self) -> Option<u64> {
        self.next.as_ref().ok().copied().flatten().map(|m| m.id)
    }

    fn is_open_release(&self, id: u64) -> bool {
        super::release::open_releases(self.milestones).any(|m| m.id == id)
    }

    /// The place of the next release, `None` on a tie.
    fn next_place(&self) -> Option<Place> {
        match &self.next {
            Ok(Some(m)) => Some(Place::Milestone { id: m.id }),
            Ok(None) => Some(Place::Next),
            Err(_) => None,
        }
    }

    /// Where `item` is: a release milestone (open or closed), else `release:next`; `None` for
    /// an issue in no release (a sprint milestone is none).
    #[must_use]
    pub fn place_of(&self, item: &ManagedIssue, profile: &Profile) -> Option<Place> {
        if let Some(id) = item.milestone
            && self
                .milestones
                .iter()
                .any(|m| m.id == id && is_release_title(&m.title))
        {
            return Some(Place::Milestone { id });
        }
        has_next_label(item, profile).then_some(Place::Next)
    }

    /// The text of a place: the milestone's title, or the configured name of `release:next`.
    #[must_use]
    pub fn title(&self, place: Place, profile: &Profile) -> String {
        match place {
            Place::Next => profile.name(catalog::RELEASE_NEXT).to_owned(),
            Place::Milestone { id } => self
                .milestones
                .iter()
                .find(|m| m.id == id)
                .map_or_else(|| format!("#{id}"), |m| m.title.clone()),
        }
    }
}

fn has_next_label(item: &ManagedIssue, profile: &Profile) -> bool {
    item.issue
        .labels
        .iter()
        .any(|l| super::release::is_next_label(profile.canonical(l)))
}

/// The parent a follow-up names in its body: the marker of a worker follow-up
/// ([`super::follow_up::MARKER`], with "Follow-up from #n" as its visible line) first, else a
/// reference written by hand ("Follow-up of #n", "Folge von #n").
#[must_use]
pub fn parent_of(body: &str) -> Option<u64> {
    super::follow_up::parent_of(body).or_else(|| {
        ["Folge von #", "Follow-up of #", "Follow-up from #"]
            .iter()
            .find_map(|prefix| {
                let (_, rest) = body.split_once(prefix)?;
                rest.chars()
                    .take_while(char::is_ascii_digit)
                    .collect::<String>()
                    .parse::<u64>()
                    .ok()
            })
    })
}

// ---------------------------------------------------------------------------------------------
// Evaluation
// ---------------------------------------------------------------------------------------------

/// What the conditions see of one issue.
struct Facts<'a> {
    item: &'a ManagedIssue,
    /// Actual and canonical label names, lower case.
    labels: BTreeSet<String>,
    priority: Option<u32>,
    parent: Option<u64>,
    /// The release the parent goes into: its open release milestone or the next release.
    parent_release: Option<Place>,
    age_days: i64,
}

fn holds(test: &Test, facts: &Facts) -> bool {
    match test {
        Test::Label(name) => facts.labels.contains(&name.to_lowercase()),
        Test::Open(open) => facts.item.issue.open == *open,
        Test::Author(login) => facts
            .item
            .issue
            .author
            .trim_start_matches('@')
            .eq_ignore_ascii_case(login.trim_start_matches('@')),
        Test::FollowUp { in_release } => {
            facts.parent.is_some() && (!in_release || facts.parent_release.is_some())
        }
        Test::Age { min, max } => {
            min.is_none_or(|m| facts.age_days >= i64::from(m))
                && max.is_none_or(|m| facts.age_days <= i64::from(m))
        }
        Test::Priority { min, max } => facts
            .priority
            .is_some_and(|p| min.is_none_or(|m| p >= m) && max.is_none_or(|m| p <= m)),
        Test::IssueType(name) => facts
            .item
            .issue_type
            .as_deref()
            .is_some_and(|t| t.trim().eq_ignore_ascii_case(name)),
    }
}

/// Whether `rule` matches; `None` when it has a problem (it is skipped).
fn matches(rule: &AssignmentRule, facts: &Facts) -> Option<bool> {
    let tests: Vec<Test> = rule
        .conditions
        .iter()
        .map(parse)
        .collect::<Result<_, _>>()
        .ok()?;
    if tests.is_empty() {
        return None;
    }
    let names_state = tests.iter().any(|t| matches!(t, Test::Open(_)));
    if !facts.item.issue.open && !names_state {
        return Some(false);
    }
    Some(match rule.combine {
        Combine::All => tests.iter().all(|t| holds(t, facts)),
        Combine::Any => tests.iter().any(|t| holds(t, facts)),
    })
}

/// One release a rule wants for an issue.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Planned {
    pub issue: u64,
    pub place: Place,
    /// Id of the rule that matched.
    pub rule: String,
    pub effect: Effect,
}

/// What the rules want in one pass.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Plan {
    /// Issue order (by number), the first matching rule per issue.
    pub planned: Vec<Planned>,
    /// Rules skipped this pass and why (an invalid rule, a named release that is gone).
    pub skipped: Vec<RuleProblem>,
}

/// What the rules want for `issues` (pure): the first enabled, valid rule that matches each
/// issue in no release, unless the release it targets is blocked by a removal by hand
/// ([`RepoMemory::blocks`]).
#[must_use]
pub fn plan(
    rules: &[AssignmentRule],
    issues: &[ManagedIssue],
    releases: &Releases,
    profile: &Profile,
    memory: &RepoMemory,
    now: OffsetDateTime,
) -> Plan {
    let mut out = Plan::default();
    // Invalid rules and named releases that do not exist are skipped, never guessed.
    let mut usable = vec![true; rules.len()];
    for (index, rule) in rules.iter().enumerate() {
        let problems = rule_problems(index, rule);
        if rule.enabled && !problems.is_empty() {
            usable[index] = false;
            out.skipped.extend(problems);
        }
    }
    let targets = super::published::upcoming(releases.milestones, &releases.published);
    for p in check_releases(rules, &targets) {
        if let Some(index) = p
            .field
            .strip_prefix("rules[")
            .and_then(|r| r.split(']').next())
            .and_then(|n| n.parse::<usize>().ok())
            && usable[index]
        {
            usable[index] = false;
            out.skipped.push(p);
        }
    }
    let by_number: BTreeMap<u64, &ManagedIssue> =
        issues.iter().map(|i| (i.issue.number, i)).collect();
    let parent_release = |parent: u64| -> Option<Place> {
        let parent = by_number.get(&parent)?;
        match releases.place_of(parent, profile)? {
            Place::Milestone { id } if releases.is_target(id) => Some(Place::Milestone { id }),
            Place::Milestone { .. } => None,
            // A parent in the next release by label: the follow-up goes there too.
            Place::Next => releases.next_place(),
        }
    };
    for item in issues {
        if item.issue.kind != IssueKind::Issue
            || item.milestone.is_some()
            || has_next_label(item, profile)
        {
            continue;
        }
        let mut labels = BTreeSet::new();
        for label in &item.issue.labels {
            labels.insert(label.to_lowercase());
            labels.insert(profile.canonical(label).to_lowercase());
        }
        let priority = item
            .issue
            .labels
            .iter()
            .filter_map(|l| catalog::priority(profile.canonical(l)))
            .min();
        let parent = parent_of(&item.issue.body).filter(|n| *n != item.issue.number);
        let facts = Facts {
            item,
            labels,
            priority,
            parent,
            parent_release: parent.and_then(parent_release),
            age_days: (now - item.created_at).whole_days(),
        };
        for (index, rule) in rules.iter().enumerate() {
            if !rule.enabled || !usable[index] || matches(rule, &facts) != Some(true) {
                continue;
            }
            let place = match &rule.target {
                Target::Next => releases.next_place(),
                Target::Parent => facts.parent_release,
                Target::Named { title } => {
                    named_release(&targets, title).map(|m| Place::Milestone { id: m.id })
                }
            };
            // A milestone cannot be written without the milestone rule.
            let place = place.filter(|p| !releases.labels_only || *p == Place::Next);
            // The first matching rule decides, also when its release is unknown this pass.
            if let Some(place) = place
                && !memory.blocks(item.issue.number, place, releases.next_id())
            {
                out.planned.push(Planned {
                    issue: item.issue.number,
                    place,
                    rule: rule.id.clone(),
                    effect: rule.effect,
                });
            }
            break;
        }
    }
    out
}

// ---------------------------------------------------------------------------------------------
// Memory: members, removals by hand, suggestions
// ---------------------------------------------------------------------------------------------

/// A removal by hand: no rule puts `issue` back into `place`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Removal {
    pub issue: u64,
    pub place: Place,
    /// For a removal from `release:next`: the next release milestone it also holds for, set once
    /// one exists (it took over the next release).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bound: Option<u64>,
    #[serde(with = "time::serde::rfc3339")]
    pub at: OffsetDateTime,
}

/// An issue a suggesting rule would put into a release.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Suggestion {
    pub issue: u64,
    pub title: String,
    pub html_url: String,
    pub place: Place,
    /// The release's title (a version or the name of `release:next`).
    pub release: String,
    /// Id and name of the rule that suggests it.
    pub rule: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub rule_name: String,
    /// The template the rule comes from; the app names an unnamed template rule by it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub template: Option<Template>,
    #[serde(with = "time::serde::rfc3339")]
    pub since: OffsetDateTime,
}

/// What the rules remember of one repository.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct RepoMemory {
    pub account_id: String,
    pub full_name: String,
    /// Where each issue in a release was after the last pass, Gitoodo's own writes included.
    #[serde(default)]
    pub members: BTreeMap<u64, Place>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub removals: Vec<Removal>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub suggestions: Vec<Suggestion>,
    /// Where a pass of Gitoodo put an issue (a rule or a dependency join), as long as it is
    /// still there. Only such an issue is pulled forward from a later release; any other place
    /// in a later release is a person's choice and stays (#2061).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub placed: BTreeMap<u64, Place>,
}

impl RepoMemory {
    #[must_use]
    pub fn new(account: &str, repo: &str) -> Self {
        Self {
            account_id: account.to_owned(),
            full_name: repo.to_owned(),
            ..Self::default()
        }
    }

    /// Whether a removal by hand keeps `issue` out of `place`; `next` is the next release
    /// milestone. A removal from `release:next` also covers the milestone that takes over the
    /// next release.
    #[must_use]
    pub fn blocks(&self, issue: u64, place: Place, next: Option<u64>) -> bool {
        self.removals
            .iter()
            .filter(|r| r.issue == issue)
            .any(|r| match (r.place, place) {
                (Place::Milestone { id: a }, Place::Milestone { id: b }) => a == b,
                (Place::Milestone { .. }, Place::Next) => false,
                // Bound to a version, the next release by label is a new one.
                (Place::Next, Place::Next) => r.bound.is_none(),
                (Place::Next, Place::Milestone { id }) => {
                    r.bound == Some(id) || (r.bound.is_none() && next == Some(id))
                }
            })
    }

    /// Records that a person took `issue` out of `place` (once).
    pub fn remove(&mut self, issue: u64, place: Place, next: Option<u64>, now: OffsetDateTime) {
        let bound = match place {
            Place::Next => next,
            Place::Milestone { .. } => None,
        };
        let known = self.removals.iter().any(|r| {
            r.issue == issue && r.place == place && (r.bound == bound || r.bound.is_none())
        });
        if !known {
            self.removals.push(Removal {
                issue,
                place,
                bound,
                at: now,
            });
        }
    }

    /// Compares the issues as read with the last pass: an issue that was in a release and is
    /// in none now was taken out by a person (Gitoodo's own writes are in [`Self::members`]
    /// already). Binds removals from `release:next` to the next release milestone once there
    /// is one, and drops removals of milestones that are closed or gone.
    pub fn observe(
        &mut self,
        issues: &[ManagedIssue],
        releases: &Releases,
        profile: &Profile,
        now: OffsetDateTime,
    ) {
        let next = releases.next_id();
        // A place Gitoodo wrote counts as its own only while the issue is still there.
        self.placed.retain(|number, place| {
            issues
                .iter()
                .any(|i| i.issue.number == *number && releases.place_of(i, profile) == Some(*place))
        });
        for item in issues {
            let Some(was) = self.members.get(&item.issue.number).copied() else {
                continue;
            };
            if releases.place_of(item, profile).is_none() {
                // A milestone that closed sends its open issues to the backlog itself.
                let closed =
                    matches!(was, Place::Milestone { id } if !releases.is_open_release(id));
                if !closed {
                    self.remove(item.issue.number, was, next, now);
                }
            }
        }
        for removal in &mut self.removals {
            if removal.place == Place::Next && removal.bound.is_none() {
                removal.bound = next;
            }
        }
        self.removals.retain(|r| match (r.place, r.bound) {
            (Place::Milestone { id }, _) | (Place::Next, Some(id)) => releases.is_open_release(id),
            (Place::Next, None) => true,
        });
    }
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct File {
    #[serde(default)]
    repos: Vec<RepoMemory>,
}

#[must_use]
pub fn path_in(state_dir: &Path) -> PathBuf {
    state_dir.join(STATE_FILE)
}

fn load_file(state_dir: &Path) -> File {
    std::fs::read_to_string(path_in(state_dir))
        .ok()
        .and_then(|text| serde_json::from_str::<File>(&text).ok())
        .unwrap_or_default()
}

fn save_file(state_dir: &Path, file: &File) -> Result<(), String> {
    let bytes = serde_json::to_vec_pretty(file).map_err(|e| e.to_string())?;
    crate::store::fsutil::write_atomic(&path_in(state_dir), &bytes).map_err(|e| e.to_string())
}

/// The memory of one repository; a missing or broken file is an empty memory.
#[must_use]
pub fn load(state_dir: &Path, account: &str, repo: &str) -> RepoMemory {
    load_file(state_dir)
        .repos
        .into_iter()
        .find(|r| r.account_id == account && r.full_name == repo)
        .unwrap_or_else(|| RepoMemory::new(account, repo))
}

/// Changes the memory of one repository in the file as it is now.
fn update(
    state_dir: &Path,
    account: &str,
    repo: &str,
    change: impl FnOnce(&mut RepoMemory),
) -> Result<(), String> {
    // The classifier reconciles several repositories at once (#1422): one file, one writer.
    static FILE: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let _turn = FILE
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let mut file = load_file(state_dir);
    let index = match file
        .repos
        .iter()
        .position(|r| r.account_id == account && r.full_name == repo)
    {
        Some(index) => index,
        None => {
            file.repos.push(RepoMemory::new(account, repo));
            file.repos.len() - 1
        }
    };
    change(&mut file.repos[index]);
    save_file(state_dir, &file)
}

/// Saves what one pass leaves. The file is read again first, so a removal or an approval the
/// app wrote during the pass is kept: removals are joined, a suggestion the app took away since
/// the pass began stays away.
fn save_pass(state_dir: &Path, started: &RepoMemory, done: RepoMemory) -> Result<(), String> {
    let account = done.account_id.clone();
    let repo = done.full_name.clone();
    update(state_dir, &account, &repo, move |fresh| {
        let key = |s: &Suggestion| (s.issue, s.place);
        let before: BTreeSet<_> = started.suggestions.iter().map(key).collect();
        let now: BTreeSet<_> = fresh.suggestions.iter().map(key).collect();
        let mut removals = std::mem::take(&mut fresh.removals);
        for removal in done.removals {
            if !removals
                .iter()
                .any(|r| r.issue == removal.issue && r.place == removal.place)
            {
                removals.push(removal);
            }
        }
        let suggestions = done
            .suggestions
            .into_iter()
            .filter(|s| !before.contains(&key(s)) || now.contains(&key(s)))
            .collect();
        *fresh = RepoMemory {
            account_id: std::mem::take(&mut fresh.account_id),
            full_name: std::mem::take(&mut fresh.full_name),
            members: done.members,
            removals,
            suggestions,
            placed: done.placed,
        };
        let blocked: Vec<(u64, Place)> = fresh
            .suggestions
            .iter()
            .filter(|s| fresh.blocks(s.issue, s.place, None))
            .map(key)
            .collect();
        fresh.suggestions.retain(|s| !blocked.contains(&key(s)));
    })
}

// ---------------------------------------------------------------------------------------------
// Forge effects
// ---------------------------------------------------------------------------------------------

/// Writes `place` on issue `number`: the milestone, or `release:next` (its configured name,
/// created on the repository first when it is missing).
///
/// # Errors
/// The forge refuses a write.
pub async fn write(
    adapter: &dyn ForgeAdapter,
    repo: &Repo,
    profile: &Profile,
    number: u64,
    place: Place,
) -> Result<(), ForgeError> {
    match place {
        Place::Milestone { id } => adapter.set_milestone(repo, number, Some(id)).await,
        Place::Next => {
            let name = profile.name(catalog::RELEASE_NEXT).to_owned();
            if let Ok(held) = adapter.repo_labels(repo).await
                && !held.iter().any(|l| l.spec.name.eq_ignore_ascii_case(&name))
                && let Some(spec) = profile.catalog().into_iter().find(|l| l.name == name)
            {
                adapter.put_repo_label(repo, None, &spec).await?;
            }
            adapter
                .add_labels(repo, number, IssueKind::Issue, std::slice::from_ref(&name))
                .await
        }
    }
}

/// One repository's pass, from the hygiene.
pub struct Pass<'a> {
    pub adapter: &'a dyn ForgeAdapter,
    pub repo: &'a Repo,
    pub account: &'a str,
    pub profile: &'a Profile,
    pub rules: &'a [AssignmentRule],
    /// Where the memory lives; `None` (tests, a writer without state) keeps none, so removals by
    /// hand are not recognised.
    pub state_dir: Option<&'a Path>,
    pub now: OffsetDateTime,
    /// The milestone rule is on: rules may write release milestones. Off, the next release is
    /// always `release:next` and rules aiming at a milestone do nothing.
    pub milestones: bool,
    /// The logins Gitoodo wrote with before the adapter's ([`super::Target::writers`]): split
    /// parts they opened count as dependencies of their parent (#2061).
    pub writers: &'a [String],
    /// Open releases that are tagged already: nothing joins them.
    pub published: &'a BTreeSet<u64>,
}

/// What a pass wrote.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Applied {
    /// Issues that got a release, with the place.
    pub assigned: Vec<(u64, Place)>,
    /// Suggestions waiting after the pass.
    pub suggestions: usize,
    /// Dependencies that joined the release of an issue needing them (#1824), with the place.
    pub joined: Vec<(u64, Place)>,
}

/// The dependency step of a pass (#1824, [`super::release_deps`]): the open dependencies of every
/// open issue in an open release join that release, transitively, the earliest release first.
/// One in that release or an earlier one stays; one in a later release is pulled forward when a
/// pass put it there ([`RepoMemory::placed`]), else a person chose that release and it stays
/// (#2061); one a person took out of that release stays out ([`RepoMemory::blocks`]). Without the milestone
/// rule only `release:next` is written, so dependencies of a release milestone wait for the app.
/// Writes at most `budget` issues; each join is logged and named in `notices` (the activity).
async fn join_dependencies(
    pass: &Pass<'_>,
    issues: &[ManagedIssue],
    (milestones, releases): (&[Milestone], &Releases<'_>),
    memory: &RepoMemory,
    places: &mut BTreeMap<u64, Place>,
    budget: usize,
    notices: &mut Vec<String>,
) -> Result<Vec<(u64, Place)>, ForgeError> {
    use super::release_deps::{joining, ranks, reach};
    let ranks = ranks(milestones);
    let rank = |place: Place| match place {
        Place::Next => Some(0),
        Place::Milestone { id } => ranks.get(&id).copied(),
    };
    let open: BTreeSet<u64> = issues
        .iter()
        .filter(|i| i.issue.open && i.issue.kind == IssueKind::Issue)
        .map(|i| i.issue.number)
        .collect();
    // The open issues in an open release, the earliest release first.
    let mut members: Vec<(usize, u64, Place)> = places
        .iter()
        .filter(|(n, _)| open.contains(n))
        .filter(|(_, p)| !matches!(p, Place::Milestone { id } if pass.published.contains(id)))
        .filter_map(|(n, place)| Some((rank(*place)?, *n, *place)))
        .collect();
    if members.is_empty() {
        return Ok(Vec::new());
    }
    members.sort_unstable();
    let seeds = members.iter().map(|(_, n, _)| *n).collect();
    let parts = super::dep_graph::parts_by(pass.adapter, issues, pass.writers).await;
    let graph = reach(pass.adapter, pass.repo, issues, &seeds, &parts).await;
    let next = releases.next_id();
    let mut joined = Vec::new();
    let mut pending = 0;
    for (target, member, place) in members {
        let writable = pass.milestones || place == Place::Next;
        let joins = {
            let rank_now = |n: u64| places.get(&n).copied().and_then(rank);
            joining(&graph, &rank_now, &[member].into(), target)
        };
        for join in joins {
            if !writable || memory.blocks(join.number, place, next) {
                continue;
            }
            let from = places.get(&join.number).copied();
            if let Some(later @ Place::Milestone { .. }) = from
                && memory.placed.get(&join.number) != Some(&later)
            {
                continue;
            }
            if joined.len() >= budget {
                pending += 1;
                continue;
            }
            // `release:next` beside a later release milestone would leave the issue there.
            if place == Place::Next && matches!(from, Some(Place::Milestone { .. })) {
                pass.adapter
                    .set_milestone(pass.repo, join.number, None)
                    .await?;
            }
            write(pass.adapter, pass.repo, pass.profile, join.number, place).await?;
            let release = releases.title(place, pass.profile);
            tracing::info!(
                event = "release.dependency_joined",
                component = "release",
                repo = %pass.repo.full_name,
                issue = join.number,
                via = join.via,
                release = %release,
                pulled_forward = from.is_some(),
                "a dependency joined the release of the issue that needs it"
            );
            let note = from.map_or_else(String::new, |was| {
                format!(
                    ", pulled forward from {}",
                    releases.title(was, pass.profile)
                )
            });
            notices.push(format!(
                "{}: #{} joined {release} as a dependency of #{}{note}",
                pass.repo.full_name, join.number, join.via
            ));
            places.insert(join.number, place);
            joined.push((join.number, place));
        }
    }
    if pending > 0 {
        notices.push(format!(
            "{}: {pending} more dependencies wait to join their release (at most \
             {MAX_WRITES_PER_RUN} release writes per run)",
            pass.repo.full_name
        ));
    }
    Ok(joined)
}

/// Runs the rules on one repository (the hygiene's milestone pass): recognises removals by
/// hand since the last pass in `read` (the issues as read, before this pass wrote), plans on
/// `issues` (after the pass's other milestone writes), writes at most [`MAX_WRITES_PER_RUN`]
/// releases, keeps the suggestions and remembers where every issue is now. Skipped rules and
/// held-back writes are named in `notices`.
///
/// # Errors
/// A forge write fails; the memory is then left as it was, so the next pass starts over.
pub async fn apply(
    pass: &Pass<'_>,
    read: &[ManagedIssue],
    issues: &[ManagedIssue],
    milestones: &[Milestone],
    notices: &mut Vec<String>,
) -> Result<Applied, ForgeError> {
    let releases = if pass.milestones {
        Releases::new(milestones)
    } else {
        Releases::labels_only(milestones)
    }
    .without_published(pass.published);
    let started = pass
        .state_dir
        .map(|dir| load(dir, pass.account, &pass.repo.full_name))
        .unwrap_or_else(|| RepoMemory::new(pass.account, &pass.repo.full_name));
    let mut memory = started.clone();
    memory.observe(read, &releases, pass.profile, pass.now);
    let plan = plan(
        pass.rules,
        issues,
        &releases,
        pass.profile,
        &memory,
        pass.now,
    );
    for skipped in &plan.skipped {
        notices.push(format!(
            "{}: release rule skipped ({}): {}",
            pass.repo.full_name, skipped.field, skipped.message
        ));
    }
    let mut places: BTreeMap<u64, Place> = issues
        .iter()
        .filter_map(|i| Some((i.issue.number, releases.place_of(i, pass.profile)?)))
        .collect();
    let mut applied = Applied::default();
    let assigns: Vec<&Planned> = plan
        .planned
        .iter()
        .filter(|p| p.effect == Effect::Assign)
        .collect();
    for planned in assigns.iter().take(MAX_WRITES_PER_RUN) {
        write(
            pass.adapter,
            pass.repo,
            pass.profile,
            planned.issue,
            planned.place,
        )
        .await?;
        tracing::info!(
            event = "release.rule_assigned",
            component = "release",
            repo = %pass.repo.full_name,
            issue = planned.issue,
            rule = %planned.rule,
            release = %releases.title(planned.place, pass.profile),
            "a release rule put the issue into a release"
        );
        places.insert(planned.issue, planned.place);
        memory.placed.insert(planned.issue, planned.place);
        applied.assigned.push((planned.issue, planned.place));
    }
    if assigns.len() > MAX_WRITES_PER_RUN {
        notices.push(format!(
            "{}: {} more release assignments pending (at most {MAX_WRITES_PER_RUN} per run)",
            pass.repo.full_name,
            assigns.len() - MAX_WRITES_PER_RUN
        ));
    }
    let budget = MAX_WRITES_PER_RUN.saturating_sub(assigns.len());
    let joined = join_dependencies(
        pass,
        issues,
        (milestones, &releases),
        &memory,
        &mut places,
        budget,
        notices,
    )
    .await?;
    memory.placed.extend(joined.iter().copied());
    applied.joined = joined;
    let names: BTreeMap<&str, (&str, Option<Template>)> = pass
        .rules
        .iter()
        .map(|r| (r.id.as_str(), (r.name.as_str(), r.template)))
        .collect();
    memory.suggestions = plan
        .planned
        .iter()
        .filter(|p| p.effect == Effect::Suggest)
        .filter_map(|p| {
            let item = issues.iter().find(|i| i.issue.number == p.issue)?;
            let since = started
                .suggestions
                .iter()
                .find(|s| s.issue == p.issue && s.place == p.place)
                .map_or(pass.now, |s| s.since);
            Some(Suggestion {
                issue: p.issue,
                title: item.issue.title.clone(),
                html_url: item.issue.html_url.clone(),
                place: p.place,
                release: releases.title(p.place, pass.profile),
                rule: p.rule.clone(),
                rule_name: names
                    .get(p.rule.as_str())
                    .map_or("", |(name, _)| name)
                    .to_owned(),
                template: names.get(p.rule.as_str()).and_then(|(_, t)| *t),
                since,
            })
        })
        .collect();
    applied.suggestions = memory.suggestions.len();
    memory.members = places;
    if let Some(dir) = pass.state_dir
        && let Err(err) = save_pass(dir, &started, memory)
    {
        tracing::warn!(event = "release.rules_not_saved", repo = %pass.repo.full_name, error = %err, "release rule memory not written");
    }
    Ok(applied)
}

// ---------------------------------------------------------------------------------------------
// Suggestions from the app, the CLI and the chat
// ---------------------------------------------------------------------------------------------

/// The waiting suggestions of one repository.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RepoSuggestions {
    pub account_id: String,
    pub full_name: String,
    pub suggestions: Vec<Suggestion>,
}

/// Every waiting suggestion, oldest repository entry first; `account` and `repo` (`owner/name`)
/// narrow it. Repositories without suggestions are left out.
#[must_use]
pub fn suggestions(
    state_dir: &Path,
    account: Option<&str>,
    repo: Option<&str>,
) -> Vec<RepoSuggestions> {
    load_file(state_dir)
        .repos
        .into_iter()
        .filter(|r| account.is_none_or(|a| r.account_id == a))
        .filter(|r| repo.is_none_or(|n| r.full_name.eq_ignore_ascii_case(n)))
        .filter(|r| !r.suggestions.is_empty())
        .map(|r| RepoSuggestions {
            account_id: r.account_id,
            full_name: r.full_name,
            suggestions: r.suggestions,
        })
        .collect()
}

/// Plain text for the terminal.
#[must_use]
pub fn render(
    rules: &[AssignmentRule],
    problems: &[RuleProblem],
    waiting: &[Suggestion],
) -> String {
    let mut out = String::new();
    for rule in rules {
        let conditions: Vec<String> = rule
            .conditions
            .iter()
            .map(|c| {
                let mut text = c.attribute.clone();
                if let Some(v) = &c.value {
                    text.push_str(&format!(" = {v}"));
                }
                if let Some(n) = c.at_least {
                    text.push_str(&format!(" >= {n}"));
                }
                if let Some(n) = c.at_most {
                    text.push_str(&format!(" <= {n}"));
                }
                text
            })
            .collect();
        let join = match rule.combine {
            Combine::All => " and ",
            Combine::Any => " or ",
        };
        let target = match &rule.target {
            Target::Next => "the next release".to_owned(),
            Target::Parent => "the parent's release".to_owned(),
            Target::Named { title } => title.clone(),
        };
        let effect = match rule.effect {
            Effect::Assign => "assigns",
            Effect::Suggest => "suggests",
        };
        out.push_str(&format!(
            "{}{} [{}]: {effect} {target} when {}\n",
            rule.id,
            if rule.enabled { "" } else { " (off)" },
            match (rule.name.is_empty(), rule.template) {
                (false, _) => rule.name.as_str(),
                (true, Some(template)) => template.name(),
                (true, None) => "-",
            },
            conditions.join(join)
        ));
    }
    for p in problems {
        out.push_str(&format!("problem {}: {}\n", p.field, p.message));
    }
    if waiting.is_empty() {
        out.push_str("no suggestions waiting\n");
    }
    for s in waiting {
        out.push_str(&format!(
            "suggested: #{} {} -> {} (rule {})\n",
            s.issue, s.title, s.release, s.rule
        ));
    }
    out
}

async fn forge<T>(
    adapter: &dyn ForgeAdapter,
    result: Result<T, ForgeError>,
) -> Result<T, AnswerError> {
    match result {
        Ok(value) => Ok(value),
        Err(err) => Err(SnapshotError::from_forge(err, adapter).await.into()),
    }
}

/// What approving a suggestion wrote.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Approved {
    pub issue: u64,
    pub place: Place,
    pub release: String,
}

/// Approves the suggestion for `issue` of `full_name`: writes its release like an assigning
/// rule and drops the suggestion. The issue and the milestones are read fresh: an issue that is
/// in a release meanwhile only loses the suggestion; a suggested `release:next` goes to the
/// next release milestone if one exists now; a suggested milestone that closed is refused.
///
/// # Errors
/// [`AnswerError::Invalid`] without such a suggestion or for a closed release, else the
/// snapshot's categories.
pub async fn approve(
    adapter: &dyn ForgeAdapter,
    profile: &Profile,
    state_dir: &Path,
    account: &str,
    full_name: &str,
    issue: u64,
    tag_prefix: &str,
) -> Result<Option<Approved>, AnswerError> {
    let memory = load(state_dir, account, full_name);
    let Some(suggestion) = memory
        .suggestions
        .iter()
        .find(|s| s.issue == issue)
        .cloned()
    else {
        return Err(AnswerError::Invalid("no suggestion for this issue".into()));
    };
    let repo = find_repo(adapter, full_name).await?;
    let listed = adapter.managed_issues(&repo).await;
    let issues = forge(adapter, listed).await?;
    let read = adapter.milestones(&repo).await;
    let milestones = forge(adapter, read).await?;
    let published = super::published::published(adapter, &repo, tag_prefix, &milestones).await;
    let releases = Releases::new(&milestones).without_published(&published);
    let drop_it = |memory: &mut RepoMemory| memory.suggestions.retain(|s| s.issue != issue);
    let Some(item) = issues.iter().find(|i| i.issue.number == issue) else {
        update(state_dir, account, full_name, drop_it).map_err(AnswerError::Invalid)?;
        return Err(AnswerError::Invalid("the issue is gone".into()));
    };
    if item.milestone.is_some() || has_next_label(item, profile) {
        update(state_dir, account, full_name, drop_it).map_err(AnswerError::Invalid)?;
        return Ok(None);
    }
    let place = match suggestion.place {
        Place::Milestone { id } if releases.is_target(id) => Place::Milestone { id },
        Place::Milestone { .. } => {
            update(state_dir, account, full_name, drop_it).map_err(AnswerError::Invalid)?;
            return Err(AnswerError::Invalid(
                "the release is closed or published".into(),
            ));
        }
        Place::Next => releases.next_place().unwrap_or(Place::Next),
    };
    let result = write(adapter, &repo, profile, issue, place).await;
    forge(adapter, result).await?;
    update(state_dir, account, full_name, |memory| {
        memory.suggestions.retain(|s| s.issue != issue);
        memory.members.insert(issue, place);
    })
    .map_err(AnswerError::Invalid)?;
    Ok(Some(Approved {
        issue,
        place,
        release: releases.title(place, profile),
    }))
}

/// Dismisses the suggestion for `issue` of `full_name`: it is dropped and counts as a removal by
/// hand from its release, so no rule suggests or assigns it there again. Writes nothing to the
/// forge.
///
/// # Errors
/// [`AnswerError::Invalid`] without such a suggestion or when the memory cannot be written.
pub fn dismiss(
    state_dir: &Path,
    account: &str,
    full_name: &str,
    issue: u64,
    now: OffsetDateTime,
) -> Result<(), AnswerError> {
    let memory = load(state_dir, account, full_name);
    if !memory.suggestions.iter().any(|s| s.issue == issue) {
        return Err(AnswerError::Invalid("no suggestion for this issue".into()));
    }
    update(state_dir, account, full_name, |memory| {
        let places: Vec<Place> = memory
            .suggestions
            .iter()
            .filter(|s| s.issue == issue)
            .map(|s| s.place)
            .collect();
        memory.suggestions.retain(|s| s.issue != issue);
        for place in places {
            memory.remove(issue, place, None, now);
        }
    })
    .map_err(AnswerError::Invalid)
}

/// Warnings for `rules` of `full_name` against the forge: a named release that is not open there
/// (see [`check_releases`]). Reads the milestones only when a rule names a release.
///
/// # Errors
/// The snapshot's categories when the forge cannot be read.
pub async fn release_warnings(
    adapter: &dyn ForgeAdapter,
    full_name: &str,
    rules: &[AssignmentRule],
) -> Result<Vec<RuleProblem>, AnswerError> {
    if !rules
        .iter()
        .any(|r| matches!(r.target, Target::Named { .. }))
    {
        return Ok(Vec::new());
    }
    let repo = find_repo(adapter, full_name).await?;
    let read = adapter.milestones(&repo).await;
    let milestones = forge(adapter, read).await?;
    Ok(check_releases(rules, &milestones))
}

#[cfg(test)]
mod tests;
