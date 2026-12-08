use super::*;
use std::process::Command;
use std::time::{Duration, SystemTime};

const RULES: &str = "# Rules\n\n- Write tests first\n- Keep commits small\n- Answer in German\n- Never push to main\n";

fn git(dir: &Path, args: &[&str]) {
    let ok = Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(args)
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .output()
        .unwrap()
        .status
        .success();
    assert!(ok, "git {args:?}");
}

/// Writes `text` to `name` in `copy`, changed `ago` seconds before now.
fn write(copy: &Path, name: &str, text: &str, ago: u64) {
    let path = copy.join(name);
    std::fs::write(&path, text).unwrap();
    let file = std::fs::File::options().write(true).open(&path).unwrap();
    file.set_modified(SystemTime::now() - Duration::from_secs(ago))
        .unwrap();
}

/// A working copy that ignores every context file, with `CLAUDE.md` changed last and an older,
/// longer `AGENTS.md` that has most of it.
fn copy() -> tempfile::TempDir {
    let copy = tempfile::tempdir().unwrap();
    git(copy.path(), &["init", "-q"]);
    std::fs::write(
        copy.path().join(".gitignore"),
        "AGENTS.md\nCLAUDE.md\nCLAUDE.local.md\nGEMINI.md\n",
    )
    .unwrap();
    write(copy.path(), "CLAUDE.md", RULES, 10);
    write(
        copy.path(),
        "AGENTS.md",
        &format!("{RULES}- An old rule nobody needs\n- Another stale rule\n"),
        3_600,
    );
    copy
}

fn now() -> jiff::Timestamp {
    "2026-11-30T08:15:30.250Z".parse().unwrap()
}

fn key() -> (&'static str, &'static str) {
    ("forge", "acme/app")
}

#[test]
fn similarity_counts_the_lines_of_the_smaller_file() {
    assert_eq!(similarity(RULES, RULES), 100);
    assert_eq!(
        similarity(RULES, &format!("{RULES}- more\n- and more\n")),
        100
    );
    assert_eq!(
        similarity(
            RULES,
            "# Rules\n- Write tests first\n- Something else\n- And else\n- Also\n"
        ),
        40
    );
    // Too few lines with words for a duplicate.
    assert_eq!(similarity("# Rules\n", "# Rules\n"), 0);
}

#[test]
fn duplicates_take_the_file_changed_last_as_the_source() {
    let copy = copy();
    // Different on purpose: never merged with the others.
    write(
        copy.path(),
        "GEMINI.md",
        "# Gemini\n- one thing\n- other thing\n- third\n",
        0,
    );
    // Adds to CLAUDE.md on purpose: never merged.
    write(copy.path(), "CLAUDE.local.md", RULES, 0);
    let (files, similar) = duplicates(copy.path()).unwrap();
    let names: Vec<&str> = files.iter().map(|f| f.name.as_str()).collect();
    assert_eq!(names, ["CLAUDE.md", "AGENTS.md"]);
    assert_eq!(similar, 100);
    assert!(files[0].modified.is_some());

    write(
        copy.path(),
        "AGENTS.md",
        "# Agents\n- nothing alike\n- at all here\n- really\n",
        0,
    );
    assert!(duplicates(copy.path()).is_none());
}

#[test]
fn a_tracked_file_is_never_merged() {
    let copy = copy();
    std::fs::write(copy.path().join(".gitignore"), "CLAUDE.md\n").unwrap();
    assert!(duplicates(copy.path()).is_none());
}

#[test]
fn accepting_backs_up_both_and_leaves_a_source_and_a_reference() {
    for how in [Reference::Link, Reference::File] {
        if how == Reference::Link && !cfg!(unix) {
            continue;
        }
        let state = tempfile::tempdir().unwrap();
        let copy = copy();
        let merge = propose(state.path(), key(), copy.path(), now())
            .unwrap()
            .unwrap();
        assert_eq!(merge.source, "CLAUDE.md");
        assert_eq!(
            for_repo(state.path(), "forge", "ACME/app").unwrap(),
            std::slice::from_ref(&merge)
        );

        let backups = accept(state.path(), &merge.id, "CLAUDE.md", now(), how).unwrap();
        let folder = state.path().join("context-backups/forge/acme_app");
        assert_eq!(
            backups,
            [
                folder.join("20261130T081530.250Z-CLAUDE.md"),
                folder.join("20261130T081530.250Z-AGENTS.md"),
            ]
        );
        assert_eq!(std::fs::read_to_string(&backups[0]).unwrap(), RULES);
        assert_eq!(
            std::fs::read_to_string(&backups[1]).unwrap(),
            merge.files[1].content
        );
        let agents = copy.path().join("AGENTS.md");
        match how {
            Reference::Link => {
                assert_eq!(std::fs::read_link(&agents).unwrap(), Path::new("CLAUDE.md"));
                assert_eq!(std::fs::read_to_string(&agents).unwrap(), RULES);
            }
            Reference::File => {
                assert_eq!(std::fs::read_to_string(&agents).unwrap(), "@CLAUDE.md\n");
                assert_eq!(
                    crate::inputs::context_reference(copy.path(), "AGENTS.md").as_deref(),
                    Some("CLAUDE.md")
                );
            }
        }
        assert_eq!(
            std::fs::read_to_string(copy.path().join("CLAUDE.md")).unwrap(),
            RULES
        );
        // Both names still reach every worker, with the source's content.
        assert_eq!(
            crate::inputs::ignored_context_files(copy.path()),
            ["AGENTS.md", "CLAUDE.md"]
        );
        assert!(list(state.path()).unwrap().is_empty());
        // Merged: nothing to propose any more; no temporary file is left.
        assert_eq!(
            propose(state.path(), key(), copy.path(), now()).unwrap(),
            None
        );
        let mut left: Vec<String> = std::fs::read_dir(copy.path())
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        left.sort();
        assert_eq!(left, [".git", ".gitignore", "AGENTS.md", "CLAUDE.md"]);
    }
}

#[test]
fn a_person_may_choose_the_other_file_as_the_source() {
    let state = tempfile::tempdir().unwrap();
    let copy = copy();
    let merge = propose(state.path(), key(), copy.path(), now())
        .unwrap()
        .unwrap();
    let old = merge.files[1].content.clone();
    accept(state.path(), &merge.id, "AGENTS.md", now(), Reference::File).unwrap();
    assert_eq!(
        std::fs::read_to_string(copy.path().join("AGENTS.md")).unwrap(),
        old
    );
    assert_eq!(
        std::fs::read_to_string(copy.path().join("CLAUDE.md")).unwrap(),
        "@AGENTS.md\n"
    );
}

#[test]
fn a_source_that_is_no_file_of_the_proposal_is_refused() {
    let state = tempfile::tempdir().unwrap();
    let copy = copy();
    let merge = propose(state.path(), key(), copy.path(), now())
        .unwrap()
        .unwrap();
    assert!(matches!(
        accept(state.path(), &merge.id, "GEMINI.md", now(), Reference::File),
        Err(ProposalError::Missing(_))
    ));
    assert_eq!(list(state.path()).unwrap().len(), 1);
}

#[test]
fn a_file_changed_since_the_proposal_makes_it_stale() {
    let state = tempfile::tempdir().unwrap();
    let copy = copy();
    let merge = propose(state.path(), key(), copy.path(), now())
        .unwrap()
        .unwrap();
    write(
        copy.path(),
        "AGENTS.md",
        &format!("{RULES}- a new rule\n"),
        0,
    );
    assert_eq!(
        accept(state.path(), &merge.id, "CLAUDE.md", now(), Reference::File),
        Err(ProposalError::Stale {
            file: "AGENTS.md".into()
        })
    );
    assert!(!state.path().join("context-backups").exists());
    assert!(
        std::fs::read_to_string(copy.path().join("AGENTS.md"))
            .unwrap()
            .contains("a new rule")
    );
    // The next pass replaces it with a proposal of the new content.
    let again = propose(state.path(), key(), copy.path(), now())
        .unwrap()
        .unwrap();
    assert_ne!(again.files, merge.files);
    assert_eq!(list(state.path()).unwrap(), [again]);
}

#[test]
fn a_waiting_proposal_stays_while_its_files_are_unchanged() {
    let state = tempfile::tempdir().unwrap();
    let copy = copy();
    let first = propose(state.path(), key(), copy.path(), now())
        .unwrap()
        .unwrap();
    let later: jiff::Timestamp = "2026-12-01T08:00:00Z".parse().unwrap();
    let second = propose(state.path(), key(), copy.path(), later)
        .unwrap()
        .unwrap();
    assert_eq!(first, second);
    // Merged by hand: the proposal goes.
    std::fs::remove_file(copy.path().join("AGENTS.md")).unwrap();
    assert_eq!(
        propose(state.path(), key(), copy.path(), later).unwrap(),
        None
    );
    assert!(list(state.path()).unwrap().is_empty());
}

#[test]
fn discarding_writes_nothing_and_keeps_the_files_apart() {
    let state = tempfile::tempdir().unwrap();
    let copy = copy();
    let merge = propose(state.path(), key(), copy.path(), now())
        .unwrap()
        .unwrap();
    discard(state.path(), &merge.id).unwrap();
    assert!(list(state.path()).unwrap().is_empty());
    assert_eq!(
        std::fs::read_to_string(copy.path().join("CLAUDE.md")).unwrap(),
        RULES
    );
    assert!(
        std::fs::symlink_metadata(copy.path().join("AGENTS.md"))
            .unwrap()
            .is_file()
    );
    assert_eq!(
        propose(state.path(), key(), copy.path(), now()).unwrap(),
        None
    );
    // Another repository is not affected.
    assert!(
        propose(state.path(), ("forge", "acme/web"), copy.path(), now())
            .unwrap()
            .is_some()
    );
    assert_eq!(
        discard(state.path(), &merge.id),
        Err(ProposalError::Missing(merge.id.clone()))
    );
    assert_eq!(
        get(state.path(), "../x"),
        Err(ProposalError::Missing("../x".into()))
    );
}
