//! Counting approvals against a [`Decision`] (#2135): combines forge reviews and answers to
//! Gitoodo's `kind="approval"` question block, drops approvals whose diff changed since they were
//! given (while keeping those whose diff content stayed identical across a rebase or squash),
//! enforces `exclude_authors` and `from` (logins and `org/team`), and deduplicates approvers.

use super::eval::{Decision, Requirement, Source};
use super::policy::Action;
use super::{Facts, ForgeApproval, question_id};
use crate::answer::{Answer, parse_marker_answer, parse_plain_answer};
use crate::authorship::is_automated;
use crate::model::Comment;
use crate::question::{BlockKind, QuestionBlock, QuestionKind, parse_questions};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

/// One requirement that is not yet satisfied.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Missing {
    pub req: Requirement,
    /// Eligible approvers who already approved for this requirement.
    pub have: Vec<String>,
    /// How many additional distinct eligible approvals are still needed.
    pub needed: u32,
}

/// The final verdict after comparing a [`Decision`] with active approvals.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Verdict {
    /// An action override awaits the current review.
    ReviewPending,
    /// All seat requirements are met and Gitoodo is allowed to merge (`Action::Merges`).
    /// `unreviewed` names files that go in only through the default block without anybody's
    /// approval (empty when the pull request asked a person at all, #2372).
    Allowed {
        approved: Vec<String>,
        unreviewed: super::eval::Unreviewed,
    },
    /// All seat requirements are met, but the policy asks Gitoodo not to merge (`Action::Waits`).
    ManualMerge {
        approved: Vec<String>,
        source: Option<Source>,
    },
    /// At least one requirement is still missing human approvals.
    Waiting {
        missing: Vec<Missing>,
        approved: Vec<String>,
        /// Logins whose earlier forge approval expired because a push changed the diff.
        expired: Vec<String>,
        waits_for_review: bool,
    },
    /// A rule explicitly blocks merging (`Action::Blocks`).
    Blocked { source: Option<Source> },
    /// A trusted person explicitly refused the approval question (`no`).
    Rejected { by: String },
}

/// Inputs to [`check`].
pub struct Inputs<'a> {
    pub actor: &'a str,
    pub review_pending: bool,
    pub decision: &'a Decision,
    pub facts: &'a Facts,
    pub pull: u64,
    pub head_sha: &'a str,
    pub fingerprint: &'a str,
    /// Known `commit_sha -> diff_fingerprint` history of this pull request.
    pub known_fingerprints: &'a BTreeMap<String, String>,
    pub review_fingerprints: &'a BTreeMap<String, String>,
    /// Active `APPROVED` reviews read from the forge.
    pub forge_approvals: &'a [ForgeApproval],
    /// Comments of the linked issue (to read answers to `pr-approval-<pull>-<fp>`).
    pub issue_comments: &'a [Comment],
    /// Resolved team memberships: `team_lower` (e.g. `"acme/finance"`) -> set of lowercase logins.
    pub teams: &'a HashMap<String, HashSet<String>>,
    /// Trusted people who may approve (lowercase logins).
    pub trusted: &'a HashSet<String>,
}

/// Evaluates `inputs` into a [`Verdict`].
#[must_use]
pub fn check(inputs: &Inputs<'_>) -> Verdict {
    let defer = inputs.review_pending && inputs.decision.waits_for_review;
    if inputs.decision.action == Action::Blocks && !defer {
        return Verdict::Blocked {
            source: inputs.decision.action_source.clone(),
        };
    }

    let question = collect_question_answers(
        inputs.issue_comments,
        inputs.actor,
        inputs.pull,
        inputs.fingerprint,
        inputs.trusted,
    );
    if let Some(refuser) = question.rejected_by {
        return Verdict::Rejected { by: refuser };
    }

    if defer && matches!(inputs.decision.action, Action::Blocks | Action::Waits) {
        return Verdict::ReviewPending;
    }

    let mut valid_by_lower: BTreeMap<String, String> = BTreeMap::new();
    let mut expired_by_lower: BTreeMap<String, String> = BTreeMap::new();

    for approval in inputs.forge_approvals {
        let lower = approval.login.to_ascii_lowercase();
        if lower.is_empty() || !inputs.trusted.contains(&lower) {
            continue;
        }
        if forge_approval_valid(
            approval,
            inputs.head_sha,
            inputs.fingerprint,
            inputs.known_fingerprints,
            inputs.review_fingerprints,
        ) {
            valid_by_lower
                .entry(lower)
                .or_insert_with(|| approval.login.clone());
        } else {
            expired_by_lower
                .entry(lower)
                .or_insert_with(|| approval.login.clone());
        }
    }

    for login in question.approved {
        let lower = login.to_ascii_lowercase();
        if !lower.is_empty() && inputs.trusted.contains(&lower) {
            expired_by_lower.remove(&lower);
            valid_by_lower.entry(lower).or_insert(login);
        }
    }

    let approvers: Vec<String> = valid_by_lower.values().cloned().collect();
    let expired: Vec<String> = expired_by_lower.into_values().collect();
    let authors: BTreeSet<String> = inputs
        .facts
        .authors
        .iter()
        .map(|a| a.to_ascii_lowercase())
        .collect();

    let mut missing = Vec::new();
    for req in &inputs.decision.requirements {
        let mut have = Vec::new();
        for login in &approvers {
            if eligible(req, login, &authors, inputs.teams) {
                have.push(login.clone());
            }
        }
        let got = u32::try_from(have.len()).unwrap_or(u32::MAX);
        if got < req.seats {
            missing.push(Missing {
                req: req.clone(),
                have,
                needed: req.seats - got,
            });
        }
    }

    if !missing.is_empty() {
        return Verdict::Waiting {
            missing,
            approved: approvers,
            expired,
            waits_for_review: inputs.decision.waits_for_review,
        };
    }

    if inputs.decision.action == Action::Waits {
        Verdict::ManualMerge {
            approved: approvers,
            source: inputs.decision.action_source.clone(),
        }
    } else {
        let unreviewed = if inputs.decision.requirements.is_empty() {
            inputs.decision.unreviewed.clone()
        } else {
            super::eval::Unreviewed::default()
        };
        Verdict::Allowed {
            approved: approvers,
            unreviewed,
        }
    }
}

/// Whether `approval` still applies to `(head_sha, fingerprint)`.
fn forge_approval_valid(
    approval: &ForgeApproval,
    head_sha: &str,
    fingerprint: &str,
    known_fingerprints: &BTreeMap<String, String>,
    review_fingerprints: &BTreeMap<String, String>,
) -> bool {
    if approval.id.is_empty() || approval.commit_id.is_empty() || fingerprint.is_empty() {
        return false;
    }
    review_fingerprints
        .get(&approval.id)
        .or_else(|| known_fingerprints.get(&approval.commit_id))
        .map_or(approval.commit_id == head_sha, |fp| fp == fingerprint)
}

/// Whether `login` is allowed to fill a seat of `req`.
fn eligible(
    req: &Requirement,
    login: &str,
    authors: &BTreeSet<String>,
    teams: &HashMap<String, HashSet<String>>,
) -> bool {
    let lower = login.to_ascii_lowercase();
    if req.exclude_authors && authors.contains(&lower) {
        return false;
    }
    if req.from.is_empty() {
        return true;
    }
    req.from.iter().any(|entry| {
        let entry = entry.trim().trim_start_matches('@').to_ascii_lowercase();
        if entry.contains('/') {
            teams
                .get(&entry)
                .is_some_and(|members| members.contains(&lower))
        } else {
            entry == lower
        }
    })
}

struct QuestionAnswers {
    approved: Vec<String>,
    rejected_by: Option<String>,
}

pub(super) fn approval_block_matches(block: &QuestionBlock, id: &str, pull: u64) -> bool {
    let [question] = block.questions.as_slice() else {
        return false;
    };
    block.kind == BlockKind::Approval
        && block.id == id
        && question.number == 1
        && question.kind == QuestionKind::Yesno
        && crate::forge_language::Locale::ALL
            .into_iter()
            .any(|locale| {
                question.text
                    == super::texts::fill(
                        super::texts::texts(locale).ask_question,
                        &[("pull", &pull.to_string())],
                    )
            })
}

/// Reads answers to the current fingerprint's `kind="approval"` question block on the issue.
/// Answers to older fingerprints (after a push changed the diff) are ignored automatically because
/// their block id differs.
fn collect_question_answers(
    comments: &[Comment],
    actor: &str,
    pull: u64,
    fingerprint: &str,
    trusted: &HashSet<String>,
) -> QuestionAnswers {
    let target_id = question_id(pull, fingerprint);
    let mut block_at = None;
    for (index, comment) in comments.iter().enumerate() {
        if actor.is_empty() || !comment.author.eq_ignore_ascii_case(actor) {
            continue;
        }
        for block in parse_questions(&comment.body) {
            if approval_block_matches(&block, &target_id, pull) {
                block_at = Some((index, block));
            }
        }
    }
    let Some((index, block)) = block_at else {
        return QuestionAnswers {
            approved: Vec::new(),
            rejected_by: None,
        };
    };

    // Per responder, latest answer wins.
    let mut latest: BTreeMap<String, (String, bool)> = BTreeMap::new();
    let mut plain_allowed = true;
    for comment in &comments[index + 1..] {
        let later_blocks = parse_questions(&comment.body);
        if !later_blocks.is_empty() {
            plain_allowed = false;
            continue;
        }
        if is_automated(&comment.body) {
            continue;
        }
        let lower = comment.author.to_ascii_lowercase();
        if !trusted.contains(&lower) {
            continue;
        }
        let answers = match parse_marker_answer(&comment.body) {
            Some((id, list)) if id == block.id => Some(list),
            Some(_) => None,
            None if plain_allowed => parse_plain_answer(&comment.body, &block),
            None => None,
        };
        let Some(answers) = answers else {
            continue;
        };
        if let Some(yes) = answers.into_iter().find_map(|a| match a {
            Answer::Yesno { number: 1, yes } => Some(yes),
            _ => None,
        }) {
            latest.insert(lower, (comment.author.clone(), yes));
        }
    }

    let mut approved = Vec::new();
    let mut rejected_by = None;
    for (_, (login, yes)) in latest {
        if yes {
            approved.push(login);
        } else if rejected_by.is_none() {
            rejected_by = Some(login);
        }
    }
    QuestionAnswers {
        approved,
        rejected_by,
    }
}

#[cfg(test)]
mod tests {
    use super::super::eval::decide;
    use super::super::policy::parse;
    use super::super::{Facts, FileChange};
    use super::*;
    use time::OffsetDateTime;

    fn comment(id: u64, author: &str, body: &str) -> Comment {
        Comment {
            id,
            author: author.into(),
            body: body.into(),
            created_at: OffsetDateTime::UNIX_EPOCH,
            html_url: String::new(),
        }
    }

    fn approval_block(pull: u64, fp: &str) -> String {
        let id = question_id(pull, fp);
        format!(
            "<!-- gitoodo:questions v2 id=\"{id}\" kind=\"approval\" -->\n\
             @bob **bob** (answer like `1 yes`)\n\
             PR #{pull} changes 1 file.\n\
             1. Approve pull request #{pull}? (yes/no)\n\
             <!-- /gitoodo:questions -->"
        )
    }

    fn trusted(names: &[&str]) -> HashSet<String> {
        names.iter().map(|s| s.to_ascii_lowercase()).collect()
    }

    #[test]
    fn later_questions_do_not_reinterpret_plain_answers_or_hide_refusals() {
        for (author, next) in [
            ("bot", approval_block(8, "fp1")),
            ("other", approval_block(7, "fp1")),
        ] {
            let comments = [
                comment(1, "bot", &approval_block(7, "fp1")),
                comment(2, "bob", "1 nein"),
                comment(3, author, &next),
                comment(4, "bob", "1 ja"),
            ];
            let answers = collect_question_answers(&comments, "bot", 7, "fp1", &trusted(&["bob"]));
            assert_eq!(answers.rejected_by.as_deref(), Some("bob"));
            assert!(answers.approved.is_empty());
        }
    }

    #[test]
    fn explicit_revocation_after_a_copied_block_counts() {
        let block = approval_block(7, "fp1");
        let id = question_id(7, "fp1");
        let comments = [
            comment(1, "bot", &block),
            comment(2, "bob", "1 yes"),
            comment(3, "other", &block),
            comment(
                4,
                "bob",
                &format!("<!-- gitoodo:answer v2 id=\"{id}\" -->\n1 no"),
            ),
        ];
        let answers = collect_question_answers(&comments, "bot", 7, "fp1", &trusted(&["bob"]));
        assert_eq!(answers.rejected_by.as_deref(), Some("bob"));
        assert!(answers.approved.is_empty());
    }

    #[test]
    fn provisional_actions_wait_for_the_review_to_finish() {
        for action in ["waits", "blocks"] {
            let policy = parse(&format!("mode: enforce\nrules:\n  - purpose: Docs\n    paths: [docs/]\n    seats: 0\n    gitoodo: merges\n    override:\n      - if: review = fail\n        gitoodo: {action}\n")).unwrap();
            let facts = Facts {
                files: vec![FileChange::new("internal-notes", 1, 0)],
                ..Facts::default()
            };
            let decision = decide(&policy, &facts);
            let inputs = Inputs {
                actor: "bot",
                review_pending: true,
                decision: &decision,
                facts: &facts,
                pull: 7,
                head_sha: "head",
                fingerprint: "fp",
                review_fingerprints: &BTreeMap::new(),
                known_fingerprints: &BTreeMap::new(),
                forge_approvals: &[],
                issue_comments: &[],
                teams: &HashMap::new(),
                trusted: &HashSet::new(),
            };
            assert_eq!(check(&inputs), Verdict::ReviewPending);
            let final_verdict = check(&Inputs {
                review_pending: false,
                ..inputs
            });
            assert!(matches!(
                (action, final_verdict),
                ("blocks", Verdict::Blocked { .. }) | ("waits", Verdict::ManualMerge { .. })
            ));
        }
    }

    #[test]
    fn excludes_authors_and_checks_teams() {
        let policy = parse(
            "mode: enforce\nrules:\n  - purpose: Billing\n    paths: [src/billing/]\n    seats: 2\n    from: [\"@acme/finance\"]\n    exclude_authors: true\n",
        )
        .unwrap();
        let facts = Facts {
            files: vec![FileChange::new("src/billing/pay.rs", 20, 2)],
            authors: vec!["alice".into()],
            branch: "main".into(),
            review: Some(true),
        };
        let decision = decide(&policy, &facts);
        let teams = HashMap::from([(
            "acme/finance".to_owned(),
            trusted(&["alice", "bob", "carol"]),
        )]);
        let trusted_set = trusted(&["alice", "bob", "carol", "dave"]);
        let known = BTreeMap::from([("sha1".into(), "fp1".into())]);

        // Author (alice) + non-team member (dave) + 1 finance member (bob) = only 1 valid seat.
        let forge = vec![
            ForgeApproval {
                login: "alice".into(),
                commit_id: "sha1".into(),
                id: "1".into(),
            },
            ForgeApproval {
                login: "dave".into(),
                commit_id: "sha1".into(),
                id: "2".into(),
            },
            ForgeApproval {
                login: "bob".into(),
                commit_id: "sha1".into(),
                id: "3".into(),
            },
        ];
        let verdict = check(&Inputs {
            actor: "bot",
            review_pending: false,
            decision: &decision,
            facts: &facts,
            pull: 7,
            head_sha: "sha1",
            fingerprint: "fp1",
            review_fingerprints: &BTreeMap::new(),
            known_fingerprints: &known,
            forge_approvals: &forge,
            issue_comments: &[],
            teams: &teams,
            trusted: &trusted_set,
        });
        let Verdict::Waiting { missing, .. } = verdict else {
            panic!("expected Waiting, got {verdict:?}");
        };
        assert_eq!(missing.len(), 1);
        assert_eq!(missing[0].needed, 1);
        assert_eq!(missing[0].have, vec!["bob"]);

        // Carol approves through "Fragen an mich" -> now 2 distinct finance non-authors!
        let comments = vec![
            comment(1, "bot", &approval_block(7, "fp1")),
            comment(
                2,
                "carol",
                &format!(
                    "<!-- gitoodo:answer v2 id=\"{}\" -->\n1 yes",
                    question_id(7, "fp1")
                ),
            ),
        ];
        let verdict = check(&Inputs {
            actor: "bot",
            review_pending: false,
            decision: &decision,
            facts: &facts,
            pull: 7,
            head_sha: "sha1",
            fingerprint: "fp1",
            review_fingerprints: &BTreeMap::new(),
            known_fingerprints: &known,
            forge_approvals: &forge,
            issue_comments: &comments,
            teams: &teams,
            trusted: &trusted_set,
        });
        assert!(matches!(verdict, Verdict::Allowed { .. }), "{verdict:?}");
    }

    #[test]
    fn review_without_commit_cannot_prove_which_diff_was_approved() {
        let approval = ForgeApproval {
            login: "bob".into(),
            commit_id: String::new(),
            id: "1".into(),
        };
        let known = BTreeMap::from([("new-head".into(), "new-diff".into())]);
        assert!(!forge_approval_valid(
            &approval,
            "new-head",
            "new-diff",
            &known,
            &BTreeMap::new()
        ));
    }

    #[test]
    fn same_person_via_forge_and_question_counts_once() {
        let policy =
            parse("mode: enforce\nrules:\n  - purpose: Core\n    paths: [src/]\n    seats: 2\n")
                .unwrap();
        let facts = Facts {
            files: vec![FileChange::new("src/lib.rs", 5, 0)],
            authors: vec!["worker".into()],
            branch: "main".into(),
            review: Some(true),
        };
        let decision = decide(&policy, &facts);
        let known = BTreeMap::from([("sha1".into(), "fp1".into())]);
        let forge = vec![ForgeApproval {
            login: "Bob".into(),
            commit_id: "sha1".into(),
            id: "1".into(),
        }];
        let comments = vec![
            comment(1, "bot", &approval_block(9, "fp1")),
            comment(2, "bob", "1 yes"),
        ];
        let verdict = check(&Inputs {
            actor: "bot",
            review_pending: false,
            decision: &decision,
            facts: &facts,
            pull: 9,
            head_sha: "sha1",
            fingerprint: "fp1",
            review_fingerprints: &BTreeMap::new(),
            known_fingerprints: &known,
            forge_approvals: &forge,
            issue_comments: &comments,
            teams: &HashMap::new(),
            trusted: &trusted(&["bob"]),
        });
        let Verdict::Waiting { missing, .. } = verdict else {
            panic!("expected Waiting, got {verdict:?}");
        };
        assert_eq!(missing[0].needed, 1);
    }

    #[test]
    fn diff_change_expires_approvals_while_same_diff_rebase_keeps_them() {
        let policy =
            parse("mode: enforce\nrules:\n  - purpose: Guard\n    paths: [src/]\n    seats: 1\n")
                .unwrap();
        let facts = Facts {
            files: vec![FileChange::new("src/lib.rs", 5, 0)],
            authors: vec!["worker".into()],
            branch: "main".into(),
            review: Some(true),
        };
        let decision = decide(&policy, &facts);
        let forge = vec![ForgeApproval {
            login: "bob".into(),
            commit_id: "sha1".into(),
            id: "1".into(),
        }];
        let t = trusted(&["bob"]);

        // Rebase to sha2 with the SAME fingerprint -> approval stays valid!
        let known_same = BTreeMap::from([
            ("sha1".into(), "fp-a".into()),
            ("sha2".into(), "fp-a".into()),
        ]);
        let verdict = check(&Inputs {
            actor: "bot",
            review_pending: false,
            decision: &decision,
            facts: &facts,
            pull: 3,
            head_sha: "sha2",
            fingerprint: "fp-a",
            review_fingerprints: &BTreeMap::new(),
            known_fingerprints: &known_same,
            forge_approvals: &forge,
            issue_comments: &[],
            teams: &HashMap::new(),
            trusted: &t,
        });
        assert!(matches!(verdict, Verdict::Allowed { .. }), "{verdict:?}");

        // Push to sha3 with a DIFFERENT fingerprint -> approval expires!
        let known_diff = BTreeMap::from([
            ("sha1".into(), "fp-a".into()),
            ("sha3".into(), "fp-b".into()),
        ]);
        let old_comments = vec![
            comment(1, "bot", &approval_block(3, "fp-a")),
            comment(2, "bob", "1 yes"),
        ];
        let verdict = check(&Inputs {
            actor: "bot",
            review_pending: false,
            decision: &decision,
            facts: &facts,
            pull: 3,
            head_sha: "sha3",
            fingerprint: "fp-b",
            review_fingerprints: &BTreeMap::new(),
            known_fingerprints: &known_diff,
            forge_approvals: &forge,
            issue_comments: &old_comments,
            teams: &HashMap::new(),
            trusted: &t,
        });
        let Verdict::Waiting {
            missing, expired, ..
        } = verdict
        else {
            panic!("expected Waiting after diff change, got {verdict:?}");
        };
        assert_eq!(missing[0].needed, 1);
        assert_eq!(expired, vec!["bob"]);
    }

    #[test]
    fn no_answer_rejects_and_waits_action_returns_manual_merge() {
        let policy = parse(
            "mode: enforce\nrules:\n  - purpose: Infra\n    paths: [infra/]\n    seats: 1\n    gitoodo: waits\n",
        )
        .unwrap();
        let facts = Facts {
            files: vec![FileChange::new("infra/main.tf", 5, 0)],
            authors: vec!["worker".into()],
            branch: "main".into(),
            review: Some(true),
        };
        let decision = decide(&policy, &facts);
        let t = trusted(&["bob"]);

        // "no" rejects
        let comments_no = vec![
            comment(1, "bot", &approval_block(5, "fp1")),
            comment(2, "bob", "1 nein"),
        ];
        let verdict = check(&Inputs {
            actor: "bot",
            review_pending: false,
            decision: &decision,
            facts: &facts,
            pull: 5,
            head_sha: "sha1",
            fingerprint: "fp1",
            review_fingerprints: &BTreeMap::new(),
            known_fingerprints: &BTreeMap::new(),
            forge_approvals: &[],
            issue_comments: &comments_no,
            teams: &HashMap::new(),
            trusted: &t,
        });
        assert_eq!(verdict, Verdict::Rejected { by: "bob".into() });

        // "yes" satisfies seat, but Action::Waits yields ManualMerge
        let comments_yes = vec![
            comment(1, "bot", &approval_block(5, "fp1")),
            comment(2, "bob", "1 ja"),
        ];
        let verdict = check(&Inputs {
            actor: "bot",
            review_pending: false,
            decision: &decision,
            facts: &facts,
            pull: 5,
            head_sha: "sha1",
            fingerprint: "fp1",
            review_fingerprints: &BTreeMap::new(),
            known_fingerprints: &BTreeMap::new(),
            forge_approvals: &[],
            issue_comments: &comments_yes,
            teams: &HashMap::new(),
            trusted: &t,
        });
        assert!(
            matches!(verdict, Verdict::ManualMerge { .. }),
            "{verdict:?}"
        );
    }
}
