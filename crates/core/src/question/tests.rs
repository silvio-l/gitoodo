use super::*;

#[test]
fn marker_regions_end_at_the_closing_comment() {
    let close = "<!-- /gitoodo:questions -->";
    let text = format!("lead: {close} tail");
    assert_eq!(closing_after(&text, 0), Some((6, 6 + close.len())));
    let text = format!("one<!-- ordinary -->two<!-- gitoodo:questions v3 -->hidden{close}three");
    assert_eq!(marked_blocks(&text).1, "one<!-- ordinary -->two\n#\nthree");
    assert_eq!(outside("123456", vec![(0, 2), (2, 4)]), "56");
}

#[test]
fn marked_and_unmarked_questions_keep_distinct_ids() {
    let marked = "<!-- gitoodo:questions v2 id=\"marked\" kind=\"worker\" -->\n1. Who? (text)\n<!-- /gitoodo:questions -->";
    let unmarked = "1. When?\na) Today\nb) Tomorrow";
    let body = format!(
        "{marked}\n{unmarked}\nSome prose.\n{unmarked}\nAnother topic.\n1. Where?\na) Here\nb) There"
    );
    let blocks = parse_questions(&body);
    assert_eq!(blocks.len(), 3);
    assert_eq!(blocks[2].questions[0].text, "Where?");
    assert_eq!(blocks[0].id, "marked");
    assert_eq!(blocks[1].origin, Origin::Unmarked);
    assert_eq!(blocks[1].questions[0].text, "When?");
}

#[test]
fn fence_removal_preserves_surrounding_lines() {
    assert_eq!(
        strip_fences("before\n~~~\nexample\n~~~\nafter"),
        "before\nafter\n"
    );
}

#[test]
fn strict_headings_require_number_space_and_text() {
    for bad in [". What?", "x. What?", "1.What?", "1.  "] {
        assert_eq!(headline(bad), None, "{bad}");
    }
    for bad in ["@bad! **Reader**", "@valid ****"] {
        assert_eq!(header(bad), None, "{bad}");
    }
    assert_eq!(valid_date("2026-11-1"), None);
    assert_eq!(valid_date("2026-11-xx"), None);
    let inner = "one\ntwo\nthree\n1. A (text)\n2. B (text)\n3. C (text)\n4. D (text)";
    assert_eq!(
        parse_content("id", BlockKind::Worker, inner)
            .unwrap()
            .questions
            .len(),
        4
    );
    assert!(parse_content("id", BlockKind::Worker, &format!("{inner}\n5. E (text)")).is_none());
}

#[test]
fn options_follow_the_strict_or_tolerant_separator_rules() {
    assert_eq!(split_separator("Label — why", false), ("Label — why", None));
    assert_eq!(
        split_separator("Label — why", true),
        ("Label", Some("why".into()))
    );
    assert_eq!(split_separator("Label :why", true), ("Label :why", None));
    assert_eq!(split_separator(": label", true), (": label", None));
    assert!(parse_question(1, "What?", &["a)one", "b) two"]).is_none());
    assert!(parse_question(1, "What?", &["a) one", "Recommendation: a", "b) two"]).is_none());
}

#[test]
fn tolerant_headings_and_options_need_a_separate_label() {
    assert_eq!(
        tolerant_headline("###### Frage 1: What?"),
        Some((1, "What?"))
    );
    for bad in ["####### 1. What?", "1: What?", "1.What?", "1. "] {
        assert_eq!(tolerant_headline(bad), None, "{bad}");
    }
    for bad in ["a)word", "a) ", "z) word"] {
        assert_eq!(tolerant_option(bad), None, "{bad}");
    }
}

#[test]
fn recommendations_are_normalized_before_inferring_the_kind() {
    for (raw, expected) in [
        ("1: j", vec!["yes"]),
        ("1 n", vec!["no"]),
        ("1 nein", vec!["no"]),
        ("1 sí", vec!["yes"]),
        ("ab", vec!["a", "b"]),
        ("aa", vec!["aa"]),
        ("az", vec!["az"]),
        ("abcde", vec!["abcde"]),
    ] {
        assert_eq!(recommendation_values(raw, 1).unwrap(), expected, "{raw}");
    }
    for invalid in [vec![], vec!["a".into(), "e".into()]] {
        assert!(!usable_recommendation(&invalid));
    }
    let yes = vec!["yes".into()];
    assert_eq!(
        infer_kind(&[], yes.clone()),
        Some((QuestionKind::Yesno, yes, true))
    );
    assert_eq!(infer_kind(&[], vec!["b".into()]), None);
}

#[test]
fn only_indented_lines_continue_an_open_option() {
    let lines = [
        "Intro",
        "1. What?",
        "a) First",
        " continued",
        "unindented",
        " orphan",
    ];
    assert_eq!(group_end(&lines, 1), 4);
    assert_eq!(group_end(&["intro", "second", "1. What?", "end"], 2), 3);
    let (options, _) = collect_body(
        1,
        &[
            "a) One",
            "  wrapped",
            " ",
            "  ignored",
            "b) Two",
            "not wrapped",
        ],
    )
    .unwrap();
    assert_eq!(options[0].label, "One wrapped");
    assert_eq!(options[1].label, "Two");
}
