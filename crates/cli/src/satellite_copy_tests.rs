//! A satellite's copy made from the main host's objects (#965), over an in-memory connection to
//! the real request handler. The forge is a local bare repository; the satellite never sees it.

#![expect(clippy::unwrap_used, reason = "tests")]

use super::{State, handle, make_bundle, prepare_worktree};
use gitoodo_core::dispatcher_rpc::{Prepare, Reply, Request};
use gitoodo_core::satellite_copy::{
    CopyError, MAX_BUNDLE_BYTES, Sent, Source, Target, build, fetch_source, query, transfer,
};
use gitoodo_core::secrets::Token;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use tokio::io::BufReader;

/// An address nothing answers on: the satellite's `origin`, never contacted.
const NO_FORGE: &str = "http://127.0.0.1:9/acme/app.git";

fn git(dir: &Path, args: &[&str]) -> String {
    let out = std::process::Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(["-c", "user.name=t", "-c", "user.email=t@t"])
        .args([
            "-c",
            "commit.gpgsign=false",
            "-c",
            "protocol.file.allow=always",
        ])
        .args(args)
        .output()
        .unwrap();
    assert!(out.status.success(), "git {args:?}: {out:?}");
    String::from_utf8_lossy(&out.stdout).trim().to_owned()
}

/// `len` bytes that do not compress.
fn noise(len: usize, seed: u64) -> Vec<u8> {
    let mut x = seed | 1;
    (0..len)
        .map(|_| {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            x.to_le_bytes()[0]
        })
        .collect()
}

fn commit(work: &Path, file: &str, text: &str) {
    std::fs::write(work.join(file), text).unwrap();
    git(work, &["add", "-A"]);
    git(work, &["commit", "-qm", file]);
}

struct Setup {
    _tmp: tempfile::TempDir,
    work: PathBuf,
    forge: PathBuf,
    main: PathBuf,
    sat: PathBuf,
}

/// A forge (bare) with history on `dev`, the main host's full clone of it and the place of the
/// satellite's copy.
fn setup() -> Setup {
    let tmp = tempfile::tempdir().unwrap();
    let work = tmp.path().join("work");
    std::fs::create_dir_all(&work).unwrap();
    git(&work, &["init", "-q", "-b", "dev"]);
    for i in 0..3 {
        commit(&work, &format!("f{i}.txt"), &format!("v{i}\n").repeat(100));
    }
    std::fs::write(work.join("old.bin"), noise(64 * 1024, 7)).unwrap();
    git(&work, &["add", "-A"]);
    git(&work, &["commit", "-qm", "old"]);
    let forge = tmp.path().join("forge.git");
    let (w, f) = (work.to_str().unwrap(), forge.to_str().unwrap());
    git(tmp.path(), &["clone", "-q", "--bare", w, f]);
    git(&forge, &["config", "uploadpack.allowFilter", "true"]);
    git(&forge, &["config", "uploadpack.allowAnySHA1InWant", "true"]);
    git(&work, &["remote", "add", "origin", f]);
    let main = tmp.path().join("main");
    git(tmp.path(), &["clone", "-q", f, main.to_str().unwrap()]);
    let sat = tmp.path().join("sat/gitoodo/repos/acme/app");
    Setup {
        _tmp: tmp,
        work,
        forge,
        main,
        sat,
    }
}

type Reader = BufReader<tokio::io::ReadHalf<tokio::io::DuplexStream>>;
type Writer = tokio::io::WriteHalf<tokio::io::DuplexStream>;

/// One connection to the satellite's real handler.
fn connect() -> (Reader, Writer) {
    let (ours, theirs) = tokio::io::duplex(256 * 1024);
    tokio::spawn(handle(theirs, Arc::new(State::default())));
    let (read, write) = tokio::io::split(ours);
    (BufReader::new(read), write)
}

async fn send(s: &Setup, branch: &str, on_forge: bool, limit: u64) -> Result<Sent, CopyError> {
    let (mut reader, mut writer) = connect();
    let source = Source {
        clone: &s.main,
        base: "dev",
        branch: Some(branch),
        branch_on_forge: on_forge,
    };
    let target = Target {
        clone: s.sat.display().to_string(),
        origin: Some(NO_FORGE.into()),
    };
    transfer(&mut reader, &mut writer, &source, &target, limit).await
}

fn prepare(s: &Setup, branch: &str, cwd: &Path) -> Result<(), String> {
    let p = Prepare {
        clone: s.sat.display().to_string(),
        base: "dev".into(),
        branch: branch.into(),
        origin: Some(NO_FORGE.into()),
        synced: true,
    };
    prepare_worktree(&p, cwd, "acc/acme/app#1", |_| None)
}

fn head(dir: &Path, rev: &str) -> String {
    git(dir, &["rev-parse", rev])
}

fn nothing_missing(dir: &Path, revs: &[&str]) -> bool {
    let mut args = vec!["rev-list", "--objects", "--missing=print"];
    args.extend(revs);
    !git(dir, &args).lines().any(|l| l.starts_with('?'))
}

#[tokio::test]
async fn the_first_copy_comes_whole_from_the_main_host_without_forge_access() {
    let s = setup();
    // The satellite's `origin` answers nothing: only the main host's objects can make the copy.
    let sent = send(&s, "gitoodo/1-x", false, MAX_BUNDLE_BYTES)
        .await
        .unwrap();
    assert!(sent.bytes > 0 && !sent.incremental);
    assert_eq!(
        head(&s.sat, "refs/remotes/origin/dev"),
        head(&s.main, "refs/remotes/origin/dev")
    );
    assert_eq!(git(&s.sat, &["remote", "get-url", "origin"]), NO_FORGE);
    // Complete history, no promisor: nothing is ever fetched lazily there.
    assert!(nothing_missing(&s.sat, &["--all"]));
    let cwd = s.sat.parent().unwrap().join("wt-1");
    prepare(&s, "gitoodo/1-x", &cwd).unwrap();
    assert_eq!(head(&cwd, "HEAD"), head(&s.main, "refs/remotes/origin/dev"));
    assert!(cwd.join("f2.txt").exists());
    assert!(git(&cwd, &["log", "-p", "--oneline"]).contains("+v0"));
}

#[tokio::test]
async fn later_starts_send_only_what_is_new_and_restarted_workers_get_their_pushed_branch() {
    let s = setup();
    let first = send(&s, "gitoodo/2-y", false, MAX_BUNDLE_BYTES)
        .await
        .unwrap();
    // Nothing new: nothing travels.
    let again = send(&s, "gitoodo/2-y", false, MAX_BUNDLE_BYTES)
        .await
        .unwrap();
    assert_eq!(again.bytes, 0);
    // The base moved on and a worker pushed its branch from another machine.
    commit(&s.work, "new.txt", "new\n");
    git(&s.work, &["push", "-q", "origin", "dev"]);
    git(&s.work, &["checkout", "-q", "-b", "gitoodo/2-y"]);
    commit(&s.work, "work.txt", "pushed work\n");
    git(&s.work, &["push", "-q", "origin", "gitoodo/2-y"]);
    git(
        &s.main,
        &[
            "fetch",
            "-q",
            "origin",
            "+refs/heads/*:refs/remotes/origin/*",
        ],
    );
    let later = send(&s, "gitoodo/2-y", true, MAX_BUNDLE_BYTES)
        .await
        .unwrap();
    assert!(
        later.incremental,
        "the satellite's heads were prerequisites"
    );
    assert!(
        later.bytes > 0 && later.bytes < first.bytes,
        "{later:?} vs {first:?}"
    );
    assert_eq!(
        head(&s.sat, "refs/remotes/origin/dev"),
        head(&s.forge, "refs/heads/dev")
    );
    let cwd = s.sat.parent().unwrap().join("wt-2");
    prepare(&s, "gitoodo/2-y", &cwd).unwrap();
    assert_eq!(head(&cwd, "HEAD"), head(&s.forge, "refs/heads/gitoodo/2-y"));
    assert!(cwd.join("work.txt").exists());
    // A branch the forge dropped no longer lingers as a start point.
    send(&s, "gitoodo/2-y", false, MAX_BUNDLE_BYTES)
        .await
        .unwrap();
    let tracking = git(&s.sat, &["for-each-ref", "refs/remotes/origin/gitoodo"]);
    assert!(tracking.is_empty(), "{tracking}");
}

#[tokio::test]
async fn large_copies_travel_in_chunks_and_a_limit_stops_oversized_ones() {
    let s = setup();
    // About 1.5 MB that does not compress: several chunks.
    std::fs::write(s.work.join("blob.bin"), noise(1_500_000, 42)).unwrap();
    git(&s.work, &["add", "-A"]);
    git(&s.work, &["commit", "-qm", "blob"]);
    git(&s.work, &["push", "-q", "origin", "dev"]);
    git(&s.main, &["fetch", "-q", "origin"]);
    let too_large = send(&s, "gitoodo/3-z", false, 1 << 20).await.unwrap_err();
    assert!(
        matches!(too_large, CopyError::TooLarge { .. }),
        "{too_large}"
    );
    assert!(!s.sat.exists(), "nothing was sent");
    let sent = send(&s, "gitoodo/3-z", false, MAX_BUNDLE_BYTES)
        .await
        .unwrap();
    let chunk = u64::try_from(gitoodo_core::satellite_copy::CHUNK_BYTES).unwrap();
    assert!(sent.bytes > 2 * chunk, "{sent:?}");
    let cwd = s.sat.parent().unwrap().join("wt-3");
    prepare(&s, "gitoodo/3-z", &cwd).unwrap();
    assert_eq!(
        std::fs::metadata(cwd.join("blob.bin")).unwrap().len(),
        1_500_000
    );
    // `build` alone honours the limit too.
    let source = Source {
        clone: &s.main,
        base: "dev",
        branch: Some("gitoodo/3-z"),
        branch_on_forge: false,
    };
    assert!(
        build(
            &source,
            &gitoodo_core::satellite_copy::Have::default(),
            1024
        )
        .is_err()
    );
}

#[tokio::test]
async fn a_damaged_transfer_is_refused_and_leaves_the_copy_alone() {
    use gitoodo_core::service_rpc::{MAX_REPLY, read_message, write_message};
    let s = setup();
    send(&s, "gitoodo/4-a", false, MAX_BUNDLE_BYTES)
        .await
        .unwrap();
    let before = head(&s.sat, "refs/remotes/origin/dev");
    let (mut reader, mut writer) = connect();
    let header = Request::CopyReceive {
        clone: s.sat.display().to_string(),
        origin: None,
        refs: vec![gitoodo_core::satellite_copy::CopyRef {
            name: "refs/remotes/origin/dev".into(),
            sha: "1".repeat(40),
        }],
        remove: vec![],
        size: 4,
        sha256: "0".repeat(64),
    };
    write_message(&mut writer, &header).await.unwrap();
    let chunk = gitoodo_core::satellite_copy::CopyChunk {
        data: "AAAAAA==".into(),
    };
    write_message(&mut writer, &chunk).await.unwrap();
    let reply: Reply = read_message(&mut reader, MAX_REPLY).await.unwrap().unwrap();
    assert!(
        matches!(&reply, Reply::Error { message } if message.starts_with("checkout:")),
        "{reply:?}"
    );
    assert_eq!(head(&s.sat, "refs/remotes/origin/dev"), before);
}

#[tokio::test]
async fn an_older_satellite_is_named_as_outdated() {
    use gitoodo_core::service_rpc::{MAX_REQUEST, read_message, write_message};
    let (ours, theirs) = tokio::io::duplex(64 * 1024);
    // What a build without the copy requests answers: it cannot even read the line.
    let old = tokio::spawn(async move {
        let (read, mut write) = tokio::io::split(theirs);
        let mut reader = BufReader::new(read);
        let line = read_message::<serde_json::Value, _>(&mut reader, MAX_REQUEST).await;
        let cmd = line.unwrap().unwrap()["cmd"].clone();
        let message = format!(
            "bad request: unknown variant `{}`, expected one of `worker`, `park`, `hello`",
            cmd.as_str().unwrap_or_default()
        );
        write_message(&mut write, &Reply::Error { message })
            .await
            .unwrap();
        cmd
    });
    let (read, mut writer) = tokio::io::split(ours);
    let mut reader = BufReader::new(read);
    let err = query(&mut reader, &mut writer, "~/gitoodo/repos/acme/app")
        .await
        .unwrap_err();
    assert_eq!(old.await.unwrap(), "copy_state");
    assert_eq!(err, CopyError::Outdated);
    assert!(err.to_string().contains("update Gitoodo there"));
}

#[tokio::test]
async fn a_partial_main_copy_is_completed_with_the_account_before_it_is_sent() {
    let s = setup();
    let url = format!("file://{}", s.forge.display());
    let root = s.main.parent().unwrap();
    let partial = root.join("partial");
    let args = [
        "clone",
        "-q",
        "--filter=blob:none",
        "--no-checkout",
        &url,
        partial.to_str().unwrap(),
    ];
    git(root, &args);
    git(&s.work, &["checkout", "-q", "-b", "gitoodo/5-b"]);
    commit(&s.work, "b.txt", "b\n");
    git(&s.work, &["push", "-q", "origin", "gitoodo/5-b"]);
    let token = Token::new("satellite-copy-test-token");
    // The askpass helper is never asked over `file://`; any plain program will do.
    let helper = Path::new("/usr/bin/true");
    let login = ("bot", &token, helper);
    let on_forge = fetch_source(&partial, &url, "dev", "gitoodo/5-b", login)
        .await
        .unwrap();
    assert!(on_forge);
    assert!(nothing_missing(
        &partial,
        &["refs/remotes/origin/dev", "refs/remotes/origin/gitoodo/5-b"]
    ));
    let (mut reader, mut writer) = connect();
    let source = Source {
        clone: &partial,
        base: "dev",
        branch: Some("gitoodo/5-b"),
        branch_on_forge: true,
    };
    let target = Target {
        clone: s.sat.display().to_string(),
        origin: Some(NO_FORGE.into()),
    };
    transfer(&mut reader, &mut writer, &source, &target, MAX_BUNDLE_BYTES)
        .await
        .unwrap();
    let cwd = s.sat.parent().unwrap().join("wt-5");
    prepare(&s, "gitoodo/5-b", &cwd).unwrap();
    assert!(cwd.join("b.txt").exists() && cwd.join("f0.txt").exists());
    let config = std::fs::read_to_string(s.sat.join(".git/config")).unwrap();
    assert!(!config.contains("satellite-copy-test-token"));
}

#[tokio::test]
async fn a_copy_made_partial_by_an_older_build_gets_whole_and_then_incremental() {
    let s = setup();
    let url = format!("file://{}", s.forge.display());
    let sat_parent = s.sat.parent().unwrap();
    std::fs::create_dir_all(sat_parent).unwrap();
    let args = [
        "clone",
        "-q",
        "--filter=blob:none",
        "--no-checkout",
        &url,
        s.sat.to_str().unwrap(),
    ];
    git(sat_parent, &args);
    let sent = send(&s, "gitoodo/6-c", false, MAX_BUNDLE_BYTES)
        .await
        .unwrap();
    assert!(!sent.incremental && sent.bytes > 0, "{sent:?}");
    assert!(nothing_missing(&s.sat, &["--all"]));
    assert!(!gitoodo_core::satellite_copy::is_partial(&s.sat));
    git(&s.sat, &["remote", "get-url", "origin"]);
    commit(&s.work, "later.txt", "later\n");
    git(&s.work, &["push", "-q", "origin", "dev"]);
    git(&s.main, &["fetch", "-q", "origin"]);
    let later = send(&s, "gitoodo/6-c", false, MAX_BUNDLE_BYTES)
        .await
        .unwrap();
    assert!(later.incremental);
}

/// The forge's `branch` moves on from `work` (someone pushed, or it was updated onto the base),
/// and the main host fetches it.
fn forge_moves_on(s: &Setup, branch: &str, file: &str) {
    git(&s.work, &["checkout", "-q", branch]);
    commit(&s.work, file, "pushed elsewhere\n");
    git(&s.work, &["push", "-q", "origin", branch]);
    git(
        &s.main,
        &[
            "fetch",
            "-q",
            "origin",
            "+refs/heads/*:refs/remotes/origin/*",
        ],
    );
}

fn forge_head(s: &Setup, branch: &str) -> String {
    head(&s.forge, &format!("refs/heads/{branch}"))
}

#[tokio::test]
async fn a_restarted_worker_starts_at_the_forge_branch_even_if_this_machine_had_another() {
    let s = setup();
    let branch = "gitoodo/7-z";
    git(&s.work, &["checkout", "-q", "-b", branch]);
    forge_moves_on(&s, branch, "first.txt");
    send(&s, branch, true, MAX_BUNDLE_BYTES).await.unwrap();
    let cwd = s.sat.parent().unwrap().join("wt-7");
    prepare(&s, branch, &cwd).unwrap();
    // The earlier run here committed work it never delivered, then its worktree went away.
    commit(&cwd, "lost.txt", "only here\n");
    let undelivered = head(&cwd, "HEAD");
    std::fs::remove_dir_all(&cwd).unwrap();
    // Meanwhile the forge's branch moved on elsewhere.
    forge_moves_on(&s, branch, "second.txt");
    send(&s, branch, true, MAX_BUNDLE_BYTES).await.unwrap();
    prepare(&s, branch, &cwd).unwrap();
    assert_eq!(head(&cwd, "HEAD"), forge_head(&s, branch));
    assert!(cwd.join("second.txt").exists() && !cwd.join("lost.txt").exists());
    // The undelivered commit is kept, not lost.
    let kept = git(
        &s.sat,
        &[
            "for-each-ref",
            "--format=%(objectname)",
            "refs/gitoodo/kept",
        ],
    );
    assert_eq!(kept, undelivered);

    // A worktree kept from the earlier run (clean, only behind) follows the forge too.
    forge_moves_on(&s, branch, "third.txt");
    send(&s, branch, true, MAX_BUNDLE_BYTES).await.unwrap();
    prepare(&s, branch, &cwd).unwrap();
    assert_eq!(head(&cwd, "HEAD"), forge_head(&s, branch));
    assert!(cwd.join("third.txt").exists());

    // Uncommitted work in a kept worktree is never touched.
    std::fs::write(cwd.join("draft.txt"), "draft\n").unwrap();
    forge_moves_on(&s, branch, "fourth.txt");
    send(&s, branch, true, MAX_BUNDLE_BYTES).await.unwrap();
    prepare(&s, branch, &cwd).unwrap();
    assert!(cwd.join("draft.txt").exists() && !cwd.join("fourth.txt").exists());
}

/// The main host's scratch for a delivery: base and worker branch as the forge has them, then
/// the worker's bundle; returns it and whether the delivery holds the forge's branch.
async fn delivery_scratch(s: &Setup, branch: &str, bundle: &[u8]) -> (tempfile::TempDir, bool) {
    let scratch = tempfile::tempdir().unwrap();
    let dir = scratch.path();
    git(dir, &["init", "-q", "--bare"]);
    let forge = s.forge.to_str().unwrap();
    git(
        dir,
        &["fetch", "-q", forge, "+refs/heads/*:refs/remotes/origin/*"],
    );
    let file = dir.join("incoming.bundle");
    std::fs::write(&file, bundle).unwrap();
    let spec = format!("refs/heads/{branch}:refs/heads/{branch}");
    git(dir, &["fetch", "-q", file.to_str().unwrap(), &spec]);
    let fine = crate::worker_cmd::contains_forge_branch(dir, branch)
        .await
        .unwrap();
    (scratch, fine)
}

#[tokio::test]
async fn a_delivery_the_forge_is_ahead_of_is_refused_and_its_commits_reach_the_worker() {
    let s = setup();
    let branch = "gitoodo/8-w";
    send(&s, branch, false, MAX_BUNDLE_BYTES).await.unwrap();
    let cwd = s.sat.parent().unwrap().join("wt-8");
    prepare(&s, branch, &cwd).unwrap();
    commit(&cwd, "mine.txt", "mine\n");
    // Someone pushes the same branch before the worker delivers.
    git(&s.work, &["checkout", "-q", "-b", branch]);
    forge_moves_on(&s, branch, "theirs.txt");
    let theirs = forge_head(&s, branch);

    let bundle = make_bundle(&cwd, branch, "dev").await.unwrap();
    let (scratch, fine) = delivery_scratch(&s, branch, &bundle).await;
    assert!(!fine, "the forge's commit is missing from the delivery");
    assert_eq!(forge_head(&s, branch), theirs);

    // The forge's commits go to the satellite; the worker brings them in and delivers again.
    let (mut reader, mut writer) = connect();
    let source = Source {
        clone: scratch.path(),
        base: "dev",
        branch: Some(branch),
        branch_on_forge: true,
    };
    let target = Target {
        clone: s.sat.display().to_string(),
        origin: None,
    };
    transfer(&mut reader, &mut writer, &source, &target, MAX_BUNDLE_BYTES)
        .await
        .unwrap();
    assert_eq!(head(&cwd, &format!("origin/{branch}")), theirs);
    git(&cwd, &["rebase", "-q", &format!("origin/{branch}")]);
    let bundle = make_bundle(&cwd, branch, "dev").await.unwrap();
    let (_, fine) = delivery_scratch(&s, branch, &bundle).await;
    assert!(fine);
}

/// The main host's local inputs of an issue (`docs/orchestrator/inputs.md`) reach a worker on
/// the satellite: resolved in the main host's working copy, sent over the satellite connection,
/// staged there and placed when the worktree exists, and git sees none of them.
#[tokio::test]
async fn local_inputs_reach_the_worktree_on_the_satellite_and_stay_out_of_git() {
    use gitoodo_core::inputs;
    let s = setup();
    commit(&s.work, ".gitignore", "/.work/\n");
    git(&s.work, &["push", "-q", "origin", "dev"]);
    git(&s.main, &["pull", "-q", "origin", "dev"]);
    let data = s.main.join(".work/research/data");
    std::fs::create_dir_all(data.join("txt")).unwrap();
    std::fs::write(data.join("txt/a.txt"), "transcript\n").unwrap();
    std::fs::write(data.join("meta.tsv"), "id\n").unwrap();
    std::fs::write(data.join(".env"), "TOKEN=x\n").unwrap();
    let id = "c8e27455-7bf0-4287-8538-92e3e986ae52";
    let home = s.main.parent().unwrap().join("home");
    let session = home.join(format!(".claude/projects/-x/{id}.jsonl"));
    std::fs::create_dir_all(session.parent().unwrap()).unwrap();
    std::fs::write(&session, "{}\n").unwrap();
    let body = format!(
        "Data in `.work/research/data/txt/` and `data/meta.tsv`, `.work/research/data/.env`, \
         notes in `~/.claude/projects/-x/{id}.jsonl`."
    );
    let resolved = inputs::resolve(
        &s.main,
        &home,
        &inputs::named(&body),
        inputs::MAX_TOTAL_BYTES,
        &|_| None,
    );
    assert_eq!(resolved.entries.len(), 3, "{:?}", resolved.entries);
    assert_eq!(resolved.secret, [".work/research/data/.env"]);

    let branch = "gitoodo/9-in";
    send(&s, branch, false, MAX_BUNDLE_BYTES).await.unwrap();
    let state = Arc::new(State {
        inputs_root: Some(s.sat.parent().unwrap().join("state")),
        ..State::default()
    });
    let cwd = s.sat.parent().unwrap().join("wt-9");
    let (ours, theirs) = tokio::io::duplex(256 * 1024);
    tokio::spawn(handle(theirs, Arc::clone(&state)));
    let (read, mut writer) = tokio::io::split(ours);
    let mut reader = BufReader::new(read);
    let packed = inputs::archive::pack(&resolved).unwrap();
    inputs::archive::send(
        &mut reader,
        &mut writer,
        &cwd.display().to_string(),
        &packed,
    )
    .await
    .unwrap();
    assert!(!cwd.exists(), "staged until the worktree exists");

    prepare(&s, branch, &cwd).unwrap();
    state.place_inputs(&cwd, "acc/acme/app#9");
    assert_eq!(
        std::fs::read_to_string(cwd.join(".work/research/data/txt/a.txt")).unwrap(),
        "transcript\n"
    );
    assert!(cwd.join(".work/research/data/meta.tsv").is_file());
    assert!(!cwd.join(".work/research/data/.env").exists());
    assert!(
        cwd.join(format!(".gitoodo-inputs/sessions/{id}.jsonl"))
            .is_file()
    );
    assert_eq!(
        git(&cwd, &["status", "--porcelain"]),
        "",
        "git sees no input"
    );
}

/// The repository's checkout files reach a worker on the satellite over the same connection:
/// written privately (`0600`), excluded from git, recorded for the cleanup and gone with it.
#[tokio::test]
async fn checkout_files_reach_the_satellite_privately_and_go_with_its_worktree() {
    use gitoodo_core::{checkout_files, inputs};
    let s = setup();
    let home = s.main.parent().unwrap().join("home");
    let folder = home.join(".config/app/checkout");
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join("admin.env"), "A=1\n").unwrap();
    std::fs::write(folder.join("dart-defines.env"), "B=2\n").unwrap();
    let entries = [checkout_files::CheckoutFile {
        source: "~/.config/app/checkout".into(),
        target: String::new(),
    }];
    let mut resolved = inputs::Resolved::default();
    resolved.add_checkout(checkout_files::resolve(&entries, &home));
    assert_eq!(resolved.checkout, ["admin.env", "dart-defines.env"]);
    assert!(
        inputs::prompt_section(&resolved, "main").contains("`admin.env`, `dart-defines.env`"),
        "the brief names them"
    );

    let branch = "gitoodo/11-co";
    send(&s, branch, false, MAX_BUNDLE_BYTES).await.unwrap();
    let state = Arc::new(State {
        inputs_root: Some(s.sat.parent().unwrap().join("state")),
        ..State::default()
    });
    let cwd = s.sat.parent().unwrap().join("wt-11");
    let (ours, theirs) = tokio::io::duplex(256 * 1024);
    tokio::spawn(handle(theirs, Arc::clone(&state)));
    let (read, mut writer) = tokio::io::split(ours);
    let mut reader = BufReader::new(read);
    let packed = inputs::archive::pack(&resolved).unwrap();
    inputs::archive::send(
        &mut reader,
        &mut writer,
        &cwd.display().to_string(),
        &packed,
    )
    .await
    .unwrap();
    prepare(&s, branch, &cwd).unwrap();
    state.place_inputs(&cwd, "acc/acme/app#11");
    assert_eq!(
        std::fs::read_to_string(cwd.join("admin.env")).unwrap(),
        "A=1\n"
    );
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        let mode = std::fs::metadata(cwd.join("dart-defines.env"))
            .unwrap()
            .permissions()
            .mode();
        assert_eq!(mode & 0o777, 0o600);
    }
    assert_eq!(
        git(&cwd, &["status", "--porcelain"]),
        "",
        "the exclude file keeps them out of git"
    );
    assert_eq!(
        checkout_files::recorded(&cwd),
        ["admin.env", "dart-defines.env"]
    );
    assert!(
        !inputs::checkout_list(&state.inputs_staging(&cwd).unwrap()).exists(),
        "the staging list goes"
    );
    assert_eq!(checkout_files::remove(&cwd), 2);
    assert!(!cwd.join("admin.env").exists());
}

#[tokio::test]
async fn damaged_inputs_are_refused_and_nothing_is_staged() {
    use gitoodo_core::service_rpc::{MAX_REPLY, read_message, write_message};
    let tmp = tempfile::tempdir().unwrap();
    let state = Arc::new(State {
        inputs_root: Some(tmp.path().join("state")),
        ..State::default()
    });
    let (ours, theirs) = tokio::io::duplex(64 * 1024);
    tokio::spawn(handle(theirs, Arc::clone(&state)));
    let (read, mut writer) = tokio::io::split(ours);
    let mut reader = BufReader::new(read);
    let cwd = tmp.path().join("wt");
    let header = Request::InputsReceive {
        cwd: cwd.display().to_string(),
        size: 12,
        sha256: "0".repeat(64),
    };
    write_message(&mut writer, &header).await.unwrap();
    let chunk = gitoodo_core::satellite_copy::CopyChunk {
        data: "AAAAAAAAAAAAAAAA".into(),
    };
    write_message(&mut writer, &chunk).await.unwrap();
    let reply: Reply = read_message(&mut reader, MAX_REPLY).await.unwrap().unwrap();
    assert!(
        matches!(&reply, Reply::Error { message } if message.starts_with("inputs:")),
        "{reply:?}"
    );
    assert!(!state.inputs_staging(&cwd).unwrap().exists());
}

/// Counts what goes out on a connection.
struct Counted<W> {
    inner: W,
    bytes: usize,
}

impl<W: tokio::io::AsyncWrite + Unpin> tokio::io::AsyncWrite for Counted<W> {
    fn poll_write(
        mut self: std::pin::Pin<&mut Self>,
        cx: &mut std::task::Context<'_>,
        buf: &[u8],
    ) -> std::task::Poll<std::io::Result<usize>> {
        let polled = std::pin::Pin::new(&mut self.inner).poll_write(cx, buf);
        if let std::task::Poll::Ready(Ok(n)) = &polled {
            self.bytes += n;
        }
        polled
    }

    fn poll_flush(
        mut self: std::pin::Pin<&mut Self>,
        cx: &mut std::task::Context<'_>,
    ) -> std::task::Poll<std::io::Result<()>> {
        std::pin::Pin::new(&mut self.inner).poll_flush(cx)
    }

    fn poll_shutdown(
        mut self: std::pin::Pin<&mut Self>,
        cx: &mut std::task::Context<'_>,
    ) -> std::task::Poll<std::io::Result<()>> {
        std::pin::Pin::new(&mut self.inner).poll_shutdown(cx)
    }
}

/// #1424: a start whose copy there is up to date (same heads, same address) sends nothing after
/// asking what the copy holds, and the connection goes on with the next request of the start.
/// Another address, or a base that moved on, is sent as before.
#[tokio::test]
async fn an_unchanged_copy_sends_nothing_and_the_connection_goes_on() {
    use gitoodo_core::satellite_copy::deliver;
    let s = setup();
    send(&s, "gitoodo/5-u", false, MAX_BUNDLE_BYTES)
        .await
        .unwrap();
    let source = Source {
        clone: &s.main,
        base: "dev",
        branch: Some("gitoodo/5-u"),
        branch_on_forge: false,
    };
    let target = |origin: &str| Target {
        clone: s.sat.display().to_string(),
        origin: Some(origin.into()),
    };
    let (mut reader, writer) = connect();
    let mut writer = Counted {
        inner: writer,
        bytes: 0,
    };
    let have = query(&mut reader, &mut writer, &s.sat.display().to_string())
        .await
        .unwrap();
    assert_eq!(have.origin.as_deref(), Some(NO_FORGE));
    let asked = writer.bytes;
    let sent = deliver(
        &mut reader,
        &mut writer,
        &source,
        &target(NO_FORGE),
        have,
        MAX_BUNDLE_BYTES,
    )
    .await
    .unwrap();
    assert!(sent.unchanged && sent.bytes == 0, "{sent:?}");
    assert_eq!(writer.bytes, asked, "no request after the question");
    // The next request of the start gets its own answer on the same connection.
    gitoodo_core::service_rpc::write_message(
        &mut writer,
        &Request::Hello {
            version: env!("CARGO_PKG_VERSION").into(),
        },
    )
    .await
    .unwrap();
    let reply: Option<Reply> = gitoodo_core::service_rpc::read_message(&mut reader, 1 << 20)
        .await
        .unwrap();
    assert!(matches!(reply, Some(Reply::Hello { .. })), "{reply:?}");

    // Another address: the copy gets it, without a bundle.
    let moved = "http://127.0.0.1:9/acme/moved.git";
    let have = query(&mut reader, &mut writer, &s.sat.display().to_string())
        .await
        .unwrap();
    let sent = deliver(
        &mut reader,
        &mut writer,
        &source,
        &target(moved),
        have,
        MAX_BUNDLE_BYTES,
    )
    .await
    .unwrap();
    assert!(!sent.unchanged && sent.bytes == 0, "{sent:?}");
    assert_eq!(git(&s.sat, &["remote", "get-url", "origin"]), moved);

    // The base moved on: what is new travels.
    forge_moves_on(&s, "dev", "later.txt");
    let have = query(&mut reader, &mut writer, &s.sat.display().to_string())
        .await
        .unwrap();
    let sent = deliver(
        &mut reader,
        &mut writer,
        &source,
        &target(moved),
        have,
        MAX_BUNDLE_BYTES,
    )
    .await
    .unwrap();
    assert!(!sent.unchanged && sent.bytes > 0, "{sent:?}");
    assert_eq!(
        head(&s.sat, "refs/remotes/origin/dev"),
        head(&s.main, "refs/remotes/origin/dev")
    );
}

/// #1424: after a start the satellite keeps a spare worktree of the clone; the next start takes
/// it instead of checking out every file, on its own new branch at the base the copy now has.
#[tokio::test]
async fn the_next_start_takes_the_spare_worktree_of_the_copy() {
    use gitoodo_core::orchestration::dispatch::worktree::{SPARE_NAME, make_spare};
    let s = setup();
    send(&s, "gitoodo/6-a", false, MAX_BUNDLE_BYTES)
        .await
        .unwrap();
    let root = s.sat.parent().unwrap().join("worktrees");
    let first = root.join("6");
    prepare(&s, "gitoodo/6-a", &first).unwrap();
    let spare = root.join(SPARE_NAME);
    assert!(make_spare(&s.sat, &spare, "dev").unwrap());
    // The base moves on before the next start.
    forge_moves_on(&s, "dev", "later.txt");
    send(&s, "gitoodo/7-b", false, MAX_BUNDLE_BYTES)
        .await
        .unwrap();
    let next = root.join("7");
    prepare(&s, "gitoodo/7-b", &next).unwrap();
    assert!(!spare.exists(), "the spare became the worktree");
    assert_eq!(
        head(&next, "HEAD"),
        head(&s.main, "refs/remotes/origin/dev")
    );
    assert!(next.join("later.txt").exists());
    assert_eq!(
        git(&next, &["symbolic-ref", "HEAD"]),
        "refs/heads/gitoodo/7-b"
    );
    assert!(git(&next, &["status", "--porcelain"]).is_empty());
}
