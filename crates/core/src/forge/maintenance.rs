//! Forge-neutral repository maintenance used only by the daemon writer.

use super::ForgeError;
use super::http::{HttpClient, PAGE_LIMIT, Page, collect_pages};
use crate::metrics::IssueTimes;
use crate::metrics::loops::{ListingPage, ThreadHead};
use crate::model::{Comment, ForgeKind, Issue, Repo};
use reqwest::Method;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use time::OffsetDateTime;

#[derive(Debug, Clone)]
pub struct ManagedIssue {
    pub issue: Issue,
    pub milestone: Option<u64>,
    /// Title of that milestone, as the forge reported it (#569).
    pub milestone_title: Option<String>,
    pub created_at: OffsetDateTime,
    /// When a closed issue was closed, where the forge says so (the release forecast's
    /// throughput, #2671); `None` for open issues.
    pub closed_at: Option<OffsetDateTime>,
    /// The forge's own issue type where it has one (#1142): GitHub's organisation issue types
    /// (`Bug`, `Feature`, …) and GitLab's `issue`, `incident`, `task`, `test_case`; `None` on
    /// Forgejo/Gitea, which has none, and for issues without a type.
    pub issue_type: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LabelSpec {
    pub name: String,
    pub color: String,
    pub description: String,
}

#[derive(Debug, Clone)]
pub struct RepoLabel {
    pub id: u64,
    pub spec: LabelSpec,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Milestone {
    /// API identifier: GitHub uses `number`, Gitea and GitLab use `id`.
    pub id: u64,
    pub title: String,
    pub open: bool,
    /// Due date as `YYYY-MM-DD` (GitHub and Gitea `due_on`, GitLab `due_date`), when set.
    pub due: Option<String>,
    /// The milestone's description; empty when it has none.
    pub description: String,
    /// GitLab only: the group a group milestone belongs to (read through the project with
    /// `include_ancestors`). Such a milestone can be assigned to issues but not edited or closed
    /// through the project (#1140).
    pub group_id: Option<u64>,
}

/// Text of the refusal to edit or close a GitLab group milestone through a project (#1140).
pub const GROUP_MILESTONE: &str = "this milestone belongs to a GitLab group, not to the project: \
     close or edit it in the group's milestones on GitLab (it is shared by every project of the \
     group), or create a project milestone for this repository's release";

pub(super) struct Maintenance<'a> {
    pub http: &'a HttpClient,
    pub kind: ForgeKind,
}

impl Maintenance<'_> {
    fn url(
        &self,
        repo: &Repo,
        suffix: &[&str],
        query: &[(&str, String)],
    ) -> Result<url::Url, ForgeError> {
        let id = repo.forge_id.to_string();
        let mut parts = match self.kind {
            ForgeKind::GitLab => vec!["api", "v4", "projects", &id],
            kind => {
                let (owner, name) = repo.full_name.split_once('/').ok_or(ForgeError::NotFound)?;
                if kind == ForgeKind::Gitea {
                    vec!["api", "v1", "repos", owner, name]
                } else {
                    vec!["repos", owner, name]
                }
            }
        };
        parts.extend_from_slice(suffix);
        Ok(self.http.endpoint(&parts, query))
    }

    pub async fn list(&self, repo: &Repo, resource: &str) -> Result<Vec<Value>, ForgeError> {
        self.list_with(repo, resource, &[]).await
    }

    /// [`Self::list`] with further filters, e.g. the issues of one milestone.
    pub async fn list_with(
        &self,
        repo: &Repo,
        resource: &str,
        extra: &[(&'static str, String)],
    ) -> Result<Vec<Value>, ForgeError> {
        collect_pages(|page| async move {
            let size = if self.kind == ForgeKind::Gitea {
                "limit"
            } else {
                "per_page"
            };
            let mut query = vec![(size, PAGE_LIMIT.to_string()), ("page", page.to_string())];
            if resource != "labels" && !(self.kind == ForgeKind::GitLab && resource == "milestones")
            {
                query.push(("state", "all".into()));
            }
            if self.kind == ForgeKind::GitLab && resource == "labels" {
                query.push(("include_ancestor_groups", "false".into()));
            }
            if self.kind == ForgeKind::GitLab && resource == "milestones" {
                query.push(("include_ancestors", "true".into()));
            }
            if resource == "issues" {
                if self.kind == ForgeKind::Gitea {
                    query.push(("type", "issues".into()));
                }
                if self.kind == ForgeKind::GitLab {
                    query.push(("scope", "all".into()));
                }
            }
            query.extend(extra.iter().cloned());
            let reply = self
                .http
                .send(Method::GET, self.url(repo, &[resource], &query)?, None)
                .await?;
            let next = reply
                .headers
                .get("x-next-page")
                .and_then(|v| v.to_str().ok())
                .map(|v| !v.is_empty());
            Ok(Page {
                has_next: next.or_else(|| reply.link_has_next()),
                items: reply.json()?,
            })
        })
        .await
    }

    /// How many issues (no pulls, open and closed) `repo` has, from the forge's
    /// `X-Total-Count`, and the forge's time of the answer (`Date`); either `None` when the
    /// forge sends none. Forgejo and Gitea only.
    ///
    /// # Errors
    /// Any [`ForgeError`] of the request.
    pub async fn issue_total(
        &self,
        repo: &Repo,
    ) -> Result<(Option<u64>, Option<OffsetDateTime>), ForgeError> {
        let query = [
            ("state", "all".to_owned()),
            ("type", "issues".to_owned()),
            ("limit", "1".to_owned()),
        ];
        let url = self.url(repo, &["issues"], &query)?;
        let reply = self.http.send(Method::GET, url, None).await?;
        let date = reply
            .headers
            .get("date")
            .and_then(|v| v.to_str().ok())
            .and_then(|v| httpdate::parse_http_date(v).ok())
            .map(OffsetDateTime::from);
        Ok((reply.header_u64("x-total-count"), date))
    }

    /// Issues (no pulls) closed and last touched at or after `since`, with their open and close
    /// times. `since` filters on the update time, which a close always bumps, so no closed issue
    /// of the window is missed; older ones are left to [`crate::metrics::derive`] to drop.
    pub async fn closed_issue_times(
        &self,
        repo: &Repo,
        since: OffsetDateTime,
    ) -> Result<Vec<IssueTimes>, ForgeError> {
        let since = since
            .format(&time::format_description::well_known::Rfc3339)
            .map_err(|_| invalid())?;
        let raw: Vec<Value> = collect_pages(|page| {
            let since = since.clone();
            async move {
                let size = if self.kind == ForgeKind::Gitea {
                    "limit"
                } else {
                    "per_page"
                };
                let mut query = vec![
                    (size, PAGE_LIMIT.to_string()),
                    ("page", page.to_string()),
                    ("state", "closed".into()),
                ];
                match self.kind {
                    ForgeKind::GitLab => {
                        query.push(("scope", "all".into()));
                        query.push(("updated_after", since));
                    }
                    ForgeKind::Gitea => {
                        query.push(("type", "issues".into()));
                        query.push(("since", since));
                    }
                    ForgeKind::GitHub => query.push(("since", since)),
                }
                let reply = self
                    .http
                    .send(Method::GET, self.url(repo, &["issues"], &query)?, None)
                    .await?;
                let next = reply
                    .headers
                    .get("x-next-page")
                    .and_then(|v| v.to_str().ok())
                    .map(|v| !v.is_empty());
                Ok(Page {
                    has_next: next.or_else(|| reply.link_has_next()),
                    items: reply.json()?,
                })
            }
        })
        .await?;
        Ok(raw.iter().filter_map(issue_times).collect())
    }

    /// Issues and pull requests in any state touched at or after `since`, for the loop metrics
    /// (#702). GitHub and Gitea list pulls among the issues; GitLab needs both resources.
    pub async fn recent_threads(
        &self,
        repo: &Repo,
        since: OffsetDateTime,
    ) -> Result<Vec<ThreadHead>, ForgeError> {
        let since = rfc3339(since)?;
        let mut raw = self.updated_since(repo, "issues", &since).await?;
        if self.kind == ForgeKind::GitLab {
            let merges = self.updated_since(repo, "merge_requests", &since).await?;
            raw.extend(merges.into_iter().map(|mut v| {
                v["pull_request"] = json!({ "merged_at": v["merged_at"].clone() });
                v
            }));
        }
        Ok(raw.iter().filter_map(thread_head).collect())
    }

    /// Page `page` (1-based) of [`Self::recent_threads`] for GitHub and Gitea, which list pulls
    /// among the issues; GitLab's two resources do not page together, so it reads everything as
    /// page 1.
    pub async fn recent_threads_page(
        &self,
        repo: &Repo,
        since: OffsetDateTime,
        page: u32,
    ) -> Result<ListingPage<ThreadHead>, ForgeError> {
        if self.kind == ForgeKind::GitLab {
            let items = if page == 1 {
                self.recent_threads(repo, since).await?
            } else {
                Vec::new()
            };
            return Ok(ListingPage {
                items,
                total: None,
                has_next: false,
            });
        }
        let since = rfc3339(since)?;
        let (raw, total, has_next) = self
            .updated_since_page(repo, "issues", &since, page)
            .await?;
        Ok(ListingPage {
            items: raw.iter().filter_map(thread_head).collect(),
            total,
            has_next,
        })
    }

    /// Page `page` (1-based) of the comments on all issues and pulls of `repo` changed at or
    /// after `since`, each with the number of its thread (GitHub and Gitea
    /// `GET /repos/{owner}/{repo}/issues/comments?since=`). GitLab has no such listing.
    pub async fn repo_comments_page(
        &self,
        repo: &Repo,
        since: OffsetDateTime,
        page: u32,
    ) -> Result<ListingPage<(u64, Comment)>, ForgeError> {
        if self.kind == ForgeKind::GitLab {
            return Err(ForgeError::Rejected {
                status: 501,
                message: "not supported by this adapter".to_owned(),
            });
        }
        let since = rfc3339(since)?;
        let size = if self.kind == ForgeKind::Gitea {
            "limit"
        } else {
            "per_page"
        };
        let query = vec![
            (size, PAGE_LIMIT.to_string()),
            ("page", page.to_string()),
            ("since", since),
        ];
        let reply = self
            .http
            .send(
                Method::GET,
                self.url(repo, &["issues", "comments"], &query)?,
                None,
            )
            .await?;
        let raw: Vec<Value> = reply.json()?;
        let has_next = reply
            .link_has_next()
            .unwrap_or(raw.len() >= PAGE_LIMIT && !raw.is_empty());
        Ok(ListingPage {
            items: raw.iter().filter_map(repo_comment).collect(),
            total: reply.header_u64("x-total-count"),
            has_next,
        })
    }

    async fn updated_since(
        &self,
        repo: &Repo,
        resource: &str,
        since: &str,
    ) -> Result<Vec<Value>, ForgeError> {
        collect_pages(|page| async move {
            let (items, _, has_next) = self.updated_since_page(repo, resource, since, page).await?;
            Ok(Page {
                has_next: Some(has_next),
                items,
            })
        })
        .await
    }

    /// One page of `resource` changed since `since`: the items, the forge's total count when it
    /// sends one (`X-Total-Count`, `X-Total`) and whether another page follows.
    async fn updated_since_page(
        &self,
        repo: &Repo,
        resource: &str,
        since: &str,
        page: u32,
    ) -> Result<(Vec<Value>, Option<u64>, bool), ForgeError> {
        let size = if self.kind == ForgeKind::Gitea {
            "limit"
        } else {
            "per_page"
        };
        let mut query = vec![
            (size, PAGE_LIMIT.to_string()),
            ("page", page.to_string()),
            ("state", "all".into()),
        ];
        match self.kind {
            ForgeKind::GitLab => {
                query.push(("scope", "all".into()));
                query.push(("updated_after", since.to_owned()));
            }
            ForgeKind::Gitea | ForgeKind::GitHub => query.push(("since", since.to_owned())),
        }
        let reply = self
            .http
            .send(Method::GET, self.url(repo, &[resource], &query)?, None)
            .await?;
        let next = reply
            .headers
            .get("x-next-page")
            .and_then(|v| v.to_str().ok())
            .map(|v| !v.is_empty());
        let items: Vec<Value> = reply.json()?;
        let has_next = next
            .or_else(|| reply.link_has_next())
            .unwrap_or(items.len() >= PAGE_LIMIT);
        let total = reply
            .header_u64("x-total-count")
            .or_else(|| reply.header_u64("x-total"));
        let has_next = has_next && !items.is_empty();
        Ok((items, total, has_next))
    }

    pub async fn milestones(&self, repo: &Repo) -> Result<Vec<Milestone>, ForgeError> {
        self.list(repo, "milestones")
            .await?
            .iter()
            .map(|v| milestone_from(v, self.kind))
            .collect()
    }

    /// Closes milestone `id`. On GitLab a group milestone is not found through the project; the
    /// refusal then says so ([`GROUP_MILESTONE`]) instead of a bare 404.
    pub async fn close_milestone(&self, repo: &Repo, id: u64) -> Result<(), ForgeError> {
        let (method, body) = match self.kind {
            ForgeKind::GitLab => (Method::PUT, json!({"state_event": "close"})),
            _ => (Method::PATCH, json!({"state": "closed"})),
        };
        let sent = self
            .http
            .send(
                method,
                self.url(repo, &["milestones", &id.to_string()], &[])?,
                Some(&body),
            )
            .await;
        match sent {
            Err(ForgeError::NotFound) if self.kind == ForgeKind::GitLab => {
                if self.is_group_milestone(repo, id).await {
                    Err(group_milestone())
                } else {
                    Err(ForgeError::NotFound)
                }
            }
            other => other.map(|_| ()),
        }
    }

    /// Whether `id` is one of the group milestones GitLab lists for the project.
    async fn is_group_milestone(&self, repo: &Repo, id: u64) -> bool {
        self.milestones(repo)
            .await
            .is_ok_and(|all| all.iter().any(|m| m.id == id && m.group_id.is_some()))
    }

    pub async fn create_milestone(&self, repo: &Repo, title: &str) -> Result<(), ForgeError> {
        self.http
            .send(
                Method::POST,
                self.url(repo, &["milestones"], &[])?,
                Some(&json!({"title": title})),
            )
            .await?;
        Ok(())
    }

    pub async fn labels(&self, repo: &Repo) -> Result<Vec<RepoLabel>, ForgeError> {
        self.list(repo, "labels")
            .await?
            .iter()
            .map(|v| {
                Ok(RepoLabel {
                    id: v["id"].as_u64().ok_or(invalid())?,
                    spec: LabelSpec {
                        name: string(v, "name")?,
                        color: string(v, "color")?.trim_start_matches('#').to_owned(),
                        description: v["description"].as_str().unwrap_or_default().to_owned(),
                    },
                })
            })
            .collect()
    }

    pub async fn put_label(
        &self,
        repo: &Repo,
        existing: Option<&RepoLabel>,
        label: &LabelSpec,
    ) -> Result<(), ForgeError> {
        let name_key = if existing.is_some() && self.kind != ForgeKind::Gitea {
            "new_name"
        } else {
            "name"
        };
        let mut body =
            json!({name_key: label.name, "description": label.description, "color": label.color});
        if self.kind != ForgeKind::GitHub {
            body["color"] = json!(format!("#{}", label.color));
        }
        let id = existing.map(|l| l.id.to_string()).unwrap_or_default();
        let (method, suffix) = match (self.kind, existing) {
            (ForgeKind::GitLab, Some(_)) => (Method::PUT, vec!["labels", &id]),
            (ForgeKind::GitHub, Some(old)) => (Method::PATCH, vec!["labels", &old.spec.name]),
            (_, Some(_)) => (Method::PATCH, vec!["labels", &id]),
            (_, None) => (Method::POST, vec!["labels"]),
        };
        self.http
            .send(method, self.url(repo, &suffix, &[])?, Some(&body))
            .await?;
        Ok(())
    }

    pub async fn delete_label(&self, repo: &Repo, label: &RepoLabel) -> Result<(), ForgeError> {
        let id = label.id.to_string();
        let key = if self.kind == ForgeKind::GitHub {
            &label.spec.name
        } else {
            &id
        };
        self.http
            .send(Method::DELETE, self.url(repo, &["labels", key], &[])?, None)
            .await?;
        Ok(())
    }

    /// Issues and pulls (open and closed) that carry `label`. GitHub lists pulls under
    /// `issues`, Gitea does without a `type` filter; GitLab needs both resources.
    pub async fn label_usage(&self, repo: &Repo, label: &str) -> Result<u64, ForgeError> {
        if self.kind == ForgeKind::GitLab {
            let issues = self.count(repo, "issues", label).await?;
            let merges = self.count(repo, "merge_requests", label).await?;
            return Ok(issues + merges);
        }
        self.count(repo, "issues", label).await
    }

    /// Size of a label-filtered listing from a one-item page: the total header (Gitea, GitLab)
    /// or the `rel="last"` page number (GitHub), else by walking every page.
    async fn count(&self, repo: &Repo, resource: &str, label: &str) -> Result<u64, ForgeError> {
        let filter = |size: usize, page: u32| {
            let mut query = vec![
                ("labels", label.to_owned()),
                ("state", "all".to_owned()),
                (
                    if self.kind == ForgeKind::Gitea {
                        "limit"
                    } else {
                        "per_page"
                    },
                    size.to_string(),
                ),
                ("page", page.to_string()),
            ];
            if self.kind == ForgeKind::GitLab {
                query.push(("scope", "all".to_owned()));
            }
            query
        };
        let reply = self
            .http
            .send(
                Method::GET,
                self.url(repo, &[resource], &filter(1, 1))?,
                None,
            )
            .await?;
        let total = match self.kind {
            ForgeKind::Gitea => reply.header_u64("x-total-count"),
            ForgeKind::GitLab => reply.header_u64("x-total"),
            ForgeKind::GitHub => match reply.headers.get("link") {
                Some(link) => link.to_str().ok().and_then(last_page),
                // A single page: the items are the whole listing.
                None => Some(reply.json::<Vec<Value>>()?.len() as u64),
            },
        };
        if let Some(total) = total {
            return Ok(total);
        }
        let all: Vec<Value> = collect_pages(|page| {
            let query = filter(PAGE_LIMIT, page);
            async move {
                let reply = self
                    .http
                    .send(Method::GET, self.url(repo, &[resource], &query)?, None)
                    .await?;
                Ok(Page {
                    has_next: reply.link_has_next(),
                    items: reply.json()?,
                })
            }
        })
        .await?;
        Ok(all.len() as u64)
    }

    pub async fn set_milestone(
        &self,
        repo: &Repo,
        number: u64,
        milestone: Option<u64>,
    ) -> Result<(), ForgeError> {
        let (method, body) = match self.kind {
            ForgeKind::GitLab => (Method::PUT, json!({"milestone_id": milestone.unwrap_or(0)})),
            ForgeKind::Gitea => (Method::PATCH, json!({"milestone": milestone.unwrap_or(0)})),
            ForgeKind::GitHub => (Method::PATCH, json!({"milestone": milestone})),
        };
        self.http
            .send(
                method,
                self.url(repo, &["issues", &number.to_string()], &[])?,
                Some(&body),
            )
            .await?;
        Ok(())
    }
}

/// Page number of the `rel="last"` entry of a `Link` header (with one item per page, the total).
fn last_page(link: &str) -> Option<u64> {
    let last = link.split(',').find(|part| part.contains("rel=\"last\""))?;
    let target = last.split(';').next()?.trim().trim_matches(['<', '>']);
    url::Url::parse(target)
        .ok()?
        .query_pairs()
        .find(|(key, _)| key == "page")?
        .1
        .parse()
        .ok()
}

/// One milestone of any forge's payload: GitHub's `number` or the `id` as identifier, `open` for
/// `open` (GitHub, Gitea) and `active` (GitLab), a GitLab group milestone by its `group_id`.
pub(super) fn milestone_from(v: &Value, kind: ForgeKind) -> Result<Milestone, ForgeError> {
    Ok(Milestone {
        id: identifier(v, kind)?,
        title: string(v, "title")?,
        open: matches!(v["state"].as_str(), Some("open" | "active")),
        due: due_date(v),
        description: v["description"].as_str().unwrap_or_default().to_owned(),
        group_id: if kind == ForgeKind::GitLab {
            v["group_id"].as_u64()
        } else {
            None
        },
    })
}

/// The refusal for a GitLab group milestone written through the project.
pub(super) fn group_milestone() -> ForgeError {
    ForgeError::Rejected {
        status: 409,
        message: GROUP_MILESTONE.to_owned(),
    }
}

/// The date part of `due_on` (RFC 3339) or `due_date`; an absent or null value is no due date.
fn due_date(v: &Value) -> Option<String> {
    let text = v["due_on"].as_str().or_else(|| v["due_date"].as_str())?;
    let date = text.get(..10)?;
    (date.len() == 10).then(|| date.to_owned())
}

fn string(v: &Value, key: &str) -> Result<String, ForgeError> {
    v[key].as_str().map(str::to_owned).ok_or(invalid())
}

fn identifier(v: &Value, kind: ForgeKind) -> Result<u64, ForgeError> {
    v[if kind == ForgeKind::GitHub {
        "number"
    } else {
        "id"
    }]
    .as_u64()
    .ok_or(invalid())
}

pub(super) fn managed(
    issue: Issue,
    raw: &Value,
    kind: ForgeKind,
) -> Result<ManagedIssue, ForgeError> {
    let milestone = if raw["milestone"].is_object() {
        Some(identifier(&raw["milestone"], kind)?)
    } else {
        None
    };
    let created_at = match raw["created_at"].as_str() {
        Some(value) => OffsetDateTime::parse(value, &time::format_description::well_known::Rfc3339)
            .map_err(|_| invalid())?,
        None => issue.updated_at,
    };
    let milestone_title = raw["milestone"]["title"].as_str().map(str::to_owned);
    let closed_at = raw["closed_at"]
        .as_str()
        .and_then(|v| OffsetDateTime::parse(v, &time::format_description::well_known::Rfc3339).ok())
        .filter(|_| !issue.open);
    Ok(ManagedIssue {
        issue,
        milestone,
        milestone_title,
        created_at,
        closed_at,
        issue_type: issue_type(raw, kind),
    })
}

/// The native issue type of one raw issue: GitHub sends `type` as an object with a `name` (or
/// `null`), GitLab `issue_type` as a word. Forgejo/Gitea has no issue types.
fn issue_type(raw: &Value, kind: ForgeKind) -> Option<String> {
    let name = match kind {
        ForgeKind::GitHub => raw["type"]["name"].as_str(),
        ForgeKind::GitLab => raw["issue_type"].as_str(),
        ForgeKind::Gitea => None,
    }?;
    let name = name.trim();
    (!name.is_empty()).then(|| name.to_owned())
}

/// Open and close times of one raw issue; `None` for pulls and payloads without a parsable
/// creation time. GitLab reports `opened`, the others `open`.
pub(super) fn issue_times(raw: &Value) -> Option<IssueTimes> {
    if !raw["pull_request"].is_null() {
        return None;
    }
    let parse = |key: &str| {
        raw[key].as_str().and_then(|v| {
            OffsetDateTime::parse(v, &time::format_description::well_known::Rfc3339).ok()
        })
    };
    Some(IssueTimes {
        created_at: parse("created_at")?,
        closed_at: parse("closed_at"),
        open: matches!(raw["state"].as_str(), Some("open" | "opened" | "reopened")),
    })
}

/// One raw issue or pull of any forge as a [`ThreadHead`]; `None` without a number or a parsable
/// creation time. A GitLab merge request arrives with a `pull_request` object added by the caller.
fn rfc3339(at: OffsetDateTime) -> Result<String, ForgeError> {
    at.format(&time::format_description::well_known::Rfc3339)
        .map_err(|_| invalid())
}

/// The thread number at the end of a comment's issue (or, on Gitea, pull) link.
fn thread_number(raw: &Value) -> Option<u64> {
    ["issue_url", "pull_request_url", "html_url"]
        .iter()
        .filter_map(|key| raw[*key].as_str())
        .filter(|url| !url.is_empty())
        .find_map(|url| {
            let path = url.split('#').next().unwrap_or(url).trim_end_matches('/');
            let (rest, number) = path.rsplit_once('/')?;
            let kind = rest.rsplit('/').next()?;
            matches!(kind, "issues" | "pulls" | "pull")
                .then(|| number.parse().ok())
                .flatten()
        })
}

/// A comment of the repository-wide listing with the number of its thread.
pub(super) fn repo_comment(raw: &Value) -> Option<(u64, Comment)> {
    let created_at = OffsetDateTime::parse(
        raw["created_at"].as_str()?,
        &time::format_description::well_known::Rfc3339,
    )
    .ok()?;
    Some((
        thread_number(raw)?,
        Comment {
            id: raw["id"].as_u64()?,
            author: raw["user"]["login"].as_str().unwrap_or_default().to_owned(),
            body: raw["body"].as_str().unwrap_or_default().to_owned(),
            created_at,
            html_url: raw["html_url"].as_str().unwrap_or_default().to_owned(),
        },
    ))
}

pub(super) fn thread_head(raw: &Value) -> Option<ThreadHead> {
    let parse = |value: &Value| {
        value.as_str().and_then(|v| {
            OffsetDateTime::parse(v, &time::format_description::well_known::Rfc3339).ok()
        })
    };
    let pull = !raw["pull_request"].is_null();
    let merged_at = parse(&raw["pull_request"]["merged_at"]).or_else(|| parse(&raw["merged_at"]));
    let author = raw["user"]["login"]
        .as_str()
        .or_else(|| raw["author"]["username"].as_str())
        .unwrap_or_default();
    let comments = raw["comments"]
        .as_u64()
        .or_else(|| raw["user_notes_count"].as_u64())
        .unwrap_or(0);
    Some(ThreadHead {
        number: raw["number"].as_u64().or_else(|| raw["iid"].as_u64())?,
        pull,
        author: author.to_owned(),
        body: raw["body"]
            .as_str()
            .or_else(|| raw["description"].as_str())
            .unwrap_or_default()
            .to_owned(),
        created_at: parse(&raw["created_at"])?,
        updated_at: parse(&raw["updated_at"]).or_else(|| parse(&raw["created_at"]))?,
        open: matches!(raw["state"].as_str(), Some("open" | "opened" | "reopened")),
        closed_at: parse(&raw["closed_at"]).or(merged_at),
        merged_at: if pull { merged_at } else { None },
        comments: u32::try_from(comments).unwrap_or(u32::MAX),
    })
}

fn invalid() -> ForgeError {
    ForgeError::Decode("invalid maintenance payload".into())
}

#[cfg(test)]
mod tests {
    use super::{issue_times, repo_comment, thread_head};
    use serde_json::json;
    use time::macros::datetime;

    #[test]
    fn issue_times_reads_every_forge_state_and_skips_pulls() {
        let closed = issue_times(&json!({
            "state": "closed",
            "created_at": "2026-10-01T10:00:00+02:00",
            "closed_at": "2026-10-03T08:00:00Z",
            "pull_request": null
        }))
        .expect("closed issue");
        assert_eq!(closed.created_at, datetime!(2026-10-01 08:00 UTC));
        assert_eq!(closed.closed_at, Some(datetime!(2026-10-03 08:00 UTC)));
        assert!(!closed.open);
        let reopened = issue_times(&json!({
            "state": "opened",
            "created_at": "2026-10-01T10:00:00Z",
            "closed_at": "2026-10-03T08:00:00Z"
        }))
        .expect("gitlab issue");
        assert!(reopened.open);
        assert!(
            issue_times(&json!({"created_at": "2026-10-01T10:00:00Z", "pull_request": {}}))
                .is_none()
        );
        assert!(issue_times(&json!({"state": "closed"})).is_none());
    }

    #[test]
    fn repo_comments_carry_their_thread_number() {
        let gitea_pull = repo_comment(&json!({
            "id": 5,
            "user": {"login": "agent"},
            "body": "done",
            "created_at": "2026-11-01T10:00:00+01:00",
            "issue_url": "",
            "pull_request_url": "http://forge/o/r/pulls/12",
            "html_url": "http://forge/o/r/pulls/12#issuecomment-5"
        }))
        .expect("gitea pull comment");
        assert_eq!(gitea_pull.0, 12);
        assert_eq!(
            (gitea_pull.1.id, gitea_pull.1.author.as_str()),
            (5, "agent")
        );
        let github_issue = repo_comment(&json!({
            "id": 6,
            "user": {"login": "x"},
            "body": null,
            "created_at": "2026-11-01T10:00:00Z",
            "issue_url": "https://api.github.com/repos/o/r/issues/3",
            "html_url": "https://github.com/o/r/pull/3#issuecomment-6"
        }))
        .expect("github comment");
        assert_eq!((github_issue.0, github_issue.1.body.as_str()), (3, ""));
        assert_eq!(
            repo_comment(&json!({"id": 7, "created_at": "2026-11-01T10:00:00Z"})),
            None
        );
    }

    #[test]
    fn thread_head_reads_issues_and_pulls_of_every_forge() {
        let gitea_pull = thread_head(&json!({
            "number": 7,
            "user": {"login": "agent"},
            "body": "Fixes #3",
            "state": "closed",
            "created_at": "2026-11-01T10:00:00Z",
            "closed_at": "2026-11-02T10:00:00Z",
            "comments": 2,
            "pull_request": {"merged": true, "merged_at": "2026-11-02T10:00:00Z"}
        }))
        .expect("gitea pull");
        assert!(gitea_pull.pull);
        assert_eq!(gitea_pull.merged_at, Some(datetime!(2026-11-02 10:00 UTC)));
        assert_eq!((gitea_pull.number, gitea_pull.comments), (7, 2));
        assert_eq!(gitea_pull.author, "agent");
        // Without `updated_at` the creation stands in.
        assert_eq!(gitea_pull.updated_at, datetime!(2026-11-01 10:00 UTC));

        let github_issue = thread_head(&json!({
            "number": 3,
            "user": {"login": "stranger"},
            "body": null,
            "state": "open",
            "created_at": "2026-11-01T10:00:00Z",
            "closed_at": null,
            "comments": 0
        }))
        .expect("github issue");
        assert!(!github_issue.pull && github_issue.open);
        assert_eq!(github_issue.body, "");
        assert_eq!(github_issue.merged_at, None);

        let gitlab_merge = thread_head(&json!({
            "iid": 9,
            "author": {"username": "maik"},
            "description": "MR",
            "state": "merged",
            "created_at": "2026-11-01T10:00:00Z",
            "merged_at": "2026-11-03T10:00:00Z",
            "closed_at": null,
            "user_notes_count": 4,
            "pull_request": {"merged_at": "2026-11-03T10:00:00Z"}
        }))
        .expect("gitlab merge request");
        assert!(gitlab_merge.pull && !gitlab_merge.open);
        assert_eq!(
            gitlab_merge.closed_at,
            Some(datetime!(2026-11-03 10:00 UTC))
        );
        assert_eq!((gitlab_merge.number, gitlab_merge.comments), (9, 4));
        assert_eq!(gitlab_merge.author, "maik");

        assert!(thread_head(&json!({"created_at": "2026-11-01T10:00:00Z"})).is_none());
    }
}
