//! A reference document that is a folder on the main machine: its text-like files, kept as a
//! small index (relative name and a one-line heading each, no AI call) instead of their text.
//!
//! The glossary names the folder like any document (title, aliases, summary). The index comes
//! along only when the task names the folder, and with `gitoodo knowledge show <folder>`; a file's
//! full text only when the task names that file (its heading, its name) or with
//! `gitoodo knowledge show <folder>/<file>`. The files are read on the main machine, each time
//! fresh; the index is read again for a file whose size or modification time changed.
//!
//! Hidden folders, version control and build folders are not looked into. What looks like a
//! secret is left out and listed as left out, never read: files named like one
//! ([`crate::project_folder::looks_secret`]), credential folders ([`CREDENTIAL_DIRS`]), the
//! places the caller protects (checkout-file sources, Gitoodo's own folders). A file whose text
//! looks like it contains one ([`guard::check`]) is left out too. Caps per file and per folder
//! keep the work and the index small (`internal-notes` → "Folders").

use crate::memory::{estimate_tokens, guard};
use serde::{Deserialize, Serialize};
use std::path::{Component, Path, PathBuf};

/// The most files the index lists.
pub const MAX_FILES: usize = 200;
/// How deep below the folder files are looked for.
pub const MAX_DEPTH: usize = 4;
/// The largest text file read, in bytes; a PDF may be [`MAX_PDF_BYTES`].
pub const MAX_FILE_BYTES: u64 = 1024 * 1024;
/// The largest PDF read, in bytes.
pub const MAX_PDF_BYTES: u64 = 4 * 1024 * 1024;
/// The most bytes read for one folder's index; files beyond are left out.
pub const MAX_FOLDER_BYTES: u64 = 16 * 1024 * 1024;
/// The longest text of one file given in full, in characters (as a document's).
pub const MAX_FILE_CHARS: usize = crate::memory::documents::MAX_DOCUMENT_CHARS;
/// Tokens the rendered index may take.
pub const INDEX_TOKENS: usize = 1_500;
/// The longest heading in the index, in characters.
const MAX_HEADING_CHARS: usize = 100;
/// The most directory entries looked at for one folder, so a huge tree costs little.
const MAX_ENTRIES: usize = 5_000;

/// Text-like files a folder document reads (and PDFs, for their text).
pub const TEXT_EXTENSIONS: &[&str] = &["md", "markdown", "txt", "rst", "adoc", "org", "pdf"];

/// The most entries listed as left out because they look like secrets; more are not listed.
pub const MAX_LEFT_OUT: usize = 100;

/// Folders that hold credentials: nothing in them is read, and a folder document lists them as
/// left out.
pub const CREDENTIAL_DIRS: &[&str] = &[
    ".ssh",
    ".gnupg",
    ".aws",
    ".azure",
    ".kube",
    ".docker",
    ".password-store",
    ".appstoreconnect",
    "private_keys",
    "Keychains",
    "gcloud",
];

/// Folders never looked into besides hidden ones: version control and build output.
pub const SKIPPED_DIRS: &[&str] = &[
    "node_modules",
    "target",
    "dist",
    "build",
    "out",
    "vendor",
    "__pycache__",
    "venv",
    "Pods",
    "DerivedData",
    "CVS",
];

/// Names too common to pull a file's text into a prompt by themselves.
const GENERIC_NAMES: &[&str] = &[
    "readme",
    "index",
    "notes",
    "note",
    "todo",
    "draft",
    "main",
    "changelog",
    "license",
    "overview",
    "introduction",
    "summary",
    "contents",
    "untitled",
];

/// Why a file is in the folder but not in the index.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Skip {
    /// Its text looks like it contains a secret.
    Secret,
    /// Its name looks like a secret's (`api.env`, `server.key`), or it is a credential folder
    /// (the path ends in `/`): never read.
    SecretName,
    /// A place the caller protects, a checkout-file source or Gitoodo's own folder: never read.
    Protected,
    /// Larger than a file is read, or longer than [`MAX_FILE_CHARS`].
    TooLarge,
    /// No text could be read (a PDF without a text layer, not UTF-8).
    NoText,
}

/// One file of a folder document.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FolderFile {
    /// Relative to the folder, `/`-separated.
    pub path: String,
    /// The file's first heading, else its first line; empty when skipped.
    #[serde(default)]
    pub heading: String,
    pub size: u64,
    /// Modification time in milliseconds since 1970.
    #[serde(default)]
    pub modified: i64,
    #[serde(default)]
    pub tokens: usize,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub skipped: Option<Skip>,
}

impl FolderFile {
    /// Left out because it looks like a secret, by its name, its place or its text.
    #[must_use]
    pub fn secret(&self) -> bool {
        matches!(
            self.skipped,
            Some(Skip::Secret | Skip::SecretName | Skip::Protected)
        )
    }

    /// A file or folder left out unread (its name, a credential folder, a protected place).
    fn left_out(path: String, skip: Skip) -> Self {
        Self {
            path,
            heading: String::new(),
            size: 0,
            modified: 0,
            tokens: 0,
            skipped: Some(skip),
        }
    }

    /// The names a task may call this file by: the relative path, the file name, the name without
    /// extension (words split at `-` and `_`) and the heading; names shorter than four characters
    /// and generic ones ("README", "Overview") are left out. A skipped file has none.
    #[must_use]
    pub fn names(&self) -> Vec<String> {
        if self.skipped.is_some() {
            return Vec::new();
        }
        let file = self.path.rsplit('/').next().unwrap_or(&self.path);
        let stem = Path::new(file)
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or(file)
            .replace(['-', '_'], " ");
        let mut out: Vec<String> = Vec::new();
        for name in [self.path.as_str(), file, stem.trim(), self.heading.trim()] {
            let lower = name.to_lowercase();
            let generic = GENERIC_NAMES.contains(&lower.as_str())
                || GENERIC_NAMES
                    .iter()
                    .any(|g| lower == format!("{g}.md") || lower == format!("{g}.txt"));
            if name.chars().count() < 4 || generic || out.iter().any(|n| n.to_lowercase() == lower)
            {
                continue;
            }
            out.push(name.to_owned());
        }
        out
    }
}

/// Why a folder cannot be a document.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum FolderError {
    #[error("the folder does not exist or cannot be read")]
    Missing,
    #[error("the folder has no text, Markdown or PDF file that can be read")]
    Empty,
}

/// Milliseconds since 1970 of a file's modification time; 0 when unknown.
fn modified_ms(meta: &std::fs::Metadata) -> i64 {
    meta.modified()
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .and_then(|d| i64::try_from(d.as_millis()).ok())
        .unwrap_or(0)
}

/// Whether a file called `name` is a text-like file a folder document reads.
#[must_use]
pub fn text_like(name: &str) -> bool {
    Path::new(name)
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| TEXT_EXTENSIONS.contains(&e.to_ascii_lowercase().as_str()))
}

/// Whether a folder called `name` is never looked into: hidden, version control, build output.
#[must_use]
pub fn skipped_dir(name: &str) -> bool {
    name.starts_with('.') || SKIPPED_DIRS.contains(&name)
}

/// Whether a folder called `name` holds credentials ([`CREDENTIAL_DIRS`]).
#[must_use]
pub fn credential_dir(name: &str) -> bool {
    CREDENTIAL_DIRS.contains(&name)
}

/// What [`walk`] found below a folder.
struct Walk {
    /// Text-like files to read, relative and `/`-separated, sorted, with their metadata.
    files: Vec<(String, std::fs::Metadata)>,
    /// What was left out unread because it looks like a secret, at most [`MAX_LEFT_OUT`], sorted.
    left_out: Vec<FolderFile>,
}

/// The text-like files below `root` with their metadata: within [`MAX_DEPTH`], hidden, version
/// control and build folders and links skipped. Files named like a secret, credential folders
/// and the `protected` places (absolute, links resolved) are left out unread and listed; a
/// hidden file or folder only when it is one of those.
fn walk(root: &Path, protected: &[PathBuf]) -> Walk {
    let mut found = Walk {
        files: Vec::new(),
        left_out: Vec::new(),
    };
    let leave = |found: &mut Walk, path: String, skip: Skip| {
        if found.left_out.len() < MAX_LEFT_OUT {
            found.left_out.push(FolderFile::left_out(path, skip));
        }
    };
    let real_root = root.canonicalize().unwrap_or_else(|_| root.to_path_buf());
    let mut stack: Vec<(PathBuf, String, usize)> = vec![(real_root, String::new(), 0)];
    let mut looked = 0usize;
    'dirs: while let Some((dir, rel, depth)) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        let mut entries: Vec<_> = entries.flatten().collect();
        entries.sort_by_key(std::fs::DirEntry::file_name);
        for entry in entries {
            looked += 1;
            if looked > MAX_ENTRIES {
                break 'dirs;
            }
            let name = entry.file_name().to_string_lossy().into_owned();
            let Ok(kind) = entry.file_type() else {
                continue;
            };
            let path = if rel.is_empty() {
                name.clone()
            } else {
                format!("{rel}/{name}")
            };
            let full = entry.path();
            let guarded = protected.iter().any(|p| full.starts_with(p));
            if kind.is_dir() {
                if credential_dir(&name) {
                    leave(&mut found, format!("{path}/"), Skip::SecretName);
                } else if guarded {
                    leave(&mut found, format!("{path}/"), Skip::Protected);
                } else if !skipped_dir(&name) && depth + 1 < MAX_DEPTH {
                    stack.push((full, path, depth + 1));
                }
                continue;
            }
            if !kind.is_file() {
                continue;
            }
            if crate::project_folder::looks_secret(&path) {
                leave(&mut found, path, Skip::SecretName);
                continue;
            }
            if name.starts_with('.') || !text_like(&name) {
                continue;
            }
            if guarded {
                leave(&mut found, path, Skip::Protected);
                continue;
            }
            if let Ok(meta) = entry.metadata() {
                found.files.push((path, meta));
            }
        }
    }
    found.files.sort_by(|a, b| a.0.cmp(&b.0));
    found.left_out.sort_by(|a, b| a.path.cmp(&b.path));
    found
}

/// How many text-like files `root` has and their bytes, without reading them; for the
/// discovery's proposals.
#[must_use]
pub fn survey(root: &Path) -> (usize, u64) {
    let files = walk(root, &[]).files;
    let bytes = files.iter().map(|(_, m)| m.len()).sum();
    (files.len().min(MAX_FILES), bytes)
}

/// Whether `root` has a text-like file and nothing that looks like a secret by name or place;
/// no file is read.
#[must_use]
pub fn clean(root: &Path, protected: &[PathBuf]) -> bool {
    let found = walk(root, protected);
    !found.files.is_empty() && found.left_out.is_empty()
}

/// The first heading of `text` (`# …` at any level), else its first line with letters; one line,
/// at most [`MAX_HEADING_CHARS`].
#[must_use]
pub fn heading(text: &str) -> String {
    let line = text
        .lines()
        .map(str::trim)
        .find(|l| {
            l.starts_with('#')
                && l.trim_start_matches('#')
                    .trim()
                    .chars()
                    .any(char::is_alphanumeric)
        })
        .map(|l| l.trim_start_matches('#').trim())
        .or_else(|| {
            text.lines()
                .map(str::trim)
                .find(|l| l.chars().any(char::is_alphanumeric))
        })
        .unwrap_or_default();
    let line = line.split_whitespace().collect::<Vec<_>>().join(" ");
    if line.chars().count() > MAX_HEADING_CHARS {
        format!(
            "{}…",
            line.chars().take(MAX_HEADING_CHARS - 1).collect::<String>()
        )
    } else {
        line
    }
}

/// The text of a file of a folder: plain text as it is, a PDF's text. `Err` says why not.
fn read_text(path: &Path, size: u64) -> Result<String, Skip> {
    let pdf = path
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("pdf"));
    if size > if pdf { MAX_PDF_BYTES } else { MAX_FILE_BYTES } {
        return Err(Skip::TooLarge);
    }
    let text = if pdf {
        let bytes = std::fs::read(path).map_err(|_| Skip::NoText)?;
        super::scan::pdf_text(&bytes).ok_or(Skip::NoText)?
    } else {
        std::fs::read_to_string(path).map_err(|_| Skip::NoText)?
    };
    let text = text.trim().to_owned();
    if text.is_empty() {
        return Err(Skip::NoText);
    }
    if text.chars().count() > MAX_FILE_CHARS {
        return Err(Skip::TooLarge);
    }
    if guard::check(&text).is_err() {
        return Err(Skip::Secret);
    }
    Ok(text)
}

/// The index of the folder at `root`: each text-like file once, sorted by path, at most
/// [`MAX_FILES`] and [`MAX_FOLDER_BYTES`] read. A file whose size and modification time are those
/// of `previous` keeps its entry without being read again. Files named like a secret, credential
/// folders and the `protected` places (absolute: checkout-file sources, Gitoodo's folders) are
/// listed as left out and never read.
///
/// # Errors
/// The folder cannot be read, or has no file that can be read.
pub fn scan(
    root: &Path,
    previous: &[FolderFile],
    protected: &[PathBuf],
) -> Result<Vec<FolderFile>, FolderError> {
    if !root.is_dir() || std::fs::read_dir(root).is_err() {
        return Err(FolderError::Missing);
    }
    let protected: Vec<PathBuf> = protected
        .iter()
        .map(|p| p.canonicalize().unwrap_or_else(|_| p.clone()))
        .collect();
    let found = walk(root, &protected);
    let mut out = Vec::new();
    let mut read = 0u64;
    for (path, meta) in found.files {
        if out.len() >= MAX_FILES {
            break;
        }
        let size = meta.len();
        let modified = modified_ms(&meta);
        if let Some(old) = previous
            .iter()
            .find(|f| f.path == path && f.size == size && f.modified == modified)
        {
            out.push(old.clone());
            continue;
        }
        if read + size > MAX_FOLDER_BYTES {
            continue;
        }
        read += size;
        let file = match read_text(&root.join(&path), size) {
            Ok(text) => FolderFile {
                heading: heading(&text),
                tokens: estimate_tokens(&text),
                path,
                size,
                modified,
                skipped: None,
            },
            Err(skip) => FolderFile {
                path,
                heading: String::new(),
                size,
                modified,
                tokens: 0,
                skipped: Some(skip),
            },
        };
        out.push(file);
    }
    if out.iter().all(|f| f.skipped.is_some()) {
        return Err(FolderError::Empty);
    }
    out.extend(found.left_out);
    out.sort_by(|a, b| a.path.cmp(&b.path));
    Ok(out)
}

/// The index as text, within [`INDEX_TOKENS`]: one line per readable file (`- path: heading
/// [≈ n tokens]`), the files left out counted, and how to read one in full. A line whose text
/// looks like a secret is left out.
#[must_use]
pub fn render_index(title: &str, files: &[FolderFile]) -> String {
    let readable: Vec<&FolderFile> = files.iter().filter(|f| f.skipped.is_none()).collect();
    let mut out = format!(
        "Folder with {} file{}. A file's full text: `{} \"{title}/<file>\"`.",
        readable.len(),
        if readable.len() == 1 { "" } else { "s" },
        super::SHOW_COMMAND
    );
    let mut left_out = 0usize;
    for file in &readable {
        let line = if file.heading.is_empty() {
            format!("- {} [≈ {} tokens]", file.path, file.tokens)
        } else {
            format!(
                "- {}: {} [≈ {} tokens]",
                file.path, file.heading, file.tokens
            )
        };
        // Room is kept for the two closing notes.
        if guard::check(&line).is_err()
            || estimate_tokens(&format!("{out}\n{line}")) + 40 > INDEX_TOKENS
        {
            left_out += 1;
            continue;
        }
        out.push('\n');
        out.push_str(&line);
    }
    if left_out > 0 {
        out.push_str(&format!(
            "\n({left_out} more file{} not listed here.)",
            if left_out == 1 { "" } else { "s" }
        ));
    }
    let skipped = files.len() - readable.len();
    if skipped > 0 {
        out.push_str(&format!(
            "\n({skipped} file{} skipped: too large, no text, or what looks like a secret.)",
            if skipped == 1 { "" } else { "s" }
        ));
    }
    out
}

/// The text of the file `rel` of the folder `root`, read now: only a listed kind of file inside
/// the folder (no `..`, no link out of it), within the caps, without a secret.
///
/// # Errors
/// Why it cannot be given.
pub fn read_file(root: &Path, rel: &str) -> Result<String, Skip> {
    let rel_path = Path::new(rel);
    if rel.is_empty()
        || rel_path
            .components()
            .any(|c| !matches!(c, Component::Normal(_)))
        || rel
            .split('/')
            .any(|part| part.starts_with('.') || credential_dir(part))
        || !text_like(rel)
        || crate::project_folder::looks_secret(rel)
    {
        return Err(Skip::NoText);
    }
    let path = root.join(rel_path);
    let (Ok(real), Ok(real_root)) = (path.canonicalize(), root.canonicalize()) else {
        return Err(Skip::NoText);
    };
    if !real.starts_with(&real_root) {
        return Err(Skip::NoText);
    }
    let meta = std::fs::metadata(&real).map_err(|_| Skip::NoText)?;
    if !meta.is_file() {
        return Err(Skip::NoText);
    }
    read_text(&real, meta.len())
}

#[cfg(test)]
mod tests;
