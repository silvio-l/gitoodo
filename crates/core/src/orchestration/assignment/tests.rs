use super::*;
use crate::model::Issue;
use time::Duration;

const NOW: OffsetDateTime = time::macros::datetime!(2026-11-19 12:00 UTC);

fn item(number: u64, labels: &[&str]) -> ManagedIssue {
    ManagedIssue {
        issue: Issue {
            repo: "owner/repo".into(),
            number,
            kind: IssueKind::Issue,
            title: format!("Issue {number}"),
            body: String::new(),
            labels: labels.iter().map(|s| (*s).to_owned()).collect(),
            assignees: vec![],
            author: "alice".into(),
            last_commenter: None,
            comments: 0,
            open: true,
            updated_at: NOW,
            html_url: format!("https://forge/owner/repo/issues/{number}"),
        },
        milestone: None,
        milestone_title: None,
        created_at: NOW - Duration::days(10),
        closed_at: None,
        issue_type: None,
    }
}

fn milestone(id: u64, title: &str, open: bool) -> Milestone {
    Milestone {
        id,
        title: title.into(),
        open,
        ..Milestone::default()
    }
}

fn cond(attribute: &str, value: &str) -> Condition {
    Condition::of(attribute, value)
}

fn bounds(attribute: &str, at_least: Option<u32>, at_most: Option<u32>) -> Condition {
    Condition {
        attribute: attribute.into(),
        at_least,
        at_most,
        ..Condition::default()
    }
}

fn rule(id: &str, combine: Combine, conditions: Vec<Condition>, effect: Effect) -> AssignmentRule {
    AssignmentRule {
        id: id.into(),
        name: String::new(),
        enabled: true,
        combine,
        conditions,
        target: Target::Next,
        effect,
        template: None,
    }
}

fn planned(
    rules: &[AssignmentRule],
    issues: &[ManagedIssue],
    milestones: &[Milestone],
    memory: &RepoMemory,
) -> Vec<(u64, Place, String)> {
    plan(
        rules,
        issues,
        &Releases::new(milestones),
        &Profile::default(),
        memory,
        NOW,
    )
    .planned
    .into_iter()
    .map(|p| (p.issue, p.place, p.rule))
    .collect()
}

/// The numbers one condition matches among a fixed set of issues (no milestone: `release:next`).
fn matched(condition: Condition) -> Vec<u64> {
    let mut bug = item(1, &["Bug"]);
    bug.issue.author = "Bob".into();
    let mut old = item(2, &["priority:p1"]);
    old.created_at = NOW - Duration::days(40);
    let mut typed = item(3, &["priority:p0"]);
    typed.issue_type = Some("Feature".into());
    typed.created_at = NOW - Duration::hours(5);
    let mut closed = item(4, &["bug"]);
    closed.issue.open = false;
    let mut parent = item(5, &["release:next"]);
    parent.issue.open = false;
    let mut follow = item(6, &[]);
    follow.issue.body = "Some text.\n\nFollow-up of #5".into();
    let mut orphan = item(7, &[]);
    orphan.issue.body = "Folge von #99".into();
    let issues = [bug, old, typed, closed, parent, follow, orphan];
    let rules = [rule("r", Combine::All, vec![condition], Effect::Assign)];
    planned(&rules, &issues, &[], &RepoMemory::default())
        .into_iter()
        .map(|(n, _, _)| n)
        .collect()
}

#[test]
fn every_attribute_matches_what_it_says() {
    type Case<'a> = (&'a str, Condition, Vec<u64>);
    let cases: Vec<Case> = vec![
        ("label, any case", cond("label", "bug"), vec![1]),
        (
            "label by catalog name",
            cond("label", "priority:p1"),
            vec![2],
        ),
        ("state open", cond("state", "open"), vec![1, 2, 3, 6, 7]),
        (
            "state closed reaches closed issues",
            cond("state", "closed"),
            vec![4],
        ),
        (
            "author, any case and with @",
            cond("author", "@bob"),
            vec![1],
        ),
        (
            "origin: any follow-up",
            cond("origin", "follow_up"),
            vec![6, 7],
        ),
        (
            "origin: a follow-up of an issue in a release",
            cond("origin", "follow_up_in_release"),
            vec![6],
        ),
        (
            "age at least 30 days",
            bounds("age", Some(30), None),
            vec![2],
        ),
        ("age at most one day", bounds("age", None, Some(1)), vec![3]),
        (
            "age between",
            bounds("age", Some(5), Some(20)),
            vec![1, 6, 7],
        ),
        ("priority exact", cond("priority", "p1"), vec![2]),
        (
            "priority at most p1",
            bounds("priority", None, Some(1)),
            vec![2, 3],
        ),
        (
            "priority at least p1",
            bounds("priority", Some(1), None),
            vec![2],
        ),
        ("native issue type", cond("issue_type", "feature"), vec![3]),
    ];
    for (name, condition, want) in cases {
        assert_eq!(matched(condition), want, "{name}");
    }
}

#[test]
fn all_needs_every_condition_and_any_one_of_them() {
    let issues = [
        item(1, &["bug", "priority:p0"]),
        item(2, &["bug"]),
        item(3, &["priority:p0"]),
        item(4, &[]),
    ];
    let conditions = vec![cond("label", "bug"), cond("priority", "p0")];
    let numbers = |combine| -> Vec<u64> {
        planned(
            &[rule("r", combine, conditions.clone(), Effect::Assign)],
            &issues,
            &[],
            &RepoMemory::default(),
        )
        .into_iter()
        .map(|(n, _, _)| n)
        .collect()
    };
    assert_eq!(numbers(Combine::All), [1]);
    assert_eq!(numbers(Combine::Any), [1, 2, 3]);
}

#[test]
fn issues_in_a_release_or_a_sprint_and_pulls_are_left_alone() {
    let mut in_release = item(1, &["bug"]);
    in_release.milestone = Some(3);
    let mut in_sprint = item(2, &["bug"]);
    in_sprint.milestone = Some(4);
    let mut pull = item(5, &["bug"]);
    pull.issue.kind = IssueKind::Pull;
    let issues = [
        in_release,
        in_sprint,
        item(3, &["bug", "release:next"]),
        item(4, &["bug", "release:muss"]),
        pull,
        item(6, &["bug"]),
    ];
    let milestones = [milestone(3, "v1.0", true), milestone(4, "Sprint 3", true)];
    let rules = [rule(
        "r",
        Combine::All,
        vec![cond("label", "bug")],
        Effect::Assign,
    )];
    assert_eq!(
        planned(&rules, &issues, &milestones, &RepoMemory::default()),
        [(6, Place::Milestone { id: 3 }, "r".into())]
    );
}

#[test]
fn the_first_enabled_valid_rule_decides() {
    let mut off = rule(
        "off",
        Combine::All,
        vec![cond("label", "bug")],
        Effect::Assign,
    );
    off.enabled = false;
    let broken = rule(
        "broken",
        Combine::All,
        vec![cond("colour", "red")],
        Effect::Assign,
    );
    let suggest = rule(
        "suggest",
        Combine::All,
        vec![cond("label", "bug")],
        Effect::Suggest,
    );
    let assign = rule(
        "assign",
        Combine::All,
        vec![cond("label", "bug")],
        Effect::Assign,
    );
    let rules = [off, broken, suggest, assign];
    let plan = plan(
        &rules,
        &[item(1, &["bug"])],
        &Releases::new(&[]),
        &Profile::default(),
        &RepoMemory::default(),
        NOW,
    );
    assert_eq!(plan.planned.len(), 1);
    assert_eq!(
        (plan.planned[0].rule.as_str(), plan.planned[0].effect),
        ("suggest", Effect::Suggest)
    );
    assert_eq!(plan.skipped.len(), 1, "{:?}", plan.skipped);
    assert_eq!(plan.skipped[0].code, "unknown_attribute");
}

#[test]
fn the_target_is_the_next_release_a_named_one_or_the_parent_s() {
    let next = |milestones: &[Milestone]| {
        planned(
            &[rule(
                "r",
                Combine::All,
                vec![cond("label", "bug")],
                Effect::Assign,
            )],
            &[item(1, &["bug"])],
            milestones,
            &RepoMemory::default(),
        )
    };
    // Without a version the next release is `release:next`, else its milestone.
    assert_eq!(next(&[])[0].1, Place::Next);
    assert_eq!(next(&[milestone(4, "Sprint 3", true)])[0].1, Place::Next);
    assert_eq!(
        next(&[milestone(2, "v1.1", true), milestone(3, "v1.2", true)])[0].1,
        Place::Milestone { id: 2 }
    );
    // A tie between two next releases is not guessed.
    assert!(next(&[milestone(2, "v1.1", true), milestone(3, "1.1", true)]).is_empty());

    let mut named = rule(
        "n",
        Combine::All,
        vec![cond("label", "bug")],
        Effect::Assign,
    );
    named.target = Target::Named {
        title: "v1.2".into(),
    };
    let milestones = [milestone(2, "v1.1", true), milestone(3, "v1.2", true)];
    let plan_named = plan(
        std::slice::from_ref(&named),
        &[item(1, &["bug"])],
        &Releases::new(&milestones),
        &Profile::default(),
        &RepoMemory::default(),
        NOW,
    );
    assert_eq!(plan_named.planned[0].place, Place::Milestone { id: 3 });
    // A named release that is closed or gone: the rule is skipped with a warning.
    let gone = plan(
        &[named],
        &[item(1, &["bug"])],
        &Releases::new(&[milestone(3, "v1.2", false)]),
        &Profile::default(),
        &RepoMemory::default(),
        NOW,
    );
    assert!(gone.planned.is_empty());
    assert_eq!(gone.skipped[0].code, "unknown_release");

    // The parent's release: its open release milestone, or the next release by label.
    let follow_ups = [Template::FollowUps.rule()];
    let mut parent = item(1, &[]);
    parent.milestone = Some(3);
    let mut follow = item(2, &[]);
    follow.issue.body = "Follow-up of #1".into();
    assert_eq!(
        planned(
            &follow_ups,
            &[parent.clone(), follow.clone()],
            &milestones,
            &RepoMemory::default()
        ),
        [(2, Place::Milestone { id: 3 }, "follow_ups".into())],
        "a later release, not only the next one"
    );
    let closed = [milestone(3, "v1.2", false)];
    assert!(
        planned(
            &follow_ups,
            &[parent, follow.clone()],
            &closed,
            &RepoMemory::default()
        )
        .is_empty(),
        "a released parent takes nobody along"
    );
    let labelled = item(1, &["release:next"]);
    assert_eq!(
        planned(
            &follow_ups,
            &[labelled, follow],
            &[],
            &RepoMemory::default()
        ),
        [(2, Place::Next, "follow_ups".into())]
    );
}

/// The templates enabled by default reproduce the earlier fixed behaviour: follow-ups of an
/// issue in the next release milestone join it (see also `milestone_followups_match_label_sync`
/// in the orchestration tests), open `priority:p0` issues are in the next release (with release
/// planning on), closed or less urgent ones are not.
#[test]
fn the_default_templates_reproduce_the_fixed_rules() {
    let on = default_rules(true);
    assert_eq!(
        on.iter().map(|r| r.template).collect::<Vec<_>>(),
        [Some(Template::FollowUps), Some(Template::Urgent)]
    );
    assert!(on.iter().all(|r| r.enabled && r.effect == Effect::Assign));
    assert_eq!(
        default_rules(false).len(),
        1,
        "no urgent rule without release planning"
    );
    let mut closed = item(2, &["priority:p0"]);
    closed.issue.open = false;
    let issues = [item(1, &["priority:p0"]), closed, item(3, &["priority:p1"])];
    let milestones = [milestone(9, "v2.0", true)];
    assert_eq!(
        planned(&on, &issues, &milestones, &RepoMemory::default()),
        [(1, Place::Milestone { id: 9 }, "urgent".into())]
    );
    assert_eq!(
        planned(&on, &issues, &[], &RepoMemory::default()),
        [(1, Place::Next, "urgent".into())]
    );
    assert!(planned(&default_rules(false), &issues, &[], &RepoMemory::default()).is_empty());
    // Bugs is offered, not on by default, and suggests.
    let bugs = Template::Bugs.rule();
    assert_eq!(bugs.effect, Effect::Suggest);
    let mut typed = item(5, &[]);
    typed.issue_type = Some("Bug".into());
    let got: Vec<u64> = planned(
        &[bugs],
        &[item(4, &["kind/bug"]), typed, item(6, &["feature"])],
        &[],
        &RepoMemory::default(),
    )
    .into_iter()
    .map(|(n, _, _)| n)
    .collect();
    assert_eq!(got, [4, 5]);
    assert!(validate(&templates()).is_empty());
}

#[test]
fn validation_refuses_what_cannot_work() {
    let ok = rule(
        "a",
        Combine::All,
        vec![cond("label", "bug")],
        Effect::Assign,
    );
    assert!(validate(std::slice::from_ref(&ok)).is_empty());
    let codes = |rules: &[AssignmentRule]| -> Vec<(String, String)> {
        validate(rules)
            .into_iter()
            .map(|p| (p.field, p.code))
            .collect()
    };
    let pair = |f: &str, c: &str| (f.to_owned(), c.to_owned());
    assert_eq!(
        codes(&[rule("a", Combine::All, vec![], Effect::Assign)]),
        [pair("rules[0].conditions", "empty")]
    );
    assert_eq!(
        codes(&[rule(
            "a",
            Combine::All,
            vec![cond("milestone", "x")],
            Effect::Assign
        )]),
        [pair(
            "rules[0].conditions[0].attribute",
            "unknown_attribute"
        )]
    );
    let bad = vec![
        cond("label", " "),
        cond("state", "merged"),
        cond("origin", "parent"),
        bounds("age", None, None),
        bounds("age", Some(9), Some(3)),
        cond("priority", "high"),
        Condition::default(),
    ];
    assert_eq!(
        codes(&[rule("a", Combine::Any, bad, Effect::Assign)]),
        [
            pair("rules[0].conditions[0].value", "missing_value"),
            pair("rules[0].conditions[1].value", "invalid_value"),
            pair("rules[0].conditions[2].value", "invalid_value"),
            pair("rules[0].conditions[3].at_least", "missing_value"),
            pair("rules[0].conditions[4].at_least", "invalid_value"),
            pair("rules[0].conditions[5].value", "invalid_value"),
            pair("rules[0].conditions[6].attribute", "missing_attribute"),
        ]
    );
    let mut sprint = ok.clone();
    sprint.id = "b".into();
    sprint.target = Target::Named {
        title: "Sprint 4".into(),
    };
    let mut blank = ok.clone();
    blank.id = " ".into();
    assert_eq!(
        codes(&[ok.clone(), ok.clone(), sprint, blank]),
        [
            pair("rules[1].id", "duplicate"),
            pair("rules[2].target.title", "not_a_release"),
            pair("rules[3].id", "empty"),
        ]
    );
    let too_many: Vec<AssignmentRule> = (0..=MAX_RULES)
        .map(|n| {
            rule(
                &format!("r{n}"),
                Combine::All,
                vec![cond("label", "x")],
                Effect::Assign,
            )
        })
        .collect();
    assert_eq!(codes(&too_many), [pair("rules", "too_many")]);
    // A named release must be open on the forge.
    let mut named = ok;
    named.target = Target::Named {
        title: "v3.0".into(),
    };
    let rules = [named];
    assert!(check_releases(&rules, &[milestone(1, "v3.0", true)]).is_empty());
    assert_eq!(
        check_releases(&rules, &[milestone(1, "v3.0", false)])[0].code,
        "unknown_release"
    );
}

/// A config written by a newer version with an attribute this one does not know still loads;
/// the rule is only skipped.
#[test]
fn an_unknown_attribute_loads_and_is_skipped() {
    let json = r#"[{"id":"x","conditions":[{"attribute":"reactions","at_least":3}],
        "target":{"kind":"next"},"effect":"assign"},
        {"id":"y","conditions":[{"attribute":"label","value":"bug"}],
        "target":{"kind":"named","title":"v1.0"},"effect":"suggest","enabled":false}]"#;
    let rules: Vec<AssignmentRule> = serde_json::from_str(json).unwrap();
    assert_eq!(rules.len(), 2);
    assert!(rules[0].enabled && !rules[1].enabled);
    assert_eq!(validate(&rules)[0].code, "unknown_attribute");
    let plan = plan(
        &rules,
        &[item(1, &["bug"])],
        &Releases::new(&[]),
        &Profile::default(),
        &RepoMemory::default(),
        NOW,
    );
    assert!(plan.planned.is_empty());
    assert_eq!(plan.skipped.len(), 1, "the disabled rule raises nothing");
    // Round trip keeps the shape.
    let back: Vec<AssignmentRule> =
        serde_json::from_str(&serde_json::to_string(&rules).unwrap()).unwrap();
    assert_eq!(back, rules);
}

#[test]
fn a_removal_by_hand_blocks_that_release_only() {
    let profile = Profile::default();
    let milestones = [milestone(2, "v1.1", true), milestone(3, "v1.2", true)];
    let releases = Releases::new(&milestones);
    let mut memory = RepoMemory::new("a", "owner/repo");
    memory.members = [
        (1, Place::Milestone { id: 2 }),
        (4, Place::Milestone { id: 3 }),
        (5, Place::Next),
    ]
    .into();
    // #1 was taken out of v1.1, #4 moved by hand to v1.1, #5 lost its label.
    let mut moved = item(4, &[]);
    moved.milestone = Some(2);
    memory.observe(
        &[item(1, &[]), moved, item(5, &[])],
        &releases,
        &profile,
        NOW,
    );
    assert!(memory.blocks(1, Place::Milestone { id: 2 }, Some(2)));
    assert!(!memory.blocks(1, Place::Milestone { id: 3 }, Some(2)));
    assert!(
        !memory.blocks(4, Place::Milestone { id: 3 }, Some(2)),
        "a move is no removal"
    );
    // A removal from `release:next` holds for the milestone that is the next release.
    assert!(memory.blocks(5, Place::Milestone { id: 2 }, Some(2)));
    assert!(!memory.blocks(5, Place::Milestone { id: 3 }, Some(2)));
    let rules = [rule(
        "r",
        Combine::All,
        vec![cond("state", "open")],
        Effect::Assign,
    )];
    let got = planned(&rules, &[item(1, &[]), item(5, &[])], &milestones, &memory);
    assert!(got.is_empty(), "{got:?}");
    // Once v1.1 is closed its removals go; the next release is v1.2 and the rule may act.
    let after = [milestone(2, "v1.1", false), milestone(3, "v1.2", true)];
    memory.observe(&[], &Releases::new(&after), &profile, NOW);
    assert!(memory.removals.is_empty(), "{:?}", memory.removals);
    assert_eq!(
        planned(&rules, &[item(1, &[]), item(5, &[])], &after, &memory).len(),
        2
    );
}

#[test]
fn a_label_removal_before_any_version_binds_to_the_milestone_that_takes_over() {
    let profile = Profile::default();
    let mut memory = RepoMemory::new("a", "owner/repo");
    memory.members = [(1, Place::Next)].into();
    memory.observe(&[item(1, &[])], &Releases::new(&[]), &profile, NOW);
    // The pass ends with #1 in no release.
    memory.members.clear();
    assert!(memory.blocks(1, Place::Next, None));
    // The next release gets its version: the removal holds for that milestone, and stays bound
    // to it when it closes and a later release comes.
    let milestones = [milestone(7, "v1.0", true)];
    memory.observe(&[item(1, &[])], &Releases::new(&milestones), &profile, NOW);
    assert_eq!(memory.removals[0].bound, Some(7));
    assert!(memory.blocks(1, Place::Milestone { id: 7 }, Some(7)));
    assert!(
        !memory.blocks(1, Place::Next, None),
        "a new release:next cycle is free"
    );
    memory.observe(
        &[item(1, &[])],
        &Releases::new(&[milestone(7, "v1.0", false), milestone(8, "v1.1", true)]),
        &profile,
        NOW,
    );
    assert!(!memory.blocks(1, Place::Milestone { id: 8 }, Some(8)));
}

#[test]
fn a_closed_milestone_sending_issues_to_the_backlog_is_no_removal() {
    let mut memory = RepoMemory::new("a", "owner/repo");
    memory.members = [(1, Place::Milestone { id: 2 })].into();
    let milestones = [milestone(2, "v1.1", false)];
    memory.observe(
        &[item(1, &[])],
        &Releases::new(&milestones),
        &Profile::default(),
        NOW,
    );
    assert!(memory.removals.is_empty());
}

#[test]
fn the_parent_reference_is_read_in_both_languages() {
    assert_eq!(parent_of("Follow-up of #12, found while testing"), Some(12));
    assert_eq!(parent_of("Folge von #7"), Some(7));
    // A worker follow-up: its marker names the parent, also before any visible line.
    let worker = super::super::follow_up::issue_body_at(
        "Text.",
        super::super::follow_up::Origin {
            parent: 42,
            worker: "w-1",
        },
        2,
    );
    assert_eq!(parent_of(&worker), Some(42));
    assert_eq!(
        parent_of("Text.\n<!-- gitoodo:follow-up parent=9 worker=w -->"),
        Some(9)
    );
    assert_eq!(parent_of("Follow-up from #13 (worker w-2)"), Some(13));
    assert_eq!(parent_of("Follow-up of #"), None);
    assert_eq!(parent_of("see #4"), None);
}

#[test]
fn the_rules_render_for_the_terminal() {
    let text = render(&default_rules(true), &[], &[]);
    assert!(text.contains("follow_ups [Follow-ups join their parent's release]: assigns the parent's release when origin = follow_up_in_release"), "{text}");
    assert!(text.contains("urgent [Urgent issues join the next release]: assigns the next release when priority <= 0"), "{text}");
    assert!(text.contains("no suggestions waiting"));
}

#[test]
fn approving_and_dismissing_need_a_suggestion() {
    let dir = tempfile::tempdir().unwrap();
    assert!(dismiss(dir.path(), "a", "owner/repo", 1, NOW).is_err());
    let suggestion = Suggestion {
        issue: 1,
        title: "Issue 1".into(),
        html_url: String::new(),
        place: Place::Milestone { id: 3 },
        release: "v1.2".into(),
        rule: "bugs".into(),
        rule_name: String::new(),
        template: Some(Template::Bugs),
        since: NOW,
    };
    update(dir.path(), "a", "owner/repo", |m| {
        m.suggestions.push(suggestion.clone());
    })
    .unwrap();
    assert_eq!(
        suggestions(dir.path(), Some("a"), None)[0].suggestions,
        [suggestion]
    );
    assert!(suggestions(dir.path(), Some("b"), None).is_empty());
    assert!(suggestions(dir.path(), None, Some("other/repo")).is_empty());
    dismiss(dir.path(), "a", "owner/repo", 1, NOW).unwrap();
    let memory = load(dir.path(), "a", "owner/repo");
    assert!(memory.suggestions.is_empty());
    assert!(
        memory.blocks(1, Place::Milestone { id: 3 }, None),
        "a dismissal is a removal"
    );
    assert!(suggestions(dir.path(), None, None).is_empty());
}

/// A pass saves what it computed without losing what the app wrote meanwhile.
#[test]
fn a_pass_keeps_the_app_s_dismissal_written_meanwhile() {
    let dir = tempfile::tempdir().unwrap();
    let suggestion = |issue| Suggestion {
        issue,
        title: String::new(),
        html_url: String::new(),
        place: Place::Next,
        release: "release:next".into(),
        rule: "bugs".into(),
        rule_name: String::new(),
        template: Some(Template::Bugs),
        since: NOW,
    };
    update(dir.path(), "a", "owner/repo", |m| {
        m.suggestions = vec![suggestion(1), suggestion(2)];
    })
    .unwrap();
    let started = load(dir.path(), "a", "owner/repo");
    // The app dismisses #1 while the pass runs; the pass still wants #1, #2 and #3.
    dismiss(dir.path(), "a", "owner/repo", 1, NOW).unwrap();
    let mut done = started.clone();
    done.suggestions = vec![suggestion(1), suggestion(2), suggestion(3)];
    save_pass(dir.path(), &started, done).unwrap();
    let memory = load(dir.path(), "a", "owner/repo");
    let left: Vec<u64> = memory.suggestions.iter().map(|s| s.issue).collect();
    assert_eq!(left, [2, 3]);
    assert_eq!(memory.removals.len(), 1);
}

/// #3009: a published release is no rule's target, neither as the next one, by name nor as the
/// release of a follow-up's parent.
#[test]
fn no_rule_targets_a_published_release() {
    let milestones = [milestone(7, "v1.0", true), milestone(8, "v1.1", true)];
    let releases = Releases::new(&milestones).without_published(&[7].into());
    let mut parent = item(1, &[]);
    parent.milestone = Some(7);
    let mut follow = item(2, &[]);
    follow.issue.body = "Follow-up of #1".into();
    let mut named = Template::Urgent.rule();
    named.target = Target::Named {
        title: "v1.0".into(),
    };
    let urgent = item(3, &["priority:p0"]);
    let targets = |rules: &[AssignmentRule]| {
        plan(
            rules,
            &[parent.clone(), follow.clone(), urgent.clone()],
            &releases,
            &Profile::default(),
            &RepoMemory::default(),
            NOW,
        )
    };
    let places: Vec<_> = targets(&[Template::FollowUps.rule(), Template::Urgent.rule()])
        .planned
        .iter()
        .map(|p| (p.issue, p.place))
        .collect();
    assert_eq!(places, [(3, Place::Milestone { id: 8 })]);
    let by_name = targets(&[named]);
    assert!(by_name.planned.is_empty());
    assert_eq!(by_name.skipped[0].code, "unknown_release");
}
