//! Finds where the person keeps reference material by following the references of the
//! instruction files the agents read: the user-level ones ([`super::scan::instruction_files`]) and
//! those of every configured repository's local copy (`CLAUDE.md`, `AGENTS.md`, …). `@path`
//! imports, Markdown links, code spans and plain `~/`, absolute and relative paths are followed to
//! files and folders, at most [`MAX_DEPTH`] steps, each path once.
//!
//! The result is only a list of proposals, each with the chain of references that led to it. The
//! person adopts one ([`adopt`], the memory page or `gitoodo knowledge add`) or dismisses it, and a
//! dismissed one stays dismissed. Discovery itself stores nothing and adds nothing to any prompt.
//! It never follows into a secret: files named like one, credential folders, the sources of
//! checkout files, Gitoodo's own folders, and texts that look like they contain one.
//!
//! The installed agents' skills ([`super::scan::skill_folders`]) are proposed too, each skill
//! folder with the name its `SKILL.md` gives.

use super::folder;
use super::scan::{self, Problem};
use crate::memory::documents::{self, Document, DocumentInput, MAX_DOCUMENT_CHARS};
use crate::memory::{MemoryError, Origin, Store, guard};
use serde::Serialize;
use std::collections::{HashSet, VecDeque};
use std::path::{Component, Path, PathBuf};

/// How many references away from an instruction file a proposal may be.
pub const MAX_DEPTH: usize = 3;
/// The most files read while following references.
const MAX_READ: usize = 300;
/// The largest file read for its references, in bytes.
const MAX_READ_BYTES: u64 = 1024 * 1024;
/// The start of the mark that keeps a dismissed proposal dismissed (`knowledge_marks`).
pub const DISMISSED: &str = "dismissed:";
/// The longest summary made up for an adopted file or folder, in characters.
const AUTO_SUMMARY_CHARS: usize = 160;

/// Instruction files of a repository's local copy, read like the user-level ones.
pub const REPO_INSTRUCTION_FILES: &[&str] = &[
    "CLAUDE.md",
    "CLAUDE.local.md",
    ".claude/CLAUDE.md",
    "AGENTS.md",
    "AGENTS.override.md",
    "GEMINI.md",
];

/// The most installed skills proposed.
const MAX_SKILLS: usize = 200;
/// The most subfolders looked at for the choices offered instead of a folder too broad.
const MAX_CHOICE_LOOKS: usize = 24;
/// The most subfolders offered instead of a folder too broad.
const MAX_CHOICES: usize = 6;

/// What discovery starts from and what it stays out of.
#[derive(Debug, Clone, Default)]
pub struct Context {
    /// The person's home folder.
    pub home: PathBuf,
    /// The instruction files to start from.
    pub starts: Vec<PathBuf>,
    /// The local copies of the configured repositories: followed through, never proposed (their
    /// workers read them in the checkout).
    pub repos: Vec<PathBuf>,
    /// Never followed or proposed, nor anything inside: the checkout-file sources.
    pub excluded: Vec<PathBuf>,
    /// Gitoodo's own configuration and state folders: never followed, proposed or read.
    pub own: Vec<PathBuf>,
    /// The installed agents' skills folders ([`super::scan::skill_folders`]): each skill in them
    /// is a proposal.
    pub skills: Vec<PathBuf>,
}

impl Context {
    /// The places a folder document leaves out unread: checkout-file sources and Gitoodo's own
    /// folders.
    #[must_use]
    pub fn protected(&self) -> Vec<PathBuf> {
        self.excluded.iter().chain(&self.own).cloned().collect()
    }
}

/// The places on this computer a folder document never reads, as [`Context::protected`]:
/// Gitoodo's configuration and state folders and every repository's checkout-file sources. For
/// reading a folder document again, where no discovery context is at hand.
#[must_use]
pub fn protected_places(config_dir: &Path, state_dir: Option<&Path>, home: &Path) -> Vec<PathBuf> {
    let mut out = vec![config_dir.to_path_buf()];
    out.extend(state_dir.map(Path::to_path_buf));
    if let Ok(config) = crate::orchestration::config::Config::load(config_dir) {
        for repo in &config.repos {
            out.extend(
                repo.checkout_files
                    .iter()
                    .map(|file| crate::checkout_files::expand(&file.source, home)),
            );
        }
    }
    out
}

/// A file or a folder.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    File,
    Folder,
}

/// One place discovery proposes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Proposal {
    /// The path as people read it: `~/…` below the home folder.
    pub path: String,
    pub kind: Kind,
    /// The references that led here, first the instruction file, last this path.
    pub chain: Vec<String>,
    /// Bytes: the file's, or the folder's text-like files together.
    pub size: u64,
    /// A folder's text-like files (capped at [`folder::MAX_FILES`]); 1 for a file.
    pub files: usize,
    /// A title to start from.
    pub title: String,
    /// Why it cannot be adopted as it is (a file longer than a document takes).
    pub problem: Option<Problem>,
    /// An installed agent skill (a folder with a `SKILL.md`), found in the agents' skills
    /// folders rather than through a reference.
    pub skill: bool,
}

/// Strips the `\\?\` prefix Windows' `canonicalize` puts in front (`\\?\C:\x` → `C:\x`,
/// `\\?\UNC\host\share` → `\\host\share`), so people see and pass normal paths and Win32 accepts
/// mixed `/` separators.
fn strip_verbatim(text: &str) -> std::borrow::Cow<'_, str> {
    match text.strip_prefix(r"\\?\") {
        Some(rest) => match rest
            .get(..4)
            .filter(|head| head.eq_ignore_ascii_case(r"UNC\"))
        {
            Some(_) => std::borrow::Cow::Owned(format!(r"\\{}", &rest[4..])),
            None => std::borrow::Cow::Borrowed(rest),
        },
        None => std::borrow::Cow::Borrowed(text),
    }
}

fn plain_path(path: &Path) -> std::borrow::Cow<'_, Path> {
    match path.to_str().map(strip_verbatim) {
        Some(std::borrow::Cow::Borrowed(s)) if s.len() == path.as_os_str().len() => {
            std::borrow::Cow::Borrowed(path)
        }
        Some(clean) => std::borrow::Cow::Owned(PathBuf::from(clean.into_owned())),
        None => std::borrow::Cow::Borrowed(path),
    }
}

/// `path` as `~/…` when below `home`, without Windows' `\\?\` verbatim prefix outside it.
#[must_use]
pub fn shown(path: &Path, home: &Path) -> String {
    let path = plain_path(path);
    let home = plain_path(home);
    crate::checkout_files::shown(&path, &home)
}

/// The context for this computer: the user-level instruction files, the instruction files of
/// every configured repository whose local copy is here, and the checkout-file sources and
/// Gitoodo's own folders as places never to enter.
#[must_use]
pub fn context(
    config_dir: &Path,
    state_dir: Option<&Path>,
    home: &Path,
    env: &dyn Fn(&str) -> Option<String>,
) -> Context {
    let mut ctx = Context {
        home: home.to_path_buf(),
        starts: scan::instruction_files(home, env),
        repos: Vec::new(),
        excluded: Vec::new(),
        own: vec![config_dir.to_path_buf()],
        skills: scan::skill_folders(home, env),
    };
    ctx.own.extend(state_dir.map(Path::to_path_buf));
    let Ok(config) = crate::orchestration::config::Config::load(config_dir) else {
        return ctx;
    };
    let accounts = crate::store::settings::load_settings(config_dir)
        .map(|o| o.settings.accounts)
        .unwrap_or_default();
    for repo in &config.repos {
        for file in &repo.checkout_files {
            ctx.excluded
                .push(crate::checkout_files::expand(&file.source, home));
        }
        let Some(account) = accounts.iter().find(|a| a.id == repo.account_id) else {
            continue;
        };
        let copy = config.local_copy(home, &repo.account_id, &account.base_url, &repo.full_name);
        if !copy.path.is_dir() {
            continue;
        }
        ctx.starts.extend(
            REPO_INSTRUCTION_FILES
                .iter()
                .map(|name| copy.path.join(name))
                .filter(|f| f.is_file()),
        );
        ctx.repos.push(copy.path);
    }
    ctx
}

/// Characters that end a path in a text (besides white space).
fn delimiter(c: char) -> bool {
    c.is_whitespace() || "\"'`()[]<>{},;|*".contains(c)
}

/// The words of `text` that may name a path: every word between delimiters, every code span and
/// every Markdown link target (those may hold spaces), `@` imports without the `@`.
fn candidates(text: &str) -> Vec<String> {
    let mut out: Vec<String> = text.split(delimiter).map(str::to_owned).collect();
    for line in text.lines() {
        let mut spans = line.split('`');
        spans.next();
        while let Some(span) = spans.next() {
            out.push(span.to_owned());
            spans.next();
        }
        let mut rest = line;
        while let Some(at) = rest.find("](") {
            let target = &rest[at + 2..];
            let end = target.find(')').unwrap_or(target.len());
            let target = target[..end].trim().trim_matches(['<', '>']);
            let target = target.split(" \"").next().unwrap_or(target);
            out.push(target.replace("%20", " "));
            rest = &rest[at + 2..];
        }
    }
    out
}

fn windows_drive_path(word: &str) -> bool {
    let bytes = word.as_bytes();
    bytes.len() >= 3
        && bytes[0].is_ascii_alphabetic()
        && bytes[1] == b':'
        && matches!(bytes[2], b'/' | b'\\')
}

fn windows_unc_path(word: &str) -> bool {
    let Some(rest) = word.strip_prefix(r"\\") else {
        return false;
    };
    let mut parts = rest.split(['\\', '/']);
    let server = parts.next().unwrap_or_default();
    let share = parts.next().unwrap_or_default();
    !server.is_empty()
        && !matches!(server, "?" | ".")
        && server
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "-._".contains(c))
        && !share.is_empty()
}

/// The paths `text` (a file in `base`) names, resolved: `~/`, `$HOME/` and absolute paths as
/// they are, everything else relative to `base`. Web addresses, anchors and options are no paths.
/// Whether they exist is not checked here.
#[must_use]
pub fn references(text: &str, base: &Path, home: &Path) -> Vec<PathBuf> {
    let mut out: Vec<PathBuf> = Vec::new();
    for word in candidates(text) {
        let word = word.trim().trim_start_matches('@');
        let word = word.trim_end_matches(['.', ':', '!', '?']);
        let word = word.split('#').next().unwrap_or_default();
        let word = strip_verbatim(word);
        let word = word.as_ref();
        if word.is_empty()
            || word.contains("://")
            || word.contains('@')
            || word.starts_with("mailto:")
            || word.starts_with('-')
            || word.contains('=')
            || word.contains('$') && !word.starts_with("$HOME/") && !word.starts_with("${HOME}/")
        {
            continue;
        }
        let path = if let Some(rest) = word
            .strip_prefix("~/")
            .or_else(|| word.strip_prefix("~\\"))
            .or_else(|| word.strip_prefix("$HOME/"))
            .or_else(|| word.strip_prefix("${HOME}/"))
        {
            home.join(rest)
        } else if word.starts_with('/') {
            if word.len() < 2 || word.contains("//") {
                continue;
            }
            PathBuf::from(word)
        } else if windows_drive_path(word) {
            if word.trim_end_matches(['/', '\\']).len() <= 2 {
                continue;
            }
            PathBuf::from(word)
        } else if windows_unc_path(word) {
            PathBuf::from(word.replace('/', r"\"))
        } else if word.contains('/') || folder::text_like(word) {
            base.join(word)
        } else {
            continue;
        };
        if !out.contains(&path) {
            out.push(path);
        }
    }
    out
}

/// Which rule says a path holds a secret, for the person: the rule and what it matched.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "rule", rename_all = "snake_case")]
pub enum SecretRule {
    /// Its name looks like a secret's file (`api.env`, `server.key`, `credentials.json`).
    SecretName { name: String },
    /// It is or lies in a credential folder (`.ssh`, `.aws`, …).
    CredentialFolder { name: String },
    /// It is or lies in the source of a repository's checkout file (`path` as [`shown`]).
    CheckoutSource { path: String },
    /// It is or lies in Gitoodo's own configuration or state.
    Gitoodo,
}

impl std::fmt::Display for SecretRule {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::SecretName { name } => write!(f, "{name} is named like a secret file"),
            Self::CredentialFolder { name } => write!(f, "it lies in the credential folder {name}"),
            Self::CheckoutSource { path } => write!(f, "it is the checkout-file source {path}"),
            Self::Gitoodo => f.write_str("it is Gitoodo's own configuration or state"),
        }
    }
}

/// Canonical `place` (as found paths are), itself when it does not exist.
fn real(place: &Path) -> PathBuf {
    place.canonicalize().unwrap_or_else(|_| place.to_path_buf())
}

/// The rule by which `path` is or lies in a secret place: a file named like a secret, a
/// credential folder, a checkout-file source, Gitoodo's own folders. `None`: none applies.
#[must_use]
pub fn secret_rule(path: &Path, ctx: &Context) -> Option<SecretRule> {
    let text = path.to_string_lossy().replace('\\', "/");
    if crate::project_folder::looks_secret(&text) {
        let name = path
            .file_name()
            .map_or_else(|| text.clone(), |n| n.to_string_lossy().into_owned());
        return Some(SecretRule::SecretName { name });
    }
    if let Some(name) = path.components().find_map(|c| match c {
        Component::Normal(name) if folder::credential_dir(&name.to_string_lossy()) => {
            Some(name.to_string_lossy().into_owned())
        }
        _ => None,
    }) {
        return Some(SecretRule::CredentialFolder { name });
    }
    let home = real_home(ctx);
    if let Some(ex) = ctx
        .excluded
        .iter()
        .map(|ex| real(ex))
        .find(|ex| path.starts_with(ex))
    {
        return Some(SecretRule::CheckoutSource {
            path: shown(&ex, &home),
        });
    }
    ctx.own
        .iter()
        .any(|own| path.starts_with(real(own)))
        .then_some(SecretRule::Gitoodo)
}

/// Whether the folder `path` holds a protected place: a checkout-file source or Gitoodo's folder.
fn holds_protected(path: &Path, ctx: &Context) -> bool {
    ctx.excluded
        .iter()
        .chain(&ctx.own)
        .any(|place| real(place).starts_with(path))
}

/// Whether `path` is or lies in a place never followed: a file named like a secret, a credential
/// folder, an excluded place (or one holding an excluded place, for a folder).
fn blocked(path: &Path, ctx: &Context, dir: bool) -> bool {
    secret_rule(path, ctx).is_some() || (dir && holds_protected(path, ctx))
}

/// A folder too broad to be one reference: the file system root, the home folder or above it.
fn too_broad(path: &Path, home: &Path) -> bool {
    let home = home.canonicalize().unwrap_or_else(|_| home.to_path_buf());
    path.parent().is_none() || home.starts_with(path)
}

/// Folders of the agents' own setup (skills, sessions, worktrees): their CLIs read them
/// themselves, so no folder in them is proposed; a single document there still is.
const AGENT_DIRS: &[&str] = &[".claude", ".agents", ".codex", ".gemini", ".cursor"];

/// Places that hold work, not knowledge, and are never proposed (still followed through):
/// temporary folders, logs and caches, system folders, folders of the agents' own setup, worktree
/// folders, whole git checkouts and places whose names say keys or credentials.
fn not_knowledge(path: &Path, home: &Path, dir: bool) -> bool {
    let home = home.canonicalize().unwrap_or_else(|_| home.to_path_buf());
    let temp = std::env::temp_dir();
    let temp = temp.canonicalize().unwrap_or(temp);
    let roots = [
        PathBuf::from("/tmp"),
        PathBuf::from("/private/tmp"),
        PathBuf::from("/private/var/folders"),
        PathBuf::from("/var/folders"),
        PathBuf::from("/var/tmp"),
        PathBuf::from("/private/var/tmp"),
        temp,
        home.join("Library/Logs"),
        home.join("Library/Caches"),
        home.join("Library/Containers"),
        home.join("Library/Developer"),
        home.join(".cache"),
        home.join(".local/state"),
        home.join("AppData/Local/Temp"),
    ];
    // A root that holds the home folder itself (a test's or sandbox's home) does not count.
    if roots
        .iter()
        .any(|root| path.starts_with(root) && !home.starts_with(root))
    {
        return true;
    }
    if path.components().any(|c| match c {
        Component::Normal(name) => {
            let name = name.to_string_lossy();
            (dir && AGENT_DIRS.contains(&name.as_ref()))
                || name == "worktrees"
                || name == ".worktrees"
        }
        _ => false,
    }) {
        return true;
    }
    // Names that say keys or credentials live there (`app-signing`, `secrets`): never proposed.
    if path.components().any(|c| match c {
        Component::Normal(name) => {
            let name = name.to_string_lossy().to_lowercase();
            [
                "signing",
                "secret",
                "credential",
                "keystore",
                "private-key",
                "private_key",
            ]
            .iter()
            .any(|w| name.contains(w))
        }
        _ => false,
    }) {
        return true;
    }
    if let Ok(rel) = path.strip_prefix(&home) {
        let mut parts = rel.components().filter_map(|c| match c {
            Component::Normal(n) => Some(n.to_string_lossy().into_owned()),
            _ => None,
        });
        let first = parts.next().unwrap_or_default();
        // Inside the home folder: its own top-level folders (Documents, Developer) are places,
        // not one reference; hidden folders hold tools' setup and data; the Library holds
        // applications' data, except the cloud documents.
        if dir && (rel.components().count() == 1 || first.starts_with('.')) {
            return true;
        }
        if first == "Library" && parts.next().as_deref() != Some("Mobile Documents") {
            return true;
        }
    } else if system_top_root(path).is_some_and(|(top, root)| {
        // Outside it: the system's own folders.
        [
            "System",
            "Applications",
            "Library",
            "private",
            "etc",
            "usr",
            "opt",
            "bin",
            "sbin",
            "var",
            "Volumes",
            "dev",
            "cores",
            "nix",
            "proc",
            "sys",
            "Windows",
            "Program Files",
            "Program Files (x86)",
        ]
        .contains(&top.as_str())
            && !home.starts_with(&root)
    }) {
        return true;
    }
    // A git checkout's root folder is code, not one reference; documents in it (a notes or
    // standards repository's files and folders) still are.
    dir && path.join(".git").exists()
}

/// First normal path component after the root (and Windows drive prefix), with the root path up to
/// that component.
fn system_top_root(path: &Path) -> Option<(String, PathBuf)> {
    let mut root = PathBuf::new();
    for comp in path.components() {
        root.push(comp.as_os_str());
        if let Component::Normal(name) = comp {
            return Some((name.to_string_lossy().into_owned(), root));
        }
    }
    None
}

/// Whether `path` is inside (or is) one of the repositories' local copies.
fn in_repo(path: &Path, ctx: &Context) -> bool {
    ctx.repos.iter().any(|r| {
        let r = r.canonicalize().unwrap_or_else(|_| r.clone());
        path.starts_with(&r)
    })
}

/// Whether a file is one discovery reads or proposes: text-like, or a PDF.
fn document_file(path: &Path) -> bool {
    path.file_name()
        .and_then(|n| n.to_str())
        .is_some_and(folder::text_like)
}

fn is_pdf(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("pdf"))
}

/// The text of a file to follow or propose; `None` when it cannot be read, is too large or looks
/// like it contains a secret (then it is neither followed nor proposed).
fn readable_text(path: &Path) -> Option<String> {
    let meta = std::fs::metadata(path).ok()?;
    if !meta.is_file() {
        return None;
    }
    let text = if is_pdf(path) {
        scan::read_document(path)?
    } else {
        if meta.len() > MAX_READ_BYTES {
            return None;
        }
        std::fs::read_to_string(path).ok()?
    };
    if text.trim().is_empty() || guard::check(&text).is_err() {
        return None;
    }
    Some(text)
}

/// A folder's title: the first heading of its `README.md` or `index.md`, else its name with
/// `-` and `_` as spaces.
fn folder_title(path: &Path) -> String {
    for name in ["README.md", "readme.md", "index.md"] {
        if let Ok(text) = std::fs::read_to_string(path.join(name))
            && let Some(h) = text.lines().find_map(|l| l.trim().strip_prefix("# "))
            && !h.trim().is_empty()
        {
            return h.trim().chars().take(documents::MAX_TITLE_CHARS).collect();
        }
    }
    folder_name(path)
}

fn folder_name(path: &Path) -> String {
    path.file_name()
        .map(|n| n.to_string_lossy().replace(['-', '_'], " "))
        .unwrap_or_default()
        .trim()
        .chars()
        .take(documents::MAX_TITLE_CHARS)
        .collect()
}

/// The proposals for `ctx`: each file and folder the instruction files lead to (breadth first),
/// without those `known` (paths of existing documents, as [`shown`] or absolute) or `dismissed`
/// (as [`shown`]).
#[must_use]
pub fn discover(ctx: &Context, known: &[String], dismissed: &[String]) -> Vec<Proposal> {
    let home = &real_home(ctx);
    let mut seen: HashSet<PathBuf> = HashSet::new();
    let mut queue: VecDeque<(PathBuf, usize, Vec<String>)> = VecDeque::new();
    for start in &ctx.starts {
        let Ok(real) = start.canonicalize() else {
            continue;
        };
        if seen.insert(real.clone()) {
            let first = shown(&real, home);
            queue.push_back((real, 0, vec![first]));
        }
    }
    let mut out: Vec<Proposal> = Vec::new();
    let mut read = 0usize;
    while let Some((file, depth, chain)) = queue.pop_front() {
        if depth >= MAX_DEPTH || read >= MAX_READ || is_pdf(&file) {
            continue;
        }
        read += 1;
        let Some(text) = readable_text(&file) else {
            continue;
        };
        let base = file.parent().unwrap_or(home).to_path_buf();
        for target in references(&text, &base, home) {
            let Ok(real) = target.canonicalize() else {
                continue;
            };
            if !seen.insert(real.clone()) {
                continue;
            }
            let dir = real.is_dir();
            if blocked(&real, ctx, dir) || std::fs::metadata(&real).is_err() {
                continue;
            }
            let mut chain = chain.clone();
            chain.push(shown(&real, home));
            let inside = in_repo(&real, ctx);
            if dir {
                let name = real.file_name().map(|n| n.to_string_lossy().into_owned());
                if inside
                    || too_broad(&real, home)
                    || name.as_deref().is_none_or(folder::skipped_dir)
                    || not_knowledge(&real, home, true)
                {
                    continue;
                }
                let (files, size) = folder::survey(&real);
                if files == 0 {
                    continue;
                }
                out.push(Proposal {
                    path: shown(&real, home),
                    kind: Kind::Folder,
                    chain,
                    size,
                    files,
                    title: folder_title(&real),
                    problem: None,
                    skill: false,
                });
                continue;
            }
            if !real.is_file() || !document_file(&real) {
                continue;
            }
            let Some(content) = readable_text(&real) else {
                continue;
            };
            if !inside && !not_knowledge(&real, home, false) {
                let name = real
                    .file_name()
                    .and_then(|n| n.to_str())
                    .unwrap_or("document");
                let (title, _, _) = scan::describe(name, &content);
                let chars = content.trim().chars().count();
                out.push(Proposal {
                    path: shown(&real, home),
                    kind: Kind::File,
                    chain: chain.clone(),
                    size: std::fs::metadata(&real).map_or(0, |m| m.len()),
                    files: 1,
                    title,
                    problem: (chars > MAX_DOCUMENT_CHARS).then_some(Problem::TooLong {
                        chars,
                        max: MAX_DOCUMENT_CHARS,
                    }),
                    skill: false,
                });
            }
            queue.push_back((real, depth + 1, chain));
        }
    }
    let proposed: HashSet<String> = out.iter().map(|p| p.path.clone()).collect();
    out.extend(skills(ctx, &proposed));
    out.retain(|p| {
        let expanded = expand(&p.path, home);
        let absolute = expanded.to_string_lossy();
        let canonical = real(&expanded).to_string_lossy().into_owned();
        !known
            .iter()
            .any(|k| *k == p.path || *k == absolute.as_ref() || *k == canonical)
            && !dismissed.contains(&p.path)
    });
    out
}

/// The `name` of a `SKILL.md`'s frontmatter and its `description` (one line, folded), each
/// `None` when absent or empty.
#[must_use]
pub fn skill_frontmatter(text: &str) -> (Option<String>, Option<String>) {
    let mut lines = text.lines();
    if lines.next().map(str::trim) != Some("---") {
        return (None, None);
    }
    let body: Vec<&str> = lines.take_while(|l| l.trim() != "---").collect();
    let field = |key: &str| -> Option<String> {
        let at = body.iter().position(|l| {
            l.strip_prefix(key)
                .is_some_and(|rest| rest.trim_start().starts_with(':'))
        })?;
        let value = body[at][key.len()..].trim_start()[1..].trim();
        // A block (`>`, `|`) or a value continued on indented lines.
        let mut parts: Vec<&str> = Vec::new();
        if !value.is_empty() && !value.starts_with(['>', '|']) {
            parts.push(value);
        }
        parts.extend(
            body[at + 1..]
                .iter()
                .take_while(|l| l.starts_with(' ') || l.starts_with('\t'))
                .map(|l| l.trim()),
        );
        let joined = parts.join(" ");
        let joined = joined.trim().trim_matches(['"', '\'']).trim().to_owned();
        (!joined.is_empty()).then_some(joined)
    };
    (field("name"), field("description"))
}

/// Whether a skills folder's entry is no skill: hidden (`.trash`, Gitoodo's backups) or a trash.
fn not_a_skill(name: &str) -> bool {
    name.starts_with('.') || name.eq_ignore_ascii_case("trash")
}

/// The installed skills of the agents ([`Context::skills`]): each folder (links followed) with a
/// `SKILL.md`, once, titled with its frontmatter name (or description, or folder name). Never one
/// in a secret place, nor one `proposed` already (as [`shown`]).
fn skills(ctx: &Context, proposed: &HashSet<String>) -> Vec<Proposal> {
    let home = &real_home(ctx);
    let mut out = Vec::new();
    let mut seen: HashSet<PathBuf> = HashSet::new();
    for dir in &ctx.skills {
        let Ok(entries) = std::fs::read_dir(dir) else {
            continue;
        };
        let from = if dir.starts_with(&ctx.home) {
            shown(dir, &ctx.home)
        } else {
            shown(&real(dir), home)
        };
        let mut entries: Vec<_> = entries.flatten().collect();
        entries.sort_by_key(std::fs::DirEntry::file_name);
        for entry in entries {
            if out.len() >= MAX_SKILLS {
                return out;
            }
            if not_a_skill(&entry.file_name().to_string_lossy()) {
                continue;
            }
            let Ok(real) = entry.path().canonicalize() else {
                continue;
            };
            let manifest = real.join("SKILL.md");
            if !real.is_dir() || !manifest.is_file() || blocked(&real, ctx, true) {
                continue;
            }
            if !seen.insert(real.clone()) || proposed.contains(&shown(&real, home)) {
                continue;
            }
            let Some(text) = readable_text(&manifest) else {
                continue;
            };
            let (name, description) = skill_frontmatter(&text);
            let title: String = name
                .or(description)
                .unwrap_or_else(|| folder_name(&real))
                .chars()
                .take(documents::MAX_TITLE_CHARS)
                .collect();
            let (files, size) = folder::survey(&real);
            out.push(Proposal {
                path: shown(&real, home),
                kind: Kind::Folder,
                chain: vec![from.clone(), shown(&real, home)],
                size,
                files,
                title,
                problem: None,
                skill: true,
            });
        }
    }
    out
}

/// The home folder with links resolved, as the canonical paths found are.
fn real_home(ctx: &Context) -> PathBuf {
    ctx.home.canonicalize().unwrap_or_else(|_| ctx.home.clone())
}

/// `path` as typed (`~/…`, absolute) as a path on this computer.
#[must_use]
pub fn expand(path: &str, home: &Path) -> PathBuf {
    let path = path.trim();
    if path == "~" {
        return home.to_path_buf();
    }
    path.strip_prefix("~/")
        .or_else(|| path.strip_prefix("~\\"))
        .map_or_else(
            || PathBuf::from(strip_verbatim(path).into_owned()),
            |rest| home.join(rest),
        )
}

/// What the store knows already: the sources and folders of every document.
///
/// # Errors
/// The read fails.
pub fn known(store: &Store) -> Result<Vec<String>, MemoryError> {
    Ok(store
        .documents()?
        .into_iter()
        .flat_map(|d| [d.source, d.folder])
        .flatten()
        .collect())
}

/// The dismissed proposals' paths.
///
/// # Errors
/// The read fails.
pub fn dismissed(store: &Store) -> Result<Vec<String>, MemoryError> {
    Ok(store
        .knowledge_marks(DISMISSED)?
        .into_iter()
        .filter_map(|k| k.strip_prefix(DISMISSED).map(str::to_owned))
        .collect())
}

/// Dismisses the proposal for `path` (as [`shown`]) for good.
///
/// # Errors
/// The write fails.
pub fn dismiss(store: &mut Store, path: &str) -> Result<(), MemoryError> {
    store.set_knowledge_mark(&format!("{DISMISSED}{}", path.trim()))
}

/// The proposals for this computer: [`context`] and [`discover`] with what the store knows and
/// dismissed.
///
/// # Errors
/// The memory cannot be read.
pub fn proposals(store: &Store, ctx: &Context) -> Result<Vec<Proposal>, MemoryError> {
    Ok(discover(ctx, &known(store)?, &dismissed(store)?))
}

/// Why a path cannot be adopted.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum AdoptProblem {
    /// It does not exist or cannot be read.
    Missing,
    /// Named like a secret, in a credential folder, a checkout-file source or Gitoodo's folder.
    Secret,
    /// Not a text, Markdown or PDF file.
    NotText,
    /// The file system root, the home folder or above.
    TooBroad,
    /// A folder without a readable text-like file.
    EmptyFolder,
}

/// Why [`adopt`] refused a path, with what the person needs to act on it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Refused {
    pub problem: AdoptProblem,
    /// For [`AdoptProblem::Secret`]: the rule that matched and what it matched.
    pub rule: Option<SecretRule>,
    /// For [`AdoptProblem::TooBroad`]: subfolders (as [`shown`]) with text and without anything
    /// that looks like a secret, to pick instead.
    pub choices: Vec<String>,
}

impl From<AdoptProblem> for Refused {
    fn from(problem: AdoptProblem) -> Self {
        Self {
            problem,
            rule: None,
            choices: Vec::new(),
        }
    }
}

/// Why [`adopt`] did nothing.
#[derive(Debug)]
pub enum AdoptError {
    Problem(Refused),
    Memory(MemoryError),
}

impl AdoptError {
    fn problem(problem: AdoptProblem) -> Self {
        Self::Problem(problem.into())
    }
}

impl From<MemoryError> for AdoptError {
    fn from(error: MemoryError) -> Self {
        match error {
            MemoryError::Document(documents::DocumentError::Folder(e)) => Self::problem(match e {
                folder::FolderError::Missing => AdoptProblem::Missing,
                folder::FolderError::Empty => AdoptProblem::EmptyFolder,
            }),
            other => Self::Memory(other),
        }
    }
}

impl std::fmt::Display for AdoptError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Problem(refused) => {
                f.write_str(match refused.problem {
                    AdoptProblem::Missing => "the path does not exist or cannot be read",
                    AdoptProblem::Secret => "the path looks like it holds a secret",
                    AdoptProblem::NotText => "only text, Markdown and PDF files are taken",
                    AdoptProblem::TooBroad => {
                        "the folder is too broad: pick a folder below the home folder"
                    }
                    AdoptProblem::EmptyFolder => "the folder has no text, Markdown or PDF file",
                })?;
                if let Some(rule) = &refused.rule {
                    write!(f, " ({rule}); it is not read")?;
                } else if refused.problem == AdoptProblem::Secret {
                    f.write_str("; it is not read")?;
                }
                if !refused.choices.is_empty() {
                    write!(f, ", for example {}", refused.choices.join(", "))?;
                }
                Ok(())
            }
            Self::Memory(e) => write!(f, "{e}"),
        }
    }
}

/// Subfolders of `dir` to pick instead of it: not hidden, no build, system or credential folder,
/// not protected, with a text-like file and nothing that looks like a secret; at most
/// [`MAX_CHOICES`], of the first [`MAX_CHOICE_LOOKS`] looked at.
fn choices(dir: &Path, ctx: &Context) -> Vec<String> {
    let home = real_home(ctx);
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut entries: Vec<_> = entries
        .flatten()
        .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()))
        .filter(|e| {
            let name = e.file_name().to_string_lossy().into_owned();
            !folder::skipped_dir(&name)
                && !folder::credential_dir(&name)
                && !["Library", "Applications", "Public"].contains(&name.as_str())
        })
        .collect();
    entries.sort_by_key(std::fs::DirEntry::file_name);
    let protected = ctx.protected();
    entries
        .into_iter()
        .take(MAX_CHOICE_LOOKS)
        .map(|e| e.path())
        .filter(|path| !blocked(path, ctx, true) && folder::clean(path, &protected))
        .take(MAX_CHOICES)
        .map(|path| shown(&path, &home))
        .collect()
}

/// `text` cut to one line of at most [`AUTO_SUMMARY_CHARS`].
fn short(text: &str) -> String {
    let line = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if line.chars().count() > AUTO_SUMMARY_CHARS {
        format!(
            "{}…",
            line.chars()
                .take(AUTO_SUMMARY_CHARS - 1)
                .collect::<String>()
        )
    } else {
        line
    }
}

/// Adopts the file or folder at `path` (`~/…` or absolute) as a reference document, as the person
/// confirmed it: a file with its text, a folder with its index. The title is `title` or one made
/// from the file or folder; `aliases` are added to the one made from the name.
///
/// # Errors
/// See [`AdoptProblem`]; the document is refused (a name another document has, too long, a
/// secret in the text) or the write fails.
pub fn adopt(
    store: &mut Store,
    ctx: &Context,
    path: &str,
    title: Option<&str>,
    aliases: &[String],
) -> Result<Document, AdoptError> {
    let home = &real_home(ctx);
    let real = expand(path, home)
        .canonicalize()
        .map_err(|_| AdoptError::problem(AdoptProblem::Missing))?;
    let dir = real.is_dir();
    if dir && too_broad(&real, home) {
        return Err(AdoptError::Problem(Refused {
            problem: AdoptProblem::TooBroad,
            rule: None,
            choices: if real == *home {
                choices(&real, ctx)
            } else {
                Vec::new()
            },
        }));
    }
    // A file that is a secret, or anything inside a secret place, is refused; a folder that only
    // holds such files is taken without them.
    if let Some(rule) = secret_rule(&real, ctx) {
        return Err(AdoptError::Problem(Refused {
            problem: AdoptProblem::Secret,
            rule: Some(rule),
            choices: Vec::new(),
        }));
    }
    let source = Some(shown(&real, home));
    let title = title.map(str::trim).filter(|t| !t.is_empty());
    if dir {
        let protected = ctx.protected();
        let files = folder::scan(&real, &[], &protected).map_err(|e| {
            AdoptError::from(MemoryError::Document(documents::DocumentError::Folder(e)))
        })?;
        let name = folder_name(&real);
        // An agent skill: its name and description from the `SKILL.md`.
        let (skill_name, skill_description) = std::fs::read_to_string(real.join("SKILL.md"))
            .map(|text| skill_frontmatter(&text))
            .unwrap_or_default();
        let made = skill_name.unwrap_or_else(|| folder_title(&real));
        let title = title.map_or(made, str::to_owned);
        let headings: Vec<&str> = files
            .iter()
            .filter(|f| f.skipped.is_none())
            .map(|f| {
                if f.heading.is_empty() {
                    f.path.as_str()
                } else {
                    f.heading.as_str()
                }
            })
            .take(4)
            .collect();
        let readable = files.iter().filter(|f| f.skipped.is_none()).count();
        let summary = short(&skill_description.unwrap_or_else(|| {
            format!(
                "Folder of {readable} file{}: {}",
                if readable == 1 { "" } else { "s" },
                headings.join("; ")
            )
        }));
        let mut all = aliases.to_vec();
        if name.to_lowercase() != title.to_lowercase() && !name.is_empty() {
            all.push(name);
        }
        let input = DocumentInput {
            title,
            summary,
            aliases: all,
            text: String::new(),
            source,
        };
        return Ok(store.add_folder_document(&input, &real, &protected, Origin::Human)?);
    }
    if !document_file(&real) {
        return Err(AdoptError::problem(AdoptProblem::NotText));
    }
    let text = if is_pdf(&real) {
        scan::read_document(&real)
    } else {
        std::fs::read_to_string(&real).ok()
    }
    .ok_or(AdoptError::problem(AdoptProblem::Missing))?;
    let file_name = real
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("document");
    let (made, summary, mut all) = scan::describe(file_name, &text);
    let title = title.map_or(made, str::to_owned);
    all.retain(|a| a.to_lowercase() != title.to_lowercase());
    all.extend(aliases.iter().cloned());
    let input = DocumentInput {
        title,
        summary: short(&summary),
        aliases: all,
        text,
        source,
    };
    Ok(store.add_document(&input, Origin::Human)?)
}

#[cfg(test)]
mod tests;
