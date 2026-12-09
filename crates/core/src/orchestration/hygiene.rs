//! Deterministic label-sync rules. Pure label planning is separate from forge effects.

use super::gate::{Gate, RepoGuard, Stamp};
use super::note_texts;
use super::{
    Target, answer_marks,
    config::{Backlog, Config, Profile, Rule},
    dependencies,
    intake::{self, Intake},
};
use crate::forge::{
    ForgeError,
    maintenance::{ManagedIssue, Milestone},
};
use crate::forge_language::Locale;
use crate::isolation::RepoIsolation;
use crate::model::{Comment, Issue, IssueKind, IssueQuery};
use std::collections::BTreeSet;
use time::OffsetDateTime;

use super::catalog::{self, BLOCKED, GITOODO, IN_PROGRESS, NEEDS_HUMAN, READY, STATUSES};

pub(super) fn desired_labels(issue: &Issue, profile: &Profile) -> BTreeSet<String> {
    let mut names = profile.labels(&issue.labels);
    if !issue.open {
        names.retain(|n| !catalog::is_status(n) && n != NEEDS_HUMAN);
        return names;
    }
    // Marker of the classifier; not part of any exclusive group, so it displaces nothing.
    names.insert(GITOODO.into());
    // Exclusive status group: the latest status wins. No status means the issue still waits for
    // the intake (spec 5.3); the classifier sets `ready` or asks, never a legacy marker.
    if let Some(keep) = STATUSES.iter().rev().find(|s| names.contains(**s)).copied() {
        names.retain(|n| !catalog::is_status(n) || n == keep);
    }
    names
}

/// What one reconcile pass leaves: its notices and the repository's milestones as it read them,
/// for the queue's next release (`Writer`'s cache). `milestones` is `None` when the pass created a
/// milestone (or read none), so the cached list is dropped instead of kept stale.
pub(super) struct Reconciled {
    pub notices: Vec<String>,
    pub milestones: Option<Vec<Milestone>>,
}

/// A reconcile pass's hold on the writer's gate (#2316): the pass reads without it and takes
/// its repository only for the writes of one step. Before it writes an issue from its read, it
/// asks whether another writer changed that issue since ([`Self::overtaken`]), and reads it
/// again or leaves it for the next pass.
pub(super) struct Hold<'g> {
    gate: &'g Gate,
    key: String,
    /// Taken before the pass's first read.
    since: Stamp,
    /// The pass's own last write per issue: its own writes overtake nothing.
    own: std::sync::Mutex<std::collections::HashMap<u64, Stamp>>,
}

impl<'g> Hold<'g> {
    pub(super) fn new(gate: &'g Gate, key: String) -> Self {
        Self {
            since: gate.stamp(),
            gate,
            key,
            own: std::sync::Mutex::default(),
        }
    }

    /// Holds the repository for one step's writes.
    pub(super) async fn take(&self) -> RepoGuard<'g> {
        self.gate.checked(&self.key).await
    }

    /// Whether another writer changed issue `number` after the pass read it.
    pub(super) fn overtaken(&self, guard: &RepoGuard<'_>, number: u64) -> bool {
        let own = self
            .own
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .get(&number)
            .copied();
        guard.overtaken(number, own.map_or(self.since, |o| o.max(self.since)))
    }

    /// Notes that the pass wrote (or decided) issue `number` under `guard`.
    pub(super) fn wrote(&self, guard: &RepoGuard<'_>, number: u64) {
        let stamp = guard.wrote(number);
        self.own
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .insert(number, stamp);
    }
}

/// Logs an issue the pass leaves for its next round because another writer changed it.
fn log_overtaken(target: &Target, number: u64, step: &str) {
    tracing::info!(
        event = "classifier.overtaken",
        repo = %target.repo.full_name,
        issue = number,
        step = step,
        "another writer changed the issue since the pass read it; it is read again"
    );
}

pub(super) async fn reconcile(
    target: &Target,
    config: &Config,
    state_dir: Option<&std::path::Path>,
    hold: &Hold<'_>,
) -> Result<Reconciled, ForgeError> {
    // Finish the complete read before the first mutation. A failed read never writes from
    // cached state. Each following operation is idempotent or checked by its forge marker.
    // The reads run without the writer's gate (#2316); each step takes it for its writes and
    // checks first whether another writer changed what it read ([`Hold`]).
    if !target.config.state.writes() {
        return Ok(Reconciled {
            notices: Vec::new(),
            milestones: None,
        });
    }
    let mut issues = target.adapter.managed_issues(&target.repo).await?;
    let milestones = target.adapter.milestones(&target.repo).await?;
    let held = target.adapter.repo_labels(&target.repo).await?;
    let catalog = config.profile.catalog_for(&target.config);
    let mut notices = Vec::new();
    // The pass created a milestone, so the list read above is stale for the queue.
    let mut created = false;
    // Each built-in rule checks its own switch before writing (#347).
    let on = |rule| target.config.rule_writes(rule);
    let labels: Vec<_> = catalog
        .iter()
        .filter(|_| on(Rule::LabelHygiene))
        .map(|desired| (held.iter().find(|l| l.spec.name == desired.name), desired))
        .filter(|(old, desired)| old.is_none_or(|l| &l.spec != *desired))
        .collect();
    if !labels.is_empty() {
        let _guard = hold.take().await;
        for (old, desired) in labels {
            target
                .adapter
                .put_repo_label(&target.repo, old, desired)
                .await?;
        }
    }
    // The bot's login tells the intake which comments are its own questions (spec 5.3); the
    // answer detection and queue care ask it who is trusted (release-gate review H1).
    let mut intake = if on(Rule::LabelHygiene)
        || on(Rule::Milestones)
        || on(Rule::AnswerDetection)
        || on(Rule::QueueCare)
    {
        Some(Intake::new(target.adapter.current_user().await?.login))
    } else {
        None
    };
    // The backlog the maintainer chose to leave alone is not touched at all (#598).
    issues.retain(|i| target.config.backlog_for(i.created_at) != Some(Backlog::New));
    // One issue the forge refuses (a 500 on its assignee or milestone) is logged with its number
    // and skipped; the repo's other issues are still reconciled (#872, docs/robustness.md). Only
    // when every issue fails is the repo itself failing.
    let mut isolation = RepoIsolation::for_issues("classifier.issue_error");
    // A split issue waits for its open parts (#1012); only parts of Gitoodo's own account count.
    let parts = intake.as_ref().map_or_else(Default::default, |intake| {
        let earlier = super::split::earlier_writers(config);
        super::split::open_parts(issues.iter().map(|i| &i.issue), &|login| {
            super::split::is_ours(login, &intake.bot, &earlier)
        })
    });
    // Dependency cycles (#2109, spec 5.5): a split's own edge is settled (the parent no longer
    // waits for that part), any other cycle is asked about on its smallest issue, and an answer
    // takes the chosen edge out.
    let mut parts = parts;
    if on(Rule::QueueCare)
        && let Some(intake) = intake.as_mut()
    {
        for (parent, part) in
            super::cycle::settle(target, config, intake, &issues, &parts, hold).await?
        {
            if let Some(open) = parts.get_mut(&parent) {
                open.remove(&part);
            }
        }
    }
    for item in &mut issues {
        let number = item.issue.number;
        let waits_for = parts.get(&number).cloned().unwrap_or_default();
        let result = reconcile_held(
            target,
            config,
            hold,
            item,
            (intake.as_mut(), &waits_for),
            state_dir,
        )
        .await;
        isolation.check(&format!("{}#{number}", target.repo.full_name), result);
    }
    isolation.finish(())?;
    if on(Rule::LabelHygiene) {
        mark_pulls(target, &config.profile, hold).await?;
    }
    // The milestone pass and the assignment rules write under one hold of the gate; an issue
    // another writer changed since it was read is read again first (its milestone stays: no
    // other writer moves it).
    let guard = hold.take().await;
    for item in &mut issues {
        if hold.overtaken(&guard, item.issue.number) {
            log_overtaken(target, item.issue.number, "release");
            item.issue = target
                .adapter
                .get_issue(&target.repo, item.issue.number, IssueKind::Issue)
                .await?;
        }
    }
    // Releases that are tagged already are no target of either pass (#3009).
    let published = published_releases(target, config, &milestones).await;
    // The issues as the milestone pass leaves them, for the assignment rules after it.
    let mut after = issues.clone();
    if on(Rule::Milestones)
        && let Some(intake) = intake.as_mut()
    {
        created = reconcile_milestones(
            target,
            config,
            intake,
            &mut after,
            (&milestones, &published),
            &mut notices,
        )
        .await?;
    }
    // The assignment rules (#1143) run with release planning on, also without the milestone
    // rule (then they write only `release:next`), and with the milestone rule for the follow-up
    // template. They replace the fixed follow-up assignment and the `priority:p0` scope.
    if target.config.releases || on(Rule::Milestones) {
        let rules = target.config.effective_release_rules();
        let pass = super::assignment::Pass {
            adapter: target.adapter.as_ref(),
            repo: &target.repo,
            account: &target.config.account_id,
            profile: &config.profile,
            rules: &rules,
            state_dir,
            now: OffsetDateTime::now_utc(),
            milestones: on(Rule::Milestones),
            writers: &target.writers,
            published: &published,
        };
        let applied =
            super::assignment::apply(&pass, &issues, &after, &milestones, &mut notices).await;
        for (number, _) in applied
            .iter()
            .flat_map(|a| a.assigned.iter().chain(&a.joined))
        {
            hold.wrote(&guard, *number);
        }
        applied?;
    }
    for (before, now) in issues.iter().zip(&after) {
        if before.milestone != now.milestone || before.issue.labels != now.issue.labels {
            hold.wrote(&guard, now.issue.number);
        }
    }
    drop(guard);
    if let Some(pending) = intake.as_ref().map(Intake::pending).filter(|n| *n > 0) {
        notices.push(format!(
            "{}: {pending} more questions pending (at most {} per run)",
            target.repo.full_name,
            intake::MAX_POSTS_PER_RUN
        ));
    }
    // Labels outside the catalog are never deleted automatically (spec 5.6).
    Ok(Reconciled {
        notices,
        milestones: (!created).then_some(milestones),
    })
}

async fn issue_comments(
    target: &Target,
    config: &Config,
    issue: &Issue,
) -> Result<Vec<Comment>, ForgeError> {
    if wants_comments(target, config, issue) {
        crate::forge::comment_cache::comments_of(target.adapter.as_ref(), &target.repo, issue).await
    } else {
        Ok(Vec::new())
    }
}

/// [`reconcile_issue`] under the gate: an issue another writer changed since the pass read it
/// is read again first (#2316).
async fn reconcile_held(
    target: &Target,
    config: &Config,
    hold: &Hold<'_>,
    item: &mut ManagedIssue,
    (intake, parts): (Option<&mut Intake>, &BTreeSet<u64>),
    state_dir: Option<&std::path::Path>,
) -> Result<(), ForgeError> {
    let backlog_ready = target.config.backlog_for(item.created_at) == Some(Backlog::Ready);
    let number = item.issue.number;
    let mut comments = issue_comments(target, config, &item.issue).await?;
    let guard = hold.take().await;
    let result = async {
        if hold.overtaken(&guard, number) {
            log_overtaken(target, number, "issue");
            item.issue = target
                .adapter
                .get_issue(&target.repo, number, IssueKind::Issue)
                .await?;
            comments = issue_comments(target, config, &item.issue).await?;
        }
        reconcile_issue(
            target,
            config,
            &mut item.issue,
            comments,
            (intake, parts),
            (backlog_ready, state_dir),
        )
        .await
    }
    .await;
    hold.wrote(&guard, number);
    result
}

/// Adds the `gitoodo` marker to every open pull request that lacks it; other labels stay.
async fn mark_pulls(target: &Target, profile: &Profile, hold: &Hold<'_>) -> Result<(), ForgeError> {
    let query = IssueQuery {
        kind: Some(IssueKind::Pull),
        ..IssueQuery::default()
    };
    let name = profile.name(GITOODO).to_owned();
    let skip_backlog = target.config.backlog == Backlog::New;
    for pull in target.adapter.list_issues(&target.repo, &query).await? {
        // Pull requests carry no creation time here; one not touched since the repo was turned
        // on belongs to the backlog that is left alone (#598).
        if skip_backlog && target.config.in_backlog(pull.updated_at) {
            continue;
        }
        if pull.kind == IssueKind::Pull
            && pull.open
            && !pull.labels.iter().any(|l| profile.canonical(l) == GITOODO)
        {
            // The marker changes no issue the other writers decide on: nothing to check.
            let _guard = hold.take().await;
            target
                .adapter
                .add_labels(
                    &target.repo,
                    pull.number,
                    IssueKind::Pull,
                    std::slice::from_ref(&name),
                )
                .await?;
        }
    }
    Ok(())
}

/// An answer that defers the issue until another one lands (#1792) records that dependency; the
/// issue waits for it instead of going straight back to a worker. True when it was recorded.
async fn defer_answer(
    target: &Target,
    number: u64,
    asked: &Asked,
    (trusted, last): (&[Comment], &Comment),
    config: &Config,
) -> Result<bool, ForgeError> {
    let refs = asked.deferred_until(trusted, last, &target.repo);
    if refs.is_empty() {
        return Ok(false);
    }
    let Ok(recorded) = super::blocked::record_dependency(
        target.adapter.as_ref(),
        &target.repo,
        number,
        &refs,
        "",
        super::blocked::Source::Answer(&last.author),
        &|text: &str| {
            config
                .forge_writing
                .locale(target.config.forge_language, text)
        },
    )
    .await?
    else {
        return Ok(false);
    };
    tracing::info!(event = "orchestrator.answer_deferred", repo = %target.repo.full_name, issue = number, waits_for = %super::blocked::list(&recorded.open, &target.repo), written = recorded.written, "answer defers the issue; dependency recorded");
    Ok(true)
}

/// Whether one of `comments` starts with the note `text` gives in any forge language: a note
/// posted before the language changed is not posted again (#1890).
fn noted(comments: &[Comment], text: impl Fn(Locale) -> String) -> bool {
    let all: Vec<String> = Locale::ALL.into_iter().map(text).collect();
    comments
        .iter()
        .any(|c| all.iter().any(|t| c.body.starts_with(t.as_str())))
}

/// The work was merged while the forge kept the issue open for its dependencies: now they are
/// closed, the issue is done, not ready again. True when it was closed.
async fn close_merged(
    target: &Target,
    config: &Config,
    issue: &mut Issue,
    comments: &[Comment],
) -> Result<bool, ForgeError> {
    let actor = target.adapter.current_user().await?.login;
    if !super::blocked::merged_waiting(
        comments,
        &actor,
        &target.writers,
        &target.repo,
        issue.number,
    ) {
        return Ok(false);
    }
    // In the language on the forge (#1890); a note in any language counts as posted.
    let text = |locale| note_texts::texts(locale).merged_closed.to_owned();
    if !noted(comments, text) {
        let locale = super::intake::locale_for(config, target, issue);
        target
            .adapter
            .post_comment(
                &target.repo,
                issue.number,
                IssueKind::Issue,
                &crate::authorship::mark(&text(locale)),
            )
            .await?;
    }
    target
        .adapter
        .close_issue(&target.repo, issue.number, IssueKind::Issue)
        .await?;
    issue.open = false;
    tracing::info!(event = "orchestrator.merged_closed", repo = %target.repo.full_name, issue = issue.number, "dependencies closed; merged issue closed");
    Ok(true)
}

/// Whether [`reconcile_issue`] reads the comments of `issue`: an open issue that waits for a
/// person, is blocked or waits for the intake.
fn wants_comments(target: &Target, config: &Config, issue: &Issue) -> bool {
    let on = |rule| target.config.rule_writes(rule);
    let original = config.profile.labels(&issue.labels);
    let desired = if on(Rule::LabelHygiene) {
        desired_labels(issue, &config.profile)
    } else {
        original.clone()
    };
    let intake_wanted = on(Rule::LabelHygiene)
        && issue.open
        && !desired.iter().any(|l| catalog::is_status(l))
        && !["stalled", "extern", BLOCKED]
            .iter()
            .any(|l| desired.contains(*l));
    issue.open
        && (original.contains(NEEDS_HUMAN)
            || desired.contains(BLOCKED)
            || intake_wanted
            || unflagged(issue.open, &original))
}

/// A stuck issue without `needs-human` (#2573): its question may stand without the label (the
/// flag after posting failed: a full disk, an unreachable classifier), so its comments are read
/// and [`orphaned_card`] decides.
fn unflagged(open: bool, labels: &BTreeSet<String>) -> bool {
    open && labels.contains(catalog::STALLED) && !labels.contains(NEEDS_HUMAN)
}

/// Whether the newest question card on a stuck, unflagged issue still waits for a person: one of
/// its cards is open, or a person's comment after the newest card is the issue's last comment
/// (the answer arrived while nothing read it). Gitoodo's own comments after an answer (a lease, a
/// new stall notice) mean the answer was already used and the issue stalled again since; so does
/// an answer at or below the answer mark (`mark`): it was acted on already, and flagging it again
/// would leave the issue waiting for an answer nobody is asked for (loam#40).
fn orphaned_card(asked: &Asked, comments: &[Comment], mark: Option<u64>) -> bool {
    let Some((position, _)) = asked.latest.as_ref() else {
        return false;
    };
    if !asked.open.is_empty() {
        return true;
    }
    comments.last().is_some_and(|last| {
        !crate::authorship::is_automated(&last.body)
            && comments.len() > *position
            && answer_marks::fresh(mark, last.id)
    })
}

async fn reconcile_issue(
    target: &Target,
    config: &Config,
    issue: &mut Issue,
    comments: Vec<Comment>,
    (mut intake, parts): (Option<&mut Intake>, &BTreeSet<u64>),
    (backlog_ready, state_dir): (bool, Option<&std::path::Path>),
) -> Result<(), ForgeError> {
    let on = |rule| target.config.rule_writes(rule);
    let original = config.profile.labels(&issue.labels);
    // Without label hygiene the other rules start from the labels the issue already has.
    let mut desired = if on(Rule::LabelHygiene) {
        desired_labels(issue, &config.profile)
    } else {
        original.clone()
    };
    // Intake (spec 5.3, 5.4): an open issue that waits for its first `ready`.
    let intake_wanted = on(Rule::LabelHygiene)
        && issue.open
        && !desired.iter().any(|l| catalog::is_status(l))
        && !["stalled", "extern", BLOCKED]
            .iter()
            .any(|l| desired.contains(*l));
    // What a person wrote before the wait began, or what already ended a wait, ends no later one
    // (`answer_marks`): an earlier intake answer is no answer to a new `needs-human`.
    let key = intake::log_key(target, issue.number);
    let mark = if original.contains(NEEDS_HUMAN) || unflagged(issue.open, &original) {
        answer_marks::mark(state_dir, &key)
    } else {
        None
    };
    let stale = mark.is_some()
        && !answer_marks::newest_by_a_person(&comments)
            .is_some_and(|id| answer_marks::fresh(mark, id));
    let mut outcome = intake::Outcome::default();
    if let (true, false, Some(intake)) = (intake_wanted, stale, intake.as_deref_mut()) {
        outcome = intake::run(
            intake,
            target,
            config,
            issue,
            &comments,
            &mut desired,
            backlog_ready,
        )
        .await?;
    }
    let handled = outcome.handled;
    // The answer the generic detection acts on in this pass: its comment and the outcome.
    let mut detected: Option<(u64, &'static str)> = None;
    // The dependency an answer recorded in this pass is not in `issue.body` yet.
    let mut deferred = false;
    // A question found standing without `needs-human` (#2573).
    let mut orphan = false;
    if issue.open {
        let human = target.config.human.as_deref();
        // Without a contact person or a routing rule the asked human is the login in a card's
        // header (`docs/question-format.md`, "Detecting an answered question"), so answers are
        // detected in every repo.
        // Only trusted people's cards and answers count (release-gate review H1): a stranger
        // can neither post a card naming themselves nor answer one.
        let (card_issue, trusted) = trusted_view(target, config, issue, &comments, intake).await;
        let deciders = target.deciders(&issue.labels);
        let asked = Asked::of(&card_issue, &trusted, human, &deciders);
        // Self-healing (#2573): a question on a stuck issue whose `needs-human` never arrived
        // gets it now, `stalled` goes as when the flag succeeds, and an answer already given
        // acts in this same pass.
        orphan =
            !handled && unflagged(issue.open, &original) && orphaned_card(&asked, &trusted, mark);
        if orphan {
            desired.insert(NEEDS_HUMAN.into());
            desired.remove(catalog::STALLED);
            tracing::warn!(event = "question.flag_restored", component = "question", issue = %key, "a question stood without needs-human; the label is set again");
        }
        let waiting = (original.contains(NEEDS_HUMAN) || orphan) && !handled;
        if waiting {
            detected = detect(
                target,
                issue.number,
                (&comments, &trusted),
                &asked,
                mark,
                &mut desired,
            );
            if let Some((comment, result)) = detected.as_mut()
                && *result == "ready"
                && let Some(last) = trusted.iter().find(|c| c.id == *comment)
                && defer_answer(target, issue.number, &asked, (&trusted, last), config).await?
            {
                desired.remove(READY);
                desired.insert(BLOCKED.into());
                *result = "blocked";
                deferred = true;
            }
            if detected.is_none()
                && asked.open.is_empty()
                && withdrawn_wait_ended(target, &comments).await
            {
                end_withdrawn_wait(&mut desired);
                tracing::info!(event = "question.wait_withdrawn", component = "question", issue = %key, "every question was withdrawn after a delivery; the wait ends");
            }
        }
        // Assignments stay with repos that name someone; without anyone set the cards'
        // mentions already notify the person asked.
        if on(Rule::QueueCare) && (human.is_some() || !target.config.routes.is_empty()) {
            reconcile_assignee(target, issue, &asked, &desired).await?;
        }
        if on(Rule::QueueCare)
            && !deferred
            && desired.contains(BLOCKED)
            && !desired.contains(NEEDS_HUMAN)
            && !desired.contains("extern")
        {
            let refs =
                dependencies::all(target.adapter.as_ref(), issue, &comments, &target.repo).await?;
            // Open parts of a split issue (#1012) keep it blocked like an open dependency.
            if parts.is_empty()
                && dependencies::all_closed(target.adapter.as_ref(), &target.repo, &refs).await?
            {
                desired.remove(BLOCKED);
                if close_merged(target, config, issue, &comments).await? {
                    apply_labels(target, issue, &desired, &config.profile).await?;
                    return Ok(());
                }
                desired.insert(READY.into());
                // Comment before the label change so a lost reply can be recognized on retry. In
                // the language on the forge (#1890); a note in any language counts as posted.
                let text = |locale| {
                    note_texts::fill(note_texts::texts(locale).unblocked, &[("ready", READY)])
                };
                let body = crate::authorship::mark(&text(super::intake::locale_for(
                    config, target, issue,
                )));
                if !noted(&comments, text) {
                    target
                        .adapter
                        .post_comment(&target.repo, issue.number, IssueKind::Issue, &body)
                        .await?;
                }
            }
        }
    }
    if !on(Rule::LabelHygiene) && desired == original {
        return Ok(());
    }
    apply_labels(target, issue, &desired, &config.profile).await?;
    if (original.contains(NEEDS_HUMAN) || orphan)
        && !desired.contains(NEEDS_HUMAN)
        && let Some(newest) = answer_marks::newest_by_a_person(&comments)
    {
        // The wait ended: everything a person wrote up to now has done its work (each answer
        // acts once), also after a restart.
        if let Err(error) = answer_marks::raise(state_dir, &key, newest) {
            tracing::warn!(event = "question.mark_failed", component = "question", issue = %key, error = %error, "the answer may act again");
        }
    }
    if let Some(answer) = &outcome.answered {
        intake::log_intake_answer(&key, &answer.question_id, answer.verdict, Some("ready"));
    }
    if let Some((comment, result)) = detected {
        answer_log::applied(&key, comment, result);
    }
    Ok(())
}

/// Whether the wait of an issue ends because its questions were withdrawn (#2537): the newest
/// withdrawn card names a delivered pull request that is still open and nothing but the
/// resolver's note followed ([`crate::question_retract::delivered_wait`]). The caller checks that
/// no card is open. A forge that cannot say keeps the wait.
async fn withdrawn_wait_ended(target: &Target, comments: &[Comment]) -> bool {
    if !target.config.rule_writes(Rule::AnswerDetection) {
        return false;
    }
    let Some(pull) = crate::question_retract::delivered_wait(comments) else {
        return false;
    };
    matches!(
        target.adapter.pull_state(&target.repo, pull).await,
        Ok(crate::model::PullState::Open)
    )
}

/// Ends a wait whose questions were all withdrawn: `needs-human` goes and, as after an answer, a
/// `stalled` beside it; an issue without a status goes back to `ready`, where the next worker
/// continues on the delivered branch. A status it has (`in-review`) stays.
fn end_withdrawn_wait(desired: &mut BTreeSet<String>) {
    desired.remove(NEEDS_HUMAN);
    desired.remove(catalog::STALLED);
    if !desired.iter().any(|l| catalog::is_status(l)) {
        desired.insert(READY.into());
    }
}

/// The generic answer detection on an issue that waits (`needs-human`) and is not the intake's:
/// the wait ends when the issue's questions are answered and the deciding comment, the last a
/// person wrote, is newer than `mark` ([`answer_marks`]). Edits `desired`; returns the answer's
/// comment and the outcome, or logs once why the wait goes on.
fn detect(
    target: &Target,
    number: u64,
    (comments, trusted): (&[crate::model::Comment], &[crate::model::Comment]),
    asked: &Asked,
    mark: Option<u64>,
    desired: &mut BTreeSet<String>,
) -> Option<(u64, &'static str)> {
    let on = target.config.rule_writes(Rule::AnswerDetection);
    // Gitoodo's own comments (a lease, a status note) are never the answer (#903).
    let answer = asked
        .answered(trusted)
        .then(|| crate::authorship::last_by_a_person(trusted))
        .flatten()
        .map(|c| c.id);
    let fresh = answer.filter(|id| answer_marks::fresh(mark, *id));
    let Some(comment) = fresh.filter(|_| on) else {
        let pending = if !on {
            "detection_off"
        } else if answer.is_some() {
            // Answered before the wait began, or it already ended an earlier wait.
            "answer_used"
        } else if !asked.open.is_empty() {
            "question_open"
        } else if asked.declined(trusted) {
            "declined"
        } else {
            "not_asked"
        };
        answer_log::pending(target, number, comments, pending);
        return None;
    };
    desired.remove(NEEDS_HUMAN);
    desired.remove(BLOCKED);
    // A `stalled` that stayed beside the question would keep the answered issue out of the
    // queue (#2573).
    desired.remove(catalog::STALLED);
    // The answered issue is dispatchable again (spec 6): the next worker continues on its
    // branch. An issue in review stays there.
    let result = if desired.contains(catalog::IN_REVIEW) {
        "review"
    } else {
        desired.retain(|s| !catalog::is_status(s));
        desired.insert(READY.into());
        "ready"
    };
    answer_log::seen(&intake::log_key(target, number), comment);
    Some((comment, result))
}

/// Log lines of the generic answer detection (#749): ids and reasons, never comment texts.
mod answer_log {
    use super::Target;
    use crate::logging::question;
    use crate::model::Comment;
    use std::collections::HashMap;
    use std::sync::{Mutex, PoisonError};

    /// Issues remembered for [`pending`]; beyond it the memory starts over (a line may repeat).
    const REMEMBERED: usize = 4096;

    pub(super) fn seen(issue: &str, comment_id: u64) {
        tracing::info!(
            event = question::ANSWER_SEEN,
            component = "question",
            issue = %issue,
            comment_id,
            via = "detection",
            verdict = "answered",
            "answer recognised"
        );
    }

    pub(super) fn applied(issue: &str, comment_id: u64, outcome: &str) {
        tracing::info!(
            event = question::ANSWER_APPLIED,
            component = "question",
            issue = %issue,
            comment_id,
            via = "detection",
            outcome = %outcome,
            "answer acted on"
        );
    }

    /// A person's reply on a waiting issue that does not count as the answer: logged once per
    /// issue, reply and reason, so "my answer did not land" shows why without a line per poll.
    /// Gitoodo's own comments are no reply.
    pub(super) fn pending(target: &Target, number: u64, comments: &[Comment], reason: &str) {
        let Some(last) = comments.last() else {
            return;
        };
        if crate::authorship::is_automated(&last.body) || last.body.contains("gitoodo:") {
            return;
        }
        let issue = super::intake::log_key(target, number);
        if !first_time(&issue, last.id, reason) {
            return;
        }
        tracing::info!(
            event = question::ANSWER_PENDING,
            component = "question",
            issue = %issue,
            comment_id = last.id,
            reason = %reason,
            "reply does not count as the answer yet"
        );
    }

    fn first_time(issue: &str, comment: u64, reason: &str) -> bool {
        // Per test thread under `cargo test`: parallel tests share issue keys and would
        // otherwise reset each other's memory.
        #[cfg(not(test))]
        static SEEN: Mutex<Option<HashMap<String, (u64, String)>>> = Mutex::new(None);
        #[cfg(test)]
        thread_local! {
            static SEEN: Mutex<Option<HashMap<String, (u64, String)>>> = const { Mutex::new(None) };
        }
        #[cfg(test)]
        return SEEN.with(|seen| remember(seen, issue, comment, reason));
        #[cfg(not(test))]
        remember(&SEEN, issue, comment, reason)
    }

    fn remember(
        seen: &Mutex<Option<HashMap<String, (u64, String)>>>,
        issue: &str,
        comment: u64,
        reason: &str,
    ) -> bool {
        let mut guard = seen.lock().unwrap_or_else(PoisonError::into_inner);
        let map = guard.get_or_insert_with(HashMap::new);
        if map
            .get(issue)
            .is_some_and(|(c, r)| *c == comment && r == reason)
        {
            return false;
        }
        if map.len() >= REMEMBERED {
            map.clear();
        }
        map.insert(issue.to_owned(), (comment, reason.to_owned()));
        true
    }

    #[cfg(test)]
    mod tests {
        #[test]
        fn a_reply_and_reason_are_logged_once() {
            assert!(super::first_time("t/o/r#1", 5, "not_asked"));
            assert!(!super::first_time("t/o/r#1", 5, "not_asked"));
            assert!(super::first_time("t/o/r#1", 5, "question_open"));
            assert!(super::first_time("t/o/r#1", 6, "question_open"));
            assert!(super::first_time("t/o/r#2", 6, "question_open"));
        }
    }
}

/// The issue and comments as the answer detection reads them: comments of trusted people only
/// ([`Intake::is_trusted`]), and the issue body only when its author is trusted. Without an
/// intake (every rule that needs one is off) nothing counts; without cards or comments nobody
/// is looked up.
async fn trusted_view(
    target: &Target,
    config: &Config,
    issue: &Issue,
    comments: &[crate::model::Comment],
    intake: Option<&mut Intake>,
) -> (Issue, Vec<crate::model::Comment>) {
    let mut card_issue = issue.clone();
    let cards_in_body = !crate::question::parse_questions(&issue.body).is_empty();
    let Some(intake) = intake.filter(|_| cards_in_body || !comments.is_empty()) else {
        card_issue.body.clear();
        return (card_issue, Vec::new());
    };
    let logins = comments
        .iter()
        .map(|c| c.author.as_str())
        .chain(std::iter::once(issue.author.as_str()));
    let trusted = intake.trusted_among(target, config, logins).await;
    let counts = |login: &str| trusted.contains(&login.to_ascii_lowercase());
    if !counts(&issue.author) {
        card_issue.body.clear();
    }
    let kept = comments
        .iter()
        .filter(|c| counts(&c.author))
        .cloned()
        .collect();
    (card_issue, kept)
}

/// Who an issue's questions ask (#704): the logins of its open addressed cards, the logins of
/// every card, and the repo's `human`.
struct Asked {
    /// Logins named by the cards that are still open.
    open: Vec<String>,
    /// The human and every login a card of the issue names, open or answered.
    everyone: Vec<String>,
    /// The newest card of the issue and its position (0 the body, comment `c` at `c + 1`).
    latest: Option<(usize, crate::question::QuestionBlock)>,
}

impl Asked {
    /// The cards as the repo's `deciders` read them (#1511): one that names a placeholder or an
    /// agent account asks the decider, so the decider's reply answers it.
    fn of(
        issue: &Issue,
        comments: &[crate::model::Comment],
        human: Option<&str>,
        deciders: &crate::addressee::Deciders,
    ) -> Self {
        let open: Vec<String> = crate::sync::questions::blocks_for(issue, comments, Some(deciders))
            .into_iter()
            .filter_map(|b| b.mention)
            .collect();
        let mut everyone: Vec<String> = human.map(str::to_owned).into_iter().collect();
        let mut latest = None;
        let bodies =
            std::iter::once(issue.body.as_str()).chain(comments.iter().map(|c| c.body.as_str()));
        for (position, body) in bodies.enumerate() {
            let forwarded = !crate::answer::forwarded_ids(body).is_empty();
            for block in crate::question::parse_questions(body) {
                let block = deciders.readdress(block, forwarded);
                everyone.extend(block.mention.clone());
                latest = Some((position, block));
            }
        }
        Self {
            open,
            everyone,
            latest,
        }
    }

    /// The question is answered when no addressed card is open any more and the last comment
    /// is by the human or by a person a card asked (a routed or forwarded question). A forward
    /// is the asked person's last comment, but its new card is open, so it does not count.
    /// Gitoodo's own comments under the same login (the orchestrator writes with the user's
    /// account, #764) carry a marker and never answer. When the newest card names nobody in its
    /// header, its answer marker or a fitting plain reply answers it instead (from anyone, as
    /// `docs/question-format.md` defines). A no to an approval card is no go-ahead: the issue
    /// keeps waiting.
    fn answered(&self, comments: &[crate::model::Comment]) -> bool {
        if !self.open.is_empty() {
            return false;
        }
        // Gitoodo's comments after the answer (a worker's lease) do not undo it (#903).
        let Some(last) = crate::authorship::last_by_a_person(comments) else {
            return false;
        };
        let by_asked = self
            .everyone
            .iter()
            .any(|l| crate::authorship::by_person(&last.author, &last.body, l));
        let anonymous = self
            .latest
            .as_ref()
            .is_some_and(|(_, block)| block.mention.is_none())
            && self.reply_to_latest(comments).is_some();
        (by_asked || anonymous) && !self.declined(comments)
    }

    /// The newest answer (marker or plain reply, never a Gitoodo comment) to the newest card.
    fn reply_to_latest(
        &self,
        comments: &[crate::model::Comment],
    ) -> Option<Vec<crate::answer::Answer>> {
        let (position, block) = self.latest.as_ref()?;
        comments
            .iter()
            .skip(*position)
            .rev()
            .filter(|c| !crate::authorship::is_automated(&c.body))
            .find_map(|c| match crate::answer::parse_marker_answer(&c.body) {
                Some((id, answers)) => (id == block.id).then_some(answers),
                None => crate::answer::parse_plain_answer(&c.body, block),
            })
    }

    /// Whether the newest card is the intake's approval and its newest answer says no to it.
    fn declined(&self, comments: &[crate::model::Comment]) -> bool {
        self.latest
            .as_ref()
            .is_some_and(|(_, b)| intake::is_approval(b))
            && self.reply_to_latest(comments).is_some_and(|answers| {
                answers.iter().any(|a| {
                    matches!(
                        a,
                        crate::answer::Answer::Yesno {
                            number: 1,
                            yes: false
                        }
                    )
                })
            })
    }

    /// The issues the newest answer defers the issue until (#1792): a chosen option, a yes to a
    /// question, a text answer or the reply itself that says "defer until #12" or the like
    /// ([`dependencies::deferral`]). `last` is the deciding comment.
    fn deferred_until(
        &self,
        comments: &[crate::model::Comment],
        last: &crate::model::Comment,
        repo: &crate::model::Repo,
    ) -> BTreeSet<dependencies::Key> {
        use crate::answer::Answer;
        let mut text = vec![last.body.clone()];
        if let (Some((_, block)), Some(answers)) =
            (self.latest.as_ref(), self.reply_to_latest(comments))
        {
            let question = |n: usize| block.questions.iter().find(|q| q.number == n);
            for answer in answers {
                match answer {
                    Answer::Choice { number, keys } => {
                        let options = question(number).and_then(|q| q.options.as_ref());
                        text.extend(
                            options
                                .into_iter()
                                .flatten()
                                .filter(|o| keys.iter().any(|k| k.eq_ignore_ascii_case(&o.key)))
                                .map(|o| o.label.clone()),
                        );
                    }
                    Answer::Yesno { number, yes: true } => {
                        text.extend(question(number).map(|q| q.text.clone()));
                    }
                    Answer::Text { text: t, .. } | Answer::Other { text: t, .. } => text.push(t),
                    Answer::Yesno { .. } | Answer::Explain { .. } => {}
                }
            }
        }
        text.iter()
            .flat_map(|t| dependencies::deferral(t, repo))
            .collect()
    }

    /// Who is assigned while the issue waits: the people the open cards ask, else the human.
    fn waiting_on(&self, human: Option<&str>) -> Vec<String> {
        if self.open.is_empty() {
            human.map(str::to_owned).into_iter().collect()
        } else {
            self.open.clone()
        }
    }
}

/// How long a login the forge refused as an assignee is not offered again for its repo.
const UNASSIGNABLE_FOR: std::time::Duration = std::time::Duration::from_secs(6 * 60 * 60);

/// Logins a forge refused as assignees, per `owner/name` and lower-case login, with the time of
/// the refusal. A question card can name a login the forge does not know (a deleted account, or
/// a name from another forge); assigning it fails every time (Forgejo answers 500 "user does not
/// exist"), so the pass leaves it out instead of asking again every round.
static UNASSIGNABLE: std::sync::LazyLock<
    std::sync::Mutex<std::collections::HashMap<(String, String), std::time::Instant>>,
> = std::sync::LazyLock::new(Default::default);

fn unassignable_key(repo: &str, login: &str) -> (String, String) {
    (repo.to_owned(), login.to_ascii_lowercase())
}

fn known_unassignable(repo: &str, login: &str) -> bool {
    let mut map = UNASSIGNABLE
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    map.retain(|_, at| at.elapsed() < UNASSIGNABLE_FOR);
    map.contains_key(&unassignable_key(repo, login))
}

fn remember_unassignable(repo: &str, login: &str) {
    UNASSIGNABLE
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .insert(unassignable_key(repo, login), std::time::Instant::now());
}

/// Whether a refused assignee write can be blamed on a login the forge does not know: Forgejo
/// and Gitea answer 500 ("user does not exist"), other forges 404 or 422.
const fn login_refused(err: &ForgeError) -> bool {
    matches!(
        err,
        ForgeError::NotFound
            | ForgeError::Server { status: 500, .. }
            | ForgeError::Rejected { status: 422, .. }
    )
}

async fn reconcile_assignee(
    target: &Target,
    issue: &Issue,
    asked: &Asked,
    desired: &BTreeSet<String>,
) -> Result<(), ForgeError> {
    let repo = target.repo.full_name.as_str();
    let mut assignees = issue.assignees.clone();
    let mut added = Vec::new();
    if desired.contains(NEEDS_HUMAN) {
        for login in asked.waiting_on(target.config.human.as_deref()) {
            if !assignees.iter().any(|a| a.eq_ignore_ascii_case(&login))
                && !known_unassignable(repo, &login)
            {
                assignees.push(login.clone());
                added.push(login);
            }
        }
    } else if !desired.contains(IN_PROGRESS) {
        assignees.retain(|a| !asked.everyone.iter().any(|l| a.eq_ignore_ascii_case(l)));
    }
    if assignees == issue.assignees {
        return Ok(());
    }
    let set = |list: Vec<String>| async move {
        target
            .adapter
            .set_assignees(&target.repo, issue.number, IssueKind::Issue, &list)
            .await
    };
    match set(assignees).await {
        Ok(()) => Ok(()),
        // One login the forge does not know must not stop the issue: add the asked people one
        // by one and leave out each the forge refuses (remembered, so later rounds skip it).
        Err(err) if login_refused(&err) && !added.is_empty() => {
            let mut kept = issue.assignees.clone();
            for login in added {
                let mut trial = kept.clone();
                trial.push(login.clone());
                match set(trial.clone()).await {
                    Ok(()) => kept = trial,
                    Err(err) if login_refused(&err) => {
                        remember_unassignable(repo, &login);
                        tracing::info!(
                            event = "classifier.assignee_skipped",
                            repo = %repo,
                            issue = issue.number,
                            error = %err,
                            "the forge refused the asked person as assignee; the issue waits without that assignee"
                        );
                    }
                    Err(err) => return Err(err),
                }
            }
            Ok(())
        }
        Err(err) => Err(err),
    }
}

#[cfg(test)]
pub(super) fn forget_unassignable() {
    UNASSIGNABLE
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .clear();
}

async fn apply_labels(
    target: &Target,
    issue: &mut Issue,
    desired: &BTreeSet<String>,
    profile: &Profile,
) -> Result<(), ForgeError> {
    // Keep the name a label already has on the issue (legacy or renamed), so nothing is relabelled.
    let actual: BTreeSet<_> = desired
        .iter()
        .map(|s| {
            issue
                .labels
                .iter()
                .find(|l| profile.canonical(l) == s)
                .map_or_else(|| profile.name(s).to_owned(), Clone::clone)
        })
        .collect();
    let added: Vec<_> = actual
        .iter()
        .filter(|l| !issue.labels.contains(l))
        .cloned()
        .collect();
    if !added.is_empty() {
        target
            .adapter
            .add_labels(&target.repo, issue.number, IssueKind::Issue, &added)
            .await?;
    }
    // A second name of a role that stays (a legacy alias beside its catalog name) is left as it
    // is; a role that goes is removed under every name it carries, legacy aliases included.
    let stays = |l: &String| actual.contains(l) || desired.contains(profile.canonical(l));
    for label in issue.labels.iter().filter(|l| !stays(l)) {
        target
            .adapter
            .remove_label(&target.repo, issue.number, IssueKind::Issue, label)
            .await?;
    }
    let mut labels: BTreeSet<String> = issue.labels.iter().filter(|l| stays(l)).cloned().collect();
    labels.extend(actual);
    issue.labels = labels.into_iter().collect();
    Ok(())
}

/// The open releases of `target` that are tagged already; none while neither release pass runs.
async fn published_releases(
    target: &Target,
    config: &Config,
    milestones: &[Milestone],
) -> BTreeSet<u64> {
    if !target.config.releases && !target.config.rule_writes(Rule::Milestones) {
        return BTreeSet::new();
    }
    let prefix = config
        .version_config(&target.config.account_id, &target.repo.full_name)
        .tag_prefix;
    super::published::published(target.adapter.as_ref(), &target.repo, &prefix, milestones).await
}

async fn reconcile_milestones(
    target: &Target,
    config: &Config,
    intake: &mut Intake,
    issues: &mut [ManagedIssue],
    (milestones, published): (&[Milestone], &BTreeSet<u64>),
    notices: &mut Vec<String>,
) -> Result<bool, ForgeError> {
    // Only milestones whose title is a version are releases; sprints and other milestones are
    // left alone. Several open ones are still reported as a finding (the app offers repair
    // options, #477), but planning continues on the next release milestone, the same one the
    // queue takes first (`release::next_release_milestone`: earliest due date, else lowest
    // version, else oldest); only a real tie skips the allocation.
    let releases = super::release::open_releases(milestones).count();
    let upcoming = super::published::upcoming(milestones, published);
    let planned = match super::release::next_release_milestone(&upcoming) {
        Ok(milestone) => milestone,
        Err(reason) => {
            notices.push(format!(
                "{}: allocation skipped, {reason}",
                target.repo.full_name
            ));
            None
        }
    };
    // Instead of a planning task the maintainer gets one question (spec 5.4).
    let mut created = false;
    if releases == 0
        && target.config.releases
        && let Some(anchor) = issues
            .iter()
            .filter(|i| i.issue.open)
            .min_by_key(|i| i.issue.number)
    {
        created = intake::milestone_question(
            intake,
            target,
            config,
            &anchor.issue,
            issues,
            milestones,
            notices,
            OffsetDateTime::now_utc(),
        )
        .await?;
    }
    for item in issues.iter_mut().filter(|i| i.issue.open) {
        if let Some(closed) = milestones
            .iter()
            .find(|m| Some(m.id) == item.milestone && !m.open)
        {
            // In the language on the forge (#1890); a note in any language counts as posted.
            let text = |locale| {
                note_texts::fill(
                    note_texts::texts(locale).milestone_closed,
                    &[("title", &closed.title)],
                )
            };
            let body = crate::authorship::mark(&text(super::intake::locale_for(
                config,
                target,
                &item.issue,
            )));
            let comments = crate::forge::comment_cache::comments_of(
                target.adapter.as_ref(),
                &target.repo,
                &item.issue,
            )
            .await?;
            if !noted(&comments, text) {
                target
                    .adapter
                    .post_comment(&target.repo, item.issue.number, IssueKind::Issue, &body)
                    .await?;
            }
            target
                .adapter
                .set_milestone(&target.repo, item.issue.number, None)
                .await?;
            item.milestone = None;
        } else if let Some(milestone) = planned {
            // `release:next` means the next release (spec rule 2): once it has a milestone, the
            // labelled issues go there and the label goes. Fixed behaviour, not an assignment
            // rule. A labelled issue in another milestone (a sprint, a later release) stays.
            if takes_over(item, &config.profile) {
                target
                    .adapter
                    .set_milestone(&target.repo, item.issue.number, Some(milestone.id))
                    .await?;
                item.milestone = Some(milestone.id);
            }
            if item.milestone == Some(milestone.id) {
                let labels = super::release::next_labels(&item.issue.labels, &config.profile);
                for label in &labels {
                    target
                        .adapter
                        .remove_label(&target.repo, item.issue.number, IssueKind::Issue, label)
                        .await?;
                }
                item.issue.labels.retain(|l| !labels.contains(l));
            }
        }
    }
    Ok(created)
}

/// Whether the milestone pass moves `item` into the next release milestone: it has
/// `release:next` (or a legacy name of it) and no milestone yet.
pub(super) fn takes_over(item: &ManagedIssue, profile: &Profile) -> bool {
    item.milestone.is_none()
        && profile
            .labels(&item.issue.labels)
            .iter()
            .any(|l| super::release::is_next_label(l))
}
