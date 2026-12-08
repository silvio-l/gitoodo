//! Local inputs of an issue (`docs/orchestrator/inputs.md`): files on the main host that are not
//! in git but that the issue names, so a worker on any machine finds them in its worktree.
//!
//! 1. [`named`] reads the issue body: paths in inline code (`` `internal-notes` ``) relative to
//!    the repository, agent session transcripts by their id (`<uuid>.jsonl`) and Gitoodo's own
//!    log files (`log:dispatcher.jsonl`, #1411).
//! 2. [`resolve`] looks them up in the main host's working copy of the repository (and the agents'
//!    session folders in the home folder) and keeps only what git does not carry: untracked
//!    files, never `.git`, never a symlink (unless released, or a context file linked to another
//!    in the same folder; a reference file `@CLAUDE.md` carries its source's content, #2547),
//!    never a file named like a credential.
//! 3. A worker here gets them copied into its worktree ([`place`]); a worker machine gets them over
//!    the existing satellite connection ([`archive`]) and places them before its worker starts.
//!
//! Git-ignored files keep their path in the worktree, so the worker finds them where the issue
//! says. Everything else lands below [`FOLDER`], which ignores itself (`.gitignore` with `*`), so
//! an input never ends up in a commit. Nothing outside the repository but a named session
//! transcript or a named log file of Gitoodo is ever read: worker machines are trusted only with
//! what the issue names.

pub mod archive;
mod named;
mod resolve;

pub use named::{
    LOG_PREFIX, MAX_DATA, MAX_REPO_FILES, Named, home_path, log_name, missing_repo_files, named,
    normalize_repo_files, not_requested, parse_data, requested, shown,
};
pub use resolve::LocalContextDirectory;
pub(crate) use resolve::local_context_contents;
pub use resolve::{
    context_reference, ignored_context_files, log_files, reference_text, resolve, resolve_listed,
    resolve_released, session_file, suggested_repo_files,
};

use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// The worktree folder for inputs that git does not ignore by itself (session transcripts,
/// untracked files outside an ignored folder).
pub const FOLDER: &str = ".gitoodo-inputs";
/// Largest sum of inputs a worker machine is sent; a larger set runs on the main host.
pub const MAX_TOTAL_BYTES: u64 = 1 << 30;
/// Most files of one issue's inputs.
pub const MAX_FILES: usize = 20_000;
/// The agents' context files at the top of a repository. Kept only locally (git-ignored), they go
/// into every worktree and replace an older copy there on every start (#2509).
pub const CONTEXT_FILES: &[&str] = &["AGENTS.md", "CLAUDE.md", "CLAUDE.local.md", "GEMINI.md"];

/// One file to copy: `source` on the main host, `dest` relative to the worktree (`/`-separated).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    pub source: PathBuf,
    pub dest: String,
    pub size: u64,
}

/// What an input is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    File,
    Folder,
    /// An agent session transcript the issue names by its id.
    Session,
}

/// One named input as the worker sees it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Item {
    /// As the issue names it (a path, or the transcript's file name).
    pub named: String,
    /// Where it is in the worktree (`/`-separated, a folder ends in `/`).
    pub dest: String,
    pub kind: Kind,
    pub files: usize,
    pub bytes: u64,
}

/// The inputs of one issue, resolved on the main host.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Resolved {
    pub entries: Vec<Entry>,
    pub items: Vec<Item>,
    /// Files left out because their name looks like a credential (worktree-relative).
    pub secret: Vec<String>,
    /// Named paths left out because they are symlinks the repository does not release (#2542).
    pub linked: Vec<String>,
    /// Sum of all entries.
    pub total: u64,
    /// More than [`MAX_TOTAL_BYTES`] or [`MAX_FILES`]: not every file is in `entries`, and a
    /// worker machine cannot be sent the set.
    pub too_large: bool,
    /// The `dest`s of `entries` that are the repository's checkout files
    /// ([`crate::checkout_files`]): placed privately, excluded from git and removed with the
    /// worktree.
    pub checkout: Vec<String>,
    /// Checkout files whose source is missing on the main host (as configured, `~/…`).
    pub checkout_missing: Vec<String>,
}

impl Resolved {
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
            && self.secret.is_empty()
            && self.checkout.is_empty()
            && self.checkout_missing.is_empty()
    }

    /// Whether the issue itself or the repository's list brought inputs (not only checkout
    /// files).
    #[must_use]
    pub fn has_inputs(&self) -> bool {
        !self.items.is_empty() || !self.secret.is_empty()
    }

    /// Adds the repository's checkout files `provision` (a checkout file replaces an input with
    /// the same `dest`).
    pub fn add_checkout(&mut self, provision: crate::checkout_files::Provision) {
        let dests = provision.dests();
        self.entries.retain(|e| !dests.contains(&e.dest));
        for file in provision.files {
            self.entries.push(Entry {
                source: file.source,
                dest: file.dest,
                size: file.size,
            });
        }
        self.total = self.entries.iter().map(|e| e.size).sum();
        self.checkout = dests;
        self.checkout_missing = provision.missing;
    }
}

/// Whether `dest` is a worktree-relative path an input may be written to: relative, plain
/// components, never `.git`, never `..`.
#[must_use]
pub fn valid_dest(dest: &str) -> bool {
    !dest.is_empty()
        && dest.len() <= 4096
        && !dest.starts_with('/')
        && !dest.contains('\\')
        && !dest.contains('\0')
        && !(dest.len() >= 2 && dest.as_bytes()[1] == b':')
        && dest.split('/').all(|part| {
            !part.is_empty() && part != "." && part != ".." && !part.eq_ignore_ascii_case(".git")
        })
}

/// Writes `.gitignore` with `*` into the worktree's [`FOLDER`] when an entry goes there.
fn ignore_folder(
    worktree: &Path,
    dests: impl IntoIterator<Item = impl AsRef<str>>,
) -> std::io::Result<()> {
    let prefix = format!("{FOLDER}/");
    if dests.into_iter().any(|d| d.as_ref().starts_with(&prefix)) {
        let folder = worktree.join(FOLDER);
        std::fs::create_dir_all(&folder)?;
        std::fs::write(folder.join(".gitignore"), "*\n")?;
    }
    Ok(())
}

/// Whether the file `to`, already in `worktree` as `rel`, gives way to `from` (#2509): only a
/// context file at the top ([`CONTEXT_FILES`]) that differs, is a plain file and that the
/// worktree's git does not track, so the main host's current rules reach a resumed worker and a
/// file of the repository itself is never touched.
fn refreshed(rel: &str, from: &Path, to: &Path, worktree: &Path) -> bool {
    if !CONTEXT_FILES.contains(&rel) || !std::fs::symlink_metadata(to).is_ok_and(|m| m.is_file()) {
        return false;
    }
    let (Ok(new), Ok(old)) = (std::fs::read(from), std::fs::read(to)) else {
        return false;
    };
    if new == old {
        return false;
    }
    let tracked = std::process::Command::new("git")
        .arg("-C")
        .arg(worktree)
        .args(["ls-files", "--error-unmatch", "--", rel])
        .env("GIT_TERMINAL_PROMPT", "0")
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .map_or(true, |s| s.success());
    !tracked
}

/// Copies `resolved` into `worktree` on this machine (a worker of the main host). A file that is
/// already there stays (a restarted worker may have changed it). Returns how many were copied.
///
/// # Errors
/// A file that cannot be read or written.
pub fn place(resolved: &Resolved, worktree: &Path) -> std::io::Result<usize> {
    let checkout: Vec<(PathBuf, String)> = resolved
        .entries
        .iter()
        .filter(|e| resolved.checkout.contains(&e.dest))
        .map(|e| (e.source.clone(), e.dest.clone()))
        .collect();
    let mut copied = crate::checkout_files::install(worktree, &checkout)?;
    ignore_folder(worktree, resolved.entries.iter().map(|e| e.dest.as_str()))?;
    for entry in &resolved.entries {
        if !valid_dest(&entry.dest) || resolved.checkout.contains(&entry.dest) {
            continue;
        }
        let to = worktree.join(&entry.dest);
        if std::fs::symlink_metadata(&to).is_ok()
            && !refreshed(&entry.dest, &entry.source, &to, worktree)
        {
            continue;
        }
        if let Some(parent) = to.parent() {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::copy(&entry.source, &to)?;
        copied += 1;
    }
    Ok(copied)
}

/// Where a worker machine keeps the inputs for the worktree `cwd` until its worker starts.
#[must_use]
pub fn staging_dir(state_dir: &Path, cwd: &Path) -> PathBuf {
    use sha2::{Digest, Sha256};
    let digest = Sha256::digest(cwd.to_string_lossy().as_bytes());
    let name: String = digest.iter().take(8).fold(String::new(), |mut out, b| {
        use std::fmt::Write as _;
        let _ = write!(out, "{b:02x}");
        out
    });
    state_dir.join("inputs").join(name)
}

/// The file next to `staging` that lists which staged files are checkout files.
#[must_use]
pub fn checkout_list(staging: &Path) -> PathBuf {
    staging.with_extension("checkout")
}

/// Moves the inputs staged in `staging` into `worktree` (a worker machine, right after the
/// worktree exists) and removes `staging`. A file already in the worktree stays; the
/// repository's checkout files ([`checkout_list`]) are installed like on the main host
/// ([`crate::checkout_files::install`]). Nothing staged is `Ok(0)`.
///
/// # Errors
/// A file that cannot be moved or copied.
pub fn place_staged(staging: &Path, worktree: &Path) -> std::io::Result<usize> {
    let list = checkout_list(staging);
    let checkout: Vec<String> = std::fs::read_to_string(&list)
        .unwrap_or_default()
        .lines()
        .filter(|l| valid_dest(l))
        .map(str::to_owned)
        .collect();
    let _ = std::fs::remove_file(&list);
    if !staging.is_dir() {
        return Ok(0);
    }
    let mut files = Vec::new();
    collect_staged(staging, staging, &mut files)?;
    let installed: Vec<(PathBuf, String)> = files
        .iter()
        .filter(|rel| checkout.contains(rel))
        .map(|rel| (staging.join(rel), rel.clone()))
        .collect();
    let mut placed = crate::checkout_files::install(worktree, &installed)?;
    ignore_folder(worktree, files.iter())?;
    for rel in &files {
        if !valid_dest(rel) || checkout.contains(rel) {
            continue;
        }
        let to = worktree.join(rel);
        let from = staging.join(rel);
        if std::fs::symlink_metadata(&to).is_ok() {
            if !refreshed(rel, &from, &to, worktree) {
                continue;
            }
            std::fs::remove_file(&to)?;
        }
        if let Some(parent) = to.parent() {
            std::fs::create_dir_all(parent)?;
        }
        if std::fs::rename(&from, &to).is_err() {
            std::fs::copy(&from, &to)?;
        }
        placed += 1;
    }
    std::fs::remove_dir_all(staging)?;
    Ok(placed)
}

fn collect_staged(root: &Path, dir: &Path, out: &mut Vec<String>) -> std::io::Result<()> {
    for entry in std::fs::read_dir(dir)? {
        let entry = entry?;
        let kind = entry.file_type()?;
        let path = entry.path();
        if kind.is_dir() {
            collect_staged(root, &path, out)?;
        } else if kind.is_file()
            && let Ok(rel) = path.strip_prefix(root)
        {
            let rel: Vec<String> = rel
                .components()
                .map(|c| c.as_os_str().to_string_lossy().into_owned())
                .collect();
            out.push(rel.join("/"));
        }
    }
    Ok(())
}

/// Removes staged inputs older than a day (a start that never came).
pub fn sweep_staging(state_dir: &Path) {
    let Ok(read) = std::fs::read_dir(state_dir.join("inputs")) else {
        return;
    };
    let day = std::time::Duration::from_secs(24 * 60 * 60);
    for entry in read.flatten() {
        let old = entry
            .metadata()
            .and_then(|m| m.modified())
            .ok()
            .and_then(|t| t.elapsed().ok())
            .is_some_and(|age| age > day);
        if old {
            let path = entry.path();
            if path.is_dir() {
                let _ = std::fs::remove_dir_all(path);
            } else {
                let _ = std::fs::remove_file(path);
            }
        }
    }
}

fn size_text(bytes: u64) -> String {
    const MIB: u64 = 1024 * 1024;
    if bytes >= MIB {
        format!("{:.1} MB", bytes as f64 / MIB as f64)
    } else {
        format!("{} KB", bytes.div_ceil(1024))
    }
}

/// The brief's section on the inputs Gitoodo placed in the worktree; empty without any.
#[must_use]
pub fn prompt_section(resolved: &Resolved, machine: &str) -> String {
    use std::fmt::Write as _;
    let checkout =
        crate::checkout_files::brief_line(&resolved.checkout, &resolved.checkout_missing);
    if !resolved.has_inputs() {
        return checkout;
    }
    let mut out = format!(
        "## Local inputs\nThe issue names local files that are not in git. Gitoodo copied them \
         from {machine} into your worktree before you started; use them from there:\n"
    );
    for item in &resolved.items {
        let what = match item.kind {
            Kind::Session => format!(
                "the agent session transcript `{}` the issue names ({})",
                item.named,
                size_text(item.bytes)
            ),
            Kind::Folder => format!(
                "`{}` ({} files, {})",
                item.named,
                item.files,
                size_text(item.bytes)
            ),
            Kind::File if item.files > 1 => format!(
                "`{}` with its {} older generations (`.1` is the newest, {})",
                item.named,
                item.files - 1,
                size_text(item.bytes)
            ),
            Kind::File => format!("`{}` ({})", item.named, size_text(item.bytes)),
        };
        let _ = writeln!(out, "- `{}`: {what}", item.dest);
    }
    if !resolved.secret.is_empty() {
        let _ = writeln!(
            out,
            "- Left out because the name looks like a credential: {}",
            resolved
                .secret
                .iter()
                .take(10)
                .map(|s| format!("`{s}`"))
                .collect::<Vec<_>>()
                .join(", ")
        );
    }
    out.push_str(&format!(
        "These copies are git-ignored (`{FOLDER}/` ignores itself): never commit them or move \
         them into tracked paths; quote or summarise what the issue asks for instead."
    ));
    if !checkout.is_empty() {
        out.push('\n');
        out.push_str(&checkout);
    }
    out
}

/// Checks a fetch of `asked` (`gitoodo worker input`) resolved on the main host before it is
/// sent: `Err` is the worker-facing reason why nothing comes (not there, a credential, too large
/// for a worker machine).
///
/// # Errors
/// Nothing to send, or more than a worker machine takes.
pub fn fetchable(resolved: &Resolved, asked: &str) -> Result<(), String> {
    if resolved.too_large {
        return Err(format!(
            "`{asked}` is larger than a worker machine is sent ({}); it stays on the main \
             machine. If the issue cannot be done without it, hand it there with \
             `gitoodo worker needs --data {asked} --reason \"why\"`",
            size_text(MAX_TOTAL_BYTES)
        ));
    }
    if resolved.entries.is_empty() {
        let release = "Ask the user (`gitoodo ask`) to release its exact path for this repository \
                       under Settings → the repository → Workers → \"Files for every worker\"; \
                       then it reaches every worker";
        if !resolved.secret.is_empty() {
            return Err(format!(
                "`{asked}` is on the main machine but its name looks like a credential, which is \
                 copied only when the repository releases it. {release}"
            ));
        }
        if !resolved.linked.is_empty() {
            return Err(format!(
                "`{asked}` is on the main machine, but as a link, which is followed only when the \
                 repository releases it. {release}"
            ));
        }
        return Err(format!(
            "`{asked}` is not on the main machine either, or git already has it in your \
             worktree: go on without it and say in your result what was missing"
        ));
    }
    Ok(())
}

/// Why [`fetchable`] refused, for the log (never the content): `too_large`, `credential`,
/// `link`, `missing`; `None` when it did not.
#[must_use]
pub fn refusal_code(resolved: &Resolved) -> Option<&'static str> {
    if resolved.too_large {
        Some("too_large")
    } else if !resolved.entries.is_empty() {
        None
    } else if !resolved.secret.is_empty() {
        Some("credential")
    } else if !resolved.linked.is_empty() {
        Some("link")
    } else {
        Some("missing")
    }
}

/// What a worker is told after a fetch placed `resolved` in its worktree.
#[must_use]
pub fn fetched(resolved: &Resolved) -> String {
    use std::fmt::Write as _;
    let mut out = String::from("copied into your worktree (git-ignored, never commit them):\n");
    for item in &resolved.items {
        let _ = writeln!(
            out,
            "- `{}` ({} files, {})",
            item.dest,
            item.files,
            size_text(item.bytes)
        );
    }
    if !resolved.secret.is_empty() {
        let _ = writeln!(
            out,
            "- left out, the name looks like a credential: {}",
            resolved.secret.len()
        );
    }
    out.trim_end().to_owned()
}

#[cfg(test)]
mod tests;
