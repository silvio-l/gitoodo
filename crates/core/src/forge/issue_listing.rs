//! The complete issue listing of a Forgejo or Gitea repository kept across classifier polls
//! (#1456). Forgejo and Gitea send no `ETag`, so the HTTP read cache cannot ask "changed?" for
//! it, and a large repository's listing costs one request per 50 issues, open and closed, every
//! poll. Inside a read scope ([`super::read_cache::scoped`]) the listing read before is kept and
//! only the issues updated since then are read again: the forge moves an issue's `updated_at`
//! with every new comment and every change of its labels, milestone, title, body or state.
//! "Since then" is the forge's own clock (its `Date` header) when the last read began, so a bulk
//! change long ago is not read again in every poll as it would be after the newest `updated_at`. The
//! forge's count of all issues guards against what `since` cannot show: when it differs from the
//! kept listing (an issue was deleted), the whole listing is read again. Outside a scope every
//! call reads the whole listing.

use std::collections::{BTreeMap, HashMap};
use std::sync::{Mutex, PoisonError};
use std::time::Duration;

use serde_json::Value;
use time::OffsetDateTime;
use time::format_description::well_known::Rfc3339;

/// How far before the last read the next one starts: a change written in the same second as the
/// last read, or committed just after it with an earlier time, is read again.
pub(super) const OVERLAP: Duration = Duration::from_secs(60);
/// Listings kept at most; beyond, all go and the next polls read them whole again.
const MAX_REPOS: usize = 1024;

struct Entry {
    /// The issues by number, as the forge listed them.
    issues: BTreeMap<u64, Value>,
    /// The forge's time when the last read began; without one, the newest `updated_at`.
    at: Option<OffsetDateTime>,
    /// Where the read at `at` started: a further read with the same time (the same poll, the
    /// count answered from the read cache) starts there too, so the read cache answers it as
    /// well, or reads it again after a write.
    base: Option<OffsetDateTime>,
}

static ENTRIES: Mutex<Option<HashMap<String, Entry>>> = Mutex::new(None);

fn with_entries<T>(f: impl FnOnce(&mut HashMap<String, Entry>) -> T) -> T {
    let mut guard = ENTRIES.lock().unwrap_or_else(PoisonError::into_inner);
    f(guard.get_or_insert_with(HashMap::new))
}

fn number(issue: &Value) -> Option<u64> {
    issue["number"].as_u64()
}

fn updated(issue: &Value) -> Option<OffsetDateTime> {
    OffsetDateTime::parse(issue["updated_at"].as_str()?, &Rfc3339).ok()
}

/// The kept listing of `key` newest number first, like the forge lists it.
fn listing(entry: &Entry) -> Vec<Value> {
    entry.issues.values().rev().cloned().collect()
}

/// Where a read of `key` at the forge's time `read_at` starts, when a listing is kept for it:
/// the time of the last read (or where that one started, when it had the same time).
pub(super) fn since(key: &str, read_at: Option<OffsetDateTime>) -> Option<OffsetDateTime> {
    with_entries(|entries| {
        let entry = entries.get(key)?;
        if read_at.is_some() && read_at == entry.at {
            entry.base
        } else {
            entry.at
        }
    })
}

/// `base` less [`OVERLAP`] as the forge's `since` (RFC 3339, UTC).
pub(super) fn query(base: OffsetDateTime) -> Option<String> {
    (base - OVERLAP)
        .to_offset(time::UtcOffset::UTC)
        .format(&Rfc3339)
        .ok()
}

/// Keeps `all`, the whole listing of `key` read from the forge's time `read_at` on, when the
/// forge counted its issues (`total`): without a count a later read could not see a deleted
/// issue, so nothing is kept.
pub(super) fn keep(key: &str, all: &[Value], total: Option<u64>, read_at: Option<OffsetDateTime>) {
    let issues: BTreeMap<u64, Value> = all
        .iter()
        .filter_map(|i| Some((number(i)?, i.clone())))
        .collect();
    // An issue without a number cannot be updated by number later.
    if total.is_none() || issues.len() != all.len() {
        with_entries(|entries| entries.remove(key));
        return;
    }
    let at = read_at.or_else(|| all.iter().filter_map(updated).max());
    with_entries(|entries| {
        if entries.len() >= MAX_REPOS && !entries.contains_key(key) {
            entries.clear();
        }
        entries.insert(
            key.to_owned(),
            Entry {
                issues,
                at,
                base: at,
            },
        );
    });
}

/// Puts the issues `changed` since `base` ([`since`]), read from the forge's time `read_at` on,
/// into the kept listing of `key` and returns the whole listing; `None` (and nothing kept) when
/// the forge's count `total` of all issues differs from the result or an issue cannot be read,
/// so the caller reads the whole listing.
pub(super) fn update(
    key: &str,
    changed: &[Value],
    total: Option<u64>,
    (base, read_at): (OffsetDateTime, Option<OffsetDateTime>),
) -> Option<Vec<Value>> {
    with_entries(|entries| {
        let entry = entries.get_mut(key)?;
        for issue in changed {
            let Some(n) = number(issue) else {
                entries.remove(key);
                return None;
            };
            entry.issues.insert(n, issue.clone());
        }
        if read_at.is_some() {
            if read_at != entry.at {
                entry.at = read_at;
                entry.base = Some(base);
            }
        } else {
            entry.at = entry.at.max(changed.iter().filter_map(updated).max());
            entry.base = entry.at;
        }
        if total != Some(entry.issues.len() as u64) {
            entries.remove(key);
            return None;
        }
        Some(listing(entry))
    })
}

#[cfg(test)]
pub(super) fn forget(key: &str) {
    with_entries(|entries| entries.remove(key));
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn issue(number: u64, updated: &str, title: &str) -> Value {
        json!({"number": number, "updated_at": updated, "title": title})
    }

    fn at(text: &str) -> Option<OffsetDateTime> {
        Some(OffsetDateTime::parse(text, &Rfc3339).unwrap())
    }

    /// The read at `read_at`: where it starts and the listing after it.
    fn read(
        key: &str,
        changed: &[Value],
        total: u64,
        read_at: Option<OffsetDateTime>,
    ) -> (String, Option<Vec<Value>>) {
        let base = since(key, read_at).expect("a listing is kept");
        (
            query(base).unwrap(),
            update(key, changed, Some(total), (base, read_at)),
        )
    }

    #[test]
    fn a_kept_listing_takes_the_changed_issues_and_starts_before_the_last_read() {
        let key = "issue_listing test merge";
        assert_eq!(since(key, at("2026-11-23T12:00:00Z")), None);
        keep(
            key,
            &[
                issue(3, "2026-11-23T10:00:00Z", "three"),
                issue(1, "2026-11-23T09:00:00Z", "one"),
            ],
            Some(2),
            at("2026-11-23T13:00:00+01:00"),
        );
        let (from, all) = read(
            key,
            &[
                issue(4, "2026-11-23T12:30:00Z", "four"),
                issue(1, "2026-11-23T12:10:00Z", "one, edited"),
            ],
            3,
            at("2026-11-23T12:31:00Z"),
        );
        assert_eq!(from, "2026-11-23T11:59:00Z");
        let all = all.expect("count matches");
        let titles: Vec<&str> = all.iter().map(|i| i["title"].as_str().unwrap()).collect();
        assert_eq!(titles, ["four", "three", "one, edited"]);
        // A further read in the same poll (the same count answer) starts where this one did.
        let (again, _) = read(key, &[], 3, at("2026-11-23T12:31:00Z"));
        assert_eq!(again, "2026-11-23T11:59:00Z");
        // The next poll starts before this one: a bulk change before it is not read again.
        let (next, _) = read(key, &[], 3, at("2026-11-23T12:32:00Z"));
        assert_eq!(next, "2026-11-23T12:30:00Z");
        forget(key);
    }

    #[test]
    fn without_the_forges_time_the_newest_update_counts() {
        let key = "issue_listing test no date";
        keep(
            key,
            &[issue(1, "2026-11-23T10:00:00Z", "one")],
            Some(1),
            None,
        );
        let (from, _) = read(key, &[issue(2, "2026-11-23T11:00:00Z", "two")], 2, None);
        assert_eq!(from, "2026-11-23T09:59:00Z");
        let (next, _) = read(key, &[], 2, None);
        assert_eq!(next, "2026-11-23T10:59:00Z");
        forget(key);
    }

    #[test]
    fn a_count_that_differs_or_is_missing_keeps_nothing() {
        let key = "issue_listing test deleted";
        let read_at = at("2026-11-23T11:00:00Z");
        let two = [
            issue(2, "2026-11-23T10:00:00Z", "two"),
            issue(1, "2026-11-23T10:00:00Z", "one"),
        ];
        keep(key, &two, Some(2), read_at);
        // Issue 2 was deleted: the forge counts one issue.
        assert_eq!(read(key, &[], 1, read_at).1, None);
        assert_eq!(since(key, read_at), None, "the next read is whole again");
        keep(key, &two, None, read_at);
        assert_eq!(since(key, read_at), None, "no count: nothing kept");
    }
}
