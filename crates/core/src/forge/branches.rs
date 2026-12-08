//! Remote branches for the hygiene (#771): list the branches under a prefix, the head branches of
//! open pull/merge requests, and delete one branch. Same calls on Forgejo/Gitea, GitHub and
//! GitLab; the selection lives in [`crate::hygiene::remote`].

use super::ForgeError;
use super::http::{HttpClient, Reply};
use crate::model::{ForgeKind, Repo};
use reqwest::Method;
use serde_json::Value;

const PER_PAGE: usize = 50;
const MAX_PAGES: u32 = 20;
/// Pages of closed pull requests [`BranchAdmin::branch_pulls`] reads, newest first: a merged
/// pull request of a worktree that still lies around was updated recently.
const CLOSED_PAGES: u32 = 4;

/// Whether a pull request of [`BranchAdmin::branch_pulls`] is open or merged.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PullOpen {
    Open,
    Merged,
}

/// One open or merged pull/merge request with its head branch (#1543).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BranchPull {
    /// The head branch.
    pub branch: String,
    pub number: u64,
    /// As the API reported it ([`super::url::rewrite_origin`] before it is shown).
    pub url: String,
    pub state: PullOpen,
    /// The head commit, when the listing reports it.
    pub head: Option<String>,
    /// The branch it goes (or went) into.
    pub base: Option<String>,
}

/// Pages of closed pull requests [`BranchAdmin::fixing_pulls`] searches when the issue links none.
const FIX_FALLBACK_PAGES: u32 = 2;
/// Issues named in notes whose own links [`BranchAdmin::fixing_pulls`] follows.
const LINKED_ISSUES: usize = 3;
/// Linked pull requests [`BranchAdmin::fixing_pulls`] reads one by one.
const LINKED_PULLS: usize = 8;

/// At most this many pull requests of one issue reach a reply's context.
pub const FIX_PULLS: usize = 3;

/// A merged pull/merge request that fixed an issue (#2066 follow-up: what a reply tells the
/// reporter was done).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FixPull {
    pub number: u64,
    pub title: String,
    pub body: String,
    /// The head commit, when the listing reports it.
    pub head: Option<String>,
    /// The commit the change starts from, when the listing reports it (Forgejo/Gitea
    /// `merge_base`, GitHub `base.sha`).
    pub base: Option<String>,
}

/// The pull requests of `raw` (a closed listing) that fixed `issue`, see
/// [`BranchAdmin::fixing_pulls`].
#[must_use]
pub fn fixing(raw: &[Value], repo: &Repo, issue: u64, mentioned: &[u64]) -> Vec<FixPull> {
    let text = |v: &Value| v.as_str().unwrap_or_default().to_owned();
    let mut out: Vec<FixPull> = raw
        .iter()
        .filter_map(|p| {
            let pull = branch_pull(p, repo)?;
            if pull.state != PullOpen::Merged {
                return None;
            }
            let title = text(&p["title"]);
            let body = if p["description"].is_string() {
                text(&p["description"])
            } else {
                text(&p["body"])
            };
            let worker_branch = pull
                .branch
                .rsplit_once('/')
                .map(|(_, tail)| tail)
                .and_then(|tail| tail.split('-').next())
                .is_some_and(|n| n == issue.to_string());
            let fixes = names_issue(&title, issue)
                || names_issue(&body, issue)
                || worker_branch
                || mentioned.contains(&pull.number);
            fixes.then(|| FixPull {
                number: pull.number,
                title,
                body,
                head: pull.head,
                base: p["merge_base"]
                    .as_str()
                    .or_else(|| p["base"]["sha"].as_str())
                    .filter(|s| !s.is_empty())
                    .map(str::to_owned),
            })
        })
        .collect();
    out.sort_by_key(|p| std::cmp::Reverse(p.number));
    out.dedup_by_key(|p| p.number);
    out.truncate(FIX_PULLS);
    out
}

/// The number of a pull/merge request object (`iid` on GitLab).
fn pull_number(p: &Value) -> Option<u64> {
    p["iid"].as_u64().or_else(|| p["number"].as_u64())
}

/// The pull requests an issue timeline links: Forgejo/Gitea `pull_ref` and `comment_ref` events
/// whose `ref_issue` is a pull request, GitHub `cross-referenced` and `connected` events whose
/// `source.issue` is one. Each number once, in timeline order.
#[must_use]
pub fn timeline_pulls(events: &[Value]) -> Vec<u64> {
    let mut out = Vec::new();
    for e in events {
        let linked = match e["type"].as_str().or_else(|| e["event"].as_str()) {
            Some("pull_ref" | "comment_ref") => &e["ref_issue"],
            Some("cross-referenced" | "connected") => &e["source"]["issue"],
            _ => continue,
        };
        if linked["pull_request"].is_null() {
            continue;
        }
        if let Some(n) = linked["number"].as_u64()
            && !out.contains(&n)
        {
            out.push(n);
        }
    }
    out
}

/// Whether `text` names `#<issue>` (not a longer number).
#[must_use]
pub fn names_issue(text: &str, issue: u64) -> bool {
    let needle = format!("#{issue}");
    text.match_indices(&needle).any(|(at, _)| {
        !text[at + needle.len()..]
            .chars()
            .next()
            .is_some_and(|c| c.is_ascii_digit())
    })
}

/// One remote branch.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RemoteBranch {
    pub name: String,
    /// Unix seconds of the tip commit, when the listing reports it (GitHub does not).
    pub committed_at: Option<i64>,
}

pub(super) struct BranchAdmin<'a> {
    pub http: &'a HttpClient,
    pub kind: ForgeKind,
}

fn timestamp(value: &Value) -> Option<i64> {
    let text = value.as_str()?;
    time::OffsetDateTime::parse(text, &time::format_description::well_known::Rfc3339)
        .ok()
        .map(time::OffsetDateTime::unix_timestamp)
}

fn has_next(reply: &Reply, count: usize) -> bool {
    let header = reply
        .headers
        .get("x-next-page")
        .and_then(|v| v.to_str().ok())
        .map(|v| !v.is_empty());
    header
        .or_else(|| reply.link_has_next())
        .unwrap_or(count >= PER_PAGE)
}

impl BranchAdmin<'_> {
    fn api(
        &self,
        repo: &Repo,
        suffix: &[&str],
        query: &[(&str, String)],
    ) -> Result<url::Url, ForgeError> {
        let id = repo.forge_id.to_string();
        let mut parts: Vec<&str> = match self.kind {
            ForgeKind::GitLab => vec!["api", "v4", "projects", &id],
            ForgeKind::Gitea | ForgeKind::GitHub => {
                let (owner, name) = repo.full_name.split_once('/').ok_or(ForgeError::NotFound)?;
                let mut p = if self.kind == ForgeKind::Gitea {
                    vec!["api", "v1"]
                } else {
                    Vec::new()
                };
                p.extend(["repos", owner, name]);
                p
            }
        };
        parts.extend_from_slice(suffix);
        Ok(self.http.endpoint(&parts, query))
    }

    async fn pages(
        &self,
        repo: &Repo,
        suffix: &[&str],
        extra: &[(&str, String)],
    ) -> Result<Vec<Value>, ForgeError> {
        self.pages_up_to(repo, suffix, extra, MAX_PAGES).await
    }

    async fn pages_up_to(
        &self,
        repo: &Repo,
        suffix: &[&str],
        extra: &[(&str, String)],
        max: u32,
    ) -> Result<Vec<Value>, ForgeError> {
        let size = if self.kind == ForgeKind::Gitea {
            "limit"
        } else {
            "per_page"
        };
        let mut all = Vec::new();
        for page in 1..=max {
            let mut query = vec![(size, PER_PAGE.to_string()), ("page", page.to_string())];
            query.extend(extra.iter().cloned());
            let reply = self
                .http
                .send(Method::GET, self.api(repo, suffix, &query)?, None)
                .await?;
            let items: Vec<Value> = reply.json()?;
            let more = has_next(&reply, items.len());
            let empty = items.is_empty();
            all.extend(items);
            if !more || empty {
                break;
            }
        }
        Ok(all)
    }

    /// Branches whose name starts with `<prefix>/`.
    pub async fn list(&self, repo: &Repo, prefix: &str) -> Result<Vec<RemoteBranch>, ForgeError> {
        let start = format!("{prefix}/");
        let raw = match self.kind {
            ForgeKind::GitHub => {
                // `matching-refs` returns every match at once, without dates.
                let url = self.api(repo, &["git", "matching-refs", "heads", prefix], &[])?;
                let list: Vec<Value> = self.http.get_json(url).await?;
                return Ok(list
                    .iter()
                    .filter_map(|r| r["ref"].as_str()?.strip_prefix("refs/heads/"))
                    .filter(|n| n.starts_with(&start))
                    .map(|n| RemoteBranch {
                        name: n.to_owned(),
                        committed_at: None,
                    })
                    .collect());
            }
            ForgeKind::GitLab => {
                self.pages(
                    repo,
                    &["repository", "branches"],
                    &[("search", format!("^{start}"))],
                )
                .await?
            }
            ForgeKind::Gitea => self.pages(repo, &["branches"], &[]).await?,
        };
        Ok(raw
            .iter()
            .filter_map(|b| {
                let name = b["name"].as_str()?;
                name.starts_with(&start).then(|| RemoteBranch {
                    name: name.to_owned(),
                    committed_at: timestamp(&b["commit"]["timestamp"])
                        .or_else(|| timestamp(&b["commit"]["committed_date"])),
                })
            })
            .collect())
    }

    /// Head branches of the open pull/merge requests (from the repo itself).
    pub async fn open_heads(&self, repo: &Repo) -> Result<Vec<String>, ForgeError> {
        let raw = match self.kind {
            ForgeKind::GitLab => {
                self.pages(repo, &["merge_requests"], &[("state", "opened".into())])
                    .await?
            }
            ForgeKind::Gitea | ForgeKind::GitHub => {
                self.pages(repo, &["pulls"], &[("state", "open".into())])
                    .await?
            }
        };
        Ok(raw
            .iter()
            .filter_map(|p| {
                p["source_branch"]
                    .as_str()
                    .or_else(|| p["head"]["ref"].as_str())
                    .map(str::to_owned)
            })
            .collect())
    }

    /// The open pull requests and the recently merged ones with their head branches (#1543): every
    /// open one, and of the closed ones the [`CLOSED_PAGES`] most recently updated pages that
    /// were merged (closed without a merge are left out). Pulls from forks are left out: their
    /// branch is not the repository's.
    pub async fn branch_pulls(&self, repo: &Repo) -> Result<Vec<BranchPull>, ForgeError> {
        type Query<'q> = Vec<(&'q str, String)>;
        let (suffix, open, closed): (&[&str], Query<'_>, Query<'_>) = match self.kind {
            ForgeKind::GitLab => (
                &["merge_requests"],
                vec![("state", "opened".into())],
                vec![
                    ("state", "merged".into()),
                    ("order_by", "updated_at".into()),
                    ("sort", "desc".into()),
                ],
            ),
            ForgeKind::Gitea => (
                &["pulls"],
                vec![("state", "open".into())],
                vec![("state", "closed".into()), ("sort", "recentupdate".into())],
            ),
            ForgeKind::GitHub => (
                &["pulls"],
                vec![("state", "open".into())],
                vec![
                    ("state", "closed".into()),
                    ("sort", "updated".into()),
                    ("direction", "desc".into()),
                ],
            ),
        };
        let mut raw = self.pages(repo, suffix, &open).await?;
        raw.extend(
            self.pages_up_to(repo, suffix, &closed, CLOSED_PAGES)
                .await?,
        );
        let mut out: Vec<BranchPull> = raw.iter().filter_map(|p| branch_pull(p, repo)).collect();
        // A pull that changed state between the two listings shows up once.
        out.sort_by_key(|p| p.number);
        out.dedup_by_key(|p| p.number);
        Ok(out)
    }

    /// The merged pull requests that fixed issue `issue`, newest first, at most [`FIX_PULLS`].
    ///
    /// First the issue's own links, which cost one or two requests: the pull requests its
    /// timeline names (Forgejo/Gitea `pull_ref`/`comment_ref`, GitHub `cross-referenced`,
    /// GitLab `closed_by` and `related_merge_requests`) and the numbers in `mentioned` (pull
    /// requests the issue's notes point at), each read on its own. Only when none of them is a
    /// merged fix, the [`FIX_FALLBACK_PAGES`] most recently updated pages of closed pull requests
    /// are searched for one whose text names `#<issue>` or whose head branch is a worker branch
    /// of it (`<prefix>/<issue>-…`); that listing is slow on a large repository.
    ///
    /// # Errors
    /// The errors of the fallback listing; a failed link read only skips that link.
    pub async fn fixing_pulls(
        &self,
        repo: &Repo,
        issue: u64,
        mentioned: &[u64],
    ) -> Result<Vec<FixPull>, ForgeError> {
        let (mut raw, linked) = self.linked_pulls(repo, issue).await;
        let mut wanted: Vec<u64> = linked.iter().chain(mentioned).copied().collect();
        wanted.sort_unstable();
        wanted.dedup();
        let have: Vec<u64> = raw.iter().filter_map(pull_number).collect();
        // A number that is no pull request is an issue a note points at ("already covered by
        // #2121"): the pull requests its own timeline links count too.
        let mut issues = Vec::new();
        for number in wanted
            .iter()
            .filter(|n| !have.contains(n))
            .take(LINKED_PULLS)
        {
            match self.read_pull(repo, *number).await {
                Ok(pull) => raw.push(pull),
                Err(ForgeError::NotFound) if *number != issue => issues.push(*number),
                Err(_) => {}
            }
        }
        for linked_issue in issues.into_iter().take(LINKED_ISSUES) {
            let (more, numbers) = self.linked_pulls(repo, linked_issue).await;
            raw.extend(more);
            for number in numbers {
                if wanted.contains(&number) || wanted.len() >= LINKED_PULLS * 2 {
                    continue;
                }
                wanted.push(number);
                if let Ok(pull) = self.read_pull(repo, number).await {
                    raw.push(pull);
                }
            }
        }
        let mut known: Vec<u64> = raw.iter().filter_map(pull_number).collect();
        known.extend(&wanted);
        let found = fixing(&raw, repo, issue, &known);
        if !found.is_empty() {
            return Ok(found);
        }
        let (suffix, closed): (&[&str], Vec<(&str, String)>) = match self.kind {
            ForgeKind::GitLab => (
                &["merge_requests"],
                vec![
                    ("state", "merged".into()),
                    ("order_by", "updated_at".into()),
                    ("sort", "desc".into()),
                ],
            ),
            ForgeKind::Gitea => (
                &["pulls"],
                vec![("state", "closed".into()), ("sort", "recentupdate".into())],
            ),
            ForgeKind::GitHub => (
                &["pulls"],
                vec![
                    ("state", "closed".into()),
                    ("sort", "updated".into()),
                    ("direction", "desc".into()),
                ],
            ),
        };
        let raw = self
            .pages_up_to(repo, suffix, &closed, FIX_FALLBACK_PAGES)
            .await?;
        Ok(fixing(&raw, repo, issue, mentioned))
    }

    /// Pull/merge request `number` as the API reports it.
    async fn read_pull(&self, repo: &Repo, number: u64) -> Result<Value, ForgeError> {
        let n = number.to_string();
        let suffix: [&str; 2] = match self.kind {
            ForgeKind::GitLab => ["merge_requests", &n],
            ForgeKind::Gitea | ForgeKind::GitHub => ["pulls", &n],
        };
        let url = self.api(repo, &suffix, &[])?;
        self.http
            .send(Method::GET, url, None)
            .await?
            .json::<Value>()
    }

    /// What the timeline of issue `issue` links: full merge requests (GitLab lists them whole)
    /// and the numbers of pull requests to read one by one. Empty when the forge does not answer.
    async fn linked_pulls(&self, repo: &Repo, issue: u64) -> (Vec<Value>, Vec<u64>) {
        let number = issue.to_string();
        let get = |suffix: Vec<&str>| {
            let url = self.api(repo, &suffix, &[]);
            async move {
                let reply = self.http.send(Method::GET, url.ok()?, None).await.ok()?;
                reply.json::<Vec<Value>>().ok()
            }
        };
        match self.kind {
            ForgeKind::GitLab => {
                let mut raw = get(vec!["issues", &number, "closed_by"])
                    .await
                    .unwrap_or_default();
                raw.extend(
                    get(vec!["issues", &number, "related_merge_requests"])
                        .await
                        .unwrap_or_default(),
                );
                (raw, Vec::new())
            }
            ForgeKind::Gitea | ForgeKind::GitHub => {
                let events = get(vec!["issues", &number, "timeline"])
                    .await
                    .unwrap_or_default();
                (Vec::new(), timeline_pulls(&events))
            }
        }
    }

    /// Numbers of at most `limit` open pull requests into `base`, newest first, from one page of
    /// the listing (#942). GitHub filters by base itself; Forgejo/Gitea list every open pull, so
    /// the filter runs here. GitLab is not asked (empty).
    pub async fn open_into(
        &self,
        repo: &Repo,
        base: &str,
        limit: usize,
    ) -> Result<Vec<u64>, ForgeError> {
        let query: Vec<(&str, String)> = match self.kind {
            ForgeKind::GitLab => return Ok(Vec::new()),
            ForgeKind::Gitea => vec![("state", "open".into()), ("limit", PER_PAGE.to_string())],
            ForgeKind::GitHub => vec![
                ("state", "open".into()),
                ("base", base.to_owned()),
                ("sort", "created".into()),
                ("direction", "desc".into()),
                ("per_page", limit.to_string()),
            ],
        };
        let url = self.api(repo, &["pulls"], &query)?;
        let raw: Vec<Value> = self.http.get_json(url).await?;
        let mut numbers: Vec<u64> = raw
            .iter()
            .filter(|p| p["base"]["ref"].as_str() == Some(base))
            .filter_map(|p| p["number"].as_u64())
            .collect();
        numbers.sort_unstable_by(|a, b| b.cmp(a));
        numbers.truncate(limit);
        Ok(numbers)
    }

    /// Deletes `branch`. A branch that is gone already is fine.
    pub async fn delete(&self, repo: &Repo, branch: &str) -> Result<(), ForgeError> {
        let parts: Vec<&str> = branch.split('/').collect();
        let url = match self.kind {
            // GitLab takes the name as one encoded path segment.
            ForgeKind::GitLab => self.api(repo, &["repository", "branches", branch], &[])?,
            ForgeKind::Gitea => {
                let mut suffix = vec!["branches"];
                suffix.extend(&parts);
                self.api(repo, &suffix, &[])?
            }
            ForgeKind::GitHub => {
                let mut suffix = vec!["git", "refs", "heads"];
                suffix.extend(&parts);
                self.api(repo, &suffix, &[])?
            }
        };
        match self.http.send(Method::DELETE, url, None).await {
            Ok(_) | Err(ForgeError::NotFound) => Ok(()),
            // GitHub answers 422 "Reference does not exist" for a ref that is gone.
            Err(ForgeError::Rejected {
                status: 422,
                message,
            }) if message.contains("does not exist") => Ok(()),
            Err(err) => Err(err),
        }
    }
}

/// One pull request of a listing (Forgejo/Gitea, GitHub or GitLab) as [`BranchPull`]; `None`
/// for one closed without a merge, one from a fork, or one without number or branch.
fn branch_pull(p: &Value, repo: &Repo) -> Option<BranchPull> {
    let gitlab = p["iid"].is_u64();
    let number = if gitlab {
        p["iid"].as_u64()?
    } else {
        p["number"].as_u64()?
    };
    let state = match p["state"].as_str()? {
        "open" | "opened" => PullOpen::Open,
        "merged" => PullOpen::Merged,
        "closed" if p["merged"].as_bool() == Some(true) || p["merged_at"].is_string() => {
            PullOpen::Merged
        }
        _ => return None,
    };
    if gitlab {
        let source = p["source_project_id"].as_u64();
        let target = p["target_project_id"].as_u64();
        if source.is_some() && source != target {
            return None;
        }
    } else if let Some(from) = p["head"]["repo"]["full_name"].as_str()
        && !from.eq_ignore_ascii_case(&repo.full_name)
    {
        return None;
    }
    let text = |v: &Value| v.as_str().filter(|s| !s.is_empty()).map(str::to_owned);
    Some(BranchPull {
        branch: text(&p["source_branch"]).or_else(|| text(&p["head"]["ref"]))?,
        number,
        url: text(&p["html_url"])
            .or_else(|| text(&p["web_url"]))
            .unwrap_or_default(),
        state,
        head: text(&p["sha"]).or_else(|| text(&p["head"]["sha"])),
        base: text(&p["target_branch"]).or_else(|| text(&p["base"]["ref"])),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_timeline_names_the_linked_pull_requests() {
        let events: Vec<Value> = serde_json::from_value(serde_json::json!([
            {"type": "comment"},
            {"type": "pull_ref", "ref_issue": {"number": 2122, "pull_request": {"merged": true}}},
            {"type": "comment_ref", "ref_issue": {"number": 7, "pull_request": null}},
            {"type": "comment_ref", "ref_issue": {"number": 2122, "pull_request": {}}},
            {"event": "cross-referenced", "source": {"issue": {"number": 40, "pull_request": {}}}},
            {"event": "cross-referenced", "source": {"issue": {"number": 41}}},
            {"event": "connected", "source": {"issue": {"number": 42, "pull_request": {}}}}
        ]))
        .unwrap();
        assert_eq!(timeline_pulls(&events), vec![2122, 40, 42]);
    }

    fn repo_named(full_name: &str) -> Repo {
        Repo {
            full_name: full_name.to_owned(),
            owner: "me".to_owned(),
            forge_id: 1,
            html_url: String::new(),
            size_kb: None,
        }
    }

    #[test]
    fn fixing_pulls_are_the_merged_ones_that_name_the_issue() {
        let repo = repo_named("me/app");
        let pull = |n: u64, branch: &str, body: &str, merged: bool| {
            serde_json::json!({
                "number": n, "state": "closed", "merged": merged, "title": "t",
                "body": body, "head": {"ref": branch, "sha": format!("h{n}")},
                "base": {"ref": "dev", "sha": format!("b{n}")}, "merge_base": format!("m{n}")
            })
        };
        let raw = vec![
            pull(10, "gitoodo/7-fix", "", true),
            pull(11, "feat/x", "Closes #7", true),
            pull(12, "feat/y", "Closes #70", true),
            pull(13, "feat/z", "Closes #7", false),
            pull(14, "feat/w", "", true),
        ];
        let found = fixing(&raw, &repo, 7, &[14]);
        let numbers: Vec<u64> = found.iter().map(|p| p.number).collect();
        assert_eq!(numbers, vec![14, 11, 10]);
        assert_eq!(found[1].head.as_deref(), Some("h11"));
        assert_eq!(found[1].base.as_deref(), Some("m11"));
    }

    #[test]
    fn an_issue_is_named_only_with_its_whole_number() {
        assert!(names_issue("Closes #7", 7));
        assert!(names_issue("(#7).", 7));
        assert!(!names_issue("Closes #70", 7));
        assert!(!names_issue("7", 7));
    }

    #[test]
    fn timestamps_are_read() {
        assert_eq!(
            timestamp(&Value::from("2026-11-16T10:00:00Z")),
            Some(1_794_823_200)
        );
        assert_eq!(
            timestamp(&Value::from("2026-11-16T11:00:00+01:00")),
            Some(1_794_823_200)
        );
        assert_eq!(timestamp(&Value::Null), None);
    }
}
