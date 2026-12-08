use super::*;
use crate::agent::live::{Live, LiveSource, LiveState};
use crate::orchestration::read_model::RepoModel;
use crate::stall::{Stall, StallCause};

pub(in crate::mobile) const NOW: i64 = 1_800_000_000;

fn issue(number: u64, readiness: &str) -> IssueModel {
    serde_json::from_value(serde_json::json!({
        "number": number,
        "title": format!("Issue {number}"),
        "html_url": format!("https://forge.example/o/r/issues/{number}"),
        "labels": [],
        "readiness": readiness,
        "dependencies": [],
        "cycle": false,
        "score": 0,
    }))
    .unwrap()
}

fn repo(account: &str, name: &str, state: RepoState, issues: Vec<IssueModel>) -> RepoModel {
    RepoModel {
        account_id: account.into(),
        full_name: name.into(),
        state,
        issues,
        release: Default::default(),
        findings: Vec::new(),
        poll_error: None,
        poll_problem: None,
        polled_at: None,
    }
}

fn worker(issue: &str) -> WorkerInfo {
    WorkerInfo {
        issue: issue.into(),
        worker: "w1".into(),
        host: "mac".into(),
        started_at: Some(NOW - 90),
        ..WorkerInfo::default()
    }
}

pub(in crate::mobile) fn sources() -> Sources {
    let mut stalled = issue(4, "stalled");
    stalled.stall = Some(Stall::new(StallCause::ChecksFailing, Some(3), NOW - 600));
    let mut review = issue(5, "in-review");
    review.pull = Some(crate::orchestration::read_model::LinkedPull {
        number: 12,
        html_url: "https://forge.example/o/r/pulls/12".into(),
        auto_merge: false,
        wait: None,
    });
    let mut stored = BTreeMap::new();
    stored.insert(
        "acc".to_owned(),
        BTreeMap::from([
            ("o/r".to_owned(), RepoState::Active),
            ("o/paused".to_owned(), RepoState::Paused),
            ("o/hidden".to_owned(), RepoState::Active),
        ]),
    );
    Sources {
        orchestrator: true,
        accounts: vec!["acc".into()],
        model: ReadModel {
            release_only: Vec::new(),
            polled_at: None,
            repos: vec![
                repo(
                    "acc",
                    "o/r",
                    RepoState::Active,
                    vec![
                        issue(1, "in-progress"),
                        issue(2, "needs-human"),
                        issue(3, "ready"),
                        stalled,
                        review,
                    ],
                ),
                repo("acc", "o/read", RepoState::Observed, Vec::new()),
                repo("gone", "x/y", RepoState::Active, Vec::new()),
            ],
        },
        stored,
        disabled: vec![("acc".into(), "o/hidden".into())],
        listed: BTreeMap::new(),
        workers: Some(vec![
            worker("acc/o/r#1"),
            // Another repository whose name starts the same is not this one's.
            worker("acc/o/r2#7"),
        ]),
    }
}

#[test]
fn repos_lists_every_switchable_repository_with_its_state() {
    let view = sources().view();
    assert!(view.orchestrator && view.dispatcher);
    let names: Vec<(&str, RepoState, bool)> = view
        .repos
        .iter()
        .map(|r| (r.repo.as_str(), r.state, r.autopilot))
        .collect();
    // Hidden and foreign-account repos are left out; the stored state wins over the model's.
    assert_eq!(
        names,
        vec![
            ("o/paused", RepoState::Paused, false),
            ("o/r", RepoState::Active, true),
            ("o/read", RepoState::Observed, false),
        ]
    );
    let main = &view.repos[1];
    assert_eq!((main.running, main.waiting, main.stalled), (1, 1, 1));
    assert!(!main.poll_failed);
}

/// [`sources`] with the sidebar's listing (#2286): two repositories never switched on that
/// neither the stored states nor the read model know, the board's and stored ones again, a
/// switched-off one, and an account that is not connected.
fn with_listing() -> Sources {
    let mut sources = sources();
    sources.listed = BTreeMap::from([
        (
            "acc".to_owned(),
            [
                "o/never",
                "o/r",
                "o/paused",
                "o/hidden",
                "o/also-never",
                "o/read",
            ]
            .map(String::from)
            .to_vec(),
        ),
        ("gone".to_owned(), vec!["x/listed".to_owned()]),
    ]);
    sources
}

#[test]
fn repos_lists_every_sidebar_repository_also_without_autopilot() {
    let sources = with_listing();
    let view = sources.view();
    let names: Vec<(&str, RepoState, bool)> = view
        .repos
        .iter()
        .map(|r| (r.repo.as_str(), r.state, r.autopilot))
        .collect();
    // Listed once each, by name; the stored and the model's states win over the listing's;
    // switched off and not connected stay out.
    assert_eq!(
        names,
        vec![
            ("o/also-never", RepoState::Observed, false),
            ("o/never", RepoState::Observed, false),
            ("o/paused", RepoState::Paused, false),
            ("o/r", RepoState::Active, true),
            ("o/read", RepoState::Observed, false),
        ]
    );
    let never = &view.repos[1];
    assert_eq!((never.running, never.waiting, never.stalled), (0, 0, 0));
    assert!(!never.poll_failed);
    // The same keys as a board repository.
    let wire = serde_json::to_value(&view).unwrap();
    let keys = |i: usize| {
        let mut keys: Vec<String> = wire["repos"][i]
            .as_object()
            .unwrap()
            .keys()
            .cloned()
            .collect();
        keys.sort();
        keys
    };
    assert_eq!(keys(1), keys(3));
    assert_eq!(wire["repos"][1]["state"], "observed");
    // It has no sessions yet, and only an explicit switch to on adopts it.
    let sessions = sources.sessions("acc", "o/never", NOW).unwrap();
    assert_eq!(sessions.state, RepoState::Observed);
    assert!(sessions.running.is_empty() && sessions.recent.is_empty());
    assert_eq!(
        sources.autopilot_step("acc", "o/never", false),
        Ok(AutopilotStep::Unchanged)
    );
    assert_eq!(
        sources.autopilot_step("acc", "o/never", true),
        Ok(AutopilotStep::Adopt)
    );
    assert_eq!(
        sources
            .sessions("acc", "o/hidden", NOW)
            .unwrap_err()
            .category,
        "no_right"
    );
    assert_eq!(
        sources
            .autopilot_step("gone", "x/listed", true)
            .unwrap_err()
            .category,
        "unknown_repo"
    );
    // A new repository in the listing counts for `sync`.
    assert_ne!(
        orchestrator_version(&sources),
        orchestrator_version(&self::sources())
    );
}

#[test]
fn direct_mode_lists_no_repository_and_refuses_the_rest() {
    let mut direct = sources();
    direct.orchestrator = false;
    let view = direct.view();
    assert!(!view.orchestrator);
    assert!(view.repos.is_empty());
    assert_eq!(
        direct.sessions("acc", "o/r", NOW).unwrap_err().category,
        "direct_mode"
    );
    assert_eq!(
        direct
            .autopilot_step("acc", "o/r", false)
            .unwrap_err()
            .category,
        "direct_mode"
    );
}

#[test]
fn sessions_show_running_and_latest_without_any_text_from_the_forge() {
    let view = sources().sessions("acc", "o/r", NOW).unwrap();
    assert_eq!(view.state, RepoState::Active);
    assert_eq!(view.running.len(), 1);
    let run = &view.running[0];
    assert_eq!((run.number, run.title.as_str()), (1, "Issue 1"));
    assert_eq!(run.state, SessionState::Working);
    assert_eq!((run.since, run.secs), (Some(NOW - 90), Some(90)));
    assert_eq!(run.host.as_deref(), Some("mac"));
    let recent: Vec<(u64, SessionState)> =
        view.recent.iter().map(|s| (s.number, s.state)).collect();
    // The stall has a time and comes first; ready issues are no session.
    assert_eq!(
        recent,
        vec![
            (4, SessionState::Stalled),
            (5, SessionState::InReview),
            (2, SessionState::NeedsHuman),
        ]
    );
    assert_eq!(
        view.recent[0].hint,
        Some(Hint::Stall {
            cause: StallCause::ChecksFailing,
            runs: Some(3),
        })
    );
    assert_eq!(view.recent[1].hint, Some(Hint::Pull { number: 12 }));
    let wire = serde_json::to_value(&view).unwrap();
    assert_eq!(wire["recent"][0]["hint"]["kind"], "stall");
    assert_eq!(wire["recent"][0]["hint"]["cause"], "checks_failing");
    assert!(wire["recent"][0].get("html_url").is_none());
}

#[test]
fn a_running_worker_shows_what_it_waits_for() {
    let mut sources = sources();
    let workers = sources.workers.as_mut().unwrap();
    workers[0].live = Some(Live {
        state: LiveState::NeedsYou,
        source: LiveSource::Hook,
        signal_at: NOW,
        hook_at: Some(NOW),
        tool_since: None,
        done_due_ms: None,
    });
    let state = |s: &Sources| s.sessions("acc", "o/r", NOW).unwrap().running[0].state;
    assert_eq!(state(&sources), SessionState::NeedsYou);
    sources.workers.as_mut().unwrap()[0].held = true;
    assert_eq!(state(&sources), SessionState::Held);
    sources.workers.as_mut().unwrap()[0].limited = true;
    sources.workers.as_mut().unwrap()[0].limited_until = Some(NOW + 60);
    let run = &sources.sessions("acc", "o/r", NOW).unwrap().running[0];
    assert_eq!(run.state, SessionState::Limited);
    assert_eq!(
        run.hint,
        Some(Hint::Limit {
            until: Some(NOW + 60)
        })
    );
}

#[test]
fn sessions_refuse_unknown_and_hidden_repositories() {
    let sources = sources();
    for (account, repo) in [("acc", "o/missing"), ("other", "o/r"), ("gone", "x/y")] {
        assert_eq!(
            sources.sessions(account, repo, NOW).unwrap_err().category,
            "unknown_repo",
            "{account}/{repo}"
        );
    }
    assert_eq!(
        sources
            .sessions("acc", "o/hidden", NOW)
            .unwrap_err()
            .category,
        "no_right"
    );
    // Without a dispatcher nothing runs, the latest sessions still show.
    let mut offline = sources;
    offline.workers = None;
    let view = offline.sessions("acc", "o/r", NOW).unwrap();
    assert!(view.running.is_empty());
    assert_eq!(view.recent.len(), 3);
    assert!(!offline.view().dispatcher);
}

#[test]
fn the_switch_takes_the_desktops_steps() {
    let sources = sources();
    let step = |repo: &str, on: bool| sources.autopilot_step("acc", repo, on);
    assert_eq!(step("o/r", false), Ok(AutopilotStep::Pause));
    assert_eq!(step("o/r", true), Ok(AutopilotStep::Unchanged));
    assert_eq!(step("o/paused", true), Ok(AutopilotStep::Resume));
    assert_eq!(step("o/paused", false), Ok(AutopilotStep::Unchanged));
    assert_eq!(step("o/read", true), Ok(AutopilotStep::Adopt));
    assert_eq!(step("o/read", false), Ok(AutopilotStep::Unchanged));
    assert_eq!(
        step("o/missing", true).unwrap_err().category,
        "unknown_repo"
    );
    assert_eq!(step("o/hidden", false).unwrap_err().category, "no_right");
    assert_eq!(
        AutopilotStep::Pause.target(RepoState::Active),
        RepoState::Paused
    );
    assert_eq!(
        AutopilotStep::Adopt.target(RepoState::Observed),
        RepoState::Active
    );
    assert_eq!(AutopilotStep::Unchanged.action(), None);
    assert_eq!(AutopilotStep::Resume.action(), Some("activate"));
}

#[test]
fn the_version_follows_switches_and_sessions_but_not_running_time() {
    let base = sources();
    let version = orchestrator_version(&base);
    assert_eq!(version.len(), 16);
    let mut later = base.clone();
    later.workers.as_mut().unwrap()[0].started_at = Some(NOW - 10);
    // A restart moves the start time; only the state, hint and host count.
    assert_eq!(orchestrator_version(&later), version);
    let mut paused = base.clone();
    paused
        .stored
        .get_mut("acc")
        .unwrap()
        .insert("o/r".into(), RepoState::Paused);
    assert_ne!(orchestrator_version(&paused), version);
    let mut ended = base.clone();
    ended.workers.as_mut().unwrap().remove(0);
    assert_ne!(orchestrator_version(&ended), version);
    let mut held = base;
    held.workers.as_mut().unwrap()[0].held = true;
    assert_ne!(orchestrator_version(&held), version);
}
