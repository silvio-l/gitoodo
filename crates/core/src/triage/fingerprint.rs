//! What an issue's title and body were when triage last read them: an exact hash (unchanged
//! issues are never triaged again) and a small sketch of its word triples, so a typo fix or an
//! added line does not count as a substantial change but a rewritten description does.
//!
//! The sketch keeps the [`SKETCH_SIZE`] smallest hashes of the text's word triples (a bottom-k
//! sketch); the share of equal entries between two sketches estimates how much of the text both
//! have in common. Markers (`<!-- … -->`) and the `Depends on` lines Gitoodo writes itself do not
//! count, so triage's own edits never make an issue look changed.

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

/// Hashes kept per issue.
pub const SKETCH_SIZE: usize = 64;
/// Below this similarity a change is substantial.
pub const SUBSTANTIAL_BELOW: f64 = 0.8;

/// Title and body as triage read them.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Fingerprint {
    /// Hex SHA-256 of the normalised text.
    pub hash: String,
    /// The smallest hashes of its word triples, ascending.
    #[serde(default)]
    pub sketch: Vec<u32>,
}

/// The words that count: lower case, without markers and `Depends on` lines.
fn words(title: &str, body: &str) -> Vec<String> {
    let mut text = String::with_capacity(title.len() + body.len() + 1);
    text.push_str(title);
    text.push('\n');
    let mut rest = body;
    while let Some(open) = rest.find("<!--") {
        text.push_str(&rest[..open]);
        rest = rest[open..]
            .find("-->")
            .map_or("", |close| &rest[open + close + 3..]);
    }
    text.push_str(rest);
    text.lines()
        .filter(|line| {
            !line
                .trim_start()
                .to_ascii_lowercase()
                .starts_with("depends on ")
        })
        .flat_map(str::split_whitespace)
        .map(|w| {
            w.trim_matches(|c: char| !c.is_alphanumeric())
                .to_lowercase()
        })
        .filter(|w| !w.is_empty())
        .collect()
}

/// FNV-1a, stable across runs and platforms (the std hasher is not).
fn fnv(text: &str) -> u32 {
    let mut hash: u32 = 0x811c_9dc5;
    for byte in text.bytes() {
        hash ^= u32::from(byte);
        hash = hash.wrapping_mul(0x0100_0193);
    }
    hash
}

impl Fingerprint {
    #[must_use]
    pub fn of(title: &str, body: &str) -> Self {
        let words = words(title, body);
        let normal = words.join(" ");
        let hash = Sha256::digest(normal.as_bytes()).iter().fold(
            String::with_capacity(64),
            |mut out, b| {
                use std::fmt::Write as _;
                write!(out, "{b:02x}").ok();
                out
            },
        );
        let mut shingles: Vec<u32> = if words.len() < 3 {
            vec![fnv(&normal)]
        } else {
            words.windows(3).map(|w| fnv(&w.join(" "))).collect()
        };
        shingles.sort_unstable();
        shingles.dedup();
        shingles.truncate(SKETCH_SIZE);
        Self {
            hash,
            sketch: shingles,
        }
    }

    /// Estimated share of text both have in common, 0.0 to 1.0.
    #[must_use]
    pub fn similarity(&self, other: &Self) -> f64 {
        if self.hash == other.hash {
            return 1.0;
        }
        // The bottom-k of the union, and how many of them are in both sketches.
        let mut union: Vec<u32> = self.sketch.iter().chain(&other.sketch).copied().collect();
        union.sort_unstable();
        union.dedup();
        union.truncate(SKETCH_SIZE);
        if union.is_empty() {
            return 0.0;
        }
        let both = union
            .iter()
            .filter(|h| {
                self.sketch.binary_search(h).is_ok() && other.sketch.binary_search(h).is_ok()
            })
            .count();
        #[expect(
            clippy::cast_precision_loss,
            reason = "at most SKETCH_SIZE entries, exact in f64"
        )]
        let share = both as f64 / union.len() as f64;
        share
    }

    /// Whether `now` differs substantially from `self` (the text triage read last time).
    #[must_use]
    pub fn substantially_changed(&self, now: &Self) -> bool {
        self.hash != now.hash && self.similarity(now) < SUBSTANTIAL_BELOW
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const BODY: &str = "When I save a document with an umlaut in its name the app crashes and \
                        the file is lost. Steps: create a file named Übung, press save, the \
                        window closes. Expected: the file is saved like any other. This happens \
                        on every machine we tried, with the current release and the one before.";

    #[test]
    fn the_same_text_has_the_same_hash() {
        assert_eq!(
            Fingerprint::of("Crash", BODY),
            Fingerprint::of("Crash", BODY)
        );
        assert_eq!(
            Fingerprint::of("Crash", BODY).hash,
            Fingerprint::of("crash", &format!("  {BODY}\n")).hash,
            "case and whitespace do not count"
        );
    }

    #[test]
    fn markers_and_depends_on_lines_do_not_count() {
        let plain = Fingerprint::of("Crash", BODY);
        let edited = Fingerprint::of(
            "Crash",
            &format!("{BODY}\n\nDepends on #12\n<!-- gitoodo:triage v1 -->"),
        );
        assert_eq!(plain.hash, edited.hash);
    }

    #[test]
    fn a_small_edit_is_not_substantial() {
        let old = Fingerprint::of("Crash on save", BODY);
        let typo = Fingerprint::of("Crash on save", &BODY.replace("tried", "tired"));
        assert!(old.hash != typo.hash);
        assert!(!old.substantially_changed(&typo));
    }

    #[test]
    fn a_rewrite_is_substantial() {
        let old = Fingerprint::of("Crash on save", BODY);
        let new = Fingerprint::of(
            "Add CSV export",
            "The report page should offer an export of the visible table as CSV, with the \
             column headers in the first line and dates in ISO format. Large tables stream.",
        );
        assert!(old.substantially_changed(&new));
        assert!(old.similarity(&new) < 0.2);
    }

    #[test]
    fn short_texts_still_compare() {
        let a = Fingerprint::of("Fix", "it");
        assert!(!a.substantially_changed(&Fingerprint::of("Fix", "it")));
        assert!(a.substantially_changed(&Fingerprint::of("Fix", "the login page")));
    }
}
