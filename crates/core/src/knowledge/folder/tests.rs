use super::*;
use std::fs;

/// A folder with two notes, a nested one, and what must stay out: hidden and build folders, a
/// file named like a secret, a file whose text holds a key, a script.
fn notes() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    fs::write(
        root.join("premium.md"),
        "# Premium apps\n\nAnswer within 100 ms.\n",
    )
    .unwrap();
    fs::write(root.join("style.txt"), "Short sentences.\nNo jargon.\n").unwrap();
    fs::create_dir_all(root.join("quality/deep")).unwrap();
    fs::write(
        root.join("quality/review.md"),
        "## Review checklist\n- one\n",
    )
    .unwrap();
    fs::create_dir_all(root.join(".git")).unwrap();
    fs::write(root.join(".git/notes.md"), "# hidden\n").unwrap();
    fs::create_dir_all(root.join("node_modules/x")).unwrap();
    fs::write(root.join("node_modules/x/README.md"), "# dependency\n").unwrap();
    fs::create_dir_all(root.join("target")).unwrap();
    fs::write(root.join("target/out.md"), "# build\n").unwrap();
    fs::write(root.join(".hidden.md"), "# hidden file\n").unwrap();
    fs::write(root.join("run.sh"), "echo hi\n").unwrap();
    fs::write(
        root.join("leaked.md"),
        concat!(
            "# Leak\n--",
            "---BEGIN RSA PRIVATE KEY-----\nabc\n-----END RSA PRIVATE KEY-----\n"
        ),
    )
    .unwrap();
    dir
}

#[test]
fn the_index_lists_text_files_with_their_first_heading_and_skips_the_rest() {
    let dir = notes();
    let files = scan(dir.path(), &[], &[]).unwrap();
    let paths: Vec<&str> = files.iter().map(|f| f.path.as_str()).collect();
    assert_eq!(
        paths,
        ["leaked.md", "premium.md", "quality/review.md", "style.txt"]
    );
    let premium = files.iter().find(|f| f.path == "premium.md").unwrap();
    assert_eq!(premium.heading, "Premium apps");
    assert!(premium.skipped.is_none());
    let review = files
        .iter()
        .find(|f| f.path == "quality/review.md")
        .unwrap();
    assert_eq!(review.heading, "Review checklist");
    let style = files.iter().find(|f| f.path == "style.txt").unwrap();
    assert_eq!(style.heading, "Short sentences.");
    let leaked = files.iter().find(|f| f.path == "leaked.md").unwrap();
    assert_eq!(leaked.skipped, Some(Skip::Secret));
    assert!(leaked.heading.is_empty());

    let index = render_index("Notes", &files);
    assert!(index.contains("- premium.md: Premium apps"), "{index}");
    assert!(index.contains("- quality/review.md: Review checklist"));
    assert!(!index.contains("PRIVATE KEY"));
    assert!(!index.contains("leaked"), "{index}");
    assert!(index.contains("1 file skipped"), "{index}");
    assert!(index.contains("gitoodo knowledge show \"Notes/<file>\""));
}

#[test]
fn a_file_named_like_a_secret_is_listed_as_left_out_and_never_read() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("a.md"), "# A\n").unwrap();
    fs::write(dir.path().join(".env.md"), "# env\n").unwrap();
    let files = scan(dir.path(), &[], &[]).unwrap();
    assert_eq!(files.len(), 2);
    let env = files.iter().find(|f| f.path == ".env.md").unwrap();
    assert_eq!(env.skipped, Some(Skip::SecretName));
    assert!(env.heading.is_empty() && env.size == 0);
    assert_eq!(read_file(dir.path(), ".env.md"), Err(Skip::NoText));
}

#[test]
fn caps_hold_per_file_and_per_folder() {
    let dir = tempfile::tempdir().unwrap();
    let big = "word ".repeat(usize::try_from(MAX_FILE_BYTES).unwrap() / 5 + 10);
    fs::write(dir.path().join("big.md"), &big).unwrap();
    let long = "x".repeat(MAX_FILE_CHARS + 1);
    fs::write(dir.path().join("long.md"), &long).unwrap();
    for i in 0..MAX_FILES + 5 {
        fs::write(
            dir.path().join(format!("n{i:03}.md")),
            format!("# Note {i}\n"),
        )
        .unwrap();
    }
    let files = scan(dir.path(), &[], &[]).unwrap();
    assert_eq!(files.len(), MAX_FILES);
    let big = files.iter().find(|f| f.path == "big.md").unwrap();
    assert_eq!(big.skipped, Some(Skip::TooLarge));
    let long = files.iter().find(|f| f.path == "long.md").unwrap();
    assert_eq!(long.skipped, Some(Skip::TooLarge));
    let index = render_index("Many", &files);
    assert!(
        estimate_tokens(&index) <= INDEX_TOKENS,
        "{}",
        estimate_tokens(&index)
    );
    assert!(index.contains("more files not listed here"), "{index}");
}

#[test]
fn a_changed_file_is_read_again_and_an_unchanged_one_is_not() {
    let dir = notes();
    let first = scan(dir.path(), &[], &[]).unwrap();
    // An unchanged file keeps the previous entry, even one that no longer matches its text.
    let mut previous = first.clone();
    let style = previous.iter_mut().find(|f| f.path == "style.txt").unwrap();
    style.heading = "from before".into();
    let again = scan(dir.path(), &previous, &[]).unwrap();
    assert_eq!(
        again
            .iter()
            .find(|f| f.path == "style.txt")
            .unwrap()
            .heading,
        "from before"
    );
    // A changed one (another size) is read again; a new one appears, a removed one goes.
    fs::write(
        dir.path().join("premium.md"),
        "# Premium quality\n\nAnswer within 50 ms, always.\n",
    )
    .unwrap();
    fs::write(dir.path().join("new.md"), "# New note\n").unwrap();
    fs::remove_file(dir.path().join("quality/review.md")).unwrap();
    let after = scan(dir.path(), &first, &[]).unwrap();
    assert_eq!(
        after
            .iter()
            .find(|f| f.path == "premium.md")
            .unwrap()
            .heading,
        "Premium quality"
    );
    assert!(after.iter().any(|f| f.path == "new.md"));
    assert!(!after.iter().any(|f| f.path == "quality/review.md"));
}

#[test]
fn a_file_is_read_only_inside_its_folder() {
    let dir = notes();
    assert!(
        read_file(dir.path(), "premium.md")
            .unwrap()
            .contains("100 ms")
    );
    assert!(read_file(dir.path(), "quality/review.md").is_ok());
    assert_eq!(read_file(dir.path(), "../x.md"), Err(Skip::NoText));
    assert_eq!(read_file(dir.path(), "/etc/hosts"), Err(Skip::NoText));
    assert_eq!(read_file(dir.path(), "run.sh"), Err(Skip::NoText));
    assert_eq!(read_file(dir.path(), ".git/notes.md"), Err(Skip::NoText));
    assert_eq!(read_file(dir.path(), "leaked.md"), Err(Skip::Secret));
    #[cfg(unix)]
    {
        let outside = tempfile::tempdir().unwrap();
        fs::write(outside.path().join("secret.md"), "# outside\n").unwrap();
        std::os::unix::fs::symlink(outside.path().join("secret.md"), dir.path().join("link.md"))
            .unwrap();
        assert_eq!(read_file(dir.path(), "link.md"), Err(Skip::NoText));
    }
}

#[test]
fn a_file_is_named_by_its_path_its_name_and_its_heading_not_by_generic_words() {
    let file = FolderFile {
        path: "quality/premium-apps.md".into(),
        heading: "Premium apps".into(),
        size: 1,
        modified: 0,
        tokens: 1,
        skipped: None,
    };
    let names = file.names();
    assert!(names.contains(&"quality/premium-apps.md".to_owned()));
    assert!(names.contains(&"premium-apps.md".to_owned()));
    assert!(names.contains(&"premium apps".to_owned()));
    assert_eq!(names.len(), 3, "{names:?}");
    let readme = FolderFile {
        path: "README.md".into(),
        heading: "Overview".into(),
        ..file.clone()
    };
    assert!(readme.names().is_empty(), "{:?}", readme.names());
    let skipped = FolderFile {
        skipped: Some(Skip::Secret),
        ..file
    };
    assert!(skipped.names().is_empty());
}

#[test]
fn an_empty_or_missing_folder_is_no_document() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("run.sh"), "echo\n").unwrap();
    assert_eq!(scan(dir.path(), &[], &[]), Err(FolderError::Empty));
    assert_eq!(
        scan(&dir.path().join("missing"), &[], &[]),
        Err(FolderError::Missing)
    );
}

/// A folder like `~/.config`: env files, keys, token files, credential folders and a protected
/// checkout-file source sit beside real notes.
fn config_like() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    for (path, text) in [
        ("cloudflare/api.env", "CF_API_TOKEN=leak-marker-env\n"),
        ("cloudflare/README.md", "# Cloudflare setup\n"),
        (".env", "KEY=leak-marker-dotenv\n"),
        ("certs/server.key", "leak-marker-key\n"),
        ("forge/github_token.txt", "leak-marker-token\n"),
        (".ssh/notes.md", "# leak-marker-ssh\n"),
        ("gcloud/credentials.md", "# leak-marker-gcloud\n"),
        ("deploy/settings.md", "# leak-marker-protected\n"),
        ("standards/premium.md", "# Premium\nAnswer within 100 ms.\n"),
    ] {
        let file = root.join(path);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(file, text).unwrap();
    }
    dir
}

const MARKERS: &[&str] = &[
    "leak-marker-env",
    "leak-marker-dotenv",
    "leak-marker-key",
    "leak-marker-token",
    "leak-marker-ssh",
    "leak-marker-gcloud",
    "leak-marker-protected",
];

#[test]
fn secrets_in_a_folder_are_listed_as_left_out_and_never_read() {
    let dir = config_like();
    let protected = vec![dir.path().join("deploy/settings.md")];
    let files = scan(dir.path(), &[], &protected).unwrap();
    let left: Vec<(&str, Skip)> = files
        .iter()
        .filter(|f| f.secret())
        .map(|f| (f.path.as_str(), f.skipped.unwrap()))
        .collect();
    assert_eq!(
        left,
        [
            (".env", Skip::SecretName),
            (".ssh/", Skip::SecretName),
            ("certs/server.key", Skip::SecretName),
            ("cloudflare/api.env", Skip::SecretName),
            ("deploy/settings.md", Skip::Protected),
            ("forge/github_token.txt", Skip::SecretName),
            ("gcloud/", Skip::SecretName),
        ]
    );
    let readable: Vec<&str> = files
        .iter()
        .filter(|f| f.skipped.is_none())
        .map(|f| f.path.as_str())
        .collect();
    assert_eq!(readable, ["cloudflare/README.md", "standards/premium.md"]);
    // Left out unread: no heading, no tokens, no names to be called by.
    for file in files.iter().filter(|f| f.secret()) {
        assert!(file.heading.is_empty() && file.tokens == 0 && file.names().is_empty());
    }
    let index = render_index("Config", &files);
    let stored = serde_json::to_string(&files).unwrap();
    for marker in MARKERS {
        assert!(!index.contains(marker), "{marker} in the index");
        assert!(!stored.contains(marker), "{marker} in the stored files");
    }
    assert!(index.contains("7 files skipped"), "{index}");
    for rel in [
        "cloudflare/api.env",
        ".ssh/notes.md",
        "gcloud/credentials.md",
        "forge/github_token.txt",
    ] {
        assert!(read_file(dir.path(), rel).is_err(), "{rel} was read");
    }
}

#[test]
fn a_folder_of_only_secrets_is_empty_and_clean_says_so() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("api.env"), "X=1\n").unwrap();
    assert_eq!(scan(dir.path(), &[], &[]), Err(FolderError::Empty));
    assert!(!clean(dir.path(), &[]));
    fs::write(dir.path().join("notes.md"), "# Notes\n").unwrap();
    assert!(!clean(dir.path(), &[]), "it still holds a secret");
    fs::remove_file(dir.path().join("api.env")).unwrap();
    assert!(clean(dir.path(), &[]));
}

#[test]
fn reading_the_folder_again_skips_new_secrets_the_same_way() {
    let dir = config_like();
    let protected = vec![dir.path().join("deploy/settings.md")];
    let first = scan(dir.path(), &[], &protected).unwrap();
    fs::write(dir.path().join("standards/prod.env"), "leak-marker-new\n").unwrap();
    fs::write(dir.path().join("standards/review.md"), "# Review\n").unwrap();
    let again = scan(dir.path(), &first, &protected).unwrap();
    let new = again
        .iter()
        .find(|f| f.path == "standards/prod.env")
        .unwrap();
    assert_eq!(new.skipped, Some(Skip::SecretName));
    assert!(
        again
            .iter()
            .any(|f| f.path == "standards/review.md" && f.skipped.is_none())
    );
    assert!(
        !serde_json::to_string(&again)
            .unwrap()
            .contains("leak-marker-new")
    );
}
