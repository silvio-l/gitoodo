//! Recovery after machine faults (#982): an issue that is `stalled` only because its machine
//! could not start a worker (no run reached the agent, see
//! [`super::dispatch::fault::Ledger`]) goes back into the queue: `stalled` goes, `ready` comes,
//! with a short note on the issue. The dispatcher asks for it at its start and after a machine
//! recovered; the classifier writes it ([`crate::service_rpc::Flag::Restore`]).

use super::catalog::{self, READY, STALLED};
use super::config::Profile;
use crate::forge::{ForgeAdapter, ForgeError};
use crate::forge_language::Locale;
use crate::labels::LabelChange;
use crate::model::{IssueKind, Repo};

/// Which note goes on an issue that goes back into the queue; [`crate::authorship::mark`] adds
/// the machine marker.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Note {
    /// A recovered issue: the worker machine could not start a worker.
    Machine,
    /// An issue whose stall no longer holds ([`crate::stall::resolved`]): a start dialog fixed
    /// since, or a lease released since.
    Resolved,
}

impl Note {
    /// The note in `locale`, the language on the forge (#1890); `stalled -> ready` stays.
    #[must_use]
    pub const fn text(self, locale: Locale) -> &'static str {
        let t = super::note_texts::texts(locale);
        match self {
            Self::Machine => t.stall_machine,
            Self::Resolved => t.stall_resolved,
        }
    }
}

/// The label change that puts a stalled issue back into the queue: every `stalled` label (by its
/// actual name) and every other status go, `ready` comes under the name the profile gives it.
/// `None` when the issue carries no `stalled` label (someone already moved it on).
#[must_use]
pub fn restore_change(labels: &[String], profile: &Profile) -> Option<LabelChange> {
    let mut remove: Vec<String> = labels
        .iter()
        .filter(|l| profile.canonical(l) == STALLED)
        .cloned()
        .collect();
    if remove.is_empty() {
        return None;
    }
    let has_ready = labels.iter().any(|l| profile.canonical(l) == READY);
    let add = if has_ready {
        Vec::new()
    } else {
        vec![profile.name(READY).to_owned()]
    };
    // Other statuses are exclusive with `ready`.
    remove.extend(
        labels
            .iter()
            .filter(|l| {
                let canonical = profile.canonical(l);
                catalog::is_status(canonical) && canonical != READY
            })
            .cloned(),
    );
    Some(LabelChange { add, remove })
}

/// What [`restore`] did with one issue.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Restore {
    /// The note is posted, `stalled` removed, `ready` set.
    Done,
    /// Nothing to do: the issue is closed or no longer stalled.
    Unchanged,
}

/// Reads `repo#number` fresh and, if it is still open and `stalled`, posts the note and puts it
/// back into the queue ([`restore_change`]) with `note` ([`Note`]), in the language on the forge
/// for the issue (#1890): `locale` maps its title and body to it. The caller knows that the cause
/// of the stall no longer holds.
///
/// # Errors
/// The first [`ForgeError`] of the read, the note or a label write.
pub async fn restore(
    adapter: &dyn ForgeAdapter,
    repo: &Repo,
    number: u64,
    profile: &Profile,
    (note, locale): (Note, &(dyn Fn(&str) -> Locale + Sync)),
) -> Result<Restore, ForgeError> {
    let issue = adapter.get_issue(repo, number, IssueKind::Issue).await?;
    if !issue.open {
        return Ok(Restore::Unchanged);
    }
    let Some(change) = restore_change(&issue.labels, profile) else {
        return Ok(Restore::Unchanged);
    };
    // The note first: a failure afterwards leaves the issue stalled with its explanation, and the
    // next recovery round finishes the change.
    adapter
        .post_comment(
            repo,
            number,
            IssueKind::Issue,
            &crate::authorship::mark(
                note.text(locale(&format!("{}\n\n{}", issue.title, issue.body))),
            ),
        )
        .await?;
    if !change.add.is_empty() {
        adapter
            .add_labels(repo, number, IssueKind::Issue, &change.add)
            .await?;
    }
    for label in &change.remove {
        adapter
            .remove_label(repo, number, IssueKind::Issue, label)
            .await?;
    }
    Ok(Restore::Done)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn labels(names: &[&str]) -> Vec<String> {
        names.iter().map(|s| (*s).to_owned()).collect()
    }

    #[test]
    fn a_restore_swaps_stalled_for_ready_and_keeps_the_rest() {
        let profile = Profile::default();
        let change =
            restore_change(&labels(&["stalled", "type:bug", "priority:p1"]), &profile).unwrap();
        assert_eq!(change.add, ["ready"]);
        assert_eq!(change.remove, ["stalled"]);
        let change = restore_change(&labels(&["stalled", "in-progress"]), &profile).unwrap();
        assert_eq!(change.remove, ["stalled", "in-progress"]);
        let change = restore_change(&labels(&["stalled", "ready"]), &profile).unwrap();
        assert!(change.add.is_empty());
        assert_eq!(restore_change(&labels(&["ready"]), &profile), None);
        assert_eq!(restore_change(&[], &profile), None);
    }

    #[test]
    fn the_note_is_marked_as_written_by_gitoodo() {
        for locale in Locale::ALL {
            for note in [Note::Machine, Note::Resolved] {
                let body = crate::authorship::mark(note.text(locale));
                assert!(crate::authorship::is_automated(&body));
                assert!(body.contains(crate::authorship::AUTO_MARKER));
            }
        }
    }
}
