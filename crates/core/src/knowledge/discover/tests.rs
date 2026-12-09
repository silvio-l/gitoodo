use super::*;
use std::fs;

const KEY: &str = concat!(
    "--",
    "---BEGIN RSA PRIVATE KEY-----\nabc\n-----END RSA PRIVATE KEY-----\n"
);

fn write(path: &Path, text: &str) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, text).unwrap();
}

/// `path` without the `\\?\` prefix `canonicalize` adds on Windows.
fn plain(path: &Path) -> PathBuf {
    let text = path.display().to_string();
    match text.strip_prefix(r"\\?\") {
        Some(rest) if !rest.starts_with(r"UNC\") => PathBuf::from(rest),
        _ => path.to_path_buf(),
    }
}

/// Links `link` to the folder `target`: a symlink, falling back to a directory junction on Windows
/// when unprivileged symlinks are unavailable.
fn link_dir(target: &Path, link: &Path) {
    #[cfg(unix)]
    std::os::unix::fs::symlink(target, link).unwrap();
    #[cfg(windows)]
    if std::os::windows::fs::symlink_dir(target, link).is_err() {
        let out = std::process::Command::new("cmd")
            .args(["/C", "mklink", "/J"])
            .arg(plain(link))
            .arg(plain(target))
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
    }
}

/// Windows Redirection Guard may allow creating a directory link while refusing traversal from an
/// elevated/service process (`ERROR_UNTRUSTED_MOUNT_POINT`, OS error 448).
fn windows_blocks_link(path: &Path) -> bool {
    cfg!(windows) && fs::metadata(path).is_err_and(|e| e.raw_os_error() == Some(448))
}

/// A home folder whose `~/.claude/CLAUDE.md` leads to documents in every way a text can name a
/// path, and a repository whose `CLAUDE.md` leads out of it; an outside folder named by its
/// absolute path.
struct World {
    _dir: tempfile::TempDir,
    home: PathBuf,
    outside: PathBuf,
    ctx: Context,
}

fn world() -> World {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path().join("home").canonicalize().unwrap_or_else(|_| {
        fs::create_dir_all(dir.path().join("home")).unwrap();
        dir.path().join("home").canonicalize().unwrap()
    });
    let outside = dir.path().join("outside");
    write(&outside.join("handbook/intro.md"), "# Handbook\n");
    let outside = plain(&outside.canonicalize().unwrap());
    let handbook_ref = format!(
        "{}{}",
        outside.join("handbook").display(),
        std::path::MAIN_SEPARATOR
    );
    write(
        &home.join(".claude/CLAUDE.md"),
        &format!(
            "# Mine\n\
             @manual/standards.md\n\
             House style: [style](~/notes/style.md).\n\
             Handbook: `{handbook_ref}`\n\
             Keys in `~/.ssh/config.md` and ~/app/.env and ~/private/service.md.\n\
             Leaked: ~/notes/leak.md\n\
             Scripts: ~/bin/run.sh\n\
             The web: https://example.com/a.md and mail me@example.com\n"
        ),
    );
    write(
        &home.join(".claude/manual/standards.md"),
        "# Standards\nThe quality bar is in ~/notes/quality/ . Back: ../CLAUDE.md. More: deeper.md\n",
    );
    write(
        &home.join(".claude/manual/deeper.md"),
        "# Deeper\nSee level3.md\n",
    );
    write(
        &home.join(".claude/manual/level3.md"),
        "# Level three\nSee level4.md\n",
    );
    write(&home.join(".claude/manual/level4.md"), "# Level four\n");
    write(
        &home.join("notes/style.md"),
        "# House style\nShort sentences.\n",
    );
    write(&home.join("notes/quality/premium.md"), "# Premium\nFast.\n");
    write(&home.join("notes/quality/review.md"), "# Review\n");
    write(
        &home.join("notes/leak.md"),
        &format!("# Leak\n{KEY}See ~/notes/after-leak.md\n"),
    );
    write(&home.join("notes/after-leak.md"), "# After\n");
    write(&home.join(".ssh/config.md"), "# ssh\n");
    write(&home.join("app/.env"), "TOKEN=x\n");
    write(&home.join("private/service.md"), "# Service account\n");
    write(&home.join("bin/run.sh"), "echo\n");
    write(
        &home.join("dev/app/CLAUDE.md"),
        "# App\nArchitecture: manual/arch.md\n",
    );
    write(
        &home.join("dev/app/manual/arch.md"),
        "# Architecture\nOur guide: ~/notes/repo-guide.md\n",
    );
    write(&home.join("notes/repo-guide.md"), "# Repo guide\n");
    let env = |_: &str| None;
    let mut starts = scan::instruction_files(&home, &env);
    starts.push(home.join("dev/app/CLAUDE.md"));
    let ctx = Context {
        home: home.clone(),
        starts,
        repos: vec![home.join("dev/app")],
        excluded: vec![home.join("private/service.md")],
        ..Context::default()
    };
    World {
        _dir: dir,
        home,
        outside,
        ctx,
    }
}

fn paths(list: &[Proposal]) -> Vec<&str> {
    list.iter().map(|p| p.path.as_str()).collect()
}

#[test]
fn references_are_imports_links_code_spans_and_paths() {
    let home = Path::new("/h");
    let base = Path::new("/h/.claude");
    let found = references(
        "@manual/a.md and [b](~/notes/b.md \"B\") and `/abs/c d/` and ~/e/ and ./f.txt and \
         ../g.md and $HOME/h.md and plain.md and `C:\\win\\dir\\` and D:/win/notes.md and \
         `\\\\?\\E:\\verbatim/handbook/` and C:\\ and https://x.org/y.md and me@x.org and --flag/x",
        base,
        home,
    );
    for want in [
        "/h/.claude/manual/a.md",
        "/h/notes/b.md",
        "/abs/c d/",
        "/h/e/",
        "/h/.claude/./f.txt",
        "/h/.claude/../g.md",
        "/h/h.md",
        "/h/.claude/plain.md",
        "C:\\win\\dir\\",
        "D:/win/notes.md",
        "E:\\verbatim/handbook/",
    ] {
        assert!(
            found.iter().any(|p| p == Path::new(want)),
            "{want} missing in {found:?}"
        );
    }
    assert!(!found.iter().any(|p| p == Path::new("C:\\")));
    assert!(!found.iter().any(|p| p.to_string_lossy().contains("x.org")));
    assert!(!found.iter().any(|p| p.to_string_lossy().contains("flag")));
}

#[test]
fn discovery_follows_references_to_files_and_folders_with_their_chain() {
    let w = world();
    let found = discover(&w.ctx, &[], &[]);
    let got = paths(&found);
    for want in [
        "~/.claude/manual/standards.md",
        "~/notes/style.md",
        "~/notes/quality",
        "~/.claude/manual/deeper.md",
        "~/.claude/manual/level3.md",
        "~/notes/repo-guide.md",
    ] {
        assert!(got.contains(&want), "{want} missing in {got:?}");
    }
    let handbook = w.outside.join("handbook").display().to_string();
    assert!(got.contains(&handbook.as_str()), "{got:?}");
    let outside = found.iter().find(|p| p.path == handbook).unwrap();
    assert_eq!(outside.kind, Kind::Folder);
    assert_eq!(outside.chain, ["~/.claude/CLAUDE.md", handbook.as_str()]);

    let quality = found.iter().find(|p| p.path == "~/notes/quality").unwrap();
    assert_eq!(quality.kind, Kind::Folder);
    assert_eq!(quality.files, 2);
    assert_eq!(
        quality.chain,
        [
            "~/.claude/CLAUDE.md",
            "~/.claude/manual/standards.md",
            "~/notes/quality"
        ]
    );
    let style = found.iter().find(|p| p.path == "~/notes/style.md").unwrap();
    assert_eq!(style.kind, Kind::File);
    assert_eq!(style.title, "House style");
    // From the repository: its own files are followed, not proposed.
    let guide = found
        .iter()
        .find(|p| p.path == "~/notes/repo-guide.md")
        .unwrap();
    assert_eq!(
        guide.chain,
        [
            "~/dev/app/CLAUDE.md",
            "~/dev/app/manual/arch.md",
            "~/notes/repo-guide.md"
        ]
    );
    assert!(!got.iter().any(|p| p.starts_with("~/dev/app")), "{got:?}");
    // The start files are the agents' own: not proposed.
    assert!(!got.contains(&"~/.claude/CLAUDE.md"));
    let _ = &w.home;
}

#[test]
fn discovery_stops_after_three_steps_and_once_per_path() {
    let w = world();
    let found = discover(&w.ctx, &[], &[]);
    let got = paths(&found);
    assert!(got.contains(&"~/.claude/manual/level3.md"));
    assert!(!got.contains(&"~/.claude/manual/level4.md"), "{got:?}");
    let mut unique = got.clone();
    unique.sort_unstable();
    unique.dedup();
    assert_eq!(unique.len(), got.len(), "{got:?}");
}

#[test]
fn discovery_never_follows_into_secrets() {
    let w = world();
    let found = discover(&w.ctx, &[], &[]);
    let got = paths(&found);
    for never in [
        "~/.ssh/config.md",
        "~/app/.env",
        "~/private/service.md",
        "~/notes/leak.md",
        "~/notes/after-leak.md",
        "~/bin/run.sh",
    ] {
        assert!(!got.contains(&never), "{never} proposed: {got:?}");
    }
    // A folder that holds an excluded source is not proposed either.
    let mut ctx = w.ctx.clone();
    ctx.excluded.push(w.home.join("notes/quality/premium.md"));
    assert!(!paths(&discover(&ctx, &[], &[])).contains(&"~/notes/quality"));
}

#[test]
fn known_and_dismissed_proposals_stay_out() {
    let w = world();
    let dir = tempfile::tempdir().unwrap();
    let mut store = Store::open_in(dir.path()).unwrap();
    let handbook = w.outside.join("handbook").display().to_string();
    dismiss(&mut store, "~/notes/style.md").unwrap();
    adopt(&mut store, &w.ctx, "~/notes/quality", None, &[]).unwrap();
    adopt(&mut store, &w.ctx, &handbook, None, &[]).unwrap();
    let found = proposals(&store, &w.ctx).unwrap();
    let got = paths(&found);
    assert!(!got.contains(&"~/notes/style.md"), "{got:?}");
    assert!(!got.contains(&"~/notes/quality"), "{got:?}");
    assert!(!got.contains(&handbook.as_str()), "{got:?}");
    assert!(got.contains(&"~/.claude/manual/standards.md"));
    // Still dismissed when the memory is opened again.
    drop(store);
    let store = Store::open_in(dir.path()).unwrap();
    assert!(!paths(&proposals(&store, &w.ctx).unwrap()).contains(&"~/notes/style.md"));
    // Discovery stored no document.
    assert_eq!(store.documents().unwrap().len(), 2);
}

#[test]
fn adopting_makes_a_file_or_folder_document_as_confirmed() {
    let w = world();
    let dir = tempfile::tempdir().unwrap();
    let mut store = Store::open_in(dir.path()).unwrap();
    let file = adopt(
        &mut store,
        &w.ctx,
        "~/notes/style.md",
        Some("Schreibstil"),
        &["house style".into()],
    )
    .unwrap();
    assert_eq!(file.title, "Schreibstil");
    assert!(file.aliases.contains(&"house style".to_owned()));
    assert!(file.text.contains("Short sentences."));
    assert_eq!(file.source.as_deref(), Some("~/notes/style.md"));
    assert!(file.folder.is_none());

    let folder = adopt(&mut store, &w.ctx, "~/notes/quality", None, &[]).unwrap();
    assert_eq!(folder.title, "quality");
    assert!(folder.folder.is_some());
    assert_eq!(folder.files.len(), 2);
    assert!(
        folder.text.contains("- premium.md: Premium"),
        "{}",
        folder.text
    );
    assert!(
        folder.summary.starts_with("Folder of 2 files"),
        "{}",
        folder.summary
    );

    for (path, problem) in [
        ("~/private/service.md", AdoptProblem::Secret),
        ("~/.ssh/config.md", AdoptProblem::Secret),
        ("~/bin/run.sh", AdoptProblem::NotText),
        ("~/nothing.md", AdoptProblem::Missing),
        ("~", AdoptProblem::TooBroad),
        ("~/bin", AdoptProblem::EmptyFolder),
    ] {
        match adopt(&mut store, &w.ctx, path, None, &[]) {
            Err(AdoptError::Problem(p)) => assert_eq!(p.problem, problem, "{path}"),
            other => panic!("{path}: {other:?}"),
        }
    }
    assert!(matches!(
        adopt(&mut store, &w.ctx, "~/notes/leak.md", None, &[]),
        Err(AdoptError::Memory(MemoryError::Secret(_)))
    ));
}

#[test]
fn an_unreadable_pointer_stays_flagged_after_discovery() {
    let w = world();
    let dir = tempfile::tempdir().unwrap();
    let mut store = Store::open_in(dir.path()).unwrap();
    let entry = store
        .add(crate::memory::NewEntry {
            scope: crate::memory::Scope::Global,
            kind: crate::memory::Kind::Location,
            text: "The standard is in ~/gone/standard.md".into(),
            origin: Origin::Human,
            status: crate::memory::Status::Active,
            pinned: false,
        })
        .unwrap();
    let _ = proposals(&store, &w.ctx).unwrap();
    let entry = store.get(entry.id).unwrap().unwrap();
    assert_eq!(
        super::super::unreadable_target(&entry, &w.home).as_deref(),
        Some("~/gone/standard.md")
    );
}

/// Work places are no knowledge (#2642 follow-up): temporary, log, system, tool, skill, worktree
/// and key folders, top-level home folders and whole checkouts are never proposed; documents
/// inside a checkout still are.
#[test]
fn discovery_proposes_no_temp_log_skill_worktree_or_checkout_folders() {
    let w = world();
    let home = &w.home;
    write(&home.join("Library/Logs/app/run.log.md"), "# Log\n");
    write(&home.join(".claude/skills/one/SKILL.md"), "# Skill\n");
    write(&home.join("work/worktrees/app/README.md"), "# Worktree\n");
    write(
        &home.join("code/lib/README.md"),
        "# Lib\nGuide: ~/notes/lib-guide.md\n",
    );
    fs::create_dir_all(home.join("code/lib/.git")).unwrap();
    write(&home.join("notes/lib-guide.md"), "# Lib guide\n");
    write(
        &home.join(".config/app-signing/README.md"),
        "# Signing key\n",
    );
    write(&home.join(".cargo/registry/index.md"), "# Index\n");
    write(&home.join("Documents/plan.md"), "# Plan\n");
    write(
        &home.join("dev/app/CLAUDE.md"),
        "# App\nArchitecture: manual/arch.md\n\
         Logs: ~/Library/Logs/app/ Skills: ~/.claude/skills/ Trees: ~/work/worktrees/app/\n\
         Lib: ~/code/lib/ and ~/code/lib/README.md\n\
         Keys: ~/.config/app-signing/ Crates: ~/.cargo/registry/ Docs: ~/Documents/ System: /Applications/\n",
    );
    let dir = tempfile::tempdir().unwrap();
    let store = Store::open_in(dir.path()).unwrap();
    let found = proposals(&store, &w.ctx).unwrap();
    let list = paths(&found);
    for noise in [
        "~/Library/Logs/app",
        "~/.claude/skills",
        "~/work/worktrees/app",
        "~/code/lib",
        "~/.config/app-signing",
        "~/.cargo/registry",
        "~/Documents",
        "/Applications",
    ] {
        assert!(!list.contains(&noise), "{noise} in {list:?}");
    }
    // A document in a checkout is proposed, and followed through to a real document.
    assert!(list.contains(&"~/code/lib/README.md"), "{list:?}");
    assert!(list.contains(&"~/notes/lib-guide.md"), "{list:?}");
    assert!(list.contains(&"~/notes/quality"), "{list:?}");
}

/// A secret file is refused with the rule that matched; a folder that holds secrets and a
/// checkout-file source is taken without them, and lists them as left out.
#[test]
fn adopting_names_the_rule_and_takes_a_folder_without_its_secrets() {
    let w = world();
    let home = &w.home;
    write(
        &home.join(".config/cloudflare/api.env"),
        "TOKEN=leak-marker\n",
    );
    write(&home.join(".config/cloudflare/notes.md"), "# Cloudflare\n");
    write(&home.join(".config/standards/premium.md"), "# Premium\n");
    write(
        &home.join(".config/deploy/settings.md"),
        "# leak-marker-source\n",
    );
    let mut ctx = w.ctx.clone();
    ctx.excluded.push(home.join(".config/deploy/settings.md"));
    ctx.own.push(home.join("gitoodo-config"));
    write(&home.join("gitoodo-config/notes.md"), "# Own\n");
    let dir = tempfile::tempdir().unwrap();
    let mut store = Store::open_in(dir.path()).unwrap();

    let refused = |store: &mut Store, path: &str| match adopt(store, &ctx, path, None, &[]) {
        Err(AdoptError::Problem(r)) => r,
        other => panic!("{path}: {other:?}"),
    };
    let r = refused(&mut store, "~/.config/cloudflare/api.env");
    assert_eq!(r.problem, AdoptProblem::Secret);
    assert_eq!(
        r.rule,
        Some(SecretRule::SecretName {
            name: "api.env".into()
        })
    );
    assert_eq!(
        refused(&mut store, "~/.ssh/config.md").rule,
        Some(SecretRule::CredentialFolder {
            name: ".ssh".into()
        })
    );
    assert_eq!(
        refused(&mut store, "~/.config/deploy/settings.md").rule,
        Some(SecretRule::CheckoutSource {
            path: "~/.config/deploy/settings.md".into()
        })
    );
    assert_eq!(
        refused(&mut store, "~/gitoodo-config").rule,
        Some(SecretRule::Gitoodo)
    );
    let message = AdoptError::Problem(refused(&mut store, "~/.config/cloudflare/api.env"));
    assert!(
        message
            .to_string()
            .contains("api.env is named like a secret file"),
        "{message}"
    );

    let doc = adopt(&mut store, &ctx, "~/.config", None, &[]).unwrap();
    let left: Vec<&str> = doc
        .files
        .iter()
        .filter(|f| f.secret())
        .map(|f| f.path.as_str())
        .collect();
    assert_eq!(left, ["cloudflare/api.env", "deploy/settings.md"]);
    assert!(doc.text.contains("standards/premium.md"), "{}", doc.text);
    let stored = serde_json::to_string(&store.documents().unwrap()).unwrap();
    assert!(!stored.contains("leak-marker"), "{stored}");
}

/// The home folder is too broad; the refusal offers its subfolders with text and no secret.
#[test]
fn a_folder_too_broad_offers_clean_subfolders() {
    let w = world();
    let dir = tempfile::tempdir().unwrap();
    let mut store = Store::open_in(dir.path()).unwrap();
    let Err(AdoptError::Problem(r)) = adopt(&mut store, &w.ctx, "~", None, &[]) else {
        panic!("the home folder was taken");
    };
    assert_eq!(r.problem, AdoptProblem::TooBroad);
    // `notes` holds a file whose text is a secret, but none named like one: it is offered.
    for want in ["~/notes", "~/dev"] {
        assert!(r.choices.contains(&want.to_owned()), "{:?}", r.choices);
    }
    // `app` holds `.env`, `bin` no text, `private` the excluded source: none is offered.
    for never in ["~/app", "~/bin", "~/private", "~/.claude", "~/.ssh"] {
        assert!(!r.choices.contains(&never.to_owned()), "{:?}", r.choices);
    }
}

/// Installed skills are proposals: each skill folder once (links followed), titled with its
/// frontmatter name; trash and backup folders are not; adopting one takes its description.
#[test]
fn installed_agent_skills_are_proposed_with_their_frontmatter_name() {
    let w = world();
    let home = &w.home;
    write(
        &home.join(".agents/skills/premium-check/SKILL.md"),
        "---\nname: premium-check\ndescription: >\n  What premium means for our apps\n  and how to check it.\n---\n# Premium\n",
    );
    write(
        &home.join(".agents/skills/premium-check/references/bar.md"),
        "# The bar\n",
    );
    write(
        &home.join(".claude/skills/plain/SKILL.md"),
        "# A skill without frontmatter\n",
    );
    write(
        &home.join(".claude/skills/.trash/old/SKILL.md"),
        "---\nname: old\n---\n",
    );
    write(
        &home.join(".claude/skills/trash/older/SKILL.md"),
        "---\nname: older\n---\n",
    );
    write(
        &home.join(".claude/skills/notes/readme.md"),
        "# Not a skill\n",
    );
    let claude_link = home.join(".claude/skills/premium-check");
    link_dir(&home.join(".agents/skills/premium-check"), &claude_link);
    let env = |_: &str| None;
    // `context()` passes the non-canonical home folder on Windows (`C:\…` without `\\?\`).
    let plain_home = w._dir.path().join("home");
    let mut ctx = w.ctx.clone();
    ctx.home = plain_home.clone();
    ctx.skills = scan::skill_folders(&plain_home, &env);
    assert_eq!(
        ctx.skills,
        [
            plain_home.join(".claude/skills"),
            plain_home.join(".agents/skills")
        ]
    );
    let found = discover(&ctx, &[], &[]);
    let skills: Vec<&Proposal> = found.iter().filter(|p| p.skill).collect();
    let got: Vec<(&str, &str)> = skills
        .iter()
        .map(|p| (p.path.as_str(), p.title.as_str()))
        .collect();
    assert_eq!(
        got,
        [
            ("~/.claude/skills/plain", "plain"),
            ("~/.agents/skills/premium-check", "premium-check"),
        ]
    );
    let premium = skills[1];
    assert_eq!(premium.kind, Kind::Folder);
    assert_eq!(premium.files, 2);
    let first = if windows_blocks_link(&claude_link) {
        "~/.agents/skills"
    } else {
        "~/.claude/skills"
    };
    assert_eq!(premium.chain, [first, "~/.agents/skills/premium-check"]);

    let dir = tempfile::tempdir().unwrap();
    let mut store = Store::open_in(dir.path()).unwrap();
    let doc = adopt(&mut store, &ctx, &premium.path, None, &[]).unwrap();
    assert_eq!(doc.title, "premium-check");
    assert_eq!(
        doc.summary,
        "What premium means for our apps and how to check it."
    );
    let again = proposals(&store, &ctx).unwrap();
    assert!(!paths(&again).contains(&"~/.agents/skills/premium-check"));
}

#[test]
fn skill_frontmatter_reads_name_and_description() {
    assert_eq!(
        skill_frontmatter("---\nname: \"premium\"\ndescription: Our bar.\n---\nbody"),
        (Some("premium".into()), Some("Our bar.".into()))
    );
    assert_eq!(
        skill_frontmatter("---\ndescription: |\n  Line one\n  line two\n---\n"),
        (None, Some("Line one line two".into()))
    );
    assert_eq!(skill_frontmatter("# No frontmatter\nname: x"), (None, None));
}
