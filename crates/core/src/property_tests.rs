use crate::forge::http;
use crate::logging::redact;
use crate::model::Repo;
use crate::orchestration::{dep_graph, dependencies, dispatch::lease, follow_up, split};
use crate::question::parse_questions;
use crate::question_render::{AskOption, AskQuestion, AskSpec, render, spec_of};
use proptest::prelude::*;
use std::collections::{BTreeMap, BTreeSet};
use std::time::{Duration, UNIX_EPOCH};

pub(crate) fn config() -> ProptestConfig {
    ProptestConfig {
        cases: 64,
        rng_seed: proptest::test_runner::RngSeed::Fixed(2347),
        ..Default::default()
    }
}

fn question() -> impl Strategy<Value = AskQuestion> {
    (
        0..4usize,
        "[A-Za-zä中]{1,24}",
        prop::collection::vec("[A-Za-z]{1,16}", 2..=4),
    )
        .prop_map(|(index, word, labels)| AskQuestion {
            text: format!("Which {word}?"),
            kind: ["single", "multiple", "yesno", "text"][index].into(),
            options: if index < 2 {
                labels
                    .into_iter()
                    .map(|label| AskOption {
                        consequence: Some(format!("Choose {label}")),
                        label,
                    })
                    .collect()
            } else {
                vec![]
            },
            recommendation: [Some("a"), Some("a, b"), Some("yes"), None][index].map(str::to_owned),
        })
}

proptest! {
    #![proptest_config(config())]

    /// Rendering and parsing preserves every field of a canonical question spec.
    #[test]
    fn question_round_trip(
        id in "[a-z0-9._-]{1,32}",
        to in "[a-z]{1,16}",
        questions in prop::collection::vec(question(), 1..=3),
        context in prop::collection::vec("[a-zA-Zä中]{1,40}", 0..=3),
    ) {
        let spec = AskSpec {
            id,
            to,
            name: None,
            context,
            deadline: Some("2026-11-20".into()),
            questions,
        };
        let rendered = render(&spec).unwrap();
        let blocks = parse_questions(&rendered);
        prop_assert_eq!(blocks.len(), 1);
        let block = &blocks[0];
        prop_assert_eq!(
            spec_of(block, &block.id, block.mention.as_deref().unwrap()),
            spec
        );
    }

    /// Arbitrary comments can be parsed and a fenced example never becomes a question card.
    #[test]
    fn comment_text(
        body in any::<String>(),
        q in question(),
        tilde in any::<bool>(),
        width in 3..=8usize,
    ) {
        let _ = parse_questions(&body);
        // A numbered prose item with neither a marker nor a question mark.
        let prose_item = body.replace(['<', '?', '？', '\n', '\r'], " ");
        let numbered = format!("1. Note {prose_item}. (text)");
        prop_assert!(parse_questions(&numbered).is_empty());
        let spec = AskSpec {
            id: "example".into(),
            to: "reader".into(),
            name: None,
            context: vec![],
            deadline: None,
            questions: vec![q],
        };
        let example = render(&spec).unwrap();
        let (marker, other) = if tilde { ("~", "`") } else { ("`", "~") };
        let fence = marker.repeat(width);
        let prose = body.replace(['`', '~'], "-");
        let fenced = format!("{fence}text\n{prose}\n{fence}{other}\n{example}{fence}");
        prop_assert!(parse_questions(&fenced).is_empty());
    }

    /// The key returns the exact account, repository and number even when repository names contain separators.
    #[test]
    fn issue_keys(
        account in "[A-Za-z0-9._-]{1,64}",
        repo in "[b/#中]{1,24}",
        number in any::<u64>(),
    ) {
        prop_assert_eq!(
            lease::parse_issue_key(&lease::issue_key(&account, &repo, number)),
            Some((account, repo, number))
        );
    }

    /// General work keys round-trip both issues (`#N`) and pull/merge requests (`!N`), including
    /// nested repository paths.
    #[test]
    fn work_keys(
        account in "[A-Za-z0-9._-]{1,64}",
        repo in "[b/#!中]{1,24}",
        number in any::<u64>(),
        is_pull in any::<bool>(),
    ) {
        let item = if is_pull {
            lease::WorkItem::Pull(number)
        } else {
            lease::WorkItem::Issue(number)
        };
        let key = lease::WorkKey::new(account, repo, item);
        let rendered = key.to_string();
        prop_assert_eq!(lease::parse_work_key(&rendered), Some(key));
        if is_pull {
            prop_assert_eq!(lease::parse_issue_key(&rendered), None);
        }
    }

    /// Repeated and reordered dependency declarations give the same set as their canonical form.
    #[test]
    fn dependency_set(
        numbers in prop::collection::vec(1u64..100, 1..24),
        join in prop::sample::select(vec![", ", " und ", " and "]),
    ) {
        let repo = Repo {
            full_name: "o/r".into(),
            owner: "o".into(),
            size_kb: None,
            forge_id: 1,
            html_url: String::new(),
        };
        let refs = numbers
            .iter()
            .map(|n| format!("#{n}"))
            .collect::<Vec<_>>()
            .join(join);
        let expected: BTreeSet<_> = numbers
            .iter()
            .map(|n| (repo.full_name.clone(), *n))
            .collect();
        let canonical = expected
            .iter()
            .rev()
            .map(|(name, n)| format!("Depends on: {name}#{n}"))
            .collect::<Vec<_>>()
            .join("\n");
        prop_assert_eq!(
            dependencies::references(&format!("- **Wartet auf:** {refs}\n{refs}"), &repo),
            expected.clone()
        );
        prop_assert_eq!(dependencies::references(&canonical, &repo), expected);
    }

    /// Every open node on a cycle can reach itself by one or more edges.
    #[test]
    fn graph_cycles(
        rows in prop::collection::vec(any::<u8>(), 1..=8),
    ) {
        let n = rows.len();
        let key = |i: usize| ("o/r".to_owned(), i as u64);
        let mut graph = BTreeMap::new();
        let mut reachable = vec![vec![false; n]; n];
        for (i, mask) in rows.iter().enumerate() {
            let mut node = dep_graph::Node {
                open: true,
                ..Default::default()
            };
            for (j, edge) in reachable[i].iter_mut().enumerate() {
                if mask & (1 << j) != 0 {
                    *edge = true;
                    node.deps.add(key(j), dep_graph::Origin::Body);
                }
            }
            graph.insert(key(i), node);
        }
        for k in 0..n {
            for i in 0..n {
                for j in 0..n {
                    reachable[i][j] |= reachable[i][k] && reachable[k][j];
                }
            }
        }
        for (i, row) in reachable.iter().enumerate() {
            prop_assert_eq!(
                matches!(
                    dep_graph::resolve(&graph, &key(i)),
                    dep_graph::Verdict::Cycle(_)
                ),
                row[i]
            );
        }
    }

    /// Split validation accepts exactly the permitted part count, reason length and backward references.
    #[test]
    fn split_limits(
        count in 0..=split::MAX_PARTS + 2,
        reason in prop::sample::select(vec![
            0, 1, split::MAX_REASON_CHARS - 1, split::MAX_REASON_CHARS, split::MAX_REASON_CHARS + 1,
        ]),
        at in 0..10usize,
        after in 0..10usize,
    ) {
        let parts = (0..count)
            .map(|i| split::PlanPart {
                title: format!("Part {i}"),
                body: "A sufficiently detailed description".into(),
                label: None,
                size: None,
                after: if i == at { vec![after] } else { vec![] },
            })
            .collect();
        let plan = split::Plan {
            reason: "中".repeat(reason),
            parts,
        };
        let valid = (2..=split::MAX_PARTS).contains(&count)
            && (1..=split::MAX_REASON_CHARS).contains(&reason)
            && (at >= count || after < at);
        prop_assert_eq!(split::validate(&plan).is_ok(), valid);
    }

    /// Split parts count title characters and body bytes independently at their inclusive limits.
    #[test]
    fn part_limits(
        title in follow_up::MAX_TITLE_CHARS - 2..=follow_up::MAX_TITLE_CHARS + 2,
        bytes in follow_up::MAX_BODY_BYTES - 2..=follow_up::MAX_BODY_BYTES + 2,
    ) {
        let body = "ä".repeat(bytes / 2) + &"x".repeat(bytes % 2);
        let part = split::PlanPart {
            title: "中".repeat(title),
            body,
            label: None,
            size: None,
            after: vec![],
        };
        let second = split::PlanPart {
            title: "Second".into(),
            ..part.clone()
        };
        let plan = split::Plan {
            reason: "Independent parts".into(),
            parts: vec![part, second],
        };
        prop_assert_eq!(
            split::validate(&plan).is_ok(),
            title <= follow_up::MAX_TITLE_CHARS && bytes <= follow_up::MAX_BODY_BYTES
        );
    }

    /// Valid JSON is admitted up to and including the byte limit, including multibyte text.
    #[test]
    fn split_bytes(
        size in split::MAX_PLAN_BYTES - 8..=split::MAX_PLAN_BYTES + 8,
    ) {
        let mut json = r#"{"reason":"中","parts":[]}"#.to_owned();
        json.push_str(&" ".repeat(size - json.len()));
        prop_assert_eq!(split::parse(&json).is_ok(), size <= split::MAX_PLAN_BYTES);
    }

    /// Seconds and HTTP dates give the advertised wait, with past dates already due.
    #[test]
    fn retry_after(
        seconds in any::<u32>(),
        now in any::<u32>(),
    ) {
        let time = |s: u32| UNIX_EPOCH + Duration::from_secs(s.into());
        let date = httpdate::fmt_http_date(time(seconds));
        for (value, expected) in [
            (seconds.to_string(), seconds),
            (date, seconds.saturating_sub(now)),
        ] {
            prop_assert_eq!(
                http::parse_retry_after(&value, time(now)),
                Some(Duration::from_secs(expected.into()))
            );
            prop_assert_eq!(
                crate::claude_oauth::parse_retry_after(&value, time(now)),
                Some(expected.into())
            );
        }
    }

    /// Credential-shaped words in arbitrary diagnostic text are scrubbed from errors and log fields.
    #[test]
    fn token_scrubbing(
        before in any::<String>(),
        after in any::<String>(),
        prefix in prop::sample::select(vec!["ghp_", "github_pat_", "glpat-", "sk-ant-"]),
        secret in "[a-zA-Z0-9]{8,60}",
    ) {
        let token = format!("{prefix}{secret}");
        let diagnostic = format!("{before} [{token}] {after}");
        let auth = http::Secret::new(format!("Bearer {token}"));
        for output in [
            auth.scrub(&diagnostic),
            redact::scrub(&diagnostic),
            redact::clean_field(&diagnostic),
        ] {
            prop_assert!(!output.contains(&secret));
        }
    }
}
