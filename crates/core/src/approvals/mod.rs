//! Repository approval policy (#2135, `docs/orchestrator/approvals.md`): who must approve a pull
//! request and when Gitoodo may merge it itself.
//!
//! The policy lives in [`.gitoodo/approvals.yml`](FILE_PATH), read **only from the repository's
//! target branch**. Changes to the file inside an open pull request are validated and reported
//! with line numbers, and take effect only after the pull request is merged. Without the file,
//! Gitoodo merges as before.
//!
//! Every changed file gets the outcome of the rules that name it (or `default`), overrides adjust
//! a rule under conditions over the pull request's facts (`review = pass`, changed lines/files,
//! authors, target branch), protected files always require a person, and the strictest result
//! across all files wins. Approvals count from forge reviews or from Gitoodo's "Asked of me"
//! (`kind="approval"` question block); a push that changes the diff content expires earlier
//! approvals, while a rebase or squash with the same diff keeps them.

pub mod check;
pub mod codeowners;
pub mod condition;
pub mod count;
pub mod eval;
pub mod gaps;
pub mod observe;
pub mod policy;
pub mod store;
mod texts;
pub mod yaml;

use crate::forge::{ForgeAdapter, ForgeError};
use crate::model::Repo;
use serde::{Deserialize, Serialize};

/// The policy file on the repository's target branch.
pub const FILE_PATH: &str = ".gitoodo/approvals.yml";

/// The status check Gitoodo sets on the pull request's head commit.
pub const STATUS_CONTEXT: &str = "gitoodo/approvals";

/// The machine marker of the policy's single edited note on the pull request conversation.
pub const NOTE_MARKER: &str = "<!-- gitoodo:approvals-note -->";

/// The id prefix of the `kind="approval"` question block Gitoodo asks on the linked issue.
pub const QUESTION_PREFIX: &str = "pr-approval-";

/// One file changed by a pull request.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileChange {
    pub path: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub old_path: Option<String>,
    pub added: u64,
    pub removed: u64,
}

impl FileChange {
    #[must_use]
    pub fn new(path: impl Into<String>, added: u64, removed: u64) -> Self {
        Self {
            path: path.into(),
            old_path: None,
            added,
            removed,
        }
    }

    /// Every path this change touches: the current one, and the previous one on a rename.
    pub fn paths(&self) -> impl Iterator<Item = &str> {
        std::iter::once(self.path.as_str()).chain(self.old_path.as_deref())
    }

    /// Whether `rule` covers this file (under its current or previous path).
    #[must_use]
    pub fn names(&self, rule: &policy::Rule) -> bool {
        self.paths().any(|p| rule.covers(p))
    }
}

/// Facts of a pull request that rules and override conditions evaluate against.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Facts {
    pub files: Vec<FileChange>,
    /// Pull request author and commit author logins (without leading `@`).
    pub authors: Vec<String>,
    /// Target (base) branch the pull request merges into.
    pub branch: String,
    /// Result of Gitoodo's own pull request review (#2134): `Some(true)` = pass,
    /// `Some(false)` = important findings open, `None` = not reviewed / unknown.
    pub review: Option<bool>,
}

/// Facts of a pull request read from the forge API for approval evaluation.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PullFacts {
    pub head_sha: String,
    pub base_branch: String,
    pub authors: Vec<String>,
    pub files: Vec<FileChange>,
    /// Content-only fingerprint of the diff ([`crate::pr_review::diff::fingerprint`]): unchanged
    /// across rebases or squashes whose added/removed lines and file paths did not change.
    pub fingerprint: String,
}

/// One active approval review on a pull request as read from the forge.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ForgeApproval {
    pub login: String,
    /// Commit SHA the review approved; empty when the forge does not report one (GitLab).
    pub commit_id: String,
    /// Stable identifier of the review on the forge.
    pub id: String,
}

/// One file's diff metadata for computing a content-only fingerprint when the forge returns
/// per-file patches rather than a single unified diff (GitHub `/files`, GitLab `/diffs`).
#[derive(Debug, Clone)]
pub struct PatchEntry {
    pub path: String,
    pub old_path: Option<String>,
    /// `"added"`, `"removed"`, `"renamed"`, `"modified"`, or empty.
    pub status: String,
    /// File modes before and after the change when supplied by the forge.
    pub modes: Option<(String, String)>,
    /// Unified diff patch hunks for this file, if the forge included them.
    pub patch: Option<String>,
    /// Fallback blob id for binary or huge files without a text patch.
    pub blob_sha: Option<String>,
}

/// Computes a content-only fingerprint from per-file patch entries, matching the invariants of
/// [`crate::pr_review::diff::fingerprint`]: independent of hunk line numbers, context lines and
/// ordering, sensitive to paths, renames, file status, added/removed lines and (when no patch is
/// returned) blob identity or the pull head when the forge supplies neither.
#[must_use]
pub fn fingerprint_patches(entries: &[PatchEntry], head: &str) -> String {
    let mut sorted: Vec<&PatchEntry> = entries.iter().collect();
    sorted.sort_by(|a, b| a.path.cmp(&b.path).then(a.old_path.cmp(&b.old_path)));
    let mut synthetic = String::new();
    for entry in sorted {
        let old = entry.old_path.as_deref().unwrap_or(&entry.path);
        synthetic.push_str(&format!("diff --git a/{old} b/{}\n", entry.path));
        if let Some(prev) = &entry.old_path
            && prev != &entry.path
        {
            synthetic.push_str(&format!("rename from {prev}\nrename to {}\n", entry.path));
        }
        let unknown = format!("unknown-at-{head}");
        let (before, after) = entry
            .modes
            .as_ref()
            .map_or((unknown.as_str(), unknown.as_str()), |(a, b)| {
                (a.as_str(), b.as_str())
            });
        match entry.status.as_str() {
            "added" => synthetic.push_str(&format!("new file mode {after}\n")),
            "removed" => synthetic.push_str(&format!("deleted file mode {before}\n")),
            _ => synthetic.push_str(&format!("old mode {before}\nnew mode {after}\n")),
        }
        if let Some(patch) = entry.patch.as_deref().filter(|patch| !patch.is_empty()) {
            synthetic.push_str(patch);
            if !patch.ends_with('\n') {
                synthetic.push('\n');
            }
        } else {
            let identity = entry.blob_sha.as_deref().unwrap_or(head);
            synthetic.push_str(&format!(
                "Binary files {old} and {} ({identity})\n",
                entry.path
            ));
        }
    }
    crate::pr_review::diff::fingerprint(&synthetic)
}

/// Stable question block id for approving `pull` at diff content `fingerprint`.
///
/// The id changes only when the diff content changes, so a rebase or squash with identical content
/// keeps an existing approval answer valid, while a push changing the diff asks anew.
#[must_use]
pub fn question_id(pull: u64, fingerprint: &str) -> String {
    let short: String = fingerprint
        .chars()
        .filter(char::is_ascii_alphanumeric)
        .take(12)
        .collect();
    if short.is_empty() {
        format!("{QUESTION_PREFIX}{pull}")
    } else {
        format!("{QUESTION_PREFIX}{pull}-{short}")
    }
}

/// The policy file as read from the repository's target branch.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Found {
    pub branch: String,
    pub path: String,
    pub text: String,
    #[serde(default)]
    pub sha: Option<String>,
}

/// What the parser read from a policy text: either a valid [`policy::Policy`] or its
/// [`policy::Broken`] mistakes with line numbers.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum Preview {
    Valid {
        policy: policy::Policy,
        /// Blocks that let files change without approval and requirements nobody can fill
        /// (#2372).
        #[serde(default)]
        gaps: Vec<gaps::Gap>,
    },
    Broken {
        broken: policy::Broken,
    },
}

/// Parses `text` into a [`Preview`] for the UI editor and CLI checks, with the gaps found
/// without reading any account.
#[must_use]
pub fn preview(text: &str) -> Preview {
    preview_with(text, &gaps::Accounts::default())
}

/// Parses `text` into a [`Preview`] whose gaps take the readable `accounts` into account.
#[must_use]
pub fn preview_with(text: &str, accounts: &gaps::Accounts) -> Preview {
    match policy::parse(text) {
        Ok(policy) => {
            let gaps = gaps::find(&policy, accounts);
            Preview::Valid { policy, gaps }
        }
        Err(broken) => Preview::Broken { broken },
    }
}

/// [`preview`] of `text` for `repo`: its gaps know Gitoodo's own login and the teams the policy
/// names, as far as the forge lets Gitoodo read them.
pub async fn preview_for(adapter: &dyn ForgeAdapter, repo: &Repo, text: &str) -> Preview {
    match policy::parse(text) {
        Ok(policy) => {
            let accounts = gaps::accounts(adapter, repo, &policy).await;
            let gaps = gaps::find(&policy, &accounts);
            Preview::Valid { policy, gaps }
        }
        Err(broken) => Preview::Broken { broken },
    }
}

/// Reads `.gitoodo/approvals.yml` strictly from `repo`'s target branch.
/// `Ok(None)` when the repository has no policy file or names no target branch.
///
/// # Errors
/// The forge did not answer.
pub async fn read(
    adapter: &dyn ForgeAdapter,
    repo: &Repo,
    integration: Option<&str>,
) -> Result<Option<Found>, ForgeError> {
    let Some(branch) = crate::repo_branches::target(adapter, repo, integration).await? else {
        return Ok(None);
    };
    Ok(adapter
        .file_at(repo, FILE_PATH, &branch)
        .await?
        .map(|file| Found {
            branch,
            path: FILE_PATH.to_owned(),
            text: file.content,
            sha: Some(file.sha),
        }))
}

/// A starter policy in observation mode (`mode: observe`), tailored to top-level folders present
/// in the repository (`dirs`), so new repositories can observe what Gitoodo would decide before
/// switching to `mode: enforce`.
#[must_use]
pub fn suggest(dirs: &[String]) -> String {
    let has = |name: &str| dirs.iter().any(|d| d.eq_ignore_ascii_case(name));
    let mut lines = vec![
        "# Approval policy for pull requests (read from the target branch only).".to_owned(),
        "# Starts in `observe`: Gitoodo reports its decision without blocking merges.".to_owned(),
        "# Switch to `mode: enforce` once the rules fit your repository.".to_owned(),
        "version: 1".to_owned(),
        "mode: observe".to_owned(),
        String::new(),
        "# Files no rule names need one person, so nothing goes in unseen.".to_owned(),
        "default:".to_owned(),
        "  seats: 1".to_owned(),
        "  gitoodo: merges".to_owned(),
        String::new(),
        "rules:".to_owned(),
        "  - purpose: Documentation may merge automatically after review".to_owned(),
        "    paths: [\"docs/**\", \"*.md\"]".to_owned(),
        "    seats: 0".to_owned(),
        "    gitoodo: merges".to_owned(),
        "    override:".to_owned(),
        "      - if: review != pass".to_owned(),
        "        seats: 1".to_owned(),
    ];
    let code_paths = if has("crates") && has("src") {
        "[\"crates/**\", \"src/**\"]"
    } else if has("crates") {
        "[\"crates/**\"]"
    } else if has("packages") {
        "[\"packages/**\"]"
    } else if has("src") {
        "[\"src/**\"]"
    } else {
        "[\"**\", \"!docs/**\", \"!*.md\"]"
    };
    lines.extend([
        String::new(),
        "  - purpose: Large source changes need a human approval".to_owned(),
        format!("    paths: {code_paths}"),
        "    seats: 0".to_owned(),
        "    gitoodo: merges".to_owned(),
        "    override:".to_owned(),
        "      - if: lines > 400 or review != pass".to_owned(),
        "        seats: 1".to_owned(),
        "        exclude_authors: true".to_owned(),
        String::new(),
        "  # Example for sensitive areas (uncomment and adjust paths / team):".to_owned(),
        "  # - purpose: Billing needs two reviewers, never the author".to_owned(),
        "  #   paths: [\"src/billing/**\"]".to_owned(),
        "  #   seats: 2".to_owned(),
        "  #   from: [\"@org/finance\"]".to_owned(),
        "  #   exclude_authors: true".to_owned(),
        "  #   gitoodo: waits".to_owned(),
    ]);
    lines.join("\n") + "\n"
}

/// What the repository settings and the setup assistant show for a repository's approval policy.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct View {
    /// The target branch; empty when the forge named none.
    pub branch: String,
    /// The policy file on the target branch; `None` when none exists yet.
    pub found: Option<Found>,
    /// What Gitoodo reads from the active file, or from `suggestion` when none exists yet.
    pub preview: Preview,
    /// Starter policy: one rule per assignment of the code owners file (#2384), else tailored to
    /// the repository's top-level layout.
    pub suggestion: String,
    /// What the starter took from the code owners file on the target branch; `None` when the
    /// repository has none.
    #[serde(default)]
    pub codeowners: Option<codeowners::Import>,
}

/// The starter policy and what it took from the code owners file: one rule per assignment when
/// `owners` (path and content) holds any, else [`suggest`] over `dirs`.
#[must_use]
pub fn starter(
    dirs: &[String],
    owners: Option<(&str, &str)>,
) -> (String, Option<codeowners::Import>) {
    let Some((path, text)) = owners else {
        return (suggest(dirs), None);
    };
    let (text, import) = codeowners::starter(path, text);
    (text.unwrap_or_else(|| suggest(dirs)), Some(import))
}

/// The first code owners file on `branch` ([`codeowners::CANDIDATES`]), looking only where
/// `entries` (the top folder) shows a file or folder for it. Unreadable files count as missing.
async fn read_codeowners(
    adapter: &dyn ForgeAdapter,
    repo: &Repo,
    branch: &str,
    entries: &[crate::forge::release::RepoEntry],
) -> Option<(String, String)> {
    for path in codeowners::CANDIDATES {
        let (top, nested) = path
            .split_once('/')
            .map_or((path, false), |(t, _)| (t, true));
        if !entries.iter().any(|e| e.name == top && e.dir == nested) {
            continue;
        }
        if let Ok(Some(file)) = adapter.file_at(repo, path, branch).await {
            return Some((path.to_owned(), file.content));
        }
    }
    None
}

/// Reads the [`View`] of `repo`.
///
/// # Errors
/// The forge did not answer for the repository or its policy file.
pub async fn view(
    adapter: &dyn ForgeAdapter,
    repo: &Repo,
    integration: Option<&str>,
) -> Result<View, ForgeError> {
    let branch = crate::repo_branches::target(adapter, repo, integration)
        .await?
        .unwrap_or_default();
    let found = read(adapter, repo, integration).await?;
    let mut dirs = Vec::new();
    let mut owners = None;
    if !branch.is_empty()
        && let Ok(entries) = adapter.root_entries(repo, &branch).await
    {
        if found.is_none() {
            owners = read_codeowners(adapter, repo, &branch, &entries).await;
        }
        dirs = entries
            .into_iter()
            .filter(|e| e.dir)
            .map(|e| e.name)
            .collect();
    }
    let (suggestion, codeowners) = starter(
        &dirs,
        owners.as_ref().map(|(p, t)| (p.as_str(), t.as_str())),
    );
    let parsed = preview_for(
        adapter,
        repo,
        found
            .as_ref()
            .map_or(suggestion.as_str(), |f| f.text.as_str()),
    )
    .await;
    Ok(View {
        branch,
        found,
        preview: parsed,
        suggestion,
        codeowners,
    })
}

/// The pull request [`propose`] opened.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Proposal {
    pub number: u64,
    pub url: String,
    pub branch: String,
}

/// The message [`propose`] refuses an enforcing policy with unconfirmed gaps with.
pub const GAPS_UNCONFIRMED: &str =
    "the policy enforces with gaps left: confirm them before proposing it";

/// Proposes `text` as `.gitoodo/approvals.yml` on a new branch with a pull request into the
/// repository's target branch. Refuses broken YAML/policy text before touching the forge, and an
/// enforcing policy with gaps ([`gaps::needs_confirmation`]) unless `gaps_confirmed`.
///
/// # Errors
/// Invalid policy text or unconfirmed gaps (422), missing target branch, or forge refusal.
pub async fn propose(
    adapter: &dyn ForgeAdapter,
    repo: &Repo,
    integration: Option<&str>,
    text: &str,
    gaps_confirmed: bool,
    stamp: i64,
    locale: crate::forge_language::Locale,
) -> Result<Proposal, ForgeError> {
    let refused = |message: String| ForgeError::Rejected {
        status: 422,
        message,
    };
    let parsed = match policy::parse(text) {
        Ok(parsed) => parsed,
        Err(broken) => {
            let first = broken
                .problems
                .first()
                .map_or_else(|| "invalid approval policy".to_owned(), ToString::to_string);
            return Err(refused(first));
        }
    };
    if !gaps_confirmed && parsed.mode == policy::Mode::Enforce {
        let accounts = gaps::accounts(adapter, repo, &parsed).await;
        if gaps::needs_confirmation(&parsed, &gaps::find(&parsed, &accounts)) {
            return Err(refused(GAPS_UNCONFIRMED.to_owned()));
        }
    }
    let base = crate::repo_branches::target(adapter, repo, integration)
        .await?
        .ok_or_else(|| refused("the repository names no target branch".to_owned()))?;
    let head = adapter
        .branch_head(repo, &base)
        .await?
        .ok_or_else(|| refused("the target branch has no commit".to_owned()))?;
    let existing = adapter
        .file_at(repo, FILE_PATH, &base)
        .await?
        .map(|f| f.sha);
    let branch = format!("gitoodo/approvals-{stamp}");
    let mut content = text.trim_end().to_owned();
    content.push('\n');
    adapter
        .commit_file(
            repo,
            &crate::forge::release::FileCommit {
                base: base.clone(),
                base_commit: head,
                branch: branch.clone(),
                path: FILE_PATH.to_owned(),
                content,
                message: "chore: approval policy for pull requests".to_owned(),
                existing,
            },
        )
        .await?;
    let words = texts::texts(locale);
    let pull = adapter
        .open_pull(
            repo,
            &crate::model::NewPull {
                title: words.proposal_title.to_owned(),
                body: texts::fill(
                    words.proposal_body,
                    &[("path", FILE_PATH), ("base", base.as_str())],
                ),
                head: branch.clone(),
                base,
            },
        )
        .await?;
    Ok(Proposal {
        number: pull.number,
        url: pull.html_url,
        branch,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn starter_policy_parses_cleanly_in_observe_mode() {
        for dirs in [
            vec![],
            vec!["src".into()],
            vec!["crates".into(), "src".into()],
            vec!["packages".into()],
        ] {
            let text = suggest(&dirs);
            let parsed = policy::parse(&text).expect("starter policy must parse");
            assert_eq!(parsed.mode, policy::Mode::Observe);
            assert_eq!(parsed.rules.len(), 2);
            // New files ask one person for files no rule names (#2372).
            assert_eq!(parsed.default.as_ref().map(|d| d.seats), Some(1));
            let gaps = gaps::find(&parsed, &gaps::Accounts::default());
            assert!(
                !gaps.iter().any(|g| matches!(
                    g,
                    gaps::Gap::Unreviewed {
                        block: gaps::Block::Default | gaps::Block::NoDefault
                    }
                )),
                "{gaps:?}"
            );
        }
    }

    #[test]
    fn starter_uses_code_owners_and_falls_back_to_the_folder_example() {
        let dirs = vec!["src".to_owned()];
        assert_eq!(starter(&dirs, None), (suggest(&dirs), None));

        let (text, import) = starter(&dirs, Some(("CODEOWNERS", "/docs/ @alice\n")));
        assert_eq!(import.map(|i| i.rules), Some(1));
        let parsed = policy::parse(&text).unwrap();
        assert_eq!(parsed.mode, policy::Mode::Observe);
        assert_eq!(parsed.rules[0].outcome.from, vec!["alice"]);

        // A file without any assignment keeps the folder example but still names its lines.
        let (text, import) = starter(&dirs, Some(("CODEOWNERS", "# nobody\n/src/ a@b.c\n")));
        assert_eq!(text, suggest(&dirs));
        assert_eq!(import.map(|i| i.skipped.len()), Some(1));
    }

    #[test]
    fn patch_fingerprint_ignores_line_shifts_and_catches_content_changes() {
        let base = vec![PatchEntry {
            path: "internal-notes".into(),
            old_path: None,
            status: "modified".into(),
            modes: Some(("100644".into(), "100644".into())),
            patch: Some("@@ -1,3 +1,4 @@\n line\n-old\n+new\n".into()),
            blob_sha: None,
        }];
        let rebased = vec![PatchEntry {
            path: "internal-notes".into(),
            old_path: None,
            status: "modified".into(),
            modes: Some(("100644".into(), "100644".into())),
            patch: Some("@@ -42,3 +45,4 @@\n different context\n-old\n+new\n".into()),
            blob_sha: None,
        }];
        let changed = vec![PatchEntry {
            path: "internal-notes".into(),
            old_path: None,
            status: "modified".into(),
            modes: Some(("100644".into(), "100644".into())),
            patch: Some("@@ -1,3 +1,4 @@\n line\n-old\n+different\n".into()),
            blob_sha: None,
        }];
        assert_eq!(
            fingerprint_patches(&base, "head1"),
            fingerprint_patches(&rebased, "head2")
        );
        assert_ne!(
            fingerprint_patches(&base, "head1"),
            fingerprint_patches(&changed, "head2")
        );
    }

    #[test]
    fn executable_bit_changes_the_fingerprint_of_an_added_script() {
        let mut script = PatchEntry {
            path: "script".into(),
            old_path: None,
            status: "added".into(),
            patch: Some("+exit 0\n".into()),
            blob_sha: None,
            modes: Some(("000000".into(), "100644".into())),
        };
        let before = fingerprint_patches(std::slice::from_ref(&script), "first");
        script.modes = Some(("000000".into(), "100755".into()));
        assert_ne!(before, fingerprint_patches(&[script], "second"));
    }

    #[test]
    fn omitted_patch_without_blob_identity_expires_on_head_change() {
        let entries = [PatchEntry {
            path: "assets/diagram.png".into(),
            old_path: None,
            status: "modified".into(),
            modes: Some(("100644".into(), "100644".into())),
            patch: Some(String::new()),
            blob_sha: None,
        }];
        assert_ne!(
            fingerprint_patches(&entries, "head1"),
            fingerprint_patches(&entries, "head2")
        );
    }

    #[test]
    fn question_id_stays_stable_for_same_fingerprint_and_short() {
        let id = question_id(42, "abcdef0123456789fedcba");
        assert_eq!(id, "pr-approval-42-abcdef012345");
        assert!(id.len() <= 64);
    }
}
