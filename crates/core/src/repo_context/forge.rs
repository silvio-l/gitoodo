//! The context optimisation's forge side (#2241): read a repository's context files from its
//! target branch, open the pull request of a checked answer and follow it until it is merged or
//! closed. Gitoodo never merges it.

use super::CONTEXT_FILES;
use super::notes::Note;
use super::plan::{Change, Op, Plan, SourceFile, tokens_of};
use super::runs::{FileSize, FileTokens, RunRecord, RunState};
use super::texts::{fill, texts};
use crate::forge::release::{FileChange, FilesCommit, RepoEntry};
use crate::forge::{ForgeAdapter, ForgeError};
use crate::forge_language::Locale;
use crate::model::{NewPull, PullState, Repo};
use std::fmt::Write as _;

/// A repository's context files as on its target branch.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Snapshot {
    pub base: String,
    pub base_commit: String,
    /// The files that exist, plus `AGENTS.md` to create when none exists.
    pub files: Vec<SourceFile>,
}

impl Snapshot {
    /// The measured tokens per existing file.
    #[must_use]
    pub fn sizes(&self) -> Vec<FileSize> {
        self.files
            .iter()
            .filter_map(|f| {
                f.content.as_deref().map(|text| FileSize {
                    path: f.path.clone(),
                    tokens: tokens_of(text),
                })
            })
            .collect()
    }
}

fn refused(message: &str) -> ForgeError {
    ForgeError::Rejected {
        status: 422,
        message: message.to_owned(),
    }
}

/// Reads the context files ([`CONTEXT_FILES`]) at the top of the target branch (`integration`, else the default branch). A symbolic link
/// is left out (its target is curated, not the link); when no file exists, `AGENTS.md` may be
/// created unless the repository's `.gitignore` ignores it.
///
/// # Errors
/// The repository names no default branch, or the forge refused a read.
pub async fn snapshot(
    adapter: &dyn ForgeAdapter,
    repo: &Repo,
    integration: Option<&str>,
) -> Result<Snapshot, ForgeError> {
    let base = crate::repo_branches::target(adapter, repo, integration)
        .await?
        .ok_or_else(|| refused("the repository names no default branch"))?;
    let base_commit = adapter
        .branch_head(repo, &base)
        .await?
        .ok_or_else(|| refused("the target branch has no commit"))?;
    let entries = adapter.context_root_entries(repo, &base_commit).await?;
    let mut files = tracked_files(adapter, repo, &base_commit, CONTEXT_FILES, &entries).await?;
    // A repository that ignores the file keeps its agent context outside git on purpose:
    // creating it by pull request would publish what its people keep local.
    if files.is_empty() && !ignored(adapter, repo, &base_commit, CONTEXT_FILES[0]).await? {
        files.push(SourceFile {
            path: CONTEXT_FILES[0].to_owned(),
            content: None,
            sha: None,
        });
    }
    Ok(Snapshot {
        base,
        base_commit,
        files,
    })
}

/// Reads plain context files from the selected commit. Directory entries exclude symlinks.
pub(crate) async fn tracked_files(
    adapter: &dyn ForgeAdapter,
    repo: &Repo,
    commit: &str,
    names: &[&str],
    entries: &[RepoEntry],
) -> Result<Vec<SourceFile>, ForgeError> {
    let mut files = Vec::new();
    for name in names {
        let Some(entry) = entries.iter().find(|e| e.name == *name) else {
            continue;
        };
        if entry.dir || entry.link {
            continue;
        }
        if let Some(file) = adapter.file_at(repo, name, commit).await? {
            files.push(SourceFile {
                path: (*name).to_owned(),
                content: Some(file.content),
                sha: Some(file.sha),
            });
        }
    }
    Ok(files)
}

/// Whether the `.gitignore` at the top of `commit` ignores the top-level file `name`.
async fn ignored(
    adapter: &dyn ForgeAdapter,
    repo: &Repo,
    commit: &str,
    name: &str,
) -> Result<bool, ForgeError> {
    Ok(adapter
        .file_at(repo, ".gitignore", commit)
        .await?
        .is_some_and(|file| ignores(&file.content, name)))
}

/// Whether the rules of a `.gitignore` ignore the top-level file `name`: the last matching rule
/// wins, `!` takes a file back in, rules for folders (ending in `/`) and below a folder (with a
/// `/` inside) never match a top-level file. Wildcards: `*`, `?`.
#[must_use]
pub fn ignores(gitignore: &str, name: &str) -> bool {
    let mut ignored = false;
    for line in gitignore.lines() {
        let rule = line.trim_end();
        if rule.is_empty() || rule.starts_with('#') || rule.ends_with('/') {
            continue;
        }
        let (negated, rule) = rule
            .strip_prefix('!')
            .map_or((false, rule), |rest| (true, rest));
        let rule = rule.strip_prefix("**/").unwrap_or(rule);
        let rule = rule.strip_prefix('/').unwrap_or(rule);
        if rule.contains('/') {
            continue;
        }
        if wildcard(rule.as_bytes(), name.as_bytes()) {
            ignored = !negated;
        }
    }
    ignored
}

fn wildcard(pattern: &[u8], text: &[u8]) -> bool {
    match pattern.split_first() {
        None => text.is_empty(),
        Some((b'*', rest)) => (0..=text.len()).any(|i| wildcard(rest, &text[i..])),
        Some((b'?', rest)) => !text.is_empty() && wildcard(rest, &text[1..]),
        Some((c, rest)) => text.first() == Some(c) && wildcard(rest, &text[1..]),
    }
}

/// The branch a run writes: `gitoodo/context-<stamp>`.
#[must_use]
pub fn branch_name(stamp: i64) -> String {
    format!("gitoodo/context-{stamp}")
}

/// The pull request's title and body.
#[must_use]
pub fn pull_text(plan: &Plan, notes: &[Note], locale: Locale) -> (String, String) {
    let w = texts(locale);
    let title = fill(
        w.title,
        &[
            ("before", &plan.tokens_before.to_string()),
            ("after", &plan.tokens_after.to_string()),
        ],
    );
    let mut body = format!("{}\n\n", w.intro);
    let _ = writeln!(body, "| {} | {} | {} |", w.file, w.before, w.after);
    body.push_str("| --- | ---: | ---: |\n");
    for file in &plan.files {
        let _ = writeln!(
            body,
            "| `{}` | {} | {} |",
            file.path, file.tokens_before, file.tokens_after
        );
    }
    let _ = writeln!(
        body,
        "| **{}** | **{}** | **{}** |\n\n{}\n",
        w.total, plan.tokens_before, plan.tokens_after, w.estimate
    );
    let _ = writeln!(body, "## {}\n", w.changes);
    for change in &plan.changes {
        change_text(&mut body, change, locale);
    }
    let taken: Vec<&Note> = notes
        .iter()
        .filter(|n| plan.notes_taken.contains(&n.id))
        .collect();
    if !taken.is_empty() {
        let _ = writeln!(body, "## {}\n", w.taken);
        for note in taken {
            let _ = writeln!(
                body,
                "- #{} {}{}",
                note.id,
                one_line(&note.text),
                sources(note)
            );
        }
        body.push('\n');
    }
    if !plan.notes_skipped.is_empty() {
        let _ = writeln!(body, "## {}\n", w.not_taken);
        for skip in &plan.notes_skipped {
            let text = notes
                .iter()
                .find(|n| n.id == skip.note)
                .map(|n| one_line(&n.text))
                .unwrap_or_default();
            let reason = one_line(&skip.reason);
            if reason.is_empty() {
                let _ = writeln!(body, "- #{} {text}", skip.note);
            } else {
                let _ = writeln!(body, "- #{} {text} — {reason}", skip.note);
            }
        }
        body.push('\n');
    }
    conflicts_text(&mut body, plan, locale);
    if !plan.skipped.is_empty() {
        let _ = writeln!(body, "## {}\n", w.refused);
        for why in &plan.skipped {
            let _ = writeln!(body, "- {}", one_line(why));
        }
        body.push('\n');
    }
    body.push_str(w.footer);
    body.push('\n');
    (title, body)
}

/// The contradictions of `plan` under their heading, each item quoted as it is.
fn conflicts_text(body: &mut String, plan: &Plan, locale: Locale) {
    if plan.conflicts.is_empty() {
        return;
    }
    let w = texts(locale);
    let _ = writeln!(body, "## {}\n\n{}\n", w.conflicts, w.conflicts_note);
    for (n, conflict) in plan.conflicts.iter().enumerate() {
        let _ = writeln!(body, "{}. {}", n + 1, one_line(&conflict.reason));
        for item in &conflict.items {
            let _ = writeln!(
                body,
                "   - `{}` {}: {}",
                item.file,
                fill(w.items, &[("items", &item.item.to_string())]),
                one_line(&item.text)
            );
        }
    }
    body.push('\n');
}

/// Title and body of the issue a run opens when it found contradictions but changed no file.
#[must_use]
pub fn conflicts_issue_text(plan: &Plan, locale: Locale) -> (String, String) {
    let mut body = String::new();
    conflicts_text(&mut body, plan, locale);
    (texts(locale).conflicts_title.to_owned(), body)
}

fn one_line(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn sources(note: &Note) -> String {
    if note.sources.is_empty() {
        String::new()
    } else {
        format!(" ({})", note.sources.join(", "))
    }
}

fn change_text(body: &mut String, change: &Change, locale: Locale) {
    let w = texts(locale);
    let op = match change.op {
        Op::Add => w.add,
        Op::Replace => w.replace,
        Op::Merge => w.merge,
        Op::Remove => w.remove,
    };
    let mut head = format!("{}. `{}` {op}", change.index, change.file);
    if !change.items.is_empty() {
        let ids: Vec<String> = change.items.iter().map(ToString::to_string).collect();
        let _ = write!(head, ", {}", fill(w.items, &[("items", &ids.join(", "))]));
    }
    if !change.notes.is_empty() {
        let ids: Vec<String> = change.notes.iter().map(|n| format!("#{n}")).collect();
        let _ = write!(
            head,
            ", {}",
            fill(w.from_notes, &[("notes", &ids.join(", "))])
        );
    }
    let _ = writeln!(
        body,
        "{head} ({} → {}): {}",
        change.tokens_before,
        change.tokens_after,
        one_line(&change.reason)
    );
    let fence = |text: &str| {
        let longest = text
            .lines()
            .map(|l| l.trim_start().chars().take_while(|c| *c == '`').count())
            .max()
            .unwrap_or(0);
        "`".repeat(longest.max(2) + 1)
    };
    if !change.before.is_empty() {
        let f = fence(&change.before);
        let _ = writeln!(
            body,
            "   <details><summary>{}</summary>\n\n   {f}markdown\n{}\n   {f}\n\n   </details>",
            w.was,
            indent(&change.before)
        );
    }
    if let Some(after) = &change.after {
        let f = fence(after);
        let _ = writeln!(
            body,
            "   <details><summary>{}</summary>\n\n   {f}markdown\n{}\n   {f}\n\n   </details>",
            w.now,
            indent(after)
        );
    }
    body.push('\n');
}

fn indent(text: &str) -> String {
    text.lines()
        .map(|l| format!("   {l}"))
        .collect::<Vec<_>>()
        .join("\n")
}

/// The record of a plan before it is published.
#[must_use]
pub fn record_of(plan: &Plan) -> RunRecord {
    RunRecord {
        tokens_before: plan.tokens_before,
        tokens_after: plan.tokens_after,
        files: plan
            .files
            .iter()
            .map(|f| FileTokens {
                path: f.path.clone(),
                before: f.tokens_before,
                after: f.tokens_after,
            })
            .collect(),
        changes: plan.changes.len(),
        notes_taken: plan.notes_taken.clone(),
        notes_skipped: plan.notes_skipped.clone(),
        conflicts: plan.conflicts.len(),
        ..RunRecord::default()
    }
}

/// Commits the changed files of `plan` on a new branch from `base` (`base_commit`) and opens the
/// pull request. Returns the record of the open run.
///
/// # Errors
/// The plan changes no file, or the forge refused the commit or the pull request.
pub async fn publish(
    adapter: &dyn ForgeAdapter,
    repo: &Repo,
    (base, base_commit): (&str, &str),
    plan: &Plan,
    notes: &[Note],
    locale: Locale,
    stamp: i64,
) -> Result<RunRecord, ForgeError> {
    let files: Vec<FileChange> = plan
        .files
        .iter()
        .filter(|f| f.changed)
        .map(|f| FileChange {
            path: f.path.clone(),
            content: f.content.clone(),
            existing: f.sha.clone(),
        })
        .collect();
    if files.is_empty() {
        return Err(refused("the answer changes no file"));
    }
    let branch = branch_name(stamp);
    let (title, body) = pull_text(plan, notes, locale);
    adapter
        .commit_files(
            repo,
            &FilesCommit {
                base: base.to_owned(),
                base_commit: base_commit.to_owned(),
                branch: branch.clone(),
                message: format!("docs: {title}"),
                files,
            },
        )
        .await?;
    let pull = adapter
        .open_pull(
            repo,
            &NewPull {
                title,
                body,
                head: branch.clone(),
                base: base.to_owned(),
            },
        )
        .await?;
    Ok(RunRecord {
        pull: Some(pull.number),
        url: Some(pull.html_url),
        branch: Some(branch),
        ..record_of(plan)
    })
}

/// The state of an open run's pull request on the forge.
///
/// # Errors
/// The forge refused the read.
pub async fn pull_run_state(
    adapter: &dyn ForgeAdapter,
    repo: &Repo,
    pull: u64,
) -> Result<RunState, ForgeError> {
    Ok(match adapter.pull_state(repo, pull).await? {
        PullState::Open => RunState::Open,
        PullState::Merged => RunState::Merged,
        PullState::Closed => RunState::Closed,
    })
}
