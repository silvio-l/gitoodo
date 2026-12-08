//! The release session by hand (release management rule 11, #1146): from a release in the app
//! the user opens a session in the integrated terminal, either a coding agent that starts on the
//! repository's release task with the release's version, issues and notes, or a plain shell in
//! the checkout with the same values in its environment.
//!
//! Everything here is data and tested: [`gather`] reads the release from the forge (network only
//! here and in [`crate::forge`]), [`prompt`] builds the agent's first message, [`env`] and
//! [`files`] what the session gets besides, and [`shell_command`] the plain shell. The app
//! starts the session as one of the person's own sessions (`src-tauri/src/release_session.rs`).
//!
//! No secret reaches the session: the texts pass the log scrubber and the primer's credential
//! filter, the environment never carries a token (the own session drops every credential-like
//! variable), and the files hold only what the forge shows on the release.

use super::notes::{self, ItemKind, NoteItem};
use super::{MAX_NOTES_ENV_BYTES, MilestoneRef};
use crate::agent_session::AgentCommand;
use crate::forge::ForgeAdapter;
use crate::forge::release::is_release_title;
use crate::model::{ForgeKind, IssueKind, Repo};
use crate::orchestration::version::{VersionConfig, tag_name, without_tag_prefix};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// The release task of a repository without its own (English, as every prompt; the agent writes
/// to the person in the app's language).
pub const DEFAULT_TASK: &str = "Prepare this release for publishing: check that its issues are \
done and nothing on the base branch is missing, update the changelog and the version numbers \
where this repository keeps them, run the repository's checks, and tell me what is left before I \
complete the release in Gitoodo.";
/// Longest task text of a repository.
pub const MAX_TASK_CHARS: usize = 4_000;
/// Upper bound of the whole first message in characters. The notes and the item lists give way
/// first; the task and the closing steps stay.
pub const MAX_PROMPT_CHARS: usize = 14_000;
/// At most this many items are listed in the message (the file has all of them).
const MAX_LISTED: usize = 60;
/// At most this much of the notes in the message.
const MAX_NOTES_CHARS: usize = 5_000;

/// What a release session is: an agent with the task, or the person in a plain shell.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SessionMode {
    Agent,
    Terminal,
}

/// The release a session was opened for, kept with the session's record so the release view
/// shows it and can reopen it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReleaseRef {
    /// The release milestone's id.
    pub milestone: u64,
    /// Its title (the version) when the session started.
    pub title: String,
}

/// Where an item of the release stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ItemState {
    Open,
    Closed,
    Merged,
}

/// One item of the release as the session gets it (also the JSON file's entries): the fields of
/// a [`NoteItem`] and where it stands.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SessionItem {
    #[serde(flatten)]
    pub item: NoteItem,
    pub state: ItemState,
}

/// The release as the forge shows it now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Gathered {
    pub milestone: MilestoneRef,
    pub due: Option<String>,
    /// The issues of the milestone (open first), then the merged pull requests.
    pub items: Vec<SessionItem>,
    /// The notes from the closed issues and merged pull requests, as the notes step writes them.
    pub notes: String,
}

/// Why a release session cannot start.
#[derive(Debug, thiserror::Error)]
pub enum GatherError {
    #[error("the release milestone is not on the forge (any more)")]
    NotFound,
    #[error("the milestone {0} is no release: its title is not a version")]
    NotARelease(String),
    #[error(transparent)]
    Forge(#[from] crate::answer::AnswerError),
}

async fn forge<T>(
    adapter: &dyn ForgeAdapter,
    result: Result<T, crate::forge::ForgeError>,
) -> Result<T, GatherError> {
    match result {
        Ok(value) => Ok(value),
        Err(err) => Err(GatherError::Forge(
            crate::sync::SnapshotError::from_forge(err, adapter)
                .await
                .into(),
        )),
    }
}

/// Reads release `milestone` of `repo`: the milestone, its issues and its merged pull requests,
/// and the notes as they are now. Open and closed milestones both work (a session can follow a
/// completion). Reads only.
///
/// # Errors
/// [`GatherError`]: the milestone is gone or no release, or the forge refused.
pub async fn gather(
    adapter: &dyn ForgeAdapter,
    kind: ForgeKind,
    repo: &Repo,
    version: &VersionConfig,
    milestone: u64,
) -> Result<Gathered, GatherError> {
    let read = adapter.milestones(repo).await;
    let milestones = forge(adapter, read).await?;
    let found = milestones
        .into_iter()
        .find(|m| m.id == milestone)
        .ok_or(GatherError::NotFound)?;
    if !is_release_title(&found.title) {
        return Err(GatherError::NotARelease(found.title));
    }
    let read = adapter.milestone_issues(repo, &found).await;
    let issues = forge(adapter, read).await?;
    let read = adapter.merged_pulls(repo, &found).await;
    let pulls = forge(adapter, read).await?;
    let mut items: Vec<SessionItem> = issues
        .into_iter()
        .filter(|i| i.issue.kind == IssueKind::Issue)
        .map(|i| SessionItem {
            state: if i.issue.open {
                ItemState::Open
            } else {
                ItemState::Closed
            },
            item: NoteItem {
                kind: ItemKind::Issue,
                number: i.issue.number,
                group: notes::group_of(version, &i.issue.labels, i.issue_type.as_deref()),
                title: i.issue.title,
                labels: i.issue.labels,
                issue_type: i.issue_type,
                html_url: i.issue.html_url,
            },
        })
        .collect();
    items.sort_by_key(|i| (i.state != ItemState::Open, i.item.number));
    items.extend(pulls.into_iter().map(|p| SessionItem {
        state: ItemState::Merged,
        item: NoteItem {
            kind: ItemKind::Pull,
            group: notes::group_of(version, &p.labels, None),
            number: p.number,
            title: p.title,
            labels: p.labels,
            issue_type: None,
            html_url: p.html_url,
        },
    }));
    let done: Vec<NoteItem> = items
        .iter()
        .filter(|i| i.state != ItemState::Open)
        .map(|i| i.item.clone())
        .collect();
    Ok(Gathered {
        milestone: (&found).into(),
        due: found.due,
        notes: notes::render(kind, &done),
        items,
    })
}

/// What the session's first message and environment are built from. Deliberately without any
/// token or URL credentials.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SessionFacts {
    /// `owner/name`.
    pub repo: String,
    /// The forge kind and host, e.g. `GitHub at github.com`.
    pub forge: String,
    pub kind: Option<ForgeKind>,
    /// The version (the milestone's title).
    pub version: String,
    pub due: Option<String>,
    pub items: Vec<SessionItem>,
    pub notes: String,
    /// The folder the session works in, with what it is (working copy or fresh worktree).
    pub folder: String,
    /// The base branch.
    pub base: String,
    /// The repository's release task ([`DEFAULT_TASK`] when it has none).
    pub task: String,
    /// The language the agent writes to the person in, by its English name.
    pub language: String,
    /// The repository's tag prefix ([`crate::orchestration::version::VersionConfig::tag_prefix`]).
    pub tag_prefix: String,
}

impl SessionFacts {
    /// The version without the tag prefix the milestone title may have (`1.5.6`).
    #[must_use]
    pub fn plain_version(&self) -> &str {
        without_tag_prefix(&self.tag_prefix, &self.version)
    }

    /// The release's tag: the tag prefix before the version (`v1.5.6`).
    #[must_use]
    pub fn tag(&self) -> String {
        tag_name(&self.tag_prefix, &self.version)
    }
}

impl SessionFacts {
    /// The facts of `gathered` for `repo`; the rest is filled by the caller.
    #[must_use]
    pub fn of(repo: &str, gathered: Gathered) -> Self {
        Self {
            repo: repo.to_owned(),
            version: gathered.milestone.title,
            due: gathered.due,
            items: gathered.items,
            notes: gathered.notes,
            ..Self::default()
        }
    }
}

/// The task of a repository: its own text, else [`DEFAULT_TASK`].
#[must_use]
pub fn task_or_default(own: Option<&str>) -> &str {
    own.map(str::trim)
        .filter(|t| !t.is_empty())
        .unwrap_or(DEFAULT_TASK)
}

/// What is wrong with a task text, `None` when it can be stored.
#[must_use]
pub fn task_problem(task: &str) -> Option<&'static str> {
    if task.chars().count() > MAX_TASK_CHARS {
        return Some("the task is too long");
    }
    if task
        .chars()
        .any(|c| c.is_control() && c != '\n' && c != '\t' && c != '\r')
    {
        return Some("the task contains control characters");
    }
    None
}

/// `text` scrubbed of credentials (log scrubber and the primer's filter), without control
/// characters but line breaks and tabs.
fn clean(text: &str) -> String {
    crate::agent_session::redact(&crate::logging::redact::scrub(text))
        .chars()
        .filter(|c| *c == '\n' || *c == '\t' || !c.is_control())
        .collect()
}

fn reference(kind: Option<ForgeKind>, item: &NoteItem) -> String {
    notes::reference(kind.unwrap_or(ForgeKind::Gitea), item)
}

/// The items in `state`, one line each, at most [`MAX_LISTED`].
fn list(facts: &SessionFacts, states: &[ItemState]) -> String {
    let chosen: Vec<&SessionItem> = facts
        .items
        .iter()
        .filter(|i| states.contains(&i.state))
        .collect();
    let mut out: Vec<String> = chosen
        .iter()
        .take(MAX_LISTED)
        .map(|i| {
            format!(
                "- {} {}",
                reference(facts.kind, &i.item),
                i.item.title.trim()
            )
        })
        .collect();
    if chosen.len() > MAX_LISTED {
        out.push(format!(
            "- … and {} more (see the issues file)",
            chosen.len() - MAX_LISTED
        ));
    }
    out.join("\n")
}

fn head(text: &str, max: usize) -> String {
    if text.chars().count() <= max {
        return text.to_owned();
    }
    let cut: String = text.chars().take(max).collect();
    format!(
        "{}\n[… shortened, the notes file has all …]",
        cut.trim_end()
    )
}

/// The agent's first message: who opened the session and for which release, the repository's
/// task, the release (open and done items, the notes), where the same facts are in the
/// environment, and how to go on. Redacted and capped at [`MAX_PROMPT_CHARS`].
#[must_use]
pub fn prompt(facts: &SessionFacts) -> String {
    let open = facts
        .items
        .iter()
        .filter(|i| i.state == ItemState::Open && i.item.kind == ItemKind::Issue)
        .count();
    let issues = facts
        .items
        .iter()
        .filter(|i| i.item.kind == ItemKind::Issue)
        .count();
    let mut out = format!(
        "You are in a coding session the user opened from Gitoodo for release {version} of \
         {repo} on {forge}. Gitoodo plans the release as the forge milestone {version}; the user \
         completes it in Gitoodo, which then runs the repository's release steps.\n\
         Working folder: {folder}; base branch `{base}`.\n",
        version = facts.version,
        repo = facts.repo,
        forge = facts.forge,
        folder = facts.folder,
        base = facts.base,
    );
    out.push_str(&format!(
        "\n## Your task\n{}\n",
        task_or_default(Some(&facts.task))
    ));
    let due = facts
        .due
        .as_deref()
        .map(|d| format!(", due {d}"))
        .unwrap_or_default();
    out.push_str(&format!(
        "\n## Release {}\n{} of {issues} issue(s) done{due}.\n",
        facts.version,
        issues - open
    ));
    let still = list(facts, &[ItemState::Open]);
    if !still.is_empty() {
        out.push_str(&format!("Still open:\n{still}\n"));
    }
    let done = list(facts, &[ItemState::Closed, ItemState::Merged]);
    if !done.is_empty() {
        out.push_str(&format!(
            "Done (closed issues and merged pull requests):\n{done}\n"
        ));
    }
    if !facts.notes.trim().is_empty() {
        out.push_str(&format!(
            "\nThe release notes as Gitoodo would write them now:\n```markdown\n{}\n```\n",
            head(facts.notes.trim(), MAX_NOTES_CHARS)
        ));
    }
    let closing = format!(
        "\n## How to go on\n\
         The same facts are in this session's environment: GITOODO_RELEASE_VERSION, \
         GITOODO_RELEASE_TAG (the release's tag name), GITOODO_RELEASE_MILESTONE, GITOODO_RELEASE_BASE, GITOODO_REPO, GITOODO_RELEASE_ISSUES \
         (a JSON file with every item), GITOODO_RELEASE_NOTES and GITOODO_RELEASE_NOTES_FILE \
         (the notes as Markdown).\n\
         1. Start right away: read the task and the release above and look at the repository. \
         Change nothing yet.\n\
         2. Then write to the user in {language}: in a few sentences where the release stands \
         and what you would do; if something needs a decision, end with one concrete question \
         with two or three options and your recommendation. Wait for the answer.\n\
         3. Work as agreed and commit what you change. {release} The tag, the forge release \
         and closing the milestone come from the completion in Gitoodo; do not change issue \
         labels either.\n\
         4. When you are done, tell the user what is ready and that they complete the release \
         in Gitoodo (\"Complete release\").\n",
        release = crate::orchestration::brief::RELEASE_RULE,
        language = if facts.language.is_empty() {
            "English"
        } else {
            facts.language.as_str()
        }
    );
    let text = clean(&format!("{out}{closing}"));
    if text.chars().count() <= MAX_PROMPT_CHARS {
        return text.trim().to_owned();
    }
    // Too long only with a very long task or many items: the closing steps stay.
    let closing = clean(&closing).trim().to_owned();
    let room = MAX_PROMPT_CHARS.saturating_sub(closing.chars().count() + 1);
    let head: String = text.chars().take(room).collect();
    format!("{}\n{closing}", head.trim_end())
}

/// The files of a release session, by environment variable and file name: the items as JSON
/// and the notes as Markdown.
#[must_use]
pub fn files(facts: &SessionFacts) -> Vec<(&'static str, &'static str, Vec<u8>)> {
    let items = serde_json::to_vec_pretty(&facts.items).unwrap_or_else(|_| b"[]".to_vec());
    vec![
        ("GITOODO_RELEASE_ISSUES", "release-issues.json", items),
        (
            "GITOODO_RELEASE_NOTES_FILE",
            "release-notes.md",
            clean(&facts.notes).into_bytes(),
        ),
    ]
}

/// The environment a release session gets besides its files: version, tag (the repository's
/// tag prefix before the version), milestone, base branch, repository, the notes (capped) and a one-line banner the
/// plain shell prints at its start.
#[must_use]
pub fn env(facts: &SessionFacts) -> Vec<(String, String)> {
    let mut notes = clean(&facts.notes);
    if notes.len() > MAX_NOTES_ENV_BYTES {
        let mut cut = MAX_NOTES_ENV_BYTES;
        while !notes.is_char_boundary(cut) {
            cut -= 1;
        }
        notes.truncate(cut);
    }
    vec![
        (
            "GITOODO_RELEASE_VERSION".into(),
            facts.plain_version().to_owned(),
        ),
        ("GITOODO_RELEASE_TAG".into(), facts.tag()),
        ("GITOODO_RELEASE_MILESTONE".into(), facts.version.clone()),
        ("GITOODO_RELEASE_BASE".into(), facts.base.clone()),
        ("GITOODO_REPO".into(), facts.repo.clone()),
        ("GITOODO_RELEASE_NOTES".into(), notes),
        ("GITOODO_SESSION_BANNER".into(), banner(facts)),
    ]
}

/// The line the plain shell prints first: which release, and where its facts are.
#[must_use]
pub fn banner(facts: &SessionFacts) -> String {
    format!(
        "Gitoodo release session: {} of {}. Version, issues and notes are in $GITOODO_RELEASE_VERSION, $GITOODO_RELEASE_ISSUES and $GITOODO_RELEASE_NOTES_FILE.",
        facts.version, facts.repo
    )
    .chars()
    .filter(|c| !c.is_control())
    .collect()
}

/// The person's own shell for a plain release session, printing the banner first, then
/// interactive. On Unix `shell` is `$SHELL` (an absolute path that `exists`), else the first of
/// zsh, bash and sh; POSIX shells print the banner and `exec` themselves as a login shell, fish
/// starts as a login shell. On Windows `find` looks up PowerShell, else `comspec` (cmd).
/// `None` when no shell is found.
#[must_use]
pub fn shell_command(
    windows: bool,
    shell: Option<&str>,
    comspec: Option<&str>,
    exists: &dyn Fn(&Path) -> bool,
    find: &dyn Fn(&str) -> Option<PathBuf>,
) -> Option<AgentCommand> {
    if windows {
        if let Some(program) = find("pwsh").or_else(|| find("powershell")) {
            return Some(AgentCommand {
                program,
                args: vec![
                    "-NoLogo".into(),
                    "-NoExit".into(),
                    "-Command".into(),
                    "Write-Host $env:GITOODO_SESSION_BANNER".into(),
                ],
            });
        }
        let cmd = comspec
            .map(PathBuf::from)
            .filter(|p| exists(p))
            .or_else(|| find("cmd"))?;
        return Some(AgentCommand {
            program: cmd,
            args: vec!["/K".into(), "echo %GITOODO_SESSION_BANNER%".into()],
        });
    }
    let program = shell
        .map(PathBuf::from)
        // A Unix path, whatever system decides it (`$SHELL` is never a drive path).
        .filter(|p| p.starts_with("/") && exists(p))
        .or_else(|| {
            ["/bin/zsh", "/bin/bash", "/bin/sh"]
                .into_iter()
                .map(PathBuf::from)
                .find(|p| exists(p))
        })?;
    let name = program
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or_default();
    if matches!(name, "fish" | "nu" | "elvish" | "xonsh") {
        return Some(AgentCommand {
            program,
            args: vec!["-l".into()],
        });
    }
    let path = program.to_string_lossy().into_owned();
    Some(AgentCommand {
        program,
        args: vec![
            "-c".into(),
            "printf '%s\\n\\n' \"$GITOODO_SESSION_BANNER\"; exec \"$0\" -l".into(),
            path,
        ],
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::orchestration::release_run::Group;

    fn item(number: u64, kind: ItemKind, state: ItemState, title: &str) -> SessionItem {
        SessionItem {
            item: NoteItem {
                kind,
                number,
                title: title.into(),
                labels: Vec::new(),
                issue_type: None,
                html_url: format!("http://x/o/r/issues/{number}"),
                group: Group::Fixes,
            },
            state,
        }
    }

    fn facts() -> SessionFacts {
        SessionFacts {
            repo: "owner/app".into(),
            forge: "GitLab at gitlab.example.org".into(),
            kind: Some(ForgeKind::GitLab),
            version: "v1.4.0".into(),
            due: Some("2026-12-01".into()),
            items: vec![
                item(20, ItemKind::Issue, ItemState::Open, "Export dialog"),
                item(10, ItemKind::Issue, ItemState::Closed, "Crash on start"),
                item(12, ItemKind::Pull, ItemState::Merged, "Fix the crash"),
            ],
            notes: "### Fixes\n- Crash on start (#10)\n".into(),
            folder: "/home/u/src/app (the repository's own working copy)".into(),
            base: "main".into(),
            task: "Bump the version in Cargo.toml and write the changelog.".into(),
            language: "German".into(),
            tag_prefix: String::new(),
        }
    }

    #[test]
    fn the_prompt_names_the_release_the_task_the_items_and_the_way_on() {
        let text = prompt(&facts());
        for part in [
            "release v1.4.0 of owner/app",
            "gitlab.example.org",
            "Bump the version in Cargo.toml",
            "1 of 2 issue(s) done, due 2026-12-01",
            "Still open:\n- #20 Export dialog",
            "- #10 Crash on start",
            "- !12 Fix the crash",
            "### Fixes",
            "GITOODO_RELEASE_ISSUES",
            "write to the user in German",
            "Complete release",
            "Never create, rename, close or delete milestones",
            "base branch `main`",
        ] {
            assert!(text.contains(part), "missing {part:?} in\n{text}");
        }
    }

    #[test]
    fn an_empty_task_falls_back_to_the_default() {
        let mut f = facts();
        f.task = "  ".into();
        assert!(prompt(&f).contains(DEFAULT_TASK));
        assert_eq!(task_or_default(None), DEFAULT_TASK);
        assert_eq!(task_or_default(Some(" own ")), "own");
    }

    #[test]
    fn a_task_is_bounded_and_plain() {
        assert_eq!(task_problem("Tag it.\nThen publish."), None);
        assert!(task_problem(&"x".repeat(MAX_TASK_CHARS + 1)).is_some());
        assert!(task_problem("a\u{7}b").is_some());
    }

    #[test]
    fn a_long_release_is_cut_and_the_closing_stays() {
        let mut f = facts();
        f.items = (0..500)
            .map(|n| item(n, ItemKind::Issue, ItemState::Closed, &"word ".repeat(30)))
            .collect();
        f.notes = "line\n".repeat(5_000);
        f.task = "t".repeat(MAX_TASK_CHARS);
        let text = prompt(&f);
        assert!(text.chars().count() <= MAX_PROMPT_CHARS);
        assert!(text.ends_with("(\"Complete release\")."));
        let mut f = facts();
        f.items = (0..100)
            .map(|n| item(n, ItemKind::Issue, ItemState::Closed, "x"))
            .collect();
        assert!(prompt(&f).contains("… and 40 more (see the issues file)"));
    }

    #[test]
    fn no_secret_reaches_the_prompt_the_files_or_the_environment() {
        let mut f = facts();
        let gitlab = concat!("glpat", "-abcdefghijklmnopqrst");
        f.task = format!("use the token {gitlab} to push");
        f.notes = "https://user:secret@git.example.org/o/r".into();
        let text = prompt(&f);
        assert!(!text.contains(gitlab), "{text}");
        assert!(!text.contains("user:secret"), "{text}");
        let notes = &files(&f)[1].2;
        assert!(!String::from_utf8_lossy(notes).contains("user:secret"));
        assert!(env(&f).iter().all(|(_, v)| !v.contains("user:secret")));
    }

    #[test]
    fn the_tag_prefix_names_the_tag_and_leaves_the_version_plain() {
        let mut f = facts();
        f.version = "1.5.6".into();
        f.tag_prefix = "v".into();
        let env = env(&f);
        let get = |name: &str| env.iter().find(|(k, _)| k == name).map(|(_, v)| v.clone());
        assert_eq!(get("GITOODO_RELEASE_VERSION").as_deref(), Some("1.5.6"));
        assert_eq!(get("GITOODO_RELEASE_TAG").as_deref(), Some("v1.5.6"));
        // A milestone titled with the prefix is not prefixed twice.
        f.version = "v1.5.6".into();
        let env = super::env(&f);
        let get = |name: &str| env.iter().find(|(k, _)| k == name).map(|(_, v)| v.clone());
        assert_eq!(get("GITOODO_RELEASE_VERSION").as_deref(), Some("1.5.6"));
        assert_eq!(get("GITOODO_RELEASE_TAG").as_deref(), Some("v1.5.6"));
        assert_eq!(get("GITOODO_RELEASE_MILESTONE").as_deref(), Some("v1.5.6"));
    }

    #[test]
    fn the_environment_and_the_files_carry_the_release() {
        let f = facts();
        let env = env(&f);
        let get = |name: &str| env.iter().find(|(k, _)| k == name).map(|(_, v)| v.clone());
        assert_eq!(get("GITOODO_RELEASE_VERSION").as_deref(), Some("v1.4.0"));
        assert_eq!(get("GITOODO_RELEASE_TAG").as_deref(), Some("v1.4.0"));
        assert_eq!(get("GITOODO_RELEASE_BASE").as_deref(), Some("main"));
        assert_eq!(get("GITOODO_REPO").as_deref(), Some("owner/app"));
        assert!(
            get("GITOODO_RELEASE_NOTES")
                .unwrap()
                .contains("Crash on start")
        );
        assert!(
            get("GITOODO_SESSION_BANNER")
                .unwrap()
                .contains("v1.4.0 of owner/app")
        );
        assert!(env.iter().all(|(k, _)| !k.contains("TOKEN")));
        let files = files(&f);
        let json: serde_json::Value = serde_json::from_slice(&files[0].2).unwrap();
        assert_eq!(json[0]["number"], 20);
        assert_eq!(json[0]["state"], "open");
        assert_eq!(json[2]["kind"], "pull");
        assert_eq!(json[2]["state"], "merged");
        assert_eq!(files[1].0, "GITOODO_RELEASE_NOTES_FILE");
        let mut long = facts();
        long.notes = "ä".repeat(MAX_NOTES_ENV_BYTES);
        let notes = super::env(&long)
            .into_iter()
            .find(|(k, _)| k == "GITOODO_RELEASE_NOTES")
            .unwrap()
            .1;
        assert!(notes.len() <= MAX_NOTES_ENV_BYTES);
    }

    #[test]
    fn the_plain_shell_is_the_persons_own_and_prints_the_banner() {
        let all = |_: &Path| true;
        let none = |_: &str| None;
        let zsh = shell_command(false, Some("/opt/bin/zsh"), None, &all, &none).unwrap();
        assert_eq!(zsh.program, PathBuf::from("/opt/bin/zsh"));
        assert_eq!(zsh.args[0], "-c");
        assert!(zsh.args[1].contains("$GITOODO_SESSION_BANNER"));
        assert!(zsh.args[1].contains("exec \"$0\" -l"));
        assert_eq!(zsh.args[2], "/opt/bin/zsh");
        let fish = shell_command(false, Some("/usr/bin/fish"), None, &all, &none).unwrap();
        assert_eq!(fish.args, ["-l"]);
        // A relative or missing $SHELL falls back to the system's shells.
        let only_sh = |p: &Path| p == Path::new("/bin/sh");
        let sh = shell_command(false, Some("zsh"), None, &only_sh, &none).unwrap();
        assert_eq!(sh.program, PathBuf::from("/bin/sh"));
        assert!(shell_command(false, None, None, &|_: &Path| false, &none).is_none());
        let pwsh = |name: &str| (name == "powershell").then(|| PathBuf::from("C:/ps.exe"));
        let ps = shell_command(true, None, None, &all, &pwsh).unwrap();
        assert!(ps.args.contains(&"-NoExit".to_owned()));
        let cmd = shell_command(true, None, Some("C:/Windows/cmd.exe"), &all, &none).unwrap();
        assert_eq!(cmd.args[0], "/K");
    }
}
