//! What the policy decides for one pull request (#2135): every changed file gets the outcome of
//! the rules that name it (or the default), overrides change a rule's outcome under their
//! conditions, protected files always need a person, and the strictest of all wins: the most
//! restrictive action, and every seat requirement at once.

use super::policy::{Action, Outcome, Policy, Rule};
use super::{Facts, FileChange};
use serde::{Deserialize, Serialize};

/// Paths that always need a person, whatever the policy says: the policy itself and the files
/// that steer reviews, checks and agents. A pull request must not loosen its own guard.
pub const PROTECTED: [&str; 16] = [
    super::FILE_PATH,
    "/.gitoodo/",
    "REVIEW.md",
    "AGENTS.md",
    "AGENTS.override.md",
    "CLAUDE.md",
    "CLAUDE.local.md",
    "GEMINI.md",
    ".mcp.json",
    "CODEOWNERS",
    "/.github/workflows/",
    "/.forgejo/workflows/",
    "/.gitea/workflows/",
    "/.gitlab-ci.yml",
    "/.woodpecker/",
    "/.woodpecker.yml",
];

/// Whether `path` is a protected file of `policy` (the fixed ones, agent configuration folders
/// at any depth, and the paths the policy adds).
#[must_use]
pub fn protected(policy: &Policy, path: &str) -> bool {
    PROTECTED
        .iter()
        .any(|p| super::policy::path_matches(p, path))
        || crate::pr_review::checkout::agent_file(path)
        || policy
            .protected
            .iter()
            .any(|p| super::policy::path_matches(p, path))
}

/// Why a requirement exists.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Source {
    /// A rule of the file (its purpose), possibly changed by its override at `line`.
    Rule {
        purpose: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        override_line: Option<usize>,
    },
    /// The file's `default` for files no rule names.
    Default,
    /// A protected file.
    Protected,
}

/// A number of people who must approve: from `from` when it names any, never an author when
/// `exclude_authors`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Requirement {
    pub seats: u32,
    pub from: Vec<String>,
    pub exclude_authors: bool,
    pub source: Source,
    /// Some of the files it is for (at most [`SAMPLE`]).
    pub files: Vec<String>,
}

/// How many files a requirement names for its reason.
pub const SAMPLE: usize = 3;

/// The policy's decision for a pull request, before the approvals are counted.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Decision {
    pub action: Action,
    /// The source that set the action (for `waits` and `blocks`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub action_source: Option<Source>,
    pub requirements: Vec<Requirement>,
    /// A condition could not be decided (an unknown fact): the stricter result was taken.
    pub undecided: bool,
    /// An undecided condition read the review's result.
    pub waits_for_review: bool,
    /// Files no rule names that the default (or a file without `default`) lets through with no
    /// approval (#2372); protected files are never among them.
    #[serde(default)]
    pub unreviewed: Unreviewed,
}

/// Files that change only through the default block, without an approval.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Unreviewed {
    /// How many files.
    pub count: usize,
    /// Some of them (at most [`SAMPLE`]).
    pub files: Vec<String>,
}

impl Unreviewed {
    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.count == 0
    }
}

/// What one rule (or the default) asks for its files, after its overrides.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Asked {
    action: Action,
    /// (outcome, override line) pairs that all apply.
    outcomes: Vec<(Outcome, Option<usize>)>,
    undecided: bool,
    review: bool,
}

fn resolve(rule: &Rule, facts: &Facts, scope: &[&FileChange]) -> Asked {
    resolve_from(rule, 0, &rule.outcome, None, facts, scope)
}

/// The rule's outcome from override `at` on: the first override whose condition holds replaces
/// it; one whose condition cannot be decided counts both ways (the stricter of both).
fn resolve_from(
    rule: &Rule,
    at: usize,
    base: &Outcome,
    line: Option<usize>,
    facts: &Facts,
    scope: &[&FileChange],
) -> Asked {
    let Some(o) = rule.overrides.get(at) else {
        return Asked {
            action: base.gitoodo,
            outcomes: vec![(base.clone(), line)],
            undecided: false,
            review: false,
        };
    };
    let result = o.condition.as_ref().and_then(|c| c.eval(facts, scope));
    match result {
        Some(true) => Asked {
            action: o.apply(base).gitoodo,
            outcomes: vec![(o.apply(base), Some(o.line))],
            undecided: false,
            review: false,
        },
        Some(false) => resolve_from(rule, at + 1, base, line, facts, scope),
        None => {
            let taken = o.apply(base);
            let rest = resolve_from(rule, at + 1, base, line, facts, scope);
            let mut outcomes = vec![(taken.clone(), Some(o.line))];
            outcomes.extend(rest.outcomes);
            Asked {
                action: taken.gitoodo.max(rest.action),
                outcomes,
                undecided: true,
                review: rest.review || o.condition.as_ref().is_some_and(|c| c.uses_review()),
            }
        }
    }
}

/// The decision of `policy` for `facts`.
#[must_use]
pub fn decide(policy: &Policy, facts: &Facts) -> Decision {
    let mut decision = Decision {
        action: Action::Merges,
        action_source: None,
        requirements: Vec::new(),
        undecided: false,
        waits_for_review: false,
        unreviewed: Unreviewed::default(),
    };
    let mut covered_paths: std::collections::HashSet<String> = std::collections::HashSet::new();
    let add = |decision: &mut Decision,
               covered_paths: &mut std::collections::HashSet<String>,
               asked: Asked,
               source: &dyn Fn(Option<usize>) -> Source,
               files: &[&FileChange]| {
        decision.undecided |= asked.undecided;
        decision.waits_for_review |= asked.review;
        let names: Vec<String> = files.iter().take(SAMPLE).map(|f| f.path.clone()).collect();
        for (outcome, line) in asked.outcomes {
            let src = source(line);
            if outcome.gitoodo > decision.action {
                decision.action = outcome.gitoodo;
                decision.action_source = Some(src.clone());
            }
            if outcome.seats > 0 {
                for f in files {
                    covered_paths.insert(f.path.clone());
                }
                push(
                    &mut decision.requirements,
                    Requirement {
                        seats: outcome.seats,
                        from: outcome.from,
                        exclude_authors: outcome.exclude_authors,
                        source: src,
                        files: names.clone(),
                    },
                );
            }
        }
    };
    let mut unnamed: Vec<&FileChange> = Vec::new();
    for rule in &policy.rules {
        let scope: Vec<&FileChange> = facts.files.iter().filter(|f| f.names(rule)).collect();
        if scope.is_empty() {
            continue;
        }
        let asked = resolve(rule, facts, &scope);
        let purpose = rule.purpose.clone();
        add(
            &mut decision,
            &mut covered_paths,
            asked,
            &|line| Source::Rule {
                purpose: purpose.clone(),
                override_line: line,
            },
            &scope,
        );
    }
    for file in &facts.files {
        if file
            .paths()
            .any(|path| !policy.rules.iter().any(|rule| rule.covers(path)))
        {
            unnamed.push(file);
        }
    }
    let open_default = policy
        .default
        .as_ref()
        .is_none_or(|d| d.seats == 0 && d.gitoodo == Action::Merges);
    if open_default {
        let through: Vec<&&FileChange> = unnamed
            .iter()
            .filter(|f| !f.paths().any(|p| protected(policy, p)))
            .collect();
        decision.unreviewed = Unreviewed {
            count: through.len(),
            files: through
                .iter()
                .take(SAMPLE)
                .map(|f| f.path.clone())
                .collect(),
        };
    }
    if let Some(default) = &policy.default
        && !unnamed.is_empty()
    {
        let asked = Asked {
            action: default.gitoodo,
            outcomes: vec![(default.clone(), None)],
            undecided: false,
            review: false,
        };
        add(
            &mut decision,
            &mut covered_paths,
            asked,
            &|_| Source::Default,
            &unnamed,
        );
    }
    let unguarded: Vec<&FileChange> = facts
        .files
        .iter()
        .filter(|f| f.paths().any(|p| protected(policy, p)))
        .filter(|f| !covered_paths.contains(f.path.as_str()))
        .collect();
    if !unguarded.is_empty() {
        // Gitoodo never merges a protected file alone: at least one person, on top of what the
        // rules ask.
        push(
            &mut decision.requirements,
            Requirement {
                seats: 1,
                from: Vec::new(),
                exclude_authors: false,
                source: Source::Protected,
                files: unguarded
                    .iter()
                    .take(SAMPLE)
                    .map(|f| f.path.clone())
                    .collect(),
            },
        );
    }
    decision
}

/// Adds `req` unless an equal or stricter one for the same people is there; a stricter one
/// replaces a looser one.
fn push(list: &mut Vec<Requirement>, req: Requirement) {
    for have in list.iter_mut() {
        if have.from == req.from && have.exclude_authors == req.exclude_authors {
            if have.seats >= req.seats {
                for f in req.files {
                    if have.files.len() < SAMPLE && !have.files.contains(&f) {
                        have.files.push(f);
                    }
                }
                return;
            }
            *have = req;
            return;
        }
    }
    list.push(req);
}

#[cfg(test)]
mod tests {
    use super::super::policy::parse;
    use super::*;

    fn facts(files: &[(&str, u64)], review: Option<bool>) -> Facts {
        Facts {
            files: files
                .iter()
                .map(|(p, n)| FileChange::new(*p, *n, 0))
                .collect(),
            authors: vec!["alice".into()],
            branch: "main".into(),
            review,
        }
    }

    const POLICY: &str = "mode: enforce\nrules:\n  - purpose: Docs\n    paths: [\"manual/**\"]\n    seats: 0\n    override:\n      - if: review != pass\n        seats: 1\n      - if: lines > 500\n        seats: 2\n  - purpose: Billing\n    paths: [src/billing/]\n    seats: 2\n    from: [\"@acme/finance\"]\n    exclude_authors: true\n  - purpose: Frozen\n    paths: [legacy/]\n    gitoodo: blocks\n  - purpose: Infra\n    paths: [infra/]\n    seats: 1\n    gitoodo: waits\n";

    #[test]
    fn without_a_matching_rule_gitoodo_merges_as_before() {
        let policy = parse(POLICY).unwrap();
        let d = decide(&policy, &facts(&[("src/main.rs", 3)], Some(true)));
        assert_eq!(d.action, Action::Merges);
        assert!(d.requirements.is_empty());
    }

    #[test]
    fn rename_applies_default_to_either_unmatched_path() {
        let policy = parse(
            "default:\n  seats: 1\nrules:\n  - purpose: Docs\n    paths: [manual/]\n    seats: 0\n",
        )
        .unwrap();
        for (old, new) in [
            ("manual/tool.sh", "src/tool.sh"),
            ("src/tool.sh", "manual/tool.sh"),
        ] {
            let mut changes = facts(&[(new, 1)], None);
            changes.files[0].old_path = Some(old.into());
            let decision = decide(&policy, &changes);
            assert_eq!(decision.requirements[0].source, Source::Default);
        }
    }

    #[test]
    fn overrides_and_unknown_facts() {
        let policy = parse(POLICY).unwrap();
        let d = decide(&policy, &facts(&[("manual/a.md", 3)], Some(true)));
        assert!(d.requirements.is_empty(), "{d:?}");
        let d = decide(&policy, &facts(&[("manual/a.md", 3)], Some(false)));
        assert_eq!(d.requirements[0].seats, 1);
        assert_eq!(
            d.requirements[0].source,
            Source::Rule {
                purpose: "Docs".into(),
                override_line: Some(7)
            }
        );
        // Unknown review: the stricter of both answers.
        let d = decide(&policy, &facts(&[("manual/a.md", 3)], None));
        assert_eq!(d.requirements[0].seats, 1);
        assert!(d.undecided && d.waits_for_review);
        // The first override that holds wins.
        let d = decide(&policy, &facts(&[("manual/a.md", 600)], Some(true)));
        assert_eq!(d.requirements[0].seats, 2);
    }

    #[test]
    fn the_strictest_outcome_wins_across_files() {
        let policy = parse(POLICY).unwrap();
        let d = decide(
            &policy,
            &facts(
                &[
                    ("manual/a.md", 3),
                    ("src/billing/x.rs", 9),
                    ("infra/x.tf", 1),
                ],
                Some(false),
            ),
        );
        assert_eq!(d.action, Action::Waits);
        assert_eq!(d.requirements.len(), 2, "{d:?}");
        let finance = d.requirements.iter().find(|r| !r.from.is_empty()).unwrap();
        assert_eq!((finance.seats, finance.exclude_authors), (2, true));
        let anyone = d.requirements.iter().find(|r| r.from.is_empty()).unwrap();
        assert_eq!(anyone.seats, 1);
        let d = decide(
            &policy,
            &facts(&[("legacy/a", 1), ("infra/x.tf", 1)], Some(true)),
        );
        assert_eq!(d.action, Action::Blocks);
        assert_eq!(
            d.action_source,
            Some(Source::Rule {
                purpose: "Frozen".into(),
                override_line: None
            })
        );
    }

    #[test]
    fn protected_files_always_need_a_person() {
        let policy = parse("mode: enforce\ndefault:\n  seats: 0\nrules:\n  - purpose: All\n    paths: [\"**\"]\n    seats: 0\n").unwrap();
        for path in [
            ".gitoodo/approvals.yml",
            "REVIEW.md",
            "AGENTS.md",
            "sub/CLAUDE.md",
            ".claude/settings.json",
            ".github/workflows/ci.yml",
            ".forgejo/workflows/x.yaml",
            ".gitlab-ci.yml",
            "manual/CODEOWNERS",
        ] {
            let d = decide(&policy, &facts(&[(path, 1)], Some(true)));
            assert_eq!(d.requirements.len(), 1, "{path}");
            assert_eq!(d.requirements[0].source, Source::Protected, "{path}");
            assert_eq!(d.requirements[0].seats, 1);
        }
        let d = decide(&policy, &facts(&[("src/a.rs", 1)], Some(true)));
        assert!(d.requirements.is_empty());
        // A file moved away from a protected path is protected too.
        let mut moved = facts(&[("manual/old-policy.yml", 1)], Some(true));
        moved.files[0].old_path = Some(".gitoodo/approvals.yml".into());
        assert_eq!(decide(&policy, &moved).requirements.len(), 1);
        // The policy may add protected paths.
        let more = parse("protected: [\"deploy/\"]\n").unwrap();
        assert_eq!(
            decide(&more, &facts(&[("deploy/x", 1)], None))
                .requirements
                .len(),
            1
        );
    }

    #[test]
    fn a_rule_that_already_asks_anyone_covers_the_protected_file() {
        let policy =
            parse("rules:\n  - purpose: Agents\n    paths: [AGENTS.md]\n    seats: 2\n").unwrap();
        let d = decide(&policy, &facts(&[("AGENTS.md", 1)], None));
        assert_eq!(d.requirements.len(), 1);
        assert_eq!(d.requirements[0].seats, 2);
    }

    #[test]
    fn rules_covering_many_or_team_protected_files_do_not_add_duplicate_protected_req() {
        let policy = parse(
            "mode: enforce\nrules:\n  - purpose: Security\n    paths: [\".github/workflows/**\", \"AGENTS.md\", \"CLAUDE.md\", \"REVIEW.md\"]\n    seats: 1\n    from: [\"@acme/sec\"]\n",
        )
        .unwrap();
        let d = decide(
            &policy,
            &facts(
                &[
                    (".github/workflows/a.yml", 1),
                    (".github/workflows/b.yml", 1),
                    ("AGENTS.md", 1),
                    ("CLAUDE.md", 1),
                    ("REVIEW.md", 1),
                ],
                Some(true),
            ),
        );
        assert_eq!(d.requirements.len(), 1, "{d:?}");
        assert_eq!(d.requirements[0].from, vec!["acme/sec"]);
    }

    #[test]
    fn the_default_covers_files_no_rule_names() {
        let policy = parse("default:\n  seats: 1\n  gitoodo: waits\nrules:\n  - purpose: Docs\n    paths: [manual/]\n    seats: 0\n").unwrap();
        let d = decide(&policy, &facts(&[("manual/a", 1)], None));
        assert_eq!(d.action, Action::Merges);
        let d = decide(&policy, &facts(&[("manual/a", 1), ("src/b", 1)], None));
        assert_eq!(d.action, Action::Waits);
        assert_eq!(d.action_source, Some(Source::Default));
        assert_eq!(d.requirements[0].files, vec!["src/b"]);
        assert!(d.unreviewed.is_empty());
    }

    #[test]
    fn files_through_an_open_default_are_counted() {
        let policy = parse(
            "default:\n  seats: 0\nrules:\n  - purpose: Docs\n    paths: [manual/]\n    seats: 1\n",
        )
        .unwrap();
        let d = decide(
            &policy,
            &facts(
                &[
                    ("manual/a", 1),
                    ("src/a", 1),
                    ("src/b", 1),
                    ("src/c", 1),
                    ("src/d", 1),
                    ("AGENTS.md", 1),
                ],
                None,
            ),
        );
        assert_eq!(d.unreviewed.count, 4, "{d:?}");
        assert_eq!(d.unreviewed.files, vec!["src/a", "src/b", "src/c"]);
        // Without a `default`, unnamed files go through as well.
        let bare = parse("rules:\n  - purpose: Docs\n    paths: [manual/]\n").unwrap();
        assert_eq!(
            decide(&bare, &facts(&[("src/a", 1)], None))
                .unreviewed
                .count,
            1
        );
        // A default that asks a person, or lets a person merge, leaves no such file.
        for closed in [
            "default:\n  seats: 1\n",
            "default:\n  seats: 0\n  gitoodo: waits\n",
        ] {
            let policy = parse(closed).unwrap();
            assert!(
                decide(&policy, &facts(&[("src/a", 1)], None))
                    .unreviewed
                    .is_empty()
            );
        }
    }
}
