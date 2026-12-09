use super::*;

const FILE: &str = "# Promises\n\
    Notes for people are not read.\n\
    - merge: hold\n\
    \n\
    ## A customer is never charged twice for one purchase\n\
    - check: `cargo test -p shop charge_once`\n\
    - paths: `src/billing/**`, `src/checkout/*.rs`\n\
    \n\
    ## Every order keeps its invoice\n\
    - check: make prove-invoices\n\
    - paths: src/invoices/ docs/invoice.tla\n\
    \n\
    ```\n\
    ## Not a promise inside a fence\n\
    ```\n";

fn files(paths: &[&str]) -> Vec<String> {
    paths.iter().map(|p| (*p).to_owned()).collect()
}

#[test]
fn the_file_reads_sentence_check_and_paths_per_promise() {
    let read = parse(FILE);
    assert_eq!(read.merge, MergeRule::Hold);
    assert!(read.problems.is_empty(), "{:?}", read.problems);
    assert_eq!(read.promises.len(), 2);
    let first = &read.promises[0];
    assert_eq!(
        first.text,
        "A customer is never charged twice for one purchase"
    );
    assert_eq!(first.check, "cargo test -p shop charge_once");
    assert_eq!(first.paths, ["src/billing/**", "src/checkout/*.rs"]);
    assert_eq!(
        read.promises[1].paths,
        ["src/invoices/", "docs/invoice.tla"]
    );
}

#[test]
fn a_promise_without_paths_or_check_is_named_as_a_problem() {
    let read = parse("- merge: maybe\n## Holds\n## Also holds\n- paths: a/**\n## Holds\n");
    assert_eq!(read.promises.len(), 2);
    assert_eq!(read.merge, MergeRule::Hold);
    let all = read.problems.join("\n");
    for part in [
        "\"maybe\"",
        "\"Holds\": no paths",
        "\"Holds\": no check",
        "named twice",
    ] {
        assert!(all.contains(part), "{part}: {all}");
    }
    assert!(touched(&read, &files(&["x.rs"])).is_empty());
    assert_eq!(parse("- merge: allow\n").merge, MergeRule::Allow);
}

/// Acceptance (#2349): a diff in covered paths names the promise, one outside names nothing.
#[test]
fn only_the_changed_paths_pick_their_promises() {
    let read = parse(FILE);
    let picked = touched(&read, &files(&["src/billing/refund/mod.rs", "README.md"]));
    assert_eq!(picked.len(), 1);
    assert_eq!(picked[0].check, "cargo test -p shop charge_once");
    assert_eq!(touched(&read, &files(&["src/invoices/pdf.rs"])).len(), 1);
    assert!(touched(&read, &files(&["src/checkout/deep/x.rs", "README.md"])).is_empty());
    assert!(touched(&read, &[]).is_empty());
}

#[test]
fn an_issue_names_promises_by_their_files_or_folders() {
    let read = parse(FILE);
    let body = "The refund in `src/billing/refund.rs` charges again.";
    assert_eq!(named(&read, body).len(), 1);
    // A folder above the covered paths names the promise too.
    assert_eq!(named(&read, "Look at src/billing/ please").len(), 1);
    assert_eq!(named(&read, "Change `src/invoices/pdf.rs`.").len(), 1);
    assert!(named(&read, "Make the button blue in src/ui/Button.tsx.").is_empty());
    assert!(named(&read, "See https://example.com/src/billing/x.rs").is_empty());
}

/// Acceptance (#2349): without touched promises the brief gets no word.
#[test]
fn the_brief_section_is_empty_without_touched_promises_and_short_with_them() {
    assert!(brief_section("dev", &[]).is_empty());
    let read = parse(FILE);
    let section = brief_section("dev", &touched(&read, &files(&["src/billing/a.rs"])));
    assert!(section.starts_with(BRIEF_HEADING));
    for part in [
        "`.gitoodo/promises.md` on `dev`",
        "never change, weaken or remove a promise",
        "`gitoodo ask`",
        "- A customer is never charged twice for one purchase (check `cargo test -p shop \
         charge_once`; files `src/billing/**`, `src/checkout/*.rs`)",
        "`gitoodo worker pr` runs the checks",
    ] {
        assert!(section.contains(part), "{part}: {section}");
    }
    assert!(!section.contains("invoice"));
    assert!(section.lines().count() <= 3, "{section}");
}

#[test]
fn the_report_travels_in_the_body_and_comes_out_again() {
    let report = Report {
        commit: "0123456789abcdef".into(),
        runs: vec![CheckRun {
            promise: "Never -- twice".into(),
            command: "make check -->".into(),
            outcome: Outcome::Passed,
            code: Some(0),
        }],
    };
    let marker = report.marker();
    assert!(!marker[4..marker.len() - 3].contains("--"), "{marker}");
    let body = format!("What changed.\n\n{marker}");
    let (rest, back) = take_report(&body);
    assert_eq!(rest, "What changed.");
    assert_eq!(back, Some(report));
    assert_eq!(take_report("Plain").1, None);
    let (rest, back) = take_report(&format!("{REPORT_MARKER}not json -->"));
    assert!(rest.is_empty());
    assert_eq!(back, None);
}

/// Acceptance (#2349): the check's result stands in the pull request description.
#[test]
fn the_pull_request_lists_every_check_with_its_result() {
    let report = Report {
        commit: "0123456789abcdef".into(),
        runs: vec![
            CheckRun {
                promise: "A | B".into(),
                command: "cargo test".into(),
                outcome: Outcome::Passed,
                code: Some(0),
            },
            CheckRun {
                promise: "C".into(),
                command: "tlc spec.tla".into(),
                outcome: Outcome::NotRun,
                code: None,
            },
        ],
    };
    let de = pr_section(&report, Locale::De);
    for part in [
        "### Zusagen",
        "`0123456789`",
        "| A \\| B | `cargo test` | ✅ bestanden |",
        "| C | `tlc spec.tla` | ⚠️ nicht gelaufen |",
    ] {
        assert!(de.contains(part), "{part}: {de}");
    }
    assert!(pr_section(&report, Locale::En).contains("✅ passed"));
    assert!(pr_section(&Report::default(), Locale::De).is_empty());
    // A second delivery replaces the section; a body without one gets it at its end.
    let body = with_section("Text", &de);
    assert!(body.starts_with("Text\n\n<!-- gitoodo:promises -->"));
    let en = pr_section(&report, Locale::En);
    let again = with_section(&body, &en);
    assert!(again.contains("### Promises") && !again.contains("### Zusagen"));
    assert_eq!(with_section("Text", ""), "Text");
    assert_eq!(with_section("", &en), en);
}

#[test]
fn every_locale_has_its_words() {
    for locale in Locale::ALL {
        let t = texts::of(locale);
        assert!(t.intro.contains("{commit}"));
        assert!(t.intro.contains(FILE_PATH));
        assert!(!t.heading.is_empty() && !t.not_run.is_empty());
    }
}

#[test]
fn the_merge_holds_for_touched_promises_that_did_not_pass() {
    let read = parse(FILE);
    let run = |promise: &str, outcome| CheckRun {
        promise: promise.into(),
        command: String::new(),
        outcome,
        code: None,
    };
    let charge = "A customer is never charged twice for one purchase";
    let listed = |paths: &[&str]| crate::forge::pulls::PullFiles {
        paths: files(paths),
        complete: true,
    };
    let billing = listed(&["src/billing/a.rs"]);
    let head = "0123456789abcdef";
    let on = |commit: &str, runs: Vec<CheckRun>| Report {
        commit: commit.into(),
        runs,
    };
    assert_eq!(
        merge_hold(&read, &billing, head, None),
        [(charge.to_owned(), Unmet::NotRun)]
    );
    let failed = on(head, vec![run(charge, Outcome::Failed)]);
    assert_eq!(
        merge_hold(&read, &billing, head, Some(&failed)),
        [(charge.to_owned(), Unmet::Failed)]
    );
    let passed = on(head, vec![run(charge, Outcome::Passed)]);
    assert!(merge_hold(&read, &billing, head, Some(&passed)).is_empty());
    let short = on("0123456", vec![run(charge, Outcome::Passed)]);
    assert!(merge_hold(&read, &billing, head, Some(&short)).is_empty());
    // A pass on an older commit says nothing about commits pushed after it.
    let older = on("fedcba9876543210", vec![run(charge, Outcome::Passed)]);
    assert_eq!(
        merge_hold(&read, &billing, head, Some(&older)),
        [(charge.to_owned(), Unmet::NotRun)]
    );
    assert!(merge_hold(&read, &listed(&["README.md"]), head, None).is_empty());
    let allow = parse(&FILE.replace("merge: hold", "merge: allow"));
    assert!(merge_hold(&allow, &billing, head, None).is_empty());
    // A cut file list leaves no promise out (#3001).
    let cut = crate::forge::pulls::PullFiles {
        complete: false,
        ..listed(&["README.md"])
    };
    assert!(!merge_hold(&read, &cut, head, None).is_empty());
}

#[test]
fn the_store_keeps_the_last_green_commit_per_promise() {
    let dir = tempfile::tempdir().unwrap();
    let key = store::key("acc", "o/r");
    let report = |commit: &str, outcome| Report {
        commit: commit.into(),
        runs: vec![CheckRun {
            promise: "P".into(),
            command: "c".into(),
            outcome,
            code: None,
        }],
    };
    store::record(dir.path(), &key, 7, &report("aaa", Outcome::Passed), 10);
    store::record(dir.path(), &key, 8, &report("bbb", Outcome::Failed), 20);
    let green = store::green(dir.path(), &key);
    assert_eq!(green["P"].commit, "aaa");
    assert_eq!(green["P"].pull, 7);
    assert_eq!(
        store::pull(dir.path(), &key, 8).unwrap().report.runs[0].outcome,
        Outcome::Failed
    );
    assert!(store::pull(dir.path(), &key, 9).is_none());
    // A report on a new commit drops the runs of the old one, also those of other promises.
    let other = Report {
        commit: "ccc".into(),
        runs: vec![CheckRun {
            promise: "Q".into(),
            command: "c".into(),
            outcome: Outcome::Passed,
            code: None,
        }],
    };
    store::record(dir.path(), &key, 7, &other, 30);
    let kept = store::pull(dir.path(), &key, 7).unwrap().report;
    assert_eq!(kept.commit, "ccc");
    assert_eq!(kept.runs.len(), 1);
    assert_eq!(kept.runs[0].promise, "Q");
    assert!(store::green(dir.path(), "other").is_empty());
}

#[test]
fn a_promise_whose_paths_changed_since_its_green_commit_is_stale() {
    let read = parse(FILE);
    let promise = &read.promises[0];
    let green = store::Green {
        commit: "aaa".into(),
        at: 1,
        pull: 1,
    };
    assert_eq!(standing(promise, None, None).0, Standing::Unchecked);
    assert_eq!(
        standing(promise, Some(&green), Some(&[])).0,
        Standing::Current
    );
    let changed = files(&["README.md", "src/billing/x.rs"]);
    let (stale, named) = standing(promise, Some(&green), Some(&changed));
    assert_eq!(stale, Standing::Stale);
    assert_eq!(named, ["src/billing/x.rs"]);
    assert_eq!(
        standing(promise, Some(&green), Some(&files(&["README.md"]))).0,
        Standing::Current
    );
    // No comparison from the forge: not claimed current.
    assert_eq!(standing(promise, Some(&green), None).0, Standing::Stale);
}
