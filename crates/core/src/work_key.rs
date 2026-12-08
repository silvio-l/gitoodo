//! General work keys for the dispatcher and workers (#2403).
//!
//! A work key identifies either an issue (`account/owner/name#N`) or a pull/merge request
//! (`account/owner/name!N`). GitLab numbers merge requests in their own namespace (`!N`), separate
//! from issues (`#N`), so the kind travels with the number everywhere work is tracked, leased,
//! queued, swept or handed to a worker or satellite.
//!
//! Issue keys keep the exact historical text form `account/owner/name#N`.

use crate::model::IssueKind;
use serde::de::{self, Visitor};
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::fmt;
use std::str::FromStr;

/// Legacy worker environment variable holding an issue key (`account/owner/name#N`). Kept for
/// issue workers so existing scripts, hooks and tests continue unchanged.
pub const ISSUE_ENV: &str = "GITOODO_ISSUE";

/// Worker environment variable holding the general work key (`account/owner/name#N` or
/// `account/owner/name!N`). Always set for every worker; worker commands read it first and fall
/// back to [`ISSUE_ENV`].
pub const WORK_ENV: &str = "GITOODO_WORK";

/// Error returned when a string cannot be parsed as a [`WorkKey`] or [`WorkItem`].
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("invalid work key")]
pub struct ParseWorkKeyError;

/// One work item inside a repository: an issue (`#N`) or a pull/merge request (`!N`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum WorkItem {
    Issue(u64),
    Pull(u64),
}

impl WorkItem {
    /// Creates an item from its forge kind and number.
    #[must_use]
    pub const fn new(kind: IssueKind, number: u64) -> Self {
        match kind {
            IssueKind::Issue => Self::Issue(number),
            IssueKind::Pull => Self::Pull(number),
        }
    }

    #[must_use]
    pub const fn issue(number: u64) -> Self {
        Self::Issue(number)
    }

    #[must_use]
    pub const fn pull(number: u64) -> Self {
        Self::Pull(number)
    }

    #[must_use]
    pub const fn kind(self) -> IssueKind {
        match self {
            Self::Issue(_) => IssueKind::Issue,
            Self::Pull(_) => IssueKind::Pull,
        }
    }

    #[must_use]
    pub const fn number(self) -> u64 {
        match self {
            Self::Issue(n) | Self::Pull(n) => n,
        }
    }

    #[must_use]
    pub const fn is_issue(self) -> bool {
        matches!(self, Self::Issue(_))
    }

    #[must_use]
    pub const fn is_pull(self) -> bool {
        matches!(self, Self::Pull(_))
    }

    #[must_use]
    pub const fn issue_number(self) -> Option<u64> {
        match self {
            Self::Issue(n) => Some(n),
            Self::Pull(_) => None,
        }
    }

    #[must_use]
    pub const fn pull_number(self) -> Option<u64> {
        match self {
            Self::Issue(_) => None,
            Self::Pull(n) => Some(n),
        }
    }

    /// The forge sigil of this item (`#` for issues, `!` for pull/merge requests).
    #[must_use]
    pub const fn sigil(self) -> char {
        match self {
            Self::Issue(_) => '#',
            Self::Pull(_) => '!',
        }
    }

    /// Folder name under `<worktree_root>/<repo>/`. Issues keep the plain number so existing
    /// worktrees stay untouched; pull requests use `pr-<n>` so GitLab `#N` and `!N` never collide
    /// and paths stay free of shell metacharacters.
    #[must_use]
    pub fn worktree_segment(self) -> String {
        match self {
            Self::Issue(n) => n.to_string(),
            Self::Pull(n) => format!("pr-{n}"),
        }
    }

    /// Parses `#N` (issue) or `!N` (pull/merge request).
    #[must_use]
    pub fn parse(text: &str) -> Option<Self> {
        let mut chars = text.chars();
        let sigil = chars.next()?;
        let digits = chars.as_str();
        if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        let number = digits.parse::<u64>().ok()?;
        match sigil {
            '#' => Some(Self::Issue(number)),
            '!' => Some(Self::Pull(number)),
            _ => None,
        }
    }
}

impl fmt::Display for WorkItem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}{}", self.sigil(), self.number())
    }
}

impl FromStr for WorkItem {
    type Err = ParseWorkKeyError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Self::parse(s).ok_or(ParseWorkKeyError)
    }
}

impl Serialize for WorkItem {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.to_string())
    }
}

impl<'de> Deserialize<'de> for WorkItem {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct WorkItemVisitor;

        impl Visitor<'_> for WorkItemVisitor {
            type Value = WorkItem;

            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("a work item such as \"#42\" or \"!42\", or an issue number")
            }

            fn visit_u64<E: de::Error>(self, value: u64) -> Result<Self::Value, E> {
                Ok(WorkItem::Issue(value))
            }

            fn visit_str<E: de::Error>(self, value: &str) -> Result<Self::Value, E> {
                WorkItem::parse(value)
                    .ok_or_else(|| de::Error::invalid_value(de::Unexpected::Str(value), &self))
            }
        }

        deserializer.deserialize_any(WorkItemVisitor)
    }
}

/// Globally unique key of one unit of work: `account/owner/name#N` (issue) or
/// `account/owner/name!N` (pull/merge request). Supports nested GitLab group paths
/// (`account/group/sub/project!N`).
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct WorkKey {
    pub account: String,
    pub repo: String,
    pub item: WorkItem,
}

impl WorkKey {
    #[must_use]
    pub fn new(account: impl Into<String>, repo: impl Into<String>, item: WorkItem) -> Self {
        Self {
            account: account.into(),
            repo: repo.into(),
            item,
        }
    }

    #[must_use]
    pub fn issue(account: impl Into<String>, repo: impl Into<String>, number: u64) -> Self {
        Self::new(account, repo, WorkItem::Issue(number))
    }

    #[must_use]
    pub fn pull(account: impl Into<String>, repo: impl Into<String>, number: u64) -> Self {
        Self::new(account, repo, WorkItem::Pull(number))
    }

    #[must_use]
    pub const fn kind(&self) -> IssueKind {
        self.item.kind()
    }

    #[must_use]
    pub const fn number(&self) -> u64 {
        self.item.number()
    }

    #[must_use]
    pub const fn is_issue(&self) -> bool {
        self.item.is_issue()
    }

    #[must_use]
    pub const fn is_pull(&self) -> bool {
        self.item.is_pull()
    }

    #[must_use]
    pub const fn issue_number(&self) -> Option<u64> {
        self.item.issue_number()
    }

    #[must_use]
    pub const fn pull_number(&self) -> Option<u64> {
        self.item.pull_number()
    }

    /// Parses `account/owner/name#N` (issue) or `account/owner/name!N` (pull/merge request).
    ///
    /// Splits at the last `#` or `!` and first `/` so repository paths containing nested groups
    /// (GitLab `group/sub/project`) or separator characters round-trip losslessly.
    #[must_use]
    pub fn parse(key: &str) -> Option<Self> {
        let sep = key.rfind(['#', '!'])?;
        let rest = &key[..sep];
        let item = WorkItem::parse(&key[sep..])?;
        let (account, repo) = rest.split_once('/')?;
        if account.is_empty() || repo.is_empty() {
            return None;
        }
        Some(Self {
            account: account.to_owned(),
            repo: repo.to_owned(),
            item,
        })
    }
}

impl fmt::Display for WorkKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}/{}{}", self.account, self.repo, self.item)
    }
}

impl FromStr for WorkKey {
    type Err = ParseWorkKeyError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Self::parse(s).ok_or(ParseWorkKeyError)
    }
}

impl Serialize for WorkKey {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.to_string())
    }
}

impl<'de> Deserialize<'de> for WorkKey {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let raw = String::deserialize(deserializer)?;
        Self::parse(&raw)
            .ok_or_else(|| de::Error::invalid_value(de::Unexpected::Str(&raw), &"a work key"))
    }
}

/// Picks the worker's work key from the two environment values: [`WORK_ENV`] wins when non-empty,
/// falling back to [`ISSUE_ENV`] for older workers or callers.
#[must_use]
pub fn env_key_from(work: Option<&str>, issue: Option<&str>) -> Option<String> {
    work.filter(|v| !v.is_empty())
        .or_else(|| issue.filter(|v| !v.is_empty()))
        .map(str::to_owned)
}

/// Reads the worker's work key from the process environment ([`WORK_ENV`], else [`ISSUE_ENV`]).
#[must_use]
pub fn read_env_key() -> Option<String> {
    let work = std::env::var(WORK_ENV).ok();
    let issue = std::env::var(ISSUE_ENV).ok();
    env_key_from(work.as_deref(), issue.as_deref())
}

/// Whether the process runs inside a worker according to [`WORK_ENV`] or [`ISSUE_ENV`].
#[must_use]
pub fn in_worker_env() -> bool {
    std::env::var_os(WORK_ENV).is_some() || std::env::var_os(ISSUE_ENV).is_some()
}

/// The key environment variables the dispatcher sets for a worker with `key`:
/// - [`WORK_ENV`] is always set to `key`.
/// - [`ISSUE_ENV`] is also set when `key` is an issue key (or a non-PR key such as an automation
///   session), keeping existing workers and scripts unchanged without giving a pull-request worker
///   a misleading issue variable.
#[must_use]
pub fn worker_env_vars(key: &str) -> Vec<(String, String)> {
    let mut vars = vec![(WORK_ENV.to_owned(), key.to_owned())];
    if WorkKey::parse(key).is_none_or(|parsed| parsed.is_issue()) {
        vars.push((ISSUE_ENV.to_owned(), key.to_owned()));
    }
    vars
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn work_key_round_trips_issues_and_pulls_including_gitlab_groups() {
        let cases = [
            (
                "acc/owner/name#42",
                WorkKey::issue("acc", "owner/name", 42),
                IssueKind::Issue,
            ),
            (
                "acc/owner/name!42",
                WorkKey::pull("acc", "owner/name", 42),
                IssueKind::Pull,
            ),
            (
                "gitlab-1/org/sub/team/service#7",
                WorkKey::issue("gitlab-1", "org/sub/team/service", 7),
                IssueKind::Issue,
            ),
            (
                "gitlab-1/org/sub/team/service!7",
                WorkKey::pull("gitlab-1", "org/sub/team/service", 7),
                IssueKind::Pull,
            ),
        ];
        for (text, key, kind) in cases {
            assert_eq!(key.to_string(), text);
            assert_eq!(WorkKey::parse(text), Some(key.clone()));
            assert_eq!(text.parse::<WorkKey>(), Ok(key.clone()));
            assert_eq!(key.kind(), kind);
            let encoded = serde_json::to_string(&key).unwrap();
            assert_eq!(encoded, format!("\"{text}\""));
            assert_eq!(serde_json::from_str::<WorkKey>(&encoded).unwrap(), key);
        }
        // GitLab issue #7 and merge request !7 in the same project never collide.
        assert_ne!(
            WorkKey::issue("gl", "org/sub/proj", 7),
            WorkKey::pull("gl", "org/sub/proj", 7)
        );
        assert_ne!(
            WorkKey::issue("gl", "org/sub/proj", 7).to_string(),
            WorkKey::pull("gl", "org/sub/proj", 7).to_string()
        );
    }

    #[test]
    fn malformed_work_keys_are_rejected() {
        for bad in [
            "",
            "nonsense",
            "acc/owner/name",
            "acc/owner/name#",
            "acc/owner/name!",
            "acc/owner/name#abc",
            "acc/owner/name!abc",
            "acc/owner/name#+1",
            "acc/owner/name!-1",
            "/owner/name#1",
            "acc/#1",
            "acc#1",
            "acc!1",
        ] {
            assert_eq!(WorkKey::parse(bad), None, "{bad:?}");
        }
    }

    #[test]
    fn work_item_deserializes_legacy_numbers_and_sigils() {
        assert_eq!(
            serde_json::from_str::<WorkItem>("42").unwrap(),
            WorkItem::Issue(42)
        );
        assert_eq!(
            serde_json::from_str::<WorkItem>("\"#42\"").unwrap(),
            WorkItem::Issue(42)
        );
        assert_eq!(
            serde_json::from_str::<WorkItem>("\"!42\"").unwrap(),
            WorkItem::Pull(42)
        );
        assert_eq!(
            serde_json::to_string(&WorkItem::Issue(42)).unwrap(),
            "\"#42\""
        );
        assert_eq!(
            serde_json::to_string(&WorkItem::Pull(42)).unwrap(),
            "\"!42\""
        );
        assert_eq!(WorkItem::Issue(7).worktree_segment(), "7");
        assert_eq!(WorkItem::Pull(7).worktree_segment(), "pr-7");
    }

    #[test]
    fn worker_env_vars_preserve_gitoodo_issue_for_issues_and_use_gitoodo_work_for_pulls() {
        assert_eq!(
            worker_env_vars("acc/o/r#5"),
            vec![
                (WORK_ENV.to_owned(), "acc/o/r#5".to_owned()),
                (ISSUE_ENV.to_owned(), "acc/o/r#5".to_owned()),
            ]
        );
        assert_eq!(
            worker_env_vars("acc/o/r!5"),
            vec![(WORK_ENV.to_owned(), "acc/o/r!5".to_owned())]
        );
        assert_eq!(
            env_key_from(Some("acc/o/r!5"), Some("acc/o/r#5")),
            Some("acc/o/r!5".to_owned())
        );
        assert_eq!(
            env_key_from(None, Some("acc/o/r#5")),
            Some("acc/o/r#5".to_owned())
        );
        assert_eq!(
            env_key_from(Some(""), Some("acc/o/r#5")),
            Some("acc/o/r#5".to_owned())
        );
        assert_eq!(env_key_from(None, None), None);
    }
}
