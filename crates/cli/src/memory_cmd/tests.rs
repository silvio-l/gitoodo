use super::*;

struct Fake {
    stdin: String,
    dirs: Option<(PathBuf, PathBuf)>,
}

impl Context for Fake {
    fn account_for(&self, repo: &str) -> Result<String, String> {
        if repo == "owner/app" {
            Ok("acc1".into())
        } else {
            Err(format!("no account has {repo}; name one with --account"))
        }
    }

    fn stdin(&mut self) -> Result<String, String> {
        Ok(std::mem::take(&mut self.stdin))
    }

    fn dirs(&self) -> Result<(PathBuf, PathBuf), String> {
        self.dirs
            .clone()
            .ok_or_else(|| "no folders in this test".into())
    }
}

fn run_in(store: &mut Store, words: &[&str]) -> Result<String, String> {
    run_with(store, words, "")
}

fn run_with(store: &mut Store, words: &[&str], stdin: &str) -> Result<String, String> {
    let args = parse(words)?;
    execute(
        store,
        &args,
        &mut Fake {
            stdin: stdin.into(),
            dirs: None,
        },
    )
}

fn store() -> (tempfile::TempDir, Store) {
    let dir = tempfile::tempdir().unwrap();
    let store = Store::open_in(dir.path()).unwrap();
    (dir, store)
}

#[test]
fn subcommands_parse() {
    assert_eq!(
        parse(&["list"]).unwrap(),
        MemoryArgs {
            command: MemoryCommand::List {
                scope: ScopeArg::Unset,
                kind: None,
                statuses: vec![Status::Active, Status::Proposed],
            },
            json: false,
        }
    );
    assert_eq!(
        parse(&[
            "list", "--status", "all", "--global", "--json", "--kind", "fact"
        ])
        .unwrap(),
        MemoryArgs {
            command: MemoryCommand::List {
                scope: ScopeArg::Global,
                kind: Some(Kind::Fact),
                statuses: vec![],
            },
            json: true,
        }
    );
    assert_eq!(
        parse(&[
            "add",
            "--kind",
            "location",
            "--repo",
            "o/r",
            "--account",
            "a",
            "--pin",
            "text here"
        ])
        .unwrap()
        .command,
        MemoryCommand::Add {
            scope: ScopeArg::Repo {
                repo: "o/r".into(),
                account: Some("a".into())
            },
            kind: Kind::Location,
            text: TextArg::Given("text here".into()),
            origin: Origin::Human,
            status: None,
            pinned: true,
        }
    );
    assert_eq!(
        parse(&[
            "edit",
            "#7",
            "--unpin",
            "--text-stdin",
            "--origin",
            "worker"
        ])
        .unwrap()
        .command,
        MemoryCommand::Edit {
            id: 7,
            scope: ScopeArg::Unset,
            kind: None,
            text: Some(TextArg::Stdin),
            status: None,
            pinned: Some(false),
            origin: Origin::Worker,
        }
    );
    assert_eq!(
        parse(&["show", "3"]).unwrap().command,
        MemoryCommand::Show(3)
    );
    assert_eq!(
        parse(&["remove", "3", "--json"]).unwrap(),
        MemoryArgs {
            command: MemoryCommand::Remove(3),
            json: true
        }
    );
    assert_eq!(
        parse(&["archive", "3"]).unwrap().command,
        MemoryCommand::Archive {
            id: 3,
            origin: Origin::Human
        }
    );
}

#[test]
fn bad_input_is_refused_with_a_reason() {
    for (words, part) in [
        (&[][..], "memory needs"),
        (&["forget"][..], "unknown memory command"),
        (&["show"][..], "needs an entry id"),
        (&["show", "x"][..], "no entry id"),
        (&["show", "1", "2"][..], "unexpected argument 2"),
        (&["add", "text"][..], "needs --kind"),
        (&["add", "--kind", "fact"][..], "needs a text"),
        (&["add", "--kind", "secret", "t"][..], "unknown kind secret"),
        (
            &["add", "--kind", "fact", "--status", "archived", "t"][..],
            "active or proposed",
        ),
        (
            &["add", "--kind", "fact", "--text", "a", "b"][..],
            "one text",
        ),
        (
            &["list", "--global", "--repo", "o/r"][..],
            "exclude each other",
        ),
        (&["list", "--account", "a"][..], "goes with --repo"),
        (&["list", "--text", "x"][..], "takes no --text"),
        (&["list", "--json", "--json"][..], "given twice"),
        (&["remove", "1", "--pin"][..], "takes no --pin"),
        (&["list", "--status"][..], "--status needs a value"),
        (&["list", "--status", "gone"][..], "unknown status"),
        (&["list", "--force"][..], "unknown option --force"),
    ] {
        let e = parse(words).unwrap_err();
        assert!(e.contains(part), "{words:?}: {e}");
    }
}

#[test]
fn add_list_show_edit_archive_remove() {
    let (_dir, mut store) = store();
    let out = run_in(
        &mut store,
        &[
            "add",
            "--kind",
            "location",
            "Forge token: login keychain, service nas-forge",
        ],
    )
    .unwrap();
    assert!(out.starts_with("added #1 (version 1, active"), "{out}");
    // The account comes from the configuration when the repository names only one.
    let out = run_with(
        &mut store,
        &[
            "add",
            "--kind",
            "preference",
            "--repo",
            "owner/app",
            "--text-stdin",
            "--origin",
            "worker",
        ],
        "Squash merges in this repository.\n",
    )
    .unwrap();
    assert!(out.contains("#2") && out.contains("proposed"), "{out}");

    let list = run_in(&mut store, &["list"]).unwrap();
    assert!(list.contains("#1 [location, global]"), "{list}");
    assert!(
        list.contains("#2 [preference, owner/app (acc1), proposed]"),
        "{list}"
    );
    assert!(
        list.contains("    Squash merges in this repository."),
        "{list}"
    );
    assert!(list.ends_with("2 entries, ~21 tokens"), "{list}");

    let json: serde_json::Value =
        serde_json::from_str(&run_in(&mut store, &["list", "--global", "--json"]).unwrap())
            .unwrap();
    assert_eq!(json["entries"].as_array().unwrap().len(), 1);
    assert_eq!(json["entries"][0]["scope"]["type"], "global");
    assert_eq!(json["tokens"], 12);

    run_in(&mut store, &["edit", "2", "--status", "active", "--pin"]).unwrap();
    let out = run_in(&mut store, &["edit", "2", "--text", "Rebase merges here."]).unwrap();
    assert!(out.starts_with("saved #2 (version 3, active"), "{out}");
    let show = run_in(&mut store, &["show", "2"]).unwrap();
    assert!(
        show.starts_with("#2 [preference, owner/app (acc1), pinned]"),
        "{show}"
    );
    assert!(show.contains("origin worker"), "{show}");
    let history: Vec<&str> = show.lines().skip_while(|l| *l != "history:").collect();
    assert_eq!(history.len(), 4, "{show}");
    assert!(history[1].contains("v3") && history[1].contains("edited by human"));
    assert!(history[2].contains("approved by human"));
    assert!(history[3].contains("created by worker: Squash merges"));
    let json: serde_json::Value =
        serde_json::from_str(&run_in(&mut store, &["show", "2", "--json"]).unwrap()).unwrap();
    assert_eq!(json["history"].as_array().unwrap().len(), 3);
    assert_eq!(json["entry"]["pinned"], true);

    // Another repository sees only the global entry.
    let other = run_in(
        &mut store,
        &["list", "--repo", "owner/app", "--account", "acc2", "--json"],
    )
    .unwrap();
    let other: serde_json::Value = serde_json::from_str(&other).unwrap();
    assert_eq!(other["entries"].as_array().unwrap().len(), 1);

    let out = run_in(&mut store, &["archive", "1"]).unwrap();
    assert!(out.starts_with("archived #1"), "{out}");
    assert!(!run_in(&mut store, &["list"]).unwrap().contains("#1 "));
    assert!(
        run_in(&mut store, &["list", "--status", "archived"])
            .unwrap()
            .contains("#1 ")
    );

    assert_eq!(
        run_in(&mut store, &["remove", "1"]).unwrap(),
        "removed #1 and its history"
    );
    assert_eq!(
        run_in(&mut store, &["show", "1"]).unwrap_err(),
        "no memory entry 1"
    );
    assert_eq!(
        run_in(&mut store, &["list", "--status", "archived"]).unwrap(),
        "no memory entries"
    );
}

#[test]
fn secrets_unknown_repos_and_empty_edits_are_errors() {
    let (_dir, mut store) = store();
    let e = run_in(
        &mut store,
        &[
            "add",
            "--kind",
            "fact",
            "token ghp_abcdefghijklmnopqrstuvwxyz0123",
        ],
    )
    .unwrap_err();
    assert!(e.contains("never the secret itself"), "{e}");
    assert!(!e.contains("ghp_"), "{e}");
    let e = run_in(
        &mut store,
        &["add", "--kind", "fact", "--repo", "other/repo", "text"],
    )
    .unwrap_err();
    assert!(e.contains("name one with --account"), "{e}");
    run_in(&mut store, &["add", "--kind", "fact", "text"]).unwrap();
    assert_eq!(
        run_in(&mut store, &["edit", "1"]).unwrap_err(),
        "memory edit needs something to change"
    );
    assert_eq!(
        run_in(&mut store, &["list"]).unwrap(),
        "#1 [fact, global] ~1 tokens\n    text\n1 entry, ~1 tokens"
    );
}

mod optimizing {
    use super::optimize::OptimizeCommand;
    use super::*;
    use gitoodo_core::memory::optimize;

    fn run(
        store: &mut Store,
        words: &[&str],
        stdin: &str,
        dirs: &tempfile::TempDir,
    ) -> Result<String, String> {
        let args = parse(words)?;
        execute(
            store,
            &args,
            &mut Fake {
                stdin: stdin.into(),
                dirs: Some((dirs.path().join("config"), dirs.path().join("state"))),
            },
        )
    }

    #[test]
    fn optimize_subcommands_parse() {
        let opt = |words: &[&str]| match parse(words).map(|a| (a.command, a.json)) {
            Ok((MemoryCommand::Optimize(c), json)) => Ok((c, json)),
            Ok(other) => panic!("{other:?}"),
            Err(e) => Err(e),
        };
        assert_eq!(
            opt(&["optimize", "input"]).unwrap(),
            (
                OptimizeCommand::Input {
                    unused_days: optimize::UNUSED_DAYS
                },
                false
            )
        );
        assert_eq!(
            opt(&["optimize", "submit", "--check"]).unwrap(),
            (OptimizeCommand::Submit { check: true }, false)
        );
        assert_eq!(
            opt(&["optimize", "reject", "#3", "--cut", "1", "--json"]).unwrap(),
            (
                OptimizeCommand::Reject {
                    run: 3,
                    change: None,
                    cut: Some(1)
                },
                true
            )
        );
        assert_eq!(
            opt(&["optimize", "undo", "2", "--change", "4"]).unwrap(),
            (
                OptimizeCommand::Undo {
                    run: 2,
                    change: Some(4),
                    cut: None
                },
                false
            )
        );
        assert_eq!(
            opt(&["optimize", "apply", "2", "--cut", "1"]).unwrap(),
            (
                OptimizeCommand::Apply {
                    run: 2,
                    change: None,
                    cut: Some(1)
                },
                false
            )
        );
        assert_eq!(
            opt(&["optimize", "undo", "2", "--cut", "1"]).unwrap().0,
            OptimizeCommand::Undo {
                run: 2,
                change: None,
                cut: Some(1)
            }
        );
        assert_eq!(
            opt(&["optimize", "remove", "2", "--change", "3"])
                .unwrap()
                .0,
            OptimizeCommand::Remove { run: 2, change: 3 }
        );
        for (words, error) in [
            (&["optimize"][..], "memory optimize needs input"),
            (&["optimize", "show"], "needs a value"),
            (&["optimize", "remove", "1", "--cut", "2"], "takes no --cut"),
            (&["optimize", "remove", "1"], "needs --change"),
            (
                &["optimize", "apply", "1", "--change", "1", "--cut", "1"],
                "exclude each other",
            ),
            (
                &["optimize", "reject", "1", "--change", "1", "--cut", "1"],
                "exclude each other",
            ),
            (&["optimize", "list", "7"], "unexpected argument 7"),
            (&["optimize", "rewrite"], "unknown memory optimize command"),
        ] {
            let got = opt(words).unwrap_err();
            assert!(got.contains(error), "{words:?}: {got}");
        }
    }

    const ANSWER: &str = r#"{"changes": [
        {"action": "shorten", "ids": [1], "text": "Forge token: keychain, service forge-dev", "reason": "wordy"},
        {"action": "shorten", "ids": [2], "text": "dev: fast-forward merges only", "reason": "wordy"}
    ], "cuts": []}"#;

    #[test]
    fn a_run_from_input_to_undo() {
        let dirs = tempfile::tempdir().unwrap();
        let (_dir, mut store) = store();
        run(
            &mut store,
            &[
                "add",
                "--kind",
                "location",
                "--origin",
                "worker",
                "--status",
                "active",
                "The token for the dev forge is in the login keychain under the service forge-dev",
            ],
            "",
            &dirs,
        )
        .unwrap();
        run(
            &mut store,
            &[
                "add",
                "--kind",
                "preference",
                "--pin",
                "Merges into dev are always done as fast-forward merges and nothing else",
            ],
            "",
            &dirs,
        )
        .unwrap();
        let input: serde_json::Value =
            serde_json::from_str(&run(&mut store, &["optimize", "input"], "", &dirs).unwrap())
                .unwrap();
        assert_eq!(input["entries"].as_array().unwrap().len(), 2);
        assert_eq!(input["entries"][0]["protected"], true);
        assert!(input["format"].as_str().unwrap().contains("\"action\""));
        assert!(!input["rules"].as_array().unwrap().is_empty());

        // A check shows the diff and changes nothing.
        let checked = run(
            &mut store,
            &["optimize", "submit", "--check"],
            ANSWER,
            &dirs,
        )
        .unwrap();
        assert!(
            checked.starts_with("checked, nothing changed:"),
            "{checked}"
        );
        assert!(checked.contains("    - The token for the dev forge"));
        assert!(checked.contains("    + Forge token: keychain"));
        assert!(store.optimizations(5).unwrap().is_empty());

        // A requested run is done once the answer is in.
        std::fs::create_dir_all(dirs.path().join("state")).unwrap();
        std::fs::write(dirs.path().join("state").join(optimize::REQUEST_FILE), b"").unwrap();
        let out = run(&mut store, &["optimize", "submit"], ANSWER, &dirs).unwrap();
        assert!(out.starts_with("run 1 "), "{out}");
        assert!(out.contains("1. shorten #1: applied"), "{out}");
        assert!(
            out.contains("2. shorten #2: pending") && out.contains("protected"),
            "{out}"
        );
        assert!(!optimize::requested(&dirs.path().join("state")));
        assert_eq!(
            store.get(1).unwrap().unwrap().text,
            "Forge token: keychain, service forge-dev"
        );
        let listed = run(&mut store, &["optimize", "list"], "", &dirs).unwrap();
        assert!(
            listed.contains("run 1 ") && listed.contains("1 waiting"),
            "{listed}"
        );

        // The person approves the pinned entry's change, then undoes the whole run.
        let applied = run(
            &mut store,
            &["optimize", "apply", "1", "--change", "2", "--json"],
            "",
            &dirs,
        )
        .unwrap();
        let applied: serde_json::Value = serde_json::from_str(&applied).unwrap();
        assert_eq!(applied["run"]["changes"][1]["state"], "applied");
        assert!(applied["savings"]["applied"].as_i64().unwrap() > 0);
        assert_eq!(
            store.get(2).unwrap().unwrap().text,
            "dev: fast-forward merges only"
        );
        let undone = run(&mut store, &["optimize", "undo", "1"], "", &dirs).unwrap();
        assert!(undone.contains("1. shorten #1: undone"), "{undone}");
        assert!(
            store
                .get(1)
                .unwrap()
                .unwrap()
                .text
                .starts_with("The token for the dev forge")
        );
        assert!(
            store
                .get(2)
                .unwrap()
                .unwrap()
                .text
                .starts_with("Merges into dev")
        );
        let shown = run(&mut store, &["optimize", "show", "1"], "", &dirs).unwrap();
        assert_eq!(shown, undone);
    }

    #[test]
    fn review_parses_and_notes_an_entry_for_the_next_run() {
        assert_eq!(
            parse(&["review", "#3", "Port changed"]).unwrap().command,
            MemoryCommand::Review {
                id: 3,
                text: TextArg::Given("Port changed".into())
            }
        );
        assert_eq!(
            parse(&["review", "3", "--text-stdin"]).unwrap().command,
            MemoryCommand::Review {
                id: 3,
                text: TextArg::Stdin
            }
        );
        assert!(
            parse(&["review", "3"])
                .unwrap_err()
                .contains("needs a note")
        );
        assert!(
            parse(&["review", "3", "--pin", "x"])
                .unwrap_err()
                .contains("--pin")
        );

        let dirs = tempfile::tempdir().unwrap();
        let (_dir, mut store) = store();
        run(
            &mut store,
            &[
                "add",
                "--kind",
                "fact",
                "The e2e forge listens on port 3300",
            ],
            "",
            &dirs,
        )
        .unwrap();
        let out = run(&mut store, &["review", "1", "It is 3000 now"], "", &dirs).unwrap();
        assert!(out.starts_with("noted on #1"), "{out}");
        assert!(out.contains("optimize request"), "{out}");
        let shown = run(&mut store, &["show", "1"], "", &dirs).unwrap();
        assert!(shown.contains("It is 3000 now"), "{shown}");
        let input: serde_json::Value =
            serde_json::from_str(&run(&mut store, &["optimize", "input"], "", &dirs).unwrap())
                .unwrap();
        assert_eq!(input["entries"][0]["review"], "It is 3000 now");
        let out = run(&mut store, &["review", "1", "--text-stdin"], "  ", &dirs).unwrap();
        assert_eq!(out, "note on #1 withdrawn");
        assert!(
            run(
                &mut store,
                &["review", "1", "token=abcdefabcdefabcdef1234"],
                "",
                &dirs
            )
            .is_err()
        );
    }

    #[test]
    fn a_cut_is_applied_and_undone_and_a_change_removed() {
        let dirs = tempfile::tempdir().unwrap();
        let (_dir, mut store) = store();
        run(
            &mut store,
            &[
                "add",
                "--kind",
                "fact",
                "--pin",
                "The old test server answers on port 8080 and nobody uses it",
            ],
            "",
            &dirs,
        )
        .unwrap();
        let answer = r#"{"changes": [{"action": "archive", "ids": [1], "reason": "unused"}],
            "cuts": [{"rule": "release", "text": "Milestones, releases and tags are the user's: never touch them.", "reason": "shorter"}]}"#;
        run(&mut store, &["optimize", "submit"], answer, &dirs).unwrap();
        let applied = run(
            &mut store,
            &["optimize", "apply", "1", "--cut", "1"],
            "",
            &dirs,
        )
        .unwrap();
        assert!(applied.contains("applied"), "{applied}");
        assert!(
            store
                .rule_overrides(&optimize::harness_rules())
                .unwrap()
                .contains_key("release")
        );
        let undone = run(
            &mut store,
            &["optimize", "undo", "1", "--cut", "1"],
            "",
            &dirs,
        )
        .unwrap();
        assert!(undone.contains("undone"), "{undone}");
        assert!(
            store
                .rule_overrides(&optimize::harness_rules())
                .unwrap()
                .is_empty()
        );

        let removed = run(
            &mut store,
            &["optimize", "remove", "1", "--change", "1"],
            "",
            &dirs,
        )
        .unwrap();
        assert!(removed.contains("1. archive #1: removed"), "{removed}");
        assert_eq!(store.get(1).unwrap().unwrap().status, Status::Archived);
        let back = run(
            &mut store,
            &["optimize", "undo", "1", "--change", "1"],
            "",
            &dirs,
        )
        .unwrap();
        assert!(back.contains("1. archive #1: pending"), "{back}");
        assert_eq!(store.get(1).unwrap().unwrap().status, Status::Active);
    }

    #[test]
    fn request_adds_the_job_and_asks_for_a_run() {
        let dirs = tempfile::tempdir().unwrap();
        let (_dir, mut store) = store();
        let out = run(&mut store, &["optimize", "request"], "", &dirs).unwrap();
        assert!(out.contains("requested"), "{out}");
        assert!(optimize::requested(&dirs.path().join("state")));
        let jobs =
            gitoodo_core::automations::prompt::AutomationsConfig::load(&dirs.path().join("config"))
                .unwrap();
        assert!(jobs.find(optimize::JOB_ID).is_some());
        assert!(
            run(&mut store, &["optimize", "submit"], "not json", &dirs)
                .unwrap_err()
                .contains("not in the expected format")
        );
    }
}
