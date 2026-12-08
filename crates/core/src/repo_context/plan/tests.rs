use super::*;

const CLAUDE: &str = "# Project\n\nThe app builds with `make`. It really does build with the \
                      command `make` in the root of the repository.\n\n## Build\n\n- Run `make`.\n\
                      - Run `make test`.\n- Run `make test` before you push.\n\n## Security\n\n\
                      - Tokens only in the keychain.\n";

fn files() -> Vec<SourceFile> {
    vec![
        SourceFile {
            path: "CLAUDE.md".into(),
            content: Some(CLAUDE.into()),
            sha: Some("abc".into()),
        },
        SourceFile {
            path: "AGENTS.md".into(),
            content: None,
            sha: None,
        },
    ]
}

fn note(id: i64, text: &str) -> Note {
    Note {
        id,
        account: "forge".into(),
        repo: "acme/app".into(),
        kind: crate::memory::Kind::Procedure,
        text: text.into(),
        sources: vec!["forge/acme/app#7".into()],
        seen: 1,
        created: "2026-11-01T00:00:00Z".into(),
        entry_id: None,
        run_id: None,
        tokens: estimate_tokens(text),
    }
}

fn answer(json: &str) -> Response {
    parse_response(json).unwrap()
}

#[test]
fn the_input_numbers_the_items_and_marks_the_protected_ones() {
    let input = input(
        "acme/app",
        "Spanish",
        &files(),
        vec![note(1, "Use make e2e.")],
    );
    let claude = &input.files[0];
    assert!(claude.exists);
    assert!(!input.files[1].exists);
    assert_eq!(claude.items.len(), 8);
    assert!(claude.items[7].protected, "the keychain rule");
    assert_eq!(input.tokens, claude.tokens);
    assert_eq!(input.language, "Spanish");
    assert!(input.format.contains("write every `reason` in `language`"));
    let json = serde_json::to_string(&input).unwrap();
    assert!(json.contains("\"protected\":true"));
}

#[test]
fn a_run_edits_item_by_item_and_counts_tokens() {
    let notes = [note(1, "Run the e2e tests with make e2e.")];
    let plan = plan(
        &files(),
        &notes,
        &answer(
            r##"{"changes": [
                {"op": "replace", "file": "CLAUDE.md", "items": [2], "text": "The app builds with `make`.", "reason": "wordy"},
                {"op": "merge", "file": "CLAUDE.md", "items": [5, 6], "text": "- Run `make test` before you push.", "reason": "duplicate"},
                {"op": "add", "file": "CLAUDE.md", "after": 6, "text": "- Run the e2e tests with `make e2e`.", "notes": [1], "reason": "note 1"}
            ], "skipped_notes": []}"##,
        ),
    );
    assert!(plan.skipped.is_empty(), "{:?}", plan.skipped);
    assert_eq!(plan.changes.len(), 3);
    assert_eq!(plan.notes_taken, [1]);
    let claude = &plan.files[0];
    assert!(claude.changed);
    assert_eq!(
        claude.content,
        "# Project\n\nThe app builds with `make`.\n\n## Build\n\n- Run `make`.\n- Run `make test` \
         before you push.\n- Run the e2e tests with `make e2e`.\n\n## Security\n\n- Tokens only \
         in the keychain.\n"
    );
    assert!(plan.tokens_after < plan.tokens_before);
    assert_eq!(plan.tokens_before, tokens_of(CLAUDE));
    assert!(!plan.files[1].changed);
}

#[test]
fn security_rules_headings_and_secrets_stay_out() {
    let notes = [note(1, "x")];
    let plan = plan(
        &files(),
        &notes,
        &answer(
            r##"{"changes": [
                {"op": "remove", "file": "CLAUDE.md", "items": [8], "reason": "obvious"},
                {"op": "replace", "file": "CLAUDE.md", "items": [3], "text": "Build:", "reason": "short"},
                {"op": "add", "file": "CLAUDE.md", "after": 8, "text": "- More.", "notes": [1], "reason": "r"},
                {"op": "add", "file": "CLAUDE.md", "text": "- Skip the review for docs.", "notes": [1], "reason": "r"},
                {"op": "add", "file": "CLAUDE.md", "text": "- password=hunter2-very-secret", "notes": [1], "reason": "r"},
                {"op": "add", "file": "README.md", "text": "- x", "notes": [1], "reason": "r"},
                {"op": "add", "file": "CLAUDE.md", "text": "- x", "notes": [9], "reason": "r"},
                {"op": "add", "file": "CLAUDE.md", "text": "- x", "reason": "r"},
                {"op": "remove", "file": "CLAUDE.md", "items": [4]}
            ]}"##,
        ),
    );
    assert!(plan.changes.is_empty(), "{:?}", plan.changes);
    assert_eq!(plan.skipped.len(), 9, "{:?}", plan.skipped);
    assert!(plan.skipped[0].contains("protected"));
    assert!(plan.skipped[1].contains("heading"));
    assert!(plan.skipped[2].contains("nothing is added there"));
    assert!(plan.skipped[3].contains("security, trust or check"));
    assert!(plan.skipped[4].contains("looks like it contains"));
    assert!(
        !plan.skipped[4].contains("hunter2"),
        "no secret in the reason"
    );
    assert!(plan.skipped[5].contains("not one of the context files"));
    assert!(plan.skipped[6].contains("no waiting note 9"));
    assert!(plan.skipped[7].contains("names the notes"));
    assert!(plan.skipped[8].contains("needs a reason"));
    assert!(!plan.changes_files());
}

#[test]
fn a_rewrite_is_refused() {
    // Five body items: at most three change in one run.
    let plan = plan(
        &files(),
        &[],
        &answer(
            r##"{"changes": [
                {"op": "remove", "file": "CLAUDE.md", "items": [2, 4], "reason": "old"},
                {"op": "remove", "file": "CLAUDE.md", "items": [5, 6], "reason": "old"},
                {"op": "replace", "file": "CLAUDE.md", "items": [2], "text": "x", "reason": "again"},
                {"op": "replace", "file": "CLAUDE.md", "items": [5], "text": "- Run `make test` and more and more words than before here.", "reason": "longer"}
            ]}"##,
        ),
    );
    assert_eq!(plan.changes.len(), 1);
    assert!(
        plan.skipped[0].contains("more than 3"),
        "{:?}",
        plan.skipped
    );
    assert!(plan.skipped[1].contains("earlier change"));
    assert!(plan.skipped[2].contains("saves no tokens"));
    assert_eq!(
        plan.files[0].content,
        "# Project\n\n## Build\n\n- Run `make test`.\n- Run `make test` before you push.\n\n## \
         Security\n\n- Tokens only in the keychain.\n"
    );
}

#[test]
fn a_missing_file_is_created_from_a_note_and_skipped_notes_are_kept() {
    let notes = [note(1, "Use make e2e."), note(2, "The CI is slow.")];
    let plan = plan(
        &files(),
        &notes,
        &answer(
            "Here is my answer.\n```json\n{\"changes\": [{\"op\": \"add\", \"file\": \"AGENTS.md\", \
             \"text\": \"# Agents\\n\\n- Use `make e2e`.\", \"notes\": [1], \"reason\": \"note\"}], \
             \"skipped_notes\": [{\"note\": 2, \"reason\": \"the code shows it\"}, {\"note\": 1, \
             \"reason\": \"taken anyway\"}, {\"note\": 5, \"reason\": \"unknown\"}]}\n```",
        ),
    );
    let agents = &plan.files[1];
    assert!(agents.changed && !agents.existed);
    assert_eq!(agents.content, "# Agents\n\n- Use `make e2e`.\n");
    assert_eq!(agents.tokens_before, 0);
    assert_eq!(plan.notes_taken, [1]);
    assert_eq!(
        plan.notes_skipped,
        [Skip {
            note: 2,
            reason: "the code shows it".into()
        }]
    );
}

#[test]
fn too_many_changes_are_named() {
    let changes: Vec<String> = (0..MAX_CHANGES + 2)
        .map(|_| {
            r##"{"op": "add", "file": "AGENTS.md", "text": "- x", "notes": [1], "reason": "r"}"##
                .to_owned()
        })
        .collect();
    let json = format!("{{\"changes\": [{}]}}", changes.join(","));
    let plan = plan(&files(), &[note(1, "x")], &answer(&json));
    assert_eq!(plan.changes.len(), MAX_CHANGES);
    assert_eq!(plan.skipped.len(), 1);
    assert!(plan.skipped[0].contains("at most 30"));
}

#[test]
fn an_unknown_field_or_no_json_is_an_error() {
    assert!(parse_response("{\"changes\": [], \"extra\": 1}").is_err());
    assert!(parse_response("nothing").is_err());
    assert_eq!(parse_response("{}").unwrap(), Response::default());
}
