use super::*;
use std::process::Command;

const SECRET: &str = "API_KEY=very-secret-value";

fn git(dir: &Path, args: &[&str]) {
    let ok = Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(args)
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .output()
        .unwrap();
    assert!(
        ok.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&ok.stderr)
    );
}

/// A clone with one commit: `.gitignore` ignores `*.env`, `.env*`, `build/` and
/// `key.properties`.
fn repo(dir: &Path) -> PathBuf {
    let clone = dir.join("clone");
    std::fs::create_dir_all(&clone).unwrap();
    git(&clone, &["init", "-q", "-b", "dev"]);
    std::fs::write(
        clone.join(".gitignore"),
        "*.env\n.env*\nbuild/\nkey.properties\n",
    )
    .unwrap();
    std::fs::write(clone.join("README.md"), "hi\n").unwrap();
    std::fs::write(clone.join("app.env.example"), "API_KEY=\n").unwrap();
    git(&clone, &["add", "."]);
    git(
        &clone,
        &[
            "-c",
            "user.name=t",
            "-c",
            "user.email=t@e",
            "commit",
            "-q",
            "-m",
            "init",
        ],
    );
    clone
}

fn worktree_of(clone: &Path, at: &Path, branch: &str) {
    git(
        clone,
        &["worktree", "add", "-q", "-b", branch, at.to_str().unwrap()],
    );
}

fn entry(source: &str, target: &str) -> CheckoutFile {
    CheckoutFile {
        source: source.into(),
        target: target.into(),
    }
}

#[test]
fn the_list_takes_full_sources_and_targets_inside_the_repository() {
    let list = normalize(&[
        entry(" ~/.config/hellerio/checkout/ ", "."),
        entry("/etc/app/admin.env", "./config/admin.env"),
        entry("~/.config/hellerio/checkout", ""),
    ])
    .unwrap();
    assert_eq!(
        list,
        [
            entry("~/.config/hellerio/checkout", ""),
            entry("/etc/app/admin.env", "config/admin.env"),
        ]
    );
    for bad in [
        "relative/x.env",
        "~",
        "/",
        "~/../x",
        "~/.ssh/id_ed25519",
        "",
    ] {
        assert!(normalize(&[entry(bad, "")]).is_err(), "{bad}");
    }
    for bad in ["../x", ".git/config", "/abs"] {
        assert!(normalize(&[entry("/x", bad)]).is_err(), "{bad}");
    }
    let many: Vec<_> = (0..=MAX_ENTRIES)
        .map(|i| entry(&format!("/x/{i}"), ""))
        .collect();
    assert!(normalize(&many).is_err());
}

#[test]
fn a_folder_source_gives_all_its_files_and_a_missing_source_is_named() {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path();
    let folder = home.join(".config/app/checkout");
    std::fs::create_dir_all(folder.join("android")).unwrap();
    std::fs::write(folder.join("admin.env"), SECRET).unwrap();
    std::fs::write(folder.join("android/key.properties"), "storePassword=x").unwrap();
    std::fs::write(home.join("solo.env"), "A=1").unwrap();
    let got = resolve(
        &[
            entry("~/.config/app/checkout", ""),
            entry("~/solo.env", "config/solo.env"),
            entry("~/gone.env", ".env"),
        ],
        home,
    );
    assert_eq!(
        got.dests(),
        ["admin.env", "android/key.properties", "config/solo.env"]
    );
    assert_eq!(got.missing, ["~/gone.env"]);
}

#[cfg(unix)]
#[test]
fn install_copies_privately_excludes_records_and_cleanup_removes() {
    use std::os::unix::fs::PermissionsExt as _;
    let dir = tempfile::tempdir().unwrap();
    let clone = repo(dir.path());
    let worktree = dir.path().join("wt");
    worktree_of(&clone, &worktree, "gitoodo/1-x");
    let source = dir.path().join("src.env");
    std::fs::write(&source, SECRET).unwrap();
    std::fs::set_permissions(&source, std::fs::Permissions::from_mode(0o644)).unwrap();
    // A link in place (as in the person's clone) becomes a copy.
    std::os::unix::fs::symlink(&source, worktree.join("admin.env")).unwrap();
    let files = vec![
        (source.clone(), "admin.env".to_owned()),
        (source.clone(), "conf/dart-defines.json".to_owned()),
        // Tracked by git: never replaced.
        (source.clone(), "README.md".to_owned()),
    ];
    assert_eq!(install(&worktree, &files).unwrap(), 2);
    for dest in ["admin.env", "conf/dart-defines.json"] {
        let meta = std::fs::symlink_metadata(worktree.join(dest)).unwrap();
        assert!(meta.is_file(), "{dest} is a plain file");
        assert_eq!(meta.permissions().mode() & 0o777, 0o600, "{dest}");
        assert_eq!(
            std::fs::read_to_string(worktree.join(dest)).unwrap(),
            SECRET
        );
    }
    assert_eq!(
        std::fs::read_to_string(worktree.join("README.md")).unwrap(),
        "hi\n"
    );
    // The shared exclude file names them, so `git add -A` never takes them.
    let exclude = std::fs::read_to_string(clone.join(".git/info/exclude")).unwrap();
    assert!(exclude.contains("/conf/dart-defines.json"), "{exclude}");
    assert!(exclude.contains(EXCLUDE_MARK));
    git(&worktree, &["add", "-A"]);
    let status = Command::new("git")
        .arg("-C")
        .arg(&worktree)
        .args(["status", "--porcelain"])
        .output()
        .unwrap();
    assert!(String::from_utf8_lossy(&status.stdout).trim().is_empty());
    // Again: nothing to write, no line twice.
    assert_eq!(install(&worktree, &files).unwrap(), 0);
    let again = std::fs::read_to_string(clone.join(".git/info/exclude")).unwrap();
    assert_eq!(again.matches("/admin.env").count(), 1);
    // A changed source replaces the older copy.
    std::fs::write(&source, "API_KEY=new").unwrap();
    assert_eq!(install(&worktree, &files).unwrap(), 2);
    assert_eq!(recorded(&worktree), ["admin.env", "conf/dart-defines.json"]);
    assert_eq!(remove(&worktree), 2);
    assert!(!worktree.join("admin.env").exists());
    assert!(!worktree.join("conf/dart-defines.json").exists());
    assert!(worktree.join("README.md").exists());
    assert!(recorded(&worktree).is_empty());
    assert!(source.exists(), "the source stays");
}

#[test]
fn the_cleanup_of_a_worktree_removes_its_checkout_files_first() {
    let dir = tempfile::tempdir().unwrap();
    let clone = repo(dir.path());
    let worktree = dir.path().join("wt");
    worktree_of(&clone, &worktree, "gitoodo/2-y");
    let source = dir.path().join("src.env");
    std::fs::write(&source, SECRET).unwrap();
    install(&worktree, &[(source, "admin.env".into())]).unwrap();
    // A locked worktree stays where `git worktree remove` refuses it; its checkout files go all
    // the same.
    git(&clone, &["worktree", "lock", worktree.to_str().unwrap()]);
    assert!(crate::orchestration::dispatch::worktree::remove(&clone, &worktree).is_err());
    assert!(worktree.join("README.md").exists());
    assert!(!worktree.join("admin.env").exists());
}

#[test]
fn errors_name_paths_never_content() {
    let dir = tempfile::tempdir().unwrap();
    let clone = repo(dir.path());
    let source = dir.path().join("src.env");
    std::fs::write(&source, SECRET).unwrap();
    // A folder where the file should go: the write fails.
    std::fs::create_dir_all(clone.join("admin.env/inner")).unwrap();
    let err = install(&clone, &[(source, "admin.env".into())]).unwrap_err();
    let text = err.to_string();
    assert!(text.contains("admin.env"), "{text}");
    assert!(!text.contains("very-secret"), "{text}");
}

#[cfg(unix)]
#[test]
fn discovery_offers_ignored_config_files_and_resolves_links() {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path().join("home");
    let real = home.join(".config/app/checkout");
    std::fs::create_dir_all(&real).unwrap();
    std::fs::write(real.join("admin.env"), SECRET).unwrap();
    let clone = repo(&home);
    std::os::unix::fs::symlink(real.join("admin.env"), clone.join("admin.env")).unwrap();
    std::os::unix::fs::symlink(home.join("nowhere.env"), clone.join("dangling.env")).unwrap();
    std::fs::write(clone.join(".env"), SECRET).unwrap();
    std::fs::write(clone.join("key.properties"), "storePassword=x").unwrap();
    std::fs::write(clone.join(".env.example"), "x").unwrap();
    std::fs::create_dir_all(clone.join("build")).unwrap();
    std::fs::write(clone.join("build/out.env"), "x").unwrap();
    // Not ignored: an untracked file git would commit is no checkout file.
    std::fs::write(clone.join("notes.env.txt"), "x").unwrap();
    let found = discover(&clone, &home, &[]);
    let pairs: Vec<(&str, &str, bool)> = found
        .iter()
        .map(|p| (p.source.as_str(), p.target.as_str(), p.link))
        .collect();
    assert_eq!(
        pairs,
        [
            ("~/clone/.env", ".env", false),
            ("~/.config/app/checkout/admin.env", "admin.env", true),
            ("~/clone/key.properties", "key.properties", false),
        ]
    );
    let text = serde_json::to_string(&found).unwrap();
    assert!(!text.contains("very-secret"));
    // A confirmed one is not offered again, nor a file of a configured folder.
    let again = discover(
        &clone,
        &home,
        &[
            entry("~/.config/app/checkout", ""),
            entry("~/clone/.env", ".env"),
        ],
    );
    assert_eq!(again.len(), 1);
    assert_eq!(again[0].target, "key.properties");
}

#[test]
fn names_that_look_like_checkout_files() {
    for yes in [
        ".env",
        ".env.local",
        "admin.env",
        "dart-defines.env",
        "dart-defines.json",
        "upload.keystore",
        "release.jks",
        "cert.p12",
        "AuthKey_X.p8",
        "key.properties",
        "GoogleService-Info.plist",
        "google-services.json",
        ".dev.vars",
    ] {
        assert!(looks_like_checkout(yes), "{yes}");
    }
    for no in [
        ".env.example",
        "app.env.sample",
        "README.md",
        "Cargo.toml",
        "local.properties",
        "environment.ts",
    ] {
        assert!(!looks_like_checkout(no), "{no}");
    }
}

#[test]
fn the_brief_line_names_the_files_and_is_empty_without_them() {
    assert_eq!(brief_line(&[], &[]), "");
    let line = brief_line(&["admin.env".into(), "dart-defines.env".into()], &[]);
    assert!(line.contains("`admin.env`, `dart-defines.env`"), "{line}");
    assert!(line.contains("never commit"));
    assert!(line.contains("are done"));
    assert!(!line.contains('\n'));
    let missing = brief_line(&[], &["~/gone.env".into()]);
    assert!(missing.contains("`~/gone.env`"));
    assert!(missing.contains("gitoodo worker needs --data"));
}

#[test]
fn a_hand_back_is_covered_when_it_names_a_checkout_file_or_only_fetches_them() {
    let dests = vec!["admin.env".to_owned(), "dart-defines.env".to_owned()];
    let tool = |t: &str| vec![t.to_owned()];
    assert!(covers(&tool("checkout-secrets"), "", &dests));
    assert!(covers(
        &tool("make-config"),
        "needed to create admin.env for the build",
        &dests
    ));
    assert!(!covers(&tool("labctl"), "the Windows check", &dests));
    assert!(!covers(&tool("checkout-secrets"), "admin.env", &[]));
}

#[test]
fn committed_finds_checkout_targets_in_the_commits() {
    let dir = tempfile::tempdir().unwrap();
    let clone = repo(dir.path());
    git(&clone, &["switch", "-q", "-c", "work"]);
    std::fs::create_dir_all(clone.join("conf")).unwrap();
    std::fs::write(clone.join("admin.env"), SECRET).unwrap();
    std::fs::write(clone.join("conf/a.json"), "{}").unwrap();
    std::fs::write(clone.join("src.txt"), "x").unwrap();
    git(
        &clone,
        &["add", "-f", "admin.env", "conf/a.json", "src.txt"],
    );
    git(
        &clone,
        &[
            "-c",
            "user.name=t",
            "-c",
            "user.email=t@e",
            "commit",
            "-q",
            "-m",
            "oops",
        ],
    );
    let guarded = vec![
        "admin.env".to_owned(),
        "conf".to_owned(),
        "other.env".to_owned(),
    ];
    let found = committed(&clone, "dev", "HEAD", &guarded).unwrap();
    assert_eq!(found, ["admin.env", "conf/a.json"]);
    assert_eq!(committed(&clone, "dev", "HEAD", &[]), Some(Vec::new()));
    assert_eq!(committed(&clone, "missing-base", "HEAD", &guarded), None);
}

#[test]
fn the_guard_takes_configured_targets_and_placed_files_and_refuses_by_path() {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path().join("home");
    let folder = home.join(".config/app/checkout");
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join("admin.env"), SECRET).unwrap();
    std::fs::write(home.join("android.keystore"), SECRET).unwrap();
    let clone = repo(dir.path());
    let entries = [
        entry("~/.config/app/checkout", "conf"),
        entry("~/android.keystore", "android/app.keystore"),
    ];
    let guarded = guarded(&entries, &home, &clone);
    assert_eq!(
        guarded,
        ["conf/admin.env", "android/app.keystore", "conf"],
        "a folder guards its target folder too"
    );
    let refusal = refusal(&["conf/admin.env".to_owned()]);
    assert!(refusal.contains("`conf/admin.env`") && refusal.contains("git rm --cached"));
    assert!(!refusal.contains("very-secret"));
}

#[test]
fn only_fetching_commands_lose_their_label_and_only_with_checkout_files() {
    use crate::forge_language::Locale;
    let tools = vec!["checkout-secrets".to_owned(), "flutter".to_owned()];
    assert_eq!(
        relieved_tools(&tools, &[".env".to_owned()]),
        ["checkout-secrets"]
    );
    assert!(relieved_tools(&tools, &[]).is_empty());
    for locale in [
        Locale::En,
        Locale::De,
        Locale::Es,
        Locale::Ar,
        Locale::Hi,
        Locale::ZhHans,
    ] {
        let text = relief_comment(locale, &["tool:checkout-secrets".to_owned()]);
        assert!(text.contains("`tool:checkout-secrets`"), "{locale:?}");
        assert!(text.ends_with("<!-- gitoodo:auto -->"));
    }
    let answer = in_place_answer(&[".env".to_owned(), "admin.env".to_owned()]);
    assert!(answer.contains("`.env`, `admin.env`") && answer.contains("go on without"));
}

#[test]
fn the_survey_proposes_from_the_copy_and_names_missing_sources() {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path().to_path_buf();
    let clone = repo(dir.path());
    std::fs::write(clone.join(".env"), SECRET).unwrap();
    let entries = [entry("~/gone.env", "")];
    let found = survey(&clone, &home, &entries);
    assert!(found.copy);
    assert_eq!(found.missing, ["~/gone.env"]);
    assert_eq!(found.proposals.len(), 1);
    assert_eq!(found.proposals[0].target, ".env");
    let none = survey(&dir.path().join("absent"), &home, &[]);
    assert!(!none.copy && none.proposals.is_empty());
    let text = serde_json::to_string(&found).unwrap();
    assert!(!text.contains("very-secret"), "paths only");
}
