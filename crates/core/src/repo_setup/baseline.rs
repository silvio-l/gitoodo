//! Files offered by repository setup, using the tree that actually reached the target branch.

use super::{DEFAULT_RUNNER_LABEL, FileSuggestion, SetupProfile};
use crate::ci_template::{self, CiTemplateOptions};
use crate::forge::release::RepoEntry;
use crate::forge::{ForgeAdapter, ForgeError};
use crate::gitlab_ci::{self, GitLabCiConfig};
use crate::model::{ForgeKind, Repo};

pub(super) fn guidance(entries: &[RepoEntry]) -> (FileSuggestion, bool) {
    let existing = crate::repo_context::CONTEXT_FILES.iter().find_map(|path| {
        entries
            .iter()
            .find(|entry| entry.name.eq_ignore_ascii_case(path))
    });
    let defaults = crate::repository_instructions::defaults(crate::forge_language::Locale::En);
    let content = defaults
        .split_once("\n## CI")
        .map_or(defaults, |(tests, _)| tests);
    (
        FileSuggestion {
            path: existing.map_or("AGENTS.md", |entry| &entry.name).into(),
            content: content.to_owned(),
        },
        existing.is_some(),
    )
}

pub(super) async fn workflow(
    forge: &dyn ForgeAdapter,
    kind: ForgeKind,
    entries: &[RepoEntry],
    profile: &SetupProfile,
    runner: Option<&str>,
) -> Result<Option<FileSuggestion>, ForgeError> {
    let entries: Vec<_> = entries.iter().filter(|e| !e.link).cloned().collect();
    if kind == ForgeKind::GitLab {
        let config = GitLabCiConfig::new()
            .with_target_branch(&profile.base_branch)
            .with_gate_job(&profile.gate_check);
        return Ok(
            gitlab_ci::render_for_entries(&entries, &config).map(|(_, content)| FileSuggestion {
                path: gitlab_ci::GITLAB_CI_PATH.into(),
                content,
            }),
        );
    }
    let Some(stack) = ci_template::detect_stack_from_entries(&entries) else {
        return Ok(None);
    };
    let options = CiTemplateOptions::default()
        .with_base_branch(&profile.base_branch)
        .with_gate_check(&profile.gate_check)
        .with_runner(runner.unwrap_or(DEFAULT_RUNNER_LABEL));
    let rendered = match kind {
        ForgeKind::Gitea if forge.is_forgejo().await? => {
            ci_template::render_forgejo_actions(stack, &options)
        }
        ForgeKind::Gitea => ci_template::render_gitea_actions(stack, &options),
        ForgeKind::GitHub => ci_template::render_github_actions(stack, &options),
        ForgeKind::GitLab => unreachable!("GitLab uses its own renderer"),
    };
    Ok(Some(FileSuggestion {
        path: rendered.path.into(),
        content: rendered.content,
    }))
}

pub(super) async fn has_workflows(
    forge: &dyn ForgeAdapter,
    kind: ForgeKind,
    repo: &Repo,
    revision: &str,
    entries: &[RepoEntry],
) -> Result<bool, ForgeError> {
    let roots: &[&str] = match kind {
        ForgeKind::GitLab => {
            return Ok(entries
                .iter()
                .any(|entry| entry.name == gitlab_ci::GITLAB_CI_PATH));
        }
        ForgeKind::GitHub => &[".github"],
        ForgeKind::Gitea => &[".forgejo", ".gitea"],
    };
    for root in roots {
        let Some(entry) = entries.iter().find(|entry| entry.name == *root) else {
            continue;
        };
        if !entry.dir || entry.link {
            return Ok(true);
        }
        match forge
            .directory_entries(repo, revision, &format!("{root}/workflows"))
            .await
        {
            Ok(entries)
                if entries
                    .iter()
                    .any(|entry| entry.name.ends_with(".yml") || entry.name.ends_with(".yaml")) =>
            {
                return Ok(true);
            }
            Ok(_) | Err(ForgeError::NotFound) => {}
            Err(err) => return Err(err),
        }
    }
    Ok(false)
}

pub(super) async fn matches(
    forge: &dyn ForgeAdapter,
    repo: &Repo,
    revision: &str,
    file: &FileSuggestion,
) -> bool {
    forge
        .file_at(repo, &file.path, revision)
        .await
        .is_ok_and(|found| {
            found.is_some_and(|found| found.content.lines().eq(file.content.lines()))
        })
}
