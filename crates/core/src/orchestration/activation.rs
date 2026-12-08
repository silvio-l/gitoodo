//! Activation preview (spec 5.6): what activating a repository would do to its labels.

use super::catalog;
use super::config::Profile;
use crate::forge::{ForgeAdapter, ForgeError};
use crate::model::Repo;
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Mapped {
    pub existing: String,
    pub catalog: String,
    /// The label has to be renamed to `catalog` (a legacy name); `false` when it already is the
    /// catalog label.
    pub rename: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ActivationPreview {
    /// Existing labels the catalog recognises, by exact name or by legacy name.
    pub mapped: Vec<Mapped>,
    /// Catalog labels the repository does not have yet.
    pub to_create: Vec<String>,
    /// Existing labels the catalog does not know. Never deleted automatically.
    pub untouched: Vec<String>,
}

/// Canonical name of an existing label for the preview: its configured role, else the legacy
/// table (the only place old German names are still read), else the label itself.
fn preview_canonical<'a>(name: &'a str, profile: &'a Profile) -> &'a str {
    let canonical = profile.canonical(name);
    if canonical == name {
        catalog::alias(name)
    } else {
        canonical
    }
}

pub fn activation_preview(existing: &[String], profile: &Profile) -> ActivationPreview {
    let catalog: Vec<String> = profile.catalog().into_iter().map(|l| l.name).collect();
    let mut preview = ActivationPreview::default();
    let mut covered = BTreeSet::new();
    for name in existing {
        let target = profile.name(preview_canonical(name, profile));
        if catalog.iter().any(|c| c == target) {
            covered.insert(target.to_owned());
            preview.mapped.push(Mapped {
                existing: name.clone(),
                catalog: target.to_owned(),
                rename: name != target,
            });
        } else {
            preview.untouched.push(name.clone());
        }
    }
    preview.to_create = catalog
        .into_iter()
        .filter(|c| !covered.contains(c))
        .collect();
    preview
}

/// Outcome of renaming one label.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Renamed {
    pub existing: String,
    pub catalog: String,
    /// `None` when renamed; otherwise `exists` (the catalog name is taken, nothing is merged) or
    /// a [`ForgeError::category`].
    pub error: Option<String>,
}

/// Error code of a rename skipped because the catalog name already exists in the repository.
pub const EXISTS: &str = "exists";

/// Why [`migrate_labels`] did nothing.
#[derive(Debug)]
pub enum MigrationError {
    /// The user has not confirmed the preview; nothing was changed.
    Unconfirmed,
    Forge(ForgeError),
}

/// Renames the legacy labels of `repo` to their catalog names, so issues keep their labels (#464).
/// Only runs with `confirmed`; without it nothing is read or changed. The labels are read again,
/// so a stale preview cannot rename more than the current one would. A rename whose target name
/// already exists is skipped (`exists`): merging two labels is left to the user. That includes a
/// name an earlier rename of this run took: two legacy names of one catalog label (`an:mensch`,
/// `ready-for-human`) give one rename and one `exists`, never two labels of the same name (Forgejo
/// and Gitea accept duplicate names, #591). Missing catalog labels are created by the caller's
/// usual creation step; nothing is deleted.
///
/// # Errors
/// `Unconfirmed` without confirmation, or when the labels cannot be read.
pub async fn migrate_labels(
    forge: &dyn ForgeAdapter,
    repo: &Repo,
    profile: &Profile,
    confirmed: bool,
) -> Result<Vec<Renamed>, MigrationError> {
    if !confirmed {
        return Err(MigrationError::Unconfirmed);
    }
    let held = forge
        .repo_labels(repo)
        .await
        .map_err(MigrationError::Forge)?;
    let names: Vec<String> = held.iter().map(|l| l.spec.name.clone()).collect();
    let mut taken: BTreeSet<String> = names.iter().cloned().collect();
    let specs = profile.catalog();
    let mut out = Vec::new();
    for mapped in activation_preview(&names, profile)
        .mapped
        .into_iter()
        .filter(|m| m.rename)
    {
        let error = if taken.contains(&mapped.catalog) {
            Some(EXISTS.to_owned())
        } else if let (Some(label), Some(spec)) = (
            held.iter().find(|l| l.spec.name == mapped.existing),
            specs.iter().find(|s| s.name == mapped.catalog),
        ) {
            let renamed = crate::forge::maintenance::LabelSpec {
                name: spec.name.clone(),
                color: label.spec.color.clone(),
                description: label.spec.description.clone(),
            };
            match forge.put_repo_label(repo, Some(label), &renamed).await {
                Ok(()) => {
                    taken.insert(mapped.catalog.clone());
                    None
                }
                Err(e) => Some(e.category().to_owned()),
            }
        } else {
            continue;
        };
        out.push(Renamed {
            existing: mapped.existing,
            catalog: mapped.catalog,
            error,
        });
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preview_splits_labels_into_mapped_created_and_untouched() {
        let mut profile = Profile::default();
        let all = profile.catalog().len();
        let held = |names: &[&str]| names.iter().map(|s| (*s).to_owned()).collect::<Vec<_>>();
        // (existing, mapped pairs, untouched, number of labels to create)
        type Case<'a> = (Vec<String>, Vec<(&'a str, &'a str)>, Vec<&'a str>, usize);
        let cases: [Case; 4] = [
            (held(&[]), vec![], vec![], all),
            (
                held(&["status:bereit", "an:mensch", "prio:1", "ready"]),
                vec![
                    ("status:bereit", "ready"),
                    ("an:mensch", "needs-human"),
                    ("prio:1", "priority:p1"),
                    ("ready", "ready"),
                ],
                vec![],
                all - 3,
            ),
            (
                held(&["enhancement", "good first issue"]),
                vec![],
                vec!["enhancement", "good first issue"],
                all,
            ),
            (
                held(&["ready-for-human", "wontfix"]),
                vec![("ready-for-human", "needs-human")],
                vec!["wontfix"],
                all - 1,
            ),
        ];
        for (existing, mapped, untouched, create) in cases {
            let p = activation_preview(&existing, &profile);
            assert_eq!(
                p.mapped
                    .iter()
                    .map(|m| (m.existing.as_str(), m.catalog.as_str()))
                    .collect::<Vec<_>>(),
                mapped
            );
            assert_eq!(p.untouched, untouched);
            assert_eq!(p.to_create.len(), create);
        }
        // A renamed catalog label is recognised under its configured name.
        profile.names.insert("ready".into(), "Ready".into());
        let p = activation_preview(&["Ready".to_owned()], &profile);
        assert_eq!(p.mapped.len(), 1);
        assert!(!p.to_create.contains(&"Ready".to_owned()));
    }

    /// Every legacy group (status, type, release, severity, classification): what maps to the
    /// catalog is renamed, everything else stays as a remaining label; nothing is dropped.
    #[test]
    fn legacy_groups_are_mapped_or_kept_without_loss() {
        let legacy = [
            "status:bereit",
            "status:blockiert",
            "status:in-arbeit",
            "status:review",
            "an:mensch",
            "prio:1",
            "release:muss",
            "release:now",
            "release:blocker",
            "status:neu",
            "einordnung:fehlt",
            "typ:bug",
            "typ:feature",
            "typ:aufgabe",
            "release:später",
            "schwere:S0",
            "schwere:S1",
            "schwere:S2",
        ]
        .map(str::to_owned);
        let p = activation_preview(&legacy, &Profile::default());
        let renamed: Vec<_> = p
            .mapped
            .iter()
            .map(|m| (m.existing.as_str(), m.catalog.as_str()))
            .collect();
        assert_eq!(
            renamed,
            [
                ("status:bereit", "ready"),
                ("status:blockiert", "blocked"),
                ("status:in-arbeit", "in-progress"),
                ("status:review", "in-review"),
                ("an:mensch", "needs-human"),
                ("prio:1", "priority:p1"),
                ("release:muss", "release:next"),
                ("release:now", "release:next"),
                ("release:blocker", "release:next"),
            ]
        );
        // Retired markers and groups without a catalog label are kept, never deleted.
        assert_eq!(p.untouched.len(), legacy.len() - renamed.len());
        for kept in [
            "status:neu",
            "einordnung:fehlt",
            "typ:bug",
            "release:später",
            "schwere:S0",
        ] {
            assert!(p.untouched.iter().any(|l| l == kept), "{kept}");
        }
    }
}
