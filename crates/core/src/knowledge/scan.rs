//! The one-time scan the memory page offers: the person's user-level agent instruction files and
//! the documents below the home folder they reference become proposed reference documents. Each
//! is only a proposal; the person reads, edits and confirms it on the page, nothing is stored
//! silently.

use crate::memory::documents::{self, DocumentInput, MAX_DOCUMENT_CHARS};
use crate::memory::{estimate_tokens, guard};
use serde::Serialize;
use std::path::{Path, PathBuf};

/// The mark set once the person ran or dismissed the scan.
pub const MARK: &str = "instructions_scan";

/// Documents read from a reference, besides PDFs: plain text.
const TEXT_EXTENSIONS: &[&str] = &["md", "markdown", "txt", "rst", "adoc", "org"];

/// The largest file the scan reads, in bytes.
const MAX_FILE_BYTES: u64 = 4 * 1024 * 1024;

/// Why a proposal cannot be confirmed as it is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(tag = "code", rename_all = "snake_case")]
pub enum Problem {
    /// Longer than a document takes; the person shortens it first.
    TooLong { chars: usize, max: usize },
    /// It looks like it contains a secret; the person removes it first.
    Secret { kind: guard::SecretKind },
}

/// One proposed document.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Proposal {
    /// Where it was found, `~/…`.
    pub source: String,
    /// `instructions` (a user-level instruction file) or `referenced` (a file one of them names).
    pub found_as: &'static str,
    pub title: String,
    pub summary: String,
    pub aliases: Vec<String>,
    pub text: String,
    pub tokens: usize,
    /// A document with this source exists already.
    pub known: bool,
    pub problem: Option<Problem>,
}

/// The user-level instruction files of the agent CLIs on this computer, as `env` and `home` say
/// where their folders are.
#[must_use]
pub fn instruction_files(home: &Path, env: &dyn Fn(&str) -> Option<String>) -> Vec<PathBuf> {
    let dir = |var: &str, default: &str| {
        env(var)
            .filter(|d| !d.trim().is_empty())
            .map_or_else(|| home.join(default), PathBuf::from)
    };
    let mut out = Vec::new();
    let claude = dir("CLAUDE_CONFIG_DIR", ".claude").join("CLAUDE.md");
    if claude.is_file() {
        out.push(claude);
    }
    let codex = dir("CODEX_HOME", ".codex");
    if let Some(file) = ["AGENTS.override.md", "AGENTS.md"]
        .iter()
        .map(|n| codex.join(n))
        .find(|f| f.is_file())
    {
        out.push(file);
    }
    for rel in [".gemini/GEMINI.md", ".config/opencode/AGENTS.md"] {
        let file = home.join(rel);
        if file.is_file() {
            out.push(file);
        }
    }
    out
}

/// The skills folders of the agent CLIs on this computer that exist, each once (links resolved):
/// Claude Code (`$CLAUDE_CONFIG_DIR` or `~/.claude`), Codex (`$CODEX_HOME` or `~/.codex`), the
/// shared `~/.agents/skills` (Codex, OpenCode and ACP agents), Gemini CLI (`~/.gemini`),
/// Antigravity (`~/.gemini/config`) and Pi (`~/.pi/agent`). Each skill is a folder in it with a
/// `SKILL.md`.
#[must_use]
pub fn skill_folders(home: &Path, env: &dyn Fn(&str) -> Option<String>) -> Vec<PathBuf> {
    let dir = |var: &str, default: &str| {
        env(var)
            .filter(|d| !d.trim().is_empty())
            .map_or_else(|| home.join(default), PathBuf::from)
    };
    let candidates = [
        dir("CLAUDE_CONFIG_DIR", ".claude").join("skills"),
        dir("CODEX_HOME", ".codex").join("skills"),
        home.join(".agents/skills"),
        home.join(".gemini/skills"),
        home.join(".gemini/config/skills"),
        home.join(".pi/agent/skills"),
    ];
    let mut out: Vec<PathBuf> = Vec::new();
    for folder in candidates {
        if !folder.is_dir() {
            continue;
        }
        let real = folder.canonicalize().unwrap_or_else(|_| folder.clone());
        if !out
            .iter()
            .any(|o| o.canonicalize().unwrap_or_else(|_| o.clone()) == real)
        {
            out.push(folder);
        }
    }
    out
}

/// `path` as `~/…` when it is below `home`.
fn shown(path: &Path, home: &Path) -> String {
    path.strip_prefix(home).map_or_else(
        |_| path.display().to_string(),
        |rel| format!("~/{}", rel.to_string_lossy().replace('\\', "/")),
    )
}

/// The text of a document file: plain text as it is, a PDF's text ([`pdf_text`]). `None` for
/// other kinds, files too large or unreadable.
#[must_use]
pub fn read_document(path: &Path) -> Option<String> {
    let meta = std::fs::metadata(path).ok()?;
    if !meta.is_file() || meta.len() > MAX_FILE_BYTES {
        return None;
    }
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(str::to_ascii_lowercase)?;
    if ext == "pdf" {
        return pdf_text(&std::fs::read(path).ok()?);
    }
    if !TEXT_EXTENSIONS.contains(&ext.as_str()) {
        return None;
    }
    std::fs::read_to_string(path).ok()
}

/// A title, summary and aliases for `text` read from a file called `file_name`: the first
/// Markdown heading (else the file name without extension, words split at `-` and `_`), the first
/// line of prose, and the bare file name as alias when it differs from the title.
#[must_use]
pub fn describe(file_name: &str, text: &str) -> (String, String, Vec<String>) {
    let stem = Path::new(file_name)
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or(file_name);
    let from_name = stem.replace(['-', '_'], " ");
    let heading = text
        .lines()
        .map(str::trim)
        .find_map(|l| l.strip_prefix("# "))
        .map(|h| h.trim().to_owned())
        .filter(|h| !h.is_empty());
    let title: String = heading
        .unwrap_or_else(|| from_name.clone())
        .chars()
        .take(documents::MAX_TITLE_CHARS)
        .collect();
    let summary_line = text
        .lines()
        .map(str::trim)
        .find(|l| {
            !l.is_empty()
                && !l.starts_with('#')
                && !l.starts_with("```")
                && !l.starts_with("---")
                && l.chars().any(char::is_alphabetic)
        })
        .unwrap_or(&title)
        .trim_start_matches(['-', '*', '>', ' '])
        .to_owned();
    let summary: String = if summary_line.chars().count() > 200 {
        format!("{}…", summary_line.chars().take(199).collect::<String>())
    } else {
        summary_line
    };
    let mut aliases = Vec::new();
    if from_name.to_lowercase() != title.to_lowercase() {
        aliases.push(from_name);
    }
    (title, summary, aliases)
}

/// A proposal for the file at `path` with its `text`.
fn proposal(
    path: &Path,
    home: &Path,
    text: &str,
    found_as: &'static str,
    known: &[String],
) -> Proposal {
    let source = shown(path, home);
    let file_name = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("document");
    let (mut title, summary, aliases) = describe(file_name, text);
    if found_as == "instructions" && !text.lines().any(|l| l.trim_start().starts_with("# ")) {
        title = format!("Personal instructions ({file_name})");
    }
    let text = text.trim().to_owned();
    let chars = text.chars().count();
    let problem = if chars > MAX_DOCUMENT_CHARS {
        Some(Problem::TooLong {
            chars,
            max: MAX_DOCUMENT_CHARS,
        })
    } else {
        guard::check(&text)
            .err()
            .map(|kind| Problem::Secret { kind })
    };
    Proposal {
        known: known.contains(&source),
        tokens: estimate_tokens(&text),
        source,
        found_as,
        title,
        summary,
        aliases,
        text,
        problem,
    }
}

/// The proposals for this computer: each instruction file with text, then each document below
/// `home` one of them references that can be read ([`read_document`]), each file once.
/// `known` are the sources of existing documents.
#[must_use]
pub fn scan(home: &Path, env: &dyn Fn(&str) -> Option<String>, known: &[String]) -> Vec<Proposal> {
    let home_text = home.to_string_lossy().into_owned();
    let mut seen: Vec<PathBuf> = Vec::new();
    let mut out = Vec::new();
    for file in instruction_files(home, env) {
        let Ok(text) = std::fs::read_to_string(&file) else {
            continue;
        };
        if text.trim().is_empty() || seen.contains(&file) {
            continue;
        }
        seen.push(file.clone());
        out.push(proposal(&file, home, &text, "instructions", known));
        for rel in crate::carry::refs::home_paths(&text, &home_text) {
            let target = home.join(&rel);
            if seen.contains(&target) {
                continue;
            }
            let Some(content) = read_document(&target) else {
                continue;
            };
            if content.trim().is_empty() {
                continue;
            }
            seen.push(target.clone());
            out.push(proposal(&target, home, &content, "referenced", known));
        }
    }
    out
}

/// The proposal for one document as a document to store.
#[must_use]
pub fn input_of(p: &Proposal) -> DocumentInput {
    DocumentInput {
        title: p.title.clone(),
        summary: p.summary.clone(),
        aliases: p.aliases.clone(),
        text: p.text.clone(),
        source: Some(p.source.clone()),
    }
}

/// The text of a PDF, page by page, or `None` when it has none that can be read (a scan without
/// text, an encrypted file).
#[must_use]
pub fn pdf_text(bytes: &[u8]) -> Option<String> {
    let doc = lopdf::Document::load_mem(bytes).ok()?;
    if doc.is_encrypted() {
        return None;
    }
    let pages: Vec<u32> = doc.get_pages().keys().copied().collect();
    let mut out = String::new();
    for page in pages {
        if let Ok(text) = doc.extract_text(&[page]) {
            let text = text.trim();
            if !text.is_empty() {
                if !out.is_empty() {
                    out.push_str("\n\n");
                }
                out.push_str(text);
            }
        }
    }
    (!out.trim().is_empty()).then_some(out)
}

#[cfg(test)]
mod tests;
