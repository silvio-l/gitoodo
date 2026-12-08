//! Claude Code's data of a run (#971). Claude Code keeps one project folder per working
//! directory, `<home>/projects/<encoded path>/`, with one transcript `<session id>.jsonl` per
//! session (plus sub-agent transcripts and tool results in `<session id>/`), and per session a
//! `file-history/<id>/`, `session-env/<id>/`, `todos/<id>-*.json` and `debug/<id>.txt`. The
//! encoded path is the working directory with every character other than an ASCII letter or digit
//! turned into `-` (so `~/gitoodo/worktrees/app/7` and `~/gitoodo-worktrees-app-7` share a name;
//! the name alone proves nothing).
//!
//! A project folder is Gitoodo's when every transcript in it starts in the same Gitoodo worktree
//! (its first recorded `cwd`), the folder's name is exactly that path encoded, no transcript
//! names a branch other than the worktree's issue branch, and the issue branch was seen or the
//! worktree is recorded as Gitoodo's. A folder with a transcript that does not say where it ran
//! stays. `~/.claude.json` (where Gitoodo marks a worktree as trusted) is a live file Claude Code
//! rewrites all the time; it is left alone.

use super::{Entry, Scope, Worktree, files_in, head_lines, is_session_id, named, real, size_of};
use crate::agent::AgentKind;
use std::path::{Path, PathBuf};

/// Lines read from the start of each transcript (the first `cwd` comes within the first ten).
const HEAD_LINES: usize = 200;
const HEAD_BYTES: u64 = 4 * 1024 * 1024;
/// Longer names are shortened by Claude Code with a hash; they are never matched.
const MAX_NAME: usize = 200;

/// The project folder name Claude Code uses for `cwd` (`None` when Claude Code would shorten it).
#[must_use]
pub fn project_name(cwd: &str) -> Option<String> {
    let mut out = String::with_capacity(cwd.len());
    for c in cwd.chars() {
        if c.is_ascii_alphanumeric() {
            out.push(c);
        } else {
            // JavaScript replaces UTF-16 code units: a character outside the BMP gives two.
            out.extend(std::iter::repeat_n('-', c.len_utf16()));
        }
    }
    (out.len() <= MAX_NAME).then_some(out)
}

#[derive(serde::Deserialize)]
struct Line {
    #[serde(default)]
    cwd: Option<String>,
    #[serde(default, rename = "gitBranch")]
    git_branch: Option<String>,
}

/// What one transcript says about where it ran.
struct Facts {
    cwd: String,
    /// The issue branch of the worktree was recorded.
    issue_branch: bool,
    /// Another branch was recorded: not a Gitoodo run.
    foreign_branch: bool,
}

fn facts(path: &Path, scope: &Scope, number: impl Fn(&str) -> Option<u64>) -> Option<Facts> {
    let mut cwd: Option<String> = None;
    let mut issue_branch = false;
    let mut foreign_branch = false;
    for text in head_lines(path, HEAD_LINES, HEAD_BYTES) {
        let Ok(line) = serde_json::from_str::<Line>(&text) else {
            continue;
        };
        if cwd.is_none() {
            cwd = line.cwd.filter(|c| !c.is_empty());
        }
        if let (Some(c), Some(branch)) = (&cwd, line.git_branch.as_deref()) {
            let branch = branch.trim();
            if branch.is_empty() || branch == "HEAD" {
                continue;
            }
            match number(c) {
                Some(n) if scope.issue_branch(branch, n) => issue_branch = true,
                _ => foreign_branch = true,
            }
        }
    }
    Some(Facts {
        cwd: cwd?,
        issue_branch,
        foreign_branch,
    })
}

/// The Gitoodo worktree and the session ids of the project folder `dir`, or `None` when it is
/// not provably Gitoodo's.
fn owner(dir: &Path, scope: &Scope) -> Option<(Worktree, Vec<String>)> {
    let name = dir.file_name()?.to_str()?;
    let transcripts: Vec<PathBuf> = files_in(dir)
        .into_iter()
        .filter(|p| p.extension().is_some_and(|e| e == "jsonl"))
        .collect();
    if transcripts.is_empty() {
        return None;
    }
    let number = |cwd: &str| scope.worktree_of(Path::new(cwd)).map(|t| t.number);
    let mut tree: Option<Worktree> = None;
    let mut proven = false;
    let mut sessions = Vec::new();
    for path in &transcripts {
        let facts = facts(path, scope, number)?;
        let found = scope.worktree_of(Path::new(&facts.cwd))?;
        if project_name(&facts.cwd).as_deref() != Some(name) || facts.foreign_branch {
            return None;
        }
        match &tree {
            Some(t) if *t != found => return None,
            Some(_) => {}
            None => tree = Some(found),
        }
        proven |= facts.issue_branch;
        if let Some(id) = path.file_stem().and_then(|s| s.to_str())
            && is_session_id(id)
        {
            sessions.push(id.to_owned());
        }
    }
    let tree = tree?;
    (proven || scope.is_known(&tree)).then_some((tree, sessions))
}

/// Gitoodo's entries in Claude Code's folder `home`.
#[must_use]
pub fn find(home: &Path, scope: &Scope) -> Vec<Entry> {
    let Ok(dirs) = std::fs::read_dir(home.join("projects")) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for dir in dirs.flatten() {
        let path = dir.path();
        if !real(&path).is_some_and(|m| m.is_dir()) {
            continue;
        }
        let Some((tree, sessions)) = owner(&path, scope) else {
            continue;
        };
        let entry = |p: PathBuf| Entry {
            agent: AgentKind::ClaudeCode,
            bytes: size_of(&p),
            path: p,
            worktree: tree.path.clone(),
        };
        out.push(entry(path));
        for id in &sessions {
            let mut extra = Vec::new();
            extra.extend(named(&home.join("file-history"), id, None));
            extra.extend(named(&home.join("session-env"), id, None));
            extra.extend(named(&home.join("todos"), id, Some('-')));
            extra.extend(named(&home.join("debug"), &format!("{id}.txt"), None));
            out.extend(extra.into_iter().map(entry));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::project_name;

    #[test]
    fn names_follow_claude_codes_encoding() {
        assert_eq!(
            project_name("/Users/a/gitoodo/worktrees/app/7").as_deref(),
            Some("-Users-a-gitoodo-worktrees-app-7")
        );
        assert_eq!(
            project_name("/Users/a/x/.claude/w").as_deref(),
            Some("-Users-a-x--claude-w")
        );
        assert_eq!(
            project_name(r"C:\Users\a\gitoodo\worktrees\app\7").as_deref(),
            Some("C--Users-a-gitoodo-worktrees-app-7")
        );
        assert_eq!(project_name("/ü").as_deref(), Some("--"));
        assert_eq!(project_name(&"/a".repeat(150)), None);
    }
}
