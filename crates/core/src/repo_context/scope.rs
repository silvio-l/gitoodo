//! Is a lesson about the harness or about one repository (#2241)?
//!
//! Memory keeps only lessons about how workers work in every repository: tools, workflows,
//! machines, the forge, Gitoodo itself. A lesson that names a particular repository, its code,
//! its tests or its libraries belongs to that repository, as a note, even when a worker proposed
//! it for every repository. The check is cheap: word rules decide what they can; what they
//! cannot decide stays [`Verdict::Unsure`] for a model (at a proposal the proposing worker
//! decides, see `crate::memory::learn`) and is never moved by a rule.
//!
//! [`migrate_global`] runs once with the memory schema step 5: it applies the rules to the
//! existing worker entries for every repository and hands those about one repository over as
//! notes of the repository whose issues proposed them.

use super::words::{
    DEVELOPER_COMMANDS, EVERYWHERE, PERSON_ADDRESS, PERSON_VERBS, STACK_WORDS, THIS_REPO,
};
use rusqlite::{Transaction, params};
use serde::Serialize;
use std::collections::BTreeSet;

/// What the rules say about a lesson.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Verdict {
    /// How workers work in any repository: it stays in memory.
    Harness,
    /// About one repository: a note of the repository it came from.
    Repo,
    /// The rules cannot tell.
    Unsure,
}

/// The verdict and the rule that gave it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct Classified {
    pub verdict: Verdict,
    pub why: &'static str,
}

/// Words of the harness: tools, workflows, machines, the forge, Gitoodo. Whole words, lower case.
const HARNESS_WORDS: &[&str] = &[
    "gitoodo",
    "worker",
    "workers",
    "forge",
    "forgejo",
    "gitea",
    "github",
    "gitlab",
    "pr",
    "prs",
    "rebase",
    "rebasing",
    "push",
    "pushing",
    "pushed",
    "branch",
    "branches",
    "worktree",
    "worktrees",
    "commit",
    "commits",
    "issue",
    "issues",
    "label",
    "labels",
    "milestone",
    "ssh",
    "host",
    "hosts",
    "machine",
    "machines",
    "macos",
    "linux",
    "windows",
    "keychain",
    "shell",
    "terminal",
    "agent",
    "agents",
    "model",
    "tokens",
    "usage",
    "sandbox",
    "dispatcher",
    "autopilot",
    "orchestrator",
    "maintainer",
    "maintainers",
    "reviewer",
    "nas",
    "satellite",
    "satellites",
];

/// Harness phrases of several words.
const HARNESS_PHRASES: &[&str] = &[
    "pull request",
    "merge request",
    "git fetch",
    "git push",
    "git pull",
    "commit message",
    "needs-human",
    "the user",
    "the human",
    "der nutzer",
];

/// Words of a project's own code and tests. Whole words, lower case.
const CODE_WORDS: &[&str] = &[
    "test",
    "tests",
    "testsuite",
    "fixture",
    "fixtures",
    "benchmark",
    "benchmarks",
    "module",
    "modules",
    "function",
    "functions",
    "class",
    "classes",
    "struct",
    "crate",
    "crates",
    "library",
    "libraries",
    "dependency",
    "dependencies",
    "endpoint",
    "endpoints",
    "schema",
    "component",
    "components",
    "buffer",
    "parser",
    "latency",
    "database",
    "migration",
    "migrations",
    "screen",
    "view",
    "service",
];

/// File extensions of source code and assets of a project.
const CODE_EXTENSIONS: &[&str] = &[
    "rs", "ts", "tsx", "js", "jsx", "mjs", "py", "go", "java", "kt", "swift", "c", "cc", "cpp",
    "h", "hpp", "rb", "php", "cs", "vue", "svelte", "dart", "scala", "sql", "proto",
];

/// Top folders of a project's source.
const SOURCE_DIRS: &[&str] = &[
    "src/",
    "tests/",
    "test/",
    "crates/",
    "lib/",
    "app/",
    "pkg/",
    "packages/",
    "spec/",
    "cmd/",
    "internal/",
];

fn words(text: &str) -> Vec<String> {
    text.to_lowercase()
        .split(|c: char| !(c.is_alphanumeric() || c == '-' || c == '_'))
        .filter(|w| !w.is_empty())
        .map(str::to_owned)
        .collect()
}

/// A path into a project's source or a source file name (`src/audio/jitter.rs`, `Parser.kt`).
fn names_source(text: &str) -> bool {
    text.split(|c: char| c.is_whitespace() || matches!(c, '`' | '(' | ')' | ',' | '"' | '\''))
        .map(|t| t.trim_end_matches(['.', ':', ';']))
        .any(|token| {
            let lower = token.to_lowercase();
            if SOURCE_DIRS
                .iter()
                .any(|d| lower.starts_with(d) && lower.len() > d.len())
            {
                return true;
            }
            lower.rsplit_once('.').is_some_and(|(stem, ext)| {
                !stem.is_empty()
                    && stem
                        .chars()
                        .all(|c| c.is_alphanumeric() || "_-/.".contains(c))
                    && CODE_EXTENSIONS.contains(&ext)
            })
        })
}

/// A code identifier in backticks: `jitter_buffer()`, `Mixer::new`, `latencyMs`.
fn names_identifier(text: &str) -> bool {
    text.split('`').skip(1).step_by(2).any(|code| {
        let code = code.trim();
        // A variable of the environment (`GITOODO_UI_AUTOMATION`) is no project code.
        if code.contains(' ') || !code.chars().any(char::is_lowercase) {
            return false;
        }
        code.contains("::")
            || code.ends_with("()")
            || (code.contains('_') && !code.starts_with('-') && !code.contains('/'))
            || code.char_indices().any(|(i, c)| {
                i > 0 && c.is_uppercase() && code[..i].chars().all(char::is_lowercase)
            })
    })
}

/// Capitalised words that are no person's name.
const NOT_NAMES: &[&str] = &[
    "this",
    "that",
    "these",
    "those",
    "there",
    "here",
    "which",
    "what",
    "who",
    "nobody",
    "everyone",
    "everybody",
    "someone",
    "somebody",
    "anyone",
    "each",
    "every",
    "none",
    "she",
    "they",
    "the",
    "git",
    "windows",
    "linux",
    "macos",
    "safari",
    "chrome",
    "firefox",
    "xcode",
    "homebrew",
    "ci",
    "user",
    "human",
    "person",
    "maintainer",
    "reviewer",
    "owner",
    "admin",
    "nutzer",
    "mensch",
];

/// Whether `text` names a person (#2241): a forge mention (`@mara`), a name after "ask", "tell" and
/// the like, or a capitalised name before a verb of what people do ("Mara does not create …").
/// Cheap and conservative: product names a lesson needs stay out ([`NOT_NAMES`] and the word
/// lists), and German, whose nouns are capitalised, only counts after an address verb.
fn names_person(text: &str) -> bool {
    let tokens: Vec<&str> = text
        .split_whitespace()
        .map(|t| t.trim_matches(|c: char| ",;:!?()[]{}\"'`«»„“”‘’*<>".contains(c)))
        .collect();
    let name_like = |token: &str| {
        let bare = token.trim_end_matches(['.', ',']);
        let mut chars = bare.chars();
        let lower = bare.to_lowercase();
        chars.next().is_some_and(char::is_uppercase)
            && bare.chars().count() >= 3
            && chars.all(char::is_lowercase)
            && !NOT_NAMES.contains(&lower.as_str())
            && !HARNESS_WORDS.contains(&lower.as_str())
            && !CODE_WORDS.contains(&lower.as_str())
            && !STACK_WORDS.contains(&lower.as_str())
    };
    tokens.iter().enumerate().any(|(i, token)| {
        if let Some(login) = token.strip_prefix('@') {
            return login.len() >= 2 && login.chars().all(|c| c.is_alphanumeric() || c == '-');
        }
        if !name_like(token) {
            return false;
        }
        let before = i
            .checked_sub(1)
            .map(|j| tokens[j].to_lowercase())
            .unwrap_or_default();
        let after = tokens
            .get(i + 1)
            .map(|t| t.to_lowercase())
            .unwrap_or_default();
        PERSON_ADDRESS.contains(&before.as_str())
            || (!token.ends_with('.') && PERSON_VERBS.contains(&after.as_str()))
    })
}

/// Whether `text` names the repository `full_name` (`owner/name` or its name of at least four
/// letters as a word).
fn names_repo(text: &str, full_name: &str) -> bool {
    let lower = text.to_lowercase();
    let full = full_name.to_lowercase();
    if lower.contains(&full) {
        return true;
    }
    let name = full.rsplit('/').next().unwrap_or_default();
    name.chars().count() >= 4 && words(text).iter().any(|w| *w == name)
}

/// Classifies a lesson a worker proposed for every repository. `origins` are the repositories
/// (`owner/name`) whose issues proposed it.
#[must_use]
pub fn classify(text: &str, origins: &[&str]) -> Classified {
    let lower = text.to_lowercase();
    let found = |verdict, why| Classified { verdict, why };
    // A person is no part of the harness, even in a lesson for every repository.
    if names_person(text) {
        return found(Verdict::Repo, "it names a person");
    }
    if EVERYWHERE.iter().any(|p| lower.contains(p)) {
        return found(Verdict::Harness, "it says it holds in every repository");
    }
    if origins.iter().any(|repo| names_repo(text, repo)) {
        return found(Verdict::Repo, "it names the repository");
    }
    if THIS_REPO
        .iter()
        .any(|p| lower.contains(p) || lower.ends_with(p.trim_end()))
    {
        return found(Verdict::Repo, "it speaks of this repository");
    }
    if DEVELOPER_COMMANDS.iter().any(|c| lower.contains(c)) {
        return found(Verdict::Repo, "it is about working on Gitoodo itself");
    }
    if names_source(text) {
        return found(Verdict::Repo, "it names a source file or folder");
    }
    if names_identifier(text) {
        return found(Verdict::Repo, "it names an identifier of the code");
    }
    let words = words(text);
    // A project's language, runtime, database or framework: it holds only where that stack is used.
    if words.iter().any(|w| STACK_WORDS.contains(&w.as_str())) {
        return found(Verdict::Repo, "it names a part of a project's stack");
    }
    let harness = words.iter().any(|w| HARNESS_WORDS.contains(&w.as_str()))
        || HARNESS_PHRASES.iter().any(|p| lower.contains(p));
    let code = words.iter().any(|w| CODE_WORDS.contains(&w.as_str()));
    match (harness, code) {
        (false, true) => found(Verdict::Repo, "it speaks of code or tests"),
        (true, false) => found(
            Verdict::Harness,
            "it speaks of the workers' tools and workflow",
        ),
        (true, true) => found(Verdict::Unsure, "it speaks of code and of the workflow"),
        (false, false) => found(Verdict::Unsure, "no rule applies"),
    }
}

/// The account and repository of an issue key (`account/owner/repo#n`).
#[must_use]
pub fn origin_of(issue: &str) -> Option<(String, String)> {
    let (path, number) = issue.rsplit_once('#')?;
    if number.is_empty() || !number.chars().all(|c| c.is_ascii_digit()) {
        return None;
    }
    let (account, repo) = path.split_once('/')?;
    (!account.is_empty() && repo.contains('/') && !repo.starts_with('/') && !repo.ends_with('/'))
        .then(|| (account.to_owned(), repo.to_owned()))
}

/// What [`migrate_global`] did.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
pub struct Rerouted {
    /// Global entries in use (active, proposed, disputed) before.
    pub global_before: usize,
    /// Global entries in use after: the truly global ones and those the rules left alone.
    pub global_after: usize,
    /// Entries handed over as notes.
    pub rerouted: usize,
    /// Notes written for them (one per repository that proposed an entry).
    pub notes: usize,
    /// Entries kept because the rules could not tell.
    pub unsure: usize,
}

/// Memory schema step 4, after its SQL: active and proposed worker entries for every repository
/// that the rules find to be about one repository become notes of the repositories whose issues
/// proposed them, and are archived with a history version that says where they went. Entries a
/// person wrote, entries without a proposing issue, disputed ones and those the rules cannot
/// tell stay as they are.
///
/// # Errors
/// A read or write fails (the migration rolls back).
pub fn migrate_global(tx: &Transaction<'_>) -> rusqlite::Result<Rerouted> {
    let mut counts = Rerouted::default();
    let entries: Vec<(i64, String, String, String)> = {
        let mut stmt = tx.prepare(
            "SELECT id, text, origin, status FROM entries
             WHERE account IS NULL AND status IN ('active', 'proposed', 'disputed') ORDER BY id",
        )?;
        let rows = stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))?;
        rows.collect::<rusqlite::Result<_>>()?
    };
    counts.global_before = entries.len();
    for (id, text, origin, status) in entries {
        if origin == "human" || status == "disputed" {
            continue;
        }
        let issues: Vec<String> = {
            let mut stmt =
                tx.prepare("SELECT issue FROM sightings WHERE entry_id = ?1 ORDER BY at, issue")?;
            let rows = stmt.query_map([id], |r| r.get(0))?;
            rows.collect::<rusqlite::Result<_>>()?
        };
        let mut repos: Vec<(String, String)> = Vec::new();
        for issue in &issues {
            if let Some(found) = origin_of(issue)
                && !repos
                    .iter()
                    .any(|r| r.0 == found.0 && r.1.eq_ignore_ascii_case(&found.1))
            {
                repos.push(found);
            }
        }
        if repos.is_empty() {
            continue;
        }
        let names: Vec<&str> = repos.iter().map(|r| r.1.as_str()).collect();
        let verdict = classify(&text, &names);
        match verdict.verdict {
            Verdict::Harness => continue,
            Verdict::Unsure => {
                counts.unsure += 1;
                continue;
            }
            Verdict::Repo => {}
        }
        for (account, repo) in &repos {
            let sources: BTreeSet<&str> = issues
                .iter()
                .filter(|i| {
                    origin_of(i).is_some_and(|(a, r)| a == *account && r.eq_ignore_ascii_case(repo))
                })
                .map(String::as_str)
                .collect();
            let mut list: Vec<String> = vec![format!("memory #{id}")];
            list.extend(sources.iter().map(|s| (*s).to_owned()));
            tx.execute(
                "INSERT INTO repo_notes (account, repo, kind, text, sources, seen, created,
                                         entry_id)
                 SELECT ?1, ?2, kind, text, ?3, ?4, created, id FROM entries WHERE id = ?5",
                params![
                    account,
                    repo,
                    serde_json::to_string(&list).unwrap_or_else(|_| "[]".into()),
                    i64::try_from(sources.len().max(1)).unwrap_or(1),
                    id
                ],
            )?;
            counts.notes += 1;
        }
        let names = repos
            .iter()
            .map(|(_, r)| r.as_str())
            .collect::<Vec<_>>()
            .join(", ");
        tx.execute(
            "UPDATE entries SET status = 'archived', note = NULL, version = version + 1,
                 updated = strftime('%Y-%m-%dT%H:%M:%SZ', 'now')
             WHERE id = ?1",
            [id],
        )?;
        tx.execute(
            "INSERT INTO history (entry_id, version, at, change, origin, account, repo, kind,
                                  text, status, pinned, note)
             SELECT id, version, updated, 'archived', 'optimization', NULL, NULL, kind, text,
                    status, pinned, ?2
             FROM entries WHERE id = ?1",
            params![
                id,
                format!(
                    "memory keeps lessons for every repository (#2241); about one repository \
                     ({}), handed over as a note of {names}",
                    verdict.why
                )
            ],
        )?;
        counts.rerouted += 1;
    }
    counts.global_after = counts.global_before - counts.rerouted;
    tracing::info!(
        event = "memory.global_rerouted",
        global_before = counts.global_before,
        global_after = counts.global_after,
        rerouted = counts.rerouted,
        notes = counts.notes,
        unsure = counts.unsure,
        "memory entries about one repository handed over as notes"
    );
    Ok(counts)
}

#[cfg(test)]
mod tests;
