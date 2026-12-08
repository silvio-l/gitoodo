//! The pure decisions of triage: which issue is due, which labels it may set (never over a
//! person's), and the smaller worker model a small task gets.

use super::fingerprint::Fingerprint;
use super::output::{Kind, Size, Verdict};
use super::store::{Outcome, Record};
use crate::agent::AgentKind;
use crate::forge::maintenance::LabelSpec;

/// Prefix of the size labels triage sets (`size:s`, `size:m`, `size:l`).
pub const SIZE_PREFIX: &str = "size:";
/// Prefix of the type labels triage creates when the repository has none of its own.
pub const TYPE_PREFIX: &str = "type:";
/// The label triage sets on a task whose work is mainly on a user interface (#2320).
pub const UI_LABEL: &str = "area:ui";

/// What an issue is, as far as the skip rules need it.
#[derive(Debug, Clone, Default)]
pub struct Facts<'a> {
    pub open: bool,
    pub pull: bool,
    pub body: &'a str,
    /// Actual label names.
    pub labels: &'a [String],
    /// Canonical label names (the repository's profile applied).
    pub canonical: &'a [String],
    /// The forge's own issue type (GitHub, GitLab); counts as a type a person set.
    pub issue_type: Option<&'a str>,
}

/// Why an issue is not triaged now.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Skip {
    Closed,
    Pull,
    /// Written by Gitoodo or one of its workers (a follow-up, a part, a marked body).
    Ours,
    /// A person already set both type and priority.
    Labelled,
    /// In work, in review, stalled, held, or waiting for a person: triage would come too late or
    /// get in the way.
    Busy,
}

impl Skip {
    #[must_use]
    pub const fn code(self) -> &'static str {
        match self {
            Self::Closed => "closed",
            Self::Pull => "pull",
            Self::Ours => "ours",
            Self::Labelled => "labelled",
            Self::Busy => "busy",
        }
    }
}

/// Statuses and markers that keep triage away. The legacy `prd` is none of them any more (#1816):
/// such an issue is triaged like any other.
const BUSY: [&str; 6] = [
    crate::orchestration::catalog::IN_PROGRESS,
    crate::orchestration::catalog::IN_REVIEW,
    crate::orchestration::catalog::STALLED,
    crate::orchestration::catalog::NEEDS_HUMAN,
    crate::orchestration::catalog::NEEDS_CLARIFICATION,
    crate::orchestration::catalog::EXTERN,
];

/// Whether a status in `canonical` keeps triage away ([`Skip::Busy`]). Checked on its own, before
/// [`skip`]: an issue Gitoodo wrote is [`Skip::Ours`] first there, which [`labels_only`] would
/// still read for its size, even while it waits for a person (#2580).
#[must_use]
pub fn busy(canonical: &[String]) -> bool {
    canonical.iter().any(|l| BUSY.contains(&l.as_str()))
}

/// The skip rules, in order. `None`: the issue may be triaged.
#[must_use]
pub fn skip(facts: &Facts<'_>) -> Option<Skip> {
    if !facts.open {
        return Some(Skip::Closed);
    }
    if facts.pull {
        return Some(Skip::Pull);
    }
    if crate::orchestration::follow_up::is_worker_written(facts.body)
        || crate::authorship::is_automated(facts.body)
    {
        return Some(Skip::Ours);
    }
    if busy(facts.canonical) {
        return Some(Skip::Busy);
    }
    let typed = facts.issue_type.is_some() || facts.labels.iter().any(|l| type_of(l).is_some());
    let prioritised = facts
        .canonical
        .iter()
        .any(|l| crate::orchestration::catalog::priority(l).is_some());
    if typed && prioritised {
        return Some(Skip::Labelled);
    }
    None
}

/// Whether triage reads the issue now.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Due {
    /// Never read (new, or reopened: a closed issue's record is dropped).
    New,
    /// Its text changed substantially since triage read it.
    Changed,
    /// Read already; the text is the same or changed only a little.
    Unchanged,
}

#[must_use]
pub fn due(record: Option<&Record>, now: &Fingerprint) -> Due {
    match record {
        None => Due::New,
        Some(record) if record.fingerprint.substantially_changed(now) => Due::Changed,
        Some(_) => Due::Unchanged,
    }
}

/// The type a label names, by the usual names of repositories (`bug`, `enhancement`, `kind/bug`,
/// `type:docs`, the German `typ:` labels of older Gitoodo setups).
#[must_use]
pub fn type_of(label: &str) -> Option<Kind> {
    let lower = label.trim().to_ascii_lowercase();
    let name = typed_name(&lower).unwrap_or(&lower);
    match name.trim() {
        "bug" | "defect" | "fehler" => Some(Kind::Bug),
        "feature" | "enhancement" | "feature request" | "funktion" => Some(Kind::Feature),
        "chore" | "maintenance" | "refactor" | "task" | "aufgabe" | "wartung" => Some(Kind::Chore),
        "docs" | "documentation" | "doku" => Some(Kind::Docs),
        "question" | "frage" => Some(Kind::Question),
        name if crate::orchestration::brief::REPORT_TYPES.contains(&name) => Some(Kind::Report),
        _ => None,
    }
}

/// The prefixes of type labels repositories use (`type:docs`, `kind/bug`, the German `typ:`).
const TYPE_PREFIXES: [&str; 6] = ["type:", "type/", "kind:", "kind/", "typ:", "typ/"];

/// The name after the type prefix of a lowercase label (`type/report` → `report`), `None` for a
/// label without one.
#[must_use]
pub fn typed_name(lower: &str) -> Option<&str> {
    TYPE_PREFIXES
        .iter()
        .find_map(|p| lower.strip_prefix(p))
        .map(str::trim)
}

/// Whether a label is a size label (`size:s`, `size/M`, …).
#[must_use]
pub fn is_size(label: &str) -> bool {
    let lower = label.trim().to_ascii_lowercase();
    lower.starts_with(SIZE_PREFIX) || lower.starts_with("size/")
}

/// What triage still sets on an issue it otherwise leaves alone ([`labels_only`]).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Missing {
    pub size: bool,
    pub priority: bool,
}

impl Missing {
    #[must_use]
    pub const fn any(self) -> bool {
        self.size || self.priority
    }
}

/// The size and priority an issue that carries `labels` lacks: no label of the kind on it, and
/// none triage set earlier (`previous`) that a person removed since.
#[must_use]
pub fn missing(
    labels: &[String],
    previous: &[String],
    profile: &crate::orchestration::config::Profile,
) -> Missing {
    let lacks = |dimension: Dimension| {
        !labels
            .iter()
            .chain(previous)
            .any(|l| dimension.holds(l, profile))
    };
    Missing {
        size: lacks(Dimension::Size),
        priority: lacks(Dimension::Priority),
    }
}

/// What triage still reads an issue it otherwise skips (`skip`) for (#2534): one Gitoodo or a
/// worker wrote, or a person typed and prioritised, without a size or a priority label. The
/// worker model table chooses by size, so an issue without one would run on the largest model;
/// without a priority the queue goes by age alone. Only the missing labels are set: no type,
/// note, question or dependency, and never over a label a person set. Nothing (`!any()`) for
/// every other issue.
#[must_use]
pub fn labels_only(
    skip: Option<Skip>,
    labels: &[String],
    previous: &[String],
    profile: &crate::orchestration::config::Profile,
) -> Missing {
    if matches!(skip, Some(Skip::Ours | Skip::Labelled)) {
        missing(labels, previous, profile)
    } else {
        Missing::default()
    }
}

/// Whether a label marks a UI task: `area:ui`, `area/ui` or a plain `ui`, in any case.
#[must_use]
pub fn is_ui(label: &str) -> bool {
    let lower = label.trim().to_ascii_lowercase();
    let name = ["area:", "area/", "bereich:", "bereich/"]
        .iter()
        .find_map(|p| lower.strip_prefix(p))
        .unwrap_or(&lower);
    name.trim() == "ui"
}

/// Whether the issue is a small task (`size:s`), for the worker model rule.
#[must_use]
pub fn is_small(labels: &[String]) -> bool {
    labels.iter().any(|l| {
        let lower = l.trim().to_ascii_lowercase();
        lower == "size:s" || lower == "size/s"
    })
}

/// The kinds of label triage sets.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Dimension {
    Type,
    Priority,
    Size,
    /// `area:ui` or nothing: set only on a UI task.
    Ui,
}

impl Dimension {
    pub const ALL: [Self; 4] = [Self::Type, Self::Priority, Self::Size, Self::Ui];

    fn holds(self, label: &str, profile: &crate::orchestration::config::Profile) -> bool {
        match self {
            Self::Type => type_of(label).is_some(),
            Self::Priority => {
                crate::orchestration::catalog::priority(profile.canonical(label)).is_some()
            }
            Self::Size => is_size(label),
            Self::Ui => is_ui(label),
        }
    }
}

/// The label changes triage makes on one issue.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LabelPlan {
    /// Labels to create in the repository first.
    pub create: Vec<LabelSpec>,
    pub add: Vec<String>,
    /// Labels triage set earlier and now replaces (never one a person set).
    pub remove: Vec<String>,
    /// Every label triage holds on the issue afterwards (for the record).
    pub held: Vec<String>,
}

/// The label of `dimension` the verdict asks for: the repository's own name where it has one
/// (`bug`, `enhancement`, a renamed priority label), else Gitoodo's. `None`: no label of this
/// kind (the UI kind on a task that is no UI task).
fn wanted(
    dimension: Dimension,
    verdict: &Verdict,
    repo_labels: &[String],
    profile: &crate::orchestration::config::Profile,
) -> Option<(String, Option<LabelSpec>)> {
    let existing = |pick: &dyn Fn(&str) -> bool| repo_labels.iter().find(|l| pick(l)).cloned();
    Some(match dimension {
        Dimension::Type => type_label(verdict.kind, repo_labels),
        Dimension::Priority => priority_label(verdict.priority, repo_labels, profile),
        Dimension::Ui => {
            if !verdict.ui {
                return None;
            }
            existing(&|l: &str| l.eq_ignore_ascii_case(UI_LABEL)).map_or_else(
                || (UI_LABEL.to_owned(), Some(ui_spec())),
                |name| (name, None),
            )
        }
        Dimension::Size => {
            let own = format!("{SIZE_PREFIX}{}", verdict.size.code());
            existing(&|l: &str| l.eq_ignore_ascii_case(&own)).map_or_else(
                || {
                    let spec = size_spec(verdict.size);
                    (spec.name.clone(), Some(spec))
                },
                |name| (name, None),
            )
        }
    })
}

/// The type label for `kind` in a repository that has `repo_labels`: its own name where it has
/// one (`typ:bug`, `bug`, `kind/bug`, …), else Gitoodo's `type:<kind>` with the spec to create it.
/// Triage and a new task from the app (#1635) set the same label.
#[must_use]
pub fn type_label(kind: Kind, repo_labels: &[String]) -> (String, Option<LabelSpec>) {
    let existing = |pick: &dyn Fn(&str) -> bool| repo_labels.iter().find(|l| pick(l)).cloned();
    let own = format!("{TYPE_PREFIX}{}", kind.code());
    existing(&|l: &str| l.eq_ignore_ascii_case(&own))
        .or_else(|| existing(&|l: &str| type_of(l) == Some(kind)))
        .map_or_else(
            || {
                let spec = type_spec(kind);
                (spec.name.clone(), Some(spec))
            },
            |name| (name, None),
        )
}

/// The label of `priority:p<priority>` in the label profile, with the spec to create it when the
/// repository lacks it.
#[must_use]
pub fn priority_label(
    priority: u32,
    repo_labels: &[String],
    profile: &crate::orchestration::config::Profile,
) -> (String, Option<LabelSpec>) {
    let canonical = format!("priority:p{priority}");
    let name = profile.name(&canonical).to_owned();
    if repo_labels.iter().any(|l| l == &name) {
        return (name, None);
    }
    let spec = profile
        .catalog()
        .into_iter()
        .find(|s| s.name == name)
        .unwrap_or(LabelSpec {
            name: name.clone(),
            color: "fbca04".into(),
            description: String::new(),
        });
    (name, Some(spec))
}

fn type_spec(kind: Kind) -> LabelSpec {
    let (color, description) = match kind {
        Kind::Bug => ("d73a4a", "Something does not work as it should"),
        Kind::Feature => ("a2eeef", "New behaviour or an extension"),
        Kind::Chore => ("c5def5", "Maintenance, refactoring, tooling"),
        Kind::Docs => ("0075ca", "Documentation"),
        Kind::Question => ("d876e3", "A question, not yet a task"),
        Kind::Report => (
            "bfd4f2",
            "A result rather than a code change: benchmark, audit, measurement",
        ),
    };
    LabelSpec {
        name: format!("{TYPE_PREFIX}{}", kind.code()),
        color: color.into(),
        description: description.into(),
    }
}

fn ui_spec() -> LabelSpec {
    LabelSpec {
        name: UI_LABEL.to_owned(),
        color: "5319e7".into(),
        description: "The work is mainly on a user interface".into(),
    }
}

/// The size label for `size` in a repository that has `repo_labels`: its own `size:<s|m|l>` or
/// `size/<s|m|l>` in any case, else Gitoodo's `size:<code>` with the spec to create it. Triage and
/// a worker's follow-up or part (#2534) set the same label.
#[must_use]
pub fn size_label(size: Size, repo_labels: &[String]) -> (String, Option<LabelSpec>) {
    let names = [
        format!("{SIZE_PREFIX}{}", size.code()),
        format!("size/{}", size.code()),
    ];
    repo_labels
        .iter()
        .find(|l| names.iter().any(|n| l.eq_ignore_ascii_case(n)))
        .cloned()
        .map_or_else(
            || {
                let spec = size_spec(size);
                (spec.name.clone(), Some(spec))
            },
            |name| (name, None),
        )
}

fn size_spec(size: Size) -> LabelSpec {
    let description = match size {
        Size::S => "Small task: a smaller worker model may take it",
        Size::M => "Medium task",
        Size::L => "Large task",
    };
    LabelSpec {
        name: format!("{SIZE_PREFIX}{}", size.code()),
        color: "ededed".into(),
        description: description.into(),
    }
}

/// The labels for `verdict` on an issue that carries `labels` now. Per kind (type, priority,
/// size, UI): a label a person set (one triage did not set, `previous` lists those) stays and
/// nothing is added; a label triage set earlier that is gone now was removed by a person, so the
/// kind is left alone; a label triage set that is still there is replaced when the verdict
/// changed (triage's `area:ui` is removed when the task is no UI task any more). `repo_labels`
/// are the repository's label names; missing ones are created.
#[must_use]
pub fn labels(
    verdict: &Verdict,
    labels: &[String],
    previous: &[String],
    repo_labels: &[String],
    profile: &crate::orchestration::config::Profile,
) -> LabelPlan {
    let mut plan = LabelPlan::default();
    for dimension in Dimension::ALL {
        let ours_before: Vec<&String> = previous
            .iter()
            .filter(|l| dimension.holds(l, profile))
            .collect();
        let present: Vec<&String> = labels
            .iter()
            .filter(|l| dimension.holds(l, profile))
            .collect();
        let human = present
            .iter()
            .any(|l| !ours_before.iter().any(|o| o.eq_ignore_ascii_case(l)));
        if human {
            continue;
        }
        let removed_by_a_person = ours_before
            .iter()
            .any(|o| !present.iter().any(|l| l.eq_ignore_ascii_case(o)));
        if removed_by_a_person {
            continue;
        }
        let Some((name, spec)) = wanted(dimension, verdict, repo_labels, profile) else {
            plan.remove.extend(present.iter().map(|l| (*l).clone()));
            continue;
        };
        if present.iter().any(|l| l.eq_ignore_ascii_case(&name)) {
            plan.held.push(name);
            continue;
        }
        plan.remove.extend(present.iter().map(|l| (*l).clone()));
        if let Some(spec) = spec
            && !plan.create.iter().any(|s| s.name == spec.name)
        {
            plan.create.push(spec);
        }
        plan.add.push(name.clone());
        plan.held.push(name);
    }
    plan
}

/// The worker model one tier below `model` for a small task, where the agent has one that still
/// suits coding work: Opus → Sonnet, Gemini Pro → Flash; Codex's tiers astra → sol → terra of
/// the same version, when the CLI offers that model ([`crate::agent::catalog::codex_ids`]).
/// `None`: keep `model` (already the middle tier or lower, no such model, or an unknown id).
#[must_use]
pub fn smaller_worker_model(kind: AgentKind, model: &str) -> Option<String> {
    match (kind, model.trim()) {
        (AgentKind::ClaudeCode, "opus") => Some("sonnet".to_owned()),
        (AgentKind::Gemini, "pro") => Some("flash".to_owned()),
        (AgentKind::Codex, id) => smaller_codex(id, &crate::agent::catalog::codex_ids()),
        _ => None,
    }
}

/// The default worker model of the worker model table for a task of `size` (#2534), following
/// the makers' own advice (2026-11): their everyday coding model where the worker model is their
/// strongest, and for small routine tasks the model they name for those. A large task keeps the
/// worker model. `None`: keep `model` (already that model or smaller, an unknown id, or OpenCode,
/// Pi and ACP, whose models depend on the providers set up in them).
///
/// | Agent       | S                                   | M                       |
/// | ----------- | ----------------------------------- | ----------------------- |
/// | Claude Code | Sonnet                              | Sonnet                  |
/// | Codex       | Sol of the same version             | Sol of the same version |
/// | Gemini CLI  | Flash                               | worker model            |
/// | Antigravity | Gemini 4 Hydrogen, same effort      | worker model            |
///
/// Smaller tiers (Haiku, Codex's Terra and Luna, Flash-Lite) are left out: their makers name
/// them for narrow high-volume work or other uses than coding.
#[must_use]
pub fn sized_worker_model(
    kind: AgentKind,
    model: &str,
    size: Size,
    offered: &[String],
) -> Option<String> {
    let model = model.trim();
    let has = |id: &str| offered.is_empty() || offered.iter().any(|m| m == id);
    match (kind, size) {
        (_, Size::L) => None,
        (AgentKind::ClaudeCode, _) => {
            if model == "opus" {
                return Some("sonnet".to_owned());
            }
            let sonnet = format!("claude-sonnet-{}", model.strip_prefix("claude-opus-")?);
            has(&sonnet).then_some(sonnet)
        }
        (AgentKind::Codex, _) => {
            let version = model.strip_prefix("gpt-")?.strip_suffix("-astra")?;
            let sol = format!("gpt-{version}-sol");
            offered.contains(&sol).then_some(sol)
        }
        (AgentKind::Gemini, Size::S) => {
            if model == "pro" {
                return Some("flash".to_owned());
            }
            let flash = format!("{}-flash", model.strip_suffix("-pro")?);
            has(&flash).then_some(flash)
        }
        (AgentKind::Antigravity, Size::S) => {
            const ROUTINE: &str = "gemini-4-hydrogen";
            if model.starts_with(ROUTINE) || model.contains("-flash-") {
                return None;
            }
            let effort = model
                .rsplit_once('-')
                .map(|(_, e)| e)
                .filter(|e| matches!(*e, "low" | "medium" | "high" | "xhigh"))
                .unwrap_or("medium");
            [format!("{ROUTINE}-{effort}"), format!("{ROUTINE}-medium")]
                .into_iter()
                .find(|id| offered.contains(id))
        }
        (AgentKind::Gemini | AgentKind::Antigravity, Size::M)
        | (AgentKind::OpenCode | AgentKind::Pi | AgentKind::Acp, _) => None,
    }
}

/// Codex's next tier of `id` among `offered`: `gpt-<v>-astra` → `gpt-<v>-sol` →
/// `gpt-<v>-terra`.
#[must_use]
pub fn smaller_codex(id: &str, offered: &[String]) -> Option<String> {
    let (version, family) = id.strip_prefix("gpt-")?.split_once('-')?;
    let next = match family {
        "astra" => "sol",
        "sol" => "terra",
        _ => return None,
    };
    let smaller = format!("gpt-{version}-{next}");
    offered.contains(&smaller).then_some(smaller)
}

/// The triage model of `kind` built in: the agent's smallest. Codex's names the family the
/// current recommendation follows ([`current_recommended_model`]).
#[must_use]
pub const fn recommended_model(kind: AgentKind) -> &'static str {
    match kind {
        AgentKind::ClaudeCode => "haiku",
        AgentKind::Gemini => "flash-lite",
        AgentKind::Antigravity => crate::agent::model::ANTIGRAVITY_FAST,
        AgentKind::Codex => "gpt-6-luna",
        // Triage does not run on them ([`AgentKind::reports_usage`]).
        AgentKind::OpenCode | AgentKind::Pi | AgentKind::Acp => "",
    }
}

/// The Codex triage model older builds stored by themselves (#341): read as unset once.
pub const OLD_CODEX_TRIAGE: &str = "gpt-6-luna";

/// The triage model of `kind` unless the user picked another: the agent's smallest, for Codex
/// the newest model of the luna family the installed CLI offers.
#[must_use]
pub fn current_recommended_model(kind: AgentKind) -> String {
    crate::agent::catalog::follow_builtin(kind, recommended_model(kind))
}

/// The models triage may run on `kind`: the agent's catalogue, for Codex the list in use.
#[must_use]
pub fn models(kind: AgentKind) -> Vec<String> {
    let built_in = |ids: &[&str]| ids.iter().map(|&id| id.to_owned()).collect();
    match kind {
        AgentKind::ClaudeCode => built_in(&crate::agent::model::MODELS),
        AgentKind::Gemini => built_in(&crate::agent::model::GEMINI_MODELS),
        AgentKind::Antigravity => crate::agent::catalog::antigravity_ids(),
        AgentKind::Codex => crate::agent::catalog::codex_ids(),
        AgentKind::OpenCode | AgentKind::Pi | AgentKind::Acp => Vec::new(),
    }
}

/// The triage model on `kind`: the stored choice when it is one of the agent's models, else
/// [`current_recommended_model`].
#[must_use]
pub fn model_for(kind: AgentKind, chosen: &crate::agent::model::WorkerModels) -> String {
    let id = chosen.get(kind);
    if !id.is_empty() && (kind == AgentKind::Pi || models(kind).iter().any(|m| m == id)) {
        id.to_owned()
    } else {
        current_recommended_model(kind)
    }
}

/// Whether a record means "nothing to do" for this text: triaged, given up or skipped.
#[must_use]
pub const fn settled(outcome: Outcome) -> bool {
    matches!(
        outcome,
        Outcome::Baseline | Outcome::Triaged | Outcome::Failed | Outcome::Skipped
    )
}

#[cfg(test)]
mod tests {
    use super::super::output::Readiness;
    use super::*;
    use crate::orchestration::config::Profile;

    fn s(list: &[&str]) -> Vec<String> {
        list.iter().map(|l| (*l).to_owned()).collect()
    }

    fn verdict(kind: Kind, priority: u32, size: Size) -> Verdict {
        Verdict {
            kind,
            priority,
            reason: "r".into(),
            size,
            ui: false,
            depends_on: Vec::new(),
            duplicate: None,
            readiness: Readiness::Ready,
            worker_decides: Vec::new(),
        }
    }

    fn facts<'a>(labels: &'a [String], body: &'a str) -> Facts<'a> {
        Facts {
            open: true,
            pull: false,
            body,
            labels,
            canonical: labels,
            issue_type: None,
        }
    }

    #[test]
    fn skip_rules() {
        let none: Vec<String> = Vec::new();
        assert_eq!(skip(&facts(&none, "A body")), None);
        let mut closed = facts(&none, "x");
        closed.open = false;
        assert_eq!(skip(&closed), Some(Skip::Closed));
        let mut pull = facts(&none, "x");
        pull.pull = true;
        assert_eq!(skip(&pull), Some(Skip::Pull));
        assert_eq!(
            skip(&facts(
                &none,
                "Proposed\n<!-- gitoodo:follow-up parent=3 -->"
            )),
            Some(Skip::Ours),
            "a worker's follow-up"
        );
        assert_eq!(
            skip(&facts(&none, "Release notes\n<!-- gitoodo:auto -->")),
            Some(Skip::Ours),
            "Gitoodo's own issue"
        );
        let full = s(&["bug", "priority:p1"]);
        assert_eq!(skip(&facts(&full, "x")), Some(Skip::Labelled));
        let only_type = s(&["bug"]);
        assert_eq!(
            skip(&facts(&only_type, "x")),
            None,
            "priority still missing"
        );
        let labels = s(&["priority:p2"]);
        let mut typed = facts(&labels, "x");
        typed.issue_type = Some("Bug");
        assert_eq!(
            skip(&typed),
            Some(Skip::Labelled),
            "the forge's issue type counts"
        );
        for busy in [
            "in-progress",
            "in-review",
            "stalled",
            "needs-human",
            "extern",
        ] {
            let labels = s(&[busy]);
            assert_eq!(skip(&facts(&labels, "x")), Some(Skip::Busy), "{busy}");
        }
        let legacy = s(&["prd"]);
        assert_eq!(skip(&facts(&legacy, "x")), None, "legacy prd is no hold");
    }

    #[test]
    fn due_by_the_hash_cache() {
        let fp = Fingerprint::of(
            "Title",
            "A body that is long enough to compare well enough.",
        );
        assert_eq!(due(None, &fp), Due::New);
        let record = Record {
            fingerprint: fp.clone(),
            outcome: Outcome::Triaged,
            at: 0,
            labels: Vec::new(),
            question: None,
            duplicate_of: None,
            backlog: false,
        };
        assert_eq!(due(Some(&record), &fp), Due::Unchanged);
        let other = Fingerprint::of(
            "Other",
            "Completely different words about another topic now.",
        );
        assert_eq!(due(Some(&record), &other), Due::Changed);
    }

    #[test]
    fn type_names_of_repositories() {
        assert_eq!(type_of("bug"), Some(Kind::Bug));
        assert_eq!(type_of("Type: Bug"), Some(Kind::Bug));
        assert_eq!(type_of("type:docs"), Some(Kind::Docs));
        assert_eq!(type_of("kind/feature"), Some(Kind::Feature));
        assert_eq!(type_of("enhancement"), Some(Kind::Feature));
        assert_eq!(type_of("typ:aufgabe"), Some(Kind::Chore));
        assert_eq!(type_of("priority:p1"), None);
        assert_eq!(type_of("type:report"), Some(Kind::Report));
        assert_eq!(type_of("kind/report"), Some(Kind::Report));
        assert_eq!(type_of("typ:bericht"), Some(Kind::Report));
        assert_eq!(type_of("report-card"), None);
    }

    /// The report type takes the repository's own label for it, else Gitoodo's `type:report`
    /// with its spec; that label makes the issue result work for the dispatcher.
    #[test]
    fn the_report_type_label_follows_the_repository() {
        let (name, spec) = type_label(Kind::Report, &s(&["type:bug"]));
        assert_eq!(name, "type:report");
        assert_eq!(spec.unwrap().name, "type:report");
        let (name, spec) = type_label(Kind::Report, &s(&["typ:bug", "typ:bericht"]));
        assert_eq!((name.as_str(), spec), ("typ:bericht", None));
        let (name, _) = type_label(Kind::Report, &s(&["kind/report"]));
        assert_eq!(name, "kind/report");
        for label in ["type:report", "typ:bericht", "kind/report"] {
            assert!(
                crate::orchestration::brief::is_result_work("Startup", [label]),
                "{label}"
            );
        }
    }

    #[test]
    fn triage_never_overrides_a_persons_label() {
        let profile = Profile::default();
        let v = verdict(Kind::Bug, 1, Size::S);
        let repo = s(&["bug", "priority:p1", "priority:p3"]);
        // A person set priority p3 and the type: only the size is added.
        let plan = labels(
            &v,
            &s(&["priority:p3", "enhancement"]),
            &[],
            &repo,
            &profile,
        );
        assert_eq!(plan.add, s(&["size:s"]));
        assert!(plan.remove.is_empty());
        assert_eq!(plan.create.len(), 1, "size:s is created");
    }

    #[test]
    fn labels_on_a_bare_issue_use_the_names_of_the_repository() {
        let profile = Profile::default();
        let v = verdict(Kind::Feature, 0, Size::M);
        let repo = s(&["enhancement", "priority:p0"]);
        let plan = labels(&v, &[], &[], &repo, &profile);
        assert_eq!(plan.add, s(&["enhancement", "priority:p0", "size:m"]));
        assert_eq!(
            plan.create
                .iter()
                .map(|c| c.name.as_str())
                .collect::<Vec<_>>(),
            ["size:m"]
        );
        assert_eq!(plan.held, plan.add);
    }

    #[test]
    fn missing_type_and_priority_labels_are_created() {
        let profile = Profile::default();
        let plan = labels(&verdict(Kind::Docs, 2, Size::L), &[], &[], &[], &profile);
        let created: Vec<&str> = plan.create.iter().map(|c| c.name.as_str()).collect();
        assert_eq!(created, ["type:docs", "priority:p2", "size:l"]);
        assert_eq!(plan.create[1].color, "fbca04", "the catalog's colour");
    }

    #[test]
    fn a_later_human_change_wins() {
        let profile = Profile::default();
        let repo = s(&[
            "type:bug",
            "type:feature",
            "priority:p1",
            "priority:p2",
            "size:s",
        ]);
        let previous = s(&["type:bug", "priority:p2", "size:s"]);
        // The person replaced the priority and removed the size; the type is still triage's.
        let now = s(&["type:bug", "priority:p1"]);
        let plan = labels(
            &verdict(Kind::Feature, 3, Size::L),
            &now,
            &previous,
            &repo,
            &profile,
        );
        assert_eq!(
            plan.add,
            s(&["type:feature"]),
            "only triage's own label is replaced"
        );
        assert_eq!(plan.remove, s(&["type:bug"]));
        assert_eq!(plan.held, s(&["type:feature"]));
    }

    #[test]
    fn ui_labels_of_repositories() {
        for ui in ["area:ui", "Area/UI", "Bereich:UI", "ui", " area: ui "] {
            assert!(is_ui(ui), "{ui}");
        }
        for other in ["area:docs", "uix", "gui", "type:ui-bug"] {
            assert!(!is_ui(other), "{other}");
        }
    }

    #[test]
    fn a_ui_task_gets_area_ui_created_where_missing() {
        let profile = Profile::default();
        let mut v = verdict(Kind::Feature, 2, Size::M);
        v.ui = true;
        let plan = labels(&v, &[], &[], &[], &profile);
        assert!(plan.add.contains(&UI_LABEL.to_owned()));
        assert!(plan.held.contains(&UI_LABEL.to_owned()));
        assert!(plan.create.iter().any(|c| c.name == UI_LABEL));
        // The repository has it (in its own spelling): reused, not created.
        let repo = s(&["Area:UI"]);
        let plan = labels(&v, &[], &[], &repo, &profile);
        assert!(plan.add.contains(&"Area:UI".to_owned()));
        assert!(
            !plan
                .create
                .iter()
                .any(|c| c.name.eq_ignore_ascii_case(UI_LABEL))
        );
        // No UI task: no label, nothing created.
        let plan = labels(&verdict(Kind::Bug, 1, Size::S), &[], &[], &[], &profile);
        assert!(!plan.add.iter().any(|l| is_ui(l)));
        assert!(!plan.create.iter().any(|c| is_ui(&c.name)));
    }

    #[test]
    fn a_persons_ui_label_stays_whatever_the_assessment() {
        let profile = Profile::default();
        let repo = s(&["ui", "area:ui"]);
        // A person marked it as UI; triage thinks it is not: the label stays.
        let not_ui = verdict(Kind::Bug, 1, Size::S);
        let plan = labels(&not_ui, &s(&["ui"]), &[], &repo, &profile);
        assert!(plan.remove.is_empty());
        assert!(!plan.add.iter().any(|l| is_ui(l)));
        // A person's `ui` and a UI task: no second UI label.
        let mut ui = not_ui.clone();
        ui.ui = true;
        let plan = labels(&ui, &s(&["ui"]), &[], &repo, &profile);
        assert!(!plan.add.iter().any(|l| is_ui(l)));
        // A person removed triage's area:ui: it is not set again.
        let plan = labels(&ui, &[], &s(&["area:ui"]), &repo, &profile);
        assert!(!plan.add.iter().any(|l| is_ui(l)));
    }

    #[test]
    fn triages_own_area_ui_goes_when_the_task_is_no_ui_task_any_more() {
        let profile = Profile::default();
        let repo = s(&["area:ui", "bug", "priority:p1", "size:s"]);
        let now = s(&["bug", "priority:p1", "size:s", "area:ui"]);
        let plan = labels(&verdict(Kind::Bug, 1, Size::S), &now, &now, &repo, &profile);
        assert_eq!(plan.remove, s(&["area:ui"]));
        assert!(plan.add.is_empty());
        assert_eq!(plan.held, s(&["bug", "priority:p1", "size:s"]));
    }

    #[test]
    fn the_table_default_follows_the_makers_advice_per_size() {
        let ids = |list: &[&str]| list.iter().map(|&id| id.to_owned()).collect::<Vec<_>>();
        let sized = sized_worker_model;
        let claude = ids(&crate::agent::model::MODELS);
        for size in [Size::S, Size::M] {
            assert_eq!(
                sized(AgentKind::ClaudeCode, "opus", size, &claude).as_deref(),
                Some("sonnet")
            );
        }
        assert_eq!(sized(AgentKind::ClaudeCode, "opus", Size::L, &claude), None);
        assert_eq!(
            sized(AgentKind::ClaudeCode, "sonnet", Size::S, &claude),
            None,
            "never down to haiku"
        );
        assert_eq!(
            sized(AgentKind::ClaudeCode, "claude-opus-5-5", Size::S, &[]).as_deref(),
            Some("claude-sonnet-5-5")
        );
        let codex = ids(&crate::agent::model::CODEX_MODELS);
        assert_eq!(
            sized(AgentKind::Codex, "gpt-6.2-astra", Size::M, &codex).as_deref(),
            Some("gpt-6.2-sol")
        );
        assert_eq!(
            sized(AgentKind::Codex, "gpt-6.1-sol", Size::S, &codex),
            None,
            "never down to terra or luna"
        );
        let gemini = ids(&crate::agent::model::GEMINI_MODELS);
        assert_eq!(
            sized(AgentKind::Gemini, "pro", Size::S, &gemini).as_deref(),
            Some("flash")
        );
        assert_eq!(sized(AgentKind::Gemini, "pro", Size::M, &gemini), None);
        let agy = ids(&crate::agent::model::ANTIGRAVITY_MODELS);
        assert_eq!(
            sized(
                AgentKind::Antigravity,
                "gemini-4-neon-medium",
                Size::S,
                &agy
            )
            .as_deref(),
            Some("gemini-4-hydrogen-medium")
        );
        assert_eq!(
            sized(
                AgentKind::Antigravity,
                "gemini-4-neon-medium",
                Size::M,
                &agy
            ),
            None
        );
        assert_eq!(
            sized(
                AgentKind::Antigravity,
                "gemini-pro-orchestrator",
                Size::S,
                &agy
            )
            .as_deref(),
            Some("gemini-4-hydrogen-medium")
        );
        for kind in [AgentKind::OpenCode, AgentKind::Pi, AgentKind::Acp] {
            assert_eq!(sized(kind, "some/model", Size::S, &[]), None);
        }
    }

    #[test]
    fn small_tasks_get_one_tier_less() {
        assert_eq!(
            smaller_worker_model(AgentKind::ClaudeCode, "opus").as_deref(),
            Some("sonnet")
        );
        assert_eq!(smaller_worker_model(AgentKind::ClaudeCode, "sonnet"), None);
        assert_eq!(smaller_worker_model(AgentKind::ClaudeCode, "haiku"), None);
        assert_eq!(
            smaller_worker_model(AgentKind::Gemini, "pro").as_deref(),
            Some("flash")
        );
        assert_eq!(smaller_worker_model(AgentKind::Gemini, "flash"), None);
        let built_in: Vec<String> = crate::agent::model::CODEX_MODELS
            .iter()
            .map(|&id| id.to_owned())
            .collect();
        let codex = |id| smaller_codex(id, &built_in);
        assert_eq!(codex("gpt-6.2-astra").as_deref(), Some("gpt-6.2-sol"));
        assert_eq!(codex("gpt-6-astra").as_deref(), Some("gpt-6-sol"));
        assert_eq!(codex("gpt-6.1-sol").as_deref(), Some("gpt-6.1-terra"));
        assert_eq!(codex("gpt-5.6-sol").as_deref(), Some("gpt-5.6-terra"));
        // No gpt-6.2-terra in the list: the model stays.
        assert_eq!(codex("gpt-6.2-sol"), None);
        assert_eq!(codex("gpt-6-luna"), None);
        assert_eq!(codex("o9"), None);
        for model in &built_in {
            if let Some(smaller) = codex(model) {
                assert!(built_in.contains(&smaller), "{smaller} is a model of Codex");
            }
        }
    }

    #[test]
    fn size_s_is_small() {
        assert!(is_small(&s(&["size:s"])));
        assert!(is_small(&s(&["Size/S"])));
        assert!(!is_small(&s(&["size:m"])));
        assert!(!is_small(&[]));
    }

    #[test]
    fn triage_model_is_the_smallest_unless_chosen() {
        let mut chosen = crate::agent::model::WorkerModels::default();
        assert_eq!(model_for(AgentKind::ClaudeCode, &chosen), "haiku");
        assert_eq!(model_for(AgentKind::Gemini, &chosen), "flash-lite");
        assert_eq!(model_for(AgentKind::Codex, &chosen), "gpt-6-luna");
        chosen.claude_code = "sonnet".into();
        chosen.codex = "--yolo".into();
        assert_eq!(model_for(AgentKind::ClaudeCode, &chosen), "sonnet");
        assert_eq!(
            model_for(AgentKind::Codex, &chosen),
            "gpt-6-luna",
            "never a flag"
        );
        for kind in AgentKind::ALL.into_iter().filter(|k| k.reports_usage()) {
            let builtin = recommended_model(kind).to_owned();
            // Codex and Antigravity list what the installed CLI offers (kept on this computer),
            // so their built-in choice is checked against the built-in lists below.
            if !matches!(kind, AgentKind::Codex | AgentKind::Antigravity) {
                assert!(models(kind).contains(&builtin), "{kind:?}");
            }
        }
        assert!(crate::agent::model::CODEX_MODELS.contains(&recommended_model(AgentKind::Codex)));
        assert!(
            crate::agent::model::ANTIGRAVITY_MODELS
                .contains(&recommended_model(AgentKind::Antigravity))
        );
    }
}
