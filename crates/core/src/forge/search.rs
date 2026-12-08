//! Searching a repository's issues and pull requests by words (#2368): what a reply to any inquiry
//! reads as related work, open and done. One request per word and kind, newest activity first,
//! bounded to a few hits each; the caller merges and ranks them ([`crate::reply::inquiry`]).
//!
//! - GitHub: the issue search (`/search/issues`, `repo:<owner>/<name> <word>`), which lists issues
//!   and pull requests together.
//! - Forgejo/Gitea: the repository's issue listing with `q` (`type=issues` and `type=pulls`).
//! - GitLab: the project's issues and merge requests with `search`.

use super::ForgeError;
use super::http::HttpClient;
use crate::model::{ForgeKind, Repo};
use reqwest::Method;
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// Hits one request asks for.
pub const SEARCH_HITS: usize = 8;
/// The longest body excerpt kept of a hit.
const BODY_CHARS: usize = 1_500;

/// Where a found issue or pull request stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FoundState {
    Open,
    /// An issue closed as done, or a merged pull request.
    Done,
    /// An issue closed as not planned, or a pull request closed without a merge.
    NotDone,
}

/// One issue or pull request a search found.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FoundItem {
    pub number: u64,
    pub pull: bool,
    pub title: String,
    /// The start of its description.
    pub body: String,
    pub state: FoundState,
    /// `YYYY-MM-DD` of the close or merge, where the forge says.
    pub closed: Option<String>,
    /// The milestone (release) it is planned in, with its due date `YYYY-MM-DD` where set.
    pub milestone: Option<String>,
    pub due: Option<String>,
    pub labels: Vec<String>,
}

/// The repository search of one forge.
pub struct Search<'a> {
    pub http: &'a HttpClient,
    pub kind: ForgeKind,
}

impl Search<'_> {
    /// Issues and pull requests of `repo` that `word` finds, in any state.
    ///
    /// # Errors
    /// The forge's error of the first request that fails.
    pub async fn items(&self, repo: &Repo, word: &str) -> Result<Vec<FoundItem>, ForgeError> {
        let word = word.trim();
        if word.is_empty() {
            return Ok(Vec::new());
        }
        let hits = SEARCH_HITS.to_string();
        match self.kind {
            ForgeKind::GitHub => {
                let query = format!("repo:{} {}", repo.full_name, quoted(word));
                let url = self.http.endpoint(
                    &["search", "issues"],
                    &[("q", query), ("per_page", hits), ("sort", "updated".into())],
                );
                let reply: Value = self.http.send(Method::GET, url, None).await?.json()?;
                Ok(reply["items"]
                    .as_array()
                    .map(|list| list.iter().filter_map(found).collect())
                    .unwrap_or_default())
            }
            ForgeKind::Gitea => {
                let (owner, name) = repo.full_name.split_once('/').ok_or(ForgeError::NotFound)?;
                let mut out = Vec::new();
                for kind in ["issues", "pulls"] {
                    let url = self.http.endpoint(
                        &["api", "v1", "repos", owner, name, "issues"],
                        &[
                            ("q", word.to_owned()),
                            ("type", kind.to_owned()),
                            ("state", "all".into()),
                            ("limit", hits.clone()),
                        ],
                    );
                    let list: Vec<Value> = self.http.send(Method::GET, url, None).await?.json()?;
                    out.extend(list.iter().filter_map(found));
                }
                Ok(out)
            }
            ForgeKind::GitLab => {
                let id = repo.forge_id.to_string();
                let mut out = Vec::new();
                for kind in ["issues", "merge_requests"] {
                    let url = self.http.endpoint(
                        &["api", "v4", "projects", &id, kind],
                        &[
                            ("search", word.to_owned()),
                            ("state", "all".into()),
                            ("scope", "all".into()),
                            ("per_page", hits.clone()),
                            ("order_by", "updated_at".into()),
                        ],
                    );
                    let list: Vec<Value> = self.http.send(Method::GET, url, None).await?.json()?;
                    out.extend(
                        list.iter()
                            .filter_map(|v| found_gitlab(v, kind == "merge_requests")),
                    );
                }
                Ok(out)
            }
        }
    }
}

/// `word` as one search term: in quotes when it holds a space or a colon.
fn quoted(word: &str) -> String {
    let clean: String = word.chars().filter(|c| *c != '"').collect();
    if clean.contains([' ', ':']) {
        format!("\"{clean}\"")
    } else {
        clean
    }
}

fn text(value: &Value) -> String {
    value.as_str().unwrap_or_default().to_owned()
}

fn date(value: &Value) -> Option<String> {
    value
        .as_str()
        .filter(|s| s.len() >= 10)
        .map(|s| s[..10].to_owned())
}

fn excerpt(body: &str) -> String {
    let body = body.trim();
    if body.chars().count() <= BODY_CHARS {
        return body.to_owned();
    }
    let cut: String = body.chars().take(BODY_CHARS - 1).collect();
    format!("{}…", cut.trim_end())
}

fn labels(value: &Value) -> Vec<String> {
    value
        .as_array()
        .map(|list| {
            list.iter()
                .filter_map(|l| l["name"].as_str().or_else(|| l.as_str()))
                .map(str::to_owned)
                .collect()
        })
        .unwrap_or_default()
}

/// A hit of GitHub's search or Forgejo/Gitea's listing.
fn found(value: &Value) -> Option<FoundItem> {
    let number = value["number"].as_u64()?;
    let pull = !value["pull_request"].is_null();
    let open = value["state"].as_str() == Some("open");
    let merged = !value["pull_request"]["merged_at"].is_null()
        || value["pull_request"]["merged"].as_bool() == Some(true)
        || value["merged"].as_bool() == Some(true);
    let state = if open {
        FoundState::Open
    } else if pull {
        if merged {
            FoundState::Done
        } else {
            FoundState::NotDone
        }
    } else if value["state_reason"].as_str() == Some("not_planned") {
        FoundState::NotDone
    } else {
        FoundState::Done
    };
    let milestone = &value["milestone"];
    Some(FoundItem {
        number,
        pull,
        title: text(&value["title"]),
        body: excerpt(value["body"].as_str().unwrap_or_default()),
        state,
        closed: date(&value["closed_at"]),
        milestone: milestone["title"].as_str().map(str::to_owned),
        due: date(&milestone["due_on"]),
        labels: labels(&value["labels"]),
    })
}

/// A hit of GitLab's issue or merge request listing.
fn found_gitlab(value: &Value, pull: bool) -> Option<FoundItem> {
    let number = value["iid"].as_u64()?;
    let state = match value["state"].as_str() {
        Some("opened") => FoundState::Open,
        Some("merged") => FoundState::Done,
        Some("closed") if !pull => FoundState::Done,
        _ => FoundState::NotDone,
    };
    let milestone = &value["milestone"];
    Some(FoundItem {
        number,
        pull,
        title: text(&value["title"]),
        body: excerpt(value["description"].as_str().unwrap_or_default()),
        state,
        closed: date(&value["closed_at"]).or_else(|| date(&value["merged_at"])),
        milestone: milestone["title"].as_str().map(str::to_owned),
        due: date(&milestone["due_date"]),
        labels: labels(&value["labels"]),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn github_hits_tell_issues_from_pulls_and_their_state() {
        let issue = json!({
            "number": 160, "title": "Hotkey per language", "body": "Please",
            "state": "closed", "state_reason": "completed", "closed_at": "2026-10-02T08:00:00Z",
            "milestone": {"title": "v1.4.0", "due_on": "2026-10-01T00:00:00Z"},
            "labels": [{"name": "feature"}]
        });
        let hit = found(&issue).unwrap();
        assert!(!hit.pull);
        assert_eq!(hit.state, FoundState::Done);
        assert_eq!(hit.closed.as_deref(), Some("2026-10-02"));
        assert_eq!(hit.milestone.as_deref(), Some("v1.4.0"));
        assert_eq!(hit.due.as_deref(), Some("2026-10-01"));
        assert_eq!(hit.labels, ["feature"]);
        let pull = json!({
            "number": 161, "title": "x", "state": "closed",
            "pull_request": {"merged_at": null}
        });
        assert_eq!(found(&pull).unwrap().state, FoundState::NotDone);
        let wont =
            json!({"number": 3, "title": "x", "state": "closed", "state_reason": "not_planned"});
        assert_eq!(found(&wont).unwrap().state, FoundState::NotDone);
    }

    #[test]
    fn gitlab_hits_read_iid_and_merge_state() {
        let mr = json!({"iid": 4, "title": "Fix", "description": "d", "state": "merged",
            "merged_at": "2026-09-09T00:00:00Z", "labels": ["bug"]});
        let hit = found_gitlab(&mr, true).unwrap();
        assert_eq!(
            (hit.number, hit.state, hit.closed.as_deref()),
            (4, FoundState::Done, Some("2026-09-09"))
        );
        assert_eq!(hit.labels, ["bug"]);
    }

    #[test]
    fn a_long_body_is_cut_and_a_phrase_is_quoted() {
        assert!(excerpt(&"a".repeat(5_000)).chars().count() <= BODY_CHARS);
        assert_eq!(quoted("leading space"), "\"leading space\"");
        assert_eq!(quoted("hotkey"), "hotkey");
    }

    #[tokio::test]
    async fn gitea_searches_issues_and_pulls_with_the_word() {
        use wiremock::matchers::{method, path, query_param};
        use wiremock::{Mock, MockServer, ResponseTemplate};
        let server = MockServer::start().await;
        for (kind, number) in [("issues", 1), ("pulls", 2)] {
            Mock::given(method("GET"))
                .and(path("/api/v1/repos/o/r/issues"))
                .and(query_param("q", "hotkey"))
                .and(query_param("type", kind))
                .and(query_param("state", "all"))
                .respond_with(ResponseTemplate::new(200).set_body_json(json!([{
                    "number": number, "title": "t", "body": "", "state": "open",
                    "pull_request": if kind == "pulls" { json!({"merged": false}) } else { Value::Null }
                }])))
                .expect(1)
                .mount(&server)
                .await;
        }
        let http = HttpClient::new(
            &server.uri(),
            "Authorization",
            super::super::http::Secret::new("token t"),
        )
        .unwrap();
        let repo = Repo {
            full_name: "o/r".into(),
            owner: "o".into(),
            size_kb: None,
            forge_id: 1,
            html_url: String::new(),
        };
        let hits = Search {
            http: &http,
            kind: ForgeKind::Gitea,
        }
        .items(&repo, "hotkey")
        .await
        .unwrap();
        assert_eq!(hits.len(), 2);
        assert!(!hits[0].pull && hits[1].pull);
    }
}
