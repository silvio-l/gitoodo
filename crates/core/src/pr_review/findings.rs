//! Candidates and findings: what the finders report ([`parse_candidates`]), how duplicates are
//! merged and the rest ordered ([`merge`]), and how a new review is set against the last one
//! ([`reconcile`]): what is still there keeps its id and its comment, what the new state no
//! longer has is resolved, what is new gets posted.

use super::diff::Diff;
use super::{Lens, Severity};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::BTreeSet;

/// Longest title kept, in characters.
const TITLE_CHARS: usize = 160;
/// Longest explanation kept, in characters.
const DETAIL_CHARS: usize = 1_500;
/// How far a finding may sit from a line the diff shows and still go on that line.
const LINE_REACH: u64 = 3;
/// Lines apart two findings on one file still count as the same place.
const SAME_PLACE: u64 = 3;

/// One point a finder reported, before the check that tries to refute it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Candidate {
    pub path: String,
    /// The line in the new file; `None` for a point about the file as a whole.
    pub line: Option<u64>,
    pub end_line: Option<u64>,
    pub severity: Severity,
    pub title: String,
    pub detail: String,
    pub lenses: BTreeSet<Lens>,
}

/// A finding that survived the check, as reported and kept.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Finding {
    /// Stable over the reviews of one pull request: a later review that finds the same point
    /// keeps it ([`reconcile`]).
    pub id: String,
    pub path: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub line: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub end_line: Option<u64>,
    pub severity: Severity,
    pub title: String,
    pub detail: String,
    #[serde(default)]
    pub lenses: BTreeSet<Lens>,
    /// Whether the finding sits on a line the diff shows (else it goes in the summary only).
    #[serde(default)]
    pub inline: bool,
}

/// One point as the finder writes it in its JSON answer.
#[derive(Debug, Deserialize)]
struct Raw {
    #[serde(default)]
    path: String,
    #[serde(default)]
    line: Option<serde_json::Value>,
    #[serde(default)]
    end_line: Option<serde_json::Value>,
    #[serde(default)]
    severity: String,
    #[serde(default)]
    guidance: bool,
    #[serde(default)]
    title: String,
    #[serde(default)]
    detail: String,
}

fn number(value: Option<&serde_json::Value>) -> Option<u64> {
    match value? {
        serde_json::Value::Number(n) => n.as_u64(),
        serde_json::Value::String(s) => s.trim().parse().ok(),
        _ => None,
    }
    .filter(|n| *n > 0)
}

/// The severity a finder or checker wrote; anything but "important" (in any case) is a note.
#[must_use]
pub fn severity_of(text: &str) -> Severity {
    let text = text.trim().to_ascii_lowercase();
    if matches!(
        text.as_str(),
        "important" | "high" | "critical" | "major" | "error" | "bug"
    ) {
        Severity::Important
    } else {
        Severity::Note
    }
}

fn clip(text: &str, max: usize) -> String {
    let text = text.trim();
    if text.chars().count() <= max {
        return text.to_owned();
    }
    let cut: String = text.chars().take(max).collect();
    format!("{}…", cut.trim_end())
}

/// The last JSON value of kind `open` (`[` or `{`) in `text`: an agent may wrap its answer in a
/// fence or talk around it.
#[must_use]
pub fn last_json(text: &str, open: char) -> Option<serde_json::Value> {
    let close = if open == '[' { ']' } else { '}' };
    let starts: Vec<usize> = text.match_indices(open).map(|(i, _)| i).collect();
    for start in starts.into_iter().rev() {
        let Some(end) = text.rfind(close) else {
            continue;
        };
        if end < start {
            continue;
        }
        // Try the widest span first, then shorter ones ending at earlier closers.
        let mut stop = end;
        loop {
            if let Ok(value) = serde_json::from_str::<serde_json::Value>(&text[start..=stop]) {
                return Some(value);
            }
            match text[..stop].rfind(close) {
                Some(next) if next > start => stop = next,
                _ => break,
            }
        }
    }
    None
}

/// The candidates of one finder's answer, from `lens`. Points without a path the diff touches,
/// without a title, or not parseable are dropped: a finding must say where it is.
#[must_use]
pub fn parse_candidates(answer: &str, lenses: &[Lens], diff: &Diff) -> Vec<Candidate> {
    let Some(value) = last_json(answer, '[')
        .or_else(|| last_json(answer, '{').and_then(|v| v.get("findings").cloned()))
    else {
        return Vec::new();
    };
    let Ok(list) = serde_json::from_value::<Vec<serde_json::Value>>(value) else {
        return Vec::new();
    };
    list.into_iter()
        .filter_map(|v| serde_json::from_value::<Raw>(v).ok())
        .filter_map(|raw| {
            let path = raw.path.trim().trim_start_matches("./").to_owned();
            let title = clip(&raw.title, TITLE_CHARS);
            if path.is_empty() || title.is_empty() || !diff.touches(&path) {
                return None;
            }
            let line = number(raw.line.as_ref());
            let end_line = number(raw.end_line.as_ref()).filter(|e| line.is_some_and(|l| *e > l));
            Some(Candidate {
                path,
                line,
                end_line,
                severity: if raw.guidance {
                    Severity::Note
                } else {
                    severity_of(&raw.severity)
                },
                title,
                detail: clip(&raw.detail, DETAIL_CHARS),
                lenses: lenses.iter().copied().collect(),
            })
        })
        .collect()
}

/// The words of a title that carry meaning, for comparing two titles.
fn words(text: &str) -> BTreeSet<String> {
    text.to_lowercase()
        .split(|c: char| !c.is_alphanumeric() && c != '_')
        .filter(|w| w.chars().count() > 2)
        .map(str::to_owned)
        .collect()
}

/// How much two titles share (Jaccard of their words), 0 to 1.
fn likeness(a: &str, b: &str) -> f64 {
    let (a, b) = (words(a), words(b));
    if a.is_empty() || b.is_empty() {
        return 0.0;
    }
    let count = |n: usize| f64::from(u32::try_from(n).unwrap_or(u32::MAX));
    count(a.intersection(&b).count()) / count(a.union(&b).count())
}

fn near(a: Option<u64>, b: Option<u64>, reach: u64) -> bool {
    match (a, b) {
        (Some(a), Some(b)) => a.abs_diff(b) <= reach,
        (None, None) => true,
        _ => false,
    }
}

/// Whether two points on the same file name the same problem: at the same place with a title
/// that shares something, or anywhere in the file with a title that shares most.
fn same_point(
    (path_a, line_a, title_a): (&str, Option<u64>, &str),
    (path_b, line_b, title_b): (&str, Option<u64>, &str),
) -> bool {
    if path_a != path_b {
        return false;
    }
    let alike = likeness(title_a, title_b);
    (near(line_a, line_b, SAME_PLACE) && alike >= 0.25) || alike >= 0.6
}

/// Merges the candidates that name the same point (the heavier severity, all angles, the longer
/// explanation stay) and orders the rest: important before notes, then by file and line.
#[must_use]
pub fn merge(candidates: Vec<Candidate>) -> Vec<Candidate> {
    let mut out: Vec<Candidate> = Vec::new();
    for candidate in candidates {
        let twin = out.iter_mut().find(|o| {
            same_point(
                (&o.path, o.line, &o.title),
                (&candidate.path, candidate.line, &candidate.title),
            )
        });
        match twin {
            Some(kept) => {
                kept.severity = kept.severity.min(candidate.severity);
                kept.lenses.extend(candidate.lenses);
                if candidate.detail.chars().count() > kept.detail.chars().count() {
                    kept.detail = candidate.detail;
                }
                if kept.line.is_none() {
                    kept.line = candidate.line;
                    kept.end_line = candidate.end_line;
                }
            }
            None => out.push(candidate),
        }
    }
    order(&mut out, |c| (c.severity, c.path.clone(), c.line));
    out
}

fn order<T>(list: &mut [T], key: impl Fn(&T) -> (Severity, String, Option<u64>)) {
    list.sort_by_key(|item| {
        let (severity, path, line) = key(item);
        (severity, path, line.unwrap_or(0))
    });
}

/// The id of a new finding: from where it is and what it says, so two reviews of one state give
/// the same id; `taken` ids get a counter.
fn new_id(candidate: &Candidate, taken: &BTreeSet<String>) -> String {
    let mut hash = Sha256::new();
    hash.update(candidate.path.as_bytes());
    hash.update(b"\0");
    hash.update(candidate.title.to_lowercase().as_bytes());
    let digest = hash.finalize();
    let base: String = digest.iter().take(5).map(|b| format!("{b:02x}")).collect();
    let mut id = base.clone();
    let mut n = 2;
    while taken.contains(&id) {
        id = format!("{base}-{n}");
        n += 1;
    }
    id
}

/// A confirmed candidate as a finding on `diff`: on the nearest line a comment can sit on, or in
/// the summary only.
fn found(candidate: Candidate, id: String, diff: &Diff) -> Finding {
    let placed = candidate
        .line
        .and_then(|l| diff.nearest(&candidate.path, l, LINE_REACH));
    let end_line = candidate
        .end_line
        .filter(|e| placed.is_some_and(|p| *e > p && diff.commentable(&candidate.path, *e)));
    Finding {
        id,
        line: placed.or(candidate.line),
        end_line,
        inline: placed.is_some(),
        path: candidate.path,
        severity: candidate.severity,
        title: candidate.title,
        detail: candidate.detail,
        lenses: candidate.lenses,
    }
}

/// A new review set against the findings the last one left open.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Reconciled {
    /// Every finding of the new review, ordered; those still there keep the earlier id.
    pub findings: Vec<Finding>,
    /// Ids of the new review's findings that were not there before: they get a comment.
    pub new: Vec<String>,
    /// Earlier findings the new state no longer has: they are resolved.
    pub resolved: Vec<Finding>,
}

/// Sets the confirmed candidates of a new review on `diff` against the `earlier` open findings.
#[must_use]
pub fn reconcile(confirmed: Vec<Candidate>, earlier: &[Finding], diff: &Diff) -> Reconciled {
    let mut out = Reconciled::default();
    let mut kept: BTreeSet<String> = BTreeSet::new();
    let mut taken: BTreeSet<String> = earlier.iter().map(|f| f.id.clone()).collect();
    for candidate in merge(confirmed) {
        let before = earlier.iter().find(|e| {
            !kept.contains(&e.id)
                && same_point(
                    (&e.path, e.line, &e.title),
                    (&candidate.path, candidate.line, &candidate.title),
                )
        });
        match before {
            Some(before) => {
                kept.insert(before.id.clone());
                let mut finding = found(candidate, before.id.clone(), diff);
                // The comment stays where it was posted; the text is the new one.
                finding.inline = before.inline && finding.inline;
                out.findings.push(finding);
            }
            None => {
                let id = new_id(&candidate, &taken);
                taken.insert(id.clone());
                out.new.push(id.clone());
                out.findings.push(found(candidate, id, diff));
            }
        }
    }
    out.resolved = earlier
        .iter()
        .filter(|e| !kept.contains(&e.id))
        .cloned()
        .collect();
    order(&mut out.findings, |f| (f.severity, f.path.clone(), f.line));
    out
}

/// How many of `findings` are important.
#[must_use]
pub fn important(findings: &[Finding]) -> usize {
    findings
        .iter()
        .filter(|f| f.severity == Severity::Important)
        .count()
}

#[cfg(test)]
mod tests {
    use super::*;

    const DIFF: &str = "diff --git a/src/a.rs b/src/a.rs
--- a/src/a.rs
+++ b/src/a.rs
@@ -1,3 +1,30 @@
+l1
+l2
+l3
+l4
+l5
+l6
+l7
+l8
+l9
+l10
+l11
+l12
+l13
+l14
+l15
+l16
+l17
+l18
+l19
+l20
+l21
+l22
+l23
+l24
+l25
+l26
+l27
 a
 b
 c
diff --git a/src/b.rs b/src/b.rs
--- a/src/b.rs
+++ b/src/b.rs
@@ -100,2 +100,3 @@
 x
+y
 z
";

    fn diff() -> Diff {
        Diff::parse(DIFF)
    }

    fn candidate(path: &str, line: u64, severity: Severity, title: &str) -> Candidate {
        Candidate {
            path: path.into(),
            line: Some(line),
            end_line: None,
            severity,
            title: title.into(),
            detail: format!("why: {title}"),
            lenses: [Lens::Logic].into(),
        }
    }

    #[test]
    fn candidates_are_read_from_a_talkative_answer() {
        let answer = "I looked at it.\n```json\n[{\"path\":\"src/a.rs\",\"line\":12,\"severity\":\"Important\",\
                      \"title\":\"Off by one in the loop\",\"detail\":\"The loop skips the last item.\"},\
                      {\"path\":\"elsewhere.rs\",\"line\":3,\"severity\":\"note\",\"title\":\"Not in the diff\"},\
                      {\"path\":\"src/b.rs\",\"line\":\"101\",\"severity\":\"nit\",\"title\":\"Name\"},\
                      {\"path\":\"src/a.rs\",\"title\":\"\"}]\n```\nThat is all [really].";
        let found = parse_candidates(answer, &[Lens::Logic], &diff());
        assert_eq!(found.len(), 2);
        assert_eq!(found[0].severity, Severity::Important);
        assert_eq!(found[0].line, Some(12));
        assert_eq!(
            (found[1].line, found[1].severity),
            (Some(101), Severity::Note)
        );
        assert!(parse_candidates("no findings: []", &[Lens::Logic], &diff()).is_empty());
        assert!(parse_candidates("nothing parseable", &[Lens::Logic], &diff()).is_empty());
        let wrapped = r#"{"findings":[{"path":"src/b.rs","line":101,"severity":"important","title":"x y z"}]}"#;
        assert_eq!(
            parse_candidates(wrapped, &[Lens::Security], &diff()).len(),
            1
        );
    }

    /// Contract (#2134): duplicates are merged into one finding with the heavier severity and
    /// every angle, and the rest is ordered important first.
    #[test]
    fn duplicates_merge_and_the_rest_is_ordered() {
        let mut security = candidate(
            "src/a.rs",
            13,
            Severity::Important,
            "Loop skips the last item",
        );
        security.lenses = [Lens::EdgeCases].into();
        security.detail = "A much longer explanation of why the loop skips the last item.".into();
        let merged = merge(vec![
            candidate("src/b.rs", 101, Severity::Note, "Unclear variable name"),
            candidate(
                "src/a.rs",
                12,
                Severity::Note,
                "The loop skips the last item",
            ),
            security,
            candidate(
                "src/a.rs",
                25,
                Severity::Important,
                "Error of the write is dropped",
            ),
        ]);
        assert_eq!(merged.len(), 3);
        assert_eq!(merged[0].title, "The loop skips the last item");
        assert_eq!(merged[0].severity, Severity::Important);
        assert_eq!(merged[0].lenses, [Lens::Logic, Lens::EdgeCases].into());
        assert!(merged[0].detail.starts_with("A much longer"));
        assert_eq!(merged[1].line, Some(25));
        assert_eq!(merged[2].severity, Severity::Note);
    }

    /// Contract (#2134): what the new state still has keeps its id, what it no longer has is
    /// resolved, what is new gets a new id.
    #[test]
    fn a_new_review_resolves_what_is_gone_and_keeps_what_stays() {
        let first = reconcile(
            vec![
                candidate(
                    "src/a.rs",
                    12,
                    Severity::Important,
                    "The loop skips the last item",
                ),
                candidate("src/b.rs", 101, Severity::Note, "Unclear variable name"),
            ],
            &[],
            &diff(),
        );
        assert_eq!(first.new.len(), 2);
        assert!(first.resolved.is_empty());
        assert!(first.findings.iter().all(|f| f.inline));
        let ids: Vec<String> = first.findings.iter().map(|f| f.id.clone()).collect();
        // The fix: the loop is gone, the name stays (two lines lower now), one new point.
        let second = reconcile(
            vec![
                candidate("src/b.rs", 102, Severity::Note, "Unclear variable name"),
                candidate(
                    "src/a.rs",
                    20,
                    Severity::Important,
                    "Missing check of the input",
                ),
            ],
            &first.findings,
            &diff(),
        );
        assert_eq!(second.resolved.len(), 1);
        assert_eq!(second.resolved[0].id, ids[0]);
        assert_eq!(second.new.len(), 1);
        assert!(second.findings.iter().any(|f| f.id == ids[1]));
        assert!(!ids.contains(&second.new[0]));
        // A clean state resolves everything.
        let clean = reconcile(Vec::new(), &second.findings, &diff());
        assert!(clean.findings.is_empty());
        assert_eq!(clean.resolved.len(), 2);
    }

    #[test]
    fn a_finding_off_the_diff_goes_in_the_summary_only() {
        let far = reconcile(
            vec![candidate("src/b.rs", 300, Severity::Note, "Far away")],
            &[],
            &diff(),
        );
        assert!(!far.findings[0].inline);
        let close = reconcile(
            vec![candidate("src/b.rs", 104, Severity::Note, "Close by")],
            &[],
            &diff(),
        );
        assert!(close.findings[0].inline);
        assert_eq!(close.findings[0].line, Some(102));
    }

    #[test]
    fn ids_are_stable_and_unique() {
        let a = candidate("src/a.rs", 1, Severity::Note, "Same title");
        let one = new_id(&a, &BTreeSet::new());
        assert_eq!(one, new_id(&a, &BTreeSet::new()));
        let taken: BTreeSet<String> = [one.clone()].into();
        assert_eq!(new_id(&a, &taken), format!("{one}-2"));
    }
}
