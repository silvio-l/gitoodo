//! Volatile daemon state in SQLite: the last snapshot per repo and the acknowledged digest.
//!
//! Nothing here is the source of truth. A missing, unreadable or outdated file is deleted and
//! created empty; the next poll fills it again from the forge.

use gitoodo_core::queue::RepoSnapshot;
use rusqlite::{Connection, OptionalExtension, params};
use std::path::{Path, PathBuf};

/// Bumped whenever the tables change; an older file is simply rebuilt.
const SCHEMA_VERSION: i64 = 1;
const ACK_KEY: &str = "ack_digest";

pub struct StateDb {
    conn: Connection,
    path: PathBuf,
    id: Option<FileId>,
}

/// Identity of a file on disk (device and inode). Two opens of one path that differ here are
/// different files: the first was deleted or replaced while a connection held it open.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FileId(u64, u64);

impl FileId {
    /// `None` when the path does not exist or the platform has no inode (Windows never deletes
    /// or replaces a file a connection holds open, so nothing can be lost there).
    #[cfg(unix)]
    pub fn of(path: &Path) -> Option<Self> {
        use std::os::unix::fs::MetadataExt;
        std::fs::metadata(path).ok().map(|m| Self(m.dev(), m.ino()))
    }

    #[cfg(not(unix))]
    pub fn of(_path: &Path) -> Option<Self> {
        None
    }
}

/// Whether the database file opened as `opened` is no longer the one at `path`.
pub fn file_lost(path: &Path, opened: Option<FileId>) -> bool {
    !path.exists() || (opened.is_some() && FileId::of(path) != opened)
}

impl StateDb {
    /// Opens the file at `path`, rebuilding it when it is corrupt or of another schema.
    ///
    /// # Errors
    /// The file cannot be created at all (folder missing or not writable).
    pub fn open(path: &Path) -> rusqlite::Result<Self> {
        match Self::try_open(path) {
            Ok(db) => Ok(db),
            Err(_) => {
                remove_files(path);
                Self::try_open(path)
            }
        }
    }

    fn try_open(path: &Path) -> rusqlite::Result<Self> {
        let conn = Connection::open(path)?;
        let check: String = conn.query_row("PRAGMA quick_check", [], |r| r.get(0))?;
        if check != "ok" {
            return Err(rusqlite::Error::InvalidQuery);
        }
        let version: i64 = conn.query_row("PRAGMA user_version", [], |r| r.get(0))?;
        if version != SCHEMA_VERSION {
            conn.execute_batch(&format!(
                "DROP TABLE IF EXISTS snapshots;
                 DROP TABLE IF EXISTS meta;
                 CREATE TABLE snapshots (
                     account_id TEXT NOT NULL,
                     full_name TEXT NOT NULL,
                     json TEXT NOT NULL,
                     PRIMARY KEY (account_id, full_name)
                 );
                 CREATE TABLE meta (key TEXT PRIMARY KEY, value TEXT NOT NULL);
                 PRAGMA user_version = {SCHEMA_VERSION};"
            ))?;
        }
        Ok(Self {
            conn,
            path: path.to_owned(),
            id: FileId::of(path),
        })
    }

    /// The file was deleted or replaced while open (writes would go to the unlinked inode).
    pub fn is_lost(&self) -> bool {
        file_lost(&self.path, self.id)
    }

    /// All stored snapshots; rows that no longer parse are skipped.
    ///
    /// # Errors
    /// SQLite read failure.
    pub fn snapshots(&self) -> rusqlite::Result<Vec<RepoSnapshot>> {
        let mut stmt = self
            .conn
            .prepare("SELECT json FROM snapshots ORDER BY account_id, full_name")?;
        let rows = stmt.query_map([], |r| r.get::<_, String>(0))?;
        let mut out = Vec::new();
        for json in rows {
            if let Ok(snapshot) = serde_json::from_str::<RepoSnapshot>(&json?) {
                out.push(snapshot);
            }
        }
        Ok(out)
    }

    /// Replaces every snapshot of `account_id` by `snapshots`.
    ///
    /// # Errors
    /// SQLite write failure; nothing changes then.
    pub fn replace_account(
        &mut self,
        account_id: &str,
        snapshots: &[RepoSnapshot],
    ) -> rusqlite::Result<()> {
        let tx = self.conn.transaction()?;
        tx.execute(
            "DELETE FROM snapshots WHERE account_id = ?1",
            params![account_id],
        )?;
        for s in snapshots {
            let json = serde_json::to_string(s)
                .map_err(|e| rusqlite::Error::ToSqlConversionFailure(Box::new(e)))?;
            tx.execute(
                "INSERT OR REPLACE INTO snapshots (account_id, full_name, json) VALUES (?1, ?2, ?3)",
                params![account_id, s.full_name, json],
            )?;
        }
        tx.commit()
    }

    /// Drops the snapshots of accounts that are no longer configured.
    ///
    /// # Errors
    /// SQLite write failure.
    pub fn retain_accounts(&mut self, account_ids: &[&str]) -> rusqlite::Result<()> {
        let stored: Vec<String> = {
            let mut stmt = self
                .conn
                .prepare("SELECT DISTINCT account_id FROM snapshots")?;
            stmt.query_map([], |r| r.get(0))?
                .collect::<rusqlite::Result<_>>()?
        };
        for id in stored
            .iter()
            .filter(|id| !account_ids.contains(&id.as_str()))
        {
            self.conn
                .execute("DELETE FROM snapshots WHERE account_id = ?1", params![id])?;
        }
        Ok(())
    }

    /// Digest stored by `gitoodo status --ack`.
    ///
    /// # Errors
    /// SQLite read failure.
    pub fn ack(&self) -> rusqlite::Result<Option<String>> {
        self.conn
            .query_row(
                "SELECT value FROM meta WHERE key = ?1",
                params![ACK_KEY],
                |r| r.get(0),
            )
            .optional()
    }

    /// Stores the acknowledged digest.
    ///
    /// # Errors
    /// SQLite write failure.
    pub fn set_ack(&self, digest: &str) -> rusqlite::Result<()> {
        self.conn.execute(
            "INSERT OR REPLACE INTO meta (key, value) VALUES (?1, ?2)",
            params![ACK_KEY, digest],
        )?;
        Ok(())
    }
}

fn remove_files(path: &Path) {
    for suffix in ["", "-journal", "-wal", "-shm"] {
        let mut name = path.as_os_str().to_owned();
        name.push(suffix);
        // Missing files are fine; a file that cannot be removed fails the reopen instead.
        let _ = std::fs::remove_file(PathBuf::from(name));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn snapshot(account: &str, name: &str) -> RepoSnapshot {
        RepoSnapshot {
            account_id: account.into(),
            full_name: name.into(),
            issues: vec![],
            pulls: vec![],
        }
    }

    #[test]
    fn snapshots_and_ack_survive_a_reopen() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("daemon.sqlite");
        let mut db = StateDb::open(&path).unwrap();
        db.replace_account("a", &[snapshot("a", "o/r"), snapshot("a", "o/s")])
            .unwrap();
        db.replace_account("b", &[snapshot("b", "o/t")]).unwrap();
        db.replace_account("a", &[snapshot("a", "o/s")]).unwrap();
        db.set_ack("abc").unwrap();
        drop(db);
        let db = StateDb::open(&path).unwrap();
        let names: Vec<String> = db
            .snapshots()
            .unwrap()
            .into_iter()
            .map(|s| s.full_name)
            .collect();
        assert_eq!(names, ["o/s", "o/t"]);
        assert_eq!(db.ack().unwrap().as_deref(), Some("abc"));
    }

    #[test]
    fn removed_accounts_lose_their_snapshots() {
        let dir = tempfile::tempdir().unwrap();
        let mut db = StateDb::open(&dir.path().join("s.sqlite")).unwrap();
        db.replace_account("a", &[snapshot("a", "o/r")]).unwrap();
        db.replace_account("b", &[snapshot("b", "o/t")]).unwrap();
        db.retain_accounts(&["b"]).unwrap();
        assert_eq!(db.snapshots().unwrap(), [snapshot("b", "o/t")]);
    }

    #[test]
    fn a_corrupt_file_is_rebuilt_empty() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("daemon.sqlite");
        std::fs::write(&path, b"this is not a database, just garbage bytes").unwrap();
        let db = StateDb::open(&path).unwrap();
        assert!(db.snapshots().unwrap().is_empty());
        assert_eq!(db.ack().unwrap(), None);
    }

    // Windows does not delete a file the database holds open, so it cannot be lost (#1682).
    #[cfg(unix)]
    #[test]
    fn a_deleted_file_is_noticed() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("daemon.sqlite");
        let db = StateDb::open(&path).unwrap();
        assert!(!db.is_lost());
        std::fs::remove_file(&path).unwrap();
        assert!(db.is_lost());
    }

    #[cfg(unix)]
    #[test]
    fn a_replaced_file_is_noticed() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("daemon.sqlite");
        let mut db = StateDb::open(&path).unwrap();
        db.replace_account("a", &[snapshot("a", "o/r")]).unwrap();
        std::fs::remove_file(&path).unwrap();
        // A new file at the same path (another inode) with the old one still open.
        let fresh = StateDb::open(&path).unwrap();
        assert!(db.is_lost());
        assert!(!fresh.is_lost());
        let db = StateDb::open(&path).unwrap();
        assert!(db.snapshots().unwrap().is_empty());
    }
}
