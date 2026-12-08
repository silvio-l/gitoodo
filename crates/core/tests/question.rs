use gitoodo_core::answer::{Answer, marker_answer_id, parse_plain_answer};
use gitoodo_core::question::{BlockKind, Origin, parse_questions};

const SPEC: &str = include_str!("../../../docs/question-format.md");
const SKILL: &str = include_str!("../../../skill/gitoodo-questions/SKILL.md");

#[expect(
    clippy::expect_used,
    reason = "test helper; a broken fixture should fail loudly"
)]
fn examples<'a>(document: &'a str, kind: &str) -> Vec<&'a str> {
    let opening = format!("```text {kind}\n");
    document
        .split(&opening)
        .skip(1)
        .map(|section| section.split_once("\n```").expect("closed example fence").0)
        .collect()
}

#[test]
fn question_document_matches_shared_typescript_results() {
    let expected: serde_json::Value = serde_json::from_str(include_str!(
        "../../../tests/question-examples.expected.json"
    ))
    .unwrap();
    let examples = examples(SPEC, "example");
    assert!(examples.len() >= 3);
    let actual: Vec<_> = examples.into_iter().map(parse_questions).collect();
    assert_eq!(serde_json::to_value(actual).unwrap(), expected);
}

#[test]
fn question_document_and_skill_examples_stay_parseable() {
    for document in [SPEC, SKILL] {
        let valid = examples(document, "example");
        assert!(!valid.is_empty());
        for body in valid {
            assert_eq!(parse_questions(body).len(), 1, "{body}");
        }
        for body in examples(document, "invalid") {
            assert!(parse_questions(body).is_empty(), "{body}");
        }
    }
    assert!(examples(SPEC, "invalid").len() >= 3);
}

fn wrap(id: &str, inner: &str) -> String {
    format!(
        "<!-- gitoodo:questions v2 id=\"{id}\" kind=\"worker\" -->\n{inner}\n<!-- /gitoodo:questions -->"
    )
}

#[test]
fn question_rejects_malformed_cards_without_hiding_later_cards() {
    let good = wrap("good", "1. Good? (yes/no)");
    for inner in [
        "",
        "Just context",
        "1. One?\na) Only",
        "1. Five?\na) A\nb) B\nc) C\nd) D\ne) E",
        "1. Gap?\na) A\nc) C",
        "1. Empty?\na) \nb) B",
        "1. Unknown?\na) A\nb) B\nRecommendation: c",
        "1. Duplicate? (multiple)\na) A\nb) B\nRecommendation: a,a",
        "1. Options? (yes/no)\na) A\nb) B",
        "1. Wrong? (yes/no)\nRecommendation: a",
        "1. Text? (text)\na) A",
        "999999999999999999999999999999. A? (text)",
    ] {
        let bad = wrap("bad", inner);
        assert!(parse_questions(&bad).is_empty(), "{inner}");
        assert_eq!(
            parse_questions(&format!("{bad}\n{good}")),
            parse_questions(&good)
        );
    }
}

#[test]
fn question_marked_blocks_with_slips_are_read_tolerantly() {
    // (inner text, number of questions, number of context lines)
    for (inner, questions, context) in [
        ("1. Missing options?", 1, 0),
        ("1. Several?\na) A\nb) B\nRecommendation: a,b", 1, 0),
        (
            "1. Twice?\na) A\nb) B\nRecommendation: a\nRecommendation: b",
            1,
            0,
        ),
        ("1. Stray? (yes/no)\nextra", 1, 0),
        ("1. A? (text)\n3. B? (text)", 1, 0),
        (
            "1. A? (text)\n2. B? (text)\n3. C? (text)\n4. D? (text)\n5. E? (text)",
            5,
            0,
        ),
        ("a\nb\nc\nd\n1. A? (text)", 1, 3),
        (
            "Deadline: 2026-01-01\nDeadline: 2026-01-02\n1. A? (text)",
            1,
            0,
        ),
    ] {
        let blocks = parse_questions(&wrap("slip", inner));
        assert_eq!(blocks.len(), 1, "{inner}");
        assert_eq!(blocks[0].origin, Origin::Tolerant, "{inner}");
        assert_eq!(blocks[0].questions.len(), questions, "{inner}");
        assert_eq!(blocks[0].context.len(), context, "{inner}");
    }
    let six = "1. A? (text)\n2. B? (text)\n3. C? (text)\n4. D? (text)\n5. E? (text)\n6. F? (text)";
    assert!(
        parse_questions(&wrap("six", six))
            .iter()
            .all(|b| b.questions.len() <= 5)
    );
}

#[test]
fn question_markers_fences_and_duplicate_ids() {
    let good = wrap("good", "1. Good? (yes/no)");
    for body in [
        "Plain comment".into(),
        good.replace("v2", "v1"),
        good.replace("v2", "v3"),
        good.replace("v2", "v+2"),
        good.replace(" kind=\"worker\"", ""),
        good.replace("worker", "other"),
        good.replace("id=\"good\"", ""),
        good.replace("good\"", "bad id\""),
        good.replace("good\"", &format!("{}\"", "a".repeat(65))),
        good.replace("<!-- /gitoodo:questions -->", ""),
        format!("```text\n{good}\n```"),
        format!("   ~~~~text\n{good}\n   ~~~~~"),
    ] {
        assert!(parse_questions(&body).is_empty(), "{body}");
    }
    for body in [
        format!("intro\n{good}\noutro"),
        good.replace('\n', "\r\n"),
        good.replace('\n', "\r"),
        format!("{good}\n{}", wrap("good", "1. Duplicate? (text)")),
        format!("<!-- gitoodo:questions v2 id=\"broken\" kind=\"worker\" -->\n{good}"),
        format!("<!-- broken\n{good}"),
        format!("````\n{good}\n```\n````\n{good}"),
    ] {
        assert_eq!(parse_questions(&body), parse_questions(&good), "{body}");
    }
    let blocks = parse_questions(&format!("{good}\n{}", wrap("second", "1. Name? (text)")));
    assert_eq!(
        blocks.iter().map(|b| b.id.as_str()).collect::<Vec<_>>(),
        ["good", "second"]
    );
}

#[test]
fn question_optional_fields_unicode_and_recommendation_normalization() {
    let body = wrap(
        "unicode",
        "@maik **Maik**\nContext\nDeadline: 2026-11-20\n1. Größe? (multiple)\na) Äpfel - süß\nb) Öl\nc) C\nd) D\nRecommendation: D, A – reason\n2. Yes? (yes/no)\nRecommendation: YES\n3. Name? (text)",
    );
    let blocks = parse_questions(&body);
    let block = &blocks[0];
    assert_eq!(block.mention.as_deref(), Some("maik"));
    assert_eq!(block.context, ["Context"]);
    assert_eq!(block.deadline.as_deref(), Some("2026-11-20"));
    assert_eq!(block.questions[0].recommended, ["d", "a"]);
    assert_eq!(block.questions[1].recommended, ["yes"]);
    assert_eq!(block.kind, BlockKind::Worker);
    let options = block.questions[0].options.as_ref().unwrap();
    assert_eq!(options[0].label, "Äpfel");
    assert_eq!(options[0].consequence.as_deref(), Some("süß"));
}

fn render_answers(answers: Vec<Answer>) -> serde_json::Value {
    answers
        .into_iter()
        .map(|answer| match answer {
            Answer::Choice { number, keys } => {
                serde_json::json!({ "number": number, "choice": keys.concat() })
            }
            Answer::Yesno { number, yes } => {
                serde_json::json!({ "number": number, "yesno": if yes { "yes" } else { "no" } })
            }
            Answer::Text { number, text } => serde_json::json!({ "number": number, "text": text }),
            Answer::Explain { number, note } => {
                serde_json::json!({ "number": number, "explain": note.unwrap_or_default() })
            }
            Answer::Other { number, text } => {
                serde_json::json!({ "number": number, "other": text })
            }
        })
        .collect()
}

#[test]
fn question_plain_replies_match_shared_typescript_results() {
    let blocks: Vec<_> = examples(SPEC, "example")
        .into_iter()
        .flat_map(parse_questions)
        .collect();
    let cases: Vec<serde_json::Value> = serde_json::from_str(include_str!(
        "../../../tests/question-replies.expected.json"
    ))
    .unwrap();
    assert!(cases.len() >= 20);
    for case in cases {
        let id = case["id"].as_str().unwrap();
        let reply = case["reply"].as_str().unwrap();
        let block = blocks.iter().find(|b| b.id == id).unwrap();
        let actual =
            parse_plain_answer(reply, block).map_or(serde_json::Value::Null, render_answers);
        assert_eq!(actual, case["entries"], "{id}: {reply:?}");
    }
}

#[test]
fn question_marker_answers_report_their_block_id() {
    assert_eq!(
        marker_answer_id("<!-- gitoodo:answer v2 id=\"x\" -->\n1b 2 yes").as_deref(),
        Some("x")
    );
    for comment in [
        "1b",
        "<!-- gitoodo:answer v1 id=\"x\" -->\n1b",
        "<!-- gitoodo:answer v2 id=\"x\" -->\n1 b",
        "```\n<!-- gitoodo:answer v2 id=\"x\" -->\n1b\n```",
    ] {
        assert_eq!(marker_answer_id(comment), None, "{comment:?}");
    }
}

#[test]
fn question_tolerant_and_unmarked_ids_are_stable_and_valid() {
    let unmarked = "1. Which one?\n   a) X\n   b) Y\n   Recommendation: a\n";
    let first = parse_questions(unmarked);
    assert_eq!(first.len(), 1);
    assert_eq!(first[0].origin, Origin::Unmarked);
    assert_eq!(
        first[0].id,
        parse_questions(&format!("Hi\n\n{unmarked}\nBye"))[0].id
    );
    assert_eq!(
        first[0].id,
        parse_questions("1)  WHICH  one?\n  A. x\n  B. y")[0].id
    );
    assert!(first[0].id.len() <= 64);
    assert!(
        first[0]
            .id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "._-".contains(c))
    );
    for text in [
        "1. A?\n2. B?",
        "1. Plain item\n2. Another",
        "> 1. A?\n>    a) x\n>    b) y",
        "Options a) keep b) drop c) wait?",
    ] {
        assert!(parse_questions(text).is_empty(), "{text:?}");
    }
    // A broken marked block never turns into an unmarked card.
    let broken = "<!-- gitoodo:questions v1 id=\"z\" -->\n1. A?\n   a) x\n   b) y\n<!-- /gitoodo:questions -->";
    assert!(parse_questions(broken).is_empty());
}

#[test]
fn instruction_example_matches_the_hand_back_comment() {
    use gitoodo_core::human_task::{Finish, TaskComment};
    let found = examples(SPEC, "instruction");
    assert_eq!(found.len(), 1);
    let example = found[0];
    let text = gitoodo_core::note::instruction(example).expect("instruction in the example");
    assert_eq!(
        text,
        "Prüft das selbst, z. B. per Browserautomatisierung und den APIs."
    );
    assert!(!gitoodo_core::authorship::is_automated(example));
    let written = TaskComment {
        lead: "Zurück an den Orchestrator.",
        note: Some(&text),
        label: "Anweisung von @silvio",
    }
    .text(Finish::HandBack)
    .unwrap();
    assert_eq!(written, example);
}

#[test]
fn answer_examples_read_their_note_back() {
    let notes: Vec<_> = examples(SPEC, "answer")
        .into_iter()
        .map(gitoodo_core::answer::marker_answer_note)
        .collect();
    assert!(notes.contains(&Some(
        "Windows build only after the macOS one is stable.".to_owned()
    )));
    assert!(notes.contains(&None));
}
