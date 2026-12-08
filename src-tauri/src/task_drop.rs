//! Files dropped on the new-task dialog (#1838). The desktop webviews hand a file drop to the shell,
//! which names the files' paths (`tauri://drag-drop`), not their contents. The window remembers
//! the paths of the last drop; the dialog asks what they are (name, size) and reads only the ones
//! it takes, with the limits of `gitoodo_core::task_files`. A path that was not dropped is never
//! read, and neither paths nor contents are logged.

use base64::Engine as _;
use gitoodo_core::task_files::{MAX_FILE_BYTES, MAX_FILES, sniff};
use serde::Serialize;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

/// The paths of the last drop on the window; a new drop replaces them.
static DROPPED: Mutex<Vec<PathBuf>> = Mutex::new(Vec::new());

/// Called for every drop on the main window (`lib.rs`).
pub fn remember(paths: &[PathBuf]) {
    if let Ok(mut held) = DROPPED.lock() {
        *held = paths.to_vec();
    }
}

fn was_dropped(path: &Path) -> bool {
    DROPPED
        .lock()
        .map(|held| held.iter().any(|p| p == path))
        .unwrap_or(false)
}

/// One dropped path as the dialog sees it before reading: its file name, its size and whether it
/// is a regular file at all (a folder or a vanished file is not).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct DroppedFile {
    name: String,
    size: u64,
    file: bool,
}

fn describe(path: &Path, dropped: bool) -> DroppedFile {
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let meta = std::fs::metadata(path).ok().filter(|m| m.is_file());
    DroppedFile {
        name,
        size: meta.as_ref().map_or(0, std::fs::Metadata::len),
        file: dropped && meta.is_some(),
    }
}

/// The bytes of a dropped file the task can take: a regular file within the size limit whose
/// content is one of the task's kinds; `None` otherwise.
fn read_checked(path: &Path) -> Option<Vec<u8>> {
    let meta = std::fs::metadata(path).ok()?;
    let limit = u64::try_from(MAX_FILE_BYTES).ok()?;
    if !meta.is_file() || meta.len() == 0 || meta.len() > limit {
        return None;
    }
    let bytes = std::fs::read(path).ok()?;
    // The file may have grown since it was looked at.
    if bytes.is_empty() || bytes.len() > MAX_FILE_BYTES {
        return None;
    }
    let name = path.file_name()?.to_string_lossy();
    sniff(&name, &bytes).map(|_| bytes)
}

/// What the dropped `paths` are; only the paths of the last drop count as files, at most as many
/// as a task takes (the dialog refuses the rest by count anyway).
#[tauri::command]
pub fn dropped_files(paths: Vec<String>) -> Vec<DroppedFile> {
    paths
        .into_iter()
        .take(MAX_FILES + 1)
        .map(|path| {
            let path = PathBuf::from(path);
            describe(&path, was_dropped(&path))
        })
        .collect()
}

/// The content of the dropped file at `path` in base64; `None` when it was not dropped, is too
/// large or empty, cannot be read or is no kind a task takes.
#[tauri::command]
pub async fn dropped_file_read(path: String) -> Option<String> {
    let path = PathBuf::from(path);
    if !was_dropped(&path) {
        return None;
    }
    tauri::async_runtime::spawn_blocking(move || {
        read_checked(&path).map(|bytes| base64::engine::general_purpose::STANDARD.encode(bytes))
    })
    .await
    .ok()
    .flatten()
}

#[cfg(test)]
mod tests {
    use super::*;

    const PNG: &[u8] = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR";

    fn scratch(test: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("gitoodo-task-drop-{test}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn a_dropped_image_is_described_and_read() {
        let dir = scratch("image");
        let path = dir.join("shot.png");
        std::fs::write(&path, PNG).unwrap();
        assert_eq!(
            describe(&path, true),
            DroppedFile {
                name: "shot.png".into(),
                size: PNG.len() as u64,
                file: true
            }
        );
        assert_eq!(read_checked(&path).as_deref(), Some(PNG));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_path_not_dropped_or_a_folder_is_no_file() {
        let dir = scratch("folder");
        let path = dir.join("shot.png");
        std::fs::write(&path, PNG).unwrap();
        assert!(!describe(&path, false).file);
        let folder = describe(&dir, true);
        assert!(!folder.file);
        assert_eq!(folder.size, 0);
        assert!(read_checked(&dir).is_none());
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn empty_disguised_or_oversized_files_are_not_read() {
        let dir = scratch("refused");
        let empty = dir.join("empty.png");
        std::fs::write(&empty, b"").unwrap();
        assert!(read_checked(&empty).is_none());
        let fake = dir.join("fake.png");
        std::fs::write(&fake, b"not an image").unwrap();
        assert!(read_checked(&fake).is_none());
        let binary = dir.join("tool.exe");
        std::fs::write(&binary, b"MZ\0\0").unwrap();
        assert!(read_checked(&binary).is_none());
        let big = dir.join("big.png");
        let mut bytes = PNG.to_vec();
        bytes.resize(MAX_FILE_BYTES + 1, 0);
        std::fs::write(&big, &bytes).unwrap();
        assert_eq!(describe(&big, true).size, (MAX_FILE_BYTES + 1) as u64);
        assert!(read_checked(&big).is_none());
        let text = dir.join("notes.md");
        std::fs::write(&text, "# notes\n").unwrap();
        assert!(read_checked(&text).is_some());
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn only_the_last_drop_counts() {
        let first = PathBuf::from("/drop/one.png");
        let second = PathBuf::from("/drop/two.png");
        remember(std::slice::from_ref(&first));
        assert!(was_dropped(&first));
        remember(std::slice::from_ref(&second));
        assert!(!was_dropped(&first));
        assert!(was_dropped(&second));
        assert!(
            dropped_files(vec!["/drop/one.png".into()])
                .iter()
                .all(|f| !f.file)
        );
    }
}
