//! House rules for looking after pull requests, per repository (#2137): which checks count, which
//! are known to be flaky, how lockfiles and generated files are made again (never by hand),
//! whether comments of people are worked through or left to the author, and when the base branch
//! is brought into the branch (always, only on a conflict, never).
//!
//! The rules live in the repository, read from the repository target or the base of the pull request under care: the file
//! [`FILE_PATH`] (`.gitoodo/pr-care.md`), else a section headed `PR care` in `AGENTS.md`. A branch
//! a worker pushed never changes them, so a pull request cannot loosen its own rules. The text goes
//! into the brief of the runs that look after a pull request (failed checks, conflicts, review
//! feedback, [`brief_section`]); the parts a program can evaluate ([`HouseRules::flaky`],
//! [`HouseRules::base_update`]) the dispatcher evaluates itself (`crate::flaky`, the merge step).
//!
//! The format is plain Markdown with fixed headings ([`parse`]); a heading Gitoodo does not know
//! is kept as a note for the worker. [`suggest`] writes a first version from the checks a
//! repository reported, for the setup assistant and the repository settings.

use crate::forge::{ForgeAdapter, ForgeError};
use crate::model::Repo;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::{Mutex, OnceLock, PoisonError};
use std::time::{Duration, Instant};

/// The file that holds the house rules on the selected branch.
pub const FILE_PATH: &str = ".gitoodo/pr-care.md";
/// The agent guide that may hold them in a section instead.
pub const GUIDE_PATH: &str = "AGENTS.md";
/// The heading of that section (any level, any case).
pub const GUIDE_HEADING: &str = "PR care";
/// The longest house rules the brief quotes; the rest is cut.
pub const MAX_CHARS: usize = 6_000;
/// The most entries one list keeps.
pub const MAX_ITEMS: usize = 50;
/// How long read rules are used before the branch is read again.
pub const CACHE_TTL: Duration = Duration::from_secs(10 * 60);

/// When the base branch is brought into the pull request's branch.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BaseUpdate {
    /// Before every merge, also where the merge style would take the branch as it is.
    Always,
    /// Only when the forge needs it: a conflict, a branch rule that wants it up to date, a merge
    /// style that needs the base in the branch. Gitoodo's behaviour without house rules.
    #[default]
    OnConflict,
    /// Never by Gitoodo: a branch that must be updated to merge waits for a person.
    Never,
}

impl BaseUpdate {
    /// The spelling in the file.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Always => "always",
            Self::OnConflict => "on conflict",
            Self::Never => "never",
        }
    }
}

/// Who deals with comments people leave on the pull request.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HumanComments {
    /// The worker works them through (Gitoodo's behaviour without house rules).
    #[default]
    Handle,
    /// They are the author's to settle: the worker answers, changes nothing for them.
    LeaveToAuthor,
}

impl HumanComments {
    /// The spelling in the file.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Handle => "handle",
            Self::LeaveToAuthor => "leave to author",
        }
    }
}

/// Files that are made by a command, never edited by hand.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Generated {
    /// A path or a glob (`package-lock.json`, `src/gen/**`).
    pub path: String,
    /// The command that makes them again; empty when the file did not say.
    pub command: String,
}

/// The house rules of one repository, as [`parse`] read them.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct HouseRules {
    /// The checks that count for a merge; empty: the forge's rules decide.
    pub counted: Vec<String>,
    /// Checks known to be flaky: a failure is started again once per head before a worker is.
    pub flaky: Vec<String>,
    pub generated: Vec<Generated>,
    pub comments: HumanComments,
    pub base_update: BaseUpdate,
    /// Text of the notes and of every heading Gitoodo does not know, for the worker.
    pub notes: String,
    /// Lines Gitoodo could not read (an unknown value), for the preview.
    pub problems: Vec<String>,
}

impl HouseRules {
    /// Whether the check named `name` is marked flaky. A name matches exactly, or when the rule
    /// ends with `*` by its start (`e2e / *`); case does not count.
    #[must_use]
    pub fn is_flaky(&self, name: &str) -> bool {
        self.flaky.iter().any(|rule| name_matches(rule, name))
    }
}

/// Whether the check `name` matches the rule `rule` (exact, or a `*` at the end for the start).
#[must_use]
pub fn name_matches(rule: &str, name: &str) -> bool {
    let (rule, name) = (rule.trim().to_lowercase(), name.trim().to_lowercase());
    match rule.strip_suffix('*') {
        Some(start) => !start.trim().is_empty() && name.starts_with(start),
        None => !rule.is_empty() && rule == name,
    }
}

/// The sections of the file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Section {
    Counted,
    Flaky,
    Generated,
    Comments,
    BaseUpdate,
    Notes,
}

/// The section a heading names (English, as Gitoodo writes it, and German).
fn section_of(heading: &str) -> Option<Section> {
    let h = heading.trim().to_lowercase();
    let has = |words: &[&str]| words.iter().any(|w| h.contains(w));
    if has(&["flaky", "wackel"]) {
        Some(Section::Flaky)
    } else if has(&[
        "that count",
        "counted",
        "zählen",
        "zaehlen",
        "required check",
        "pflicht",
    ]) {
        Some(Section::Counted)
    } else if has(&["generated", "generiert", "lockfile"]) {
        Some(Section::Generated)
    } else if has(&["comment", "kommentar", "review"]) {
        Some(Section::Comments)
    } else if has(&[
        "base branch",
        "basis-branch",
        "basisbranch",
        "basis branch",
        "base update",
    ]) {
        Some(Section::BaseUpdate)
    } else if has(&["note", "notiz", "hinweis"]) {
        Some(Section::Notes)
    } else {
        None
    }
}

/// A list item or line without its marker.
fn item_text(line: &str) -> String {
    let line = line.trim();
    ["- [ ] ", "- [x] ", "- ", "* ", "+ "]
        .iter()
        .find_map(|m| line.strip_prefix(m))
        .unwrap_or(line)
        .trim()
        .to_owned()
}

fn unquote(text: &str) -> String {
    let text = text.trim();
    text.strip_prefix('`')
        .and_then(|t| t.strip_suffix('`'))
        .unwrap_or(text)
        .trim()
        .to_owned()
}

fn base_update_of(value: &str) -> Option<BaseUpdate> {
    let v = value.trim().to_lowercase();
    if v.starts_with("always") || v.starts_with("immer") {
        Some(BaseUpdate::Always)
    } else if v.starts_with("never") || v.starts_with("nie") {
        Some(BaseUpdate::Never)
    } else if v.contains("conflict") || v.contains("konflikt") {
        Some(BaseUpdate::OnConflict)
    } else {
        None
    }
}

fn comments_of(value: &str) -> Option<HumanComments> {
    let v = value.trim().to_lowercase();
    if v.contains("author") || v.contains("überlass") {
        Some(HumanComments::LeaveToAuthor)
    } else if v.starts_with("handle") || v.starts_with("bearbeiten") || v.starts_with("work") {
        Some(HumanComments::Handle)
    } else {
        None
    }
}

/// One generated-files entry: `` `path`: `command` `` (or `path → command`).
fn generated_of(item: &str) -> Generated {
    let split = item
        .split_once("`: ")
        .map(|(p, c)| (format!("{p}`"), c.to_owned()))
        .or_else(|| {
            item.split_once(" → ")
                .or_else(|| item.split_once(" -> "))
                .or_else(|| item.split_once(": "))
                .map(|(p, c)| (p.to_owned(), c.to_owned()))
        });
    match split {
        Some((path, command)) => Generated {
            path: unquote(&path),
            command: unquote(&command),
        },
        None => Generated {
            path: unquote(item),
            command: String::new(),
        },
    }
}

/// Reads the house rules from `text`, the file's Markdown. Headings name the sections; list items
/// fill the lists, the first line of a value section sets its value. A heading Gitoodo does not
/// know, and the notes, go to [`HouseRules::notes`] as they are; a value it cannot read is kept
/// in [`HouseRules::problems`] and the default stays.
#[must_use]
pub fn parse(text: &str) -> HouseRules {
    let mut rules = HouseRules::default();
    let mut section: Option<Section> = None;
    let mut notes: Vec<String> = Vec::new();
    let mut fence = false;
    for line in text.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with("```") {
            fence = !fence;
        }
        if !fence && let Some(heading) = trimmed.strip_prefix('#') {
            let heading = heading.trim_start_matches('#').trim();
            section = section_of(heading);
            // The title of the file says nothing of its own.
            let title = heading.eq_ignore_ascii_case(GUIDE_HEADING)
                || heading.to_lowercase().contains("hausregeln");
            if section.is_none() && !title {
                notes.push(line.to_owned());
            }
            continue;
        }
        let item = item_text(trimmed);
        let blank = item.is_empty() || trimmed.starts_with("<!--");
        match section {
            None | Some(Section::Notes) => {
                if !(notes.is_empty() && blank) {
                    notes.push(line.to_owned());
                }
            }
            _ if blank || fence => {}
            Some(Section::Counted) => push_item(&mut rules.counted, unquote(&item)),
            Some(Section::Flaky) => push_item(&mut rules.flaky, unquote(&item)),
            Some(Section::Generated) => {
                if rules.generated.len() < MAX_ITEMS {
                    rules.generated.push(generated_of(&item));
                }
            }
            Some(Section::Comments) => match comments_of(&unquote(&item)) {
                Some(value) => rules.comments = value,
                None => rules.problems.push(item),
            },
            Some(Section::BaseUpdate) => match base_update_of(&unquote(&item)) {
                Some(value) => rules.base_update = value,
                None => rules.problems.push(item),
            },
        }
    }
    rules.notes = notes.join("\n").trim().to_owned();
    rules
}

fn push_item(list: &mut Vec<String>, item: String) {
    if list.len() < MAX_ITEMS && !list.iter().any(|known| known == &item) {
        list.push(item);
    }
}

/// The house rules section of an agent guide: from a heading named [`GUIDE_HEADING`] to the next
/// heading of the same or a higher level; `None` without one.
#[must_use]
pub fn guide_section(guide: &str) -> Option<String> {
    let level = |line: &str| {
        let hashes = line.bytes().take_while(|b| *b == b'#').count();
        (hashes > 0 && line[hashes..].starts_with(' ')).then_some(hashes)
    };
    let mut out: Vec<&str> = Vec::new();
    let mut at: Option<usize> = None;
    for line in guide.lines() {
        match (at, level(line)) {
            (None, Some(n)) if line[n..].trim().eq_ignore_ascii_case(GUIDE_HEADING) => {
                at = Some(n);
            }
            (Some(n), Some(m)) if m <= n => break,
            (Some(_), _) => out.push(line),
            _ => {}
        }
    }
    at.map(|_| out.join("\n").trim().to_owned())
}

/// The house rules a repository keeps, as read from the selected branch.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Found {
    /// The branch they were read from.
    pub branch: String,
    /// [`FILE_PATH`] or [`GUIDE_PATH`].
    pub path: String,
    /// The text as it stands there (for the guide: its section).
    pub text: String,
    /// The blob id of [`FILE_PATH`] on the branch, for an edit; `None` for the guide.
    #[serde(default)]
    pub sha: Option<String>,
}

/// Reads the house rules of `repo` from its target branch (`integration`, else the default branch): [`FILE_PATH`], else the section of
/// [`GUIDE_PATH`]. `Ok(None)` when the repository keeps none or names no default branch.
///
/// # Errors
/// The forge did not answer.
pub async fn read(
    adapter: &dyn ForgeAdapter,
    repo: &Repo,
    integration: Option<&str>,
) -> Result<Option<Found>, ForgeError> {
    let Some(branch) = crate::repo_branches::target(adapter, repo, integration).await? else {
        return Ok(None);
    };
    read_branch(adapter, repo, &branch).await
}

async fn read_branch(
    adapter: &dyn ForgeAdapter,
    repo: &Repo,
    branch: &str,
) -> Result<Option<Found>, ForgeError> {
    if let Some(file) = adapter.file_at(repo, FILE_PATH, branch).await? {
        return Ok(Some(Found {
            branch: branch.to_owned(),
            path: FILE_PATH.to_owned(),
            text: file.content,
            sha: Some(file.sha),
        }));
    }
    Ok(adapter
        .file_at(repo, GUIDE_PATH, branch)
        .await?
        .and_then(|guide| guide_section(&guide.content))
        .map(|text| Found {
            branch: branch.to_owned(),
            path: GUIDE_PATH.to_owned(),
            text,
            sha: None,
        }))
}

type Cache = HashMap<(String, String), (Instant, Option<Found>)>;

fn cache() -> &'static Mutex<Cache> {
    static CACHE: OnceLock<Mutex<Cache>> = OnceLock::new();
    CACHE.get_or_init(Mutex::default)
}

/// Rules at the live PR base, kept for [`CACHE_TTL`] per account, repository and branch. A forge
/// that does not answer keeps the rules read last, or none: the runs go on without them.
pub async fn cached(
    adapter: &dyn ForgeAdapter,
    repo: &Repo,
    branch: &str,
    key: &str,
) -> Option<Found> {
    let key = (key.to_owned(), branch.to_owned());
    let now = Instant::now();
    let known = cache()
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .get(&key)
        .cloned();
    if let Some((at, found)) = &known
        && now.saturating_duration_since(*at) < CACHE_TTL
    {
        return found.clone();
    }
    let found = match read_branch(adapter, repo, branch).await {
        Ok(found) => found,
        Err(err) => {
            tracing::debug!(
                event = "pr_care.unread",
                category = err.category(),
                "house rules not read"
            );
            known.and_then(|(_, found)| found)
        }
    };
    cache()
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .insert(key, (now, found.clone()));
    found
}

/// Forgets the rules read for `key`, after the app saved new ones.
pub fn forget(key: &str) {
    cache()
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .retain(|(repo_key, _), _| repo_key != key);
}

/// The heading of [`brief_section`].
pub const BRIEF_HEADING: &str = "## House rules for this pull request";

/// Which run reads the rules.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Run {
    /// The checks of the pull request failed.
    Checks,
    /// The pull request conflicts with its base, or could not be brought onto it.
    Conflict,
    /// A reviewer left feedback.
    Review,
}

/// The brief's section of the house rules `found` for a run of kind `run`; quoted from the
/// selected branch, cut to [`MAX_CHARS`].
#[must_use]
pub fn brief_section(found: &Found, run: Run) -> String {
    let rules = parse(&found.text);
    let mut out = format!(
        "{BRIEF_HEADING}\nThe repository keeps house rules for pull \
         requests in `{}` on branch `{}`; follow them over your own habits.",
        found.path, found.branch
    );
    if !rules.counted.is_empty() {
        out.push_str(&format!(
            "\n- Checks that count: {}. Others may fail without blocking the merge; do not chase them.",
            backticked(&rules.counted)
        ));
    }
    if !rules.flaky.is_empty() {
        out.push_str(&format!(
            "\n- Known flaky checks: {}. Gitoodo starts a failure of them once more itself before \
             it restarts you; a second failure on the same commit is real.",
            backticked(&rules.flaky)
        ));
    }
    for generated in &rules.generated {
        if generated.command.is_empty() {
            out.push_str(&format!(
                "\n- `{}` is generated: never edit it by hand, make it again with the tool that writes it.",
                generated.path
            ));
        } else {
            out.push_str(&format!(
                "\n- `{}` is generated: never edit it by hand (also not in a conflict), run `{}` \
                 and commit what it writes.",
                generated.path, generated.command
            ));
        }
    }
    if run == Run::Review || rules.comments == HumanComments::LeaveToAuthor {
        out.push_str(match rules.comments {
            HumanComments::Handle => {
                "\n- Comments of people on the pull request: work them through."
            }
            HumanComments::LeaveToAuthor => {
                "\n- Comments of people on the pull request are for its author to settle: change \
                 no code for them, answer each briefly that you leave it to the author, mark it as \
                 not done. Points of review bots you work through as usual."
            }
        });
    }
    out.push_str(match (rules.base_update, run) {
        (BaseUpdate::Always, _) => {
            "\n- Base branch: Gitoodo brings it into the branch before every merge."
        }
        (BaseUpdate::OnConflict, Run::Conflict) => {
            "\n- Base branch: bring it in only to settle the conflict."
        }
        (BaseUpdate::OnConflict, _) => {
            "\n- Base branch: bring it in only on a conflict; do not update the branch otherwise."
        }
        (BaseUpdate::Never, _) => {
            "\n- Base branch: never bring it into the branch, not to settle a conflict either; if \
             the merge needs it, run `gitoodo ask`."
        }
    });
    if !rules.notes.is_empty() {
        out.push_str("\n\nFurther rules of the repository:\n");
        out.push_str(&rules.notes);
    }
    clip(&out, MAX_CHARS)
}

fn backticked(names: &[String]) -> String {
    names
        .iter()
        .map(|n| format!("`{n}`"))
        .collect::<Vec<_>>()
        .join(", ")
}

fn clip(text: &str, max: usize) -> String {
    if text.chars().count() <= max {
        return text.to_owned();
    }
    let cut: String = text.chars().take(max).collect();
    format!("{}\n[...cut]", cut.trim_end())
}

/// What the repository settings and the setup assistant show (#2137): the rules on the default
/// branch as they stand and read, and a suggestion from the checks its head reported.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct View {
    /// The target branch; empty when the forge named none.
    pub branch: String,
    /// The rules there; `None` when the repository keeps none.
    pub found: Option<Found>,
    /// What Gitoodo reads from them (the suggestion's when there are none).
    pub rules: HouseRules,
    /// The checks the target branch's head reported, sorted.
    pub checks: Vec<String>,
    /// [`suggest`] from those checks and the files at the top.
    pub suggestion: String,
}

/// Reads the [`View`] of `repo`. The checks and the files at the top are a help only: a forge
/// that does not report them leaves the suggestion without them.
///
/// # Errors
/// The forge did not answer for the repository or its rules.
pub async fn view(
    adapter: &dyn ForgeAdapter,
    repo: &Repo,
    integration: Option<&str>,
) -> Result<View, ForgeError> {
    let branch = crate::repo_branches::target(adapter, repo, integration)
        .await?
        .unwrap_or_default();
    let found = read(adapter, repo, integration).await?;
    let mut checks: Vec<String> = Vec::new();
    let mut files: Vec<String> = Vec::new();
    if !branch.is_empty() {
        if let Ok(Some(head)) = adapter.branch_head(repo, &branch).await
            && let Ok(reported) = adapter.commit_checks(repo, &head).await
        {
            checks = reported.into_iter().map(|c| c.name).collect();
        }
        if let Ok(entries) = adapter.root_entries(repo, &branch).await {
            files = entries
                .into_iter()
                .filter(|e| !e.dir)
                .map(|e| e.name)
                .collect();
        }
    }
    checks.sort();
    checks.dedup();
    let suggestion = suggest(&checks, &files);
    let rules = parse(
        found
            .as_ref()
            .map_or(suggestion.as_str(), |f| f.text.as_str()),
    );
    Ok(View {
        branch,
        found,
        rules,
        checks,
        suggestion,
    })
}

/// The pull request [`propose`] opened.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Proposal {
    pub number: u64,
    pub url: String,
    pub branch: String,
}

/// Proposes `text` as the house rules of `repo`: one commit of [`FILE_PATH`] on a new branch
/// from the target branch and a pull request into it. The rules count once it is merged. `stamp`
/// (Unix seconds) names the branch.
///
/// # Errors
/// The repository names no default branch, or the forge refused the commit or the pull request.
pub async fn propose(
    adapter: &dyn ForgeAdapter,
    repo: &Repo,
    integration: Option<&str>,
    text: &str,
    stamp: i64,
    locale: crate::forge_language::Locale,
) -> Result<Proposal, ForgeError> {
    let refused = |message: &str| ForgeError::Rejected {
        status: 422,
        message: message.to_owned(),
    };
    let base = crate::repo_branches::target(adapter, repo, integration)
        .await?
        .ok_or_else(|| refused("the repository names no default branch"))?;
    let head = adapter
        .branch_head(repo, &base)
        .await?
        .ok_or_else(|| refused("the target branch has no commit"))?;
    let existing = adapter
        .file_at(repo, FILE_PATH, &base)
        .await?
        .map(|f| f.sha);
    let branch = format!("gitoodo/pr-care-{stamp}");
    let mut content = text.trim_end().to_owned();
    content.push('\n');
    adapter
        .commit_file(
            repo,
            &crate::forge::release::FileCommit {
                base: base.clone(),
                base_commit: head,
                branch: branch.clone(),
                path: FILE_PATH.to_owned(),
                content,
                message: "chore: house rules for pull requests".to_owned(),
                existing,
            },
        )
        .await?;
    let words = crate::pr_care_texts::texts(locale);
    let pull = adapter
        .open_pull(
            repo,
            &crate::model::NewPull {
                title: words.title.to_owned(),
                body: crate::pr_care_texts::fill(
                    words.body,
                    &[("path", FILE_PATH), ("base", base.as_str())],
                ),
                head: branch.clone(),
                base,
            },
        )
        .await?;
    Ok(Proposal {
        number: pull.number,
        url: pull.html_url,
        branch,
    })
}

/// Lockfiles and the command that writes each, for [`suggest`]: (file, command).
pub const LOCKFILES: [(&str, &str); 8] = [
    ("package-lock.json", "npm install"),
    ("pnpm-lock.yaml", "pnpm install"),
    ("yarn.lock", "yarn install"),
    ("Cargo.lock", "cargo update --workspace"),
    ("poetry.lock", "poetry lock --no-update"),
    ("Gemfile.lock", "bundle install"),
    ("go.sum", "go mod tidy"),
    ("composer.lock", "composer update --lock"),
];

/// Words in a check name that hint it is flaky by nature (end-to-end, UI, network).
const FLAKY_HINTS: [&str; 5] = ["e2e", "end-to-end", "browser", "ui test", "integration"];

/// A first version of the house rules from the checks `checks` the repository reported and the
/// files `files` at its top (for the lockfiles): every check counts, checks whose names hint at
/// end-to-end or browser tests are suggested as flaky, and the base branch comes in on a conflict.
#[must_use]
pub fn suggest(checks: &[String], files: &[String]) -> String {
    let mut checks: Vec<&String> = checks.iter().filter(|c| !c.trim().is_empty()).collect();
    checks.sort();
    checks.dedup();
    let mut out = String::from(
        "# PR care\n\nHouse rules Gitoodo follows when it looks after pull requests. Read from the \
         pull request base.\n\n## Checks that count\n",
    );
    if checks.is_empty() {
        out.push_str("<!-- one check per line, e.g. - ci / test -->\n");
    }
    for check in &checks {
        out.push_str(&format!("- {check}\n"));
    }
    out.push_str("\n## Flaky checks\n");
    let flaky: Vec<&&String> = checks
        .iter()
        .filter(|c| FLAKY_HINTS.iter().any(|h| c.to_lowercase().contains(h)))
        .collect();
    if flaky.is_empty() {
        out.push_str("<!-- checks that sometimes fail without a cause, one per line -->\n");
    }
    for check in flaky {
        out.push_str(&format!("- {check}\n"));
    }
    out.push_str("\n## Generated files\n");
    let mut any = false;
    for (file, command) in LOCKFILES {
        if files.iter().any(|f| f == file) {
            out.push_str(&format!("- `{file}`: `{command}`\n"));
            any = true;
        }
    }
    if !any {
        out.push_str("<!-- e.g. - `src/gen/**`: `npm run codegen` -->\n");
    }
    out.push_str(
        "\n## Human review comments\nhandle\n\n## Base branch updates\non conflict\n\n## Notes\n",
    );
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const FILE: &str = "# PR care\n\nIntro text.\n\n## Checks that count\n- ci / test\n- `ci / lint`\n\n\
         ## Flaky checks\n- e2e / *\n\n## Generated files\n- `package-lock.json`: `npm install`\n\
         - src/gen/** -> npm run codegen\n\n## Human review comments\nleave to author\n\n\
         ## Base branch updates\nnever\n\n## Release\nTag only from main.\n";

    #[test]
    fn the_file_is_read_section_by_section() {
        let rules = parse(FILE);
        assert_eq!(rules.counted, ["ci / test", "ci / lint"]);
        assert_eq!(rules.flaky, ["e2e / *"]);
        assert_eq!(
            rules.generated,
            [
                Generated {
                    path: "package-lock.json".into(),
                    command: "npm install".into()
                },
                Generated {
                    path: "src/gen/**".into(),
                    command: "npm run codegen".into()
                },
            ]
        );
        assert_eq!(rules.comments, HumanComments::LeaveToAuthor);
        assert_eq!(rules.base_update, BaseUpdate::Never);
        assert!(rules.notes.contains("Intro text."));
        assert!(rules.notes.contains("## Release\nTag only from main."));
        assert!(rules.problems.is_empty());
        assert!(rules.is_flaky("E2E / browser (pull_request)"));
        assert!(!rules.is_flaky("ci / test"));
    }

    #[test]
    fn german_headings_and_unknown_values() {
        let rules =
            parse("## Wackelige Checks\n- ui\n## Basis-Branch\nimmer\n## Kommentare\nvielleicht\n");
        assert_eq!(rules.flaky, ["ui"]);
        assert_eq!(rules.base_update, BaseUpdate::Always);
        assert_eq!(rules.comments, HumanComments::Handle);
        assert_eq!(rules.problems, ["vielleicht"]);
        assert_eq!(parse("").base_update, BaseUpdate::OnConflict);
    }

    #[test]
    fn a_section_of_the_agent_guide_counts_too() {
        let guide =
            "# Guide\n\n## Build\nnpm ci\n\n## PR care\n### Flaky checks\n- e2e\n\n## Style\nx\n";
        let section = guide_section(guide).unwrap();
        assert_eq!(section, "### Flaky checks\n- e2e");
        assert_eq!(parse(&section).flaky, ["e2e"]);
        assert_eq!(guide_section("# Guide\n## Build\n"), None);
    }

    #[test]
    fn the_brief_names_what_the_run_needs() {
        let found = Found {
            branch: "main".into(),
            path: FILE_PATH.into(),
            text: FILE.into(),
            sha: None,
        };
        let checks = brief_section(&found, Run::Checks);
        assert!(checks.starts_with("## House rules for this pull request\n"));
        assert!(checks.contains("`.gitoodo/pr-care.md` on branch `main`"));
        assert!(checks.contains("Checks that count: `ci / test`, `ci / lint`"));
        assert!(checks.contains("Known flaky checks: `e2e / *`"));
        assert!(checks.contains("run `npm install` and commit"));
        assert!(checks.contains("never bring it into the branch"));
        assert!(checks.contains("Tag only from main."));
        let review = brief_section(&found, Run::Review);
        assert!(review.contains("for its author to settle"));
        let plain = Found {
            text: String::new(),
            ..found
        };
        assert!(brief_section(&plain, Run::Review).contains("work them through"));
        assert!(!brief_section(&plain, Run::Checks).contains("Comments of people"));
        assert!(brief_section(&plain, Run::Conflict).contains("only to settle the conflict"));
        let long = Found {
            text: "x".repeat(MAX_CHARS * 2),
            ..plain
        };
        assert!(brief_section(&long, Run::Checks).ends_with("[...cut]"));
    }

    #[test]
    fn a_suggestion_reads_back_as_the_rules_it_proposes() {
        let text = suggest(
            &[
                "ci / test".into(),
                "ci / e2e (pull_request)".into(),
                "ci / test".into(),
            ],
            &["Cargo.lock".into(), "README.md".into()],
        );
        let rules = parse(&text);
        assert_eq!(rules.counted, ["ci / e2e (pull_request)", "ci / test"]);
        assert_eq!(rules.flaky, ["ci / e2e (pull_request)"]);
        assert_eq!(rules.generated[0].path, "Cargo.lock");
        assert_eq!(rules.comments, HumanComments::Handle);
        assert_eq!(rules.base_update, BaseUpdate::OnConflict);
        assert!(rules.problems.is_empty(), "{:?}", rules.problems);
        let empty = parse(&suggest(&[], &[]));
        assert!(empty.counted.is_empty() && empty.flaky.is_empty() && empty.generated.is_empty());
    }
}
