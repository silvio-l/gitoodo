//! A worker machine's copy of a repository, made from the main host's objects (#965).
//!
//! A satellite needs no forge access of its own: the main host fetches with the connected
//! account (as for its own workers, [`crate::worker_pr::fetch_base`]) and sends what the
//! satellite's copy lacks as a git bundle over the existing satellite connection.
//!
//! 1. [`Request::CopyState`]: the satellite names its `refs/remotes/origin/…` heads and whether its
//!    copy is a partial clone. An older satellite answers `bad request` ([`outdated`]).
//! 2. The main host bundles the base (`origin/<base>`) and, when it exists on the forge, the worker
//!    branch (`origin/<branch>`). The satellite's heads are the bundle's prerequisites, so a later
//!    start sends only what is new; a missing or partial copy gets the full history, so no
//!    checkout, log or rebase there ever needs a lazy fetch from the forge.
//! 3. [`Request::CopyReceive`] and the bundle in [`CopyChunk`] lines of at most [`CHUNK_BYTES`]
//!    (base64), at most [`MAX_BUNDLE_BYTES`] in all. The satellite checks size and SHA-256,
//!    unbundles, moves its tracking refs and keeps the credential-free forge address as `origin`.
//!
//! Bundles hold only git objects and ref names; the token stays in the main host's scratch
//! fetch ([`crate::token_git`]) and appears in no frame, error or log line.

use crate::dispatcher_rpc::{Reply, Request};
use crate::service_rpc::{MAX_REPLY, read_message, write_message};
use crate::token_git::{Credentials, local_command};
use serde::{Deserialize, Serialize};
use std::io::{Read as _, Write as _};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::Duration;
use tokio::io::{AsyncRead, AsyncWrite, BufReader};

/// Raw bytes per [`CopyChunk`]; as base64 a line stays well below [`MAX_CHUNK_LINE`].
pub const CHUNK_BYTES: usize = 512 * 1024;
/// Longest chunk line a satellite reads.
pub const MAX_CHUNK_LINE: u64 = 1024 * 1024;
/// Largest bundle a satellite is sent or accepts (4 GiB).
pub const MAX_BUNDLE_BYTES: u64 = 4 << 30;

/// The answer to [`Request::CopyState`] (a quick local look on the satellite).
const STATE_TIMEOUT: Duration = Duration::from_secs(45);
/// One chunk on its way; a stalled transfer ends.
const CHUNK_TIMEOUT: Duration = Duration::from_secs(120);
/// Unbundling and moving the refs after the last chunk (a large first copy takes a while).
const APPLY_TIMEOUT: Duration = Duration::from_secs(15 * 60);
/// Tracking refs of the copy; the only refs a transfer reads or writes.
const TRACKING: &str = "refs/remotes/origin/";
/// Most heads a satellite reports.
const MAX_STATE_REFS: usize = 256;

/// One tracking ref of a copy.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CopyRef {
    pub name: String,
    pub sha: String,
}

/// One line of a bundle in transfer: up to [`CHUNK_BYTES`] bytes as base64.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CopyChunk {
    pub data: String,
}

/// What a satellite's copy holds ([`Reply::CopyState`]).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Have {
    pub exists: bool,
    pub partial: bool,
    pub refs: Vec<CopyRef>,
    /// The address its `origin` has; `None` when it has none or the satellite does not say.
    pub origin: Option<String>,
}

/// Why a copy could not be sent. Every text is token-free.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum CopyError {
    /// The satellite runs a build without [`Request::CopyState`]; the text carries
    /// [`crate::orchestration::dispatch::satellite::OUTDATED_BUILD`], so the dispatcher sorts it as the `outdated` machine fault.
    #[error(
        "outdated build: the Gitoodo there cannot receive the repository from this computer; update Gitoodo there in Settings → Worker machines"
    )]
    Outdated,
    /// The satellite answered with its reason.
    #[error("{0}")]
    Refused(String),
    /// A step on the main host or the connection failed.
    #[error("{0}")]
    Failed(String),
    /// The bundle is larger than the limit.
    #[error(
        "the repository is {size_mib} MiB as a git bundle, more than the {limit_mib} MiB a worker machine is sent"
    )]
    TooLarge { size_mib: u64, limit_mib: u64 },
}

/// Whether a satellite's error answer means it does not know the request: an older build reads
/// an unknown `cmd` as `bad request: unknown variant …`, a known but unserved one with "does not
/// handle this request".
#[must_use]
pub fn outdated(message: &str) -> bool {
    let message = message.strip_prefix("satellite: ").unwrap_or(message);
    (message.starts_with("bad request") && message.contains("unknown variant"))
        || message.contains("does not handle this request")
}

/// A full object id.
fn valid_sha(sha: &str) -> bool {
    matches!(sha.len(), 40 | 64) && sha.bytes().all(|b| b.is_ascii_hexdigit())
}

/// A tracking ref name a transfer may touch: `refs/remotes/origin/<branch>` with a plain branch.
#[must_use]
pub fn valid_tracking_ref(name: &str) -> bool {
    let Some(branch) = name.strip_prefix(TRACKING) else {
        return false;
    };
    !branch.is_empty()
        && !branch.starts_with(['-', '/', '.'])
        && !branch.ends_with(['/', '.'])
        && !branch.ends_with(".lock")
        && !branch.contains("..")
        && !branch.contains("//")
        && branch
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '/' | '-' | '_' | '.'))
}

fn tracking(branch: &str) -> String {
    format!("{TRACKING}{branch}")
}

/// Runs a local git command; trimmed stdout or git's first error line.
fn run_git(mut command: Command) -> Result<String, String> {
    let out = command
        .output()
        .map_err(|e| format!("cannot run git: {e}"))?;
    if out.status.success() {
        Ok(String::from_utf8_lossy(&out.stdout).trim().to_owned())
    } else {
        let text = String::from_utf8_lossy(&out.stderr);
        Err(text
            .lines()
            .map(str::trim)
            .find(|l| !l.is_empty())
            .unwrap_or("git failed")
            .to_owned())
    }
}

fn git(dir: &Path, args: &[&str]) -> Result<String, String> {
    let mut command = local_command(dir);
    command.args(args);
    run_git(command)
}

/// Whether the repository at `dir` is a partial clone (objects may be missing). Older git marks
/// it with `extensions.partialClone`, newer git only with a promisor remote.
#[must_use]
pub fn is_partial(dir: &Path) -> bool {
    git(dir, &["config", "--get", "extensions.partialClone"]).is_ok_and(|v| !v.is_empty())
        || git(
            dir,
            &[
                "config",
                "--type=bool",
                "--get-regexp",
                r"^remote\..*\.promisor$",
            ],
        )
        .is_ok_and(|v| v.lines().any(|l| l.ends_with(" true")))
}

/// The objects of `shas` that `dir` holds as commits.
fn commits_in(dir: &Path, shas: &[&str]) -> Vec<String> {
    if shas.is_empty() {
        return Vec::new();
    }
    let mut command = local_command(dir);
    command
        .args(["cat-file", "--batch-check=%(objectname) %(objecttype)"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    let Ok(mut child) = command.spawn() else {
        return Vec::new();
    };
    if let Some(mut stdin) = child.stdin.take() {
        let _ = stdin.write_all(format!("{}\n", shas.join("\n")).as_bytes());
    }
    let Ok(out) = child.wait_with_output() else {
        return Vec::new();
    };
    String::from_utf8_lossy(&out.stdout)
        .lines()
        .filter_map(|l| l.split_once(' '))
        .filter(|(_, kind)| *kind == "commit")
        .map(|(sha, _)| sha.to_owned())
        .collect()
}

// ---------------------------------------------------------------------------------------------
// Main host
// ---------------------------------------------------------------------------------------------

/// What the main host sends from: its own copy, already fetched ([`fetch_source`]).
#[derive(Debug, Clone, Copy)]
pub struct Source<'a> {
    pub clone: &'a Path,
    pub base: &'a str,
    /// The worker branch to synchronize, if the caller needs more than the base.
    pub branch: Option<&'a str>,
    /// The worker branch exists on the forge (`origin/<branch>` is fresh in `clone`).
    pub branch_on_forge: bool,
}

/// Where the copy goes on the satellite.
#[derive(Debug, Clone)]
pub struct Target {
    /// The satellite's copy (`~/…`, [`crate::orchestration::dispatch::satellite::clone_path`]).
    pub clone: String,
    /// The credential-free forge address the copy keeps as `origin`.
    pub origin: Option<String>,
}

/// What a transfer sent.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Sent {
    pub bytes: u64,
    /// Only what the satellite lacked (its heads were the bundle's prerequisites).
    pub incremental: bool,
    /// The copy there was up to date already (#1424): nothing was sent, not even a request.
    pub unchanged: bool,
}

/// Fetches what a satellite needs into the main host's copy `clone` with the connected account,
/// after the base was fetched ([`crate::worker_pr::fetch_base`]): the worker branch when it
/// exists on the forge, and in a partial clone every object of the history that is missing, so
/// the history can be bundled. Returns whether the worker branch exists on the forge.
///
/// # Errors
/// `Failed` with a readable, token-free reason.
pub async fn fetch_source(
    clone: &Path,
    url: &str,
    base: &str,
    branch: &str,
    login: Credentials<'_>,
) -> Result<bool, CopyError> {
    let on_forge = branch_on_forge(url, branch, login)
        .await
        .map_err(fetch_failed)?;
    fetch_rest(clone, url, base, branch, on_forge, login).await?;
    Ok(on_forge)
}

/// [`crate::worker_pr::fetch_base`] and [`fetch_source`] in one (#1424): the fetch of the base
/// and the question whether the worker branch is on the forge go out at the same time, so a
/// start waits for one forge round less. Returns whether the worker branch exists on the forge.
///
/// # Errors
/// `Failed` with a readable, token-free reason.
pub async fn fetch_base_and_source(
    clone: &Path,
    url: &str,
    base: &str,
    branch: &str,
    login: Credentials<'_>,
) -> Result<bool, CopyError> {
    let (fetched, on_forge) = tokio::join!(
        crate::worker_pr::fetch_base(clone, url, base, login),
        branch_on_forge(url, branch, login)
    );
    fetched.map_err(fetch_failed)?;
    let on_forge = on_forge.map_err(fetch_failed)?;
    fetch_rest(clone, url, base, branch, on_forge, login).await?;
    Ok(on_forge)
}

fn fetch_failed(e: crate::worker_pr::WorkerPrError) -> CopyError {
    CopyError::Failed(e.to_string())
}

/// The worker branch when the forge has it, and in a partial clone the missing history.
async fn fetch_rest(
    clone: &Path,
    url: &str,
    base: &str,
    branch: &str,
    on_forge: bool,
    login: Credentials<'_>,
) -> Result<(), CopyError> {
    if on_forge {
        crate::worker_pr::fetch_base(clone, url, branch, login)
            .await
            .map_err(fetch_failed)?;
    }
    if is_partial(clone) {
        let mut revs = vec![tracking(base)];
        if on_forge {
            revs.push(tracking(branch));
        }
        let (clone, url) = (clone.to_path_buf(), url.to_owned());
        let (user, token, askpass) = (login.0.to_owned(), login.1.clone(), login.2.to_path_buf());
        tokio::task::spawn_blocking(move || {
            let revs: Vec<&str> = revs.iter().map(String::as_str).collect();
            crate::token_git::prefetch_history(&clone, &revs, &url, (&user, &token, &askpass))
        })
        .await
        .map_err(|e| CopyError::Failed(e.to_string()))?
        .map_err(fetch_failed)?;
    }
    Ok(())
}

/// Whether `refs/heads/<branch>` exists at `url`, asked with the account.
async fn branch_on_forge(
    url: &str,
    branch: &str,
    login: Credentials<'_>,
) -> Result<bool, crate::worker_pr::WorkerPrError> {
    let scratch = crate::token_git::Scratch::new(url, None)?;
    let wanted = format!("refs/heads/{branch}");
    let args = vec![
        "ls-remote".to_owned(),
        "--heads".to_owned(),
        url.to_owned(),
        wanted.clone(),
    ];
    let listed = crate::token_git::run(scratch.command(&args, login)?, login.1).await?;
    Ok(listed
        .lines()
        .filter_map(|l| l.split_once('\t'))
        .any(|(_, name)| name.trim() == wanted))
}

/// A bundle ready to send, removed with its folder.
#[derive(Debug)]
pub struct Built {
    _dir: tempfile::TempDir,
    file: Option<PathBuf>,
    pub size: u64,
    pub sha256: String,
    pub refs: Vec<CopyRef>,
    pub remove: Vec<String>,
    pub incremental: bool,
}

/// Bundles what the satellite (`have`) lacks of `source` (blocking: runs git). Nothing to send
/// when its tracking refs are already there.
///
/// # Errors
/// `Failed` when git fails, `TooLarge` above `limit` bytes.
pub fn build(source: &Source<'_>, have: &Have, limit: u64) -> Result<Built, CopyError> {
    let failed = |what: &str, e: String| CopyError::Failed(format!("{what}: {e}"));
    let dir = crate::hygiene::temp::scratch("copy")
        .map_err(|e| failed("cannot create a scratch folder", e.to_string()))?;
    let mut names = vec![tracking(source.base)];
    if let Some(branch) = source.branch.filter(|_| source.branch_on_forge) {
        names.push(tracking(branch));
    }
    let mut refs = Vec::new();
    for name in &names {
        let sha = git(
            source.clone,
            &[
                "rev-parse",
                "--verify",
                "--quiet",
                &format!("{name}^{{commit}}"),
            ],
        )
        .map_err(|_| CopyError::Failed(format!("{name} is missing on this computer")))?;
        refs.push(CopyRef {
            name: name.clone(),
            sha,
        });
    }
    // A worker branch the forge no longer has must not linger as a start point there.
    let remove: Vec<_> = source
        .branch
        .filter(|_| !source.branch_on_forge)
        .map(tracking)
        .filter(|stale| have.refs.iter().any(|r| r.name == *stale))
        .into_iter()
        .collect();
    let incremental = have.exists && !have.partial;
    let empty = |dir, incremental| Built {
        _dir: dir,
        file: None,
        size: 0,
        sha256: String::new(),
        refs: refs.clone(),
        remove: remove.clone(),
        incremental,
    };
    if incremental
        && refs
            .iter()
            .all(|r| have.refs.iter().any(|h| h.name == r.name && h.sha == r.sha))
    {
        return Ok(empty(dir, true));
    }
    let haves: Vec<String> = if incremental {
        let shas: Vec<&str> = have
            .refs
            .iter()
            .filter(|r| valid_tracking_ref(&r.name) && valid_sha(&r.sha))
            .map(|r| r.sha.as_str())
            .collect();
        commits_in(source.clone, &shas)
    } else {
        Vec::new()
    };
    let file = dir.path().join("copy.bundle");
    let mut command = local_command(source.clone);
    command
        .args(["bundle", "create", "--quiet"])
        .arg(&file)
        .args(&names)
        .args(haves.iter().map(|sha| format!("^{sha}")));
    if let Err(e) = run_git(command) {
        if e.contains("empty bundle") {
            return Ok(empty(dir, true));
        }
        return Err(failed("cannot bundle the repository", e));
    }
    let size = std::fs::metadata(&file)
        .map_err(|e| failed("cannot read the bundle", e.to_string()))?
        .len();
    if size > limit {
        return Err(CopyError::TooLarge {
            size_mib: size.div_ceil(1 << 20),
            limit_mib: limit >> 20,
        });
    }
    let sha256 = file_sha256(&file).map_err(|e| failed("cannot read the bundle", e))?;
    Ok(Built {
        _dir: dir,
        file: Some(file),
        size,
        sha256,
        refs,
        remove,
        incremental: !haves.is_empty(),
    })
}

fn file_sha256(path: &Path) -> Result<String, String> {
    use sha2::{Digest, Sha256};
    use std::fmt::Write as _;
    let mut file = std::fs::File::open(path).map_err(|e| e.to_string())?;
    let mut hasher = Sha256::new();
    let mut buf = vec![0_u8; 256 * 1024];
    loop {
        let n = file.read(&mut buf).map_err(|e| e.to_string())?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Ok(hasher.finalize().iter().fold(String::new(), |mut out, b| {
        let _ = write!(out, "{b:02x}");
        out
    }))
}

/// Asks the satellite what its copy holds.
///
/// # Errors
/// `Outdated` for an older satellite, `Refused` with its reason, `Failed` on the connection.
pub async fn query<R, W>(
    reader: &mut BufReader<R>,
    writer: &mut W,
    clone: &str,
) -> Result<Have, CopyError>
where
    R: AsyncRead + Unpin,
    W: AsyncWrite + Unpin,
{
    let request = Request::CopyState {
        clone: clone.to_owned(),
    };
    match exchange(reader, writer, &request, STATE_TIMEOUT).await? {
        Reply::CopyState {
            exists,
            partial,
            refs,
            origin,
        } => Ok(Have {
            exists,
            partial,
            refs,
            origin,
        }),
        other => Err(unexpected(&other)),
    }
}

fn unexpected(reply: &Reply) -> CopyError {
    match reply {
        Reply::Error { message } if outdated(message) => CopyError::Outdated,
        Reply::Error { message } => CopyError::Refused(message.clone()),
        _ => CopyError::Failed("the worker machine sent an unexpected answer".into()),
    }
}

async fn exchange<R, W>(
    reader: &mut BufReader<R>,
    writer: &mut W,
    request: &Request,
    limit: Duration,
) -> Result<Reply, CopyError>
where
    R: AsyncRead + Unpin,
    W: AsyncWrite + Unpin,
{
    let lost = |e: std::io::Error| CopyError::Failed(format!("satellite connection: {e}"));
    write_message(writer, request).await.map_err(lost)?;
    receive_reply(reader, limit).await
}

pub(crate) async fn receive_reply<R: AsyncRead + Unpin>(
    reader: &mut BufReader<R>,
    limit: Duration,
) -> Result<Reply, CopyError> {
    match tokio::time::timeout(limit, read_message::<Reply, _>(reader, MAX_REPLY)).await {
        Err(_) => Err(CopyError::Failed(
            "the worker machine did not answer in time".into(),
        )),
        Ok(Err(e)) => Err(CopyError::Failed(format!("satellite connection: {e}"))),
        Ok(Ok(None)) => Err(CopyError::Failed(
            "the worker machine closed the connection".into(),
        )),
        Ok(Ok(Some(reply))) => Ok(reply),
    }
}

/// Sends `built` to the satellite and waits until it has applied it.
///
/// # Errors
/// `Refused` with the satellite's reason, `Failed` on the connection or the bundle file.
pub async fn send<R, W>(
    reader: &mut BufReader<R>,
    writer: &mut W,
    target: &Target,
    built: &Built,
) -> Result<(), CopyError>
where
    R: AsyncRead + Unpin,
    W: AsyncWrite + Unpin,
{
    use base64::Engine as _;
    let lost = |e: std::io::Error| CopyError::Failed(format!("satellite connection: {e}"));
    let header = Request::CopyReceive {
        clone: target.clone.clone(),
        origin: target.origin.clone(),
        refs: built.refs.clone(),
        remove: built.remove.clone(),
        size: built.size,
        sha256: built.sha256.clone(),
    };
    write_message(writer, &header).await.map_err(lost)?;
    if let Some(path) = &built.file {
        let mut file = std::fs::File::open(path)
            .map_err(|e| CopyError::Failed(format!("cannot read the bundle: {e}")))?;
        let mut buf = vec![0_u8; CHUNK_BYTES];
        loop {
            let n = read_full(&mut file, &mut buf)
                .map_err(|e| CopyError::Failed(format!("cannot read the bundle: {e}")))?;
            if n == 0 {
                break;
            }
            let chunk = CopyChunk {
                data: base64::engine::general_purpose::STANDARD.encode(&buf[..n]),
            };
            let write = write_message(writer, &chunk);
            tokio::time::timeout(CHUNK_TIMEOUT, write)
                .await
                .map_err(|_| CopyError::Failed("the worker machine stopped reading".into()))?
                .map_err(lost)?;
        }
    }
    match receive_reply(reader, APPLY_TIMEOUT).await? {
        Reply::Ok => Ok(()),
        other => Err(unexpected(&other)),
    }
}

fn read_full(file: &mut std::fs::File, buf: &mut [u8]) -> std::io::Result<usize> {
    let mut filled = 0;
    while filled < buf.len() {
        match file.read(&mut buf[filled..])? {
            0 => break,
            n => filled += n,
        }
    }
    Ok(filled)
}

/// Queries the satellite, bundles what it lacks (at most `limit` bytes) and sends it: the whole
/// main-host side of a copy on one connection. `source` must be fetched ([`fetch_source`]).
///
/// # Errors
/// See [`CopyError`].
pub async fn transfer<R, W>(
    reader: &mut BufReader<R>,
    writer: &mut W,
    source: &Source<'_>,
    target: &Target,
    limit: u64,
) -> Result<Sent, CopyError>
where
    R: AsyncRead + Unpin,
    W: AsyncWrite + Unpin,
{
    let have = query(reader, writer, &target.clone).await?;
    deliver(reader, writer, source, target, have, limit).await
}

/// The part of [`transfer`] after the [`query`]: bundles what the satellite (`have`) lacks and
/// sends it. A copy that holds every head and the address already gets nothing, not even a
/// request (#1424): the start goes on at once.
///
/// # Errors
/// See [`CopyError`].
pub async fn deliver<R, W>(
    reader: &mut BufReader<R>,
    writer: &mut W,
    source: &Source<'_>,
    target: &Target,
    have: Have,
    limit: u64,
) -> Result<Sent, CopyError>
where
    R: AsyncRead + Unpin,
    W: AsyncWrite + Unpin,
{
    let (clone, base, branch, on_forge) = (
        source.clone.to_path_buf(),
        source.base.to_owned(),
        source.branch.map(str::to_owned),
        source.branch_on_forge,
    );
    let (built, have) = tokio::task::spawn_blocking(move || {
        let built = build(
            &Source {
                clone: &clone,
                base: &base,
                branch: branch.as_deref(),
                branch_on_forge: on_forge,
            },
            &have,
            limit,
        );
        (built, have)
    })
    .await
    .map_err(|e| CopyError::Failed(e.to_string()))?;
    let built = built?;
    if up_to_date(&built, &have, target) {
        return Ok(Sent {
            bytes: 0,
            incremental: true,
            unchanged: true,
        });
    }
    send(reader, writer, target, &built).await?;
    Ok(Sent {
        bytes: built.size,
        incremental: built.incremental,
        unchanged: false,
    })
}

/// Whether the satellite's copy (`have`) is what `built` would make of it (pure): nothing to
/// bundle, no ref to move or remove, a full copy, and `origin` at the target's address (or no
/// address to set). An older satellite that does not name its address never counts as up to
/// date.
#[must_use]
pub fn up_to_date(built: &Built, have: &Have, target: &Target) -> bool {
    let origin_set = target
        .origin
        .as_deref()
        .filter(|o| !o.is_empty())
        .is_none_or(|o| have.origin.as_deref() == Some(o));
    have.exists
        && !have.partial
        && built.file.is_none()
        && built.remove.is_empty()
        && origin_set
        && built
            .refs
            .iter()
            .all(|r| have.refs.iter().any(|h| h.name == r.name && h.sha == r.sha))
}

// ---------------------------------------------------------------------------------------------
// Satellite
// ---------------------------------------------------------------------------------------------

/// What the copy at `clone` holds (blocking: runs git).
#[must_use]
pub fn state(clone: &Path) -> Have {
    use crate::repo_clone::{Folder, inspect};
    if !matches!(inspect(clone), Folder::Repo { .. }) {
        return Have::default();
    }
    let listed = git(
        clone,
        &[
            "for-each-ref",
            "--format=%(objectname) %(refname)",
            &format!("--count={MAX_STATE_REFS}"),
            TRACKING,
        ],
    )
    .unwrap_or_default();
    // One git call for both: on Windows every process start counts (#1424).
    let remotes = git(clone, &["config", "--get-regexp", r"^remote\."]).unwrap_or_default();
    let (partial, origin) = remote_facts(&remotes);
    Have {
        exists: true,
        partial,
        origin,
        refs: listed
            .lines()
            .filter_map(|l| l.split_once(' '))
            .filter(|(sha, name)| valid_sha(sha) && valid_tracking_ref(name))
            .map(|(sha, name)| CopyRef {
                name: name.to_owned(),
                sha: sha.to_owned(),
            })
            .collect(),
    }
}

/// Whether a copy is a partial clone (a `remote.*.promisor` set to true) and the address of its
/// `origin`, from `git config --get-regexp ^remote\.` (pure).
fn remote_facts(listed: &str) -> (bool, Option<String>) {
    let mut partial = false;
    let mut origin = None;
    // A key set without a value (`promisor` alone) is listed without one and means true.
    for (key, value) in listed
        .lines()
        .map(|l| l.split_once(' ').unwrap_or((l, "true")))
    {
        let key = key.to_ascii_lowercase();
        if key == "remote.origin.url" {
            origin = Some(value.trim().to_owned());
        } else if key.ends_with(".promisor")
            && matches!(
                value.trim().to_ascii_lowercase().as_str(),
                "true" | "yes" | "on" | "1"
            )
        {
            partial = true;
        }
    }
    (partial, origin)
}

/// The answer to [`Request::CopyState`] for the copy at `clone`.
#[must_use]
pub fn state_reply(clone: &Path) -> Reply {
    let have = state(clone);
    Reply::CopyState {
        exists: have.exists,
        partial: have.partial,
        refs: have.refs,
        origin: have.origin,
    }
}

/// An incoming copy ([`Request::CopyReceive`]).
#[derive(Debug, Clone)]
pub struct Offer {
    pub origin: Option<String>,
    pub refs: Vec<CopyRef>,
    pub remove: Vec<String>,
    pub size: u64,
    pub sha256: String,
}

/// Reads the bundle of `offer` from `reader` (checking size and checksum) and applies it to the
/// copy at `clone`. `Err` is a readable reason starting with `checkout:`; the connection must
/// then be closed, as unread chunks may follow.
///
/// # Errors
/// A bad offer, a broken or oversized transfer, or a failing git step.
pub async fn receive<R: AsyncRead + Unpin>(
    reader: &mut BufReader<R>,
    clone: &Path,
    offer: Offer,
) -> Result<(), String> {
    use base64::Engine as _;
    use sha2::{Digest, Sha256};
    check_offer(&offer)?;
    let parent = clone
        .parent()
        .ok_or_else(|| "checkout: the copy has no parent folder".to_owned())?;
    std::fs::create_dir_all(parent)
        .map_err(|e| format!("checkout: cannot create {}: {e}", parent.display()))?;
    let bundle = if offer.size > 0 {
        let mut file = tempfile::Builder::new()
            .prefix(".gitoodo-copy-")
            .suffix(".bundle")
            .tempfile_in(parent)
            .map_err(|e| format!("checkout: cannot store the copy: {e}"))?;
        let mut hasher = Sha256::new();
        let mut received = 0_u64;
        while received < offer.size {
            let read = read_message::<CopyChunk, _>(reader, MAX_CHUNK_LINE);
            let chunk = match tokio::time::timeout(CHUNK_TIMEOUT, read).await {
                Err(_) => return Err("checkout: the transfer of the copy stalled".into()),
                Ok(Err(e)) => return Err(format!("checkout: broken transfer of the copy: {e}")),
                Ok(Ok(None)) => return Err("checkout: the transfer of the copy ended early".into()),
                Ok(Ok(Some(chunk))) => chunk,
            };
            let bytes = base64::engine::general_purpose::STANDARD
                .decode(chunk.data)
                .map_err(|_| "checkout: the copy arrived damaged (not base64)".to_owned())?;
            received += bytes.len() as u64;
            if bytes.is_empty() || received > offer.size {
                return Err("checkout: the copy is larger than announced".into());
            }
            hasher.update(&bytes);
            file.write_all(&bytes)
                .map_err(|e| format!("checkout: cannot store the copy: {e}"))?;
        }
        file.flush()
            .map_err(|e| format!("checkout: cannot store the copy: {e}"))?;
        let sum = hasher.finalize().iter().fold(String::new(), |mut out, b| {
            use std::fmt::Write as _;
            let _ = write!(out, "{b:02x}");
            out
        });
        if !sum.eq_ignore_ascii_case(&offer.sha256) {
            return Err("checkout: the copy arrived damaged (checksum mismatch)".into());
        }
        Some(file)
    } else {
        None
    };
    let clone = clone.to_path_buf();
    tokio::task::spawn_blocking(move || {
        apply(
            &clone,
            &offer,
            bundle.as_ref().map(tempfile::NamedTempFile::path),
        )
    })
    .await
    .map_err(|e| format!("checkout: {e}"))?
}

fn check_offer(offer: &Offer) -> Result<(), String> {
    if offer.size > MAX_BUNDLE_BYTES {
        return Err(format!(
            "checkout: the copy is larger than the {} MiB this machine accepts",
            MAX_BUNDLE_BYTES >> 20
        ));
    }
    if offer.refs.is_empty()
        || offer
            .refs
            .iter()
            .any(|r| !valid_tracking_ref(&r.name) || !valid_sha(&r.sha))
        || offer.remove.iter().any(|name| !valid_tracking_ref(name))
    {
        return Err("checkout: the copy names refs this machine does not accept".into());
    }
    if offer.size > 0 && !valid_sha_256(&offer.sha256) {
        return Err("checkout: the copy came without a valid checksum".into());
    }
    Ok(())
}

fn valid_sha_256(sum: &str) -> bool {
    sum.len() == 64 && sum.bytes().all(|b| b.is_ascii_hexdigit())
}

/// Applies an offer to the copy at `clone` (blocking: runs git): makes the copy when it is
/// missing, unbundles, moves the tracking refs and sets `origin`. No step needs the forge.
///
/// # Errors
/// A readable reason starting with `checkout:`.
pub fn apply(clone: &Path, offer: &Offer, bundle: Option<&Path>) -> Result<(), String> {
    use crate::repo_clone::{Folder, inspect};
    let name = clone
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let fail = |what: &str, e: String| {
        format!(
            "checkout: {what} the copy of {name}: {}",
            crate::logging::redact::clean_field(&e)
        )
    };
    match inspect(clone) {
        Folder::Repo { .. } => {}
        Folder::Absent | Folder::Empty => {
            std::fs::create_dir_all(clone).map_err(|e| fail("cannot create", e.to_string()))?;
            git(clone, &["init", "--quiet"]).map_err(|e| fail("cannot create", e))?;
        }
        Folder::Other => {
            return Err(format!(
                "checkout: {} exists and is not a git repository; move it away",
                clone.display()
            ));
        }
    }
    let partial = is_partial(clone);
    if let Some(bundle) = bundle {
        let file = bundle.to_string_lossy();
        git(clone, &["bundle", "unbundle", &file]).map_err(|e| fail("cannot update", e))?;
    }
    for r in &offer.refs {
        git(clone, &["update-ref", &r.name, &r.sha]).map_err(|e| fail("cannot update", e))?;
    }
    for name in &offer.remove {
        let _ = git(clone, &["update-ref", "-d", name]);
    }
    if let Some(origin) = offer.origin.as_deref().filter(|o| !o.is_empty()) {
        let set = if git(clone, &["remote", "get-url", "origin"]).is_ok() {
            git(clone, &["remote", "set-url", "origin", origin])
        } else {
            git(clone, &["remote", "add", "origin", origin])
        };
        set.map_err(|e| fail("cannot set the address of", e))?;
    }
    if partial && bundle.is_some() {
        complete_partial(clone);
    }
    Ok(())
}

/// A copy made as a partial clone by an older build stops being one once a full bundle filled in
/// everything its refs and worktrees reach, so the next transfer sends only what is new. While
/// something is still missing it stays partial (and gets full bundles).
fn complete_partial(clone: &Path) {
    let missing = git(
        clone,
        &["rev-list", "--objects", "--all", "--missing=print"],
    )
    .map(|listed| listed.lines().any(|l| l.starts_with('?')));
    if missing == Ok(false) {
        let _ = git(clone, &["config", "--unset", "extensions.partialClone"]);
        let keys = git(
            clone,
            &[
                "config",
                "--name-only",
                "--get-regexp",
                r"^remote\..*\.(promisor|partialclonefilter)$",
            ],
        )
        .unwrap_or_default();
        for key in keys.lines() {
            let _ = git(clone, &["config", "--unset-all", key]);
        }
    }
}

/// Where [`adopt_branch`] keeps the commits of a replaced local branch: `<prefix><branch>/<sha>`.
pub const KEPT_PREFIX: &str = "refs/gitoodo/kept/";

/// What [`adopt_branch`] did with the local worker branch.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Adopted {
    /// Left as it was: the forge has no such branch, the local one already holds the forge's
    /// commits, or a worktree has it checked out ([`catch_up`] then follows the forge there).
    Unchanged,
    /// Now at the forge's branch: new, fast-forwarded, or rewritten without own work.
    Taken,
    /// Now at the forge's branch; its own commits the forge's branch lacks stay under `kept`.
    Replaced { kept: String },
}

/// The worker branch on a satellite whose copy was just sent, before its worktree is made: the
/// forge's branch (`origin/<branch>`) is where a restarted worker goes on, as with a worker on
/// the main host, wherever it ran before (blocking: runs git).
///
/// - No local branch: it starts at the forge's.
/// - Behind the forge (or the same): fast-forwarded.
/// - Ahead of it: kept, its commits are delivered on top.
/// - Apart from it (the forge's branch was rewritten, e.g. updated onto the base, or someone
///   pushed): the local branch becomes the forge's. Commits of its own that the forge's branch
///   lacks (also not as rewritten copies) stay under [`KEPT_PREFIX`], never lost.
/// - Checked out in a worktree: left alone; [`catch_up`] brings a clean worktree along.
///
/// # Errors
/// A readable reason starting with `worktree:`.
pub fn adopt_branch(clone: &Path, branch: &str) -> Result<Adopted, String> {
    let Ok(remote_sha) = commit_of(clone, &tracking(branch)) else {
        return Ok(Adopted::Unchanged);
    };
    let local = format!("refs/heads/{branch}");
    let fail = |e: String| format!("worktree: cannot take over {branch} from the forge: {e}");
    let Ok(local_sha) = commit_of(clone, &local) else {
        return git(clone, &["update-ref", &local, &remote_sha, ""])
            .map(|_| Adopted::Taken)
            .map_err(fail);
    };
    if local_sha == remote_sha || is_ancestor(clone, &remote_sha, &local_sha) {
        return Ok(Adopted::Unchanged);
    }
    // A worktree whose folder is gone no longer holds the branch.
    let _ = git(clone, &["worktree", "prune"]);
    if checked_out(clone, &local) {
        return Ok(Adopted::Unchanged);
    }
    if is_ancestor(clone, &local_sha, &remote_sha) {
        return git(clone, &["update-ref", &local, &remote_sha, &local_sha])
            .map(|_| Adopted::Taken)
            .map_err(fail);
    }
    let own = git(
        clone,
        &[
            "rev-list",
            "--count",
            "--cherry-pick",
            "--right-only",
            &format!("{remote_sha}...{local_sha}"),
        ],
    )
    .map_err(fail)?;
    let kept = (own.trim() != "0").then(|| format!("{KEPT_PREFIX}{branch}/{local_sha}"));
    if let Some(kept) = &kept {
        git(clone, &["update-ref", kept, &local_sha]).map_err(fail)?;
    }
    git(clone, &["update-ref", &local, &remote_sha, &local_sha]).map_err(fail)?;
    Ok(kept.map_or(Adopted::Taken, |kept| Adopted::Replaced { kept }))
}

/// A reused worktree of `branch` follows the forge's branch (`origin/<branch>`) when it is
/// clean and only behind it (fast-forward). Uncommitted work, own commits or another checked
/// out branch leave it as it is: the worker then integrates the forge's commits itself, and a
/// delivery that lacks them is refused with that hint (blocking: runs git).
///
/// # Errors
/// A readable reason starting with `worktree:`.
pub fn catch_up(worktree: &Path, branch: &str) -> Result<bool, String> {
    let Ok(remote_sha) = commit_of(worktree, &tracking(branch)) else {
        return Ok(false);
    };
    let on_branch = git(worktree, &["symbolic-ref", "--quiet", "HEAD"])
        .is_ok_and(|head| head == format!("refs/heads/{branch}"));
    let Ok(head) = commit_of(worktree, "HEAD") else {
        return Ok(false);
    };
    let clean = git(worktree, &["status", "--porcelain"]).is_ok_and(|s| s.is_empty());
    if !on_branch || !clean || head == remote_sha || !is_ancestor(worktree, &head, &remote_sha) {
        return Ok(false);
    }
    git(worktree, &["merge", "--ff-only", "--quiet", &remote_sha])
        .map(|_| true)
        .map_err(|e| format!("worktree: cannot bring {branch} up to the forge: {e}"))
}

fn commit_of(dir: &Path, rev: &str) -> Result<String, String> {
    git(
        dir,
        &[
            "rev-parse",
            "--verify",
            "--quiet",
            &format!("{rev}^{{commit}}"),
        ],
    )
}

fn is_ancestor(dir: &Path, ancestor: &str, of: &str) -> bool {
    git(dir, &["merge-base", "--is-ancestor", ancestor, of]).is_ok()
}

/// Whether a worktree of `clone` has the local branch `local` (`refs/heads/…`) checked out.
fn checked_out(clone: &Path, local: &str) -> bool {
    git(clone, &["worktree", "list", "--porcelain"]).is_ok_and(|listed| {
        listed
            .lines()
            .any(|l| l.strip_prefix("branch ") == Some(local))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn older_satellites_are_recognised_by_their_answer() {
        assert!(outdated(
            "bad request: unknown variant `copy_state`, expected one of `worker`, `park`"
        ));
        assert!(outdated(
            "satellite: bad request: unknown variant `copy_receive`, expected one of `hello`"
        ));
        assert!(outdated("the satellite does not handle this request"));
        assert!(!outdated(
            "checkout: cannot update the copy of app: disk full"
        ));
        assert!(!outdated("bad request: missing field `clone`"));
    }

    /// #1424: one `git config` call tells a partial copy and the address of `origin`.
    #[test]
    fn remote_facts_read_partial_and_origin_from_one_listing() {
        assert_eq!(remote_facts(""), (false, None));
        assert_eq!(
            remote_facts(
                "remote.origin.url http://forge/a/b.git\nremote.origin.fetch +refs/heads/*:refs/remotes/origin/*\n"
            ),
            (false, Some("http://forge/a/b.git".into()))
        );
        assert_eq!(remote_facts("remote.origin.promisor true\n"), (true, None));
        assert_eq!(remote_facts("remote.origin.promisor\n"), (true, None));
        assert_eq!(
            remote_facts("remote.origin.promisor false\n"),
            (false, None)
        );
        assert_eq!(
            remote_facts("Remote.Origin.URL x\nremote.other.promisor yes\n"),
            (true, Some("x".into()))
        );
    }

    /// #1424: only a full copy with every head and the address counts as up to date.
    #[test]
    fn up_to_date_needs_every_head_the_address_and_a_full_copy() {
        let sha = "a".repeat(40);
        let dev = CopyRef {
            name: "refs/remotes/origin/dev".into(),
            sha: sha.clone(),
        };
        let built = Built {
            _dir: tempfile::tempdir().unwrap(),
            file: None,
            size: 0,
            sha256: String::new(),
            refs: vec![dev.clone()],
            remove: vec![],
            incremental: true,
        };
        let have = Have {
            exists: true,
            partial: false,
            refs: vec![dev.clone()],
            origin: Some("http://forge/a.git".into()),
        };
        let target = |origin: Option<&str>| Target {
            clone: "~/gitoodo/repos/a".into(),
            origin: origin.map(str::to_owned),
        };
        assert!(up_to_date(
            &built,
            &have,
            &target(Some("http://forge/a.git"))
        ));
        assert!(up_to_date(&built, &have, &target(None)));
        assert!(!up_to_date(
            &built,
            &have,
            &target(Some("http://forge/b.git"))
        ));
        let older = Have {
            origin: None,
            ..have.clone()
        };
        assert!(!up_to_date(
            &built,
            &older,
            &target(Some("http://forge/a.git"))
        ));
        let partial = Have {
            partial: true,
            ..have.clone()
        };
        assert!(!up_to_date(&built, &partial, &target(None)));
        let behind = Have {
            refs: vec![CopyRef {
                name: dev.name.clone(),
                sha: "b".repeat(40),
            }],
            ..have.clone()
        };
        assert!(!up_to_date(&built, &behind, &target(None)));
        let stale = Built {
            _dir: tempfile::tempdir().unwrap(),
            remove: vec!["refs/remotes/origin/gitoodo/1-x".into()],
            refs: vec![dev],
            file: None,
            size: 0,
            sha256: String::new(),
            incremental: true,
        };
        assert!(!up_to_date(&stale, &have, &target(None)));
    }

    #[test]
    fn only_plain_tracking_refs_travel() {
        assert!(valid_tracking_ref("refs/remotes/origin/dev"));
        assert!(valid_tracking_ref("refs/remotes/origin/gitoodo/12-fix-it"));
        for bad in [
            "refs/heads/dev",
            "refs/remotes/origin/",
            "refs/remotes/origin/../../heads/x",
            "refs/remotes/origin/-x",
            "refs/remotes/origin/a b",
            "refs/remotes/origin/x.lock",
            "refs/remotes/upstream/dev",
        ] {
            assert!(!valid_tracking_ref(bad), "{bad}");
        }
    }

    #[test]
    fn an_offer_with_foreign_refs_or_too_large_is_refused() {
        let sha = "a".repeat(40);
        let good = Offer {
            origin: None,
            refs: vec![CopyRef {
                name: "refs/remotes/origin/dev".into(),
                sha: sha.clone(),
            }],
            remove: vec![],
            size: 0,
            sha256: String::new(),
        };
        assert!(check_offer(&good).is_ok());
        let mut heads = good.clone();
        heads.refs[0].name = "refs/heads/dev".into();
        assert!(check_offer(&heads).is_err());
        let mut big = good.clone();
        big.size = MAX_BUNDLE_BYTES + 1;
        big.sha256 = "0".repeat(64);
        assert!(check_offer(&big).unwrap_err().contains("larger"));
        let mut unsummed = good;
        unsummed.size = 10;
        assert!(check_offer(&unsummed).is_err());
    }

    #[test]
    fn the_messages_carry_no_placeholder_and_name_the_fix() {
        assert!(CopyError::Outdated.to_string().contains("update Gitoodo"));
        // An older build is the `outdated` machine fault, never a copy error.
        let refused = format!("cannot start on mbs: satellite: {}", CopyError::Outdated);
        assert_eq!(
            crate::orchestration::dispatch::fault::FaultKind::of(&refused),
            crate::orchestration::dispatch::fault::FaultKind::Outdated
        );
        let large = CopyError::TooLarge {
            size_mib: 5000,
            limit_mib: 4096,
        };
        assert!(large.to_string().contains("5000 MiB"));
    }
}
