//! Non-blocking, size-rotating file output for log lines.
//!
//! Callers only enqueue ([`FileSink::send`] never waits); one background thread writes. When the
//! queue is full, lines are dropped and counted, and the count is logged once space is back.
//! When the directory cannot be written, lines are discarded and opening is retried later; the
//! app never notices.
//!
//! # One writer per file
//! Every process writes its own file (`gitoodo.log` for the app, `<service>.jsonl` for each
//! service). The writer holds an advisory lock on the sidecar `<file>.lock` for its whole life;
//! a second process that finds the name taken writes `<stem>-<pid>.<ext>` instead, so two
//! processes never append to or rotate the same file. The budget pruner
//! ([`super::budget`]) reads the same lock to tell a live file from a stale one.
//!
//! # The cap always holds
//! A line is written only if the file stays within its cap. Rotation renames the current file to
//! `.1`; where that is refused (Windows: another process holds the file without
//! `FILE_SHARE_DELETE`), the content is copied to `.1` and the current file truncated in place.
//! If that fails too, lines are dropped (and counted) until a retry succeeds; the writer never
//! keeps appending to a full file.

use crate::links::{is_link, resolve_link};
use std::fs::{self, File, OpenOptions};
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, SyncSender, TrySendError, sync_channel};
use std::time::{Duration, Instant};

/// Name of the app's current log file; rotated files get `.1` (newest) to `.N` (oldest).
pub const LOG_FILE_NAME: &str = "gitoodo.log";
/// Rotate once the current file would grow beyond this size.
pub const DEFAULT_MAX_FILE_BYTES: u64 = 5 * 1024 * 1024;
/// Number of rotated generations kept next to the current file; older ones are deleted. One
/// process therefore holds at most `(1 + DEFAULT_MAX_FILES) * DEFAULT_MAX_FILE_BYTES` = 20 MiB.
pub const DEFAULT_MAX_FILES: usize = 3;
/// Extension of the sidecar lock file a live writer holds.
pub const LOCK_SUFFIX: &str = ".lock";
const QUEUE_LINES: usize = 4096;
const REOPEN_AFTER: Duration = Duration::from_secs(30);

/// Destination for finished log lines (one JSON object, newline included).
pub trait LineSink: Send + Sync + 'static {
    /// Hands over one line without blocking.
    fn send(&self, line: Vec<u8>);
}

/// `dispatcher.jsonl` + 4711 -> `dispatcher-4711.jsonl`; the extension starts at the first dot.
#[must_use]
pub fn per_process_name(name: &str, pid: u32) -> String {
    match name.split_once('.') {
        Some((stem, ext)) => format!("{stem}-{pid}.{ext}"),
        None => format!("{name}-{pid}"),
    }
}

/// Size-based rotation of `<dir>/<name>`. Synchronous; used by the background thread.
#[derive(Debug)]
pub struct RotatingFile {
    dir: PathBuf,
    name: String,
    max_bytes: u64,
    max_files: usize,
    file: Option<File>,
    size: u64,
    retry_at: Option<Instant>,
    /// Rotation failed; lines are dropped until then instead of overfilling the file.
    blocked_until: Option<Instant>,
    /// Sidecar lock held while this process owns the name; `None` before the first open or where
    /// the file system cannot lock.
    lock: Option<File>,
    claimed: bool,
}

impl RotatingFile {
    /// Prepares the file; nothing is opened before the first write.
    #[must_use]
    pub fn new(dir: PathBuf, name: &str, max_bytes: u64, max_files: usize) -> Self {
        Self {
            dir,
            name: name.to_owned(),
            max_bytes: max_bytes.max(1),
            max_files,
            file: None,
            size: 0,
            retry_at: None,
            blocked_until: None,
            lock: None,
            claimed: false,
        }
    }

    /// File name this writer ended up with (after a possible per-process fallback).
    #[must_use]
    pub fn name(&self) -> &str {
        &self.name
    }

    fn path(&self, index: usize) -> PathBuf {
        if index == 0 {
            self.dir.join(&self.name)
        } else {
            self.dir.join(format!("{}.{index}", self.name))
        }
    }

    /// Appends one line, rotating first if it would exceed the size limit. Returns `false` when
    /// the line was dropped. Failures are swallowed: logging must never break the app.
    pub fn write_line(&mut self, line: &[u8]) -> bool {
        let now = Instant::now();
        if self.blocked_until.is_some_and(|until| now < until) {
            return false;
        }
        if !self.ensure_open() {
            return false;
        }
        let len = u64::try_from(line.len()).unwrap_or(u64::MAX);
        if len > self.max_bytes {
            return false;
        }
        if self.size.saturating_add(len) > self.max_bytes {
            let rotated = self.rotate();
            if !rotated || !self.ensure_open() || self.size.saturating_add(len) > self.max_bytes {
                // Never append past the cap: drop until a later rotation succeeds.
                self.file = None;
                self.blocked_until = Some(now + REOPEN_AFTER);
                return false;
            }
        }
        self.blocked_until = None;
        let written = self.file.as_mut().map(|file| file.write_all(line));
        if let Some(Ok(())) = written {
            self.size = self.size.saturating_add(len);
            true
        } else {
            self.fail();
            false
        }
    }

    /// Pushes buffered bytes to the OS.
    pub fn flush(&mut self) {
        if let Some(file) = self.file.as_mut()
            && file.flush().is_err()
        {
            self.fail();
        }
    }

    fn fail(&mut self) {
        self.file = None;
        self.retry_at = Some(Instant::now() + REOPEN_AFTER);
    }

    /// Takes the sidecar lock of the configured name, or of the per-process name when another
    /// live process owns it.
    fn claim(&mut self) {
        self.claimed = true;
        match try_lock_sidecar(&self.dir.join(&self.name)) {
            Claim::Held(file) => self.lock = Some(file),
            Claim::Unsupported => {}
            Claim::Taken => {
                self.name = per_process_name(&self.name, std::process::id());
                if let Claim::Held(file) = try_lock_sidecar(&self.dir.join(&self.name)) {
                    self.lock = Some(file);
                }
            }
        }
    }

    fn ensure_open(&mut self) -> bool {
        if self.file.is_some() {
            return true;
        }
        if self.retry_at.is_some_and(|at| Instant::now() < at) {
            return false;
        }
        if fs::create_dir_all(&self.dir).is_err() {
            self.fail();
            return false;
        }
        if !self.claimed {
            self.claim();
        }
        let opened = resolve_link(&self.path(0)).and_then(|_| {
            // Refuse a dangling link or a loop instead of creating the target behind it.
            let mut options = OpenOptions::new();
            options.create(true).append(true);
            // Only the user reads the log, also in a shared folder like `$XDG_STATE_HOME`.
            #[cfg(unix)]
            std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
            options.open(self.path(0))
        });
        match opened {
            Ok(file) => {
                self.size = file.metadata().map(|m| m.len()).unwrap_or(0);
                self.file = Some(file);
                self.retry_at = None;
                self.delete_surplus();
                true
            }
            Err(_) => {
                self.fail();
                false
            }
        }
    }

    /// Moves the current file out of the way; `true` when it is now empty or gone.
    fn rotate(&mut self) -> bool {
        self.file = None;
        let current = self.path(0);
        let current_is_link = is_link(&current);
        if self.max_files == 0 {
            if !current_is_link && fs::remove_file(&current).is_ok() {
                return true;
            }
            return truncate(&current);
        }
        fs::remove_file(self.path(self.max_files)).ok();
        for index in (1..self.max_files).rev() {
            fs::rename(self.path(index), self.path(index + 1)).ok();
        }
        // A linked current file keeps its link: copy the content on and empty the target. The
        // same fallback covers a rename the OS refuses (a file held open elsewhere on Windows).
        if !current_is_link && fs::rename(&current, self.path(1)).is_ok() {
            return true;
        }
        fs::copy(&current, self.path(1)).is_ok() && truncate(&current)
    }

    /// Deletes rotated files beyond the limit (for example after the limit was lowered).
    fn delete_surplus(&self) {
        let Ok(entries) = fs::read_dir(&self.dir) else {
            return;
        };
        for entry in entries.flatten() {
            let name = entry.file_name();
            let index = name
                .to_str()
                .and_then(|n| n.strip_prefix(self.name.as_str()))
                .and_then(|rest| rest.strip_prefix('.'))
                .and_then(|n| n.parse::<usize>().ok());
            if index.is_some_and(|i| i > self.max_files) {
                fs::remove_file(entry.path()).ok();
            }
        }
    }
}

fn truncate(path: &Path) -> bool {
    OpenOptions::new()
        .write(true)
        .truncate(true)
        .open(path)
        .is_ok()
}

/// Outcome of trying to lock `<file>.lock`.
pub(crate) enum Claim {
    /// Locked by us; dropping the file releases it.
    Held(File),
    /// Another live process holds it.
    Taken,
    /// The lock file cannot be created or the file system cannot lock.
    Unsupported,
}

/// Tries to lock the sidecar of `file` without waiting.
pub(crate) fn try_lock_sidecar(file: &Path) -> Claim {
    let mut name = file.as_os_str().to_owned();
    name.push(LOCK_SUFFIX);
    let Ok(lock) = OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(PathBuf::from(name))
    else {
        return Claim::Unsupported;
    };
    match lock.try_lock() {
        Ok(()) => Claim::Held(lock),
        Err(fs::TryLockError::WouldBlock) => Claim::Taken,
        Err(fs::TryLockError::Error(_)) => Claim::Unsupported,
    }
}

enum Message {
    Line(Vec<u8>),
    Flush(SyncSender<()>),
}

/// Queue in front of a [`RotatingFile`] with a single writer thread.
#[derive(Debug, Clone)]
pub struct FileSink {
    sender: Option<SyncSender<Message>>,
    dropped: Arc<AtomicU64>,
}

impl FileSink {
    /// Starts the writer thread for `<dir>/<name>`. If the thread cannot start, the sink silently
    /// discards everything.
    #[must_use]
    pub fn start(dir: &Path, name: &str, max_bytes: u64, max_files: usize) -> Self {
        let (sender, receiver) = sync_channel(QUEUE_LINES);
        let dropped = Arc::new(AtomicU64::new(0));
        let file = RotatingFile::new(dir.to_path_buf(), name, max_bytes, max_files);
        let counter = Arc::clone(&dropped);
        let spawned = std::thread::Builder::new()
            .name("gitoodo-log".into())
            .spawn(move || run_writer(file, &receiver, &counter));
        Self {
            sender: spawned.ok().map(|_| sender),
            dropped,
        }
    }

    /// Waits until every line queued so far is written, at most `timeout`. Used by tests and
    /// by the panic hook before the process aborts.
    pub fn flush(&self, timeout: Duration) {
        let Some(sender) = &self.sender else {
            return;
        };
        let (ack, done) = sync_channel(1);
        let deadline = Instant::now() + timeout;
        let mut message = Message::Flush(ack);
        loop {
            match sender.try_send(message) {
                Ok(()) => break,
                Err(TrySendError::Disconnected(_)) => return,
                Err(TrySendError::Full(back)) => {
                    if Instant::now() >= deadline {
                        return;
                    }
                    message = back;
                    std::thread::sleep(Duration::from_millis(1));
                }
            }
        }
        done.recv_timeout(deadline.saturating_duration_since(Instant::now()))
            .ok();
    }
}

impl LineSink for FileSink {
    fn send(&self, line: Vec<u8>) {
        let Some(sender) = &self.sender else {
            return;
        };
        if sender.try_send(Message::Line(line)).is_err() {
            self.dropped.fetch_add(1, Ordering::Relaxed);
        }
    }
}

fn run_writer(mut file: RotatingFile, receiver: &Receiver<Message>, dropped: &AtomicU64) {
    // Lines lost to a full queue or a blocked file, reported once writing works again.
    let mut lost = 0_u64;
    while let Ok(message) = receiver.recv() {
        lost += dropped.swap(0, Ordering::Relaxed);
        if lost > 0 && file.write_line(&super::layer::dropped_line(lost)) {
            lost = 0;
        }
        match message {
            Message::Line(line) => {
                if !file.write_line(&line) {
                    lost += 1;
                }
            }
            Message::Flush(ack) => {
                file.flush();
                ack.try_send(()).ok();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(dir: &Path) -> Vec<String> {
        let mut names: Vec<String> = fs::read_dir(dir)
            .unwrap()
            .map(|e| e.unwrap().file_name().into_string().unwrap())
            .filter(|n| !n.ends_with(LOCK_SUFFIX))
            .collect();
        names.sort();
        names
    }

    #[test]
    fn rotates_by_size_and_keeps_bounded_count() {
        let dir = tempfile::tempdir().unwrap();
        let mut file = RotatingFile::new(dir.path().to_path_buf(), LOG_FILE_NAME, 20, 2);
        for i in 0..10 {
            assert!(file.write_line(format!("line-{i:03}-abcde\n").as_bytes()));
        }
        assert_eq!(
            names(dir.path()),
            ["gitoodo.log", "gitoodo.log.1", "gitoodo.log.2"]
        );
        let current = fs::read_to_string(dir.path().join("gitoodo.log")).unwrap();
        let newest_old = fs::read_to_string(dir.path().join("gitoodo.log.1")).unwrap();
        let oldest = fs::read_to_string(dir.path().join("gitoodo.log.2")).unwrap();
        assert_eq!(current, "line-009-abcde\n");
        assert_eq!(newest_old, "line-008-abcde\n");
        assert_eq!(oldest, "line-007-abcde\n");
    }

    #[test]
    fn a_line_beyond_the_cap_is_dropped() {
        let dir = tempfile::tempdir().unwrap();
        let mut file = RotatingFile::new(dir.path().to_path_buf(), "s.jsonl", 10, 1);
        assert!(!file.write_line(b"0123456789abc\n"));
        assert!(file.write_line(b"short\n"));
        assert_eq!(
            fs::read_to_string(dir.path().join("s.jsonl")).unwrap(),
            "short\n"
        );
    }

    /// The Windows failure mode (rename refused, file cannot be truncated) reproduced on every
    /// platform: `.1` is a non-empty folder, so neither the rename nor the copy can succeed. The
    /// writer must drop lines instead of growing the full file.
    #[test]
    fn failed_rotation_never_writes_past_the_cap() {
        let dir = tempfile::tempdir().unwrap();
        let blocker = dir.path().join("svc.jsonl.1");
        fs::create_dir(&blocker).unwrap();
        fs::write(blocker.join("keep"), "x").unwrap();
        let mut file = RotatingFile::new(dir.path().to_path_buf(), "svc.jsonl", 32, 1);
        let mut written = 0;
        for i in 0..50 {
            if file.write_line(format!("line-{i:03}-abcdef\n").as_bytes()) {
                written += 1;
            }
        }
        let len = fs::metadata(dir.path().join("svc.jsonl")).unwrap().len();
        assert!(len <= 32, "{len}");
        assert_eq!(written, 2);
        // Once the obstacle is gone, rotation works again after the retry delay.
        fs::remove_dir_all(&blocker).unwrap();
        file.blocked_until = Some(Instant::now());
        assert!(file.write_line(b"after-retry\n"));
        assert_eq!(
            fs::read_to_string(dir.path().join("svc.jsonl")).unwrap(),
            "after-retry\n"
        );
    }

    /// Windows: another process holds the current file open without `FILE_SHARE_DELETE` (an
    /// editor, a virus scanner). The rename fails, copy + truncate takes over, the cap holds and
    /// nothing panics.
    #[cfg(windows)]
    #[test]
    fn held_open_file_keeps_the_cap_on_windows() {
        use std::os::windows::fs::OpenOptionsExt as _;
        const FILE_SHARE_READ: u32 = 1;
        const FILE_SHARE_WRITE: u32 = 2;
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("svc.jsonl");
        let mut file = RotatingFile::new(dir.path().to_path_buf(), "svc.jsonl", 64, 2);
        assert!(file.write_line(b"first-line-0123456789\n"));
        let held = OpenOptions::new()
            .read(true)
            .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE)
            .open(&path)
            .unwrap();
        let mut kept = 0;
        for i in 0..100 {
            if file.write_line(format!("line-{i:03}-abcdefghij\n").as_bytes()) {
                kept += 1;
            }
            assert!(fs::metadata(&path).unwrap().len() <= 64);
        }
        drop(held);
        assert!(kept > 2, "{kept}");
        assert!(dir.path().join("svc.jsonl.1").exists());
    }

    #[test]
    fn a_second_process_gets_its_own_file() {
        let dir = tempfile::tempdir().unwrap();
        let mut first = RotatingFile::new(dir.path().to_path_buf(), "dispatcher.jsonl", 100, 1);
        assert!(first.write_line(b"a\n"));
        // A second writer in this test plays the other process: the sidecar lock is taken.
        let mut second = RotatingFile::new(dir.path().to_path_buf(), "dispatcher.jsonl", 100, 1);
        assert!(second.write_line(b"b\n"));
        let own = per_process_name("dispatcher.jsonl", std::process::id());
        assert_eq!(second.name(), own);
        assert_eq!(
            fs::read_to_string(dir.path().join("dispatcher.jsonl")).unwrap(),
            "a\n"
        );
        assert_eq!(fs::read_to_string(dir.path().join(own)).unwrap(), "b\n");
        assert_eq!(per_process_name("gitoodo.log", 7), "gitoodo-7.log");
    }

    #[cfg(unix)]
    #[test]
    fn linked_file_and_folder_survive_rotation() {
        use std::os::unix::fs::symlink;
        let dir = tempfile::tempdir().unwrap();
        let real = tempfile::tempdir().unwrap();
        fs::write(real.path().join("real.log"), "").unwrap();
        symlink(real.path().join("real.log"), dir.path().join("gitoodo.log")).unwrap();
        let mut file = RotatingFile::new(dir.path().to_path_buf(), LOG_FILE_NAME, 20, 2);
        for i in 0..3 {
            file.write_line(format!("line-{i:03}-abcdefgh\n").as_bytes());
        }
        assert!(is_link(&dir.path().join("gitoodo.log")));
        assert_eq!(
            fs::read_to_string(real.path().join("real.log")).unwrap(),
            "line-002-abcdefgh\n"
        );
        assert_eq!(
            fs::read_to_string(dir.path().join("gitoodo.log.1")).unwrap(),
            "line-001-abcdefgh\n"
        );
        // Whole folder linked (relative link).
        let parent = tempfile::tempdir().unwrap();
        fs::create_dir(parent.path().join("real-logs")).unwrap();
        symlink("real-logs", parent.path().join("logs")).unwrap();
        let mut file = RotatingFile::new(parent.path().join("logs"), LOG_FILE_NAME, 20, 1);
        for i in 0..2 {
            file.write_line(format!("line-{i:03}-abcdefgh\n").as_bytes());
        }
        assert!(parent.path().join("real-logs/gitoodo.log.1").exists());
    }

    #[cfg(unix)]
    #[test]
    fn dangling_and_looping_log_links_write_nothing() {
        use std::os::unix::fs::symlink;
        let dir = tempfile::tempdir().unwrap();
        symlink("missing.log", dir.path().join("gitoodo.log")).unwrap();
        let mut file = RotatingFile::new(dir.path().to_path_buf(), LOG_FILE_NAME, 1000, 2);
        file.write_line(b"x\n");
        assert!(!dir.path().join("missing.log").exists());
        let other = tempfile::tempdir().unwrap();
        symlink("gitoodo.log", other.path().join("gitoodo.log")).unwrap();
        let mut file = RotatingFile::new(other.path().to_path_buf(), LOG_FILE_NAME, 1000, 2);
        file.write_line(b"x\n");
        assert_eq!(names(other.path()).len(), 1);
    }

    #[test]
    fn surplus_files_are_deleted_on_open() {
        let dir = tempfile::tempdir().unwrap();
        for i in 1..=6 {
            fs::write(dir.path().join(format!("gitoodo.log.{i}")), "old").unwrap();
        }
        fs::write(dir.path().join("other.txt"), "keep").unwrap();
        let mut file = RotatingFile::new(dir.path().to_path_buf(), LOG_FILE_NAME, 1000, 3);
        file.write_line(b"x\n");
        assert_eq!(
            names(dir.path()),
            [
                "gitoodo.log",
                "gitoodo.log.1",
                "gitoodo.log.2",
                "gitoodo.log.3",
                "other.txt"
            ]
        );
    }

    #[test]
    fn unwritable_directory_is_ignored() {
        let dir = tempfile::tempdir().unwrap();
        let blocker = dir.path().join("not-a-dir");
        fs::write(&blocker, "file").unwrap();
        let sink = FileSink::start(&blocker.join("logs"), LOG_FILE_NAME, 1000, 2);
        for _ in 0..10 {
            sink.send(b"line\n".to_vec());
        }
        sink.flush(Duration::from_secs(5));
        assert!(!blocker.join("logs").exists());
    }

    #[test]
    fn sink_writes_in_order_after_flush() {
        let dir = tempfile::tempdir().unwrap();
        let sink = FileSink::start(dir.path(), LOG_FILE_NAME, 1 << 20, 2);
        for i in 0..100 {
            sink.send(format!("{i}\n").into_bytes());
        }
        sink.flush(Duration::from_secs(5));
        let text = fs::read_to_string(dir.path().join(LOG_FILE_NAME)).unwrap();
        let expected: String = (0..100).map(|i| format!("{i}\n")).collect();
        assert_eq!(text, expected);
    }
}
