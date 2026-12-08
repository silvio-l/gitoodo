//! Files pasted or dropped into a worker's terminal: a pasted image is kept in the temporary
//! folder of the machine the worker runs on, and the agent gets file paths the way the coding
//! agents take them. Native prompts attach either a pasted path or a file reference. An ACP
//! terminal uses a reference it resolves to an image block when the person submits the prompt.

use gitoodo_core::agent::AgentKind;
use gitoodo_core::agent::worker::ACP_TERMINAL;
use gitoodo_core::dispatcher_rpc::MAX_PASTE_FILE;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, SystemTime};

/// The folder in the machine's temporary folder that keeps pasted files.
pub const FOLDER: &str = "gitoodo-paste";

/// Pasted files older than this are removed when the next one is kept.
const KEEP: Duration = Duration::from_secs(7 * 24 * 60 * 60);

/// Image formats shared by the terminal paste and ACP attachment paths.
pub fn image_media_type(path: &Path) -> Option<&'static str> {
    match path.extension()?.to_str()?.to_ascii_lowercase().as_str() {
        "png" => Some("image/png"),
        "jpg" | "jpeg" => Some("image/jpeg"),
        "webp" => Some("image/webp"),
        "gif" => Some("image/gif"),
        _ => None,
    }
}

/// Image attachments on this PTY. Gemini receives a private folder for this session, accessible
/// to the native input prompt or to the ACP client for the lifetime of the agent.
pub enum Images {
    Paths,
    Gemini(tempfile::TempDir),
    GeminiAcp(tempfile::TempDir),
}

pub fn gemini_acp(args: &[String]) -> bool {
    matches!(args, [marker, protocol, ..]
        if marker == ACP_TERMINAL && protocol == "--experimental-acp")
}

impl Images {
    pub fn for_session(agent: Option<AgentKind>, args: &[String]) -> std::io::Result<Self> {
        let acp = gemini_acp(args);
        if !acp && agent != Some(AgentKind::Gemini) {
            return Ok(Self::Paths);
        }
        let mut builder = tempfile::Builder::new();
        builder.prefix("gitoodo-paste-");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            builder.permissions(std::fs::Permissions::from_mode(0o700));
        }
        let dir = builder.tempdir()?;
        Ok(if acp {
            Self::GeminiAcp(dir)
        } else {
            Self::Gemini(dir)
        })
    }

    pub fn launch_args(&self, args: &mut Vec<String>) {
        if let Self::Gemini(dir) = self {
            args.splice(
                0..0,
                [
                    "--include-directories".into(),
                    dir.path().to_string_lossy().into_owned(),
                ],
            );
        }
    }

    pub fn acp_dir(&self) -> Option<&Path> {
        match self {
            Self::GeminiAcp(dir) => Some(dir.path()),
            _ => None,
        }
    }

    pub fn keep_and_paste(
        &self,
        name: &str,
        bytes: &[u8],
        bracketed: bool,
    ) -> std::io::Result<Vec<u8>> {
        let dir = match self {
            Self::Paths => std::env::temp_dir().join(FOLDER),
            Self::Gemini(dir) | Self::GeminiAcp(dir) => dir.path().to_path_buf(),
        };
        let path = save(&dir, name, bytes)?;
        let keys = match self {
            Self::Paths => paste(
                &[path.to_string_lossy().into_owned()],
                bracketed,
                cfg!(windows),
            ),
            Self::Gemini(_) => gemini_reference(&path.to_string_lossy(), bracketed, cfg!(windows)),
            Self::GeminiAcp(_) => {
                acp_image_marker(&path.file_name().unwrap_or_default().to_string_lossy())
            }
        };
        Ok(keys)
    }
}

/// Type the '@' separately so Gemini's option to escape it in pasted text preserves the file
/// reference. The rest uses Gemini's platform-specific path escapes.
fn gemini_reference(path: &str, bracketed: bool, windows: bool) -> Vec<u8> {
    if path.is_empty() || path.chars().any(char::is_control) {
        return Vec::new();
    }
    let path = if windows && path.contains(',') {
        format!("\"{path}\"")
    } else {
        let quoted = quote(path, windows);
        if windows {
            quoted
        } else {
            quoted.replace(',', "\\,")
        }
    };
    if bracketed {
        format!(" @\x1b[200~{path}\x1b[201~ ").into_bytes()
    } else {
        format!(" @{path} ").into_bytes()
    }
}

/// A pasted file arriving in pieces (`Frame::File`).
#[derive(Default)]
pub struct Incoming {
    bytes: Vec<u8>,
    too_large: bool,
}

impl Incoming {
    /// Adds a piece; after the `last` one the whole file, unless it grew over
    /// `MAX_PASTE_FILE` (then nothing, and the next piece starts a new file).
    pub fn piece(&mut self, bytes: &[u8], last: bool) -> Option<Vec<u8>> {
        if self.bytes.len() + bytes.len() > MAX_PASTE_FILE {
            self.too_large = true;
            self.bytes = Vec::new();
        } else if !self.too_large {
            self.bytes.extend_from_slice(bytes);
        }
        if !last {
            return None;
        }
        let too_large = std::mem::take(&mut self.too_large);
        let bytes = std::mem::take(&mut self.bytes);
        (!too_large).then_some(bytes)
    }
}

/// Keeps `bytes` in `dir` (created private to the user) under a new name that ends in `name`'s
/// safe characters, and removes pasted files older than a week.
///
/// # Errors
/// The folder or the file cannot be written.
pub fn save(dir: &Path, name: &str, bytes: &[u8]) -> std::io::Result<PathBuf> {
    static COUNT: AtomicU32 = AtomicU32::new(0);
    create_private(dir)?;
    prune(dir, SystemTime::now());
    let millis = SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .map_or(0, |d| u64::try_from(d.as_millis()).unwrap_or(u64::MAX));
    let n = COUNT.fetch_add(1, Ordering::Relaxed);
    let path = dir.join(saved_name(&safe_name(name), millis, n));
    write_private(&path, bytes)?;
    Ok(path)
}

fn saved_name(safe_name: &str, millis: u64, count: u32) -> String {
    format!("paste-{millis:016x}-{count:08x}-{safe_name}")
}

fn acp_image_marker(file_name: &str) -> Vec<u8> {
    format!(" [Image:{file_name}] ").into_bytes()
}

/// The hosted worker writes the real marker. The fixed-width filename fields let the
/// dispatcher count its characters without needing the host's filename.
pub fn acp_draft_keys(safe_name: &str) -> Vec<u8> {
    acp_image_marker(&saved_name(safe_name, 0, 0))
}

/// Letters, digits, `.`, `_` and `-` of the name's last part (others become `_`), at most 60
/// characters with the extension kept; `file` when nothing is left.
pub(crate) fn safe_name(name: &str) -> String {
    let last = name.rsplit(['/', '\\']).next().unwrap_or_default();
    let safe: String = last
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-') {
                c
            } else {
                '_'
            }
        })
        .collect();
    let safe = safe.trim_start_matches('.');
    if safe.is_empty() {
        return "file".to_owned();
    }
    if safe.len() <= 60 {
        return safe.to_owned();
    }
    let ext = safe
        .rfind('.')
        .map(|i| &safe[i..])
        .filter(|e| e.len() <= 10)
        .unwrap_or_default();
    format!("{}{ext}", &safe[..60 - ext.len()])
}

pub(crate) fn create_private(dir: &Path) -> std::io::Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt as _;
        std::fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(dir)
    }
    #[cfg(not(unix))]
    std::fs::create_dir_all(dir)
}

pub(crate) fn write_private(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    use std::io::Write as _;
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt as _;
        options.mode(0o600);
    }
    options.open(path)?.write_all(bytes)
}

fn prune(dir: &Path, now: SystemTime) {
    prune_older(dir, now, "paste-");
}

/// Removes the files in `dir` older than a week whose name starts with `prefix`.
pub(crate) fn prune_older(dir: &Path, now: SystemTime, prefix: &str) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let old = entry
            .metadata()
            .and_then(|m| m.modified())
            .is_ok_and(|t| now.duration_since(t).is_ok_and(|age| age > KEEP));
        if old && entry.file_name().to_string_lossy().starts_with(prefix) {
            let _ = std::fs::remove_file(entry.path());
        }
    }
}

/// The keys that paste `paths` into the agent's prompt: each path on its own, as a bracketed
/// paste when the agent asked for those (the agents attach an image only from a paste), with a
/// space after each so the next word or path stands apart. Paths with control characters are
/// left out.
#[must_use]
pub fn paste(paths: &[String], bracketed: bool, windows: bool) -> Vec<u8> {
    let mut keys = Vec::new();
    for path in paths {
        if path.is_empty() || path.chars().any(char::is_control) {
            continue;
        }
        let quoted = quote(path, windows);
        if bracketed {
            keys.extend_from_slice(b"\x1b[200~");
            keys.extend_from_slice(quoted.as_bytes());
            keys.extend_from_slice(b"\x1b[201~");
        } else {
            keys.extend_from_slice(quoted.as_bytes());
        }
        keys.push(b' ');
    }
    keys
}

/// A path as one word: on Unix every character outside a plain set gets a backslash (the agents
/// undo backslashes, and only one pair of quotes); on Windows a path with spaces or special
/// characters goes in double quotes.
fn quote(path: &str, windows: bool) -> String {
    let plain = |c: char| {
        c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | '/' | '@' | ':' | '-' | '+' | ',')
    };
    if windows {
        let simple = path.chars().all(|c| plain(c) || c == '\\' || !c.is_ascii());
        return if simple {
            path.to_owned()
        } else {
            format!("\"{path}\"")
        };
    }
    let mut out = String::with_capacity(path.len());
    for c in path.chars() {
        if !plain(c) && c.is_ascii() {
            out.push('\\');
        }
        out.push(c);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(unix)]
    #[test]
    fn gemini_clipboard_directories_are_private_at_creation() {
        use std::os::unix::fs::PermissionsExt as _;

        let native = Images::for_session(Some(AgentKind::Gemini), &[]).unwrap();
        let Images::Gemini(native) = native else {
            panic!("expected a native Gemini clipboard directory");
        };
        let args = [ACP_TERMINAL.into(), "--experimental-acp".into()];
        let acp = Images::for_session(Some(AgentKind::Gemini), &args).unwrap();
        for dir in [native.path(), acp.acp_dir().unwrap()] {
            assert_eq!(dir.metadata().unwrap().permissions().mode() & 0o077, 0);
        }
    }

    #[test]
    fn pieces_make_the_file_and_an_oversized_one_is_dropped() {
        let mut incoming = Incoming::default();
        assert_eq!(incoming.piece(b"ab", false), None);
        assert_eq!(incoming.piece(b"c", true), Some(b"abc".to_vec()));
        assert_eq!(incoming.piece(b"", true), Some(Vec::new()));
        let big = vec![0u8; MAX_PASTE_FILE];
        assert_eq!(incoming.piece(&big, false), None);
        assert_eq!(incoming.piece(b"x", false), None);
        assert_eq!(incoming.piece(b"y", true), None);
        assert_eq!(incoming.piece(b"next", true), Some(b"next".to_vec()));
    }

    #[test]
    fn a_saved_file_keeps_its_extension_and_stays_private() {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().join(FOLDER);
        let a = save(&folder, "Bildschirmfoto 2026-11-19 um 10.00.png", b"png").unwrap();
        let b = save(&folder, "../../etc/passwd", b"x").unwrap();
        assert_eq!(std::fs::read(&a).unwrap(), b"png");
        let name = a.file_name().unwrap().to_string_lossy().into_owned();
        assert!(name.starts_with("paste-"), "{name}");
        assert!(
            name.ends_with("-Bildschirmfoto_2026-11-19_um_10.00.png"),
            "{name}"
        );
        assert_eq!(b.parent().unwrap(), folder);
        assert!(b.to_string_lossy().ends_with("-passwd"), "{b:?}");
        assert_ne!(a, b);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            let mode = |p: &Path| std::fs::metadata(p).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode(&folder), 0o700);
            assert_eq!(mode(&a), 0o600);
        }
    }

    #[test]
    fn old_pasted_files_are_removed() {
        let dir = tempfile::tempdir().unwrap();
        let old = dir.path().join("paste-1-0-old.png");
        let other = dir.path().join("notes.txt");
        std::fs::write(&old, b"x").unwrap();
        std::fs::write(&other, b"x").unwrap();
        prune(
            dir.path(),
            SystemTime::now() + KEEP + Duration::from_secs(60),
        );
        assert!(!old.exists());
        assert!(other.exists());
    }

    #[test]
    fn a_long_name_is_cut_before_its_extension() {
        let name = format!("{}.jpeg", "x".repeat(100));
        let safe = safe_name(&name);
        assert_eq!(safe.len(), 60);
        assert!(safe.ends_with("x.jpeg"));
        assert_eq!(safe_name(".."), "file");
        assert_eq!(safe_name("Grüße.png"), "Gr__e.png");
    }

    #[test]
    fn clipboard_image_paths_with_spaces_are_gemini_references() {
        assert_eq!(
            gemini_reference(r"C:\My Pictures\shot.png", true, true),
            b" @\x1b[200~\"C:\\My Pictures\\shot.png\"\x1b[201~ "
        );
        assert_eq!(
            gemini_reference("/tmp/My Pictures, 1/shot.png", true, false),
            b" @\x1b[200~/tmp/My\\ Pictures\\,\\ 1/shot.png\x1b[201~ "
        );
    }

    #[test]
    fn paths_are_pasted_one_by_one_as_one_word_each() {
        let paths = vec![
            "/tmp/gitoodo-paste/paste-1-0-shot.png".to_owned(),
            "/Users/me/Mein Ordner/Bild (1).jpg".to_owned(),
            "/Users/me/Größe's.txt".to_owned(),
            "/bad\x1b[201~path".to_owned(),
        ];
        let keys = String::from_utf8(paste(&paths, true, false)).unwrap();
        assert_eq!(
            keys,
            "\x1b[200~/tmp/gitoodo-paste/paste-1-0-shot.png\x1b[201~ \
             \x1b[200~/Users/me/Mein\\ Ordner/Bild\\ \\(1\\).jpg\x1b[201~ \
             \x1b[200~/Users/me/Größe\\'s.txt\x1b[201~ "
        );
        let plain = String::from_utf8(paste(&paths[..1], false, false)).unwrap();
        assert_eq!(plain, "/tmp/gitoodo-paste/paste-1-0-shot.png ");
        let windows = vec![
            r"C:\Users\me\shot.png".to_owned(),
            r"C:\Users\me\My Pictures\a.png".to_owned(),
        ];
        let keys = String::from_utf8(paste(&windows, false, true)).unwrap();
        assert_eq!(
            keys,
            "C:\\Users\\me\\shot.png \"C:\\Users\\me\\My Pictures\\a.png\" "
        );
    }
}
