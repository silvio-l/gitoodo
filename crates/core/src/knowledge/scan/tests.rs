use super::*;
use lopdf::dictionary;

fn no_env(_: &str) -> Option<String> {
    None
}

#[test]
fn the_scan_proposes_the_instruction_files_and_the_documents_they_reference() {
    let home = tempfile::tempdir().unwrap();
    let h = home.path();
    std::fs::create_dir_all(h.join(".claude")).unwrap();
    std::fs::create_dir_all(h.join("standards")).unwrap();
    std::fs::write(
        h.join(".claude/CLAUDE.md"),
        "Always follow ~/standards/premium-apps.md for apps.\nScripts: ~/bin/x.sh\nMissing: ~/standards/gone.md\n",
    )
    .unwrap();
    std::fs::write(
        h.join("standards/premium-apps.md"),
        "# Premium apps\n\nWhat premium means for every app.\n\n## Speed\nFast.\n",
    )
    .unwrap();
    std::fs::create_dir_all(h.join("bin")).unwrap();
    std::fs::write(h.join("bin/x.sh"), "echo hi").unwrap();

    let found = scan(h, &no_env, &["~/standards/premium-apps.md".to_owned()]);
    assert_eq!(found.len(), 2, "{found:?}");
    assert_eq!(found[0].source, "~/.claude/CLAUDE.md");
    assert_eq!(found[0].found_as, "instructions");
    assert_eq!(found[0].title, "Personal instructions (CLAUDE.md)");
    assert!(!found[0].known);
    assert_eq!(found[1].source, "~/standards/premium-apps.md");
    assert_eq!(found[1].found_as, "referenced");
    assert_eq!(found[1].title, "Premium apps");
    assert_eq!(found[1].summary, "What premium means for every app.");
    assert!(found[1].aliases.is_empty());
    assert!(found[1].known);
    assert_eq!(found[1].problem, None);
}

#[test]
fn a_proposal_with_a_secret_says_so_and_nothing_is_stored() {
    let home = tempfile::tempdir().unwrap();
    let h = home.path();
    std::fs::create_dir_all(h.join(".codex")).unwrap();
    std::fs::write(
        h.join(".codex/AGENTS.md"),
        concat!(
            "Use token gh",
            "p_abcdefghijklmnopqrstuvwxyz0123456789 for the forge."
        ),
    )
    .unwrap();
    let found = scan(h, &no_env, &[]);
    assert_eq!(found.len(), 1);
    assert!(matches!(found[0].problem, Some(Problem::Secret { .. })));
}

#[test]
fn describe_falls_back_to_the_file_name() {
    let (title, summary, aliases) = describe("house-style.txt", "Short sentences.\nMore.");
    assert_eq!(title, "house style");
    assert_eq!(summary, "Short sentences.");
    assert!(aliases.is_empty());
}

#[test]
fn a_pdf_gives_its_text() {
    // A one-page PDF with "Premium means fast" in a standard font, built by hand.
    let content = b"BT /F1 12 Tf 72 712 Td (Premium means fast) Tj ET";
    let mut doc = lopdf::Document::with_version("1.5");
    let pages_id = doc.new_object_id();
    let font_id = doc.add_object(dictionary! {
        "Type" => "Font", "Subtype" => "Type1", "BaseFont" => "Helvetica",
    });
    let resources_id = doc.add_object(dictionary! {
        "Font" => dictionary! { "F1" => font_id },
    });
    let content_id = doc.add_object(lopdf::Stream::new(dictionary! {}, content.to_vec()));
    let page_id = doc.add_object(dictionary! {
        "Type" => "Page", "Parent" => pages_id, "Contents" => content_id,
        "Resources" => resources_id, "MediaBox" => vec![0.into(), 0.into(), 612.into(), 792.into()],
    });
    doc.objects.insert(
        pages_id,
        lopdf::Object::Dictionary(dictionary! {
            "Type" => "Pages", "Kids" => vec![page_id.into()], "Count" => 1,
        }),
    );
    let catalog_id = doc.add_object(dictionary! {
        "Type" => "Catalog", "Pages" => pages_id,
    });
    doc.trailer.set("Root", catalog_id);
    let mut bytes = Vec::new();
    doc.save_to(&mut bytes).unwrap();
    let text = pdf_text(&bytes).unwrap();
    assert!(text.contains("Premium means fast"), "{text:?}");
    assert_eq!(pdf_text(b"not a pdf"), None);
}
