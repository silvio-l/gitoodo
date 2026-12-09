//! Open release milestones that are published already (#2990): the repository has the tag of
//! their version. Such a release is never the next one nor a release focus, and no rule puts an
//! issue into it (#3009), even while its milestone is still open (a leftover issue waiting for a person must not hold every other one).
//!
//! The tag is the whole test: a published forge release always has one, a draft without a tag
//! is not published. A release run is not disturbed: it finds its milestone by id, and it starts
//! only once every issue of the release is closed, so a run that tags before it closes the
//! milestone holds nothing back by moving the focus on.

use std::collections::{BTreeSet, HashMap};
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

use super::release::open_releases;
use super::version::without_tag_prefix;
use crate::forge::ForgeAdapter;
use crate::forge::maintenance::Milestone;
use crate::forge::release::release_version;
use crate::model::Repo;

/// How long one read of a repository's tags is reused, by the claims and the read model alike: a
/// publication is rare, and a few minutes late costs nothing.
pub const TAGS_TTL: Duration = Duration::from_secs(10 * 60);

type Tags = HashMap<String, (Instant, Vec<String>)>;

static TAGS: Mutex<Option<Tags>> = Mutex::new(None);

fn with_tags<T>(f: impl FnOnce(&mut Tags) -> T) -> T {
    let mut guard = TAGS.lock().unwrap_or_else(PoisonError::into_inner);
    f(guard.get_or_insert_with(HashMap::new))
}

/// The tags of `repo`, reused for [`TAGS_TTL`]. A failed read is not remembered.
async fn tags_of(adapter: &dyn ForgeAdapter, repo: &Repo) -> Option<Vec<String>> {
    let key = format!("{} {}", repo.html_url, repo.full_name);
    let kept = with_tags(|tags| {
        tags.get(&key)
            .filter(|(at, _)| at.elapsed() < TAGS_TTL)
            .map(|(_, names)| names.clone())
    });
    if kept.is_some() {
        return kept;
    }
    match adapter.tag_names(repo).await {
        Ok(names) => {
            with_tags(|tags| tags.insert(key, (Instant::now(), names.clone())));
            Some(names)
        }
        Err(err) => {
            tracing::warn!(event = "orchestrator.tags_error", repo = %repo.full_name, error = %err, "published releases unknown this round");
            None
        }
    }
}

/// The ids of the open releases of `milestones` that have a tag, with or without the
/// repository's tag `prefix`. Empty when the tags cannot be read; reads none without an open
/// release.
pub async fn published(
    adapter: &dyn ForgeAdapter,
    repo: &Repo,
    prefix: &str,
    milestones: &[Milestone],
) -> BTreeSet<u64> {
    if open_releases(milestones).next().is_none() {
        return BTreeSet::new();
    }
    let Some(tags) = tags_of(adapter, repo).await else {
        return BTreeSet::new();
    };
    tagged_releases(&tags, prefix, milestones)
}

/// The ids of the open releases of `milestones` whose version is among `tags` (with or without
/// the tag `prefix`): the pure test of [`published`], for callers that hold the tags already.
#[must_use]
pub fn tagged_releases(tags: &[String], prefix: &str, milestones: &[Milestone]) -> BTreeSet<u64> {
    let version =
        |name: &str| release_version(without_tag_prefix(prefix, name.trim())).map(str::to_owned);
    let tagged: BTreeSet<String> = tags.iter().filter_map(|t| version(t)).collect();
    open_releases(milestones)
        .filter(|m| version(&m.title).is_some_and(|v| tagged.contains(&v)))
        .map(|m| m.id)
        .collect()
}

/// [`upcoming`] after reading which releases are [`published`]: what the writing rules choose
/// their target from (#3009).
pub async fn upcoming_of(
    adapter: &dyn ForgeAdapter,
    repo: &Repo,
    prefix: &str,
    milestones: &[Milestone],
) -> Vec<Milestone> {
    upcoming(
        milestones,
        &published(adapter, repo, prefix, milestones).await,
    )
}

/// `milestones` without the `published` ones: what the next release and the focus choose from.
#[must_use]
pub fn upcoming(milestones: &[Milestone], published: &BTreeSet<u64>) -> Vec<Milestone> {
    milestones
        .iter()
        .filter(|m| !published.contains(&m.id))
        .cloned()
        .collect()
}
