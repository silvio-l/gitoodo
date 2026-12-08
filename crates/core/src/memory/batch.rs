//! One change for several entries at once (#2236): the memory page's selection and the bundled
//! "Remember?" cards act on the entries a person ticked with Remember, Remove or Change scope.
//!
//! - Remove archives: the entry keeps its history and workers no longer get it. Its undo
//!   ([`BatchChange::Restore`]) sets it back to the status it had before it was removed.
//! - Only an archived entry can be deleted for good ([`Store::delete_archived`]); a person reaches
//!   that in the archive view only, after a confirmation.
//! - A batch is one transaction: a refusal for one entry changes none of them.

use super::{Edit, Entry, MemoryError, Origin, Scope, Status, Store};
use serde::Deserialize;

/// What a batch does to each of its entries.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(tag = "change", rename_all = "snake_case")]
pub enum BatchChange {
    /// Use it from now on (active).
    Remember,
    /// Archive it: kept with its history, no longer given to workers.
    Remove,
    /// Undo a removal: the status it had before it was archived.
    Restore,
    /// Apply it to `scope` from now on.
    Scope { scope: Scope },
}

impl Store {
    /// Applies `change` to every entry in `ids` as a person, in one transaction; the entries
    /// afterwards, in the order asked.
    ///
    /// # Errors
    /// An entry is missing, [`MemoryError::NotArchived`] for one a restore cannot undo, or the
    /// write fails; nothing is changed then.
    pub fn change_many(
        &mut self,
        ids: &[i64],
        change: &BatchChange,
        origin: Origin,
    ) -> Result<Vec<Entry>, MemoryError> {
        let tx = self.begin_write()?;
        let mut changed = Vec::with_capacity(ids.len());
        for &id in ids {
            let edit = match change {
                BatchChange::Remember => Edit {
                    status: Some(Status::Active),
                    ..Edit::default()
                },
                BatchChange::Remove => Edit {
                    status: Some(Status::Archived),
                    ..Edit::default()
                },
                BatchChange::Restore => Edit {
                    status: Some(self.status_before_removal(id)?),
                    ..Edit::default()
                },
                BatchChange::Scope { scope } => Edit {
                    scope: Some(scope.clone()),
                    ..Edit::default()
                },
            };
            changed.push(self.edit_in_transaction(id, edit, origin)?);
        }
        tx.commit()?;
        Ok(changed)
    }

    /// The status archived entry `id` had before it was archived; active when its history has none.
    fn status_before_removal(&self, id: i64) -> Result<Status, MemoryError> {
        if self.existing(id)?.status != Status::Archived {
            return Err(MemoryError::NotArchived(id));
        }
        Ok(self
            .history(id)?
            .into_iter()
            .rev()
            .map(|v| v.status)
            .find(|s| *s != Status::Archived)
            .unwrap_or(Status::Active))
    }

    /// Deletes the archived entries in `ids` and their history for good, in one transaction.
    ///
    /// # Errors
    /// An entry is missing, [`MemoryError::NotArchived`] for one that is not archived, or the write
    /// fails; nothing is deleted then.
    pub fn delete_archived(&mut self, ids: &[i64]) -> Result<(), MemoryError> {
        let tx = self.begin_write()?;
        for &id in ids {
            if self.existing(id)?.status != Status::Archived {
                return Err(MemoryError::NotArchived(id));
            }
            self.conn
                .execute("DELETE FROM entries WHERE id = ?1", [id])?;
        }
        tx.commit()?;
        Ok(())
    }
}

#[cfg(test)]
mod tests;
