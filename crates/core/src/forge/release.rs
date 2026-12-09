//! Release management on the forge (#1140): milestone details and edits, tags and forge releases
//! for Forgejo/Gitea, GitHub and GitLab behind [`ForgeAdapter`], plus the forge-neutral rules on
//! top of them: which milestone is a release ([`release_version`]), idempotent tag and release
//! creation ([`ensure_tag`], [`ensure_release`]), a refusal to touch published releases, and
//! errors that say what to do ([`ReleaseError`]).
//!
//! A milestone is a release when its title is a version (see [`release_version`]); other
//! milestones (sprints, themes) are left alone. Tags and releases are created through the forge's
//! API only, never by a local `git push`, so no token reaches a git process. Nothing here is shown
//! in the app yet.
//!
//! Per forge:
//!
//! | | Forgejo/Gitea | GitHub | GitLab |
//! | --- | --- | --- | --- |
//! | milestone create/edit | `POST`/`PATCH …/milestones` (`due_on`) | same | `POST`/`PUT …/milestones` (`due_date`, `state_event`) |
//! | tag read | `GET …/tags/{tag}` | `GET …/git/ref/tags/{tag}` (+ tag object) | `GET …/repository/tags/{tag}` |
//! | tag create | `POST …/tags` (annotated with a message) | `POST …/git/tags` + `POST …/git/refs` | `POST …/repository/tags` |
//! | milestone delete | `DELETE …/milestones/{id}` | `DELETE …/milestones/{number}` | `DELETE …/milestones/{id}` (project milestones only) |
//! | tag delete | `DELETE …/tags/{tag}` | `DELETE …/git/refs/tags/{tag}` | `DELETE …/repository/tags/{tag}` |
//! | release | `…/releases`, drafts | `…/releases`, drafts | `…/releases/{tag}`, **no drafts**, no pre-release flag |
//!
//! GitLab group milestones are read with the project's milestones and can be assigned to issues,
//! but editing or closing them through the project is refused with [`GROUP_MILESTONE`].

use super::http::{HttpClient, PAGE_LIMIT, Page, collect_pages};
use super::maintenance::{GROUP_MILESTONE, Milestone, group_milestone, milestone_from};
use super::rights::{self, Right};
use super::{ForgeAdapter, ForgeError};
use crate::model::{ForgeKind, Repo};
use reqwest::Method;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use std::collections::HashSet;

/// Text of the refusal to create or keep a draft release on GitLab, which has none.
pub const NO_DRAFTS: &str = "GitLab has no draft releases: create the release published \
     (with the notes ready), or leave the release step out";

/// A new milestone: title, description and an optional due date (`YYYY-MM-DD`).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct MilestoneSpec {
    pub title: String,
    pub description: String,
    pub due: Option<String>,
}

/// Changes to a milestone; `None` leaves a field as it is. `open` closes (`false`) or reopens
/// (`true`) it. `clear_due` removes the due date (GitHub and GitLab; Forgejo/Gitea's API has no
/// way to, so it is refused there, see [`can_clear_due`]).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct MilestoneEdit {
    pub title: Option<String>,
    pub description: Option<String>,
    pub due: Option<String>,
    pub clear_due: bool,
    pub open: Option<bool>,
}

/// Whether the forge can take a milestone's due date away again (Forgejo/Gitea cannot: a missing
/// `due_on` leaves it as it is).
#[must_use]
pub const fn can_clear_due(kind: ForgeKind) -> bool {
    !matches!(kind, ForgeKind::Gitea)
}

impl MilestoneEdit {
    /// The changed fields for the write log, e.g. `title=v1.3, close`.
    #[must_use]
    pub fn summary(&self) -> String {
        let mut parts = Vec::new();
        if let Some(title) = &self.title {
            parts.push(format!("title={title}"));
        }
        if self.description.is_some() {
            parts.push("description".to_owned());
        }
        if let Some(due) = &self.due {
            parts.push(format!("due={due}"));
        } else if self.clear_due {
            parts.push("due=none".to_owned());
        }
        match self.open {
            Some(true) => parts.push("reopen".to_owned()),
            Some(false) => parts.push("close".to_owned()),
            None => {}
        }
        parts.join(", ")
    }

    fn is_empty(&self) -> bool {
        self == &Self::default()
    }
}

/// A tag and the commit it points at (for an annotated tag, the commit behind the tag object).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct TagRef {
    pub name: String,
    pub commit: String,
}

/// A tag to create on `commit` (full or abbreviated SHA); with a `message` it is annotated.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewTag {
    pub name: String,
    pub commit: String,
    pub message: Option<String>,
}

/// A release on the forge. GitLab releases have no number (`id` is 0) and are addressed by tag.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ForgeRelease {
    pub id: u64,
    pub tag: String,
    pub name: String,
    pub body: String,
    pub draft: bool,
    pub prerelease: bool,
    /// As the API reported it; run it through [`super::url::rewrite_origin`] before showing it.
    pub html_url: String,
}

/// A release to create. `target` is the commit the tag is created on when it does not exist yet.
/// `milestone` links the release to that milestone title (GitLab only; the others have no link).
/// `prerelease` is ignored on GitLab, which has no such flag.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct NewRelease {
    pub tag: String,
    pub target: Option<String>,
    pub name: String,
    pub body: String,
    pub draft: bool,
    pub prerelease: bool,
    pub milestone: Option<String>,
}

/// Changes to a release; `None` leaves a field as it is. `draft: Some(false)` publishes it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ReleaseEdit {
    pub name: Option<String>,
    pub body: Option<String>,
    pub draft: Option<bool>,
    pub prerelease: Option<bool>,
}

impl ReleaseEdit {
    fn is_empty(&self) -> bool {
        self == &Self::default()
    }

    /// The changed fields for the write log.
    #[must_use]
    pub fn summary(&self) -> String {
        let mut parts = Vec::new();
        if self.name.is_some() {
            parts.push("name");
        }
        if self.body.is_some() {
            parts.push("notes");
        }
        match self.draft {
            Some(true) => parts.push("draft"),
            Some(false) => parts.push("publish"),
            None => {}
        }
        if self.prerelease.is_some() {
            parts.push("prerelease");
        }
        parts.join(", ")
    }
}

// ---------------------------------------------------------------------------------------------
// Which milestone is a release
// ---------------------------------------------------------------------------------------------

/// Words that may stand before a version, case-insensitive, followed by a space, `-` or `_`.
const VERSION_WORDS: [&str; 4] = ["version", "release", "build", "ver"];

/// The version in a milestone title, without its prefix, when the whole title is one; `None` for
/// every other milestone (sprints, themes, backlogs), which release management leaves alone.
///
/// The rule, after trimming the title:
/// 1. An optional prefix: `v`/`V` directly before the number (`v1.2.3`), or one of the words
///    `version`, `release`, `build`, `ver` (any case) and a space, `-` or `_` (`build 42`,
///    `Release-1.4`).
/// 2. One to four numbers separated by dots, each at most nine digits (`1.2`, `2026.11`,
///    `1.2.3.4`, `42`).
/// 3. Optionally a pre-release or build part after `-` or `+` of letters, digits, dots and
///    hyphens (`1.2.0-rc.1`, `2.0.0+20261119`), only after a dotted number or a prefix, so
///    `12-sprint` is not one.
/// 4. Nothing else: no words after the version (`v1.2 Winter`), no placeholders (`1.x`), no other
///    leading words (`Sprint 12`, `Q4 2026`, `Milestone 3`).
#[must_use]
pub fn release_version(title: &str) -> Option<&str> {
    let title = title.trim();
    let (rest, prefixed) = strip_version_prefix(title);
    let core_end = rest
        .find(|c: char| !(c.is_ascii_digit() || c == '.'))
        .unwrap_or(rest.len());
    let (core, suffix) = rest.split_at(core_end);
    let parts: Vec<&str> = core.split('.').collect();
    if parts.len() > 4 || parts.iter().any(|p| p.is_empty() || p.len() > 9) {
        return None;
    }
    if !suffix.is_empty() {
        let tail = suffix
            .strip_prefix('-')
            .or_else(|| suffix.strip_prefix('+'))?;
        let valid = !tail.is_empty()
            && tail
                .split(['.', '-', '+'])
                .all(|id| !id.is_empty() && id.chars().all(|c| c.is_ascii_alphanumeric()));
        if !valid || !(parts.len() >= 2 || prefixed) {
            return None;
        }
    }
    Some(rest)
}

/// Whether a milestone titled `title` is a release (see [`release_version`]).
#[must_use]
pub fn is_release_title(title: &str) -> bool {
    release_version(title).is_some()
}

fn strip_version_prefix(title: &str) -> (&str, bool) {
    for word in VERSION_WORDS {
        let Some(head) = title.get(..word.len()) else {
            continue;
        };
        if !head.eq_ignore_ascii_case(word) {
            continue;
        }
        let rest = &title[word.len()..];
        if let Some(after) = rest.strip_prefix([' ', '-', '_']) {
            return (after.trim_start(), true);
        }
    }
    let mut chars = title.chars();
    if matches!(chars.next(), Some('v' | 'V')) && chars.next().is_some_and(|c| c.is_ascii_digit()) {
        return (&title[1..], true);
    }
    (title, false)
}

// ---------------------------------------------------------------------------------------------
// Raw forge calls (used by the three adapters)
// ---------------------------------------------------------------------------------------------

pub(super) struct ReleaseApi<'a> {
    pub http: &'a HttpClient,
    pub kind: ForgeKind,
}

impl ReleaseApi<'_> {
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

    async fn call(
        &self,
        method: Method,
        repo: &Repo,
        suffix: &[&str],
        body: Option<&Value>,
    ) -> Result<Value, ForgeError> {
        self.http
            .send(method, self.url(repo, suffix, &[])?, body)
            .await?
            .json()
    }

    /// `POST …/milestones` with title, description and due date; returns the new milestone.
    pub async fn create_milestone(
        &self,
        repo: &Repo,
        spec: &MilestoneSpec,
    ) -> Result<Milestone, ForgeError> {
        if spec.title.trim().is_empty() {
            return Err(invalid("a milestone needs a title"));
        }
        let mut body = json!({"title": spec.title, "description": spec.description});
        if let Some(due) = &spec.due {
            self.put_due(&mut body, due)?;
        }
        let raw = self
            .call(Method::POST, repo, &["milestones"], Some(&body))
            .await?;
        milestone_from(&raw, self.kind)
    }

    /// Renames, re-describes, re-dates, closes or reopens `milestone`.
    pub async fn edit_milestone(
        &self,
        repo: &Repo,
        milestone: &Milestone,
        edit: &MilestoneEdit,
    ) -> Result<Milestone, ForgeError> {
        if self.kind == ForgeKind::GitLab && milestone.group_id.is_some() {
            return Err(group_milestone());
        }
        if edit.is_empty() {
            return Ok(milestone.clone());
        }
        let mut body = Value::Object(Map::new());
        if let Some(title) = &edit.title {
            if title.trim().is_empty() {
                return Err(invalid("a milestone needs a title"));
            }
            body["title"] = json!(title);
        }
        if let Some(description) = &edit.description {
            body["description"] = json!(description);
        }
        if let Some(due) = &edit.due {
            self.put_due(&mut body, due)?;
        } else if edit.clear_due {
            if !can_clear_due(self.kind) {
                return Err(invalid("this forge cannot remove a milestone's due date"));
            }
            if self.kind == ForgeKind::GitLab {
                body["due_date"] = Value::Null;
            } else {
                body["due_on"] = Value::Null;
            }
        }
        if let Some(open) = edit.open {
            if self.kind == ForgeKind::GitLab {
                body["state_event"] = json!(if open { "activate" } else { "close" });
            } else {
                body["state"] = json!(if open { "open" } else { "closed" });
            }
        }
        let method = if self.kind == ForgeKind::GitLab {
            Method::PUT
        } else {
            Method::PATCH
        };
        let raw = self
            .call(
                method,
                repo,
                &["milestones", &milestone.id.to_string()],
                Some(&body),
            )
            .await?;
        milestone_from(&raw, self.kind)
    }

    /// `DELETE …/milestones/{id}`: the forge drops the milestone from its issues and pull
    /// requests itself. A GitLab group milestone is refused ([`GROUP_MILESTONE`]).
    pub async fn delete_milestone(
        &self,
        repo: &Repo,
        milestone: &Milestone,
    ) -> Result<(), ForgeError> {
        if self.kind == ForgeKind::GitLab && milestone.group_id.is_some() {
            return Err(group_milestone());
        }
        // A 204 has no body: send, do not decode.
        self.http
            .send(
                Method::DELETE,
                self.url(repo, &["milestones", &milestone.id.to_string()], &[])?,
                None,
            )
            .await?;
        Ok(())
    }

    /// Deletes the tag `name` (only the tag; a release of it is a separate object). Callers
    /// check first that no release uses it
    /// (`orchestration::release_remove`).
    pub async fn delete_tag(&self, repo: &Repo, name: &str) -> Result<(), ForgeError> {
        if let Some(reason) = tag_name_problem(name) {
            return Err(invalid(reason));
        }
        let mut path: Vec<&str> = match self.kind {
            ForgeKind::GitHub => vec!["git", "refs", "tags"],
            ForgeKind::GitLab => vec!["repository", "tags"],
            ForgeKind::Gitea => vec!["tags"],
        };
        if self.kind == ForgeKind::GitLab {
            path.push(name);
        } else {
            path.extend(name.split('/'));
        }
        self.http
            .send(Method::DELETE, self.url(repo, &path, &[])?, None)
            .await?;
        Ok(())
    }

    /// Due date `YYYY-MM-DD` in the forge's field. GitHub and Forgejo/Gitea take a timestamp:
    /// noon UTC keeps the same calendar day in every time zone the server may use.
    fn put_due(&self, body: &mut Value, due: &str) -> Result<(), ForgeError> {
        if !valid_date(due) {
            return Err(invalid("the due date must be a date written YYYY-MM-DD"));
        }
        if self.kind == ForgeKind::GitLab {
            body["due_date"] = json!(due);
        } else {
            body["due_on"] = json!(format!("{due}T12:00:00Z"));
        }
        Ok(())
    }

    /// The tag `name` and its commit, `None` when the repository has no such tag.
    pub async fn tag(&self, repo: &Repo, name: &str) -> Result<Option<TagRef>, ForgeError> {
        if let Some(reason) = tag_name_problem(name) {
            return Err(invalid(reason));
        }
        let commit = match self.kind {
            ForgeKind::Gitea => {
                let mut path = vec!["tags"];
                path.extend(name.split('/'));
                found(self.call(Method::GET, repo, &path, None).await)?
                    .map(|raw| text(&raw["commit"]["sha"]))
            }
            ForgeKind::GitLab => found(
                self.call(Method::GET, repo, &["repository", "tags", name], None)
                    .await,
            )?
            .map(|raw| {
                raw["commit"]["id"]
                    .as_str()
                    .map_or_else(|| text(&raw["target"]), str::to_owned)
            }),
            ForgeKind::GitHub => {
                let mut path = vec!["git", "ref", "tags"];
                path.extend(name.split('/'));
                match found(self.call(Method::GET, repo, &path, None).await)? {
                    Some(raw) => Some(self.github_peel(repo, &raw["object"]).await?),
                    None => None,
                }
            }
        };
        match commit {
            Some(commit) if !commit.is_empty() => Ok(Some(TagRef {
                name: name.to_owned(),
                commit,
            })),
            Some(_) => Err(ForgeError::Decode("tag without a commit".into())),
            None => Ok(None),
        }
    }

    /// The names of all tags, every page: `…/tags` on Forgejo/Gitea and GitHub,
    /// `…/repository/tags` on GitLab.
    pub async fn tag_names(&self, repo: &Repo) -> Result<Vec<String>, ForgeError> {
        let suffix: &[&str] = if self.kind == ForgeKind::GitLab {
            &["repository", "tags"]
        } else {
            &["tags"]
        };
        let size = if self.kind == ForgeKind::Gitea {
            "limit"
        } else {
            "per_page"
        };
        let all: Vec<Value> = collect_pages(|page| async move {
            let query = [(size, PAGE_LIMIT.to_string()), ("page", page.to_string())];
            let reply = self
                .http
                .send(Method::GET, self.url(repo, suffix, &query)?, None)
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
        .await?;
        Ok(all
            .iter()
            .filter_map(|raw| raw["name"].as_str().map(str::to_owned))
            .collect())
    }

    /// The commit behind a GitHub ref object: an annotated tag points at a tag object, which
    /// points at the commit (or, rarely, at another tag).
    async fn github_peel(&self, repo: &Repo, object: &Value) -> Result<String, ForgeError> {
        let mut sha = text(&object["sha"]);
        let mut kind = text(&object["type"]);
        for _ in 0..4 {
            if kind != "tag" {
                break;
            }
            let raw = self
                .call(Method::GET, repo, &["git", "tags", &sha], None)
                .await?;
            sha = text(&raw["object"]["sha"]);
            kind = text(&raw["object"]["type"]);
        }
        Ok(sha)
    }

    /// Creates the tag; annotated when `new.message` is set. An existing tag is the forge's
    /// refusal (409 or 422); [`ensure_tag`] turns that into "already there".
    pub async fn create_tag(&self, repo: &Repo, new: &NewTag) -> Result<TagRef, ForgeError> {
        if let Some(reason) = tag_name_problem(&new.name) {
            return Err(invalid(reason));
        }
        if !valid_sha(&new.commit) {
            return Err(invalid("the commit must be a SHA of 7 to 64 hex digits"));
        }
        let message = new.message.as_deref().filter(|m| !m.trim().is_empty());
        let commit = match self.kind {
            ForgeKind::Gitea => {
                let body = json!({
                    "tag_name": new.name,
                    "target": new.commit,
                    "message": message.unwrap_or_default(),
                });
                let raw = self
                    .call(Method::POST, repo, &["tags"], Some(&body))
                    .await?;
                raw["commit"]["sha"]
                    .as_str()
                    .map_or_else(|| new.commit.clone(), str::to_owned)
            }
            ForgeKind::GitLab => {
                let mut body = json!({"tag_name": new.name, "ref": new.commit});
                if let Some(message) = message {
                    body["message"] = json!(message);
                }
                let raw = self
                    .call(Method::POST, repo, &["repository", "tags"], Some(&body))
                    .await?;
                raw["commit"]["id"]
                    .as_str()
                    .map_or_else(|| new.commit.clone(), str::to_owned)
            }
            ForgeKind::GitHub => {
                // The git-data API: an annotated tag is a tag object plus the ref to it, a
                // lightweight tag only the ref to the commit.
                let target = match message {
                    Some(message) => {
                        let body = json!({
                            "tag": new.name,
                            "message": message,
                            "object": new.commit,
                            "type": "commit",
                        });
                        let raw = self
                            .call(Method::POST, repo, &["git", "tags"], Some(&body))
                            .await?;
                        text(&raw["sha"])
                    }
                    None => new.commit.clone(),
                };
                let body = json!({"ref": format!("refs/tags/{}", new.name), "sha": target});
                let raw = self
                    .call(Method::POST, repo, &["git", "refs"], Some(&body))
                    .await?;
                if raw["object"]["type"].as_str() == Some("commit") {
                    text(&raw["object"]["sha"])
                } else {
                    new.commit.clone()
                }
            }
        };
        Ok(TagRef {
            name: new.name.clone(),
            commit,
        })
    }

    /// When tag `name` was made, as the forge writes it (RFC 3339): the tagger's date of an
    /// annotated tag, else its commit's date; `None` without a tag or a date.
    pub async fn tag_date(&self, repo: &Repo, name: &str) -> Result<Option<String>, ForgeError> {
        if let Some(reason) = tag_name_problem(name) {
            return Err(invalid(reason));
        }
        let date = match self.kind {
            // Forgejo/Gitea give the tagger's date of an annotated tag as `commit.created`.
            ForgeKind::Gitea => {
                let mut path = vec!["tags"];
                path.extend(name.split('/'));
                found(self.call(Method::GET, repo, &path, None).await)?
                    .map(|raw| text(&raw["commit"]["created"]))
            }
            ForgeKind::GitLab => found(
                self.call(Method::GET, repo, &["repository", "tags", name], None)
                    .await,
            )?
            .map(|raw| {
                raw["created_at"]
                    .as_str()
                    .map_or_else(|| text(&raw["commit"]["committed_date"]), str::to_owned)
            }),
            ForgeKind::GitHub => {
                let mut path = vec!["git", "ref", "tags"];
                path.extend(name.split('/'));
                match found(self.call(Method::GET, repo, &path, None).await)? {
                    None => None,
                    Some(raw) => {
                        let sha = text(&raw["object"]["sha"]);
                        if text(&raw["object"]["type"]) == "tag" {
                            let tag = self
                                .call(Method::GET, repo, &["git", "tags", &sha], None)
                                .await?;
                            Some(text(&tag["tagger"]["date"]))
                        } else {
                            let commit = self
                                .call(Method::GET, repo, &["commits", &sha], None)
                                .await?;
                            Some(text(&commit["commit"]["committer"]["date"]))
                        }
                    }
                }
            }
        };
        Ok(date.filter(|d| !d.is_empty()))
    }

    /// How many commits `head` has that `base` has not (`base` and `head` are SHAs); `None` when
    /// the forge cannot compare them. Forgejo/Gitea and GitHub `…/compare/{base}...{head}`,
    /// GitLab `…/repository/compare?from=…&to=…`.
    pub async fn commits_ahead(
        &self,
        repo: &Repo,
        base: &str,
        head: &str,
    ) -> Result<Option<u64>, ForgeError> {
        let raw = self.compare(repo, base, head).await?;
        Ok(raw.and_then(|raw| match self.kind {
            ForgeKind::GitHub => raw["ahead_by"].as_u64(),
            ForgeKind::Gitea => raw["total_commits"].as_u64(),
            ForgeKind::GitLab => raw["commits"].as_array().map(|c| c.len() as u64),
        }))
    }

    /// The paths the compare call of [`Self::commits_ahead`] names for `base...head` (both
    /// SHAs); `None` when the forge cannot compare them. A rename names both paths. GitHub and
    /// GitLab list the net change against the merge base; Forgejo/Gitea list the files of every
    /// commit in the range, merges of the base into `head` included, so this is a superset.
    /// The forges cut long lists (GitHub at 300 files). Meant for hints where too much is
    /// harmless (do two branches meet, #1576; did covered files change since a check). A
    /// decision about a pull request uses [`super::ForgeAdapter::pull_files`] (#3001).
    pub async fn changed_files(
        &self,
        repo: &Repo,
        base: &str,
        head: &str,
    ) -> Result<Option<Vec<String>>, ForgeError> {
        let raw = self.compare(repo, base, head).await?;
        Ok(raw.map(|raw| compared_files(self.kind, &raw)))
    }

    async fn compare(
        &self,
        repo: &Repo,
        base: &str,
        head: &str,
    ) -> Result<Option<Value>, ForgeError> {
        if !valid_sha(base) || !valid_sha(head) {
            return Err(invalid("the commit must be a SHA of 7 to 64 hex digits"));
        }
        let raw = match self.kind {
            ForgeKind::GitLab => {
                let query = [
                    ("from", base.to_owned()),
                    ("to", head.to_owned()),
                    ("straight", "false".to_owned()),
                ];
                let url = self.url(repo, &["repository", "compare"], &query)?;
                found(async { self.http.send(Method::GET, url, None).await?.json() }.await)?
            }
            _ => {
                let range = format!("{base}...{head}");
                found(
                    self.call(Method::GET, repo, &["compare", &range], None)
                        .await,
                )?
            }
        };
        Ok(raw)
    }

    /// Replaces tag `new.name` with one on `new.commit` (annotated with a message). GitHub moves
    /// the ref (`PATCH …/git/refs/tags/{tag}` with `force`), Forgejo/Gitea and GitLab delete the
    /// tag and create it again. Only for a tag without a release; [`replace_tag`] checks that.
    pub async fn move_tag(&self, repo: &Repo, new: &NewTag) -> Result<TagRef, ForgeError> {
        if let Some(reason) = tag_name_problem(&new.name) {
            return Err(invalid(reason));
        }
        if !valid_sha(&new.commit) {
            return Err(invalid("the commit must be a SHA of 7 to 64 hex digits"));
        }
        match self.kind {
            ForgeKind::GitHub => {
                let message = new.message.as_deref().filter(|m| !m.trim().is_empty());
                let target = match message {
                    Some(message) => {
                        let body = json!({
                            "tag": new.name,
                            "message": message,
                            "object": new.commit,
                            "type": "commit",
                        });
                        let raw = self
                            .call(Method::POST, repo, &["git", "tags"], Some(&body))
                            .await?;
                        text(&raw["sha"])
                    }
                    None => new.commit.clone(),
                };
                let mut path = vec!["git", "refs", "tags"];
                path.extend(new.name.split('/'));
                let body = json!({"sha": target, "force": true});
                self.call(Method::PATCH, repo, &path, Some(&body)).await?;
                Ok(TagRef {
                    name: new.name.clone(),
                    commit: new.commit.clone(),
                })
            }
            kind => {
                let mut path = if kind == ForgeKind::GitLab {
                    vec!["repository", "tags"]
                } else {
                    vec!["tags"]
                };
                if kind == ForgeKind::GitLab {
                    path.push(&new.name);
                } else {
                    path.extend(new.name.split('/'));
                }
                // A 204 has no body: send, do not decode.
                self.http
                    .send(Method::DELETE, self.url(repo, &path, &[])?, None)
                    .await?;
                self.create_tag(repo, new).await
            }
        }
    }

    /// The release of `tag`, drafts included; `None` when there is none.
    pub async fn release_by_tag(
        &self,
        repo: &Repo,
        tag: &str,
    ) -> Result<Option<ForgeRelease>, ForgeError> {
        if let Some(reason) = tag_name_problem(tag) {
            return Err(invalid(reason));
        }
        let suffix: &[&str] = if self.kind == ForgeKind::GitLab {
            &["releases", tag]
        } else {
            &["releases", "tags", tag]
        };
        if let Some(raw) = found(self.call(Method::GET, repo, suffix, None).await)? {
            return release_from(&raw, self.kind).map(Some);
        }
        if self.kind == ForgeKind::GitLab {
            return Ok(None);
        }
        // A draft has no tag yet, so GitHub (and older Forgejo/Gitea) do not find it by tag: look
        // through the list, which shows drafts to accounts that may write.
        let size = if self.kind == ForgeKind::Gitea {
            "limit"
        } else {
            "per_page"
        };
        let all: Vec<Value> = collect_pages(|page| async move {
            let query = [(size, PAGE_LIMIT.to_string()), ("page", page.to_string())];
            let reply = self
                .http
                .send(Method::GET, self.url(repo, &["releases"], &query)?, None)
                .await?;
            Ok(Page {
                has_next: reply.link_has_next(),
                items: reply.json()?,
            })
        })
        .await?;
        all.iter()
            .find(|raw| raw["tag_name"].as_str() == Some(tag))
            .map(|raw| release_from(raw, self.kind))
            .transpose()
    }

    /// Creates a release (a draft where the forge has drafts). GitLab refuses a draft with
    /// [`NO_DRAFTS`] before anything is sent.
    pub async fn create_release(
        &self,
        repo: &Repo,
        new: &NewRelease,
    ) -> Result<ForgeRelease, ForgeError> {
        if let Some(reason) = tag_name_problem(&new.tag) {
            return Err(invalid(reason));
        }
        if let Some(target) = &new.target
            && !valid_sha(target)
        {
            return Err(invalid("the commit must be a SHA of 7 to 64 hex digits"));
        }
        let body = if self.kind == ForgeKind::GitLab {
            if new.draft {
                return Err(no_drafts());
            }
            let mut body = json!({
                "tag_name": new.tag,
                "name": new.name,
                "description": new.body,
            });
            if let Some(target) = &new.target {
                body["ref"] = json!(target);
            }
            if let Some(milestone) = &new.milestone {
                body["milestones"] = json!([milestone]);
            }
            body
        } else {
            let mut body = json!({
                "tag_name": new.tag,
                "name": new.name,
                "body": new.body,
                "draft": new.draft,
                "prerelease": new.prerelease,
            });
            if let Some(target) = &new.target {
                body["target_commitish"] = json!(target);
            }
            body
        };
        let raw = self
            .call(Method::POST, repo, &["releases"], Some(&body))
            .await?;
        release_from(&raw, self.kind)
    }

    /// Changes name, notes, draft or pre-release state of `release`. On GitLab only name and
    /// notes exist: making it a draft is refused, publishing is already true.
    pub async fn edit_release(
        &self,
        repo: &Repo,
        release: &ForgeRelease,
        edit: &ReleaseEdit,
    ) -> Result<ForgeRelease, ForgeError> {
        if edit.is_empty() {
            return Ok(release.clone());
        }
        let mut body = Value::Object(Map::new());
        if let Some(name) = &edit.name {
            body["name"] = json!(name);
        }
        let raw = if self.kind == ForgeKind::GitLab {
            if edit.draft == Some(true) {
                return Err(no_drafts());
            }
            if let Some(notes) = &edit.body {
                body["description"] = json!(notes);
            }
            if body.as_object().is_some_and(Map::is_empty) {
                return Ok(release.clone());
            }
            self.call(Method::PUT, repo, &["releases", &release.tag], Some(&body))
                .await?
        } else {
            if let Some(notes) = &edit.body {
                body["body"] = json!(notes);
            }
            if let Some(draft) = edit.draft {
                body["draft"] = json!(draft);
            }
            if let Some(prerelease) = edit.prerelease {
                body["prerelease"] = json!(prerelease);
            }
            self.call(
                Method::PATCH,
                repo,
                &["releases", &release.id.to_string()],
                Some(&body),
            )
            .await?
        };
        release_from(&raw, self.kind)
    }
}

// ---------------------------------------------------------------------------------------------
// Release automations (#1145): merged pulls of a milestone, branch heads, one file per commit
// ---------------------------------------------------------------------------------------------

/// A merged pull request of a release milestone, for the notes (#1145).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, serde::Deserialize)]
pub struct ReleasePull {
    pub number: u64,
    pub title: String,
    pub labels: Vec<String>,
    pub html_url: String,
}

/// A file as one branch has it: its text and the blob id the forge needs to replace it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RepoFile {
    pub content: String,
    pub sha: String,
}

/// One entry at the top of a repository (#2062: the interview's repository profile): its name,
/// whether it is a folder and whether it is a symbolic link (#2241: a linked context file is
/// curated where it points to, not through the link).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RepoEntry {
    pub name: String,
    pub dir: bool,
    pub link: bool,
}

/// Most entries [`ReleaseApi::root_entries`] reads: one page, enough for any project's top.
pub const ROOT_ENTRIES_LIMIT: usize = 100;

/// One file written as one commit on a new branch `branch` started from `base` (whose head is
/// `base_commit`); `existing` is the blob id of the file on `base`, `None` to create it. The base
/// branch itself is never written.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileCommit {
    pub base: String,
    pub base_commit: String,
    pub branch: String,
    pub path: String,
    pub content: String,
    pub message: String,
    pub existing: Option<String>,
}

/// Several files written as one change on a new branch `branch` started from `base` (#2241):
/// each [`FileChange`] creates a file (`existing` is `None`) or replaces it (`existing` is its
/// blob id on `base`). The base branch itself is never written.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FilesCommit {
    pub base: String,
    pub base_commit: String,
    pub branch: String,
    pub message: String,
    pub files: Vec<FileChange>,
}

/// One file of a [`FilesCommit`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileChange {
    pub path: String,
    pub content: String,
    pub existing: Option<String>,
}

/// Why `path` is no file path a release step may write (relative, `/` between folders, no
/// empty parts, `.` or `..`); `None` when it is fine.
#[must_use]
pub fn file_path_problem(path: &str) -> Option<&'static str> {
    if path.trim().is_empty() {
        return Some("the file needs a path");
    }
    if path.starts_with('/') || path.contains('\\') || path.contains(':') {
        return Some("the file path must be relative to the repository, with / between folders");
    }
    if path
        .split('/')
        .any(|p| p.is_empty() || p == "." || p == "..")
    {
        return Some("the file path must not contain empty parts, . or ..");
    }
    None
}

impl ReleaseApi<'_> {
    const fn size_key(&self) -> &'static str {
        if matches!(self.kind, ForgeKind::Gitea) {
            "limit"
        } else {
            "per_page"
        }
    }

    async fn pages(
        &self,
        repo: &Repo,
        suffix: &[&str],
        extra: &[(&'static str, String)],
    ) -> Result<Vec<Value>, ForgeError> {
        collect_pages(|page| async move {
            let mut query = vec![
                (self.size_key(), PAGE_LIMIT.to_string()),
                ("page", page.to_string()),
            ];
            query.extend(extra.iter().cloned());
            let reply = self
                .http
                .send(Method::GET, self.url(repo, suffix, &query)?, None)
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

    /// The merged pull requests of `milestone`, every page: the closed pulls of the issue list on
    /// Forgejo/Gitea (`type=pulls`, `pull_request.merged`) and GitHub (`pull_request.merged_at`),
    /// the merged merge requests on GitLab.
    pub async fn merged_pulls(
        &self,
        repo: &Repo,
        milestone: &Milestone,
    ) -> Result<Vec<ReleasePull>, ForgeError> {
        let filter = milestone_filter(self.kind, milestone);
        let raw = match self.kind {
            ForgeKind::GitLab => {
                self.pages(
                    repo,
                    &["merge_requests"],
                    &[("state", "merged".into()), filter],
                )
                .await?
            }
            ForgeKind::Gitea => {
                self.pages(
                    repo,
                    &["issues"],
                    &[("state", "closed".into()), ("type", "pulls".into()), filter],
                )
                .await?
            }
            ForgeKind::GitHub => {
                self.pages(repo, &["issues"], &[("state", "closed".into()), filter])
                    .await?
            }
        };
        let merged = |raw: &Value| match self.kind {
            ForgeKind::GitLab => true,
            ForgeKind::Gitea => raw["pull_request"]["merged"].as_bool().unwrap_or(false),
            ForgeKind::GitHub => !raw["pull_request"]["merged_at"].is_null(),
        };
        Ok(raw
            .iter()
            .filter(|raw| merged(raw))
            .filter_map(|raw| {
                let number = if self.kind == ForgeKind::GitLab {
                    raw["iid"].as_u64()
                } else {
                    raw["number"].as_u64()
                }?;
                let labels = raw["labels"]
                    .as_array()
                    .map(|all| {
                        all.iter()
                            .filter_map(|l| l.as_str().or_else(|| l["name"].as_str()))
                            .map(str::to_owned)
                            .collect()
                    })
                    .unwrap_or_default();
                Some(ReleasePull {
                    number,
                    title: text(&raw["title"]),
                    labels,
                    html_url: raw["html_url"]
                        .as_str()
                        .or_else(|| raw["web_url"].as_str())
                        .unwrap_or_default()
                        .to_owned(),
                })
            })
            .collect())
    }

    /// The commit at the head of `branch`; `None` when there is no such branch.
    pub async fn branch_head(
        &self,
        repo: &Repo,
        branch: &str,
    ) -> Result<Option<String>, ForgeError> {
        if branch.trim().is_empty() {
            return Err(invalid("the branch needs a name"));
        }
        let raw = if self.kind == ForgeKind::GitLab {
            found(
                self.call(Method::GET, repo, &["repository", "branches", branch], None)
                    .await,
            )?
        } else {
            let mut path = vec!["branches"];
            path.extend(branch.split('/'));
            found(self.call(Method::GET, repo, &path, None).await)?
        };
        Ok(raw.and_then(|raw| {
            raw["commit"]["id"]
                .as_str()
                .or_else(|| raw["commit"]["sha"].as_str())
                .filter(|s| !s.is_empty())
                .map(str::to_owned)
        }))
    }

    /// The file `path` on `git_ref`; `None` when it does not exist there.
    pub async fn file(
        &self,
        repo: &Repo,
        path: &str,
        git_ref: &str,
    ) -> Result<Option<RepoFile>, ForgeError> {
        use base64::Engine as _;
        if let Some(reason) = file_path_problem(path) {
            return Err(invalid(reason));
        }
        let query = [("ref", git_ref.to_owned())];
        let url = if self.kind == ForgeKind::GitLab {
            self.url(repo, &["repository", "files", path], &query)?
        } else {
            let mut parts = vec!["contents"];
            parts.extend(path.split('/'));
            self.url(repo, &parts, &query)?
        };
        let raw: Value = match self.http.send(Method::GET, url, None).await {
            Ok(reply) => reply.json()?,
            Err(ForgeError::NotFound) => return Ok(None),
            Err(err) => return Err(err),
        };
        if raw.is_array() {
            return Err(invalid("the path is a folder, not a file"));
        }
        let encoded: String = text(&raw["content"])
            .chars()
            .filter(|c| !c.is_whitespace())
            .collect();
        let bytes = base64::engine::general_purpose::STANDARD
            .decode(encoded)
            .map_err(|_| ForgeError::Decode("file content is not base64".into()))?;
        let content = String::from_utf8(bytes)
            .map_err(|_| ForgeError::Decode("the file is not UTF-8 text".into()))?;
        let sha = raw["sha"]
            .as_str()
            .or_else(|| raw["blob_id"].as_str())
            .unwrap_or_default()
            .to_owned();
        Ok(Some(RepoFile { content, sha }))
    }

    /// The entries at the top of the repository on `git_ref`, at most [`ROOT_ENTRIES_LIMIT`]
    /// (one page): Forgejo/Gitea and GitHub `contents`, GitLab `repository/tree`. Read only.
    pub async fn root_entries(
        &self,
        repo: &Repo,
        git_ref: &str,
    ) -> Result<Vec<RepoEntry>, ForgeError> {
        self.directory_entries(repo, git_ref, "").await
    }

    pub async fn context_root_entries(
        &self,
        repo: &Repo,
        commit: &str,
    ) -> Result<Vec<RepoEntry>, ForgeError> {
        let query = [("ref", commit.to_owned())];
        let (items, name_field): (Vec<Value>, _) = match self.kind {
            ForgeKind::Gitea => {
                let url = self.url(repo, &["contents"], &query)?;
                (self.http.get_json(url).await?, "name")
            }
            ForgeKind::GitLab => (
                self.pages(repo, &["repository", "tree"], &query).await?,
                "name",
            ),
            ForgeKind::GitHub => {
                let commit = self
                    .call(Method::GET, repo, &["git", "commits", commit], None)
                    .await?;
                let tree = commit["tree"]["sha"]
                    .as_str()
                    .ok_or_else(|| ForgeError::Decode("commit has no tree".into()))?;
                let mut tree = self
                    .call(Method::GET, repo, &["git", "trees", tree], None)
                    .await?;
                if tree["truncated"].as_bool() == Some(true) {
                    return Err(ForgeError::Decode("incomplete repository tree".into()));
                }
                let items = serde_json::from_value(tree["tree"].take()).map_err(|_| {
                    ForgeError::Decode("the top of the repository is no list".into())
                })?;
                (items, "path")
            }
        };
        Ok(items
            .iter()
            .filter_map(|item| {
                let name = item[name_field].as_str()?;
                let kind = item["type"].as_str()?;
                Some(RepoEntry {
                    name: name.to_owned(),
                    dir: !matches!(kind, "file" | "blob" | "symlink"),
                    link: kind == "symlink" || item["mode"].as_str() == Some("120000"),
                })
            })
            .collect())
    }

    pub async fn directory_entries(
        &self,
        repo: &Repo,
        git_ref: &str,
        path: &str,
    ) -> Result<Vec<RepoEntry>, ForgeError> {
        if !path.is_empty() && file_path_problem(path).is_some() {
            return Err(invalid("invalid repository directory"));
        }
        let mut query = vec![("ref", git_ref.to_owned())];
        let url = if self.kind == ForgeKind::GitLab {
            if !path.is_empty() {
                query.push(("path", path.to_owned()));
            }
            query.push(("per_page", ROOT_ENTRIES_LIMIT.to_string()));
            self.url(repo, &["repository", "tree"], &query)?
        } else {
            let parts: Vec<_> = std::iter::once("contents")
                .chain(path.split('/').filter(|p| !p.is_empty()))
                .collect();
            self.url(repo, &parts, &query)?
        };
        let raw: Value = self.http.send(Method::GET, url, None).await?.json()?;
        let list = raw
            .as_array()
            .ok_or_else(|| ForgeError::Decode("the top of the repository is no list".into()))?;
        Ok(list
            .iter()
            .filter_map(|item| {
                let name = item["name"].as_str()?.to_owned();
                let kind = item["type"].as_str().unwrap_or_default();
                (!name.is_empty()).then_some(RepoEntry {
                    name,
                    dir: matches!(kind, "dir" | "tree"),
                    link: kind == "symlink" || item["mode"].as_str() == Some("120000"),
                })
            })
            .take(ROOT_ENTRIES_LIMIT)
            .collect())
    }

    /// Writes `commit.path` as one commit on the new branch `commit.branch` started from
    /// `commit.base`: Forgejo/Gitea `contents` with `new_branch`, GitHub a branch ref and then
    /// `contents` on it, GitLab one `repository/commits` with `start_branch`. A branch that is the
    /// base is refused before anything is sent.
    pub async fn commit_file(&self, repo: &Repo, commit: &FileCommit) -> Result<(), ForgeError> {
        use base64::Engine as _;
        if let Some(reason) = file_path_problem(&commit.path) {
            return Err(invalid(reason));
        }
        if commit.branch.trim().is_empty() || commit.branch == commit.base {
            return Err(invalid(
                "the change goes on a new branch, never on the base branch",
            ));
        }
        let encoded = base64::engine::general_purpose::STANDARD.encode(&commit.content);
        let mut parts = vec!["contents"];
        parts.extend(commit.path.split('/'));
        match self.kind {
            ForgeKind::Gitea => {
                let mut body = json!({
                    "content": encoded,
                    "message": commit.message,
                    "branch": commit.base,
                    "new_branch": commit.branch,
                });
                let method = if let Some(sha) = &commit.existing {
                    body["sha"] = json!(sha);
                    Method::PUT
                } else {
                    Method::POST
                };
                self.call(method, repo, &parts, Some(&body)).await?;
            }
            ForgeKind::GitHub => {
                if !valid_sha(&commit.base_commit) {
                    return Err(invalid("the base commit must be a SHA"));
                }
                let body = json!({
                    "ref": format!("refs/heads/{}", commit.branch),
                    "sha": commit.base_commit,
                });
                self.call(Method::POST, repo, &["git", "refs"], Some(&body))
                    .await?;
                let mut body = json!({
                    "content": encoded,
                    "message": commit.message,
                    "branch": commit.branch,
                });
                if let Some(sha) = &commit.existing {
                    body["sha"] = json!(sha);
                }
                self.call(Method::PUT, repo, &parts, Some(&body)).await?;
            }
            ForgeKind::GitLab => {
                let action = if commit.existing.is_some() {
                    "update"
                } else {
                    "create"
                };
                let body = json!({
                    "branch": commit.branch,
                    "start_branch": commit.base,
                    "commit_message": commit.message,
                    "actions": [{
                        "action": action,
                        "file_path": commit.path,
                        "content": commit.content,
                    }],
                });
                self.call(Method::POST, repo, &["repository", "commits"], Some(&body))
                    .await?;
            }
        }
        Ok(())
    }

    /// Writes `commit.files` on the new branch `commit.branch` started from `commit.base`
    /// (#2241): Forgejo/Gitea one `contents` change with `new_branch` (one commit), GitHub a
    /// branch ref and then one `contents` write per file, GitLab one `repository/commits` with
    /// an action per file. A branch that is the base, no file or a bad path is refused before
    /// anything is sent.
    pub async fn commit_files(&self, repo: &Repo, commit: &FilesCommit) -> Result<(), ForgeError> {
        use base64::Engine as _;
        if commit.files.is_empty() {
            return Err(invalid("the change has no file"));
        }
        if let Some(reason) = commit.files.iter().find_map(|f| file_path_problem(&f.path)) {
            return Err(invalid(reason));
        }
        if commit.branch.trim().is_empty() || commit.branch == commit.base {
            return Err(invalid(
                "the change goes on a new branch, never on the base branch",
            ));
        }
        let encode = |text: &str| base64::engine::general_purpose::STANDARD.encode(text);
        match self.kind {
            ForgeKind::Gitea => {
                let files: Vec<Value> = commit
                    .files
                    .iter()
                    .map(|f| {
                        let mut file = json!({
                            "operation": if f.existing.is_some() { "update" } else { "create" },
                            "path": f.path,
                            "content": encode(&f.content),
                        });
                        if let Some(sha) = &f.existing {
                            file["sha"] = json!(sha);
                        }
                        file
                    })
                    .collect();
                let body = json!({
                    "message": commit.message,
                    "branch": commit.base,
                    "new_branch": commit.branch,
                    "files": files,
                });
                self.call(Method::POST, repo, &["contents"], Some(&body))
                    .await?;
            }
            ForgeKind::GitHub => {
                if !valid_sha(&commit.base_commit) {
                    return Err(invalid("the base commit must be a SHA"));
                }
                let body = json!({
                    "ref": format!("refs/heads/{}", commit.branch),
                    "sha": commit.base_commit,
                });
                self.call(Method::POST, repo, &["git", "refs"], Some(&body))
                    .await?;
                for file in &commit.files {
                    let mut parts = vec!["contents"];
                    parts.extend(file.path.split('/'));
                    let mut body = json!({
                        "content": encode(&file.content),
                        "message": commit.message,
                        "branch": commit.branch,
                    });
                    if let Some(sha) = &file.existing {
                        body["sha"] = json!(sha);
                    }
                    self.call(Method::PUT, repo, &parts, Some(&body)).await?;
                }
            }
            ForgeKind::GitLab => {
                let actions: Vec<Value> = commit
                    .files
                    .iter()
                    .map(|f| {
                        json!({
                            "action": if f.existing.is_some() { "update" } else { "create" },
                            "file_path": f.path,
                            "content": f.content,
                        })
                    })
                    .collect();
                let body = json!({
                    "branch": commit.branch,
                    "start_branch": commit.base,
                    "commit_message": commit.message,
                    "actions": actions,
                });
                self.call(Method::POST, repo, &["repository", "commits"], Some(&body))
                    .await?;
            }
        }
        Ok(())
    }
}

/// The filter that lists the issues of `milestone`: Forgejo/Gitea take names or ids in
/// `milestones` (names first, so the title is sent unless it holds the list's comma), GitHub the
/// number in `milestone`, GitLab the title in `milestone` (group milestones included).
#[must_use]
pub fn milestone_filter(kind: ForgeKind, milestone: &Milestone) -> (&'static str, String) {
    match kind {
        ForgeKind::Gitea if milestone.title.contains(',') => {
            ("milestones", milestone.id.to_string())
        }
        ForgeKind::Gitea => ("milestones", milestone.title.clone()),
        ForgeKind::GitHub => ("milestone", milestone.id.to_string()),
        ForgeKind::GitLab => ("milestone", milestone.title.clone()),
    }
}

fn release_from(raw: &Value, kind: ForgeKind) -> Result<ForgeRelease, ForgeError> {
    let tag = raw["tag_name"]
        .as_str()
        .ok_or_else(|| ForgeError::Decode("release without a tag".into()))?
        .to_owned();
    Ok(if kind == ForgeKind::GitLab {
        ForgeRelease {
            id: 0,
            name: text(&raw["name"]),
            body: text(&raw["description"]),
            draft: false,
            prerelease: false,
            html_url: text(&raw["_links"]["self"]),
            tag,
        }
    } else {
        ForgeRelease {
            id: raw["id"]
                .as_u64()
                .ok_or_else(|| ForgeError::Decode("release without an id".into()))?,
            name: text(&raw["name"]),
            body: text(&raw["body"]),
            draft: raw["draft"].as_bool().unwrap_or(false),
            prerelease: raw["prerelease"].as_bool().unwrap_or(false),
            html_url: text(&raw["html_url"]),
            tag,
        }
    })
}

fn text(value: &Value) -> String {
    value.as_str().unwrap_or_default().to_owned()
}

/// A 404 is "there is none".
fn found<T>(result: Result<T, ForgeError>) -> Result<Option<T>, ForgeError> {
    match result {
        Ok(value) => Ok(Some(value)),
        Err(ForgeError::NotFound) => Ok(None),
        Err(err) => Err(err),
    }
}

fn invalid(reason: &str) -> ForgeError {
    ForgeError::Rejected {
        status: 400,
        message: reason.to_owned(),
    }
}

fn no_drafts() -> ForgeError {
    ForgeError::Rejected {
        status: 501,
        message: NO_DRAFTS.to_owned(),
    }
}

fn valid_date(date: &str) -> bool {
    let bytes = date.as_bytes();
    if bytes.len() != 10 || bytes[4] != b'-' || bytes[7] != b'-' {
        return false;
    }
    let (Ok(year), Ok(month), Ok(day)) = (
        date[..4].parse::<i32>(),
        date[5..7].parse::<u8>(),
        date[8..].parse::<u8>(),
    ) else {
        return false;
    };
    time::Month::try_from(month)
        .ok()
        .is_some_and(|month| time::Date::from_calendar_date(year, month, day).is_ok())
}

/// The paths of a compare answer: GitHub and newer Forgejo/Gitea list `files`, older
/// Forgejo/Gitea only the files of each commit, GitLab `diffs`. Forgejo/Gitea collect them per
/// commit, so they are not the net change ([`ReleaseApi::changed_files`]).
fn compared_files(kind: ForgeKind, raw: &Value) -> Vec<String> {
    let mut files = std::collections::BTreeSet::new();
    let mut add = |list: &Value, keys: &[&str]| {
        for entry in list.as_array().into_iter().flatten() {
            for key in keys {
                if let Some(path) = entry[*key].as_str().filter(|p| !p.is_empty()) {
                    files.insert(path.to_owned());
                }
            }
        }
    };
    match kind {
        ForgeKind::GitLab => add(&raw["diffs"], &["new_path", "old_path"]),
        ForgeKind::GitHub | ForgeKind::Gitea => {
            add(&raw["files"], &["filename", "previous_filename"]);
            if raw["files"].as_array().is_none_or(Vec::is_empty) {
                for commit in raw["commits"].as_array().into_iter().flatten() {
                    add(&commit["files"], &["filename"]);
                }
            }
        }
    }
    files.into_iter().collect()
}

fn valid_sha(sha: &str) -> bool {
    (7..=64).contains(&sha.len()) && sha.chars().all(|c| c.is_ascii_hexdigit())
}

/// Why `name` cannot be a tag (git's ref-name rules), or `None` when it can.
#[must_use]
pub fn tag_name_problem(name: &str) -> Option<&'static str> {
    let bad = name.is_empty()
        || name.len() > 200
        || name.starts_with(['-', '/', '.'])
        || name.ends_with(['/', '.'])
        || name.ends_with(".lock")
        || name.contains("..")
        || name.contains("//")
        || name.contains("@{")
        || name == "@"
        || name
            .chars()
            .any(|c| c.is_control() || c.is_whitespace() || "~^:?*[\\".contains(c));
    bad.then_some("the tag name is not a valid git tag name")
}

/// The first seven digits of a SHA, as the short form shows it.
#[must_use]
pub fn short_sha(sha: &str) -> String {
    sha.chars().take(7).collect()
}

/// Two SHAs name the same commit: equal, or one abbreviates the other (at least 7 digits).
pub(crate) fn same_commit(a: &str, b: &str) -> bool {
    let (a, b) = (a.to_ascii_lowercase(), b.to_ascii_lowercase());
    let (short, long) = if a.len() <= b.len() { (a, b) } else { (b, a) };
    short.len() >= 7 && long.starts_with(&short)
}

// ---------------------------------------------------------------------------------------------
// Errors that say what to do
// ---------------------------------------------------------------------------------------------

/// What a release step was doing, for [`ReleaseError`] texts and the right a 403 points to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    ReadMilestones,
    WriteMilestones,
    ReadTags,
    CreateTag,
    ReadReleases,
    WriteRelease,
    /// The issues and pull requests of a milestone (#1145).
    ReadIssues,
    /// Branches and files (#1145).
    ReadFiles,
    /// A file on a new branch and its pull request (#1145).
    WriteFiles,
}

impl Action {
    const fn verb(self) -> &'static str {
        match self {
            Self::ReadMilestones => "read milestones",
            Self::WriteMilestones => "change milestones",
            Self::ReadTags => "read tags",
            Self::CreateTag => "create tags",
            Self::ReadReleases => "read releases",
            Self::WriteRelease => "create or edit releases",
            Self::ReadIssues => "read issues and pull requests",
            Self::ReadFiles => "read branches and files",
            Self::WriteFiles => "push a branch and open a pull request",
        }
    }

    const fn what(self) -> &'static str {
        match self {
            Self::ReadMilestones | Self::WriteMilestones => "the repository or the milestone",
            Self::ReadTags | Self::CreateTag => "the repository, the tag or the commit",
            Self::ReadReleases | Self::WriteRelease => "the repository or the release",
            Self::ReadIssues => "the repository or the milestone",
            Self::ReadFiles | Self::WriteFiles => "the repository, the branch or the file",
        }
    }

    const fn right(self) -> Right {
        match self {
            Self::ReadMilestones | Self::WriteMilestones | Self::ReadIssues => Right::Issues,
            Self::ReadFiles | Self::WriteFiles => Right::Push,
            _ => Right::Releases,
        }
    }
}

/// A release step that did not work, in words that say what to do. Never contains the token:
/// forge messages are scrubbed by the HTTP client before they get here.
#[derive(Debug, thiserror::Error)]
pub enum ReleaseError {
    /// 403: the token or the account's role lacks the right; `needs` names it for the forge.
    #[error("the account may not {action} on this repository; it needs {needs}")]
    MissingRight { action: &'static str, needs: String },
    /// 404: the repository, milestone, tag, commit or release is gone or not visible.
    #[error("{what} was not found, or the account cannot see it")]
    NotFound { what: &'static str },
    /// 400/405/409/422: the forge understood and refused.
    #[error("the forge refused to {action} ({status}): {reason}")]
    Refused {
        action: &'static str,
        status: u16,
        reason: String,
    },
    /// The tag exists on another commit; it is moved only when the user chose that
    /// ([`replace_tag`]). The app shows [`TagTaken`] instead of this text.
    #[error(
        "the tag {tag} exists already on another commit ({}, not {}); publish under the next \
         free version, release the existing tag, or move the tag",
        short_sha(existing),
        short_sha(wanted)
    )]
    TagConflict {
        tag: String,
        existing: String,
        wanted: String,
    },
    /// The release is published; Gitoodo does not change it unless asked to.
    #[error(
        "the release {tag} is already published; Gitoodo leaves published releases as they are"
    )]
    Published { tag: String },
    /// The tag was to be moved, but a forge release came to it meanwhile.
    #[error(
        "the tag {tag} has a forge release now, so Gitoodo does not move it; publish under the \
         next free version instead"
    )]
    TagReleased { tag: String },
    #[error("{}", NO_DRAFTS)]
    DraftsUnsupported,
    #[error("{}", GROUP_MILESTONE)]
    GroupMilestone,
    /// Input that cannot work (no title, a bad tag name or date).
    #[error("{0}")]
    Invalid(String),
    #[error(transparent)]
    Forge(ForgeError),
}

impl ReleaseError {
    /// Stable snake_case category for logs and the frontend.
    #[must_use]
    pub fn category(&self) -> &'static str {
        match self {
            Self::MissingRight { .. } => "missing_right",
            Self::NotFound { .. } => "not_found",
            Self::Refused { .. } => "refused",
            Self::TagConflict { .. } => "tag_conflict",
            Self::Published { .. } => "published",
            Self::TagReleased { .. } => "tag_released",
            Self::DraftsUnsupported => "drafts_unsupported",
            Self::GroupMilestone => "group_milestone",
            Self::Invalid(_) => "invalid",
            Self::Forge(err) => err.category(),
        }
    }
}

/// `err` of `action` on forge `kind` as a [`ReleaseError`].
#[must_use]
pub fn explain(kind: ForgeKind, action: Action, err: ForgeError) -> ReleaseError {
    match err {
        ForgeError::Forbidden { .. } => ReleaseError::MissingRight {
            action: action.verb(),
            needs: rights::need_text(kind, action.right()),
        },
        ForgeError::NotFound => ReleaseError::NotFound {
            what: action.what(),
        },
        ForgeError::Rejected { message, .. } if message == GROUP_MILESTONE => {
            ReleaseError::GroupMilestone
        }
        ForgeError::Rejected { message, .. } if message == NO_DRAFTS => {
            ReleaseError::DraftsUnsupported
        }
        ForgeError::Rejected {
            status: 400,
            message,
        } if is_own_check(&message) => ReleaseError::Invalid(message),
        ForgeError::Rejected { status, message } => ReleaseError::Refused {
            action: action.verb(),
            status,
            reason: refusal_reason(status, &message),
        },
        other => ReleaseError::Forge(other),
    }
}

/// Whether a 400 came from this module's own input checks rather than the forge.
fn is_own_check(message: &str) -> bool {
    [
        "a milestone needs a title",
        "the due date must be",
        "the commit must be",
        "the tag name is not",
    ]
    .iter()
    .any(|start| message.starts_with(start))
}

fn refusal_reason(status: u16, message: &str) -> String {
    let hint = match status {
        405 => {
            "the forge does not allow it on this repository (archived or mirrored, or the \
             feature is switched off)"
        }
        409 => "it conflicts with what is already there",
        422 => "the forge did not accept the values",
        _ => "the forge did not accept the request",
    };
    if message.is_empty() {
        hint.to_owned()
    } else if status == 405 {
        format!("{message}; {hint}")
    } else {
        message.to_owned()
    }
}

// ---------------------------------------------------------------------------------------------
// Forge-neutral release steps
// ---------------------------------------------------------------------------------------------

/// Whether forge `kind` has draft releases (GitLab has none).
#[must_use]
pub const fn supports_draft_releases(kind: ForgeKind) -> bool {
    !matches!(kind, ForgeKind::GitLab)
}

/// The milestones of `repo` that are releases, each with its version (see [`release_version`]).
///
/// # Errors
/// The forge's refusal as a [`ReleaseError`].
pub async fn release_milestones(
    adapter: &dyn ForgeAdapter,
    kind: ForgeKind,
    repo: &Repo,
) -> Result<Vec<(Milestone, String)>, ReleaseError> {
    let all = adapter
        .milestones(repo)
        .await
        .map_err(|e| explain(kind, Action::ReadMilestones, e))?;
    Ok(all
        .into_iter()
        .filter_map(|m| {
            let version = release_version(&m.title)?.to_owned();
            Some((m, version))
        })
        .collect())
}

/// Creates a milestone with description and due date.
///
/// # Errors
/// [`ReleaseError::Invalid`] for an empty title or a bad date, else the forge's refusal.
pub async fn create_milestone(
    adapter: &dyn ForgeAdapter,
    kind: ForgeKind,
    repo: &Repo,
    spec: &MilestoneSpec,
) -> Result<Milestone, ReleaseError> {
    adapter
        .create_milestone_with(repo, spec)
        .await
        .map_err(|e| explain(kind, Action::WriteMilestones, e))
}

/// Edits (renames, re-dates, closes, reopens) a milestone. A GitLab group milestone is refused
/// before anything is sent.
///
/// # Errors
/// [`ReleaseError::GroupMilestone`], [`ReleaseError::Invalid`] or the forge's refusal.
pub async fn edit_milestone(
    adapter: &dyn ForgeAdapter,
    kind: ForgeKind,
    repo: &Repo,
    milestone: &Milestone,
    edit: &MilestoneEdit,
) -> Result<Milestone, ReleaseError> {
    if kind == ForgeKind::GitLab && milestone.group_id.is_some() {
        return Err(ReleaseError::GroupMilestone);
    }
    adapter
        .edit_milestone(repo, milestone, edit)
        .await
        .map_err(|e| explain(kind, Action::WriteMilestones, e))
}

/// What [`ensure_tag`] found or did.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "outcome", rename_all = "snake_case")]
pub enum TagOutcome {
    Created {
        tag: TagRef,
    },
    /// The tag was there already on the same commit; nothing was written.
    Existing {
        tag: TagRef,
    },
    /// The tag was on commit `from` and now is on the release's commit ([`replace_tag`]).
    Moved {
        tag: TagRef,
        from: String,
    },
}

/// Creates the tag on `new.commit` unless it exists: on the same commit that is fine, on another
/// commit it is refused and the tag is left alone.
///
/// # Errors
/// [`ReleaseError::TagConflict`], [`ReleaseError::Invalid`] or the forge's refusal.
pub async fn ensure_tag(
    adapter: &dyn ForgeAdapter,
    kind: ForgeKind,
    repo: &Repo,
    new: &NewTag,
) -> Result<TagOutcome, ReleaseError> {
    if let Some(reason) = tag_name_problem(&new.name) {
        return Err(ReleaseError::Invalid(reason.to_owned()));
    }
    if !valid_sha(&new.commit) {
        return Err(ReleaseError::Invalid(
            "the commit must be a SHA of 7 to 64 hex digits".to_owned(),
        ));
    }
    let existing = adapter
        .tag(repo, &new.name)
        .await
        .map_err(|e| explain(kind, Action::ReadTags, e))?;
    if let Some(tag) = existing {
        return same_or_conflict(tag, &new.commit);
    }
    match adapter.create_tag(repo, new).await {
        Ok(tag) => Ok(TagOutcome::Created { tag }),
        // Created meanwhile (another run, a retried request): compare instead of failing.
        Err(err @ ForgeError::Rejected { .. }) => match adapter.tag(repo, &new.name).await {
            Ok(Some(tag)) => same_or_conflict(tag, &new.commit),
            _ => Err(explain(kind, Action::CreateTag, err)),
        },
        Err(err) => Err(explain(kind, Action::CreateTag, err)),
    }
}

fn same_or_conflict(tag: TagRef, wanted: &str) -> Result<TagOutcome, ReleaseError> {
    if same_commit(&tag.commit, wanted) {
        Ok(TagOutcome::Existing { tag })
    } else {
        Err(ReleaseError::TagConflict {
            tag: tag.name,
            existing: tag.commit,
            wanted: wanted.to_owned(),
        })
    }
}

/// The release of a taken tag, as [`check_tag`] reports it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TagRelease {
    pub draft: bool,
    /// As the API reported it; run it through [`super::url::rewrite_origin`] before showing it.
    pub html_url: String,
}

/// A version's tag that is already on another commit than the one to release.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TagTaken {
    pub tag: String,
    /// The commit the tag points at (full SHA; the app shows seven digits on demand).
    pub commit: String,
    /// The commit that was to be released.
    pub wanted: String,
    /// When the tag was made (RFC 3339), if the forge says.
    #[serde(default)]
    pub date: Option<String>,
    /// How many commits the wanted commit has that the tag's has not, if the forge can compare;
    /// 0 means the tag is on a later or unrelated commit.
    #[serde(default)]
    pub behind: Option<u64>,
    /// The forge release of the tag, if there is one: then the tag is published and stays.
    #[serde(default)]
    pub release: Option<TagRelease>,
}

/// What a version's tag looks like on the forge before anything is written.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum TagCheck {
    /// No such tag: it can be created.
    Free,
    /// The tag is on the commit to release already: nothing to do.
    Here,
    /// The tag is on another commit.
    Taken(TagTaken),
}

/// Looks at tag `tag` before a release writes anything: free, already on `wanted`, or taken
/// (then with its date, how far behind it is and its forge release). Date and distance are best
/// effort; a forge that cannot tell leaves them out. Reads only.
///
/// # Errors
/// [`ReleaseError::Invalid`] for a bad tag name or commit, else the forge's refusal to read the
/// tag or its release.
pub async fn check_tag(
    adapter: &dyn ForgeAdapter,
    kind: ForgeKind,
    repo: &Repo,
    tag: &str,
    wanted: &str,
) -> Result<TagCheck, ReleaseError> {
    if let Some(reason) = tag_name_problem(tag) {
        return Err(ReleaseError::Invalid(reason.to_owned()));
    }
    if !valid_sha(wanted) {
        return Err(ReleaseError::Invalid(
            "the commit must be a SHA of 7 to 64 hex digits".to_owned(),
        ));
    }
    let Some(found) = adapter
        .tag(repo, tag)
        .await
        .map_err(|e| explain(kind, Action::ReadTags, e))?
    else {
        return Ok(TagCheck::Free);
    };
    if same_commit(&found.commit, wanted) {
        return Ok(TagCheck::Here);
    }
    let release = adapter
        .release_by_tag(repo, tag)
        .await
        .map_err(|e| explain(kind, Action::ReadReleases, e))?
        .map(|r| TagRelease {
            draft: r.draft,
            html_url: r.html_url,
        });
    let date = adapter.tag_date(repo, tag).await.ok().flatten();
    let behind = adapter
        .commits_ahead(repo, &found.commit, wanted)
        .await
        .ok()
        .flatten();
    Ok(TagCheck::Taken(TagTaken {
        tag: tag.to_owned(),
        commit: found.commit,
        wanted: wanted.to_owned(),
        date,
        behind,
        release,
    }))
}

/// Moves tag `new.name` from `from` to `new.commit`, as the user chose for a tag without a
/// release: missing, it is created; already on `new.commit`, nothing changes; on `from` (and
/// still without a release) it is replaced. On any other commit it is left alone, since someone
/// moved it meanwhile.
///
/// # Errors
/// [`ReleaseError::TagReleased`] when a release came to the tag, [`ReleaseError::TagConflict`],
/// [`ReleaseError::Invalid`] or the forge's refusal.
pub async fn replace_tag(
    adapter: &dyn ForgeAdapter,
    kind: ForgeKind,
    repo: &Repo,
    new: &NewTag,
    from: &str,
) -> Result<TagOutcome, ReleaseError> {
    if let Some(reason) = tag_name_problem(&new.name) {
        return Err(ReleaseError::Invalid(reason.to_owned()));
    }
    let existing = adapter
        .tag(repo, &new.name)
        .await
        .map_err(|e| explain(kind, Action::ReadTags, e))?;
    let Some(tag) = existing else {
        return ensure_tag(adapter, kind, repo, new).await;
    };
    if same_commit(&tag.commit, &new.commit) {
        return Ok(TagOutcome::Existing { tag });
    }
    if !same_commit(&tag.commit, from) {
        return same_or_conflict(tag, &new.commit);
    }
    let released = adapter
        .release_by_tag(repo, &new.name)
        .await
        .map_err(|e| explain(kind, Action::ReadReleases, e))?;
    if released.is_some() {
        return Err(ReleaseError::TagReleased {
            tag: new.name.clone(),
        });
    }
    match adapter.move_tag(repo, new).await {
        Ok(moved) => Ok(TagOutcome::Moved {
            tag: moved,
            from: tag.commit,
        }),
        Err(err) => Err(explain(kind, Action::CreateTag, err)),
    }
}

/// A version for comparing: without a leading `v` before a digit, in lower case.
fn version_key(version: &str) -> String {
    let v = version.trim();
    let v = v
        .strip_prefix(['v', 'V'])
        .filter(|rest| rest.starts_with(|c: char| c.is_ascii_digit()))
        .unwrap_or(v);
    v.to_ascii_lowercase()
}

/// The next version after `version` that no name in `taken` uses (tags, other milestones),
/// compared without a leading `v` and case. A release raises its last number (`v1.5.0` →
/// `v1.5.1`, `2026.11` → `2026.12`); a pre-release its last numeric part (`1.5.0-rc.1` →
/// `1.5.0-rc.2`) or gets one (`1.5.0-beta` → `1.5.0-beta.1`); build metadata (`+…`) is dropped.
/// The prefix (`v`, `release-`) stays. `None` when `version` has no number to raise.
#[must_use]
pub fn next_free_version<'a>(
    version: &str,
    taken: impl IntoIterator<Item = &'a str>,
) -> Option<String> {
    let taken: HashSet<String> = taken.into_iter().map(version_key).collect();
    let version = version.trim();
    let version = version.split_once('+').map_or(version, |(head, _)| head);
    let start = version.find(|c: char| c.is_ascii_digit())?;
    let (prefix, rest) = version.split_at(start);
    let (core, pre) = match rest.split_once('-') {
        Some((core, pre)) => (core, Some(pre)),
        None => (rest, None),
    };
    // The parts to raise and where the raised number sits.
    let (mut parts, at, join, head): (Vec<String>, usize, &str, String) = match pre {
        None => {
            let parts: Vec<String> = core.split('.').map(str::to_owned).collect();
            if parts
                .iter()
                .any(|p| p.is_empty() || !p.chars().all(|c| c.is_ascii_digit()))
            {
                return None;
            }
            let at = parts.len() - 1;
            (parts, at, ".", prefix.to_owned())
        }
        Some(pre) => {
            let mut ids: Vec<String> = pre.split('.').map(str::to_owned).collect();
            let at = match ids
                .iter()
                .rposition(|id| !id.is_empty() && id.chars().all(|c| c.is_ascii_digit()))
            {
                Some(at) => at,
                None => {
                    ids.push("0".to_owned());
                    ids.len() - 1
                }
            };
            (ids, at, ".", format!("{prefix}{core}-"))
        }
    };
    for _ in 0..1000 {
        let n: u64 = parts[at].parse().ok()?;
        parts[at] = n.checked_add(1)?.to_string();
        let next = format!("{head}{}", parts.join(join));
        if !taken.contains(&version_key(&next)) {
            return Some(next);
        }
    }
    None
}

/// How [`ensure_release`] left the release.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ReleaseState {
    Created,
    /// A draft of the tag existed; its name and notes were brought up to date, it stays a draft.
    ExistingDraft,
    /// A published release of the tag existed; it was left exactly as it was.
    ExistingPublished,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ReleaseOutcome {
    pub state: ReleaseState,
    pub release: ForgeRelease,
}

/// Creates the release of `new.tag` unless there is one, idempotently: a draft of the tag is
/// reused (name and notes updated, never published here), a published release is never touched.
/// When the tag exists it must be on `new.target` (if given); when it does not, `new.target` names
/// the commit to create it on.
///
/// # Errors
/// [`ReleaseError::DraftsUnsupported`] for a draft on GitLab, [`ReleaseError::TagConflict`],
/// [`ReleaseError::Invalid`] or the forge's refusal.
pub async fn ensure_release(
    adapter: &dyn ForgeAdapter,
    kind: ForgeKind,
    repo: &Repo,
    new: &NewRelease,
) -> Result<ReleaseOutcome, ReleaseError> {
    if let Some(reason) = tag_name_problem(&new.tag) {
        return Err(ReleaseError::Invalid(reason.to_owned()));
    }
    if new.draft && !supports_draft_releases(kind) {
        return Err(ReleaseError::DraftsUnsupported);
    }
    let tag = adapter
        .tag(repo, &new.tag)
        .await
        .map_err(|e| explain(kind, Action::ReadTags, e))?;
    match (&tag, &new.target) {
        (Some(tag), Some(target)) if !same_commit(&tag.commit, target) => {
            return Err(ReleaseError::TagConflict {
                tag: tag.name.clone(),
                existing: tag.commit.clone(),
                wanted: target.clone(),
            });
        }
        (None, None) => {
            return Err(ReleaseError::Invalid(format!(
                "the tag {} does not exist yet; name the commit to create it on",
                new.tag
            )));
        }
        _ => {}
    }
    let existing = adapter
        .release_by_tag(repo, &new.tag)
        .await
        .map_err(|e| explain(kind, Action::ReadReleases, e))?;
    if let Some(existing) = existing {
        return reuse(adapter, kind, repo, existing, new).await;
    }
    match adapter.create_release(repo, new).await {
        Ok(release) => Ok(ReleaseOutcome {
            state: ReleaseState::Created,
            release,
        }),
        Err(err @ ForgeError::Rejected { .. }) => {
            match adapter.release_by_tag(repo, &new.tag).await {
                Ok(Some(existing)) => reuse(adapter, kind, repo, existing, new).await,
                _ => Err(explain(kind, Action::WriteRelease, err)),
            }
        }
        Err(err) => Err(explain(kind, Action::WriteRelease, err)),
    }
}

async fn reuse(
    adapter: &dyn ForgeAdapter,
    kind: ForgeKind,
    repo: &Repo,
    existing: ForgeRelease,
    new: &NewRelease,
) -> Result<ReleaseOutcome, ReleaseError> {
    if !existing.draft {
        return Ok(ReleaseOutcome {
            state: ReleaseState::ExistingPublished,
            release: existing,
        });
    }
    let edit = ReleaseEdit {
        name: (existing.name != new.name).then(|| new.name.clone()),
        body: (existing.body != new.body).then(|| new.body.clone()),
        ..ReleaseEdit::default()
    };
    let release = adapter
        .edit_release(repo, &existing, &edit)
        .await
        .map_err(|e| explain(kind, Action::WriteRelease, e))?;
    Ok(ReleaseOutcome {
        state: ReleaseState::ExistingDraft,
        release,
    })
}

/// Replaces the notes of the release of `tag`. A published release is refused unless
/// `allow_published` says the user asked for exactly that.
///
/// # Errors
/// [`ReleaseError::NotFound`] without a release, [`ReleaseError::Published`] or the forge's
/// refusal.
pub async fn update_release_notes(
    adapter: &dyn ForgeAdapter,
    kind: ForgeKind,
    repo: &Repo,
    tag: &str,
    notes: &str,
    allow_published: bool,
) -> Result<ForgeRelease, ReleaseError> {
    let release = adapter
        .release_by_tag(repo, tag)
        .await
        .map_err(|e| explain(kind, Action::ReadReleases, e))?
        .ok_or(ReleaseError::NotFound {
            what: Action::ReadReleases.what(),
        })?;
    if !release.draft && !allow_published {
        return Err(ReleaseError::Published {
            tag: tag.to_owned(),
        });
    }
    let edit = ReleaseEdit {
        body: (release.body != notes).then(|| notes.to_owned()),
        ..ReleaseEdit::default()
    };
    adapter
        .edit_release(repo, &release, &edit)
        .await
        .map_err(|e| explain(kind, Action::WriteRelease, e))
}

/// Publishes the draft release of `tag`; an already published release is returned unchanged.
///
/// # Errors
/// [`ReleaseError::NotFound`] without a release, or the forge's refusal.
pub async fn publish_release(
    adapter: &dyn ForgeAdapter,
    kind: ForgeKind,
    repo: &Repo,
    tag: &str,
) -> Result<ForgeRelease, ReleaseError> {
    let release = adapter
        .release_by_tag(repo, tag)
        .await
        .map_err(|e| explain(kind, Action::ReadReleases, e))?
        .ok_or(ReleaseError::NotFound {
            what: Action::ReadReleases.what(),
        })?;
    if !release.draft {
        return Ok(release);
    }
    let edit = ReleaseEdit {
        draft: Some(false),
        ..ReleaseEdit::default()
    };
    adapter
        .edit_release(repo, &release, &edit)
        .await
        .map_err(|e| explain(kind, Action::WriteRelease, e))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_compare_names_the_changed_files_on_every_forge() {
        let github = json!({"files": [
            {"filename": "src/a.rs"},
            {"filename": "src/new.rs", "previous_filename": "src/old.rs"}
        ]});
        assert_eq!(
            compared_files(ForgeKind::GitHub, &github),
            ["src/a.rs", "src/new.rs", "src/old.rs"]
        );
        // Older Forgejo/Gitea: only the files of each commit.
        let gitea = json!({"files": [], "commits": [
            {"files": [{"filename": "b.ts"}]},
            {"files": [{"filename": "a.ts"}, {"filename": "b.ts"}]}
        ]});
        assert_eq!(compared_files(ForgeKind::Gitea, &gitea), ["a.ts", "b.ts"]);
        let gitlab = json!({"diffs": [{"new_path": "x/y.md", "old_path": "x/y.md"}]});
        assert_eq!(compared_files(ForgeKind::GitLab, &gitlab), ["x/y.md"]);
        assert!(compared_files(ForgeKind::GitLab, &json!({})).is_empty());
    }

    #[test]
    fn the_next_free_version_raises_the_last_number_and_keeps_the_prefix() {
        let none: [&str; 0] = [];
        for (version, next) in [
            ("v1.5.0", "v1.5.1"),
            ("1.5.0", "1.5.1"),
            ("V2.0", "V2.1"),
            ("2026.11", "2026.12"),
            ("42", "43"),
            ("release-1.4", "release-1.5"),
            ("1.5.0-rc.1", "1.5.0-rc.2"),
            ("v1.5.0-beta", "v1.5.0-beta.1"),
            ("1.5.0-rc.1.x", "1.5.0-rc.2.x"),
            ("1.5.0+build.7", "1.5.1"),
            (" v1.5.0 ", "v1.5.1"),
        ] {
            assert_eq!(
                next_free_version(version, none).as_deref(),
                Some(next),
                "{version}"
            );
        }
        assert_eq!(next_free_version("next", none), None);
        assert_eq!(next_free_version("v1.x", none), None);
    }

    #[test]
    fn the_next_free_version_skips_taken_names_with_or_without_v() {
        let taken = ["v1.5.0", "1.5.1", "V1.5.2", "v1.5.4"];
        assert_eq!(
            next_free_version("v1.5.0", taken).as_deref(),
            Some("v1.5.3")
        );
        assert_eq!(next_free_version("1.5.0", taken).as_deref(), Some("1.5.3"));
        let pre = ["1.5.0-rc.2", "v1.5.0-rc.3"];
        assert_eq!(
            next_free_version("1.5.0-rc.1", pre).as_deref(),
            Some("1.5.0-rc.4")
        );
        // Another milestone or tag that only shares the start does not count.
        assert_eq!(
            next_free_version("1.5.0", ["1.5.10"]).as_deref(),
            Some("1.5.1")
        );
    }

    #[test]
    fn a_tag_conflict_names_short_shas_only() {
        let err = ReleaseError::TagConflict {
            tag: "v1.5.0".into(),
            existing: "d683b736824c40b7d5c84f70737308d91f16ac6a".into(),
            wanted: "5c8d12896a960f6d478327cc3a846f2384d7a1ea".into(),
        };
        let text = err.to_string();
        assert!(
            text.contains("d683b73") && text.contains("5c8d128"),
            "{text}"
        );
        assert!(!text.contains("d683b736824c"), "{text}");
        assert_eq!(err.category(), "tag_conflict");
    }

    #[test]
    fn version_titles_are_releases() {
        for (title, version) in [
            ("v1.2.3", "1.2.3"),
            ("V1.2.3", "1.2.3"),
            ("  v1.2.3  ", "1.2.3"),
            ("1.2", "1.2"),
            ("1.2.3.4", "1.2.3.4"),
            ("2026.11", "2026.11"),
            ("2026.11.3", "2026.11.3"),
            ("42", "42"),
            ("v3", "3"),
            ("build 42", "42"),
            ("Build 42", "42"),
            ("BUILD  42", "42"),
            ("build-42", "42"),
            ("Release 1.4", "1.4"),
            ("release_1.4.0", "1.4.0"),
            ("Version 2026.11", "2026.11"),
            ("ver 2", "2"),
            ("1.2.0-rc.1", "1.2.0-rc.1"),
            ("v2.0.0-beta", "2.0.0-beta"),
            ("1.0.0+20261119", "1.0.0+20261119"),
            ("1.0.0-rc.1+build.5", "1.0.0-rc.1+build.5"),
            ("build 42-hotfix", "42-hotfix"),
        ] {
            assert_eq!(release_version(title), Some(version), "{title}");
            assert!(is_release_title(title), "{title}");
        }
    }

    #[test]
    fn other_milestones_are_not_releases() {
        for title in [
            "",
            "   ",
            "v",
            "build",
            "build ",
            "Sprint 12",
            "sprint-12",
            "Sprint 2026.11",
            "Backlog",
            "Next",
            "Q4 2026",
            "Milestone 3",
            "Iteration 4",
            "#12",
            "v1.2 Winter",
            "1.2 (Winter)",
            "1.2.x",
            "1.x",
            "v1..2",
            ".1.2",
            "1.2.",
            "1.2.3.4.5",
            "12-sprint",
            "2026-11-19",
            "v1.2-",
            "1.2-rc 1",
            "1.2-rc..1",
            "10 stories",
            "1234567890",
            "versions 1.2",
            "vv1.2",
            "v 1.2",
            "ünicode 1.2",
            "1.2🚀",
        ] {
            assert_eq!(release_version(title), None, "{title}");
        }
    }

    #[test]
    fn tag_names_follow_git_rules() {
        for good in ["v1.2.3", "release/1.2", "1.0.0-rc.1", "build-42"] {
            assert_eq!(tag_name_problem(good), None, "{good}");
        }
        for bad in [
            "", "-v1", "/v1", "v1/", "v1.", "v1.lock", "v1..2", "a//b", "v 1", "v1~", "v1^", "v1:",
            "v1?", "v1*", "v1[", "a\\b", "a@{b", "@", ".v1",
        ] {
            assert!(tag_name_problem(bad).is_some(), "{bad}");
        }
    }

    #[test]
    fn commits_match_in_full_or_abbreviated() {
        let full = "0123456789abcdef0123456789abcdef01234567";
        assert!(same_commit(full, full));
        assert!(same_commit("0123456", full));
        assert!(same_commit(full, "0123456789ABCDEF"));
        assert!(!same_commit("012345", full));
        assert!(!same_commit("1123456", full));
    }

    #[test]
    fn dates_are_checked() {
        assert!(valid_date("2026-12-01"));
        assert!(valid_date("2028-02-29"));
        assert!(!valid_date("2026-02-30"));
        assert!(!valid_date("2026-13-01"));
        assert!(!valid_date("2026-1-01"));
        assert!(!valid_date("01.12.2026"));
    }

    #[test]
    fn errors_name_the_right_per_forge() {
        let forbidden = || ForgeError::Forbidden {
            missing_scope: None,
        };
        let github = explain(ForgeKind::GitHub, Action::CreateTag, forbidden()).to_string();
        assert!(github.contains("Contents: Read and write"), "{github}");
        assert!(github.contains("create tags"), "{github}");
        let gitea = explain(ForgeKind::Gitea, Action::WriteRelease, forbidden()).to_string();
        assert!(gitea.contains("write:repository"), "{gitea}");
        let gitlab = explain(ForgeKind::GitLab, Action::CreateTag, forbidden()).to_string();
        assert!(
            gitlab.contains("api") && gitlab.contains("Maintainer"),
            "{gitlab}"
        );
        let milestones =
            explain(ForgeKind::GitHub, Action::WriteMilestones, forbidden()).to_string();
        assert!(
            milestones.contains("Issues: Read and write"),
            "{milestones}"
        );
        let gitea_ms = explain(ForgeKind::Gitea, Action::WriteMilestones, forbidden()).to_string();
        assert!(gitea_ms.contains("write:issue"), "{gitea_ms}");

        let missing = explain(ForgeKind::Gitea, Action::CreateTag, ForgeError::NotFound);
        assert_eq!(missing.category(), "not_found");
        assert!(missing.to_string().contains("commit"));

        let archived = explain(
            ForgeKind::Gitea,
            Action::CreateTag,
            ForgeError::Rejected {
                status: 405,
                message: String::new(),
            },
        );
        assert!(archived.to_string().contains("archived"), "{archived}");
        let unprocessable = explain(
            ForgeKind::GitHub,
            Action::WriteRelease,
            ForgeError::Rejected {
                status: 422,
                message: "Validation Failed".into(),
            },
        );
        assert_eq!(unprocessable.category(), "refused");
        assert!(unprocessable.to_string().contains("Validation Failed"));
        let group = explain(
            ForgeKind::GitLab,
            Action::WriteMilestones,
            group_milestone(),
        );
        assert_eq!(group.category(), "group_milestone");
        assert!(group.to_string().contains("group's milestones"));
        let drafts = explain(ForgeKind::GitLab, Action::WriteRelease, no_drafts());
        assert_eq!(drafts.category(), "drafts_unsupported");
        let own = explain(
            ForgeKind::GitHub,
            Action::CreateTag,
            invalid("the tag name is not a valid git tag name"),
        );
        assert_eq!(own.category(), "invalid");
        let other = explain(
            ForgeKind::GitHub,
            Action::CreateTag,
            ForgeError::Unreachable,
        );
        assert_eq!(other.category(), "unreachable");
    }

    #[test]
    fn only_gitlab_lacks_drafts() {
        assert!(supports_draft_releases(ForgeKind::Gitea));
        assert!(supports_draft_releases(ForgeKind::GitHub));
        assert!(!supports_draft_releases(ForgeKind::GitLab));
    }

    #[test]
    fn edits_summarise_for_the_write_log() {
        let edit = MilestoneEdit {
            title: Some("v1.3".into()),
            open: Some(false),
            ..MilestoneEdit::default()
        };
        assert_eq!(edit.summary(), "title=v1.3, close");
        let publish = ReleaseEdit {
            body: Some("notes".into()),
            draft: Some(false),
            ..ReleaseEdit::default()
        };
        assert_eq!(publish.summary(), "notes, publish");
    }
}
