//! Antigravity's data of a run (#2251). Antigravity keeps one conversation per run under its
//! id: the store `conversations/<id>.db` (with SQLite's `-wal`/`-shm` beside it), the working
//! notes `brain/<id>/` and `annotations/<id>.pbtxt`. Its index
//! `cache/conversation_metadata.json` names each conversation's workspace folders as `file://`
//! URIs; a worker's are its worktree and Gitoodo's hooks folder.
//!
//! A conversation is Gitoodo's when one of its workspace folders is a Gitoodo worktree that
//! Gitoodo recorded as its own (Antigravity notes no git branch). Shared files (the index and
//! the other caches, `history.jsonl`, the summaries database, logs, settings) are never touched.

use super::{Entry, Scope, is_session_id, named, real, size_of};
use crate::agent::AgentKind;
use serde_json::Value;
use std::path::{Path, PathBuf};

/// The index of the conversations below Antigravity's folder.
pub const INDEX: &str = "cache/conversation_metadata.json";
/// The index stays far below this; a larger file is not read.
const INDEX_BYTES: u64 = 64 * 1024 * 1024;

/// Gitoodo's entries in Antigravity's folder `home`.
#[must_use]
pub fn find(home: &Path, scope: &Scope) -> Vec<Entry> {
    let index = home.join(INDEX);
    if !real(&index).is_some_and(|m| m.is_file() && m.len() <= INDEX_BYTES) {
        return Vec::new();
    }
    let Some(index) = std::fs::read_to_string(&index)
        .ok()
        .and_then(|t| serde_json::from_str::<Value>(&t).ok())
    else {
        return Vec::new();
    };
    let Some(conversations) = index.get("conversations").and_then(Value::as_object) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for (id, conversation) in conversations {
        if !is_session_id(id) {
            continue;
        }
        let tree = conversation
            .pointer("/summary/WorkspaceURIs")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .filter_map(crate::agent_spend::logs::file_uri_path)
            .find_map(|path| scope.worktree_of(&path));
        let Some(tree) = tree.filter(|t| scope.is_known(t)) else {
            continue;
        };
        let entry = |path: PathBuf| Entry {
            agent: AgentKind::Antigravity,
            bytes: size_of(&path),
            path,
            worktree: tree.path.clone(),
        };
        out.extend(
            named(&home.join("conversations"), id, Some('.'))
                .into_iter()
                .map(entry),
        );
        out.extend(named(&home.join("brain"), id, None).into_iter().map(entry));
        out.extend(
            named(&home.join("annotations"), id, Some('.'))
                .into_iter()
                .map(entry),
        );
    }
    out
}
