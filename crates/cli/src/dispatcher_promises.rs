//! The repository's promises in the dispatcher (#2349, `docs/orchestrator/promises.md`): the
//! brief names the promises the issue or the branch touches, and the merge step holds a pull
//! request whose touched promise was not checked or failed (a card in "Asked of me",
//! `merge_block::BlockCause::Promise`). The merge guard compares immutable commits.

use super::{Dispatcher, Meta, Pending, approval_runs};
use gitoodo_core::alerts::AlertKind;
use gitoodo_core::forge::pulls::PullFiles;
use gitoodo_core::merge_block::{self, BlockCause};
use gitoodo_core::model::Comment;
use gitoodo_core::orchestration::Target;
use gitoodo_core::orchestration::config::{Config, Rule};
use gitoodo_core::orchestration::dispatch::overlap;
use gitoodo_core::promises::change::{self, AnswerVerdict, Changes};
use gitoodo_core::promises::{self, Found, Promises, Unmet};
use gitoodo_core::service_rpc::Flag;
use std::collections::{HashMap, HashSet};
use std::sync::{Mutex, OnceLock, PoisonError};
use std::time::{Duration, Instant};

/// How often a pull request waiting on human approval for a promise/check change is re-checked.
const CHANGE_RECHECK: Duration = Duration::from_secs(30);

/// What the merge round does after checking for promise or check-file changes (#2350).
pub(super) enum PromiseChangeStep {
    /// Proceed to the merge attempt.
    Proceed,
    /// Hold the merge this round; wait in `self.waiting` for a human decision.
    Hold,
    /// Settled (human rejected the change -> `needs-human`).
    Settled,
}

/// What the merge round does about touched promises (#2349).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum PromiseStep {
    /// Nothing holds the merge.
    Proceed,
    /// Hold the merge this round.
    Hold,
    /// A worker was sent back to run the checks (#3002): the pending entry is settled.
    SentBack,
}

/// `spec` without the order a worker was sent back with (#3002): it held for that one run, so
/// the later starts of the issue (failed checks, a hang, a resume) never repeat a stale order.
/// A start whose prompt was only the order (a resumed session) resumes as usual.
pub(super) fn without_order(mut spec: super::SpawnSpec) -> super::SpawnSpec {
    if let Some(last) = spec.args.last_mut()
        && let Some(kept) = promises::without_order(last)
    {
        *last = if kept.is_empty() {
            gitoodo_core::agent::resume::RESUME_PROMPT.to_owned()
        } else {
            kept
        };
    }
    spec
}

/// Promise files at immutable commits, including confirmed absences.
type HeadFileCache = HashMap<(String, String), Option<String>>;

fn head_file_cache() -> &'static Mutex<HeadFileCache> {
    static CACHE: OnceLock<Mutex<HeadFileCache>> = OnceLock::new();
    CACHE.get_or_init(Mutex::default)
}

async fn promises_at(target: &Target, head: &str) -> Result<Option<String>, ()> {
    let key = (target.repo.full_name.clone(), head.to_owned());
    if let Some(cached) = head_file_cache()
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .get(&key)
    {
        return Ok(cached.clone());
    }
    let found = target
        .adapter
        .file_at(&target.repo, promises::FILE_PATH, head)
        .await
        .map_err(|_| ())?
        .map(|f| f.content);
    let mut cache = head_file_cache()
        .lock()
        .unwrap_or_else(PoisonError::into_inner);
    if cache.len() > 500 {
        cache.clear();
    }
    cache.insert(key, found.clone());
    Ok(found)
}

/// The net change of a pull request per (repository, number, base head, pull head): the same
/// heads change the same files, so a waiting merge asks the forge once per new commit.
type Changed = HashMap<(String, u64, String, String), PullFiles>;

fn changed_cache() -> &'static Mutex<Changed> {
    static CACHE: OnceLock<Mutex<Changed>> = OnceLock::new();
    CACHE.get_or_init(Mutex::default)
}

/// What pull request `pull` at `head` changes in net, kept per pair of heads. `Ok(None)` when
/// the answer does not count (the head moved while reading, or the forge has not computed it
/// yet); `Err` when the forge cannot say.
async fn net_files(
    target: &Target,
    pull: u64,
    base: &str,
    head: &str,
) -> Result<Option<PullFiles>, ()> {
    let key = (
        target.repo.full_name.clone(),
        pull,
        base.to_owned(),
        head.to_owned(),
    );
    if let Some(files) = changed_cache()
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .get(&key)
    {
        return Ok(Some(files.clone()));
    }
    let files = target
        .adapter
        .pull_files(&target.repo, pull)
        .await
        .map_err(|_| ())?;
    let after = target
        .adapter
        .pull_head_sha(&target.repo, pull)
        .await
        .map_err(|_| ())?;
    let Some(files) = files.filter(|_| after == head) else {
        return Ok(None);
    };
    let mut cache = changed_cache()
        .lock()
        .unwrap_or_else(PoisonError::into_inner);
    if cache.len() > 500 {
        cache.clear();
    }
    cache.insert(key, files.clone());
    Ok(Some(files))
}

/// Compare the test items in a covered production file at both immutable commits.
async fn embedded_tests_changed(
    target: &Target,
    path: &str,
    base: &str,
    head: &str,
) -> Result<bool, ()> {
    let read = |commit| target.adapter.file_at(&target.repo, path, commit);
    let old = read(base).await.map_err(|_| ())?;
    let new = read(head).await.map_err(|_| ())?;
    if old.is_none() && new.is_none() {
        return Err(());
    }
    let source = |file: Option<gitoodo_core::forge::release::RepoFile>| {
        file.map(|f| f.content).unwrap_or_default()
    };
    Ok(test_items_changed(&source(old), &source(new)))
}

/// Compares embedded Rust tests independently of surrounding production code. Unparsable
/// test-bearing sources require review because their test boundaries are unknown.
fn test_items_changed(old: &str, new: &str) -> bool {
    if old == new || (!old.contains("test") && !new.contains("test")) {
        return false;
    }
    let tests = |source: &str| {
        let file = syn::parse_file(source).ok()?;
        let mut items = Vec::new();
        collect_test_items(&file.items, "", &mut items);
        Some(items)
    };
    match (tests(old), tests(new)) {
        (Some(before), Some(after)) => before != after,
        _ => true,
    }
}

fn collect_test_items(items: &[syn::Item], scope: &str, tests: &mut Vec<(String, String)>) {
    use quote::ToTokens as _;
    for item in items {
        let attrs = match item {
            syn::Item::Mod(module) => &module.attrs,
            syn::Item::Fn(function) => &function.attrs,
            _ => continue,
        };
        if attrs.iter().any(|attr| {
            attr.path()
                .segments
                .last()
                .is_some_and(|s| s.ident == "test" || s.ident == "rstest")
                || (attr.path().is_ident("cfg")
                    && attr
                        .meta
                        .to_token_stream()
                        .to_string()
                        .split(|c: char| !c.is_alphanumeric() && c != '_')
                        .any(|t| t == "test"))
        }) {
            tests.push((scope.to_owned(), item.to_token_stream().to_string()));
        } else if let syn::Item::Mod(module) = item
            && let Some((_, nested)) = &module.content
        {
            collect_test_items(nested, &format!("{scope}::{}", module.ident), tests);
        }
    }
}

/// The head of the branch a pull request is opened against: `base` (the repository's target
/// branch, which the worker's delivery and its checks compare with), or the default branch the
/// promises were read from when the repository has no such branch. Comparing with the default
/// branch while the pull request targets another one would count that branch's own commits as
/// the pull request's changes.
async fn base_head(target: &Target, base: &str, found: &Found) -> Option<String> {
    if !base.is_empty()
        && let Ok(Some(head)) = target.adapter.branch_head(&target.repo, base).await
    {
        return Some(head);
    }
    target
        .adapter
        .branch_head(&target.repo, &found.branch)
        .await
        .ok()
        .flatten()
}

impl Dispatcher {
    /// The promises `.gitoodo/promises.md` keeps on the base branch of `meta`'s repository
    /// (the repository's target branch, else the default branch: [`promises::branch_of`]), the file
    /// `gitoodo worker pr` reads from the branch its worktree started from; `None` without the
    /// file or without a single promise.
    async fn promises_of(&self, target: &Target, meta: &Meta) -> Option<(Found, Promises)> {
        let found = promises::cached(
            target.adapter.as_ref(),
            &target.repo,
            &format!("{}/{}", meta.account_id, meta.repo),
            &target.target_branch().await.unwrap_or_default(),
        )
        .await?;
        let read = promises::parse(&found.text);
        (!read.promises.is_empty()).then_some((found, read))
    }

    /// The brief's promises section with its blank line, for the promises the issue `body` and
    /// its `comments` name by path or the run's branch on the forge already changes; empty when
    /// none is touched.
    pub(super) async fn promises_brief(
        &self,
        target: &Target,
        meta: &Meta,
        body: &str,
        comments: &[Comment],
    ) -> String {
        let Some((found, read)) = self.promises_of(target, meta).await else {
            return String::new();
        };
        let mut text = body.to_owned();
        for comment in comments {
            text.push('\n');
            text.push_str(&comment.body);
        }
        let named = promises::named(&read, &text);
        // A run on a branch that is on the forge (a restart, review feedback, failed checks):
        // what it changes.
        let mut changed = Vec::new();
        if !meta.branch.is_empty()
            && let Ok(Some(head)) = target.adapter.branch_head(&target.repo, &meta.branch).await
        {
            let target_branch = target
                .target_branch_of(meta.work())
                .await
                .unwrap_or_default();
            if let Some(base) = base_head(target, &target_branch, &found).await {
                let pulls = target
                    .adapter
                    .branch_pulls(&target.repo)
                    .await
                    .unwrap_or_default();
                let branch = (meta.branch.as_str(), head.as_str());
                changed = overlap::branch_changes(
                    target.adapter.as_ref(),
                    &target.repo,
                    &pulls,
                    branch,
                    &base,
                )
                .await
                .ok()
                .flatten()
                .unwrap_or_default();
            }
        }
        let by_branch = promises::touched(&read, &changed);
        let picked = promises::union(&read, &named, &by_branch);
        let mut section = promises::brief_section(&found.branch, &picked);
        // A run started afresh for checks it was sent back for (#3002) gets the order again.
        if let Ok(Some(head)) = target.adapter.branch_head(&target.repo, &meta.branch).await
            && let Some(order) = promises::store::order_for(
                &self.state_dir,
                &promises::store::key(&meta.account_id, &meta.repo),
                &head,
            )
        {
            if !section.is_empty() {
                section.push_str("\n\n");
            }
            section.push_str(&order.text);
        }
        if section.is_empty() {
            section
        } else {
            format!("{section}\n\n")
        }
    }

    /// Whether the promises hold the merge of `pending` this round (#2349): its changes touch a
    /// promise whose check its delivery did not report as passed on the pull request's head
    /// commit. Checks that only did not run send a worker back once per head commit (#3002). The
    /// card names them when that brought nothing; a cause
    /// that is gone takes its card away. A forge that cannot say what the pull request changes
    /// holds nothing: the checks of the pull request are listed in it either way.
    pub(super) async fn promises_hold(
        &self,
        config: &Config,
        target: &Target,
        pending: &Pending,
    ) -> PromiseStep {
        let meta = &pending.meta;
        let place = (meta.account_id.as_str(), meta.repo.as_str(), pending.pull);
        let clear = || merge_block::clear_cause(&self.state_dir, place, BlockCause::Promise);
        let Some((found, read)) = self.promises_of(target, meta).await else {
            clear();
            return PromiseStep::Proceed;
        };
        let Ok(head) = target
            .adapter
            .pull_head_sha(&target.repo, pending.pull)
            .await
        else {
            return PromiseStep::Proceed;
        };
        let target_branch = target
            .target_branch_of(meta.work())
            .await
            .unwrap_or_default();
        let Some(base) = base_head(target, &target_branch, &found).await else {
            return PromiseStep::Proceed;
        };
        let files = match net_files(target, pending.pull, &base, &head).await {
            Ok(Some(files)) => files,
            // Not known for this head: no merge this round, the card stays as it is.
            Ok(None) => return PromiseStep::Hold,
            Err(()) => return PromiseStep::Proceed,
        };
        let key = promises::store::key(&meta.account_id, &meta.repo);
        let reported = promises::store::pull(&self.state_dir, &key, pending.pull);
        let unmet =
            promises::merge_hold(&read, &files, &head, reported.as_ref().map(|p| &p.report));
        if unmet.is_empty() {
            clear();
            return PromiseStep::Proceed;
        }
        // "Merge anyway" on the card (#3003): this head only, a new commit is checked afresh.
        if promises::store::waived(&self.state_dir, &key, pending.pull, &head) {
            tracing::info!(event = "dispatch.promises_waived", issue = %meta.key, pull = pending.pull, "a person let the merge go ahead for this head");
            clear();
            return PromiseStep::Proceed;
        }
        // "Run the check" on the card (#3003): one more run for this head, whatever the
        // automatic one did, and for a failed check as well.
        let asked = promises::store::take_rerun(&self.state_dir, &key, pending.pull, &head);
        if asked {
            merge_block::take_retry(&self.state_dir, &meta.account_id, &meta.repo, pending.pull);
        }
        if (asked || files.complete)
            && self
                .send_back_for_checks(config, pending, (&read, &unmet), &head, asked)
                .await
        {
            clear();
            return PromiseStep::SentBack;
        }
        tracing::info!(event = "dispatch.promises_hold", issue = %meta.key, pull = pending.pull, unmet = unmet.len(), "merge held for promises");
        let block = merge_block::promise_block(
            self.merge_identity(config, meta).2,
            &target.repo.html_url,
            (&found.branch, pending.pull),
            &head,
            &unmet,
        );
        let alert_block = block.clone();
        let notify = merge_block::record(
            &self.state_dir,
            merge_block::Entry {
                account: meta.account_id.clone(),
                repo: meta.repo.clone(),
                pull: pending.pull,
                issue: meta.number,
                work: meta.work_key(),
                block,
                since: time::OffsetDateTime::now_utc().unix_timestamp(),
                fixed: false,
                retry: false,
            },
        );
        if notify {
            gitoodo_core::alerts::emit_merge_blocked(
                &self.state_dir,
                gitoodo_core::alerts::Place {
                    account: &meta.account_id,
                    repo: &meta.repo,
                    item: meta.number,
                },
                alert_block,
            );
        }
        PromiseStep::Hold
    }

    /// Sends the issue of `pending` back to a worker to run the checks that did not run (#3002):
    /// once per head commit, and only while a worker can still bring something (a failed check
    /// or a promise without one needs a person; the restarts are not used up). `true` when the
    /// worker was sent.
    async fn send_back_for_checks(
        &self,
        config: &Config,
        pending: &Pending,
        (read, unmet): (&Promises, &[(String, Unmet)]),
        head: &str,
        asked: bool,
    ) -> bool {
        let meta = &pending.meta;
        let due: Vec<_> = read
            .promises
            .iter()
            .filter(|p| unmet.iter().any(|(text, _)| text == &p.text))
            .collect();
        // A person's request (#3003) also goes for a failed check and past the automatic limit.
        if due.iter().any(|p| p.check.is_empty())
            || (!asked
                && (unmet.iter().any(|(_, why)| *why != Unmet::NotRun)
                    || pending.restarts >= config.dispatch.max_restarts))
        {
            return false;
        }
        let order = promises::store::Order {
            head: head.to_owned(),
            text: promises::order_section(pending.pull, head, &due),
        };
        let mut spec = pending.spec.clone();
        let Some(prompt) = spec.args.last_mut() else {
            return false;
        };
        *prompt = promises::with_order(prompt, &order.text);
        let key = promises::store::key(&meta.account_id, &meta.repo);
        let now = time::OffsetDateTime::now_utc().unix_timestamp();
        if !promises::store::send(&self.state_dir, &key, pending.pull, order, now) {
            return false;
        }
        tracing::info!(event = "dispatch.promise_checks_sent_back", issue = %meta.key, pull = pending.pull, unmet = unmet.len(), "a worker runs the promise checks");
        Box::pin(self.restart_or_stall(config, meta.clone(), spec, pending.restarts)).await;
        true
    }

    /// The head of `pending`'s pull request before Gitoodo brings the base branch in, when a
    /// delivery reported promise checks for it; `None` otherwise (nothing to carry, no forge
    /// call).
    pub(super) async fn promises_before_update(
        &self,
        target: &Target,
        pending: &Pending,
    ) -> Option<String> {
        let meta = &pending.meta;
        let key = promises::store::key(&meta.account_id, &meta.repo);
        promises::store::pull(&self.state_dir, &key, pending.pull)?;
        target
            .adapter
            .pull_head_sha(&target.repo, pending.pull)
            .await
            .ok()
    }

    /// Gitoodo brought the base branch into `pending`'s branch itself, from head `before` to
    /// `after` (#2349): the checks the delivery reported for `before` now speak for `after`, so
    /// the update does not hold the merge for a check no worker is left to run. A report for an
    /// older commit than `before` moves nothing.
    pub(super) fn promises_after_update(&self, pending: &Pending, before: &str, after: &str) {
        let meta = &pending.meta;
        let key = promises::store::key(&meta.account_id, &meta.repo);
        if promises::store::carry(&self.state_dir, &key, pending.pull, before, after) {
            tracing::info!(event = "dispatch.promises_carried", issue = %meta.key, pull = pending.pull, from = %before, to = %after, "promise checks carried over Gitoodo's own base update");
        }
    }

    /// Evaluates whether `pending`'s pull request changes a promise (`.gitoodo/promises.md`) or a
    /// promise's check (#2350): such a pull request is never merged automatically, asks a trusted
    /// person with old/new rules and coverage gaps, and pins the approved head once answered yes.
    pub(super) async fn promise_change_step(
        &self,
        config: &Config,
        pending: &mut Pending,
    ) -> PromiseChangeStep {
        let meta = &pending.meta;
        if !config.rule_on(&meta.account_id, &meta.repo, Rule::MergeGate) {
            pending.promise_change = None;
            return PromiseChangeStep::Proceed;
        }
        let now = Instant::now();
        if let Some((until, false, _)) = &pending.promise_change
            && now < *until
        {
            return PromiseChangeStep::Hold;
        }
        let (step, pin_head) = Box::pin(self.promise_change_look(config, pending)).await;
        pending.promise_change = match step {
            PromiseChangeStep::Proceed => Some((now + CHANGE_RECHECK, true, pin_head)),
            PromiseChangeStep::Hold => Some((now + CHANGE_RECHECK, false, None)),
            PromiseChangeStep::Settled => None,
        };
        step
    }

    async fn promise_change_look(
        &self,
        config: &Config,
        pending: &Pending,
    ) -> (PromiseChangeStep, Option<String>) {
        let meta = &pending.meta;
        let Ok(target) = self.target_for(config, &meta.account_id, &meta.repo).await else {
            return (PromiseChangeStep::Hold, None);
        };
        self.promise_change_look_on(config, &target, pending).await
    }

    pub(super) async fn promise_change_look_on(
        &self,
        config: &Config,
        target: &Target,
        pending: &Pending,
    ) -> (PromiseChangeStep, Option<String>) {
        let Ok(head) = target
            .adapter
            .pull_head_sha(&target.repo, pending.pull)
            .await
        else {
            return (PromiseChangeStep::Hold, None);
        };
        let item = pending.meta.work();
        match Self::read_promise_changes(target, (item, pending.pull), &head).await {
            Ok(changes) if changes.is_empty() => (PromiseChangeStep::Proceed, Some(head)),
            Ok(changes) => {
                self.decide_promise_change(config, target, pending, &head, &changes)
                    .await
            }
            Err(()) => (PromiseChangeStep::Hold, None),
        }
    }

    /// Read both versions by commit. A cached branch value could hide a recently added rule
    /// or confuse a transient forge failure with an absent file.
    async fn read_promise_changes(
        target: &Target,
        (item, pull): (gitoodo_core::work_key::WorkItem, u64),
        head: &str,
    ) -> Result<Changes, ()> {
        let branch = promises::branch_of(
            target.adapter.as_ref(),
            &target.repo,
            &target.target_branch_of(item).await.unwrap_or_default(),
        )
        .await
        .map_err(|_| ())?
        .ok_or(())?;
        let base = target
            .adapter
            .branch_head(&target.repo, &branch)
            .await
            .map_err(|_| ())?
            .ok_or(())?;
        let base_text = promises_at(target, &base).await?;
        let head_text = promises_at(target, head).await?;
        if base_text.is_none() && head_text.is_none() {
            return Ok(Changes::default());
        }
        let base_rules = promises::parse(base_text.as_deref().unwrap_or_default());
        let head_rules = promises::parse(head_text.as_deref().unwrap_or_default());
        let files = if base_text.is_some() {
            let net = net_files(target, pull, &base, head).await?.ok_or(())?;
            let mut files = net.paths;
            // A cut list may hide the promise file: compare its two versions and ask.
            if !net.complete && !files.iter().any(|f| f == promises::FILE_PATH) {
                files.push(promises::FILE_PATH.to_owned());
            }
            files
        } else {
            vec![promises::FILE_PATH.to_owned()]
        };
        let mut embedded = HashSet::new();
        for path in &files {
            if path.ends_with(".rs")
                && !change::is_check_file(path)
                && base_rules
                    .promises
                    .iter()
                    .any(|p| p.covers(path) && !change::changes_check(p, path))
                && embedded_tests_changed(target, path, &base, head).await?
            {
                embedded.insert(path.clone());
            }
        }
        Ok(change::diff_with_embedded(
            &base_rules,
            &head_rules,
            &files,
            base_text.is_some(),
            head_text.is_none(),
            &embedded,
        ))
    }

    async fn decide_promise_change(
        &self,
        config: &Config,
        target: &Target,
        pending: &Pending,
        head: &str,
        changes: &Changes,
    ) -> (PromiseChangeStep, Option<String>) {
        let meta = &pending.meta;
        let Ok(comments) = target
            .adapter
            .list_comments(&target.repo, meta.number, meta.kind())
            .await
        else {
            return (PromiseChangeStep::Hold, None);
        };
        let Ok(actor) = target.adapter.current_user().await else {
            return (PromiseChangeStep::Hold, None);
        };
        let trusted: HashSet<String> = gitoodo_core::orchestration::intake::trusted_people(
            target,
            config,
            comments.iter().map(|c| c.author.as_str()),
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

        let (already_asked, verdict) =
            change::check_answer(&comments, &actor.login, pending.pull, head, &trusted);
        match verdict {
            AnswerVerdict::Approved => (PromiseChangeStep::Proceed, Some(head.to_owned())),
            AnswerVerdict::Rejected { by } => {
                let reason = change::rejected_reason(&by, locale);
                self.alert(AlertKind::MergeFailed, meta, &reason);
                if self.needs_human(meta, &reason).await {
                    (PromiseChangeStep::Settled, None)
                } else {
                    (PromiseChangeStep::Hold, None)
                }
            }
            AnswerVerdict::Pending => {
                if !already_asked {
                    let Some(human_to) =
                        approval_runs::addressee(target.deciders(&labels).decider(), &author)
                    else {
                        tracing::warn!(
                            event = "dispatch.promise_change_ask_failed",
                            issue = %meta.key,
                            pull = pending.pull,
                            "nobody to ask for promise/check change approval"
                        );
                        return (PromiseChangeStep::Hold, None);
                    };
                    if let Some(ask) =
                        change::build_question(pending.pull, head, &human_to, changes, locale)
                    {
                        match target
                            .adapter
                            .post_comment(&target.repo, meta.number, meta.kind(), &ask.body)
                            .await
                        {
                            Ok(_) => {
                                self.flag_meta(meta, Flag::NeedsHuman).await;
                                self.alert(AlertKind::Question, meta, &ask.summary);
                                tracing::info!(
                                    event = "dispatch.promise_change_asked",
                                    issue = %meta.key,
                                    pull = pending.pull,
                                    id = %ask.id,
                                    "promise/check change question posted on the issue"
                                );
                            }
                            Err(err) => {
                                tracing::warn!(
                                    event = "dispatch.promise_change_ask_failed",
                                    issue = %meta.key,
                                    pull = pending.pull,
                                    error = %err,
                                    "could not post promise/check change question"
                                );
                            }
                        }
                    }
                }
                (PromiseChangeStep::Hold, None)
            }
        }
    }

    /// Pins the inspected head so every later push gets its own promise-change check.
    pub(super) fn promise_change_style(
        &self,
        pending: &Pending,
        style: &mut gitoodo_core::orchestration::dispatch::merge::Style,
    ) {
        if let Some(head) = pending
            .promise_change
            .as_ref()
            .and_then(|(_, _, head)| head.as_ref())
        {
            match &style.approved_head {
                None => style.approved_head = Some(head.clone()),
                Some(existing) if existing == head => {}
                Some(_) => style.approved_head = Some(String::new()),
            }
        }
    }
}

#[cfg(test)]
#[cfg(unix)]
mod tests {
    use super::super::tests::{bare_dispatcher, fast, meta, sh};
    use super::super::{HeadClock, MergeRetry, Pending};
    use super::{CHANGE_RECHECK, PromiseChangeStep, PromiseStep};
    use gitoodo_core::merge_block::{self, BlockCause};
    use gitoodo_core::orchestration::Target;
    use gitoodo_core::orchestration::config::Config;
    use gitoodo_core::promises::{self, CheckRun, Outcome, Report, store};
    use std::sync::Arc;
    use std::time::{Duration, Instant};
    use wiremock::matchers::{method, path, query_param};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    const BASE: &str = "aaaaaaa1";
    const HEAD: &str = "bbbbbbb2";
    const DEV: &str = "ccccccc3";
    const FILE: &str = "# Promises\n\n## Tokens never reach the logs.\n\n- check: cargo test secrets\n- paths: src/secrets/**\n";

    /// A Forgejo with the promises on `main` and pull request #3 changing `changed`.
    async fn forge(name: &str, changed: &[&str]) -> (MockServer, Target) {
        use base64::Engine as _;
        let server = MockServer::start().await;
        let get = |at: String, body: serde_json::Value| {
            Mock::given(method("GET"))
                .and(path(format!("/api/v1/repos/o/{name}{at}")))
                .respond_with(ResponseTemplate::new(200).set_body_json(body))
        };
        get(String::new(), serde_json::json!({"default_branch": "main"}))
            .mount(&server)
            .await;
        get(
            "/contents/.gitoodo/promises.md".into(),
            serde_json::json!({"type": "file", "sha": "s1",
                "content": base64::engine::general_purpose::STANDARD.encode(FILE)}),
        )
        .mount(&server)
        .await;
        get(
            "/branches/main".into(),
            serde_json::json!({"commit": {"id": BASE}}),
        )
        .mount(&server)
        .await;
        get(
            "/pulls/3".into(),
            serde_json::json!({"number": 3, "head": {"sha": HEAD}, "base": {"ref": "main"}}),
        )
        .mount(&server)
        .await;
        let files: Vec<_> = changed
            .iter()
            .map(|f| serde_json::json!({"filename": f}))
            .collect();
        get("/pulls/3/files".into(), serde_json::json!(files))
            .mount(&server)
            .await;
        let adapter = gitoodo_core::forge::gitea::GiteaAdapter::new(&server.uri(), "t")
            .expect("mock server URL");
        let target = Target {
            adapter: Arc::new(adapter),
            repo: gitoodo_core::model::Repo {
                full_name: format!("o/{name}"),
                owner: "o".into(),
                forge_id: 1,
                html_url: String::new(),
                size_kb: None,
            },
            config: serde_json::from_value(
                serde_json::json!({"account_id": "a", "full_name": format!("o/{name}")}),
            )
            .expect("fixture repository configuration"),
            writers: Vec::new(),
            asked: None,
        };
        (server, target)
    }

    fn pending(name: &str) -> Pending {
        let mut issue = meta(&format!("a/o/{name}#2"));
        issue.repo = format!("o/{name}");
        Pending {
            meta: issue,
            spec: sh("true"),
            restarts: 0,
            pull: 3,
            attempts: 1,
            updates: 0,
            update_failures: 0,
            clock: HeadClock::default(),
            backoff: MergeRetry::default(),
            blocked: None,
            reruns: merge_block::Reruns::default(),
            since: 0,
            review_at: None,
            pr_review: None,
            approval: None,
            promise_change: None,
            in_review_flagged: false,
            wait: Default::default(),
        }
    }

    /// Contract (#2349): an issue that names a covered path gets the promise in its brief with
    /// the rule to keep it; an issue about other files gets no word of it.
    #[tokio::test]
    async fn the_brief_names_only_the_promises_the_issue_touches() {
        let (_server, target) = forge("promised-brief", &[]).await;
        let dir = tempfile::tempdir().unwrap();
        let (hub, _rx) = fast(6000, 1);
        let d = bare_dispatcher(dir.path(), hub);
        let p = pending("promised-brief");
        let inside = d
            .promises_brief(
                &target,
                &p.meta,
                "Rotate the key in src/secrets/vault.rs",
                &[],
            )
            .await;
        assert!(inside.contains("Tokens never reach the logs."), "{inside}");
        assert!(inside.contains("cargo test secrets"), "{inside}");
        assert!(inside.contains("gitoodo ask"), "{inside}");
        let outside = d
            .promises_brief(&target, &p.meta, "Fix the typo in manual/readme.md", &[])
            .await;
        assert_eq!(outside, "");
    }

    /// Contract (#2349): a pull request touching a promise holds its merge with a card until its
    /// delivery reports the check passed; one outside the paths merges as before.
    #[tokio::test]
    async fn a_touched_promise_holds_the_merge_until_its_check_passed() {
        let dir = tempfile::tempdir().unwrap();
        let (hub, _rx) = fast(6000, 1);
        let d = bare_dispatcher(dir.path(), hub);
        let config = Config::default();

        let (_server, target) = forge("promised-hold", &["src/secrets/vault.rs"]).await;
        let p = pending("promised-hold");
        assert_eq!(
            d.promises_hold(&config, &target, &p).await,
            PromiseStep::SentBack
        );
        assert_eq!(
            d.promises_hold(&config, &target, &p).await,
            PromiseStep::Hold,
            "not run holds"
        );
        let card = merge_block::load(&d.state_dir);
        assert_eq!(card.len(), 1);
        assert_eq!(card[0].block.cause, BlockCause::Promise);
        assert_eq!(card[0].block.promises.len(), 1);

        let report = Report {
            commit: HEAD.into(),
            runs: vec![CheckRun {
                promise: "Tokens never reach the logs.".into(),
                command: "cargo test secrets".into(),
                outcome: Outcome::Passed,
                code: Some(0),
            }],
        };
        let older = Report {
            commit: BASE.into(),
            ..report.clone()
        };
        store::record(
            &d.state_dir,
            &store::key("a", "o/promised-hold"),
            3,
            &older,
            1,
        );
        assert_eq!(
            d.promises_hold(&config, &target, &p).await,
            PromiseStep::Hold,
            "a pass on an older commit than the head holds"
        );
        store::record(
            &d.state_dir,
            &store::key("a", "o/promised-hold"),
            3,
            &report,
            2,
        );
        assert_eq!(
            d.promises_hold(&config, &target, &p).await,
            PromiseStep::Proceed,
            "passed merges"
        );
        assert!(
            merge_block::load(&d.state_dir).is_empty(),
            "the card goes away"
        );

        let (_server, target) = forge("promised-outside", &["manual/readme.md"]).await;
        let p = pending("promised-outside");
        assert_eq!(
            d.promises_hold(&config, &target, &p).await,
            PromiseStep::Proceed
        );
        assert!(merge_block::load(&d.state_dir).is_empty());
    }

    /// #3002: a touched promise without a report sends the issue back to a worker with the
    /// order to run its check, without a card; the same head again, also after a restart of the
    /// service, sends nobody and shows the card.
    #[tokio::test]
    async fn a_check_that_did_not_run_goes_back_to_the_worker_once_per_head() {
        let dir = tempfile::tempdir().unwrap();
        let (hub, _rx) = fast(6000, 1);
        let d = bare_dispatcher(dir.path(), hub);
        let mut config = Config::default();
        config.dispatch.max_restarts = 2;
        let (_server, target) = forge("promised-back", &["src/secrets/vault.rs"]).await;
        let mut p = pending("promised-back");
        let said = dir.path().join("prompt");
        p.spec = sh("printf '%s' \"$0\" > \"$SAID\"");
        p.spec.args.push("The brief.".into());
        p.spec
            .env
            .push(("SAID".into(), said.to_string_lossy().into_owned()));

        assert_eq!(
            d.promises_hold(&config, &target, &p).await,
            PromiseStep::SentBack
        );
        assert!(merge_block::load(&d.state_dir).is_empty(), "no card yet");
        let mut prompt = String::new();
        for _ in 0..500 {
            prompt = std::fs::read_to_string(&said).unwrap_or_default();
            if prompt.ends_with("-->") {
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        assert!(prompt.starts_with("The brief."), "{prompt}");
        assert!(prompt.contains("`cargo test secrets`"), "{prompt}");
        assert!(prompt.contains("gitoodo worker pr"), "{prompt}");
        assert!(promises::order_of(&prompt).is_some(), "{prompt}");

        std::fs::remove_file(&said).unwrap();
        let (hub, _rx) = fast(6000, 1);
        let again = bare_dispatcher(dir.path(), hub);
        assert_eq!(
            again.promises_hold(&config, &target, &p).await,
            PromiseStep::Hold
        );
        assert_eq!(merge_block::load(&again.state_dir).len(), 1);
        assert!(!said.exists(), "no second run for this head");
    }

    /// Review of #3023: the order holds for the one run it was sent with. The delivery's spec
    /// becomes the next waiting entry's without it, so a later restart (failed CI, a hang) and a
    /// resumed session get the brief or the usual resume prompt, never the stale order.
    #[test]
    fn the_order_does_not_outlive_its_run() {
        use gitoodo_core::agent::{AgentKind, resume};
        let order = promises::order_section(3, HEAD, &[]);
        let mut sent = sh("true");
        sent.args.push(promises::with_order("The brief.", &order));
        assert_eq!(
            super::without_order(sent).args.last().unwrap(),
            "The brief."
        );
        // A resumed session's start ends with the order alone.
        let id = "123e4567-e89b-42d3-a456-426614174000";
        let brief = vec!["-p".to_owned(), promises::with_order("The brief.", &order)];
        let resumed = resume::resume_args(AgentKind::ClaudeCode, "claude", &brief, id).unwrap();
        let mut spec = sh("true");
        spec.args = resumed;
        let next = super::without_order(spec);
        let again = resume::resume_args(AgentKind::ClaudeCode, "claude", &next.args, id).unwrap();
        assert_eq!(again.last().unwrap(), resume::RESUME_PROMPT);
    }

    /// #3003: "Run the check" on the card sends a worker back once more for the same head, also
    /// for a failed check; the card goes while it runs.
    #[tokio::test]
    async fn the_card_can_send_the_worker_back_once_more() {
        let dir = tempfile::tempdir().unwrap();
        let (hub, _rx) = fast(6000, 1);
        let d = bare_dispatcher(dir.path(), hub);
        let mut config = Config::default();
        config.dispatch.max_restarts = 2;
        let (_server, target) = forge("promised-again", &["src/secrets/vault.rs"]).await;
        let p = pending("promised-again");
        let key = store::key("a", "o/promised-again");
        assert_eq!(
            d.promises_hold(&config, &target, &p).await,
            PromiseStep::SentBack
        );
        assert_eq!(
            d.promises_hold(&config, &target, &p).await,
            PromiseStep::Hold,
            "the automatic run was used"
        );
        let card = merge_block::load(&d.state_dir);
        assert_eq!(card[0].block.head, HEAD, "the card names its head");
        assert!(store::ask_rerun(&d.state_dir, &key, 3, HEAD));
        assert_eq!(
            d.promises_hold(&config, &target, &p).await,
            PromiseStep::SentBack,
            "the request sends the worker again"
        );
        assert!(
            merge_block::load(&d.state_dir).is_empty(),
            "no card while it runs"
        );
        assert_eq!(
            d.promises_hold(&config, &target, &p).await,
            PromiseStep::Hold,
            "one request, one run"
        );
        // A failed check is run again as well, past the automatic restart limit.
        let failed = Report {
            commit: HEAD.into(),
            runs: vec![CheckRun {
                promise: "Tokens never reach the logs.".into(),
                command: "cargo test secrets".into(),
                outcome: Outcome::Failed,
                code: Some(1),
            }],
        };
        store::record(&d.state_dir, &key, 3, &failed, 1);
        let mut spent = pending("promised-again");
        spent.restarts = config.dispatch.max_restarts;
        assert_eq!(
            d.promises_hold(&config, &target, &spent).await,
            PromiseStep::Hold
        );
        assert!(store::ask_rerun(&d.state_dir, &key, 3, HEAD));
        assert_eq!(
            d.promises_hold(&config, &target, &spent).await,
            PromiseStep::SentBack
        );
    }

    /// #3003: "Merge anyway" holds for the one head commit it was given for; a new commit is
    /// judged afresh.
    #[tokio::test]
    async fn merge_anyway_holds_for_one_head_only() {
        let dir = tempfile::tempdir().unwrap();
        let (hub, _rx) = fast(6000, 1);
        let d = bare_dispatcher(dir.path(), hub);
        let mut config = Config::default();
        let (_server, target) = forge("promised-waive", &["src/secrets/vault.rs"]).await;
        let mut p = pending("promised-waive");
        p.restarts = config.dispatch.max_restarts;
        config.dispatch.max_restarts = 1;
        let key = store::key("a", "o/promised-waive");
        assert_eq!(
            d.promises_hold(&config, &target, &p).await,
            PromiseStep::Hold
        );
        assert_eq!(merge_block::load(&d.state_dir).len(), 1);
        assert!(store::waive(&d.state_dir, &key, 3, "0123456789abcdef"));
        assert_eq!(
            d.promises_hold(&config, &target, &p).await,
            PromiseStep::Hold,
            "a decision for another commit does not count"
        );
        assert!(store::waive(&d.state_dir, &key, 3, HEAD));
        assert_eq!(
            d.promises_hold(&config, &target, &p).await,
            PromiseStep::Proceed
        );
        assert!(
            merge_block::load(&d.state_dir).is_empty(),
            "the card goes away"
        );
    }

    /// #3002: a failed check, or no restart left, asks the person at once.
    #[tokio::test]
    async fn a_failed_check_or_spent_restarts_show_the_card_at_once() {
        let dir = tempfile::tempdir().unwrap();
        let (hub, _rx) = fast(6000, 1);
        let d = bare_dispatcher(dir.path(), hub);
        let mut config = Config::default();
        let (_server, target) = forge("promised-card", &["src/secrets/vault.rs"]).await;
        let mut p = pending("promised-card");
        p.restarts = config.dispatch.max_restarts;
        assert_eq!(
            d.promises_hold(&config, &target, &p).await,
            PromiseStep::Hold
        );
        p.restarts = 0;
        config.dispatch.max_restarts = 2;
        let failed = Report {
            commit: HEAD.into(),
            runs: vec![CheckRun {
                promise: "Tokens never reach the logs.".into(),
                command: "cargo test secrets".into(),
                outcome: Outcome::Failed,
                code: Some(1),
            }],
        };
        store::record(
            &d.state_dir,
            &store::key("a", "o/promised-card"),
            3,
            &failed,
            1,
        );
        assert_eq!(
            d.promises_hold(&config, &target, &p).await,
            PromiseStep::Hold
        );
        assert_eq!(merge_block::load(&d.state_dir).len(), 1);
    }

    /// Review of #2398: the pull request targets `dev`; without a pull request
    /// the brief compares the branch with `dev`, so `dev`'s own commits are not its changes.
    #[tokio::test]
    async fn the_brief_compares_the_branch_with_the_target_branch() {
        let dir = tempfile::tempdir().unwrap();
        let (hub, _rx) = fast(6000, 1);
        let d = bare_dispatcher(dir.path(), hub);
        // Against `main` the comparison carries `dev`'s own commit in `src/secrets/`.
        let (server, mut target) = forge("promised-dev", &["src/secrets/vault.rs"]).await;
        // The repository's target branch is `dev`, not the forge's default branch.
        target.config.integration_branch = Some("dev".into());
        Mock::given(method("GET"))
            .and(path("/api/v1/repos/o/promised-dev/branches/dev"))
            .respond_with(
                ResponseTemplate::new(200)
                    .set_body_json(serde_json::json!({"commit": {"id": DEV}})),
            )
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path(format!(
                "/api/v1/repos/o/promised-dev/compare/{DEV}...{HEAD}"
            )))
            .respond_with(
                ResponseTemplate::new(200).set_body_json(
                    serde_json::json!({"files": [{"filename": "manual/readme.md"}]}),
                ),
            )
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/api/v1/repos/o/promised-dev/branches/work"))
            .respond_with(
                ResponseTemplate::new(200)
                    .set_body_json(serde_json::json!({"commit": {"id": HEAD}})),
            )
            .mount(&server)
            .await;
        let mut p = pending("promised-dev");
        p.meta.branch = "work".into();
        let brief = d.promises_brief(&target, &p.meta, "Fix it", &[]).await;
        assert_eq!(brief, "");
    }

    /// #3001: the branch merged its base, so the forge's comparison names files under a
    /// promise's paths that the pull request does not change: no hold, no card, no question.
    #[tokio::test]
    async fn files_a_base_merge_brought_in_hold_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let (hub, _rx) = fast(6000, 1);
        let d = bare_dispatcher(dir.path(), hub);
        let config = Config::default();
        let (server, target) = forge("promised-merged", &["manual/readme.md"]).await;
        Mock::given(method("GET"))
            .and(path(format!(
                "/api/v1/repos/o/promised-merged/compare/{BASE}...{HEAD}"
            )))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "files": [{"filename": "manual/readme.md"},
                          {"filename": "src/secrets/tests/vault.rs"}]})))
            .mount(&server)
            .await;
        let p = pending("promised-merged");
        assert_eq!(
            d.promises_hold(&config, &target, &p).await,
            PromiseStep::Proceed
        );
        assert!(merge_block::load(&d.state_dir).is_empty());
        let (step, head) = d.promise_change_look_on(&config, &target, &p).await;
        assert!(matches!(step, PromiseChangeStep::Proceed));
        assert_eq!(head.as_deref(), Some(HEAD));
    }

    /// #3001: a file list read while the head moved does not count: no merge this round.
    #[tokio::test]
    async fn a_head_that_moves_while_reading_the_files_holds() {
        let dir = tempfile::tempdir().unwrap();
        let (hub, _rx) = fast(6000, 1);
        let d = bare_dispatcher(dir.path(), hub);
        let (server, target) = forge("promised-moved", &["manual/readme.md"]).await;
        // First read of the pull request: the head; the file count; then a newer head.
        for (sha, priority) in [(HEAD, 1), (DEV, 2)] {
            let mock = Mock::given(method("GET"))
                .and(path("/api/v1/repos/o/promised-moved/pulls/3"))
                .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!(
                    {"number": 3, "head": {"sha": sha}, "base": {"ref": "main"}})))
                .with_priority(priority);
            if priority == 1 {
                mock.up_to_n_times(2).mount(&server).await;
            } else {
                mock.mount(&server).await;
            }
        }
        let p = pending("promised-moved");
        assert_eq!(
            d.promises_hold(&Config::default(), &target, &p).await,
            PromiseStep::Hold
        );
        assert!(merge_block::load(&d.state_dir).is_empty());
    }

    /// Review of #2398 (round 3): the worker reads the promises from the branch its worktree
    /// started from (the repository's target branch, here its setting `dev`, #2712), so the
    /// dispatcher reads the same file: a promise reworded on `dev` and not yet on the default
    /// branch `main` is the one the brief names and the merge step looks for, and the worker's
    /// report of it lets the merge through.
    #[tokio::test]
    async fn the_promises_are_read_from_the_branch_the_worker_reads_them_from() {
        use base64::Engine as _;
        let dir = tempfile::tempdir().unwrap();
        let (hub, _rx) = fast(6000, 1);
        let d = bare_dispatcher(dir.path(), hub);
        let config = Config::default();
        let (server, mut target) = forge("promised-reworded", &["src/secrets/vault.rs"]).await;
        target.config.integration_branch = Some("dev".to_owned());
        let reworded = FILE.replace(
            "Tokens never reach the logs.",
            "No token ever reaches a log.",
        );
        Mock::given(method("GET"))
            .and(path(
                "/api/v1/repos/o/promised-reworded/contents/.gitoodo/promises.md",
            ))
            .and(query_param("ref", "dev"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "type": "file", "sha": "s2",
                "content": base64::engine::general_purpose::STANDARD.encode(&reworded)})))
            .with_priority(1)
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/api/v1/repos/o/promised-reworded/branches/dev"))
            .respond_with(
                ResponseTemplate::new(200)
                    .set_body_json(serde_json::json!({"commit": {"id": DEV}})),
            )
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path(format!(
                "/api/v1/repos/o/promised-reworded/compare/{DEV}...{HEAD}"
            )))
            .respond_with(ResponseTemplate::new(200).set_body_json(
                serde_json::json!({"files": [{"filename": "src/secrets/vault.rs"}]}),
            ))
            .mount(&server)
            .await;
        let p = pending("promised-reworded");
        let brief = d
            .promises_brief(&target, &p.meta, "Touch src/secrets/vault.rs", &[])
            .await;
        assert!(brief.contains("No token ever reaches a log."), "{brief}");
        assert!(!brief.contains("Tokens never reach the logs."), "{brief}");
        let report = Report {
            commit: HEAD.into(),
            runs: vec![CheckRun {
                promise: "No token ever reaches a log.".into(),
                command: "cargo test secrets".into(),
                outcome: Outcome::Passed,
                code: Some(0),
            }],
        };
        store::record(
            &d.state_dir,
            &store::key("a", "o/promised-reworded"),
            3,
            &report,
            1,
        );
        assert_eq!(
            d.promises_hold(&config, &target, &p).await,
            PromiseStep::Proceed,
            "the worker's report of the dev file lets the merge through"
        );
        assert!(merge_block::load(&d.state_dir).is_empty());
    }

    /// Review of #2398: Gitoodo bringing the base in makes a head no worker checked; the checks
    /// reported for the head before carry over, a report on an older commit does not.
    #[tokio::test]
    async fn gitoodos_own_base_update_keeps_the_reported_checks() {
        let dir = tempfile::tempdir().unwrap();
        let (hub, _rx) = fast(6000, 1);
        let d = bare_dispatcher(dir.path(), hub);
        let (_server, target) = forge("promised-update", &["src/secrets/vault.rs"]).await;
        let p = pending("promised-update");
        let key = store::key("a", "o/promised-update");
        assert_eq!(
            d.promises_before_update(&target, &p).await,
            None,
            "no report, no call"
        );
        let report = Report {
            commit: HEAD.into(),
            runs: vec![CheckRun {
                promise: "Tokens never reach the logs.".into(),
                command: "cargo test secrets".into(),
                outcome: Outcome::Passed,
                code: Some(0),
            }],
        };
        store::record(&d.state_dir, &key, 3, &report, 1);
        let before = d.promises_before_update(&target, &p).await.unwrap();
        assert_eq!(before, HEAD);
        d.promises_after_update(&p, &before, "ddddddd4");
        let moved = store::pull(&d.state_dir, &key, 3).unwrap().report;
        assert_eq!(moved.commit, "ddddddd4");
        assert_eq!(moved.runs, report.runs);
        // The next update starts from a head the report is not for: nothing moves.
        d.promises_after_update(&p, HEAD, "eeeeeee5");
        assert_eq!(
            store::pull(&d.state_dir, &key, 3).unwrap().report.commit,
            "ddddddd4"
        );
    }

    /// Acceptance (#2350): a pull request that changes `.gitoodo/promises.md` is never
    /// auto-merged; Gitoodo posts a `kind="approval"` question with old/new rules and coverage
    /// gaps, holds until a trusted human approves that head, and then pins the approved head.
    #[tokio::test]
    async fn a_promise_change_never_auto_merges_and_asks_the_human() {
        use base64::Engine as _;
        use std::sync::Mutex;
        let dir = tempfile::tempdir().unwrap();
        let (hub, _rx) = fast(6000, 1);
        let d = bare_dispatcher(dir.path(), hub);
        let config = Config::default();
        let (server, mut target) = forge("promised-change", &[promises::FILE_PATH]).await;
        target.writers = vec!["silvio".into()];

        // Head version weakens the promise file (`merge: allow` + reworded promise).
        let changed_file = "# Promises\n- merge: allow\n\n\
            ## Tokens mostly stay out of logs.\n\n- check: cargo test secrets\n- paths: src/secrets/vault.rs\n";
        Mock::given(method("GET"))
            .and(path(
                "/api/v1/repos/o/promised-change/contents/.gitoodo/promises.md",
            ))
            .and(query_param("ref", HEAD))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "type": "file",
                "sha": "s2",
                "content": base64::engine::general_purpose::STANDARD.encode(changed_file)
            })))
            .with_priority(1)
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/api/v1/user"))
            .respond_with(
                ResponseTemplate::new(200).set_body_json(serde_json::json!({"login": "bot"})),
            )
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/api/v1/repos/o/promised-change/issues/1"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "number": 1,
                "title": "Regel anpassen",
                "body": "Bitte prüfen.",
                "state": "open",
                "user": {"login": "silvio"},
                "labels": [],
                "updated_at": "2026-11-26T12:00:00Z",
                "html_url": ""
            })))
            .mount(&server)
            .await;

        let posted: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
        let posted_for_post = Arc::clone(&posted);
        let posted_for_get = Arc::clone(&posted);
        let answered: Arc<Mutex<Option<String>>> = Arc::new(Mutex::new(None));
        let answered_for_get = Arc::clone(&answered);

        Mock::given(method("POST"))
            .and(path("/api/v1/repos/o/promised-change/issues/1/comments"))
            .respond_with(move |req: &wiremock::Request| {
                let body: serde_json::Value = serde_json::from_slice(&req.body).unwrap();
                posted_for_post
                    .lock()
                    .unwrap()
                    .push(body["body"].as_str().unwrap().to_owned());
                ResponseTemplate::new(201).set_body_json(serde_json::json!({
                    "id": 10,
                    "body": body["body"],
                    "user": {"login": "bot"},
                    "created_at": "2026-11-26T12:00:00Z"
                }))
            })
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/api/v1/repos/o/promised-change/issues/1/comments"))
            .respond_with(move |_req: &wiremock::Request| {
                let mut list = Vec::new();
                for (i, text) in posted_for_get.lock().unwrap().iter().enumerate() {
                    list.push(serde_json::json!({
                        "id": 10 + i,
                        "body": text,
                        "user": {"login": "bot"},
                        "created_at": "2026-11-26T12:00:00Z"
                    }));
                }
                if let Some(ans) = answered_for_get.lock().unwrap().as_ref() {
                    list.push(serde_json::json!({
                        "id": 99,
                        "body": ans,
                        "user": {"login": "silvio"},
                        "created_at": "2026-11-26T12:05:00Z"
                    }));
                }
                ResponseTemplate::new(200).set_body_json(list)
            })
            .mount(&server)
            .await;

        let mut p = pending("promised-change");
        // First look: holds (never auto-merged) and posts one approval question with old/new + gap.
        let (step, pin) = d.promise_change_look_on(&config, &target, &p).await;
        assert!(matches!(step, PromiseChangeStep::Hold));
        assert_eq!(pin, None);
        {
            let comments = posted.lock().unwrap();
            assert_eq!(comments.len(), 1);
            let body = &comments[0];
            assert!(body.contains("kind=\"approval\""), "{body}");
            assert!(body.contains("Tokens never reach the logs."), "{body}");
            assert!(body.contains("Tokens mostly stay out of logs."), "{body}");
            assert!(body.contains("src/secrets/**"), "{body}");
        }
        // Second look while unanswered: still holds, does not post a duplicate question.
        let (step, _) = d.promise_change_look_on(&config, &target, &p).await;
        assert!(matches!(step, PromiseChangeStep::Hold));
        assert_eq!(posted.lock().unwrap().len(), 1);

        // Trusted human approves: now proceeds with `pin_head = Some(HEAD)` so forge auto-merge is skipped.
        *answered.lock().unwrap() = Some("1 ja".into());
        let (step, pin) = d.promise_change_look_on(&config, &target, &p).await;
        assert!(matches!(step, PromiseChangeStep::Proceed));
        assert_eq!(pin.as_deref(), Some(HEAD));
        p.promise_change = Some((Instant::now() + CHANGE_RECHECK, true, pin));
        let mut style = gitoodo_core::orchestration::dispatch::merge::Style {
            method: gitoodo_core::model::MergeMethod::Squash,
            auto_merge: true,
            reason: String::new(),
            extra_checks: Vec::new(),
            linear: false,
            ci_grace: Duration::from_secs(0),
            update_always: false,
            own_checks: Vec::new(),
            reviewed_head: None,
            approved_head: None,
            prepare_only: false,
        };
        d.promise_change_style(&p, &mut style);
        assert_eq!(
            style.approved_head.as_deref(),
            Some(HEAD),
            "approved head is pinned so forge auto-merge stays disabled"
        );
    }

    async fn vault_source(server: &MockServer, repo: &str, commit: &str, source: &str) {
        use base64::Engine as _;
        let content = base64::engine::general_purpose::STANDARD.encode(source);
        Mock::given(path(format!(
            "/api/v1/repos/o/{repo}/contents/src/secrets/vault.rs"
        )))
        .and(query_param("ref", commit))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "type": "file", "sha": commit, "content": content
        })))
        .mount(server)
        .await;
    }

    /// Acceptance (#2350): editing a promise's check file holds and asks the human; editing normal
    /// covered code outside checks proceeds without a rule-change question.
    #[tokio::test]
    async fn editing_a_promises_check_file_holds_while_normal_code_proceeds() {
        let dir = tempfile::tempdir().unwrap();
        let (hub, _rx) = fast(6000, 1);
        let d = bare_dispatcher(dir.path(), hub);
        let config = Config::default();

        // Normal covered code (not a test/check file): no rule-change hold.
        let (s1, t1) = forge("promised-code-only", &["src/secrets/vault.rs"]).await;
        for (commit, value) in [(BASE, 0), (HEAD, 1)] {
            let source = format!(
                "fn vault() -> u8 {{ {value} }} #[test] fn secrets() {{ assert!(redacted()); }}"
            );
            vault_source(&s1, "promised-code-only", commit, &source).await;
        }
        let p1 = pending("promised-code-only");
        let (step, pin) = d.promise_change_look_on(&config, &t1, &p1).await;
        assert!(matches!(step, PromiseChangeStep::Proceed));
        assert_eq!(pin.as_deref(), Some(HEAD));

        // Editing the promise's test file: holds and posts a question.
        let (s2, mut t2) = forge(
            "promised-check-edit",
            &["src/secrets/tests.rs", "src/secrets/vault.rs"],
        )
        .await;
        for (commit, assertion) in [(BASE, "assert!(redacted());"), (HEAD, "")] {
            let source = format!("#[test] fn secrets() {{ {assertion} }}");
            vault_source(&s2, "promised-check-edit", commit, &source).await;
        }
        t2.writers = vec!["silvio".into()];
        Mock::given(method("GET"))
            .and(path("/api/v1/user"))
            .respond_with(
                ResponseTemplate::new(200).set_body_json(serde_json::json!({"login": "bot"})),
            )
            .mount(&s2)
            .await;
        Mock::given(method("GET"))
            .and(path("/api/v1/repos/o/promised-check-edit/issues/1"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "number": 1,
                "title": "Tests",
                "body": "Body",
                "state": "open",
                "user": {"login": "silvio"},
                "labels": [],
                "updated_at": "2026-11-26T12:00:00Z",
                "html_url": ""
            })))
            .mount(&s2)
            .await;
        Mock::given(method("GET"))
            .and(path(
                "/api/v1/repos/o/promised-check-edit/issues/1/comments",
            ))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!([])))
            .mount(&s2)
            .await;
        let posted = Arc::new(std::sync::Mutex::new(Vec::<String>::new()));
        let cap = Arc::clone(&posted);
        Mock::given(method("POST"))
            .and(path(
                "/api/v1/repos/o/promised-check-edit/issues/1/comments",
            ))
            .respond_with(move |req: &wiremock::Request| {
                let body: serde_json::Value = serde_json::from_slice(&req.body).unwrap();
                cap.lock()
                    .unwrap()
                    .push(body["body"].as_str().unwrap().to_owned());
                ResponseTemplate::new(201).set_body_json(serde_json::json!({
                    "id": 10,
                    "body": body["body"],
                    "user": {"login": "bot"},
                    "created_at": "2026-11-26T12:00:00Z"
                }))
            })
            .mount(&s2)
            .await;

        let p2 = pending("promised-check-edit");
        let (step, pin) = d.promise_change_look_on(&config, &t2, &p2).await;
        assert!(matches!(step, PromiseChangeStep::Hold));
        assert_eq!(pin, None);
        let comments = posted.lock().unwrap();
        assert_eq!(comments.len(), 1);
        assert!(
            comments[0].contains("src/secrets/vault.rs")
                && comments[0].contains("src/secrets/tests.rs"),
            "{}",
            comments[0]
        );
        assert!(comments[0].contains("kind=\"approval\""), "{}", comments[0]);
    }

    #[tokio::test]
    async fn absent_promises_still_pin_the_checked_head() {
        let dir = tempfile::tempdir().unwrap();
        let (hub, _rx) = fast(6000, 1);
        let d = bare_dispatcher(dir.path(), hub);
        let (server, target) = forge("absent-pin", &[]).await;
        Mock::given(path(
            "/api/v1/repos/o/absent-pin/contents/.gitoodo/promises.md",
        ))
        .respond_with(ResponseTemplate::new(404))
        .with_priority(1)
        .mount(&server)
        .await;
        let (step, pin) = d
            .promise_change_look_on(&Config::default(), &target, &pending("absent-pin"))
            .await;
        assert!(matches!(step, PromiseChangeStep::Proceed));
        assert_eq!(pin.as_deref(), Some(HEAD));
    }

    fn bare_target(uri: &str, name: &str) -> Target {
        let adapter = gitoodo_core::forge::gitea::GiteaAdapter::new(uri, "t").unwrap();
        Target {
            adapter: Arc::new(adapter),
            repo: gitoodo_core::model::Repo {
                full_name: format!("o/{name}"),
                owner: "o".into(),
                forge_id: 1,
                html_url: String::new(),
                size_kb: None,
            },
            config: serde_json::from_value(
                serde_json::json!({"account_id": "a", "full_name": format!("o/{name}")}),
            )
            .unwrap(),
            writers: vec!["silvio".into()],
            asked: None,
        }
    }

    /// #2762: a labelled hotfix goes into `main` while a regular issue of the same repository
    /// keeps going into `dev`; a label naming no branch never falls back to `dev`.
    #[tokio::test]
    async fn a_labelled_issue_has_its_own_target_branch() {
        use gitoodo_core::work_key::WorkItem;
        let server = MockServer::start().await;
        let get = |at: &str, body: serde_json::Value| {
            Mock::given(method("GET"))
                .and(path(format!("/api/v1/repos/o/hotfix{at}")))
                .respond_with(ResponseTemplate::new(200).set_body_json(body))
        };
        for (number, labels) in [(7, "target:main"), (8, "bug"), (9, "target:gone")] {
            get(
                &format!("/issues/{number}"),
                serde_json::json!({"number": number, "title": "t", "body": "", "state": "open", "html_url": "",
                    "user": {"login": "silvio"}, "labels": [{"id": 1, "name": labels}],
                    "created_at": "2026-01-01T00:00:00Z", "updated_at": "2026-01-01T00:00:00Z"}),
            )
            .mount(&server)
            .await;
        }
        for branch in ["main", "dev"] {
            get(
                &format!("/branches/{branch}"),
                serde_json::json!({"commit": {"id": BASE}}),
            )
            .mount(&server)
            .await;
        }
        let mut target = bare_target(&server.uri(), "hotfix");
        target.config.integration_branch = Some("dev".into());
        let of = async |n| target.target_branch_of(WorkItem::Issue(n)).await;
        assert_eq!(of(7).await.as_deref(), Some("main"));
        assert_eq!(of(8).await.as_deref(), Some("dev"));
        assert_eq!(of(9).await, None);
        let why = target.issue_target(WorkItem::Issue(9)).await.unwrap_err();
        assert!(why.contains("`gone` does not exist"), "{why}");
    }

    #[tokio::test]
    async fn unreadable_base_cannot_hide_a_deleted_rule() {
        let dir = tempfile::tempdir().unwrap();
        let (hub, _) = fast(6000, 1);
        let dispatcher = bare_dispatcher(dir.path(), hub);
        let config = Config::default();
        let (server, target) = forge("unreadable-base", &[promises::FILE_PATH]).await;
        let file = "/api/v1/repos/o/unreadable-base/contents/.gitoodo/promises.md";
        for (reference, status) in [("main", 503), (BASE, 503), (HEAD, 404)] {
            Mock::given(method("GET"))
                .and(path(file))
                .and(query_param("ref", reference))
                .respond_with(ResponseTemplate::new(status))
                .with_priority(1)
                .mount(&server)
                .await;
        }
        let (step, _) = dispatcher
            .promise_change_look_on(&config, &target, &pending("unreadable-base"))
            .await;
        assert!(matches!(step, PromiseChangeStep::Hold));
    }

    /// #2350: when the base branch has no `.gitoodo/promises.md`, a transient forge error reading
    /// the pull request head still holds (never silently proceeds).
    #[tokio::test]
    async fn forge_error_reading_head_holds_when_base_has_no_promises() {
        let dir = tempfile::tempdir().unwrap();
        let (hub, _rx) = fast(6000, 1);
        let d = bare_dispatcher(dir.path(), hub);
        let config = Config::default();

        let s_err = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/api/v1/repos/o/no-base-err"))
            .respond_with(
                ResponseTemplate::new(200)
                    .set_body_json(serde_json::json!({"default_branch": "main"})),
            )
            .mount(&s_err)
            .await;
        Mock::given(method("GET"))
            .and(path(
                "/api/v1/repos/o/no-base-err/contents/.gitoodo/promises.md",
            ))
            .respond_with(ResponseTemplate::new(404))
            .mount(&s_err)
            .await;
        Mock::given(method("GET"))
            .and(path("/api/v1/repos/o/no-base-err/pulls/3"))
            .respond_with(ResponseTemplate::new(503))
            .mount(&s_err)
            .await;
        let target_err = bare_target(&s_err.uri(), "no-base-err");
        let p_err = pending("no-base-err");
        let (step, pin) = d.promise_change_look_on(&config, &target_err, &p_err).await;
        assert!(
            matches!(step, PromiseChangeStep::Hold),
            "forge error on pull_head_sha must hold"
        );
        assert_eq!(pin, None);
    }

    /// #2350: when the base branch has no `.gitoodo/promises.md`, a PR introducing one holds and
    /// asks a trusted human before merging.
    #[tokio::test]
    async fn introducing_promises_file_holds_and_asks_the_human() {
        use base64::Engine as _;
        let dir = tempfile::tempdir().unwrap();
        let (hub, _rx) = fast(6000, 1);
        let d = bare_dispatcher(dir.path(), hub);
        let config = Config::default();

        let s_add = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/api/v1/repos/o/no-base-add/branches/main"))
            .respond_with(
                ResponseTemplate::new(200)
                    .set_body_json(serde_json::json!({"commit": {"id": BASE}})),
            )
            .mount(&s_add)
            .await;
        Mock::given(method("GET"))
            .and(path("/api/v1/repos/o/no-base-add"))
            .respond_with(
                ResponseTemplate::new(200)
                    .set_body_json(serde_json::json!({"default_branch": "main"})),
            )
            .mount(&s_add)
            .await;
        Mock::given(method("GET"))
            .and(path(
                "/api/v1/repos/o/no-base-add/contents/.gitoodo/promises.md",
            ))
            .and(query_param("ref", HEAD))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "type": "file",
                "sha": "s-new",
                "content": base64::engine::general_purpose::STANDARD.encode(FILE)
            })))
            .with_priority(1)
            .mount(&s_add)
            .await;
        Mock::given(method("GET"))
            .and(path(
                "/api/v1/repos/o/no-base-add/contents/.gitoodo/promises.md",
            ))
            .respond_with(ResponseTemplate::new(404))
            .mount(&s_add)
            .await;
        Mock::given(method("GET"))
            .and(path("/api/v1/repos/o/no-base-add/pulls/3"))
            .respond_with(ResponseTemplate::new(200).set_body_json(
                serde_json::json!({"number": 3, "head": {"sha": HEAD}, "base": {"ref": "main"}}),
            ))
            .mount(&s_add)
            .await;
        Mock::given(method("GET"))
            .and(path("/api/v1/user"))
            .respond_with(
                ResponseTemplate::new(200).set_body_json(serde_json::json!({"login": "bot"})),
            )
            .mount(&s_add)
            .await;
        Mock::given(method("GET"))
            .and(path("/api/v1/repos/o/no-base-add/issues/1"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "number": 1,
                "title": "Add promises",
                "body": "Body",
                "state": "open",
                "user": {"login": "silvio"},
                "labels": [],
                "updated_at": "2026-11-26T12:00:00Z",
                "html_url": ""
            })))
            .mount(&s_add)
            .await;
        Mock::given(method("GET"))
            .and(path("/api/v1/repos/o/no-base-add/issues/1/comments"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!([])))
            .mount(&s_add)
            .await;
        let posted = Arc::new(std::sync::Mutex::new(Vec::<String>::new()));
        let cap = Arc::clone(&posted);
        Mock::given(method("POST"))
            .and(path("/api/v1/repos/o/no-base-add/issues/1/comments"))
            .respond_with(move |req: &wiremock::Request| {
                let body: serde_json::Value = serde_json::from_slice(&req.body).unwrap();
                cap.lock()
                    .unwrap()
                    .push(body["body"].as_str().unwrap().to_owned());
                ResponseTemplate::new(201).set_body_json(serde_json::json!({
                    "id": 10,
                    "body": body["body"],
                    "user": {"login": "bot"},
                    "created_at": "2026-11-26T12:00:00Z"
                }))
            })
            .mount(&s_add)
            .await;
        let target_add = bare_target(&s_add.uri(), "no-base-add");
        let p_add = pending("no-base-add");
        let (step, pin) = d.promise_change_look_on(&config, &target_add, &p_add).await;
        assert!(matches!(step, PromiseChangeStep::Hold));
        assert_eq!(pin, None);
        let comments = posted.lock().unwrap();
        assert_eq!(comments.len(), 1);
        assert!(
            comments[0].contains("Tokens never reach the logs."),
            "{}",
            comments[0]
        );
    }
}
