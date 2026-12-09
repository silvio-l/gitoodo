//! Promises of a repository (#2349, `docs/orchestrator/promises.md`): the few critical rules a
//! repository keeps ("A customer is never charged twice for one purchase"), each with the command
//! that checks it (tests, property tests, a model checker, a proof: any tool) and the paths it
//! covers (globs).
//!
//! The promises live in [`FILE_PATH`] (`.gitoodo/promises.md`), read **only from the branch pull
//! requests are opened against** (`dispatch.base_branch`, the default branch when the repository
//! has no such branch; [`branch_of`]), the branch every worker branch starts from, so the worker,
//! the brief, the merge step and the settings read the same file, and a branch never changes or
//! weakens its own promises. Gitoodo runs nothing itself:
//!
//! - the brief names only the promises whose paths the issue or the branch touches ([`touched`],
//!   [`brief_section`]), in a few lines; a repository without promises gets no line at all;
//! - `gitoodo worker pr` runs, in the worker's own shell, the checks of the promises the branch
//!   touches ([`Report`]), refuses a delivery whose check fails, and the delivery lists the
//!   results in the pull request ([`pr_section`]);
//! - the merge step holds a pull request whose touched promise was not checked or failed
//!   ([`merge_hold`]), unless the file says `merge: allow`;
//! - Gitoodo keeps the commit each promise was last green on ([`store`]); the repository settings
//!   show the promises whose paths changed since ([`view`]).

pub mod change;
pub mod store;
mod texts;

use crate::forge::{ForgeAdapter, ForgeError};
use crate::forge_language::Locale;
use crate::model::Repo;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::{Mutex, OnceLock, PoisonError};
use std::time::{Duration, Instant};

/// The file that holds the promises on the base branch ([`branch_of`]).
pub const FILE_PATH: &str = ".gitoodo/promises.md";
/// The most promises Gitoodo reads; a repository keeps a few, not a test suite.
pub const MAX_PROMISES: usize = 30;
/// The longest promise sentence, check command and path list kept, in characters.
const MAX_TEXT: usize = 300;
/// How long promises read from the base branch are used before they are read again.
pub const CACHE_TTL: Duration = Duration::from_secs(10 * 60);
/// The heading of [`brief_section`].
pub const BRIEF_HEADING: &str = "## Promises of this repository";
/// Marks the machine-read report a worker's delivery carries ([`Report::marker`]).
pub const REPORT_MARKER: &str = "<!-- gitoodo:promises-report v1 ";
/// Opens and closes the section of the pull request description ([`pr_section`]).
const SECTION_OPEN: &str = "<!-- gitoodo:promises -->";
const SECTION_CLOSE: &str = "<!-- /gitoodo:promises -->";

/// One promise as the file states it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Promise {
    /// The sentence: what always holds. It is also the promise's name in Gitoodo's records, so
    /// a changed sentence is a new promise that has not been checked yet.
    pub text: String,
    /// The command that checks it, run from the top of the repository; empty when the file
    /// names none.
    pub check: String,
    /// The paths it covers (globs, as in `.gitoodo/approvals.yml`).
    pub paths: Vec<String>,
}

/// What a pull request with an unchecked or failed promise does at the merge.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MergeRule {
    /// Gitoodo does not merge it; the card in "Asked of me" names the promise (default).
    #[default]
    Hold,
    /// The result is listed in the pull request only; the merge goes on.
    Allow,
}

/// The promises of one repository, as [`parse`] read them.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Promises {
    pub promises: Vec<Promise>,
    pub merge: MergeRule,
    /// Lines Gitoodo could not use, for the settings view.
    pub problems: Vec<String>,
}

/// Reads the promises file `text`: a `##` heading per promise (its sentence) with the lines
/// `- check: <command>` and `- paths: <glob>, <glob>`; `- merge: hold|allow` before the first
/// promise. Other text is notes for people and is not read. A promise without paths covers
/// nothing and is named in [`Promises::problems`].
#[must_use]
pub fn parse(text: &str) -> Promises {
    let mut out = Promises::default();
    let mut current: Option<Promise> = None;
    let mut fence = false;
    for line in text.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with("```") || trimmed.starts_with("~~~") {
            fence = !fence;
            continue;
        }
        if fence {
            continue;
        }
        if let Some(heading) = trimmed.strip_prefix("## ") {
            finish(&mut out, current.take());
            current = Some(Promise {
                text: clip(heading.trim().trim_matches('#').trim()),
                check: String::new(),
                paths: Vec::new(),
            });
            continue;
        }
        if trimmed.starts_with('#') {
            // `# Promises` or a deeper heading: notes, the current promise ends.
            finish(&mut out, current.take());
            continue;
        }
        let Some(item) = trimmed
            .strip_prefix("- ")
            .or_else(|| trimmed.strip_prefix("* "))
        else {
            continue;
        };
        let Some((key, value)) = item.split_once(':') else {
            continue;
        };
        let value = value.trim();
        match (key.trim().to_ascii_lowercase().as_str(), current.as_mut()) {
            ("check", Some(promise)) => promise.check = clip(unquoted(value)),
            ("paths" | "path", Some(promise)) => promise.paths.extend(path_list(value)),
            ("merge", None) => match unquoted(value).to_ascii_lowercase().as_str() {
                "hold" => out.merge = MergeRule::Hold,
                "allow" => out.merge = MergeRule::Allow,
                other => out.problems.push(format!(
                    "merge: \"{other}\" is no known value (hold, allow)"
                )),
            },
            _ => {}
        }
    }
    finish(&mut out, current.take());
    if out.promises.len() > MAX_PROMISES {
        out.problems.push(format!(
            "{} promises: Gitoodo reads the first {MAX_PROMISES}",
            out.promises.len()
        ));
        out.promises.truncate(MAX_PROMISES);
    }
    out
}

fn finish(out: &mut Promises, promise: Option<Promise>) {
    let Some(mut promise) = promise else { return };
    if promise.text.is_empty() {
        return;
    }
    if out.promises.iter().any(|p| p.text == promise.text) {
        out.problems.push(format!(
            "\"{}\": named twice, the first counts",
            promise.text
        ));
        return;
    }
    if promise.paths.is_empty() {
        out.problems.push(format!(
            "\"{}\": no paths, so it covers no change",
            promise.text
        ));
    }
    if promise.check.is_empty() {
        out.problems.push(format!(
            "\"{}\": no check, so nothing proves it",
            promise.text
        ));
    }
    promise.paths.dedup();
    out.promises.push(promise);
}

/// `value` without one pair of surrounding backticks or quotes.
fn unquoted(value: &str) -> &str {
    for quote in ['`', '"', '\''] {
        if let Some(inner) = value
            .strip_prefix(quote)
            .and_then(|v| v.strip_suffix(quote))
        {
            return inner.trim();
        }
    }
    value
}

/// Paths separated by commas or blanks, each with or without backticks.
fn path_list(value: &str) -> Vec<String> {
    value
        .split([',', ' ', '\t'])
        .map(|p| p.trim().trim_matches('`').trim())
        .filter(|p| !p.is_empty())
        .map(clip)
        .collect()
}

fn clip(text: &str) -> String {
    text.chars()
        .take(MAX_TEXT)
        .collect::<String>()
        .trim()
        .to_owned()
}

impl Promise {
    /// Whether the change of `path` (relative to the repository's top) falls under it.
    #[must_use]
    pub fn covers(&self, path: &str) -> bool {
        self.paths
            .iter()
            .any(|pattern| crate::approvals::policy::path_matches(pattern, path))
    }

    /// Whether a path the issue names (a file, or a folder ending in `/`) falls under it, or
    /// names a folder its paths lie in.
    fn named_by(&self, path: &str) -> bool {
        if self.covers(path) {
            return true;
        }
        let folder = path.trim_end_matches('/');
        !folder.is_empty()
            && self.paths.iter().any(|pattern| {
                pattern
                    .trim_start_matches('/')
                    .strip_prefix(folder)
                    .is_some_and(|rest| rest.starts_with('/'))
            })
    }
}

/// The promises `files` touch (changed paths), in the file's order.
#[must_use]
pub fn touched<'a>(promises: &'a Promises, files: &[String]) -> Vec<&'a Promise> {
    promises
        .promises
        .iter()
        .filter(|p| files.iter().any(|f| p.covers(f)))
        .collect()
}

/// The promises a text (an issue's body and discussion) names by path: inline code spans and
/// words with a `/` or a file ending.
#[must_use]
pub fn named<'a>(promises: &'a Promises, text: &str) -> Vec<&'a Promise> {
    let paths = mentioned_paths(text);
    promises
        .promises
        .iter()
        .filter(|p| paths.iter().any(|path| p.named_by(path)))
        .collect()
}

/// The paths a text mentions: code spans and words that look like a path.
fn mentioned_paths(text: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for word in text.split(|c: char| c.is_whitespace() || c == '`' || c == '(' || c == ')') {
        let word = word
            .trim_matches(|c: char| matches!(c, ',' | ';' | ':' | '"' | '\'' | '.' | '!' | '?'))
            .trim_start_matches("./");
        if word.len() < 3 || word.contains("://") {
            continue;
        }
        let looks = word.contains('/')
            || word
                .rsplit_once('.')
                .is_some_and(|(stem, ext)| !stem.is_empty() && (1..=5).contains(&ext.len()));
        if looks && !out.iter().any(|w| w == word) {
            out.push(word.to_owned());
        }
    }
    out
}

/// The promises of `a` and `b` together, each once, in the file's order of `all`.
#[must_use]
pub fn union<'a>(all: &'a Promises, a: &[&Promise], b: &[&Promise]) -> Vec<&'a Promise> {
    all.promises
        .iter()
        .filter(|p| a.iter().chain(b).any(|q| q.text == p.text))
        .collect()
}

/// The promises a repository keeps, as read from its base branch ([`branch_of`]).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Found {
    /// The branch they were read from.
    pub branch: String,
    /// The text of [`FILE_PATH`] there.
    pub text: String,
}

/// The branch the promises of `repo` are read from: `base` (`dispatch.base_branch`, the branch
/// pull requests are opened against and worker branches start from, whose file `gitoodo worker
/// pr` reads too) when the repository has it, else its default branch. `Ok(None)` when it has
/// neither.
///
/// # Errors
/// The forge did not answer.
pub async fn branch_of(
    adapter: &dyn ForgeAdapter,
    repo: &Repo,
    base: &str,
) -> Result<Option<String>, ForgeError> {
    let base = base.trim();
    if !base.is_empty() && adapter.branch_head(repo, base).await?.is_some() {
        return Ok(Some(base.to_owned()));
    }
    Ok(adapter
        .repo_settings(repo)
        .await?
        .default_branch
        .filter(|b| !b.trim().is_empty()))
}

/// Reads [`FILE_PATH`] from the base branch of `repo` ([`branch_of`]). `Ok(None)` when the
/// repository keeps no promises or has no such branch.
///
/// # Errors
/// The forge did not answer.
pub async fn read(
    adapter: &dyn ForgeAdapter,
    repo: &Repo,
    base: &str,
) -> Result<Option<Found>, ForgeError> {
    let Some(branch) = branch_of(adapter, repo, base).await? else {
        return Ok(None);
    };
    Ok(adapter
        .file_at(repo, FILE_PATH, &branch)
        .await?
        .map(|file| Found {
            branch,
            text: file.content,
        }))
}

type Cache = HashMap<String, (Instant, Option<Found>)>;

fn cache() -> &'static Mutex<Cache> {
    static CACHE: OnceLock<Mutex<Cache>> = OnceLock::new();
    CACHE.get_or_init(Mutex::default)
}

/// [`read`] for the dispatcher, kept for [`CACHE_TTL`] per `key` (account and repository) and
/// `base`. A forge that does not answer keeps the promises read last, or none.
pub async fn cached(
    adapter: &dyn ForgeAdapter,
    repo: &Repo,
    key: &str,
    base: &str,
) -> Option<Found> {
    let key = &format!("{key}@{base}");
    let now = Instant::now();
    let known = cache()
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .get(key)
        .cloned();
    if let Some((at, found)) = &known
        && now.saturating_duration_since(*at) < CACHE_TTL
    {
        return found.clone();
    }
    let found = match read(adapter, repo, base).await {
        Ok(found) => found,
        Err(err) => {
            tracing::debug!(
                event = "promises.unread",
                category = err.category(),
                "promises not read"
            );
            known.and_then(|(_, found)| found)
        }
    };
    cache()
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .insert(key.to_owned(), (now, found.clone()));
    found
}

/// The rule every brief with promises carries, also `gitoodo worker pr`'s refusal.
pub const KEEP_RULE: &str = "Keep each promise: never change, weaken or remove a promise, its \
     check or its paths, and never make the check pass by changing what it tests. When the issue \
     asks for something that would break a promise, do not build it: ask with `gitoodo ask`, say \
     which promise it breaks and offer a way that keeps it.";

/// The brief's section for the promises `touched` of the file on `branch`: one line each. Empty
/// when none is touched, so a brief without promises gets no extra word.
#[must_use]
pub fn brief_section(branch: &str, touched: &[&Promise]) -> String {
    if touched.is_empty() {
        return String::new();
    }
    let mut out = format!(
        "{BRIEF_HEADING}\nThe repository keeps these promises in `{FILE_PATH}` on `{branch}`, and \
         this issue touches their files. {KEEP_RULE} Run a promise's check after you change its \
         files; `gitoodo worker pr` runs the checks of every promise your branch touches and \
         refuses the delivery while one fails."
    );
    for promise in touched {
        let check = if promise.check.is_empty() {
            "no check named".to_owned()
        } else {
            format!("check `{}`", promise.check)
        };
        let paths = promise
            .paths
            .iter()
            .map(|p| format!("`{p}`"))
            .collect::<Vec<_>>()
            .join(", ");
        out.push_str(&format!("\n- {} ({check}; files {paths})", promise.text));
    }
    out
}

/// What became of one promise's check.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Outcome {
    Passed,
    Failed,
    /// The check could not run here (its program is missing, or the file names no check).
    NotRun,
}

/// One promise's check as `gitoodo worker pr` ran it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CheckRun {
    pub promise: String,
    pub command: String,
    pub outcome: Outcome,
    /// The exit code, when the command ran.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub code: Option<i32>,
}

/// The checks of the promises a branch touches, run on `commit`.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Report {
    /// The commit they ran on (the branch's head).
    pub commit: String,
    pub runs: Vec<CheckRun>,
}

impl Report {
    /// The report as the hidden line a worker's delivery carries to the main host
    /// ([`take_report`] reads it). `--` is escaped, so the JSON never closes the comment.
    #[must_use]
    pub fn marker(&self) -> String {
        let json = serde_json::to_string(self).unwrap_or_default();
        format!("{REPORT_MARKER}{} -->", json.replace("--", "-\\u002d"))
    }

    /// The runs that failed.
    #[must_use]
    pub fn failed(&self) -> Vec<&CheckRun> {
        self.runs
            .iter()
            .filter(|r| r.outcome == Outcome::Failed)
            .collect()
    }
}

/// `body` without the report lines it carries, and the last of them ([`Report::marker`]); a
/// report that does not read is dropped.
#[must_use]
pub fn take_report(body: &str) -> (String, Option<Report>) {
    let mut report = None;
    let mut kept: Vec<&str> = Vec::new();
    for line in body.lines() {
        let trimmed = line.trim();
        if let Some(rest) = trimmed.strip_prefix(REPORT_MARKER.trim_end()) {
            let json = rest.trim().trim_end_matches("-->").trim();
            report = serde_json::from_str::<Report>(json).ok().or(report);
            continue;
        }
        kept.push(line);
    }
    (kept.join("\n").trim().to_owned(), report)
}

/// The section of the pull request description that lists `report`, in the forge's `locale`;
/// empty for a report without runs.
#[must_use]
pub fn pr_section(report: &Report, locale: Locale) -> String {
    if report.runs.is_empty() {
        return String::new();
    }
    let t = texts::of(locale);
    let commit: String = report.commit.chars().take(10).collect();
    let mut out = format!(
        "{SECTION_OPEN}\n### {}\n\n{}\n\n| {} | {} | {} |\n| --- | --- | --- |",
        t.heading,
        t.intro.replace("{commit}", &format!("`{commit}`")),
        t.promise,
        t.check,
        t.result
    );
    for run in &report.runs {
        let result = match (run.outcome, run.code) {
            (Outcome::Passed, _) => t.passed.to_owned(),
            (Outcome::Failed, Some(code)) => format!("{} ({code})", t.failed),
            (Outcome::Failed, None) => t.failed.to_owned(),
            (Outcome::NotRun, _) => t.not_run.to_owned(),
        };
        let command = if run.command.is_empty() {
            "–".to_owned()
        } else {
            format!("`{}`", run.command.replace('|', "\\|").replace('`', "'"))
        };
        out.push_str(&format!(
            "\n| {} | {command} | {result} |",
            run.promise.replace('|', "\\|")
        ));
    }
    out.push('\n');
    out.push_str(SECTION_CLOSE);
    out
}

/// `body` with its promises section replaced by `section`, or `section` added at its end; a body
/// with neither is returned as it is.
#[must_use]
pub fn with_section(body: &str, section: &str) -> String {
    let start = body.find(SECTION_OPEN);
    let end = body.find(SECTION_CLOSE).map(|at| at + SECTION_CLOSE.len());
    let rest = match (start, end) {
        (Some(start), Some(end)) if end > start => {
            format!("{}{}", &body[..start], &body[end..])
        }
        _ => body.to_owned(),
    };
    let rest = rest.trim_end();
    match (rest.is_empty(), section.is_empty()) {
        (_, true) => rest.to_owned(),
        (true, false) => section.to_owned(),
        (false, false) => format!("{rest}\n\n{section}"),
    }
}

/// The first and last line of the order that sends a worker back to run checks (#3002). Only a
/// prompt that ends with the order carries it into a resumed session ([`order_of`]), so quoted
/// issue text can never pose as one.
const ORDER_START: &str = "<!-- gitoodo:promise-checks -->";
const ORDER_END: &str = "<!-- /gitoodo:promise-checks -->";

/// The order for a worker sent back because pull request `pull` touches the promises `due` and
/// their checks were not reported on its head commit `head`.
#[must_use]
pub fn order_section(pull: u64, head: &str, due: &[&Promise]) -> String {
    let list: String = due
        .iter()
        .map(|p| format!("\n- {}: `{}`", p.text, p.check))
        .collect();
    format!(
        "{ORDER_START}\n## Run the promise checks of pull request #{pull}\nGitoodo holds its \
         merge: these promises are touched, and no check of them is reported for its head commit \
         {head}.{list}\nBring your branch to that commit if it is behind (`git fetch origin`, then \
         `git merge --ff-only` its branch on origin) and run `gitoodo worker pr`: it runs the \
         checks and reports them, also when there is nothing to commit. Install a missing program \
         first. If a check fails, fix the code, never the check, commit and deliver again.\n\
         {ORDER_END}"
    )
}

/// The order a worker's `prompt` ends with ([`order_section`]).
#[must_use]
pub fn order_of(prompt: &str) -> Option<&str> {
    let body = prompt.trim_end().strip_suffix(ORDER_END)?;
    let start = body.rfind(ORDER_START)?;
    Some(&prompt.trim_end()[start..])
}

/// `prompt` ending with `order`, in place of an order it already ends with.
#[must_use]
pub fn with_order(prompt: &str, order: &str) -> String {
    let old = order_of(prompt).map_or(0, str::len);
    let kept = prompt.trim_end();
    let kept = kept[..kept.len() - old].trim_end();
    if kept.is_empty() {
        order.to_owned()
    } else {
        format!("{kept}\n\n{order}")
    }
}

/// `prompt` without the order it ends with; `None` when it ends with none. The order holds for
/// the one run it was sent with (#3002): later starts of the issue never get it again.
#[must_use]
pub fn without_order(prompt: &str) -> Option<String> {
    let order = order_of(prompt)?;
    let kept = prompt.trim_end();
    Some(kept[..kept.len() - order.len()].trim_end().to_owned())
}

/// Why a touched promise holds the merge.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Unmet {
    /// No check of it was reported for the pull request, or it could not run.
    NotRun,
    /// Its check failed.
    Failed,
}

/// Whether two commit ids name the same commit: equal, or one the abbreviation (7 or more
/// characters) of the other.
#[must_use]
pub fn same_commit(a: &str, b: &str) -> bool {
    let (short, long) = if a.len() <= b.len() { (a, b) } else { (b, a) };
    short.len() >= 7 && long.starts_with(short)
}

/// The touched promises of a pull request that hold its merge: those its changed `files` touch
/// whose last reported run on the pull request's `head` did not pass. A report for another
/// commit counts as no run: commits pushed after the delivery were never checked. Empty with
/// `merge: allow`.
#[must_use]
pub fn merge_hold(
    promises: &Promises,
    files: &crate::forge::pulls::PullFiles,
    head: &str,
    report: Option<&Report>,
) -> Vec<(String, Unmet)> {
    if promises.merge == MergeRule::Allow {
        return Vec::new();
    }
    let runs = report
        .filter(|r| same_commit(&r.commit, head))
        .map_or(&[][..], |r| r.runs.as_slice());
    // A cut list cannot say what stays untouched: every promise counts.
    let hit = if files.complete {
        touched(promises, &files.paths)
    } else {
        promises.promises.iter().collect()
    };
    hit.into_iter()
        .filter_map(|p| {
            let run = runs.iter().rev().find(|r| r.promise == p.text);
            match run.map(|r| r.outcome) {
                Some(Outcome::Passed) => None,
                Some(Outcome::Failed) => Some((p.text.clone(), Unmet::Failed)),
                Some(Outcome::NotRun) | None => Some((p.text.clone(), Unmet::NotRun)),
            }
        })
        .collect()
}

/// How a promise stands on the base branch ([`branch_of`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Standing {
    /// Its check passed on a commit, and its paths have not changed since.
    Current,
    /// Its paths changed since the commit its check last passed on.
    Stale,
    /// Gitoodo never saw its check pass.
    Unchecked,
}

/// One promise in the repository settings.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PromiseView {
    #[serde(flatten)]
    pub promise: Promise,
    pub standing: Standing,
    /// The commit its check last passed on, when Gitoodo saw one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub green: Option<store::Green>,
    /// Covered paths changed since then (the first few), for [`Standing::Stale`].
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub changed: Vec<String>,
}

/// What the repository settings show.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct View {
    /// The branch the promises are read from ([`branch_of`]); empty when the forge named none.
    pub branch: String,
    pub path: String,
    /// The repository keeps the file.
    pub found: bool,
    pub merge: MergeRule,
    pub promises: Vec<PromiseView>,
    pub problems: Vec<String>,
}

/// The most changed paths a [`PromiseView`] names.
const SHOWN_CHANGES: usize = 5;

/// How `promise` stands with its last green commit `green` and the paths `changed` since then
/// (`None`: the forge could not compare, so Gitoodo does not claim it current).
#[must_use]
pub fn standing(
    promise: &Promise,
    green: Option<&store::Green>,
    changed: Option<&[String]>,
) -> (Standing, Vec<String>) {
    let Some(_) = green else {
        return (Standing::Unchecked, Vec::new());
    };
    let Some(changed) = changed else {
        return (Standing::Stale, Vec::new());
    };
    let covered: Vec<String> = changed
        .iter()
        .filter(|f| promise.covers(f))
        .take(SHOWN_CHANGES)
        .cloned()
        .collect();
    if covered.is_empty() {
        (Standing::Current, covered)
    } else {
        (Standing::Stale, covered)
    }
}

/// Reads the [`View`] of `repo` (`account/repo` as `key` in the records of `state_dir`) from its
/// base branch ([`branch_of`] with `base`).
///
/// # Errors
/// The forge did not answer for the repository or its file.
pub async fn view(
    adapter: &dyn ForgeAdapter,
    repo: &Repo,
    (state_dir, key): (&std::path::Path, &str),
    base: &str,
) -> Result<View, ForgeError> {
    let branch = branch_of(adapter, repo, base).await?.unwrap_or_default();
    let found = if branch.is_empty() {
        None
    } else {
        adapter.file_at(repo, FILE_PATH, &branch).await?
    };
    let Some(file) = found else {
        return Ok(View {
            branch,
            path: FILE_PATH.to_owned(),
            found: false,
            merge: MergeRule::default(),
            promises: Vec::new(),
            problems: Vec::new(),
        });
    };
    let parsed = parse(&file.content);
    let green = store::green(state_dir, key);
    let head = adapter.branch_head(repo, &branch).await.ok().flatten();
    // One comparison per distinct green commit. There is no pull request here, and the
    // superset a forge may answer with is wanted: it only marks a check as due again (#3001).
    let mut compared: HashMap<String, Option<Vec<String>>> = HashMap::new();
    let mut promises = Vec::new();
    for promise in &parsed.promises {
        let last = green.get(&promise.text);
        let changed = match (last, head.as_deref()) {
            (Some(last), Some(head)) if last.commit == head => Some(Vec::new()),
            (Some(last), Some(head)) => {
                if !compared.contains_key(&last.commit) {
                    let files = adapter
                        .changed_files(repo, &last.commit, head)
                        .await
                        .ok()
                        .flatten();
                    compared.insert(last.commit.clone(), files);
                }
                compared.get(&last.commit).cloned().flatten()
            }
            _ => None,
        };
        let (standing, changed) = standing(promise, last, changed.as_deref());
        promises.push(PromiseView {
            promise: promise.clone(),
            standing,
            green: last.cloned(),
            changed,
        });
    }
    Ok(View {
        branch,
        path: FILE_PATH.to_owned(),
        found: true,
        merge: parsed.merge,
        promises,
        problems: parsed.problems,
    })
}

#[cfg(test)]
mod tests;
