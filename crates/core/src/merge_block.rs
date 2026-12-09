//! Why the forge refused a merge, and what happens next (#942).
//!
//! When the forge refuses a merge for its branch protection, the dispatcher reads the rule of the
//! base branch and names the concrete cause ([`judge`] is pure, [`diagnose`] gathers the facts):
//! the merge account is not on the merge allowlist, a required check never reported or failed,
//! approvals are missing, or the branch is behind a rule that refuses outdated branches.
//!
//! A required check without a status on the head is not taken for a setting at once: when the
//! same check reported on the base branch's head or on another open pull request
//! ([`reported_elsewhere`]), it works and merely did not run for this one commit (a CI trigger
//! that skipped it, say a title edit in the same second as the push). That is
//! [`BlockCause::CheckNotRun`]. A head behind its base may lack the workflow that reports the
//! check, and no start helps there: the dispatcher brings the base in first (a conflict goes the
//! usual conflict way). On a head that has the base it starts CI for the head again
//! ([`crate::forge::ForgeAdapter::rerun_checks`]) at most [`RERUNS_PER_HEAD`] times, waits
//! [`RERUN_WAIT`] after each ([`Reruns`]), and only then shows a card, which says what was tried
//! and offers to start the check again. Only a check that reported nowhere is
//! [`BlockCause::CheckMissing`], a setting.
//!
//! What the orchestrator can fix itself it fixes (an outdated branch is updated, a failed check
//! goes back to the worker, a check that skipped the head is started again). A cause in the repository settings is kept in `merge-blocks.json` in
//! the state folder: the app shows each entry once as a card in "Asked of me", the dispatcher
//! notifies once per pull request and cause ([`record`] says when), makes no further merge attempt
//! and reads the rule again on each re-check until the cause is gone. Nothing here holds a token.
//!
//! Two cards are no setting (#1880): a refusal the rule does not explain ([`BlockCause::Unknown`])
//! names what Gitoodo checked and found fine and quotes the forge's own message, and a merge the
//! forge keeps answering with a server error ([`BlockCause::Server`]) says exactly that. Both keep
//! the merge attempts going (with back-off); the person can ask for the next one at once
//! ([`request_retry`]).

use crate::forge::settings::BranchRules;
use crate::forge::{ForgeAdapter, ForgeError};
use crate::model::{ChecksState, ForgeKind, RequiredChecks};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

const FILE_NAME: &str = "merge-blocks.json";

/// The concrete cause of a refused merge.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BlockCause {
    /// The rule lets only listed accounts merge, and the merge account is not among them.
    MergeAllowlist,
    /// A check the rule requires never reported on the pull request, nor on the other recent
    /// commits Gitoodo read (its name matches no check the CI runs), or those could not be read.
    CheckMissing,
    /// A check the rule requires did not report on the pull request's head, but it did on the
    /// base branch's head or another open pull request: CI did not run it for this one commit.
    CheckNotRun,
    /// A check the rule requires failed.
    CheckFailing,
    /// The rule requires more approving reviews than the pull request has.
    Approvals,
    /// The rule refuses a branch that lacks the newest commit of the base branch.
    Outdated,
    /// The rule could be read, and none of its settings explains the refusal.
    Unknown,
    /// The rule could not be read (no permission, or the forge does not report it).
    Unreadable,
    /// No refusal of the branch protection: the forge answered the merge with a server error
    /// (5xx) several times in a row (#1880).
    Server,
    /// No refusal of the forge: Gitoodo holds the merge, because the pull request touches a
    /// promise of the repository (`.gitoodo/promises.md`, #2349) whose check its delivery did not
    /// report as passed. [`Block::promises`] names them; a delivery with passing checks ends it.
    Promise,
}

/// What Gitoodo read for a [`BlockCause::Unknown`] and found fine (#1880), so the card says what
/// is ruled out.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Fine {
    /// The merge account is on the rule's merge allowlist.
    Allowlist,
    /// Every check the rule requires reported success.
    Checks,
    /// The pull request has the approvals the rule requires (or it requires none).
    Approvals,
    /// The branch contains the base branch's newest commit.
    UpToDate,
}

impl BlockCause {
    /// The orchestrator fixes it without a person: an outdated branch is updated, a failed check
    /// goes back to the worker, a check that did not run for the head is started again (a person
    /// only sees it once [`RERUNS_PER_HEAD`] starts brought nothing).
    #[must_use]
    pub const fn self_fixable(self) -> bool {
        matches!(
            self,
            Self::Outdated | Self::CheckFailing | Self::CheckNotRun
        )
    }

    /// Whether the refusal is worth a notification: only a person ends it. An outdated branch and
    /// a failed check are fixed by the orchestrator, a forge that answers with server errors is
    /// retried (its card stays in "Asked of me"); a check that did not run only reaches a person
    /// once Gitoodo's own starts brought nothing.
    #[must_use]
    pub const fn notifies(self) -> bool {
        !matches!(self, Self::Outdated | Self::CheckFailing | Self::Server)
    }

    /// A setting of the repository blocks every merge until it changes: no merge attempt is made
    /// until a re-check finds the cause gone.
    #[must_use]
    pub const fn in_settings(self) -> bool {
        matches!(
            self,
            Self::MergeAllowlist | Self::CheckMissing | Self::Approvals
        )
    }

    /// No merge attempt is made until a re-check of the rule finds the cause gone: a setting
    /// ([`Self::in_settings`]), or a check that did not run for the head, which the re-check
    /// starts again while [`Reruns`] allows.
    #[must_use]
    pub const fn holds_merges(self) -> bool {
        self.in_settings() || matches!(self, Self::CheckNotRun)
    }

    /// English wording for the alert file and the log.
    #[must_use]
    pub const fn describe(self) -> &'static str {
        match self {
            Self::MergeAllowlist => {
                "the merge was refused: the merge account is not on the merge allowlist of the base branch"
            }
            Self::CheckMissing => {
                "the merge was refused: a check the base branch requires never reported"
            }
            Self::CheckNotRun => {
                "the merge was refused: a required check that reports elsewhere did not run for this head"
            }
            Self::CheckFailing => "the merge was refused: a check the base branch requires failed",
            Self::Approvals => "the merge was refused: approvals are missing",
            Self::Outdated => "the merge was refused: the branch is behind its base",
            Self::Unknown => {
                "the merge was refused by the branch protection; its readable rules do not say why"
            }
            Self::Unreadable => {
                "the merge was refused by the branch protection; its rules could not be read"
            }
            Self::Server => "the merge failed: the forge answered with a server error repeatedly",
            Self::Promise => {
                "the merge is held: a promise of the repository was not checked or its check failed"
            }
        }
    }
}

/// A diagnosed refusal: the cause and what the card and the notification name.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Block {
    pub cause: BlockCause,
    pub forge: ForgeKind,
    /// The base branch the pull request merges into.
    pub branch: String,
    /// Name of the protection rule that applies, when known (a pattern such as `release/*` on
    /// Forgejo/Gitea).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rule: Option<String>,
    /// The account the orchestrator merges with.
    pub login: String,
    /// The checks a [`BlockCause::CheckMissing`], [`BlockCause::CheckNotRun`] or
    /// [`BlockCause::CheckFailing`] is about.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub checks: Vec<String>,
    /// For a missing check: the base branch's head or other open pull requests were read, so a
    /// [`BlockCause::CheckMissing`] is known to report nowhere; `false` when that read failed.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub looked_elsewhere: bool,
    /// How often Gitoodo started CI for the head again ([`BlockCause::CheckNotRun`]).
    #[serde(default, skip_serializing_if = "is_zero")]
    pub reruns: u32,
    /// The last start of CI for the head failed (the forge refused closing and reopening the
    /// pull request, or a new pipeline).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub rerun_failed: bool,
    /// The head lacks commits of the base, so likely the workflow that reports the check, and the
    /// house rules keep Gitoodo from bringing the base in ([`BlockCause::CheckNotRun`]).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub behind: bool,
    /// Approvals the rule requires and the pull request has ([`BlockCause::Approvals`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub required_approvals: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub approvals: Option<u32>,
    /// Gitoodo can apply the fix through the forge's API ("Allow the merge account"); it still
    /// needs admin rights on the repository.
    #[serde(default)]
    pub fixable: bool,
    /// The forge page with the rule (branch protection settings).
    pub settings_url: String,
    /// The forge's own words on the refused or failed merge (#1880), token-free and capped;
    /// absent when it gave none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
    /// What was read and found fine ([`BlockCause::Unknown`], #1880), in a fixed order.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub fine: Vec<Fine>,
    /// The pull request on the forge (#1880); empty in entries written before.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub pull_url: String,
    /// The promises a [`BlockCause::Promise`] is about, with why each holds the merge.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub promises: Vec<HeldPromise>,
    /// The head commit the card is about ([`BlockCause::Promise`]): "Merge anyway" and "Run the
    /// check" apply to it alone (#3003).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub head: String,
}

/// A promise that holds a merge ([`BlockCause::Promise`]).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HeldPromise {
    pub promise: String,
    pub unmet: crate::promises::Unmet,
}

/// The card of a merge the promises `unmet` of the repository hold (#2349) for pull request
/// `pull` into `branch`; no rule of the forge is involved.
#[must_use]
pub fn promise_block(
    forge: ForgeKind,
    html_url: &str,
    (branch, pull): (&str, u64),
    head: &str,
    unmet: &[(String, crate::promises::Unmet)],
) -> Block {
    Block {
        cause: BlockCause::Promise,
        forge,
        branch: branch.to_owned(),
        rule: None,
        login: String::new(),
        checks: unmet.iter().map(|(p, _)| p.clone()).collect(),
        looked_elsewhere: false,
        reruns: 0,
        rerun_failed: false,
        behind: false,
        required_approvals: None,
        approvals: None,
        fixable: false,
        settings_url: String::new(),
        message: None,
        fine: Vec::new(),
        pull_url: pull_url(forge, html_url, pull),
        head: head.to_owned(),
        promises: unmet
            .iter()
            .map(|(promise, unmet)| HeldPromise {
                promise: promise.clone(),
                unmet: *unmet,
            })
            .collect(),
    }
}

#[expect(
    clippy::trivially_copy_pass_by_ref,
    reason = "serde's skip_serializing_if passes a reference"
)]
const fn is_zero(n: &u32) -> bool {
    *n == 0
}

/// Longest forge message a card quotes, in characters.
pub const MESSAGE_CHARS: usize = 300;

/// The forge's message as a card quotes it: one line, trimmed and capped; `None` when empty.
#[must_use]
pub fn quoted_message(message: &str) -> Option<String> {
    let line = message.split_whitespace().collect::<Vec<_>>().join(" ");
    if line.is_empty() {
        return None;
    }
    let mut out: String = line.chars().take(MESSAGE_CHARS).collect();
    if line.chars().count() > MESSAGE_CHARS {
        out.push('…');
    }
    Some(out)
}

/// The web page of pull request `pull` under the repository page `html_url`.
#[must_use]
pub fn pull_url(forge: ForgeKind, html_url: &str, pull: u64) -> String {
    let base = html_url.trim_end_matches('/');
    match forge {
        ForgeKind::Gitea => format!("{base}/pulls/{pull}"),
        ForgeKind::GitHub => format!("{base}/pull/{pull}"),
        ForgeKind::GitLab => format!("{base}/-/merge_requests/{pull}"),
    }
}

/// The card of a merge the forge answered with server errors (#1880): no rule was read, the
/// forge's `message` is quoted.
#[must_use]
pub fn server_block(at: Subject<'_>, message: &str) -> Block {
    Block {
        cause: BlockCause::Server,
        forge: at.forge,
        branch: at.branch.to_owned(),
        rule: None,
        login: at.login.to_owned(),
        checks: Vec::new(),
        looked_elsewhere: false,
        reruns: 0,
        rerun_failed: false,
        behind: false,
        required_approvals: None,
        approvals: None,
        fixable: false,
        settings_url: settings_url(at.forge, &at.repo.html_url, None),
        message: quoted_message(message),
        fine: Vec::new(),
        pull_url: pull_url(at.forge, &at.repo.html_url, at.pull),
        promises: Vec::new(),
        head: String::new(),
    }
}

/// What [`judge`] decides from.
#[derive(Debug, Clone, Default)]
pub struct Facts {
    /// `None`: the rule could not be read.
    pub rules: Option<BranchRules>,
    /// The checks of the pull request's head; `None` when they could not be read.
    pub checks: Option<RequiredChecks>,
    /// The head contains the base branch's newest commit; `None` when unknown.
    pub up_to_date: Option<bool>,
    /// Counting approvals; `None` when they could not be read or are not needed.
    pub approvals: Option<u32>,
    /// Names of the checks reported on other recent commits (the base branch's head, other open
    /// pull requests, [`reported_elsewhere`]); `None` when none of them could be read or they
    /// were not needed (no required check is missing).
    pub elsewhere: Option<Vec<String>>,
}

fn matches(required: &str, reported: &str) -> bool {
    required == reported || crate::forge::glob::matches(required, reported, None)
}

/// The required checks of `rules` that no check of `checks` reported (globs match), in the
/// rule's order. The setup check (#942) uses it on the newest open pull request.
#[must_use]
pub fn never_reported(rules: &BranchRules, checks: &RequiredChecks) -> Vec<String> {
    rules
        .required_contexts
        .as_deref()
        .unwrap_or_default()
        .iter()
        .filter(|name| !checks.reported.iter().any(|c| matches(name, &c.name)))
        .cloned()
        .collect()
}

/// What `facts` show to be fine for `login` (#1880): the allowlist lists it, every required check
/// succeeded, the approvals are there (or none are required), the branch is current. Only what
/// was actually read counts.
#[must_use]
pub fn fine(facts: &Facts, login: &str) -> Vec<Fine> {
    let Some(rules) = facts.rules.as_ref() else {
        return Vec::new();
    };
    let mut out = Vec::new();
    if rules.may_merge(login) == Some(true) {
        out.push(Fine::Allowlist);
    }
    let required = rules.required_contexts.as_deref().unwrap_or_default();
    if let Some(checks) = facts.checks.as_ref()
        && !required.is_empty()
        && required.iter().all(|name| {
            checks
                .reported
                .iter()
                .any(|c| matches(name, &c.name) && c.state == ChecksState::Success)
        })
    {
        out.push(Fine::Checks);
    }
    match (rules.required_approvals, facts.approvals) {
        (Some(0), _) => out.push(Fine::Approvals),
        (Some(needed), Some(have)) if have >= needed => out.push(Fine::Approvals),
        _ => {}
    }
    if facts.up_to_date == Some(true) {
        out.push(Fine::UpToDate);
    }
    out
}

/// The cause, with the checks it is about. Order: what a person has to change in the settings
/// first (merge allowlist, checks that never report), then what the orchestrator or a reviewer
/// settles (checks that did not run for the head, failed checks, approvals, an outdated branch).
///
/// A required check without a status on the head is [`BlockCause::CheckNotRun`] when every such
/// check reported elsewhere ([`Facts::elsewhere`]); one that reported nowhere, or that nobody
/// could look for, is [`BlockCause::CheckMissing`] and named alone.
#[must_use]
pub fn judge(facts: &Facts, login: &str) -> (BlockCause, Vec<String>) {
    let Some(rules) = facts.rules.as_ref() else {
        return (BlockCause::Unreadable, Vec::new());
    };
    if rules.may_merge(login) == Some(false) {
        return (BlockCause::MergeAllowlist, Vec::new());
    }
    let reported = facts
        .checks
        .as_ref()
        .map(|c| c.reported.as_slice())
        .unwrap_or_default();
    let required = rules.required_contexts.as_deref().unwrap_or_default();
    if let Some(checks) = facts.checks.as_ref() {
        let missing = never_reported(rules, checks);
        if !missing.is_empty() {
            let Some(elsewhere) = facts.elsewhere.as_deref() else {
                return (BlockCause::CheckMissing, missing);
            };
            let nowhere: Vec<String> = missing
                .iter()
                .filter(|name| !elsewhere.iter().any(|seen| matches(name, seen)))
                .cloned()
                .collect();
            if nowhere.is_empty() {
                return (BlockCause::CheckNotRun, missing);
            }
            return (BlockCause::CheckMissing, nowhere);
        }
    }
    let failing: Vec<String> = required
        .iter()
        .filter(|name| {
            reported
                .iter()
                .any(|c| matches(name, &c.name) && c.state == ChecksState::Failure)
        })
        .cloned()
        .collect();
    if !failing.is_empty() {
        return (BlockCause::CheckFailing, failing);
    }
    if let (Some(needed), Some(have)) = (rules.required_approvals, facts.approvals)
        && have < needed
    {
        return (BlockCause::Approvals, Vec::new());
    }
    if rules.block_outdated == Some(true) && facts.up_to_date == Some(false) {
        return (BlockCause::Outdated, Vec::new());
    }
    (BlockCause::Unknown, Vec::new())
}

/// The names of the checks reported on recent commits other than pull request `pull`'s head:
/// the head of the base branch `base` first, then the newest open pull requests into it (at most
/// [`crate::readiness::NEWEST_PULLS`]), stopping once every name of `wanted` was seen (globs
/// match). Any status counts, whatever its result: the check reports. `None` when none of them
/// could be read. Costs a branch read and a status read, and the pull requests only when the base
/// branch did not show every wanted check.
pub async fn reported_elsewhere(
    forge: &dyn ForgeAdapter,
    repo: &crate::model::Repo,
    base: &str,
    pull: u64,
    wanted: &[String],
) -> Option<Vec<String>> {
    let mut seen: Vec<String> = Vec::new();
    let mut read = false;
    let covered = |seen: &[String]| {
        wanted
            .iter()
            .all(|name| seen.iter().any(|reported| matches(name, reported)))
    };
    if let Ok(Some(sha)) = forge.branch_head(repo, base).await
        && let Ok(checks) = forge.commit_checks(repo, &sha).await
    {
        read = true;
        seen.extend(checks.into_iter().map(|c| c.name));
    }
    if !covered(&seen)
        && let Ok(numbers) = forge
            .open_pulls_into(repo, base, crate::readiness::NEWEST_PULLS + 1)
            .await
    {
        for number in numbers
            .into_iter()
            .filter(|n| *n != pull)
            .take(crate::readiness::NEWEST_PULLS)
        {
            let Ok(checks) = forge.required_checks(repo, number).await else {
                continue;
            };
            read = true;
            seen.extend(checks.reported.into_iter().map(|c| c.name));
            if covered(&seen) {
                break;
            }
        }
    }
    seen.sort();
    seen.dedup();
    read.then_some(seen)
}

/// How often the dispatcher starts CI for one head again before it asks a person
/// ([`BlockCause::CheckNotRun`]).
pub const RERUNS_PER_HEAD: u32 = 2;

/// How long the dispatcher waits after starting CI again before it looks whether the check
/// reported. A run that starts reports its statuses as pending within a minute or two; a check
/// that has no status after five minutes was skipped again.
pub const RERUN_WAIT: std::time::Duration = std::time::Duration::from_secs(5 * 60);

/// The CI starts of one pull request's head for a check that did not run for it
/// ([`BlockCause::CheckNotRun`]); a new head starts from zero. Never more than
/// [`RERUNS_PER_HEAD`] on its own; a person's request from the card ("Start the check again")
/// is one more each time, never a loop.
#[derive(Debug, Clone, Default)]
pub struct Reruns {
    head: String,
    done: u32,
    at: Option<std::time::Instant>,
    /// Gitoodo itself brought the base into this head.
    updated: bool,
}

/// What [`Reruns::next`] decides.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RerunStep {
    /// Start CI for the head again now (counted).
    Rerun,
    /// CI was started again recently: look again after this.
    Wait(std::time::Duration),
    /// [`RERUNS_PER_HEAD`] starts brought nothing: a person is asked.
    Escalate,
}

impl Reruns {
    /// The next step for `head` at `now`; `asked` is the person's request from the card, which
    /// starts CI again whatever the count. A [`RerunStep::Rerun`] is counted at once.
    pub fn next(&mut self, head: &str, now: std::time::Instant, asked: bool) -> RerunStep {
        if self.head != head {
            *self = Self {
                head: head.to_owned(),
                ..Self::default()
            };
        }
        if !asked && let Some(at) = self.at {
            let since = now.saturating_duration_since(at);
            if since < RERUN_WAIT {
                return RerunStep::Wait(RERUN_WAIT - since);
            }
        }
        if asked || self.done < RERUNS_PER_HEAD {
            self.done += 1;
            self.at = Some(now);
            return RerunStep::Rerun;
        }
        RerunStep::Escalate
    }

    /// Gitoodo brought the base into the branch, which now ends at `head`, at `now`: CI gets
    /// [`RERUN_WAIT`] to report before the first start, and being behind a base that moved on
    /// since is no reason for another update ([`Self::is_updated`]).
    pub fn updated(&mut self, head: &str, now: std::time::Instant) {
        *self = Self {
            head: head.to_owned(),
            done: 0,
            at: Some(now),
            updated: true,
        };
    }

    /// Whether `head` is the one [`Self::updated`] named.
    #[must_use]
    pub fn is_updated(&self, head: &str) -> bool {
        self.updated && self.head == head
    }

    /// How often CI was started again for the current head.
    #[must_use]
    pub const fn done(&self) -> u32 {
        self.done
    }
}

/// The forge page with the branch protection rules of `html_url`, at the rule where the forge
/// links one.
#[must_use]
pub fn settings_url(forge: ForgeKind, html_url: &str, rule: Option<&str>) -> String {
    let base = html_url.trim_end_matches('/');
    match forge {
        ForgeKind::Gitea => rule
            .and_then(|rule| {
                let mut url = url::Url::parse(&format!("{base}/settings/branches/edit")).ok()?;
                url.query_pairs_mut().append_pair("rule_name", rule);
                Some(url.to_string())
            })
            .unwrap_or_else(|| format!("{base}/settings/branches")),
        ForgeKind::GitHub => format!("{base}/settings/branches"),
        ForgeKind::GitLab => format!("{base}/-/settings/repository#js-protected-branches-settings"),
    }
}

/// What [`diagnose`] needs to know about the place.
#[derive(Debug, Clone, Copy)]
pub struct Subject<'a> {
    pub forge: ForgeKind,
    pub repo: &'a crate::model::Repo,
    pub pull: u64,
    /// The base branch.
    pub branch: &'a str,
    /// The account the orchestrator merges with.
    pub login: &'a str,
}

/// Reads the rule of the base branch, the head's checks, whether the branch is current and,
/// where the rule requires them, the approvals; then [`judge`]s. `forges` are tried in order for
/// the rule (the repository's own account, which usually may read it, before the merge
/// account). `message` is the forge's own answer to the merge, quoted by the card. A read that
/// fails leaves its fact unknown; this never fails.
pub async fn diagnose(forges: &[&dyn ForgeAdapter], at: Subject<'_>, message: &str) -> Block {
    let mut rules = None;
    let mut reader = forges.first().copied();
    for forge in forges.iter().filter(|_| !at.branch.is_empty()) {
        match forge.branch_rules(at.repo, at.branch).await {
            Ok(found) => {
                rules = Some(found);
                reader = Some(*forge);
                break;
            }
            Err(ForgeError::Forbidden { .. } | ForgeError::NotFound) => {}
            Err(err) => {
                tracing::warn!(event = "dispatch.merge_rules_unread", error = %err, "branch rules not read");
            }
        }
    }
    // GitLab protects branches by role, without the rules read here.
    if at.forge == ForgeKind::GitLab {
        rules = None;
    }
    let mut facts = Facts {
        rules,
        ..Facts::default()
    };
    if let Some(reader) = reader {
        facts.checks = reader.required_checks(at.repo, at.pull).await.ok();
        let missing = match (facts.rules.as_ref(), facts.checks.as_ref()) {
            (Some(rules), Some(checks)) => never_reported(rules, checks),
            _ => Vec::new(),
        };
        if !missing.is_empty() {
            facts.elsewhere =
                reported_elsewhere(reader, at.repo, at.branch, at.pull, &missing).await;
        }
        facts.up_to_date = reader.is_up_to_date(at.repo, at.pull).await.ok();
        if facts
            .rules
            .as_ref()
            .and_then(|r| r.required_approvals)
            .is_some_and(|n| n > 0)
        {
            facts.approvals = reader.pull_approvals(at.repo, at.pull).await.ok();
        }
    }
    let (cause, checks) = judge(&facts, at.login);
    let rule = facts.rules.as_ref().and_then(|r| r.rule.clone());
    let found_fine = if cause == BlockCause::Unknown {
        fine(&facts, at.login)
    } else {
        Vec::new()
    };
    Block {
        cause,
        forge: at.forge,
        branch: at.branch.to_owned(),
        settings_url: settings_url(at.forge, &at.repo.html_url, rule.as_deref()),
        rule,
        login: at.login.to_owned(),
        checks,
        looked_elsewhere: facts.elsewhere.is_some(),
        reruns: 0,
        rerun_failed: false,
        behind: false,
        required_approvals: facts.rules.as_ref().and_then(|r| r.required_approvals),
        approvals: facts.approvals,
        fixable: cause == BlockCause::MergeAllowlist
            && matches!(at.forge, ForgeKind::Gitea | ForgeKind::GitHub),
        message: quoted_message(message),
        fine: found_fine,
        pull_url: pull_url(at.forge, &at.repo.html_url, at.pull),
        promises: Vec::new(),
        head: String::new(),
    }
}

/// One refused merge that waits for a person; the app shows it as a card.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Entry {
    pub account: String,
    /// `owner/name`.
    pub repo: String,
    pub pull: u64,
    /// Historical issue number (kept for the app and older versions). For pull-request work keys
    /// without a separate issue, see [`Self::work_key`].
    pub issue: u64,
    /// General work key (`account/owner/name#N` or `account/owner/name!N`); absent in older
    /// files, where [`Self::work_key`] reads it as an issue key.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub work: Option<crate::work_key::WorkKey>,
    pub block: Block,
    /// Unix seconds since the cause is known.
    pub since: i64,
    /// The person applied the fix from the card; the dispatcher reads the rule again at once and
    /// removes the entry, or clears this flag when the cause is still there.
    #[serde(default)]
    pub fixed: bool,
    /// The person asked for the next merge attempt now ("Try again", #1880); the dispatcher
    /// takes it ([`take_retry`]) and tries at once instead of waiting out its back-off.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub retry: bool,
}

impl Entry {
    /// The work key this refused merge belongs to: [`Self::work`] when recorded, else the legacy
    /// issue key built from `account`, `repo` and `issue`.
    #[must_use]
    pub fn work_key(&self) -> crate::work_key::WorkKey {
        self.work.clone().unwrap_or_else(|| {
            crate::work_key::WorkKey::issue(&self.account, &self.repo, self.issue)
        })
    }

    fn same_place(&self, account: &str, repo: &str, pull: u64) -> bool {
        self.account == account && self.repo == repo && self.pull == pull
    }
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct File {
    #[serde(default)]
    blocks: Vec<Entry>,
}

#[must_use]
pub fn path_in(state_dir: &Path) -> PathBuf {
    state_dir.join(FILE_NAME)
}

/// Every waiting refusal, oldest first; a missing or broken file is none.
#[must_use]
pub fn load(state_dir: &Path) -> Vec<Entry> {
    std::fs::read_to_string(path_in(state_dir))
        .ok()
        .and_then(|text| serde_json::from_str::<File>(&text).ok())
        .map(|f| f.blocks)
        .unwrap_or_default()
}

fn save(state_dir: &Path, blocks: Vec<Entry>) {
    let file = File { blocks };
    let result = serde_json::to_vec_pretty(&file)
        .map_err(std::io::Error::other)
        .and_then(|bytes| {
            crate::store::fsutil::write_atomic(&path_in(state_dir), &bytes)
                .map_err(std::io::Error::other)
        });
    if let Err(err) = result {
        tracing::warn!(event = "dispatch.merge_blocks_not_written", error = %err, "merge blocks not recorded");
    }
}

/// Keeps `entry` (replacing the one of its pull request). `true` when it is to be notified: the
/// pull request had no entry or one with another cause. The same cause again keeps its time, a
/// person's pending [`Entry::retry`] and the forge's message when the new reading has none (a
/// re-check reads the rule without merging), and clears [`Entry::fixed`] (the fix did not help),
/// without a notification.
pub fn record(state_dir: &Path, mut entry: Entry) -> bool {
    let mut blocks = load(state_dir);
    let known = blocks
        .iter()
        .position(|e| e.same_place(&entry.account, &entry.repo, entry.pull));
    let notify = match known {
        Some(i) if blocks[i].block.cause == entry.block.cause => {
            entry.since = blocks[i].since;
            entry.fixed = false;
            entry.retry = blocks[i].retry;
            if entry.block.message.is_none() {
                entry.block.message.clone_from(&blocks[i].block.message);
            }
            if blocks[i] == entry {
                return false;
            }
            blocks[i] = entry;
            false
        }
        Some(i) => {
            blocks[i] = entry;
            true
        }
        None => {
            blocks.push(entry);
            true
        }
    };
    save(state_dir, blocks);
    notify
}

/// The entry of one pull request.
#[must_use]
pub fn find(state_dir: &Path, account: &str, repo: &str, pull: u64) -> Option<Entry> {
    load(state_dir)
        .into_iter()
        .find(|e| e.same_place(account, repo, pull))
}

/// Removes the entry of one pull request (merged, given up, or its cause is gone).
pub fn clear(state_dir: &Path, account: &str, repo: &str, pull: u64) {
    retain(state_dir, |e| !e.same_place(account, repo, pull));
}

/// Removes the entry of one pull request (`account`, `repo`, `pull`) only while it has `cause`
/// (#1880: a server-error card goes once a merge call is answered otherwise; a card of another
/// cause stays).
pub fn clear_cause(state_dir: &Path, (account, repo, pull): (&str, &str, u64), cause: BlockCause) {
    retain(state_dir, |e| {
        !(e.same_place(account, repo, pull) && e.block.cause == cause)
    });
}

/// Keeps only the entries `keep` accepts (the dispatcher drops those of pull requests it no
/// longer waits for).
pub fn retain(state_dir: &Path, keep: impl Fn(&Entry) -> bool) {
    let blocks = load(state_dir);
    let before = blocks.len();
    let kept: Vec<Entry> = blocks.into_iter().filter(|e| keep(e)).collect();
    if kept.len() != before {
        save(state_dir, kept);
    }
}

/// Marks the entry of one pull request as fixed by the person (see [`Entry::fixed`]); `false`
/// without one.
pub fn mark_fixed(state_dir: &Path, account: &str, repo: &str, pull: u64) -> bool {
    let mut blocks = load(state_dir);
    let Some(entry) = blocks
        .iter_mut()
        .find(|e| e.same_place(account, repo, pull))
    else {
        return false;
    };
    entry.fixed = true;
    save(state_dir, blocks);
    true
}

/// Marks the entry of one pull request for an attempt now (see [`Entry::retry`]); `false`
/// without one.
pub fn request_retry(state_dir: &Path, account: &str, repo: &str, pull: u64) -> bool {
    let mut blocks = load(state_dir);
    let Some(entry) = blocks
        .iter_mut()
        .find(|e| e.same_place(account, repo, pull))
    else {
        return false;
    };
    entry.retry = true;
    save(state_dir, blocks);
    true
}

/// Whether the person asked for an attempt now on the entry of one pull request; the request is
/// taken (cleared), so it counts once. The card stays until the attempt settles it.
pub fn take_retry(state_dir: &Path, account: &str, repo: &str, pull: u64) -> bool {
    let mut blocks = load(state_dir);
    let Some(entry) = blocks
        .iter_mut()
        .find(|e| e.same_place(account, repo, pull) && e.retry)
    else {
        return false;
    };
    entry.retry = false;
    save(state_dir, blocks);
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::CheckResult;

    fn rules() -> BranchRules {
        BranchRules {
            protected: true,
            required_checks: Some(true),
            rule: Some("dev".into()),
            merge_allowlist: None,
            merge_teams: Vec::new(),
            required_contexts: Some(vec!["gate".into()]),
            required_approvals: Some(0),
            block_outdated: Some(false),
            ..BranchRules::default()
        }
    }

    fn checks(list: &[(&str, ChecksState)]) -> Option<RequiredChecks> {
        let reported: Vec<CheckResult> = list
            .iter()
            .map(|(n, s)| CheckResult {
                name: (*n).into(),
                state: *s,
            })
            .collect();
        Some(RequiredChecks {
            required_known: true,
            checks: reported.clone(),
            reported,
        })
    }

    fn facts(rules: BranchRules) -> Facts {
        Facts {
            rules: Some(rules),
            checks: checks(&[("gate", ChecksState::Success)]),
            up_to_date: Some(true),
            approvals: Some(0),
            elsewhere: None,
        }
    }

    #[test]
    fn the_cause_table() {
        let login = "gitoodo-bot";
        let allow = |list: &[&str]| BranchRules {
            merge_allowlist: Some(list.iter().map(|s| (*s).to_owned()).collect()),
            ..rules()
        };
        for (facts, want, named) in [
            // The reported case: green checks, mergeable, merge account not on the allowlist.
            (facts(allow(&["owner"])), BlockCause::MergeAllowlist, vec![]),
            (
                facts(allow(&["owner", "Gitoodo-Bot"])),
                BlockCause::Unknown,
                vec![],
            ),
            (facts(rules()), BlockCause::Unknown, vec![]),
            (
                Facts {
                    checks: checks(&[("ci/build", ChecksState::Success)]),
                    ..facts(rules())
                },
                BlockCause::CheckMissing,
                vec!["gate".to_owned()],
            ),
            (
                Facts {
                    checks: checks(&[("gate", ChecksState::Failure)]),
                    ..facts(rules())
                },
                BlockCause::CheckFailing,
                vec!["gate".to_owned()],
            ),
            // A glob context matches the reported check.
            (
                Facts {
                    checks: checks(&[("ci / gate (push)", ChecksState::Success)]),
                    ..facts(BranchRules {
                        required_contexts: Some(vec!["ci / gate*".into()]),
                        ..rules()
                    })
                },
                BlockCause::Unknown,
                vec![],
            ),
            (
                Facts {
                    approvals: Some(1),
                    ..facts(BranchRules {
                        required_approvals: Some(2),
                        ..rules()
                    })
                },
                BlockCause::Approvals,
                vec![],
            ),
            (
                Facts {
                    up_to_date: Some(false),
                    ..facts(BranchRules {
                        block_outdated: Some(true),
                        ..rules()
                    })
                },
                BlockCause::Outdated,
                vec![],
            ),
            // The allowlist wins over an outdated branch: updating alone would not help.
            (
                Facts {
                    up_to_date: Some(false),
                    ..facts(BranchRules {
                        block_outdated: Some(true),
                        ..allow(&[])
                    })
                },
                BlockCause::MergeAllowlist,
                vec![],
            ),
            (
                Facts {
                    rules: None,
                    ..Facts::default()
                },
                BlockCause::Unreadable,
                vec![],
            ),
        ] {
            assert_eq!(judge(&facts, login), (want, named), "{facts:?}");
        }
    }

    /// A required check without a status on the head: it reported on another commit, so it did
    /// not run for this one (`gate/nas` green on `dev`, skipped for a head pushed in the same
    /// second as a title edit); reported nowhere, it is a setting.
    #[test]
    fn a_check_that_reports_elsewhere_did_not_run_and_one_that_reports_nowhere_is_missing() {
        let login = "gitoodo-bot";
        let head = |elsewhere: Option<&[&str]>| Facts {
            checks: checks(&[("ci / lint (pull_request)", ChecksState::Success)]),
            elsewhere: elsewhere.map(|names| names.iter().map(|n| (*n).to_owned()).collect()),
            ..facts(BranchRules {
                required_contexts: Some(vec!["gate/nas".into(), "ci / lint*".into()]),
                ..rules()
            })
        };
        let gate = vec!["gate/nas".to_owned()];
        assert_eq!(
            judge(&head(Some(&["gate/nas", "ci / lint (push)"])), login),
            (BlockCause::CheckNotRun, gate.clone())
        );
        // Reported nowhere it was looked for.
        assert_eq!(
            judge(&head(Some(&["ci / lint (push)"])), login),
            (BlockCause::CheckMissing, gate.clone())
        );
        // Nothing else could be read: the setting is named, as before.
        assert_eq!(judge(&head(None), login), (BlockCause::CheckMissing, gate));
        // Of two missing checks only the one that reports nowhere is the setting.
        let two = Facts {
            checks: checks(&[]),
            elsewhere: Some(vec!["gate/nas".into()]),
            ..facts(BranchRules {
                required_contexts: Some(vec!["gate/nas".into(), "lint".into()]),
                ..rules()
            })
        };
        assert_eq!(
            judge(&two, login),
            (BlockCause::CheckMissing, vec!["lint".to_owned()])
        );
        // A glob rule matches a name reported elsewhere.
        let glob = Facts {
            checks: checks(&[]),
            elsewhere: Some(vec!["ci / gate (push)".into()]),
            ..facts(BranchRules {
                required_contexts: Some(vec!["ci / gate*".into()]),
                ..rules()
            })
        };
        assert_eq!(judge(&glob, login).0, BlockCause::CheckNotRun);
        // The allowlist still comes first.
        let listed = Facts {
            checks: checks(&[]),
            elsewhere: Some(vec!["gate".into()]),
            ..facts(BranchRules {
                merge_allowlist: Some(vec!["owner".into()]),
                ..rules()
            })
        };
        assert_eq!(judge(&listed, login).0, BlockCause::MergeAllowlist);
    }

    /// CI is started again at most [`RERUNS_PER_HEAD`] times per head, [`RERUN_WAIT`] apart;
    /// then a person is asked. A new head starts from zero; the person's request always starts.
    #[test]
    fn reruns_are_capped_per_head_and_spaced() {
        let start = std::time::Instant::now();
        let at = |secs: u64| start + std::time::Duration::from_secs(secs);
        let mut reruns = Reruns::default();
        assert_eq!(reruns.next("a1", at(0), false), RerunStep::Rerun);
        assert_eq!(
            reruns.next("a1", at(60), false),
            RerunStep::Wait(RERUN_WAIT - std::time::Duration::from_secs(60))
        );
        let after = RERUN_WAIT.as_secs();
        assert_eq!(reruns.next("a1", at(after), false), RerunStep::Rerun);
        assert_eq!(reruns.done(), RERUNS_PER_HEAD);
        assert!(matches!(
            reruns.next("a1", at(after + 1), false),
            RerunStep::Wait(_)
        ));
        // The cap holds however long it waits: no loop.
        for round in 2..10 {
            assert_eq!(
                reruns.next("a1", at(after * round), false),
                RerunStep::Escalate
            );
        }
        assert_eq!(reruns.done(), RERUNS_PER_HEAD);
        // The person's "Start the check again" starts once per request.
        assert_eq!(reruns.next("a1", at(after * 10), true), RerunStep::Rerun);
        assert_eq!(reruns.done(), RERUNS_PER_HEAD + 1);
        assert!(matches!(
            reruns.next("a1", at(after * 10 + 1), false),
            RerunStep::Wait(_)
        ));
        assert_eq!(
            reruns.next("a1", at(after * 11), false),
            RerunStep::Escalate
        );
        // A new head (a push) starts from zero.
        assert_eq!(reruns.next("b2", at(after * 11), false), RerunStep::Rerun);
        assert_eq!(reruns.done(), 1);
    }

    #[test]
    fn causes_are_split_into_self_fixed_and_settings() {
        for cause in [
            BlockCause::Outdated,
            BlockCause::CheckFailing,
            BlockCause::CheckNotRun,
        ] {
            assert!(cause.self_fixable() && !cause.in_settings());
        }
        // A check that did not run holds the merges while it is started again.
        assert!(BlockCause::CheckNotRun.holds_merges());
        assert!(!BlockCause::Outdated.holds_merges() && !BlockCause::Unknown.holds_merges());
        for cause in [
            BlockCause::MergeAllowlist,
            BlockCause::CheckMissing,
            BlockCause::Approvals,
        ] {
            assert!(cause.in_settings() && cause.holds_merges() && !cause.self_fixable());
        }
        for cause in [
            BlockCause::Unknown,
            BlockCause::Unreadable,
            BlockCause::Server,
        ] {
            assert!(!cause.in_settings() && !cause.self_fixable());
        }
    }

    /// #1880: an unexplained refusal names what was read and found fine, and only that.
    #[test]
    fn an_unknown_refusal_names_what_was_found_fine() {
        let login = "gitoodo-bot";
        // The whispaste case: the account is on the allowlist, `gate/nas` green, no approvals
        // needed, the branch current.
        let whispaste = Facts {
            checks: checks(&[("gate/nas", ChecksState::Success)]),
            ..facts(BranchRules {
                merge_allowlist: Some(vec!["silvio".into(), login.into()]),
                required_contexts: Some(vec!["gate/nas".into()]),
                ..rules()
            })
        };
        assert_eq!(judge(&whispaste, login).0, BlockCause::Unknown);
        assert_eq!(
            fine(&whispaste, login),
            [
                Fine::Allowlist,
                Fine::Checks,
                Fine::Approvals,
                Fine::UpToDate
            ]
        );
        // Unread facts are not claimed: no allowlist, checks and approvals unknown, branch state
        // unknown.
        let unread = Facts {
            checks: None,
            up_to_date: None,
            approvals: None,
            ..facts(BranchRules {
                required_approvals: Some(1),
                ..rules()
            })
        };
        assert!(fine(&unread, login).is_empty());
        assert!(
            fine(
                &Facts {
                    rules: None,
                    ..Facts::default()
                },
                login
            )
            .is_empty()
        );
    }

    #[test]
    fn forge_messages_are_quoted_on_one_capped_line_and_pull_links_per_forge() {
        assert_eq!(quoted_message("  \n "), None);
        assert_eq!(
            quoted_message(" Please try\n again later "),
            Some("Please try again later".to_owned())
        );
        let long = quoted_message(&"x".repeat(MESSAGE_CHARS + 5)).unwrap();
        assert_eq!(long.chars().count(), MESSAGE_CHARS + 1);
        assert!(long.ends_with('…'));
        assert_eq!(
            pull_url(ForgeKind::Gitea, "https://f.example/o/r/", 2129),
            "https://f.example/o/r/pulls/2129"
        );
        assert_eq!(
            pull_url(ForgeKind::GitHub, "https://github.com/o/r", 3),
            "https://github.com/o/r/pull/3"
        );
        assert_eq!(
            pull_url(ForgeKind::GitLab, "https://gitlab.com/o/r", 3),
            "https://gitlab.com/o/r/-/merge_requests/3"
        );
    }

    /// #1880: "Try again" is taken once; a later refusal with the same cause clears it.
    #[test]
    fn a_retry_request_counts_once() {
        let dir = tempfile::tempdir().unwrap();
        let state = dir.path();
        assert!(!request_retry(state, "acc", "acme/app", 7));
        assert!(record(state, entry(BlockCause::Server)));
        assert!(!take_retry(state, "acc", "acme/app", 7));
        assert!(request_retry(state, "acc", "acme/app", 7));
        assert!(find(state, "acc", "acme/app", 7).unwrap().retry);
        assert!(take_retry(state, "acc", "acme/app", 7));
        assert!(!take_retry(state, "acc", "acme/app", 7));
        // A re-check of the same cause keeps a pending request; it is taken once.
        assert!(request_retry(state, "acc", "acme/app", 7));
        assert!(!record(state, entry(BlockCause::Server)));
        assert!(take_retry(state, "acc", "acme/app", 7));
        // Only a card of that cause goes with `clear_cause`.
        clear_cause(state, ("acc", "acme/app", 7), BlockCause::Unknown);
        assert!(find(state, "acc", "acme/app", 7).is_some());
        clear_cause(state, ("acc", "acme/app", 7), BlockCause::Server);
        assert!(find(state, "acc", "acme/app", 7).is_none());
    }

    #[test]
    fn settings_links_point_at_the_rule() {
        assert_eq!(
            settings_url(
                ForgeKind::Gitea,
                "https://forge.example/acme/app/",
                Some("release/*")
            ),
            "https://forge.example/acme/app/settings/branches/edit?rule_name=release%2F*"
        );
        assert_eq!(
            settings_url(ForgeKind::Gitea, "https://forge.example/acme/app", None),
            "https://forge.example/acme/app/settings/branches"
        );
        assert_eq!(
            settings_url(
                ForgeKind::GitHub,
                "https://github.com/acme/app",
                Some("dev")
            ),
            "https://github.com/acme/app/settings/branches"
        );
        assert!(
            settings_url(ForgeKind::GitLab, "https://gitlab.com/acme/app", None)
                .ends_with("/-/settings/repository#js-protected-branches-settings")
        );
    }

    fn entry(cause: BlockCause) -> Entry {
        Entry {
            account: "acc".into(),
            repo: "acme/app".into(),
            pull: 7,
            issue: 3,
            work: None,
            block: Block {
                cause,
                forge: ForgeKind::Gitea,
                branch: "dev".into(),
                rule: Some("dev".into()),
                login: "gitoodo-bot".into(),
                checks: Vec::new(),
                looked_elsewhere: false,
                reruns: 0,
                rerun_failed: false,
                behind: false,
                required_approvals: None,
                approvals: None,
                fixable: true,
                settings_url: "https://forge.example/acme/app/settings/branches".into(),
                message: None,
                fine: Vec::new(),
                pull_url: String::new(),
                promises: Vec::new(),
                head: String::new(),
            },
            since: 100,
            fixed: false,
            retry: false,
        }
    }

    #[test]
    fn one_notification_per_pull_request_and_cause() {
        let dir = tempfile::tempdir().unwrap();
        let state = dir.path();
        assert!(record(state, entry(BlockCause::MergeAllowlist)));
        // The same cause again, also after a restart (the file keeps it): quiet.
        let mut later = entry(BlockCause::MergeAllowlist);
        later.since = 500;
        assert!(!record(state, later));
        assert_eq!(load(state)[0].since, 100);
        // The person fixed it, the cause is still there: the card comes back, still quiet.
        assert!(mark_fixed(state, "acc", "acme/app", 7));
        assert!(find(state, "acc", "acme/app", 7).unwrap().fixed);
        assert!(!record(state, entry(BlockCause::MergeAllowlist)));
        assert!(!find(state, "acc", "acme/app", 7).unwrap().fixed);
        // Another cause is news.
        assert!(record(state, entry(BlockCause::Approvals)));
        assert_eq!(load(state).len(), 1);
        clear(state, "acc", "acme/app", 7);
        assert!(load(state).is_empty());
        assert!(!mark_fixed(state, "acc", "acme/app", 7));
        // After the entry is gone the cause is news again.
        assert!(record(state, entry(BlockCause::Approvals)));
        retain(state, |_| false);
        assert!(load(state).is_empty());
    }

    #[test]
    fn legacy_merge_blocks_load_as_issue_keys_and_pull_entries_round_trip() {
        use crate::work_key::WorkKey;
        let dir = tempfile::tempdir().unwrap();
        let state = dir.path();
        let legacy = serde_json::json!({
            "blocks": [{
                "account": "acc",
                "repo": "acme/app",
                "pull": 7,
                "issue": 3,
                "block": {
                    "cause": "approvals",
                    "forge": "gitea",
                    "branch": "dev",
                    "settings_url": "https://forge.example/acme/app/settings/branches",
                    "login": "bot",
                    "fixable": false
                },
                "since": 100,
                "fixed": false
            }]
        });
        std::fs::write(path_in(state), serde_json::to_vec(&legacy).unwrap()).unwrap();
        let loaded = load(state);
        assert_eq!(loaded.len(), 1);
        assert_eq!(loaded[0].work, None);
        assert_eq!(loaded[0].work_key(), WorkKey::issue("acc", "acme/app", 3));

        let mut pull_entry = entry(BlockCause::Approvals);
        pull_entry.account = "gl".into();
        pull_entry.repo = "org/sub/proj".into();
        pull_entry.pull = 11;
        pull_entry.issue = 11;
        pull_entry.work = Some(WorkKey::pull("gl", "org/sub/proj", 11));
        assert!(record(state, pull_entry.clone()));
        let found = find(state, "gl", "org/sub/proj", 11).unwrap();
        assert_eq!(found.work_key(), WorkKey::pull("gl", "org/sub/proj", 11));
    }
}
