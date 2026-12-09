use super::*;
use crate::memory::{MemoryError, Origin, Status, Store};

fn input(title: &str, aliases: &[&str], text: &str) -> DocumentInput {
    DocumentInput {
        title: title.into(),
        summary: format!("What {title} means."),
        aliases: aliases.iter().map(|a| (*a).to_owned()).collect(),
        text: text.into(),
        source: None,
    }
}

fn store() -> (tempfile::TempDir, Store) {
    let dir = tempfile::tempdir().unwrap();
    let store = Store::open_in(dir.path()).unwrap();
    (dir, store)
}

#[test]
fn a_document_keeps_its_whole_text_and_history() {
    let (_dir, mut store) = store();
    let long = "Rule.\n".repeat(1500);
    let doc = store
        .add_document(
            &input("Premium", &["premium", "Premium-Qualität"], &long),
            Origin::Human,
        )
        .unwrap();
    assert_eq!(doc.text, long.trim());
    // The title is no alias of itself; "premium" differs only in case and goes.
    assert_eq!(doc.aliases, vec!["Premium-Qualität".to_owned()]);
    assert_eq!(doc.status, Status::Active);
    assert!(doc.tokens > 1000);
    let edited = store
        .edit_document(
            doc.id,
            &DocumentInput {
                summary: "Shorter.".into(),
                ..input("Premium", &["Premium-Qualität"], &long)
            },
            Origin::Human,
        )
        .unwrap();
    assert_eq!(edited.version, 2);
    let archived = store
        .set_document_status(edited.id, Status::Archived, Origin::Human)
        .unwrap();
    assert_eq!(archived.status, Status::Archived);
    assert!(store.active_documents().unwrap().is_empty());
    let history = store.document_history(doc.id).unwrap();
    assert_eq!(
        history.iter().map(|v| v.change).collect::<Vec<_>>(),
        vec![
            crate::memory::Change::Created,
            crate::memory::Change::Edited,
            crate::memory::Change::Archived
        ]
    );
    store.delete_document(doc.id).unwrap();
    assert!(store.document(doc.id).unwrap().is_none());
}

#[test]
fn documents_are_checked_like_entries() {
    let (_dir, mut store) = store();
    let secret = input(
        "Forge",
        &[],
        concat!("token gh", "p_abcdefghijklmnopqrstuvwxyz0123456789"),
    );
    assert!(matches!(
        store.add_document(&secret, Origin::Human),
        Err(MemoryError::Secret(_))
    ));
    let too_long = input("Big", &[], &"x ".repeat(MAX_DOCUMENT_CHARS));
    assert!(matches!(
        store.add_document(&too_long, Origin::Human),
        Err(MemoryError::TooLong { .. })
    ));
    let no_summary = DocumentInput {
        summary: "  ".into(),
        ..input("A", &[], "text")
    };
    assert!(matches!(
        store.add_document(&no_summary, Origin::Human),
        Err(MemoryError::Document(DocumentError::NoSummary))
    ));
    store
        .add_document(&input("Premium", &["Top"], "text"), Origin::Human)
        .unwrap();
    // A second document may not take a name the first answers to.
    assert!(matches!(
        store.add_document(&input("top", &[], "other"), Origin::Human),
        Err(MemoryError::Document(DocumentError::Duplicate(_)))
    ));
}

#[test]
fn only_an_archived_document_is_deleted_for_good() {
    let (_dir, mut store) = store();
    let doc = store
        .add_document(&input("Premium", &[], "text"), Origin::Human)
        .unwrap();
    assert!(matches!(
        store.delete_document(doc.id),
        Err(MemoryError::NotArchived(_))
    ));
}

#[test]
fn marks_are_set_once() {
    let (_dir, mut store) = store();
    assert_eq!(store.knowledge_mark("scan").unwrap(), None);
    store.set_knowledge_mark("scan").unwrap();
    let first = store.knowledge_mark("scan").unwrap();
    assert!(first.is_some());
    store.set_knowledge_mark("scan").unwrap();
    assert_eq!(store.knowledge_mark("scan").unwrap(), first);
}
