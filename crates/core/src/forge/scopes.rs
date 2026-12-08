//! Which token scopes an account cannot live without and which only power one feature.
//! The adapters report missing scopes by name; this module classifies them per forge so the
//! app can tell "cannot sync" (required) from "one feature unavailable" (optional).

use serde::Serialize;

use crate::model::ForgeKind;

/// How much the account depends on a scope.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ScopeNeed {
    /// Without it the account cannot sync at all.
    Required,
    /// Without it one feature is unavailable; syncing keeps working.
    Optional,
}

/// The feature a missing optional scope switches off.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ScopeFeature {
    /// Reading user, repos and issues: the sync itself.
    Sync,
    /// Posting answers as comments and closing issues (#243): the same permission on every forge.
    Answer,
    /// Pushing, merging, labels and the CI file: what working directly and the orchestrator need
    /// beyond answering (#978, Forgejo/Gitea `write:repository`).
    Work,
    /// Only creating or deleting repositories from Gitoodo (#978): Forgejo/Gitea
    /// `write:organization` for repositories of organisations, GitHub `delete_repo`.
    ManageRepos,
}

/// One scope the token of an account lacks, classified for its forge.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct MissingScope {
    pub scope: String,
    pub need: ScopeNeed,
    pub feature: ScopeFeature,
}

/// Need and feature of `scope` on forge `kind`. Unknown scopes (e.g. named in a 403 of a newer
/// forge) are optional: a single call failed, the sync did not.
#[must_use]
pub fn classify(kind: ForgeKind, scope: &str) -> (ScopeNeed, ScopeFeature) {
    use ScopeFeature::{Answer, ManageRepos, Sync, Work};
    use ScopeNeed::{Optional, Required};
    match (kind, scope) {
        (ForgeKind::Gitea, "read:user" | "read:repository" | "read:issue")
        | (ForgeKind::GitHub, "repo" | "public_repo" | "read:user" | "user")
        | (ForgeKind::GitLab, "read_api") => (Required, Sync),
        (ForgeKind::Gitea, "write:repository") => (Optional, Work),
        (ForgeKind::Gitea, "write:organization") | (ForgeKind::GitHub, "delete_repo") => {
            (Optional, ManageRepos)
        }
        (ForgeKind::Gitea, "write:issue") | (ForgeKind::GitLab, "api") => (Optional, Answer),
        _ => (Optional, Answer),
    }
}

/// Classifies the scopes an adapter reported missing, without blanks and duplicates.
#[must_use]
pub fn classify_all(kind: ForgeKind, scopes: &[String]) -> Vec<MissingScope> {
    let mut out: Vec<MissingScope> = Vec::new();
    for raw in scopes {
        let scope = raw.trim();
        if scope.is_empty() || out.iter().any(|m| m.scope == scope) {
            continue;
        }
        let (need, feature) = classify(kind, scope);
        out.push(MissingScope {
            scope: scope.to_owned(),
            need,
            feature,
        });
    }
    out
}

/// Whether any of `missing` keeps the account from syncing.
#[must_use]
pub fn blocks_sync(missing: &[MissingScope]) -> bool {
    missing.iter().any(|m| m.need == ScopeNeed::Required)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn need(kind: ForgeKind, scope: &str) -> ScopeNeed {
        classify(kind, scope).0
    }

    #[test]
    fn gitea_reading_is_required_and_writing_optional() {
        for scope in ["read:user", "read:repository", "read:issue"] {
            assert_eq!(
                need(ForgeKind::Gitea, scope),
                ScopeNeed::Required,
                "{scope}"
            );
        }
        assert_eq!(
            classify(ForgeKind::Gitea, "write:issue"),
            (ScopeNeed::Optional, ScopeFeature::Answer)
        );
    }

    #[test]
    fn github_repo_and_user_are_required() {
        assert_eq!(need(ForgeKind::GitHub, "repo"), ScopeNeed::Required);
        assert_eq!(need(ForgeKind::GitHub, "read:user"), ScopeNeed::Required);
    }

    #[test]
    fn gitlab_read_api_is_required_api_only_for_answering() {
        assert_eq!(need(ForgeKind::GitLab, "read_api"), ScopeNeed::Required);
        assert_eq!(
            classify(ForgeKind::GitLab, "api"),
            (ScopeNeed::Optional, ScopeFeature::Answer)
        );
    }

    #[test]
    fn work_and_repo_management_scopes_are_optional() {
        assert_eq!(
            classify(ForgeKind::Gitea, "write:repository"),
            (ScopeNeed::Optional, ScopeFeature::Work)
        );
        assert_eq!(
            classify(ForgeKind::Gitea, "write:organization"),
            (ScopeNeed::Optional, ScopeFeature::ManageRepos)
        );
        assert_eq!(
            classify(ForgeKind::GitHub, "delete_repo"),
            (ScopeNeed::Optional, ScopeFeature::ManageRepos)
        );
    }

    #[test]
    fn unknown_scopes_are_optional() {
        assert_eq!(need(ForgeKind::Gitea, "write:package"), ScopeNeed::Optional);
    }

    #[test]
    fn classify_all_drops_blanks_and_duplicates_and_flags_blocking() {
        let scopes = ["api", " api ", "", "read_api"].map(str::to_owned);
        let missing = classify_all(ForgeKind::GitLab, &scopes);
        let names: Vec<&str> = missing.iter().map(|m| m.scope.as_str()).collect();
        assert_eq!(names, ["api", "read_api"]);
        assert!(blocks_sync(&missing));
        assert!(!blocks_sync(&missing[..1]));
    }
}
