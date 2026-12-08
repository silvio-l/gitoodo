//! Canonical (English) label names and the legacy names that map to them. The legacy table
//! (`aliases.tsv`) is the mapping source of the activation preview (#464). Apart from release
//! planning, which reads the legacy release labels (`release:muss` as `release:next`, see
//! `release::is_next_label`) and writes only the new name, nothing recognises legacy names, so a
//! repository is migrated by renaming its labels.

pub const READY: &str = "ready";
pub const BLOCKED: &str = "blocked";
pub const IN_PROGRESS: &str = "in-progress";
pub const IN_REVIEW: &str = "in-review";
pub const NEEDS_HUMAN: &str = "needs-human";
pub const NEEDS_CLARIFICATION: &str = "needs-clarification";
pub const STALLED: &str = "stalled";
/// Marks every open issue and pull request the classifier handles (#474); in no exclusive group.
pub const GITOODO: &str = "gitoodo";
pub const RELEASE_NEXT: &str = "release:next";
/// A person's own pull request handed over to Gitoodo's care; the person merges (#2376,
/// [`crate::care_order`]).
pub const CARE: &str = "gitoodo:care";
/// A person's own pull request handed over to Gitoodo's care with the explicit choice that
/// Gitoodo merges it (#2376).
pub const CARE_MERGE: &str = "gitoodo:care-merge";
pub const PRIORITY_DEFAULT: u32 = 2;
/// Where the question format is published for people who meet a Gitoodo question (#705).
pub const SPEC_URL: &str = "https://gitoodo.com/spec/questions/v2/";
/// The `needs-human` description when a repo links the spec (#705); forges allow 100 characters.
pub const NEEDS_HUMAN_LINKED: &str =
    "Waits for the maintainer. Questions: https://gitoodo.com/spec/questions/v2/";

/// Workflow statuses of an issue, ordered from earliest to latest. An issue without any of them
/// still waits for the intake.
pub const STATUSES: [&str; 4] = [READY, BLOCKED, IN_PROGRESS, IN_REVIEW];

/// Legacy label -> canonical label, for the activation preview and old configuration keys.
pub fn alias(name: &str) -> &str {
    include_str!("aliases.tsv")
        .lines()
        .find_map(|line| {
            let (old, new) = line.split_once('\t')?;
            old.eq_ignore_ascii_case(name).then_some(new)
        })
        .unwrap_or(name)
}

pub fn is_status(canonical: &str) -> bool {
    STATUSES.contains(&canonical)
}

/// Labels that say the classifier has already sorted an issue, besides the workflow statuses:
/// it waits for a human, is stalled, or is held on purpose (`extern`). Only an issue without any
/// of them still waits for the intake (#735). The legacy `prd` is no hold any more (#1816): it
/// marks an umbrella issue, which waits for its children like for any dependency
/// ([`super::umbrella`]).
pub const SORTED: [&str; 4] = [NEEDS_HUMAN, NEEDS_CLARIFICATION, STALLED, EXTERN];

/// Holds an issue out of the queue on purpose: it waits for something outside the project.
pub const EXTERN: &str = "extern";

/// The issue carrying this label counts as classified (#735).
pub fn is_sorted(canonical: &str) -> bool {
    is_status(canonical) || SORTED.contains(&canonical)
}

/// `priority:pN` (or legacy `prio:N`) -> N; `None` for other labels.
pub fn priority(canonical: &str) -> Option<u32> {
    canonical.strip_prefix("priority:p")?.parse().ok()
}

/// The priority a bug counts as when it carries no priority label (#1635): one step above the
/// default, so a reported bug goes before a feature of the same age. Other types keep the default.
pub const BUG_PRIORITY: u32 = 1;

/// The priority an issue's type implies (#1635): [`BUG_PRIORITY`] for a bug label (`bug`,
/// `typ:bug`, `type:bug`, `kind/bug`, …), `None` for every other type and without a type label.
pub fn type_priority<'a>(labels: impl IntoIterator<Item = &'a str>) -> Option<u32> {
    use crate::triage::output::Kind;
    labels
        .into_iter()
        .any(|l| crate::triage::plan::type_of(l) == Some(Kind::Bug))
        .then_some(BUG_PRIORITY)
}

/// The priority the dispatcher reads from an issue's canonical labels: the best priority label
/// wins; without one the type decides ([`type_priority`]), else [`PRIORITY_DEFAULT`]. A chosen
/// priority therefore always beats the one the type implies.
pub fn issue_priority<'a, I>(canonical: I) -> u32
where
    I: IntoIterator<Item = &'a str>,
    I::IntoIter: Clone,
{
    let labels = canonical.into_iter();
    labels
        .clone()
        .filter_map(priority)
        .min()
        .or_else(|| type_priority(labels))
        .unwrap_or(PRIORITY_DEFAULT)
}
