//! Renders a question block in format v2 (`docs/question-format.md`) from a small spec.
//! The result is parsed again with [`parse_questions`], so a block that leaves this module is
//! one the parser, the app and the classifier accept.

use crate::question::{BlockKind, QuestionBlock, QuestionKind, parse_questions};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AskSpec {
    /// Block id, `[A-Za-z0-9._-]{1,64}`, unique per issue. `gitoodo ask` makes one up when it
    /// is missing.
    #[serde(default)]
    pub id: String,
    /// Login of the human to address. `gitoodo ask` addresses a spec without it like the repo's
    /// routing does, else to the issue's author ([`ADDRESSEE_UNSET`]).
    #[serde(default)]
    pub to: String,
    /// Display name in the header; defaults to `to`.
    #[serde(default)]
    pub name: Option<String>,
    /// Up to three plain context lines.
    #[serde(default)]
    pub context: Vec<String>,
    /// `YYYY-MM-DD`.
    #[serde(default)]
    pub deadline: Option<String>,
    pub questions: Vec<AskQuestion>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AskQuestion {
    pub text: String,
    /// `single` (default), `multiple`, `yesno` or `text`.
    #[serde(default = "single")]
    pub kind: String,
    /// Two to four options for `single` and `multiple`.
    #[serde(default)]
    pub options: Vec<AskOption>,
    /// `a`, `a, c` or `yes`/`no`; not allowed for `text`.
    #[serde(default)]
    pub recommendation: Option<String>,
}

fn single() -> String {
    "single".to_owned()
}

/// The header login of a block whose spec named no addressee: never a forge login (no forge
/// lets a login start with `-`), and replaced before the block is posted (`gitoodo ask`).
pub const ADDRESSEE_UNSET: &str = "-to-";

/// The smallest spec `gitoodo ask` accepts as it is, one line of JSON. The worker prompt, the
/// help of `gitoodo ask` and every refusal show it, so a worker never has to guess the shape
/// (a test renders it).
pub const ASK_EXAMPLE: &str = r#"{"context":["The import drops rows with an empty date; 312 rows are affected.","Skipping loses data, a default date skews reports."],"questions":[{"text":"What should the import do with rows without a date?","options":[{"label":"Skip them","consequence":"312 rows are missing"},{"label":"Use the import day","consequence":"date reports shift"}],"recommendation":"a"}]}"#;

/// The fields of a spec, for the help of `gitoodo ask` and its refusals.
pub const ASK_FIELDS: &str = "Fields: `context` (1-3 lines: the situation, what is at stake, why you cannot decide), \
     `questions` (1-4 objects: `text` ending in `?`, `kind` = single (default) | multiple | yesno | text, \
     `options` (2-4 objects `{\"label\",\"consequence\"}` for single and multiple), `recommendation` \
     (`a`, `a, c`, `yes` or `no`; none for text)); optional `id` (new for every question), `to` \
     (leave it out: the repository decides who is asked, a guessed login is replaced), `name`, \
     `deadline` (YYYY-MM-DD). No other fields.";

/// The worker prompt's rule for questions: when to ask, how the spec looks and an example to
/// copy, so a worker that never read the skill writes a spec `gitoodo ask` takes.
#[must_use]
pub fn ask_rule() -> String {
    format!(
        "When you need a human decision, run `gitoodo ask` instead of guessing. It reads one JSON \
         object on stdin (`gitoodo ask <<'JSON' … JSON`): `context` lines and a `questions` list; \
         `gitoodo ask --help` lists every field. Every accepted spec \
         is posted for real and parks you: never try the command out with a test question, check \
         a spec with `gitoodo ask --check` instead. Example: {ASK_EXAMPLE}"
    )
}

/// What a refused spec gets after its reason: the fields and the minimal example.
#[must_use]
pub fn ask_help_suffix() -> String {
    format!("\n{ASK_FIELDS}\nMinimal valid spec (JSON on stdin):\n{ASK_EXAMPLE}")
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AskOption {
    pub label: String,
    #[serde(default)]
    pub consequence: Option<String>,
}

/// Renders the block; the `worker` kind is fixed because only workers ask. The header's answer
/// hint follows the language the worker wrote the question in (the brief names the language on
/// the forge, #980); a text whose language is unclear gets the English hint.
///
/// # Errors
/// The spec breaks the format (too many questions, wrong option count, bad id, ...).
pub fn render(spec: &AskSpec) -> Result<String, String> {
    render_in(spec, BlockKind::Worker, written_in(spec))
}

/// The language of the spec's human-read text, English when unclear.
fn written_in(spec: &AskSpec) -> crate::forge_language::Locale {
    let mut text = spec.context.join("\n");
    for question in &spec.questions {
        text.push('\n');
        text.push_str(&question.text);
        for option in &question.options {
            text.push('\n');
            text.push_str(&option.label);
            if let Some(consequence) = &option.consequence {
                text.push(' ');
                text.push_str(consequence);
            }
        }
    }
    crate::forge_language::detect(&text).unwrap_or(crate::forge_language::Locale::En)
}

/// Words of an open "what is missing" question in the forge languages (#1566): such a question
/// leaves the human guessing what to answer, so `gitoodo ask` refuses it as free text.
const OPEN_ASKS: [&str; 14] = [
    "what is missing",
    "what else",
    "more information",
    "which information",
    "what information",
    "fehlt noch",
    "welche informationen",
    "weitere informationen",
    "información falta",
    "qué falta",
    "المعلومات الناقصة",
    "कौन-सी जानकारी",
    "缺少哪些",
    "还缺",
];

fn open_ask(text: &str) -> bool {
    let lower = text.to_lowercase();
    OPEN_ASKS.iter().any(|w| lower.contains(w))
}

/// Shortest context the human can decide from: about one sentence.
const MIN_CONTEXT_CHARS: usize = 40;

/// Longest question text: one question in one sentence. Real questions of workers take about 70
/// characters, nine in ten fewer than 115; the longer ones bundled several decisions, an
/// alternative with its own instructions, or a task for the person in one free-text question.
const MAX_QUESTION_CHARS: usize = 200;

/// What `gitoodo ask` asks of a worker's question beyond the format (#949): the human decides
/// from the card alone, so the block says what is going on, every item is a real question and
/// every option names what follows from it. All problems at once, so one rewrite fixes them.
///
/// # Errors
/// The problems, each naming the field to fix.
pub fn check_self_explaining(spec: &AskSpec) -> Result<(), String> {
    let mut problems = Vec::new();
    let context: usize = spec
        .context
        .iter()
        .map(|line| one_line(line).chars().count())
        .sum();
    if context < MIN_CONTEXT_CHARS {
        problems.push(
            "context missing: add 1-3 lines in `context` that say what the situation is, what is at \
             stake and why you cannot decide it yourself, so the human can answer without opening \
             the issue"
                .to_owned(),
        );
    }
    for (index, question) in spec.questions.iter().enumerate() {
        let number = index + 1;
        if !one_line(&question.text).ends_with(['?', '\u{ff1f}', '\u{61f}']) {
            problems.push(format!(
                "question {number} is no question: end its `text` with \"?\" and ask exactly what \
                 the human decides (the kind suffix such as \"(yes/no)\" is added for you)"
            ));
        }
        let length = one_line(&question.text).chars().count();
        if length > MAX_QUESTION_CHARS {
            problems.push(format!(
                "question {number} is too long ({length} characters, at most \
                 {MAX_QUESTION_CHARS}): ask exactly one thing in one sentence; put the background \
                 into `context`, ask separate decisions as separate questions, offer alternatives \
                 as options of a choice question, and never hand the person a step Gitoodo can do \
                 itself"
            ));
        }
        if question.kind == "text" && open_ask(&question.text) {
            problems.push(format!(
                "question {number} asks what is missing: decide technical details yourself and \
                 ask only for a decision, with 2-4 options and a recommendation; a free-text \
                 question names exactly the value it needs (e.g. the staging URL)"
            ));
        }
        if matches!(question.kind.as_str(), "single" | "multiple")
            && question
                .recommendation
                .as_deref()
                .is_none_or(|r| r.trim().is_empty())
        {
            problems.push(format!(
                "question {number} has no recommendation: set `recommendation` to the option you \
                 would pick"
            ));
        }
        if matches!(question.kind.as_str(), "single" | "multiple") {
            for (key, option) in ('a'..='d').zip(&question.options) {
                if option
                    .consequence
                    .as_deref()
                    .is_none_or(|c| c.trim().is_empty())
                {
                    problems.push(format!(
                        "question {number} option {key} has no consequence: say in `consequence` \
                         what happens when the human picks it"
                    ));
                }
            }
        }
    }
    if problems.is_empty() {
        Ok(())
    } else {
        Err(problems.join("; "))
    }
}

/// Like [`render`] for any block kind; the classifier asks `approval` and `clarification`.
///
/// # Errors
/// The spec breaks the format.
pub fn render_kind(spec: &AskSpec, kind: BlockKind) -> Result<String, String> {
    render_in(spec, kind, crate::forge_language::Locale::En)
}

/// The free answer hint after the header's bold name, in the language on the forge (#980). The
/// example answer uses the yes word of that language, which every reader understands
/// (`docs/question-format.md`, "Answer comment").
#[must_use]
pub const fn answer_hint(locale: crate::forge_language::Locale) -> &'static str {
    use crate::forge_language::Locale;
    match locale {
        Locale::En => "(answer like `1a` or `2 yes`)",
        Locale::De => "(Antwort z. B. `1a` oder `2 ja`)",
        Locale::Es => "(responde p. ej. `1a` o `2 sí`)",
        Locale::Ar => "(أجب مثلًا `1a` أو `2 نعم`)",
        Locale::Hi => "(जवाब जैसे `1a` या `2 हाँ`)",
        Locale::ZhHans => "(回答示例：`1a` 或 `2 是`)",
    }
}

/// [`render_kind`] with the header's answer hint in `locale`. Only that hint changes: the
/// markers, `kind`, `Deadline:`, the kind suffixes and `Recommendation:` stay English, as the
/// format requires; the caller writes the context, questions and options in `locale`.
///
/// # Errors
/// As [`render_kind`].
pub fn render_in(
    spec: &AskSpec,
    kind: BlockKind,
    locale: crate::forge_language::Locale,
) -> Result<String, String> {
    if spec.context.len() > 3 {
        return Err("at most 3 context lines are allowed".into());
    }
    if spec
        .questions
        .iter()
        .any(|q| q.kind == "text" && q.recommendation.is_some())
    {
        return Err("a text question cannot carry a recommendation".into());
    }
    // Without an addressee the header holds a placeholder that is replaced before posting.
    let to = match spec.to.trim().trim_start_matches('@') {
        "" => ADDRESSEE_UNSET,
        login => login,
    };
    let mut out = format!(
        "<!-- gitoodo:questions v2 id=\"{}\" kind=\"{}\" -->\n@{to} **{}** {}\n",
        spec.id,
        kind.as_str(),
        spec.name
            .as_deref()
            .filter(|n| !n.trim().is_empty())
            .unwrap_or(to),
        answer_hint(locale)
    );
    for line in &spec.context {
        out.push_str(&one_line(line));
        out.push('\n');
    }
    if let Some(deadline) = &spec.deadline {
        out.push_str(&format!("Deadline: {deadline}\n"));
    }
    for (index, question) in spec.questions.iter().enumerate() {
        let suffix = match question.kind.as_str() {
            "single" => "",
            "multiple" => " (multiple)",
            "yesno" => " (yes/no)",
            "text" => " (text)",
            other => return Err(format!("unknown question kind {other}")),
        };
        out.push_str(&format!(
            "{}. {}{suffix}\n",
            index + 1,
            one_line(&question.text)
        ));
        for (key, option) in ('a'..='d').zip(&question.options) {
            out.push_str(&format!("   {key}) {}", one_line(&option.label)));
            if let Some(consequence) = &option.consequence {
                out.push_str(&format!(" \u{2013} {}", one_line(consequence)));
            }
            out.push('\n');
        }
        if let Some(rec) = &question.recommendation {
            out.push_str(&format!("   Recommendation: {}\n", one_line(rec)));
        }
    }
    out.push_str("<!-- /gitoodo:questions -->\n");
    check(spec, &out)?;
    Ok(out)
}

/// The spec that asks `block` again under the new `id`, addressed to `to` (#704): same context,
/// deadline, questions, options and recommendations.
#[must_use]
pub fn spec_of(block: &QuestionBlock, id: &str, to: &str) -> AskSpec {
    AskSpec {
        id: id.to_owned(),
        to: to.to_owned(),
        name: None,
        context: block.context.iter().take(3).cloned().collect(),
        deadline: block.deadline.clone(),
        questions: block
            .questions
            .iter()
            .map(|q| AskQuestion {
                text: q.text.clone(),
                kind: match q.kind {
                    QuestionKind::Single => "single",
                    QuestionKind::Multiple => "multiple",
                    QuestionKind::Yesno => "yesno",
                    QuestionKind::Text => "text",
                }
                .to_owned(),
                options: q
                    .options
                    .iter()
                    .flatten()
                    .map(|o| AskOption {
                        label: o.label.clone(),
                        consequence: o.consequence.clone(),
                    })
                    .collect(),
                recommendation: (q.kind != QuestionKind::Text && !q.recommended.is_empty())
                    .then(|| q.recommended.join(", ")),
            })
            .collect(),
    }
}

/// `block` (rendered by [`render`]) addressed to `to` instead: the header names the new login,
/// everything else stays. Question routing (#704) uses it after the worker chose an addressee.
///
/// # Errors
/// `block` is no single valid block or `to` is no login.
pub fn readdress(block: &str, to: &str) -> Result<String, String> {
    let to = to.trim().trim_start_matches('@');
    if to.is_empty()
        || to
            .chars()
            .any(|c| c.is_whitespace() || c.is_control() || c == '*')
    {
        return Err("invalid login".into());
    }
    let [parsed] = parse_questions(block).try_into().map_err(|_: Vec<_>| {
        "the question does not follow format v2 (see docs/question-format.md)".to_owned()
    })?;
    if parsed
        .mention
        .as_deref()
        .is_some_and(|m| m.eq_ignore_ascii_case(to))
    {
        return Ok(block.to_owned());
    }
    let spec = spec_of(&parsed, &parsed.id, to);
    // A worker's card keeps the answer hint in the language it was written in.
    let locale = if parsed.kind == BlockKind::Worker {
        written_in(&spec)
    } else {
        crate::forge_language::Locale::En
    };
    render_in(&spec, parsed.kind, locale)
}

/// `block` (a single worker card) with its answer hint in `locale` (#1403): the language Gitoodo
/// writes in on the issue, not the one a worker happened to start its spec in. Other cards and
/// cards without an addressee stay as they are.
///
/// # Errors
/// `block` is no single valid block.
pub fn in_language(block: &str, locale: crate::forge_language::Locale) -> Result<String, String> {
    let [parsed] = parse_questions(block).try_into().map_err(|_: Vec<_>| {
        "the question does not follow format v2 (see docs/question-format.md)".to_owned()
    })?;
    let Some(to) = parsed
        .mention
        .clone()
        .filter(|_| parsed.kind == BlockKind::Worker)
    else {
        return Ok(block.to_owned());
    };
    let spec = spec_of(&parsed, &parsed.id, &to);
    render_in(&spec, parsed.kind, locale)
}

fn one_line(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn check(spec: &AskSpec, rendered: &str) -> Result<(), String> {
    let blocks = parse_questions(rendered);
    let [block] = blocks.as_slice() else {
        return Err("the question does not follow format v2 (see docs/question-format.md)".into());
    };
    if block.id != spec.id
        || block.questions.len() != spec.questions.len()
        || block.questions.iter().zip(&spec.questions).any(|(q, s)| {
            let want = match s.kind.as_str() {
                "multiple" => QuestionKind::Multiple,
                "yesno" => QuestionKind::Yesno,
                "text" => QuestionKind::Text,
                _ => QuestionKind::Single,
            };
            q.kind != want || q.options.as_ref().map_or(0, Vec::len) != s.options.len()
        })
    {
        return Err("the question does not follow format v2 (see docs/question-format.md)".into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn spec() -> AskSpec {
        serde_json::from_str(
            r#"{"id":"db.choice","to":"silvio","name":"Silvio","context":["Two stores fit."],
            "deadline":"2026-11-20","questions":[
              {"text":"Which store?","options":[{"label":"SQLite","consequence":"no server"},{"label":"Postgres"}],"recommendation":"a"},
              {"text":"Ship today?","kind":"yesno","recommendation":"yes"},
              {"text":"Name it","kind":"text"}]}"#,
        )
        .unwrap()
    }

    /// #949: the card alone must be enough to decide.
    #[test]
    fn a_worker_question_explains_itself() {
        let mut good = spec();
        good.context = vec!["The list takes 9 s with 5,000 issues; both stores fix it.".into()];
        good.questions[0].options[1].consequence = Some("needs a server".into());
        good.questions[2].text = "What should the store be called?".into();
        assert_eq!(check_self_explaining(&good), Ok(()));

        let mut bad = good.clone();
        bad.context = vec!["Two stores fit.".into()];
        bad.questions[1].text = "Ship today".into();
        bad.questions[0].options[0].consequence = Some("  ".into());
        let err = check_self_explaining(&bad).unwrap_err();
        assert!(err.contains("context missing"), "{err}");
        assert!(err.contains("question 2 is no question"), "{err}");
        assert!(
            err.contains("question 1 option a has no consequence"),
            "{err}"
        );
        assert!(!err.contains("question 3"), "{err}");

        // Full-width and Arabic question marks count; a text question needs no options.
        bad = good.clone();
        bad.questions[1].text = "今天发布？".into();
        bad.questions[2].text = "ما الاسم؟".into();
        assert_eq!(check_self_explaining(&bad), Ok(()));
    }

    /// A question that bundles a task for the person, an alternative and the value it wants is
    /// refused as too long; one plain question of the same length limit passes.
    #[test]
    fn a_question_asks_one_thing_in_one_sentence() {
        let mut good = spec();
        good.context = vec!["The list takes 9 s with 5,000 issues; both stores fix it.".into()];
        good.questions[0].options[1].consequence = Some("needs a server".into());
        good.questions[2].text = format!("{}?", "x".repeat(MAX_QUESTION_CHARS - 1));
        assert_eq!(check_self_explaining(&good), Ok(()));

        good.questions[2].text = "Please create follow-up issue 1 from `internal-notes` \
            (or let the main host create it) and name its number, e.g. #61. Otherwise: should #26 \
            go ahead without the platform rules, then write \"no wait\". What is the follow-up's number?"
            .into();
        let err = check_self_explaining(&good).unwrap_err();
        assert!(err.contains("question 3 is too long"), "{err}");
        assert!(!err.contains("question 1"), "{err}");
    }

    /// #1566: an open "what is missing" is refused, and so is a choice without a recommendation.
    #[test]
    fn an_open_ask_or_a_choice_without_recommendation_is_refused() {
        let mut good = spec();
        good.context = vec!["The list takes 9 s with 5,000 issues; both stores fix it.".into()];
        good.questions[0].options[1].consequence = Some("needs a server".into());
        good.questions[2].text = "Welche Informationen fehlen noch?".into();
        good.questions[0].recommendation = None;
        let err = check_self_explaining(&good).unwrap_err();
        assert!(err.contains("question 3 asks what is missing"), "{err}");
        assert!(err.contains("question 1 has no recommendation"), "{err}");
    }

    /// The example every worker sees renders as it is and explains itself (#949).
    #[test]
    fn the_ask_example_is_a_valid_spec() {
        let spec: AskSpec = serde_json::from_str(ASK_EXAMPLE).expect("the example parses");
        assert_eq!(check_self_explaining(&spec), Ok(()));
        let mut named = spec.clone();
        named.id = "x".into();
        let block = render(&named).expect("renders");
        assert_eq!(
            parse_questions(&block)[0].mention.as_deref(),
            Some(ADDRESSEE_UNSET)
        );
        assert!(ask_rule().contains(ASK_EXAMPLE));
        assert!(ask_help_suffix().contains(ASK_EXAMPLE));
        // The placeholder is no login a forge hands out.
        assert!(ADDRESSEE_UNSET.starts_with('-'));
    }

    #[test]
    fn renders_a_block_the_parser_reads_back() {
        let text = render(&spec()).unwrap();
        assert!(text.starts_with(
            "<!-- gitoodo:questions v2 id=\"db.choice\" kind=\"worker\" -->\n@silvio **Silvio**"
        ));
        let blocks = parse_questions(&text);
        assert_eq!(blocks.len(), 1);
        let block = &blocks[0];
        assert_eq!(block.kind, BlockKind::Worker);
        assert_eq!(block.deadline.as_deref(), Some("2026-11-20"));
        assert_eq!(block.questions.len(), 3);
        assert_eq!(block.questions[0].recommended, ["a"]);
        let options = block.questions[0].options.as_ref().unwrap();
        assert_eq!(options[0].consequence.as_deref(), Some("no server"));
        assert_eq!(block.questions[1].kind, QuestionKind::Yesno);
        assert_eq!(block.questions[2].kind, QuestionKind::Text);
    }

    #[test]
    fn a_block_asked_again_keeps_every_question_option_and_recommendation() {
        let text = render(&spec()).unwrap();
        let block = parse_questions(&text).remove(0);
        let again = render(&spec_of(&block, "db.choice-f1", "maik")).unwrap();
        let copy = parse_questions(&again).remove(0);
        assert_eq!(copy.id, "db.choice-f1");
        assert_eq!(copy.mention.as_deref(), Some("maik"));
        assert_eq!(copy.questions, block.questions);
        assert_eq!(copy.context, block.context);
        assert_eq!(copy.deadline, block.deadline);
    }

    #[test]
    fn readdressing_changes_only_the_header() {
        let text = render(&spec()).unwrap();
        let routed = readdress(&text, "@maik").unwrap();
        let block = parse_questions(&routed).remove(0);
        assert_eq!(block.mention.as_deref(), Some("maik"));
        assert_eq!(block.id, "db.choice");
        assert_eq!(block.questions, parse_questions(&text)[0].questions);
        assert_eq!(readdress(&text, "silvio").unwrap(), text);
        assert!(readdress(&text, "two words").is_err());
        assert!(readdress("no block", "maik").is_err());
    }

    /// A German worker question routed to another person keeps its German answer hint (#1511).
    #[test]
    fn readdressing_keeps_the_language_of_the_answer_hint() {
        let spec = AskSpec {
            id: "ablage".into(),
            to: String::new(),
            name: None,
            context: vec!["Der Prototyp soll im Projekt bleiben und nicht verloren gehen.".into()],
            deadline: None,
            questions: vec![AskQuestion {
                text: "Wohin soll der Prototyp, damit er im Repository bleibt?".into(),
                kind: "yesno".into(),
                options: Vec::new(),
                recommendation: None,
            }],
        };
        let text = render(&spec).unwrap();
        let routed = readdress(&text, "silvio").unwrap();
        assert!(
            routed.contains(answer_hint(crate::forge_language::Locale::De)),
            "{routed}"
        );
        assert!(routed.contains("@silvio **silvio**"), "{routed}");
    }

    /// The answer hint follows the forge's language whatever language the worker or the resolver
    /// started its spec in (#1535), and the block still reads the same after the round trip: the
    /// machine-read parts (`Recommendation:`, the kind suffixes) stay as the format fixes them.
    #[test]
    fn the_answer_hint_follows_the_forge_language_and_parses_again() {
        use crate::forge_language::Locale;
        let english = render(&spec()).unwrap();
        assert!(english.contains(answer_hint(Locale::En)), "{english}");
        let mut german_spec = spec();
        german_spec.context =
            vec!["Zwei Speicher kommen in Frage, beide lösen das Problem.".into()];
        german_spec.questions[0].text = "Welcher Speicher soll es werden?".into();
        let german = render(&german_spec).unwrap();
        assert!(german.contains(answer_hint(Locale::De)), "{german}");
        for (block, locale, other) in [
            (&english, Locale::De, Locale::En),
            (&german, Locale::En, Locale::De),
            (&english, Locale::En, Locale::De),
        ] {
            let out = in_language(block, locale).unwrap();
            assert!(out.contains(answer_hint(locale)), "{out}");
            assert!(!out.contains(answer_hint(other)), "{out}");
            assert!(out.contains("   Recommendation: a\n"), "{out}");
            assert!(out.contains("(yes/no)"), "{out}");
            let [before] = parse_questions(block).try_into().unwrap();
            let [after] = parse_questions(&out).try_into().unwrap();
            assert_eq!(after.id, before.id);
            assert_eq!(after.kind, BlockKind::Worker);
            assert_eq!(after.mention, before.mention);
            assert_eq!(after.context, before.context);
            assert_eq!(after.questions, before.questions);
        }
    }

    #[test]
    fn rejects_what_the_format_forbids() {
        let mut s = spec();
        s.id = "bad id!".into();
        assert!(render(&s).is_err());
        let mut s = spec();
        s.questions[0].options.truncate(1);
        assert!(render(&s).is_err());
        let mut s = spec();
        s.questions[1].kind = "maybe".into();
        assert!(render(&s).is_err());
        let mut s = spec();
        s.questions[2].recommendation = Some("x".into());
        assert!(render(&s).is_err());
        let mut s = spec();
        s.context = vec!["a".into(), "b".into(), "c".into(), "d".into()];
        assert!(render(&s).is_err());
    }
}
