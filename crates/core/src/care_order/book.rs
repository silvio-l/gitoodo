//! Persistent state of active care orders (#2377) and the Gitoodo write-account commit identity.
//!
//! The dispatcher keeps every currently active care order in `<state_dir>/care-orders.json`, keyed
//! by [`WorkKey::pull`] (`account/owner/name!N`). Only active orders are present in [`Book::orders`]:
//! removing an entry on [`Change::Ended`] (withdrawal, refusal, close) immediately causes
//! [`Book::is_active`] and [`Book::may_merge`] to return `false` across the dispatcher, worker
//! broker, takeover after restart, and merge lane.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use super::{CareOrder, Change, EndReason, MergeBy};
use crate::model::ForgeKind;
use crate::work_key::WorkKey;

/// File name inside `<state_dir>` holding the active care orders.
pub const FILE_NAME: &str = "care-orders.json";

/// One active care order tracked by the dispatcher.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ActiveOrder {
    pub account: String,
    pub repo: String,
    pub order: CareOrder,
    /// Unix seconds when the order was accepted.
    pub started_at: i64,
}

/// One applied transition returned by [`Book::apply`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Applied {
    Started {
        key: String,
        order: CareOrder,
    },
    MergeChanged {
        key: String,
        number: u64,
        merge_by: MergeBy,
    },
    Ended {
        key: String,
        number: u64,
        reason: EndReason,
    },
}

/// All currently active care orders across repositories, keyed by [`WorkKey::pull`].
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Book {
    #[serde(default)]
    pub orders: BTreeMap<String, ActiveOrder>,
}

/// Path of the care orders file in `state_dir`.
#[must_use]
pub fn path_in(state_dir: &Path) -> PathBuf {
    state_dir.join(FILE_NAME)
}

impl Book {
    /// Loads the book from `state_dir`; a missing or unreadable file yields an empty book.
    #[must_use]
    pub fn load(state_dir: &Path) -> Self {
        std::fs::read_to_string(path_in(state_dir))
            .ok()
            .and_then(|text| serde_json::from_str(&text).ok())
            .unwrap_or_default()
    }

    /// Saves the book atomically to `state_dir`.
    ///
    /// # Errors
    /// The state directory or file cannot be written.
    pub fn save(&self, state_dir: &Path) -> std::io::Result<()> {
        std::fs::create_dir_all(state_dir)?;
        let path = path_in(state_dir);
        let tmp = path.with_extension("json.tmp");
        std::fs::write(
            &tmp,
            serde_json::to_vec_pretty(self).map_err(std::io::Error::other)?,
        )?;
        std::fs::rename(&tmp, &path)
    }

    /// Loads, mutates and saves the book in `state_dir`.
    ///
    /// # Errors
    /// The book cannot be written after `f` mutates it.
    pub fn update<R>(state_dir: &Path, f: impl FnOnce(&mut Self) -> R) -> std::io::Result<R> {
        let mut book = Self::load(state_dir);
        let before = book.clone();
        let out = f(&mut book);
        if book != before {
            book.save(state_dir)?;
        }
        Ok(out)
    }

    /// The currently active orders of `(account, repo)` by pull request number, for passing to
    /// [`super::changes`].
    #[must_use]
    pub fn orders_for(&self, account: &str, repo: &str) -> BTreeMap<u64, CareOrder> {
        self.orders
            .values()
            .filter(|entry| entry.account == account && entry.repo == repo)
            .map(|entry| (entry.order.number, entry.order.clone()))
            .collect()
    }

    /// Applies `changes` (from [`super::changes`]) for `(account, repo)` at `now` (Unix seconds).
    pub fn apply(
        &mut self,
        account: &str,
        repo: &str,
        changes: &[Change],
        now: i64,
    ) -> Vec<Applied> {
        let mut applied = Vec::with_capacity(changes.len());
        for change in changes {
            match change {
                Change::Started(order) => {
                    let key = WorkKey::pull(account, repo, order.number).to_string();
                    self.orders.insert(
                        key.clone(),
                        ActiveOrder {
                            account: account.to_owned(),
                            repo: repo.to_owned(),
                            order: order.clone(),
                            started_at: now,
                        },
                    );
                    applied.push(Applied::Started {
                        key,
                        order: order.clone(),
                    });
                }
                Change::MergeChanged { number, merge_by } => {
                    let key = WorkKey::pull(account, repo, *number).to_string();
                    if let Some(entry) = self.orders.get_mut(&key) {
                        entry.order.merge_by = *merge_by;
                    }
                    applied.push(Applied::MergeChanged {
                        key,
                        number: *number,
                        merge_by: *merge_by,
                    });
                }
                Change::Ended { number, reason } => {
                    let key = WorkKey::pull(account, repo, *number).to_string();
                    self.orders.remove(&key);
                    applied.push(Applied::Ended {
                        key,
                        number: *number,
                        reason: *reason,
                    });
                }
            }
        }
        applied
    }

    /// Removes `key` from the book (e.g. when a live check before merge or push discovers that the
    /// care label was removed on the forge). Returns `true` if it was present.
    pub fn remove(&mut self, key: &str) -> bool {
        self.orders.remove(key).is_some()
    }

    /// Updates the merge choice of `key` if it is active.
    pub fn set_merge_by(&mut self, key: &str, merge_by: MergeBy) -> bool {
        if let Some(entry) = self.orders.get_mut(key) {
            entry.order.merge_by = merge_by;
            true
        } else {
            false
        }
    }

    /// Whether `key` has an active care order.
    #[must_use]
    pub fn is_active(&self, key: &str) -> bool {
        self.orders.contains_key(key)
    }

    /// The active entry for `key`, if any.
    #[must_use]
    pub fn get(&self, key: &str) -> Option<&ActiveOrder> {
        self.orders.get(key)
    }

    /// The merge choice of `key` while its care order is active.
    #[must_use]
    pub fn merge_by(&self, key: &str) -> Option<MergeBy> {
        self.orders.get(key).map(|entry| entry.order.merge_by)
    }

    /// Whether Gitoodo may merge `key`: only while the care order is active AND the person
    /// explicitly chose [`MergeBy::Gitoodo`].
    #[must_use]
    pub fn may_merge(&self, key: &str) -> bool {
        self.merge_by(key) == Some(MergeBy::Gitoodo)
    }
}

/// Commit author and committer identity for worker commits on a person's pull request.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Identity {
    pub name: String,
    pub email: String,
}

/// The commit identity of Gitoodo's write account `login` on `base_url`: uses the forge's no-reply
/// address (`<login>@users.noreply.github.com` on GitHub, `<login>@noreply.<host>` elsewhere) so
/// commits never carry the person's own git identity and the forge links them to the write account.
#[must_use]
pub fn identity(kind: ForgeKind, base_url: &str, login: &str) -> Identity {
    let login = login.trim();
    let name = if login.is_empty() {
        "gitoodo".to_owned()
    } else {
        login.to_owned()
    };
    let host = base_url
        .split_once("://")
        .map_or(base_url, |(_, rest)| rest)
        .split(['/', ':'])
        .next()
        .unwrap_or_default()
        .trim_start_matches("api.")
        .to_ascii_lowercase();
    let email = match kind {
        ForgeKind::GitHub if host.is_empty() || host == "github.com" => {
            format!("{name}@users.noreply.github.com")
        }
        _ if host.is_empty() => format!("{name}@noreply.invalid"),
        _ => format!("{name}@noreply.{host}"),
    };
    Identity { name, email }
}

/// Environment variables that force every git commit created by a care worker to use `id` as both
/// author and committer, overriding any global or repository git config.
#[must_use]
pub fn identity_env(id: &Identity) -> Vec<(String, String)> {
    [
        ("GIT_AUTHOR_NAME", &id.name),
        ("GIT_AUTHOR_EMAIL", &id.email),
        ("GIT_COMMITTER_NAME", &id.name),
        ("GIT_COMMITTER_EMAIL", &id.email),
    ]
    .into_iter()
    .map(|(k, v)| (k.to_owned(), v.clone()))
    .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn order(number: u64, merge_by: MergeBy) -> CareOrder {
        CareOrder {
            number,
            author: "alice".into(),
            head_branch: format!("alice/feature-{number}"),
            merge_by,
        }
    }

    #[test]
    fn book_tracks_start_merge_change_end_and_persists_across_restart() {
        let dir = tempfile::tempdir().unwrap();
        let key = "gl/org/sub/proj!7";

        let started = Book::update(dir.path(), |book| {
            book.apply(
                "gl",
                "org/sub/proj",
                &[Change::Started(order(7, MergeBy::Person))],
                1_700_000_000,
            )
        })
        .unwrap();
        assert_eq!(started.len(), 1);
        assert!(matches!(&started[0], Applied::Started { key: k, .. } if k == key));

        // Simulate restart: reload from disk.
        let loaded = Book::load(dir.path());
        assert!(loaded.is_active(key));
        assert_eq!(loaded.merge_by(key), Some(MergeBy::Person));
        assert!(!loaded.may_merge(key));
        assert_eq!(loaded.orders_for("gl", "org/sub/proj").len(), 1);

        // Switch merge choice to Gitoodo.
        Book::update(dir.path(), |book| {
            book.apply(
                "gl",
                "org/sub/proj",
                &[Change::MergeChanged {
                    number: 7,
                    merge_by: MergeBy::Gitoodo,
                }],
                1_700_000_060,
            )
        })
        .unwrap();
        let loaded = Book::load(dir.path());
        assert!(loaded.is_active(key));
        assert!(loaded.may_merge(key));

        // Withdraw the order.
        let ended = Book::update(dir.path(), |book| {
            book.apply(
                "gl",
                "org/sub/proj",
                &[Change::Ended {
                    number: 7,
                    reason: EndReason::Withdrawn,
                }],
                1_700_000_120,
            )
        })
        .unwrap();
        assert!(matches!(
            &ended[0],
            Applied::Ended {
                key: k,
                number: 7,
                reason: EndReason::Withdrawn
            } if k == key
        ));
        let loaded = Book::load(dir.path());
        assert!(!loaded.is_active(key));
        assert!(!loaded.may_merge(key));
        assert!(loaded.orders_for("gl", "org/sub/proj").is_empty());
    }

    #[test]
    fn write_account_identity_uses_forge_noreply_and_sets_all_git_env_vars() {
        let gh = identity(ForgeKind::GitHub, "https://api.github.com", "gitoodo-bot");
        assert_eq!(gh.name, "gitoodo-bot");
        assert_eq!(gh.email, "gitoodo-bot@users.noreply.github.com");

        let fj = identity(
            ForgeKind::Gitea,
            "http://forge.local:3300/api/v1",
            "gitoodo-worker",
        );
        assert_eq!(fj.name, "gitoodo-worker");
        assert_eq!(fj.email, "gitoodo-worker@noreply.forge.local");

        let env = identity_env(&fj);
        assert_eq!(
            env,
            vec![
                ("GIT_AUTHOR_NAME".into(), "gitoodo-worker".into()),
                (
                    "GIT_AUTHOR_EMAIL".into(),
                    "gitoodo-worker@noreply.forge.local".into()
                ),
                ("GIT_COMMITTER_NAME".into(), "gitoodo-worker".into()),
                (
                    "GIT_COMMITTER_EMAIL".into(),
                    "gitoodo-worker@noreply.forge.local".into()
                ),
            ]
        );
    }
}
