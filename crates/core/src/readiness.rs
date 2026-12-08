//! Repository readiness checklist (#380): the forge settings of a repo against the recommended
//! profile (`docs/orchestrator/readiness.md`). [`evaluate`] is pure; [`check`] gathers the facts
//! from a forge adapter and [`fix`] applies the change of one item.
//!
//! Every item is `fits`, `needs-change` or `unreadable`. A forge that cannot report a setting
//! (`unsupported`) or a token without the permission to read it (`denied`) makes the item
//! unreadable, never an error.

use serde::{Deserialize, Serialize};

use crate::forge::maintenance::LabelSpec;
use crate::forge::settings::{BranchRules, Pushers, RepoSettings, SettingFix, requires};
use crate::forge::{ForgeAdapter, ForgeError};
use crate::model::{ForgeKind, MergeMethod, MergeOptions, Repo};
use crate::orchestration::dispatch::merge::choose_method;
use crate::orchestration::trust::Permission;

/// What the forge told, or why it did not.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Fact<T> {
    Known(T),
    /// This forge cannot report it.
    Unsupported,
    /// The token may not read it.
    Denied,
}

/// What the profile asks for; built from the user's own configuration, nothing is fixed.
#[derive(Debug, Clone)]
pub struct ReadinessProfile {
    /// The repository's target branch (its `integration_branch` setting); empty follows the
    /// forge's default branch ([`effective`] fills it in). Gitoodo never changes the forge's
    /// default branch (#2714).
    pub base_branch: String,
    /// The merge style the dispatcher is configured with.
    pub merge_method: MergeMethod,
    /// The Gitoodo label catalogue.
    pub labels: Vec<LabelSpec>,
    /// The account the autopilot merges and pushes with (the worker account, else the repo's
    /// own); `None` leaves out the items about it (#942).
    pub merge_login: Option<String>,
    /// The account the repository was added under (#2528): the person's own sessions push and
    /// merge with it, so it must be allowed to merge as well. `None` when it is unknown.
    pub own_login: Option<String>,
    /// The repository's review must pass before a merge (`pr_review::Mode::Require`, #2134):
    /// recommends `gitoodo/review` as a required check (#2387).
    pub review_required: bool,
    /// The configured runner label of a gate workflow the checklist writes on Forgejo/Gitea
    /// ([`crate::repo_setup::SetupProfile::runner_label`]).
    pub runner_label: Option<String>,
}

impl<T> Fact<T> {
    fn known(self) -> Option<T> {
        match self {
            Self::Known(v) => Some(v),
            Self::Unsupported | Self::Denied => None,
        }
    }
}

impl Fact<RepoSettings> {
    fn into_default_branch(self) -> Option<String> {
        self.known()
            .and_then(|s| s.default_branch)
            .map(|b| b.trim().to_owned())
            .filter(|b| !b.is_empty())
    }
}

impl ReadinessProfile {
    /// Every account Gitoodo merges with in the repository (#2528): the merge account and the
    /// person's own one, each named once.
    #[must_use]
    pub fn merge_logins(&self) -> Vec<String> {
        let mut logins: Vec<String> = Vec::new();
        for login in [&self.merge_login, &self.own_login].into_iter().flatten() {
            if !login.is_empty() && !logins.iter().any(|l| l.eq_ignore_ascii_case(login)) {
                logins.push(login.clone());
            }
        }
        logins
    }
}

/// What the base branch rule means for the autopilot (#942). Each field is `None` when it could
/// not be read or does not apply (GitLab, no rule, no open pull request to look at); its item is
/// then left out, so an unknown rule shows nothing alarming.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RuleFacts {
    /// The accounts of [`ReadinessProfile::merge_logins`] the rule's merge allowlist leaves out
    /// (#2528); empty when all may merge.
    pub merge_refused: Option<Vec<String>>,
    /// The merge account may push to the repository.
    pub can_push: Option<bool>,
    /// Required checks the newest open pull request never got, although its other checks
    /// finished, and that reported on no other recent commit either (the base branch's head,
    /// other open pull requests): a check that skipped that one pull request is no setting.
    pub never_reported: Option<Vec<String>>,
    /// Approvals the rule requires.
    pub required_approvals: Option<u32>,
}

/// Facts gathered from one repo.
#[derive(Debug, Clone)]
pub struct Facts {
    pub forge: ForgeKind,
    /// The target branch exists on the forge.
    pub target_exists: Fact<bool>,
    pub merge_methods: Fact<Vec<MergeMethod>>,
    pub delete_branch_after_merge: Fact<bool>,
    /// A protection rule exists on the base branch.
    pub base_protected: Fact<bool>,
    /// The base branch requires status checks to pass before merging.
    pub required_checks: Fact<bool>,
    pub labels: Fact<Vec<String>>,
    pub can_admin: Fact<bool>,
    /// The base branch rule against the autopilot's needs (#942).
    pub rules: RuleFacts,
    /// Who may push to the protected base branch directly and who may force-push; `None` when
    /// the branch has no rule or the forge does not report it (#2387).
    pub direct_push: Option<Pushers>,
    pub force_push: Option<Pushers>,
    /// The checks the base branch requires by name; `None` when not readable or not reported.
    pub required_contexts: Option<Vec<String>>,
    /// The repository's approval policy enforces (`mode: enforce`, #2135); `false` when there is
    /// none or it could not be read.
    pub approvals_enforced: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ItemId {
    TokenPermissions,
    /// The target branch exists (#2714).
    TargetBranch,
    MergeStyles,
    DeleteBranchAfterMerge,
    BranchProtection,
    RequiredChecks,
    Labels,
    /// The merge account is on the merge allowlist (#942).
    MergeAccount,
    /// The merge account may push.
    WorkerPush,
    /// Every required check is reported.
    ReportingChecks,
    /// The rule requires no approvals the autopilot waits for.
    Approvals,
    /// Nobody pushes or force-pushes to the protected base branch past pull requests (#2387).
    BasePush,
    /// `gitoodo/review` is a required check while the review must pass (#2387).
    ReviewCheck,
    /// `gitoodo/approvals` is a required check while the approval policy enforces (#2387).
    ApprovalsCheck,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum State {
    Fits,
    NeedsChange,
    Unreadable,
}

/// Stable code of the reason; the UI maps it to text.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum Reason {
    TokenNotAdmin,
    /// The target branch does not exist; `detail` names it (absent when the forge names none).
    TargetBranchMissing,
    /// The configured merge style is off; `detail` names the style Gitoodo falls back to.
    MethodNotAllowed,
    NoMethodAllowed,
    BranchNotDeleted,
    NotProtected,
    NoRequiredChecks,
    LabelsMissing,
    /// `detail` is the merge account.
    MergeAccountNotAllowed,
    /// `detail` is the merge account.
    CannotPush,
    /// `detail` names the checks, comma-separated.
    CheckNeverReports,
    /// `detail` is the number of required approvals.
    ApprovalsRequired,
    /// `detail` names who may force-push, comma-separated; none: everyone with write access.
    ForcePushAllowed,
    /// `detail` names who may push directly, comma-separated; none: everyone with write access.
    DirectPushAllowed,
    /// `detail` is the status check the base branch does not require.
    CheckNotRequired,
    /// Unreadable: this forge cannot report it.
    Unsupported,
    /// Unreadable: the token may not read it.
    Denied,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Item {
    pub id: ItemId,
    pub state: State,
    pub reason: Option<Reason>,
    /// Current value or the effective fallback, e.g. the default branch found or the merge
    /// style Gitoodo would use instead; the missing label names comma-separated.
    pub detail: Option<String>,
    /// `needs-change` and Gitoodo can change it with this token (one call, idempotent).
    pub fixable: bool,
}

#[derive(Debug, thiserror::Error)]
pub enum ReadinessError {
    #[error(transparent)]
    Forge(#[from] ForgeError),
    #[error("this item cannot be changed with this token or on this forge")]
    NotFixable,
}

type Verdict = Result<(), (Reason, Option<String>)>;

fn judge<T>(
    fact: &Fact<T>,
    test: impl FnOnce(&T) -> Verdict,
) -> (State, Option<Reason>, Option<String>) {
    match fact {
        Fact::Unsupported => (State::Unreadable, Some(Reason::Unsupported), None),
        Fact::Denied => (State::Unreadable, Some(Reason::Denied), None),
        Fact::Known(value) => match test(value) {
            Ok(()) => (State::Fits, None, None),
            Err((reason, detail)) => (State::NeedsChange, Some(reason), detail),
        },
    }
}

fn flag(on: bool, reason: Reason) -> Verdict {
    if on { Ok(()) } else { Err((reason, None)) }
}

fn missing_labels<'a>(held: &[String], profile: &'a ReadinessProfile) -> Vec<&'a LabelSpec> {
    profile
        .labels
        .iter()
        .filter(|want| !held.iter().any(|h| h.eq_ignore_ascii_case(&want.name)))
        .collect()
}

fn merge_verdict(allowed: &[MergeMethod], configured: MergeMethod) -> Verdict {
    let options = MergeOptions {
        methods: allowed.to_vec(),
        auto_merge: false,
        linear: false,
    };
    match choose_method(configured, &options) {
        Some(m) if m == configured => Ok(()),
        Some(effective) => Err((
            Reason::MethodNotAllowed,
            Some(method_name(effective).into()),
        )),
        None => Err((Reason::NoMethodAllowed, None)),
    }
}

/// Wire name of a merge style (the same as the serialized [`MergeMethod`]).
#[must_use]
pub const fn method_name(method: MergeMethod) -> &'static str {
    match method {
        MergeMethod::Merge => "merge",
        MergeMethod::Squash => "squash",
        MergeMethod::Rebase => "rebase",
        MergeMethod::FastForward => "fast-forward",
    }
}

/// Whether Gitoodo has an API call that changes `item` on `forge`. Required status checks are
/// never added automatically: the check names belong to the repo's CI. A required check that
/// never reports gets the gate workflow that reports it, or leaves the rule, so no merge hangs.
const fn fix_supported(forge: ForgeKind, item: ItemId, configured: MergeMethod) -> bool {
    match item {
        ItemId::TokenPermissions
        | ItemId::TargetBranch
        | ItemId::RequiredChecks
        | ItemId::WorkerPush
        | ItemId::Approvals => false,
        // Judged by [`recommended_items`].
        ItemId::BasePush | ItemId::ReviewCheck | ItemId::ApprovalsCheck => false,
        ItemId::MergeAccount | ItemId::ReportingChecks => {
            matches!(forge, ForgeKind::Gitea | ForgeKind::GitHub)
        }
        ItemId::MergeStyles => match forge {
            ForgeKind::Gitea => true,
            ForgeKind::GitHub => !matches!(configured, MergeMethod::FastForward),
            ForgeKind::GitLab => false,
        },
        ItemId::DeleteBranchAfterMerge | ItemId::BranchProtection | ItemId::Labels => true,
    }
}

/// The checklist, in display order. Pure: same facts and profile, same items.
#[must_use]
pub fn evaluate(facts: &Facts, profile: &ReadinessProfile) -> Vec<Item> {
    let admin_denied = facts.can_admin == Fact::Known(false);
    let no_target = facts.target_exists == Fact::Known(false);
    let item =
        |id: ItemId, (state, reason, detail): (State, Option<Reason>, Option<String>)| Item {
            id,
            state,
            reason,
            detail,
            fixable: state == State::NeedsChange
                && fix_supported(facts.forge, id, profile.merge_method)
                && (id == ItemId::Labels || !admin_denied)
                && !(no_target && on_target(id)),
        };
    let mut items = vec![
        item(
            ItemId::TokenPermissions,
            judge(&facts.can_admin, |admin| {
                flag(*admin, Reason::TokenNotAdmin)
            }),
        ),
        item(
            ItemId::TargetBranch,
            judge(&facts.target_exists, |exists| {
                if *exists {
                    Ok(())
                } else {
                    let name = profile.base_branch.trim();
                    Err((
                        Reason::TargetBranchMissing,
                        (!name.is_empty()).then(|| name.to_owned()),
                    ))
                }
            }),
        ),
        item(
            ItemId::MergeStyles,
            judge(&facts.merge_methods, |allowed| {
                merge_verdict(allowed, profile.merge_method)
            }),
        ),
        item(
            ItemId::DeleteBranchAfterMerge,
            judge(&facts.delete_branch_after_merge, |on| {
                flag(*on, Reason::BranchNotDeleted)
            }),
        ),
        item(
            ItemId::BranchProtection,
            judge(&facts.base_protected, |on| flag(*on, Reason::NotProtected)),
        ),
        item(
            ItemId::RequiredChecks,
            judge(&facts.required_checks, |on| {
                flag(*on, Reason::NoRequiredChecks)
            }),
        ),
        item(
            ItemId::Labels,
            judge(&facts.labels, |held| {
                let missing = missing_labels(held, profile);
                if missing.is_empty() {
                    Ok(())
                } else {
                    let names: Vec<&str> = missing.iter().map(|l| l.name.as_str()).collect();
                    Err((Reason::LabelsMissing, Some(names.join(", "))))
                }
            }),
        ),
    ];
    items.extend(
        rule_items(&facts.rules, profile)
            .into_iter()
            .map(|(id, verdict)| {
                let judged = match verdict {
                    Ok(()) => (State::Fits, None, None),
                    Err((reason, detail)) => (State::NeedsChange, Some(reason), detail),
                };
                item(id, judged)
            }),
    );
    let mut recommended = recommended_items(facts, profile, admin_denied);
    if no_target {
        for item in &mut recommended {
            item.fixable = false;
        }
    }
    items.extend(recommended);
    items
}

/// The item changes a rule of the target branch: nothing to change while that branch does not
/// exist ([`ItemId::TargetBranch`] names it), so it is never offered as a fix then.
const fn on_target(id: ItemId) -> bool {
    matches!(
        id,
        ItemId::BranchProtection
            | ItemId::RequiredChecks
            | ItemId::MergeAccount
            | ItemId::ReportingChecks
            | ItemId::BasePush
            | ItemId::ReviewCheck
            | ItemId::ApprovalsCheck
    )
}

/// Names for an item's detail; `None` for everyone with write access.
fn pushers_detail(pushers: &Pushers) -> Option<String> {
    match pushers {
        Pushers::Named(names) => Some(names.join(", ")),
        Pushers::Nobody | Pushers::Writers => None,
    }
}

/// The recommendations against unchecked merges (#2387); each appears only where it applies and
/// none of them holds the autopilot. Push: when the base branch has a rule that reports it.
/// Required Gitoodo checks: when the review must pass or the approval policy enforces.
fn recommended_items(facts: &Facts, profile: &ReadinessProfile, admin_denied: bool) -> Vec<Item> {
    let forge = facts.forge;
    let open = |reason: Reason, detail: Option<String>, fixable: bool| Item {
        id: ItemId::BasePush,
        state: State::NeedsChange,
        reason: Some(reason),
        detail,
        fixable: fixable && !admin_denied,
    };
    let fits = |id: ItemId| Item {
        id,
        state: State::Fits,
        reason: None,
        detail: None,
        fixable: false,
    };
    let mut items = Vec::new();
    match (&facts.force_push, &facts.direct_push) {
        (None, None) => {}
        (Some(force @ (Pushers::Named(_) | Pushers::Writers)), _) => items.push(open(
            Reason::ForcePushAllowed,
            pushers_detail(force),
            matches!(forge, ForgeKind::Gitea | ForgeKind::GitLab),
        )),
        // Forgejo/Gitea change it in the rule; GitHub only rewrites a rule as a whole and GitLab
        // only by recreating the protected branch: there the person changes it.
        (_, Some(direct @ (Pushers::Named(_) | Pushers::Writers))) => items.push(open(
            Reason::DirectPushAllowed,
            pushers_detail(direct),
            forge == ForgeKind::Gitea,
        )),
        _ => items.push(fits(ItemId::BasePush)),
    }
    let checks = [
        (
            ItemId::ReviewCheck,
            profile.review_required,
            crate::pr_review::STATUS_CONTEXT,
        ),
        (
            ItemId::ApprovalsCheck,
            facts.approvals_enforced,
            crate::approvals::STATUS_CONTEXT,
        ),
    ];
    for (id, wanted, context) in checks {
        if !wanted {
            continue;
        }
        if forge == ForgeKind::GitLab {
            // No named required checks: the user looks it up in the forge.
            items.push(Item {
                id,
                state: State::Unreadable,
                reason: Some(Reason::Unsupported),
                detail: None,
                fixable: false,
            });
            continue;
        }
        let Some(held) = &facts.required_contexts else {
            continue;
        };
        // A Forgejo/Gitea rule with status checks but no names requires every status reported.
        let all_required = forge == ForgeKind::Gitea
            && held.is_empty()
            && facts.required_checks == Fact::Known(true);
        if all_required || held.iter().any(|name| requires(name, context)) {
            items.push(fits(id));
            continue;
        }
        // GitHub adds a check only to a rule that has status checks, or creates a new rule.
        let fixable = match forge {
            ForgeKind::Gitea => true,
            ForgeKind::GitHub => {
                facts.base_protected != Fact::Known(true)
                    || facts.required_checks == Fact::Known(true)
            }
            ForgeKind::GitLab => false,
        };
        items.push(Item {
            id,
            state: State::NeedsChange,
            reason: Some(Reason::CheckNotRequired),
            detail: Some(context.to_owned()),
            fixable: fixable && !admin_denied,
        });
    }
    items
}

/// Whether the approval policy on the default branch enforces (#2135); a broken file counts by
/// the mode it names. `false` when there is none or it cannot be read.
pub async fn approvals_enforced(
    forge: &dyn ForgeAdapter,
    repo: &Repo,
    integration: Option<&str>,
) -> bool {
    use crate::approvals::policy::{Mode, parse};
    let Ok(Some(found)) = crate::approvals::read(forge, repo, integration).await else {
        return false;
    };
    match parse(&found.text) {
        Ok(policy) => policy.mode == Mode::Enforce,
        Err(broken) => broken.mode == Some(Mode::Enforce),
    }
}

/// The items about the base branch rule (#942); only what is known.
fn rule_items(rules: &RuleFacts, profile: &ReadinessProfile) -> Vec<(ItemId, Verdict)> {
    let login = profile.merge_login.clone().unwrap_or_default();
    let mut items = Vec::new();
    if !profile.merge_logins().is_empty()
        && let Some(refused) = &rules.merge_refused
    {
        let verdict = if refused.is_empty() {
            Ok(())
        } else {
            Err((Reason::MergeAccountNotAllowed, Some(refused.join(", "))))
        };
        items.push((ItemId::MergeAccount, verdict));
    }
    if profile.merge_login.is_some()
        && let Some(push) = rules.can_push
    {
        let verdict = if push {
            Ok(())
        } else {
            Err((Reason::CannotPush, Some(login)))
        };
        items.push((ItemId::WorkerPush, verdict));
    }
    if let Some(missing) = &rules.never_reported {
        let verdict = if missing.is_empty() {
            Ok(())
        } else {
            Err((Reason::CheckNeverReports, Some(missing.join(", "))))
        };
        items.push((ItemId::ReportingChecks, verdict));
    }
    if let Some(needed) = rules.required_approvals {
        let verdict = if needed == 0 {
            Ok(())
        } else {
            Err((Reason::ApprovalsRequired, Some(needed.to_string())))
        };
        items.push((ItemId::Approvals, verdict));
    }
    items
}

/// Reads what the base branch rule means for the autopilot (#942). Never an error: whatever
/// cannot be read stays `None`. GitLab is skipped.
pub async fn gather_rules(
    forge: &dyn ForgeAdapter,
    kind: ForgeKind,
    repo: &Repo,
    profile: &ReadinessProfile,
) -> RuleFacts {
    if kind == ForgeKind::GitLab {
        return RuleFacts::default();
    }
    let Ok(rules) = forge.branch_rules(repo, &profile.base_branch).await else {
        return RuleFacts::default();
    };
    let login = profile.merge_login.as_deref();
    let can_push = match login {
        Some(login) => match forge.user_permission(repo, login).await {
            Ok(Permission::Admin | Permission::Maintain | Permission::Write) => Some(true),
            Ok(Permission::Read) => Some(false),
            Ok(Permission::Unknown) | Err(_) => None,
        },
        None => None,
    };
    let never_reported = if rules
        .required_contexts
        .as_ref()
        .is_some_and(|c| !c.is_empty())
    {
        match newest_pull_checks(forge, repo, &profile.base_branch).await {
            Some((number, checks)) => {
                let missing = crate::merge_block::never_reported(&rules, &checks);
                Some(reported_nowhere(forge, repo, &profile.base_branch, number, missing).await)
            }
            None => None,
        }
    } else {
        // No named required checks: nothing to report on ("Required checks" covers it).
        None
    };
    RuleFacts {
        merge_refused: rules.merge_allowlist.as_ref().map(|_| {
            profile
                .merge_logins()
                .into_iter()
                .filter(|l| rules.may_merge(l) == Some(false))
                .collect()
        }),
        can_push,
        never_reported,
        required_approvals: rules.required_approvals,
    }
}

/// The checks of `missing` (required, without a status on pull request `pull`) that did not
/// report on any other recent commit either ([`crate::merge_block::reported_elsewhere`]); all of
/// them when nothing else could be read.
async fn reported_nowhere(
    forge: &dyn ForgeAdapter,
    repo: &Repo,
    base: &str,
    pull: u64,
    missing: Vec<String>,
) -> Vec<String> {
    if missing.is_empty() {
        return missing;
    }
    let Some(seen) =
        crate::merge_block::reported_elsewhere(forge, repo, base, pull, &missing).await
    else {
        return missing;
    };
    missing
        .into_iter()
        .filter(|name| {
            !seen
                .iter()
                .any(|s| name == s || crate::forge::glob::matches(name, s, None))
        })
        .collect()
}

/// How many open pull requests into the base branch the setup check looks at, at most (#942).
pub const NEWEST_PULLS: usize = 5;

/// The number and checks of the newest open pull request into `base` whose checks all finished;
/// `None` when none of the newest [`NEWEST_PULLS`] has. Stops at the first one, so a busy repo
/// costs at most one listing and [`NEWEST_PULLS`] check reads.
async fn newest_pull_checks(
    forge: &dyn ForgeAdapter,
    repo: &Repo,
    base: &str,
) -> Option<(u64, crate::model::RequiredChecks)> {
    let numbers = forge.open_pulls_into(repo, base, NEWEST_PULLS).await.ok()?;
    for number in numbers.into_iter().take(NEWEST_PULLS) {
        let Ok(checks) = forge.required_checks(repo, number).await else {
            continue;
        };
        let finished = !checks.reported.is_empty()
            && checks
                .reported
                .iter()
                .all(|c| c.state != crate::model::ChecksState::Pending);
        if finished {
            return Some((number, checks));
        }
    }
    None
}

pub(crate) fn fact<T>(result: Result<T, ForgeError>) -> Result<Fact<T>, ForgeError> {
    match result {
        Ok(value) => Ok(Fact::Known(value)),
        Err(ForgeError::Forbidden { .. }) => Ok(Fact::Denied),
        Err(ForgeError::Rejected { status: 501, .. }) => Ok(Fact::Unsupported),
        Err(err) => Err(err),
    }
}

fn field<T>(
    settings: &Fact<RepoSettings>,
    get: impl FnOnce(&RepoSettings) -> Option<T>,
) -> Fact<T> {
    match settings {
        Fact::Known(s) => get(s).map_or(Fact::Unsupported, Fact::Known),
        Fact::Unsupported => Fact::Unsupported,
        Fact::Denied => Fact::Denied,
    }
}

pub(crate) async fn find_repo(
    forge: &dyn ForgeAdapter,
    full_name: &str,
) -> Result<Repo, ForgeError> {
    forge
        .list_repos()
        .await?
        .into_iter()
        .find(|r| r.full_name == full_name)
        .ok_or(ForgeError::NotFound)
}

/// The target branch of `repo` for a configured one: the setting itself when set, else the
/// forge's default branch; empty when the forge names none or its settings are unreadable (the
/// checklist then reports the missing branch, or the target branch as unreadable). A configured branch that does not exist is not replaced: that is what the
/// checklist reports (#2714).
///
/// # Errors
/// The forge error of reading the repository's settings.
pub async fn target_branch(
    forge: &dyn ForgeAdapter,
    repo: &Repo,
    configured: &str,
) -> Result<String, ForgeError> {
    let configured = configured.trim();
    if !configured.is_empty() {
        return Ok(configured.to_owned());
    }
    Ok(fact(forge.repo_settings(repo).await)?
        .into_default_branch()
        .unwrap_or_default())
}

/// `profile` with [`ReadinessProfile::base_branch`] resolved by [`target_branch`].
async fn effective(
    forge: &dyn ForgeAdapter,
    repo: &Repo,
    profile: &ReadinessProfile,
) -> Result<ReadinessProfile, ForgeError> {
    Ok(ReadinessProfile {
        base_branch: target_branch(forge, repo, &profile.base_branch).await?,
        ..profile.clone()
    })
}

/// Reads every fact. Only transport and token problems are errors; a setting the forge hides
/// or the token may not read becomes [`Fact::Unsupported`] / [`Fact::Denied`].
///
/// # Errors
/// The forge error of a read that failed for another reason (unreachable, 401, 5xx).
pub async fn gather(
    forge: &dyn ForgeAdapter,
    kind: ForgeKind,
    repo: &Repo,
    base_branch: &str,
) -> Result<Facts, ForgeError> {
    let settings = fact(forge.repo_settings(repo).await)?;
    let rules = fact(forge.branch_rules(repo, base_branch).await)?;
    let target_exists = if base_branch.trim().is_empty() {
        // No branch named: the forge names no default branch, or the settings that would name
        // it are unreadable, which is no missing branch.
        match &settings {
            Fact::Known(_) => Fact::Known(false),
            Fact::Unsupported => Fact::Unsupported,
            Fact::Denied => Fact::Denied,
        }
    } else {
        match fact(forge.branch_head(repo, base_branch).await)? {
            Fact::Known(head) => Fact::Known(head.is_some()),
            Fact::Unsupported => Fact::Unsupported,
            Fact::Denied => Fact::Denied,
        }
    };
    let methods = fact(forge.merge_options(repo).await.map(|o| o.methods))?;
    let labels = fact(
        forge
            .repo_labels(repo)
            .await
            .map(|all| all.into_iter().map(|l| l.spec.name).collect()),
    )?;
    let known = |get: fn(&BranchRules) -> Option<_>| match &rules {
        Fact::Known(r) if r.protected => get(r),
        _ => None,
    };
    let direct_push: Option<Pushers> = known(|r| r.direct_push.clone());
    let force_push: Option<Pushers> = known(|r| r.force_push.clone());
    let required_contexts = match &rules {
        Fact::Known(r) => r.required_contexts.clone(),
        _ => None,
    };
    Ok(Facts {
        forge: kind,
        direct_push,
        force_push,
        required_contexts,
        approvals_enforced: false,
        target_exists,
        merge_methods: methods,
        delete_branch_after_merge: field(&settings, |s| s.delete_branch_after_merge),
        can_admin: field(&settings, |s| s.can_admin),
        base_protected: match &rules {
            Fact::Known(r) => Fact::Known(r.protected),
            Fact::Unsupported => Fact::Unsupported,
            Fact::Denied => Fact::Denied,
        },
        required_checks: match &rules {
            Fact::Known(r) => r.required_checks.map_or(Fact::Unsupported, Fact::Known),
            Fact::Unsupported => Fact::Unsupported,
            Fact::Denied => Fact::Denied,
        },
        labels,
        rules: RuleFacts::default(),
    })
}

/// [`gather`] with everything the checklist reads beyond it: the base branch rule against the
/// autopilot and the approval policy's mode.
async fn gather_all(
    forge: &dyn ForgeAdapter,
    kind: ForgeKind,
    repo: &Repo,
    profile: &ReadinessProfile,
) -> Result<Facts, ForgeError> {
    let mut facts = gather(forge, kind, repo, &profile.base_branch).await?;
    facts.rules = gather_rules(forge, kind, repo, profile).await;
    facts.approvals_enforced = approvals_enforced(forge, repo, Some(&profile.base_branch)).await;
    Ok(facts)
}

/// The checklist of `repo` (full name) against `profile`.
///
/// # Errors
/// [`ForgeError`] when the repo is unknown or a read fails for a reason other than a missing
/// permission or an unsupported setting.
pub async fn check(
    forge: &dyn ForgeAdapter,
    kind: ForgeKind,
    repo: &str,
    profile: &ReadinessProfile,
) -> Result<Vec<Item>, ForgeError> {
    let repo = find_repo(forge, repo).await?;
    let profile = effective(forge, &repo, profile).await?;
    check_facts(forge, kind, &repo, &profile).await
}

/// Applies the change of one item and returns the checklist read again. An item that already
/// fits is left alone (the call is idempotent); one that cannot be changed is
/// [`ReadinessError::NotFixable`] without any write.
///
/// # Errors
/// [`ReadinessError`].
pub async fn fix(
    forge: &dyn ForgeAdapter,
    kind: ForgeKind,
    repo: &str,
    id: ItemId,
    profile: &ReadinessProfile,
) -> Result<Vec<Item>, ReadinessError> {
    let repo = find_repo(forge, repo).await?;
    let profile = &effective(forge, &repo, profile).await?;
    let facts = gather_all(forge, kind, &repo, profile).await?;
    let items = evaluate(&facts, profile);
    let current = items
        .iter()
        .find(|i| i.id == id)
        .ok_or(ReadinessError::NotFixable)?;
    if current.state == State::Fits {
        return Ok(items);
    }
    if !current.fixable {
        return Err(ReadinessError::NotFixable);
    }
    let setting = match id {
        ItemId::MergeStyles => SettingFix::AllowMergeMethod(profile.merge_method),
        ItemId::DeleteBranchAfterMerge => SettingFix::DeleteBranchAfterMerge(true),
        ItemId::BranchProtection => SettingFix::ProtectBranch(profile.base_branch.clone()),
        ItemId::Labels => {
            if let Fact::Known(held) = &facts.labels {
                for spec in missing_labels(held, profile) {
                    forge.put_repo_label(&repo, None, spec).await?;
                }
            }
            return Ok(check_facts(forge, kind, &repo, profile).await?);
        }
        ItemId::MergeAccount => {
            // Each call adds one account and leaves an allowed one alone.
            for login in profile.merge_logins() {
                let allow = SettingFix::AllowMerge {
                    branch: profile.base_branch.clone(),
                    login,
                };
                forge.apply_setting(&repo, &allow).await?;
            }
            return Ok(check_facts(forge, kind, &repo, profile).await?);
        }
        ItemId::BasePush => {
            let branch = profile.base_branch.clone();
            if kind == ForgeKind::Gitea {
                // One click closes both ways past pull requests.
                forge
                    .apply_setting(&repo, &SettingFix::ForbidForcePush(branch.clone()))
                    .await?;
                SettingFix::ForbidDirectPush(branch)
            } else {
                SettingFix::ForbidForcePush(branch)
            }
        }
        ItemId::ReportingChecks => {
            fix_reporting(forge, kind, &repo, &facts, profile).await?;
            return Ok(check_facts(forge, kind, &repo, profile).await?);
        }
        ItemId::ReviewCheck => SettingFix::AddRequiredCheck {
            branch: profile.base_branch.clone(),
            context: crate::pr_review::STATUS_CONTEXT.to_owned(),
        },
        ItemId::ApprovalsCheck => SettingFix::AddRequiredCheck {
            branch: profile.base_branch.clone(),
            context: crate::approvals::STATUS_CONTEXT.to_owned(),
        },
        ItemId::TokenPermissions
        | ItemId::TargetBranch
        | ItemId::RequiredChecks
        | ItemId::WorkerPush
        | ItemId::Approvals => {
            return Err(ReadinessError::NotFixable);
        }
    };
    forge.apply_setting(&repo, &setting).await?;
    Ok(check_facts(forge, kind, &repo, profile).await?)
}

/// The fix of [`ItemId::ReportingChecks`]: when the gate check is all that never reports, the
/// recommended gate workflow is written where it will report it
/// ([`crate::repo_setup::ensure_gate_workflow`]); otherwise, or when that cannot be done, the
/// checks that never report leave the base branch's rule, so no merge waits for them. A
/// Forgejo/Gitea base branch nobody may push to refuses the file: Gitoodo's own account may push
/// for that one write, then the rule is closed again.
async fn fix_reporting(
    forge: &dyn ForgeAdapter,
    kind: ForgeKind,
    repo: &Repo,
    facts: &Facts,
    profile: &ReadinessProfile,
) -> Result<(), ForgeError> {
    use crate::repo_setup::{GATE_CHECK, GateWorkflow, ensure_gate_workflow, gate_context};
    let missing = facts.rules.never_reported.clone().unwrap_or_default();
    if missing.is_empty() {
        return Ok(());
    }
    let gate = gate_context(kind, GATE_CHECK);
    if missing.iter().all(|name| requires(name, &gate)) {
        let written = ensure_gate_workflow(
            forge,
            kind,
            repo,
            &profile.base_branch,
            profile.runner_label.as_deref(),
        )
        .await;
        let written = if written == GateWorkflow::Refused
            && kind == ForgeKind::Gitea
            && facts.direct_push == Some(Pushers::Nobody)
        {
            write_past_the_lock(forge, kind, repo, profile).await?
        } else {
            written
        };
        if written == GateWorkflow::Written {
            return Ok(());
        }
    }
    let remove = SettingFix::RemoveRequiredChecks {
        branch: profile.base_branch.clone(),
        contexts: missing,
    };
    forge.apply_setting(repo, &remove).await
}

/// Writes the gate workflow onto a Forgejo/Gitea base branch nobody may push to: lets the
/// token's own account push for the write, then closes the rule again, whether or not it was
/// written.
async fn write_past_the_lock(
    forge: &dyn ForgeAdapter,
    kind: ForgeKind,
    repo: &Repo,
    profile: &ReadinessProfile,
) -> Result<crate::repo_setup::GateWorkflow, ForgeError> {
    use crate::repo_setup::{GateWorkflow, ensure_gate_workflow};
    let branch = profile.base_branch.clone();
    let Ok(me) = forge.current_user().await else {
        return Ok(GateWorkflow::NotWritten);
    };
    let open = SettingFix::AllowDirectPushBy {
        branch: branch.clone(),
        login: me.login,
    };
    let written = match forge.apply_setting(repo, &open).await {
        Ok(()) => {
            ensure_gate_workflow(forge, kind, repo, &branch, profile.runner_label.as_deref()).await
        }
        Err(_) => GateWorkflow::NotWritten,
    };
    forge
        .apply_setting(repo, &SettingFix::ForbidDirectPush(branch))
        .await?;
    Ok(written)
}

async fn check_facts(
    forge: &dyn ForgeAdapter,
    kind: ForgeKind,
    repo: &Repo,
    profile: &ReadinessProfile,
) -> Result<Vec<Item>, ForgeError> {
    Ok(evaluate(
        &gather_all(forge, kind, repo, profile).await?,
        profile,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    const ALL: [ForgeKind; 3] = [ForgeKind::Gitea, ForgeKind::GitHub, ForgeKind::GitLab];

    fn spec(name: &str) -> LabelSpec {
        LabelSpec {
            name: name.into(),
            color: "ffffff".into(),
            description: String::new(),
        }
    }

    fn profile(method: MergeMethod) -> ReadinessProfile {
        ReadinessProfile {
            base_branch: "dev".into(),
            merge_method: method,
            labels: vec![spec("ready"), spec("blocked")],
            merge_login: Some("gitoodo-bot".into()),
            own_login: None,
            review_required: false,
            runner_label: None,
        }
    }

    fn fitting(forge: ForgeKind) -> Facts {
        Facts {
            forge,
            target_exists: Fact::Known(true),
            merge_methods: Fact::Known(vec![MergeMethod::Squash, MergeMethod::FastForward]),
            delete_branch_after_merge: Fact::Known(true),
            base_protected: Fact::Known(true),
            required_checks: Fact::Known(true),
            labels: Fact::Known(vec!["Ready".into(), "blocked".into(), "extra".into()]),
            can_admin: Fact::Known(true),
            rules: RuleFacts::default(),
            direct_push: None,
            force_push: None,
            required_contexts: None,
            approvals_enforced: false,
        }
    }

    fn get(items: &[Item], id: ItemId) -> &Item {
        items.iter().find(|i| i.id == id).unwrap()
    }

    #[test]
    fn everything_fitting_is_fine_on_every_forge() {
        for forge in ALL {
            let items = evaluate(&fitting(forge), &profile(MergeMethod::Squash));
            assert_eq!(items.len(), 7);
            for item in items {
                assert_eq!(item.state, State::Fits, "{forge:?} {:?}", item.id);
                assert_eq!(
                    (item.reason, item.detail, item.fixable),
                    (None, None, false)
                );
            }
        }
    }

    /// Each item broken on its own: (item, facts change, reason, detail, fixable on
    /// Gitea / GitHub / GitLab).
    #[test]
    #[expect(clippy::type_complexity, reason = "a table")]
    fn each_item_needs_change_with_reason_and_fixability() {
        let table: Vec<(ItemId, fn(&mut Facts), Reason, Option<&str>, [bool; 3])> = vec![
            (
                ItemId::TokenPermissions,
                |f| f.can_admin = Fact::Known(false),
                Reason::TokenNotAdmin,
                None,
                [false; 3],
            ),
            (
                ItemId::TargetBranch,
                |f| f.target_exists = Fact::Known(false),
                Reason::TargetBranchMissing,
                Some("dev"),
                [false; 3],
            ),
            (
                ItemId::MergeStyles,
                |f| f.merge_methods = Fact::Known(vec![MergeMethod::Merge, MergeMethod::Rebase]),
                Reason::MethodNotAllowed,
                Some("merge"),
                [true, true, false],
            ),
            (
                ItemId::DeleteBranchAfterMerge,
                |f| f.delete_branch_after_merge = Fact::Known(false),
                Reason::BranchNotDeleted,
                None,
                [true; 3],
            ),
            (
                ItemId::BranchProtection,
                |f| f.base_protected = Fact::Known(false),
                Reason::NotProtected,
                None,
                [true; 3],
            ),
            (
                ItemId::RequiredChecks,
                |f| f.required_checks = Fact::Known(false),
                Reason::NoRequiredChecks,
                None,
                [false; 3],
            ),
            (
                ItemId::Labels,
                |f| f.labels = Fact::Known(vec!["ready".into()]),
                Reason::LabelsMissing,
                Some("blocked"),
                [true; 3],
            ),
        ];
        for (id, change, reason, detail, fixable) in table {
            for (forge, can_fix) in ALL.into_iter().zip(fixable) {
                let mut facts = fitting(forge);
                change(&mut facts);
                let items = evaluate(&facts, &profile(MergeMethod::Squash));
                let item = get(&items, id);
                assert_eq!(item.state, State::NeedsChange, "{forge:?} {id:?}");
                assert_eq!(item.reason, Some(reason), "{forge:?} {id:?}");
                assert_eq!(item.detail.as_deref(), detail, "{forge:?} {id:?}");
                assert_eq!(item.fixable, can_fix, "{forge:?} {id:?}");
                for other in items.iter().filter(|i| i.id != id) {
                    // Only the broken item changes (the token item only for its own fact).
                    assert_eq!(other.state, State::Fits, "{forge:?} {id:?} {:?}", other.id);
                }
            }
        }
    }

    #[test]
    fn a_forge_that_cannot_report_or_a_token_that_may_not_is_unreadable_never_an_error() {
        let hide: [fn(&mut Facts, bool); 7] = [
            |f, d| f.can_admin = if d { Fact::Denied } else { Fact::Unsupported },
            |f, d| f.target_exists = if d { Fact::Denied } else { Fact::Unsupported },
            |f, d| f.merge_methods = if d { Fact::Denied } else { Fact::Unsupported },
            |f, d| f.delete_branch_after_merge = if d { Fact::Denied } else { Fact::Unsupported },
            |f, d| f.base_protected = if d { Fact::Denied } else { Fact::Unsupported },
            |f, d| f.required_checks = if d { Fact::Denied } else { Fact::Unsupported },
            |f, d| f.labels = if d { Fact::Denied } else { Fact::Unsupported },
        ];
        let ids = [
            ItemId::TokenPermissions,
            ItemId::TargetBranch,
            ItemId::MergeStyles,
            ItemId::DeleteBranchAfterMerge,
            ItemId::BranchProtection,
            ItemId::RequiredChecks,
            ItemId::Labels,
        ];
        for forge in ALL {
            for (id, hide) in ids.into_iter().zip(hide) {
                for denied in [false, true] {
                    let mut facts = fitting(forge);
                    hide(&mut facts, denied);
                    let items = evaluate(&facts, &profile(MergeMethod::Squash));
                    let item = get(&items, id);
                    let reason = if denied {
                        Reason::Denied
                    } else {
                        Reason::Unsupported
                    };
                    assert_eq!(item.state, State::Unreadable, "{forge:?} {id:?}");
                    assert_eq!(item.reason, Some(reason));
                    assert!(!item.fixable);
                }
            }
        }
    }

    /// A target branch that does not exist has no rule to change: its branch items are not
    /// offered as fixes, the repository-wide ones still are.
    #[test]
    fn a_missing_target_branch_offers_no_branch_fixes() {
        for forge in [ForgeKind::Gitea, ForgeKind::GitHub] {
            let mut facts = fitting(forge);
            facts.target_exists = Fact::Known(false);
            facts.base_protected = Fact::Known(false);
            facts.required_checks = Fact::Known(false);
            facts.required_contexts = Some(vec![]);
            facts.force_push = Some(Pushers::Writers);
            facts.delete_branch_after_merge = Fact::Known(false);
            facts.rules.merge_refused = Some(vec!["gitoodo-bot".into()]);
            let profile = ReadinessProfile {
                review_required: true,
                ..profile(MergeMethod::Squash)
            };
            let items = evaluate(&facts, &profile);
            for id in [
                ItemId::BranchProtection,
                ItemId::BasePush,
                ItemId::ReviewCheck,
                ItemId::MergeAccount,
            ] {
                assert!(!get(&items, id).fixable, "{forge:?} {id:?}");
            }
            assert!(get(&items, ItemId::DeleteBranchAfterMerge).fixable);
        }
    }

    #[test]
    fn merge_style_mismatch_shows_the_effective_fallback() {
        let cases = [
            // configured, allowed, expected state, reason, detail
            (
                MergeMethod::Squash,
                vec![MergeMethod::Squash],
                State::Fits,
                None,
                None,
            ),
            (
                MergeMethod::Merge,
                vec![MergeMethod::Squash, MergeMethod::Merge],
                State::Fits,
                None,
                None,
            ),
            (
                MergeMethod::Merge,
                vec![MergeMethod::FastForward],
                State::NeedsChange,
                Some(Reason::MethodNotAllowed),
                Some("fast-forward"),
            ),
            (
                MergeMethod::Squash,
                vec![MergeMethod::Rebase, MergeMethod::Merge],
                State::NeedsChange,
                Some(Reason::MethodNotAllowed),
                Some("merge"),
            ),
            (
                MergeMethod::Squash,
                vec![],
                State::NeedsChange,
                Some(Reason::NoMethodAllowed),
                None,
            ),
        ];
        for (configured, allowed, state, reason, detail) in cases {
            let mut facts = fitting(ForgeKind::Gitea);
            facts.merge_methods = Fact::Known(allowed);
            let items = evaluate(&facts, &profile(configured));
            let item = get(&items, ItemId::MergeStyles);
            assert_eq!(
                (item.state, item.reason, item.detail.as_deref()),
                (state, reason, detail),
                "{configured:?}"
            );
        }
    }

    #[test]
    fn github_has_no_fast_forward_to_switch_on() {
        let mut facts = fitting(ForgeKind::GitHub);
        facts.merge_methods = Fact::Known(vec![MergeMethod::Squash]);
        let items = evaluate(&facts, &profile(MergeMethod::FastForward));
        let item = get(&items, ItemId::MergeStyles);
        assert_eq!(item.state, State::NeedsChange);
        assert!(!item.fixable);
    }

    #[test]
    fn without_admin_rights_only_labels_stay_fixable() {
        for forge in ALL {
            let mut facts = fitting(forge);
            facts.can_admin = Fact::Known(false);
            facts.base_protected = Fact::Known(false);
            facts.labels = Fact::Known(vec![]);
            let items = evaluate(&facts, &profile(MergeMethod::Squash));
            assert!(!get(&items, ItemId::BranchProtection).fixable);
            assert!(get(&items, ItemId::Labels).fixable);
        }
    }

    #[test]
    fn unknown_admin_right_does_not_block_fixes() {
        let mut facts = fitting(ForgeKind::GitLab);
        facts.can_admin = Fact::Unsupported;
        facts.base_protected = Fact::Known(false);
        let items = evaluate(&facts, &profile(MergeMethod::Squash));
        assert!(get(&items, ItemId::BranchProtection).fixable);
    }

    fn ruled(forge: ForgeKind, rules: RuleFacts) -> Vec<Item> {
        let mut facts = fitting(forge);
        facts.rules = rules;
        evaluate(&facts, &profile(MergeMethod::Squash))
    }

    #[test]
    fn the_branch_rule_items_name_what_stops_the_autopilot() {
        let bad = RuleFacts {
            merge_refused: Some(vec!["gitoodo-bot".into()]),
            can_push: Some(false),
            never_reported: Some(vec!["ci / test".into(), "lint".into()]),
            required_approvals: Some(2),
        };
        for (forge, allow_fixable) in [(ForgeKind::Gitea, true), (ForgeKind::GitHub, true)] {
            let items = ruled(forge, bad.clone());
            assert_eq!(items.len(), 11);
            let want = [
                (
                    ItemId::MergeAccount,
                    Reason::MergeAccountNotAllowed,
                    "gitoodo-bot",
                ),
                (ItemId::WorkerPush, Reason::CannotPush, "gitoodo-bot"),
                (
                    ItemId::ReportingChecks,
                    Reason::CheckNeverReports,
                    "ci / test, lint",
                ),
                (ItemId::Approvals, Reason::ApprovalsRequired, "2"),
            ];
            for (id, reason, detail) in want {
                let item = get(&items, id);
                assert_eq!(item.state, State::NeedsChange, "{id:?}");
                assert_eq!(item.reason, Some(reason));
                assert_eq!(item.detail.as_deref(), Some(detail));
                // A check that never reports gets its workflow or leaves the rule in one click.
                let fixes = matches!(id, ItemId::MergeAccount | ItemId::ReportingChecks);
                assert_eq!(item.fixable, fixes && allow_fixable, "{id:?}");
            }
        }
        // Without admin rights "Allow the merge account" is a link, not a fix.
        let mut facts = fitting(ForgeKind::Gitea);
        facts.can_admin = Fact::Known(false);
        facts.rules = bad;
        let items = evaluate(&facts, &profile(MergeMethod::Squash));
        assert!(!get(&items, ItemId::MergeAccount).fixable);
    }

    #[test]
    fn fitting_rules_fit_and_unknown_ones_are_left_out() {
        let good = RuleFacts {
            merge_refused: Some(vec![]),
            can_push: Some(true),
            never_reported: Some(vec![]),
            required_approvals: Some(0),
        };
        let items = ruled(ForgeKind::Gitea, good.clone());
        assert_eq!(items.len(), 11);
        assert!(items.iter().all(|i| i.state == State::Fits));
        assert_eq!(ruled(ForgeKind::Gitea, RuleFacts::default()).len(), 7);
        // Without a merge account the items about it stay out.
        let mut facts = fitting(ForgeKind::Gitea);
        facts.rules = good;
        let mut nobody = profile(MergeMethod::Squash);
        nobody.merge_login = None;
        let ids: Vec<ItemId> = evaluate(&facts, &nobody).iter().map(|i| i.id).collect();
        assert!(!ids.contains(&ItemId::MergeAccount) && !ids.contains(&ItemId::WorkerPush));
        assert!(ids.contains(&ItemId::Approvals));
    }

    #[test]
    fn the_own_account_must_be_allowed_to_merge_too() {
        let mut both = profile(MergeMethod::Squash);
        both.own_login = Some("Person".into());
        assert_eq!(both.merge_logins(), ["gitoodo-bot", "Person"]);
        both.own_login = Some("GITOODO-BOT".into());
        assert_eq!(
            both.merge_logins(),
            ["gitoodo-bot"],
            "one account counts once"
        );
        let mut own = profile(MergeMethod::Squash);
        own.merge_login = None;
        own.own_login = Some("person".into());
        let mut facts = fitting(ForgeKind::Gitea);
        facts.rules.merge_refused = Some(vec!["person".into()]);
        let items = evaluate(&facts, &own);
        let item = get(&items, ItemId::MergeAccount);
        assert_eq!(item.state, State::NeedsChange);
        assert_eq!(item.detail.as_deref(), Some("person"));
        assert!(item.fixable);
        assert!(
            !items.iter().any(|i| i.id == ItemId::WorkerPush),
            "pushing is judged for a separate merge account only"
        );
    }

    #[test]
    fn items_serialize_with_stable_kebab_codes() {
        let mut facts = fitting(ForgeKind::Gitea);
        facts.delete_branch_after_merge = Fact::Known(false);
        let items = evaluate(&facts, &profile(MergeMethod::Squash));
        let json = serde_json::to_value(get(&items, ItemId::DeleteBranchAfterMerge)).unwrap();
        assert_eq!(
            json,
            serde_json::json!({"id": "delete-branch-after-merge", "state": "needs-change",
                "reason": "branch-not-deleted", "detail": null, "fixable": true})
        );
    }

    /// The recommendations against unchecked merges (#2387) of `facts` under `profile`.
    fn recommended(facts: &Facts, profile: &ReadinessProfile) -> Vec<Item> {
        evaluate(facts, profile)
            .into_iter()
            .filter(|i| {
                matches!(
                    i.id,
                    ItemId::BasePush | ItemId::ReviewCheck | ItemId::ApprovalsCheck
                )
            })
            .collect()
    }

    #[test]
    fn the_recommendations_appear_only_where_they_apply() {
        for forge in ALL {
            // Default review mode, observing or no policy, push not reported: nothing to say.
            let mut facts = fitting(forge);
            facts.required_contexts = Some(Vec::new());
            assert!(recommended(&facts, &profile(MergeMethod::Squash)).is_empty());
        }
        // What the token may not read is left out, not shown as a problem.
        let mut facts = fitting(ForgeKind::Gitea);
        facts.approvals_enforced = true;
        let mut strict = profile(MergeMethod::Squash);
        strict.review_required = true;
        assert!(recommended(&facts, &strict).is_empty());
    }

    #[test]
    fn a_missing_gitoodo_check_needs_change_and_one_click_adds_it_where_the_forge_can() {
        let mut strict = profile(MergeMethod::Squash);
        strict.review_required = true;
        for (forge, fixable) in [(ForgeKind::Gitea, true), (ForgeKind::GitHub, true)] {
            let mut facts = fitting(forge);
            facts.required_contexts = Some(vec!["gate".into()]);
            facts.approvals_enforced = true;
            let items = recommended(&facts, &strict);
            for (id, context) in [
                (ItemId::ReviewCheck, "gitoodo/review"),
                (ItemId::ApprovalsCheck, "gitoodo/approvals"),
            ] {
                let item = get(&items, id);
                assert_eq!(
                    (
                        item.state,
                        item.reason,
                        item.detail.as_deref(),
                        item.fixable
                    ),
                    (
                        State::NeedsChange,
                        Some(Reason::CheckNotRequired),
                        Some(context),
                        fixable
                    ),
                    "{forge:?} {id:?}"
                );
            }
        }
        // GitHub adds to a rule only when it has status checks; else the user does it.
        let mut facts = fitting(ForgeKind::GitHub);
        facts.required_checks = Fact::Known(false);
        facts.required_contexts = Some(Vec::new());
        assert!(!get(&recommended(&facts, &strict), ItemId::ReviewCheck).fixable);
        // Without a rule, GitHub creates one.
        facts.base_protected = Fact::Known(false);
        assert!(get(&recommended(&facts, &strict), ItemId::ReviewCheck).fixable);
        // A token without admin rights links instead.
        let mut facts = fitting(ForgeKind::Gitea);
        facts.required_contexts = Some(Vec::new());
        facts.can_admin = Fact::Known(false);
        assert!(!get(&recommended(&facts, &strict), ItemId::ReviewCheck).fixable);
    }

    #[test]
    fn gitlab_names_no_required_checks_and_links_instead() {
        let mut strict = profile(MergeMethod::Squash);
        strict.review_required = true;
        let mut facts = fitting(ForgeKind::GitLab);
        facts.approvals_enforced = true;
        let items = recommended(&facts, &strict);
        for id in [ItemId::ReviewCheck, ItemId::ApprovalsCheck] {
            let item = get(&items, id);
            assert_eq!(
                (item.state, item.reason, item.fixable),
                (State::Unreadable, Some(Reason::Unsupported), false)
            );
        }
    }

    #[test]
    fn a_required_check_by_name_or_glob_fits() {
        let mut strict = profile(MergeMethod::Squash);
        strict.review_required = true;
        let mut facts = fitting(ForgeKind::Gitea);
        facts.approvals_enforced = true;
        facts.required_contexts = Some(vec!["gate".into(), "gitoodo/review".into()]);
        let items = recommended(&facts, &strict);
        assert_eq!(get(&items, ItemId::ReviewCheck).state, State::Fits);
        assert_eq!(
            get(&items, ItemId::ApprovalsCheck).state,
            State::NeedsChange
        );
        facts.required_contexts = Some(vec!["gitoodo/*".into()]);
        let items = recommended(&facts, &strict);
        assert!(items.iter().all(|i| i.state == State::Fits), "{items:?}");
    }

    #[test]
    fn a_gitea_rule_requiring_every_status_fits_only_on_gitea() {
        let mut strict = profile(MergeMethod::Squash);
        strict.review_required = true;
        for forge in [ForgeKind::Gitea, ForgeKind::GitHub] {
            let mut facts = fitting(forge);
            facts.required_checks = Fact::Known(true);
            facts.required_contexts = Some(Vec::new());
            let state = get(&recommended(&facts, &strict), ItemId::ReviewCheck).state;
            let expected = if forge == ForgeKind::Gitea {
                State::Fits
            } else {
                State::NeedsChange
            };
            assert_eq!(state, expected, "{forge:?}");
        }
    }

    #[test]
    fn the_base_branch_push_names_who_bypasses_pull_requests() {
        let base = |forge, direct: Option<Pushers>, force: Option<Pushers>| {
            let mut facts = fitting(forge);
            facts.direct_push = direct;
            facts.force_push = force;
            recommended(&facts, &profile(MergeMethod::Squash))
        };
        for forge in ALL {
            let items = base(forge, Some(Pushers::Nobody), Some(Pushers::Nobody));
            assert_eq!(get(&items, ItemId::BasePush).state, State::Fits);
            // Force-push first: only Gitoodo forbids it in one click, where the forge lets it.
            let items = base(forge, Some(Pushers::Writers), Some(Pushers::Writers));
            let item = get(&items, ItemId::BasePush);
            assert_eq!(
                (item.reason, item.detail.as_deref(), item.fixable),
                (
                    Some(Reason::ForcePushAllowed),
                    None,
                    forge != ForgeKind::GitHub
                ),
                "{forge:?}"
            );
            // Direct pushes go past every pull request: Forgejo/Gitea lock them in the rule in one
            // click (the dataport rule allowed every writer); elsewhere the forge's page does.
            let named = Pushers::Named(vec!["alice".into(), "release-bot".into()]);
            let items = base(forge, Some(named), Some(Pushers::Nobody));
            let item = get(&items, ItemId::BasePush);
            assert_eq!(
                (item.reason, item.detail.as_deref(), item.fixable),
                (
                    Some(Reason::DirectPushAllowed),
                    Some("alice, release-bot"),
                    forge == ForgeKind::Gitea
                ),
                "{forge:?}"
            );
            let items = base(forge, Some(Pushers::Writers), Some(Pushers::Nobody));
            assert_eq!(
                get(&items, ItemId::BasePush).fixable,
                forge == ForgeKind::Gitea,
                "{forge:?}"
            );
            // Only one side reported is still judged.
            let items = base(forge, Some(Pushers::Nobody), None);
            assert_eq!(get(&items, ItemId::BasePush).state, State::Fits);
        }
    }

    #[test]
    fn open_recommendations_never_change_the_other_items() {
        let mut strict = profile(MergeMethod::Squash);
        strict.review_required = true;
        let mut facts = fitting(ForgeKind::Gitea);
        let before = evaluate(&facts, &profile(MergeMethod::Squash));
        facts.required_contexts = Some(Vec::new());
        facts.approvals_enforced = true;
        facts.direct_push = Some(Pushers::Writers);
        facts.force_push = Some(Pushers::Writers);
        let after = evaluate(&facts, &strict);
        assert_eq!(after[..before.len()], before[..]);
        assert_eq!(after.len(), before.len() + 3);
    }
}
