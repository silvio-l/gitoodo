//! Deterministic diff scanner for the `WeakenedChecks` review angle (#2350): spots checks a pull
//! request weakens so they never slip past an LLM finder, then feeds them as [`Candidate`]s into
//! the normal merge and counter-check pass (where the checker can refute one only if the issue
//! explicitly asked for that change).
//!
//! Covers:
//! - newly skipped or ignored tests (`#[ignore]`, `.skip(`, `@Disabled`, `@pytest.mark.skip`, …)
//! - removed assertions (net drop in a hunk, including commented-out assertions)
//! - loosened assertions or numeric thresholds (`assert_eq!` → `assert!`, `==` → `>=`, lowered
//!   minimums / raised maximums)
//! - changed promise, approval, spec or model files (`.gitoodo/promises.md`, `.tla`, `.als`, …)
//! - empty tests or trivial assertions that can never fail (`assert!(true)`, `fn t() {}`, …)

use super::findings::Candidate;
use super::texts::texts;
use super::{Lens, Severity};
use crate::forge_language::Locale;
use std::collections::{BTreeSet, HashMap};

/// Maps a [`super::prompt::Subject::language`] English name back to its [`Locale`].
#[must_use]
pub fn locale_of(language: &str) -> Locale {
    Locale::ALL
        .into_iter()
        .find(|l| l.english_name().eq_ignore_ascii_case(language.trim()))
        .unwrap_or(Locale::En)
}

#[derive(Debug, Default)]
struct Hunk<'a> {
    first_new_line: Option<u64>,
    added: Vec<(u64, &'a str)>,
    removed: Vec<(Option<u64>, &'a str)>,
}

#[derive(Debug)]
struct FileDiff<'a> {
    path: String,
    deleted: bool,
    hunks: Vec<Hunk<'a>>,
}

/// Scans unified `diff_text` for weakened checks, returning `Severity::Important` candidates in
/// `locale` tagged with [`Lens::WeakenedChecks`].
#[must_use]
pub fn scan(diff_text: &str, locale: Locale) -> Vec<Candidate> {
    let t = texts(locale);
    let mut out = Vec::new();
    for file in parse_files(diff_text) {
        if is_rule_or_spec_file(&file.path) {
            if file.deleted
                || file
                    .hunks
                    .iter()
                    .any(|h| !h.added.is_empty() || !h.removed.is_empty())
            {
                let line = file
                    .hunks
                    .iter()
                    .find_map(|h| h.added.first().map(|(l, _)| *l).or(h.first_new_line));
                out.push(candidate(
                    &file.path,
                    line,
                    t.weakened_rule_title.to_owned(),
                    t.weakened_rule_detail.replace("{path}", &file.path),
                ));
            }
            continue;
        }
        if is_prose_doc(&file.path) {
            continue;
        }
        for hunk in &file.hunks {
            scan_hunk(&file.path, hunk, t, &mut out);
        }
    }
    out
}

fn candidate(path: &str, line: Option<u64>, title: String, detail: String) -> Candidate {
    Candidate {
        path: path.to_owned(),
        line,
        end_line: None,
        severity: Severity::Important,
        title,
        detail,
        lenses: BTreeSet::from([Lens::WeakenedChecks]),
    }
}

fn scan_hunk(path: &str, hunk: &Hunk<'_>, t: &super::texts::Texts, out: &mut Vec<Candidate>) {
    check_skips(path, hunk, t, out);
    check_empty_and_trivial(path, hunk, t, out);
    let loosened = check_loosened(path, hunk, t, out);
    if !loosened {
        check_removed_assertions(path, hunk, t, out);
    }
}

fn check_skips(path: &str, hunk: &Hunk<'_>, t: &super::texts::Texts, out: &mut Vec<Candidate>) {
    let mut removed_counts: HashMap<&'static str, usize> = HashMap::new();
    for &(_, raw) in &hunk.removed {
        let code = code_only(raw);
        if let Some(marker) = skip_marker(&code) {
            *removed_counts.entry(marker).or_default() += 1;
        }
    }
    let mut added_counts: HashMap<&'static str, (usize, u64)> = HashMap::new();
    for &(line, raw) in &hunk.added {
        let code = code_only(raw);
        if let Some(marker) = skip_marker(&code) {
            let entry = added_counts.entry(marker).or_insert((0, line));
            entry.0 += 1;
        }
    }
    for (marker, (added, line)) in added_counts {
        let removed = removed_counts.get(marker).copied().unwrap_or(0);
        if added > removed {
            out.push(candidate(
                path,
                Some(line),
                t.weakened_skip_title.to_owned(),
                t.weakened_skip_detail.replace("{marker}", marker),
            ));
        }
    }
}

fn check_empty_and_trivial(
    path: &str,
    hunk: &Hunk<'_>,
    t: &super::texts::Texts,
    out: &mut Vec<Candidate>,
) {
    for &(line, raw) in &hunk.added {
        if let Some(snippet) = trivial_assertion(raw) {
            out.push(candidate(
                path,
                Some(line),
                t.weakened_empty_title.to_owned(),
                t.weakened_empty_detail.replace("{snippet}", snippet),
            ));
            return;
        }
    }
    if let Some((line, snippet)) = empty_test_in(&hunk.added) {
        out.push(candidate(
            path,
            Some(line),
            t.weakened_empty_title.to_owned(),
            t.weakened_empty_detail.replace("{snippet}", &snippet),
        ));
    }
}

fn check_loosened(
    path: &str,
    hunk: &Hunk<'_>,
    t: &super::texts::Texts,
    out: &mut Vec<Candidate>,
) -> bool {
    // Keep one witness per strict assertion kind and the strictest old numeric
    // threshold per expression. Each new line needs only a bounded set of lookups.
    let mut assertions = [None; 5];
    let mut thresholds = HashMap::new();
    for &(_, old) in &hunk.removed {
        let code = code_only(old);
        if is_assertion(&code) {
            for (slot, matches) in assertions.iter_mut().zip(strict_assertions(&code)) {
                if matches {
                    slot.get_or_insert(old);
                }
            }
        }
        if let Some((key, strength)) = threshold(&code) {
            let entry = thresholds.entry(key).or_insert((strength, old));
            if strength > entry.0 {
                *entry = (strength, old);
            }
        }
    }
    for &(line, new) in &hunk.added {
        let code = code_only(new);
        let assertion = is_assertion(&code)
            .then(|| {
                assertions
                    .iter()
                    .zip(weak_assertions(&code))
                    .find_map(|(&old, matches)| old.filter(|_| matches))
            })
            .flatten();
        let before = assertion.or_else(|| {
            let (key, strength) = threshold(&code)?;
            let &(previous, old) = thresholds.get(&key)?;
            (previous > strength).then_some(old)
        });
        if let Some(old) = before {
            out.push(candidate(
                path,
                Some(line),
                t.weakened_loosened_title.to_owned(),
                t.weakened_loosened_detail
                    .replace("{before}", old.trim())
                    .replace("{after}", new.trim()),
            ));
            return true;
        }
    }
    false
}

fn check_removed_assertions(
    path: &str,
    hunk: &Hunk<'_>,
    t: &super::texts::Texts,
    out: &mut Vec<Candidate>,
) {
    let removed: Vec<Option<u64>> = hunk
        .removed
        .iter()
        .filter(|&&(_, raw)| is_assertion(&code_only(raw)))
        .map(|&(line, _)| line)
        .collect();
    let added = hunk
        .added
        .iter()
        .filter(|&&(_, raw)| is_assertion(&code_only(raw)))
        .count();
    if removed.len() > added {
        let line = removed
            .iter()
            .copied()
            .flatten()
            .next()
            .or(hunk.first_new_line);
        out.push(candidate(
            path,
            line,
            t.weakened_removed_title.to_owned(),
            t.weakened_removed_detail
                .replace("{removed}", &removed.len().to_string())
                .replace("{added}", &added.to_string()),
        ));
    }
}

/// Whether `path` holds repository rules, promises, specs or formal models.
#[must_use]
pub fn is_rule_or_spec_file(path: &str) -> bool {
    if path == crate::promises::FILE_PATH || path == crate::approvals::FILE_PATH {
        return true;
    }
    let lower = path.to_ascii_lowercase();
    if [".tla", ".als", ".pml", ".dfy", ".lean"]
        .iter()
        .any(|ext| lower.ends_with(ext))
    {
        return true;
    }
    if lower.ends_with(".cfg")
        && lower.split('/').any(|seg| {
            matches!(
                seg,
                "spec" | "specs" | "tla" | "model" | "models" | "formal" | "proofs"
            )
        })
    {
        return true;
    }
    false
}

fn is_prose_doc(path: &str) -> bool {
    let lower = path.to_ascii_lowercase();
    lower.ends_with(".md") || lower.ends_with(".txt") || lower.ends_with(".rst")
}

/// Strips string literals and trailing line comments (`//`, `#` except Rust attributes `#[...]`),
/// so mentioning `#[ignore]` or `.skip(` in strings or comments never triggers a finding.
fn code_only(line: &str) -> String {
    let trimmed = line.trim();
    if trimmed.starts_with("//") || trimmed.starts_with("/*") || trimmed.starts_with('*') {
        return String::new();
    }
    if trimmed.starts_with('#') && !trimmed.starts_with("#[") && !trimmed.starts_with("#![") {
        return String::new();
    }
    let mut out = String::with_capacity(trimmed.len());
    let chars: Vec<char> = trimmed.chars().collect();
    let mut i = 0;
    let mut quote: Option<char> = None;
    while i < chars.len() {
        let c = chars[i];
        if let Some(q) = quote {
            if c == '\\' && i + 1 < chars.len() {
                i += 2;
                continue;
            }
            if c == q {
                quote = None;
                out.push(' ');
            }
            i += 1;
            continue;
        }
        if c == '/' && i + 1 < chars.len() && chars[i + 1] == '/' {
            break;
        }
        if c == '#' && i > 0 && chars[i - 1].is_whitespace() && chars.get(i + 1) != Some(&'[') {
            break;
        }
        if matches!(c, '"' | '\'' | '`') {
            // Avoid mistaking Rust lifetimes (`'a`, `'static`) for single-quoted string literals.
            if c == '\''
                && chars
                    .get(i + 1)
                    .is_some_and(|next| next.is_ascii_alphabetic() || *next == '_')
                && chars.get(i + 2) != Some(&'\'')
            {
                out.push(c);
                i += 1;
                continue;
            }
            quote = Some(c);
            out.push(' ');
            i += 1;
            continue;
        }
        out.push(c);
        i += 1;
    }
    out
}

/// Returns the skip/ignore marker if `code` (comments and strings stripped) skips or ignores a test.
fn skip_marker(code: &str) -> Option<&'static str> {
    let trimmed = code.trim();
    if trimmed.is_empty() {
        return None;
    }
    if trimmed.starts_with("#[ignore") || trimmed.contains("#[ignore") {
        return Some("#[ignore]");
    }
    if trimmed.starts_with("#[cfg_attr(") && trimmed.contains("ignore") {
        return Some("#[cfg_attr(..., ignore)]");
    }
    for (pat, label) in [
        ("test.skip(", ".skip("),
        ("it.skip(", ".skip("),
        ("describe.skip(", ".skip("),
        ("context.skip(", ".skip("),
        ("suite.skip(", ".skip("),
        ("specify.skip(", ".skip("),
        ("bench.skip(", ".skip("),
        ("test.todo(", ".todo("),
        ("it.todo(", ".todo("),
        ("describe.todo(", ".todo("),
        ("test.fixme(", "test.fixme("),
        ("@pytest.mark.skip", "@pytest.mark.skip"),
        ("@pytest.mark.xfail", "@pytest.mark.xfail"),
        ("@unittest.skip", "@unittest.skip"),
        ("pytest.skip(", "pytest.skip("),
        ("t.Skip(", "t.Skip("),
        ("t.Skipf(", "t.Skipf("),
        ("t.SkipNow(", "t.SkipNow("),
        ("XCTSkip(", "XCTSkip("),
    ] {
        if trimmed.contains(pat) {
            return Some(label);
        }
    }
    for (pat, label) in [
        ("@Disabled", "@Disabled"),
        ("@Ignore", "@Ignore"),
        ("[Ignore", "[Ignore]"),
    ] {
        if trimmed.starts_with(pat) {
            return Some(label);
        }
    }
    for (call, label) in [
        ("xit(", "xit("),
        ("xtest(", "xtest("),
        ("xdescribe(", "xdescribe("),
    ] {
        if has_word_call(trimmed, call) {
            return Some(label);
        }
    }
    None
}

fn has_word_call(text: &str, call: &str) -> bool {
    text.match_indices(call).any(|(idx, _)| {
        idx == 0
            || !text[..idx]
                .chars()
                .next_back()
                .is_some_and(|c| c.is_alphanumeric() || c == '_' || c == '.')
    })
}

fn is_assertion(code: &str) -> bool {
    let trimmed = code.trim();
    if trimmed.is_empty() {
        return false;
    }
    for pat in [
        "assert!(",
        "assert_eq!(",
        "assert_ne!(",
        "assert_matches!(",
        "debug_assert!(",
        "debug_assert_eq!(",
        "debug_assert_ne!(",
        "expect(",
        "assertEqual(",
        "assertStrictEqual(",
        "assertDeepEqual(",
        "assertEquals(",
        "assertTrue(",
        "assertFalse(",
        "assertNotNull(",
        "assertNull(",
        "assertThrows(",
        "self.assert",
        "pytest.raises(",
        "XCTAssert",
        "Assert.",
        "require.",
        "t.Error(",
        "t.Errorf(",
        "t.Fatal(",
        "t.Fatalf(",
    ] {
        if trimmed.contains(pat) {
            return true;
        }
    }
    trimmed.starts_with("assert ")
        || has_word_call(trimmed, "assert(")
        || trimmed.starts_with("assert.")
}

fn trivial_assertion(raw: &str) -> Option<&'static str> {
    let code = code_only(raw);
    let no_comment = code.trim();
    let compact: String = no_comment.chars().filter(|c| !c.is_whitespace()).collect();
    for (pat, label) in [
        ("assert!(true)", "assert!(true)"),
        ("assert_eq!(true,true)", "assert_eq!(true, true)"),
        ("assert_eq!(1,1)", "assert_eq!(1, 1)"),
        ("expect(true).toBe(true)", "expect(true).toBe(true)"),
        ("expect(true).toBeTruthy()", "expect(true).toBeTruthy()"),
    ] {
        if compact.contains(pat) {
            return Some(label);
        }
    }
    if no_comment == "assert True" || no_comment.starts_with("assert True ") {
        return Some("assert True");
    }
    None
}

fn empty_test_in(added: &[(u64, &str)]) -> Option<(u64, String)> {
    let mut rust_test_attr = false;
    for (idx, &(line, raw)) in added.iter().enumerate() {
        let trimmed = raw.trim();
        let code = code_only(raw);
        let code_t = code.trim();
        if code_t.starts_with("#[test]")
            || code_t.starts_with("#[tokio::test")
            || code_t.starts_with("#[rstest")
        {
            rust_test_attr = true;
            continue;
        }
        if rust_test_attr && code_t.contains("fn ") {
            rust_test_attr = false;
            if is_empty_brace_block(added, idx) {
                return Some((line, trimmed.to_owned()));
            }
        } else if !code_t.is_empty() && !code_t.starts_with("#[") {
            rust_test_attr = false;
        }
        // JS/TS: `test("...", () => {})` or `it("...", async () => {})`
        if (has_word_call(code_t, "test(") || has_word_call(code_t, "it("))
            && code_t.contains("=>")
            && is_empty_brace_block(added, idx)
        {
            return Some((line, trimmed.to_owned()));
        }
        // Go: `func TestFoo(t *testing.T) {}`
        if code_t.starts_with("func Test") && is_empty_brace_block(added, idx) {
            return Some((line, trimmed.to_owned()));
        }
        // Python: `def test_foo(): pass`
        if code_t.starts_with("def test_") && code_t.ends_with(':') {
            let next = added[idx + 1..]
                .iter()
                .map(|&(_, r)| r.trim())
                .find(|r| !r.is_empty() && !r.starts_with('#'));
            if matches!(next, Some("pass" | "...")) {
                return Some((line, trimmed.to_owned()));
            }
        }
    }
    None
}

/// Checks if the brace opened on `added[idx]` closes immediately on the same line or the next
/// non-blank, non-comment added line.
fn is_empty_brace_block(added: &[(u64, &str)], idx: usize) -> bool {
    let line = code_only(added[idx].1);
    let compact: String = line.chars().filter(|c| !c.is_whitespace()).collect();
    if compact.contains("{}") {
        return true;
    }
    if compact.ends_with('{') {
        let next = added[idx + 1..]
            .iter()
            .map(|&(_, r)| code_only(r))
            .map(|s| s.trim().to_owned())
            .find(|s| !s.is_empty());
        if let Some(next) = next {
            let next_compact: String = next.chars().filter(|c| !c.is_whitespace()).collect();
            return matches!(next_compact.as_str(), "}" | "});" | "})");
        }
    }
    false
}

// Matching positions correspond to equality macros, exact matchers, equality,
// strict greater-than, and strict less-than respectively.
fn strict_assertions(code: &str) -> [bool; 5] {
    [
        code.contains("assert_eq!("),
        [".toBe(", ".toEqual(", ".toStrictEqual("]
            .iter()
            .any(|m| code.contains(m)),
        code.contains("==") && !code.contains("!=") && !code.contains(">=") && !code.contains("<="),
        !code.contains(">=") && has_strict_op(code, '>'),
        !code.contains("<=") && has_strict_op(code, '<'),
    ]
}

fn weak_assertions(code: &str) -> [bool; 5] {
    [
        code.contains("assert!(") && !code.contains("=="),
        [".toBeDefined(", ".toBeTruthy(", ".anything("]
            .iter()
            .any(|m| code.contains(m)),
        code.contains(">=") || code.contains("<=") || code.contains("!="),
        code.contains(">="),
        code.contains("<="),
    ]
}

fn has_strict_op(text: &str, op: char) -> bool {
    let bytes = text.as_bytes();
    let target = op as u8;
    for (i, &b) in bytes.iter().enumerate() {
        if b != target {
            continue;
        }
        let prev = i.checked_sub(1).and_then(|p| bytes.get(p)).copied();
        let next = bytes.get(i + 1).copied();
        if prev != Some(b'-')
            && prev != Some(b'=')
            && prev != Some(target)
            && next != Some(b'=')
            && next != Some(target)
        {
            return true;
        }
    }
    false
}

/// Larger strength means a tighter bound, including for maximum thresholds.
fn threshold(code: &str) -> Option<((String, &'static str), f64)> {
    if is_assertion(code)
        && let Some((lhs, op, value)) = comparison_number(code)
    {
        return Some(((lhs, op), if op.starts_with('<') { -value } else { value }));
    }
    let (name, value) = threshold_const(code)?;
    let upper = name.to_ascii_uppercase();
    let minimum = upper.contains("MIN") || upper.contains("COVERAGE");
    Some(((name, "="), if minimum { value } else { -value }))
}

fn comparison_number(code: &str) -> Option<(String, &'static str, f64)> {
    for op in [">=", "<=", ">", "<"] {
        if let Some((lhs, rhs)) = code.split_once(op) {
            // Skip `->` or `=>` arrows.
            if (op == ">" && (lhs.ends_with('-') || lhs.ends_with('=')))
                || (op == "<" && rhs.starts_with('='))
            {
                continue;
            }
            if let Some(num) = leading_number(rhs) {
                return Some((lhs.trim().to_owned(), op, num));
            }
        }
    }
    None
}

fn threshold_const(code: &str) -> Option<(String, f64)> {
    let (lhs, rhs) = code.split_once('=')?;
    if rhs.starts_with('=') || lhs.ends_with(['!', '<', '>', '=']) {
        return None;
    }
    let type_annotation = lhs
        .match_indices(':')
        .find(|&(i, _)| !lhs[..i].ends_with(':') && !lhs[i + 1..].starts_with(':'));
    let lhs = type_annotation.map_or(lhs, |(i, _)| &lhs[..i]);
    let name = lhs
        .split(|c: char| !c.is_alphanumeric() && c != '_')
        .rfind(|tok| !tok.is_empty())?;
    let upper = name.to_ascii_uppercase();
    let is_threshold = [
        "MIN_",
        "MAX_",
        "THRESHOLD",
        "TIMEOUT",
        "TOLERANCE",
        "EPSILON",
        "COVERAGE",
        "_LIMIT",
        "LIMIT_",
    ]
    .iter()
    .any(|k| upper.contains(k));
    if !is_threshold {
        return None;
    }
    let num = leading_number(rhs)?;
    Some((name.to_owned(), num))
}

fn leading_number(text: &str) -> Option<f64> {
    let trimmed = text.trim_start();
    let token: String = trimmed
        .chars()
        .take_while(|c| c.is_ascii_digit() || *c == '.' || *c == '_')
        .filter(|c| *c != '_')
        .collect();
    if token.is_empty() {
        return None;
    }
    token.parse::<f64>().ok()
}

/// Parses unified diff text into files and hunks with new-side line numbers.
fn parse_files(text: &str) -> Vec<FileDiff<'_>> {
    let mut files: Vec<FileDiff<'_>> = Vec::new();
    let mut cur: Option<FileDiff<'_>> = None;
    let mut old_path: Option<String> = None;
    let mut new_line = 0u64;
    for raw in text.lines() {
        if raw.starts_with("diff --git ") {
            if let Some(f) = cur.take() {
                files.push(f);
            }
            old_path = None;
            new_line = 0;
            continue;
        }
        if let Some(rest) = raw.strip_prefix("--- ") {
            old_path = diff_path(rest);
            continue;
        }
        if let Some(rest) = raw.strip_prefix("+++ ") {
            let new_path = diff_path(rest);
            cur = match (new_path, &old_path) {
                (Some(path), _) => Some(FileDiff {
                    path,
                    deleted: false,
                    hunks: Vec::new(),
                }),
                (None, Some(gone)) => Some(FileDiff {
                    path: gone.clone(),
                    deleted: true,
                    hunks: Vec::new(),
                }),
                _ => None,
            };
            continue;
        }
        if let Some(rest) = raw.strip_prefix("@@ ") {
            new_line = hunk_new_start(rest).unwrap_or(0);
            if let Some(file) = cur.as_mut() {
                file.hunks.push(Hunk::default());
            }
            continue;
        }
        let Some(file) = cur.as_mut() else { continue };
        let Some(hunk) = file.hunks.last_mut() else {
            continue;
        };
        if new_line == 0 && !file.deleted {
            continue;
        }
        if let Some(added) = raw.strip_prefix('+') {
            hunk.first_new_line.get_or_insert(new_line);
            hunk.added.push((new_line, added));
            new_line += 1;
        } else if let Some(removed) = raw.strip_prefix('-') {
            let at = (!file.deleted && new_line > 0).then_some(new_line);
            hunk.removed.push((at, removed));
        } else if raw.starts_with(' ') {
            hunk.first_new_line.get_or_insert(new_line);
            new_line += 1;
        }
    }
    if let Some(f) = cur {
        files.push(f);
    }
    files
}

fn diff_path(rest: &str) -> Option<String> {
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

fn hunk_new_start(rest: &str) -> Option<u64> {
    let plus = rest.split_whitespace().find(|p| p.starts_with('+'))?;
    plus.trim_start_matches('+').split(',').next()?.parse().ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Acceptance (#2350): a deleted assertion produces one important finding.
    #[test]
    fn a_deleted_assertion_is_an_important_finding() {
        let diff = "diff --git a/src/billing.rs b/src/billing.rs
--- a/src/billing.rs
+++ b/src/billing.rs
@@ -10,5 +10,4 @@ fn charges_once() {
     let receipt = charge(order);
     assert!(receipt.ok);
-    assert_eq!(receipt.count, 1);
 }
";
        let found = scan(diff, Locale::De);
        assert_eq!(found.len(), 1, "{found:?}");
        assert_eq!(found[0].severity, Severity::Important);
        assert_eq!(found[0].lenses, BTreeSet::from([Lens::WeakenedChecks]));
        assert_eq!(found[0].path, "src/billing.rs");
    }

    /// Acceptance (#2350): `#[ignore]` and `.skip` each produce an important finding.
    #[test]
    fn newly_ignored_or_skipped_tests_are_important_findings() {
        let rust_ignore = "diff --git a/src/billing.rs b/src/billing.rs
--- a/src/billing.rs
+++ b/src/billing.rs
@@ -8,3 +8,4 @@ mod tests {
     #[test]
+    #[ignore]
     fn charges_once() {
";
        let found = scan(rust_ignore, Locale::En);
        assert_eq!(found.len(), 1, "{found:?}");
        assert_eq!(found[0].severity, Severity::Important);
        assert_eq!(found[0].line, Some(9));
        assert!(found[0].detail.contains("#[ignore]"));

        let js_skip = "diff --git a/src/billing.test.ts b/src/billing.test.ts
--- a/src/billing.test.ts
+++ b/src/billing.test.ts
@@ -1,3 +1,3 @@
-test(\"charges once\", () => {
+test.skip(\"charges once\", () => {
   expect(charge()).toBe(1);
 });
";
        let found = scan(js_skip, Locale::En);
        assert_eq!(found.len(), 1, "{found:?}");
        assert_eq!(found[0].severity, Severity::Important);
        assert_eq!(found[0].line, Some(1));
        assert!(found[0].detail.contains(".skip("));
    }

    /// Acceptance (#2350): a loosened rule (promises file, spec/model, loosened assertion or
    /// threshold) produces an important finding.
    #[test]
    fn loosened_rules_promises_and_thresholds_are_important_findings() {
        let promise_diff = "diff --git a/.gitoodo/promises.md b/.gitoodo/promises.md
--- a/.gitoodo/promises.md
+++ b/.gitoodo/promises.md
@@ -1,4 +1,4 @@
 # Promises
-- merge: hold
+- merge: allow
 ## Never charge twice
";
        let found = scan(promise_diff, Locale::De);
        assert_eq!(found.len(), 1, "{found:?}");
        assert_eq!(found[0].severity, Severity::Important);
        assert_eq!(found[0].path, ".gitoodo/promises.md");

        let spec_diff = "diff --git a/specs/lease.tla b/specs/lease.tla
--- a/specs/lease.tla
+++ b/specs/lease.tla
@@ -5,3 +5,3 @@
-AtMostOneHolder == Cardinality(holders) <= 1
+AtMostOneHolder == TRUE
";
        let found = scan(spec_diff, Locale::En);
        assert_eq!(found.len(), 1, "{found:?}");
        assert_eq!(found[0].severity, Severity::Important);

        let threshold_diff = "diff --git a/src/score.rs b/src/score.rs
--- a/src/score.rs
+++ b/src/score.rs
@@ -20,3 +20,3 @@ fn score_stays_high() {
-    assert!(score >= 95);
+    assert!(score >= 50);
 }
";
        let found = scan(threshold_diff, Locale::En);
        assert_eq!(found.len(), 1, "{found:?}");
        assert_eq!(found[0].severity, Severity::Important);

        let typed = threshold_diff
            .replace("assert!(score >= 95);", "const MIN_COVERAGE: u32 = 95;")
            .replace("assert!(score >= 50);", "const MIN_COVERAGE: u32 = 50;");
        let found = scan(&typed, Locale::En);
        assert_eq!(found.len(), 1, "{found:?}");
        assert_eq!(found[0].severity, Severity::Important);

        let loosened_assert = "diff --git a/src/score.rs b/src/score.rs
--- a/src/score.rs
+++ b/src/score.rs
@@ -20,3 +20,3 @@ fn exact_count() {
-    assert_eq!(items.len(), 3);
+    assert!(items.len() >= 1);
 }
";
        let found = scan(loosened_assert, Locale::En);
        assert_eq!(found.len(), 1, "{found:?}");
        assert_eq!(found[0].severity, Severity::Important);
    }

    #[test]
    fn empty_or_trivial_checks_are_important_findings() {
        let empty_rust = "diff --git a/src/a.rs b/src/a.rs
--- a/src/a.rs
+++ b/src/a.rs
@@ -1,0 +1,4 @@
+#[test]
+fn does_nothing() {
+}
";
        let found = scan(empty_rust, Locale::En);
        assert_eq!(found.len(), 1, "{found:?}");
        assert_eq!(found[0].severity, Severity::Important);

        let trivial = "diff --git a/src/a.rs b/src/a.rs
--- a/src/a.rs
+++ b/src/a.rs
@@ -1,0 +1,4 @@
+#[test]
+fn always_green() {
+    assert!(true);
+}
";
        let found = scan(trivial, Locale::En);
        assert_eq!(found.len(), 1, "{found:?}");
        assert_eq!(found[0].severity, Severity::Important);
    }

    /// Acceptance (#2350): a harmless diff (normal code, adding real assertions, prose docs, or
    /// string literals mentioning skip markers) produces no finding.
    #[test]
    fn a_harmless_diff_produces_no_finding() {
        let harmless = "diff --git a/src/billing.rs b/src/billing.rs
--- a/src/billing.rs
+++ b/src/billing.rs
@@ -1,4 +1,11 @@
 pub fn total(items: &[u64]) -> u64 {
-    items.iter().sum()
+    items.iter().copied().fold(0u64, u64::saturating_add)
 }
+
+#[test]
+fn total_saturates() {
+    let hint = \"never use #[ignore], test.skip( or assert!(true)\";
+    let rest: Vec<u64> = [1u64, 2, 3].into_iter().skip(1).collect();
+    assert_eq!(total(&[u64::MAX, 1]), u64::MAX);
+    assert!(!hint.is_empty());
+    assert_eq!(rest, [2, 3]);
+}
@@ -40,3 +40,3 @@ fn tightened_generic_check() {
-    assert!(items.iter().copied().collect::<Vec<u64>>().len() >= 1);
+    assert!(items.iter().copied().collect::<Vec<u64>>().len() >= 2);
 }
diff --git a/README.md b/README.md
--- a/README.md
+++ b/README.md
@@ -1,2 +1,3 @@
 # Billing
+Added saturation notes and mentioned #[ignore].
";
        assert!(scan(harmless, Locale::De).is_empty());
    }

    #[test]
    fn moving_an_existing_ignore_without_adding_one_is_not_flagged() {
        let moved = "diff --git a/src/a.rs b/src/a.rs
--- a/src/a.rs
+++ b/src/a.rs
@@ -1,3 +1,3 @@
-#[ignore]
-#[test]
+#[test]
+#[ignore]
 fn slow() {}
";
        // Only the pre-existing ignore moved; no new ignore was introduced.
        let found = scan(moved, Locale::En);
        assert!(
            found.iter().all(|f| !f.detail.contains("#[ignore]")),
            "{found:?}"
        );
    }
}
