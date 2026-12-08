use super::*;
use crate::model::{ChecksState, Mergeable};

fn pull(number: u64, labels: &[&str]) -> PullStatus {
    PullStatus {
        number,
        title: format!("PR {number}"),
        html_url: format!("https://f/o/r/pulls/{number}"),
        linked_issues: Vec::new(),
        checks: ChecksState::None,
        failed_checks: Vec::new(),
        mergeable: Mergeable::Unknown,
        updated_at: None,
        author: "alice".into(),
        by_orchestrator: false,
        author_gone: false,
        outside_care: false,
        orphan: None,
        body: String::new(),
        labels: labels.iter().map(|l| (*l).to_owned()).collect(),
        head_branch: "feature/login".into(),
        draft: false,
        fork: false,
    }
}

const NO_LOGINS: &[String] = &[];

fn own() -> Own<'static> {
    Own {
        branch_prefix: "gitoodo",
        logins: NO_LOGINS,
    }
}

fn order(number: u64, merge_by: MergeBy) -> CareOrder {
    CareOrder {
        number,
        author: "alice".into(),
        head_branch: "feature/login".into(),
        merge_by,
    }
}

fn reason(verdict: &Verdict) -> Option<Refusal> {
    match verdict {
        Verdict::Refused { reason, .. } => Some(*reason),
        _ => None,
    }
}

#[test]
fn the_person_merges_unless_gitoodo_is_chosen() {
    let profile = Profile::default();
    let labels = |names: &[&str]| names.iter().map(|n| (*n).to_owned()).collect::<Vec<_>>();
    assert_eq!(requested(&labels(&["bug"]), &profile), None);
    assert_eq!(
        requested(&labels(&["gitoodo:care"]), &profile),
        Some(MergeBy::Person)
    );
    assert_eq!(
        requested(&labels(&["gitoodo:care-merge"]), &profile),
        Some(MergeBy::Gitoodo)
    );
    // Both set: the explicit merge choice wins.
    assert_eq!(
        requested(&labels(&["gitoodo:care", "gitoodo:care-merge"]), &profile),
        Some(MergeBy::Gitoodo)
    );
    assert_eq!(MergeBy::default(), MergeBy::Person);
}

#[test]
fn configured_label_names_are_read() {
    let mut profile = Profile::default();
    profile
        .names
        .insert(catalog::CARE.into(), "betreuen".into());
    assert_eq!(
        requested(&["betreuen".to_owned()], &profile),
        Some(MergeBy::Person)
    );
}

#[test]
fn an_own_open_pull_of_a_writer_is_accepted() {
    let p = pull(4, &["gitoodo:care"]);
    for permission in [Permission::Write, Permission::Maintain, Permission::Admin] {
        assert_eq!(
            screen(&p, Some(permission), &Profile::default(), own()),
            Verdict::Accepted(order(4, MergeBy::Person))
        );
    }
}

#[test]
fn readers_and_unknown_rights_are_refused() {
    let p = pull(4, &["gitoodo:care"]);
    for permission in [None, Some(Permission::Read), Some(Permission::Unknown)] {
        assert_eq!(
            reason(&screen(&p, permission, &Profile::default(), own())),
            Some(Refusal::NoWriteAccess)
        );
    }
}

#[test]
fn drafts_forks_and_worker_pulls_are_refused() {
    let profile = Profile::default();
    let write = Some(Permission::Admin);
    let mut draft = pull(1, &["gitoodo:care"]);
    draft.draft = true;
    assert_eq!(
        reason(&screen(&draft, write, &profile, own())),
        Some(Refusal::Draft)
    );
    let mut fork = pull(2, &["gitoodo:care"]);
    fork.fork = true;
    assert_eq!(
        reason(&screen(&fork, write, &profile, own())),
        Some(Refusal::Fork)
    );
    let mut nameless = pull(3, &["gitoodo:care"]);
    nameless.head_branch.clear();
    assert_eq!(
        reason(&screen(&nameless, write, &profile, own())),
        Some(Refusal::Fork)
    );
    let mut worker = pull(5, &["gitoodo:care"]);
    worker.head_branch = "gitoodo/12-fix".into();
    assert_eq!(
        reason(&screen(&worker, write, &profile, own())),
        Some(Refusal::WorkerPull)
    );
    // `gitoodo-old/…` is no worker branch of the prefix `gitoodo`.
    worker.head_branch = "gitoodo-old/12".into();
    assert!(matches!(
        screen(&worker, write, &profile, own()),
        Verdict::Accepted(_)
    ));
    let mut bot = pull(6, &["gitoodo:care"]);
    bot.by_orchestrator = true;
    assert_eq!(
        reason(&screen(&bot, write, &profile, own())),
        Some(Refusal::WorkerPull)
    );
    let logins = ["Gitoodo-Bot".to_owned()];
    let by_login = Own {
        branch_prefix: "gitoodo",
        logins: &logins,
    };
    let mut account = pull(7, &["gitoodo:care"]);
    account.author = "gitoodo-bot".into();
    assert_eq!(
        reason(&screen(&account, write, &profile, by_login)),
        Some(Refusal::WorkerPull)
    );
    let mut anonymous = pull(8, &["gitoodo:care"]);
    anonymous.author = " ".into();
    assert_eq!(
        reason(&screen(&anonymous, write, &profile, own())),
        Some(Refusal::UnknownAuthor)
    );
}

#[test]
fn without_a_label_there_is_no_order() {
    assert_eq!(
        screen(
            &pull(4, &["bug"]),
            Some(Permission::Admin),
            &Profile::default(),
            own()
        ),
        Verdict::None
    );
}

#[test]
fn repeated_detection_reports_nothing_new() {
    let now = vec![Verdict::Accepted(order(4, MergeBy::Person))];
    let first = changes(&BTreeMap::new(), &now, &[4]);
    assert_eq!(first, [Change::Started(order(4, MergeBy::Person))]);
    let kept = accepted(&now);
    assert!(changes(&kept, &now, &[4]).is_empty());
    assert!(changes(&kept, &now, &[4]).is_empty());
}

#[test]
fn removing_the_label_withdraws_and_re_adding_starts_again() {
    let before = accepted(&[Verdict::Accepted(order(4, MergeBy::Person))]);
    assert_eq!(
        changes(&before, &[], &[4]),
        [Change::Ended {
            number: 4,
            reason: EndReason::Withdrawn
        }]
    );
    let again = [Verdict::Accepted(order(4, MergeBy::Person))];
    assert_eq!(
        changes(&BTreeMap::new(), &again, &[4]),
        [Change::Started(order(4, MergeBy::Person))]
    );
}

#[test]
fn a_closed_pull_ends_as_closed_and_a_refusal_ends_with_its_reason() {
    let before = accepted(&[
        Verdict::Accepted(order(4, MergeBy::Person)),
        Verdict::Accepted(order(5, MergeBy::Person)),
    ]);
    let now = [Verdict::Refused {
        number: 5,
        merge_by: MergeBy::Person,
        reason: Refusal::Draft,
    }];
    assert_eq!(
        changes(&before, &now, &[5]),
        [
            Change::Ended {
                number: 4,
                reason: EndReason::Closed
            },
            Change::Ended {
                number: 5,
                reason: EndReason::Refused(Refusal::Draft)
            },
        ]
    );
}

#[test]
fn a_new_refused_pull_starts_nothing() {
    let now = [Verdict::Refused {
        number: 9,
        merge_by: MergeBy::Gitoodo,
        reason: Refusal::Fork,
    }];
    assert!(changes(&BTreeMap::new(), &now, &[9]).is_empty());
}

#[test]
fn the_merge_choice_change_is_reported() {
    let before = accepted(&[Verdict::Accepted(order(4, MergeBy::Person))]);
    let now = [Verdict::Accepted(order(4, MergeBy::Gitoodo))];
    assert_eq!(
        changes(&before, &now, &[4]),
        [Change::MergeChanged {
            number: 4,
            merge_by: MergeBy::Gitoodo
        }]
    );
}

#[test]
fn the_app_writes_exactly_the_chosen_order() {
    let profile = Profile::default();
    let present = |names: &[&str]| names.iter().map(|n| (*n).to_owned()).collect::<Vec<_>>();
    let hand_over = label_change(&present(&["bug"]), Some(MergeBy::Person), &profile);
    assert_eq!(
        (hand_over.add, hand_over.remove),
        (vec!["gitoodo:care".to_owned()], vec![])
    );
    let choose_merge = label_change(
        &present(&["gitoodo:care"]),
        Some(MergeBy::Gitoodo),
        &profile,
    );
    assert_eq!(
        (choose_merge.add, choose_merge.remove),
        (
            vec!["gitoodo:care-merge".to_owned()],
            vec!["gitoodo:care".to_owned()]
        )
    );
    let withdraw = label_change(
        &present(&["gitoodo:care", "gitoodo:care-merge", "bug"]),
        None,
        &profile,
    );
    assert!(withdraw.add.is_empty());
    assert_eq!(withdraw.remove, ["gitoodo:care", "gitoodo:care-merge"]);
    assert!(label_change(&present(&["gitoodo:care"]), Some(MergeBy::Person), &profile).is_empty());
    // What the app writes is what the forge's label reads back.
    for want in [None, Some(MergeBy::Person), Some(MergeBy::Gitoodo)] {
        let start = present(&["gitoodo:care", "x"]);
        let change = label_change(&start, want, &profile);
        let mut after: Vec<String> = start
            .into_iter()
            .filter(|l| !change.remove.contains(l))
            .collect();
        after.extend(change.add);
        assert_eq!(requested(&after, &profile), want);
    }
}

#[test]
fn the_app_uses_configured_names() {
    let mut profile = Profile::default();
    profile
        .names
        .insert(catalog::CARE_MERGE.into(), "betreuen+merge".into());
    let change = label_change(&[], Some(MergeBy::Gitoodo), &profile);
    assert_eq!(change.add, ["betreuen+merge"]);
}

#[test]
fn the_catalog_creates_both_labels() {
    let names: Vec<String> = Profile::default()
        .catalog()
        .into_iter()
        .map(|l| l.name)
        .collect();
    assert!(names.iter().any(|n| n == catalog::CARE));
    assert!(names.iter().any(|n| n == catalog::CARE_MERGE));
}

#[test]
fn assess_tells_whether_an_unlabelled_pull_would_be_taken() {
    let profile = Profile::default();
    let write = Some(Permission::Write);
    // Not handed over yet: judged as if it carried the label.
    assert_eq!(assess(&pull(1, &[]), write, &profile, own()), None);
    assert_eq!(
        assess(&pull(1, &["bug"]), Some(Permission::Read), &profile, own()),
        Some(Refusal::NoWriteAccess)
    );
    let mut draft = pull(2, &[]);
    draft.draft = true;
    assert_eq!(assess(&draft, write, &profile, own()), Some(Refusal::Draft));
    let mut fork = pull(3, &["gitoodo:care"]);
    fork.fork = true;
    assert_eq!(assess(&fork, write, &profile, own()), Some(Refusal::Fork));
    let mut worker = pull(4, &[]);
    worker.head_branch = "gitoodo/12-fix".into();
    assert_eq!(
        assess(&worker, write, &profile, own()),
        Some(Refusal::WorkerPull)
    );
    // The explicit merge choice is judged the same way.
    assert_eq!(
        assess(&pull(5, &["gitoodo:care-merge"]), write, &profile, own()),
        None
    );
}

#[test]
fn a_deleted_author_is_judged_by_who_handed_it_over() {
    let profile = Profile::default();
    let mut ghost = pull(6, &["gitoodo:care"]);
    ghost.author = "Ghost".into();
    ghost.author_gone = true;
    // The permission is the handing person's: a writer's handover is taken.
    assert!(matches!(
        screen(&ghost, Some(Permission::Write), &profile, own()),
        Verdict::Accepted(_)
    ));
    for permission in [None, Some(Permission::Read)] {
        assert_eq!(
            reason(&screen(&ghost, permission, &profile, own())),
            Some(Refusal::AuthorGone)
        );
    }
    // Drafts, forks and worker pulls stay refused for their own reason.
    let mut draft = ghost.clone();
    draft.draft = true;
    assert_eq!(
        reason(&screen(&draft, Some(Permission::Write), &profile, own())),
        Some(Refusal::Draft)
    );
}

#[test]
fn outside_the_care_is_a_persons_pull_without_a_care_label() {
    let profile = Profile::default();
    assert!(outside(&pull(1, &["bug"]), &profile, own()));
    assert!(!outside(&pull(2, &["gitoodo:care"]), &profile, own()));
    assert!(!outside(&pull(3, &["gitoodo:care-merge"]), &profile, own()));
    let mut worker = pull(4, &[]);
    worker.head_branch = "gitoodo/12-fix".into();
    assert!(!outside(&worker, &profile, own()));
    let mut bot = pull(5, &[]);
    bot.by_orchestrator = true;
    assert!(!outside(&bot, &profile, own()));
}
