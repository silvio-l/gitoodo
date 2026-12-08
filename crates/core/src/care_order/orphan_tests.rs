use super::*;
use crate::model::{ChecksState, Mergeable};
use time::macros::datetime;

fn pull(number: u64) -> PullStatus {
    PullStatus {
        number,
        title: format!("PR {number}"),
        html_url: format!("https://f/o/r/pulls/{number}"),
        linked_issues: Vec::new(),
        checks: ChecksState::Success,
        failed_checks: Vec::new(),
        mergeable: Mergeable::Yes,
        updated_at: None,
        author: "alice".into(),
        by_orchestrator: false,
        author_gone: false,
        outside_care: false,
        orphan: None,
        body: String::new(),
        labels: Vec::new(),
        head_branch: "feature/login".into(),
        draft: false,
        fork: false,
    }
}

fn ghost(number: u64) -> PullStatus {
    PullStatus {
        author: "Ghost".into(),
        author_gone: true,
        ..pull(number)
    }
}

const NO_LOGINS: &[String] = &[];

fn own() -> Own<'static> {
    Own {
        branch_prefix: "gitoodo",
        logins: NO_LOGINS,
    }
}

fn comment(author: &str, body: &str) -> Comment {
    Comment {
        id: 1,
        author: author.into(),
        body: body.into(),
        created_at: datetime!(2026-11-30 10:00 UTC),
        html_url: String::new(),
    }
}

fn entry(mark: Mark, head: &str) -> Entry {
    Entry {
        mark,
        head: head.into(),
        question: None,
        at: 0,
    }
}

#[test]
fn only_a_persons_ready_pull_outside_the_care_is_a_candidate() {
    let profile = Profile::default();
    assert!(candidate(&pull(1), &profile, own()));
    assert!(candidate(&ghost(1), &profile, own()));
    let draft = PullStatus {
        draft: true,
        ..ghost(2)
    };
    let fork = PullStatus {
        fork: true,
        ..ghost(3)
    };
    let worker = PullStatus {
        head_branch: "gitoodo/12-fix".into(),
        ..pull(4)
    };
    let cared = PullStatus {
        labels: vec!["gitoodo:care".into()],
        ..pull(5)
    };
    for pull in [draft, fork, worker, cared] {
        assert!(!candidate(&pull, &profile, own()), "#{}", pull.number);
    }
}

#[test]
fn quiet_means_neither_an_update_nor_a_commit_for_three_days() {
    let now = datetime!(2026-11-30 12:00 UTC);
    let old = Some(now - NO_ACTIVITY);
    let fresh = Some(now - NO_ACTIVITY + time::Duration::hours(1));
    assert_eq!(NO_ACTIVITY, time::Duration::days(3));
    assert!(quiet(old, old, now));
    assert!(
        quiet(old, None, now),
        "a head without a date: the update decides"
    );
    assert!(!quiet(fresh, old, now));
    assert!(!quiet(old, fresh, now), "a newer commit counts as activity");
    assert!(
        !quiet(None, old, now),
        "without the update nothing is quiet"
    );
}

#[test]
fn a_deleted_authors_pull_is_adopted_once_and_never_again() {
    let pull = ghost(7);
    assert_eq!(step(&pull, None, "abc", false, false), Step::Adopt);
    assert_eq!(
        step(
            &pull,
            Some(&entry(Mark::Adopted, "abc")),
            "abc",
            true,
            false
        ),
        Step::Skip
    );
    assert_eq!(
        step(&pull, Some(&entry(Mark::Left, "abc")), "def", true, false),
        Step::Skip
    );
    assert_eq!(
        step(&pull, None, "abc", true, true),
        Step::Skip,
        "the note of an earlier adoption keeps a removed label removed"
    );
}

#[test]
fn a_quiet_living_authors_pull_is_asked_once_per_head() {
    let pull = pull(8);
    assert_eq!(step(&pull, None, "abc", false, false), Step::Skip);
    let id = question_id(8, "abcdef0123456789");
    assert_eq!(id, "orphan-pull-8-abcdef012345");
    assert_eq!(
        step(&pull, None, "abcdef0123456789", true, false),
        Step::Ask(id)
    );
    let asked = entry(Mark::Asked, "abc");
    assert_eq!(step(&pull, Some(&asked), "abc", true, false), Step::Skip);
    let left = entry(Mark::Left, "abc");
    assert_eq!(step(&pull, Some(&left), "abc", true, false), Step::Skip);
    assert_eq!(
        step(&pull, Some(&left), "new", true, false),
        Step::Ask(question_id(8, "new")),
        "a new push asks again"
    );
}

#[test]
fn taking_over_is_recommended_only_for_failing_checks_or_a_conflict() {
    assert_eq!(recommendation(&pull(1)), "d");
    let failing = PullStatus {
        checks: ChecksState::Failure,
        ..pull(1)
    };
    let conflict = PullStatus {
        mergeable: Mergeable::Conflict,
        ..pull(1)
    };
    assert_eq!(recommendation(&failing), "a");
    assert_eq!(recommendation(&conflict), "a");
}

#[test]
fn the_question_renders_in_every_language_and_reads_every_answer_back() {
    let pull = pull(9);
    let id = question_id(9, "abc");
    for locale in Locale::ALL {
        let block = question(&pull, &id, locale).unwrap();
        let parsed = parse_questions(&block);
        assert_eq!(parsed.len(), 1, "{locale:?}");
        assert_eq!(parsed[0].id, id);
        assert_eq!(parsed[0].kind, BlockKind::Approval);
        assert_eq!(
            parsed[0].questions[0].options.as_ref().map(Vec::len),
            Some(4),
            "{locale:?}"
        );
        assert!(!adopted_note(locale, "gitoodo:care-merge").contains("{label}"));
    }
    let block = question(&pull, &id, Locale::En).unwrap();
    let trusted = |login: &str| login == "maik";
    for (reply, want) in [
        ("1a", Decision::TakeOver(MergeBy::Gitoodo)),
        ("1b", Decision::TakeOver(MergeBy::Person)),
        ("1c", Decision::Close),
        ("1d", Decision::Leave),
    ] {
        let comments = [comment("bot", &block), comment("maik", reply)];
        assert_eq!(answer_of(&comments, &id, &trusted), Some(want), "{reply}");
    }
    let untrusted = [comment("bot", &block), comment("eve", "1c")];
    assert_eq!(answer_of(&untrusted, &id, &trusted), None);
    assert_eq!(answer_of(&[comment("bot", &block)], &id, &trusted), None);
}

#[test]
fn the_adoption_note_names_the_label_and_is_found_again() {
    let note = adopted_note(Locale::De, "gitoodo:care-merge");
    assert!(note.contains("`gitoodo:care-merge`"));
    assert!(crate::authorship::is_automated(&note));
    assert!(adopted_before(&[comment("bot", &note)]));
    assert!(!adopted_before(&[comment("bot", "hello")]));
}

#[test]
fn the_book_keeps_open_pulls_only() {
    let mut book = Book::default();
    book.pulls
        .insert(key("a", "o/r", 1), entry(Mark::Left, "abc"));
    book.pulls
        .insert(key("a", "o/r", 2), entry(Mark::Asked, "abc"));
    book.pulls
        .insert(key("a", "o/other", 3), entry(Mark::Adopted, "abc"));
    assert!(book.keep_open("a", "o/r", &[2]));
    assert_eq!(book.mark("a", "o/r", 1), None);
    assert_eq!(book.mark("a", "o/r", 2), Some(Mark::Asked));
    assert_eq!(book.mark("a", "o/other", 3), Some(Mark::Adopted));
    assert!(!book.keep_open("a", "o/r", &[2]));
}
