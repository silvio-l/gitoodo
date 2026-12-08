//! Intake (spec 5.3, 5.4): the classifier decides from who wrote an issue and whether it is
//! complete when an issue becomes `ready`, and asks a human only where needed. The decision
//! and the reading of the comments are pure and table-tested; the forge effects are at the end.

use super::Target;
use super::catalog::{self, NEEDS_HUMAN, READY};
use super::config::{Config, Rule};
use super::intake_texts::{fill, texts};
use super::trust::{self, Actor, Permission, TrustRules};
use crate::answer::{Answer, parse_marker_answer, parse_plain_answer};
use crate::forge::maintenance::{ManagedIssue, Milestone};
use crate::forge::{ForgeAdapter, ForgeError};
use crate::forge_language::Locale;
use crate::model::{Comment, Issue, IssueKind, Repo};
use crate::question::{BlockKind, QuestionBlock, parse_questions};
use crate::question_render::{AskQuestion, AskSpec, render_in};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use time::OffsetDateTime;

/// An issue body shorter than this many non-blank characters is incomplete (spec 5.4).
pub const MIN_BODY_CHARS: usize = 20;
/// At most this many intake comments (questions, refusals) per repo and run (#598); the rest
/// waits for the next run and is reported as pending.
pub const MAX_POSTS_PER_RUN: usize = 5;
/// A declined milestone question is not asked again for this many days.
const MILESTONE_SNOOZE_DAYS: i64 = 28;

const APPROVAL_ID: &str = "intake-approval-";
const CLARIFY_ID: &str = "intake-clarify-";
const MILESTONE_ID: &str = "intake-milestone-";
/// Written when an issue is closed because the approval was refused; a later reopen by anyone
/// makes the old refusal stale, so the approval is asked again (spec 5.3).
const REJECTED: &str = "<!-- gitoodo:intake-rejected -->";
/// Written after the milestone of an answered milestone question was created.
const CREATED: &str = "<!-- gitoodo:intake-milestone-created -->";

/// Minimal and deterministic: the description has at least [`MIN_BODY_CHARS`] non-blank
/// characters. Whether it is any good is a human's call.
#[must_use]
pub fn body_is_complete(body: &str) -> bool {
    body.chars().filter(|c| !c.is_whitespace()).count() >= MIN_BODY_CHARS
}

/// Why an issue is where it is; shown with the issue in the read model.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Reason {
    /// The author has write access: complete, so `ready` without a question.
    TrustedAuthor,
    /// A trusted person answered the approval question with yes.
    Approved,
    /// The author has no write access (or it is unknown); waits for approval.
    UntrustedAuthor,
    /// A worker's follow-up or part (spec 8.3, #1012) in a repo that has them wait for a
    /// trusted person's approval (#950). Only the read model shows it; Gitoodo's own account
    /// wrote it, so it is never shown as an untrusted author (#1677).
    FollowUp,
    /// The description is too short.
    Incomplete,
    /// Opened before the repo was switched on with "only handle new issues" (#598): left alone
    /// until someone sets the ready label by hand.
    Backlog,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Approval {
    /// No question yet (or an earlier refusal is stale after a reopen).
    None,
    Open,
    Yes,
    No,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Clarification {
    None,
    Open,
    Answered,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Facts {
    pub author_trusted: bool,
    pub body_complete: bool,
    pub approval: Approval,
    pub clarification: Clarification,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    Ready(Reason),
    /// Refused: close the issue with a comment.
    Close,
    AskApproval,
    AskClarification,
    /// A question is open; the issue stays `needs-human`.
    Wait,
}

/// The pure intake decision (spec 5.3, 5.4). An unknown author is untrusted, so a lookup that
/// failed never lets an issue through.
#[must_use]
pub const fn decide(facts: Facts) -> Step {
    if !facts.author_trusted && matches!(facts.approval, Approval::No) {
        return Step::Close;
    }
    if !facts.author_trusted && !matches!(facts.approval, Approval::Yes) {
        return if matches!(facts.approval, Approval::Open) {
            Step::Wait
        } else {
            Step::AskApproval
        };
    }
    // One question per foreign contribution (#705): a maintainer's yes also covers the
    // description, so a stranger is never asked a second time.
    if facts.author_trusted
        && !facts.body_complete
        && !matches!(facts.clarification, Clarification::Answered)
    {
        return if matches!(facts.clarification, Clarification::Open) {
            Step::Wait
        } else {
            Step::AskClarification
        };
    }
    Step::Ready(if facts.author_trusted {
        Reason::TrustedAuthor
    } else {
        Reason::Approved
    })
}

/// The reason the read model shows, from what is known without reading comments: the labels
/// and the author's permission. An issue past the intake (`ready`, in progress or in review) was
/// let through by a trusted person, so an author the forge cannot vouch for (a deleted account
/// shows as `Ghost`) reads as approved there, not as an approval still asked for.
#[must_use]
pub fn reason(canonical: &BTreeSet<String>, author_trusted: bool, body: &str) -> Option<Reason> {
    let ready = canonical.contains(READY);
    if !author_trusted {
        // A stalled issue ran a worker, so it was let through too (#919): its approval is not
        // asked for any more, whatever the autopilot gave up on.
        let past_intake = ready
            || canonical.contains(catalog::IN_PROGRESS)
            || canonical.contains(catalog::IN_REVIEW)
            || canonical.contains(catalog::STALLED);
        return Some(if past_intake {
            Reason::Approved
        } else {
            Reason::UntrustedAuthor
        });
    }
    if ready {
        Some(Reason::TrustedAuthor)
    } else if !body_is_complete(body) {
        Some(Reason::Incomplete)
    } else {
        None
    }
}

/// What the comments of one issue say about the intake questions.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Scan {
    pub approval: Approval,
    /// Approval questions asked so far (the next one gets this plus one in its id).
    pub approvals: usize,
    pub clarification: Clarification,
    pub clarifications: usize,
    /// A question block that is not the intake's came after the newest intake question (a
    /// worker's question, #930): a waiting label belongs to it, not to the intake.
    pub newer_question: bool,
}

/// Whether `block` is the intake's approval question (not the milestone question, which is an
/// approval too).
pub(super) fn is_approval(block: &QuestionBlock) -> bool {
    block.kind == BlockKind::Approval && block.id.starts_with(APPROVAL_ID)
}

/// Whether `block` is the approval question the classifier asks on a foreign contribution, as
/// the app shows it in the bundled approvals ("Freigaben") instead of the questions (#705).
/// Mirrors `isIntakeApproval` in `src/views/questions/intake.ts`.
#[must_use]
pub fn is_intake_approval(block: &QuestionBlock) -> bool {
    is_approval(block)
        && block
            .questions
            .first()
            .is_some_and(|q| q.kind == crate::question::QuestionKind::Yesno)
}

/// The newest block written by an `asker` whose id starts with `prefix`: how many there are,
/// its comment position and the block.
fn latest_block(
    comments: &[Comment],
    asker: &dyn Fn(&str) -> bool,
    prefix: &str,
    kind: BlockKind,
) -> (usize, Option<(usize, QuestionBlock)>) {
    let mut count = 0;
    let mut latest = None;
    for (index, comment) in comments.iter().enumerate() {
        if !asker(&comment.author) {
            continue;
        }
        for block in parse_questions(&comment.body) {
            if block.kind == kind && block.id.starts_with(prefix) {
                count += 1;
                latest = Some((index, block));
            }
        }
    }
    (count, latest)
}

/// The answers to `block` among the comments after `index` written by `who` (first one wins).
pub(super) fn answers_after(
    comments: &[Comment],
    index: usize,
    block: &QuestionBlock,
    who: &dyn Fn(&str) -> bool,
) -> Option<Vec<Answer>> {
    comments[index + 1..]
        .iter()
        .filter(|c| who(&c.author) && !crate::authorship::is_automated(&c.body))
        .find_map(|c| match parse_marker_answer(&c.body) {
            Some((id, answers)) => (id == block.id).then_some(answers),
            None => parse_plain_answer(&c.body, block),
        })
}

fn asker_wrote_after(
    comments: &[Comment],
    index: usize,
    asker: &dyn Fn(&str) -> bool,
    marker: &str,
) -> bool {
    comments[index + 1..]
        .iter()
        .any(|c| asker(&c.author) && c.body.contains(marker))
}

/// Reads the intake questions of an issue. `trusted` tells whether a login may approve (the
/// configured human, trusted authors, anyone with write access); the issue author alone may
/// only answer the clarification.
///
/// A question counts when the bot or a trusted person wrote it, so a question asked under an
/// earlier connected account is not asked again (one question per contribution, #705). A block
/// a stranger writes is ignored.
#[must_use]
pub fn scan(
    comments: &[Comment],
    bot: &str,
    issue_author: &str,
    trusted: &dyn Fn(&str) -> bool,
) -> Scan {
    let asker = |login: &str| login.eq_ignore_ascii_case(bot) || trusted(login);
    let (approvals, latest) = latest_block(comments, &asker, APPROVAL_ID, BlockKind::Approval);
    let approval = match latest {
        None => Approval::None,
        Some((index, block)) => {
            let verdict = answers_after(comments, index, &block, trusted).and_then(|answers| {
                answers.into_iter().find_map(|a| match a {
                    Answer::Yesno { number: 1, yes } => Some(yes),
                    _ => None,
                })
            });
            match verdict {
                Some(true) => Approval::Yes,
                Some(false) if asker_wrote_after(comments, index, &asker, REJECTED) => {
                    Approval::None
                }
                Some(false) => Approval::No,
                None => Approval::Open,
            }
        }
    };
    let (clarifications, latest) =
        latest_block(comments, &asker, CLARIFY_ID, BlockKind::Clarification);
    let clarification = match latest {
        None => Clarification::None,
        Some((index, block)) => {
            let may_answer = |login: &str| {
                login.eq_ignore_ascii_case(issue_author) && !login.eq_ignore_ascii_case(bot)
                    || trusted(login)
            };
            let explicit = answers_after(comments, index, &block, &may_answer).is_some_and(|a| {
                a.iter()
                    .any(|a| matches!(a, Answer::Text { text, .. } if !text.trim().is_empty()))
            });
            let free = comments[index + 1..].iter().any(|c| {
                // Judged by the marker, not the login: Gitoodo may write with the author's own
                // account (#764), and Gitoodo's comments all carry a marker.
                may_answer(&c.author)
                    && !crate::authorship::is_automated(&c.body)
                    && !c.body.contains("gitoodo:")
                    && body_is_complete(&c.body)
            });
            if explicit || free {
                Clarification::Answered
            } else {
                Clarification::Open
            }
        }
    };
    let last_intake = comments.iter().rposition(|c| {
        asker(&c.author)
            && parse_questions(&c.body)
                .iter()
                .any(|b| b.id.starts_with(APPROVAL_ID) || b.id.starts_with(CLARIFY_ID))
    });
    let newer_question = last_intake.is_some_and(|index| {
        comments[index + 1..].iter().any(|c| {
            asker(&c.author)
                && parse_questions(&c.body)
                    .iter()
                    .any(|b| !b.id.starts_with(APPROVAL_ID) && !b.id.starts_with(CLARIFY_ID))
        })
    });
    Scan {
        approval,
        approvals,
        clarification,
        clarifications,
        newer_question,
    }
}

/// Where the milestone question stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MilestoneAsk {
    None,
    Open,
    Yes,
    /// Declined this many whole days ago.
    No(i64),
    /// The milestone of an earlier yes was created.
    Created,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MilestoneStep {
    Ask,
    Wait,
    Create,
}

#[must_use]
pub const fn milestone_step(state: MilestoneAsk) -> MilestoneStep {
    match state {
        MilestoneAsk::None | MilestoneAsk::Created => MilestoneStep::Ask,
        MilestoneAsk::Open => MilestoneStep::Wait,
        MilestoneAsk::Yes => MilestoneStep::Create,
        MilestoneAsk::No(days) if days >= MILESTONE_SNOOZE_DAYS => MilestoneStep::Ask,
        MilestoneAsk::No(_) => MilestoneStep::Wait,
    }
}

/// The answer to the milestone question `block` (posted at `index`), strictly (#1476): only a
/// trusted person's comment counts that either carries the answer marker with this block's id,
/// or is a plain reply before any newer question in the issue (a plain "1 yes" after a later
/// question answers that one, never this). Gitoodo's own comments never count, and there is no
/// default, recommendation or deadline that answers it.
fn milestone_answer(
    comments: &[Comment],
    index: usize,
    block: &QuestionBlock,
    trusted: &dyn Fn(&str) -> bool,
) -> Option<Vec<Answer>> {
    let mut newer = false;
    for comment in &comments[index + 1..] {
        let asks = !parse_questions(&comment.body).is_empty();
        if trusted(&comment.author) && !crate::authorship::is_automated(&comment.body) {
            match parse_marker_answer(&comment.body) {
                Some((id, answers)) if id == block.id => return Some(answers),
                Some(_) => {}
                None if !newer && !asks => {
                    if let Some(answers) = parse_plain_answer(&comment.body, block) {
                        return Some(answers);
                    }
                }
                None => {}
            }
        }
        newer |= asks;
    }
    None
}

/// The version the milestone question `block` asked about: the text of its question with the
/// title filled in, compared in every language, so a yes only ever creates what was asked.
fn asked_title<'a>(block: &QuestionBlock, title: &'a str) -> Option<&'a str> {
    let text = block.questions.first()?.text.trim();
    crate::forge_language::Locale::ALL
        .iter()
        .any(|l| fill(texts(*l).create_milestone, &[("title", title)]).trim() == text)
        .then_some(title)
}

/// How often the milestone question was asked, where it stands and the latest question itself.
fn milestone_state_of(
    comments: &[Comment],
    bot: &str,
    trusted: &dyn Fn(&str) -> bool,
    now: OffsetDateTime,
) -> (usize, MilestoneAsk, Option<QuestionBlock>) {
    let own = |login: &str| login.eq_ignore_ascii_case(bot);
    let (count, latest) = latest_block(comments, &own, MILESTONE_ID, BlockKind::Approval);
    let Some((index, block)) = latest else {
        return (0, MilestoneAsk::None, None);
    };
    let state = match milestone_answer(comments, index, &block, trusted).and_then(|answers| {
        answers.into_iter().find_map(|a| match a {
            Answer::Yesno { number: 1, yes } => Some(yes),
            _ => None,
        })
    }) {
        None => MilestoneAsk::Open,
        Some(true) if asker_wrote_after(comments, index, &own, CREATED) => MilestoneAsk::Created,
        Some(true) => MilestoneAsk::Yes,
        Some(false) => MilestoneAsk::No((now - comments[index].created_at).whole_days()),
    };
    (count, state, Some(block))
}

/// Forge-side state shared by the issues of one reconciliation: the bot's own login and who
/// has already been looked up.
pub(super) struct Intake {
    pub bot: String,
    trusted: BTreeMap<String, bool>,
    /// Intake comments posted in this run.
    posted: usize,
    /// Comments held back because the run reached [`MAX_POSTS_PER_RUN`].
    pending: usize,
}

impl Intake {
    pub(super) fn new(bot: String) -> Self {
        Self {
            bot,
            trusted: BTreeMap::new(),
            posted: 0,
            pending: 0,
        }
    }

    pub(super) const fn pending(&self) -> usize {
        self.pending
    }

    /// Takes one slot of this run's comment budget; `false` (and one more pending) when the
    /// budget is used up.
    pub(super) fn take_post(&mut self) -> bool {
        if self.posted < MAX_POSTS_PER_RUN {
            self.posted += 1;
            true
        } else {
            self.pending += 1;
            false
        }
    }

    /// Whether `login` is trusted (spec 5.3): the own bot (the worker account writing now), the
    /// repo's own account, the token owner and the earlier write logins of the forge host (all of
    /// `Target::writers`; together `acting::auto_trusted`, #337, #916), the configured human, a
    /// trusted author, a person with write access or a member of the owning organisation (#599).
    /// A failed lookup is untrusted.
    pub(super) async fn is_trusted(
        &mut self,
        target: &Target,
        config: &Config,
        login: &str,
    ) -> bool {
        let key = login.to_ascii_lowercase();
        if let Some(known) = self.trusted.get(&key) {
            return *known;
        }
        let rules = TrustRules {
            own_bot: &self.bot,
            trusted_authors: &config.trusted_authors,
        };
        if login.trim().is_empty() {
            return false;
        }
        let by_rules = trust::is_trusted(
            Actor {
                login,
                permission: Permission::Unknown,
            },
            rules,
        ) || target
            .config
            .human
            .as_deref()
            .is_some_and(|h| h.eq_ignore_ascii_case(login))
            || target.writers.iter().any(|w| w.eq_ignore_ascii_case(login));
        let trusted =
            by_rules || trusted_on_forge(target.adapter.as_ref(), &target.repo, login).await;
        self.trusted.insert(key, trusted);
        trusted
    }

    pub(super) async fn trusted_among(
        &mut self,
        target: &Target,
        config: &Config,
        logins: impl Iterator<Item = &str>,
    ) -> BTreeSet<String> {
        let mut set = BTreeSet::new();
        for login in logins {
            if self.is_trusted(target, config, login).await {
                set.insert(login.to_ascii_lowercase());
            }
        }
        set
    }
}

/// The trusted people among `logins` (lower case), by the rules of [`Intake::is_trusted`]: who may
/// steer a worker of `target` (brief, worker context) and whose answer counts (release-gate
/// review H1). Every other comment is untrusted data. Without the bot's login only the other
/// rules apply.
pub async fn trusted_people<'a>(
    target: &Target,
    config: &Config,
    logins: impl Iterator<Item = &'a str>,
) -> BTreeSet<String> {
    let bot = target
        .adapter
        .current_user()
        .await
        .map(|user| user.login)
        .unwrap_or_default();
    let mut intake = Intake::new(bot);
    intake.trusted_among(target, config, logins).await
}

/// Whether the forge itself makes `login` trusted (spec 5.3): write access or more, or
/// membership in the organisation owning the repo (#599). A failed lookup is untrusted.
pub async fn trusted_on_forge(adapter: &dyn ForgeAdapter, repo: &Repo, login: &str) -> bool {
    permission_of(adapter, repo, login).await.trusted()
        || adapter.org_member(repo, login).await.unwrap_or(false)
}

/// The permission of `login` on the repository; a failed lookup is [`Permission::Unknown`].
pub async fn permission_of(adapter: &dyn ForgeAdapter, repo: &Repo, login: &str) -> Permission {
    adapter
        .user_permission(repo, login)
        .await
        .unwrap_or(Permission::Unknown)
}

/// Who gets the questions: the configured human, else the repository owner.
/// Who a question is addressed to: the configured human, else the connected account itself.
/// Never the repo owner, which may be an organisation or team whose every member would be
/// notified (#598).
pub(super) fn addressee(target: &Target, bot: &str) -> String {
    target
        .config
        .human
        .clone()
        .unwrap_or_else(|| bot.to_owned())
}

/// An intake answer the classifier acts on in this pass: the question's id and the verdict
/// (`yes`, `answered`). Logged as seen at once and as applied once the labels are written.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Answered {
    pub question_id: String,
    pub verdict: &'static str,
}

/// What [`run`] did with an issue.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(super) struct Outcome {
    /// The issue is subject to the intake (else the generic answer detection is in charge).
    pub handled: bool,
    /// An answer to an intake question turns the issue ready now.
    pub answered: Option<Answered>,
}

/// The answer behind `step`, when one of the intake questions was answered.
fn answered_by(step: Step, found: &Scan) -> Option<Answered> {
    match step {
        Step::Ready(Reason::Approved) if found.approval == Approval::Yes => Some(Answered {
            question_id: format!("{APPROVAL_ID}{}", found.approvals),
            verdict: "yes",
        }),
        Step::Ready(_) if found.clarification == Clarification::Answered => Some(Answered {
            question_id: format!("{CLARIFY_ID}{}", found.clarifications),
            verdict: "answered",
        }),
        _ => None,
    }
}

/// Runs the intake of one open issue that waits for its first `ready` (status `status:neu`,
/// not blocked or held). Edits `desired`; [`Outcome::handled`] is `false` when the issue is not
/// subject to intake (a worker's question is open, so the generic answer detection stays in
/// charge).
pub(super) async fn run(
    state: &mut Intake,
    target: &Target,
    config: &Config,
    issue: &Issue,
    comments: &[Comment],
    desired: &mut BTreeSet<String>,
    backlog_ready: bool,
) -> Result<Outcome, ForgeError> {
    let mut logins: Vec<&str> = comments.iter().map(|c| c.author.as_str()).collect();
    logins.push(&issue.author);
    let set = state
        .trusted_among(target, config, logins.into_iter())
        .await;
    let trusted = |login: &str| set.contains(&login.to_ascii_lowercase());
    let found = scan(comments, &state.bot, &issue.author, &trusted);
    let has_blocks = found.approvals + found.clarifications > 0;
    // The waiting label belongs to another question (none of the intake's, or a worker's asked
    // after it, #930): the generic answer detection is in charge, an earlier intake answer
    // must not end the wait.
    if desired.contains(NEEDS_HUMAN) && (!has_blocks || found.newer_question) {
        return Ok(Outcome::default());
    }
    let handled = Outcome {
        handled: true,
        answered: None,
    };
    // A backlog the maintainer took as ready in the preview counts as approved and complete. A
    // worker's follow-up (spec 8.3) is written by Gitoodo's account but proposed by a worker: by
    // default it goes straight into the queue like the account's own issues. A repo that opted in
    // to approval (#950) has it wait for a trusted person's approval like a foreign contribution;
    // switching approval off again releases the follow-ups still waiting, as if approved. A part
    // of a split issue (#1012) is worker text too and is treated the same way.
    let follow_up = super::follow_up::is_worker_written(&issue.body);
    let ask_follow_up = follow_up && config.follow_up_approval_of(&target.config);
    let facts = Facts {
        author_trusted: backlog_ready || (trusted(&issue.author) && !ask_follow_up),
        body_complete: backlog_ready || body_is_complete(&issue.body),
        approval: found.approval,
        clarification: found.clarification,
    };
    let step = decide(facts);
    // The foreign intake switched off for this repo (#705), or the repo paused (no worker would
    // take the issue): no new approval question; the contribution waits untouched and is asked
    // about once the repo is active again. Answers given earlier still count.
    if step == Step::AskApproval
        && (!target.config.rule_writes(Rule::ForeignIntake) || !target.config.state.dispatches())
    {
        return Ok(handled);
    }
    if matches!(
        step,
        Step::Close | Step::AskApproval | Step::AskClarification
    ) && !state.take_post()
    {
        // Over this run's budget: nothing changes now, the next run continues.
        return Ok(handled);
    }
    let to = addressee(target, &state.bot);
    let key = log_key(target, issue.number);
    let locale = locale_for(config, target, issue);
    // Only an issue that waited on the question turns on an answer; logged once, because the
    // labels written below end the wait.
    let answered = answered_by(step, &found).filter(|_| desired.contains(NEEDS_HUMAN));
    if let Some(answer) = &answered {
        log_intake_answer(&key, &answer.question_id, answer.verdict, None);
    }
    match step {
        Step::Ready(_) => {
            desired.remove(NEEDS_HUMAN);
            desired.retain(|l| !catalog::is_status(l));
            desired.insert(READY.into());
        }
        Step::Close => {
            target
                .adapter
                .close_issue(&target.repo, issue.number, IssueKind::Issue)
                .await?;
            let body = refusal_comment(&to, locale);
            target
                .adapter
                .post_comment(&target.repo, issue.number, IssueKind::Issue, &body)
                .await?;
            let question_id = format!("{APPROVAL_ID}{}", found.approvals);
            log_intake_answer(&key, &question_id, "no", None);
            log_intake_answer(&key, &question_id, "no", Some("closed"));
        }
        Step::AskApproval => {
            // Asked again only now, so the question says whether the author lacks write access
            // or the lookup failed; the cached trust above is a plain yes/no.
            let spec = if follow_up {
                follow_up_approval_spec(
                    found.approvals + 1,
                    to,
                    &issue.title,
                    super::split::part_of(&issue.body).map_or_else(
                        || Proposed::FollowUp(super::follow_up::parent_reference(&issue.body)),
                        |of| Proposed::Part(of.parent),
                    ),
                    locale,
                )
            } else {
                let access =
                    permission_of(target.adapter.as_ref(), &target.repo, &issue.author).await;
                approval_spec(
                    found.approvals + 1,
                    to,
                    &issue.author,
                    &issue.title,
                    facts.body_complete,
                    access,
                    locale,
                )
            };
            post(target, issue, &spec, BlockKind::Approval, locale).await?;
            desired.insert(NEEDS_HUMAN.into());
        }
        Step::AskClarification => {
            let spec = clarification_spec(found.clarifications + 1, &issue.author, locale);
            post(target, issue, &spec, BlockKind::Clarification, locale).await?;
            desired.insert(NEEDS_HUMAN.into());
        }
        Step::Wait => {
            desired.insert(NEEDS_HUMAN.into());
        }
    }
    Ok(Outcome {
        handled: true,
        answered,
    })
}

/// The approval question on a foreign contribution (#705). It is addressed to the maintainer
/// `to` in the header, and the author reads it too, so it explains why the approval is needed
/// and that the answer comes here. The context names nobody with `@`: the header already
/// notifies the maintainer, and the reason must not ping the author (often an own bot account)
/// a second time. `access` is the author's permission as the forge reported it; an unknown one
/// says that it could not be checked instead of claiming that the author lacks write access.
/// Written in `locale`, the language on the forge (#980). Never recommends an answer.
pub(super) fn approval_spec(
    number: usize,
    to: String,
    author: &str,
    title: &str,
    body_complete: bool,
    access: Permission,
    locale: Locale,
) -> AskSpec {
    let t = texts(locale);
    let author = one_line(author).replace('`', "'");
    let reason = if matches!(access, Permission::Unknown) {
        t.reason_unknown
    } else {
        t.reason_no_access
    };
    let mut context = vec![
        t.thanks_review.to_owned(),
        fill(reason, &[("author", &author)]),
    ];
    if !body_complete {
        context.push(t.short_body.to_owned());
    }
    AskSpec {
        id: format!("{APPROVAL_ID}{number}"),
        to,
        name: None,
        context,
        deadline: None,
        questions: vec![AskQuestion {
            text: fill(t.work_on, &[("title", &one_line(title))]),
            kind: "yesno".into(),
            options: Vec::new(),
            recommendation: None,
        }],
    }
}

/// What a worker proposed: a follow-up (spec 8.3) from an optional parent (`#n`, or
/// `owner/repo#n` from another repository, #2683), or a part of the split issue named (#1012).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Proposed {
    FollowUp(Option<String>),
    Part(u64),
}

/// The approval question on a follow-up or a part a worker proposed (spec 8.3, #1012). Gitoodo's
/// account wrote the issue, but its text comes from a worker, so a maintainer decides before
/// another worker acts on it. Written in `locale` (#980). Never recommends an answer.
pub(super) fn follow_up_approval_spec(
    number: usize,
    to: String,
    title: &str,
    proposed: Proposed,
    locale: Locale,
) -> AskSpec {
    let t = texts(locale);
    let what = match proposed {
        Proposed::FollowUp(None) => t.follow_up.to_owned(),
        Proposed::FollowUp(Some(parent)) => fill(t.follow_up_of, &[("parent", &parent)]),
        Proposed::Part(parent) => fill(t.part_of, &[("parent", &parent.to_string())]),
    };
    AskSpec {
        id: format!("{APPROVAL_ID}{number}"),
        to,
        name: None,
        context: vec![
            fill(t.worker_text, &[("what", &what)]),
            t.no_closes.to_owned(),
        ],
        deadline: None,
        questions: vec![AskQuestion {
            text: fill(t.work_on, &[("title", &one_line(title))]),
            kind: "yesno".into(),
            options: Vec::new(),
            recommendation: None,
        }],
    }
}

/// The clarification question to the author of a too short description, in `locale` (#980).
pub(super) fn clarification_spec(number: usize, author: &str, locale: Locale) -> AskSpec {
    let t = texts(locale);
    AskSpec {
        id: format!("{CLARIFY_ID}{number}"),
        to: author.to_owned(),
        name: None,
        context: vec![t.thanks_short.to_owned(), t.reply_here.to_owned()],
        deadline: None,
        questions: vec![AskQuestion {
            text: t.what_to_do.to_owned(),
            kind: "text".into(),
            options: Vec::new(),
            recommendation: None,
        }],
    }
}

/// The comment that closes a refused contribution, in `locale` (#980); the marker (never
/// translated) makes a later reopen ask again.
pub(super) fn refusal_comment(to: &str, locale: Locale) -> String {
    format!(
        "{}\n{REJECTED}\n",
        fill(texts(locale).refusal, &[("to", to)])
    )
}

/// The language Gitoodo writes in on `issue` of `target` (#980): the repo's override, else the
/// app setting; "language of the issue" reads its title and body.
pub(super) fn locale_for(config: &Config, target: &Target, issue: &Issue) -> Locale {
    let text = format!("{}\n\n{}", issue.title, issue.body);
    config
        .forge_writing
        .locale(target.config.forge_language, &text)
}

fn one_line(text: &str) -> String {
    text.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .replace('"', "'")
}

/// Key of `number` in this target's repo, as every log line names an issue
/// (`account/owner/repo#n`).
pub(super) fn log_key(target: &Target, number: u64) -> String {
    super::dispatch::lease::issue_key(&target.config.account_id, &target.config.full_name, number)
}

pub(super) async fn post(
    target: &Target,
    issue: &Issue,
    spec: &AskSpec,
    kind: BlockKind,
    locale: Locale,
) -> Result<(), ForgeError> {
    let body = render_in(spec, kind, locale).map_err(ForgeError::Decode)?;
    let posted = target
        .adapter
        .post_comment(&target.repo, issue.number, IssueKind::Issue, &body)
        .await;
    log_posted(
        &log_key(target, issue.number),
        &spec.id,
        kind.as_str(),
        posted.as_ref().err(),
    );
    posted?;
    Ok(())
}

/// `question.posted` / `question.post_failed` of a classifier question (#749): ids only.
pub(super) fn log_posted(issue: &str, question_id: &str, kind: &str, failed: Option<&ForgeError>) {
    use crate::logging::question;
    match failed {
        None => tracing::info!(
            event = question::POSTED,
            component = "question",
            issue = %issue,
            question_id = %question_id,
            kind = %kind,
            via = "classifier",
            "question posted"
        ),
        Some(err) => tracing::warn!(
            event = question::POST_FAILED,
            component = "question",
            issue = %issue,
            question_id = %question_id,
            kind = %kind,
            via = "classifier",
            error = %err,
            "question not posted"
        ),
    }
}

/// `question.answer_seen` and, once the labels are written, `question.answer_applied` of an
/// intake answer (#749).
pub(super) fn log_intake_answer(
    issue: &str,
    question_id: &str,
    verdict: &str,
    applied: Option<&str>,
) {
    use crate::logging::question;
    match applied {
        None => tracing::info!(
            event = question::ANSWER_SEEN,
            component = "question",
            issue = %issue,
            question_id = %question_id,
            via = "intake",
            verdict = %verdict,
            "answer recognised"
        ),
        Some(outcome) => tracing::info!(
            event = question::ANSWER_APPLIED,
            component = "question",
            issue = %issue,
            question_id = %question_id,
            via = "intake",
            outcome = %outcome,
            "answer acted on"
        ),
    }
}

/// The title the milestone question offers: the repository's version suggestion
/// ([`super::version::service_title`], #1142) from the release's issues, the milestones and the
/// tags; `Err` with the reason when the service has none to offer.
async fn next_title(
    target: &Target,
    config: &Config,
    issues: &[ManagedIssue],
    milestones: &[Milestone],
    now: OffsetDateTime,
) -> Result<String, String> {
    let version = target.config.version.clone().unwrap_or_default();
    let tags = target.adapter.tag_names(&target.repo).await.ok();
    super::version::service_title(
        &version,
        issues,
        milestones,
        tags.as_deref(),
        &target.repo,
        &config.profile,
        now.date(),
    )
}

/// The milestone question for `title`, the `count + 1`-th of the issue. No deadline: only the
/// person's answer decides (#1476).
fn milestone_spec(
    target: &Target,
    state: &Intake,
    t: &super::intake_texts::Texts,
    count: usize,
    title: &str,
) -> AskSpec {
    AskSpec {
        id: format!("{MILESTONE_ID}{}", count + 1),
        to: addressee(target, &state.bot),
        name: None,
        context: vec![t.no_milestone.to_owned(), t.snooze.to_owned()],
        deadline: None,
        questions: vec![AskQuestion {
            text: fill(t.create_milestone, &[("title", title)]),
            kind: "yesno".into(),
            options: Vec::new(),
            recommendation: Some("yes".into()),
        }],
    }
}

/// Release planning found open issues but no open release milestone: ask whether to create the
/// next one (instead of a planning task) on `anchor`, create it once a trusted person said yes.
/// The title is the repository's version suggestion; without one (the script scheme, a pattern
/// that cannot count on) nothing is asked and `notices` says why. `true` when it created one.
#[expect(
    clippy::too_many_arguments,
    reason = "the hygiene's state is passed piece by piece"
)]
pub(super) async fn milestone_question(
    state: &mut Intake,
    target: &Target,
    config: &Config,
    anchor: &Issue,
    issues: &[ManagedIssue],
    milestones: &[Milestone],
    notices: &mut Vec<String>,
    now: OffsetDateTime,
) -> Result<bool, ForgeError> {
    let comments = target
        .adapter
        .list_comments(&target.repo, anchor.number, IssueKind::Issue)
        .await?;
    let set = state
        .trusted_among(target, config, comments.iter().map(|c| c.author.as_str()))
        .await;
    let trusted = |login: &str| set.contains(&login.to_ascii_lowercase());
    let (count, ask, block) = milestone_state_of(&comments, &state.bot, &trusted, now);
    let locale = locale_for(config, target, anchor);
    let t = texts(locale);
    match milestone_step(ask) {
        MilestoneStep::Wait => {}
        MilestoneStep::Ask => {
            let title = match next_title(target, config, issues, milestones, now).await {
                Ok(title) => title,
                Err(reason) => {
                    notices.push(format!(
                        "{}: no milestone question, {reason}",
                        target.repo.full_name
                    ));
                    return Ok(false);
                }
            };
            let spec = milestone_spec(target, state, t, count, &title);
            post(target, anchor, &spec, BlockKind::Approval, locale).await?;
        }
        MilestoneStep::Create => {
            let title = match next_title(target, config, issues, milestones, now).await {
                Ok(title) => title,
                Err(reason) => {
                    notices.push(format!(
                        "{}: milestone not created, {reason}",
                        target.repo.full_name
                    ));
                    return Ok(false);
                }
            };
            // The yes holds for the version that was asked about only. Has the suggestion moved
            // on since (a tag, another release), nothing is created and the next pass asks anew.
            let Some(title) = block.as_ref().and_then(|b| asked_title(b, &title)) else {
                notices.push(format!(
                    "{}: milestone not created, the question asked about another version than \
                     {title}; asking again",
                    target.repo.full_name
                ));
                let spec = milestone_spec(target, state, t, count, &title);
                post(target, anchor, &spec, BlockKind::Approval, locale).await?;
                return Ok(false);
            };
            target.adapter.create_milestone(&target.repo, title).await?;
            super::release::log_created(
                &target.repo.full_name,
                title,
                super::release::Trigger::ForgeAnswer,
            );
            let body = format!(
                "{}\n{CREATED}\n",
                fill(t.milestone_created, &[("title", title)])
            );
            target
                .adapter
                .post_comment(&target.repo, anchor.number, IssueKind::Issue, &body)
                .await?;
            log_intake_answer(
                &log_key(target, anchor.number),
                &format!("{MILESTONE_ID}{count}"),
                "yes",
                Some("milestone_created"),
            );
            return Ok(true);
        }
    }
    Ok(false)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn facts(
        author_trusted: bool,
        body_complete: bool,
        approval: Approval,
        clarification: Clarification,
    ) -> Facts {
        Facts {
            author_trusted,
            body_complete,
            approval,
            clarification,
        }
    }

    #[test]
    fn intake_decision_table() {
        use Approval as A;
        use Clarification as C;
        let cases = [
            // (facts, step)
            (
                facts(true, true, A::None, C::None),
                Step::Ready(Reason::TrustedAuthor),
            ),
            (facts(true, false, A::None, C::None), Step::AskClarification),
            (facts(true, false, A::None, C::Open), Step::Wait),
            (
                facts(true, false, A::None, C::Answered),
                Step::Ready(Reason::TrustedAuthor),
            ),
            (facts(false, true, A::None, C::None), Step::AskApproval),
            (facts(false, true, A::Open, C::None), Step::Wait),
            (
                facts(false, true, A::Yes, C::None),
                Step::Ready(Reason::Approved),
            ),
            (facts(false, true, A::No, C::None), Step::Close),
            // Approval comes first, and it is the only question a stranger's contribution gets
            // (#705): the maintainer's yes covers a short description too.
            (facts(false, false, A::None, C::None), Step::AskApproval),
            (
                facts(false, false, A::Yes, C::None),
                Step::Ready(Reason::Approved),
            ),
            (
                facts(false, false, A::Yes, C::Answered),
                Step::Ready(Reason::Approved),
            ),
            // A clarification answer never replaces the approval.
            (facts(false, false, A::Open, C::Answered), Step::Wait),
        ];
        for (input, want) in cases {
            assert_eq!(decide(input), want, "{input:?}");
        }
    }

    fn set(labels: &[&str]) -> BTreeSet<String> {
        labels.iter().map(|l| (*l).to_owned()).collect()
    }

    #[test]
    fn reason_comes_from_labels_permission_and_body() {
        let long = "a description that is long enough";
        let cases = [
            (&["ready"][..], true, long, Some(Reason::TrustedAuthor)),
            (&["ready"], false, long, Some(Reason::Approved)),
            (&["status:neu"], false, long, Some(Reason::UntrustedAuthor)),
            // Past the intake: someone trusted let it through (#337, `Ghost` authors).
            (&["in-progress"], false, long, Some(Reason::Approved)),
            (&["in-review"], false, long, Some(Reason::Approved)),
            // A worker ran on a stalled issue: no "waits for your approval" (#919).
            (&["stalled"], false, long, Some(Reason::Approved)),
            (&["needs-human"], false, long, Some(Reason::UntrustedAuthor)),
            (&["status:neu"], true, "short", Some(Reason::Incomplete)),
            (&["status:neu"], true, long, None),
        ];
        for (labels, trusted, body, want) in cases {
            assert_eq!(reason(&set(labels), trusted, body), want, "{labels:?}");
        }
    }

    #[test]
    fn a_body_is_complete_from_twenty_visible_characters() {
        assert!(!body_is_complete(""));
        assert!(!body_is_complete("  fix it \n\n "));
        assert!(body_is_complete("the login button is broken"));
        assert!(!body_is_complete(&format!("{}x", " ".repeat(40))));
    }

    fn comment(author: &str, body: &str) -> Comment {
        Comment {
            id: 1,
            author: author.into(),
            body: body.into(),
            created_at: OffsetDateTime::UNIX_EPOCH,
            html_url: String::new(),
        }
    }

    fn approval_block(n: usize) -> String {
        format!(
            "<!-- gitoodo:questions v2 id=\"intake-approval-{n}\" kind=\"approval\" -->\n@human **human** (answer like `1a` or `2 yes`)\n1. Work on it? (yes/no)\n<!-- /gitoodo:questions -->\n"
        )
    }

    fn marker(n: usize, answer: &str) -> String {
        format!("<!-- gitoodo:answer v2 id=\"intake-approval-{n}\" -->\n{answer}")
    }

    #[test]
    fn approval_is_read_from_trusted_answers_only() {
        let trusted = |l: &str| l == "human";
        let block = comment("bot", &approval_block(1));
        let cases: Vec<(&str, Vec<Comment>, Approval)> = vec![
            ("none", vec![], Approval::None),
            ("asked", vec![block.clone()], Approval::Open),
            (
                "plain yes",
                vec![block.clone(), comment("human", "1 yes")],
                Approval::Yes,
            ),
            (
                "marker yes",
                vec![block.clone(), comment("human", &marker(1, "1 yes"))],
                Approval::Yes,
            ),
            (
                "no",
                vec![block.clone(), comment("human", "1 no")],
                Approval::No,
            ),
            (
                "the stranger cannot approve",
                vec![block.clone(), comment("stranger", "1 yes")],
                Approval::Open,
            ),
            (
                "answer for another block",
                vec![block.clone(), comment("human", &marker(2, "1 yes"))],
                Approval::Open,
            ),
            (
                "answer before the question",
                vec![comment("human", "1 yes"), block.clone()],
                Approval::Open,
            ),
            (
                "refusal is stale after the closing comment (reopened)",
                vec![
                    block.clone(),
                    comment("human", "1 no"),
                    comment("bot", REJECTED),
                ],
                Approval::None,
            ),
            (
                "a block of someone else is no question",
                vec![comment("stranger", &approval_block(1))],
                Approval::None,
            ),
            (
                "a block of a trusted person (earlier connected account) counts as asked",
                vec![comment("human", &approval_block(1))],
                Approval::Open,
            ),
        ];
        for (name, comments, want) in cases {
            assert_eq!(
                scan(&comments, "bot", "stranger", &trusted).approval,
                want,
                "{name}"
            );
        }
        let again = vec![block, comment("human", "1 no"), comment("bot", REJECTED)];
        assert_eq!(scan(&again, "bot", "stranger", &trusted).approvals, 1);
    }

    /// A worker parks on its own question after the intake approval was answered (#930): the
    /// issue has `needs-human` and no status, but the earlier yes must not end the new wait.
    #[test]
    fn a_workers_question_after_the_approval_is_not_the_intakes() {
        let trusted = |l: &str| l == "human";
        let worker = "<!-- gitoodo:questions v2 id=\"q-appid\" kind=\"worker\" -->\n@human **human**\n1. Which app id? (text)\n<!-- /gitoodo:questions -->\n";
        let answered = vec![
            comment("bot", &approval_block(1)),
            comment("human", "1 yes"),
        ];
        let found = scan(&answered, "bot", "stranger", &trusted);
        assert_eq!(found.approval, Approval::Yes);
        assert!(!found.newer_question);
        let mut asked = answered.clone();
        asked.push(comment("bot", worker));
        let found = scan(&asked, "bot", "stranger", &trusted);
        assert_eq!(found.approval, Approval::Yes);
        assert!(found.newer_question, "the worker's question is newer");
        // Asked again later: the intake's own question is the newest once more.
        asked.push(comment("bot", &approval_block(2)));
        assert!(!scan(&asked, "bot", "stranger", &trusted).newer_question);
    }

    /// The orchestrator writes with the human's own account (no worker account, #764): the
    /// question and the answer are both by `silvio`. The question itself never answers, a later
    /// Gitoodo note under the same login neither; the human's yes does, and then the issue is
    /// ready (the classifier drops `needs-human`).
    #[test]
    fn an_approval_asked_with_the_humans_own_account_is_answered_only_by_a_later_reply() {
        let trusted = |l: &str| l == "silvio";
        let own = approval_block(1).replace("@human **human**", "@silvio **silvio**");
        let block = comment("silvio", &own);
        let note = comment(
            "silvio",
            &crate::authorship::mark("gitoodo: waiting for the maintainer."),
        );
        let cases: Vec<(&str, Vec<Comment>, Approval)> = vec![
            ("asked", vec![block.clone()], Approval::Open),
            (
                "a gitoodo note",
                vec![block.clone(), note.clone()],
                Approval::Open,
            ),
            (
                "a worker's comment",
                vec![block.clone(), comment("claude-code", "Lab run is green.")],
                Approval::Open,
            ),
            (
                "the app's answer",
                vec![block.clone(), note, comment("silvio", &marker(1, "1 yes"))],
                Approval::Yes,
            ),
        ];
        for (name, comments, want) in cases {
            let found = scan(&comments, "silvio", "claude-code", &trusted);
            assert_eq!(found.approval, want, "{name}");
            let step = decide(Facts {
                author_trusted: false,
                body_complete: true,
                approval: found.approval,
                clarification: found.clarification,
            });
            let want_step = if want == Approval::Yes {
                Step::Ready(Reason::Approved)
            } else {
                Step::Wait
            };
            assert_eq!(step, want_step, "{name}");
        }
    }

    #[test]
    fn clarification_is_answered_by_the_author_or_a_trusted_person() {
        let trusted = |l: &str| l == "human";
        let block = comment(
            "bot",
            "<!-- gitoodo:questions v2 id=\"intake-clarify-1\" kind=\"clarification\" -->\n@author **author** (answer like `1a` or `2 yes`)\n1. What? (text)\n<!-- /gitoodo:questions -->\n",
        );
        let long = "The export button crashes when the list is empty.";
        let cases: Vec<(&str, Vec<Comment>, Clarification)> = vec![
            ("none", vec![], Clarification::None),
            ("asked", vec![block.clone()], Clarification::Open),
            (
                "author writes details",
                vec![block.clone(), comment("author", long)],
                Clarification::Answered,
            ),
            (
                "author answers in the format",
                vec![block.clone(), comment("author", "1 \"crashes\"")],
                Clarification::Answered,
            ),
            (
                "short chatter is no answer",
                vec![block.clone(), comment("author", "ok")],
                Clarification::Open,
            ),
            (
                "a third person is no answer",
                vec![block.clone(), comment("other", long)],
                Clarification::Open,
            ),
            (
                "a trusted person may answer",
                vec![block.clone(), comment("human", long)],
                Clarification::Answered,
            ),
            (
                "the bot never answers itself",
                vec![block.clone(), comment("bot", long)],
                Clarification::Open,
            ),
        ];
        for (name, comments, want) in cases {
            assert_eq!(
                scan(&comments, "bot", "author", &trusted).clarification,
                want,
                "{name}"
            );
        }
    }

    /// Every intake step a foreign contribution can go through, run as the classifier would
    /// on consecutive runs: it is asked exactly once, and a reopen after a refusal is the
    /// only way to a second question (#705).
    #[test]
    fn a_foreign_contribution_gets_at_most_one_question() {
        let trusted = |l: &str| l == "human";
        let asks = |comments: &[Comment], body_complete: bool| {
            let found = scan(comments, "bot", "stranger", &trusted);
            decide(Facts {
                author_trusted: false,
                body_complete,
                approval: found.approval,
                clarification: found.clarification,
            })
        };
        for complete in [true, false] {
            let mut thread = Vec::new();
            assert_eq!(asks(&thread, complete), Step::AskApproval);
            thread.push(comment("bot", &approval_block(1)));
            // Re-runs while the question is open, and chatter from the author, ask nothing.
            assert_eq!(asks(&thread, complete), Step::Wait);
            thread.push(comment(
                "stranger",
                "any news on this one? it would be great",
            ));
            assert_eq!(asks(&thread, complete), Step::Wait);
            // Under another connected account the old question still counts.
            let moved = scan(&thread, "new-bot", "stranger", &trusted);
            assert_eq!(
                moved.approval,
                Approval::None,
                "the old bot is not trusted here"
            );
            let with_old = |l: &str| l == "human" || l == "bot";
            assert_eq!(
                scan(&thread, "new-bot", "stranger", &with_old).approval,
                Approval::Open
            );
            thread.push(comment("human", "1 yes"));
            assert_eq!(
                asks(&thread, complete),
                Step::Ready(Reason::Approved),
                "complete: {complete}"
            );
        }
    }

    #[test]
    fn the_question_to_a_foreign_author_is_friendly_and_never_recommends() {
        let spec = approval_spec(
            1,
            "maintainer".into(),
            "stranger",
            "Fix  the \"login\"",
            true,
            Permission::Read,
            Locale::En,
        );
        assert_eq!(spec.id, "intake-approval-1");
        assert_eq!(spec.to, "maintainer");
        assert_eq!(
            spec.context,
            vec![
                "Thanks for opening this! A maintainer decides before an AI agent works on it; \
                 the answer will be posted here."
                    .to_owned(),
                "The author (`stranger`) has no write access to this repository, so Gitoodo \
                 waits for a maintainer's approval. Own bot accounts can be added to the trusted \
                 authors in Gitoodo."
                    .to_owned(),
            ]
        );
        // Nobody is mentioned in the context: the header asks the maintainer, the author (often
        // an own bot account) is not pinged again.
        assert!(
            spec.context.iter().all(|line| !line.contains('@')),
            "{spec:?}"
        );
        // A failed permission lookup does not claim missing write access.
        let unknown = approval_spec(
            1,
            "maintainer".into(),
            "agent-bot",
            "x",
            true,
            Permission::Unknown,
            Locale::En,
        );
        assert!(
            unknown.context[1]
                .starts_with("Gitoodo could not confirm that the author (`agent-bot`)"),
            "{:?}",
            unknown.context
        );
        assert_eq!(
            spec.questions[0].text,
            "Should Gitoodo work on \"Fix the 'login'\"?"
        );
        assert_eq!(spec.questions[0].kind, "yesno");
        assert_eq!(
            spec.questions[0].recommendation, None,
            "never defaults to yes"
        );
        let short = approval_spec(
            2,
            "maintainer".into(),
            "stranger",
            "x",
            false,
            Permission::Read,
            Locale::En,
        );
        assert_eq!(short.context.len(), 3);
        assert!(short.context[2].contains("description is short"));
        // The rendered block is a valid approval question the parser reads back.
        let body = render_in(&short, BlockKind::Approval, Locale::En).unwrap();
        let blocks = parse_questions(&body);
        assert_eq!(blocks.len(), 1);
        assert_eq!(blocks[0].kind, BlockKind::Approval);
        assert_eq!(blocks[0].id, "intake-approval-2");
        assert!(body.contains("the answer will be posted here"), "{body}");

        let ask = clarification_spec(1, "stranger", Locale::En);
        assert_eq!(ask.to, "stranger");
        assert!(ask.context[0].starts_with("Thanks for opening this!"));
        let body = render_in(&ask, BlockKind::Clarification, Locale::En).unwrap();
        assert_eq!(parse_questions(&body)[0].kind, BlockKind::Clarification);

        let refusal = refusal_comment("maintainer", Locale::En);
        assert!(refusal.starts_with("Thanks for the contribution. @maintainer decided"));
        assert!(refusal.contains("reopen it"));
        assert!(refusal.contains(REJECTED));
    }

    /// The language on the forge (#980) changes only the human-read text: every rendered intake
    /// block parses to the same id, kind, question kinds and recommendation in all six
    /// languages, and the machine-read parts stay English.
    #[test]
    fn intake_questions_in_every_language_keep_their_machine_parts() {
        let read = |body: &str| {
            let blocks = parse_questions(body);
            assert_eq!(blocks.len(), 1, "{body}");
            let b = &blocks[0];
            (
                b.id.clone(),
                b.kind,
                b.questions
                    .iter()
                    .map(|q| (q.kind, q.recommended.clone()))
                    .collect::<Vec<_>>(),
            )
        };
        let specs = |locale| {
            [
                (
                    approval_spec(
                        2,
                        "maintainer".into(),
                        "stranger",
                        "Fix \"login\"",
                        false,
                        Permission::Unknown,
                        locale,
                    ),
                    BlockKind::Approval,
                ),
                (
                    follow_up_approval_spec(
                        1,
                        "maintainer".into(),
                        "x",
                        Proposed::FollowUp(Some("#7".into())),
                        locale,
                    ),
                    BlockKind::Approval,
                ),
                (
                    follow_up_approval_spec(1, "m".into(), "x", Proposed::Part(9), locale),
                    BlockKind::Approval,
                ),
                (
                    clarification_spec(1, "stranger", locale),
                    BlockKind::Clarification,
                ),
            ]
        };
        let english: Vec<_> = specs(Locale::En)
            .iter()
            .map(|(spec, kind)| read(&render_in(spec, *kind, Locale::En).unwrap()))
            .collect();
        for locale in Locale::ALL {
            for ((spec, kind), want) in specs(locale).iter().zip(&english) {
                let body = render_in(spec, *kind, locale).unwrap();
                assert_eq!(&read(&body), want, "{locale:?}: {body}");
                for fixed in [
                    "<!-- gitoodo:questions v2 id=\"",
                    "<!-- /gitoodo:questions -->",
                    "@",
                ] {
                    assert!(body.contains(fixed), "{locale:?}: {body}");
                }
                if spec.questions[0].kind == "yesno" {
                    assert!(
                        body.contains("? (yes/no)")
                            || body.contains("؟ (yes/no)")
                            || body.contains("？ (yes/no)"),
                        "{locale:?}: {body}"
                    );
                } else {
                    assert!(body.contains(" (text)"), "{locale:?}: {body}");
                }
            }
            let refusal = refusal_comment("maintainer", locale);
            assert!(refusal.contains("@maintainer"), "{locale:?}");
            assert!(refusal.ends_with(&format!("{REJECTED}\n")), "{locale:?}");
        }
        let german = approval_spec(
            1,
            "m".into(),
            "s",
            "Fix",
            true,
            Permission::Read,
            Locale::De,
        );
        assert!(german.context[0].starts_with("Danke"), "{german:?}");
        assert_eq!(german.questions[0].text, "Soll Gitoodo an „Fix“ arbeiten?");
        let body = render_in(&german, BlockKind::Approval, Locale::De).unwrap();
        assert!(body.contains("(Antwort z. B. `1a` oder `2 ja`)"), "{body}");
    }

    #[test]
    fn milestone_decision_table() {
        let steps = [
            (MilestoneAsk::None, MilestoneStep::Ask),
            (MilestoneAsk::Open, MilestoneStep::Wait),
            (MilestoneAsk::Yes, MilestoneStep::Create),
            (MilestoneAsk::Created, MilestoneStep::Ask),
            (MilestoneAsk::No(27), MilestoneStep::Wait),
            (MilestoneAsk::No(28), MilestoneStep::Ask),
        ];
        for (state, want) in steps {
            assert_eq!(milestone_step(state), want, "{state:?}");
        }
    }

    /// The milestone question offers the version suggestion (#1142), not "the last number plus
    /// one": the highest raise of the release's issues on the last released version.
    #[test]
    fn milestone_question_offers_the_version_suggestion() {
        use super::super::config::Profile;
        use super::super::version::{Scheme, VersionConfig, service_title};
        let m = |title: &str| Milestone {
            id: 1,
            title: title.into(),
            open: false,
            due: None,
            ..Milestone::default()
        };
        let issue = |number: u64, labels: &[&str]| ManagedIssue {
            issue: Issue {
                repo: "o/r".into(),
                number,
                kind: IssueKind::Issue,
                title: format!("Issue {number}"),
                body: String::new(),
                labels: labels.iter().map(|l| (*l).to_owned()).collect(),
                assignees: vec![],
                author: "maik".into(),
                last_commenter: None,
                comments: 0,
                open: true,
                updated_at: OffsetDateTime::UNIX_EPOCH,
                html_url: String::new(),
            },
            milestone: None,
            milestone_title: None,
            created_at: OffsetDateTime::UNIX_EPOCH,
            closed_at: None,
            issue_type: None,
        };
        let repo = Repo {
            full_name: "o/r".into(),
            owner: "o".into(),
            forge_id: 1,
            html_url: String::new(),
            size_kb: None,
        };
        let profile = Profile::default();
        let today = time::macros::date!(2026 - 11 - 19);
        let semver = VersionConfig::default();
        let title = |config: &VersionConfig,
                     issues: &[ManagedIssue],
                     milestones: &[Milestone],
                     tags: &[&str]| {
            let tags: Vec<String> = tags.iter().map(|t| (*t).to_owned()).collect();
            service_title(
                config,
                issues,
                milestones,
                Some(&tags),
                &repo,
                &profile,
                today,
            )
        };
        let next = [issue(1, &["release:next"])];
        let feature = [issue(1, &["release:next", "feature"])];
        let breaking = [
            issue(1, &["release:next", "breaking"]),
            issue(2, &["release:next", "bug"]),
        ];
        // No release yet: the scheme's first version, as before.
        assert_eq!(title(&semver, &next, &[], &[]).unwrap(), "0.1.0");
        assert_eq!(
            title(&semver, &next, &[m("backlog")], &[]).unwrap(),
            "0.1.0"
        );
        // Not a version, so not a release: neither a sprint nor a titled release counts.
        assert_eq!(
            title(&semver, &next, &[m("Release 7 final")], &[]).unwrap(),
            "0.1.0"
        );
        // A patch by default, more when the release's issues ask for it.
        assert_eq!(
            title(&semver, &next, &[m("v1.9.9"), m("v1.10.2")], &[]).unwrap(),
            "v1.10.3"
        );
        assert_eq!(
            title(&semver, &feature, &[m("v1.4.2")], &[]).unwrap(),
            "v1.5.0"
        );
        assert_eq!(
            title(&semver, &breaking, &[m("v1.4.2")], &[]).unwrap(),
            "v2.0.0"
        );
        // Only issues of the release count: a feature outside it does not raise the minor part.
        assert_eq!(
            title(
                &semver,
                &[issue(1, &["release:next"]), issue(2, &["feature"])],
                &[m("v1.4.2")],
                &[]
            )
            .unwrap(),
            "v1.4.3"
        );
        // Tags count as releases too; a sprint never does.
        assert_eq!(
            title(&semver, &feature, &[m("v1.4"), m("Sprint 12")], &["v1.6.0"]).unwrap(),
            "v1.7.0"
        );
        // A prefix word of the last release is kept; a build number counts up.
        assert_eq!(
            title(&semver, &next, &[m("Release 7")], &[]).unwrap(),
            "Release 7.0.1"
        );
        let build = VersionConfig {
            scheme: Scheme::Build,
            ..VersionConfig::default()
        };
        assert_eq!(
            title(&build, &next, &[m("Release 7")], &[]).unwrap(),
            "Release 8"
        );
        // The service never starts the repository's script: no title, a reason instead.
        let script = VersionConfig {
            scheme: Scheme::Script {
                command: "echo 1.0.0".into(),
            },
            ..VersionConfig::default()
        };
        assert!(
            title(&script, &next, &[], &[])
                .unwrap_err()
                .contains("script")
        );
        // A calendar pattern without a counter cannot release twice in a month.
        let monthly = VersionConfig {
            scheme: Scheme::Calendar {
                pattern: "YYYY.MM".into(),
            },
            ..VersionConfig::default()
        };
        assert_eq!(
            title(&monthly, &next, &[m("2026.10")], &[]).unwrap(),
            "2026.11"
        );
        assert!(
            title(&monthly, &next, &[m("2026.11")], &[])
                .unwrap_err()
                .contains("counter")
        );
    }
}
