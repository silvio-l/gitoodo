//! Adoption preview (#598): what turning a repository on would write to the forge, per backlog
//! choice, before anything is written. Reads only.

use super::Target;
use super::catalog::{self, BLOCKED, GITOODO, NEEDS_HUMAN};
use super::config::{Backlog, Config, Rule};
use super::hygiene::{desired_labels, takes_over};
use super::intake::{self, Intake};
use crate::forge::ForgeError;
use serde::{Deserialize, Serialize};

/// Counts for one repository. The app shows them and lets the maintainer pick a [`Backlog`].
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct AdoptionPreview {
    /// Open issues today (the backlog once the repo is turned on).
    pub open_issues: usize,
    /// Open issues that already carry a Gitoodo status and need no intake.
    pub classified: usize,
    /// Backlog issues that would become ready without a question.
    pub ready: usize,
    /// Backlog issues that would get an approval question (author without write access).
    pub approval_questions: usize,
    /// Backlog issues that would get a clarification question (description too short).
    pub clarification_questions: usize,
    /// Open issues that would get the `gitoodo` marker or other label changes.
    pub labelled: usize,
    /// Catalog labels the repository would get or have updated.
    pub labels_defined: usize,
    /// Issues that would be put on a release milestone (`release:next` taken over by the next
    /// release milestone, or an assigning rule, #1143).
    pub milestones_set: usize,
    /// Whom the questions would mention.
    pub addressee: String,
    /// Questions are posted at most this many per run.
    pub per_run: usize,
}

impl AdoptionPreview {
    /// Comments the intake would post for `backlog` in total (spread over runs).
    pub const fn questions(&self, backlog: Backlog) -> usize {
        match backlog {
            Backlog::Ask => self.approval_questions + self.clarification_questions,
            Backlog::Ready | Backlog::New => 0,
        }
    }
}

/// Builds the preview for `target` with the forge's current state. Writes nothing.
///
/// # Errors
/// A forge read fails.
pub async fn preview(target: &Target, config: &Config) -> Result<AdoptionPreview, ForgeError> {
    let issues = target.adapter.managed_issues(&target.repo).await?;
    let milestones = target.adapter.milestones(&target.repo).await?;
    let held = target.adapter.repo_labels(&target.repo).await?;
    let bot = target.adapter.current_user().await?.login;
    let mut intake = Intake::new(bot.clone());
    let mut out = AdoptionPreview {
        addressee: target.config.human.clone().unwrap_or(bot),
        per_run: intake::MAX_POSTS_PER_RUN,
        labels_defined: config
            .profile
            .catalog_for(&target.config)
            .iter()
            .filter(|d| {
                held.iter()
                    .find(|l| l.spec.name == d.name)
                    .is_none_or(|l| &l.spec != *d)
            })
            .count(),
        ..AdoptionPreview::default()
    };
    let prefix = config
        .version_config(&target.config.account_id, &target.repo.full_name)
        .tag_prefix;
    let published =
        super::published::published(target.adapter.as_ref(), &target.repo, &prefix, &milestones)
            .await;
    let upcoming = super::published::upcoming(&milestones, &published);
    let planned = super::release::next_release_milestone(&upcoming)
        .ok()
        .flatten();
    // The assignment rules (#1143) as the first pass would apply them, without any memory yet.
    let rules = target.config.effective_release_rules();
    let releases = super::assignment::Releases::new(&milestones).without_published(&published);
    let ruled: std::collections::BTreeSet<u64> = super::assignment::plan(
        &rules,
        &issues,
        &releases,
        &config.profile,
        &super::assignment::RepoMemory::default(),
        time::OffsetDateTime::now_utc(),
    )
    .planned
    .into_iter()
    .filter(|p| {
        p.effect == super::assignment::Effect::Assign
            && matches!(p.place, super::assignment::Place::Milestone { .. })
    })
    .map(|p| p.issue)
    .collect();
    for item in issues.iter().filter(|i| i.issue.open) {
        out.open_issues += 1;
        let original = config.profile.labels(&item.issue.labels);
        let desired = desired_labels(&item.issue, &config.profile);
        if desired != original || !original.contains(GITOODO) {
            out.labelled += 1;
        }
        if (planned.is_some() && takes_over(item, &config.profile))
            || ruled.contains(&item.issue.number)
        {
            out.milestones_set += 1;
        }
        if desired.iter().any(|l| catalog::is_status(l)) {
            out.classified += 1;
            continue;
        }
        if ["stalled", "extern", BLOCKED, NEEDS_HUMAN]
            .iter()
            .any(|l| desired.contains(*l))
        {
            continue;
        }
        if !intake.is_trusted(target, config, &item.issue.author).await {
            // With the foreign intake switched off nobody is asked; the issue waits (#705).
            if !target.config.rules_off.contains(&Rule::ForeignIntake) {
                out.approval_questions += 1;
            }
        } else if intake::body_is_complete(&item.issue.body) {
            out.ready += 1;
        } else {
            out.clarification_questions += 1;
        }
    }
    Ok(out)
}
