use super::*;
use crate::memory::optimize::{State, parse_response};

fn dirs() -> (tempfile::TempDir, std::path::PathBuf, std::path::PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    let config = dir.path().join("config");
    let state = dir.path().join("state");
    std::fs::create_dir_all(&config).unwrap();
    (dir, config, state)
}

fn add(config: &Path, state: &Path, text: &str) -> Reply {
    handle(
        config,
        state,
        &[],
        Request::Add {
            scope: Scope::Global,
            kind: Kind::Fact,
            text: text.into(),
            pinned: false,
        },
    )
}

fn entries(reply: &Reply) -> &[Entry] {
    &reply.view.as_ref().unwrap().entries
}

#[test]
fn requests_arrive_as_the_app_sends_them() {
    let r: Request = serde_json::from_str(
        r#"{"action":"add","scope":{"type":"repo","account":"a","repo":"o/n"},"kind":"location","text":"x","pinned":true}"#,
    )
    .unwrap();
    assert_eq!(
        r,
        Request::Add {
            scope: Scope::repo("a", "o/n").unwrap(),
            kind: Kind::Location,
            text: "x".into(),
            pinned: true
        }
    );
    let r: Request =
        serde_json::from_str(r#"{"action":"edit","id":3,"status":"archived"}"#).unwrap();
    assert_eq!(
        r,
        Request::Edit {
            id: 3,
            scope: None,
            kind: None,
            text: None,
            status: Some(Status::Archived),
            pinned: None
        }
    );
    let r: Request = serde_json::from_str(r#"{"action":"reject","run":1,"cut":2}"#).unwrap();
    assert_eq!(
        r,
        Request::Reject {
            run: 1,
            change: None,
            cut: Some(2)
        }
    );
}

#[test]
fn a_person_adds_edits_pins_archives_and_removes() {
    let (_d, config, state) = dirs();
    let reply = add(
        &config,
        &state,
        "Forge token: login keychain, service forge-dev",
    );
    assert_eq!(reply.refused, None);
    let entry = &entries(&reply)[0];
    assert_eq!(
        (entry.origin, entry.status),
        (Origin::Human, Status::Active)
    );

    let reply = handle(
        &config,
        &state,
        &[],
        Request::Edit {
            id: entry.id,
            scope: None,
            kind: Some(Kind::Location),
            text: Some("Forge token: login keychain".into()),
            status: None,
            pinned: Some(true),
        },
    );
    let edited = &entries(&reply)[0];
    assert_eq!(edited.text, "Forge token: login keychain");
    assert!(edited.pinned);
    assert_eq!(edited.kind, Kind::Location);

    let reply = handle(
        &config,
        &state,
        &[],
        Request::Edit {
            id: entry.id,
            scope: None,
            kind: None,
            text: None,
            status: Some(Status::Archived),
            pinned: None,
        },
    );
    // Archived entries stay on the page.
    assert_eq!(entries(&reply)[0].status, Status::Archived);

    let reply = handle(
        &config,
        &state,
        &[],
        Request::Delete {
            ids: vec![entry.id],
        },
    );
    assert!(entries(&reply).is_empty());
    let reply = handle(
        &config,
        &state,
        &[],
        Request::Delete {
            ids: vec![entry.id],
        },
    );
    assert_eq!(reply.refused, Some(Refusal::NotFound { id: entry.id }));
}

#[test]
fn only_archived_entries_are_deleted_for_good() {
    let (_d, config, state) = dirs();
    let id = entries(&add(&config, &state, "Releases are tagged on dev"))[0].id;
    let reply = handle(&config, &state, &[], Request::Delete { ids: vec![id] });
    assert_eq!(reply.refused, Some(Refusal::NotArchived { id }));
    assert_eq!(entries(&reply).len(), 1);
}

#[test]
fn a_selection_takes_one_change_and_remove_is_undone() {
    let (_d, config, state) = dirs();
    let a = entries(&add(&config, &state, "Tests run with the fake keychain"))[0].id;
    let reply = add(&config, &state, "Screenshots come in light and dark");
    let b = entries(&reply).iter().find(|e| e.id != a).unwrap().id;
    let batch: Request = serde_json::from_str(&format!(
        r#"{{"action":"batch","ids":[{a},{b}],"change":"remove"}}"#
    ))
    .unwrap();
    let reply = handle(&config, &state, &[], batch);
    assert_eq!(reply.refused, None);
    assert!(entries(&reply).iter().all(|e| e.status == Status::Archived));

    let restore = Request::Batch {
        ids: vec![a, b],
        change: BatchChange::Restore,
    };
    let reply = handle(&config, &state, &[], restore);
    assert!(entries(&reply).iter().all(|e| e.status == Status::Active));

    let scope: Request = serde_json::from_str(&format!(
        r#"{{"action":"batch","ids":[{a}],"change":"scope","scope":{{"type":"repo","account":"acc","repo":"o/r"}}}}"#
    ))
    .unwrap();
    let reply = handle(&config, &state, &[], scope);
    let moved = entries(&reply).iter().find(|e| e.id == a).unwrap();
    assert_eq!(
        moved.scope,
        Scope::Repo {
            account: "acc".into(),
            repo: "o/r".into()
        }
    );

    let delete = handle(&config, &state, &[], Request::Delete { ids: vec![a, b] });
    assert_eq!(delete.refused, Some(Refusal::NotArchived { id: a }));
    assert_eq!(entries(&delete).len(), 2, "a refused batch deletes none");
}

#[test]
fn refusals_name_the_reason_never_the_text() {
    let (_d, config, state) = dirs();
    assert_eq!(add(&config, &state, "   ").refused, Some(Refusal::Empty));
    let long = "word ".repeat(500);
    assert_eq!(
        add(&config, &state, &long).refused,
        Some(Refusal::TooLong {
            chars: long.trim().chars().count(),
            max: MAX_TEXT_CHARS
        })
    );
    let secret = concat!("the token is gh", "p_abcdefghijklmnopqrstuvwxyz0123456789");
    let reply = add(&config, &state, secret);
    assert!(matches!(reply.refused, Some(Refusal::Secret { .. })));
    let json = serde_json::to_string(&reply).unwrap();
    assert!(!json.contains("ghp_"), "{json}");
    assert!(entries(&reply).is_empty());
}

#[test]
fn history_is_newest_first_and_a_revert_is_a_new_version() {
    let (_d, config, state) = dirs();
    let id = entries(&add(&config, &state, "first"))[0].id;
    let _ = handle(
        &config,
        &state,
        &[],
        Request::Edit {
            id,
            scope: None,
            kind: None,
            text: Some("second".into()),
            status: None,
            pinned: None,
        },
    );
    let reply = handle(&config, &state, &[], Request::History { id });
    let history = reply.history.unwrap();
    assert_eq!(
        history.iter().map(|v| v.text.as_str()).collect::<Vec<_>>(),
        ["second", "first"]
    );
    let reply = handle(&config, &state, &[], Request::Revert { id, version: 1 });
    assert_eq!(entries(&reply)[0].text, "first");
    let history = reply.history.unwrap();
    assert_eq!(history.len(), 3);
    assert_eq!(history[0].change, crate::memory::Change::Reverted);
    let reply = handle(&config, &state, &[], Request::Revert { id, version: 9 });
    assert_eq!(reply.refused, Some(Refusal::NoVersion { id, version: 9 }));
}

#[test]
fn the_view_lists_configured_repos_then_those_entries_name() {
    let (_d, config, state) = dirs();
    let configured = [Scope::repo("a", "o/one").unwrap()];
    let _ = handle(
        &config,
        &state,
        &configured,
        Request::Add {
            scope: Scope::repo("b", "o/two").unwrap(),
            kind: Kind::Procedure,
            text: "Run the e2e tests on the lab machine".into(),
            pinned: false,
        },
    );
    let reply = handle(&config, &state, &configured, Request::List);
    let view = reply.view.unwrap();
    assert_eq!(
        view.repos,
        [
            Scope::repo("a", "o/one").unwrap(),
            Scope::repo("b", "o/two").unwrap()
        ]
    );
    assert!(!view.requested);
    assert!(!view.job_off);
}

#[test]
fn optimise_asks_for_a_run_unless_the_job_is_off() {
    let (_d, config, state) = dirs();
    let reply = handle(&config, &state, &[], Request::Optimize);
    assert_eq!(reply.refused, None);
    assert!(reply.view.unwrap().requested);

    let mut jobs = AutomationsConfig::load(&config).unwrap();
    jobs.set_enabled(optimize::JOB_ID, false).unwrap();
    jobs.save(&config).unwrap();
    let reply = handle(&config, &state, &[], Request::List);
    assert!(reply.view.unwrap().job_off);
    let reply = handle(&config, &state, &[], Request::Optimize);
    assert_eq!(reply.refused, Some(Refusal::JobOff));
}

#[test]
fn a_waiting_change_is_approved_rejected_or_undone_from_the_page() {
    let (_d, config, state) = dirs();
    // A person's entry: the optimisation only proposes.
    let id = entries(&add(
        &config,
        &state,
        "When the build fails at signing, simply build again without any signature at all",
    ))[0]
        .id;
    let answer = format!(
        r#"{{"changes":[{{"action":"shorten","ids":[{id}],"text":"Signing fails: build unsigned.","reason":"wordy"}}],"cuts":[]}}"#
    );
    let run = Store::open_in(&config)
        .unwrap()
        .submit_optimization(&parse_response(&answer).unwrap(), &[])
        .unwrap();
    let reply = handle(&config, &state, &[], Request::List);
    let shown = &reply.view.as_ref().unwrap().runs[0];
    assert_eq!(shown.run.changes[0].state, State::Pending);
    assert!(shown.savings.pending > 0);

    let reply = handle(
        &config,
        &state,
        &[],
        Request::Approve {
            run: run.id,
            change: Some(1),
            cut: None,
        },
    );
    assert_eq!(entries(&reply)[0].text, "Signing fails: build unsigned.");
    let reply = handle(
        &config,
        &state,
        &[],
        Request::Reject {
            run: run.id,
            change: Some(1),
            cut: None,
        },
    );
    assert_eq!(
        reply.refused,
        Some(Refusal::ChangeState {
            index: 1,
            state: "applied"
        })
    );
    let reply = handle(
        &config,
        &state,
        &[],
        Request::Undo {
            run: run.id,
            change: None,
            cut: None,
        },
    );
    assert!(entries(&reply)[0].text.starts_with("When the build fails"));
    assert_eq!(
        reply.view.unwrap().runs[0].run.changes[0].state,
        State::Undone
    );
}

#[test]
fn a_damaged_file_is_refused_and_left_alone() {
    let (_d, config, state) = dirs();
    std::fs::write(
        config.join(crate::memory::FILE_NAME),
        b"not a database at all",
    )
    .unwrap();
    let reply = handle(&config, &state, &[], Request::List);
    assert_eq!(reply.view, None);
    assert_eq!(reply.refused, Some(Refusal::Corrupt));
    assert_eq!(
        std::fs::read(config.join(crate::memory::FILE_NAME)).unwrap(),
        b"not a database at all"
    );
}

#[test]
fn an_undo_that_finds_the_entry_changed_since_says_so() {
    let (_d, config, state) = dirs();
    // A worker's entry: nobody protects it, so the change applies at once.
    let mut store = Store::open_in(&config).unwrap();
    store
        .add(NewEntry {
            scope: Scope::Global,
            kind: Kind::Fact,
            text: "A worker's note that says the same thing twice over again".into(),
            origin: Origin::Worker,
            status: Status::Active,
            pinned: false,
        })
        .unwrap();
    let answer = r#"{"changes":[{"action":"archive","ids":[1],"reason":"unused"}],"cuts":[]}"#;
    let run = store
        .submit_optimization(&parse_response(answer).unwrap(), &[])
        .unwrap();
    assert_eq!(run.changes[0].state, State::Applied);
    let _ = handle(
        &config,
        &state,
        &[],
        Request::Edit {
            id: 1,
            scope: None,
            kind: None,
            text: Some("Changed by hand".into()),
            status: None,
            pinned: None,
        },
    );
    let reply = handle(
        &config,
        &state,
        &[],
        Request::Undo {
            run: run.id,
            change: Some(1),
            cut: None,
        },
    );
    assert_eq!(reply.refused, Some(Refusal::NotUndone { indexes: vec![1] }));
    assert_eq!(entries(&reply)[0].text, "Changed by hand");
}

#[test]
fn the_new_requests_arrive_as_the_app_sends_them() {
    let parse = |json: &str| serde_json::from_str::<Request>(json).unwrap();
    assert_eq!(
        parse(r#"{"action":"approve","run":4,"cut":1}"#),
        Request::Approve {
            run: 4,
            change: None,
            cut: Some(1)
        }
    );
    assert_eq!(
        parse(r#"{"action":"undo","run":4,"cut":1}"#),
        Request::Undo {
            run: 4,
            change: None,
            cut: Some(1)
        }
    );
    assert_eq!(
        parse(r#"{"action":"remove_entries","run":4,"change":2}"#),
        Request::RemoveEntries { run: 4, change: 2 }
    );
    assert_eq!(
        parse(r#"{"action":"review","ids":[3],"text":"gone"}"#),
        Request::Review {
            ids: vec![3],
            text: "gone".into()
        }
    );
}

const SHORTER_RELEASE: &str = r#"{"cuts":[{"rule":"release","text":"Milestones, releases and tags are the user's: never touch them.","reason":"shorter"}]}"#;

#[test]
fn a_cut_is_accepted_and_undone_from_the_page() {
    let (_d, config, state) = dirs();
    let run = Store::open_in(&config)
        .unwrap()
        .submit_optimization(
            &parse_response(SHORTER_RELEASE).unwrap(),
            &optimize::harness_rules(),
        )
        .unwrap();
    let approve = Request::Approve {
        run: run.id,
        change: None,
        cut: Some(1),
    };
    let reply = handle(&config, &state, &[], approve.clone());
    assert_eq!(reply.refused, None);
    assert_eq!(
        reply.view.unwrap().runs[0].run.cuts[0].state,
        optimize::CutState::Applied
    );
    assert!(
        crate::orchestration::brief::Rules::load(&config)
            .unwrap()
            .release()
            .starts_with("Milestones")
    );
    let reply = handle(&config, &state, &[], approve);
    assert_eq!(
        reply.refused,
        Some(Refusal::CutState {
            index: 1,
            state: "applied"
        })
    );
    let reply = handle(
        &config,
        &state,
        &[],
        Request::Undo {
            run: run.id,
            change: None,
            cut: Some(1),
        },
    );
    assert_eq!(reply.refused, None);
    assert_eq!(
        reply.view.unwrap().runs[0].run.cuts[0].state,
        optimize::CutState::Undone
    );
    assert_eq!(
        crate::orchestration::brief::Rules::load(&config)
            .unwrap()
            .release(),
        crate::orchestration::brief::RELEASE_RULE
    );
}

#[test]
fn a_cut_of_a_rule_text_that_changed_since_is_refused_as_stale() {
    let (_d, config, state) = dirs();
    let mut older = optimize::harness_rules();
    for rule in &mut older {
        if rule.name == "release" {
            rule.text = "Never touch releases.".into();
        }
    }
    let run = Store::open_in(&config)
        .unwrap()
        .submit_optimization(&parse_response(SHORTER_RELEASE).unwrap(), &older)
        .unwrap();
    let reply = handle(
        &config,
        &state,
        &[],
        Request::Approve {
            run: run.id,
            change: None,
            cut: Some(1),
        },
    );
    assert_eq!(reply.refused, Some(Refusal::CutStale { index: 1 }));
    let cut = &reply.view.unwrap().runs[0].run.cuts[0];
    assert_eq!(cut.state, optimize::CutState::Stale);
    assert!(cut.note.is_some());
}

#[test]
fn a_note_and_a_removal_from_the_page() {
    let (_d, config, state) = dirs();
    let id = entries(&add(
        &config,
        &state,
        "When the build fails at signing, simply build again without any signature at all",
    ))[0]
        .id;
    let answer = format!(
        r#"{{"changes":[{{"action":"shorten","ids":[{id}],"text":"Signing fails: build unsigned.","reason":"wordy"}}]}}"#
    );
    let run = Store::open_in(&config)
        .unwrap()
        .submit_optimization(&parse_response(&answer).unwrap(), &[])
        .unwrap();
    let review = |text: String| Request::Review {
        ids: vec![id],
        text,
    };
    let reply = handle(
        &config,
        &state,
        &[],
        review("x".repeat(optimize::MAX_NOTE_CHARS + 1)),
    );
    assert_eq!(
        reply.refused,
        Some(Refusal::NoteTooLong {
            chars: optimize::MAX_NOTE_CHARS + 1,
            max: optimize::MAX_NOTE_CHARS
        })
    );
    let reply = handle(
        &config,
        &state,
        &[],
        review("Signing is done by the release job now.".into()),
    );
    assert_eq!(reply.refused, None);
    let view = reply.view.unwrap();
    assert_eq!(
        view.entries[0].review.as_deref(),
        Some("Signing is done by the release job now.")
    );
    assert_eq!(view.runs[0].run.changes[0].state, State::Revisit);

    let reply = handle(
        &config,
        &state,
        &[],
        Request::RemoveEntries {
            run: run.id,
            change: 1,
        },
    );
    assert_eq!(reply.refused, None);
    let view = reply.view.unwrap();
    assert_eq!(view.entries[0].status, Status::Archived);
    assert_eq!(view.runs[0].run.changes[0].state, State::Removed);
    let reply = handle(
        &config,
        &state,
        &[],
        Request::Undo {
            run: run.id,
            change: Some(1),
            cut: None,
        },
    );
    assert_eq!(reply.refused, None);
    let view = reply.view.unwrap();
    assert_eq!(view.entries[0].status, Status::Active);
    assert_eq!(view.runs[0].run.changes[0].state, State::Revisit);
    let reply = handle(
        &config,
        &state,
        &[],
        Request::Review {
            ids: vec![id + 1],
            text: "nothing".into(),
        },
    );
    assert_eq!(reply.refused, Some(Refusal::NotFound { id: id + 1 }));
}

#[test]
fn proposals_are_found_adopted_and_dismissed_from_the_page() {
    let (dir, config, state) = dirs();
    let home = dir.path().join("home");
    std::fs::create_dir_all(home.join(".claude")).unwrap();
    std::fs::write(
        home.join(".claude/CLAUDE.md"),
        "Style: ~/notes/style.md\nQuality: ~/notes/quality/\n",
    )
    .unwrap();
    std::fs::create_dir_all(home.join("notes/quality")).unwrap();
    std::fs::write(home.join("notes/style.md"), "# Style\nShort.\n").unwrap();
    std::fs::write(home.join("notes/quality/a.md"), "# A\n").unwrap();
    let env = |_: &str| None;
    let at = |request: Request| {
        handle_at(
            &config,
            &state,
            &[],
            Some(Home {
                dir: &home,
                env: &env,
            }),
            request,
        )
    };
    let parse = |json: &str| serde_json::from_str::<Request>(json).unwrap();
    let found = at(parse(r#"{"action":"discover"}"#));
    let paths: Vec<String> = found
        .discovered
        .unwrap()
        .into_iter()
        .map(|p| p.path)
        .collect();
    assert_eq!(paths, ["~/notes/style.md", "~/notes/quality"]);
    assert!(
        found.view.unwrap().documents.is_empty(),
        "discovery stores nothing"
    );

    let adopted = at(parse(
        r#"{"action":"adopt","path":"~/notes/quality","title":"Quality","aliases":["QA"]}"#,
    ));
    assert_eq!(adopted.refused, None);
    let docs = adopted.view.unwrap().documents;
    assert_eq!(docs[0].title, "Quality");
    assert!(docs[0].folder.is_some());
    let left: Vec<String> = adopted
        .discovered
        .unwrap()
        .into_iter()
        .map(|p| p.path)
        .collect();
    assert_eq!(left, ["~/notes/style.md"]);

    let dismissed = at(parse(r#"{"action":"dismiss","path":"~/notes/style.md"}"#));
    assert_eq!(dismissed.discovered.unwrap(), Vec::new());
    assert_eq!(
        at(Request::Discover).discovered.unwrap(),
        Vec::new(),
        "dismissed stays dismissed"
    );

    let refused = at(parse(r#"{"action":"adopt","path":"~/nothing"}"#));
    assert_eq!(
        serde_json::to_value(refused.refused.unwrap()).unwrap(),
        serde_json::json!({"code": "not_adoptable", "reason": "missing"})
    );
}

/// A folder holding secret files is added without them; the reply and the stored document list
/// exactly what was left out, and no secret's content reaches the document or the reply. A file
/// that is a secret is refused with the rule that matched.
#[test]
fn a_folder_with_secrets_is_added_without_them_and_says_what_was_left_out() {
    let (dir, config, state) = dirs();
    let home = dir.path().join("home");
    let conf = home.join(".config");
    std::fs::create_dir_all(conf.join("cloudflare")).unwrap();
    std::fs::create_dir_all(conf.join("gcloud")).unwrap();
    std::fs::create_dir_all(conf.join("standards")).unwrap();
    std::fs::write(conf.join("cloudflare/api.env"), "CF_TOKEN=leak-marker-1\n").unwrap();
    std::fs::write(conf.join("cloudflare/notes.md"), "# Cloudflare notes\n").unwrap();
    std::fs::write(conf.join("gcloud/creds.md"), "# leak-marker-2\n").unwrap();
    std::fs::write(conf.join("standards/premium.md"), "# Premium\nFast.\n").unwrap();
    std::fs::write(conf.join("signing.key"), "leak-marker-3\n").unwrap();
    let env = |_: &str| None;
    let at = |request: Request| {
        handle_at(
            &config,
            &state,
            &[],
            Some(Home {
                dir: &home,
                env: &env,
            }),
            request,
        )
    };
    let parse = |json: &str| serde_json::from_str::<Request>(json).unwrap();
    let reply = at(parse(r#"{"action":"adopt","path":"~/.config"}"#));
    assert_eq!(reply.refused, None);
    let adopted = reply.adopted.clone().unwrap();
    assert_eq!(
        adopted.left_out,
        ["cloudflare/api.env", "gcloud/", "signing.key"]
    );
    let view = reply.view.clone().unwrap();
    let doc = view.documents.iter().find(|d| d.id == adopted.id).unwrap();
    let secret: Vec<&str> = doc
        .files
        .iter()
        .filter(|f| f.secret())
        .map(|f| f.path.as_str())
        .collect();
    assert_eq!(secret, adopted.left_out, "the list stays on the document");
    let json = serde_json::to_string(&reply).unwrap();
    for marker in [
        "leak-marker-1",
        "leak-marker-2",
        "leak-marker-3",
        "CF_TOKEN",
    ] {
        assert!(!json.contains(marker), "{marker} reached the page");
    }
    assert!(doc.text.contains("standards/premium.md"), "{}", doc.text);

    let refused = at(parse(
        r#"{"action":"adopt","path":"~/.config/cloudflare/api.env"}"#,
    ));
    assert_eq!(
        serde_json::to_value(refused.refused.unwrap()).unwrap(),
        serde_json::json!({
            "code": "not_adoptable",
            "reason": "secret",
            "rule": {"rule": "secret_name", "name": "api.env"}
        })
    );
}
