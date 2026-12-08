//! The diff of a pull request as the review reads it: which lines of which file a line comment
//! may sit on, and a fingerprint of its content that stays the same when only the base moved,
//! the commits were rebased or squashed, or the line numbers shifted.

use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};

/// The files of a unified diff (`git diff`) with the lines of the new side each hunk shows.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Diff {
    /// New path → lines of the new file a hunk shows (added and context lines).
    pub files: BTreeMap<String, BTreeSet<u64>>,
    /// New path → the lines the change added.
    pub added: BTreeMap<String, BTreeSet<u64>>,
    /// Paths the diff removes.
    pub removed: BTreeSet<String>,
    /// Patches with structural changes such as renames, binary files or mode changes.
    pub structural: bool,
    /// Total removed lines (`-` lines inside hunks across all files).
    pub removed_lines: usize,
}

impl Diff {
    /// Reads `text`, the output of `git diff` (any context size, renames shown as such).
    #[must_use]
    pub fn parse(text: &str) -> Self {
        let mut diff = Self::default();
        let mut path: Option<String> = None;
        let mut header = "";
        let mut old: Option<String> = None;
        let mut line = 0u64;
        let mut in_hunk = false;
        for raw in text.lines() {
            if let Some(paths) = raw.strip_prefix("diff --git ") {
                header = paths;
                path = None;
                old = None;
                line = 0;
                in_hunk = false;
                continue;
            }
            if !in_hunk && let Some(index) = raw.strip_prefix("index ") {
                // Existing symlinks, executables and submodules retain their mode here.
                diff.structural |= index
                    .split_whitespace()
                    .nth(1)
                    .is_some_and(|mode| mode != "100644");
            }
            if !in_hunk
                && let Some((added, mode)) = raw
                    .strip_prefix("new file mode ")
                    .map(|mode| (true, mode))
                    .or_else(|| {
                        raw.strip_prefix("deleted file mode ")
                            .map(|mode| (false, mode))
                    })
            {
                // Empty files have only the git header and mode, without ---/+++ lines.
                if let Some(name) = same_path_of(header) {
                    if added {
                        diff.files.entry(name).or_default();
                    } else {
                        diff.removed.insert(name);
                    }
                } else {
                    diff.structural = true;
                }
                diff.structural |= mode != "100644";
                continue;
            }
            if !in_hunk
                && [
                    "rename ",
                    "copy ",
                    "Binary files ",
                    "old mode ",
                    "new mode ",
                ]
                .iter()
                .any(|prefix| raw.starts_with(prefix))
            {
                diff.structural = true;
            }
            if !in_hunk && let Some(rest) = raw.strip_prefix("--- ") {
                old = file_of(rest);
                continue;
            }
            if !in_hunk && let Some(rest) = raw.strip_prefix("+++ ") {
                path = file_of(rest);
                match (&path, &old) {
                    (None, Some(gone)) => {
                        diff.removed.insert(gone.clone());
                    }
                    (Some(p), _) => {
                        diff.files.entry(p.clone()).or_default();
                    }
                    _ => {}
                }
                continue;
            }
            if let Some(rest) = raw.strip_prefix("@@ ") {
                line = new_start(rest).unwrap_or(0);
                in_hunk = true;
                continue;
            }
            if !in_hunk {
                continue;
            }
            match raw.chars().next() {
                Some('+') => {
                    if let Some(p) = &path
                        && line > 0
                    {
                        diff.files.entry(p.clone()).or_default().insert(line);
                        diff.added.entry(p.clone()).or_default().insert(line);
                        line += 1;
                    }
                }
                Some('-') => {
                    diff.removed_lines += 1;
                }
                Some(' ') => {
                    if let Some(p) = &path
                        && line > 0
                    {
                        diff.files.entry(p.clone()).or_default().insert(line);
                        line += 1;
                    }
                }
                // "\ No newline at end of file" or unexpected line: new side stays.
                _ => {}
            }
        }
        diff
    }

    /// Number of files the diff touches (added, modified, renamed or removed).
    #[must_use]
    pub fn file_count(&self) -> usize {
        self.files.len() + self.removed.len()
    }

    /// Total added lines (`+` lines) across all files.
    #[must_use]
    pub fn added_lines(&self) -> usize {
        self.added.values().map(BTreeSet::len).sum()
    }

    /// Total changed lines (`+` and `-` lines) across all files.
    #[must_use]
    pub fn changed_lines(&self) -> usize {
        self.added_lines() + self.removed_lines
    }

    /// Whether a line comment can sit on `line` of `path`: a line the diff shows.
    #[must_use]
    pub fn commentable(&self, path: &str, line: u64) -> bool {
        self.files
            .get(path)
            .is_some_and(|lines| lines.contains(&line))
    }

    /// Whether `path` is a file the diff touches (also a removed one).
    #[must_use]
    pub fn touches(&self, path: &str) -> bool {
        self.files.contains_key(path) || self.removed.contains(path)
    }

    /// The nearest line of `path` a comment can sit on, at most `reach` lines from `line`.
    #[must_use]
    pub fn nearest(&self, path: &str, line: u64, reach: u64) -> Option<u64> {
        let lines = self.files.get(path)?;
        lines
            .range(line.saturating_sub(reach)..=line + reach)
            .min_by_key(|l| l.abs_diff(line))
            .copied()
    }

    /// The changed files, new paths first, then the removed ones.
    #[must_use]
    pub fn paths(&self) -> Vec<String> {
        self.files
            .keys()
            .chain(self.removed.iter())
            .cloned()
            .collect()
    }
}

/// Added and deleted files have identical paths on both sides of the git header.
fn same_path_of(header: &str) -> Option<String> {
    // The two names have equal byte length even when Git quotes them or they contain spaces.
    let (left, right) = header.split_at_checked(header.len() / 2)?;
    let name = file_of(left)?;
    (file_of(right.strip_prefix(' ')?)? == name).then_some(name)
}

/// The path of a `---`/`+++` line: `a/x` → `x`, `/dev/null` → none. A quoted name keeps its
/// escapes (git quotes unusual names; such a file only gets no line comment).
fn file_of(rest: &str) -> Option<String> {
    let rest = rest.trim_end_matches('\t').trim();
    if rest == "/dev/null" {
        return None;
    }
    let rest = rest.trim_matches('"');
    Some(
        rest.strip_prefix("a/")
            .or_else(|| rest.strip_prefix("b/"))
            .unwrap_or(rest)
            .to_owned(),
    )
}

/// The first new line of a hunk header's rest (`-1,4 +2,6 @@ fn x`).
fn new_start(rest: &str) -> Option<u64> {
    let plus = rest.split_whitespace().find(|p| p.starts_with('+'))?;
    let number = plus.trim_start_matches('+').split(',').next()?;
    number.parse().ok()
}

/// A fingerprint of what the diff changes: the files and their added and removed lines, without
/// the hunk positions, the blob ids and the context. A rebase onto a moved base, a squash or a
/// change of an unrelated line elsewhere in the file keeps it; any change of what the pull
/// request adds or removes changes it.
#[must_use]
pub fn fingerprint(text: &str) -> String {
    let mut hash = Sha256::new();
    let mut in_hunk = false;
    let mut index = "";
    for line in text.lines() {
        if line.starts_with("diff --git ") {
            in_hunk = false;
            index = "";
        } else if line.starts_with("@@ ") {
            in_hunk = true;
        } else if line.starts_with("index ") {
            index = line;
        } else if line.starts_with("Binary files ") {
            // Binary patches have no changed lines. Their blob ids identify their content.
            hash.update(index.as_bytes());
            hash.update(b"\n");
        }
        let keep = line.starts_with("diff --git ")
            || line.starts_with("rename ")
            || line.starts_with("old mode ")
            || line.starts_with("new mode ")
            || line.starts_with("new file mode")
            || line.starts_with("deleted file mode")
            || line.starts_with("Binary files ")
            || (in_hunk && (line.starts_with('+') || line.starts_with('-')));
        if keep {
            hash.update(line.as_bytes());
            hash.update(b"\n");
        }
    }
    let digest = hash.finalize();
    digest.iter().take(16).map(|b| format!("{b:02x}")).collect()
}

/// `text` cut to at most `max` bytes at a line end, with whether something was cut.
#[must_use]
pub fn clip(text: &str, max: usize) -> (String, bool) {
    if text.len() <= max {
        return (text.to_owned(), false);
    }
    let mut end = max;
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    let cut = text[..end].rfind('\n').map_or(end, |at| at + 1);
    (text[..cut].to_owned(), true)
}

#[cfg(test)]
mod tests {
    use super::*;

    const DIFF: &str = "diff --git a/src/a.rs b/src/a.rs
index 1111111..2222222 100644
--- a/src/a.rs
+++ b/src/a.rs
@@ -10,4 +10,5 @@ fn main() {
     let a = 1;
-    let b = 2;
+    let b = 3;
+    let c = 4;
     a + b
 }
diff --git a/old.txt b/old.txt
deleted file mode 100644
index 3333333..0000000
--- a/old.txt
+++ /dev/null
@@ -1 +0,0 @@
-gone
diff --git a/new.md b/new.md
new file mode 100644
index 0000000..4444444
--- /dev/null
+++ b/new.md
@@ -0,0 +1,2 @@
+# Title
+text
";

    #[test]
    fn lines_of_the_new_side_are_commentable() {
        let diff = Diff::parse(DIFF);
        assert!(diff.commentable("src/a.rs", 10));
        assert!(diff.commentable("src/a.rs", 11) && diff.commentable("src/a.rs", 12));
        assert!(diff.commentable("src/a.rs", 14));
        assert!(!diff.commentable("src/a.rs", 15) && !diff.commentable("src/a.rs", 9));
        assert_eq!(
            diff.added["src/a.rs"].iter().copied().collect::<Vec<_>>(),
            [11, 12]
        );
        assert!(diff.commentable("new.md", 1) && diff.commentable("new.md", 2));
        assert!(diff.removed.contains("old.txt") && diff.touches("old.txt"));
        assert_eq!(diff.nearest("src/a.rs", 17, 3), Some(14));
        assert_eq!(diff.nearest("src/a.rs", 30, 3), None);
        assert_eq!(diff.paths(), ["new.md", "src/a.rs", "old.txt"]);
        assert_eq!(diff.file_count(), 3);
        assert_eq!(diff.added_lines(), 4);
        assert_eq!(diff.removed_lines, 2);
        assert_eq!(diff.changed_lines(), 6);
    }

    /// Contract (#2134): only a change in content runs the review again, a moved base, other
    /// blob ids or shifted lines do not.
    #[test]
    fn the_fingerprint_follows_the_content_only() {
        let moved = DIFF
            .replace(
                "@@ -10,4 +10,5 @@ fn main() {",
                "@@ -40,4 +42,5 @@ fn main() {",
            )
            .replace("index 1111111..2222222", "index 9999999..8888888")
            .replace("     let a = 1;", "     let a = 7;");
        assert_eq!(fingerprint(DIFF), fingerprint(&moved));
        let changed = DIFF.replace("+    let c = 4;", "+    let c = 5;");
        assert_ne!(fingerprint(DIFF), fingerprint(&changed));
        assert_eq!(fingerprint(DIFF).len(), 32);
    }

    #[test]
    fn binary_and_header_like_line_changes_invalidate_the_fingerprint() {
        let binary = "diff --git a/a b/a\nindex 123..456\nBinary files a/a and b/a differ";
        assert_ne!(
            fingerprint(binary),
            fingerprint(&binary.replace("456", "789"))
        );
        let text = "diff --git a/a b/a\n@@ -1 +1 @@\n--- old\n+++ new";
        assert_ne!(
            fingerprint(text),
            fingerprint(&text.replace("new", "changed"))
        );
    }

    #[test]
    fn clipping_ends_at_a_line() {
        let (text, cut) = clip("one\ntwo\nthree\n", 9);
        assert_eq!((text.as_str(), cut), ("one\ntwo\n", true));
        assert_eq!(clip("short", 50), ("short".to_owned(), false));
        let (text, _) = clip("ääää\nb", 3);
        assert!(text.len() <= 3);
    }
}
