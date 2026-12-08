//! Codex's data of a run (#971). Codex writes one session log per run,
//! `<home>/sessions/<yyyy>/<mm>/<dd>/rollout-<time>-<id>.jsonl` (older ones in
//! `archived_sessions/`), whose first line is the session's `session_meta` with its id, working
//! directory and git branch, and a shell snapshot `shell_snapshots/<id>.<n>.sh`.
//!
//! A log is Gitoodo's when its `session_meta` names a Gitoodo worktree as the working directory
//! and either the worktree's issue branch or a worktree Gitoodo recorded as its own. Shared files
//! (`history.jsonl`, `session_index.jsonl`, the databases, `config.toml`, logs and caches) are
//! never touched.

use super::{Entry, Scope, head_lines, is_session_id, named, real, size_of};
use crate::agent::AgentKind;
use std::path::{Path, PathBuf};

/// The first line carries the base instructions too (some 20 KB).
const META_BYTES: u64 = 4 * 1024 * 1024;

#[derive(serde::Deserialize)]
struct First {
    #[serde(rename = "type")]
    kind: String,
    payload: Meta,
}

#[derive(serde::Deserialize)]
struct Meta {
    id: String,
    cwd: String,
    #[serde(default)]
    git: Option<Git>,
}

#[derive(serde::Deserialize)]
struct Git {
    #[serde(default)]
    branch: Option<String>,
}

/// Session logs below `dir`: `rollout-*.jsonl` up to three folders deep, no links.
fn logs(dir: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let mut stack = vec![(dir.to_path_buf(), 0_u8)];
    while let Some((dir, depth)) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let Ok(kind) = entry.file_type() else {
                continue;
            };
            let name = entry.file_name();
            let name = name.to_string_lossy();
            if kind.is_dir() && depth < 3 {
                stack.push((entry.path(), depth + 1));
            } else if kind.is_file() && name.starts_with("rollout-") && name.ends_with(".jsonl") {
                out.push(entry.path());
            }
        }
    }
    out
}

/// Gitoodo's entries in Codex's folder `home`.
#[must_use]
pub fn find(home: &Path, scope: &Scope) -> Vec<Entry> {
    let mut out = Vec::new();
    for base in ["sessions", "archived_sessions"] {
        for log in logs(&home.join(base)) {
            let Some(first) = head_lines(&log, 1, META_BYTES).into_iter().next() else {
                continue;
            };
            let Ok(first) = serde_json::from_str::<First>(&first) else {
                continue;
            };
            if first.kind != "session_meta" {
                continue;
            }
            let Some(tree) = scope.worktree_of(Path::new(&first.payload.cwd)) else {
                continue;
            };
            let branch = first.payload.git.and_then(|g| g.branch).unwrap_or_default();
            if !scope.issue_branch(&branch, tree.number) && !scope.is_known(&tree) {
                continue;
            }
            if !real(&log).is_some_and(|m| m.is_file()) {
                continue;
            }
            let entry = |p: PathBuf| Entry {
                agent: AgentKind::Codex,
                bytes: size_of(&p),
                path: p,
                worktree: tree.path.clone(),
            };
            out.push(entry(log));
            let id = first.payload.id;
            if is_session_id(&id) {
                out.extend(
                    named(&home.join("shell_snapshots"), &id, Some('.'))
                        .into_iter()
                        .map(entry),
                );
            }
        }
    }
    out
}
