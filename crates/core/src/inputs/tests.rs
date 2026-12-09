use super::*;
use std::process::Command;

const ID: &str = "c8e27455-7bf0-4287-8538-92e3e986ae52";

fn no_env(_: &str) -> Option<String> {
    None
}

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

fn write(path: &Path, text: &str) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

/// A working copy with an ignored research folder, a tracked file, an untracked note and a
/// credential, plus a home with a session transcript.
fn fixture() -> (tempfile::TempDir, PathBuf, PathBuf) {
    let tmp = tempfile::tempdir().unwrap();
    let copy = tmp.path().join("repo");
    let home = tmp.path().join("home");
    std::fs::create_dir_all(&copy).unwrap();
    git(&copy, &["init", "-q"]);
    write(&copy.join(".gitignore"), "/.work/\n");
    write(&copy.join("README.md"), "tracked\n");
    write(
        &copy.join(".work/research/data/txt/a.txt"),
        "transcript a\n",
    );
    write(
        &copy.join(".work/research/data/txt/b.txt"),
        "transcript b\n",
    );
    write(&copy.join(".work/research/data/meta.tsv"), "id\ttitle\n");
    write(&copy.join(".work/research/data/sel.txt"), "a\n");
    write(&copy.join(".work/research/data/.env"), "TOKEN=x\n");
    write(&copy.join("notes/plan.md"), "untracked note\n");
    git(&copy, &["add", "README.md", ".gitignore"]);
    write(
        &home.join(format!(".claude/projects/-some-folder/{ID}.jsonl")),
        "{\"type\":\"user\"}\n",
    );
    (tmp, copy, home)
}

const BODY: &str = "Transcripts in `.work/research/data/txt/` (metadata in `data/meta.tsv`, \
    `sel.txt`). Findings in the session \
    `~/.claude/projects/-Users-x/c8e27455-7bf0-4287-8538-92E3E986AE52.jsonl`.\n\
    See also `README.md`, `notes/plan.md`, `manual/out.md`, `gitoodo ask` and `../etc/passwd`.\n\
    ```\n`.work/research/hidden.txt`\n```\n";

#[test]
fn the_body_names_paths_in_inline_code_and_sessions_by_id() {
    let found = named(BODY);
    assert_eq!(
        found,
        vec![
            Named::Session(ID.to_owned()),
            Named::Path(".work/research/data/txt".to_owned()),
            Named::Path("data/meta.tsv".to_owned()),
            Named::Path("sel.txt".to_owned()),
            Named::Path("README.md".to_owned()),
            Named::Path("notes/plan.md".to_owned()),
            Named::Path("manual/out.md".to_owned()),
        ]
    );
    assert!(named("`/etc/hosts` `~/x.txt` `https://a.b/c` `*.rs` `.git/config`").is_empty());
}

#[test]
fn resolve_keeps_only_what_git_does_not_carry_and_never_credentials() {
    let (_tmp, copy, home) = fixture();
    let resolved = resolve(&copy, &home, &named(BODY), MAX_TOTAL_BYTES, &no_env);
    let dests: Vec<&str> = resolved.entries.iter().map(|e| e.dest.as_str()).collect();
    assert_eq!(
        dests,
        [
            ".gitoodo-inputs/sessions/c8e27455-7bf0-4287-8538-92e3e986ae52.jsonl",
            ".work/research/data/txt/a.txt",
            ".work/research/data/txt/b.txt",
            ".gitoodo-inputs/files/notes/plan.md",
            ".work/research/data/meta.tsv",
            ".work/research/data/sel.txt",
        ]
    );
    let items: Vec<(&str, &str, Kind)> = resolved
        .items
        .iter()
        .map(|i| (i.named.as_str(), i.dest.as_str(), i.kind))
        .collect();
    assert_eq!(items[0].2, Kind::Session);
    assert_eq!(
        items[1],
        (
            ".work/research/data/txt",
            ".work/research/data/txt/",
            Kind::Folder
        )
    );
    assert_eq!(
        items[3],
        ("data/meta.tsv", ".work/research/data/meta.tsv", Kind::File)
    );
    assert!(!resolved.too_large);
    // The tracked README is in the worktree anyway; `.env` is never sent.
    assert!(
        !dests
            .iter()
            .any(|d| d.contains("README") || d.contains(".env"))
    );
    let section = prompt_section(&resolved, "studio");
    assert!(section.contains("from studio"), "{section}");
    assert!(section.contains("`.work/research/data/txt/`"), "{section}");
    assert!(section.contains("never commit them"), "{section}");
}

#[test]
fn a_named_credential_is_left_out_and_said() {
    let (_tmp, copy, home) = fixture();
    let resolved = resolve(
        &copy,
        &home,
        &named("`.work/research/data/.env`"),
        MAX_TOTAL_BYTES,
        &no_env,
    );
    assert!(resolved.entries.is_empty());
    assert_eq!(resolved.secret, [".work/research/data/.env"]);
    assert!(prompt_section(&resolved, "m").contains("looks like a credential"));
}

#[cfg(unix)]
#[test]
fn a_symlink_out_of_the_repository_is_never_followed() {
    let (tmp, copy, home) = fixture();
    write(&tmp.path().join("outside/secret.txt"), "x");
    std::os::unix::fs::symlink(tmp.path().join("outside"), copy.join("link")).unwrap();
    std::os::unix::fs::symlink(
        tmp.path().join("outside/secret.txt"),
        copy.join(".work/research/data/txt/c.txt"),
    )
    .unwrap();
    let resolved = resolve(
        &copy,
        &home,
        &named("`link/secret.txt` `link` `.work/research/data/txt`"),
        MAX_TOTAL_BYTES,
        &no_env,
    );
    assert!(
        resolved
            .entries
            .iter()
            .all(|e| !e.dest.contains("secret") && !e.dest.ends_with("c.txt")),
        "{:?}",
        resolved.entries
    );
}

#[test]
fn over_the_limit_the_set_is_too_large() {
    let (_tmp, copy, home) = fixture();
    let resolved = resolve(&copy, &home, &named(BODY), 20, &no_env);
    assert!(resolved.too_large);
    assert!(resolved.total <= 20);
}

#[test]
fn codex_transcripts_are_found_by_id_too() {
    let tmp = tempfile::tempdir().unwrap();
    let file = tmp.path().join(format!(
        ".codex/sessions/2026/11/19/rollout-2026-11-19T10-00-00-{ID}.jsonl"
    ));
    write(&file, "{}\n");
    assert_eq!(session_file(tmp.path(), ID, &no_env), Some(file));
    assert_eq!(
        session_file(tmp.path(), "00000000-0000-0000-0000-000000000000", &no_env),
        None
    );
}

#[test]
fn placing_copies_into_the_worktree_and_ignores_the_inputs_folder() {
    let (tmp, copy, home) = fixture();
    let resolved = resolve(&copy, &home, &named(BODY), MAX_TOTAL_BYTES, &no_env);
    let worktree = tmp.path().join("wt");
    write(&worktree.join(".work/research/data/sel.txt"), "kept\n");
    let copied = place(&resolved, &worktree).unwrap();
    assert_eq!(copied, 5, "an existing file stays");
    assert_eq!(
        std::fs::read_to_string(worktree.join(".work/research/data/sel.txt")).unwrap(),
        "kept\n"
    );
    assert_eq!(
        std::fs::read_to_string(worktree.join(".gitoodo-inputs/.gitignore")).unwrap(),
        "*\n"
    );
    assert!(
        worktree
            .join(format!(".gitoodo-inputs/sessions/{ID}.jsonl"))
            .is_file()
    );
}

#[test]
fn an_archive_round_trip_stages_and_places_every_file() {
    let (tmp, copy, home) = fixture();
    let resolved = resolve(&copy, &home, &named(BODY), MAX_TOTAL_BYTES, &no_env);
    let packed = archive::pack(&resolved).unwrap();
    let staging = staging_dir(&tmp.path().join("state"), &tmp.path().join("wt"));
    assert_eq!(archive::unpack(packed.file.path(), &staging).unwrap(), 6);
    let worktree = tmp.path().join("wt");
    assert_eq!(place_staged(&staging, &worktree).unwrap(), 6);
    assert!(!staging.exists());
    assert_eq!(
        std::fs::read_to_string(worktree.join(".work/research/data/txt/b.txt")).unwrap(),
        "transcript b\n"
    );
    assert_eq!(
        std::fs::read_to_string(worktree.join(".gitoodo-inputs/files/notes/plan.md")).unwrap(),
        "untracked note\n"
    );
}

#[test]
fn an_archive_with_a_path_out_of_the_worktree_is_refused() {
    let tmp = tempfile::tempdir().unwrap();
    for dest in ["../escape", "/abs", "a/.git/hooks/x", "C:/x", "a//b", ""] {
        let manifest =
            serde_json::to_vec(&serde_json::json!([{ "dest": dest, "size": 1 }])).unwrap();
        let mut bytes = (manifest.len() as u64).to_be_bytes().to_vec();
        bytes.extend(&manifest);
        bytes.push(b'x');
        let file = tmp.path().join("a.bin");
        std::fs::write(&file, bytes).unwrap();
        let err = archive::unpack(&file, &tmp.path().join("staging")).unwrap_err();
        assert!(err.contains("refused path"), "{dest}: {err}");
    }
    // Sizes that do not add up.
    let manifest = serde_json::to_vec(&serde_json::json!([{ "dest": "a", "size": 5 }])).unwrap();
    let mut bytes = (manifest.len() as u64).to_be_bytes().to_vec();
    bytes.extend(&manifest);
    bytes.push(b'x');
    let file = tmp.path().join("b.bin");
    std::fs::write(&file, bytes).unwrap();
    assert!(archive::unpack(&file, &tmp.path().join("staging")).is_err());
}

#[test]
fn a_fetch_or_hand_back_names_paths_and_transcripts_only() {
    assert_eq!(
        requested("./.work/data/"),
        Some(Named::Path(".work/data".into()))
    );
    assert_eq!(
        requested(&format!("~/.claude/projects/x/{ID}.jsonl")),
        Some(Named::Session(ID.into()))
    );
    for bad in ["/etc/passwd", "../x", "a`b", "", "youtube-research-data"] {
        assert_eq!(requested(bad), None, "{bad}");
    }
    assert_eq!(
        parse_data(&format!(".work/data/txt/, {ID}.jsonl .work/data/txt")).unwrap(),
        [".work/data/txt".to_owned(), format!("{ID}.jsonl")]
    );
    assert!(parse_data("youtube-research-data").is_err());
    assert!(parse_data(" , ").is_err());
}

#[test]
fn the_repository_list_adds_files_and_a_credential_only_by_its_exact_path() {
    let (_tmp, copy, home) = fixture();
    let folder = |listed: &[&str]| {
        let listed: Vec<String> = listed.iter().map(|s| (*s).to_owned()).collect();
        resolve_listed(&copy, &home, &[], &listed, u64::MAX, &no_env)
    };
    // The folder alone leaves the credential out, as for an issue.
    let found = folder(&[".work/research/data", "notes"]);
    let dests: Vec<&str> = found.entries.iter().map(|e| e.dest.as_str()).collect();
    assert!(dests.contains(&".work/research/data/meta.tsv"), "{dests:?}");
    assert!(
        dests.contains(&".gitoodo-inputs/files/notes/plan.md"),
        "{dests:?}"
    );
    assert_eq!(found.secret, [".work/research/data/.env"]);
    // Its exact path in the list takes it.
    let found = folder(&[".work/research/data", ".work/research/data/.env"]);
    assert!(found.secret.is_empty());
    assert!(
        found
            .entries
            .iter()
            .any(|e| e.dest == ".work/research/data/.env")
    );
    // What the issue names and the list share counts once.
    let both = resolve_listed(
        &copy,
        &home,
        &named(BODY),
        &["notes/plan.md".to_owned()],
        u64::MAX,
        &no_env,
    );
    assert_eq!(
        both.entries.len(),
        resolve(&copy, &home, &named(BODY), u64::MAX, &no_env)
            .entries
            .len()
    );
    assert_eq!(
        normalize_repo_files(&["./fixtures/".into(), "fixtures".into()]).unwrap(),
        ["fixtures"]
    );
    assert!(normalize_repo_files(&[format!("~/.claude/projects/x/{ID}.jsonl")]).is_err());
}

#[test]
fn listed_files_missing_from_the_copy_are_named() {
    let (_tmp, copy, _home) = fixture();
    let listed = [
        ".work/research/data/txt".to_owned(),
        "missing/file.txt".to_owned(),
        "Test".to_owned(),
    ];
    assert_eq!(
        missing_repo_files(&copy, &listed),
        ["missing/file.txt", "Test"]
    );
    assert!(missing_repo_files(&copy, &[]).is_empty());
}

#[test]
fn a_fetch_says_why_nothing_comes() {
    let (_tmp, copy, home) = fixture();
    let found = |asked: &str, limit| {
        let resolved = resolve(&copy, &home, &[requested(asked).unwrap()], limit, &no_env);
        fetchable(&resolved, asked).map(|()| fetched(&resolved))
    };
    let ok = found(".work/research/data/txt", MAX_TOTAL_BYTES).unwrap();
    assert!(ok.contains("`.work/research/data/txt/` (2 files"), "{ok}");
    assert!(
        found(".work/research/data/.env", MAX_TOTAL_BYTES)
            .unwrap_err()
            .contains("credential")
    );
    assert!(
        found("missing/file.txt", MAX_TOTAL_BYTES)
            .unwrap_err()
            .contains("not on the main machine either")
    );
    assert!(
        found(".work/research/data/txt", 5)
            .unwrap_err()
            .contains("needs --data")
    );
}

#[test]
fn nothing_named_gives_no_section() {
    assert!(prompt_section(&Resolved::default(), "m").is_empty());
}

#[test]
fn a_log_file_of_gitoodo_is_named_by_its_file_name_only() {
    assert_eq!(
        requested("log:dispatcher.jsonl"),
        Some(Named::Log("dispatcher.jsonl".into()))
    );
    assert_eq!(
        requested("log:dispatcher"),
        Some(Named::Log("dispatcher.jsonl".into()))
    );
    for good in [
        "classifier-1134.jsonl",
        "dispatcher.jsonl.2",
        "gitoodo.log",
        "gitoodo.log.1",
    ] {
        assert_eq!(log_name(good).as_deref(), Some(good), "{good}");
    }
    for bad in [
        "log:",
        "log:../dispatcher.jsonl",
        "log:/etc/passwd",
        "log:sub/dispatcher.jsonl",
        "log:dispatcher.jsonl.lock",
        "log:dispatcher.stderr",
        "log:.jsonl",
        "log:settings.json",
        "log:*.jsonl",
    ] {
        assert_eq!(requested(bad), None, "{bad}");
    }
    assert_eq!(
        parse_data("log:dispatcher.jsonl, .work/data log:dispatcher").unwrap(),
        ["log:dispatcher.jsonl".to_owned(), ".work/data".to_owned()]
    );
    let refused = parse_data("/var/log/x/dispatcher.jsonl").unwrap_err();
    assert!(refused.contains("log:dispatcher.jsonl"), "{refused}");
    // An issue body names it in inline code as well.
    assert_eq!(
        named("Read `log:dispatcher.jsonl` and `log:../x`."),
        [Named::Log("dispatcher.jsonl".into())]
    );
}

#[test]
fn a_named_log_comes_with_its_older_generations_oldest_first() {
    let (tmp, copy, home) = fixture();
    let logs = tmp.path().join("logs");
    for (name, text) in [
        ("dispatcher.jsonl", "now\n"),
        ("dispatcher.jsonl.1", "before\n"),
        ("dispatcher.jsonl.2", "earliest\n"),
        ("dispatcher.jsonl.lock", ""),
        ("classifier-7.jsonl", "other\n"),
    ] {
        write(&logs.join(name), text);
    }
    let dir = logs.to_string_lossy().into_owned();
    let env = move |key: &str| (key == crate::paths::LOG_DIR_ENV).then(|| dir.clone());
    let found = resolve(
        &copy,
        &home,
        &[requested("log:dispatcher.jsonl").unwrap()],
        MAX_TOTAL_BYTES,
        &env,
    );
    let dests: Vec<&str> = found.entries.iter().map(|e| e.dest.as_str()).collect();
    assert_eq!(
        dests,
        [
            ".gitoodo-inputs/logs/dispatcher.jsonl.2",
            ".gitoodo-inputs/logs/dispatcher.jsonl.1",
            ".gitoodo-inputs/logs/dispatcher.jsonl",
        ]
    );
    assert_eq!(found.items.len(), 1);
    assert_eq!(found.items[0].named, "log:dispatcher.jsonl");
    assert_eq!(found.items[0].files, 3);
    assert!(prompt_section(&found, "main").contains("2 older generations"));
    // A rotated generation by its name is that file alone; a missing log is nothing.
    let one = resolve(
        &copy,
        &home,
        &[requested("log:dispatcher.jsonl.1").unwrap()],
        MAX_TOTAL_BYTES,
        &env,
    );
    assert_eq!(one.entries.len(), 1);
    let none = resolve(
        &copy,
        &home,
        &[requested("log:satellite.jsonl").unwrap()],
        MAX_TOTAL_BYTES,
        &env,
    );
    assert!(fetchable(&none, "log:satellite.jsonl").is_err());
    // Placed in the worktree below the folder that ignores itself.
    let worktree = tmp.path().join("wt");
    std::fs::create_dir_all(&worktree).unwrap();
    place(&found, &worktree).unwrap();
    assert_eq!(
        std::fs::read_to_string(worktree.join(".gitoodo-inputs/logs/dispatcher.jsonl.2")).unwrap(),
        "earliest\n"
    );
}

#[test]
fn a_hand_back_names_a_file_in_the_home_folder_of_the_main_machine() {
    // A worker on a worker machine lacks a file outside the repository: the hand-back names it,
    // so the issue goes to the main machine, where it is.
    assert_eq!(
        parse_data("~/.claude/infrastructure/test-dispatch/wp_dispatch.py").unwrap(),
        ["~/.claude/infrastructure/test-dispatch/wp_dispatch.py".to_owned()]
    );
    assert_eq!(
        parse_data("~/tools/dispatch/, .work/data").unwrap(),
        ["~/tools/dispatch".to_owned(), ".work/data".to_owned()]
    );
    for bad in [
        "~/",
        "~/../etc/passwd",
        "~/a/../../b",
        "~/*.py",
        "~other/x",
        "/etc/passwd",
    ] {
        let refused = parse_data(bad).unwrap_err();
        assert!(refused.contains("~/path"), "{bad}: {refused}");
    }
    // Fetching stays inside the repository: a home path is never copied.
    assert_eq!(requested("~/.claude/infrastructure/x.py"), None);
}

/// A working copy that keeps `CLAUDE.md` and `CLAUDE.local.md` only locally, tracks `AGENTS.md`
/// and has an untracked `GEMINI.md` it does not ignore.
fn local_rules() -> (tempfile::TempDir, PathBuf) {
    let tmp = tempfile::tempdir().unwrap();
    let copy = tmp.path().join("repo");
    std::fs::create_dir_all(&copy).unwrap();
    git(&copy, &["init", "-q"]);
    write(
        &copy.join(".gitignore"),
        "CLAUDE.md\nCLAUDE.local.md\nAGENTS.md\n",
    );
    write(&copy.join("AGENTS.md"), "tracked rules\n");
    write(&copy.join("CLAUDE.md"), "local rules v2\n");
    write(&copy.join("CLAUDE.local.md"), "private rules\n");
    write(&copy.join("GEMINI.md"), "untracked, not ignored\n");
    git(&copy, &["add", ".gitignore"]);
    git(&copy, &["add", "-f", "AGENTS.md"]);
    (tmp, copy)
}

#[test]
fn context_files_the_repository_ignores_reach_every_worktree_in_place() {
    let (tmp, copy) = local_rules();
    let context = ignored_context_files(&copy);
    assert_eq!(context, ["CLAUDE.md", "CLAUDE.local.md"]);
    let resolved = resolve_listed(&copy, tmp.path(), &[], &context, MAX_TOTAL_BYTES, &no_env);
    let dests: Vec<&str> = resolved.entries.iter().map(|e| e.dest.as_str()).collect();
    assert_eq!(dests, ["CLAUDE.md", "CLAUDE.local.md"]);

    // A resumed worktree on this machine holds an older copy and a file it tracks itself.
    let worktree = tmp.path().join("wt");
    std::fs::create_dir_all(&worktree).unwrap();
    git(&worktree, &["init", "-q"]);
    write(&worktree.join("CLAUDE.md"), "local rules v1\n");
    write(&worktree.join("CLAUDE.local.md"), "its own rules\n");
    git(&worktree, &["add", "CLAUDE.local.md"]);
    assert_eq!(place(&resolved, &worktree).unwrap(), 1);
    assert_eq!(
        std::fs::read_to_string(worktree.join("CLAUDE.md")).unwrap(),
        "local rules v2\n",
        "the main host's current rules replace the older copy"
    );
    assert_eq!(
        std::fs::read_to_string(worktree.join("CLAUDE.local.md")).unwrap(),
        "its own rules\n",
        "a file the worktree tracks is never touched"
    );
    assert!(!worktree.join(FOLDER).exists());
}

#[test]
fn a_worker_machine_gets_the_current_context_files_too() {
    let (tmp, copy) = local_rules();
    let context = ignored_context_files(&copy);
    let resolved = resolve_listed(&copy, tmp.path(), &[], &context, MAX_TOTAL_BYTES, &no_env);
    let packed = archive::pack(&resolved).unwrap();
    let worktree = tmp.path().join("wt");
    std::fs::create_dir_all(&worktree).unwrap();
    git(&worktree, &["init", "-q"]);
    write(&worktree.join("CLAUDE.md"), "local rules v1\n");
    let staging = staging_dir(&tmp.path().join("state"), &worktree);
    archive::unpack(packed.file.path(), &staging).unwrap();
    assert_eq!(place_staged(&staging, &worktree).unwrap(), 2);
    assert_eq!(
        std::fs::read_to_string(worktree.join("CLAUDE.md")).unwrap(),
        "local rules v2\n"
    );
    assert_eq!(
        std::fs::read_to_string(worktree.join("CLAUDE.local.md")).unwrap(),
        "private rules\n"
    );
    let status = Command::new("git")
        .arg("-C")
        .arg(&copy)
        .args(["status", "--porcelain", "--ignored=no"])
        .output()
        .unwrap();
    assert!(!String::from_utf8_lossy(&status.stdout).contains("CLAUDE"));
}

/// #2542: a local secrets file kept outside the copy and linked into it, as a repository that
/// releases its exact path for every worker: followed to the plain file, taken by a fetch too
/// (without the other listed files), and placed only readable for the user on a worker machine.
/// Unreleased, the worker is told it is a link and how to have it released.
#[cfg(unix)]
#[test]
fn a_released_link_to_a_local_secrets_file_reaches_the_worker() {
    use std::os::unix::fs::PermissionsExt as _;
    let (tmp, copy, home) = fixture();
    write(&copy.join(".gitignore"), "/.work/\nlocal-secrets.env\n");
    let target = tmp.path().join("config/local-secrets.env");
    write(&target, "HA_TOKEN=x\n");
    std::fs::set_permissions(&target, std::fs::Permissions::from_mode(0o600)).unwrap();
    std::os::unix::fs::symlink(&target, copy.join("local-secrets.env")).unwrap();
    let asked = "local-secrets.env";
    let fetch = |listed: &[String]| {
        resolve_released(
            &copy,
            &home,
            &[requested(asked).unwrap()],
            listed,
            MAX_TOTAL_BYTES,
            &no_env,
        )
    };

    let refused = fetch(&[]);
    assert_eq!(refused.linked, [asked]);
    assert_eq!(refusal_code(&refused), Some("link"));
    let why = fetchable(&refused, asked).unwrap_err();
    assert!(
        why.contains("as a link") && why.contains("Files for every worker"),
        "{why}"
    );

    let listed = vec![asked.to_owned(), "notes/plan.md".to_owned()];
    let taken = fetch(&listed);
    assert_eq!(refusal_code(&taken), None);
    let dests: Vec<&str> = taken.entries.iter().map(|e| e.dest.as_str()).collect();
    assert_eq!(dests, [asked], "only what was asked");
    assert!(missing_repo_files(&copy, &listed).is_empty());

    let at_start = resolve_listed(&copy, &home, &[], &listed, MAX_TOTAL_BYTES, &no_env);
    let packed = archive::pack(&at_start).unwrap();
    let staging = staging_dir(&tmp.path().join("state"), &tmp.path().join("wt"));
    archive::unpack(packed.file.path(), &staging).unwrap();
    let worktree = tmp.path().join("wt");
    place_staged(&staging, &worktree).unwrap();
    let placed = worktree.join(asked);
    assert_eq!(std::fs::read_to_string(&placed).unwrap(), "HA_TOKEN=x\n");
    let meta = std::fs::symlink_metadata(&placed).unwrap();
    assert!(meta.is_file(), "a copy, no link");
    assert_eq!(meta.permissions().mode() & 0o777, 0o600);

    // A released link into an SSH folder or to a folder is still never followed.
    write(&tmp.path().join(".ssh/id_ed25519"), "key");
    std::os::unix::fs::symlink(tmp.path().join(".ssh/id_ed25519"), copy.join("deploy.txt"))
        .unwrap();
    let ssh = resolve_released(
        &copy,
        &home,
        &[requested("deploy.txt").unwrap()],
        &["deploy.txt".into()],
        MAX_TOTAL_BYTES,
        &no_env,
    );
    assert!(ssh.entries.is_empty());
    // A dangling released link is missing in the settings.
    std::os::unix::fs::symlink(tmp.path().join("gone"), copy.join("gone.env")).unwrap();
    assert_eq!(
        missing_repo_files(&copy, &["gone.env".into()]),
        ["gone.env"]
    );
}

/// #2542: an ignored local file with a tracked template is suggested for every worker, a link to
/// a file too; not one already listed, tracked, missing or not ignored.
#[test]
fn an_ignored_file_with_a_tracked_template_is_suggested() {
    let (tmp, copy, _home) = fixture();
    write(
        &copy.join(".gitignore"),
        "/.work/\n*.env\nconfig/local.yml\n",
    );
    write(&copy.join("ha/local-secrets.env.example"), "HA_TOKEN=\n");
    write(&copy.join("config/local.yml.sample"), "a: 1\n");
    write(&copy.join("config/local.yml"), "a: 2\n");
    write(&copy.join("absent.env.example"), "X=\n");
    write(&copy.join("plain.txt.example"), "x\n");
    write(&copy.join("plain.txt"), "not ignored\n");
    git(
        &copy,
        &[
            "add",
            "-f",
            "ha/local-secrets.env.example",
            "config/local.yml.sample",
            "absent.env.example",
            "plain.txt.example",
            ".gitignore",
        ],
    );
    let target = tmp.path().join("elsewhere/local-secrets.env");
    write(&target, "HA_TOKEN=x\n");
    let path = copy.join("ha/local-secrets.env");
    if !link(&target, &path) || windows_blocks_link(&path) {
        return;
    }
    assert_eq!(
        suggested_repo_files(&copy, &[]),
        ["config/local.yml", "ha/local-secrets.env"]
    );
    assert_eq!(
        suggested_repo_files(&copy, &["config/local.yml".into()]),
        ["ha/local-secrets.env"]
    );
}

/// A symlink `link` to `target` (taken as written, relative to the link's folder), or `false`
/// where this system cannot make one (Windows without the right to make symlinks).
fn link(target: &Path, link: &Path) -> bool {
    #[cfg(unix)]
    let made = std::os::unix::fs::symlink(target, link);
    #[cfg(windows)]
    let made = std::os::windows::fs::symlink_file(target, link);
    match made {
        Ok(()) => true,
        Err(e) if cfg!(windows) => {
            eprintln!("skipped: no symlink on this system ({e})");
            false
        }
        Err(e) => panic!("symlink: {e}"),
    }
}

/// Windows may create a symlink successfully but refuse to follow it (ERROR_UNTRUSTED_MOUNT_POINT).
fn windows_blocks_link(path: &Path) -> bool {
    cfg!(windows) && std::fs::metadata(path).is_err_and(|e| e.raw_os_error() == Some(448))
}

fn expected_context_with_agents_link(copy: &Path) -> &'static [&'static str] {
    if windows_blocks_link(&copy.join("AGENTS.md")) {
        eprintln!("checking that AGENTS.md is excluded (Windows error 448)");
        &["CLAUDE.md"]
    } else {
        &["AGENTS.md", "CLAUDE.md"]
    }
}

/// A working copy that ignores every context file and keeps `CLAUDE.md` as a plain file.
fn linked_rules() -> (tempfile::TempDir, PathBuf) {
    let tmp = tempfile::tempdir().unwrap();
    let copy = tmp.path().join("repo");
    std::fs::create_dir_all(&copy).unwrap();
    git(&copy, &["init", "-q"]);
    write(
        &copy.join(".gitignore"),
        "AGENTS.md\nCLAUDE.md\nCLAUDE.local.md\nGEMINI.md\n",
    );
    write(&copy.join("CLAUDE.md"), "local rules\n");
    git(&copy, &["add", ".gitignore"]);
    (tmp, copy)
}

/// #2544: `AGENTS.md -> CLAUDE.md`, both ignored: every worker, here and on a worker machine,
/// gets both as plain files with the content of `CLAUDE.md` when the link can be followed.
#[test]
fn a_context_file_linked_to_another_reaches_the_worker_with_its_content() {
    let (tmp, copy) = linked_rules();
    if !link(Path::new("CLAUDE.md"), &copy.join("AGENTS.md")) {
        return;
    }
    let expected = expected_context_with_agents_link(&copy);
    let context = ignored_context_files(&copy);
    assert_eq!(context, expected);
    let resolved = resolve_listed(&copy, tmp.path(), &[], &context, MAX_TOTAL_BYTES, &no_env);
    let dests: Vec<&str> = resolved.entries.iter().map(|e| e.dest.as_str()).collect();
    assert_eq!(dests, expected);
    let plain = |worktree: &Path| {
        for name in ["AGENTS.md", "CLAUDE.md"] {
            let at = worktree.join(name);
            if !expected.contains(&name) {
                assert_eq!(
                    std::fs::symlink_metadata(&at).unwrap_err().kind(),
                    std::io::ErrorKind::NotFound
                );
                continue;
            }
            assert!(
                std::fs::symlink_metadata(&at).unwrap().is_file(),
                "{name} is a copy"
            );
            assert_eq!(std::fs::read_to_string(&at).unwrap(), "local rules\n");
        }
    };

    let here = tmp.path().join("here");
    std::fs::create_dir_all(&here).unwrap();
    git(&here, &["init", "-q"]);
    assert_eq!(place(&resolved, &here).unwrap(), expected.len());
    plain(&here);

    let packed = archive::pack(&resolved).unwrap();
    let there = tmp.path().join("there");
    std::fs::create_dir_all(&there).unwrap();
    git(&there, &["init", "-q"]);
    let staging = staging_dir(&tmp.path().join("state"), &there);
    archive::unpack(packed.file.path(), &staging).unwrap();
    assert_eq!(place_staged(&staging, &there).unwrap(), expected.len());
    plain(&there);
}

/// #2544: a context file linked out of the folder, to a file that is no context file, along a
/// chain or to nothing stays left out; a traversable absolute link into the same folder counts.
#[test]
fn other_links_between_context_files_stay_left_out() {
    let (tmp, copy) = linked_rules();
    write(&copy.join("notes.md"), "notes\n");
    if !link(Path::new("notes.md"), &copy.join("CLAUDE.local.md")) {
        return;
    }
    assert!(link(Path::new("CLAUDE.md"), &copy.join("AGENTS.md")));
    // A chain: GEMINI.md -> AGENTS.md -> CLAUDE.md.
    assert!(link(Path::new("AGENTS.md"), &copy.join("GEMINI.md")));
    assert_eq!(
        ignored_context_files(&copy),
        expected_context_with_agents_link(&copy)
    );

    for name in ["AGENTS.md", "GEMINI.md", "CLAUDE.local.md"] {
        std::fs::remove_file(copy.join(name)).unwrap();
    }
    write(&tmp.path().join("other/CLAUDE.md"), "elsewhere\n");
    let outside: PathBuf = ["..", "other", "CLAUDE.md"].iter().collect();
    assert!(link(&outside, &copy.join("AGENTS.md")));
    // Dangling: CLAUDE.local.md does not exist.
    assert!(link(Path::new("CLAUDE.local.md"), &copy.join("GEMINI.md")));
    assert_eq!(ignored_context_files(&copy), ["CLAUDE.md"]);

    std::fs::remove_file(copy.join("AGENTS.md")).unwrap();
    assert!(link(&copy.join("CLAUDE.md"), &copy.join("AGENTS.md")));
    assert_eq!(
        ignored_context_files(&copy),
        expected_context_with_agents_link(&copy)
    );
}

/// #2547: the reference file `AGENTS.md` (`@CLAUDE.md`, where Windows makes no symlink), both
/// ignored: every worker, here and on a worker machine, gets both with the content of `CLAUDE.md`.
#[test]
fn a_reference_file_reaches_the_worker_with_its_source() {
    let (tmp, copy) = linked_rules();
    write(&copy.join("AGENTS.md"), &reference_text("CLAUDE.md"));
    assert_eq!(
        context_reference(&copy, "AGENTS.md").as_deref(),
        Some("CLAUDE.md")
    );
    let context = ignored_context_files(&copy);
    assert_eq!(context, ["AGENTS.md", "CLAUDE.md"]);
    let resolved = resolve_listed(&copy, tmp.path(), &[], &context, MAX_TOTAL_BYTES, &no_env);
    let dests: Vec<&str> = resolved.entries.iter().map(|e| e.dest.as_str()).collect();
    assert_eq!(dests, ["AGENTS.md", "CLAUDE.md"]);
    let rules = |worktree: &Path| {
        for name in ["AGENTS.md", "CLAUDE.md"] {
            assert_eq!(
                std::fs::read_to_string(worktree.join(name)).unwrap(),
                "local rules\n",
                "{name}"
            );
        }
    };
    let here = tmp.path().join("here");
    std::fs::create_dir_all(&here).unwrap();
    git(&here, &["init", "-q"]);
    assert_eq!(place(&resolved, &here).unwrap(), 2);
    rules(&here);

    let packed = archive::pack(&resolved).unwrap();
    let there = tmp.path().join("there");
    std::fs::create_dir_all(&there).unwrap();
    git(&there, &["init", "-q"]);
    let staging = staging_dir(&tmp.path().join("state"), &there);
    archive::unpack(packed.file.path(), &staging).unwrap();
    assert_eq!(place_staged(&staging, &there).unwrap(), 2);
    rules(&there);
}

/// #2547: only a short file naming another plain context file of the folder is a reference: not
/// one naming itself, a missing file, a file that is no context file, a reference (a chain) or a
/// file with more text.
#[test]
fn only_a_plain_reference_counts() {
    let (_tmp, copy) = linked_rules();
    let cases = [
        ("@AGENTS.md\n", None),
        ("@GEMINI.md\n", None),
        ("@notes.md\n", None),
        ("@CLAUDE.md\nand more rules\n", None),
        ("  @CLAUDE.md  \r\n", Some("CLAUDE.md")),
    ];
    write(&copy.join("notes.md"), "notes\n");
    for (text, want) in cases {
        write(&copy.join("AGENTS.md"), text);
        assert_eq!(
            context_reference(&copy, "AGENTS.md").as_deref(),
            want,
            "{text:?}"
        );
    }
    // A chain: GEMINI.md -> AGENTS.md -> CLAUDE.md.
    write(&copy.join("GEMINI.md"), "@AGENTS.md\n");
    assert_eq!(context_reference(&copy, "GEMINI.md"), None);
    write(&copy.join("CLAUDE.md"), &"x".repeat(300));
    write(
        &copy.join("AGENTS.md"),
        &format!("@CLAUDE.md\n{}", " ".repeat(300)),
    );
    assert_eq!(context_reference(&copy, "AGENTS.md"), None);
}

#[test]
fn checkout_files_join_the_inputs_privately_and_add_one_line_to_the_brief() {
    let (_dir, copy, _home) = fixture();
    let source = copy.parent().unwrap().join("secrets");
    std::fs::create_dir_all(&source).unwrap();
    write(&source.join("admin.env"), "A=1\n");
    let provision = crate::checkout_files::resolve(
        &[crate::checkout_files::CheckoutFile {
            source: source.display().to_string(),
            target: String::new(),
        }],
        &source,
    );
    let mut resolved = Resolved::default();
    assert!(
        prompt_section(&resolved, "m").is_empty(),
        "nothing without them"
    );
    resolved.add_checkout(provision);
    assert!(!resolved.is_empty() && !resolved.has_inputs());
    let section = prompt_section(&resolved, "m");
    assert!(
        section.starts_with("Checkout files: ") && !section.contains('\n'),
        "{section}"
    );
    assert!(section.contains("`admin.env`"));

    let worktree = copy.parent().unwrap().join("wt");
    git(
        &copy,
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
    git(
        &copy,
        &[
            "worktree",
            "add",
            "-q",
            "-b",
            "wt",
            &worktree.to_string_lossy(),
        ],
    );
    assert_eq!(place(&resolved, &worktree).unwrap(), 1);
    assert_eq!(
        crate::checkout_files::recorded(&worktree),
        ["admin.env"],
        "placed as a checkout file, not as an input"
    );
    let status = Command::new("git")
        .arg("-C")
        .arg(&worktree)
        .args(["status", "--porcelain"])
        .output()
        .unwrap();
    assert!(status.stdout.is_empty(), "excluded from git");
}

#[cfg(unix)]
#[test]
fn the_opened_context_directory_stops_matching_when_its_name_is_reused() {
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("checkout");
    std::fs::create_dir(&path).unwrap();
    let opened = LocalContextDirectory::open(path.clone()).unwrap();
    assert!(opened.still_at_path());

    std::fs::rename(&path, temp.path().join("moved")).unwrap();
    std::fs::create_dir(&path).unwrap();
    assert!(!opened.still_at_path());
}
