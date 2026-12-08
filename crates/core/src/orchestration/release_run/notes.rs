//! "Notes from issues" (#1145): the closed issues and merged pull requests of a release, grouped
//! by the version logic's raise (#1142), as Markdown, and the section a CHANGELOG gets.
//!
//! Groups: an item whose labels or issue type raise the major part is a breaking change, minor
//! a feature, patch a fix; an item no rule of the repository's version logic matches is "Other
//! changes". Each group lists issues first, then pull requests, by number.

use crate::model::ForgeKind;
use crate::orchestration::version::{Part, VersionConfig, issue_raise};
use serde::{Deserialize, Serialize};

/// Whether an item is an issue or a pull request.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ItemKind {
    Issue,
    Pull,
}

/// The group of the notes an item lands in, in the order the notes show them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Group {
    Breaking,
    Features,
    Fixes,
    Other,
}

impl Group {
    pub const ALL: [Self; 4] = [Self::Breaking, Self::Features, Self::Fixes, Self::Other];

    #[must_use]
    pub const fn heading(self) -> &'static str {
        match self {
            Self::Breaking => "Breaking changes",
            Self::Features => "Features",
            Self::Fixes => "Fixes",
            Self::Other => "Other changes",
        }
    }
}

/// One closed issue or merged pull request of the release (also what a script gets as JSON).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NoteItem {
    pub kind: ItemKind,
    pub number: u64,
    pub title: String,
    pub labels: Vec<String>,
    /// The forge's native issue type, if any.
    #[serde(rename = "type", default, skip_serializing_if = "Option::is_none")]
    pub issue_type: Option<String>,
    pub html_url: String,
    pub group: Group,
}

/// The group of an item with `labels` and `issue_type` under the repository's version logic.
#[must_use]
pub fn group_of(config: &VersionConfig, labels: &[String], issue_type: Option<&str>) -> Group {
    match issue_raise(config, labels, issue_type) {
        Some(Part::Major) => Group::Breaking,
        Some(Part::Minor) => Group::Features,
        Some(Part::Patch) => Group::Fixes,
        None => Group::Other,
    }
}

/// How an item is referenced on forge `kind`: `#12`, GitLab merge requests `!12`.
#[must_use]
pub fn reference(kind: ForgeKind, item: &NoteItem) -> String {
    match (kind, item.kind) {
        (ForgeKind::GitLab, ItemKind::Pull) => format!("!{}", item.number),
        _ => format!("#{}", item.number),
    }
}

/// The notes as Markdown: one `###` heading per non-empty group, one line per item.
#[must_use]
pub fn render(kind: ForgeKind, items: &[NoteItem]) -> String {
    if items.is_empty() {
        return "No issues or pull requests in this release.\n".to_owned();
    }
    let mut out = String::new();
    for group in Group::ALL {
        let mut members: Vec<&NoteItem> = items.iter().filter(|i| i.group == group).collect();
        if members.is_empty() {
            continue;
        }
        members.sort_by_key(|i| (i.kind, i.number));
        if !out.is_empty() {
            out.push('\n');
        }
        out.push_str("### ");
        out.push_str(group.heading());
        out.push_str("\n\n");
        for item in members {
            let title = item.title.replace(['\r', '\n'], " ");
            out.push_str(&format!("- {} ({})\n", title.trim(), reference(kind, item)));
        }
    }
    out
}

/// The CHANGELOG section of `version` released on `date` (`YYYY-MM-DD`).
#[must_use]
pub fn section(version: &str, date: &str, notes: &str) -> String {
    format!("## {version} - {date}\n\n{}\n", notes.trim_end())
}

/// Whether `content` has a heading for `version` already (`## v1.2.0`, `## [1.2.0] - …`).
#[must_use]
pub fn has_section(content: &str, version: &str) -> bool {
    content.lines().any(|line| {
        let Some(rest) = line.strip_prefix('#') else {
            return false;
        };
        let rest = rest.trim_start_matches('#').trim_start();
        let rest = rest.strip_prefix('[').unwrap_or(rest);
        rest.strip_prefix(version)
            .is_some_and(|after| after.is_empty() || after.starts_with([' ', ']', '(', '\t']))
    })
}

/// `content` with `section` before its first release heading (`## …` other than "Unreleased"),
/// else at its end; an empty file becomes a changelog with only this section.
#[must_use]
pub fn insert_section(content: &str, section: &str) -> String {
    if content.trim().is_empty() {
        return format!("# Changelog\n\n{section}");
    }
    let mut at = None;
    let mut offset = 0;
    for line in content.split_inclusive('\n') {
        if let Some(title) = line.strip_prefix("## ") {
            let title = title.trim().trim_start_matches('[').to_ascii_lowercase();
            if !title.starts_with("unreleased") {
                at = Some(offset);
                break;
            }
        }
        offset += line.len();
    }
    match at {
        Some(at) => format!("{}{section}\n{}", &content[..at], &content[at..]),
        None => {
            let mut out = content.trim_end().to_owned();
            out.push_str("\n\n");
            out.push_str(section);
            out
        }
    }
}
