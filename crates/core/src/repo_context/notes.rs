//! Repository notes (#2241): what a worker learned about one repository (`gitoodo worker remember
//! --scope repo`) and the repository entries memory held before. They wait in `memory.sqlite`
//! (table `repo_notes`) until a context optimisation run of that repository takes them; that run
//! decides what goes into the repository's agent context files.
//!
//! A note that says what a waiting note of the same repository says ([`similar`]) counts as a
//! sighting of it: no second note. Texts pass the memory's secret check.

use crate::memory::learn::similar;
use crate::memory::{Kind, MemoryError, Scope, Store, estimate_tokens, now, validate_text};
use rusqlite::{OptionalExtension as _, Row, params};
use serde::Serialize;

/// Most sources a note keeps; more sightings only count.
pub const MAX_SOURCES: usize = 20;

/// One note.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Note {
    pub id: i64,
    pub account: String,
    pub repo: String,
    pub kind: Kind,
    pub text: String,
    /// Where it came from: issue keys (`account/owner/repo#n`) or `memory #<id>`.
    pub sources: Vec<String>,
    /// How many issues (or entries) said it.
    pub seen: i64,
    pub created: String,
    /// The memory entry it was moved from (#2241), if any.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub entry_id: Option<i64>,
    /// The context run that took it; `None` while it waits.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub run_id: Option<i64>,
    pub tokens: usize,
}

/// What adding a note did.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum NoteOutcome {
    New,
    /// A waiting note says the same; it counts this source.
    Known,
}

const COLUMNS: &str = "id, account, repo, kind, text, sources, seen, created, entry_id, run_id";

fn note_from(row: &Row<'_>) -> rusqlite::Result<Note> {
    let text: String = row.get(4)?;
    let kind: String = row.get(3)?;
    let sources: String = row.get(5)?;
    Ok(Note {
        id: row.get(0)?,
        account: row.get(1)?,
        repo: row.get(2)?,
        kind: Kind::parse(&kind).unwrap_or(Kind::Fact),
        tokens: estimate_tokens(&text),
        text,
        sources: serde_json::from_str(&sources).unwrap_or_default(),
        seen: row.get(6)?,
        created: row.get(7)?,
        entry_id: row.get(8)?,
        run_id: row.get(9)?,
    })
}

/// The account and repository as stored: checked like a memory scope.
fn checked(account: &str, repo: &str) -> Result<(String, String), MemoryError> {
    match Scope::repo(account, repo)? {
        Scope::Repo { account, repo } => Ok((account, repo)),
        Scope::Global => Err(MemoryError::InvalidScope("no repository".into())),
    }
}

impl Store {
    /// Adds a note to `repo` of `account` from `source`, or counts `source` on a waiting note that
    /// says the same.
    ///
    /// # Errors
    /// An invalid repository, a refused text ([`validate_text`]) or a failed write.
    pub fn add_note(
        &mut self,
        (account, repo): (&str, &str),
        kind: Kind,
        text: &str,
        source: &str,
    ) -> Result<(Note, NoteOutcome), MemoryError> {
        let (account, repo) = checked(account, repo)?;
        let text = validate_text(text)?;
        let source = source.trim().to_owned();
        let tx = self.begin_write()?;
        let waiting = self.notes(&account, &repo, true)?;
        let found = waiting.into_iter().find(|n| similar(&n.text, &text));
        let (id, outcome) = if let Some(mut note) = found {
            if !source.is_empty() && !note.sources.contains(&source) {
                if note.sources.len() < MAX_SOURCES {
                    note.sources.push(source);
                }
                note.seen += 1;
                tx.execute(
                    "UPDATE repo_notes SET sources = ?2, seen = ?3 WHERE id = ?1",
                    params![note.id, sources_json(&note.sources), note.seen],
                )?;
            }
            (note.id, NoteOutcome::Known)
        } else {
            let sources: Vec<String> = if source.is_empty() {
                Vec::new()
            } else {
                vec![source]
            };
            tx.execute(
                "INSERT INTO repo_notes (account, repo, kind, text, sources, seen, created)
                 VALUES (?1, ?2, ?3, ?4, ?5, 1, ?6)",
                params![
                    account,
                    repo,
                    kind.as_str(),
                    text,
                    sources_json(&sources),
                    now()
                ],
            )?;
            (tx.last_insert_rowid(), NoteOutcome::New)
        };
        tx.commit()?;
        let note = self.note(id)?.ok_or(MemoryError::NotFound(id))?;
        Ok((note, outcome))
    }

    /// One note.
    ///
    /// # Errors
    /// The read fails.
    pub fn note(&self, id: i64) -> Result<Option<Note>, MemoryError> {
        Ok(self
            .conn()
            .query_row(
                &format!("SELECT {COLUMNS} FROM repo_notes WHERE id = ?1"),
                [id],
                note_from,
            )
            .optional()?)
    }

    /// The notes of `repo` of `account`, oldest first; `waiting` only those no run took yet.
    ///
    /// # Errors
    /// The read fails.
    pub fn notes(
        &self,
        account: &str,
        repo: &str,
        waiting: bool,
    ) -> Result<Vec<Note>, MemoryError> {
        let filter = if waiting { " AND run_id IS NULL" } else { "" };
        let mut stmt = self.conn().prepare(&format!(
            "SELECT {COLUMNS} FROM repo_notes WHERE account = ?1 AND repo = ?2{filter} ORDER BY id"
        ))?;
        let rows = stmt.query_map(params![account, repo], note_from)?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Every note of every repository, oldest first.
    ///
    /// # Errors
    /// The read fails.
    pub fn all_notes(&self) -> Result<Vec<Note>, MemoryError> {
        let mut stmt = self
            .conn()
            .prepare(&format!("SELECT {COLUMNS} FROM repo_notes ORDER BY id"))?;
        let rows = stmt.query_map([], note_from)?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }
}

fn sources_json(sources: &[String]) -> String {
    serde_json::to_string(sources).unwrap_or_else(|_| "[]".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn store() -> (tempfile::TempDir, Store) {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open_in(dir.path()).unwrap();
        (dir, store)
    }

    #[test]
    fn a_note_belongs_to_its_repository_and_merges_the_same_text() {
        let (_dir, mut store) = store();
        let repo = ("forge", "acme/app");
        let (first, outcome) = store
            .add_note(
                repo,
                Kind::Procedure,
                "Run the e2e tests with --test-threads=1.",
                "forge/acme/app#1",
            )
            .unwrap();
        assert_eq!(outcome, NoteOutcome::New);
        let (again, outcome) = store
            .add_note(
                repo,
                Kind::Procedure,
                "run the e2e tests with --test-threads=1",
                "forge/acme/app#2",
            )
            .unwrap();
        assert_eq!(
            (again.id, outcome, again.seen),
            (first.id, NoteOutcome::Known, 2)
        );
        assert_eq!(again.sources, ["forge/acme/app#1", "forge/acme/app#2"]);
        // The same issue again counts once.
        let (same, _) = store
            .add_note(
                repo,
                Kind::Procedure,
                "Run the e2e tests with --test-threads=1.",
                "forge/acme/app#2",
            )
            .unwrap();
        assert_eq!(same.seen, 2);
        store
            .add_note(
                ("forge", "acme/other"),
                Kind::Fact,
                "Run the e2e tests with --test-threads=1.",
                "x",
            )
            .unwrap();
        assert_eq!(store.notes("forge", "ACME/App", true).unwrap().len(), 1);
        assert_eq!(store.all_notes().unwrap().len(), 2);
    }

    #[test]
    fn a_note_with_a_secret_or_without_a_repository_is_refused() {
        let (_dir, mut store) = store();
        assert!(matches!(
            store.add_note(
                ("forge", "acme/app"),
                Kind::Location,
                "password=hunter2-very-secret",
                "x"
            ),
            Err(MemoryError::Secret(_))
        ));
        assert!(matches!(
            store.add_note(("forge", "app"), Kind::Fact, "text", "x"),
            Err(MemoryError::InvalidScope(_))
        ));
    }
}
