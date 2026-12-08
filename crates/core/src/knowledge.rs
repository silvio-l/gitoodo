//! Global knowledge for every AI step: the person's reference documents ([`crate::memory::documents`])
//! as a compact glossary plus the full text of each document the task mentions.
//!
//! Every place that builds a prompt for a model calls [`prompt_section`] (or [`section`] with
//! documents it read already) with the texts of its task: the issue, the idea, the question, the
//! answer. The glossary names every active document (title, aliases, one-line summary) within
//! [`GLOSSARY_TOKENS`]; a document whose title or alias occurs in those texts as a whole word comes
//! in full, within [`FULL_TEXT_TOKENS`] together. Whatever is left out stays one command away:
//! `gitoodo knowledge show <name>` and `gitoodo knowledge search <words>` work on this computer
//! and, for a worker, on every worker machine (the main host answers, see `internal-notes`).
//!
//! A document can be a folder on the main machine ([`folder`]): the glossary names it like any
//! other, its index comes when the task names the folder, and one file's full text when the task
//! names that file. [`discover`] proposes files and folders the agents' instruction files point to;
//! nothing is adopted without the person.
//!
//! [`ENTRY_POINTS`] lists every AI entry point of the audit; a test makes sure each of them calls
//! this builder, so a new one cannot forget it.

use crate::memory::documents::Document;
use crate::memory::{Entry, MemoryError, Status, Store, estimate_tokens};
use serde::{Deserialize, Serialize};
use std::path::Path;

pub mod discover;
pub mod folder;
pub mod scan;

/// Tokens the glossary may take in a prompt: a line per document for a handful of documents.
pub const GLOSSARY_TOKENS: usize = 400;
/// Tokens the full texts of mentioned documents may take together in one prompt.
pub const FULL_TEXT_TOKENS: usize = 8_000;

/// The command that prints a document in full.
pub const SHOW_COMMAND: &str = "gitoodo knowledge show";
/// The command that searches the documents.
pub const SEARCH_COMMAND: &str = "gitoodo knowledge search";

const GLOSSARY_HEAD: &str = "## Reference documents\nThe person's own definitions and standards \
     (Gitoodo memory). When the task uses one of these terms, follow the document; never ask \
     where a term is defined when it is listed here. Full text: `gitoodo knowledge show \
     \"<title>\"`; search: `gitoodo knowledge search <words>`.";

/// Whether `name` occurs in `text` as a whole word (or words), ignoring case: the characters
/// around it are no letters or digits. "Premium" is found in "Premium-Qualität" and "premium
/// apps", not in "premiums".
#[must_use]
pub fn mentions(text: &str, name: &str) -> bool {
    let name = name.trim().to_lowercase();
    if name.is_empty() {
        return false;
    }
    let haystack = text.to_lowercase();
    let mut from = 0;
    while let Some(found) = haystack[from..].find(&name) {
        let start = from + found;
        let end = start + name.len();
        let before = haystack[..start].chars().next_back();
        let after = haystack[end..].chars().next();
        let word = |c: Option<char>| c.is_some_and(char::is_alphanumeric);
        if !word(before) && !word(after) {
            return true;
        }
        from = start + haystack[start..].chars().next().map_or(1, char::len_utf8);
    }
    false
}

/// The documents of `docs` whose title or an alias one of `texts` mentions ([`mentions`]), in
/// the order of `docs`.
#[must_use]
pub fn mentioned<'a>(docs: &'a [Document], texts: &[&str]) -> Vec<&'a Document> {
    docs.iter()
        .filter(|d| d.status == Status::Active)
        .filter(|d| {
            d.names()
                .iter()
                .any(|name| texts.iter().any(|t| mentions(t, name)))
        })
        .collect()
}

/// One glossary line: `- Title (also: a, b): summary`.
fn glossary_line(doc: &Document) -> String {
    if doc.aliases.is_empty() {
        format!("- {}: {}", doc.title, doc.summary)
    } else {
        format!(
            "- {} (also: {}): {}",
            doc.title,
            doc.aliases.join(", "),
            doc.summary
        )
    }
}

/// What [`section`] put into a prompt.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Section {
    /// The rendered text; empty without active documents.
    pub text: String,
    /// The documents the glossary names.
    pub listed: Vec<i64>,
    /// The documents given in full (a folder: its index, or one of its files).
    pub full: Vec<i64>,
    /// The files of folder documents given in full: `Title/path`.
    pub files: Vec<String>,
}

/// The files of active folder documents that one of `texts` names ([`folder::FolderFile::names`]),
/// in the order of `docs` and their index.
#[must_use]
pub fn mentioned_files<'a>(
    docs: &'a [Document],
    texts: &[&str],
) -> Vec<(&'a Document, &'a folder::FolderFile)> {
    docs.iter()
        .filter(|d| d.status == Status::Active && d.folder.is_some())
        .flat_map(|d| d.files.iter().map(move |f| (d, f)))
        .filter(|(_, f)| {
            f.names()
                .iter()
                .any(|name| texts.iter().any(|t| mentions(t, name)))
        })
        .collect()
}

/// The knowledge section for a prompt whose task is `texts`: the glossary of the active `docs`
/// within [`GLOSSARY_TOKENS`] (a line that no longer fits is counted, never cut), then the full
/// text of each mentioned document while all of them fit within [`FULL_TEXT_TOKENS`]; a mentioned
/// one that does not fit is named with the command that prints it. No active document: empty.
#[must_use]
pub fn section(docs: &[Document], texts: &[&str]) -> Section {
    let active: Vec<&Document> = docs.iter().filter(|d| d.status == Status::Active).collect();
    if active.is_empty() {
        return Section::default();
    }
    let mut out = GLOSSARY_HEAD.to_owned();
    let mut listed = Vec::new();
    let mut left_out = 0usize;
    for doc in &active {
        let line = glossary_line(doc);
        if estimate_tokens(&format!("{out}\n{line}")) > GLOSSARY_TOKENS {
            left_out += 1;
            continue;
        }
        out.push('\n');
        out.push_str(&line);
        listed.push(doc.id);
    }
    if left_out > 0 {
        out.push_str(&format!(
            "\n({left_out} more document{} left out for the token budget: `gitoodo knowledge list`.)",
            if left_out == 1 { "" } else { "s" }
        ));
    }
    let mut full = Vec::new();
    let mut spent = 0usize;
    let mut too_long: Vec<String> = Vec::new();
    let mut texts_part = String::new();
    for doc in mentioned(docs, texts) {
        let kind = if doc.folder.is_some() {
            "reference folder, the index of the person's own files"
        } else {
            "reference document, the person's own text"
        };
        let block = format!(
            "\n\n### {} ({kind})\n<reference-document>\n{}\n</reference-document>",
            doc.title, doc.text
        );
        let cost = estimate_tokens(&block);
        if spent + cost > FULL_TEXT_TOKENS {
            too_long.push(doc.title.clone());
            continue;
        }
        spent += cost;
        texts_part.push_str(&block);
        full.push(doc.id);
    }
    let mut files = Vec::new();
    for (doc, file) in mentioned_files(docs, texts) {
        let name = format!("{}/{}", doc.title, file.path);
        let Some(root) = doc.folder.as_deref() else {
            continue;
        };
        // Within the budget by the index's estimate before the file is read at all.
        if spent + file.tokens > FULL_TEXT_TOKENS {
            too_long.push(name);
            continue;
        }
        let Ok(text) = folder::read_file(Path::new(root), &file.path) else {
            continue;
        };
        let block = format!(
            "\n\n### {name} (file of the reference folder \"{}\", the person's own text)\n<reference-document>\n{text}\n</reference-document>",
            doc.title
        );
        let cost = estimate_tokens(&block);
        if spent + cost > FULL_TEXT_TOKENS {
            too_long.push(name);
            continue;
        }
        spent += cost;
        texts_part.push_str(&block);
        if !full.contains(&doc.id) {
            full.push(doc.id);
        }
        files.push(name);
    }
    if !texts_part.is_empty() {
        out.push_str("\n\nThe task mentions these documents; their full text:");
        out.push_str(&texts_part);
    }
    for title in too_long {
        out.push_str(&format!(
            "\n\nThe task mentions \"{title}\", too long to include here: read it with \
             `{SHOW_COMMAND} \"{title}\"` before you rely on it."
        ));
    }
    Section {
        text: out,
        listed,
        full,
        files,
    }
}

/// The knowledge section for a prompt about `texts` from the memory in `config_dir`
/// ([`section`]); the documents given in full count a use. No memory file: empty, and none is
/// created. A memory that cannot be read is logged and the prompt goes without it.
#[must_use]
pub fn prompt_section(config_dir: &Path, texts: &[&str]) -> String {
    match try_prompt_section(config_dir, texts) {
        Ok(text) => text,
        Err(error) => {
            tracing::warn!(event = "knowledge.unreadable", error = %error, "the prompt goes without the reference documents");
            String::new()
        }
    }
}

/// [`prompt_section`], with the error.
///
/// # Errors
/// The memory file cannot be opened, read or written.
pub fn try_prompt_section(config_dir: &Path, texts: &[&str]) -> Result<String, MemoryError> {
    let path = crate::memory::path_in(config_dir);
    if !path.exists() {
        return Ok(String::new());
    }
    let mut store = Store::open(&path)?;
    refresh(&mut store, config_dir);
    let docs = store.active_documents()?;
    let built = section(&docs, texts);
    store.mark_documents_used(&built.full)?;
    Ok(built.text)
}

/// Brings the folder documents' indexes up to date ([`Store::refresh_folders`]), leaving out the
/// same secrets and protected places as when they were added ([`discover::protected_places`]); a
/// failure is logged and the last indexes are used.
fn refresh(store: &mut Store, config_dir: &Path) {
    let home = crate::agent::detect::home_dir().unwrap_or_default();
    let state_dir = crate::paths::state_dir().ok();
    let protected = discover::protected_places(config_dir, state_dir.as_deref(), &home);
    if let Err(error) = store.refresh_folders(&protected) {
        tracing::warn!(event = "knowledge.refresh_failed", error = %error, "the folders keep their last index");
    }
}

/// [`prompt_section`] with the config folder Gitoodo uses; for callers that hold none. No config
/// folder: empty. This crate's own tests never read the developer's memory: empty there.
#[must_use]
pub fn prompt_section_here(texts: &[&str]) -> String {
    if cfg!(test) {
        return String::new();
    }
    crate::paths::config_dir().map_or_else(|_| String::new(), |dir| prompt_section(&dir, texts))
}

/// `section` appended to `prompt` after a blank line; `prompt` unchanged when it is empty.
#[must_use]
pub fn with_section(prompt: String, section: &str) -> String {
    if section.is_empty() {
        prompt
    } else {
        format!("{prompt}\n\n{section}")
    }
}

/// `section` put ahead of `prompt`, for a one-shot whose prompt ends with what to answer: the
/// reference first, then the task. `prompt` unchanged when the section is empty.
#[must_use]
pub fn ahead(section: &str, prompt: String) -> String {
    if section.is_empty() {
        prompt
    } else {
        format!("{section}\n\n---\n\n{prompt}")
    }
}

/// The document called `name`: its title or an alias (ignoring case), or `#<id>` / `<id>`.
#[must_use]
pub fn find<'a>(docs: &'a [Document], name: &str) -> Option<&'a Document> {
    let name = name.trim().trim_matches('"');
    let wanted = name.to_lowercase();
    docs.iter()
        .filter(|d| d.status == Status::Active)
        .find(|d| d.names().iter().any(|n| n.to_lowercase() == wanted))
        .or_else(|| {
            let id: i64 = name.trim_start_matches('#').parse().ok()?;
            docs.iter()
                .find(|d| d.id == id && d.status == Status::Active)
        })
}

/// The file of a folder document called `name`: `<folder title or alias>/<file>`, the file by
/// its relative path or one of its names ([`folder::FolderFile::names`]), ignoring case.
#[must_use]
pub fn find_file<'a>(
    docs: &'a [Document],
    name: &str,
) -> Option<(&'a Document, &'a folder::FolderFile)> {
    let name = name.trim().trim_matches('"');
    for (at, _) in name.match_indices('/') {
        let (doc_name, file_name) = (&name[..at], name[at + 1..].trim());
        let Some(doc) = find(docs, doc_name).filter(|d| d.folder.is_some()) else {
            continue;
        };
        let wanted = file_name.to_lowercase();
        let file = doc.files.iter().filter(|f| f.skipped.is_none()).find(|f| {
            f.path.to_lowercase() == wanted || f.names().iter().any(|n| n.to_lowercase() == wanted)
        });
        if let Some(file) = file {
            return Some((doc, file));
        }
    }
    None
}

/// One search hit: the document and a line of its text around the first word found.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Hit {
    pub id: i64,
    pub title: String,
    pub aliases: Vec<String>,
    pub summary: String,
    pub snippet: String,
    pub score: usize,
    pub tokens: usize,
}

/// The active documents that contain any of `words` (ignoring case), best first: a word in the
/// title or an alias counts most, then the summary, then each occurrence in the text.
#[must_use]
pub fn search(docs: &[Document], words: &[&str]) -> Vec<Hit> {
    let words: Vec<String> = words
        .iter()
        .flat_map(|w| w.split_whitespace())
        .map(str::to_lowercase)
        .filter(|w| !w.is_empty())
        .collect();
    let mut hits: Vec<Hit> = docs
        .iter()
        .filter(|d| d.status == Status::Active)
        .filter_map(|d| {
            let names = d.names().join(" ").to_lowercase();
            let summary = d.summary.to_lowercase();
            let text = d.text.to_lowercase();
            let mut score = 0;
            for w in &words {
                if names.contains(w.as_str()) {
                    score += 10;
                }
                if summary.contains(w.as_str()) {
                    score += 3;
                }
                score += text.matches(w.as_str()).count().min(20);
            }
            (score > 0).then(|| Hit {
                id: d.id,
                title: d.title.clone(),
                aliases: d.aliases.clone(),
                summary: d.summary.clone(),
                snippet: snippet(&d.text, &words),
                score,
                tokens: d.tokens,
            })
        })
        .collect();
    hits.sort_by(|a, b| b.score.cmp(&a.score).then(a.title.cmp(&b.title)));
    hits
}

/// The line of `text` with the first of `words`, at most 160 characters.
fn snippet(text: &str, words: &[String]) -> String {
    let line = text
        .lines()
        .find(|l| {
            let l = l.to_lowercase();
            words.iter().any(|w| l.contains(w.as_str()))
        })
        .or_else(|| text.lines().find(|l| !l.trim().is_empty()))
        .unwrap_or_default()
        .trim();
    if line.chars().count() > 160 {
        format!("{}…", line.chars().take(159).collect::<String>())
    } else {
        line.to_owned()
    }
}

/// What `gitoodo knowledge` asks: on this computer from the memory file, for a worker through
/// the dispatcher, on a worker machine from the main host.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "query", rename_all = "snake_case")]
pub enum Query {
    /// Every active document: title, aliases, summary, size.
    List,
    /// One document in full.
    Show { name: String },
    /// The documents with any of the words.
    Search { words: Vec<String> },
}

impl Query {
    /// The size of the asker's own input, for the request limits.
    #[must_use]
    pub fn size(&self) -> usize {
        match self {
            Self::List => 0,
            Self::Show { name } => name.len(),
            Self::Search { words } => words.iter().map(String::len).sum(),
        }
    }
}

/// Start of a refused knowledge query; built from fixed texts and the asker's own words only.
pub const NOT_FOUND: &str = "no reference document: ";

/// The answer to `query` from the active `docs`, as text (`json`: as JSON).
///
/// # Errors
/// [`Query::Show`] of a name no document has, starting with [`NOT_FOUND`].
pub fn answer_from(docs: &[Document], query: &Query, json: bool) -> Result<String, String> {
    let active: Vec<Document> = docs
        .iter()
        .filter(|d| d.status == Status::Active)
        .cloned()
        .collect();
    match query {
        Query::List => {
            if json {
                let list: Vec<serde_json::Value> = active
                    .iter()
                    .map(|d| {
                        serde_json::json!({
                            "id": d.id, "title": d.title, "aliases": d.aliases,
                            "summary": d.summary, "tokens": d.tokens,
                            "folder": d.folder.is_some(),
                        })
                    })
                    .collect();
                return Ok(serde_json::Value::Array(list).to_string());
            }
            if active.is_empty() {
                return Ok(
                    "No reference documents. A person adds them on the memory page \
                           (Settings → AI agents → Memory)."
                        .into(),
                );
            }
            let mut out = String::new();
            for d in &active {
                out.push_str(&glossary_line(d));
                out.push_str(&format!(" [#{}, ≈ {} tokens]\n", d.id, d.tokens));
            }
            Ok(out.trim_end().to_owned())
        }
        Query::Show { name } => {
            if find(&active, name).is_none()
                && let Some((doc, file)) = find_file(&active, name)
            {
                return show_file(doc, file, json);
            }
            let Some(doc) = find(&active, name) else {
                let near: Vec<String> = search(&active, &[name.as_str()])
                    .into_iter()
                    .take(3)
                    .map(|h| format!("\"{}\"", h.title))
                    .collect();
                return Err(if near.is_empty() {
                    format!(
                        "{NOT_FOUND}none is called \"{name}\"; `gitoodo knowledge list` shows them"
                    )
                } else {
                    format!(
                        "{NOT_FOUND}none is called \"{name}\"; close: {}",
                        near.join(", ")
                    )
                });
            };
            if json {
                return Ok(serde_json::json!({
                    "id": doc.id, "title": doc.title, "aliases": doc.aliases,
                    "summary": doc.summary, "text": doc.text, "tokens": doc.tokens,
                    "updated": doc.updated, "folder": doc.folder.is_some(),
                })
                .to_string());
            }
            let aliases = if doc.aliases.is_empty() {
                String::new()
            } else {
                format!("Also: {}\n", doc.aliases.join(", "))
            };
            Ok(format!(
                "# {}\n{aliases}Summary: {}\n\n{}",
                doc.title, doc.summary, doc.text
            ))
        }
        Query::Search { words } => {
            let words: Vec<&str> = words.iter().map(String::as_str).collect();
            let hits = search(&active, &words);
            if json {
                return Ok(serde_json::to_string(&hits).unwrap_or_else(|_| "[]".into()));
            }
            if hits.is_empty() {
                return Ok(format!(
                    "No reference document contains {}.",
                    words.join(" ")
                ));
            }
            let mut out = String::new();
            for h in hits {
                out.push_str(&format!(
                    "- {} [#{}]: {}\n    {}\n",
                    h.title, h.id, h.summary, h.snippet
                ));
            }
            out.push_str(&format!("Full text: `{SHOW_COMMAND} \"<title>\"`."));
            Ok(out)
        }
    }
}

/// The answer to `show <folder>/<file>`: the file's text, read now on this computer.
fn show_file(doc: &Document, file: &folder::FolderFile, json: bool) -> Result<String, String> {
    let name = format!("{}/{}", doc.title, file.path);
    let text = doc
        .folder
        .as_deref()
        .and_then(|root| folder::read_file(Path::new(root), &file.path).ok())
        .ok_or_else(|| format!("{NOT_FOUND}\"{name}\" cannot be read now"))?;
    if json {
        return Ok(serde_json::json!({
            "id": doc.id, "title": doc.title, "file": file.path, "heading": file.heading,
            "text": text, "tokens": estimate_tokens(&text),
        })
        .to_string());
    }
    Ok(format!(
        "# {name}\nFrom the reference folder \"{}\".\n\n{text}",
        doc.title
    ))
}

/// [`answer_from`] against the memory in `config_dir`; [`Query::Show`] counts a use. No memory
/// file: no documents (none is created).
///
/// # Errors
/// The memory cannot be read, or no document has the name.
pub fn answer(config_dir: &Path, query: &Query, json: bool) -> Result<String, String> {
    let path = crate::memory::path_in(config_dir);
    if !path.exists() {
        return answer_from(&[], query, json);
    }
    let mut store = Store::open(&path).map_err(|e| e.to_string())?;
    refresh(&mut store, config_dir);
    let docs = store.active_documents().map_err(|e| e.to_string())?;
    let out = answer_from(&docs, query, json)?;
    if let Query::Show { name } = query
        && let Some(id) = find(&docs, name)
            .map(|d| d.id)
            .or_else(|| find_file(&docs, name).map(|(d, _)| d.id))
        && let Err(error) = store.mark_documents_used(&[id])
    {
        tracing::warn!(event = "knowledge.use_not_counted", error = %error);
    }
    Ok(out)
}

/// File names a pointer entry may name: documents a person writes.
const DOCUMENT_EXTENSIONS: &[&str] = &[
    "md", "markdown", "txt", "pdf", "rst", "adoc", "org", "html", "docx",
];

/// The file a memory entry points to when it is only a pointer ("the standard is in
/// `infra/premium.md` of the config repository") and that file cannot be read on this computer:
/// a pointer a machine cannot follow is no knowledge, so the memory page asks to take the content
/// over. Paths below the home folder (`~/…`, `$HOME/…`) and absolute paths are checked; a relative
/// path with a folder in an entry for every repository counts as unreadable unless it exists below
/// the home folder (an entry of one repository means a file of its checkout, which workers read).
/// `None`: no document path, or one that is readable.
#[must_use]
pub fn unreadable_target(entry: &Entry, home: &Path) -> Option<String> {
    if entry.status != Status::Active && entry.status != Status::Proposed {
        return None;
    }
    let mut first_missing = None;
    for raw in entry.text.split_whitespace() {
        let word = raw.trim_matches(|c: char| {
            matches!(
                c,
                '`' | '"'
                    | '\''
                    | '('
                    | ')'
                    | '['
                    | ']'
                    | ','
                    | ';'
                    | '!'
                    | '?'
                    | '<'
                    | '>'
                    | '„'
                    | '“'
                    | '‚'
                    | '‘'
                    | '’'
                    | '”'
            )
        });
        let word = word.trim_end_matches(['.', ':']);
        let Some((_, ext)) = word.rsplit_once('.') else {
            continue;
        };
        if !DOCUMENT_EXTENSIONS.contains(&ext.to_ascii_lowercase().as_str()) || word.contains("://")
        {
            continue;
        }
        let path = if let Some(rest) = word
            .strip_prefix("~/")
            .or_else(|| word.strip_prefix("$HOME/"))
            .or_else(|| word.strip_prefix("${HOME}/"))
        {
            home.join(rest)
        } else if Path::new(word).is_absolute() {
            Path::new(word).to_path_buf()
        } else if entry.scope == crate::memory::Scope::Global && word.contains('/') {
            home.join(word)
        } else {
            continue;
        };
        if std::fs::File::open(&path).is_ok() {
            return None;
        }
        first_missing.get_or_insert_with(|| word.to_owned());
    }
    first_missing
}

/// Every AI entry point of the audit (`internal-notes`): the source file that builds
/// its prompt, relative to the repository root, and what it is. Each calls the shared builder
/// ([`prompt_section`], [`try_prompt_section`], [`prompt_section_here`] or [`section`]).
pub const ENTRY_POINTS: &[(&str, &str)] = &[
    (
        "crates/cli/src/dispatcher.rs",
        "worker brief (this computer and worker machines) and automations",
    ),
    (
        "src-tauri/src/agent.rs",
        "the app's one-shots (task title, bug report sort, inquiry draft and translation, reply \
         draft) and the question-card chat",
    ),
    ("src-tauri/src/labels.rs", "idea interview"),
    ("crates/core/src/triage/pass.rs", "triage"),
    ("crates/core/src/pr_review/job.rs", "pull request review"),
    ("src-tauri/src/orchestrator_chat.rs", "orchestrator chat"),
    (
        "src-tauri/src/agent_session.rs",
        "agent session in a terminal",
    ),
    (
        "src-tauri/src/stall_session.rs",
        "session on a stalled issue",
    ),
    ("src-tauri/src/release_session.rs", "release session"),
    ("crates/core/src/task_title.rs", "task title (library path)"),
];

/// Files that start a model with a prompt one of the [`ENTRY_POINTS`] built: the file and the
/// text that shows the hand-over. The contract test accepts them through that text.
pub const BUILT_ELSEWHERE: &[(&str, &str)] = &[
    ("crates/cli/src/dispatcher_resolver.rs", "brief_for("),
    ("src-tauri/src/inquiry.rs", "crate::agent::role_ask_"),
    ("src-tauri/src/reply.rs", "crate::agent::role_ask_"),
    ("crates/core/src/pr_review/run.rs", "job.knowledge"),
    (
        "crates/core/src/orchestrator_chat/launch.rs",
        "config.knowledge",
    ),
];

/// Files that define a way to start a model and build no prompt themselves.
pub const PRIMITIVES: &[&str] = &[
    "crates/core/src/agent/once.rs",
    "crates/core/src/agent_session/launch.rs",
    "crates/core/src/triage/agent.rs",
];

#[cfg(test)]
mod tests;
