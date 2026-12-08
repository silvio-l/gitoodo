//! Reading a Codex session log (`rollout-*.jsonl`), plain or compressed (`rollout-*.jsonl.zst`,
//! as Codex keeps older logs). The compressed form is decoded as a stream with `ruzstd` (pure
//! Rust); at most [`MAX_DECODED`] bytes are decoded, so a broken or hostile file costs little.

use std::io::{BufRead, BufReader, Read, Seek, SeekFrom};
use std::path::Path;

/// Most bytes decoded from one compressed log.
pub const MAX_DECODED: u64 = 256 * 1024 * 1024;

/// Whether `name` is a Codex session log's file name, plain or compressed.
#[must_use]
pub fn is_log_name(name: &str) -> bool {
    name.starts_with("rollout-") && (name.ends_with(".jsonl") || name.ends_with(".jsonl.zst"))
}

fn compressed(path: &Path) -> bool {
    path.extension().is_some_and(|e| e == "zst")
}

/// The decoded content of the compressed log at `path` as a stream, cut at [`MAX_DECODED`].
fn decoded(path: &Path) -> Option<impl Read> {
    let file = std::fs::File::open(path).ok()?;
    let decoder = ruzstd::decoding::StreamingDecoder::new(BufReader::new(file)).ok()?;
    Some(decoder.take(MAX_DECODED))
}

/// The log's first line, at most `max` bytes of it (`None`: no complete line within them).
#[must_use]
pub fn first_line(path: &Path, max: u64) -> Option<String> {
    let reader: Box<dyn Read> = if compressed(path) {
        Box::new(decoded(path)?)
    } else {
        Box::new(std::fs::File::open(path).ok()?)
    };
    let mut line = Vec::new();
    BufReader::new(reader.take(max))
        .read_until(b'\n', &mut line)
        .ok()?;
    if line.last() != Some(&b'\n') {
        return None;
    }
    line.pop();
    Some(String::from_utf8_lossy(&line).into_owned())
}

/// The log's last `bytes` bytes as text, starting at a whole line (a cut first line is
/// dropped). A plain log is read from its end; a compressed one is decoded and only its end
/// kept.
#[must_use]
pub fn tail(path: &Path, bytes: u64) -> Option<String> {
    let (data, cut) = if compressed(path) {
        decoded_tail(decoded(path)?, bytes)?
    } else {
        let mut file = std::fs::File::open(path).ok()?;
        let len = file.metadata().ok()?.len();
        let start = len.saturating_sub(bytes);
        file.seek(SeekFrom::Start(start)).ok()?;
        let mut data = Vec::new();
        file.take(bytes).read_to_end(&mut data).ok()?;
        (data, start > 0)
    };
    let text = String::from_utf8_lossy(&data);
    Some(if cut {
        text.split_once('\n')
            .map_or_else(String::new, |(_, rest)| rest.to_owned())
    } else {
        text.into_owned()
    })
}

/// The last `bytes` bytes of `reader`, and whether anything came before them.
fn decoded_tail(mut reader: impl Read, bytes: u64) -> Option<(Vec<u8>, bool)> {
    let keep = usize::try_from(bytes).ok()?;
    let mut kept: Vec<u8> = Vec::new();
    let mut cut = false;
    let mut chunk = vec![0_u8; 64 * 1024];
    loop {
        let n = match reader.read(&mut chunk) {
            Ok(0) => break,
            Ok(n) => n,
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            // A log cut while it was written still has its decoded part.
            Err(_) => break,
        };
        kept.extend_from_slice(&chunk[..n]);
        if kept.len() > keep.saturating_mul(2) {
            let drop = kept.len() - keep;
            kept.drain(..drop);
            cut = true;
        }
    }
    if kept.len() > keep {
        let drop = kept.len() - keep;
        kept.drain(..drop);
        cut = true;
    }
    Some((kept, cut))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn compress(text: &str) -> Vec<u8> {
        ruzstd::encoding::compress_to_vec(
            text.as_bytes(),
            ruzstd::encoding::CompressionLevel::Fastest,
        )
    }

    #[test]
    fn log_names_are_plain_or_compressed() {
        assert!(is_log_name("rollout-2026-11-29T19-59-54-01a2.jsonl"));
        assert!(is_log_name("rollout-2026-11-29T19-59-54-01a2.jsonl.zst"));
        assert!(!is_log_name("rollout-1.json"));
        assert!(!is_log_name("history.jsonl"));
    }

    #[test]
    fn a_compressed_log_reads_like_a_plain_one() {
        let dir = tempfile::tempdir().unwrap();
        let lines: Vec<String> = (0..2000)
            .map(|i| format!("{{\"type\":\"event_msg\",\"n\":{i}}}"))
            .collect();
        let text = format!("{}\n", lines.join("\n"));
        let plain = dir.path().join("rollout-1.jsonl");
        let packed = dir.path().join("rollout-1.jsonl.zst");
        std::fs::write(&plain, &text).unwrap();
        std::fs::write(&packed, compress(&text)).unwrap();
        for path in [&plain, &packed] {
            assert_eq!(first_line(path, 1024).as_deref(), Some(lines[0].as_str()));
            let end = tail(path, 4096).unwrap();
            assert!(end.ends_with(&format!("{}\n", lines[1999])));
            // Whole lines only.
            assert!(end.starts_with("{\"type\""));
            assert!(end.len() <= 4096);
            // A short log is read whole.
            assert_eq!(tail(path, 1 << 20).unwrap(), text);
        }
        // A first line longer than allowed is none.
        assert_eq!(first_line(&packed, 10), None);
    }

    #[test]
    fn a_broken_compressed_log_reads_as_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("rollout-1.jsonl.zst");
        std::fs::write(&path, b"not zstd at all").unwrap();
        assert_eq!(first_line(&path, 1024), None);
        assert_eq!(tail(&path, 1024), None);
        // Cut short: what was decoded still counts.
        let full = compress(&"{\"a\":1}\n".repeat(50_000));
        std::fs::write(&path, &full[..full.len() / 2]).unwrap();
        let _ = tail(&path, 1024);
    }
}
