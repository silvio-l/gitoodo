//! The triage answer: strict JSON, checked against [`SCHEMA`] before anything acts on it. The
//! model's text is untrusted: unknown fields, wrong values or missing parts make the answer
//! invalid (one retry, then triage gives up). Findings the model is unsure of (a duplicate below
//! high confidence, a dependency outside the open issues) are dropped, not guessed.
//!
//! A question to a person must be one they can decide from the card alone (#1566): concrete, with
//! why it matters, 2 to 4 options with their consequences and a recommendation, or one exactly
//! named value. Anything else (an open "what is missing", a question without options) is never
//! asked: the worker settles it itself, and the issue is ready when nothing else is left.

use serde::Deserialize;
use std::collections::BTreeSet;

/// The shape the model is asked for, shown in the prompt and enforced by [`parse`].
pub const SCHEMA: &str = r#"{
  "type": "bug" | "feature" | "chore" | "docs" | "question" | "report",
  "priority": "p0" | "p1" | "p2" | "p3",
  "priority_reason": "<one sentence>",
  "size": "S" | "M" | "L",
  "ui": true | false,
  "depends_on": [<open issue numbers this one cannot start before; [] unless certain>],
  "duplicate": null | {
    "of": <open issue number>,
    "confidence": "high" | "medium" | "low",
    "summary_new": "<one line: what this issue asks for>",
    "summary_old": "<one line: what the other issue asks for>",
    "overlap": "<one line: what both ask for>",
    "difference": "<one line: what differs, or 'nothing'>"
  },
  "readiness": "ready" | "needs_decision",
  "worker_decides": [<0-4 technical choices the developer makes alone, each as the choice, e.g. "test with the current CLI versions">],
  "questions": [<needs_decision only, 1-3>{
    "question": "<one concrete question ending in ?>",
    "why": "<one sentence: why it matters>",
    "options": [<2-4>{ "label": "<short option>", "then": "<its consequence>" }],
    "recommended": "a" | "b" | "c" | "d",
    "value": null | "<only instead of options, when a free value is truly needed: exactly which, e.g. the staging URL>",
    "device": null | "macos" | "linux" | "windows" <the question is about a check on a real machine of that system>
  }]
}"#;

/// At most this many questions are asked at once.
pub const MAX_QUESTIONS: usize = 3;
/// At most this many worker decisions are written down.
pub const MAX_WORKER_DECISIONS: usize = 4;

/// Longest free text the model may give for one field; longer is cut at a word.
pub const MAX_LINE_CHARS: usize = 240;
/// At most this many dependencies are taken.
pub const MAX_DEPENDENCIES: usize = 5;

/// The issue type.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, serde::Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    Bug,
    Feature,
    Chore,
    Docs,
    Question,
    /// It asks for a result rather than a code change: a benchmark, an audit, a measurement or
    /// a manual test (`brief::is_result_work`).
    Report,
}

impl Kind {
    pub const ALL: [Self; 6] = [
        Self::Bug,
        Self::Feature,
        Self::Chore,
        Self::Docs,
        Self::Question,
        Self::Report,
    ];

    #[must_use]
    pub const fn code(self) -> &'static str {
        match self {
            Self::Bug => "bug",
            Self::Feature => "feature",
            Self::Chore => "chore",
            Self::Docs => "docs",
            Self::Question => "question",
            Self::Report => "report",
        }
    }
}

/// The size of the work.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, serde::Serialize, Deserialize)]
pub enum Size {
    S,
    M,
    L,
}

impl Size {
    #[must_use]
    pub const fn code(self) -> &'static str {
        match self {
            Self::S => "s",
            Self::M => "m",
            Self::L => "l",
        }
    }
}

/// Whether the issue can be worked on as it is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Readiness {
    Ready,
    /// A person has to decide first: 1 to [`MAX_QUESTIONS`] questions that passed [`lint`].
    NeedsDecision {
        questions: Vec<Question>,
    },
}

impl Readiness {
    #[must_use]
    pub const fn code(&self) -> &'static str {
        match self {
            Self::Ready => "ready",
            Self::NeedsDecision { .. } => "needs_decision",
        }
    }
}

/// One option of a question and what follows from it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Choice {
    pub label: String,
    pub then: String,
}

/// A question a person can decide from the card alone.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Ask {
    /// 2 to 4 options and the recommended one's index.
    Choose {
        options: Vec<Choice>,
        recommended: usize,
    },
    /// A free value, named exactly (a URL, an account); no options fit.
    Value(String),
}

/// A checked question: the text (ending in `?`), why it matters and how it is answered.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Question {
    pub text: String,
    pub why: String,
    pub ask: Ask,
    /// The system (`macos`, `linux`, `windows`) of a real machine the question only exists for:
    /// a check there. Where a worker machine runs it, the worker does the check
    /// ([`Verdict::hand_device_checks`]).
    pub device: Option<String>,
}

/// A likely duplicate, only at high confidence and with every line the question needs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Duplicate {
    pub of: u64,
    pub summary_new: String,
    pub summary_old: String,
    pub overlap: String,
    pub difference: String,
}

/// A checked triage answer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Verdict {
    pub kind: Kind,
    /// 0 to 3.
    pub priority: u32,
    pub reason: String,
    pub size: Size,
    /// The work is mainly on a user interface (`area:ui`, #2320).
    pub ui: bool,
    pub depends_on: Vec<u64>,
    pub duplicate: Option<Duplicate>,
    pub readiness: Readiness,
    /// Technical choices the worker makes itself, written into the note; also every question
    /// that was not decidable as asked.
    pub worker_decides: Vec<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Raw {
    #[serde(rename = "type")]
    kind: Kind,
    priority: String,
    priority_reason: String,
    size: Size,
    /// Missing reads as no UI task: an answer of the earlier shape stays valid.
    #[serde(default)]
    ui: bool,
    #[serde(default)]
    depends_on: Vec<u64>,
    #[serde(default)]
    duplicate: Option<RawDuplicate>,
    readiness: String,
    #[serde(default)]
    worker_decides: Vec<String>,
    #[serde(default)]
    questions: Vec<RawQuestion>,
    /// The earlier shape (`needs_info`): read so an old habit is not an invalid answer, and
    /// settled by the worker.
    #[serde(default)]
    missing: Vec<String>,
    /// The earlier shape (`needs_decision` with one question and plain options).
    #[serde(default)]
    decision: Option<RawDecision>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawQuestion {
    question: String,
    #[serde(default)]
    why: String,
    #[serde(default)]
    options: Vec<RawChoice>,
    #[serde(default)]
    recommended: Option<String>,
    #[serde(default)]
    value: Option<String>,
    #[serde(default)]
    device: Option<String>,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum RawChoice {
    Full {
        label: String,
        #[serde(default)]
        then: String,
    },
    Plain(String),
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawDuplicate {
    of: u64,
    confidence: String,
    #[serde(default)]
    summary_new: String,
    #[serde(default)]
    summary_old: String,
    #[serde(default)]
    overlap: String,
    #[serde(default)]
    difference: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawDecision {
    question: String,
    #[serde(default)]
    options: Vec<String>,
}

/// Why an answer was refused; a short code for the log, never the model's text.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum Invalid {
    #[error("no JSON object in the answer")]
    NoJson,
    #[error("the JSON does not match the schema")]
    Schema,
    #[error("priority is not p0-p3")]
    Priority,
    #[error("the priority reason is empty")]
    Reason,
    #[error("readiness is not ready or needs_decision")]
    Readiness,
}

impl Invalid {
    #[must_use]
    pub const fn code(&self) -> &'static str {
        match self {
            Self::NoJson => "no_json",
            Self::Schema => "schema",
            Self::Priority => "priority",
            Self::Reason => "reason",
            Self::Readiness => "readiness",
        }
    }
}

impl Verdict {
    /// Hands every question that only exists for a check on a real machine of one of `systems`
    /// (the systems worker machines run, `machines::systems`) to the worker: a worker there does
    /// the check, so nobody is asked (#1566). Such checks lead the worker's decisions; with no
    /// question left the issue is ready.
    pub fn hand_device_checks(&mut self, systems: &BTreeSet<String>) {
        let Readiness::NeedsDecision { questions } = &mut self.readiness else {
            return;
        };
        let (worker, person): (Vec<Question>, Vec<Question>) = std::mem::take(questions)
            .into_iter()
            .partition(|q| q.device.as_ref().is_some_and(|d| systems.contains(d)));
        let mut decides: Vec<String> = worker.into_iter().map(|q| q.text).collect();
        decides.append(&mut self.worker_decides);
        decides.dedup();
        decides.truncate(MAX_WORKER_DECISIONS);
        self.worker_decides = decides;
        self.readiness = if person.is_empty() {
            Readiness::Ready
        } else {
            Readiness::NeedsDecision { questions: person }
        };
    }
}

/// The JSON object in `text`: the whole text, or the part from the first `{` to the last `}`
/// (a model may wrap it in a code fence or a sentence).
fn json_part(text: &str) -> Option<&str> {
    let start = text.find('{')?;
    let end = text.rfind('}')?;
    (end > start).then(|| &text[start..=end])
}

/// One line of model text as it may be posted: trimmed, whitespace collapsed, no marker can be
/// opened (`<!--`), no one is notified (`@` is followed by a zero-width joiner), no credential
/// passes (the log scrubber), cut at [`MAX_LINE_CHARS`].
#[must_use]
pub fn clean_line(text: &str) -> String {
    let joined = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let safe = crate::logging::redact::scrub(&joined)
        .replace("<!--", "&lt;!--")
        .replace('@', "@\u{2060}");
    if safe.chars().count() <= MAX_LINE_CHARS {
        return safe;
    }
    let head: String = safe.chars().take(MAX_LINE_CHARS - 1).collect();
    let cut = head.rfind(' ').filter(|at| *at > MAX_LINE_CHARS / 2);
    format!(
        "{}…",
        cut.map_or(head.as_str(), |at| &head[..at]).trim_end()
    )
}

/// Checks a model answer for `number` against the schema. `open` are the open issue numbers the
/// prompt listed: dependencies and duplicates must be among them and never the issue itself.
///
/// # Errors
/// [`Invalid`] when the answer breaks the schema.
pub fn parse(text: &str, number: u64, open: &BTreeSet<u64>) -> Result<Verdict, Invalid> {
    let json = json_part(text).ok_or(Invalid::NoJson)?;
    let raw: Raw = serde_json::from_str(json).map_err(|_| Invalid::Schema)?;
    let priority = match raw.priority.trim().to_ascii_lowercase().as_str() {
        "p0" => 0,
        "p1" => 1,
        "p2" => 2,
        "p3" => 3,
        _ => return Err(Invalid::Priority),
    };
    let reason = clean_line(&raw.priority_reason);
    if reason.is_empty() {
        return Err(Invalid::Reason);
    }
    if !matches!(
        raw.readiness.trim(),
        "ready" | "needs_decision" | "needs_info"
    ) {
        return Err(Invalid::Readiness);
    }
    // Only a question that passes the lint is asked; the rest is the worker's to settle.
    let mut worker_decides: Vec<String> = raw
        .worker_decides
        .iter()
        .chain(&raw.missing)
        .map(|d| clean_line(d))
        .filter(|d| !d.is_empty())
        .collect();
    let mut questions = Vec::new();
    let earlier = raw.decision.map(|d| RawQuestion {
        question: d.question,
        why: String::new(),
        options: d.options.into_iter().map(RawChoice::Plain).collect(),
        recommended: None,
        value: None,
        device: None,
    });
    if raw.readiness.trim() != "ready" {
        for question in raw.questions.into_iter().chain(earlier) {
            match lint(&question) {
                Ok(checked) if questions.len() < MAX_QUESTIONS => questions.push(checked),
                Ok(checked) => worker_decides.push(checked.text),
                Err(Some(open)) => worker_decides.push(open),
                Err(None) => {}
            }
        }
    }
    worker_decides.dedup();
    worker_decides.truncate(MAX_WORKER_DECISIONS);
    let readiness = if questions.is_empty() {
        Readiness::Ready
    } else {
        Readiness::NeedsDecision { questions }
    };
    let mut seen = BTreeSet::new();
    let depends_on: Vec<u64> = raw
        .depends_on
        .into_iter()
        .filter(|n| *n != number && open.contains(n) && seen.insert(*n))
        .take(MAX_DEPENDENCIES)
        .collect();
    let duplicate = raw.duplicate.and_then(|d| duplicate(d, number, open));
    Ok(Verdict {
        kind: raw.kind,
        priority,
        reason,
        size: raw.size,
        ui: raw.ui,
        depends_on,
        duplicate,
        readiness,
        worker_decides,
    })
}

/// Questions that ask for "what is missing" or "more information" in one of the forge languages:
/// never asked, whatever their options (#1566).
const OPEN_ASKS: [&str; 24] = [
    "missing",
    "more information",
    "what information",
    "which information",
    "more details",
    "fehlt",
    "fehlen",
    "informationen",
    "mehr details",
    "falta",
    "información",
    "más detalles",
    "ناقص",
    "المعلومات",
    "معلومات",
    "जानकारी",
    "कमी",
    "ब्योरा",
    "缺少",
    "信息",
    "更多细节",
    "anything else",
    "noch etwas",
    "algo más",
];

/// Whether `text` asks only for unnamed information instead of a decision.
fn open_ask(text: &str) -> bool {
    let lower = text.to_lowercase();
    OPEN_ASKS.iter().any(|w| lower.contains(w))
}

/// Checks one question before it may be asked (#1566): a concrete question ending in `?`, why it
/// matters, and 2 to 4 options each with its consequence plus a recommendation, or instead one
/// exactly named value. `Err(Some(text))` hands an undecidable question to the worker,
/// `Err(None)` drops an open "what is missing" for good.
///
/// # Errors
/// As described: the question is not asked.
pub fn lint_parts(
    text: &str,
    why: &str,
    options: &[Choice],
    recommended: Option<&str>,
    value: Option<&str>,
) -> Result<Question, Option<String>> {
    let text = clean_line(text);
    let why = clean_line(why);
    let value = value.map(clean_line).filter(|v| !v.is_empty());
    let question = text.ends_with(['?', '\u{ff1f}', '\u{61f}']);
    let options_ok = (2..=4).contains(&options.len())
        && options
            .iter()
            .all(|o| !o.label.is_empty() && !o.then.is_empty());
    let recommended = recommended
        .map(|r| r.trim().trim_end_matches(')').to_ascii_lowercase())
        .and_then(|r| {
            let mut chars = r.chars();
            match (chars.next(), chars.next()) {
                (Some(key @ 'a'..='d'), None) => Some(key as usize - 'a' as usize),
                _ => None,
            }
        })
        .filter(|at| *at < options.len());
    if text.is_empty() {
        return Err(None);
    }
    let framed = question && !why.is_empty();
    if framed
        && options_ok
        && let Some(recommended) = recommended
    {
        return Ok(Question {
            text,
            why,
            ask: Ask::Choose {
                options: options.to_vec(),
                recommended,
            },
            device: None,
        });
    }
    if framed
        && options.is_empty()
        && let Some(value) = value
    {
        return Ok(Question {
            text,
            why,
            ask: Ask::Value(value),
            device: None,
        });
    }
    if open_ask(&text) {
        return Err(None);
    }
    Err(Some(text))
}

fn lint(raw: &RawQuestion) -> Result<Question, Option<String>> {
    let options: Vec<Choice> = raw
        .options
        .iter()
        .map(|o| match o {
            RawChoice::Full { label, then } => Choice {
                label: clean_line(label),
                then: clean_line(then),
            },
            RawChoice::Plain(label) => Choice {
                label: clean_line(label),
                then: String::new(),
            },
        })
        .filter(|o| !o.label.is_empty())
        .collect();
    let device = raw
        .device
        .as_deref()
        .map(|d| crate::orchestration::dispatch::host::normalize_os(d.trim()))
        .filter(|d| crate::orchestration::dispatch::host::PLATFORMS.contains(&d.as_str()));
    lint_parts(
        &raw.question,
        &raw.why,
        &options,
        raw.recommended.as_deref(),
        raw.value.as_deref(),
    )
    .map(|question| Question { device, ..question })
}

/// A duplicate finding the question can make clear: high confidence, an open issue other than
/// this one, and all four lines present. Anything less is dropped.
fn duplicate(raw: RawDuplicate, number: u64, open: &BTreeSet<u64>) -> Option<Duplicate> {
    if !raw.confidence.trim().eq_ignore_ascii_case("high")
        || raw.of == number
        || !open.contains(&raw.of)
    {
        return None;
    }
    let found = Duplicate {
        of: raw.of,
        summary_new: clean_line(&raw.summary_new),
        summary_old: clean_line(&raw.summary_old),
        overlap: clean_line(&raw.overlap),
        difference: clean_line(&raw.difference),
    };
    let clear = [
        &found.summary_new,
        &found.summary_old,
        &found.overlap,
        &found.difference,
    ]
    .iter()
    .all(|line| !line.is_empty());
    clear.then_some(found)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn open() -> BTreeSet<u64> {
        [3, 7, 12, 40].into_iter().collect()
    }

    const GOOD: &str = r#"{"type":"bug","priority":"p1","priority_reason":"Login fails for every user.","size":"S","depends_on":[7],"duplicate":null,"readiness":"ready","missing":[],"decision":null}"#;

    #[test]
    fn a_valid_answer_is_read() {
        let v = parse(GOOD, 12, &open()).unwrap();
        assert_eq!(v.kind, Kind::Bug);
        assert_eq!(v.priority, 1);
        assert_eq!(v.size, Size::S);
        assert_eq!(v.depends_on, vec![7]);
        assert_eq!(v.readiness, Readiness::Ready);
        assert_eq!(v.reason, "Login fails for every user.");
        assert!(!v.ui, "an answer without ui is no UI task");
    }

    #[test]
    fn the_ui_assessment_is_read() {
        let ui = GOOD.replace(r#""size":"S","#, r#""size":"S","ui":true,"#);
        assert!(parse(&ui, 12, &open()).unwrap().ui);
        let not = GOOD.replace(r#""size":"S","#, r#""size":"S","ui":false,"#);
        assert!(!parse(&not, 12, &open()).unwrap().ui);
        let wrong = GOOD.replace(r#""size":"S","#, r#""size":"S","ui":"maybe","#);
        assert_eq!(parse(&wrong, 12, &open()), Err(Invalid::Schema));
    }

    /// Result work (a benchmark, an audit) is its own type: "report".
    #[test]
    fn a_report_type_is_read() {
        let report = GOOD.replace(r#""type":"bug""#, r#""type":"report""#);
        assert_eq!(parse(&report, 12, &open()).unwrap().kind, Kind::Report);
        assert!(SCHEMA.contains(r#""report""#));
        assert_eq!(Kind::Report.code(), "report");
    }

    #[test]
    fn a_fenced_answer_is_read() {
        let text = format!("Here is the triage:\n```json\n{GOOD}\n```\n");
        assert!(parse(&text, 12, &open()).is_ok());
    }

    #[test]
    fn schema_violations_are_invalid() {
        let cases = [
            ("no json at all", Invalid::NoJson),
            (
                r#"{"type":"epic","priority":"p1","priority_reason":"x","size":"S","readiness":"ready"}"#,
                Invalid::Schema,
            ),
            (
                r#"{"type":"bug","priority":"p1","priority_reason":"x","size":"XL","readiness":"ready"}"#,
                Invalid::Schema,
            ),
            (
                r#"{"type":"bug","priority":"p1","priority_reason":"x","size":"S","readiness":"ready","extra":1}"#,
                Invalid::Schema,
            ),
            (
                r#"{"type":"bug","priority":"p1","size":"S","readiness":"ready"}"#,
                Invalid::Schema,
            ),
            (
                r#"{"type":"bug","priority":"high","priority_reason":"x","size":"S","readiness":"ready"}"#,
                Invalid::Priority,
            ),
            (
                r#"{"type":"bug","priority":"p1","priority_reason":"  ","size":"S","readiness":"ready"}"#,
                Invalid::Reason,
            ),
            (
                r#"{"type":"bug","priority":"p1","priority_reason":"x","size":"S","readiness":"maybe"}"#,
                Invalid::Readiness,
            ),
        ];
        for (text, want) in cases {
            assert_eq!(parse(text, 12, &open()), Err(want), "{text}");
        }
    }

    #[test]
    fn dependencies_outside_the_open_list_or_on_itself_are_dropped() {
        let text = r#"{"type":"feature","priority":"p2","priority_reason":"x","size":"M","depends_on":[12,99,3,3,7],"readiness":"ready"}"#;
        assert_eq!(parse(text, 12, &open()).unwrap().depends_on, vec![3, 7]);
    }

    #[test]
    fn a_duplicate_needs_high_confidence_and_every_line() {
        let with = |confidence: &str, of: u64, difference: &str| {
            format!(
                r#"{{"type":"bug","priority":"p2","priority_reason":"x","size":"S","readiness":"ready","duplicate":{{"of":{of},"confidence":"{confidence}","summary_new":"Crash on save","summary_old":"App crashes when saving","overlap":"Both: crash on save","difference":"{difference}"}}}}"#
            )
        };
        let found = parse(&with("high", 40, "nothing"), 12, &open())
            .unwrap()
            .duplicate
            .unwrap();
        assert_eq!(found.of, 40);
        assert!(
            parse(&with("medium", 40, "nothing"), 12, &open())
                .unwrap()
                .duplicate
                .is_none()
        );
        assert!(
            parse(&with("high", 99, "nothing"), 12, &open())
                .unwrap()
                .duplicate
                .is_none(),
            "not an open issue"
        );
        assert!(
            parse(&with("high", 12, "nothing"), 12, &open())
                .unwrap()
                .duplicate
                .is_none(),
            "itself"
        );
        assert!(
            parse(&with("high", 40, ""), 12, &open())
                .unwrap()
                .duplicate
                .is_none(),
            "a line is missing, so the question could not make it clear"
        );
    }

    /// #1566 as the model answered it: three "missing" items, all technical details a worker
    /// settles itself. They are written down as the worker's decisions and the issue is ready;
    /// nothing is asked.
    #[test]
    fn missing_details_are_the_workers_to_decide() {
        let text = r#"{"type":"feature","priority":"p1","priority_reason":"Updates must not lose work.","size":"L","readiness":"needs_info","missing":["Versions of the two agent CLIs to test with","Which update package to use (install.sh or MSIX)","Transcript format for restoring the screen is not set"]}"#;
        let v = parse(text, 12, &open()).unwrap();
        assert_eq!(v.readiness, Readiness::Ready);
        assert_eq!(v.worker_decides.len(), 3);
        assert!(v.worker_decides[0].starts_with("Versions"));
    }

    #[test]
    fn only_decidable_questions_are_asked() {
        let answer = |questions: &str| {
            format!(
                r#"{{"type":"feature","priority":"p2","priority_reason":"x","size":"M","readiness":"needs_decision","worker_decides":["Use the current CLI versions"],"questions":[{questions}]}}"#
            )
        };
        let good = r#"{"question":"Should the export be public?","why":"Public exports reach every user.","options":[{"label":"Public","then":"everyone sees it"},{"label":"Admins only","then":"users ask an admin"}],"recommended":"b"}"#;
        let open_ask =
            r#"{"question":"What information is still missing?","why":"The worker needs it."}"#;
        let no_options = r#"{"question":"Which CSV separator?","why":"Spreadsheets differ."}"#;
        let no_recommendation = r#"{"question":"Should it be public?","why":"It reaches every user.","options":[{"label":"Yes","then":"all see it"},{"label":"No","then":"only admins"}]}"#;
        let value = r#"{"question":"Which staging server should the test use?","why":"Only you have access.","value":"the staging URL"}"#;
        let v = parse(
            &answer(&[good, open_ask, no_options, no_recommendation, value].join(",")),
            12,
            &open(),
        )
        .unwrap();
        let Readiness::NeedsDecision { questions } = &v.readiness else {
            panic!("{v:?}");
        };
        assert_eq!(questions.len(), 2);
        assert_eq!(
            questions[0].ask,
            Ask::Choose {
                options: vec![
                    Choice {
                        label: "Public".into(),
                        then: "everyone sees it".into()
                    },
                    Choice {
                        label: "Admins only".into(),
                        then: "users ask an admin".into()
                    },
                ],
                recommended: 1
            }
        );
        assert_eq!(questions[1].ask, Ask::Value("the staging URL".into()));
        // The open question is dropped; the undecidable ones go to the worker.
        assert_eq!(
            v.worker_decides,
            [
                "Use the current CLI versions",
                "Which CSV separator?",
                "Should it be public?"
            ]
        );
        // With nothing decidable left the issue is ready.
        let v = parse(&answer(&[open_ask, no_options].join(",")), 12, &open()).unwrap();
        assert_eq!(v.readiness, Readiness::Ready);
        // The earlier shape still reads, under the same rules.
        let earlier = r#"{"type":"feature","priority":"p2","priority_reason":"x","size":"M","readiness":"needs_decision","decision":{"question":"Which export format?","options":["CSV","JSON"]}}"#;
        let v = parse(earlier, 12, &open()).unwrap();
        assert_eq!(v.readiness, Readiness::Ready);
        assert_eq!(v.worker_decides, ["Which export format?"]);
    }

    /// #1566 with a Windows worker machine: the check on a real Windows machine is the worker's,
    /// the product question stays with the person; without such a machine both are asked.
    #[test]
    fn device_checks_go_to_a_worker_with_that_system() {
        let text = r#"{"type":"feature","priority":"p1","priority_reason":"x","size":"L","readiness":"needs_decision","worker_decides":["Use the current CLI versions"],"questions":[{"question":"Should the update be tested on a real Windows machine first?","why":"Only a real machine shows the restart.","options":[{"label":"Yes","then":"the release waits for the test"},{"label":"No","then":"it ships untested there"}],"recommended":"a","device":"Windows"},{"question":"Should the update ask before restarting?","why":"A restart ends running work.","options":[{"label":"Ask","then":"one more click"},{"label":"Restart","then":"work may be cut"}],"recommended":"a"}]}"#;
        let parsed = parse(text, 12, &open()).unwrap();
        let mut v = parsed.clone();
        v.hand_device_checks(&BTreeSet::from(["linux".to_owned()]));
        assert_eq!(v, parsed, "no Windows machine: both are asked");
        v.hand_device_checks(&BTreeSet::from(["windows".to_owned()]));
        let Readiness::NeedsDecision { questions } = &v.readiness else {
            panic!("{v:?}");
        };
        assert_eq!(questions.len(), 1);
        assert_eq!(questions[0].device, None);
        assert_eq!(
            v.worker_decides,
            [
                "Should the update be tested on a real Windows machine first?",
                "Use the current CLI versions"
            ]
        );
        // An unknown system is no device check.
        let odd = parse(&text.replace(r#""Windows""#, r#""plan9""#), 12, &open()).unwrap();
        let mut kept = odd.clone();
        kept.hand_device_checks(&BTreeSet::from(["windows".to_owned()]));
        assert_eq!(kept, odd);
    }

    #[test]
    fn open_asks_are_dropped_in_every_language() {
        for text in [
            "What is the missing information?",
            "Welche Informationen fehlen noch?",
            "¿Cuál es la información que falta?",
            "ما المعلومات الناقصة؟",
            "कौन-सी जानकारी कम है?",
            "缺少哪些信息？",
        ] {
            assert_eq!(
                lint_parts(text, "why", &[], None, None),
                Err(None),
                "{text}"
            );
        }
    }

    #[test]
    fn model_text_cannot_open_markers_or_notify_anyone() {
        let line = clean_line("ask @silvio <!-- gitoodo:answer --> now");
        assert!(!line.contains("<!--"));
        assert!(!line.contains("@silvio"));
        let long = "word ".repeat(200);
        assert!(clean_line(&long).chars().count() <= MAX_LINE_CHARS);
    }
}
