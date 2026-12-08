use super::*;
use crate::mobile::orchestrator::tests::{NOW, sources};
use crate::mobile::status::tests::published;
use crate::orchestration::release::ReleaseModel;

/// `o/r` of the orchestrator's sources plans the release `v1.2.0`: #1 in progress, #2 waits for a
/// person (its read model says `needs-human`), #3 open and waiting for #6 of a later release and
/// #9 of none, #7 and #8 finished, #5 a dependency in another repository listed under #3.
fn planning() -> Sources {
    let mut sources = sources();
    let release: ReleaseModel = serde_json::from_value(serde_json::json!({
        "enabled": true,
        "items": [
            { "number": 1, "title": "Issue 1", "html_url": "u", "state": "in-progress", "reason": "milestone" },
            { "number": 2, "title": "Issue 2", "html_url": "u", "state": "open", "reason": "milestone" },
            {
                "number": 3, "title": "Issue 3", "html_url": "u", "state": "open", "reason": "label",
                "blockers": [6, 9], "late_blockers": { "6": "v1.3.0", "9": null }
            },
            {
                "number": 5, "title": "Elsewhere", "html_url": "u", "state": "open",
                "reason": "dependency", "via": 3, "repo": "o/other"
            },
            { "number": 7, "title": "Merged one", "html_url": "u", "state": "merged", "reason": "milestone" },
            { "number": 8, "title": "Closed one", "html_url": "u", "state": "closed", "reason": "milestone" }
        ],
        "releases": [
            { "id": 11, "title": "v1.2.0", "due": "2026-12-01", "next": true, "items": [] },
            { "id": 12, "title": "v1.3.0", "items": [] }
        ]
    }))
    .unwrap();
    let main = sources
        .model
        .repos
        .iter_mut()
        .find(|r| r.full_name == "o/r")
        .unwrap();
    main.release = release;
    // The switched-off repository plans one too: the phone never sees it.
    let mut hidden = main.clone();
    hidden.full_name = "o/hidden".into();
    sources.model.repos.push(hidden);
    sources
}

#[test]
fn a_release_lists_its_issues_waiting_for_you_first_and_counts_only_members() {
    let view = releases_view(&planning());
    assert!(view.orchestrator && view.classifier);
    assert_eq!(
        view.repos.len(),
        1,
        "planning off and switched-off repos stay out"
    );
    let release = &view.repos[0];
    assert_eq!(
        (release.account.as_str(), release.repo.as_str()),
        ("acc", "o/r")
    );
    assert_eq!(release.title.as_deref(), Some("v1.2.0"));
    assert_eq!(release.due.as_deref(), Some("2026-12-01"));
    assert_eq!(
        release.progress,
        Progress {
            done: 2,
            open: 1,
            working: 1,
            waiting: 1,
            total: 5
        }
    );
    let order: Vec<(u64, RowState)> = release.items.iter().map(|i| (i.number, i.state)).collect();
    assert_eq!(
        order,
        vec![
            (2, RowState::Waiting),
            (1, RowState::Working),
            (3, RowState::Open),
            (7, RowState::Merged),
            (8, RowState::Closed),
            (5, RowState::Open),
        ]
    );
    let third = &release.items[2];
    assert_eq!(third.waits_for, vec![6, 9]);
    assert_eq!(
        third.elsewhere,
        vec![
            Blocker {
                number: 6,
                release: Some("v1.3.0".into())
            },
            Blocker {
                number: 9,
                release: None
            }
        ]
    );
    let foreign = &release.items[5];
    assert!(foreign.outside);
    assert_eq!(
        (foreign.via, foreign.repo.as_deref()),
        (Some(3), Some("o/other"))
    );
    assert_eq!(release.more, 0);
}

#[test]
fn a_release_without_issues_comes_after_the_ones_with_work() {
    let mut sources = planning();
    // `o/paused` sorts before `o/r` and plans a release that holds nothing yet.
    let mut empty = sources.model.repos[0].clone();
    empty.full_name = "o/paused".into();
    empty.release =
        serde_json::from_value(serde_json::json!({ "enabled": true, "items": [] })).unwrap();
    sources.model.repos.push(empty);
    let view = releases_view(&sources);
    let names: Vec<&str> = view.repos.iter().map(|r| r.repo.as_str()).collect();
    assert_eq!(names, vec!["o/r", "o/paused"]);
    assert_eq!(view.repos[1].progress, Progress::default());
}

#[test]
fn the_reply_carries_numbers_titles_and_states_only() {
    let json = serde_json::to_value(releases_view(&planning())).unwrap();
    let item = &json["repos"][0]["items"][0];
    assert_eq!(
        item,
        &serde_json::json!({ "number": 2, "title": "Issue 2", "state": "waiting" })
    );
    // No forge address, no label, no queue place leaves the desktop.
    let text = json.to_string();
    assert!(!text.contains("html_url") && !text.contains("\"u\""));
    assert_eq!(
        json["repos"][0]["items"][2]["elsewhere"][1],
        serde_json::json!({ "number": 9 })
    );
}

#[test]
fn a_long_release_is_cut_and_says_how_many_more() {
    let mut sources = planning();
    let main = sources
        .model
        .repos
        .iter_mut()
        .find(|r| r.full_name == "o/r")
        .unwrap();
    let template = main.release.items[0].clone();
    main.release.items = (1..=ITEM_LIMIT as u64 + 4)
        .map(|number| Item {
            number,
            ..template.clone()
        })
        .collect();
    let release = &releases_view(&sources).repos[0];
    assert_eq!(release.items.len(), ITEM_LIMIT);
    assert_eq!(release.more, 4);
    assert_eq!(
        release.progress.total,
        ITEM_LIMIT + 4,
        "the counts cover every issue"
    );
}

#[test]
fn direct_mode_and_a_silent_classifier_show_no_release() {
    let mut direct = planning();
    direct.orchestrator = false;
    let view = releases_view(&direct);
    assert!(!view.orchestrator && view.repos.is_empty());
    let mut silent = planning();
    silent.model = Default::default();
    let view = releases_view(&silent);
    assert!(view.orchestrator && !view.classifier && view.repos.is_empty());
}

#[test]
fn the_overview_sums_up_workers_state_releases_and_what_they_finished() {
    let sources = planning();
    let page = published();
    let view = overview_view(Some(&page), &sources, Some("de"), NOW);
    assert!(view.orchestrator && view.dispatcher);
    assert_eq!(
        view.desktop,
        Some(OverviewDesktop {
            summary: SummaryKind::Needs,
            count: 1,
            text: "1 Teil braucht dich".into()
        })
    );
    let workers: Vec<u64> = view.workers.iter().map(|w| w.session.number).collect();
    assert_eq!(workers, vec![1, 7]);
    assert_eq!(view.releases.len(), 1);
    assert_eq!(view.releases[0].title.as_deref(), Some("v1.2.0"));
    assert_eq!(view.releases[0].progress.done, 2);
    let done: Vec<(u64, RowState)> = view.done.iter().map(|d| (d.number, d.state)).collect();
    assert_eq!(done, vec![(8, RowState::Closed), (7, RowState::Merged)]);
    // Without a published page the overview says nothing about the computer yet.
    assert_eq!(overview_view(None, &sources, None, NOW).desktop, None);
}

#[test]
fn the_versions_follow_what_the_phone_would_show() {
    let sources = planning();
    let page = published();
    let releases = releases_version(&sources);
    let overview = overview_version(Some(&page), &sources);
    // Stable while nothing changed.
    assert_eq!(releases, releases_version(&planning()));
    assert_eq!(overview, overview_version(Some(&page), &planning()));
    // An issue that waited for you is answered and goes back to the autopilot.
    let mut answered = planning();
    for repo in &mut answered.model.repos {
        for issue in &mut repo.issues {
            if issue.number == 2 {
                issue.readiness = Readiness::Ready;
            }
        }
    }
    assert_ne!(releases, releases_version(&answered));
    assert_ne!(overview, overview_version(Some(&page), &answered));
    // The computer's state changes: only the overview reads again.
    assert_ne!(overview, overview_version(None, &sources));
}

/// `o/votes` has no autopilot and is read for the release view only (#2282): the phone lists it
/// as the desktop's release tab does, with the issues its own read brought, and the overview
/// counts it. A copy of the board's `o/r` there (its autopilot was just switched on) stays the
/// board's; one of an account that is not connected, one switched off in the settings or stored
/// as off and one with planning off stay out.
#[test]
fn a_repo_without_autopilot_is_listed_like_on_the_desktop() {
    let mut sources = planning();
    let board = sources.model.repos[0].clone();
    let mut votes = board.clone();
    votes.full_name = "o/votes".into();
    votes.state = RepoState::Observed;
    // Its own read says #1 waits for a person; the board knows nothing of `o/votes`.
    for issue in &mut votes.issues {
        issue.readiness = if issue.number == 1 {
            Readiness::NeedsHuman
        } else {
            Readiness::Ready
        };
    }
    let mut stale_board = board.clone();
    stale_board.state = RepoState::Observed;
    stale_board.release.items.clear();
    let mut foreign = votes.clone();
    foreign.account_id = "gone".into();
    let mut hidden = votes.clone();
    hidden.full_name = "o/hidden".into();
    let mut stored_off = votes.clone();
    stored_off.full_name = "o/stored-off".into();
    sources
        .stored
        .get_mut("acc")
        .unwrap()
        .insert("o/stored-off".into(), RepoState::Off);
    let mut planning_off = votes.clone();
    planning_off.full_name = "o/planning-off".into();
    planning_off.release.enabled = false;
    sources.model.release_only = vec![
        votes,
        stale_board,
        foreign,
        hidden,
        stored_off,
        planning_off,
    ];

    let view = releases_view(&sources);
    let names: Vec<(&str, &str)> = view
        .repos
        .iter()
        .map(|r| (r.account.as_str(), r.repo.as_str()))
        .collect();
    assert_eq!(names, vec![("acc", "o/r"), ("acc", "o/votes")]);
    let votes = &view.repos[1];
    assert_eq!(votes.title.as_deref(), Some("v1.2.0"));
    let states: Vec<(u64, RowState)> = votes
        .items
        .iter()
        .filter(|i| !i.outside && !i.state.finished())
        .map(|i| (i.number, i.state))
        .collect();
    assert_eq!(
        states,
        vec![
            (1, RowState::Waiting),
            (2, RowState::Open),
            (3, RowState::Open)
        ],
        "its own issues say what waits for you"
    );
    assert_eq!(
        view.repos[0].progress.total, 5,
        "the board's o/r keeps its release"
    );
    // The reply names no autopilot: the phone shows the same card as for any other repository.
    let keys = |value: serde_json::Value| -> Vec<String> {
        value.as_object().unwrap().keys().cloned().collect()
    };
    assert_eq!(
        keys(serde_json::json!(votes)),
        keys(serde_json::json!(view.repos[0]))
    );

    let overview = overview_view(None, &sources, None, NOW);
    let shown: Vec<&str> = overview.releases.iter().map(|r| r.repo.as_str()).collect();
    assert_eq!(shown, vec!["o/r", "o/votes"]);
    // The release page's version follows what the release-only read brings.
    let before = releases_version(&sources);
    sources.model.release_only[0].issues[0].readiness = Readiness::Ready;
    assert_ne!(before, releases_version(&sources));
}
