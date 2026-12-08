//! The satellites' warnings and errors on the main host (#2558). Each satellite keeps its full log
//! in its own log folder; the main host's dispatcher asks every few minutes for the warn and error
//! lines written since its last pull ([`lines_since`] on the satellite) and appends them to
//! `<log folder>/satellites/<host>.jsonl` ([`append`]). `gitoodo diagnose` and the log audit read
//! them next to this machine's own files ([`files`]), so a satellite's faults show where the
//! fleet is looked at, without a pull of the whole log.
//!
//! The files count against the log budget like any other (one level below the log folder). Each
//! file rotates at [`FILE_CAP`] and keeps one older generation (`.1`). The cursor per host is a
//! small file next to it (`<host>.cursor`, Unix milliseconds of the newest line taken).

use std::fs::{self, OpenOptions};
use std::io::{BufRead, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use super::timeline::{Line, log_files};

/// The folder below the log folder that holds the mirrors.
pub const DIR: &str = "satellites";
/// Most lines and bytes one pull answers: the oldest are kept and the rest follows with the next
/// pull, so a satellite that logged a storm catches up over a few pulls.
pub const MAX_LINES: usize = 1000;
pub const MAX_BYTES: usize = 1024 * 1024;
/// Size at which a mirror rotates.
pub const FILE_CAP: u64 = 2 * 1024 * 1024;
/// How far back the first pull of a host reaches.
pub const FIRST_PULL_MS: i64 = 24 * 3_600_000;

/// Whether a line belongs in the mirror: warnings and errors only.
#[must_use]
pub fn is_wanted(level: &str) -> bool {
    matches!(level, "warn" | "error")
}

/// The satellite's side: its own warn and error lines written after `since_ms`, oldest first, at
/// most [`MAX_LINES`] and [`MAX_BYTES`]; `true` when more are left for the next pull. A cut never
/// splits the lines of one millisecond, so the next pull (after the newest one sent) misses none.
#[must_use]
pub fn lines_since(dir: &Path, since_ms: i64) -> (Vec<String>, bool) {
    let since_time =
        SystemTime::UNIX_EPOCH + Duration::from_millis(u64::try_from(since_ms.max(0)).unwrap_or(0));
    let mut found: Vec<(i64, u64, String)> = Vec::new();
    for file in log_files(dir) {
        // A file not written since the cursor holds nothing new.
        let fresh = fs::metadata(&file)
            .and_then(|m| m.modified())
            .is_ok_and(|m| m >= since_time);
        if !fresh {
            continue;
        }
        let Ok(handle) = fs::File::open(&file) else {
            continue;
        };
        for raw in std::io::BufReader::new(handle).lines() {
            let Ok(raw) = raw else {
                break;
            };
            // Cheap test before the parse: most lines are info.
            if !(raw.contains(r#""level":"warn""#) || raw.contains(r#""level":"error""#)) {
                continue;
            }
            if let Some(line) = Line::parse(&raw, None)
                && line.at > since_ms
                && is_wanted(&line.level)
            {
                found.push((line.at, line.seq, raw));
            }
        }
    }
    found.sort_by_key(|(at, seq, _)| (*at, *seq));
    let mut bytes = 0;
    let mut take = found.len();
    for (i, (_, _, raw)) in found.iter().enumerate() {
        bytes += raw.len();
        if i == MAX_LINES || bytes > MAX_BYTES {
            take = i;
            break;
        }
    }
    let more = take < found.len();
    if more && take > 0 {
        let cut_at = found[take].0;
        let whole = found[..take].iter().rposition(|(at, _, _)| *at != cut_at);
        // Only lines of one millisecond: send them anyway, the cursor still moves on.
        take = whole.map_or(take, |i| i + 1);
    }
    found.truncate(take);
    (found.into_iter().map(|(_, _, raw)| raw).collect(), more)
}

/// A host name as a file name: letters, digits, `.`, `-` and `_`; anything else becomes `_`.
fn file_stem(host: &str) -> String {
    host.chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_') {
                c
            } else {
                '_'
            }
        })
        .collect()
}

fn mirror_dir(log_dir: &Path) -> PathBuf {
    log_dir.join(DIR)
}

/// Unix milliseconds of the newest line taken from `host`; `None` before its first pull.
#[must_use]
pub fn cursor(log_dir: &Path, host: &str) -> Option<i64> {
    fs::read_to_string(mirror_dir(log_dir).join(format!("{}.cursor", file_stem(host))))
        .ok()?
        .trim()
        .parse()
        .ok()
}

/// Where the next pull of `host` starts at `now_ms`.
#[must_use]
pub fn since(log_dir: &Path, host: &str, now_ms: i64) -> i64 {
    cursor(log_dir, host).unwrap_or(now_ms - FIRST_PULL_MS)
}

/// Appends the lines `host` answered to its mirror (rotating at [`FILE_CAP`]) and moves its
/// cursor to the newest. Lines that do not parse are dropped.
///
/// # Errors
/// When the folder or the files cannot be written.
pub fn append(log_dir: &Path, host: &str, lines: &[String]) -> std::io::Result<usize> {
    let dir = mirror_dir(log_dir);
    fs::create_dir_all(&dir)?;
    let stem = file_stem(host);
    let path = dir.join(format!("{stem}.jsonl"));
    if fs::metadata(&path).is_ok_and(|m| m.len() >= FILE_CAP) {
        fs::rename(&path, dir.join(format!("{stem}.jsonl.1")))?;
    }
    let mut newest = None;
    let mut out = String::new();
    let mut count = 0;
    for raw in lines {
        let raw = raw.trim();
        let Some(line) = Line::parse(raw, None) else {
            continue;
        };
        newest = Some(newest.map_or(line.at, |n: i64| n.max(line.at)));
        out.push_str(raw);
        out.push('\n');
        count += 1;
    }
    if !out.is_empty() {
        OpenOptions::new()
            .create(true)
            .append(true)
            .open(&path)?
            .write_all(out.as_bytes())?;
    }
    if let Some(at) = newest.filter(|at| cursor(log_dir, host).is_none_or(|c| *at > c)) {
        fs::write(dir.join(format!("{stem}.cursor")), at.to_string())?;
    }
    Ok(count)
}

/// The mirror files with their host, older generation first.
#[must_use]
pub fn files(log_dir: &Path) -> Vec<(String, PathBuf)> {
    let Ok(entries) = fs::read_dir(mirror_dir(log_dir)) else {
        return Vec::new();
    };
    let mut out: Vec<(String, PathBuf)> = entries
        .flatten()
        .filter_map(|entry| {
            let name = entry.file_name().to_string_lossy().into_owned();
            let host = name
                .strip_suffix(".jsonl.1")
                .or_else(|| name.strip_suffix(".jsonl"))?;
            Some((host.to_owned(), entry.path()))
        })
        .collect();
    out.sort_by(|a, b| {
        a.0.cmp(&b.0).then_with(|| {
            let current = |p: &Path| p.extension().is_some_and(|e| e == "jsonl");
            current(&a.1).cmp(&current(&b.1))
        })
    });
    out
}

/// The mirrored lines that `keep` accepts, each marked with its satellite.
pub fn read(log_dir: &Path, mut keep: impl FnMut(&Line) -> bool) -> Vec<Line> {
    let mut out = Vec::new();
    for (host, path) in files(log_dir) {
        let Ok(handle) = fs::File::open(&path) else {
            continue;
        };
        for raw in std::io::BufReader::new(handle).lines() {
            let Ok(raw) = raw else {
                break;
            };
            if let Some(line) = Line::parse(&raw, Some(&host))
                && keep(&line)
            {
                out.push(line);
            }
        }
    }
    out
}

/// One satellite's mirrored warnings and errors in a period.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct HostSummary {
    pub host: String,
    /// Unix milliseconds of the newest line taken from it at all (its cursor).
    pub newest: Option<i64>,
    /// `(level, event)` -> count in the period, most frequent first.
    pub events: Vec<((String, String), u64)>,
}

/// Per mirrored satellite, its warnings and errors since `since_ms`.
#[must_use]
pub fn summary(log_dir: &Path, since_ms: i64) -> Vec<HostSummary> {
    let mut by_host: std::collections::BTreeMap<
        String,
        std::collections::BTreeMap<(String, String), u64>,
    > = std::collections::BTreeMap::new();
    for (host, _) in files(log_dir) {
        by_host.entry(host).or_default();
    }
    for line in read(log_dir, |l| l.at >= since_ms) {
        let host = line.remote.clone().unwrap_or_default();
        *by_host
            .entry(host)
            .or_default()
            .entry((line.level, line.event))
            .or_default() += 1;
    }
    by_host
        .into_iter()
        .map(|(host, events)| {
            let mut events: Vec<_> = events.into_iter().collect();
            events.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
            HostSummary {
                newest: cursor(log_dir, &host),
                host,
                events,
            }
        })
        .collect()
}

/// The satellites block of `gitoodo diagnose`: per satellite its most frequent warnings and
/// errors (at most `top`), or that it had none; empty without mirrors.
#[must_use]
pub fn render_summary(hosts: &[HostSummary], now_ms: i64, top: usize) -> String {
    use std::fmt::Write as _;
    if hosts.is_empty() {
        return String::new();
    }
    let mut out = String::from("Satellites (warnings and errors mirrored here):\n");
    for host in hosts {
        let age = host.newest.map_or_else(
            || "never pulled".to_owned(),
            |at| format!("newest line {} min ago", (now_ms - at).max(0) / 60_000),
        );
        let total: u64 = host.events.iter().map(|(_, n)| n).sum();
        let _ = writeln!(out, "  {}: {total} ({age})", host.host);
        for ((level, event), count) in host.events.iter().take(top) {
            let _ = writeln!(out, "    {count:>5}  {level:<5} {event}");
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(ms: i64, seq: u64, level: &str, event: &str) -> String {
        let ts = time::OffsetDateTime::from_unix_timestamp_nanos(i128::from(ms) * 1_000_000)
            .unwrap()
            .format(&time::format_description::well_known::Rfc3339)
            .unwrap();
        format!(
            r#"{{"v":2,"ts":"{ts}","seq":{seq},"level":"{level}","proc":"satellite","pid":1,"event":"{event}","msg":"m","ctx":{{}}}}"#
        )
    }

    #[test]
    fn a_satellite_answers_its_new_warnings_and_errors_oldest_first() {
        let dir = tempfile::tempdir().unwrap();
        let text = [
            line(1_000, 1, "warn", "old.warn"),
            line(3_000, 3, "error", "new.error"),
            line(2_000, 2, "info", "new.info"),
            line(2_500, 4, "warn", "new.warn"),
        ]
        .join("\n");
        fs::write(dir.path().join("satellite.jsonl"), text).unwrap();
        let (lines, more) = lines_since(dir.path(), 1_000);
        assert!(!more);
        let events: Vec<String> = lines
            .iter()
            .map(|l| Line::parse(l, None).unwrap().event)
            .collect();
        assert_eq!(events, ["new.warn", "new.error"]);
    }

    #[test]
    fn a_long_answer_stops_between_two_milliseconds() {
        let dir = tempfile::tempdir().unwrap();
        let mut text: Vec<String> = (0..MAX_LINES as u64)
            .map(|i| line(10_000 + i64::try_from(i).unwrap(), i, "warn", "storm"))
            .collect();
        // The cut falls into the lines of the last millisecond, which follow whole.
        let last = 10_000 + i64::try_from(MAX_LINES).unwrap() - 1;
        text.push(line(last, 5_000, "warn", "storm"));
        fs::write(dir.path().join("satellite.jsonl"), text.join("\n")).unwrap();
        let (lines, more) = lines_since(dir.path(), 0);
        assert!(more);
        assert_eq!(lines.len(), MAX_LINES - 1);
        let next = Line::parse(lines.last().unwrap(), None).unwrap().at;
        let (rest, more) = lines_since(dir.path(), next);
        assert!(!more);
        assert_eq!(rest.len(), 2);
    }

    #[test]
    fn the_mirror_keeps_a_cursor_rotates_and_reads_with_the_host() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(
            since(dir.path(), "mac mini", 100_000_000),
            100_000_000 - FIRST_PULL_MS
        );
        let got = append(
            dir.path(),
            "mac mini",
            &[
                line(5_000, 1, "warn", "a"),
                "not json".into(),
                line(4_000, 2, "error", "b"),
            ],
        )
        .unwrap();
        assert_eq!(got, 2);
        assert_eq!(cursor(dir.path(), "mac mini"), Some(5_000));
        assert!(dir.path().join("satellites/mac_mini.jsonl").exists());
        let read = read(dir.path(), |_| true);
        assert_eq!(read.len(), 2);
        assert_eq!(read[0].remote.as_deref(), Some("mac_mini"));

        // An older line does not move the cursor back.
        append(dir.path(), "mac mini", &[line(1_000, 3, "warn", "c")]).unwrap();
        assert_eq!(cursor(dir.path(), "mac mini"), Some(5_000));

        let big = dir.path().join("satellites/mac_mini.jsonl");
        fs::write(&big, vec![b'x'; usize::try_from(FILE_CAP).unwrap()]).unwrap();
        append(dir.path(), "mac mini", &[line(6_000, 4, "warn", "d")]).unwrap();
        assert!(dir.path().join("satellites/mac_mini.jsonl.1").exists());
        assert_eq!(files(dir.path()).len(), 2);
        let hosts = summary(dir.path(), 0);
        assert_eq!(hosts.len(), 1);
        assert_eq!(hosts[0].newest, Some(6_000));
        let text = render_summary(&hosts, 66_000, 8);
        assert!(
            text.contains("mac_mini: 1 (newest line 1 min ago)"),
            "{text}"
        );
        assert!(text.contains("warn  d"), "{text}");
    }
}
