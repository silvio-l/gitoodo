//! The memory file's schema and its migrations.
//!
//! Unlike the volatile state database, this file is the only copy of what people taught Gitoodo:
//! it is never rebuilt or dropped. Each schema version is one step in [`MIGRATIONS`]; opening an
//! older file copies it beside itself (`memory.sqlite.v<N>.bak`) and then runs the missing steps
//! in one transaction, so a failed step leaves the file as it was. A file of a newer version than
//! this build knows is left alone and refused.

use super::MemoryError;
use rusqlite::Connection;
use std::path::Path;

/// Version 1: entries and their history (one row per version, for undo).
const V1: &str = "
CREATE TABLE entries (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    account TEXT,
    repo TEXT,
    kind TEXT NOT NULL,
    text TEXT NOT NULL,
    origin TEXT NOT NULL,
    status TEXT NOT NULL,
    pinned INTEGER NOT NULL DEFAULT 0,
    use_count INTEGER NOT NULL DEFAULT 0,
    last_used TEXT,
    created TEXT NOT NULL,
    updated TEXT NOT NULL,
    version INTEGER NOT NULL DEFAULT 1,
    CHECK ((account IS NULL) = (repo IS NULL))
);
CREATE INDEX entries_scope ON entries (account, repo);
CREATE INDEX entries_status ON entries (status);
CREATE TABLE history (
    entry_id INTEGER NOT NULL REFERENCES entries (id) ON DELETE CASCADE,
    version INTEGER NOT NULL,
    at TEXT NOT NULL,
    change TEXT NOT NULL,
    origin TEXT NOT NULL,
    account TEXT,
    repo TEXT,
    kind TEXT NOT NULL,
    text TEXT NOT NULL,
    status TEXT NOT NULL,
    pinned INTEGER NOT NULL,
    PRIMARY KEY (entry_id, version)
);
";

/// Version 2 (#2073): workers learn. `note` keeps why an entry is disputed (and, in the history,
/// why a version was made); `sightings` the issues whose workers proposed an entry, one row each.
const V2: &str = "
ALTER TABLE entries ADD COLUMN note TEXT;
ALTER TABLE history ADD COLUMN note TEXT;
CREATE TABLE sightings (
    entry_id INTEGER NOT NULL REFERENCES entries (id) ON DELETE CASCADE,
    issue TEXT NOT NULL,
    at TEXT NOT NULL,
    PRIMARY KEY (entry_id, issue)
);
";

/// Version 3: the runs of the memory optimisation (#2074), one row per run with its changes as
/// JSON; the entries' own versions stay in `history`.
const V3: &str = "
CREATE TABLE optimizations (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    at TEXT NOT NULL,
    run TEXT NOT NULL
);
";

/// Version 4 (#2236): the worker run a proposal came from, so a run proposes at most
/// [`super::learn::MAX_PROPOSALS_PER_RUN`] entries and its proposals share one card under "Asked of
/// me" ([`super::inbox`]). Entries from before stay without one.
const V4: &str = "
ALTER TABLE entries ADD COLUMN run TEXT;
CREATE INDEX entries_run ON entries (run);
";

/// Version 5 (#2241): memory keeps only lessons for every repository. What applies to one
/// repository becomes a note of that repository (`repo_notes`), the input of the context
/// optimisation, whose runs (`context_runs`) and last measured context size per repository
/// (`context_sizes`) live here too.
///
/// The step moves the existing repository entries once: active and proposed ones are copied
/// into `repo_notes` (with the memory entry's id as their source) and every active, proposed or
/// disputed repository entry is archived with a new version in its history that says where it
/// went. A disputed entry was reported wrong, so it is archived but not handed over. Archived
/// entries stay as they are. The copy before the step is `memory.sqlite.v4.bak`.
const V5: &str = "
CREATE TABLE repo_notes (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    account TEXT NOT NULL,
    repo TEXT NOT NULL COLLATE NOCASE,
    kind TEXT NOT NULL,
    text TEXT NOT NULL,
    sources TEXT NOT NULL,
    seen INTEGER NOT NULL DEFAULT 1,
    created TEXT NOT NULL,
    entry_id INTEGER,
    run_id INTEGER
);
CREATE INDEX repo_notes_repo ON repo_notes (account, repo);
CREATE TABLE context_runs (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    account TEXT NOT NULL,
    repo TEXT NOT NULL COLLATE NOCASE,
    at TEXT NOT NULL,
    state TEXT NOT NULL,
    run TEXT NOT NULL
);
CREATE INDEX context_runs_repo ON context_runs (account, repo);
CREATE TABLE context_sizes (
    account TEXT NOT NULL,
    repo TEXT NOT NULL COLLATE NOCASE,
    at TEXT NOT NULL,
    tokens INTEGER NOT NULL,
    baseline INTEGER,
    files TEXT NOT NULL,
    PRIMARY KEY (account, repo)
);
CREATE TEMP TABLE moved AS
    SELECT id, status AS was FROM entries
    WHERE account IS NOT NULL AND status IN ('active', 'proposed', 'disputed');
INSERT INTO repo_notes (account, repo, kind, text, sources, seen, created, entry_id)
    SELECT e.account, e.repo, e.kind, e.text, json_array('memory #' || e.id),
           max(1, (SELECT count(*) FROM sightings s WHERE s.entry_id = e.id)), e.created, e.id
    FROM entries e JOIN moved m ON m.id = e.id
    WHERE m.was IN ('active', 'proposed')
    ORDER BY e.id;
UPDATE entries SET status = 'archived', note = NULL, version = version + 1,
    updated = strftime('%Y-%m-%dT%H:%M:%SZ', 'now')
    WHERE id IN (SELECT id FROM moved);
INSERT INTO history (entry_id, version, at, change, origin, account, repo, kind, text, status,
                     pinned, note)
    SELECT e.id, e.version, e.updated, 'archived', 'optimization', e.account, e.repo, e.kind,
           e.text, e.status, e.pinned,
           CASE m.was WHEN 'disputed'
               THEN 'memory keeps lessons for every repository (#2241); archived, disputed, not handed over'
               ELSE 'memory keeps lessons for every repository (#2241); handed over as a note of ' || e.repo
           END
    FROM entries e JOIN moved m ON m.id = e.id;
DROP TABLE moved;
";

/// Version 6: what a person says about the optimisation's proposals. `review` keeps a person's
/// note on an entry ("this server no longer uses it") until the next optimisation run answers it
/// with a new proposal; `rule_overrides` the shorter worker rule texts a person accepted for this
/// installation, each with the digest of Gitoodo's own text it was based on (`base`), so a new
/// built-in text is never masked by an old shortening.
const V6: &str = "
ALTER TABLE entries ADD COLUMN review TEXT;
CREATE TABLE rule_overrides (
    rule TEXT PRIMARY KEY,
    text TEXT NOT NULL,
    base TEXT NOT NULL,
    run_id INTEGER NOT NULL,
    cut INTEGER NOT NULL,
    at TEXT NOT NULL
);
";

/// Version 7: reference documents, the person's longer global knowledge (a definition, a
/// standard) kept in full in the memory itself, not as a pointer to a file a machine may not read
/// ([`super::documents`]). Each has a title, a one-line summary, aliases (a JSON array) and its
/// text; `document_history` keeps every version as `history` does for entries. `knowledge_marks`
/// keeps one-time marks such as the offered scan of the instruction files.
const V7: &str = "
CREATE TABLE documents (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    title TEXT NOT NULL,
    summary TEXT NOT NULL,
    aliases TEXT NOT NULL DEFAULT '[]',
    text TEXT NOT NULL,
    source TEXT,
    origin TEXT NOT NULL,
    status TEXT NOT NULL,
    use_count INTEGER NOT NULL DEFAULT 0,
    last_used TEXT,
    created TEXT NOT NULL,
    updated TEXT NOT NULL,
    version INTEGER NOT NULL DEFAULT 1
);
CREATE INDEX documents_status ON documents (status);
CREATE TABLE document_history (
    document_id INTEGER NOT NULL REFERENCES documents (id) ON DELETE CASCADE,
    version INTEGER NOT NULL,
    at TEXT NOT NULL,
    change TEXT NOT NULL,
    origin TEXT NOT NULL,
    title TEXT NOT NULL,
    summary TEXT NOT NULL,
    aliases TEXT NOT NULL,
    text TEXT NOT NULL,
    status TEXT NOT NULL,
    PRIMARY KEY (document_id, version)
);
CREATE TABLE knowledge_marks (
    key TEXT PRIMARY KEY,
    at TEXT NOT NULL
);
";

/// Version 8: a reference document can be a folder on this computer ([`crate::knowledge::folder`]):
/// `folder` is its absolute path, `files` its index (a JSON array: relative name, heading, size,
/// modification time, token estimate) and `text` the rendered index.
const V8: &str = "
ALTER TABLE documents ADD COLUMN folder TEXT;
ALTER TABLE documents ADD COLUMN files TEXT NOT NULL DEFAULT '[]';
";

/// Every schema step in order; the file's `user_version` is the number of steps applied.
pub(super) const MIGRATIONS: &[&str] = &[V1, V2, V3, V4, V5, V6, V7, V8];

/// Steps that need more than SQL: after the SQL of step `index` (0-based), in its transaction.
type Hook = fn(&rusqlite::Transaction<'_>) -> Result<(), MemoryError>;

/// After version 5's SQL (#2241): worker entries for every repository that are about one
/// repository become notes of the repositories that proposed them
/// ([`crate::repo_context::scope::migrate_global`]).
const HOOKS: &[(usize, Hook)] = &[(4, |tx| {
    crate::repo_context::scope::migrate_global(tx)?;
    Ok(())
})];

/// Brings the file at `path` (open as `conn`) to the last of `migrations`.
///
/// # Errors
/// The file is newer than `migrations`, the backup cannot be written or a step fails (the file
/// keeps its former version then).
pub(super) fn migrate(
    conn: &mut Connection,
    path: &Path,
    migrations: &[&str],
) -> Result<(), MemoryError> {
    let found: i64 = conn.query_row("PRAGMA user_version", [], |r| r.get(0))?;
    let known = i64::try_from(migrations.len()).unwrap_or(i64::MAX);
    if found > known {
        return Err(MemoryError::NewerSchema { found, known });
    }
    if found == known {
        return Ok(());
    }
    if found > 0 {
        backup(conn, path, found)?;
    }
    let start = usize::try_from(found).unwrap_or(0);
    let tx = conn.transaction()?;
    for (index, step) in migrations.iter().enumerate().skip(start) {
        tx.execute_batch(step)?;
        for (_, hook) in HOOKS.iter().filter(|(at, _)| *at == index) {
            hook(&tx)?;
        }
    }
    tx.pragma_update(None, "user_version", known)?;
    tx.commit()?;
    Ok(())
}

/// A consistent copy of the file before a migration, kept beside it; an existing copy of the same
/// version stays (it is the older, untouched one).
fn backup(conn: &Connection, path: &Path, version: i64) -> Result<(), MemoryError> {
    let mut name = path.file_name().unwrap_or_default().to_os_string();
    name.push(format!(".v{version}.bak"));
    let target = path.with_file_name(name);
    if target.exists() {
        return Ok(());
    }
    let target = target
        .to_str()
        .ok_or_else(|| MemoryError::Io("the backup path is not valid UTF-8".into()))?;
    conn.execute("VACUUM INTO ?1", [target])?;
    super::restrict(Path::new(target));
    Ok(())
}
