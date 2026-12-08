//! Repo hygiene on a satellite (#771). The main host asks for a scan and sends its decisions
//! (it holds the leases and the forge); the satellite carries them out and never touches the
//! worktree of a running worker. On its own, at start and every few minutes, it sweeps old temp
//! files, prunes its clones and removes worktrees whose work is merged in content: the
//! reconciler without forge facts, so nothing unsaved goes.

use super::{State, expand, lock};
use gitoodo_core::dispatcher_rpc::{HygieneScope, Reply};
use gitoodo_core::hygiene::apply::Guard;
use gitoodo_core::hygiene::engine::{self, Order};
use gitoodo_core::hygiene::plan::IssueState;
use gitoodo_core::hygiene::scan::{Found, Options, canon};
use gitoodo_core::hygiene::{marker, temp};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

/// The scope the main host sent last, for the satellite's own rounds.
const SCOPE_FILE: &str = "satellite-hygiene.json";
/// Seconds between two own rounds.
const ROUND_SECS: u64 = 300;
/// Seconds after start before the first sweep: the service answers the main host first and stays
/// small while idle.
const START_DELAY_SECS: u64 = 30;

/// How often the satellite looks for a desktop turn that ran out with apps its worker left open
/// (#2824).
const TIDY_SECS: u64 = 60;

pub(super) struct Place {
    pub(super) clone_root: PathBuf,
    pub(super) root: PathBuf,
    prefix: String,
    /// The target branch of each clone (canonical path), as the main host determined it.
    bases: std::collections::BTreeMap<PathBuf, String>,
}

impl Place {
    pub(super) fn of(scope: &HygieneScope) -> Self {
        let clone_root = expand(&scope.clone_root);
        let mut bases: std::collections::BTreeMap<PathBuf, String> = scope
            .bases
            .iter()
            .map(|(repo, base)| {
                let path = gitoodo_core::orchestration::dispatch::satellite::clone_path(repo);
                (canon(&expand(&path)), base.clone())
            })
            .collect();
        // A scope of an older main host names one branch for every clone; never an empty one.
        if bases.is_empty() && !scope.base_branch.is_empty() {
            for clone in clones_below(&clone_root) {
                bases.insert(canon(&clone), scope.base_branch.clone());
            }
        }
        Self {
            clone_root,
            root: expand(&scope.worktree_root),
            prefix: scope.branch_prefix.clone(),
            bases,
        }
    }

    fn opts(&self) -> Options<'_> {
        Options {
            root: &self.root,
            prefix: &self.prefix,
            bases: &self.bases,
        }
    }

    pub(super) fn guard(&self) -> Guard<'_> {
        Guard {
            root: &self.root,
            prefix: &self.prefix,
        }
    }

    /// The clones below the clone root, plus whatever the worktree root points to.
    pub(super) fn collect(&self) -> (Vec<Found>, Vec<String>) {
        engine::collect(&clones_below(&self.clone_root), &self.opts())
    }
}

/// The clones below `root`: `<root>/<owner>/<name>` as the main host lays them out
/// ([`clone_path`](gitoodo_core::orchestration::dispatch::satellite::clone_path)), and
/// `<root>/<name>` of older layouts.
fn clones_below(root: &Path) -> Vec<PathBuf> {
    let dirs = |dir: &Path| -> Vec<PathBuf> {
        std::fs::read_dir(dir)
            .map(|d| {
                d.flatten()
                    .map(|e| e.path())
                    .filter(|p| p.is_dir())
                    .collect()
            })
            .unwrap_or_default()
    };
    let mut clones = Vec::new();
    for first in dirs(root) {
        if first.join(".git").exists() {
            clones.push(first);
            continue;
        }
        clones.extend(dirs(&first).into_iter().filter(|p| p.join(".git").exists()));
    }
    clones.sort();
    clones
}

fn scope_file() -> Option<PathBuf> {
    gitoodo_core::paths::state_dir()
        .ok()
        .map(|d| d.join(SCOPE_FILE))
}

fn remember(scope: &HygieneScope) {
    // Tests never write the scope of the computer they run on.
    if cfg!(test) {
        return;
    }
    let Some(path) = scope_file() else {
        return;
    };
    if let Err(err) = gitoodo_core::hygiene::status::write(&path, scope) {
        tracing::debug!(event = "satellite.cleanup_scope", error = %err, "cleanup scope not saved");
    }
}

pub(super) fn remembered(state: &State) -> Option<HygieneScope> {
    if let Some(scope) = lock(&state.clean.scope).clone() {
        return Some(scope);
    }
    let text = std::fs::read(scope_file()?).ok()?;
    serde_json::from_slice(&text).ok()
}

/// The satellite's own disk guard (#970), every [`crate::dispatcher::DISK_EVERY`]: reads the
/// volumes of its worktree root (as the main host last sent it, else the default) and of its
/// state folder, pauses its workers while the disk is critically full and resumes them once it
/// is not. The main host reads the result with each report and sends no new worker while it is
/// low.
pub(super) async fn watch_disk(state: Arc<State>) {
    use gitoodo_core::hygiene::disk::{self, Level};
    let mut interval = tokio::time::interval(crate::dispatcher::DISK_EVERY);
    loop {
        interval.tick().await;
        let scope = remembered(&state);
        let defaults = gitoodo_core::orchestration::config::DispatchConfig::default();
        let root = expand(scope.as_ref().map_or(defaults.worktree_root.as_str(), |s| {
            s.worktree_root.as_str()
        }));
        let guard = scope.as_ref().map_or_else(disk::Guard::default, |s| {
            let auto = disk::Guard::AUTOMATIC;
            disk::Guard {
                min_free_mb: s.min_free_disk_mb.unwrap_or(auto.min_free_mb),
                min_free_percent: s.min_free_disk_percent.unwrap_or(auto.min_free_percent),
                floor_mb: s.min_free_floor_mb.unwrap_or(0),
                floor_percent: s.min_free_floor_percent.unwrap_or(0),
            }
        });
        let data = gitoodo_core::paths::state_dir().unwrap_or_else(|_| root.clone());
        let places = disk::places(&root, &data);
        let previous = lock(&state.disk).clone().unwrap_or_default();
        let shared = Arc::clone(&state);
        let Ok(mut report) = tokio::task::spawn_blocking(move || {
            let mut report = disk::measure(&previous, &places, guard, disk::space);
            report.paused = hold(&shared, report.level == Level::Critical);
            report
        })
        .await
        else {
            continue;
        };
        let was = lock(&state.disk).as_ref().map_or(Level::Ok, |d| d.level);
        // The cleanup by itself (#1675): who ran here, and a pass for a low disk before the
        // main host's app tells the person.
        state.clean.saw(lock(&state.workers).keys().cloned());
        let worse = report.level > was;
        super::autoclean::after_reading(&state, &mut report, worse);
        if report.level != was {
            let free = report.worst().and_then(|v| v.free_bytes).unwrap_or(0);
            match report.level {
                Level::Critical => tracing::warn!(
                    event = "satellite.disk_critical",
                    free_bytes = free,
                    paused = report.paused,
                    "disk almost full: workers paused"
                ),
                Level::Low => tracing::warn!(
                    event = "satellite.disk_low",
                    free_bytes = free,
                    "little disk space: no new worker"
                ),
                Level::Ok => tracing::info!(event = "satellite.disk_ok", "disk space ok again"),
            }
        }
        *lock(&state.disk) = Some(report);
    }
}

/// Pauses (`pause`) or resumes the satellite's workers (#970); blocking. Returns how many are
/// paused afterwards.
fn hold(state: &State, pause: bool) -> u32 {
    let due: Vec<(String, Arc<crate::pty_host::PtyWorker>)> = lock(&state.workers)
        .iter()
        .filter(|(_, r)| r.worker.frozen() != pause)
        .map(|(k, r)| (k.clone(), Arc::clone(&r.worker)))
        .collect();
    for (issue, worker) in due {
        if worker.set_frozen(pause) {
            if pause {
                tracing::warn!(event = "satellite.worker_disk_paused", issue = %issue, "disk almost full: worker paused");
            } else {
                tracing::info!(event = "satellite.worker_disk_resumed", issue = %issue, "disk space back: worker resumed");
            }
        }
    }
    let mut workers = lock(&state.workers);
    let mut paused = 0;
    for run in workers.values_mut() {
        run.info.disk_paused = run.worker.frozen();
        paused += u32::from(run.info.disk_paused);
    }
    paused
}

/// Worktrees of running workers, and their issue keys.
pub(super) fn busy(state: &State) -> (Vec<PathBuf>, Vec<String>) {
    let workers = lock(&state.workers);
    (
        workers.values().map(|r| canon(&r.cwd)).collect(),
        workers.keys().cloned().collect(),
    )
}

pub(super) fn is_busy(found: &Found, paths: &[PathBuf], keys: &[String]) -> bool {
    found
        .path
        .as_deref()
        .is_some_and(|p| paths.contains(&canon(p)))
        || found
            .marker
            .as_ref()
            .is_some_and(|m| keys.contains(&m.issue))
}

/// Whether the main host may still need the worktree of `found` (#1813): its issue is one the
/// main host holds (a lease, a run waiting for its restart), had a worker here since the main
/// host's last word, or that word is unknown (none since the service started, an older main
/// host). Such a worktree is never removed by the satellite's own round.
fn held(found: &Found, active: Option<&[String]>) -> bool {
    let Some(active) = active else {
        return true;
    };
    found
        .marker
        .as_ref()
        .is_some_and(|m| active.contains(&m.issue))
}

/// [`gitoodo_core::dispatcher_rpc::Request::HygieneScan`].
///
/// Blocking: it walks and measures every worktree, which takes tens of seconds on a large
/// Windows disk, so the service runs it off its runtime ([`super::off_runtime`]).
pub(super) fn scan(state: &State, scope: &HygieneScope) -> Reply {
    #[cfg(test)]
    scan_hold::at_scan(scope);
    {
        let mut current = lock(&state.clean.scope);
        *current = Some(scope.clone());
        state.clean.scope_came();
    }
    remember(scope);
    let (found, errors) = Place::of(scope).collect();
    let (_, running) = busy(state);
    // A run that ended here is free from this word on: its build output goes within a minute,
    // not at the next quarter hour.
    state.clean.own_soon(&running);
    Reply::HygieneFound {
        found,
        errors,
        running,
        unlinked_files: lock(&state.clean.unlinked_files).clone(),
    }
}

/// [`gitoodo_core::dispatcher_rpc::Request::HygieneApply`]. Blocking (removes folders), like
/// [`scan`].
pub(super) fn apply(state: &State, scope: &HygieneScope, orders: &[Order]) -> Reply {
    let place = Place::of(scope);
    let (found, _) = place.collect();
    let (paths, keys) = busy(state);
    let errors = engine::carry_out(&found, orders, &place.guard(), &|f| {
        is_busy(f, &paths, &keys)
    });
    for order in orders {
        tracing::info!(event = "satellite.cleanup", order = ?order, "cleanup on the main host's word");
    }
    Reply::HygieneDone { errors }
}

/// [`gitoodo_core::dispatcher_rpc::Request::HygieneBundle`] (#886): commits the unsaved files of
/// leftover `id` and bundles its branch beyond the base branch for the main host, which pushes it
/// as a backup branch with its token. Nothing is removed here; the main host orders that once the
/// push went through.
pub(super) async fn bundle(state: Arc<State>, scope: HygieneScope, id: String) -> Reply {
    // The scan and the commit are blocking, like [`scan`]; only the bundle itself awaits.
    let prepared = super::off_runtime(&state, move |state| prepare(state, &scope, &id))
        .await
        .and_then(|ready| ready);
    let (item, branch, base) = match prepared {
        Ok(ready) => ready,
        Err(message) => return refused(message),
    };
    match super::make_bundle(&item.checkout, &branch, &base).await {
        Ok(bytes) => {
            tracing::info!(event = "satellite.cleanup_bundle", path = %item.id(), branch = %branch, "leftover bundled for a backup branch");
            Reply::HygieneBundled {
                found: item,
                branch,
                bundle: base64::Engine::encode(&base64::engine::general_purpose::STANDARD, bytes),
            }
        }
        Err(message) => refused(message),
    }
}

/// The blocking part of [`bundle`]: finds leftover `id`, commits its unsaved files and names the
/// branch to bundle and the base it goes beyond.
fn prepare(
    state: &State,
    scope: &HygieneScope,
    id: &str,
) -> Result<(Found, String, String), String> {
    let place = Place::of(scope);
    let (found, _) = place.collect();
    let Some(item) = found.into_iter().find(|f| f.id() == id) else {
        return Err(format!("{id} is gone already"));
    };
    let (paths, keys) = busy(state);
    if is_busy(&item, &paths, &keys) {
        return Err(format!("{id} is in use by a worker"));
    }
    // An orphan folder's files go on a branch of the checkout its git link names.
    let branch = match (&item.path, item.orphan) {
        (Some(path), true) => gitoodo_core::hygiene::apply::commit_orphan(
            path,
            &item.checkout,
            &place.opts().base_of(&item.checkout),
            &place.guard(),
        )?,
        _ => match item.branch.clone() {
            Some(branch) => branch,
            None => return Err(format!("{id} has no branch to back up")),
        },
    };
    if let (Some(path), false, false) = (&item.path, item.missing, item.orphan)
        && let Err(err) = gitoodo_core::hygiene::apply::commit_unsaved(path, &place.guard())
    {
        return Err(err);
    }
    let base = place.opts().base_of(&item.checkout);
    Ok((item, branch, base))
}

fn refused(message: String) -> Reply {
    Reply::Error { message }
}

/// One own round: merged work goes, everything else waits for the main host.
fn own_round(state: &State) {
    let Some(scope) = remembered(state) else {
        return;
    };
    let place = Place::of(&scope);
    let (found, _) = place.collect();
    let (paths, keys) = busy(state);
    let active = super::autoclean::active_keys(state, &scope);
    let items = found
        .into_iter()
        .map(|f| {
            let running = is_busy(&f, &paths, &keys);
            let input = engine::input_for(
                &f,
                held(&f, active.as_deref()),
                running,
                IssueState::Unknown,
            );
            (f, input)
        })
        .collect();
    let out = engine::execute(items, &place.guard(), &|f| {
        let (paths, keys) = busy(state);
        !is_busy(f, &paths, &keys)
    });
    for (found, why) in &out.removed {
        let step = gitoodo_core::logging::run::Step::start(
            "cleanup",
            gitoodo_core::logging::run::RunRef::new("", &found.id()),
        );
        step.ok();
        tracing::info!(event = "satellite.cleanup_removed", path = %found.id(), reason = ?why, "merged worktree or branch cleaned up");
    }
    for err in &out.errors {
        tracing::warn!(event = "satellite.cleanup_failed", error = %err, "cleanup failed");
    }
    agent_data(&place, &busy(state).0);
}

/// The agents' data of Gitoodo's removed worktrees on this machine (#971), as on the main host;
/// the worktrees of running workers keep theirs.
fn agent_data(place: &Place, running: &[PathBuf]) {
    let Ok(state_dir) = gitoodo_core::paths::state_dir() else {
        return;
    };
    let out = gitoodo_core::agent::cleanup::sweep(
        &state_dir,
        &place.root,
        &place.prefix,
        running.to_vec(),
        &gitoodo_core::agent::cleanup::Homes::from_env(),
        false,
    );
    gitoodo_core::hygiene::storage::record_pass(
        &state_dir,
        &out.removed,
        &out.kept,
        time::OffsetDateTime::now_utc().unix_timestamp(),
    );
    for entry in &out.removed {
        tracing::info!(event = "satellite.cleanup_agent_data", agent = ?entry.agent, path = %entry.path.display(), bytes = entry.bytes, "agent data of a removed worktree cleaned up");
    }
    for err in &out.errors {
        tracing::warn!(event = "satellite.cleanup_failed", error = %err, "agent data not removed");
    }
}

/// The satellite's own hygiene: temp sweep shortly after start, then a round every few minutes,
/// and every minute a look at this machine's desktop for apps a worker left open.
pub(super) async fn rounds(state: Arc<State>) {
    tokio::time::sleep(Duration::from_secs(START_DELAY_SECS)).await;
    let swept = tokio::task::spawn_blocking(temp::sweep)
        .await
        .unwrap_or_default();
    for path in &swept {
        tracing::info!(event = "satellite.cleanup_temp", path = %path.display(), "old temp files removed");
    }
    let mut every = tokio::time::interval(Duration::from_secs(ROUND_SECS));
    let mut tidy = tokio::time::interval(Duration::from_secs(TIDY_SECS));
    loop {
        tokio::select! {
            _ = every.tick() => {
                let state = Arc::clone(&state);
                let _ = tokio::task::spawn_blocking(move || own_round(&state)).await;
            }
            _ = tidy.tick() => {
                let _ = tokio::task::spawn_blocking(crate::setup_cmd::tidy_ran_out).await;
            }
        }
    }
}

/// Writes the ownership marker into a worktree the satellite just created and records it for the
/// agent clean-up (#971).
pub(super) fn mark(path: &Path, issue: &str, branch: &str) {
    // Tests never write this machine's ledger.
    if !cfg!(test)
        && let Ok(state_dir) = gitoodo_core::paths::state_dir()
        && let Err(err) = gitoodo_core::agent::cleanup::ledger::record(&state_dir, path)
    {
        tracing::debug!(event = "satellite.agent_ledger", error = %err, "worktree not recorded for the agent clean-up");
    }
    let written = marker::write(
        path,
        &marker::Marker {
            issue: issue.to_owned(),
            branch: branch.to_owned(),
            created_at: time::OffsetDateTime::now_utc().unix_timestamp(),
            host: "satellite".to_owned(),
        },
    );
    if let Err(err) = written {
        tracing::warn!(event = "satellite.marker_failed", issue = %issue, error = %err, "ownership marker not written");
    }
}

#[cfg(test)]
mod tests {
    use super::{Place, State, bundle};
    use gitoodo_core::dispatcher_rpc::{HygieneScope, Reply};

    fn git(dir: &std::path::Path, args: &[&str]) {
        let status = std::process::Command::new("git")
            .arg("-C")
            .arg(dir)
            .args([
                "-c",
                "user.name=t",
                "-c",
                "user.email=t@t",
                "-c",
                "commit.gpgsign=false",
            ])
            .args(args)
            .status();
        assert!(status.is_ok_and(|s| s.success()), "git {args:?}");
    }

    /// #2712: clones lie at `<root>/<owner>/<name>`; the one branch of an older main host is
    /// recorded for the clones themselves, and the round finds them.
    #[test]
    fn an_older_main_hosts_branch_reaches_the_clones_below_their_owner() {
        let dir = tempfile::tempdir().unwrap();
        let clones = dir.path().join("clones");
        let nested = clones.join("owner").join("repo");
        let flat = clones.join("flat");
        for clone in [&nested, &flat] {
            std::fs::create_dir_all(clone).unwrap();
            git(clone, &["init", "--quiet", "-b", "trunk"]);
        }
        std::fs::create_dir_all(clones.join("owner").join("not-a-clone")).unwrap();
        let scope = HygieneScope {
            clone_root: clones.to_string_lossy().into_owned(),
            worktree_root: dir.path().join("wt").to_string_lossy().into_owned(),
            branch_prefix: "gitoodo".into(),
            base_branch: "trunk".into(),
            bases: Default::default(),
            min_free_disk_mb: None,
            min_free_disk_percent: None,
            min_free_floor_mb: None,
            min_free_floor_percent: None,
            cleanup: None,
            held: None,
        };
        let place = Place::of(&scope);
        let opts = place.opts();
        assert_eq!(opts.base_of(&nested), "trunk");
        assert_eq!(opts.base_of(&flat), "trunk");
        assert!(
            !place
                .bases
                .contains_key(&gitoodo_core::hygiene::scan::canon(&clones.join("owner")))
        );
        assert_eq!(super::clones_below(&clones), vec![flat, nested]);
    }

    /// #886: a leftover with unsaved files is committed and bundled for the main host's backup
    /// push; nothing is removed on the satellite.
    #[tokio::test]
    async fn a_leftover_is_committed_and_bundled_for_the_backup_push() {
        let dir = tempfile::tempdir().unwrap();
        let clones = dir.path().join("clones");
        let clone = clones.join("repo");
        let root = dir.path().join("wt");
        std::fs::create_dir_all(&clone).unwrap();
        std::fs::create_dir_all(&root).unwrap();
        git(&clone, &["init", "--quiet", "-b", "main"]);
        git(
            &clone,
            &["commit", "--quiet", "--allow-empty", "-m", "base"],
        );
        git(&clone, &["update-ref", "refs/remotes/origin/main", "HEAD"]);
        let tree = root.join("repo-1");
        git(
            &clone,
            &[
                "worktree",
                "add",
                "--quiet",
                "-b",
                "gitoodo/1",
                &tree.to_string_lossy(),
            ],
        );
        std::fs::write(tree.join("work.txt"), "unsaved").unwrap();
        let scope = HygieneScope {
            clone_root: clones.to_string_lossy().into_owned(),
            worktree_root: root.to_string_lossy().into_owned(),
            branch_prefix: "gitoodo".into(),
            base_branch: "main".into(),
            bases: Default::default(),
            min_free_disk_mb: None,
            min_free_disk_percent: None,
            min_free_floor_mb: None,
            min_free_floor_percent: None,
            cleanup: None,
            held: None,
        };
        let (found, _) = Place::of(&scope).collect();
        let id = found
            .iter()
            .find(|f| f.branch.as_deref() == Some("gitoodo/1"))
            .map(gitoodo_core::hygiene::scan::Found::id)
            .expect("the leftover is found");
        let state = std::sync::Arc::new(State::default());
        let reply = bundle(std::sync::Arc::clone(&state), scope.clone(), id).await;
        let Reply::HygieneBundled {
            branch,
            bundle: data,
            ..
        } = reply
        else {
            panic!("{reply:?}");
        };
        assert_eq!(branch, "gitoodo/1");
        assert!(!data.is_empty());
        assert!(tree.join("work.txt").exists(), "nothing is removed here");
        let gone = super::bundle(state, scope, "nothing-here".into()).await;
        assert!(matches!(gone, Reply::Error { .. }), "{gone:?}");
    }
}

/// Holds a scan of one worktree root until the test lets it go (at most 5 s), so a test can see
/// whether other requests are answered meanwhile.
#[cfg(test)]
pub(super) mod scan_hold {
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::{Condvar, Mutex};
    use std::time::Duration;

    static ROOT: Mutex<Option<String>> = Mutex::new(None);
    static GATE: (Mutex<bool>, Condvar) = (Mutex::new(false), Condvar::new());
    pub(in crate::satellite) static ENTERED: AtomicBool = AtomicBool::new(false);
    pub(in crate::satellite) static LEFT: AtomicBool = AtomicBool::new(false);

    /// Scans of `root` wait from now on.
    #[cfg_attr(windows, expect(dead_code, reason = "only Unix tests use it"))]
    pub(in crate::satellite) fn hold(root: &str) {
        *ROOT.lock().unwrap() = Some(root.to_owned());
    }

    #[cfg_attr(windows, expect(dead_code, reason = "only Unix tests use it"))]
    pub(in crate::satellite) fn release() {
        *GATE.0.lock().unwrap() = true;
        GATE.1.notify_all();
    }

    pub(super) fn at_scan(scope: &gitoodo_core::dispatcher_rpc::HygieneScope) {
        if ROOT.lock().unwrap().as_deref() != Some(scope.worktree_root.as_str()) {
            return;
        }
        ENTERED.store(true, Ordering::SeqCst);
        let released = GATE.0.lock().unwrap();
        let _ = GATE
            .1
            .wait_timeout_while(released, Duration::from_secs(5), |r| !*r)
            .unwrap();
        LEFT.store(true, Ordering::SeqCst);
    }
}
