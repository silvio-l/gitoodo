//! Repository approval policy step in the dispatcher (#2135, `docs/orchestrator/approvals.md`):
//! evaluates `.gitoodo/approvals.yml` (read strictly from the default branch) before every merge,
//! publishes the `gitoodo/approvals` status check and single edited PR note, posts a
//! `kind="approval"` question block on the linked issue when human approval is needed, and
//! respects `mode: observe`, `gitoodo: waits`, and `gitoodo: blocks`.

use super::{Dispatcher, Meta, Pending, now_secs};
use gitoodo_core::alerts::AlertKind;
use gitoodo_core::approvals;
use gitoodo_core::approvals::check::{self, GateAction};
use gitoodo_core::logging::run::End;
use gitoodo_core::orchestration::config::{Config, Rule};
use gitoodo_core::pr_review::store as review_store;
use gitoodo_core::service_rpc::Flag;
use std::collections::HashSet;
use std::time::{Duration, Instant};

/// How often a pull request waiting on approval policy is re-evaluated.
const RECHECK: Duration = Duration::from_secs(30);

/// What the merge round does after the approval policy step.
pub(super) enum ApprovalStep {
    /// Proceed to the merge attempt.
    Proceed,
    /// Hold the merge this round; keep waiting in `self.waiting`.
    Hold,
    /// Entry is settled (handed off to manual-merge watch, or blocked / refused -> `needs-human`).
    Settled,
}

impl Dispatcher {
    /// Evaluates the repository approval policy for `pending` before attempting a merge,
    /// throttled to [`RECHECK`].
    pub(super) async fn approval_step(
        &self,
        config: &Config,
        pending: &mut Pending,
    ) -> ApprovalStep {
        let meta = &pending.meta;
        if !config.rule_on(&meta.account_id, &meta.repo, Rule::MergeGate) {
            // Gitoodo does not merge here at all: the merge round hands the pull request to the
            // manual-merge watch (`try_merge`), and the policy has nothing to hold or ask.
            pending.approval = None;
            return ApprovalStep::Proceed;
        }
        let now = Instant::now();
        if let Some((until, false, _)) = &pending.approval
            && now < *until
        {
            return ApprovalStep::Hold;
        }
        let (step, pin_head) = self.approval_look(config, pending).await;
        pending.approval = match step {
            ApprovalStep::Proceed => Some((now + RECHECK, true, pin_head)),
            ApprovalStep::Hold => Some((now + RECHECK, false, None)),
            ApprovalStep::Settled => None,
        };
        step
    }

    async fn approval_look(
        &self,
        config: &Config,
        pending: &mut Pending,
    ) -> (ApprovalStep, Option<String>) {
        let meta = pending.meta.clone();
        let Ok(target) = self.target_for(config, &meta.account_id, &meta.repo).await else {
            return (ApprovalStep::Hold, None);
        };
        let found = match approvals::read(
            target.adapter.as_ref(),
            &target.repo,
            gitoodo_core::repo_branches::configured_integration(
                config,
                &meta.account_id,
                &meta.repo,
            ),
        )
        .await
        {
            Ok(found) => found,
            Err(err) => {
                tracing::info!(
                    event = "dispatch.approval_unread",
                    issue = %meta.key,
                    error = %err,
                    "target-branch approval policy could not be read"
                );
                return (ApprovalStep::Hold, None);
            }
        };

        let observes = || {
            found
                .as_ref()
                .is_some_and(|file| match approvals::policy::parse(&file.text) {
                    Ok(policy) => policy.mode == approvals::policy::Mode::Observe,
                    Err(broken) => broken.mode == Some(approvals::policy::Mode::Observe),
                })
        };
        let pr_facts = match target.adapter.pull_facts(&target.repo, pending.pull).await {
            Ok(facts) => facts,
            Err(err) => {
                tracing::info!(
                    event = "dispatch.approval_unread",
                    issue = %meta.key,
                    pull = pending.pull,
                    error = %err,
                    "pull request facts could not be read for approval policy"
                );
                // Even in observe mode: without the facts it is unknown whether the pull request
                // changes the policy file, which must be validated before any merge.
                return (ApprovalStep::Hold, None);
            }
        };

        let pr_touches_policy = pr_facts
            .files
            .iter()
            .any(|f| f.paths().any(|p| p == approvals::FILE_PATH));
        if found.is_none() && !pr_touches_policy {
            return (ApprovalStep::Proceed, None);
        }

        let review_settings = config.pr_review_for(&meta.account_id, &meta.repo);
        let (review_result, review_pending) = review_state_for(
            &self.state_dir,
            &meta.key,
            (pending.pull, &pr_facts.head_sha),
            review_settings.mode,
            now_secs() - pending.since,
        );

        let issue_comments = match target
            .adapter
            .list_comments(&target.repo, meta.number, meta.kind())
            .await
        {
            Ok(comments) => comments,
            Err(err) => {
                tracing::info!(issue = %meta.key, error = %err, "issue comments could not be read for approval policy");
                if !observes() {
                    return (ApprovalStep::Hold, None);
                }
                Vec::new()
            }
        };
        let forge_approvals = match target
            .adapter
            .pull_review_approvals(&target.repo, pending.pull)
            .await
        {
            Ok(approvals) => approvals,
            Err(err) => {
                tracing::info!(
                    event = "dispatch.approval_unread",
                    issue = %meta.key,
                    pull = pending.pull,
                    error = %err,
                    "pull request approvals could not be read"
                );
                if !observes() {
                    return (ApprovalStep::Hold, None);
                }
                Vec::new()
            }
        };

        let logins: Vec<&str> = issue_comments
            .iter()
            .map(|c| c.author.as_str())
            .chain(forge_approvals.iter().map(|a| a.login.as_str()))
            .collect();
        let trusted: HashSet<String> = gitoodo_core::orchestration::intake::trusted_people(
            &target,
            config,
            logins.into_iter(),
        )
        .await
        .into_iter()
        .collect();

        let (title, labels, author) = target
            .adapter
            .get_issue(&target.repo, meta.number, meta.kind())
            .await
            .map(|i| (format!("{}\n\n{}", i.title, i.body), i.labels, i.author))
            .unwrap_or_default();
        let locale = config.forge_locale(&meta.account_id, &meta.repo, &title);
        let Some(human_to) = addressee(target.deciders(&labels).decider(), &author) else {
            tracing::warn!(
                event = "dispatch.approval_ask_failed",
                issue = %meta.key,
                pull = pending.pull,
                "nobody to ask for approval: no routing, human, asked login or issue author"
            );
            return (ApprovalStep::Hold, None);
        };

        let req = check::Request {
            key: &meta.key,
            repo: &target.repo,
            pull: pending.pull,
            issue: meta.number,
            policy_file: found.as_ref(),
            review: review_result,
            review_pending,
            human_to: &human_to,
            locale,
            state_dir: &self.state_dir,
            trusted: &trusted,
            issue_comments: &issue_comments,
            pull_facts: Some(&pr_facts),
            forge_approvals: Some(&forge_approvals),
        };

        let outcome = check::evaluate(target.adapter.as_ref(), &req, now_secs()).await;
        self.apply_approval_outcome(config, &target, &meta, pending.pull, outcome)
            .await
    }

    async fn apply_approval_outcome(
        &self,
        config: &Config,
        target: &gitoodo_core::orchestration::Target,
        meta: &Meta,
        pull: u64,
        outcome: Result<GateAction, gitoodo_core::forge::ForgeError>,
    ) -> (ApprovalStep, Option<String>) {
        match outcome {
            Ok(GateAction::Proceed { pin_head }) => (ApprovalStep::Proceed, pin_head),
            Ok(GateAction::Wait { ask }) => {
                if let Some(ask) = ask {
                    match target
                        .adapter
                        .post_comment(&target.repo, meta.number, meta.kind(), &ask.body)
                        .await
                    {
                        Ok(_) => {
                            self.flag_meta(meta, Flag::NeedsHuman).await;
                            self.alert(AlertKind::Question, meta, &ask.summary);
                            tracing::info!(
                                event = "dispatch.approval_asked",
                                issue = %meta.key,
                                pull,
                                id = %ask.id,
                                "approval question posted on the issue"
                            );
                        }
                        Err(err) => {
                            tracing::warn!(
                                event = "dispatch.approval_ask_failed",
                                issue = %meta.key,
                                pull,
                                error = %err,
                                "could not post approval question"
                            );
                        }
                    }
                }
                (ApprovalStep::Hold, None)
            }
            Ok(GateAction::ManualMerge) => {
                tracing::info!(
                    event = "dispatch.approval_manual_merge",
                    issue = %meta.key,
                    pull,
                    "approval policy requires manual merge (gitoodo: waits)"
                );
                self.runs.close("checks.wait", &meta.run_id, End::OK);
                self.runs.open("merge.wait", &meta.run());
                self.finish(config, meta, "approval policy: manual merge")
                    .await;
                self.watch(meta, pull, false);
                (ApprovalStep::Settled, None)
            }
            Ok(GateAction::Block { reason }) => {
                tracing::warn!(
                    event = "dispatch.approval_blocked",
                    issue = %meta.key,
                    pull,
                    reason = %reason,
                    "approval policy blocked the pull request"
                );
                self.alert(AlertKind::MergeFailed, meta, &reason);
                if self.needs_human(meta, &reason).await {
                    (ApprovalStep::Settled, None)
                } else {
                    (ApprovalStep::Hold, None)
                }
            }
            Err(err) => {
                tracing::info!(
                    event = "dispatch.approval_unread",
                    issue = %meta.key,
                    pull,
                    error = %err,
                    "approval policy could not be evaluated; will retry"
                );
                (ApprovalStep::Hold, None)
            }
        }
    }

    /// Adds the approval status check to `style.own_checks` and pins `style.approved_head`
    /// when an enforced approval policy cleared a specific head commit.
    pub(super) fn approval_style(
        &self,
        pending: &Pending,
        style: &mut gitoodo_core::orchestration::dispatch::merge::Style,
    ) {
        let ctx = approvals::STATUS_CONTEXT.to_owned();
        if !style.own_checks.contains(&ctx) {
            style.own_checks.push(ctx);
        }
        style.approved_head = pending
            .approval
            .as_ref()
            .and_then(|(_, _, head)| head.clone());
    }

    /// Drops the stored approval record after a merge and records who performed it.
    pub(super) fn forget_approvals(&self, meta: &Meta, by_gitoodo: bool) {
        if let Err(err) = approvals::store::clear(&self.state_dir, &meta.key) {
            tracing::warn!(
                event = "dispatch.approvals_unwritable",
                issue = %meta.key,
                error = %err,
                "approval record not writable"
            );
        }
        self.settle_observation(meta, approvals::observe::Outcome::Merged { by_gitoodo });
    }

    /// Records what actually happened to the pull request beside what an observed approval
    /// policy would have decided (#2388); without an open observation nothing changes.
    pub(super) fn settle_observation(&self, meta: &Meta, outcome: approvals::observe::Outcome) {
        let now = time::OffsetDateTime::now_utc().unix_timestamp();
        if let Err(err) = approvals::observe::settle(&self.state_dir, &meta.key, outcome, now) {
            tracing::warn!(
                event = "dispatch.approvals_unwritable",
                issue = %meta.key,
                error = %err,
                "approval observation not writable"
            );
        }
    }
}

/// Who an approval question goes to, like every other question (#704, #1511): the person who
/// decides (`decider`: the first routing rule whose label the issue carries, the repo's `human`,
/// the account's asked login), else the issue's `author`. `None` when nobody is known: a block
/// with the addressee placeholder would mention nobody and still count as asked.
pub(super) fn addressee(decider: Option<&str>, author: &str) -> Option<String> {
    [decider.unwrap_or_default(), author]
        .into_iter()
        .map(|login| login.trim().trim_start_matches('@'))
        .find(|login| !login.is_empty())
        .map(str::to_owned)
}

/// Maps the stored PR review record (#2134) for `pull`/`head` to `(result, still_pending)`:
/// - `result`: `Some(true)` = passed, `Some(false)` = reviewed with open important findings,
///   `None` = unknown.
/// - `still_pending`: `true` when the repository's review is switched on and has not yet
///   produced a final outcome (reviewed or failed) for `head`, and the merge still waits for
///   it. After the "report only" wait (`waited` seconds since the merge waits, see
///   [`review_store::report_wait_over`]) the review gate lets the merge through and starts no
///   review for a new head, so nothing is pending any more: the policy falls back to its
///   stricter result instead of waiting for a review that never comes.
fn review_state_for(
    state_dir: &std::path::Path,
    key: &str,
    (pull, head): (u64, &str),
    mode: gitoodo_core::pr_review::Mode,
    waited: i64,
) -> (Option<bool>, bool) {
    if mode == gitoodo_core::pr_review::Mode::Off || head.is_empty() {
        return (None, false);
    }
    let awaits = !review_store::report_wait_over(mode, waited);
    let Some(record) = review_store::get(state_dir, key) else {
        return (None, awaits);
    };
    if record.pull != pull || record.head != head {
        return (None, awaits);
    }
    match record.outcome {
        review_store::Outcome::Reviewed => (Some(record.passed(head)), false),
        review_store::Outcome::Failed { .. } => (None, false),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gitoodo_core::pr_review::{Level, Mode};
    use review_store::{REPORT_WAIT_SECS, Record};

    const KEY: &str = "a/o/r#1";

    #[test]
    fn an_approval_question_without_human_or_asked_login_goes_to_the_author() {
        use gitoodo_core::orchestration::config::{RepoConfig, Route};
        let mut config = Config::default();
        config
            .set_repo_options("a", "o/r", Some("hum"), true, false)
            .unwrap();
        let mut repo = config.repo("a", "o/r").cloned().unwrap();
        repo.human = None;
        let decider = |repo: &RepoConfig, labels: &[String], asked: Option<&str>| {
            gitoodo_core::addressee::Deciders::of(Some(repo), labels, asked)
                .decider()
                .map(str::to_owned)
        };
        // Nobody configured: the issue's author, never the placeholder.
        assert_eq!(
            addressee(decider(&repo, &[], None).as_deref(), "ann").as_deref(),
            Some("ann")
        );
        assert_eq!(addressee(decider(&repo, &[], None).as_deref(), " "), None);
        // The asked login, then the repo's human, then a routing rule by label win.
        assert_eq!(
            addressee(decider(&repo, &[], Some("ask")).as_deref(), "ann").as_deref(),
            Some("ask")
        );
        repo.human = Some("hum".into());
        repo.routes.push(Route {
            label: "billing".into(),
            to: "bea".into(),
        });
        assert_eq!(
            addressee(decider(&repo, &[], Some("ask")).as_deref(), "ann").as_deref(),
            Some("hum")
        );
        assert_eq!(
            addressee(decider(&repo, &["billing".into()], None).as_deref(), "ann").as_deref(),
            Some("bea")
        );
    }

    #[test]
    fn a_missing_review_is_pending_until_the_report_wait_is_over() {
        let dir = tempfile::tempdir().unwrap();
        let at = (7, "h2");
        assert_eq!(
            review_state_for(dir.path(), KEY, at, Mode::Report, 0),
            (None, true)
        );
        // After the wait the review gate merges without a review for the new head: the
        // policy must not wait for one that never starts.
        assert_eq!(
            review_state_for(dir.path(), KEY, at, Mode::Report, REPORT_WAIT_SECS),
            (None, false)
        );
        // Must-pass never lets the merge through without a review.
        assert_eq!(
            review_state_for(dir.path(), KEY, at, Mode::Require, REPORT_WAIT_SECS * 10),
            (None, true)
        );

        // A record of an older head counts as missing as well.
        let old = Record {
            head: "h1".into(),
            outcome: review_store::Outcome::Reviewed,
            ..Record::new(7, Level::Standard, 100)
        };
        review_store::put(dir.path(), KEY, old).unwrap();
        assert_eq!(
            review_state_for(dir.path(), KEY, at, Mode::Report, REPORT_WAIT_SECS),
            (None, false)
        );
        assert_eq!(
            review_state_for(dir.path(), KEY, at, Mode::Report, 60),
            (None, true)
        );
        assert_eq!(
            review_state_for(dir.path(), KEY, (7, "h1"), Mode::Report, 60),
            (Some(true), false)
        );
    }
}
