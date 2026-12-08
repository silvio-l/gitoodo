//! Periodic git maintenance (#771). In clones Gitoodo owns (below `clone_root`): `git worktree
//! prune`, `git remote prune origin` and `git gc --auto`. In the user's own checkouts only
//! `git worktree prune`: their remote-tracking refs, packs and reflogs are the user's business.

use crate::orchestration::dispatch::worktree::Auth;
use std::path::Path;

/// Whose checkout it is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Owner {
    /// Below `clone_root`: Gitoodo cloned it.
    Gitoodo,
    /// A projects folder or a repo's own `local_path`.
    User,
}

/// Gitoodo owns the checkout when it lies below the (expanded) clone root.
#[must_use]
pub fn owner(checkout: &Path, clone_root: &Path) -> Owner {
    if super::scan::below(checkout, clone_root) {
        Owner::Gitoodo
    } else {
        Owner::User
    }
}

/// The maintenance steps for a checkout of `owner`, as git arguments.
#[must_use]
pub fn steps(owner: Owner) -> &'static [&'static [&'static str]] {
    match owner {
        Owner::Gitoodo => &[
            &["worktree", "prune"],
            &["remote", "prune", "origin"],
            &["gc", "--auto", "--quiet"],
        ],
        Owner::User => &[&["worktree", "prune"]],
    }
}

/// Runs the steps; `remote prune` asks the forge and authenticates as `auth` (skipped without).
/// The forge is asked from a scratch git directory ([`crate::token_git::remote_heads`]); the
/// remote-tracking refs of branches that are gone are then removed in the checkout without
/// token. Returns one line per failed step.
#[must_use]
pub fn run(checkout: &Path, owner: Owner, auth: Option<&Auth<'_>>) -> Vec<String> {
    let mut errors = Vec::new();
    for args in steps(owner) {
        let network = args.first() == Some(&"remote");
        let result = if network {
            match auth {
                Some(auth) => prune_remote(checkout, auth),
                None => continue,
            }
        } else {
            super::git(checkout, args).map(drop)
        };
        if let Err(err) = result {
            errors.push(format!("{}: {err}", checkout.display()));
        }
    }
    errors
}

/// `git remote prune origin` without a token in the checkout: the branch list comes from the
/// account's address, the stale `refs/remotes/origin/*` go locally.
fn prune_remote(checkout: &Path, auth: &Auth<'_>) -> Result<(), String> {
    let heads = crate::token_git::remote_heads(auth.url, (auth.user, auth.token, auth.askpass))
        .map_err(|e| e.to_string())?;
    let live: std::collections::BTreeSet<String> = heads
        .into_iter()
        .filter_map(|(name, _)| name.strip_prefix("refs/heads/").map(str::to_owned))
        .collect();
    let mut list = crate::token_git::local_command(checkout);
    list.args([
        "for-each-ref",
        "--format=%(refname)",
        "refs/remotes/origin/",
    ]);
    let known = crate::token_git::local_output_blocking(list).map_err(|e| e.to_string())?;
    for name in stale_tracking(&known, &live) {
        let mut delete = crate::token_git::local_command(checkout);
        delete.args(["update-ref", "-d", &name]);
        crate::token_git::local_output_blocking(delete).map_err(|e| e.to_string())?;
    }
    Ok(())
}

/// Remote-tracking refs in `known` (one per line) whose branch is not in `live`; `origin/HEAD`
/// stays.
fn stale_tracking(known: &str, live: &std::collections::BTreeSet<String>) -> Vec<String> {
    known
        .lines()
        .map(str::trim)
        .filter(|name| {
            name.strip_prefix("refs/remotes/origin/")
                .is_some_and(|branch| branch != "HEAD" && !live.contains(branch))
        })
        .map(str::to_owned)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn user_checkouts_only_get_worktree_prune() {
        assert_eq!(steps(Owner::User), &[&["worktree", "prune"][..]]);
        assert!(steps(Owner::Gitoodo).iter().any(|s| s[0] == "gc"));
        let tmp = tempfile::tempdir().unwrap();
        let clones = tmp.path().join("repos");
        std::fs::create_dir_all(clones.join("o/r")).unwrap();
        assert_eq!(owner(&clones.join("o/r"), &clones), Owner::Gitoodo);
        assert_eq!(owner(tmp.path(), &clones), Owner::User);
    }

    #[test]
    fn only_gone_branches_lose_their_tracking_ref() {
        let live: std::collections::BTreeSet<String> = ["dev".to_owned(), "a/b".to_owned()].into();
        let known = "refs/remotes/origin/HEAD\nrefs/remotes/origin/dev\nrefs/remotes/origin/a/b\n\
                     refs/remotes/origin/gone\n";
        assert_eq!(stale_tracking(known, &live), ["refs/remotes/origin/gone"]);
    }
}
