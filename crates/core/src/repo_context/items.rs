//! A context file as numbered items (#2241): the unit the optimisation changes, so it edits a
//! file point by point and never rewrites it as a whole (`docs/self-improvement.md`, ACE).
//!
//! An item is a heading, a list item with its continuation lines and nested lists, a paragraph,
//! a table or a fenced code block. Blank lines between items are not items; they are kept.
//! Items whose text or section speaks of security, trust, permissions, approvals, reviews,
//! checks or secrets are [`Item::protected`]: the optimisation never changes them.

use super::words::GUARD_STEMS;
use serde::Serialize;

/// What an item is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ItemKind {
    Heading,
    ListItem,
    Paragraph,
    Code,
}

/// One item of a file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Item {
    /// 1-based number within the file.
    pub id: usize,
    pub kind: ItemKind,
    /// The item's lines as they are in the file.
    pub text: String,
    /// The headings above it, outermost first (`# A > ## B`).
    #[serde(skip_serializing_if = "String::is_empty")]
    pub section: String,
    /// A security, trust or check rule, or in such a section: never changed.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub protected: bool,
    /// First line (0-based) and the line after the last.
    #[serde(skip)]
    pub lines: (usize, usize),
}

/// Whether `text` speaks of a security, trust or check rule ([`GUARD_STEMS`]).
#[must_use]
pub fn guarded(text: &str) -> bool {
    let lower = text.to_lowercase();
    GUARD_STEMS.iter().any(|stem| lower.contains(stem))
}

fn is_fence(line: &str) -> Option<&'static str> {
    let trimmed = line.trim_start();
    if line.len() - trimmed.len() > 3 {
        return None;
    }
    if trimmed.starts_with("```") {
        Some("```")
    } else if trimmed.starts_with("~~~") {
        Some("~~~")
    } else {
        None
    }
}

fn heading_level(line: &str) -> Option<usize> {
    let trimmed = line.trim_start();
    if line.len() - trimmed.len() > 3 {
        return None;
    }
    let level = trimmed.chars().take_while(|c| *c == '#').count();
    let rest = &trimmed[level..];
    ((1..=6).contains(&level) && (rest.is_empty() || rest.starts_with(' '))).then_some(level)
}

/// A list item at the top of its list: a marker after at most three spaces.
fn is_bullet(line: &str) -> bool {
    let trimmed = line.trim_start();
    if line.len() - trimmed.len() > 3 {
        return false;
    }
    if ["- ", "* ", "+ "].iter().any(|m| trimmed.starts_with(m)) {
        return true;
    }
    let digits = trimmed.chars().take_while(char::is_ascii_digit).count();
    digits > 0
        && digits <= 9
        && (trimmed[digits..].starts_with(". ") || trimmed[digits..].starts_with(") "))
}

fn blank(line: &str) -> bool {
    line.trim().is_empty()
}

fn indented(line: &str) -> bool {
    line.starts_with("  ") || line.starts_with('\t')
}

/// The items of `text` in order.
#[must_use]
pub fn parse(text: &str) -> Vec<Item> {
    let lines: Vec<&str> = text.lines().collect();
    let mut items = Vec::new();
    let mut headings: Vec<(usize, String)> = Vec::new();
    let mut i = 0;
    while i < lines.len() {
        let line = lines[i];
        if blank(line) {
            i += 1;
            continue;
        }
        let start = i;
        let kind;
        if let Some(fence) = is_fence(line) {
            kind = ItemKind::Code;
            i += 1;
            while i < lines.len() && !lines[i].trim_start().starts_with(fence) {
                i += 1;
            }
            i = (i + 1).min(lines.len());
        } else if let Some(level) = heading_level(line) {
            kind = ItemKind::Heading;
            headings.retain(|(l, _)| *l < level);
            i += 1;
            let section = section_of(&headings);
            let protected = guarded(line) || guarded(&section);
            headings.push((level, line.trim().to_owned()));
            items.push(Item {
                id: items.len() + 1,
                kind,
                text: line.to_owned(),
                section,
                protected,
                lines: (start, i),
            });
            continue;
        } else if is_bullet(line) {
            kind = ItemKind::ListItem;
            i += 1;
            loop {
                if i >= lines.len() {
                    break;
                }
                let next = lines[i];
                if blank(next) {
                    // A loose list item goes on after a blank line with an indented line.
                    let after = lines[i + 1..].iter().position(|l| !blank(l));
                    match after {
                        Some(k) if indented(lines[i + 1 + k]) => {
                            i += 1 + k;
                            continue;
                        }
                        _ => break,
                    }
                }
                if is_bullet(next) || heading_level(next).is_some() || is_fence(next).is_some() {
                    if indented(next) && is_fence(next).is_none() && heading_level(next).is_none() {
                        i += 1;
                        continue;
                    }
                    break;
                }
                i += 1;
            }
        } else {
            kind = ItemKind::Paragraph;
            i += 1;
            while i < lines.len()
                && !blank(lines[i])
                && heading_level(lines[i]).is_none()
                && is_fence(lines[i]).is_none()
                && !is_bullet(lines[i])
            {
                i += 1;
            }
        }
        let body = lines[start..i].join("\n");
        let section = section_of(&headings);
        let protected = guarded(&body) || guarded(&section);
        items.push(Item {
            id: items.len() + 1,
            kind,
            text: body,
            section,
            protected,
            lines: (start, i),
        });
    }
    items
}

fn section_of(headings: &[(usize, String)]) -> String {
    headings
        .iter()
        .map(|(_, h)| h.as_str())
        .collect::<Vec<_>>()
        .join(" > ")
}

#[cfg(test)]
mod tests {
    use super::*;

    const FILE: &str = "# Project\n\nIntro line one\nintro line two.\n\n## Build\n\n- Run `make`.\n  Needs Rust.\n- Then `make test`\n  - nested\n\n1. first\n2. second\n\n```sh\nmake\n\nmake test\n```\n\n## Security\n\n- Tokens only in the keychain.\n";

    #[test]
    fn a_file_splits_into_its_items() {
        let items = parse(FILE);
        let kinds: Vec<(usize, ItemKind)> = items.iter().map(|i| (i.id, i.kind)).collect();
        assert_eq!(
            kinds,
            vec![
                (1, ItemKind::Heading),
                (2, ItemKind::Paragraph),
                (3, ItemKind::Heading),
                (4, ItemKind::ListItem),
                (5, ItemKind::ListItem),
                (6, ItemKind::ListItem),
                (7, ItemKind::ListItem),
                (8, ItemKind::Code),
                (9, ItemKind::Heading),
                (10, ItemKind::ListItem),
            ]
        );
        assert_eq!(items[3].text, "- Run `make`.\n  Needs Rust.");
        assert_eq!(items[4].text, "- Then `make test`\n  - nested");
        assert_eq!(items[7].text, "```sh\nmake\n\nmake test\n```");
        assert_eq!(items[3].section, "# Project > ## Build");
    }

    #[test]
    fn security_rules_and_their_sections_are_protected() {
        let items = parse(FILE);
        assert!(items[8].protected, "the heading names security");
        assert!(items[9].protected, "an item in the security section");
        assert!(!items[3].protected);
        assert!(guarded("Never weaken the CI gates."));
        assert!(guarded("Freigabe nur durch Maintainer"));
        assert!(!guarded("Run the e2e tests with --test-threads=1."));
    }

    #[test]
    fn a_loose_list_item_keeps_its_indented_paragraph() {
        let items = parse("- one\n\n  more of one\n- two\n\nAfter.\n");
        assert_eq!(items.len(), 3);
        assert_eq!(items[0].text, "- one\n\n  more of one");
        assert_eq!(items[2].kind, ItemKind::Paragraph);
    }
}
