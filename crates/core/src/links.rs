//! Symbolic-link rule shared by every file the app reads or writes (see `docs/symlinks.md`).
//!
//! Links are followed for reading and writing. The final path component is resolved by hand so
//! that a dangling link or a link loop gives a clear error instead of silently creating the
//! target or replacing the link.

use std::io;
use std::path::{Path, PathBuf};

/// Maximum number of links followed for one path (the same order of magnitude as the OS limit).
const MAX_HOPS: usize = 40;

fn refuse(kind: io::ErrorKind, message: String) -> io::Error {
    io::Error::new(kind, message)
}

/// Resolves `path` through links in its final component(s). A path that is not a link, or does
/// not exist at all, is returned unchanged (a missing file is created by the caller).
///
/// # Errors
/// A link loop, or a link whose target does not exist (nothing may be written there).
pub fn resolve_link(path: &Path) -> io::Result<PathBuf> {
    let mut current = path.to_path_buf();
    for _ in 0..MAX_HOPS {
        match std::fs::symlink_metadata(&current) {
            Ok(meta) if meta.file_type().is_symlink() => {
                let target = std::fs::read_link(&current)?;
                current = match current.parent() {
                    Some(parent) => parent.join(target),
                    None => target,
                };
                // A dangling link is detected on the next iteration (final hop below).
                if matches!(std::fs::symlink_metadata(&current), Err(e) if e.kind() == io::ErrorKind::NotFound)
                {
                    return Err(refuse(
                        io::ErrorKind::NotFound,
                        format!(
                            "the link {} points to {} which does not exist; nothing was written",
                            path.display(),
                            current.display()
                        ),
                    ));
                }
            }
            Ok(_) => return Ok(current),
            Err(err) if err.kind() == io::ErrorKind::NotFound && current == path => {
                return Ok(current);
            }
            Err(err) => return Err(err),
        }
    }
    Err(refuse(
        io::ErrorKind::InvalidInput,
        format!("the link {} loops back on itself", path.display()),
    ))
}

/// Whether the final component of `path` is a link.
#[must_use]
pub fn is_link(path: &Path) -> bool {
    std::fs::symlink_metadata(path).is_ok_and(|m| m.file_type().is_symlink())
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::fs;
    use std::os::unix::fs::symlink;

    #[test]
    fn plain_and_missing_paths_are_unchanged() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("a.json");
        assert_eq!(resolve_link(&file).unwrap(), file);
        fs::write(&file, "x").unwrap();
        assert_eq!(resolve_link(&file).unwrap(), file);
    }

    #[test]
    fn absolute_and_relative_chains_resolve_to_the_target() {
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("real.json");
        fs::write(&target, "x").unwrap();
        symlink(&target, dir.path().join("abs")).unwrap();
        symlink("real.json", dir.path().join("rel")).unwrap();
        symlink("rel", dir.path().join("chain")).unwrap();
        assert_eq!(resolve_link(&dir.path().join("abs")).unwrap(), target);
        assert_eq!(
            fs::read(resolve_link(&dir.path().join("chain")).unwrap()).unwrap(),
            b"x"
        );
    }

    #[test]
    fn dangling_and_looping_links_are_refused() {
        let dir = tempfile::tempdir().unwrap();
        symlink("missing.json", dir.path().join("dangling")).unwrap();
        let err = resolve_link(&dir.path().join("dangling")).unwrap_err();
        assert!(err.to_string().contains("does not exist"));
        symlink("b", dir.path().join("a")).unwrap();
        symlink("a", dir.path().join("b")).unwrap();
        let err = resolve_link(&dir.path().join("a")).unwrap_err();
        assert!(err.to_string().contains("loops"));
        assert!(!dir.path().join("missing.json").exists());
    }
}
