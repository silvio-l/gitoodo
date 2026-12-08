use super::*;
use crate::model::Issue;
use crate::status::{StatusInputs, resolve_status};
use time::OffsetDateTime;

const ALL: [Status; 5] = [
    Status::Open,
    Status::InProgress,
    Status::InReview,
    Status::Blocked,
    Status::NeedsUser,
];

fn mapping(entries: &[(&str, Status)]) -> StatusMapping {
    StatusMapping(entries.iter().map(|(l, s)| ((*l).to_owned(), *s)).collect())
}

fn labels(names: &[&str]) -> Vec<String> {
    names.iter().map(|s| (*s).to_owned()).collect()
}

/// The labels after applying `change` to `current`.
fn after(current: &[String], change: &LabelChange) -> Vec<String> {
    let mut out: Vec<String> = current
        .iter()
        .filter(|l| !change.remove.contains(l))
        .cloned()
        .collect();
    out.extend(change.add.iter().cloned());
    out
}

fn resolved(labels: Vec<String>, m: &StatusMapping) -> Status {
    let issue = Issue {
        repo: "acme/app".into(),
        number: 1,
        kind: IssueKind::Issue,
        title: "t".into(),
        body: String::new(),
        labels,
        assignees: Vec::new(),
        author: "a".into(),
        last_commenter: None,
        comments: 0,
        open: true,
        updated_at: OffsetDateTime::UNIX_EPOCH,
        html_url: String::new(),
    };
    let inputs = StatusInputs {
        pulls: &[],
        open_question: false,
    };
    resolve_status(&issue, m, inputs).status
}

#[test]
fn standard_status_replaces_the_previous_status_label() {
    let current = labels(&["bug", "status/in-progress"]);
    let change = status_change(&current, Status::InReview, &StatusMapping::default());
    assert_eq!(change.add, labels(&["status/in-review"]));
    assert_eq!(change.remove, labels(&["status/in-progress"]));
}

#[test]
fn mapped_label_is_set_and_the_standard_label_removed() {
    let m = mapping(&[("doing", Status::InProgress), ("review", Status::InReview)]);
    let current = labels(&["status/open", "bug"]);
    let change = status_change(&current, Status::InProgress, &m);
    assert_eq!(change.add, labels(&["doing"]));
    assert_eq!(change.remove, labels(&["status/open"]));
}

#[test]
fn a_fitting_label_stays_and_nothing_is_added() {
    let m = mapping(&[("Doing", Status::InProgress)]);
    let current = labels(&["doing", "review"]);
    let change = status_change(&current, Status::InProgress, &m);
    assert!(change.add.is_empty());
    assert!(change.remove.is_empty());
}

#[test]
fn standard_label_does_not_fit_when_the_target_is_mapped() {
    // The mapping tier wins, so a standard label alone would leave another mapped status in charge.
    let m = mapping(&[("doing", Status::InProgress), ("wait", Status::Blocked)]);
    let current = labels(&["status/in-progress", "wait"]);
    let change = status_change(&current, Status::InProgress, &m);
    assert_eq!(change.add, labels(&["doing"]));
    assert_eq!(change.remove, labels(&["wait"]));
}

#[test]
fn every_status_change_resolves_to_the_target() {
    let mappings = [
        StatusMapping::default(),
        mapping(&[("doing", Status::InProgress), ("wait", Status::Blocked)]),
        mapping(&[("triage", Status::Open), ("ask", Status::NeedsUser)]),
    ];
    let starts = [
        labels(&[]),
        labels(&["bug"]),
        labels(&["status/blocked", "status/needs-you", "feature"]),
        labels(&["doing", "status/open"]),
        labels(&["wait", "ask", "triage"]),
    ];
    for m in &mappings {
        for start in &starts {
            for target in ALL {
                let change = status_change(start, target, m);
                let result = after(start, &change);
                assert_eq!(
                    resolved(result.clone(), m),
                    target,
                    "{start:?} -> {target:?}"
                );
                // Other labels are never touched.
                for l in start.iter().filter(|l| status_of(l, m).is_none()) {
                    assert!(result.contains(l), "{l} lost");
                }
            }
        }
    }
}

#[test]
fn status_label_prefers_the_mapping() {
    let m = mapping(&[("b", Status::Blocked), ("a", Status::Blocked)]);
    assert_eq!(status_label(Status::Blocked, &m), "a");
    assert_eq!(status_label(Status::Open, &m), "status/open");
}

#[test]
fn normalized_trims_dedupes_and_drops_contradictions() {
    let change = LabelChange {
        add: labels(&[" bug ", "Bug", "", "ui", "docs"]),
        remove: labels(&["UI", "wontfix", "wontfix"]),
    }
    .normalized();
    assert_eq!(change.add, labels(&["bug", "docs"]));
    assert_eq!(change.remove, labels(&["wontfix"]));
    assert!(LabelChange::default().normalized().is_empty());
}

#[test]
fn orchestrated_issue_keeps_workflow_labels() {
    let current = vec!["in-review".to_owned(), "priority:p2".to_owned()];
    let change = status_change(&current, Status::InProgress, &StatusMapping::default());
    assert_eq!(change.add, ["in-progress"]);
    assert_eq!(change.remove, ["in-review"]);
}

fn renamed(entries: &[(&str, &str)]) -> Profile {
    Profile {
        names: entries
            .iter()
            .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
            .collect(),
        extra_labels: Vec::new(),
    }
}

#[test]
fn raising_swaps_the_priority_label_for_the_next_higher_one() {
    let profile = Profile::default();
    let moved = priority_change(&labels(&["bug", "priority:p2"]), PriorityStep::Up, &profile);
    assert_eq!((moved.from, moved.to), (2, 1));
    assert_eq!(moved.change.add, labels(&["priority:p1"]));
    assert_eq!(moved.change.remove, labels(&["priority:p2"]));
    let moved = priority_change(&labels(&["priority:p3"]), PriorityStep::Down, &profile);
    assert!(moved.change.is_empty(), "p3 is the lowest");
}

/// #1707: the batch edit sets a level straight away and leaves exactly that label.
#[test]
fn a_set_level_leaves_exactly_its_label() {
    let profile = Profile::default();
    let set = priority_change(
        &labels(&["bug", "priority:p3"]),
        PriorityStep::To(1),
        &profile,
    );
    assert_eq!((set.from, set.to), (3, 1));
    assert_eq!(set.change.add, labels(&["priority:p1"]));
    assert_eq!(set.change.remove, labels(&["priority:p3"]));
    let same = priority_change(&labels(&["priority:p1"]), PriorityStep::To(1), &profile);
    assert!(same.change.is_empty());
    // Same best level, but a second priority label: it goes.
    let tidy = priority_change(
        &labels(&["priority:p1", "priority:p3"]),
        PriorityStep::To(1),
        &profile,
    );
    assert!(tidy.change.add.is_empty());
    assert_eq!(tidy.change.remove, labels(&["priority:p3"]));
    let low = priority_change(&[], PriorityStep::To(9), &profile);
    assert_eq!(low.change.add, labels(&["priority:p3"]));
}

#[test]
fn an_issue_without_priority_starts_at_the_default() {
    let profile = Profile::default();
    let up = priority_change(&labels(&["typ:feature"]), PriorityStep::Up, &profile);
    assert_eq!((up.from, up.to), (catalog::PRIORITY_DEFAULT, 1));
    assert_eq!(up.change.add, labels(&["priority:p1"]));
    assert!(up.change.remove.is_empty());
    let down = priority_change(&[], PriorityStep::Down, &profile);
    assert_eq!(down.change.add, labels(&["priority:p3"]));
}

/// A bug without a priority label starts where the dispatcher puts it (#1635): at p1.
#[test]
fn a_bug_without_priority_starts_at_the_bug_priority() {
    let profile = Profile::default();
    let up = priority_change(&labels(&["bug"]), PriorityStep::Up, &profile);
    assert_eq!((up.from, up.to), (catalog::BUG_PRIORITY, 0));
    assert_eq!(up.change.add, labels(&["priority:p0"]));
    let down = priority_change(&labels(&["typ:bug"]), PriorityStep::Down, &profile);
    assert_eq!((down.from, down.to), (catalog::BUG_PRIORITY, 2));
    assert_eq!(down.change.add, labels(&["priority:p2"]));
}

#[test]
fn p0_cannot_be_raised_and_the_best_label_counts() {
    let profile = Profile::default();
    let top = priority_change(
        &labels(&["priority:p0", "priority:p2"]),
        PriorityStep::Up,
        &profile,
    );
    // Already at the top: nothing changes on the forge.
    assert_eq!((top.from, top.to), (0, 0));
    assert!(top.change.is_empty());
    let down = priority_change(
        &labels(&["priority:p1", "priority:p3"]),
        PriorityStep::Down,
        &profile,
    );
    // The best label sets the priority (as in the dispatcher's score): p1 goes to p2.
    assert_eq!(down.change.add, labels(&["priority:p2"]));
    assert_eq!(down.change.remove, labels(&["priority:p1", "priority:p3"]));
}

#[test]
fn renamed_and_legacy_priority_labels_are_read_and_the_profile_name_is_written() {
    let profile = renamed(&[("priority:p1", "P1 next")]);
    let moved = priority_change(&labels(&["prio:2"]), PriorityStep::Up, &profile);
    assert_eq!(moved.label, "P1 next");
    assert_eq!(moved.change.add, labels(&["P1 next"]));
    assert_eq!(moved.change.remove, labels(&["prio:2"]));
    let back = priority_change(&labels(&["P1 next"]), PriorityStep::Down, &profile);
    assert_eq!((back.from, back.to), (1, 2));
    assert_eq!(back.change.remove, labels(&["P1 next"]));
}
