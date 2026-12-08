//! The worker machine's side of the files for worker machines: each file at its place below
//! this machine's home folder, readable for the user only (`0600`, created folders `0700`; on
//! Windows a protected DACL only the user passes), and a record in the state folder of what
//! Gitoodo placed for which main host, so only those copies are ever replaced or removed.
//!
//! A file of the machine's own at the place, or a copy Gitoodo placed that was changed here
//! since, is a conflict: it is reported and never overwritten or deleted. Nothing here reads a
//! file's content into a log, an error text or a report.

use super::{
    FileReport, FileState, Guard, MAX_FILE, MAX_FILES, MAX_TOTAL, PART, Reason, TargetReport,
    Wanted, home_path, is_sha256, sha256_hex, valid_rel,
};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::io::{Read as _, Write as _};
use std::path::{Path, PathBuf};

/// The folder below the state folder that holds the records and the parts in transfer.
pub const FOLDER: &str = "satellite-files";

/// What Gitoodo placed for one main host: each file's path and the hash it wrote, the folders
/// it created for them, the copies it left in place (changed here) that the person has not
/// dismissed yet, and the main host's last contact (seconds since the epoch, 0 unknown).
#[derive(Debug, Default, Serialize, Deserialize)]
struct Record {
    #[serde(default)]
    files: BTreeMap<String, String>,
    #[serde(default)]
    dirs: BTreeSet<String>,
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    kept: BTreeSet<String>,
    #[serde(default)]
    contact: i64,
}

/// One main host's files on this machine.
pub struct Place {
    home: PathBuf,
    dir: PathBuf,
    name: String,
    guard: Guard,
}

/// What lies at a place now.
enum Found {
    Nothing,
    File(String),
    Other(Reason),
}

fn write_kind(error: &std::io::Error) -> String {
    format!("{:?}", error.kind())
}

/// Creates `dir` readable for the user only.
fn private_dir(dir: &Path) -> std::io::Result<()> {
    match std::fs::create_dir(dir) {
        Ok(()) => {}
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists && dir.is_dir() => return Ok(()),
        Err(e) => return Err(e),
    }
    protect_dir(dir)
}

fn protect_dir(dir: &Path) -> std::io::Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700))?;
    }
    #[cfg(windows)]
    gitoodo_pipe_security::protect_private_path(dir, true)?;
    Ok(())
}

/// Writes `bytes` to `path` through a staged file beside it, readable for the user only before
/// the first byte.
fn write_private(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let dir = path
        .parent()
        .ok_or_else(|| std::io::Error::from(std::io::ErrorKind::InvalidInput))?;
    let mut staged = tempfile::Builder::new()
        .prefix(".gitoodo-")
        .suffix(".tmp")
        .tempfile_in(dir)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        staged
            .as_file()
            .set_permissions(std::fs::Permissions::from_mode(0o600))?;
    }
    #[cfg(windows)]
    gitoodo_pipe_security::protect_private_path(staged.path(), false)?;
    staged.write_all(bytes)?;
    staged.as_file().sync_all()?;
    staged.persist(path).map_err(|e| e.error)?;
    Ok(())
}

/// The hash of the file at `path`, read at most [`MAX_FILE`] + 1 bytes (`None` when larger or
/// unreadable).
fn file_hash(path: &Path) -> Option<String> {
    let mut bytes = Vec::new();
    std::fs::File::open(path)
        .ok()?
        .take(MAX_FILE + 1)
        .read_to_end(&mut bytes)
        .ok()?;
    (bytes.len() as u64 <= MAX_FILE).then(|| sha256_hex(&bytes))
}

impl Place {
    /// The files main host `source` placed in `home`, recorded below `state`.
    #[must_use]
    pub fn new(state: &Path, home: &Path, source: &str, guard: Guard) -> Self {
        Self {
            home: home.to_path_buf(),
            dir: state.join(FOLDER),
            name: crate::carry::source_dir_name(source),
            guard,
        }
    }

    /// The files of the main host whose folder name ([`Self::sources`]) is `name`.
    #[must_use]
    pub fn named(state: &Path, home: &Path, name: &str, guard: Guard) -> Self {
        Self {
            home: home.to_path_buf(),
            dir: state.join(FOLDER),
            name: name.to_owned(),
            guard,
        }
    }

    fn record_path(&self) -> PathBuf {
        self.dir.join(format!("{}.json", self.name))
    }

    fn parts_dir(&self) -> PathBuf {
        self.dir.join(format!("{}.parts", self.name))
    }

    fn load(&self) -> Record {
        std::fs::read(self.record_path())
            .ok()
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_default()
    }

    fn save(&self, record: &Record) -> Result<(), String> {
        let path = self.record_path();
        if record.files.is_empty() && record.dirs.is_empty() && record.kept.is_empty() {
            let _ = std::fs::remove_file(&path);
            return Ok(());
        }
        let bytes = serde_json::to_vec_pretty(record)
            .map_err(|_| "the record of placed files could not be written".to_owned())?;
        if let Some(state) = self.dir.parent() {
            let _ = std::fs::create_dir_all(state);
        }
        private_dir(&self.dir)
            .and_then(|()| write_private(&path, &bytes))
            .map_err(|e| {
                format!(
                    "the record of placed files could not be written: {}",
                    write_kind(&e)
                )
            })
    }

    /// Whether every folder on the way to `rel` is a folder inside the home folder (links that
    /// stay inside it count); the reason otherwise.
    fn way(&self, rel: &str) -> Result<(), Reason> {
        let home_real = std::fs::canonicalize(&self.home).unwrap_or_else(|_| self.home.clone());
        let parts: Vec<&str> = rel.split('/').collect();
        let mut at = self.home.clone();
        for part in &parts[..parts.len().saturating_sub(1)] {
            at = at.join(part);
            match std::fs::symlink_metadata(&at) {
                Err(_) => return Ok(()),
                Ok(meta) if meta.file_type().is_symlink() => {
                    let Ok(real) = std::fs::canonicalize(&at) else {
                        return Err(Reason::NotAFile);
                    };
                    if !real.starts_with(&home_real) || self.guard.refuses(&real) {
                        return Err(Reason::OutsideHome);
                    }
                    if !real.is_dir() {
                        return Err(Reason::NotAFile);
                    }
                }
                Ok(meta) if meta.is_dir() => {}
                Ok(_) => return Err(Reason::NotAFile),
            }
        }
        Ok(())
    }

    fn found(path: &Path) -> Found {
        match std::fs::symlink_metadata(path) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Found::Nothing,
            Err(_) => Found::Other(Reason::Unreadable),
            Ok(meta) if !meta.is_file() => Found::Other(Reason::NotAFile),
            Ok(_) => file_hash(path).map_or(Found::Other(Reason::OwnFile), Found::File),
        }
    }

    /// Where the file `rel` with content `sha` stands here, by the `record`.
    fn check(&self, rel: &str, sha: &str, record: &Record) -> FileReport {
        let failed = |reason| FileReport::new(rel, FileState::Failed, Some(reason));
        let conflict = |reason| FileReport::new(rel, FileState::Conflict, Some(reason));
        if !valid_rel(rel) {
            return failed(Reason::OutsideHome);
        }
        let target = home_path(&self.home, rel);
        if self.guard.refuses(&target) {
            return failed(Reason::Guarded);
        }
        match self.way(rel) {
            Ok(()) => {}
            Err(Reason::OutsideHome) => return failed(Reason::OutsideHome),
            Err(reason) => return conflict(reason),
        }
        let placed = record.files.get(rel);
        match Self::found(&target) {
            Found::Nothing => FileReport::new(rel, FileState::Pending, None),
            Found::Other(Reason::Unreadable) => failed(Reason::Unreadable),
            Found::Other(Reason::OwnFile) if placed.is_some() => conflict(Reason::ChangedThere),
            Found::Other(reason) => conflict(reason),
            Found::File(have) if have == sha => FileReport::new(rel, FileState::Synced, None),
            Found::File(have) if placed == Some(&have) => {
                FileReport::new(rel, FileState::Pending, None)
            }
            Found::File(_) if placed.is_some() => conflict(Reason::ChangedThere),
            Found::File(_) => conflict(Reason::OwnFile),
        }
    }

    /// Removes the copy of `rel` Gitoodo placed with content `sha`: `Some(true)` removed,
    /// `Some(false)` kept (changed here since), `None` gone already.
    fn remove_placed(&self, rel: &str, sha: &str) -> Option<bool> {
        if !valid_rel(rel) {
            return None;
        }
        let target = home_path(&self.home, rel);
        if self.way(rel).is_err() {
            return Some(false);
        }
        match Self::found(&target) {
            Found::Nothing => None,
            Found::File(have) if have == sha => Some(std::fs::remove_file(&target).is_ok()),
            _ => Some(false),
        }
    }

    /// Removes the folders Gitoodo created that hold nothing any more, deepest first.
    fn prune(&self, record: &mut Record) {
        let mut dirs: Vec<String> = record.dirs.iter().cloned().collect();
        dirs.sort_by_key(|d| std::cmp::Reverse(d.matches('/').count()));
        for rel in dirs {
            if record
                .files
                .keys()
                .any(|f| f.starts_with(&format!("{rel}/")))
            {
                continue;
            }
            let dir = home_path(&self.home, &rel);
            if std::fs::symlink_metadata(&dir)
                .is_ok_and(|meta| meta.is_dir() && !meta.file_type().is_symlink())
            {
                // Only when empty: a folder something else now lives in stays, and is no longer
                // Gitoodo's.
                let _ = std::fs::remove_dir(&dir);
            }
            record.dirs.remove(&rel);
        }
    }

    /// Removes the copies in `record` that are unchanged since Gitoodo placed them; the
    /// changed ones stay, are no longer Gitoodo's and are noted as left in place.
    fn remove_files(&self, record: &mut Record, rels: &[String], report: &mut TargetReport) {
        for rel in rels {
            let Some(sha) = record.files.remove(rel) else {
                continue;
            };
            match self.remove_placed(rel, &sha) {
                Some(true) => report.removed.push(rel.clone()),
                Some(false) => {
                    record.kept.insert(rel.clone());
                }
                None => {}
            }
        }
    }

    /// The copies left in place, as the report names them: a path chosen again is no longer
    /// only left in place, and one where nothing is any more needs no word.
    fn settle_kept(&self, record: &mut Record, names: &BTreeSet<&str>, report: &mut TargetReport) {
        record.kept.retain(|rel| {
            !names.contains(rel.as_str())
                && valid_rel(rel)
                && std::fs::symlink_metadata(home_path(&self.home, rel)).is_ok()
        });
        report.kept = record.kept.iter().cloned().collect();
    }

    /// Takes the main host's list at `now` (its contact): removes the copies Gitoodo placed that
    /// are no longer in it (unless changed here since: those stay, are no longer Gitoodo's and
    /// are named as left in place until `dismiss` names them) and says where each listed file
    /// stands; nothing is written yet.
    ///
    /// # Errors
    /// The list breaks the limits or names a path twice; the text names no content.
    pub fn sync(
        &self,
        wanted: &[Wanted],
        dismiss: &[String],
        now: i64,
    ) -> Result<TargetReport, String> {
        if wanted.len() > MAX_FILES {
            return Err(format!("more than {MAX_FILES} files"));
        }
        let total: u64 = wanted.iter().map(|w| w.size).sum();
        if total > MAX_TOTAL || wanted.iter().any(|w| w.size > MAX_FILE) {
            return Err("the files are over the size limit".to_owned());
        }
        let names: BTreeSet<&str> = wanted.iter().map(|w| w.rel.as_str()).collect();
        if names.len() != wanted.len() || wanted.iter().any(|w| !is_sha256(&w.sha256)) {
            return Err("the list of files is not usable".to_owned());
        }
        // Parts of an earlier transfer that broke off are sent again whole.
        let _ = std::fs::remove_dir_all(self.parts_dir());
        let mut record = self.load();
        record.contact = now;
        for rel in dismiss {
            record.kept.remove(rel);
        }
        let mut report = TargetReport::default();
        let gone: Vec<String> = record
            .files
            .keys()
            .filter(|rel| !names.contains(rel.as_str()))
            .cloned()
            .collect();
        self.remove_files(&mut record, &gone, &mut report);
        self.settle_kept(&mut record, &names, &mut report);
        for want in wanted {
            let state = self.check(&want.rel, &want.sha256, &record);
            if state.state == FileState::Synced && record.files.contains_key(&want.rel) {
                record.files.insert(want.rel.clone(), want.sha256.clone());
            }
            report.files.push(state);
        }
        self.prune(&mut record);
        self.save(&record)?;
        Ok(report)
    }

    fn part_path(&self, rel: &str, sha: &str) -> PathBuf {
        let name = &sha256_hex(rel.as_bytes())[..16];
        self.parts_dir().join(format!("{name}-{}", &sha[..16]))
    }

    /// One part of the content of `rel` (`size` bytes, hash `sha`), in order from `offset` 0.
    /// The last part checks the content and places it, if the place still waits for it, and
    /// notes `now` as the main host's contact; the file's state then comes back.
    ///
    /// # Errors
    /// A part out of order, over the limits, or the parts folder could not be written; the text
    /// names no content.
    pub fn receive(
        &self,
        want: &Wanted,
        offset: u64,
        bytes: &[u8],
        last: bool,
        now: i64,
    ) -> Result<Option<FileReport>, String> {
        let (rel, sha) = (want.rel.as_str(), want.sha256.as_str());
        if !valid_rel(rel) || !is_sha256(sha) || want.size > MAX_FILE || bytes.len() > PART {
            return Err("a part of a file is not usable".to_owned());
        }
        if offset + bytes.len() as u64 > want.size {
            return Err(format!("a part of `{rel}` is larger than the file"));
        }
        let parts = self.parts_dir();
        if let Some(state) = self.dir.parent() {
            let _ = std::fs::create_dir_all(state);
        }
        private_dir(&self.dir)
            .and_then(|()| private_dir(&parts))
            .map_err(|e| format!("the parts folder could not be written: {}", write_kind(&e)))?;
        let part = self.part_path(rel, sha);
        let had = std::fs::metadata(&part).map_or(0, |m| m.len());
        if offset != 0 && offset != had {
            let _ = std::fs::remove_file(&part);
            return Err(format!("a part of `{rel}` arrived out of order"));
        }
        let mut options = std::fs::OpenOptions::new();
        options.create(true);
        if offset == 0 {
            options.write(true).truncate(true);
        } else {
            options.append(true);
        }
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
        options
            .open(&part)
            .and_then(|mut file| file.write_all(bytes))
            .map_err(|e| format!("a part of `{rel}` could not be kept: {}", write_kind(&e)))?;
        if !last {
            return Ok(None);
        }
        let content = std::fs::read(&part);
        let _ = std::fs::remove_file(&part);
        let content = content
            .map_err(|e| format!("the parts of `{rel}` could not be read: {}", write_kind(&e)))?;
        if content.len() as u64 != want.size || sha256_hex(&content) != sha {
            return Ok(Some(FileReport::new(
                rel,
                FileState::Failed,
                Some(Reason::Damaged),
            )));
        }
        Ok(Some(self.put(want, &content, now)))
    }

    /// Places `content` of `want` when its place still waits for it.
    fn put(&self, want: &Wanted, content: &[u8], now: i64) -> FileReport {
        let rel = want.rel.as_str();
        let mut record = self.load();
        record.contact = now;
        let now = self.check(rel, &want.sha256, &record);
        if now.state != FileState::Pending {
            return now;
        }
        let failed = |e: &std::io::Error| FileReport {
            detail: Some(write_kind(e)),
            ..FileReport::new(rel, FileState::Failed, Some(Reason::WriteFailed))
        };
        let parts: Vec<&str> = rel.split('/').collect();
        let mut at = self.home.clone();
        let mut so_far = String::new();
        for part in &parts[..parts.len() - 1] {
            at = at.join(part);
            so_far = if so_far.is_empty() {
                (*part).to_owned()
            } else {
                format!("{so_far}/{part}")
            };
            if std::fs::symlink_metadata(&at).is_err() {
                if let Err(e) = private_dir(&at) {
                    let _ = self.save(&record);
                    return failed(&e);
                }
                record.dirs.insert(so_far.clone());
            }
        }
        if let Err(e) = write_private(&home_path(&self.home, rel), content) {
            let _ = self.save(&record);
            return failed(&e);
        }
        record.files.insert(rel.to_owned(), want.sha256.clone());
        if let Err(message) = self.save(&record) {
            return FileReport {
                detail: Some(message),
                ..FileReport::new(rel, FileState::Failed, Some(Reason::WriteFailed))
            };
        }
        FileReport::new(rel, FileState::Synced, None)
    }

    /// Removes every copy Gitoodo placed for this main host (those changed here since stay),
    /// the folders it created that are empty now, and its record.
    #[must_use]
    pub fn drop_all(&self) -> TargetReport {
        let mut record = self.load();
        let mut report = TargetReport::default();
        let rels: Vec<String> = record.files.keys().cloned().collect();
        let before = record.kept.clone();
        self.remove_files(&mut record, &rels, &mut report);
        report.kept = record.kept.difference(&before).cloned().collect();
        self.prune(&mut record);
        let _ = std::fs::remove_file(self.record_path());
        let _ = std::fs::remove_dir_all(self.parts_dir());
        report
    }

    /// Removes the copies Gitoodo placed for this main host when it has not been in touch for
    /// `max_age` seconds at `now`, the same way as on removal from the list: the unchanged ones
    /// and the folders that are empty then; changed ones stay and are named as left in place at
    /// the next contact. A record without a noted contact starts its count now. `None` when
    /// nothing was due.
    pub fn expire(&self, now: i64, max_age: i64) -> Option<TargetReport> {
        let mut record = self.load();
        if record.files.is_empty() {
            return None;
        }
        if record.contact == 0 {
            record.contact = now;
            let _ = self.save(&record);
            return None;
        }
        if now.saturating_sub(record.contact) < max_age {
            return None;
        }
        let mut report = TargetReport::default();
        let rels: Vec<String> = record.files.keys().cloned().collect();
        let before = record.kept.clone();
        self.remove_files(&mut record, &rels, &mut report);
        report.kept = record.kept.difference(&before).cloned().collect();
        self.prune(&mut record);
        let _ = std::fs::remove_dir_all(self.parts_dir());
        let _ = self.save(&record);
        Some(report)
    }

    /// The main hosts that placed files here (their folder names).
    #[must_use]
    pub fn sources(state: &Path) -> Vec<String> {
        let Ok(read) = std::fs::read_dir(state.join(FOLDER)) else {
            return Vec::new();
        };
        let mut out: Vec<String> = read
            .flatten()
            .filter_map(|e| {
                e.file_name()
                    .to_string_lossy()
                    .strip_suffix(".json")
                    .map(str::to_owned)
            })
            .collect();
        out.sort();
        out
    }
}
