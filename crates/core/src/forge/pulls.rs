//! Forge-neutral pieces of the pull-request status: which issues a description closes and how
//! each forge's check and merge fields map onto [`ChecksState`] and [`Mergeable`].

use crate::model::{ChecksState, FailedCheck, Mergeable};

/// The size fields of one pull request (Forgejo/Gitea and GitHub name them alike, #1880).
#[derive(Debug, Default, serde::Deserialize)]
pub struct PullDiffDto {
    #[serde(default)]
    changed_files: Option<u64>,
    #[serde(default)]
    additions: Option<u64>,
    #[serde(default)]
    deletions: Option<u64>,
}

/// One entry of a pull request's file list: Forgejo/Gitea and GitHub name `filename`, GitLab
/// `new_path`; a rename also names the old path.
#[derive(Debug, Default, serde::Deserialize)]
pub struct PullFileDto {
    #[serde(default, alias = "new_path")]
    filename: Option<String>,
    #[serde(default, alias = "old_path")]
    previous_filename: Option<String>,
}

/// The net change of a pull request ([`super::ForgeAdapter::pull_files`]).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PullFiles {
    pub paths: Vec<String>,
    /// `false` when the forge cut the list: files are missing from `paths`.
    pub complete: bool,
}

impl PullFiles {
    /// The list of `entries`; `total` is the file count the forge gives for the pull request,
    /// `cap` the most entries it ever lists.
    #[must_use]
    pub fn read(entries: Vec<PullFileDto>, total: Option<u64>, cap: Option<usize>) -> Self {
        let listed = entries.len();
        let complete = total.map_or_else(
            || cap.is_none_or(|cap| listed < cap),
            |total| listed as u64 >= total,
        );
        let paths: std::collections::BTreeSet<String> = entries
            .into_iter()
            .flat_map(|e| [e.filename, e.previous_filename])
            .flatten()
            .filter(|p| !p.is_empty())
            .collect();
        Self {
            paths: paths.into_iter().collect(),
            complete,
        }
    }
}

impl PullDiffDto {
    /// The file count as the forge gives it, to tell a cut file list.
    #[must_use]
    pub fn listed_files(&self) -> Option<u64> {
        self.changed_files
    }

    /// The changed files; `None` when the forge left them out, or when it says no file changed
    /// but counts changed lines (the two disagree, so "nothing" is not trusted).
    #[must_use]
    pub fn changed_files(&self) -> Option<u64> {
        let files = self.changed_files?;
        let lines = self.additions.unwrap_or(0) + self.deletions.unwrap_or(0);
        (files > 0 || lines == 0).then_some(files)
    }
}

/// Words that link a pull request to the issue it closes (GitHub, Gitea/Forgejo and GitLab
/// share these, case-insensitive).
const CLOSING_WORDS: [&str; 9] = [
    "close", "closes", "closed", "fix", "fixes", "fixed", "resolve", "resolves", "resolved",
];

/// Issue numbers of the same repo that `body` closes (`Closes #12`, `fixes: #3`), ascending and
/// without duplicates. References to other repos (`owner/repo#4`) are ignored.
#[must_use]
pub fn closing_refs(body: &str) -> Vec<u64> {
    let mut refs = Vec::new();
    let mut after_keyword = false;
    for word in body.split_whitespace() {
        let word = word.trim_matches(|c: char| matches!(c, '*' | '_' | '(' | ')' | '[' | ']'));
        if after_keyword && let Some(number) = same_repo_ref(word) {
            refs.push(number);
            after_keyword = false;
            continue;
        }
        let bare = word.trim_end_matches(':').to_ascii_lowercase();
        after_keyword = CLOSING_WORDS.contains(&bare.as_str());
    }
    refs.sort_unstable();
    refs.dedup();
    refs
}

/// `#12`, `#12.` or `#12,` → 12.
fn same_repo_ref(word: &str) -> Option<u64> {
    let digits = word.strip_prefix('#')?;
    let end = digits
        .find(|c: char| !c.is_ascii_digit())
        .unwrap_or(digits.len());
    let (number, rest) = digits.split_at(end);
    if !rest.chars().all(|c| c.is_ascii_punctuation()) {
        return None;
    }
    number.parse().ok().filter(|n| *n > 0)
}

/// Title prefixes Forgejo and Gitea read as a draft (their default `WORK_IN_PROGRESS_PREFIXES`),
/// for versions whose API has no `draft` field yet.
const WIP_PREFIXES: [&str; 2] = ["wip:", "[wip]"];

/// The title marks a draft on Forgejo/Gitea (`WIP: …`, `[WIP] …`, any case).
#[must_use]
pub fn wip_title(title: &str) -> bool {
    let start = title.trim_start().to_ascii_lowercase();
    WIP_PREFIXES.iter().any(|p| start.starts_with(p))
}

/// The head of a pull request is not proven to live in its base repository: the forge named two
/// different repositories, or left one out (a deleted fork, an older payload). Unknown counts as a
/// fork, so a branch Gitoodo may not push to is never taken for its own.
#[must_use]
pub fn is_fork(head_repo: Option<u64>, base_repo: Option<u64>) -> bool {
    !matches!((head_repo, base_repo), (Some(head), Some(base)) if head == base && head != 0)
}

/// Forgejo/Gitea show a deleted account as their `Ghost` placeholder with the id `-1`; only
/// without an id does the reserved login tell it.
#[must_use]
pub fn gitea_deleted(id: Option<i64>, login: &str) -> bool {
    id.map_or_else(|| login.eq_ignore_ascii_case("ghost"), |id| id == -1)
}

/// The account id GitHub gives its `ghost` placeholder for deleted accounts.
const GITHUB_GHOST_ID: u64 = 10137;

/// GitHub shows a deleted account as `ghost` (id 10137); only without an id does the reserved
/// login tell it.
#[must_use]
pub fn github_deleted(id: Option<u64>, login: &str) -> bool {
    id.map_or_else(
        || login.eq_ignore_ascii_case("ghost"),
        |id| id == GITHUB_GHOST_ID,
    )
}

/// GitLab moves a deleted account's work to its "Ghost User" (username `ghost`, or `ghost1` and
/// on where the name was taken). The API gives it no marker of its own, so both must match.
#[must_use]
pub fn gitlab_deleted(username: &str, name: Option<&str>) -> bool {
    let rest = username.strip_prefix("ghost").unwrap_or("-");
    name == Some("Ghost User") && rest.chars().all(|c| c.is_ascii_digit())
}

/// Who last added one of `labels` to an issue or pull request, from its label events in the
/// forge's (chronological) order: Forgejo/Gitea timeline entries `{"type":"label","body":"1"}`,
/// GitHub `labeled` events, GitLab `resource_label_events` with `"action":"add"`. `None` when
/// none of them names one (or the forge left the person out).
#[must_use]
pub fn label_adder(events: &[serde_json::Value], labels: &[String]) -> Option<String> {
    let wanted = |e: &serde_json::Value| {
        e["label"]["name"]
            .as_str()
            .is_some_and(|name| labels.iter().any(|l| l.eq_ignore_ascii_case(name)))
    };
    let text = |v: &serde_json::Value| v.as_str().filter(|s| !s.is_empty()).map(str::to_owned);
    events
        .iter()
        .filter(|e| wanted(e))
        .filter_map(|e| {
            if e["type"] == "label" && e["body"] == "1" {
                text(&e["user"]["login"])
            } else if e["event"] == "labeled" {
                text(&e["actor"]["login"])
            } else if e["action"] == "add" {
                text(&e["user"]["username"])
            } else {
                None
            }
        })
        .next_back()
}

/// When the commit in a forge's single-commit reply was made: the committer's date
/// (Forgejo/Gitea `git/commits/{sha}` and GitHub `commits/{sha}` under `commit.committer.date`,
/// GitLab `repository/commits/{sha}` as `committed_date`). `None` without a readable date.
#[must_use]
pub fn commit_date(commit: &serde_json::Value) -> Option<time::OffsetDateTime> {
    let date = commit["commit"]["committer"]["date"]
        .as_str()
        .or_else(|| commit["committed_date"].as_str())?;
    time::OffsetDateTime::parse(date, &time::format_description::well_known::Rfc3339).ok()
}

/// When the pull request in a forge's single pull request reply was opened (`created_at` on
/// every forge); `None` without a readable date.
#[must_use]
pub fn opened(pull: &serde_json::Value) -> Option<time::OffsetDateTime> {
    let date = pull["created_at"].as_str()?;
    time::OffsetDateTime::parse(date, &time::format_description::well_known::Rfc3339).ok()
}

/// The worse of two check results: failure beats pending beats success beats nothing.
#[must_use]
pub const fn worst(a: ChecksState, b: ChecksState) -> ChecksState {
    const fn rank(s: ChecksState) -> u8 {
        match s {
            ChecksState::None => 0,
            ChecksState::Success => 1,
            ChecksState::Pending => 2,
            ChecksState::Failure => 3,
        }
    }
    if rank(a) >= rank(b) { a } else { b }
}

/// Combined commit status (Gitea/Forgejo and GitHub `…/commits/{sha}/status`). Both report
/// `pending` for a commit without any status, so `total` decides that case.
#[must_use]
pub fn commit_status(state: &str, total: u64) -> ChecksState {
    if total == 0 {
        return ChecksState::None;
    }
    match state {
        "success" => ChecksState::Success,
        // Gitea's `warning` does not fail the gate, and neither does Forgejo's `skipped`: a job
        // its condition left out never reports again, so waiting on it would wait forever.
        "warning" | "skipped" => ChecksState::Success,
        "failure" | "error" => ChecksState::Failure,
        _ => ChecksState::Pending,
    }
}

/// One GitHub check run (`status`, `conclusion`).
#[must_use]
pub fn github_check_run(status: &str, conclusion: Option<&str>) -> ChecksState {
    if status != "completed" {
        return ChecksState::Pending;
    }
    match conclusion {
        Some("success" | "neutral" | "skipped") => ChecksState::Success,
        Some("failure" | "cancelled" | "timed_out" | "action_required" | "startup_failure") => {
            ChecksState::Failure
        }
        // `stale` or missing: GitHub will re-run it.
        _ => ChecksState::Pending,
    }
}

/// GitLab head pipeline status; no pipeline means no checks.
#[must_use]
pub fn gitlab_pipeline(status: Option<&str>) -> ChecksState {
    match status {
        None => ChecksState::None,
        Some("success" | "skipped") => ChecksState::Success,
        Some("failed" | "canceled" | "canceling") => ChecksState::Failure,
        Some("manual") => ChecksState::None,
        Some(_) => ChecksState::Pending,
    }
}

/// A failed check as the dashboard shows it. `description` is trimmed and dropped when blank;
/// `url` is resolved against `repo_url` (Forgejo Actions reports run links as paths) and dropped
/// unless it is http(s).
#[must_use]
pub fn failed_check(
    name: &str,
    description: Option<&str>,
    url: Option<&str>,
    repo_url: &str,
) -> FailedCheck {
    let description = description
        .map(str::trim)
        .filter(|d| !d.is_empty())
        .map(str::to_owned);
    let url = url
        .map(str::trim)
        .filter(|u| !u.is_empty())
        .and_then(|u| match url::Url::parse(u) {
            Ok(abs) => Some(abs),
            Err(url::ParseError::RelativeUrlWithoutBase) => {
                url::Url::parse(repo_url).ok()?.join(u).ok()
            }
            Err(_) => None,
        })
        .filter(|u| matches!(u.scheme(), "http" | "https") && u.host_str().is_some())
        .map(String::from);
    FailedCheck {
        name: name.trim().to_owned(),
        description,
        url,
    }
}

/// Gitea/Forgejo `mergeable`: `false` means conflicts with the base branch.
#[must_use]
pub const fn gitea_mergeable(mergeable: Option<bool>) -> Mergeable {
    match mergeable {
        Some(true) => Mergeable::Yes,
        Some(false) => Mergeable::Conflict,
        None => Mergeable::Unknown,
    }
}

/// GitHub `mergeable` (null while computing) and `mergeable_state`.
#[must_use]
pub fn github_mergeable(mergeable: Option<bool>, state: Option<&str>) -> Mergeable {
    match (mergeable, state) {
        (Some(false), _) | (_, Some("dirty")) => Mergeable::Conflict,
        (_, Some("blocked" | "behind" | "draft")) => Mergeable::Blocked,
        (Some(true), _) => Mergeable::Yes,
        (None, _) => Mergeable::Unknown,
    }
}

/// GitLab `detailed_merge_status` (15.6+), falling back to the older `merge_status`.
#[must_use]
pub fn gitlab_mergeable(detailed: Option<&str>, merge_status: Option<&str>) -> Mergeable {
    match detailed {
        Some("mergeable") => Mergeable::Yes,
        Some("conflict" | "broken_status" | "need_rebase") => Mergeable::Conflict,
        Some("checking" | "unchecked" | "preparing" | "approvals_syncing") => Mergeable::Unknown,
        Some(_) => Mergeable::Blocked,
        None => match merge_status {
            Some("can_be_merged") => Mergeable::Yes,
            Some("cannot_be_merged") => Mergeable::Conflict,
            _ => Mergeable::Unknown,
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_pull_file_list_names_both_rename_paths_and_says_when_it_is_cut() {
        let entries = |raw: &str| serde_json::from_str::<Vec<PullFileDto>>(raw).unwrap();
        let gitea = r#"[{"filename":"b","previous_filename":"a"},{"filename":"c"}]"#;
        let gitlab = r#"[{"new_path":"b","old_path":"a"},{"new_path":"c","old_path":"c"}]"#;
        for raw in [gitea, gitlab] {
            let read = PullFiles::read(entries(raw), Some(2), None);
            assert_eq!(read.paths, ["a", "b", "c"]);
            assert!(read.complete);
        }
        assert!(!PullFiles::read(entries(gitea), Some(3), None).complete);
        assert!(!PullFiles::read(entries(gitea), None, Some(2)).complete);
        assert!(PullFiles::read(entries(gitea), None, Some(3)).complete);
    }

    #[test]
    fn deleted_accounts_are_told_by_the_forges_placeholder() {
        assert!(gitea_deleted(Some(-1), "Ghost"));
        assert!(
            !gitea_deleted(Some(7), "ghost"),
            "a real id is a living account"
        );
        assert!(gitea_deleted(None, "Ghost"));
        assert!(github_deleted(Some(10137), "ghost"));
        assert!(!github_deleted(Some(42), "ghost"));
        assert!(gitlab_deleted("ghost", Some("Ghost User")));
        assert!(gitlab_deleted("ghost1", Some("Ghost User")));
        assert!(!gitlab_deleted("ghostwriter", Some("Ghost User")));
        assert!(!gitlab_deleted("ghost", Some("Casper")));
    }

    #[test]
    fn the_commit_date_is_read_from_every_forges_reply() {
        let gitea = serde_json::json!({"commit": {"committer": {"date": "2026-11-20T10:00:00Z"}}});
        let gitlab = serde_json::json!({"committed_date": "2026-11-20T11:00:00+01:00"});
        let at = time::macros::datetime!(2026-11-20 10:00 UTC);
        assert_eq!(commit_date(&gitea), Some(at));
        assert_eq!(commit_date(&gitlab), Some(at));
        assert_eq!(commit_date(&serde_json::json!({})), None);
        let pull = serde_json::json!({"created_at": "2026-11-20T10:00:00Z"});
        assert_eq!(opened(&pull), Some(at));
    }

    #[test]
    fn the_label_adder_is_the_last_person_who_added_a_care_label() {
        let events: Vec<serde_json::Value> = serde_json::from_value(serde_json::json!([
            {"type": "label", "body": "1", "label": {"name": "gitoodo"}, "user": {"login": "bot"}},
            {"type": "label", "body": "1", "label": {"name": "gitoodo:care"}, "user": {"login": "ann"}},
            {"type": "label", "body": "", "label": {"name": "gitoodo:care"}, "user": {"login": "bob"}},
            {"type": "comment", "user": {"login": "eve"}}
        ]))
        .unwrap();
        let care = ["gitoodo:care".to_owned()];
        assert_eq!(label_adder(&events, &care).as_deref(), Some("ann"));
        let github: Vec<serde_json::Value> = serde_json::from_value(serde_json::json!([
            {"event": "labeled", "label": {"name": "gitoodo:care"}, "actor": {"login": "ann"}},
            {"event": "labeled", "label": {"name": "gitoodo:care"}, "actor": {"login": "cy"}}
        ]))
        .unwrap();
        assert_eq!(label_adder(&github, &care).as_deref(), Some("cy"));
        let gitlab: Vec<serde_json::Value> = serde_json::from_value(serde_json::json!([
            {"action": "add", "label": {"name": "gitoodo:care"}, "user": {"username": "dee"}},
            {"action": "remove", "label": {"name": "gitoodo:care"}, "user": {"username": "x"}}
        ]))
        .unwrap();
        assert_eq!(label_adder(&gitlab, &care).as_deref(), Some("dee"));
        assert_eq!(label_adder(&events, &["other".to_owned()]), None);
    }

    /// #1880: "no file changed" only when the forge says so and counts no line either.
    #[test]
    fn the_changed_file_count_is_trusted_only_when_consistent() {
        let read = |json: &str| {
            serde_json::from_str::<PullDiffDto>(json)
                .unwrap()
                .changed_files()
        };
        // whispaste PR #2129: one empty commit.
        assert_eq!(
            read(r#"{"changed_files":0,"additions":0,"deletions":0,"title":"x"}"#),
            Some(0)
        );
        assert_eq!(
            read(r#"{"changed_files":3,"additions":10,"deletions":2}"#),
            Some(3)
        );
        assert_eq!(
            read(r#"{"changed_files":0,"additions":4,"deletions":0}"#),
            None
        );
        assert_eq!(read(r#"{"additions":0,"deletions":0}"#), None);
        assert_eq!(read(r#"{"changed_files":null}"#), None);
    }

    #[test]
    fn closing_refs_find_keyword_links_only() {
        assert_eq!(closing_refs("Closes #170"), [170]);
        assert_eq!(
            closing_refs("fixes: #3.\n\nAlso resolves #1, see #9"),
            [1, 3]
        );
        assert_eq!(closing_refs("**Closes** #4 and closes #4"), [4]);
        assert!(closing_refs("See #5, closes other/repo#6").is_empty());
        assert!(closing_refs("closes #0 closes #x12 closes #12a").is_empty());
        assert!(closing_refs("").is_empty());
    }

    #[test]
    fn worst_prefers_failure_then_pending() {
        use ChecksState::{Failure, None, Pending, Success};
        assert_eq!(worst(None, Success), Success);
        assert_eq!(worst(Success, Pending), Pending);
        assert_eq!(worst(Failure, Pending), Failure);
        assert_eq!(worst(None, None), None);
    }

    #[test]
    fn commit_status_maps_gitea_and_github_states() {
        assert_eq!(commit_status("pending", 0), ChecksState::None);
        assert_eq!(commit_status("", 0), ChecksState::None);
        assert_eq!(commit_status("pending", 2), ChecksState::Pending);
        assert_eq!(commit_status("success", 1), ChecksState::Success);
        assert_eq!(commit_status("warning", 1), ChecksState::Success);
        assert_eq!(commit_status("failure", 3), ChecksState::Failure);
        assert_eq!(commit_status("error", 1), ChecksState::Failure);
        // A Forgejo Actions job its `if:` left out (the PR's gate stays green beside it).
        assert_eq!(commit_status("skipped", 2), ChecksState::Success);
    }

    #[test]
    fn github_check_runs_map_status_and_conclusion() {
        assert_eq!(github_check_run("queued", None), ChecksState::Pending);
        assert_eq!(github_check_run("in_progress", None), ChecksState::Pending);
        assert_eq!(
            github_check_run("completed", Some("success")),
            ChecksState::Success
        );
        assert_eq!(
            github_check_run("completed", Some("skipped")),
            ChecksState::Success
        );
        assert_eq!(
            github_check_run("completed", Some("timed_out")),
            ChecksState::Failure
        );
        assert_eq!(
            github_check_run("completed", Some("stale")),
            ChecksState::Pending
        );
    }

    #[test]
    fn gitlab_pipeline_states() {
        assert_eq!(gitlab_pipeline(None), ChecksState::None);
        assert_eq!(gitlab_pipeline(Some("running")), ChecksState::Pending);
        assert_eq!(gitlab_pipeline(Some("created")), ChecksState::Pending);
        assert_eq!(gitlab_pipeline(Some("success")), ChecksState::Success);
        assert_eq!(gitlab_pipeline(Some("failed")), ChecksState::Failure);
        assert_eq!(gitlab_pipeline(Some("canceled")), ChecksState::Failure);
    }

    #[test]
    fn failed_check_cleans_text_and_resolves_links() {
        let repo = "https://git.example.org/o/r";
        let c = failed_check(
            " ci/test ",
            Some("  Failing after 2m "),
            Some("https://ci.example.org/run/7"),
            repo,
        );
        assert_eq!(c.name, "ci/test");
        assert_eq!(c.description.as_deref(), Some("Failing after 2m"));
        assert_eq!(c.url.as_deref(), Some("https://ci.example.org/run/7"));
        // Forgejo Actions: a path below the instance root.
        let c = failed_check("build", Some(""), Some("/o/r/actions/runs/3/jobs/0"), repo);
        assert_eq!(c.description, None);
        assert_eq!(
            c.url.as_deref(),
            Some("https://git.example.org/o/r/actions/runs/3/jobs/0")
        );
        // Nothing usable to open.
        assert_eq!(failed_check("x", None, Some(""), repo).url, None);
        assert_eq!(failed_check("x", None, None, repo).url, None);
        assert_eq!(
            failed_check("x", None, Some("javascript:alert(1)"), repo).url,
            None
        );
        assert_eq!(failed_check("x", None, Some("/run"), "not a url").url, None);
    }

    #[test]
    fn mergeability_per_forge() {
        assert_eq!(gitea_mergeable(Some(true)), Mergeable::Yes);
        assert_eq!(gitea_mergeable(Some(false)), Mergeable::Conflict);
        assert_eq!(gitea_mergeable(None), Mergeable::Unknown);

        assert_eq!(github_mergeable(Some(true), Some("clean")), Mergeable::Yes);
        assert_eq!(
            github_mergeable(Some(true), Some("unstable")),
            Mergeable::Yes
        );
        assert_eq!(
            github_mergeable(Some(true), Some("blocked")),
            Mergeable::Blocked
        );
        assert_eq!(
            github_mergeable(Some(false), Some("dirty")),
            Mergeable::Conflict
        );
        assert_eq!(github_mergeable(None, Some("unknown")), Mergeable::Unknown);

        assert_eq!(gitlab_mergeable(Some("mergeable"), None), Mergeable::Yes);
        assert_eq!(
            gitlab_mergeable(Some("conflict"), Some("cannot_be_merged")),
            Mergeable::Conflict
        );
        assert_eq!(
            gitlab_mergeable(Some("not_approved"), None),
            Mergeable::Blocked
        );
        assert_eq!(gitlab_mergeable(Some("checking"), None), Mergeable::Unknown);
        assert_eq!(
            gitlab_mergeable(None, Some("can_be_merged")),
            Mergeable::Yes
        );
    }
}
