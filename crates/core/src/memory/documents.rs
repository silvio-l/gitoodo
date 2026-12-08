//! Reference documents: the person's longer global knowledge, such as what "Premium" means for
//! their apps or a house standard, kept in full in the memory itself.
//!
//! A pointer to a file ("the standard is in `x.md` of some repository") is no knowledge on a
//! machine that cannot read that file. A document therefore keeps its whole text, with a title, a
//! one-line summary and the aliases a task may call it by ("Premium", "Premium-Qualität"). Every
//! AI step gets the compact glossary and the full text of each document its task mentions
//! ([`crate::knowledge`]); workers and agent sessions fetch the rest with
//! `gitoodo knowledge show|search`.
//!
//! Documents live in `memory.sqlite` (schema version 8) beside the entries, global only, with a
//! history of every version. Only a person writes them: the memory optimisation never sees them
//! as entries, so it can neither merge, shorten nor archive one.

use super::{MemoryError, Origin, Status, Store, guard, now, restrict_status};
use rusqlite::{Connection, OptionalExtension, Row, params};
use serde::{Deserialize, Serialize};

/// The longest title, in characters.
pub const MAX_TITLE_CHARS: usize = 120;
/// The longest summary, in characters: one line for the glossary.
pub const MAX_SUMMARY_CHARS: usize = 300;
/// The most aliases a document takes.
pub const MAX_ALIASES: usize = 16;
/// The longest alias, in characters.
pub const MAX_ALIAS_CHARS: usize = 60;
/// The longest full text, in characters (about 12,500 tokens by [`super::estimate_tokens`]).
pub const MAX_DOCUMENT_CHARS: usize = 50_000;

/// One reference document as stored now.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Document {
    pub id: i64,
    pub title: String,
    /// One line for the glossary.
    pub summary: String,
    /// Other names a task may use for it; matched case-insensitively as whole words.
    pub aliases: Vec<String>,
    pub text: String,
    /// Where it was imported from (a file name), if anywhere.
    pub source: Option<String>,
    pub origin: Origin,
    /// `active` (given to AI steps) or `archived` (kept, not used).
    pub status: Status,
    pub use_count: i64,
    pub last_used: Option<String>,
    pub created: String,
    pub updated: String,
    pub version: i64,
    /// Token estimate of the full text.
    pub tokens: usize,
    /// For a folder document: the folder's absolute path on the main machine; `text` is then its
    /// index ([`crate::knowledge::folder`]).
    pub folder: Option<String>,
    /// A folder document's files; empty for others.
    pub files: Vec<crate::knowledge::folder::FolderFile>,
}

impl Document {
    /// The title and every alias: the names it is found and mentioned by.
    #[must_use]
    pub fn names(&self) -> Vec<&str> {
        std::iter::once(self.title.as_str())
            .chain(self.aliases.iter().map(String::as_str))
            .collect()
    }
}

/// One version of a document.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct DocumentVersion {
    pub version: i64,
    pub at: String,
    pub change: super::Change,
    pub origin: Origin,
    pub title: String,
    pub summary: String,
    pub aliases: Vec<String>,
    pub text: String,
    pub status: Status,
}

/// What a person writes: a new document, or every field of an edited one.
#[derive(Debug, Clone, PartialEq, Eq, Default, Deserialize)]
pub struct DocumentInput {
    pub title: String,
    pub summary: String,
    #[serde(default)]
    pub aliases: Vec<String>,
    pub text: String,
    #[serde(default)]
    pub source: Option<String>,
}

/// Why a document was refused.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum DocumentError {
    #[error("the title is empty")]
    NoTitle,
    #[error("the title has {0} characters, at most {MAX_TITLE_CHARS} are allowed")]
    TitleTooLong(usize),
    #[error("the summary is empty")]
    NoSummary,
    #[error("the summary has {0} characters, at most {MAX_SUMMARY_CHARS} are allowed")]
    SummaryTooLong(usize),
    #[error("at most {MAX_ALIASES} aliases are allowed")]
    TooManyAliases,
    #[error("an alias has {0} characters, at most {MAX_ALIAS_CHARS} are allowed")]
    AliasTooLong(usize),
    #[error("a document named {0:?} exists already")]
    Duplicate(String),
    #[error("reference folder: {0}")]
    Folder(#[from] crate::knowledge::folder::FolderError),
}

/// Collapses runs of white space (line breaks too) into one space and trims.
fn one_line(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Checks and normalises a document: title, summary and aliases on one line each, aliases
/// without duplicates or the title, the text trimmed; nothing too long, no secret anywhere.
///
/// # Errors
/// See [`DocumentError`] (as [`MemoryError::Document`]), [`MemoryError::Empty`],
/// [`MemoryError::TooLong`] for the text and [`MemoryError::Secret`].
pub fn validate(input: &DocumentInput) -> Result<DocumentInput, MemoryError> {
    let title = one_line(&input.title);
    if title.is_empty() {
        return Err(DocumentError::NoTitle.into());
    }
    let chars = title.chars().count();
    if chars > MAX_TITLE_CHARS {
        return Err(DocumentError::TitleTooLong(chars).into());
    }
    let summary = one_line(&input.summary);
    if summary.is_empty() {
        return Err(DocumentError::NoSummary.into());
    }
    let chars = summary.chars().count();
    if chars > MAX_SUMMARY_CHARS {
        return Err(DocumentError::SummaryTooLong(chars).into());
    }
    let mut aliases: Vec<String> = Vec::new();
    for alias in &input.aliases {
        let alias = one_line(alias);
        if alias.is_empty()
            || alias.to_lowercase() == title.to_lowercase()
            || aliases.contains(&alias)
        {
            continue;
        }
        let chars = alias.chars().count();
        if chars > MAX_ALIAS_CHARS {
            return Err(DocumentError::AliasTooLong(chars).into());
        }
        aliases.push(alias);
    }
    if aliases.len() > MAX_ALIASES {
        return Err(DocumentError::TooManyAliases.into());
    }
    let text = input.text.trim().to_owned();
    if text.is_empty() {
        return Err(MemoryError::Empty);
    }
    let chars = text.chars().count();
    if chars > MAX_DOCUMENT_CHARS {
        return Err(MemoryError::TooLong { chars });
    }
    for part in std::iter::once(&title)
        .chain(std::iter::once(&summary))
        .chain(aliases.iter())
        .chain(std::iter::once(&text))
    {
        guard::check(part).map_err(MemoryError::Secret)?;
    }
    let source = input
        .source
        .as_deref()
        .map(one_line)
        .filter(|s| !s.is_empty())
        .map(|s| s.chars().take(MAX_TITLE_CHARS * 2).collect());
    Ok(DocumentInput {
        title,
        summary,
        aliases,
        text,
        source,
    })
}

const DOCUMENT_COLUMNS: &str = "id, title, summary, aliases, text, source, origin, status, \
     use_count, last_used, created, updated, version, folder, files";

fn files_from(json: &str) -> Vec<crate::knowledge::folder::FolderFile> {
    serde_json::from_str(json).unwrap_or_default()
}

fn files_json(files: &[crate::knowledge::folder::FolderFile]) -> String {
    serde_json::to_string(files).unwrap_or_else(|_| "[]".into())
}

fn aliases_from(json: &str) -> Vec<String> {
    serde_json::from_str(json).unwrap_or_default()
}

fn aliases_json(aliases: &[String]) -> String {
    serde_json::to_string(aliases).unwrap_or_else(|_| "[]".into())
}

fn document_from(row: &Row<'_>) -> rusqlite::Result<Document> {
    let text: String = row.get(4)?;
    Ok(Document {
        id: row.get(0)?,
        title: row.get(1)?,
        summary: row.get(2)?,
        aliases: aliases_from(&row.get::<_, String>(3)?),
        tokens: super::estimate_tokens(&text),
        text,
        source: row.get(5)?,
        origin: Origin::read(&row.get::<_, String>(6)?)?,
        status: Status::read(&row.get::<_, String>(7)?)?,
        use_count: row.get(8)?,
        last_used: row.get(9)?,
        created: row.get(10)?,
        updated: row.get(11)?,
        version: row.get(12)?,
        folder: row.get(13)?,
        files: files_from(&row.get::<_, String>(14)?),
    })
}

fn record(
    tx: &Connection,
    id: i64,
    change: super::Change,
    origin: Origin,
    at: &str,
) -> rusqlite::Result<()> {
    tx.execute(
        "INSERT INTO document_history (document_id, version, at, change, origin, title, summary,
             aliases, text, status)
         SELECT id, version, ?2, ?3, ?4, title, summary, aliases, text, status
         FROM documents WHERE id = ?1",
        params![id, at, change.as_str(), origin.as_str()],
    )?;
    Ok(())
}

impl Store {
    /// Every document, active ones first, then by title.
    ///
    /// # Errors
    /// The read fails.
    pub fn documents(&self) -> Result<Vec<Document>, MemoryError> {
        let mut stmt = self.conn.prepare(&format!(
            "SELECT {DOCUMENT_COLUMNS} FROM documents
             ORDER BY status = 'active' DESC, lower(title), id"
        ))?;
        let rows = stmt.query_map([], document_from)?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// The documents AI steps get: the active ones.
    ///
    /// # Errors
    /// The read fails.
    pub fn active_documents(&self) -> Result<Vec<Document>, MemoryError> {
        Ok(self
            .documents()?
            .into_iter()
            .filter(|d| d.status == Status::Active)
            .collect())
    }

    /// One document, `None` when there is none with `id`.
    ///
    /// # Errors
    /// The read fails.
    pub fn document(&self, id: i64) -> Result<Option<Document>, MemoryError> {
        Ok(self
            .conn
            .query_row(
                &format!("SELECT {DOCUMENT_COLUMNS} FROM documents WHERE id = ?1"),
                [id],
                document_from,
            )
            .optional()?)
    }

    fn existing_document(&self, id: i64) -> Result<Document, MemoryError> {
        self.document(id)?.ok_or(MemoryError::NotFound(id))
    }

    /// An active document other than `except` already called `title` or one of `aliases`.
    fn clash(
        &self,
        title: &str,
        aliases: &[String],
        except: Option<i64>,
    ) -> Result<Option<String>, MemoryError> {
        let names: Vec<String> = std::iter::once(title)
            .chain(aliases.iter().map(String::as_str))
            .map(str::to_lowercase)
            .collect();
        for doc in self.active_documents()? {
            if Some(doc.id) == except {
                continue;
            }
            if let Some(name) = doc
                .names()
                .into_iter()
                .find(|n| names.contains(&n.to_lowercase()))
            {
                return Ok(Some(name.to_owned()));
            }
        }
        Ok(None)
    }

    /// Stores a new, active document; its first version is in the history.
    ///
    /// # Errors
    /// It is refused ([`validate`], a title or alias another active document has) or the write
    /// fails.
    pub fn add_document(
        &mut self,
        input: &DocumentInput,
        origin: Origin,
    ) -> Result<Document, MemoryError> {
        let input = validate(input)?;
        if let Some(name) = self.clash(&input.title, &input.aliases, None)? {
            return Err(DocumentError::Duplicate(name).into());
        }
        let tx = self.begin_write()?;
        let at = now();
        tx.execute(
            "INSERT INTO documents (title, summary, aliases, text, source, origin, status, created,
                 updated)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, 'active', ?7, ?7)",
            params![
                input.title,
                input.summary,
                aliases_json(&input.aliases),
                input.text,
                input.source,
                origin.as_str(),
                at
            ],
        )?;
        let id = tx.last_insert_rowid();
        record(&tx, id, super::Change::Created, origin, &at)?;
        tx.commit()?;
        self.existing_document(id)
    }

    /// Stores a new, active document for the folder at `folder` (an absolute path on this
    /// computer): its text is the folder's index ([`crate::knowledge::folder`]); `input.text` is
    /// not used. What looks like a secret, and the `protected` places (checkout-file sources,
    /// Gitoodo's folders), are left out unread and listed in its files.
    ///
    /// # Errors
    /// The folder cannot be read or has no readable file, the document is refused ([`validate`],
    /// a name another active document has), or the write fails.
    pub fn add_folder_document(
        &mut self,
        input: &DocumentInput,
        folder: &std::path::Path,
        protected: &[std::path::PathBuf],
        origin: Origin,
    ) -> Result<Document, MemoryError> {
        use crate::knowledge::folder;
        let files = folder::scan(folder, &[], protected).map_err(DocumentError::from)?;
        let input = validate(&DocumentInput {
            text: folder::render_index(input.title.trim(), &files),
            ..input.clone()
        })?;
        if let Some(name) = self.clash(&input.title, &input.aliases, None)? {
            return Err(DocumentError::Duplicate(name).into());
        }
        let tx = self.begin_write()?;
        let at = now();
        tx.execute(
            "INSERT INTO documents (title, summary, aliases, text, source, origin, status, created,
                 updated, folder, files)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, 'active', ?7, ?7, ?8, ?9)",
            params![
                input.title,
                input.summary,
                aliases_json(&input.aliases),
                input.text,
                input.source,
                origin.as_str(),
                at,
                folder.to_string_lossy(),
                files_json(&files)
            ],
        )?;
        let id = tx.last_insert_rowid();
        record(&tx, id, super::Change::Created, origin, &at)?;
        tx.commit()?;
        self.existing_document(id)
    }

    /// Reads the index of each active folder document again where a file was added, removed or
    /// changed (size or modification time); unchanged files are not read again. No new version:
    /// the index follows the folder. A folder that cannot be read keeps its last index. The same
    /// files are left out as when it was added: what looks like a secret and the `protected`
    /// places. Returns how many documents changed.
    ///
    /// # Errors
    /// The read or write fails.
    pub fn refresh_folders(
        &mut self,
        protected: &[std::path::PathBuf],
    ) -> Result<usize, MemoryError> {
        use crate::knowledge::folder;
        let mut changed = 0;
        for doc in self.active_documents()? {
            let Some(root) = doc.folder.as_deref() else {
                continue;
            };
            let files = match folder::scan(std::path::Path::new(root), &doc.files, protected) {
                Ok(files) => files,
                Err(error) => {
                    tracing::warn!(event = "knowledge.folder_unreadable", id = doc.id, error = %error, "the folder keeps its last index");
                    continue;
                }
            };
            if files == doc.files {
                continue;
            }
            let text = folder::render_index(&doc.title, &files);
            self.conn.execute(
                "UPDATE documents SET files = ?2, text = ?3 WHERE id = ?1",
                params![doc.id, files_json(&files), text],
            )?;
            changed += 1;
        }
        Ok(changed)
    }

    /// Replaces a document's fields (`source` is kept when the input has none); a change that
    /// sets nothing new records nothing.
    ///
    /// # Errors
    /// No such document, it is refused, or the write fails.
    pub fn edit_document(
        &mut self,
        id: i64,
        input: &DocumentInput,
        origin: Origin,
    ) -> Result<Document, MemoryError> {
        let old = self.existing_document(id)?;
        let folder_input;
        let input = if old.folder.is_some() {
            // A folder's text is its index, rendered here; the editor cannot change it.
            folder_input = DocumentInput {
                text: crate::knowledge::folder::render_index(input.title.trim(), &old.files),
                ..input.clone()
            };
            &folder_input
        } else {
            input
        };
        let input = validate(input)?;
        if (&input.title, &input.summary, &input.aliases, &input.text)
            == (&old.title, &old.summary, &old.aliases, &old.text)
        {
            return Ok(old);
        }
        if old.status == Status::Active
            && let Some(name) = self.clash(&input.title, &input.aliases, Some(id))?
        {
            return Err(DocumentError::Duplicate(name).into());
        }
        let tx = self.begin_write()?;
        let at = now();
        tx.execute(
            "UPDATE documents SET title = ?2, summary = ?3, aliases = ?4, text = ?5,
                 source = coalesce(?6, source), updated = ?7, version = version + 1
             WHERE id = ?1",
            params![
                id,
                input.title,
                input.summary,
                aliases_json(&input.aliases),
                input.text,
                input.source,
                at
            ],
        )?;
        record(&tx, id, super::Change::Edited, origin, &at)?;
        tx.commit()?;
        self.existing_document(id)
    }

    /// Archives (kept, not used) or restores a document; only `active` and `archived` are
    /// statuses of a document.
    ///
    /// # Errors
    /// No such document, another active document has its name (restore), or the write fails.
    pub fn set_document_status(
        &mut self,
        id: i64,
        status: Status,
        origin: Origin,
    ) -> Result<Document, MemoryError> {
        let status = restrict_status(status);
        let old = self.existing_document(id)?;
        if old.status == status {
            return Ok(old);
        }
        if status == Status::Active
            && let Some(name) = self.clash(&old.title, &old.aliases, Some(id))?
        {
            return Err(DocumentError::Duplicate(name).into());
        }
        let change = if status == Status::Archived {
            super::Change::Archived
        } else {
            super::Change::Restored
        };
        let tx = self.begin_write()?;
        let at = now();
        tx.execute(
            "UPDATE documents SET status = ?2, updated = ?3, version = version + 1 WHERE id = ?1",
            params![id, status.as_str(), at],
        )?;
        record(&tx, id, change, origin, &at)?;
        tx.commit()?;
        self.existing_document(id)
    }

    /// Deletes an archived document and its history for good.
    ///
    /// # Errors
    /// No such document, it is not archived, or the write fails.
    pub fn delete_document(&mut self, id: i64) -> Result<(), MemoryError> {
        if self.existing_document(id)?.status != Status::Archived {
            return Err(MemoryError::NotArchived(id));
        }
        self.conn
            .execute("DELETE FROM documents WHERE id = ?1", [id])?;
        Ok(())
    }

    /// Every version of a document, oldest first.
    ///
    /// # Errors
    /// No such document or the read fails.
    pub fn document_history(&self, id: i64) -> Result<Vec<DocumentVersion>, MemoryError> {
        self.existing_document(id)?;
        let mut stmt = self.conn.prepare(
            "SELECT version, at, change, origin, title, summary, aliases, text, status
             FROM document_history WHERE document_id = ?1 ORDER BY version",
        )?;
        let rows = stmt.query_map([id], |row| {
            Ok(DocumentVersion {
                version: row.get(0)?,
                at: row.get(1)?,
                change: super::Change::read(&row.get::<_, String>(2)?)?,
                origin: Origin::read(&row.get::<_, String>(3)?)?,
                title: row.get(4)?,
                summary: row.get(5)?,
                aliases: aliases_from(&row.get::<_, String>(6)?),
                text: row.get(7)?,
                status: Status::read(&row.get::<_, String>(8)?)?,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Counts a use of each document in `ids`; no new version.
    ///
    /// # Errors
    /// The write fails.
    pub fn mark_documents_used(&mut self, ids: &[i64]) -> Result<(), MemoryError> {
        if ids.is_empty() {
            return Ok(());
        }
        let at = now();
        let tx = self.conn.transaction()?;
        for id in ids {
            tx.execute(
                "UPDATE documents SET use_count = use_count + 1, last_used = ?2 WHERE id = ?1",
                params![id, at],
            )?;
        }
        tx.commit()?;
        Ok(())
    }

    /// When the one-time mark `key` was set, if it was.
    ///
    /// # Errors
    /// The read fails.
    pub fn knowledge_mark(&self, key: &str) -> Result<Option<String>, MemoryError> {
        Ok(self
            .conn
            .query_row(
                "SELECT at FROM knowledge_marks WHERE key = ?1",
                [key],
                |r| r.get(0),
            )
            .optional()?)
    }

    /// Every mark whose key starts with `prefix`.
    ///
    /// # Errors
    /// The read fails.
    pub fn knowledge_marks(&self, prefix: &str) -> Result<Vec<String>, MemoryError> {
        let mut stmt = self.conn.prepare(
            "SELECT key FROM knowledge_marks WHERE substr(key, 1, ?2) = ?1 ORDER BY key",
        )?;
        let rows = stmt.query_map(
            params![prefix, i64::try_from(prefix.chars().count()).unwrap_or(0)],
            |r| r.get(0),
        )?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Sets the one-time mark `key` (kept when set already).
    ///
    /// # Errors
    /// The write fails.
    pub fn set_knowledge_mark(&mut self, key: &str) -> Result<(), MemoryError> {
        self.conn.execute(
            "INSERT OR IGNORE INTO knowledge_marks (key, at) VALUES (?1, ?2)",
            params![key, now()],
        )?;
        Ok(())
    }
}

#[cfg(test)]
mod tests;
