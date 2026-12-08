//! Deleting leftover labels from the activation preview (#386): repository labels without a
//! catalog entry. Nothing here runs on its own; the user picks the labels and confirms first.
//!
//! [`access`] tells whether the token may delete labels, [`usage`] counts the issues and pulls
//! that carry each label for the confirmation, and [`delete`] removes the chosen labels with one
//! forge call each. [`delete`] reads the labels again and refuses every name that is (or became)
//! part of the catalog, so a stale preview can never delete a catalog label.

use serde::Serialize;

use crate::forge::{ForgeAdapter, ForgeError};
use crate::model::Repo;
use crate::orchestration::activation::activation_preview;
use crate::orchestration::config::Profile;

/// Why the token may not delete labels.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Denial {
    /// The user's role in the repo does not allow managing labels.
    Role,
    /// The token lacks a scope; `scopes` names them.
    Scope,
}

/// Whether deleting labels is possible. Unknown rights count as allowed: the forge still checks
/// every call, and a refusal shows on the label.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Access {
    pub allowed: bool,
    pub denial: Option<Denial>,
    /// Missing scopes when `denial` is `scope`.
    pub scopes: Vec<String>,
}

/// Issues and pulls (open and closed) carrying one label; `None` when the count failed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct LabelUse {
    pub name: String,
    pub uses: Option<u64>,
}

/// Outcome of deleting one label. `error` is a stable code: a [`ForgeError::category`], or
/// `catalog` for a name the catalog knows (never deleted).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Deletion {
    pub name: String,
    pub error: Option<String>,
}

/// Error code of a name that belongs to the catalog.
pub const CATALOG: &str = "catalog";

/// Whether the token may delete labels in `repo`.
pub async fn access(forge: &dyn ForgeAdapter, repo: &Repo) -> Access {
    if let Ok(settings) = forge.repo_settings(repo).await
        && settings.can_manage_labels == Some(false)
    {
        return Access {
            allowed: false,
            denial: Some(Denial::Role),
            scopes: Vec::new(),
        };
    }
    let scopes = forge.missing_scopes().await.unwrap_or_default();
    if scopes.is_empty() {
        Access {
            allowed: true,
            denial: None,
            scopes,
        }
    } else {
        Access {
            allowed: false,
            denial: Some(Denial::Scope),
            scopes,
        }
    }
}

/// Usage count of each of `names`, in the given order. A failed count is `None`, the rest go on.
pub async fn usage(forge: &dyn ForgeAdapter, repo: &Repo, names: &[String]) -> Vec<LabelUse> {
    let mut out = Vec::with_capacity(names.len());
    for name in names {
        out.push(LabelUse {
            name: name.clone(),
            uses: forge.label_usage(repo, name).await.ok(),
        });
    }
    out
}

/// Deletes each of `names` that is still a leftover label of `repo`, one call per label, in the
/// given order. An error on one label does not stop the others. A label that is already gone
/// counts as deleted.
///
/// # Errors
/// Only when the current labels of the repo cannot be read; then nothing is deleted.
pub async fn delete(
    forge: &dyn ForgeAdapter,
    repo: &Repo,
    names: &[String],
    profile: &Profile,
) -> Result<Vec<Deletion>, ForgeError> {
    let held = forge.repo_labels(repo).await?;
    let held_names: Vec<String> = held.iter().map(|l| l.spec.name.clone()).collect();
    let leftovers = activation_preview(&held_names, profile).untouched;
    let mut out = Vec::with_capacity(names.len());
    for name in names {
        let error = if leftovers.contains(name) {
            match held.iter().find(|l| &l.spec.name == name) {
                Some(label) => match forge.delete_repo_label(repo, label).await {
                    Ok(()) | Err(ForgeError::NotFound) => None,
                    Err(err) => Some(err.category().to_owned()),
                },
                None => None,
            }
        } else if held_names.contains(name) {
            Some(CATALOG.to_owned())
        } else {
            // Not in the repo any more: nothing left to delete.
            None
        };
        out.push(Deletion {
            name: name.clone(),
            error,
        });
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::forge::maintenance::{LabelSpec, RepoLabel};
    use crate::forge::settings::RepoSettings;
    use crate::model::{Comment, Issue, IssueKind, IssueQuery, LabelCount, User};
    use async_trait::async_trait;
    use std::sync::Mutex;

    #[derive(Default)]
    struct Fake {
        labels: Vec<&'static str>,
        /// Deleting this label fails with `forbidden`.
        refuse: Option<&'static str>,
        can_manage: Option<bool>,
        missing: Vec<String>,
        deleted: Mutex<Vec<String>>,
    }

    fn repo() -> Repo {
        Repo {
            full_name: "o/r".into(),
            owner: "o".into(),
            size_kb: None,
            forge_id: 1,
            html_url: "http://x/o/r".into(),
        }
    }

    #[async_trait]
    impl ForgeAdapter for Fake {
        async fn repo_labels(&self, _: &Repo) -> Result<Vec<RepoLabel>, ForgeError> {
            Ok(self
                .labels
                .iter()
                .enumerate()
                .map(|(i, name)| RepoLabel {
                    id: i as u64,
                    spec: LabelSpec {
                        name: (*name).into(),
                        color: "000000".into(),
                        description: String::new(),
                    },
                })
                .collect())
        }
        async fn delete_repo_label(&self, _: &Repo, label: &RepoLabel) -> Result<(), ForgeError> {
            if self.refuse == Some(label.spec.name.as_str()) {
                return Err(ForgeError::Forbidden {
                    missing_scope: None,
                });
            }
            self.deleted.lock().unwrap().push(label.spec.name.clone());
            Ok(())
        }
        async fn label_usage(&self, _: &Repo, label: &str) -> Result<u64, ForgeError> {
            if label == "broken" {
                return Err(ForgeError::Unreachable);
            }
            Ok(label.len() as u64)
        }
        async fn repo_settings(&self, _: &Repo) -> Result<RepoSettings, ForgeError> {
            Ok(RepoSettings {
                can_manage_labels: self.can_manage,
                ..RepoSettings::default()
            })
        }
        async fn current_user(&self) -> Result<User, ForgeError> {
            unreachable!()
        }
        async fn missing_scopes(&self) -> Result<Vec<String>, ForgeError> {
            Ok(self.missing.clone())
        }
        async fn list_repos(&self) -> Result<Vec<Repo>, ForgeError> {
            Ok(vec![repo()])
        }
        async fn list_issues(&self, _: &Repo, _: &IssueQuery) -> Result<Vec<Issue>, ForgeError> {
            unreachable!()
        }
        async fn get_issue(&self, _: &Repo, _: u64, _: IssueKind) -> Result<Issue, ForgeError> {
            unreachable!()
        }
        async fn list_comments(
            &self,
            _: &Repo,
            _: u64,
            _: IssueKind,
        ) -> Result<Vec<Comment>, ForgeError> {
            unreachable!()
        }
        async fn post_comment(
            &self,
            _: &Repo,
            _: u64,
            _: IssueKind,
            _: &str,
        ) -> Result<Comment, ForgeError> {
            unreachable!()
        }
        async fn close_issue(&self, _: &Repo, _: u64, _: IssueKind) -> Result<(), ForgeError> {
            unreachable!()
        }
        async fn label_counts(
            &self,
            _: &Repo,
            _: &[String],
        ) -> Result<Vec<LabelCount>, ForgeError> {
            unreachable!()
        }
    }

    fn names(list: &[&str]) -> Vec<String> {
        list.iter().map(|s| (*s).to_owned()).collect()
    }

    #[tokio::test]
    async fn deletes_leftovers_refuses_catalog_and_goes_on_after_an_error() {
        let fake = Fake {
            labels: vec!["wontfix", "duplicate", "ready", "prd"],
            refuse: Some("wontfix"),
            ..Fake::default()
        };
        let out = delete(
            &fake,
            &repo(),
            &names(&["wontfix", "ready", "duplicate", "gone"]),
            &Profile::default(),
        )
        .await
        .unwrap();
        let errors: Vec<Option<&str>> = out.iter().map(|d| d.error.as_deref()).collect();
        assert_eq!(
            errors,
            vec![Some("forbidden"), Some(CATALOG), None, None],
            "{out:?}"
        );
        assert_eq!(*fake.deleted.lock().unwrap(), names(&["duplicate"]));
    }

    #[tokio::test]
    async fn usage_keeps_counting_after_a_failed_label() {
        let out = usage(&Fake::default(), &repo(), &names(&["broken", "abc"])).await;
        assert_eq!(out[0].uses, None);
        assert_eq!(out[1].uses, Some(3));
    }

    #[tokio::test]
    async fn access_names_the_reason_and_allows_when_unknown() {
        let open = access(&Fake::default(), &repo()).await;
        assert!(open.allowed);
        let role = Fake {
            can_manage: Some(false),
            ..Fake::default()
        };
        assert_eq!(access(&role, &repo()).await.denial, Some(Denial::Role));
        let scope = Fake {
            can_manage: Some(true),
            missing: names(&["write:issue"]),
            ..Fake::default()
        };
        let denied = access(&scope, &repo()).await;
        assert_eq!(
            (denied.allowed, denied.denial, denied.scopes),
            (false, Some(Denial::Scope), names(&["write:issue"]))
        );
    }
}
