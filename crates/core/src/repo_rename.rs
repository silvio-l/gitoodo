//! Following repository renames on the forge (#2524). Gitoodo keys a repository by
//! `<account>/<owner>/<name>` everywhere: the autopilot rule in `orchestration.json`, switched-off
//! repos, views, favourites, folders and session defaults. A repository renamed or moved on the
//! forge kept its old name in all of them, so the app showed a repository that no longer exists
//! under that name.
//!
//! After each listing of an account's repositories the app looks at the names it keeps that the
//! listing lacks ([`stored_names`]) and asks the forge what each is called now
//! (`ForgeAdapter::repo_current_name`; the forge answers an old name with a redirect to the new
//! one). A name the forge renamed is rewritten in the files ([`rename_in`]) and in the window's own
//! records. A name checked without result is asked again after [`RECHECK_SECS`] at the earliest,
//! so a repository that is gone or no longer visible costs no request on every listing.

use crate::orchestration::config::Config;
use crate::store::Settings;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};

/// How long a name the forge did not rename is left alone before it is asked again.
pub const RECHECK_SECS: i64 = 6 * 60 * 60;

/// The most names asked per listing, so a long list of vanished repositories spreads over time.
pub const MAX_PER_LISTING: usize = 10;

/// One rename the forge reported.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Rename {
    pub account: String,
    pub from: String,
    pub to: String,
}

/// The repository names `account` has in `config` and `settings` that are not in `listed`.
#[must_use]
pub fn stored_names(
    config: &Config,
    settings: &Settings,
    account: &str,
    listed: &[String],
) -> Vec<String> {
    let listed: BTreeSet<&str> = listed.iter().map(String::as_str).collect();
    let mut names = BTreeSet::new();
    for rule in &config.repos {
        if rule.account_id == account {
            names.insert(rule.full_name.clone());
        }
    }
    if let Ok(value) = serde_json::to_value(settings) {
        collect(&value, account, &mut names);
    }
    names
        .into_iter()
        .filter(|name| !listed.contains(name.as_str()))
        .collect()
}

/// The full name in a repo key `<account>/<owner>/<name>` (optionally `#<number>`) of `account`.
fn name_in_key<'a>(key: &'a str, account: &str) -> Option<&'a str> {
    let rest = key.strip_prefix(account)?.strip_prefix('/')?;
    let name = rest.split_once('#').map_or(rest, |(name, _)| name);
    name.contains('/').then_some(name)
}

fn collect(value: &Value, account: &str, names: &mut BTreeSet<String>) {
    match value {
        Value::Object(map) => {
            if map.get("account_id").and_then(Value::as_str) == Some(account)
                && let Some(name) = map.get("full_name").and_then(Value::as_str)
            {
                names.insert(name.to_owned());
            }
            for (key, item) in map {
                if let Some(name) = name_in_key(key, account) {
                    names.insert(name.to_owned());
                }
                collect(item, account, names);
            }
        }
        Value::Array(items) => {
            for item in items {
                collect(item, account, names);
            }
        }
        Value::String(text) => {
            if let Some(name) = name_in_key(text, account) {
                names.insert(name.to_owned());
            }
        }
        _ => {}
    }
}

/// Rewrites `old` to `new` of `account` in `value`: repo keys as strings and map keys (with or
/// without `#<number>`) and `{account_id, full_name}` objects. Returns whether anything changed.
pub fn rename_value(value: &mut Value, account: &str, old: &str, new: &str) -> bool {
    let renamed = |text: &str| -> Option<String> {
        let name = name_in_key(text, account)?;
        (name == old).then(|| format!("{account}/{new}{}", &text[account.len() + 1 + old.len()..]))
    };
    match value {
        Value::Object(map) => {
            let mut changed = false;
            if map.get("account_id").and_then(Value::as_str) == Some(account)
                && map.get("full_name").and_then(Value::as_str) == Some(old)
            {
                map.insert("full_name".to_owned(), Value::String(new.to_owned()));
                changed = true;
            }
            let keys: Vec<String> = map
                .keys()
                .filter(|k| renamed(k).is_some())
                .cloned()
                .collect();
            for key in keys {
                if let (Some(next), Some(item)) = (renamed(&key), map.remove(&key)) {
                    // An entry under the new name (set since the rename) wins.
                    map.entry(next).or_insert(item);
                    changed = true;
                }
            }
            for item in map.values_mut() {
                changed |= rename_value(item, account, old, new);
            }
            changed
        }
        Value::Array(items) => {
            let mut changed = false;
            for item in items.iter_mut() {
                changed |= rename_value(item, account, old, new);
            }
            if changed {
                // A list that had both names keeps one.
                let mut seen = BTreeSet::new();
                items.retain(|item| {
                    item.as_str()
                        .is_none_or(|text| seen.insert(text.to_owned()))
                });
            }
            changed
        }
        Value::String(text) => match renamed(text) {
            Some(next) => {
                *text = next;
                true
            }
            None => false,
        },
        _ => false,
    }
}

/// Applies [`rename_value`] to a stored record (the config or the settings) through its JSON
/// form. Returns whether anything changed; a record that does not survive the trip stays as is.
pub fn rename_in<T: Serialize + DeserializeOwned>(
    record: &mut T,
    account: &str,
    old: &str,
    new: &str,
) -> bool {
    let Ok(mut value) = serde_json::to_value(&*record) else {
        return false;
    };
    if !rename_value(&mut value, account, old, new) {
        return false;
    }
    match serde_json::from_value(value) {
        Ok(next) => {
            *record = next;
            true
        }
        Err(_) => false,
    }
}

/// When each kept name was last asked about without a rename, per `<account>/<name>`.
#[derive(Debug, Default)]
pub struct Checked {
    at: BTreeMap<String, i64>,
}

impl Checked {
    /// Of `names`, those due to be asked at `now`, at most [`MAX_PER_LISTING`]; they count as
    /// asked from now on.
    pub fn due(&mut self, account: &str, names: &[String], now: i64) -> Vec<String> {
        let mut due = Vec::new();
        for name in names {
            if due.len() == MAX_PER_LISTING {
                break;
            }
            let key = format!("{account}/{name}");
            if self.at.get(&key).is_none_or(|at| now - at >= RECHECK_SECS) {
                self.at.insert(key, now);
                due.push(name.clone());
            }
        }
        due
    }

    /// Forgets `name`, so a failed request is tried again with the next listing.
    pub fn forget(&mut self, account: &str, name: &str) {
        self.at.remove(&format!("{account}/{name}"));
    }
}

/// Whether the forge's answer for `old` is a rename: another name than the one asked (case alone
/// counts, the forge keeps the case it was given).
#[must_use]
pub fn is_rename(old: &str, current: Option<&str>) -> Option<String> {
    current.filter(|name| *name != old).map(str::to_owned)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const ACC: &str = "acc-1";

    fn settings() -> Settings {
        let mut value = serde_json::to_value(Settings::default()).unwrap();
        value["disabled_repos"] = json!([{"account_id": ACC, "full_name": "o/gone"}]);
        value["list_prefs"]["sidebar"] = json!({
            "favorites": ["acc-1/o/old", "acc-1/o/kept", "acc-2/o/old"],
            "hidden": [],
        });
        value["ai"]["session"]["workspaces"] = json!({"acc-1/o/old": "local_copy"});
        serde_json::from_value(value).unwrap()
    }

    fn config() -> Config {
        serde_json::from_value(json!({
            "repos": [
                {"account_id": ACC, "full_name": "o/old", "state": "active"},
                {"account_id": "acc-2", "full_name": "o/old", "state": "active"},
            ],
        }))
        .unwrap()
    }

    #[test]
    fn the_names_kept_that_the_listing_lacks_are_asked_about() {
        let listed = ["o/kept".to_owned(), "o/new".to_owned()];
        assert_eq!(
            stored_names(&config(), &settings(), ACC, &listed),
            ["o/gone", "o/old"]
        );
    }

    #[test]
    fn a_rename_reaches_rules_favourites_session_defaults_and_item_keys() {
        let mut config = config();
        assert!(rename_in(&mut config, ACC, "o/old", "o/new"));
        assert_eq!(config.repos[0].full_name, "o/new");
        assert_eq!(config.repos[1].full_name, "o/old", "another account stays");

        let mut settings = settings();
        assert!(rename_in(&mut settings, ACC, "o/old", "o/new"));
        let value = serde_json::to_value(&settings).unwrap();
        assert_eq!(
            value["list_prefs"]["sidebar"]["favorites"],
            json!(["acc-1/o/new", "acc-1/o/kept", "acc-2/o/old"])
        );
        assert_eq!(
            value["ai"]["session"]["workspaces"],
            json!({"acc-1/o/new": "local_copy"})
        );

        let mut keys = json!({"acc-1/o/old#4": 1, "acc-1/o/older#4": 2, "acc-1/o/old-x": 3});
        assert!(rename_value(&mut keys, ACC, "o/old", "o/new"));
        assert_eq!(
            keys,
            json!({"acc-1/o/new#4": 1, "acc-1/o/older#4": 2, "acc-1/o/old-x": 3})
        );
        assert!(
            !rename_in(&mut settings, ACC, "o/old", "o/new"),
            "nothing left"
        );
    }

    #[test]
    fn a_list_with_both_names_keeps_one() {
        let mut list = json!(["acc-1/o/old", "acc-1/o/new"]);
        assert!(rename_value(&mut list, ACC, "o/old", "o/new"));
        assert_eq!(list, json!(["acc-1/o/new"]));
    }

    #[test]
    fn a_name_is_asked_again_only_after_the_recheck_time() {
        let mut checked = Checked::default();
        let names = ["o/gone".to_owned()];
        assert_eq!(checked.due(ACC, &names, 1000), names);
        assert!(checked.due(ACC, &names, 1000 + RECHECK_SECS - 1).is_empty());
        assert_eq!(checked.due(ACC, &names, 1000 + RECHECK_SECS), names);
        checked.forget(ACC, "o/gone");
        assert_eq!(checked.due(ACC, &names, 1000 + RECHECK_SECS + 1), names);
        let many: Vec<String> = (0..20).map(|i| format!("o/r{i}")).collect();
        assert_eq!(checked.due("acc-3", &many, 0).len(), MAX_PER_LISTING);
    }

    #[test]
    fn only_another_name_is_a_rename() {
        assert_eq!(is_rename("o/old", Some("o/new")), Some("o/new".to_owned()));
        assert_eq!(is_rename("o/old", Some("o/old")), None);
        assert_eq!(is_rename("o/old", None), None);
        assert_eq!(is_rename("o/Old", Some("o/old")), Some("o/old".to_owned()));
    }
}
