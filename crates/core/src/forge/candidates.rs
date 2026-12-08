//! Candidates for the identifier pickers (#728): people, owners, labels, milestones, branches
//! and teams a field can offer instead of free text. Every list is bounded to a few pages; a
//! source the token may not read (403/404) is skipped and reported, never a hard error, so the
//! picker still shows the recently active people of the repo.

use std::collections::HashMap;
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

use reqwest::Method;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::http::{HttpClient, Page, Reply};
use super::{ForgeAdapter, ForgeError};
use crate::model::{ForgeKind, Repo};

/// Items per request; GitHub and GitLab allow 100, Gitea caps at 50 by default.
const PER_PAGE: usize = 50;
/// Pages per listing: at most 150 entries per source, so a huge org cannot stall the picker.
const MAX_PAGES: u32 = 3;
/// Organisations whose members are offered when no repository is given.
const MAX_ORGS: usize = 5;
/// Hits of one user search.
const SEARCH_LIMIT: usize = 20;
/// Shortest query that is sent to the user search.
pub const MIN_QUERY: usize = 2;
/// How long a loaded list is reused.
pub const CACHE_TTL: Duration = Duration::from_secs(120);
/// Entries kept in the cache before the oldest are dropped.
const CACHE_CAP: usize = 256;

/// What a picker asks for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Catalog {
    /// Logins: collaborators, organisation members, recently active people; with a query the
    /// forge's user search.
    People,
    /// The account itself and the organisations (GitLab: groups) it may create repos in.
    Owners,
    Labels,
    Milestones,
    Branches,
    Teams,
}

/// Where a candidate came from; the picker groups by it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Source {
    /// The account of the token.
    Account,
    /// Repository collaborators (GitLab: project members, inherited ones included).
    Collaborators,
    /// Members of the organisation owning the repository.
    Members,
    /// Authors, assignees and commenters of recently updated issues and pulls.
    Recent,
    /// Hits of the forge's user search.
    Search,
    /// Labels, milestones, branches, teams and owners of the repository or account.
    Forge,
}

/// One entry of a picker.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Candidate {
    /// The stored value: login, label name, milestone title, branch name, team slug.
    pub value: String,
    /// Display name where the forge has one that differs from `value`.
    pub name: Option<String>,
    pub avatar_url: Option<String>,
    /// Label colour as `rrggbb`.
    pub color: Option<String>,
    pub source: Source,
}

/// A picker's list plus what could not be read.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Candidates {
    pub items: Vec<Candidate>,
    /// Sources skipped because the token may not read them.
    pub limited: Vec<Source>,
    /// The scope the forge named for such a refusal, where it names one.
    pub missing_scope: Option<String>,
}

impl Candidates {
    fn push(&mut self, candidate: Candidate) {
        let duplicate = self
            .items
            .iter()
            .any(|c| c.value.eq_ignore_ascii_case(&candidate.value));
        if !duplicate && !candidate.value.is_empty() {
            self.items.push(candidate);
        }
    }

    fn extend(&mut self, list: impl IntoIterator<Item = Candidate>) {
        for candidate in list {
            self.push(candidate);
        }
    }

    /// Takes a source's result; a refusal is noted, other errors end the listing.
    fn soft(
        &mut self,
        source: Source,
        result: Result<Vec<Candidate>, ForgeError>,
    ) -> Result<(), ForgeError> {
        match result {
            Ok(list) => {
                self.extend(list);
                Ok(())
            }
            Err(ForgeError::Forbidden { missing_scope }) => {
                if !self.limited.contains(&source) {
                    self.limited.push(source);
                }
                if self.missing_scope.is_none() {
                    self.missing_scope = missing_scope;
                }
                Ok(())
            }
            Err(ForgeError::NotFound) => {
                if !self.limited.contains(&source) {
                    self.limited.push(source);
                }
                Ok(())
            }
            Err(other) => Err(other),
        }
    }
}

/// Forge-specific listing; the adapters hand it their client.
pub(super) struct Lister<'a> {
    pub http: &'a HttpClient,
    pub kind: ForgeKind,
}

impl Lister<'_> {
    fn api(&self, segments: &[&str], query: &[(&str, String)]) -> url::Url {
        let mut parts: Vec<&str> = match self.kind {
            ForgeKind::Gitea => vec!["api", "v1"],
            ForgeKind::GitLab => vec!["api", "v4"],
            ForgeKind::GitHub => Vec::new(),
        };
        parts.extend_from_slice(segments);
        self.http.endpoint(&parts, query)
    }

    fn repo_path<'r>(&self, repo: &'r Repo, id: &'r str) -> Result<Vec<&'r str>, ForgeError> {
        if self.kind == ForgeKind::GitLab {
            return Ok(vec!["projects", id]);
        }
        let (owner, name) = repo.full_name.split_once('/').ok_or(ForgeError::NotFound)?;
        Ok(vec!["repos", owner, name])
    }

    fn size_key(&self) -> &'static str {
        if self.kind == ForgeKind::Gitea {
            "limit"
        } else {
            "per_page"
        }
    }

    /// Up to [`MAX_PAGES`] pages of a JSON array.
    async fn pages(
        &self,
        segments: &[&str],
        extra: &[(&str, String)],
    ) -> Result<Vec<Value>, ForgeError> {
        let mut all = Vec::new();
        for page in 1..=MAX_PAGES {
            let mut query = vec![
                (self.size_key(), PER_PAGE.to_string()),
                ("page", page.to_string()),
            ];
            query.extend(extra.iter().cloned());
            let reply = self
                .http
                .send(Method::GET, self.api(segments, &query), None)
                .await?;
            let Page { items, has_next } = page_of(&reply)?;
            let more = has_next.unwrap_or(items.len() >= PER_PAGE);
            let empty = items.is_empty();
            all.extend(items);
            if !more || empty {
                break;
            }
        }
        Ok(all)
    }

    async fn one(&self, segments: &[&str], query: &[(&str, String)]) -> Result<Value, ForgeError> {
        self.http.get_json(self.api(segments, query)).await
    }

    /// Everything [`Catalog`] lists for `repo` (or the account when `None`); `query` only
    /// matters for [`Catalog::People`].
    pub async fn list(
        &self,
        repo: Option<&Repo>,
        catalog: Catalog,
        query: &str,
    ) -> Result<Candidates, ForgeError> {
        let query = query.trim();
        match catalog {
            Catalog::People if query.chars().count() >= MIN_QUERY => {
                let mut out = Candidates::default();
                out.soft(Source::Search, self.search(query).await)?;
                Ok(out)
            }
            Catalog::People => match repo {
                Some(repo) => self.people(repo).await,
                None => self.account_people().await,
            },
            Catalog::Owners => self.owners().await,
            Catalog::Labels => {
                let repo = repo.ok_or(ForgeError::NotFound)?;
                let labels = super::maintenance::Maintenance {
                    http: self.http,
                    kind: self.kind,
                }
                .labels(repo)
                .await?;
                let mut out = Candidates::default();
                out.extend(labels.into_iter().map(|l| {
                    Candidate {
                        value: l.spec.name,
                        name: None,
                        avatar_url: None,
                        color: Some(l.spec.color.trim_start_matches('#').to_owned())
                            .filter(|c| !c.is_empty()),
                        source: Source::Forge,
                    }
                }));
                out.items.sort_by_key(|c| c.value.to_lowercase());
                Ok(out)
            }
            Catalog::Milestones => {
                let repo = repo.ok_or(ForgeError::NotFound)?;
                let mut list = super::maintenance::Maintenance {
                    http: self.http,
                    kind: self.kind,
                }
                .milestones(repo)
                .await?;
                // Open milestones first, then by due date.
                list.sort_by(|a, b| b.open.cmp(&a.open).then_with(|| a.due.cmp(&b.due)));
                let mut out = Candidates::default();
                out.extend(list.into_iter().map(|m| Candidate {
                    value: m.title,
                    name: m.due,
                    avatar_url: None,
                    color: None,
                    source: Source::Forge,
                }));
                Ok(out)
            }
            Catalog::Branches => {
                let repo = repo.ok_or(ForgeError::NotFound)?;
                let id = repo.forge_id.to_string();
                let mut path = self.repo_path(repo, &id)?;
                if self.kind == ForgeKind::GitLab {
                    path.push("repository");
                }
                path.push("branches");
                let raw = self.pages(&path, &[]).await?;
                let mut out = Candidates::default();
                out.extend(raw.iter().filter_map(|b| {
                    Some(Candidate {
                        value: b["name"].as_str()?.to_owned(),
                        name: None,
                        avatar_url: None,
                        color: None,
                        source: Source::Forge,
                    })
                }));
                Ok(out)
            }
            Catalog::Teams => {
                let repo = repo.ok_or(ForgeError::NotFound)?;
                let mut out = Candidates::default();
                if self.kind != ForgeKind::GitLab {
                    let raw = self.pages(&["orgs", &repo.owner, "teams"], &[]).await;
                    out.soft(
                        Source::Forge,
                        raw.map(|r| r.iter().filter_map(team).collect()),
                    )?;
                }
                Ok(out)
            }
        }
    }

    /// Collaborators, organisation members and recently active people of `repo`.
    async fn people(&self, repo: &Repo) -> Result<Candidates, ForgeError> {
        let mut out = Candidates::default();
        let id = repo.forge_id.to_string();
        let base = self.repo_path(repo, &id)?;

        let collaborators = if self.kind == ForgeKind::GitLab {
            let mut path = base.clone();
            path.extend(["members", "all"]);
            self.pages(&path, &[]).await.map(|raw| {
                raw.iter()
                    .filter(|m| m["state"].as_str().is_none_or(|s| s == "active"))
                    .filter_map(|m| person(self.kind, m, Source::Collaborators))
                    .collect()
            })
        } else {
            let mut path = base.clone();
            path.push("collaborators");
            self.pages(&path, &[]).await.map(|raw| {
                raw.iter()
                    .filter_map(|m| person(self.kind, m, Source::Collaborators))
                    .collect()
            })
        };
        out.soft(Source::Collaborators, collaborators)?;

        // GitLab's members/all already includes the group members.
        if self.kind != ForgeKind::GitLab {
            let members = self
                .pages(&["orgs", &repo.owner, "members"], &[])
                .await
                .map(|raw| {
                    raw.iter()
                        .filter_map(|m| person(self.kind, m, Source::Members))
                        .collect()
                });
            match members {
                // 404: the owner is a person, not an organisation; nothing is missing.
                Err(ForgeError::NotFound) => {}
                other => out.soft(Source::Members, other)?,
            }
        }

        let recent = self.recent(&base).await;
        out.soft(Source::Recent, recent)?;
        Ok(out)
    }

    /// Authors, assignees and commenters of the latest touched issues and pulls (one page each).
    async fn recent(&self, base: &[&str]) -> Result<Vec<Candidate>, ForgeError> {
        let mut found = Vec::new();
        let page = |extra: Vec<(&'static str, String)>| {
            let mut query = vec![(self.size_key(), PER_PAGE.to_string())];
            query.extend(extra);
            query
        };
        let threads: Vec<(Vec<&str>, Query)> = match self.kind {
            ForgeKind::GitHub => vec![
                (
                    [base, &["issues"]].concat(),
                    page(vec![
                        ("state", "all".into()),
                        ("sort", "updated".into()),
                        ("direction", "desc".into()),
                    ]),
                ),
                (
                    [base, &["issues", "comments"]].concat(),
                    page(vec![
                        ("sort", "updated".into()),
                        ("direction", "desc".into()),
                    ]),
                ),
            ],
            ForgeKind::Gitea => vec![
                (
                    [base, &["issues"]].concat(),
                    page(vec![("state", "all".into())]),
                ),
                (
                    [base, &["issues", "comments"]].concat(),
                    page(vec![("since", since_days(30))]),
                ),
            ],
            ForgeKind::GitLab => vec![
                (
                    [base, &["issues"]].concat(),
                    page(vec![
                        ("scope", "all".into()),
                        ("order_by", "updated_at".into()),
                    ]),
                ),
                (
                    [base, &["merge_requests"]].concat(),
                    page(vec![
                        ("scope", "all".into()),
                        ("order_by", "updated_at".into()),
                    ]),
                ),
            ],
        };
        for (path, query) in threads {
            let raw: Value = self.one(&path, &query).await?;
            for item in raw.as_array().map(Vec::as_slice).unwrap_or_default() {
                let author = if self.kind == ForgeKind::GitLab {
                    &item["author"]
                } else {
                    &item["user"]
                };
                found.extend(person(self.kind, author, Source::Recent));
                for assignee in item["assignees"]
                    .as_array()
                    .map(Vec::as_slice)
                    .unwrap_or_default()
                {
                    found.extend(person(self.kind, assignee, Source::Recent));
                }
            }
        }
        Ok(found)
    }

    /// The forge's user search, at most [`SEARCH_LIMIT`] hits.
    async fn search(&self, query: &str) -> Result<Vec<Candidate>, ForgeError> {
        let limit = SEARCH_LIMIT.to_string();
        let (path, params): (Vec<&str>, Vec<(&str, String)>) = match self.kind {
            ForgeKind::GitHub => (
                vec!["search", "users"],
                vec![
                    ("q", format!("{query} in:login in:name")),
                    ("per_page", limit),
                ],
            ),
            ForgeKind::Gitea => (
                vec!["users", "search"],
                vec![("q", query.to_owned()), ("limit", limit)],
            ),
            ForgeKind::GitLab => (
                vec!["users"],
                vec![("search", query.to_owned()), ("per_page", limit)],
            ),
        };
        let raw = self.one(&path, &params).await?;
        let list = match self.kind {
            ForgeKind::GitHub => &raw["items"],
            ForgeKind::Gitea => &raw["data"],
            ForgeKind::GitLab => &raw,
        };
        Ok(list
            .as_array()
            .map(Vec::as_slice)
            .unwrap_or_default()
            .iter()
            .filter_map(|u| person(self.kind, u, Source::Search))
            .take(SEARCH_LIMIT)
            .collect())
    }

    /// The account itself plus the members of its first organisations (no repository given).
    async fn account_people(&self) -> Result<Candidates, ForgeError> {
        let mut out = Candidates::default();
        let me = self.one(&["user"], &[]).await?;
        out.extend(person(self.kind, &me, Source::Account));
        let orgs = self.orgs().await;
        let orgs = match orgs {
            Ok(orgs) => orgs,
            Err(err) => {
                out.soft(Source::Members, Err(err))?;
                return Ok(out);
            }
        };
        for org in orgs.iter().take(MAX_ORGS) {
            let path: Vec<&str> = if self.kind == ForgeKind::GitLab {
                vec!["groups", org.0.as_str(), "members", "all"]
            } else {
                vec!["orgs", org.0.as_str(), "members"]
            };
            let members = self.pages(&path, &[]).await.map(|raw| {
                raw.iter()
                    .filter_map(|m| person(self.kind, m, Source::Members))
                    .collect()
            });
            out.soft(Source::Members, members)?;
        }
        Ok(out)
    }

    /// Organisations (GitLab: groups with at least developer access) as `(path, name, avatar)`;
    /// GitLab's path is the URL-encodable full path.
    async fn orgs(&self) -> Result<Vec<(String, Option<String>, Option<String>)>, ForgeError> {
        let raw = match self.kind {
            ForgeKind::GitLab => {
                self.pages(&["groups"], &[("min_access_level", "30".into())])
                    .await?
            }
            _ => self.pages(&["user", "orgs"], &[]).await?,
        };
        Ok(raw
            .iter()
            .filter_map(|o| {
                let path = match self.kind {
                    ForgeKind::GitLab => o["full_path"].as_str(),
                    ForgeKind::Gitea => o["username"].as_str().or_else(|| o["name"].as_str()),
                    ForgeKind::GitHub => o["login"].as_str(),
                }?;
                let name = match self.kind {
                    ForgeKind::GitHub => None,
                    ForgeKind::Gitea => o["full_name"].as_str(),
                    ForgeKind::GitLab => o["name"].as_str(),
                }
                .filter(|n| !n.is_empty() && *n != path)
                .map(str::to_owned);
                Some((path.to_owned(), name, text(&o["avatar_url"])))
            })
            .collect())
    }

    /// The account and the organisations it can create repositories in.
    async fn owners(&self) -> Result<Candidates, ForgeError> {
        let mut out = Candidates::default();
        let me = self.one(&["user"], &[]).await?;
        out.extend(person(self.kind, &me, Source::Account));
        let orgs = self.orgs().await.map(|orgs| {
            orgs.into_iter()
                .map(|(value, name, avatar_url)| Candidate {
                    value,
                    name,
                    avatar_url,
                    color: None,
                    source: Source::Forge,
                })
                .collect()
        });
        out.soft(Source::Forge, orgs)?;
        Ok(out)
    }
}

fn page_of(reply: &Reply) -> Result<Page<Value>, ForgeError> {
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

fn text(value: &Value) -> Option<String> {
    value.as_str().filter(|s| !s.is_empty()).map(str::to_owned)
}

/// A user object of any forge as a candidate; `None` without a login and for system accounts
/// (deleted-user placeholder, actions bot, bots; #943), which are never a person to pick.
fn person(kind: ForgeKind, user: &Value, source: Source) -> Option<Candidate> {
    if super::system_accounts::is_system_user(kind, user) {
        return None;
    }
    let login = match kind {
        ForgeKind::GitLab => user["username"].as_str(),
        _ => user["login"].as_str(),
    }?
    .trim();
    if login.is_empty() {
        return None;
    }
    let name = match kind {
        ForgeKind::GitLab => user["name"].as_str(),
        ForgeKind::Gitea => user["full_name"].as_str(),
        ForgeKind::GitHub => user["name"].as_str(),
    }
    .map(str::trim)
    .filter(|n| !n.is_empty() && *n != login)
    .map(str::to_owned);
    Some(Candidate {
        value: login.to_owned(),
        name,
        avatar_url: text(&user["avatar_url"]),
        color: None,
        source,
    })
}

fn team(raw: &Value) -> Option<Candidate> {
    // GitHub addresses teams by slug, Gitea by name.
    let value = raw["slug"].as_str().or_else(|| raw["name"].as_str())?;
    let name = raw["name"]
        .as_str()
        .filter(|n| *n != value)
        .map(str::to_owned);
    Some(Candidate {
        value: value.to_owned(),
        name,
        avatar_url: None,
        color: None,
        source: Source::Forge,
    })
}

fn since_days(days: i64) -> String {
    (time::OffsetDateTime::now_utc() - time::Duration::days(days))
        .format(&time::format_description::well_known::Rfc3339)
        .unwrap_or_default()
}

type Key = (String, String, Catalog, String);
type Query = Vec<(&'static str, String)>;

/// Loaded lists per account, repository, catalog and query, reused for [`CACHE_TTL`]; also
/// remembers resolved repositories so a picker does not list all repos twice.
#[derive(Default)]
pub struct CandidateCache {
    lists: Mutex<HashMap<Key, (Instant, Candidates)>>,
    repos: Mutex<HashMap<(String, String), (Instant, Repo)>>,
}

impl CandidateCache {
    fn fresh<K: Eq + std::hash::Hash, V: Clone>(
        map: &Mutex<HashMap<K, (Instant, V)>>,
        key: &K,
    ) -> Option<V> {
        let map = map.lock().unwrap_or_else(PoisonError::into_inner);
        map.get(key)
            .filter(|(at, _)| at.elapsed() < CACHE_TTL)
            .map(|(_, v)| v.clone())
    }

    fn keep<K: Eq + std::hash::Hash + Clone, V>(
        map: &Mutex<HashMap<K, (Instant, V)>>,
        key: K,
        value: V,
    ) {
        let mut map = map.lock().unwrap_or_else(PoisonError::into_inner);
        map.retain(|_, (at, _)| at.elapsed() < CACHE_TTL);
        if map.len() >= CACHE_CAP
            && let Some(oldest) = map
                .iter()
                .min_by_key(|(_, (at, _))| *at)
                .map(|(k, _)| k.clone())
        {
            map.remove(&oldest);
        }
        map.insert(key, (Instant::now(), value));
    }

    /// Forgets everything of `account` (after a token change).
    pub fn forget(&self, account: &str) {
        self.lists
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .retain(|k, _| k.0 != account);
        self.repos
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .retain(|k, _| k.0 != account);
    }
}

/// The picker list of `catalog` for `account` and `repo` (`owner/name`), from the cache while it
/// is fresh. People with a query of fewer than [`MIN_QUERY`] characters get the base list.
///
/// # Errors
/// Any [`ForgeError`] other than a refused source; `NotFound` for an unknown repository.
pub async fn load(
    adapter: &dyn ForgeAdapter,
    cache: &CandidateCache,
    account: &str,
    repo: Option<&str>,
    catalog: Catalog,
    query: &str,
) -> Result<Candidates, ForgeError> {
    let query = query.trim();
    let query = if catalog == Catalog::People && query.chars().count() >= MIN_QUERY {
        query.to_lowercase()
    } else {
        String::new()
    };
    let repo_name = repo.map(str::trim).filter(|r| !r.is_empty());
    let key: Key = (
        account.to_owned(),
        repo_name.unwrap_or_default().to_owned(),
        catalog,
        query.clone(),
    );
    if let Some(hit) = CandidateCache::fresh(&cache.lists, &key) {
        return Ok(hit);
    }
    // Owners and the user search do not depend on a repository.
    let needs_repo = !(catalog == Catalog::Owners || !query.is_empty());
    let resolved = match repo_name {
        Some(name) if needs_repo => Some(resolve(adapter, cache, account, name).await?),
        _ => None,
    };
    let list = adapter
        .candidates(resolved.as_ref(), catalog, &query)
        .await?;
    CandidateCache::keep(&cache.lists, key, list.clone());
    Ok(list)
}

async fn resolve(
    adapter: &dyn ForgeAdapter,
    cache: &CandidateCache,
    account: &str,
    full_name: &str,
) -> Result<Repo, ForgeError> {
    let key = (account.to_owned(), full_name.to_owned());
    if let Some(repo) = CandidateCache::fresh(&cache.repos, &key) {
        return Ok(repo);
    }
    let repo = adapter
        .list_repos()
        .await?
        .into_iter()
        .find(|r| r.full_name == full_name)
        .ok_or(ForgeError::NotFound)?;
    CandidateCache::keep(&cache.repos, key, repo.clone());
    Ok(repo)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn person_reads_each_forge_shape() {
        let gl = json!({"username": "eva", "name": "Eva K", "avatar_url": "http://a/e.png"});
        let got = person(ForgeKind::GitLab, &gl, Source::Recent).unwrap_or_else(|| unreachable!());
        assert_eq!(got.value, "eva");
        assert_eq!(got.name.as_deref(), Some("Eva K"));
        let gt = json!({"login": "maik", "full_name": "maik", "avatar_url": ""});
        let got = person(ForgeKind::Gitea, &gt, Source::Recent).unwrap_or_else(|| unreachable!());
        assert_eq!(got.name, None, "a name equal to the login is dropped");
        assert_eq!(got.avatar_url, None);
        assert!(person(ForgeKind::GitHub, &json!({"login": " "}), Source::Recent).is_none());
    }

    #[test]
    fn system_accounts_are_no_candidates() {
        let ghost = json!({"id": -1, "login": "Ghost"});
        assert!(person(ForgeKind::Gitea, &ghost, Source::Recent).is_none());
        let actions = json!({"id": -2, "login": "forgejo-actions"});
        assert!(person(ForgeKind::Gitea, &actions, Source::Recent).is_none());
        let app = json!({"login": "helper[bot]", "type": "Bot"});
        assert!(person(ForgeKind::GitHub, &app, Source::Collaborators).is_none());
        let token = json!({"username": "project_4_bot_x", "bot": true});
        assert!(person(ForgeKind::GitLab, &token, Source::Collaborators).is_none());
    }

    #[test]
    fn duplicates_keep_the_first_source() {
        let mut out = Candidates::default();
        let make = |v: &str, source| Candidate {
            value: v.into(),
            name: None,
            avatar_url: None,
            color: None,
            source,
        };
        out.extend([
            make("Eva", Source::Collaborators),
            make("eva", Source::Recent),
        ]);
        assert_eq!(out.items.len(), 1);
        assert_eq!(out.items[0].source, Source::Collaborators);
    }

    #[test]
    fn refusals_are_soft_and_name_the_scope() {
        let mut out = Candidates::default();
        out.soft(
            Source::Collaborators,
            Err(ForgeError::Forbidden {
                missing_scope: Some("read:org".into()),
            }),
        )
        .unwrap_or_else(|_| unreachable!());
        assert_eq!(out.limited, vec![Source::Collaborators]);
        assert_eq!(out.missing_scope.as_deref(), Some("read:org"));
        assert!(
            out.soft(Source::Recent, Err(ForgeError::Unreachable))
                .is_err()
        );
    }
}
