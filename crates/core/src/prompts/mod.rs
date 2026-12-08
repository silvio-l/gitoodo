//! The prompt library (#1820): texts the person gives coding agents again and again, kept on this
//! computer and inserted where they talk to an agent (a session's terminal, the orchestrator chat,
//! a new task). This module holds the model and its rules; `import` reads files of other tools and
//! plain files, `export` writes the library for them, and `crate::store::prompts` keeps it on disk.

pub mod export;
pub mod import;

use serde::{Deserialize, Serialize};

/// Most prompts one library holds; an import or a new prompt past it is refused.
pub const MAX_PROMPTS: usize = 2000;
/// Longest title, in characters.
pub const MAX_TITLE: usize = 120;
/// Longest prompt text, in characters.
pub const MAX_TEXT: usize = 50_000;
/// Most tags of one prompt, and the longest tag in characters.
pub const MAX_TAGS: usize = 12;
const MAX_TAG: usize = 40;
/// Characters of the first line a prompt without a title is named by.
const TITLE_FROM_TEXT: usize = 60;

/// One saved prompt.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Prompt {
    pub id: String,
    pub title: String,
    pub text: String,
    #[serde(default)]
    pub tags: Vec<String>,
    /// Unix milliseconds of the last insert; the picker lists recently used prompts first.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub used_ms: Option<u64>,
}

/// A prompt as the person writes it or an import finds it, before it has an id.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct Draft {
    pub title: String,
    pub text: String,
    #[serde(default)]
    pub tags: Vec<String>,
}

/// The library file's content.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct Library {
    #[serde(default)]
    pub prompts: Vec<Prompt>,
}

/// Why a prompt was refused; the app words it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Refusal {
    /// The text is empty.
    TextEmpty,
    /// Title or text is longer than allowed.
    TooLong,
    /// The library holds `MAX_PROMPTS` already.
    Full,
    /// No prompt has this id (deleted meanwhile).
    Unknown,
}

/// What `Library::add_all` did.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Default)]
pub struct Added {
    pub added: usize,
    /// Prompts whose text the library (or the same batch) already holds; left out.
    pub duplicates: usize,
    /// Prompts left out because the library is full or they were empty or too long.
    pub skipped: usize,
}

/// Tags trimmed, without `#`, empty ones and duplicates (case-insensitive), at most `MAX_TAGS`.
#[must_use]
pub fn clean_tags(tags: &[String]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for tag in tags {
        let tag = tag.trim().trim_start_matches('#').trim();
        if tag.is_empty() {
            continue;
        }
        let tag: String = tag.chars().take(MAX_TAG).collect();
        if out.iter().any(|t| t.to_lowercase() == tag.to_lowercase()) {
            continue;
        }
        out.push(tag);
        if out.len() == MAX_TAGS {
            break;
        }
    }
    out
}

/// The first non-empty line of `text`, shortened: the name of a prompt without a title.
#[must_use]
pub fn title_from_text(text: &str) -> String {
    let line = text
        .lines()
        .map(|l| l.trim().trim_start_matches('#').trim())
        .find(|l| !l.is_empty())
        .unwrap_or_default();
    let mut title: String = line.chars().take(TITLE_FROM_TEXT).collect();
    if line.chars().count() > TITLE_FROM_TEXT {
        title = format!("{}…", title.trim_end());
    }
    title
}

/// The draft as it is kept: trimmed title (from the text when empty), text without trailing
/// space, clean tags; or why it cannot be kept.
///
/// # Errors
/// An empty text or a title or text over the limits.
pub fn normalize(draft: &Draft) -> Result<Draft, Refusal> {
    let text = draft
        .text
        .trim_end()
        .trim_start_matches(['\n', '\r'])
        .to_owned();
    if text.trim().is_empty() {
        return Err(Refusal::TextEmpty);
    }
    if text.chars().count() > MAX_TEXT {
        return Err(Refusal::TooLong);
    }
    let title = draft.title.split_whitespace().collect::<Vec<_>>().join(" ");
    let title = if title.is_empty() {
        title_from_text(&text)
    } else {
        title
    };
    if title.chars().count() > MAX_TITLE {
        return Err(Refusal::TooLong);
    }
    Ok(Draft {
        title,
        text,
        tags: clean_tags(&draft.tags),
    })
}

/// The text two prompts are compared by: whitespace runs count as one space.
fn text_key(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// A fresh id: 16 hex digits from the system's random source, the clock when it fails.
#[must_use]
pub fn new_id() -> String {
    let mut bytes = [0u8; 8];
    if getrandom::fill(&mut bytes).is_err() {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos());
        bytes = (nanos as u64).to_le_bytes();
    }
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

impl Library {
    /// Saves `draft` as a new prompt (`id` `None`) or over the prompt with `id`; returns its id.
    ///
    /// # Errors
    /// The draft is refused (see `normalize`), the library is full or `id` is unknown.
    pub fn save(&mut self, id: Option<&str>, draft: &Draft) -> Result<String, Refusal> {
        let clean = normalize(draft)?;
        if let Some(id) = id {
            let Some(found) = self.prompts.iter_mut().find(|p| p.id == id) else {
                return Err(Refusal::Unknown);
            };
            found.title = clean.title;
            found.text = clean.text;
            found.tags = clean.tags;
            return Ok(found.id.clone());
        }
        if self.prompts.len() >= MAX_PROMPTS {
            return Err(Refusal::Full);
        }
        let id = self.unused_id();
        self.prompts.push(Prompt {
            id: id.clone(),
            title: clean.title,
            text: clean.text,
            tags: clean.tags,
            used_ms: None,
        });
        Ok(id)
    }

    fn unused_id(&self) -> String {
        loop {
            let id = new_id();
            if !self.prompts.iter().any(|p| p.id == id) {
                return id;
            }
        }
    }

    /// Removes the prompt with `id`; `false` when there is none.
    pub fn delete(&mut self, id: &str) -> bool {
        let before = self.prompts.len();
        self.prompts.retain(|p| p.id != id);
        self.prompts.len() != before
    }

    /// Notes that the prompt with `id` was inserted at `now_ms`; `false` when there is none.
    pub fn mark_used(&mut self, id: &str, now_ms: u64) -> bool {
        match self.prompts.iter_mut().find(|p| p.id == id) {
            Some(found) => {
                found.used_ms = Some(now_ms);
                true
            }
            None => false,
        }
    }

    /// Adds every draft whose text the library does not hold yet (an import, the examples).
    pub fn add_all(&mut self, drafts: &[Draft]) -> Added {
        let mut seen: std::collections::HashSet<String> =
            self.prompts.iter().map(|p| text_key(&p.text)).collect();
        let mut result = Added::default();
        for draft in drafts {
            let Ok(clean) = normalize(draft) else {
                result.skipped += 1;
                continue;
            };
            if !seen.insert(text_key(&clean.text)) {
                result.duplicates += 1;
                continue;
            }
            if self.prompts.len() >= MAX_PROMPTS {
                result.skipped += 1;
                continue;
            }
            let id = self.unused_id();
            self.prompts.push(Prompt {
                id,
                title: clean.title,
                text: clean.text,
                tags: clean.tags,
                used_ms: None,
            });
            result.added += 1;
        }
        result
    }

    /// How many of `drafts` the library holds already, by text (an import's preview).
    #[must_use]
    pub fn known(&self, drafts: &[Draft]) -> usize {
        let have: std::collections::HashSet<String> =
            self.prompts.iter().map(|p| text_key(&p.text)).collect();
        drafts
            .iter()
            .filter(|d| have.contains(&text_key(&d.text)))
            .count()
    }

    /// The prompts with the given ids in library order; all of them for `None`.
    #[must_use]
    pub fn selection(&self, ids: Option<&[String]>) -> Vec<Prompt> {
        self.prompts
            .iter()
            .filter(|p| ids.is_none_or(|ids| ids.contains(&p.id)))
            .cloned()
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn draft(title: &str, text: &str) -> Draft {
        Draft {
            title: title.into(),
            text: text.into(),
            tags: vec![],
        }
    }

    #[test]
    fn save_adds_then_changes_and_refuses_empty_text() {
        let mut lib = Library::default();
        let id = lib
            .save(None, &draft("  Review  ", "Check the diff.\n\n"))
            .unwrap();
        assert_eq!(lib.prompts[0].title, "Review");
        assert_eq!(lib.prompts[0].text, "Check the diff.");
        lib.save(Some(&id), &draft("Review 2", "Other")).unwrap();
        assert_eq!(lib.prompts.len(), 1);
        assert_eq!(lib.prompts[0].title, "Review 2");
        assert_eq!(
            lib.save(None, &draft("x", "  \n ")),
            Err(Refusal::TextEmpty)
        );
        assert_eq!(
            lib.save(Some("nope"), &draft("x", "y")),
            Err(Refusal::Unknown)
        );
    }

    #[test]
    fn a_missing_title_comes_from_the_first_line() {
        let clean = normalize(&draft("", "\n# Write the tests first\nthen the code")).unwrap();
        assert_eq!(clean.title, "Write the tests first");
        let long = "a".repeat(80);
        assert_eq!(title_from_text(&long).chars().count(), TITLE_FROM_TEXT + 1);
    }

    #[test]
    fn tags_are_cleaned() {
        let tags = clean_tags(&[
            " #review ".into(),
            "Review".into(),
            String::new(),
            "tests".into(),
        ]);
        assert_eq!(tags, vec!["review".to_owned(), "tests".to_owned()]);
    }

    #[test]
    fn add_all_skips_known_texts_and_counts() {
        let mut lib = Library::default();
        lib.save(None, &draft("A", "same  text")).unwrap();
        let result = lib.add_all(&[
            draft("B", "same text"),
            draft("C", "new"),
            draft("D", "new"),
            draft("E", ""),
        ]);
        assert_eq!(
            result,
            Added {
                added: 1,
                duplicates: 2,
                skipped: 1
            }
        );
        assert_eq!(lib.known(&[draft("", "new"), draft("", "other")]), 1);
    }

    #[test]
    fn delete_mark_used_and_selection() {
        let mut lib = Library::default();
        let a = lib.save(None, &draft("A", "a")).unwrap();
        let b = lib.save(None, &draft("B", "b")).unwrap();
        assert_ne!(a, b);
        assert!(lib.mark_used(&b, 42));
        assert_eq!(lib.prompts[1].used_ms, Some(42));
        assert_eq!(lib.selection(Some(std::slice::from_ref(&b))).len(), 1);
        assert_eq!(lib.selection(None).len(), 2);
        assert!(lib.delete(&a));
        assert!(!lib.delete(&a));
        assert!(!lib.mark_used(&a, 1));
    }
}
