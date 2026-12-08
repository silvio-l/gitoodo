//! End-to-end approval policy evaluation for one pull request (#2135): reads the default-branch
//! policy, validates any change to `.gitoodo/approvals.yml` inside the pull request, counts forge
//! and "Asked of me" approvals, publishes the `gitoodo/approvals` status check and single edited
//! PR note, and prepares the `kind="approval"` question block when a human must decide.

use super::count::{self, Missing, Verdict};
use super::eval::{self, Source};
use super::policy::{self, Broken, Mode};
use super::store::{self, Record};
use super::texts::{self, fill};
use super::{
    FILE_PATH, Facts, ForgeApproval, Found, NOTE_MARKER, PullFacts, STATUS_CONTEXT, question_id,
};
use crate::authorship::AUTO_MARKER;
use crate::forge::review::CommitStatus;
use crate::forge::{ForgeAdapter, ForgeError};
use crate::forge_language::Locale;
use crate::model::{Comment, IssueKind, Repo};
use crate::pr_review::report::StatusState;
use crate::question::BlockKind;
use crate::question_render::{AskQuestion, AskSpec, render_in};
use std::collections::{HashMap, HashSet};
use std::path::Path;

/// Validation result of `.gitoodo/approvals.yml` inside the pull request itself.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PrPolicyCheck {
    /// Pull request does not touch `.gitoodo/approvals.yml`.
    Unchanged,
    /// Pull request changes `.gitoodo/approvals.yml` and it parses cleanly (applies after merge).
    Valid,
    /// Pull request changes `.gitoodo/approvals.yml` and it has parse errors.
    Broken(Broken),
}

/// An `approval` question block ready to post on the linked issue.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ApprovalAsk {
    pub id: String,
    pub body: String,
    pub summary: String,
}

/// What the dispatcher should do after evaluating the approval policy.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GateAction {
    /// Merge may proceed. `pin_head` is `Some(head_sha)` when the merge depends on the inspected
    /// exact head (so auto-merge is skipped and a moved head waits for re-evaluation): an enforced
    /// policy cleared it, or the pull request changes the policy file and that version was
    /// validated (also in `mode: observe`). `None` keeps today's merge path unchanged.
    Proceed { pin_head: Option<String> },
    /// Waiting for human approvals (or a review result that an override depends on).
    /// `ask` is `Some` the first time this diff fingerprint needs a human question block.
    Wait { ask: Option<ApprovalAsk> },
    /// All approvals are satisfied, but `gitoodo: waits` requires a human to merge manually.
    ManualMerge,
    /// Blocked (`gitoodo: blocks`), explicitly refused (`no`), or broken enforced/PR policy.
    Block { reason: String },
}

/// Inputs for [`evaluate`].
pub struct Request<'a> {
    pub key: &'a str,
    pub repo: &'a Repo,
    pub pull: u64,
    pub issue: u64,
    pub policy_file: Option<&'a Found>,
    /// Result of Gitoodo's own PR review for the current head (if any).
    pub review: Option<bool>,
    /// Whether Gitoodo's own PR review is still expected to produce a result for this head.
    /// When `false` (review off, or already failed), an undecided `review` condition falls back to
    /// its stricter outcome right away and asks a human instead of waiting forever.
    pub review_pending: bool,
    /// Addressee login for a new `kind="approval"` question block.
    pub human_to: &'a str,
    pub locale: Locale,
    pub state_dir: &'a Path,
    pub trusted: &'a HashSet<String>,
    /// Issue comments (for reading answers to `pr-approval-*` blocks).
    pub issue_comments: &'a [Comment],
    /// Pre-fetched pull request facts (avoids reading the PR twice when the caller already did).
    pub pull_facts: Option<&'a PullFacts>,
    /// Pre-fetched forge approvals (avoids reading reviews twice when the caller already did).
    pub forge_approvals: Option<&'a [ForgeApproval]>,
}

/// Evaluates the approval policy for `req`, updates the PR note and `gitoodo/approvals` status
/// check, persists the record, and returns what the dispatcher should do.
///
/// # Errors
/// Forge read failure (pull facts or approvals could not be read).
pub async fn evaluate(
    adapter: &dyn ForgeAdapter,
    req: &Request<'_>,
    now: i64,
) -> Result<GateAction, ForgeError> {
    let fetched_facts;
    let pr_facts = match req.pull_facts {
        Some(f) => f,
        None => {
            fetched_facts = adapter.pull_facts(req.repo, req.pull).await?;
            &fetched_facts
        }
    };
    let pr_touches_policy = pr_facts
        .files
        .iter()
        .any(|f| f.paths().any(|p| p == FILE_PATH));

    // No policy on default branch and PR does not touch the policy file: everything stays as
    // before (no pinned head, so the forge's auto-merge keeps working).
    if req.policy_file.is_none() && !pr_touches_policy {
        return Ok(GateAction::Proceed { pin_head: None });
    }

    let pr_check = if pr_touches_policy {
        validate_pr_policy(adapter, req.repo, &pr_facts.head_sha).await?
    } else {
        PrPolicyCheck::Unchanged
    };

    let mut record = store::get(req.state_dir, req.key)
        .filter(|r| r.pull == req.pull)
        .unwrap_or_else(|| Record::new(req.pull, now));
    record.at = now;

    // Case 1: no default-branch policy yet, only PR validation of a newly added policy file.
    let Some(found) = req.policy_file else {
        return handle_new_policy_only(adapter, req, &pr_facts.head_sha, &pr_check, &mut record)
            .await;
    };

    // Case 2: default-branch policy is broken.
    let parsed = match policy::parse(&found.text) {
        Ok(p) => p,
        Err(broken) => {
            return handle_broken_default(
                adapter,
                req,
                found,
                &broken,
                &pr_facts.head_sha,
                &pr_check,
                &mut record,
            )
            .await;
        }
    };

    let facts = Facts {
        files: pr_facts.files.clone(),
        authors: pr_facts.authors.clone(),
        branch: pr_facts.base_branch.clone(),
        review: req.review,
    };
    let decision = eval::decide(&parsed, &facts);
    let fetched_approvals;
    let forge_approvals = match req.forge_approvals {
        Some(a) => a,
        None => {
            fetched_approvals = adapter.pull_review_approvals(req.repo, req.pull).await?;
            &fetched_approvals
        }
    };
    let teams = resolve_teams(adapter, req.repo, &decision).await;

    let actor = match adapter.current_user().await {
        Ok(user) => user.login,
        Err(err) if parsed.mode == Mode::Observe => {
            tracing::info!(error = %err, "approval question author could not be verified");
            String::new()
        }
        Err(err) => return Err(err),
    };
    record.bind_reviews(forge_approvals, &pr_facts.head_sha, &pr_facts.fingerprint);
    let verdict = count::check(&count::Inputs {
        actor: &actor,
        review_pending: req.review_pending,
        decision: &decision,
        facts: &facts,
        pull: req.pull,
        head_sha: &pr_facts.head_sha,
        fingerprint: &pr_facts.fingerprint,
        known_fingerprints: &record.fingerprints,
        review_fingerprints: &record.review_fingerprints,
        forge_approvals,
        issue_comments: req.issue_comments,
        teams: &teams,
        trusted: req.trusted,
    });

    let note = render_note(found, parsed.mode, &verdict, &pr_check, req.locale);
    let (status_state, status_desc) = render_status(parsed.mode, &verdict, &pr_check, req.locale);
    publish_note_and_status(
        adapter,
        req.repo,
        req.pull,
        &pr_facts.head_sha,
        &note,
        status_state,
        &status_desc,
        &mut record,
    )
    .await;

    let action = decide_action(
        parsed.mode,
        &verdict,
        &pr_check,
        req,
        &facts,
        &pr_facts.head_sha,
        &pr_facts.fingerprint,
        &actor,
    );
    let _ = store::put(req.state_dir, req.key, record);
    // Observation report (#2388): only observe mode collects; an enforcing policy drops a
    // still open observation, since its outcome no longer tells about the observed rules.
    let observed = if parsed.mode == Mode::Observe {
        super::observe::note(req.state_dir, req.key, req.pull, &verdict, now)
    } else {
        super::observe::drop_open(req.state_dir, req.key, now)
    };
    if let Err(err) = observed {
        tracing::warn!(error = %err, "approval observation could not be saved");
    }
    Ok(action)
}

async fn validate_pr_policy(
    adapter: &dyn ForgeAdapter,
    repo: &Repo,
    head_sha: &str,
) -> Result<PrPolicyCheck, ForgeError> {
    Ok(match adapter.file_at(repo, FILE_PATH, head_sha).await? {
        Some(file) => match policy::parse(&file.content) {
            Ok(_) => PrPolicyCheck::Valid,
            Err(broken) => PrPolicyCheck::Broken(broken),
        },
        None => PrPolicyCheck::Unchanged,
    })
}

async fn resolve_teams(
    adapter: &dyn ForgeAdapter,
    repo: &Repo,
    decision: &eval::Decision,
) -> HashMap<String, HashSet<String>> {
    let mut teams = HashMap::new();
    for req in &decision.requirements {
        for entry in &req.from {
            let clean = entry.trim().trim_start_matches('@').to_ascii_lowercase();
            if !clean.contains('/') || teams.contains_key(&clean) {
                continue;
            }
            let members: HashSet<String> = adapter
                .team_members(repo, &clean)
                .await
                .unwrap_or_default()
                .into_iter()
                .map(|m| m.to_ascii_lowercase())
                .collect();
            teams.insert(clean, members);
        }
    }
    teams
}

async fn handle_new_policy_only(
    adapter: &dyn ForgeAdapter,
    req: &Request<'_>,
    head_sha: &str,
    pr_check: &PrPolicyCheck,
    record: &mut Record,
) -> Result<GateAction, ForgeError> {
    let w = texts::texts(req.locale);
    let (state, desc, note, action) = match pr_check {
        PrPolicyCheck::Unchanged => return Ok(GateAction::Proceed { pin_head: None }),
        PrPolicyCheck::Valid => (
            StatusState::Success,
            w.status_pr_policy_valid.to_owned(),
            format!(
                "{NOTE_MARKER}\n### {}\n\n{}\n\n{AUTO_MARKER}",
                w.note_heading, w.pr_policy_valid_note
            ),
            GateAction::Proceed {
                pin_head: Some(head_sha.to_owned()),
            },
        ),
        PrPolicyCheck::Broken(broken) => {
            let list = format_problems(broken);
            (
                StatusState::Failure,
                w.status_broken_pr_policy.to_owned(),
                format!(
                    "{NOTE_MARKER}\n### {}\n\n{}\n\n{list}\n\n{AUTO_MARKER}",
                    w.note_heading, w.pr_policy_broken_head
                ),
                GateAction::Block {
                    reason: format!("{}: {}", w.status_broken_pr_policy, first_problem(broken)),
                },
            )
        }
    };
    publish_note_and_status(
        adapter, req.repo, req.pull, head_sha, &note, state, &desc, record,
    )
    .await;
    let _ = store::put(req.state_dir, req.key, record.clone());
    Ok(action)
}

async fn handle_broken_default(
    adapter: &dyn ForgeAdapter,
    req: &Request<'_>,
    found: &Found,
    broken: &Broken,
    head_sha: &str,
    pr_check: &PrPolicyCheck,
    record: &mut Record,
) -> Result<GateAction, ForgeError> {
    let w = texts::texts(req.locale);
    let observe = broken.mode == Some(Mode::Observe);
    let mut lines = vec![
        NOTE_MARKER.to_owned(),
        format!("### {}", w.note_heading),
        String::new(),
    ];
    if observe {
        lines.push(w.observe_banner.to_owned());
        lines.push(String::new());
    }
    lines.push(w.broken_default_head.to_owned());
    lines.push(String::new());
    lines.push(format_problems(broken));
    append_pr_policy_check(&mut lines, pr_check, w);
    lines.push(String::new());
    lines.push(fill(
        w.source_footer,
        &[("path", &found.path), ("branch", &found.branch)],
    ));
    lines.push(String::new());
    lines.push(AUTO_MARKER.to_owned());
    let note = lines.join("\n");
    let (state, desc) = if matches!(pr_check, PrPolicyCheck::Broken(_)) {
        (StatusState::Failure, clip_status(w.status_broken_pr_policy))
    } else if observe {
        (
            StatusState::Success,
            clip_status(&format!(
                "{}{}",
                w.mode_observe_prefix, w.status_broken_policy
            )),
        )
    } else {
        (StatusState::Error, clip_status(w.status_broken_policy))
    };
    publish_note_and_status(
        adapter, req.repo, req.pull, head_sha, &note, state, &desc, record,
    )
    .await;
    let _ = store::put(req.state_dir, req.key, record.clone());
    if let PrPolicyCheck::Broken(problem) = pr_check {
        Ok(GateAction::Block {
            reason: format!("{}: {}", w.status_broken_pr_policy, first_problem(problem)),
        })
    } else if observe {
        Ok(GateAction::Proceed {
            pin_head: validated_pin(pr_check, head_sha),
        })
    } else {
        Ok(GateAction::Block {
            reason: format!("{}: {}", w.status_broken_policy, first_problem(broken)),
        })
    }
}

#[expect(
    clippy::too_many_arguments,
    reason = "internal helper bundling forge evaluation state"
)]
fn decide_action(
    mode: Mode,
    verdict: &Verdict,
    pr_check: &PrPolicyCheck,
    req: &Request<'_>,
    facts: &Facts,
    head_sha: &str,
    fingerprint: &str,
    actor: &str,
) -> GateAction {
    if let PrPolicyCheck::Broken(broken) = pr_check {
        let w = texts::texts(req.locale);
        return GateAction::Block {
            reason: format!("{}: {}", w.status_broken_pr_policy, first_problem(broken)),
        };
    }
    if mode == Mode::Observe {
        return GateAction::Proceed {
            pin_head: validated_pin(pr_check, head_sha),
        };
    }
    match verdict {
        Verdict::ReviewPending => GateAction::Wait { ask: None },
        Verdict::Allowed { .. } => GateAction::Proceed {
            pin_head: Some(head_sha.to_owned()),
        },
        Verdict::ManualMerge { .. } => GateAction::ManualMerge,
        Verdict::Blocked { source } => {
            let w = texts::texts(req.locale);
            let why = source_text(source.as_ref(), w);
            GateAction::Block {
                reason: fill(w.status_blocked, &[("reason", &why)]),
            }
        }
        Verdict::Rejected { by } => {
            let w = texts::texts(req.locale);
            GateAction::Block {
                reason: fill(w.status_rejected, &[("by", by)]),
            }
        }
        Verdict::Waiting {
            missing,
            waits_for_review,
            ..
        } => {
            // If an override depends on the AI review result and that review is still pending,
            // wait for it before asking a human. Once the review is off or finished/failed,
            // fall back to the stricter outcome and ask.
            let id = question_id(req.pull, fingerprint);
            let already_asked = has_block(req.issue_comments, &id, req.pull, actor);
            let defer_for_review = *waits_for_review && req.review_pending;
            let ask = if defer_for_review || already_asked {
                None
            } else {
                build_question(req, facts, missing, &id)
            };
            GateAction::Wait { ask }
        }
    }
}

/// In `mode: observe` the merge stays as before, except when the pull request changes the
/// policy file: then only the validated head may be merged, so a later push with a broken
/// policy waits for its own validation instead of riding on an earlier pass.
fn validated_pin(pr_check: &PrPolicyCheck, head_sha: &str) -> Option<String> {
    matches!(pr_check, PrPolicyCheck::Valid).then(|| head_sha.to_owned())
}

fn has_block(comments: &[Comment], id: &str, pull: u64, actor: &str) -> bool {
    comments.iter().any(|c| {
        c.author.eq_ignore_ascii_case(actor)
            && crate::question::parse_questions(&c.body)
                .iter()
                .any(|b| count::approval_block_matches(b, id, pull))
    })
}

fn build_question(
    req: &Request<'_>,
    facts: &Facts,
    missing: &[Missing],
    id: &str,
) -> Option<ApprovalAsk> {
    let w = texts::texts(req.locale);
    let added: u64 = facts.files.iter().map(|f| f.added).sum();
    let removed: u64 = facts.files.iter().map(|f| f.removed).sum();
    let sample = facts
        .files
        .iter()
        .take(3)
        .map(|f| f.path.as_str())
        .collect::<Vec<_>>()
        .join(", ");
    let diff_line = fill(
        w.ask_diff_summary,
        &[
            ("pull", &req.pull.to_string()),
            ("files", &facts.files.len().to_string()),
            ("added", &added.to_string()),
            ("removed", &removed.to_string()),
            ("sample", &sample),
        ],
    );
    let review_line = match facts.review {
        Some(true) => w.ask_review_pass,
        Some(false) => w.ask_review_fail,
        None => w.ask_review_unknown,
    };
    let short_reason = missing
        .first()
        .map(|m| missing_short(m, w))
        .unwrap_or_default();
    let reason_line = fill(w.ask_reason_line, &[("reason", &short_reason)]);

    let spec = AskSpec {
        id: id.to_owned(),
        to: req.human_to.to_owned(),
        name: None,
        context: vec![diff_line, review_line.to_owned(), reason_line],
        deadline: None,
        questions: vec![AskQuestion {
            text: fill(w.ask_question, &[("pull", &req.pull.to_string())]),
            kind: "yesno".to_owned(),
            options: Vec::new(),
            recommendation: None,
        }],
    };
    let block = render_in(&spec, BlockKind::Approval, req.locale).ok()?;
    let mut detail = vec![fill(w.ask_intro, &[("pull", &req.pull.to_string())])];
    for m in missing {
        detail.push(format!("- {}", missing_bullet(m, w)));
    }
    let body = format!("{}\n\n{block}", detail.join("\n"));
    Some(ApprovalAsk {
        id: id.to_owned(),
        body,
        summary: short_reason,
    })
}

#[expect(
    clippy::too_many_arguments,
    reason = "internal helper bundling forge evaluation state"
)]
async fn publish_note_and_status(
    adapter: &dyn ForgeAdapter,
    repo: &Repo,
    pull: u64,
    head_sha: &str,
    note: &str,
    state: StatusState,
    description: &str,
    record: &mut Record,
) {
    if record.last_note != note {
        let mut updated = false;
        if let Ok(comments) = adapter.list_comments(repo, pull, IssueKind::Pull).await
            && let Ok(actor) = adapter.current_user().await
            && let Some(prev) = comments.iter().rev().find(|comment| {
                comment.author.eq_ignore_ascii_case(&actor.login)
                    && comment.body.lines().next() == Some(NOTE_MARKER)
                    && comment.body.ends_with(AUTO_MARKER)
            })
            && adapter
                .edit_comment(repo, pull, IssueKind::Pull, prev.id, note)
                .await
                .is_ok()
        {
            record.note_id = Some(prev.id);
            record.note_url = prev.html_url.clone();
            updated = true;
        }
        if !updated
            && let Ok(posted) = adapter
                .post_comment(repo, pull, IssueKind::Pull, note)
                .await
        {
            record.note_id = Some(posted.id);
            record.note_url = posted.html_url;
            updated = true;
        }
        if updated {
            record.last_note = note.to_owned();
        }
    }

    let status_key = format!("{head_sha}|{state:?}|{description}");
    if record.last_status != status_key {
        let status = CommitStatus {
            context: STATUS_CONTEXT.to_owned(),
            state,
            description: description.to_owned(),
            target_url: record.note_url.clone(),
        };
        if adapter
            .set_commit_status(repo, head_sha, &status)
            .await
            .is_ok()
        {
            record.last_status = status_key;
        }
    }
}

/// Renders the `(StatusState, description)` for `gitoodo/approvals`.
#[must_use]
pub fn render_status(
    mode: Mode,
    verdict: &Verdict,
    pr_check: &PrPolicyCheck,
    locale: Locale,
) -> (StatusState, String) {
    let w = texts::texts(locale);
    if matches!(pr_check, PrPolicyCheck::Broken(_)) {
        return (StatusState::Failure, clip_status(w.status_broken_pr_policy));
    }
    let (raw_state, raw_desc) = match verdict {
        Verdict::ReviewPending => (StatusState::Pending, w.ask_review_unknown.to_owned()),
        Verdict::Allowed { unreviewed, .. } if !unreviewed.is_empty() => (
            StatusState::Success,
            format!(
                "{}{}",
                w.status_allowed,
                fill(
                    w.status_unreviewed,
                    &[("count", &unreviewed.count.to_string())]
                )
            ),
        ),
        Verdict::Allowed { .. } => (StatusState::Success, w.status_allowed.to_owned()),
        Verdict::ManualMerge { .. } => (StatusState::Success, w.status_manual.to_owned()),
        Verdict::Waiting { missing, .. } => {
            let reason = missing
                .first()
                .map(|m| missing_short(m, w))
                .unwrap_or_default();
            (
                StatusState::Pending,
                fill(w.status_waiting, &[("reason", &reason)]),
            )
        }
        Verdict::Blocked { source } => {
            let reason = source_text(source.as_ref(), w);
            (
                StatusState::Failure,
                fill(w.status_blocked, &[("reason", &reason)]),
            )
        }
        Verdict::Rejected { by } => (StatusState::Failure, fill(w.status_rejected, &[("by", by)])),
    };
    if mode == Mode::Observe {
        (
            StatusState::Success,
            clip_status(&format!("{}{raw_desc}", w.mode_observe_prefix)),
        )
    } else {
        (raw_state, clip_status(&raw_desc))
    }
}

/// Renders the single edited PR note explaining the approval policy's verdict.
#[must_use]
pub fn render_note(
    found: &Found,
    mode: Mode,
    verdict: &Verdict,
    pr_check: &PrPolicyCheck,
    locale: Locale,
) -> String {
    let w = texts::texts(locale);
    let mut lines = vec![
        NOTE_MARKER.to_owned(),
        format!("### {}", w.note_heading),
        String::new(),
    ];
    if mode == Mode::Observe {
        lines.push(w.observe_banner.to_owned());
        lines.push(String::new());
    }
    match verdict {
        Verdict::ReviewPending => lines.push(w.ask_review_unknown.to_owned()),
        Verdict::Allowed {
            approved,
            unreviewed,
        } => {
            lines.push(w.verdict_allowed.to_owned());
            if !unreviewed.is_empty() {
                let files = unreviewed
                    .files
                    .iter()
                    .map(|f| format!("`{f}`"))
                    .collect::<Vec<_>>()
                    .join(", ");
                let more = unreviewed.count.saturating_sub(unreviewed.files.len());
                let files = if more > 0 {
                    format!("{files} (+{more})")
                } else {
                    files
                };
                lines.push(String::new());
                lines.push(fill(
                    w.note_unreviewed,
                    &[("count", &unreviewed.count.to_string()), ("files", &files)],
                ));
            }
            if !approved.is_empty() {
                lines.push(String::new());
                lines.push(fill(w.approved_by, &[("people", &at_list(approved))]));
            }
        }
        Verdict::ManualMerge { approved, source } => {
            lines.push(w.verdict_manual.to_owned());
            if let Some(src) = source {
                lines.push(format!("- {}", source_text(Some(src), w)));
            }
            if !approved.is_empty() {
                lines.push(String::new());
                lines.push(fill(w.approved_by, &[("people", &at_list(approved))]));
            }
        }
        Verdict::Waiting {
            missing,
            approved,
            expired,
            ..
        } => {
            lines.push(w.verdict_waiting_head.to_owned());
            lines.push(String::new());
            for m in missing {
                lines.push(format!("- {}", missing_bullet(m, w)));
            }
            if !approved.is_empty() {
                lines.push(String::new());
                lines.push(fill(w.approved_by, &[("people", &at_list(approved))]));
            }
            if !expired.is_empty() {
                lines.push(String::new());
                lines.push(fill(w.expired_note, &[("people", &at_list(expired))]));
            }
        }
        Verdict::Blocked { source } => {
            lines.push(w.verdict_blocked.to_owned());
            if let Some(src) = source {
                lines.push(format!("- {}", source_text(Some(src), w)));
            }
        }
        Verdict::Rejected { by } => {
            lines.push(fill(w.verdict_rejected, &[("by", by)]));
        }
    }
    append_pr_policy_check(&mut lines, pr_check, w);
    lines.push(String::new());
    lines.push(fill(
        w.source_footer,
        &[("path", &found.path), ("branch", &found.branch)],
    ));
    lines.push(String::new());
    lines.push(AUTO_MARKER.to_owned());
    lines.join("\n")
}

fn append_pr_policy_check(lines: &mut Vec<String>, pr_check: &PrPolicyCheck, w: &texts::Texts) {
    match pr_check {
        PrPolicyCheck::Unchanged => {}
        PrPolicyCheck::Valid => {
            lines.push(String::new());
            lines.push(w.pr_policy_valid_note.to_owned());
        }
        PrPolicyCheck::Broken(broken) => {
            lines.push(String::new());
            lines.push(w.pr_policy_broken_head.to_owned());
            lines.push(String::new());
            lines.push(format_problems(broken));
        }
    }
}

fn missing_short(m: &Missing, w: &texts::Texts) -> String {
    let people = if m.req.from.is_empty() {
        fill(w.wait_people_any, &[("count", &m.needed.to_string())])
    } else {
        fill(
            w.wait_people_from,
            &[
                ("count", &m.needed.to_string()),
                ("from", &at_list(&m.req.from)),
            ],
        )
    };
    let excl = if m.req.exclude_authors {
        format!(" ({})", w.exclude_authors)
    } else {
        String::new()
    };
    let src = source_text(Some(&m.req.source), w);
    format!("{people}{excl} – {src}")
}

fn missing_bullet(m: &Missing, w: &texts::Texts) -> String {
    let base = missing_short(m, w);
    if m.req.files.is_empty() {
        base
    } else {
        let files = m
            .req
            .files
            .iter()
            .map(|f| format!("`{f}`"))
            .collect::<Vec<_>>()
            .join(", ");
        format!("{base} ({files})")
    }
}

fn source_text(source: Option<&Source>, w: &texts::Texts) -> String {
    match source {
        Some(Source::Rule { purpose, .. }) => fill(w.because_rule, &[("purpose", purpose)]),
        Some(Source::Default) => w.because_default.to_owned(),
        Some(Source::Protected) => w.because_protected.to_owned(),
        None => w.because_default.to_owned(),
    }
}

fn at_list(people: &[String]) -> String {
    people
        .iter()
        .map(|p| format!("@{}", p.trim_start_matches('@')))
        .collect::<Vec<_>>()
        .join(", ")
}

fn format_problems(broken: &Broken) -> String {
    broken
        .problems
        .iter()
        .map(|p| format!("- line {}: {}", p.line, p.message))
        .collect::<Vec<_>>()
        .join("\n")
}

fn first_problem(broken: &Broken) -> String {
    broken
        .problems
        .first()
        .map_or_else(String::new, ToString::to_string)
}

fn clip_status(text: &str) -> String {
    const LIMIT: usize = 140;
    if text.chars().count() <= LIMIT {
        text.to_owned()
    } else {
        let cut: String = text.chars().take(LIMIT - 1).collect();
        format!("{cut}…")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::approvals::eval::{Requirement, Unreviewed};

    fn found() -> Found {
        Found {
            branch: "main".into(),
            path: FILE_PATH.into(),
            text: String::new(),
            sha: None,
        }
    }

    #[test]
    fn status_and_note_name_files_that_went_in_without_approval() {
        let verdict = Verdict::Allowed {
            approved: Vec::new(),
            unreviewed: Unreviewed {
                count: 4,
                files: vec!["src/a.rs".into(), "src/b.rs".into(), "src/c.rs".into()],
            },
        };
        for mode in [Mode::Enforce, Mode::Observe] {
            let (state, desc) =
                render_status(mode, &verdict, &PrPolicyCheck::Unchanged, Locale::De);
            assert_eq!(state, StatusState::Success);
            assert!(desc.contains("4 Datei(en) ohne Freigabe"), "{desc}");
            assert!(desc.chars().count() <= 140, "{desc}");
        }
        let note = render_note(
            &found(),
            Mode::Enforce,
            &verdict,
            &PrPolicyCheck::Unchanged,
            Locale::En,
        );
        assert!(
            note.contains("4 file(s) went in only through the default block without approval"),
            "{note}"
        );
        assert!(
            note.contains("`src/a.rs`, `src/b.rs`, `src/c.rs` (+1)"),
            "{note}"
        );
        // Every language has the texts.
        for locale in Locale::ALL {
            let (_, desc) =
                render_status(Mode::Enforce, &verdict, &PrPolicyCheck::Unchanged, locale);
            assert!(desc.contains('4'), "{locale:?}: {desc}");
        }
        let plain = Verdict::Allowed {
            approved: Vec::new(),
            unreviewed: Unreviewed::default(),
        };
        let (_, desc) = render_status(Mode::Enforce, &plain, &PrPolicyCheck::Unchanged, Locale::En);
        assert_eq!(desc, "Approval policy satisfied – automatic merge allowed");
    }

    #[test]
    fn observe_mode_reports_success_with_prefix_even_when_waiting_or_blocked() {
        let waiting = Verdict::Waiting {
            missing: vec![Missing {
                req: Requirement {
                    seats: 1,
                    from: vec!["alice".into()],
                    exclude_authors: true,
                    source: Source::Rule {
                        purpose: "Billing".into(),
                        override_line: None,
                    },
                    files: vec!["src/billing/pay.rs".into()],
                },
                have: Vec::new(),
                needed: 1,
            }],
            approved: Vec::new(),
            expired: Vec::new(),
            waits_for_review: false,
        };
        let (state, desc) = render_status(
            Mode::Observe,
            &waiting,
            &PrPolicyCheck::Unchanged,
            Locale::De,
        );
        assert_eq!(state, StatusState::Success);
        assert!(desc.starts_with("Beobachtung: "), "{desc}");
        assert!(desc.contains("@alice"), "{desc}");
        assert!(desc.contains("Billing"), "{desc}");

        let (enforce_state, enforce_desc) = render_status(
            Mode::Enforce,
            &waiting,
            &PrPolicyCheck::Unchanged,
            Locale::De,
        );
        assert_eq!(enforce_state, StatusState::Pending);
        assert!(enforce_desc.starts_with("Wartet auf "), "{enforce_desc}");

        let blocked = Verdict::Blocked {
            source: Some(Source::Rule {
                purpose: "Frozen".into(),
                override_line: None,
            }),
        };
        let (obs_block_state, obs_block_desc) = render_status(
            Mode::Observe,
            &blocked,
            &PrPolicyCheck::Unchanged,
            Locale::En,
        );
        assert_eq!(obs_block_state, StatusState::Success);
        assert!(
            obs_block_desc.starts_with("Observe: Blocked"),
            "{obs_block_desc}"
        );
    }

    #[test]
    fn pr_policy_broken_overrides_observe_mode_status_to_failure() {
        let broken = Broken {
            mode: Some(Mode::Observe),
            problems: vec![policy::Problem {
                line: 3,
                message: "`seats` is a whole number from 0 to 10".into(),
            }],
        };
        let (state, _) = render_status(
            Mode::Observe,
            &Verdict::Allowed {
                approved: Vec::new(),
                unreviewed: Unreviewed::default(),
            },
            &PrPolicyCheck::Broken(broken),
            Locale::En,
        );
        assert_eq!(state, StatusState::Failure);
    }

    #[test]
    fn observe_mode_pins_only_a_validated_policy_change() {
        assert_eq!(
            validated_pin(&PrPolicyCheck::Valid, "abc"),
            Some("abc".to_owned())
        );
        assert_eq!(validated_pin(&PrPolicyCheck::Unchanged, "abc"), None);
    }
}
