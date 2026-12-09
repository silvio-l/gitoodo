//! Built-in test and CI guidance and the repository sources that take precedence over it.

use crate::forge::{ForgeAdapter, ForgeError};
use crate::forge_language::Locale;
use crate::model::Repo;
use crate::{inputs, pr_care, repo_branches, repo_context};
use serde::Serialize;
use std::fmt::Write as _;
use std::path::PathBuf;

pub use crate::inputs::LocalContextDirectory;

/// Return the checkout only if its origin matches this repository's web or advertised SSH URL.
///
/// # Errors
/// The forge failed to look up the repository details for an SSH clone.
pub async fn verified_working_copy(
    adapter: &dyn ForgeAdapter,
    repo: &Repo,
    copy: PathBuf,
) -> Result<Option<LocalContextDirectory>, ForgeError> {
    let candidate = tokio::task::spawn_blocking(move || {
        let copy = LocalContextDirectory::open(copy).ok()?;
        match crate::repo_clone::inspect(copy.path()) {
            crate::repo_clone::Folder::Repo {
                origin: Some(origin),
            } if copy.still_at_path() => Some((copy, origin)),
            _ => None,
        }
    })
    .await
    .ok()
    .flatten();
    let Some((copy, origin)) = candidate else {
        return Ok(None);
    };
    let matches = if let Ok(remote) = url::Url::parse(&origin)
        && matches!(remote.scheme(), "http" | "https")
    {
        url::Url::parse(&repo.html_url).is_ok_and(|web| {
            remote.origin() == web.origin() && same_http_repo_path(&remote, &web, &repo.full_name)
        })
    } else if let Some(remote) = ssh_url(&origin) {
        adapter
            .repo_settings(repo)
            .await?
            .ssh_clone_url
            .as_deref()
            .and_then(ssh_url)
            .is_some_and(|expected| {
                remote
                    .host_str()
                    .zip(expected.host_str())
                    .is_some_and(|(a, b)| a.eq_ignore_ascii_case(b))
                    && remote.port().unwrap_or(22) == expected.port().unwrap_or(22)
                    && remote.username() == expected.username()
                    && repo_url_path(&remote) == repo_url_path(&expected)
            })
    } else {
        false
    };
    Ok(matches.then_some(copy))
}

/// Normalize Git's SCP-style spelling for comparison with an SSH URL.
fn ssh_url(remote: &str) -> Option<url::Url> {
    let remote = if remote.contains("://") {
        url::Url::parse(remote).ok()?
    } else {
        let start = remote
            .split_once('@')
            .filter(|(login, _)| !login.contains(':'))
            .map_or(0, |(login, _)| login.len() + 1);
        let host = &remote[start..];
        let colon = if host.starts_with('[') {
            host.find("]:")? + 1
        } else {
            host.find(':')?
        };
        let (authority, path) = remote.split_at(start + colon);
        if authority.contains('/') {
            return None;
        }
        url::Url::parse(&format!(
            "ssh://{authority}/{}",
            path[1..].trim_start_matches('/')
        ))
        .ok()?
    };
    (remote.scheme() == "ssh" && remote.has_host()).then_some(remote)
}

/// Repository names are compared without ASCII case, while the forge installation path is exact.
/// A clone suffix belongs to the origin URL only. A web name may itself end in `.git`.
fn same_http_repo_path(remote: &url::Url, web: &url::Url, full_name: &str) -> bool {
    let split_path = |url: &url::Url| {
        let path = url.path().trim_end_matches('/');
        let separator = path
            .rmatch_indices('/')
            .nth(full_name.split('/').count() - 1)?
            .0;
        Some((
            path[..=separator].to_owned(),
            path[separator + 1..].to_owned(),
        ))
    };
    let (Some((remote_prefix, remote_name)), Some((web_prefix, web_name))) =
        (split_path(remote), split_path(web))
    else {
        return false;
    };
    remote_prefix == web_prefix
        && remote_name
            .strip_suffix(".git")
            .unwrap_or(&remote_name)
            .eq_ignore_ascii_case(&web_name)
}

fn repo_url_path(url: &url::Url) -> &str {
    let path = url.path().trim_matches('/');
    path.strip_suffix(".git").unwrap_or(path)
}

/// Versioned defaults, available for every repository. Repository sources supplement them
/// and take precedence where they conflict. The browser build imports the same text files.
#[must_use]
pub const fn defaults(locale: Locale) -> &'static str {
    match locale {
        Locale::De => include_str!("de.md"),
        Locale::En => include_str!("en.md"),
        Locale::ZhHans => include_str!("zh-Hans.md"),
        Locale::Hi => include_str!("hi.md"),
        Locale::Es => include_str!("es.md"),
        Locale::Ar => include_str!("ar.md"),
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Source {
    pub path: String,
    pub text: String,
    pub local: bool,
}

#[derive(Debug, Default, PartialEq, Eq, Serialize)]
pub struct Instructions {
    pub sources: Vec<Source>,
    pub unreadable_local: Vec<String>,
}

impl Instructions {
    /// Shared guidance for the worker and the review, in order of precedence.
    #[must_use]
    pub fn prompt(&self, locale: Locale) -> String {
        let mut section = format!(
            "## Repository guidance for tests and CI\n\n\
             Repository rules below supplement the built-in guidance and take precedence where \
             they conflict. Respect applicable repository exceptions.\n\n{}",
            defaults(locale)
        );
        for source in &self.sources {
            let origin = if source.local { "local" } else { "base branch" };
            let _ = write!(
                section,
                "\n### `{}` ({origin})\n\n{}\n",
                source.path,
                source.text.trim_end()
            );
        }
        for path in &self.unreadable_local {
            let _ = writeln!(
                section,
                "\nLocal repository rules could not be read from `{path}`."
            );
        }
        section
    }
}

/// Repository instructions on the target branch and, when available, in the local working copy.
/// A path occupied on the target branch takes precedence over a local copy.
///
/// # Errors
/// A forge request failed. Local failures are included alongside the readable sources.
pub async fn sources(
    adapter: &dyn ForgeAdapter,
    repo: &Repo,
    integration: Option<&str>,
    copy: Option<&LocalContextDirectory>,
) -> Result<Instructions, ForgeError> {
    let branch = repo_branches::target(adapter, repo, integration).await?;
    for_branch(adapter, repo, branch.as_deref(), copy).await
}

/// Read instructions for a specific work target, which can differ from the integration branch.
///
/// # Errors
/// The forge could not resolve the branch or read its rules.
pub async fn for_branch(
    adapter: &dyn ForgeAdapter,
    repo: &Repo,
    branch: Option<&str>,
    copy: Option<&LocalContextDirectory>,
) -> Result<Instructions, ForgeError> {
    let commit = match branch {
        Some(branch) => adapter.branch_head(repo, branch).await?,
        None => None,
    };
    at_commit(adapter, repo, commit.as_deref(), copy).await
}

/// Read instructions at the exact base commit, independently of changes in a pull request.
///
/// # Errors
/// The forge could not read the commit's rules.
pub async fn at_commit(
    adapter: &dyn ForgeAdapter,
    repo: &Repo,
    commit: Option<&str>,
    copy: Option<&LocalContextDirectory>,
) -> Result<Instructions, ForgeError> {
    let mut instructions = Instructions::default();
    let mut local_names = inputs::CONTEXT_FILES.to_vec();
    if let Some(commit) = commit {
        let entries = adapter.context_root_entries(repo, commit).await?;
        local_names.retain(|name| !entries.iter().any(|entry| entry.name == *name));
        let context = repo_context::forge::tracked_files(
            adapter,
            repo,
            commit,
            inputs::CONTEXT_FILES,
            &entries,
        )
        .await?;
        instructions
            .sources
            .extend(context.into_iter().filter_map(|file| {
                file.content.map(|text| Source {
                    path: file.path,
                    text,
                    local: false,
                })
            }));
        // The entire guide is already among the context files when it is a regular file.
        if let Some(rules) = adapter.file_at(repo, pr_care::FILE_PATH, commit).await? {
            instructions.sources.push(Source {
                path: pr_care::FILE_PATH.to_owned(),
                text: rules.content,
                local: false,
            });
        }
    }

    if let Some(copy) = copy {
        for (path, text) in inputs::local_context_contents(copy, &local_names) {
            match text {
                Ok(text) => instructions.sources.push(Source {
                    path,
                    text,
                    local: true,
                }),
                Err(error) => {
                    tracing::warn!(file = path, %error, "could not read local repository context");
                    instructions.unreadable_local.push(path);
                }
            }
        }
    }

    Ok(instructions)
}
