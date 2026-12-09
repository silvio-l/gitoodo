use super::*;
use crate::memory::documents::DocumentInput;
use crate::memory::{Kind, NewEntry, Origin, Scope};

const PREMIUM_TEXT: &str = "A premium app answers within 100 ms and never loses input.";

fn premium() -> DocumentInput {
    DocumentInput {
        title: "Premium".into(),
        summary: "What a premium phone or desktop app must meet.".into(),
        aliases: vec!["Premium-Qualität".into(), "premium quality".into()],
        text: PREMIUM_TEXT.into(),
        source: None,
    }
}

fn house_style() -> DocumentInput {
    DocumentInput {
        title: "House style".into(),
        summary: "How texts are written.".into(),
        aliases: vec!["Schreibstil".into()],
        text: "Short sentences. No jargon.".into(),
        source: None,
    }
}

/// A config folder with the two documents.
fn config() -> (tempfile::TempDir, Vec<Document>) {
    let dir = tempfile::tempdir().unwrap();
    let mut store = Store::open_in(dir.path()).unwrap();
    store.add_document(&premium(), Origin::Human).unwrap();
    store.add_document(&house_style(), Origin::Human).unwrap();
    let docs = store.active_documents().unwrap();
    (dir, docs)
}

#[test]
fn mentions_are_whole_words_in_any_case() {
    assert!(mentions("Make it Premium.", "premium"));
    // spellchecker:off (German and Spanish text)
    assert!(mentions("Premium-Qualität für alle", "Premium"));
    // spellchecker:on
    assert!(mentions("the premium quality bar", "Premium quality"));
    assert!(mentions("Was heißt „Premium“ hier?", "Premium"));
    assert!(!mentions("premiums are paid", "premium"));
    assert!(!mentions("supremium", "premium"));
    assert!(!mentions("anything", ""));
}

#[test]
fn the_glossary_names_every_document_and_mentions_bring_the_full_text() {
    let (_dir, docs) = config();
    let built = section(&docs, &["Eine Webapp in Premium-Qualität bauen"]);
    assert!(
        built.text.starts_with("## Reference documents"),
        "{}",
        built.text
    );
    assert!(built.text.contains(
        "- Premium (also: Premium-Qualität, premium quality): What a premium phone or desktop app must meet."
    ));
    assert!(
        built
            .text
            .contains("- House style (also: Schreibstil): How texts are written.")
    );
    assert!(built.text.contains("gitoodo knowledge show"));
    assert!(built.text.contains(PREMIUM_TEXT), "{}", built.text);
    assert!(!built.text.contains("Short sentences"));
    assert_eq!(built.listed.len(), 2);
    assert_eq!(built.full.len(), 1);

    let unrelated = section(&docs, &["Fix the login button"]);
    assert!(!unrelated.text.contains(PREMIUM_TEXT));
    assert!(unrelated.full.is_empty());
    assert!(unrelated.text.contains("- Premium"));
}

#[test]
fn no_documents_no_section() {
    assert_eq!(section(&[], &["Premium"]), Section::default());
}

#[test]
fn a_mentioned_document_too_long_for_the_budget_is_named_with_the_command() {
    let dir = tempfile::tempdir().unwrap();
    let mut store = Store::open_in(dir.path()).unwrap();
    store
        .add_document(
            &DocumentInput {
                text: "Rule number one is very important. ".repeat(1200),
                ..premium()
            },
            Origin::Human,
        )
        .unwrap();
    let docs = store.active_documents().unwrap();
    assert!(docs[0].tokens > FULL_TEXT_TOKENS);
    let built = section(&docs, &["premium"]);
    assert!(built.full.is_empty());
    assert!(
        built.text.contains(
            "too long to include here: read it with `gitoodo knowledge show \"Premium\"`"
        ),
        "{}",
        built.text
    );
}

#[test]
fn the_glossary_stays_within_its_budget() {
    let dir = tempfile::tempdir().unwrap();
    let mut store = Store::open_in(dir.path()).unwrap();
    for n in 0..40 {
        store
            .add_document(
                &DocumentInput {
                    title: format!("Standard {n}"),
                    summary: "A standard with a summary of a dozen words or so for the line."
                        .into(),
                    aliases: Vec::new(),
                    text: "text".into(),
                    source: None,
                },
                Origin::Human,
            )
            .unwrap();
    }
    let docs = store.active_documents().unwrap();
    let built = section(&docs, &[]);
    let glossary_only = built.text.clone();
    assert!(estimate_tokens(&glossary_only) <= GLOSSARY_TOKENS + 30);
    assert!(built.listed.len() < 40);
    assert!(
        built
            .text
            .contains("more documents left out for the token budget")
    );
}

#[test]
fn prompt_section_reads_the_memory_and_counts_full_texts_as_used() {
    let (dir, _) = config();
    // spellchecker:off (German and Spanish text)
    let text = prompt_section(dir.path(), &["Wo liegt deine Definition von ‚Premium‘?"]);
    // spellchecker:on
    assert!(text.contains(PREMIUM_TEXT));
    let store = Store::open_in(dir.path()).unwrap();
    let docs = store.active_documents().unwrap();
    let used: Vec<i64> = docs.iter().map(|d| d.use_count).collect();
    assert_eq!(used, vec![0, 1], "house style unused, premium used once");
}

#[test]
fn prompt_section_without_a_memory_file_creates_none() {
    let dir = tempfile::tempdir().unwrap();
    assert_eq!(prompt_section(dir.path(), &["Premium"]), "");
    assert!(!crate::memory::path_in(dir.path()).exists());
}

#[test]
fn show_list_and_search_answer_from_the_documents() {
    let (dir, docs) = config();
    let shown = answer(
        dir.path(),
        &Query::Show {
            name: "premium-qualität".into(),
        },
        false,
    )
    .unwrap();
    assert!(shown.starts_with("# Premium\n"), "{shown}");
    assert!(shown.contains(PREMIUM_TEXT));
    let by_id = answer_from(
        &docs,
        &Query::Show {
            name: format!("#{}", docs[1].id),
        },
        true,
    )
    .unwrap();
    assert!(by_id.contains("\"title\":\"Premium\""), "{by_id}");
    let missing = answer_from(
        &docs,
        &Query::Show {
            name: "Premium apps".into(),
        },
        false,
    )
    .unwrap_err();
    assert!(missing.starts_with(NOT_FOUND));
    assert!(missing.contains("close: \"Premium\""), "{missing}");

    let found = answer_from(
        &docs,
        &Query::Search {
            words: vec!["jargon".into()],
        },
        false,
    )
    .unwrap();
    assert!(found.contains("House style"), "{found}");
    assert!(!found.contains("- Premium"), "{found}");
    let list = answer_from(&docs, &Query::List, false).unwrap();
    assert_eq!(list.lines().count(), 2);
    let none = answer_from(&[], &Query::List, false).unwrap();
    assert!(none.contains("memory page"));
    let store = Store::open_in(dir.path()).unwrap();
    assert_eq!(store.document(docs[1].id).unwrap().unwrap().use_count, 1);
}

fn entry(text: &str) -> Entry {
    let dir = tempfile::tempdir().unwrap();
    let mut store = Store::open_in(dir.path()).unwrap();
    store
        .add(NewEntry {
            scope: Scope::Global,
            kind: Kind::Location,
            text: text.into(),
            origin: Origin::Human,
            status: crate::memory::Status::Active,
            pinned: false,
        })
        .unwrap()
}

#[test]
fn a_pointer_to_a_file_this_computer_cannot_read_is_flagged() {
    let home = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(home.path().join("manual")).unwrap();
    std::fs::write(home.path().join("manual/style.md"), "style").unwrap();
    let pointer = entry(
        "The cross-project standard for premium UIs is infrastructure/premium-apps.md in the config repository.",
    );
    assert_eq!(
        unreadable_target(&pointer, home.path()).as_deref(),
        Some("infrastructure/premium-apps.md")
    );
    let readable = entry("The house style is in ~/manual/style.md.");
    assert_eq!(unreadable_target(&readable, home.path()), None);
    let no_file = entry("Rebase on origin/dev before pushing.");
    assert_eq!(unreadable_target(&no_file, home.path()), None);
    let url = entry("See https://example.org/guide.md for the guide.");
    assert_eq!(unreadable_target(&url, home.path()), None);
    let bare = entry("The changes go into CHANGELOG.md.");
    assert_eq!(unreadable_target(&bare, home.path()), None);
}

/// The repository root, two folders above this crate.
fn repo_root() -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .unwrap()
}

/// A file's code without its test module.
fn without_tests(text: &str) -> &str {
    text.find("#[cfg(test)]\nmod tests")
        .map_or(text, |at| &text[..at])
}

fn rust_files(dir: &std::path::Path, out: &mut Vec<std::path::PathBuf>) {
    for entry in std::fs::read_dir(dir).unwrap().flatten() {
        let path = entry.path();
        let name = entry.file_name().to_string_lossy().into_owned();
        if path.is_dir() {
            if name != "tests" && name != "target" {
                rust_files(&path, out);
            }
        } else if name.ends_with(".rs") && name != "tests.rs" {
            out.push(path);
        }
    }
}

/// Ways to start a model with a prompt. A file that uses one builds or passes on a prompt.
const SPAWNS: &[&str] = &[
    "role_ask_any(",
    "role_ask_small(",
    "ask_once(",
    "ask_once_watching(",
    "ask_any_watching(",
    "task_command(",
    "agent_command(",
    "agent_command_on(",
    "agent::start(",
    "spec_prompted(",
    ".agent.ask(",
    ".ask(job.kind",
    "ChatLaunch::",
];

const BUILDERS: &[&str] = &[
    "knowledge::prompt_section(",
    "knowledge::prompt_section_here(",
    "knowledge::try_prompt_section(",
    "knowledge::section(",
];

/// Contract: every audited AI entry point calls the shared builder, every other file that starts
/// a model hands on a prompt an entry point built or only defines the way to start one. A new
/// entry point that forgets the reference documents fails here.
#[test]
fn every_ai_entry_point_calls_the_shared_builder() {
    let root = repo_root();
    for (file, what) in ENTRY_POINTS {
        let text = std::fs::read_to_string(root.join(file))
            .unwrap_or_else(|e| panic!("{file} ({what}): {e}"));
        let code = without_tests(&text);
        assert!(
            BUILDERS.iter().any(|b| code.contains(b)),
            "{file} ({what}) does not call the knowledge builder"
        );
    }
    for (file, through) in BUILT_ELSEWHERE {
        let text = std::fs::read_to_string(root.join(file)).unwrap();
        assert!(
            without_tests(&text).contains(through),
            "{file} no longer hands on through {through}"
        );
    }
    let mut files = Vec::new();
    for dir in ["crates/core/src", "crates/cli/src", "src-tauri/src"] {
        rust_files(&root.join(dir), &mut files);
    }
    let known: Vec<&str> = ENTRY_POINTS
        .iter()
        .map(|(f, _)| *f)
        .chain(BUILT_ELSEWHERE.iter().map(|(f, _)| *f))
        .chain(PRIMITIVES.iter().copied())
        .collect();
    let mut unlisted = Vec::new();
    for path in files {
        let rel = path
            .strip_prefix(&root)
            .unwrap()
            .to_string_lossy()
            .replace('\\', "/");
        let text = std::fs::read_to_string(&path).unwrap();
        let code = without_tests(&text);
        if SPAWNS.iter().any(|s| code.contains(s)) && !known.contains(&rel.as_str()) {
            unlisted.push(rel);
        }
    }
    assert!(
        unlisted.is_empty(),
        "these files start a model and are no audited entry point: {unlisted:?} \
         (add them to knowledge::ENTRY_POINTS with a builder call, or to BUILT_ELSEWHERE)"
    );
}

/// Each prompt builder that takes the documents as data gives the glossary and, for a
/// mentioned alias, the full text: the shared section and both ways of adding it.
#[test]
fn the_glossary_and_a_mentioned_full_text_reach_each_kind_of_prompt() {
    let dir = tempfile::tempdir().unwrap();
    let mut store = Store::open_in(dir.path()).unwrap();
    for (title, summary, aliases, text) in [
        (
            "Premium",
            "What premium means for the person's apps.",
            vec!["Premium-Qualität".to_owned()],
            "FULL-TEXT-MARKER",
        ),
        (
            "House style",
            "How texts are written.",
            vec![],
            "STYLE-MARKER",
        ),
    ] {
        store
            .add_document(
                &crate::memory::documents::DocumentInput {
                    title: title.into(),
                    summary: summary.into(),
                    aliases,
                    text: text.into(),
                    source: None,
                },
                Origin::Human,
            )
            .unwrap();
    }
    drop(store);
    let mentioned = prompt_section(dir.path(), &["Make the settings page Premium-Qualität."]);
    assert!(mentioned.contains("Premium"), "{mentioned}");
    assert!(mentioned.contains("House style"), "{mentioned}");
    assert!(mentioned.contains("FULL-TEXT-MARKER"), "{mentioned}");
    assert!(!mentioned.contains("STYLE-MARKER"), "{mentioned}");
    assert!(mentioned.contains(SHOW_COMMAND), "{mentioned}");
    let plain = prompt_section(dir.path(), &["Fix the build."]);
    assert!(plain.contains("Premium") && !plain.contains("FULL-TEXT-MARKER"));
    // Appended (briefs, sessions, chats) and ahead (one-shots).
    let after = with_section("TASK".into(), &mentioned);
    assert!(after.starts_with("TASK\n\n## Reference documents"));
    let before = ahead(&mentioned, "TASK".into());
    assert!(before.starts_with("## Reference documents") && before.ends_with("TASK"));
    assert_eq!(ahead("", "TASK".into()), "TASK");
    // The full text counts a use.
    let store = Store::open_in(dir.path()).unwrap();
    let docs = store.active_documents().unwrap();
    let premium = docs.iter().find(|d| d.title == "Premium").unwrap();
    assert_eq!(premium.use_count, 1);
}

/// A memory with the folder document "Quality" (alias "Qualitätsordner") of three notes, one of
/// them long, and the store's config folder.
fn folder_config() -> (tempfile::TempDir, tempfile::TempDir, Vec<Document>) {
    let notes = tempfile::tempdir().unwrap();
    std::fs::write(
        notes.path().join("premium.md"),
        "# Premium apps\n\nA premium app answers within 100 ms.\n",
    )
    .unwrap();
    std::fs::write(
        notes.path().join("review-checklist.md"),
        "# Review checklist\n\nEvery change has a test.\n",
    )
    .unwrap();
    std::fs::write(
        notes.path().join("handbook.md"),
        format!("# Handbook\n\n{}", "A long rule to follow. ".repeat(1_700)),
    )
    .unwrap();
    let dir = tempfile::tempdir().unwrap();
    let mut store = Store::open_in(dir.path()).unwrap();
    store
        .add_folder_document(
            &DocumentInput {
                title: "Quality".into(),
                summary: "My quality notes.".into(),
                aliases: vec!["Qualitätsordner".into()],
                text: String::new(),
                source: Some("~/notes/quality".into()),
            },
            notes.path(),
            &[],
            Origin::Human,
        )
        .unwrap();
    store.add_document(&house_style(), Origin::Human).unwrap();
    let docs = store.active_documents().unwrap();
    (notes, dir, docs)
}

#[test]
fn a_folder_is_one_glossary_line_and_its_index_comes_only_when_named() {
    let (_notes, _dir, docs) = folder_config();
    let quiet = section(&docs, &["Fix the login button"]);
    assert!(
        quiet
            .text
            .contains("- Quality (also: Qualitätsordner): My quality notes."),
        "{}",
        quiet.text
    );
    assert!(!quiet.text.contains("premium.md"), "{}", quiet.text);
    assert!(!quiet.text.contains("100 ms"));
    assert!(quiet.full.is_empty() && quiet.files.is_empty());

    let named = section(&docs, &["Check it against the Qualitätsordner"]);
    assert!(
        named.text.contains("- premium.md: Premium apps"),
        "{}",
        named.text
    );
    assert!(
        named
            .text
            .contains("- review-checklist.md: Review checklist")
    );
    assert!(
        !named.text.contains("100 ms"),
        "the index only: {}",
        named.text
    );
    assert_eq!(named.full.len(), 1);
}

#[test]
fn a_folder_file_comes_in_full_only_when_the_task_names_it() {
    let (_notes, _dir, docs) = folder_config();
    let built = section(&docs, &["Build it in line with Premium apps"]);
    assert!(
        built.text.contains("A premium app answers within 100 ms."),
        "{}",
        built.text
    );
    assert!(!built.text.contains("Every change has a test."));
    assert_eq!(built.files, ["Quality/premium.md"]);
    assert!(
        built
            .text
            .contains("### Quality/premium.md (file of the reference folder")
    );

    let by_name = section(&docs, &["Go through the review checklist"]);
    assert!(
        by_name.text.contains("Every change has a test."),
        "{}",
        by_name.text
    );
    assert!(!by_name.text.contains("100 ms"));

    // A named file beyond the budget is named with the command that prints it.
    let long = section(&docs, &["Follow the handbook.md"]);
    assert!(long.files.is_empty(), "{:?}", long.files);
    assert!(
        long.text
            .contains("`gitoodo knowledge show \"Quality/handbook.md\"`"),
        "{}",
        long.text
    );
    assert!(estimate_tokens(&long.text) < FULL_TEXT_TOKENS);
}

#[test]
fn the_glossary_stays_within_its_budget_with_folders() {
    let notes = tempfile::tempdir().unwrap();
    for n in 0..30 {
        std::fs::write(
            notes.path().join(format!("note-{n}.md")),
            format!("# Note number {n} with a heading of some length\n"),
        )
        .unwrap();
    }
    let dir = tempfile::tempdir().unwrap();
    let mut store = Store::open_in(dir.path()).unwrap();
    for n in 0..40 {
        store
            .add_folder_document(
                &DocumentInput {
                    title: format!("Folder {n}"),
                    summary: "A folder with a summary of a dozen words or so for the line.".into(),
                    ..DocumentInput::default()
                },
                notes.path(),
                &[],
                Origin::Human,
            )
            .unwrap();
    }
    let docs = store.active_documents().unwrap();
    let built = section(&docs, &["anything"]);
    assert!(estimate_tokens(&built.text) <= GLOSSARY_TOKENS + 30);
    assert!(!built.text.contains("note-1.md"));
}

#[test]
fn show_prints_a_folder_index_and_one_file_and_the_index_follows_the_folder() {
    let (notes, dir, docs) = folder_config();
    let index = answer_from(
        &docs,
        &Query::Show {
            name: "Quality".into(),
        },
        false,
    )
    .unwrap();
    assert!(index.contains("- premium.md: Premium apps"), "{index}");
    let file = answer_from(
        &docs,
        &Query::Show {
            name: "qualitätsordner/Premium apps".into(),
        },
        false,
    )
    .unwrap();
    assert!(file.starts_with("# Quality/premium.md"), "{file}");
    assert!(file.contains("answers within 100 ms"));
    assert!(
        answer_from(
            &docs,
            &Query::Show {
                name: "Quality/missing.md".into()
            },
            false
        )
        .is_err()
    );

    // A changed and a new file are in the next answer: re-read on change, on the main machine.
    std::fs::write(
        notes.path().join("premium.md"),
        "# Premium quality\n\nWithin 50 ms.\n",
    )
    .unwrap();
    std::fs::write(notes.path().join("tone.md"), "# Tone of voice\n").unwrap();
    let fresh = answer(
        dir.path(),
        &Query::Show {
            name: "Quality".into(),
        },
        false,
    )
    .unwrap();
    assert!(fresh.contains("- premium.md: Premium quality"), "{fresh}");
    assert!(fresh.contains("- tone.md: Tone of voice"), "{fresh}");
    let text = answer(
        dir.path(),
        &Query::Show {
            name: "Quality/premium.md".into(),
        },
        false,
    )
    .unwrap();
    assert!(text.contains("Within 50 ms."), "{text}");
}

#[test]
fn a_folder_file_with_a_secret_never_reaches_a_prompt() {
    let (notes, dir, _) = folder_config();
    std::fs::write(
        notes.path().join("premium.md"),
        concat!(
            "# Premium apps\n--",
            "---BEGIN RSA PRIVATE KEY-----\nabc\n-----END RSA PRIVATE KEY-----\n"
        ),
    )
    .unwrap();
    let text = try_prompt_section(dir.path(), &["Premium apps", "Quality"]).unwrap();
    assert!(!text.contains("PRIVATE KEY"), "{text}");
    assert!(!text.contains("- premium.md"), "{text}");
}
