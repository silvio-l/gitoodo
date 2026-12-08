//! Forge calls of the repo setup plan (#398): create a repository and put one file on a branch.
//! Network code stays here; the plan lives in [`crate::repo_setup`].

use super::ForgeError;
use super::http::HttpClient;
use crate::model::{ForgeKind, Repo};
use reqwest::Method;
use serde_json::{Value, json};

/// A repository to create.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewRepo {
    /// Organisation or GitLab group path; `None` creates it in the account of the token.
    pub owner: Option<String>,
    pub name: String,
    pub private: bool,
    /// The branch the new repository starts with.
    pub default_branch: String,
    /// Whether the forge makes a first commit (README) on `default_branch`. Off when a local
    /// folder fills the new repository with its own history (#1653): an empty repository takes
    /// that push without a merge.
    pub init: bool,
}

pub(super) struct RepoSetup<'a> {
    pub http: &'a HttpClient,
    pub kind: ForgeKind,
}

impl RepoSetup<'_> {
    fn repo_url(
        &self,
        repo: &Repo,
        suffix: &[&str],
        query: &[(&str, String)],
    ) -> Result<url::Url, ForgeError> {
        let id = repo.forge_id.to_string();
        let mut parts: Vec<&str> = match self.kind {
            ForgeKind::GitLab => vec!["api", "v4", "projects", &id],
            ForgeKind::Gitea => {
                let (owner, name) = repo.full_name.split_once('/').ok_or(ForgeError::NotFound)?;
                vec!["api", "v1", "repos", owner, name]
            }
            ForgeKind::GitHub => {
                let (owner, name) = repo.full_name.split_once('/').ok_or(ForgeError::NotFound)?;
                vec!["repos", owner, name]
            }
        };
        parts.extend_from_slice(suffix);
        Ok(self.http.endpoint(&parts, query))
    }

    /// Path segments of the contents endpoint; GitLab takes the whole path as one segment.
    fn file_suffix<'p>(&self, path: &'p str) -> Vec<&'p str> {
        match self.kind {
            ForgeKind::GitLab => vec!["repository", "files", path],
            _ => {
                let mut parts = vec!["contents"];
                parts.extend(path.split('/'));
                parts
            }
        }
    }

    pub async fn create(&self, new: &NewRepo) -> Result<Repo, ForgeError> {
        let (segments, body): (Vec<String>, Value) = match self.kind {
            ForgeKind::Gitea => (
                match &new.owner {
                    Some(org) => vec![
                        "api".into(),
                        "v1".into(),
                        "orgs".into(),
                        org.clone(),
                        "repos".into(),
                    ],
                    None => vec!["api".into(), "v1".into(), "user".into(), "repos".into()],
                },
                json!({"name": new.name, "private": new.private, "auto_init": new.init,
                    "default_branch": new.default_branch}),
            ),
            ForgeKind::GitHub => (
                match &new.owner {
                    Some(org) => vec!["orgs".into(), org.clone(), "repos".into()],
                    None => vec!["user".into(), "repos".into()],
                },
                json!({"name": new.name, "private": new.private, "auto_init": new.init}),
            ),
            ForgeKind::GitLab => {
                let mut body = json!({"name": new.name, "path": new.name,
                    "visibility": if new.private { "private" } else { "public" },
                    "initialize_with_readme": new.init, "default_branch": new.default_branch});
                if let Some(group) = &new.owner {
                    let url = self.http.endpoint(&["api", "v4", "namespaces", group], &[]);
                    let found: Value = self.http.send(Method::GET, url, None).await?.json()?;
                    body["namespace_id"] = json!(found["id"].as_u64().ok_or(ForgeError::NotFound)?);
                }
                (vec!["api".into(), "v4".into(), "projects".into()], body)
            }
        };
        let refs: Vec<&str> = segments.iter().map(String::as_str).collect();
        let url = self.http.endpoint(&refs, &[]);
        let v: Value = self
            .http
            .send(Method::POST, url, Some(&body))
            .await?
            .json()?;
        let (name_key, url_key) = if self.kind == ForgeKind::GitLab {
            ("path_with_namespace", "web_url")
        } else {
            ("full_name", "html_url")
        };
        let full_name = v[name_key]
            .as_str()
            .ok_or_else(|| ForgeError::Decode("repository answer without a name".into()))?
            .to_owned();
        // GitHub takes no start branch: its first commit lands on the account's default branch,
        // which is renamed to the one asked for (the plan's default-branch step could not switch
        // to a branch that does not exist).
        if self.kind == ForgeKind::GitHub && new.init {
            let started = v["default_branch"].as_str().unwrap_or_default();
            if !started.is_empty() && started != new.default_branch {
                let (owner, name) = full_name.split_once('/').ok_or(ForgeError::NotFound)?;
                let url = self
                    .http
                    .endpoint(&["repos", owner, name, "branches", started, "rename"], &[]);
                self.http
                    .send(
                        Method::POST,
                        url,
                        Some(&json!({"new_name": new.default_branch})),
                    )
                    .await?;
            }
        }
        let owner = full_name
            .rsplit_once('/')
            .map_or_else(String::new, |(o, _)| o.to_owned());
        Ok(Repo {
            full_name,
            owner,
            size_kb: None,
            forge_id: v["id"]
                .as_u64()
                .ok_or_else(|| ForgeError::Decode("repository answer without an id".into()))?,
            html_url: v[url_key].as_str().unwrap_or_default().to_owned(),
        })
    }

    pub async fn file_exists(
        &self,
        repo: &Repo,
        path: &str,
        branch: &str,
    ) -> Result<bool, ForgeError> {
        let url = self.repo_url(repo, &self.file_suffix(path), &[("ref", branch.to_owned())])?;
        match self.http.send(Method::GET, url, None).await {
            Ok(_) => Ok(true),
            Err(ForgeError::NotFound) => Ok(false),
            Err(err) => Err(err),
        }
    }

    /// Creates `path` on `branch`; a file that exists is left alone.
    pub async fn put_file(
        &self,
        repo: &Repo,
        path: &str,
        branch: &str,
        content: &str,
        message: &str,
    ) -> Result<(), ForgeError> {
        if self.file_exists(repo, path, branch).await? {
            return Ok(());
        }
        let url = self.repo_url(repo, &self.file_suffix(path), &[])?;
        let (method, body) = match self.kind {
            ForgeKind::Gitea => (
                Method::POST,
                json!({"content": base64(content.as_bytes()), "message": message, "branch": branch}),
            ),
            ForgeKind::GitHub => (
                Method::PUT,
                json!({"content": base64(content.as_bytes()), "message": message, "branch": branch}),
            ),
            ForgeKind::GitLab => (
                Method::POST,
                json!({"content": content, "commit_message": message, "branch": branch}),
            ),
        };
        self.http.send(method, url, Some(&body)).await?;
        Ok(())
    }
}

/// Standard base64 with padding (the contents APIs of Gitea and GitHub take it).
fn base64(bytes: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let n = chunk
            .iter()
            .enumerate()
            .fold(0u32, |acc, (i, b)| acc | (u32::from(*b) << (16 - 8 * i)));
        for i in 0..4 {
            if i <= chunk.len() {
                out.push(char::from(TABLE[((n >> (18 - 6 * i)) & 63) as usize]));
            } else {
                out.push('=');
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::base64;

    #[test]
    fn base64_matches_the_standard_vectors() {
        for (plain, coded) in [
            ("", ""),
            ("f", "Zg=="),
            ("ab", "YWI="),
            ("foo", "Zm9v"),
            ("foob", "Zm9vYg=="),
            ("fooba", "Zm9vYmE="),
            ("foobar", "Zm9vYmFy"),
        ] {
            assert_eq!(base64(plain.as_bytes()), coded);
        }
    }
}
