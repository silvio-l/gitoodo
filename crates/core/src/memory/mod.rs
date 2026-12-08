//! Memory: durable knowledge that comes up again across repositories (#2071, part of #2070).
//!
//! Facts, procedures, preferences of the user and where things are found (where a token is kept,
//! never the token), either global or for one repository of one account. The entries live in
//! `memory.sqlite` in the config folder: unlike the volatile state database it is never rebuilt,
//! its schema only moves forward through migrations ([`schema`]). Every change keeps the former
//! version in the entry's history, so any change can be undone ([`Store::revert`]).
//!
//! Texts that look like secrets are refused ([`guard`]). Entries are short by design: each carries
//! a token estimate ([`estimate_tokens`]) so what goes into an agent's context stays visible.
//!
//! Workers add to it themselves ([`learn`], #2073): what they propose waits until a person
//! approves it or workers of several issues propose it again; what they report as wrong or
//! outdated is disputed (kept, not used) until a person looks.

//! [`optimize`] consolidates entries on a schedule or on request (#2074); [`page`] is what the
//! app's memory page asks of the store (#2075); [`inbox`] the "Remember?" cards under "Asked of
//! me" (#2236); [`batch`] one change for several entries; [`documents`] the reference documents,
//! longer global knowledge kept in full ([`crate::knowledge`] puts them into prompts).

pub mod batch;
pub mod documents;
pub mod guard;
pub mod inbox;
pub mod learn;
pub mod optimize;
pub mod page;
mod schema;

use guard::SecretKind;
use rusqlite::{Connection, OptionalExtension, Row, params};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// The file in the config folder.
pub const FILE_NAME: &str = "memory.sqlite";
/// The longest text an entry takes, in characters: memory is for short, reusable notes.
pub const MAX_TEXT_CHARS: usize = 2000;

/// The memory file in `config_dir`.
#[must_use]
pub fn path_in(config_dir: &Path) -> PathBuf {
    config_dir.join(FILE_NAME)
}

#[derive(Debug, thiserror::Error)]
pub enum MemoryError {
    #[error("memory database: {0}")]
    Sqlite(#[from] rusqlite::Error),
    #[error("memory file: {0}")]
    Io(String),
    #[error("the memory file is damaged (left untouched)")]
    Corrupt,
    #[error(
        "the memory file has schema version {found}, this build knows up to {known}; update Gitoodo (the file is left untouched)"
    )]
    NewerSchema { found: i64, known: i64 },
    #[error("no memory entry {0}")]
    NotFound(i64),
    #[error("memory entry {0} is not archived; only archived entries are deleted for good")]
    NotArchived(i64),
    #[error("entry {id} has no version {version}")]
    NoVersion { id: i64, version: i64 },
    #[error("the text is empty")]
    Empty,
    #[error("the text has {chars} characters, at most {MAX_TEXT_CHARS} are allowed")]
    TooLong { chars: usize },
    #[error(
        "the reason has {chars} characters, at most {} are allowed",
        learn::MAX_REASON_CHARS
    )]
    ReasonTooLong { chars: usize },
    #[error("invalid scope: {0}")]
    InvalidScope(String),
    #[error(
        "the proposal has {words} words, at most {} are allowed: keep the one sentence a later run needs",
        learn::MAX_PROPOSAL_WORDS
    )]
    TooManyWords { words: usize },
    #[error(
        "the proposal is about {tokens} tokens, at most {} are allowed: shorten it to the one sentence a later run needs",
        learn::MAX_PROPOSAL_TOKENS
    )]
    TooManyTokens { tokens: usize },
    #[error(
        "this run already proposed memory #{entry}; a run proposes at most {} entry, so keep the one that matters most",
        learn::MAX_PROPOSALS_PER_RUN
    )]
    RunLimit { entry: i64 },
    #[error(
        "the text looks like it contains {}; memory keeps where a secret is found (keychain entry, file, variable name), never the secret itself",
        .0.describe()
    )]
    Secret(SecretKind),
    #[error("the optimisation answer is not in the expected format: {0}")]
    Response(String),
    #[error("no optimisation run {0}")]
    NoRun(i64),
    #[error("optimisation run {run} has no change {index}")]
    NoChange { run: i64, index: usize },
    #[error("change {index} is {state}")]
    ChangeState { index: usize, state: &'static str },
    #[error("memory entry {0} is not in use (active or proposed); only those take a note")]
    NotInUse(i64),
    #[error(
        "the note has {chars} characters, at most {} are allowed",
        optimize::MAX_NOTE_CHARS
    )]
    NoteTooLong { chars: usize },
    #[error("rule cut {index} is {state}")]
    CutState { index: usize, state: &'static str },
    #[error("stored value {0:?} is not known to this build")]
    UnknownValue(String),
    #[error("reference document: {0}")]
    Document(#[from] documents::DocumentError),
}

/// Where an entry applies.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Scope {
    /// Every repository.
    Global,
    /// One repository (`owner/name`) of one forge account.
    Repo { account: String, repo: String },
}

impl Scope {
    /// # Errors
    /// An empty account, or a repository name that is not `owner/name` (groups may nest).
    pub fn repo(account: &str, repo: &str) -> Result<Self, MemoryError> {
        let (account, repo) = (account.trim(), repo.trim().trim_matches('/'));
        if account.is_empty() {
            return Err(MemoryError::InvalidScope("the account is empty".into()));
        }
        let parts: Vec<&str> = repo.split('/').collect();
        if parts.len() < 2
            || parts
                .iter()
                .any(|p| p.is_empty() || p.chars().any(char::is_whitespace))
        {
            return Err(MemoryError::InvalidScope(format!(
                "{repo:?} is not owner/name"
            )));
        }
        Ok(Self::Repo {
            account: account.to_owned(),
            repo: repo.to_owned(),
        })
    }

    fn columns(&self) -> (Option<&str>, Option<&str>) {
        match self {
            Self::Global => (None, None),
            Self::Repo { account, repo } => (Some(account), Some(repo)),
        }
    }

    fn from_columns(account: Option<String>, repo: Option<String>) -> Self {
        match (account, repo) {
            (Some(account), Some(repo)) => Self::Repo { account, repo },
            _ => Self::Global,
        }
    }

    /// `global` or `owner/name (account)`.
    #[must_use]
    pub fn label(&self) -> String {
        match self {
            Self::Global => "global".into(),
            Self::Repo { account, repo } => format!("{repo} ({account})"),
        }
    }
}

macro_rules! word_enum {
    ($(#[$meta:meta])* $name:ident { $($(#[$vmeta:meta])* $variant:ident = $word:literal),+ $(,)? }) => {
        $(#[$meta])*
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
        #[serde(rename_all = "snake_case")]
        pub enum $name { $($(#[$vmeta])* $variant),+ }

        impl $name {
            pub const ALL: &[Self] = &[$(Self::$variant),+];

            #[must_use]
            pub fn as_str(self) -> &'static str {
                match self { $(Self::$variant => $word),+ }
            }

            /// The value for its word, as the command line and the database spell it.
            #[must_use]
            pub fn parse(word: &str) -> Option<Self> {
                match word { $($word => Some(Self::$variant),)+ _ => None }
            }

            fn read(word: &str) -> rusqlite::Result<Self> {
                Self::parse(word).ok_or_else(|| unknown(word))
            }
        }
    };
}

word_enum!(
    /// What an entry is.
    Kind {
        Fact = "fact",
        Procedure = "procedure",
        Preference = "preference",
        Location = "location",
    }
);
word_enum!(
    /// Who wrote an entry or a change.
    Origin {
        Human = "human",
        Worker = "worker",
        Optimization = "optimization",
    }
);
word_enum!(
    /// Whether an entry is used: proposed entries wait for a person's approval (or for workers of
    /// several issues, [`learn::CONFIRMING_ISSUES`]); disputed ones were reported wrong or
    /// outdated by a worker and wait for a person.
    Status {
        Active = "active",
        Proposed = "proposed",
        Archived = "archived",
        Disputed = "disputed",
    }
);
word_enum!(
    /// What a version in the history did.
    Change {
        Created = "created",
        Edited = "edited",
        Approved = "approved",
        Archived = "archived",
        Restored = "restored",
        Reverted = "reverted",
        /// Workers of enough issues proposed it ([`learn::CONFIRMING_ISSUES`]).
        Confirmed = "confirmed",
        /// A worker reported it wrong or outdated.
        Disputed = "disputed",
    }
);

fn unknown(word: &str) -> rusqlite::Error {
    rusqlite::Error::FromSqlConversionFailure(
        0,
        rusqlite::types::Type::Text,
        Box::new(MemoryError::UnknownValue(word.to_owned())),
    )
}

/// One memory entry as stored now.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Entry {
    pub id: i64,
    pub scope: Scope,
    pub kind: Kind,
    pub text: String,
    pub origin: Origin,
    pub status: Status,
    pub pinned: bool,
    pub use_count: i64,
    /// RFC 3339, `None` until first used.
    pub last_used: Option<String>,
    pub created: String,
    pub updated: String,
    /// The number of the current version in [`Store::history`].
    pub version: i64,
    /// Rough token estimate of the text ([`estimate_tokens`]).
    pub tokens: usize,
    /// Which worker's issue disputed it and why (`account/owner/repo#n: reason`), while it is
    /// disputed.
    pub note: Option<String>,
    /// The number of issues whose workers proposed it ([`learn`]).
    pub seen_in: i64,
    /// A person's note for the next optimisation run ("this server no longer uses it"), until a
    /// run answers it with a new proposal ([`optimize`]). Not part of the entry's versions.
    pub review: Option<String>,
}

/// One version of an entry: what it was after `change`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Version {
    pub version: i64,
    pub at: String,
    pub change: Change,
    pub origin: Origin,
    pub scope: Scope,
    pub kind: Kind,
    pub text: String,
    pub status: Status,
    pub pinned: bool,
    /// Why the change was made, where one was given (a dispute's reason, where a proposal came
    /// from).
    pub note: Option<String>,
}

/// A new entry.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewEntry {
    pub scope: Scope,
    pub kind: Kind,
    pub text: String,
    pub origin: Origin,
    pub status: Status,
    pub pinned: bool,
}

/// The fields a change sets; `None` keeps the field.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Edit {
    pub scope: Option<Scope>,
    pub kind: Option<Kind>,
    pub text: Option<String>,
    pub status: Option<Status>,
    pub pinned: Option<bool>,
}

/// Which entries [`Store::list`] returns.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ScopeFilter {
    /// Every entry.
    All,
    /// Global entries only.
    Global,
    /// What applies in one repository: the global entries and its own.
    AppliesTo { account: String, repo: String },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Filter {
    pub scope: ScopeFilter,
    /// Empty: every status.
    pub statuses: Vec<Status>,
    pub kind: Option<Kind>,
}

impl Default for Filter {
    /// Everything in use or waiting for approval, not the archive.
    fn default() -> Self {
        Self {
            scope: ScopeFilter::All,
            statuses: vec![Status::Active, Status::Proposed],
            kind: None,
        }
    }
}

/// Rough token count of `text` for a language model: a quarter of its characters, at least one
/// per word. Good enough to compare entries and budget a context, not a tokenizer.
#[must_use]
pub fn estimate_tokens(text: &str) -> usize {
    text.chars()
        .count()
        .div_ceil(4)
        .max(text.split_whitespace().count())
}

/// The estimate of all `entries` together.
#[must_use]
pub fn total_tokens(entries: &[Entry]) -> usize {
    entries.iter().map(|e| e.tokens).sum()
}

/// Checks and normalises an entry's text: trimmed, not empty, not too long, no secret.
///
/// # Errors
/// See [`MemoryError::Empty`], [`MemoryError::TooLong`], [`MemoryError::Secret`].
pub fn validate_text(text: &str) -> Result<String, MemoryError> {
    let text = text.trim();
    if text.is_empty() {
        return Err(MemoryError::Empty);
    }
    let chars = text.chars().count();
    if chars > MAX_TEXT_CHARS {
        return Err(MemoryError::TooLong { chars });
    }
    guard::check(text).map_err(MemoryError::Secret)?;
    Ok(text.to_owned())
}

/// A document is either in use or archived: every other status counts as in use.
const fn restrict_status(status: Status) -> Status {
    match status {
        Status::Archived => Status::Archived,
        _ => Status::Active,
    }
}

/// Makes a file readable by its user only (Unix; on Windows the config folder already is).
fn restrict(path: &Path) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        let _ = std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600));
    }
    #[cfg(not(unix))]
    let _ = path;
}

pub(crate) fn now() -> String {
    jiff::Timestamp::now()
        .round(jiff::Unit::Second)
        .map_or_else(|_| jiff::Timestamp::now().to_string(), |t| t.to_string())
}

const ENTRY_COLUMNS: &str = "id, account, repo, kind, text, origin, status, pinned, use_count, \
     last_used, created, updated, version, note, \
     (SELECT count(*) FROM sightings s WHERE s.entry_id = entries.id), review";

fn entry_from(row: &Row<'_>) -> rusqlite::Result<Entry> {
    let text: String = row.get(4)?;
    Ok(Entry {
        id: row.get(0)?,
        scope: Scope::from_columns(row.get(1)?, row.get(2)?),
        kind: Kind::read(&row.get::<_, String>(3)?)?,
        tokens: estimate_tokens(&text),
        text,
        origin: Origin::read(&row.get::<_, String>(5)?)?,
        status: Status::read(&row.get::<_, String>(6)?)?,
        pinned: row.get(7)?,
        use_count: row.get(8)?,
        last_used: row.get(9)?,
        created: row.get(10)?,
        updated: row.get(11)?,
        version: row.get(12)?,
        note: row.get(13)?,
        seen_in: row.get(14)?,
        review: row.get(15)?,
    })
}

fn version_from(row: &Row<'_>) -> rusqlite::Result<Version> {
    Ok(Version {
        version: row.get(0)?,
        at: row.get(1)?,
        change: Change::read(&row.get::<_, String>(2)?)?,
        origin: Origin::read(&row.get::<_, String>(3)?)?,
        scope: Scope::from_columns(row.get(4)?, row.get(5)?),
        kind: Kind::read(&row.get::<_, String>(6)?)?,
        text: row.get(7)?,
        status: Status::read(&row.get::<_, String>(8)?)?,
        pinned: row.get(9)?,
        note: row.get(10)?,
    })
}

/// The open memory file.
pub struct Store {
    conn: Connection,
}

impl Store {
    /// Opens (or creates) the memory file in `config_dir`.
    ///
    /// # Errors
    /// See [`Store::open`].
    pub fn open_in(config_dir: &Path) -> Result<Self, MemoryError> {
        std::fs::create_dir_all(config_dir).map_err(|e| MemoryError::Io(e.to_string()))?;
        Self::open(&path_in(config_dir))
    }

    /// Opens (or creates) the memory file at `path` and migrates it to this build's schema.
    ///
    /// # Errors
    /// The file cannot be opened, is damaged or of a newer schema (it is never changed then), or a
    /// migration fails (the file keeps its version).
    pub fn open(path: &Path) -> Result<Self, MemoryError> {
        Self::open_with(path, schema::MIGRATIONS)
    }

    /// Opens the file at `path` migrated only to schema version `version` (tests of later
    /// migrations).
    #[cfg(test)]
    pub(crate) fn open_at_version(path: &Path, version: usize) -> Result<Self, MemoryError> {
        Self::open_with(path, &schema::MIGRATIONS[..version])
    }

    fn open_with(path: &Path, migrations: &[&str]) -> Result<Self, MemoryError> {
        let mut conn = Connection::open(path)?;
        restrict(path);
        conn.busy_timeout(std::time::Duration::from_secs(5))?;
        let check: String = conn
            .query_row("PRAGMA quick_check", [], |r| r.get(0))
            .map_err(|e| match e.sqlite_error_code() {
                Some(rusqlite::ErrorCode::NotADatabase | rusqlite::ErrorCode::DatabaseCorrupt) => {
                    MemoryError::Corrupt
                }
                _ => MemoryError::Sqlite(e),
            })?;
        if check != "ok" {
            return Err(MemoryError::Corrupt);
        }
        conn.pragma_update(None, "foreign_keys", true)?;
        schema::migrate(&mut conn, path, migrations)?;
        Ok(Self { conn })
    }

    /// Stores a new entry; its first version is in the history.
    ///
    /// # Errors
    /// The text is refused ([`validate_text`]) or the write fails.
    pub fn add(&mut self, new: NewEntry) -> Result<Entry, MemoryError> {
        let tx = self.begin_write()?;
        let entry = self.add_noted(&tx, new, None)?;
        tx.commit()?;
        Ok(entry)
    }

    pub(crate) fn begin_write(&self) -> rusqlite::Result<rusqlite::Transaction<'_>> {
        rusqlite::Transaction::new_unchecked(&self.conn, rusqlite::TransactionBehavior::Immediate)
    }

    /// The open file, for the repository notes and context runs that share it
    /// ([`crate::repo_context`]).
    pub(crate) const fn conn(&self) -> &Connection {
        &self.conn
    }

    /// [`Store::add`] with the reason the first version keeps (`note`).
    fn add_noted(
        &self,
        tx: &Connection,
        new: NewEntry,
        note: Option<&str>,
    ) -> Result<Entry, MemoryError> {
        let text = validate_text(&new.text)?;
        let (account, repo) = new.scope.columns();
        let at = now();
        tx.execute(
            "INSERT INTO entries (account, repo, kind, text, origin, status, pinned, created, updated)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?8)",
            params![
                account,
                repo,
                new.kind.as_str(),
                text,
                new.origin.as_str(),
                new.status.as_str(),
                new.pinned,
                at
            ],
        )?;
        let id = tx.last_insert_rowid();
        record(tx, id, Change::Created, new.origin, &at, note)?;
        self.get(id)?.ok_or(MemoryError::NotFound(id))
    }

    /// One entry, `None` when there is none with `id`.
    ///
    /// # Errors
    /// The read fails.
    pub fn get(&self, id: i64) -> Result<Option<Entry>, MemoryError> {
        Ok(self
            .conn
            .query_row(
                &format!("SELECT {ENTRY_COLUMNS} FROM entries WHERE id = ?1"),
                [id],
                entry_from,
            )
            .optional()?)
    }

    fn existing(&self, id: i64) -> Result<Entry, MemoryError> {
        self.get(id)?.ok_or(MemoryError::NotFound(id))
    }

    /// Changes an entry; the former version stays in the history. A change that sets nothing new
    /// returns the entry as it is and records nothing.
    ///
    /// # Errors
    /// No such entry, the text is refused or the write fails.
    pub fn edit(&mut self, id: i64, edit: Edit, origin: Origin) -> Result<Entry, MemoryError> {
        let tx = self.begin_write()?;
        let entry = self.edit_in_transaction(id, edit, origin)?;
        tx.commit()?;
        Ok(entry)
    }

    fn edit_in_transaction(
        &self,
        id: i64,
        edit: Edit,
        origin: Origin,
    ) -> Result<Entry, MemoryError> {
        let old = self.existing(id)?;
        let text = match edit.text {
            Some(text) => validate_text(&text)?,
            None => old.text.clone(),
        };
        let scope = edit.scope.unwrap_or_else(|| old.scope.clone());
        let kind = edit.kind.unwrap_or(old.kind);
        let status = edit.status.unwrap_or(old.status);
        let pinned = edit.pinned.unwrap_or(old.pinned);
        if (&scope, kind, &text, status, pinned)
            == (&old.scope, old.kind, &old.text, old.status, old.pinned)
        {
            return Ok(old);
        }
        let change = match (old.status, status) {
            (a, b) if a == b => Change::Edited,
            (_, Status::Archived) => Change::Archived,
            (_, Status::Disputed) => Change::Disputed,
            (Status::Archived | Status::Disputed, _) => Change::Restored,
            (Status::Proposed, Status::Active) => Change::Approved,
            _ => Change::Edited,
        };
        // A person who keeps it disputed keeps the worker's reason; any other status drops it.
        let note = (status == Status::Disputed)
            .then(|| old.note.clone())
            .flatten();
        let entry = self.write(
            &self.conn,
            id,
            (&scope, kind, &text, status, pinned),
            (change, origin),
            (note.as_deref(), None),
        )?;
        Ok(entry)
    }

    /// Moves an entry to the archive (kept, not used); undone by restoring an older version.
    ///
    /// # Errors
    /// No such entry or the write fails.
    pub fn archive(&mut self, id: i64, origin: Origin) -> Result<Entry, MemoryError> {
        self.edit(
            id,
            Edit {
                status: Some(Status::Archived),
                ..Edit::default()
            },
            origin,
        )
    }

    /// Sets an entry back to what it was in `version`, as a new version (nothing is lost).
    ///
    /// # Errors
    /// No such entry or version, the old text is refused now, or the write fails.
    pub fn revert(&mut self, id: i64, version: i64, origin: Origin) -> Result<Entry, MemoryError> {
        let tx = self.begin_write()?;
        let entry = self.revert_in_transaction(id, version, origin)?;
        tx.commit()?;
        Ok(entry)
    }

    fn revert_in_transaction(
        &self,
        id: i64,
        version: i64,
        origin: Origin,
    ) -> Result<Entry, MemoryError> {
        let old = self
            .history(id)?
            .into_iter()
            .find(|v| v.version == version)
            .ok_or(MemoryError::NoVersion { id, version })?;
        validate_text(&old.text)?;
        let note = (old.status == Status::Disputed)
            .then_some(old.note.as_deref())
            .flatten();
        let entry = self.write(
            &self.conn,
            id,
            (&old.scope, old.kind, &old.text, old.status, old.pinned),
            (Change::Reverted, origin),
            (note, None),
        )?;
        Ok(entry)
    }

    /// Writes an entry's fields as a new version. `entry_note` is the entry's note from now on,
    /// `change_note` the reason the history keeps with this version.
    fn write(
        &self,
        tx: &Connection,
        id: i64,
        (scope, kind, text, status, pinned): (&Scope, Kind, &str, Status, bool),
        (change, origin): (Change, Origin),
        (entry_note, change_note): (Option<&str>, Option<&str>),
    ) -> Result<Entry, MemoryError> {
        let (account, repo) = scope.columns();
        let at = now();
        let changed = tx.execute(
            "UPDATE entries SET account = ?2, repo = ?3, kind = ?4, text = ?5, status = ?6,
                 pinned = ?7, updated = ?8, note = ?9, version = version + 1,
                 review = CASE WHEN ?6 = 'archived' THEN NULL ELSE review END
             WHERE id = ?1",
            params![
                id,
                account,
                repo,
                kind.as_str(),
                text,
                status.as_str(),
                pinned,
                at,
                entry_note
            ],
        )?;
        if changed == 0 {
            return Err(MemoryError::NotFound(id));
        }
        record(tx, id, change, origin, &at, change_note)?;
        self.existing(id)
    }

    /// Deletes an entry and its history for good.
    ///
    /// # Errors
    /// No such entry or the write fails.
    pub fn remove(&mut self, id: i64) -> Result<(), MemoryError> {
        let removed = self
            .conn
            .execute("DELETE FROM entries WHERE id = ?1", [id])?;
        if removed == 0 {
            return Err(MemoryError::NotFound(id));
        }
        Ok(())
    }

    /// The entries `filter` selects: pinned first, then oldest first.
    ///
    /// # Errors
    /// The read fails.
    pub fn list(&self, filter: &Filter) -> Result<Vec<Entry>, MemoryError> {
        let mut stmt = self.conn.prepare(&format!(
            "SELECT {ENTRY_COLUMNS} FROM entries ORDER BY pinned DESC, id"
        ))?;
        let rows = stmt.query_map([], entry_from)?;
        let mut out = Vec::new();
        for entry in rows {
            let entry = entry?;
            let scope_fits = match &filter.scope {
                ScopeFilter::All => true,
                ScopeFilter::Global => entry.scope == Scope::Global,
                ScopeFilter::AppliesTo { account, repo } => match &entry.scope {
                    Scope::Global => true,
                    Scope::Repo {
                        account: a,
                        repo: r,
                    } => a == account && r.eq_ignore_ascii_case(repo),
                },
            };
            if scope_fits
                && (filter.statuses.is_empty() || filter.statuses.contains(&entry.status))
                && filter.kind.is_none_or(|k| k == entry.kind)
            {
                out.push(entry);
            }
        }
        Ok(out)
    }

    /// Every version of an entry, oldest first.
    ///
    /// # Errors
    /// No such entry or the read fails.
    pub fn history(&self, id: i64) -> Result<Vec<Version>, MemoryError> {
        self.existing(id)?;
        let mut stmt = self.conn.prepare(
            "SELECT version, at, change, origin, account, repo, kind, text, status, pinned, note
             FROM history WHERE entry_id = ?1 ORDER BY version",
        )?;
        let rows = stmt.query_map([id], version_from)?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Counts a use of each entry in `ids` (unknown ids are skipped); no new version.
    ///
    /// # Errors
    /// The write fails.
    pub fn mark_used(&mut self, ids: &[i64]) -> Result<(), MemoryError> {
        let at = now();
        let tx = self.conn.transaction()?;
        for id in ids {
            tx.execute(
                "UPDATE entries SET use_count = use_count + 1, last_used = ?2 WHERE id = ?1",
                params![id, at],
            )?;
        }
        tx.commit()?;
        Ok(())
    }
}

/// Copies the entry's current fields into its history as its current version, with `note` as
/// the reason of the change.
fn record(
    tx: &Connection,
    id: i64,
    change: Change,
    origin: Origin,
    at: &str,
    note: Option<&str>,
) -> rusqlite::Result<()> {
    tx.execute(
        "INSERT INTO history (entry_id, version, at, change, origin, account, repo, kind, text,
             status, pinned, note)
         SELECT id, version, ?2, ?3, ?4, account, repo, kind, text, status, pinned, ?5
         FROM entries WHERE id = ?1",
        params![id, at, change.as_str(), origin.as_str(), note],
    )?;
    Ok(())
}

#[cfg(test)]
mod tests;
