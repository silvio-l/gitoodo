//! Gemini CLI's data of a run (#971). Gemini CLI keeps a temp folder per project
//! (`<home>/tmp/<id>/`: chats, logs, checkpoints, shell history) and a history folder for its
//! checkpoints (`<home>/history/<id>/`). The id is the SHA-256 of the project folder; newer
//! versions use a short name instead and write the folder into `.project_root` inside.
//!
//! Gemini's records name no git branch, so only worktrees Gitoodo recorded as its own count
//! ([`super::ledger`]): a folder whose id is exactly the hash of such a worktree, or whose
//! `.project_root` names exactly such a worktree. `projects.json`, settings, the shared
//! `tmp/bin` and everything else stay.

use super::{Entry, Scope, real, size_of};
use crate::agent::AgentKind;
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};

/// Gemini CLI's id of a project folder (`sha256` of the path as text, lower-case hex).
#[must_use]
pub fn project_hash(folder: &Path) -> String {
    Sha256::digest(folder.to_string_lossy().as_bytes())
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

fn is_dir(path: &Path) -> bool {
    real(path).is_some_and(|m| m.is_dir())
}

/// Gitoodo's entries in Gemini CLI's folder `home`.
#[must_use]
pub fn find(home: &Path, scope: &Scope) -> Vec<Entry> {
    let mut out: Vec<Entry> = Vec::new();
    let mut push = |path: PathBuf, tree: &Path| {
        if is_dir(&path) && !out.iter().any(|e| e.path == path) {
            out.push(Entry {
                agent: AgentKind::Gemini,
                bytes: size_of(&path),
                path,
                worktree: tree.to_path_buf(),
            });
        }
    };
    for tree in scope.known() {
        for form in scope.forms(tree) {
            let id = project_hash(&form);
            push(home.join("tmp").join(&id), tree);
            push(home.join("history").join(&id), tree);
        }
    }
    // Short names: the folder says which project it belongs to.
    for base in ["tmp", "history"] {
        let Ok(dirs) = std::fs::read_dir(home.join(base)) else {
            continue;
        };
        for dir in dirs.flatten() {
            let path = dir.path();
            if !is_dir(&path) {
                continue;
            }
            let Ok(text) = std::fs::read_to_string(path.join(".project_root")) else {
                continue;
            };
            let named = Path::new(text.trim());
            let Some(tree) = scope.worktree_of(named) else {
                continue;
            };
            let exact = scope.forms(&tree.path).iter().any(|f| f == named);
            if exact && scope.is_known(&tree) {
                push(path, &tree.path);
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::project_hash;
    use std::path::Path;

    #[test]
    fn the_id_is_the_sha256_of_the_folder() {
        assert_eq!(
            project_hash(Path::new("/a")),
            "6a50dc8584134c7de537c0052ff6d236bf874355e050c90523e0c5ff2a543a28"
        );
    }
}
