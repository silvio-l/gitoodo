use super::*;
use crate::memory::{Status, Store, path_in};

/// Lessons as workers proposed them for every repository, anonymised (repository, file and
/// product names replaced), with what the rules make of them.
const CASES: &[(&str, Verdict)] = &[
    // About one repository's code, tests or libraries.
    (
        "The jitter buffer latency test is flaky under load; run it with --test-threads=1.",
        Verdict::Repo,
    ),
    (
        "In `src/audio/mixer.rs` the sample rate is fixed at 48 kHz; resample before mixing.",
        Verdict::Repo,
    ),
    (
        "Call `ParserState::reset()` before reusing a parser, else old tokens leak into the next \
         message.",
        Verdict::Repo,
    ),
    (
        "This project pins the JSON library to 1.0.190 because of a derive bug.",
        Verdict::Repo,
    ),
    (
        "The billing schema migration must run before the seed fixtures load.",
        Verdict::Repo,
    ),
    (
        "acme/phone: the call screen keeps a wake lock while a call is ringing.",
        Verdict::Repo,
    ),
    // How workers work anywhere.
    (
        "Rebase the branch on origin/dev before pushing; the forge only takes fast-forward \
         merges.",
        Verdict::Harness,
    ),
    ("Answer in the language of the issue.", Verdict::Harness),
    (
        "Start the test app with `GITOODO_UI_AUTOMATION=1` and quit it afterwards; never touch \
         the user's running app.",
        Verdict::Unsure,
    ),
    (
        "On the Linux host, ssh needs -A so the agent can reach the keychain.",
        Verdict::Harness,
    ),
    (
        "Holds in every repository: keep commit messages in English.",
        Verdict::Harness,
    ),
    // The rules cannot tell: left to a model.
    (
        "Run the tests before you open a pull request.",
        Verdict::Unsure,
    ),
    ("Prefer small, focused changes.", Verdict::Unsure),
    // A person is no lesson for every repository (#2241).
    ("Never ask Mara to create follow-up issues.", Verdict::Repo),
    (
        "Ping @mara-k before merging a release branch.",
        Verdict::Repo,
    ),
    ("Mara prefers squash merges on the forge.", Verdict::Repo),
    // ...but people's roles and capitalised words that are no names stay harness lessons.
    (
        "The user does not want follow-up issues; put drafts into the pull request instead.",
        Verdict::Harness,
    ),
    (
        "Windows does not start ssh-agent on its own; start it on the host first.",
        Verdict::Harness,
    ),
    // A project's stack or Gitoodo's own developer commands.
    (
        "Composer needs --no-interaction on worker machines.",
        Verdict::Repo,
    ),
    (
        "Homebrew PHP is newer than the formatter supports; set its ignore variable before commits.",
        Verdict::Repo,
    ),
    (
        "gitoodo trace OWNER/REPO#N --local shows the state of a referenced issue.",
        Verdict::Repo,
    ),
];

#[test]
fn the_rules_tell_harness_lessons_from_repository_ones() {
    for (text, expected) in CASES {
        let got = classify(text, &["acme/phone"]);
        assert_eq!(got.verdict, *expected, "{text}: {}", got.why);
    }
}

#[test]
fn a_repository_name_counts_only_as_a_word_of_some_length() {
    assert_eq!(
        classify("Keep the phone charged.", &["acme/phone"]).verdict,
        Verdict::Repo
    );
    assert_eq!(
        classify("Use the app.", &["acme/app"]).verdict,
        Verdict::Unsure
    );
    assert_eq!(
        classify("Smartphones differ.", &["acme/phone"]).verdict,
        Verdict::Unsure
    );
}

#[test]
fn an_issue_key_names_its_account_and_repository() {
    assert_eq!(
        origin_of("forge/acme/phone#12"),
        Some(("forge".into(), "acme/phone".into()))
    );
    assert_eq!(
        origin_of("lab/group/sub/app#3"),
        Some(("lab".into(), "group/sub/app".into()))
    );
    for bad in [
        "forge/acme#1",
        "acme/phone",
        "forge/acme/phone#x",
        "#1",
        "forge//x#1",
    ] {
        assert_eq!(origin_of(bad), None, "{bad}");
    }
}

/// Global entries in use, and archived ones.
fn counts(store: &Store) -> (i64, i64) {
    let count = |sql: &str| -> i64 { store.conn().query_row(sql, [], |r| r.get(0)).unwrap() };
    (
        count("SELECT count(*) FROM entries WHERE account IS NULL AND status != 'archived'"),
        count("SELECT count(*) FROM entries WHERE account IS NULL AND status = 'archived'"),
    )
}

#[test]
fn global_entries_about_one_repository_become_its_notes_once() {
    let dir = tempfile::tempdir().unwrap();
    let path = path_in(dir.path());
    {
        let store = Store::open_at_version(&path, 4).unwrap();
        let insert = |text: &str, origin: &str, status: &str, issues: &[&str]| {
            store
                .conn()
                .execute(
                    "INSERT INTO entries (kind, text, origin, status, created, updated)
                     VALUES ('procedure', ?1, ?2, ?3, '2026-10-01T00:00:00Z',
                             '2026-10-01T00:00:00Z')",
                    rusqlite::params![text, origin, status],
                )
                .unwrap();
            let id = store.conn().last_insert_rowid();
            store
                .conn()
                .execute(
                    "INSERT INTO history (entry_id, version, at, change, origin, kind, text,
                                          status, pinned)
                     VALUES (?1, 1, '2026-10-01T00:00:00Z', 'created', ?2, 'procedure', ?3, ?4,
                             0)",
                    rusqlite::params![id, origin, text, status],
                )
                .unwrap();
            for issue in issues {
                store
                    .conn()
                    .execute(
                        "INSERT INTO sightings (entry_id, issue, at) VALUES (?1, ?2, 't')",
                        rusqlite::params![id, issue],
                    )
                    .unwrap();
            }
        };
        // 1: a person's rule stays, whatever it says.
        insert("The jitter buffer test is slow.", "human", "active", &[]);
        // 2: one repository's test, proposed from two of its issues: a note.
        insert(
            CASES[0].0,
            "worker",
            "active",
            &["forge/acme/phone#12", "forge/acme/phone#15"],
        );
        // 3: the workflow: stays.
        insert(CASES[6].0, "worker", "active", &["forge/acme/phone#12"]);
        // 4: a source file, proposed in two repositories: a note in each.
        insert(
            CASES[1].0,
            "worker",
            "proposed",
            &["forge/acme/phone#3", "lab/kit/audio#9"],
        );
        // 5: the rules cannot tell: stays for a model.
        insert(CASES[11].0, "worker", "active", &["forge/acme/phone#4"]);
        // 6: no proposing issue: no repository to hand it to.
        insert(CASES[4].0, "worker", "active", &[]);
        // 7: disputed: a person looks at it.
        insert(CASES[2].0, "worker", "disputed", &["forge/acme/phone#5"]);
        // Before: 7 global entries in use.
        assert_eq!(counts(&store), (7, 0));
    }
    let store = Store::open(&path).unwrap();
    // After: 5 truly global (or undecided), 2 rerouted into 3 notes.
    assert_eq!(counts(&store), (5, 2));
    let notes = store.all_notes().unwrap();
    let got: Vec<(&str, &str, Option<i64>, i64)> = notes
        .iter()
        .map(|n| (n.account.as_str(), n.repo.as_str(), n.entry_id, n.seen))
        .collect();
    assert_eq!(
        got,
        [
            ("forge", "acme/phone", Some(2), 2),
            ("forge", "acme/phone", Some(4), 1),
            ("lab", "kit/audio", Some(4), 1),
        ]
    );
    assert_eq!(
        notes[0].sources,
        ["memory #2", "forge/acme/phone#12", "forge/acme/phone#15"]
    );
    for id in [2, 4] {
        assert_eq!(store.get(id).unwrap().unwrap().status, Status::Archived);
        let last = store.history(id).unwrap().pop().unwrap();
        assert_eq!(last.version, 2);
        assert!(last.note.unwrap().contains("handed over as a note of"));
    }
    for id in [1, 3, 5, 6] {
        assert_eq!(
            store.get(id).unwrap().unwrap().status,
            Status::Active,
            "#{id}"
        );
        assert_eq!(store.history(id).unwrap().len(), 1);
    }
    assert_eq!(store.get(7).unwrap().unwrap().status, Status::Disputed);
}
