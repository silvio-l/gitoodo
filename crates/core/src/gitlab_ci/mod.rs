//! Stack detection and GitLab CI configuration templates (`.gitlab-ci.yml`) for Rust, Node.js and
//! Python repositories (#2797).
//!
//! Each rendered `.gitlab-ci.yml` targets GitLab's standard shared/hosted Linux Docker runners
//! without private runners:
//! - Pure documentation changes run only a fast documentation check on a minimal image and skip
//!   language build and test containers completely (keeping skipped checks visible as manual
//!   not-run jobs rather than green checks).
//! - Merge requests run only the cheap pre-merge gate; expensive release/package builds and
//!   integration/E2E suites run automatically only after merge (`push` to the target branch) or on
//!   manual pipeline triggers (`web`, `api`, `schedule`, `trigger`), while remaining runnable on
//!   request in merge requests.
//! - Dependencies and build outputs are cached separately inside `$CI_PROJECT_DIR`.
//! - Consecutive merges auto-cancel superseded runs (`workflow: auto_cancel`) and diff against the
//!   last verified target-branch commit so code changes from a canceled intermediate run are never
//!   skipped by a following documentation merge.

use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::forge::release::RepoEntry;
use crate::repo_setup::GATE_CHECK;

/// Repository-relative path of the generated GitLab CI configuration file.
pub const GITLAB_CI_PATH: &str = ".gitlab-ci.yml";

/// Default parent gate bridge job name on the head pipeline.
pub const DEFAULT_GATE_JOB: &str = GATE_CHECK;

const CHANGES_SCRIPT: &str = include_str!("../../templates/ci/gitlab/changes.sh");
const DOCS_CHECK_SCRIPT: &str = include_str!("../../templates/ci/gitlab/docs_check.sh");
const RUST_TEMPLATE: &str = include_str!("../../templates/ci/gitlab/rust.yml");
const NODE_TEMPLATE: &str = include_str!("../../templates/ci/gitlab/node.yml");
const PYTHON_TEMPLATE: &str = include_str!("../../templates/ci/gitlab/python.yml");

/// Top-level GitLab CI keywords that must never be used as a job name.
const RESERVED_GITLAB_KEYS: [&str; 12] = [
    "after_script",
    "before_script",
    "cache",
    "default",
    "image",
    "include",
    "pages",
    "services",
    "spec",
    "stages",
    "variables",
    "workflow",
];

/// Supported repository technology stacks for bundled GitLab CI templates.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum GitLabStack {
    Rust,
    Node,
    Python,
}

impl GitLabStack {
    /// All supported stacks in deterministic detection priority order.
    pub const ALL: [Self; 3] = [Self::Rust, Self::Node, Self::Python];

    /// Machine-readable slug (`"rust"`, `"node"`, `"python"`).
    #[must_use]
    pub const fn slug(self) -> &'static str {
        match self {
            Self::Rust => "rust",
            Self::Node => "node",
            Self::Python => "python",
        }
    }

    /// Human-readable stack label used in pipeline and job names.
    #[must_use]
    pub const fn display_name(self) -> &'static str {
        match self {
            Self::Rust => "Rust",
            Self::Node => "Node.js",
            Self::Python => "Python",
        }
    }

    /// Standard official Docker image used on GitLab shared Linux Docker runners.
    #[must_use]
    pub const fn default_image(self) -> &'static str {
        match self {
            Self::Rust => "rust:1-bookworm",
            Self::Node => "node:22-bookworm",
            Self::Python => "python:3.12-bookworm",
        }
    }

    /// Clear status name of the pre-merge gate job in the child pipeline.
    #[must_use]
    pub const fn gate_job_label(self) -> &'static str {
        match self {
            Self::Rust => "Rust gate (fmt, clippy, unit tests)",
            Self::Node => "Node.js gate (lint, typecheck, unit tests)",
            Self::Python => "Python gate (syntax, lint, unit tests)",
        }
    }

    /// Clear status name of the expensive post-merge / manual job in the child pipeline.
    #[must_use]
    pub const fn full_job_label(self) -> &'static str {
        match self {
            Self::Rust => "Rust full (release build & integration tests)",
            Self::Node => "Node.js full (build & integration tests)",
            Self::Python => "Python full (package build & full test suite)",
        }
    }

    /// Unrendered raw YAML template for this stack.
    #[must_use]
    pub const fn raw_template(self) -> &'static str {
        match self {
            Self::Rust => RUST_TEMPLATE,
            Self::Node => NODE_TEMPLATE,
            Self::Python => PYTHON_TEMPLATE,
        }
    }
}

/// Parameters for rendering a GitLab CI template.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GitLabCiConfig {
    /// Target branch for post-merge full runs (uses the forge default when blank).
    pub target_branch: String,
    /// Name of the parent gate bridge job on the head pipeline (falls back to `"gate"` when blank
    /// or reserved).
    pub gate_job: String,
    /// Optional runner tags; empty uses GitLab's untagged shared/hosted Linux Docker runners.
    pub runner_tags: Vec<String>,
}

impl Default for GitLabCiConfig {
    fn default() -> Self {
        Self {
            target_branch: String::new(),
            gate_job: DEFAULT_GATE_JOB.to_owned(),
            runner_tags: Vec::new(),
        }
    }
}

impl GitLabCiConfig {
    /// Default configuration (forge default branch, `gate`, untagged shared runners).
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Sets the target branch for post-merge full pipelines.
    #[must_use]
    pub fn with_target_branch(mut self, branch: impl Into<String>) -> Self {
        self.target_branch = branch.into();
        self
    }

    /// Sets the parent gate bridge job name.
    #[must_use]
    pub fn with_gate_job(mut self, gate_job: impl Into<String>) -> Self {
        self.gate_job = gate_job.into();
        self
    }

    /// Adds a single runner tag.
    #[must_use]
    pub fn with_runner_tag(mut self, tag: impl Into<String>) -> Self {
        self.runner_tags.push(tag.into());
        self
    }

    /// Replaces the runner tags list.
    #[must_use]
    pub fn with_runner_tags<I, S>(mut self, tags: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        self.runner_tags = tags.into_iter().map(Into::into).collect();
        self
    }

    /// Cleaned target branch. An empty value selects the forge default in the generated CI.
    #[must_use]
    pub fn effective_target_branch(&self) -> String {
        clean_scalar(&self.target_branch)
    }

    /// Cleaned gate job name, falling back to [`DEFAULT_GATE_JOB`] when empty, hidden (leading
    /// `.`), colliding with the classifier job, or matching a reserved GitLab CI top-level keyword.
    #[must_use]
    pub fn effective_gate_job(&self) -> String {
        let cleaned = clean_scalar(&self.gate_job);
        if cleaned.is_empty()
            || cleaned.starts_with('.')
            || cleaned.eq_ignore_ascii_case("Changes (path filter)")
            || RESERVED_GITLAB_KEYS
                .iter()
                .any(|k| cleaned.eq_ignore_ascii_case(k))
        {
            DEFAULT_GATE_JOB.to_owned()
        } else {
            cleaned
        }
    }

    /// Cleaned, non-empty, deduplicated runner tags in order.
    #[must_use]
    pub fn effective_runner_tags(&self) -> Vec<String> {
        let mut out = Vec::new();
        for raw in &self.runner_tags {
            let tag = clean_scalar(raw);
            if !tag.is_empty() && !out.contains(&tag) {
                out.push(tag);
            }
        }
        out
    }
}

/// Whether `name` is a root Python project manifest or lockfile.
fn is_python_manifest(name: &str) -> bool {
    if matches!(
        name,
        "pyproject.toml"
            | "setup.py"
            | "setup.cfg"
            | "Pipfile"
            | "Pipfile.lock"
            | "uv.lock"
            | "poetry.lock"
            | "requirements.txt"
    ) {
        return true;
    }
    let lower = name.to_ascii_lowercase();
    if lower == "requirements.txt" {
        return true;
    }
    if let Some(rest) = lower.strip_prefix("requirements")
        && let Some(middle) = rest.strip_suffix(".txt")
    {
        return (middle.starts_with('-') || middle.starts_with('_')) && middle.len() > 1;
    }
    false
}

/// Detects all matching [`GitLabStack`]s from top-level repository entries in priority order
/// (`Rust`, `Node`, `Python`). Directories and symbolic links are ignored.
#[must_use]
pub fn detect_stacks_from_entries(entries: &[RepoEntry]) -> Vec<GitLabStack> {
    let mut has_rust = false;
    let mut has_node = false;
    let mut has_python = false;

    for entry in entries {
        if entry.dir || entry.link {
            continue;
        }
        match entry.name.as_str() {
            "Cargo.toml" => has_rust = true,
            "package.json" => has_node = true,
            other if is_python_manifest(other) => has_python = true,
            _ => {}
        }
    }

    let mut stacks = Vec::with_capacity(3);
    if has_rust {
        stacks.push(GitLabStack::Rust);
    }
    if has_node {
        stacks.push(GitLabStack::Node);
    }
    if has_python {
        stacks.push(GitLabStack::Python);
    }
    stacks
}

/// Detects the primary [`GitLabStack`] from top-level repository entries.
#[must_use]
pub fn detect_stack_from_entries(entries: &[RepoEntry]) -> Option<GitLabStack> {
    detect_stacks_from_entries(entries).into_iter().next()
}

/// Detects all matching [`GitLabStack`]s in a local directory without following symbolic links.
#[must_use]
pub fn detect_stacks_in_dir(dir: &Path) -> Vec<GitLabStack> {
    let Ok(read_dir) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let entries: Vec<RepoEntry> = read_dir
        .flatten()
        .filter_map(|entry| {
            let file_type = entry.file_type().ok()?;
            let name = entry.file_name().to_string_lossy().into_owned();
            (name != ".git").then_some(RepoEntry {
                name,
                dir: file_type.is_dir(),
                link: file_type.is_symlink(),
            })
        })
        .collect();
    detect_stacks_from_entries(&entries)
}

/// Detects the primary [`GitLabStack`] in a local directory without following symbolic links.
#[must_use]
pub fn detect_stack_in_dir(dir: &Path) -> Option<GitLabStack> {
    detect_stacks_in_dir(dir).into_iter().next()
}

/// Renders the GitLab CI configuration (`.gitlab-ci.yml`) for `stack` with `config`.
#[must_use]
pub fn render_gitlab_ci(stack: GitLabStack, config: &GitLabCiConfig) -> String {
    let branch = config.effective_target_branch();
    let target_variable = if branch.is_empty() {
        "$CI_DEFAULT_BRANCH"
    } else {
        &branch
    };
    let gate_job = config.effective_gate_job();
    let tags = config.effective_runner_tags();

    let with_changes =
        replace_indented_block(stack.raw_template(), "{{changes_script}}", CHANGES_SCRIPT);
    let with_docs =
        replace_indented_block(&with_changes, "{{docs_check_script}}", DOCS_CHECK_SCRIPT);

    with_docs
        .replace("{{push_target_rule_if}}", &render_push_target_if(&branch))
        .replace(
            "{{target_branch_yaml}}",
            &yaml_double_quote(target_variable),
        )
        .replace("{{gate_job_key}}", &yaml_double_quote(&gate_job))
        .replace("{{runner_tags_block}}", &render_runner_tags_block(&tags))
}

/// Renders the GitLab CI configuration (`.gitlab-ci.yml`) for `stack` with default settings.
#[must_use]
pub fn render_default_gitlab_ci(stack: GitLabStack) -> String {
    render_gitlab_ci(stack, &GitLabCiConfig::default())
}

/// Detects the primary stack of `entries` and renders its `.gitlab-ci.yml`.
#[must_use]
pub fn render_for_entries(
    entries: &[RepoEntry],
    config: &GitLabCiConfig,
) -> Option<(GitLabStack, String)> {
    let stack = detect_stack_from_entries(entries)?;
    Some((stack, render_gitlab_ci(stack, config)))
}

/// Detects the primary stack of local folder `dir` and renders its `.gitlab-ci.yml`.
#[must_use]
pub fn render_for_dir(dir: &Path, config: &GitLabCiConfig) -> Option<(GitLabStack, String)> {
    let stack = detect_stack_in_dir(dir)?;
    Some((stack, render_gitlab_ci(stack, config)))
}

fn clean_scalar(raw: &str) -> String {
    raw.chars()
        .filter(|c| !c.is_control())
        .collect::<String>()
        .trim()
        .to_owned()
}

fn yaml_double_quote(value: &str) -> String {
    let mut out = String::with_capacity(value.len() + 2);
    out.push('"');
    for ch in value.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            c if c.is_control() => {}
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

fn render_push_target_if(branch: &str) -> String {
    if branch.is_empty() {
        return r#"'$CI_PIPELINE_SOURCE == "push" && $CI_COMMIT_BRANCH == $CI_DEFAULT_BRANCH'"#
            .to_owned();
    }
    let mut branch_lit = String::with_capacity(branch.len() + 2);
    branch_lit.push('"');
    for ch in branch.chars() {
        match ch {
            '\\' => branch_lit.push_str("\\\\"),
            '"' => branch_lit.push_str("\\\""),
            '$' => branch_lit.push_str("$$"),
            c if c.is_control() => {}
            c => branch_lit.push(c),
        }
    }
    branch_lit.push('"');
    let expr = format!("$CI_PIPELINE_SOURCE == \"push\" && $CI_COMMIT_BRANCH == {branch_lit}");
    if !branch.contains(['\'', '\\', '"']) {
        format!("'{expr}'")
    } else {
        yaml_double_quote(&expr)
    }
}

fn render_runner_tags_block(tags: &[String]) -> String {
    if tags.is_empty() {
        return String::new();
    }
    let mut block = String::from("\n  tags:");
    for tag in tags {
        block.push_str("\n    - ");
        block.push_str(&yaml_double_quote(tag));
    }
    block
}

fn replace_indented_block(template: &str, placeholder: &str, script: &str) -> String {
    let mut out = String::with_capacity(template.len() + script.len() + 256);
    for line in template.split_inclusive('\n') {
        if let Some(at) = line.find(placeholder) {
            let indent = &line[..at];
            for script_line in script.lines() {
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
