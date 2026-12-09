//! Baseline Actions workflows for GitHub, Forgejo and Gitea (#2753, #2795, #2796).
//!
//! Each supported stack ([`CiStack`]: Rust, Node.js, Python) shares a workflow using a Linux
//! runner (`ubuntu-latest` by default) with:
//! - path filtering so pure documentation changes skip toolchain setup, build and full tests;
//! - a cheap pre-merge gate (`pull_request`) that reports the required status check;
//! - expensive builds and integration/E2E suites restricted to post-merge pushes and manual
//!   `workflow_dispatch` runs;
//! - dependency and build-output caching;
//! - consecutive-merge batching on the target branch (`concurrency` with `cancel-in-progress`
//!   plus diffing against the last green push commit so cancelled intermediate merges never cause
//!   skipped code checks or falsely green runs);
//! - clear job status names and explicit skipped indicators.

use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::forge::release::RepoEntry;
use crate::repo_setup::{DEFAULT_RUNNER_LABEL, GATE_CHECK};

/// Default workflow path for the baseline GitHub Actions CI.
pub const GITHUB_WORKFLOW_PATH: &str = ".github/workflows/ci.yml";
/// Default workflow path for Forgejo Actions.
pub const FORGEJO_WORKFLOW_PATH: &str = ".forgejo/workflows/ci.yml";
/// Default workflow path for Gitea Actions.
pub const GITEA_WORKFLOW_PATH: &str = ".gitea/workflows/ci.yml";

const CHANGES_SCRIPT: &str = include_str!("../../templates/ci/actions/changes.sh");
const DOCS_JOB_NAME: &str = "Docs only (build & full tests skipped)";

enum ActionsForge {
    GitHub,
    Forgejo,
    Gitea,
}

const RUST_MANIFESTS: &[&str] = &["Cargo.toml"];
const NODE_MANIFESTS: &[&str] = &["package.json"];
const PYTHON_MANIFESTS: &[&str] = &[
    "pyproject.toml",
    "requirements.txt",
    "requirements-dev.txt",
    "setup.py",
    "setup.cfg",
    "Pipfile",
    "uv.lock",
    "poetry.lock",
];

/// Supported project stacks for baseline CI templates.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CiStack {
    Rust,
    Node,
    Python,
}

impl CiStack {
    /// Every supported stack in detection priority order.
    pub const ALL: [Self; 3] = [Self::Rust, Self::Node, Self::Python];

    /// Machine-readable identifier (`"rust"`, `"node"`, `"python"`).
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Rust => "rust",
            Self::Node => "node",
            Self::Python => "python",
        }
    }

    /// Human-readable stack label.
    #[must_use]
    pub const fn display_name(self) -> &'static str {
        match self {
            Self::Rust => "Rust",
            Self::Node => "Node.js",
            Self::Python => "Python",
        }
    }

    /// Top-level manifest files that identify this stack.
    #[must_use]
    pub const fn manifests(self) -> &'static [&'static str] {
        match self {
            Self::Rust => RUST_MANIFESTS,
            Self::Node => NODE_MANIFESTS,
            Self::Python => PYTHON_MANIFESTS,
        }
    }

    const fn actions_template(self) -> &'static str {
        match self {
            Self::Rust => include_str!("../../templates/ci/actions/rust.yml"),
            Self::Node => include_str!("../../templates/ci/actions/node.yml"),
            Self::Python => include_str!("../../templates/ci/actions/python.yml"),
        }
    }

    const fn full_job_name(self) -> &'static str {
        match self {
            Self::Rust => "Rust full (release build & integration tests)",
            Self::Node => "Node.js full (production build & integration tests)",
            Self::Python => "Python full (package build & integration tests)",
        }
    }
}

/// Parameters for rendering a baseline CI workflow template.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CiTemplateOptions {
    /// Target branch protected by the pre-merge gate and watched for post-merge runs. Empty uses the forge default.
    pub base_branch: String,
    /// Status check name reported by the pre-merge gate job (`gate`).
    pub gate_check: String,
    /// Runner label (`ubuntu-latest` by default).
    pub runner: String,
}

impl Default for CiTemplateOptions {
    fn default() -> Self {
        Self::github_default()
    }
}

impl CiTemplateOptions {
    /// Standard GitHub Actions settings (forge default branch, `gate`, `ubuntu-latest`).
    #[must_use]
    pub fn github_default() -> Self {
        Self {
            base_branch: String::new(),
            gate_check: GATE_CHECK.to_owned(),
            runner: DEFAULT_RUNNER_LABEL.to_owned(),
        }
    }

    /// Sets the target branch when the value is nonblank.
    #[must_use]
    pub fn with_base_branch(mut self, branch: &str) -> Self {
        let trimmed = branch.trim();
        if !trimmed.is_empty() {
            self.base_branch = trimmed.to_owned();
        }
        self
    }

    /// Sets the required pre-merge gate check name (falls back to [`GATE_CHECK`] when blank).
    #[must_use]
    pub fn with_gate_check(mut self, check: &str) -> Self {
        let trimmed = check.trim();
        if !trimmed.is_empty() {
            self.gate_check = trimmed.to_owned();
        }
        self
    }

    /// Sets the runner label (falls back to [`DEFAULT_RUNNER_LABEL`] when blank).
    #[must_use]
    pub fn with_runner(mut self, runner: &str) -> Self {
        let trimmed = runner.trim();
        if !trimmed.is_empty() {
            self.runner = trimmed.to_owned();
        }
        self
    }
}

/// A rendered CI workflow file matched to a detected [`CiStack`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RenderedCiTemplate {
    pub stack: CiStack,
    /// Repository-relative path where the workflow belongs.
    pub path: &'static str,
    /// Name of the pre-merge gate job.
    pub gate_check: String,
    /// Complete workflow YAML content.
    pub content: String,
}

/// Detects all matching [`CiStack`]s from top-level file names, in [`CiStack::ALL`] order.
#[must_use]
pub fn detect_stacks<S: AsRef<str>>(root_files: &[S]) -> Vec<CiStack> {
    CiStack::ALL
        .into_iter()
        .filter(|stack| {
            stack
                .manifests()
                .iter()
                .any(|manifest| root_files.iter().any(|f| f.as_ref() == *manifest))
        })
        .collect()
}

/// Detects the primary [`CiStack`] from top-level file names.
#[must_use]
pub fn detect_stack<S: AsRef<str>>(root_files: &[S]) -> Option<CiStack> {
    detect_stacks(root_files).into_iter().next()
}

/// Detects the primary [`CiStack`] from forge or local [`RepoEntry`] items (ignoring directories).
#[must_use]
pub fn detect_stack_from_entries(entries: &[RepoEntry]) -> Option<CiStack> {
    let files: Vec<&str> = entries
        .iter()
        .filter(|e| !e.dir)
        .map(|e| e.name.as_str())
        .collect();
    detect_stack(&files)
}

/// Detects the primary [`CiStack`] in a local checkout directory (`dir`), without network calls.
#[must_use]
pub fn detect_stack_in_dir(dir: &Path) -> Option<CiStack> {
    CiStack::ALL.into_iter().find(|stack| {
        stack
            .manifests()
            .iter()
            .any(|manifest| dir.join(manifest).is_file())
    })
}

/// Renders the baseline GitHub Actions workflow for `stack` with `options`.
#[must_use]
pub fn render_github_actions(stack: CiStack, options: &CiTemplateOptions) -> RenderedCiTemplate {
    render_actions(ActionsForge::GitHub, stack, options)
}

/// Renders the baseline workflow for Forgejo Actions. Use a Linux container runner with a
/// reachable Actions cache service. The PR status is `<check> / <check> (pull_request)`.
#[must_use]
pub fn render_forgejo_actions(stack: CiStack, options: &CiTemplateOptions) -> RenderedCiTemplate {
    render_actions(ActionsForge::Forgejo, stack, options)
}

/// Renders the baseline workflow for Gitea Actions (1.26+ for concurrency). Use a Linux container
/// runner with a reachable Actions cache service. The PR status is
/// `<check> / <check> (pull_request)`.
#[must_use]
pub fn render_gitea_actions(stack: CiStack, options: &CiTemplateOptions) -> RenderedCiTemplate {
    render_actions(ActionsForge::Gitea, stack, options)
}

fn render_actions(
    forge: ActionsForge,
    stack: CiStack,
    options: &CiTemplateOptions,
) -> RenderedCiTemplate {
    let branch = sanitize_single_line(&options.base_branch).trim().to_owned();
    let (trigger, target, changes_if, gate_if) = if branch.is_empty() {
        // The forge evaluates the repository default at job time. Event filters accept only
        // literal patterns, so automatic workflows apply the branch check to their jobs.
        (
            String::new(),
            "${{ github.event.repository.default_branch }}".to_owned(),
            "    if: github.event_name == 'workflow_dispatch' || (github.base_ref || github.ref_name) == github.event.repository.default_branch\n",
            " && github.base_ref == github.event.repository.default_branch",
        )
    } else {
        let quoted = yaml_single_quote_inner(&branch);
        (
            format!("\n    branches: ['{quoted}']"),
            format!("'{quoted}'"),
            "",
            "",
        )
    };
    let check = non_empty_or(&options.gate_check, GATE_CHECK);
    let runner = non_empty_or(&options.runner, DEFAULT_RUNNER_LABEL);

    let (forge_name, path, permissions, cache_source) = match forge {
        ActionsForge::GitHub => (
            "GitHub",
            GITHUB_WORKFLOW_PATH,
            "permissions:\n  contents: read\n  actions: read",
            "",
        ),
        ActionsForge::Forgejo => (
            "Forgejo",
            FORGEJO_WORKFLOW_PATH,
            "",
            "https://data.forgejo.org/",
        ),
        ActionsForge::Gitea => (
            "Gitea",
            GITEA_WORKFLOW_PATH,
            "permissions:\n  contents: read",
            "https://github.com/",
        ),
    };
    let (workflow_name, action_source, job_container, baseline_env, baseline_script) = match forge {
        ActionsForge::GitHub => (
            "CI",
            "",
            "",
            "RUN_ID: ${{ github.run_id }}\nWORKFLOW_FILE: ci.yml",
            include_str!("../../templates/ci/actions/last_green_github.sh"),
        ),
        ActionsForge::Forgejo | ActionsForge::Gitea => (
            check,
            "https://github.com/",
            "container: ghcr.io/catthehacker/ubuntu:act-22.04",
            "WORKFLOW_NAME: '{{workflow_name}}'\nFULL_JOB_NAME: '{{full_job_name}}'\nDOCS_JOB_NAME: '{{docs_job_name}}'",
            include_str!("../../templates/ci/actions/last_green_forge.sh"),
        ),
    };
    let rust_cache = match forge {
        ActionsForge::GitHub => {
            "- name: Cache Cargo dependencies and build outputs\n  uses: Swatinem/rust-cache@v2\n  with:\n    shared-key: rust"
        }
        ActionsForge::Forgejo | ActionsForge::Gitea => {
            include_str!("../../templates/ci/actions/rust_cache.yml")
        }
    };
    // Saving a fast gate cache must not occupy the immutable cache key for full build outputs.
    let build_cache_job = match forge {
        ActionsForge::GitHub => "",
        ActionsForge::Forgejo | ActionsForge::Gitea => "${{ github.job }}-",
    };
    let mut content = stack.actions_template().to_owned();
    for (placeholder, block) in [
        ("{{permissions}}", permissions),
        ("{{job_container}}", job_container),
        ("{{rust_cache}}", rust_cache),
        ("{{baseline_env}}", baseline_env),
        ("{{push_baseline}}", baseline_script),
        ("{{changes_script}}", CHANGES_SCRIPT),
        (
            "{{python_setup}}",
            include_str!("../../templates/ci/actions/python_setup.sh"),
        ),
    ] {
        content = splice_block(&content, placeholder, block);
    }
    let content = content
        .replace("{{forge}}", forge_name)
        .replace("{{action_source}}", action_source)
        .replace("{{cache_source}}", cache_source)
        .replace("{{build_cache_job}}", build_cache_job)
        .replace("{{full_job_name}}", stack.full_job_name())
        .replace("{{docs_job_name}}", DOCS_JOB_NAME)
        .replace("{{workflow_name}}", &yaml_single_quote_inner(workflow_name))
        .replace("{{branch_filter}}", &trigger)
        .replace("{{target_branch}}", &target)
        .replace("{{changes_if}}", changes_if)
        .replace("{{gate_branch_if}}", gate_if)
        .replace("{{check}}", &yaml_single_quote_inner(check))
        .replace("{{runner}}", &yaml_single_quote_inner(runner));

    RenderedCiTemplate {
        stack,
        path,
        gate_check: sanitize_single_line(check),
        content,
    }
}

/// Detects the stack of `entries` and renders its GitHub Actions workflow when supported.
#[must_use]
pub fn github_actions_for_entries(
    entries: &[RepoEntry],
    options: &CiTemplateOptions,
) -> Option<RenderedCiTemplate> {
    let stack = detect_stack_from_entries(entries)?;
    Some(render_github_actions(stack, options))
}

/// Detects the stack of local directory `dir` and renders its GitHub Actions workflow when
/// supported.
#[must_use]
pub fn github_actions_for_dir(
    dir: &Path,
    options: &CiTemplateOptions,
) -> Option<RenderedCiTemplate> {
    let stack = detect_stack_in_dir(dir)?;
    Some(render_github_actions(stack, options))
}

fn non_empty_or<'a>(value: &'a str, fallback: &'a str) -> &'a str {
    let trimmed = value.trim();
    if trimmed.is_empty() {
        fallback
    } else {
        trimmed
    }
}

fn sanitize_single_line(value: &str) -> String {
    value
        .chars()
        .filter(|c| !matches!(c, '\r' | '\n' | '\0'))
        .collect()
}

/// Escapes `value` for placement inside a YAML single-quoted scalar (`'...'`), stripping line
/// breaks so arbitrary branch/check/runner strings always produce valid single-line scalars.
fn yaml_single_quote_inner(value: &str) -> String {
    sanitize_single_line(value).replace('\'', "''")
}

/// Replaces a line containing `placeholder` with `block`, indenting every non-empty line of
/// `block` to match the placeholder's leading whitespace.
fn splice_block(template: &str, placeholder: &str, block: &str) -> String {
    let mut out = String::with_capacity(template.len() + block.len() + 256);
    for line in template.split_inclusive('\n') {
        if let Some(at) = line.find(placeholder) {
            let indent = &line[..at];
            for script_line in block.lines() {
                if !script_line.is_empty() {
                    out.push_str(indent);
                    out.push_str(script_line);
                }
                out.push('\n');
            }
        } else {
            out.push_str(line);
        }
    }
    out
}

#[cfg(test)]
mod tests;
