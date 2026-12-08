//! One reconcile round (#771), blocking: [`collect`] scans, the caller adds lease, worker and
//! forge facts, [`execute`] decides and removes. The dispatcher runs it for its own checkouts at
//! start and every sweep interval; the satellite runs `collect` and `execute` for its worktrees
//! on the main host's word (it knows no leases and no forge).

use super::apply::{self, Guard};
use super::plan::{Action, Input, IssueState, Why, decide};
use super::scan::{self, Found, Options, canon};
use super::status::{Blocked, Leftover};
use std::collections::BTreeSet;
use std::path::PathBuf;

/// Scans `checkouts` and every checkout a folder below the root points to, plus orphan folders.
/// Returns the found items and one line per checkout that could not be read.
#[must_use]
pub fn collect(checkouts: &[PathBuf], opts: &Options<'_>) -> (Vec<Found>, Vec<String>) {
    let (from_root, orphans) = scan::below_root(opts.root);
    let mut seen = BTreeSet::new();
    let mut found = Vec::new();
    let mut errors = Vec::new();
    for checkout in checkouts.iter().chain(&from_root) {
        if !checkout.join(".git").exists() || !seen.insert(canon(checkout)) {
            continue;
        }
        match scan::scan_checkout(checkout, opts) {
            Ok(items) => found.extend(items),
            Err(err) => errors.push(format!("{}: {err}", checkout.display())),
        }
    }
    let registered: BTreeSet<PathBuf> = found
        .iter()
        .filter_map(|f| f.path.as_deref().map(canon))
        .collect();
    // Each checkout's pushed content is read once per round, for all its orphans.
    let mut pushed = super::orphan::Pushed::new();
    found.extend(
        orphans
            .iter()
            .filter(|o| !registered.contains(&canon(o)))
            .map(|o| scan::orphan(o, &mut pushed)),
    );
    (found, errors)
}

/// The plan input of a found item.
#[must_use]
pub fn input_for(
    found: &Found,
    lease_held: bool,
    worker_running: bool,
    issue: IssueState,
) -> Input {
    Input {
        id: found.id(),
        worktree: found.path.is_some(),
        missing: found.missing,
        orphan: found.orphan,
        orphan_unsaved: found.contents.map(|c| c.unsaved),
        lease_held,
        worker_running,
        issue,
        facts: found.facts,
    }
}

/// What a round did.
#[derive(Debug, Default)]
pub struct Outcome {
    pub removed: Vec<(Found, Why)>,
    pub reports: Vec<(Found, Why)>,
    pub errors: Vec<String>,
}

/// Decides every item and carries the decision out. `still_free` is asked right before each
/// removal (a lease taken since the scan wins).
pub fn execute(
    items: Vec<(Found, Input)>,
    guard: &Guard<'_>,
    still_free: &dyn Fn(&Found) -> bool,
) -> Outcome {
    let mut out = Outcome::default();
    for (found, input) in items {
        let (action, why) = decide(&input);
        let result = match action {
            Action::Keep => continue,
            Action::Report => {
                out.reports.push((found, why));
                continue;
            }
            _ if !still_free(&found) => continue,
            _ => carry(&found, action, guard),
        };
        match result {
            Ok(()) => out.removed.push((found, why)),
            Err(err) => out.errors.push(err),
        }
    }
    out
}

/// Carries out one removing action (keep and report do nothing).
///
/// # Errors
/// Not Gitoodo's, or git fails.
pub fn carry(found: &Found, action: Action, guard: &Guard<'_>) -> Result<(), String> {
    match action {
        Action::Keep | Action::Report => Ok(()),
        // An orphan whose files are all saved (or build output) goes as a folder; one holding
        // files saved nowhere is backed up first (the dispatcher's backup, then discard).
        Action::Remove { .. } if found.orphan => found
            .path
            .as_deref()
            .map_or(Ok(()), |p| apply::remove_orphan(p, guard)),
        Action::Remove { delete_branch } => remove(found, delete_branch, guard),
        Action::Prune { delete_branch } => {
            apply::prune(&found.checkout).and_then(|()| branch(found, delete_branch, guard))
        }
        Action::DeleteBranch => branch(found, true, guard),
    }
}

/// What the main host tells a satellite to do with one of its items (#771), by [`Found::id`].
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Order {
    /// The main host's reconcile decision, made on the facts `seen` (#2105): the satellite
    /// carries it out only while its fresh scan finds the same, as a worker may have run there
    /// since. Absent from older main hosts: carried out as before.
    Apply {
        id: String,
        action: Action,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        seen: Option<super::scan::Facts>,
    },
    /// The user chose "Verwerfen".
    Discard { id: String },
}

/// Carries out `orders` on the items of a fresh scan; items `busy` says are in use (a worker
/// runs there) and ids no longer found are skipped. Returns one line per failure.
pub fn carry_out(
    found: &[Found],
    orders: &[Order],
    guard: &Guard<'_>,
    busy: &dyn Fn(&Found) -> bool,
) -> Vec<String> {
    let mut errors = Vec::new();
    for order in orders {
        let id = match order {
            Order::Apply { id, .. } | Order::Discard { id } => id,
        };
        let Some(item) = found.iter().find(|f| f.id() == *id) else {
            continue;
        };
        if busy(item) || changed(order, item) {
            continue;
        }
        let result = match order {
            Order::Apply { action, .. } => carry(item, *action, guard),
            Order::Discard { .. } => discard(item, guard),
        };
        if let Err(err) = result {
            errors.push(format!("{id}: {err}"));
        }
    }
    errors
}

/// The item is not what the order was decided on any more (a worker committed or left files
/// there since): the next round decides again.
fn changed(order: &Order, item: &Found) -> bool {
    matches!(order, Order::Apply { seen: Some(seen), .. } if *seen != item.facts)
}

fn remove(found: &Found, delete_branch: bool, guard: &Guard<'_>) -> Result<(), String> {
    if let Some(path) = &found.path {
        apply::remove_worktree(&found.checkout, path, guard)?;
    }
    branch(found, delete_branch, guard)
}

fn branch(found: &Found, delete: bool, guard: &Guard<'_>) -> Result<(), String> {
    match (&found.branch, delete) {
        (Some(b), true) => apply::delete_branch(&found.checkout, b, guard),
        _ => Ok(()),
    }
}

/// "Verwerfen": removes a leftover with its branch, whatever it holds (the user decided).
///
/// # Errors
/// Not Gitoodo's, or git fails.
pub fn discard(found: &Found, guard: &Guard<'_>) -> Result<(), String> {
    if found.orphan {
        let Some(path) = found.path.as_deref() else {
            return Ok(());
        };
        apply::remove_orphan(path, guard)?;
        // The branch a backup committed its files on, once the folder is gone.
        return match apply::orphan_branch(path, guard.prefix) {
            Some(b) if found.checkout.join(".git").exists() => {
                apply::delete_branch(&found.checkout, &b, guard)
            }
            _ => Ok(()),
        };
    }
    if found.missing {
        apply::prune(&found.checkout)?;
        return branch(found, true, guard);
    }
    remove(found, true, guard)
}

/// The leftover entry of a reported item.
#[must_use]
pub fn leftover(found: &Found, host: &str, why: Why, issue: Option<&str>, now: i64) -> Leftover {
    let parsed = issue.and_then(crate::work_key::WorkKey::parse);
    // An orphan without a known issue is named by its folders: `<repo>/<n>`.
    let folders = parsed
        .is_none()
        .then(|| found.path.as_deref().filter(|_| found.orphan))
        .flatten()
        .and_then(super::orphan::repo_and_number);
    let mut leftover = Leftover {
        id: found.id(),
        host: host.to_owned(),
        issue: issue.map(str::to_owned),
        repo: parsed
            .as_ref()
            .map(|k| k.repo.clone())
            .or_else(|| folders.as_ref().map(|(r, _)| r.clone())),
        number: parsed.map(|k| k.number()).or(folders.map(|(_, n)| n)),
        branch: found.branch.clone(),
        path: found.path.as_ref().map(|p| p.display().to_string()),
        checkout: found.checkout.display().to_string(),
        reason: why,
        commits: found.facts.unique_commits,
        dirty: found.facts.dirty,
        since: now,
        can_backup: true,
        blocked: None,
        bytes: found.contents.map(|c| c.bytes),
        unsaved_files: found.contents.map(|c| c.unsaved),
    };
    if let Some(why) = blocked(found) {
        leftover.block(why);
    }
    leftover
}

/// Why `found` cannot be saved as a backup branch, as far as the scan can tell (the dispatcher
/// adds an unknown repository and a failed try).
fn blocked(found: &Found) -> Option<Blocked> {
    if !found.orphan {
        return found.branch.is_none().then_some(Blocked::NoBranch);
    }
    let path = found.path.as_deref()?;
    // A folder that lost its git link (a removal stopped halfway, #1901) is saved to the
    // checkout its siblings belong to (`orphan::checkout`); only without one it cannot be.
    if found.contents.is_none() {
        Some(Blocked::Unreadable)
    } else if found.checkout != path {
        None
    } else if !path.join(".git").exists() {
        Some(Blocked::NotGit)
    } else {
        Some(Blocked::RepoUnknown)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hygiene::orphan::Pushed;

    /// #2105: a satellite carries out the main host's order only on the facts it was decided
    /// on; a worker that committed or left files there since keeps the item for the next round.
    #[test]
    fn an_order_waits_when_the_item_changed_since_the_decision() {
        let clean = scan::Facts {
            known: true,
            ..scan::Facts::default()
        };
        let item = Found {
            checkout: PathBuf::from("/c"),
            path: Some(PathBuf::from("/c/7")),
            branch: Some("gitoodo/7".into()),
            marker: None,
            missing: false,
            orphan: false,
            contents: None,
            facts: clean,
        };
        let order = |seen| Order::Apply {
            id: item.id(),
            action: Action::Remove {
                delete_branch: true,
            },
            seen,
        };
        assert!(!changed(&order(Some(clean)), &item));
        assert!(!changed(&order(None), &item), "an older main host's order");
        let dirty = scan::Facts {
            dirty: true,
            ..clean
        };
        assert!(changed(&order(Some(dirty)), &item));
        let mut committed = item.clone();
        committed.facts.unique_commits = 1;
        assert!(changed(&order(Some(clean)), &committed));
        // The field is optional on the wire both ways.
        let old: Order =
            serde_json::from_str(r#"{"kind":"apply","id":"x","action":{"kind":"keep"}}"#).unwrap();
        assert!(matches!(old, Order::Apply { seen: None, .. }));
    }

    #[test]
    fn a_leftover_that_cannot_be_saved_says_why() {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().join("app/12");
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join("draft.txt"), "x").unwrap();
        let why = |found: &Found| leftover(found, "local", Why::Orphan, None, 0).blocked;

        let mut found = scan::orphan(&folder, &mut Pushed::new());
        assert_eq!(why(&found), Some(Blocked::NotGit));
        // A git link to a checkout that is gone: no repository to save it to.
        std::fs::write(folder.join(".git"), "gitdir: /nowhere/.git/worktrees/12\n").unwrap();
        found = scan::orphan(&folder, &mut Pushed::new());
        assert_eq!(why(&found), Some(Blocked::RepoUnknown));
        found.contents = None;
        assert_eq!(why(&found), Some(Blocked::Unreadable));

        let worktree = Found {
            checkout: dir.path().to_path_buf(),
            path: Some(dir.path().join("app/13")),
            branch: None,
            marker: None,
            missing: false,
            orphan: false,
            contents: None,
            facts: scan::Facts::default(),
        };
        let mut l = leftover(&worktree, "local", Why::Unsaved, None, 0);
        assert_eq!(l.blocked, Some(Blocked::NoBranch));
        assert!(!l.can_backup);
        l.block(Blocked::Failed);
        assert!(l.can_backup, "a failed try is tried again");
    }
}
