//! The memory section of a worker's brief (#2072).

use super::*;
use crate::memory::{Entry, Kind, NewEntry, Origin, Scope, Status, Store};

fn entry(id: i64, text: &str) -> Entry {
    Entry {
        id,
        scope: Scope::Global,
        kind: Kind::Fact,
        text: text.into(),
        origin: Origin::Human,
        status: Status::Active,
        pinned: false,
        use_count: 0,
        last_used: None,
        created: "2026-11-01T10:00:00Z".into(),
        updated: "2026-11-01T10:00:00Z".into(),
        version: 1,
        tokens: crate::memory::estimate_tokens(text),
        note: None,
        seen_in: 0,
        review: None,
    }
}

fn shown(section: &str) -> Vec<&str> {
    section.lines().filter(|l| l.starts_with("- #")).collect()
}

#[test]
fn pinned_first_then_most_used_then_most_recent() {
    let mut used_once = entry(1, "used once");
    used_once.use_count = 1;
    let mut used_often = entry(2, "used often");
    used_often.use_count = 5;
    let mut pinned = entry(3, "pinned but never used");
    pinned.pinned = true;
    let old = entry(4, "never used, old");
    let mut fresh = entry(5, "never used, changed lately");
    fresh.updated = "2026-11-20T10:00:00Z".into();
    let mut used_lately = entry(6, "never counted, used lately");
    used_lately.last_used = Some("2026-11-22T10:00:00Z".into());
    let (section, ids) = memory_section(
        &[used_once, used_often, pinned, old, fresh, used_lately],
        1000,
    );
    assert_eq!(ids, vec![3, 2, 1, 6, 5, 4]);
    assert!(section.starts_with("## Memory\n"));
    assert_eq!(
        shown(&section),
        [
            "- #3 [fact] pinned but never used",
            "- #2 [fact] used often",
            "- #1 [fact] used once",
            "- #6 [fact] never counted, used lately",
            "- #5 [fact] never used, changed lately",
            "- #4 [fact] never used, old",
        ]
    );
    assert!(!section.contains("left out"));
}

#[test]
fn only_active_entries_are_shown() {
    let mut proposed = entry(1, "a proposal nobody approved");
    proposed.status = Status::Proposed;
    let mut archived = entry(2, "an archived note");
    archived.status = Status::Archived;
    let (section, ids) = memory_section(&[proposed, archived, entry(3, "in use")], 1000);
    assert_eq!(ids, vec![3]);
    assert!(!section.contains("proposal") && !section.contains("archived"));
    assert!(
        !section.contains("left out"),
        "inactive ones are not counted"
    );
}

#[test]
fn the_budget_holds_and_what_is_left_out_is_only_counted() {
    let long = "word ".repeat(60);
    let mut big = entry(1, long.trim());
    big.pinned = true;
    let entries = [
        big,
        entry(2, "short one"),
        entry(3, "short two"),
        entry(4, "short three"),
    ];
    let expected = memory_with_omitted(
        &format!(
            "{MEMORY_HEAD}\n{}\n{}",
            memory_line(&entries[3]),
            memory_line(&entries[2])
        ),
        2,
    );
    let budget = crate::memory::estimate_tokens(&format!("\n\n{expected}"));
    let (section, ids) = memory_section(&entries, budget);
    assert_eq!(ids, vec![4, 3], "{section}");
    assert!(crate::memory::estimate_tokens(&format!("\n\n{section}")) <= budget);
    assert!(!section.contains("word word"), "the long one is not shown");
    assert!(section.ends_with("(2 more entries left out for the token budget.)"));
    for budget in 0..250 {
        let (section, _) = memory_section(&entries, budget);
        assert!(
            section.is_empty()
                || crate::memory::estimate_tokens(&format!("\n\n{section}")) <= budget
        );
    }
}

#[test]
fn no_entries_or_none_fitting_give_no_section() {
    assert_eq!(memory_section(&[], 500), (String::new(), vec![]));
    let (section, ids) = memory_section(&[entry(1, "does not fit in one token")], 1);
    assert!(section.is_empty() && ids.is_empty());
}

#[test]
fn a_text_of_several_lines_stays_under_its_entry() {
    let mut steps = entry(1, "Release:\n1. tag\n2. build");
    steps.kind = Kind::Procedure;
    steps.scope = Scope::repo("acc", "o/r").unwrap();
    let (section, _) = memory_section(&[steps], 500);
    assert!(section.contains("- #1 [procedure, this repository] Release:\n  1. tag\n  2. build"));
}

#[test]
fn without_entries_the_brief_has_only_the_learning_rule() {
    let dir = tempfile::tempdir().unwrap();
    let section = memory_for_worker(dir.path(), "acc", "o/r", MEMORY_TOKENS).unwrap();
    assert_eq!(section, LEARNING_RULE);
    assert!(
        !crate::memory::path_in(dir.path()).exists(),
        "no memory file is created for a brief"
    );
    // An empty file: no memory section either.
    Store::open_in(dir.path()).unwrap();
    assert_eq!(
        memory_for_worker(dir.path(), "acc", "o/r", MEMORY_TOKENS).unwrap(),
        LEARNING_RULE
    );
    // Memory switched off: not even the rule.
    assert!(
        memory_for_worker(dir.path(), "acc", "o/r", 0)
            .unwrap()
            .is_empty()
    );
}

#[test]
fn the_learning_rule_names_both_commands_and_what_is_worth_keeping() {
    // #2236: global harness lessons only, one per run, short; #2241: repository knowledge is a note.
    assert!(!LEARNING_RULE.contains("global|repo"));
    for needle in [
        "gitoodo worker remember --scope global --kind fact|procedure|preference|location",
        "--from-answer",
        "gitoodo worker dispute <id> --reason",
        "never a secret",
        "at most one entry per run",
        "at most 40 words",
        "a later run time or a failed attempt",
        "single test cases",
        "every repository",
        "`--scope repo`",
    ] {
        assert!(LEARNING_RULE.contains(needle), "{needle}");
    }
    // Lean: it goes into every brief.
    assert!(
        crate::memory::estimate_tokens(LEARNING_RULE) < 130,
        "tokens={}",
        crate::memory::estimate_tokens(LEARNING_RULE)
    );
}

#[test]
fn disputed_entries_are_not_given_to_workers() {
    let mut disputed = entry(1, "a note a worker reported wrong");
    disputed.status = Status::Disputed;
    let (section, ids) = memory_section(&[disputed, entry(2, "in use")], 1000);
    assert_eq!(ids, vec![2]);
    assert!(!section.contains("reported wrong"));
}

fn add(store: &mut Store, scope: Scope, text: &str, status: Status) -> i64 {
    store
        .add(NewEntry {
            scope,
            kind: Kind::Location,
            text: text.into(),
            origin: Origin::Human,
            status,
            pinned: false,
        })
        .unwrap()
        .id
}

#[test]
fn a_worker_gets_global_and_matching_repo_entries_and_counts_their_use() {
    let dir = tempfile::tempdir().unwrap();
    let mut store = Store::open_in(dir.path()).unwrap();
    let global = add(&mut store, Scope::Global, "Global note", Status::Active);
    let own = add(
        &mut store,
        Scope::repo("acc", "o/r").unwrap(),
        "Own repository note",
        Status::Active,
    );
    let other_repo = add(
        &mut store,
        Scope::repo("acc", "o/other").unwrap(),
        "Other repository note",
        Status::Active,
    );
    let other_account = add(
        &mut store,
        Scope::repo("acc2", "o/r").unwrap(),
        "Other account note",
        Status::Active,
    );
    let proposed = add(&mut store, Scope::Global, "Proposed note", Status::Proposed);
    drop(store);

    let section = memory_for_worker(dir.path(), "acc", "O/R", MEMORY_TOKENS).unwrap();
    assert!(section.contains(&format!("- #{global} [location] Global note")));
    assert!(section.contains(&format!(
        "- #{own} [location, this repository] Own repository note"
    )));
    assert!(section.ends_with(LEARNING_RULE), "the rule comes last");
    for absent in ["Other repository", "Other account", "Proposed"] {
        assert!(!section.contains(absent), "{absent}: {section}");
    }
    assert!(!section.contains("left out"));

    let store = Store::open_in(dir.path()).unwrap();
    for (id, count) in [
        (global, 1),
        (own, 1),
        (other_repo, 0),
        (other_account, 0),
        (proposed, 0),
    ] {
        let entry = store.get(id).unwrap().unwrap();
        assert_eq!(entry.use_count, count, "{}", entry.text);
        assert_eq!(entry.last_used.is_some(), count > 0, "{}", entry.text);
        assert_eq!(entry.version, 1, "a use is no new version");
    }
    drop(store);

    // A budget of 0 switches memory off and counts nothing.
    assert!(
        memory_for_worker(dir.path(), "acc", "o/r", 0)
            .unwrap()
            .is_empty()
    );
    let store = Store::open_in(dir.path()).unwrap();
    assert_eq!(store.get(global).unwrap().unwrap().use_count, 1);
}

#[test]
fn exact_budget_boundary_includes_all_formatting() {
    let entries = [entry(1, "Änderung\n日本語")];
    let (full, _) = memory_section(&entries, MEMORY_TOKENS);
    let cost = crate::memory::estimate_tokens(&format!("\n\n{full}"));
    assert_eq!(memory_section(&entries, cost), (full, vec![1]));
    assert_eq!(memory_section(&entries, cost - 1), (String::new(), vec![]));
}

#[test]
fn memory_budget_config_defaults_and_roundtrips() {
    use crate::orchestration::config::DispatchConfig;
    let default: DispatchConfig = serde_json::from_str("{}").unwrap();
    assert_eq!(default.memory_tokens, MEMORY_TOKENS);
    for budget in [0, 100, MEMORY_TOKENS, MAX_MEMORY_TOKENS] {
        let config = DispatchConfig {
            memory_tokens: budget,
            ..Default::default()
        };
        let json = serde_json::to_string(&config).unwrap();
        let restored: DispatchConfig = serde_json::from_str(&json).unwrap();
        assert_eq!(restored.memory_tokens, budget);
    }
}

#[test]
fn omitted_entries_are_not_marked_used_and_repeated_delivery_counts_again() {
    let dir = tempfile::tempdir().unwrap();
    let mut store = Store::open_in(dir.path()).unwrap();
    let large = add(
        &mut store,
        Scope::Global,
        &"long ".repeat(400),
        Status::Active,
    );
    let small = add(&mut store, Scope::Global, "A short note", Status::Active);
    for count in 1..=2 {
        let section = memory_for_worker(dir.path(), "acc", "o/r", 100).unwrap();
        assert!(section.contains("A short note"));
        assert!(section.contains("1 more entry left out"));
        assert_eq!(store.get(small).unwrap().unwrap().use_count, count);
        assert!(store.get(small).unwrap().unwrap().last_used.is_some());
        let omitted = store.get(large).unwrap().unwrap();
        assert_eq!(omitted.use_count, 0);
        assert_eq!(omitted.last_used, None);
    }
}

fn realistic_entries() -> Vec<Entry> {
    let mut e47 = entry(
        47,
        "Windows test desktop via agent-desktop: invoke-interactive.ps1 picks up the Gitoodo shim",
    );
    e47.use_count = 943;
    let mut e50 = entry(
        50,
        "REA 6.10.1 braucht jadx-headless-mcp 0.7.1 (nicht 0.8.0), path ~/.local/share/rea-jadx/",
    );
    e50.use_count = 635;
    let mut e51 = entry(
        51,
        "Auf hpbox Rust-Builds über Visual Studio 2022 BuildTools/Common7/Tools/VsDevCmd.bat mit -arch=x64",
    );
    e51.use_count = 495;
    let mut e52 = entry(
        52,
        "YouTube via yt-dlp on worker Macs: request only --sub-langs en-orig",
    );
    e52.use_count = 449;
    let mut e53 = entry(
        53,
        "Before a Windows GUI test makes an app open a URL, start the user's browser normally (taskbar)",
    );
    e53.use_count = 372;
    let mut e54 = entry(
        54,
        "Pi 1.7.0 auf dem Mac Studio nutzt den lokalen Strata-Provider des EVO-X2 (local-ai-srv)",
    );
    e54.use_count = 122;
    vec![e47, e50, e51, e52, e53, e54]
}

#[test]
fn context_filter_drops_unrelated_memories_on_macos_codex_run() {
    let entries = realistic_entries();
    let ctx = MemoryContext {
        repo: "internal-repo",
        issue_title: "Tighten triage prompt for small verifiable slices",
        issue_body: "Keep triage rules lean so workers split oversized issues cleanly.",
        labels: &["area:triage".into()],
        host: None,
        os: Some("macos"),
        agent: Some("codex"),
    };
    let (section, ids) = memory_section_for(&entries, MEMORY_TOKENS, &ctx);
    assert!(ids.is_empty(), "unexpected matches: {ids:?}\n{section}");
    assert!(section.is_empty());
}

#[test]
fn context_filter_selects_host_and_os_matching_entry_on_hpbox() {
    let entries = realistic_entries();
    let ctx = MemoryContext {
        repo: "internal-repo",
        issue_title: "Fix cargo build linking on Windows",
        issue_body: "Ensure Rust builds find the MSVC linker cleanly.",
        labels: &[],
        host: Some("hpbox"),
        os: Some("windows"),
        agent: Some("codex"),
    };
    let (section, ids) = memory_section_for(&entries, MEMORY_TOKENS, &ctx);
    assert_eq!(ids, vec![51], "{section}");
    assert!(!section.contains("left out"));
}

#[test]
fn context_filter_selects_windows_desktop_entries_when_issue_mentions_them() {
    let entries = realistic_entries();
    let ctx = MemoryContext {
        repo: "internal-repo",
        issue_title: "Verify Windows browser link in agent-desktop GUI test",
        issue_body: "Open external URL from desktop app on Windows and verify browser opens.",
        labels: &["windows".into(), "agent-desktop".into()],
        host: None,
        os: Some("macos"),
        agent: Some("codex"),
    };
    let (_, ids) = memory_section_for(&entries, MEMORY_TOKENS, &ctx);
    assert!(ids.contains(&47), "missing #47 in {ids:?}");
    assert!(ids.contains(&53), "missing #53 in {ids:?}");
    assert!(!ids.contains(&50) && !ids.contains(&52) && !ids.contains(&54));
}

#[test]
fn context_filter_matches_tool_and_agent_and_always_keeps_pinned() {
    let mut entries = realistic_entries();
    let mut pinned = entry(99, "Always reply in German in forge comments");
    pinned.pinned = true;
    entries.push(pinned);

    let yt_ctx = MemoryContext {
        repo: "internal-repo",
        issue_title: "Fetch captions with yt-dlp",
        issue_body: "Download YouTube transcript without hitting rate limits.",
        labels: &[],
        host: None,
        os: Some("macos"),
        agent: Some("codex"),
    };
    let (_, yt_ids) = memory_section_for(&entries, MEMORY_TOKENS, &yt_ctx);
    assert_eq!(yt_ids, vec![99, 52]);

    let pi_ctx = MemoryContext {
        repo: "internal-repo",
        issue_title: "Small refactoring in brief builder",
        issue_body: "Clean up helper formatting.",
        labels: &[],
        host: None,
        os: Some("macos"),
        agent: Some("pi"),
    };
    let (_, pi_ids) = memory_section_for(&entries, MEMORY_TOKENS, &pi_ctx);
    assert_eq!(pi_ids, vec![99, 54]);
}

#[test]
fn context_filtered_out_entries_are_not_marked_used() {
    let dir = tempfile::tempdir().unwrap();
    let mut store = Store::open_in(dir.path()).unwrap();
    let win = add(
        &mut store,
        Scope::Global,
        "Auf hpbox Rust-Builds über Visual Studio VsDevCmd.bat",
        Status::Active,
    );
    let yt = add(
        &mut store,
        Scope::Global,
        "YouTube via yt-dlp on worker Macs: request only --sub-langs en-orig",
        Status::Active,
    );
    drop(store);

    let ctx = MemoryContext {
        repo: "internal-repo",
        issue_title: "Add yt-dlp subtitle retry",
        issue_body: "Retry YouTube transcript fetch on transient errors.",
        labels: &[],
        host: None,
        os: Some("macos"),
        agent: Some("codex"),
    };
    let section =
        memory_for_worker_in_context(dir.path(), "acc", "o/r", MEMORY_TOKENS, &ctx).unwrap();
    assert!(section.contains("yt-dlp"));
    assert!(!section.contains("VsDevCmd"));

    let store = Store::open_in(dir.path()).unwrap();
    assert_eq!(store.get(yt).unwrap().unwrap().use_count, 1);
    assert_eq!(store.get(win).unwrap().unwrap().use_count, 0);
}

#[test]
fn context_filter_ignores_generic_german_and_english_filler_words() {
    let entries = realistic_entries();
    let ctx = MemoryContext {
        repo: "internal-repo",
        issue_title: "Export braucht einen normal lesbaren Request-Path für Share-Links",
        issue_body: "Weitere Daten werden direkt ohne extra Version geschrieben; normaler Status reicht.",
        labels: &[],
        host: None,
        os: Some("macos"),
        agent: Some("codex"),
    };
    let (section, ids) = memory_section_for(&entries, MEMORY_TOKENS, &ctx);
    assert!(ids.is_empty(), "false positive matches: {ids:?}\n{section}");
}

#[test]
fn existing_branch_state_section_is_empty_when_clean_and_bounded_when_dirty() {
    assert!(existing_branch_state_section(&[], &[]).is_empty());
    let commits: Vec<String> = (1..=7).map(|i| format!("abc000{i} commit {i}")).collect();
    let files: Vec<String> = (1..=14).map(|i| format!(" M src/f{i}.rs")).collect();
    let section = existing_branch_state_section(&commits, &files);
    assert!(section.starts_with("## Existing branch state\n"));
    assert!(section.contains("abc0001 commit 1"));
    assert!(section.contains("(+2 more commits)"));
    assert!(section.contains(" M src/f1.rs"));
    assert!(section.contains("(+2 more files)"));
    assert!(!section.contains("abc0006"));
    assert!(!section.contains("src/f13.rs"));
}
