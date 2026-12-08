//! The cleanup on this machine, for the dispatcher and `gitoodo autoclean`: builds the context
//! from the real system, runs and records a pass, measures the breakdown and the suggestions,
//! and carries out the suggestions the user confirmed on the Storage page.

use super::status::{self, Settings, State};
use super::system::{Host, System};
use super::{Cancel, Context, Mode, Reason, Report, breakdown, run_tmp, suggest};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

const REQUESTS: &str = "autoclean-requests.json";

/// The request id of "Remove build output of your repositories" (#1418): the user confirmed the
/// list [`repo_build`] planned.
pub const REPO_BUILD: &str = "repo_build";

/// What the dispatcher knows about this machine's repositories.
#[derive(Debug, Clone, Default)]
pub struct Repos {
    /// Checkouts of the managed repositories.
    pub managed: Vec<PathBuf>,
    /// Gitoodo's worktree roots and data folders (cleaned by their own rules).
    pub elsewhere: Vec<PathBuf>,
    /// Issue keys with a lease on this machine.
    pub active_runs: Vec<String>,
}

/// The repositories of `config` on this machine (blocking: resolves the checkouts).
#[must_use]
pub fn repos(
    config: &crate::orchestration::config::Config,
    config_dir: &Path,
    state_dir: &Path,
) -> Repos {
    use crate::orchestration::dispatch::{lease, satellite, worktree::expand_home};
    let Some(home) = crate::agent::detect::home_dir() else {
        return Repos::default();
    };
    let accounts = crate::store::settings::load_settings(config_dir)
        .map(|o| o.settings.accounts)
        .unwrap_or_default();
    let managed = config
        .repos
        .iter()
        .map(|r| {
            let base = accounts
                .iter()
                .find(|a| a.id == r.account_id)
                .map(|a| a.base_url.clone())
                .unwrap_or_default();
            config
                .local_copy(&home, &r.account_id, &base, &r.full_name)
                .path
        })
        .filter(|p| p.is_dir())
        .map(|p| canon(&p))
        .collect();
    let d = &config.dispatch;
    let elsewhere = [
        expand_home(&d.worktree_root, &home),
        expand_home(&satellite::worktree_root(&d.worktree_root), &home),
        state_dir.to_path_buf(),
    ]
    .iter()
    .map(|p| canon(p))
    .collect();
    let active_runs = lease::LeaseStore::load(&lease::file_path(state_dir))
        .map(|s| s.iter().map(|l| l.work.clone()).collect())
        .unwrap_or_default();
    Repos {
        managed,
        elsewhere,
        active_runs,
    }
}

/// The shared temp folder of Unix systems.
fn shared_temp() -> Option<PathBuf> {
    if cfg!(windows) {
        None
    } else {
        Some(PathBuf::from("/tmp"))
    }
}

/// The context of a pass on this machine; `None` without a home folder.
#[must_use]
pub fn context<'a>(
    sys: &'a dyn System,
    repos: &Repos,
    settings: &Settings,
    state: &State,
    cancel: Cancel,
) -> Option<Context<'a>> {
    let home = crate::agent::detect::home_dir().filter(|h| h.is_absolute())?;
    let home = std::fs::canonicalize(&home).unwrap_or(home);
    let mut elsewhere = repos.elsewhere.clone();
    elsewhere.push(crate::hygiene::temp::root());
    if let Ok(t) = std::fs::canonicalize(crate::hygiene::temp::root()) {
        elsewhere.push(t);
    }
    Some(Context {
        home,
        temp: std::env::temp_dir(),
        shared_temp: shared_temp(),
        run_temp: run_tmp::root(),
        managed: repos.managed.clone(),
        elsewhere,
        exclude: settings.exclude.clone(),
        off: settings.off.clone(),
        last: state.last.clone(),
        active_runs: repos.active_runs.clone(),
        now: crate::hygiene::now_secs(),
        sys,
        cancel,
        progress: None,
    })
}

/// What a satellite knows of its machine (#1675): no checkout of the user's own (its clones are
/// Gitoodo's copies, so nothing in the user's repositories is ever planned and nothing waits for
/// the user's confirmation there), its worktree root, its clones and its state folder cleaned by
/// their own rules, and the issues its workers run.
#[must_use]
pub fn satellite_repos(
    worktree_root: &Path,
    clone_root: &Path,
    state_dir: &Path,
    active_runs: Vec<String>,
) -> Repos {
    Repos {
        managed: Vec::new(),
        elsewhere: [worktree_root, clone_root, state_dir]
            .iter()
            .map(|p| canon(p))
            .collect(),
        active_runs,
    }
}

/// Where a satellite looks for its suggestions (#1680): its home folder, with its worktree root,
/// clones, state folder, the build folder of its own updates (`~/.cache/gitoodo-build`), the
/// scratch folders of runs ([`super::scratch`]) and Gitoodo's temp folders left out: those go
/// by their own rules. It has no checkout of the user's own. `None` without a home folder.
#[must_use]
pub fn satellite_places(
    worktree_root: &Path,
    clone_root: &Path,
    state_dir: &Path,
) -> Option<suggest::Places> {
    let home = crate::agent::detect::home_dir().filter(|h| h.is_absolute())?;
    Some(satellite_places_in(
        &home,
        worktree_root,
        clone_root,
        state_dir,
    ))
}

/// [`satellite_places`] with the home folder at hand (tests).
#[must_use]
pub fn satellite_places_in(
    home: &Path,
    worktree_root: &Path,
    clone_root: &Path,
    state_dir: &Path,
) -> suggest::Places {
    let home = canon(home);
    let mut counted: Vec<PathBuf> = [
        worktree_root.to_path_buf(),
        clone_root.to_path_buf(),
        state_dir.to_path_buf(),
        super::update_build::root(&home),
        super::scratch::root(&home),
        crate::hygiene::temp::root(),
    ]
    .iter()
    .map(|p| canon(p))
    .collect();
    counted.dedup();
    suggest::Places {
        home,
        managed: Vec::new(),
        worktrees: Vec::new(),
        counted,
    }
}

/// Measures a satellite's suggestions ([`suggest::removable`]) and keeps them in its state, so
/// a confirmed one can be found again ([`satellite_remove`]). Blocking: minutes on a full disk.
pub fn satellite_survey(state_dir: &Path, places: &suggest::Places) -> Vec<suggest::Suggestion> {
    let found = suggest::removable(places, &Host, crate::hygiene::now_secs());
    let saved = status::update(state_dir, |s| s.suggestions = found.clone());
    if let Err(e) = saved {
        tracing::warn!(event = "autoclean.state_unwritable", error = %e, "suggestions not saved");
    }
    found
}

/// The suggestions a satellite keeps from its last survey.
#[must_use]
pub fn satellite_suggestions(state_dir: &Path) -> Vec<suggest::Suggestion> {
    State::load(state_dir).suggestions
}

/// Checks the satellite's suggestion `id` once more ([`suggest::still_offered`]): it must still
/// be one, else it is dropped from the kept list. Returns it.
///
/// # Errors
/// A short reason: unknown, gone, changed or in use.
pub fn satellite_check(
    state_dir: &Path,
    places: &suggest::Places,
    id: &str,
    sys: &dyn System,
) -> Result<suggest::Suggestion, String> {
    let s = State::load(state_dir)
        .suggestions
        .into_iter()
        .find(|s| s.id == id)
        .ok_or("unknown-suggestion")?;
    let mut guards = super::items::Guards::new(sys);
    if let Err(why) = suggest::still_offered(&s, places, &mut guards, crate::hygiene::now_secs()) {
        if why != "in-use" {
            let _ = status::update(state_dir, |st| st.suggestions.retain(|x| x.id != id));
        }
        return Err(why.to_owned());
    }
    Ok(s)
}

/// Removes the satellite's confirmed suggestion `id` after [`satellite_check`], with every guard
/// of a confirmed removal ([`suggest::act`]) and the user's exclusions. Blocking. Returns the
/// bytes freed.
///
/// # Errors
/// Why it did not go.
pub fn satellite_remove(
    state_dir: &Path,
    places: &suggest::Places,
    id: &str,
    exclude: &[PathBuf],
    sys: &dyn System,
) -> Result<u64, String> {
    satellite_check(state_dir, places, id, sys)?;
    let rules = super::remove::Rules {
        home: places.home.clone(),
        exclude: exclude.to_vec(),
    };
    let confirmed = suggest::Confirmed { id, days: &[] };
    suggest::act(
        state_dir,
        confirmed,
        &rules,
        sys,
        // A satellite offers no worktree; without the forge one would never count as finished.
        &super::decide::Pulls::asked(),
        crate::hygiene::now_secs(),
    )
}

/// Removes the scratch folders of runs that ended on this machine ([`super::scratch::sweep`],
/// #1680): checkouts that workers of other machines made here over ssh. Runs with a lease
/// (`repos.active_runs`) keep theirs. Blocking. Returns the bytes removed.
pub fn scratch_sweep(config_dir: &Path, repos: &Repos) -> u64 {
    let settings = Settings::load(config_dir);
    if settings.disabled {
        return 0;
    }
    let Some(home) = crate::agent::detect::home_dir().filter(|h| h.is_absolute()) else {
        return 0;
    };
    let home = canon(&home);
    let now = crate::hygiene::now_secs();
    super::scratch::sweep(&home, &repos.active_runs, 0, &settings.exclude, now, &Host)
}

/// Runs a pass and records it (a plan is not recorded). `None`: switched off, or no home folder.
pub fn run(
    state_dir: &Path,
    config_dir: &Path,
    repos: &Repos,
    reason: Reason,
    mode: Mode,
    cancel: Cancel,
) -> Option<Report> {
    run_with(
        state_dir,
        &Settings::load(config_dir),
        repos,
        reason,
        mode,
        cancel,
    )
}

/// [`run`] with the user's `settings` at hand: a satellite has them from its main host
/// (`dispatcher_rpc::CleanupScope`).
pub fn run_with(
    state_dir: &Path,
    settings: &Settings,
    repos: &Repos,
    reason: Reason,
    mode: Mode,
    cancel: Cancel,
) -> Option<Report> {
    run_reporting(state_dir, settings, repos, reason, mode, cancel, None)
}

/// [`run_with`], telling `progress` the bytes freed so far after every step that freed some.
fn run_reporting(
    state_dir: &Path,
    settings: &Settings,
    repos: &Repos,
    reason: Reason,
    mode: Mode,
    cancel: Cancel,
    progress: Option<&dyn Fn(u64)>,
) -> Option<Report> {
    if settings.disabled {
        tracing::info!(
            event = "autoclean.disabled",
            "automatic cleanup switched off"
        );
        return None;
    }
    let state = State::load(state_dir);
    let host = Host;
    let mut ctx = context(&host, repos, settings, &state, cancel)?;
    ctx.progress = progress;
    if mode == Mode::Real {
        let _ = status::update(state_dir, |s| s.running_since = Some(ctx.now));
    }
    let report = super::run_automatic_cleanup(&ctx, reason, mode);
    if mode == Mode::Real {
        let saved = status::update(state_dir, |s| {
            s.running_since = None;
            s.record(&report);
        });
        if let Err(e) = saved {
            tracing::warn!(event = "autoclean.state_unwritable", error = %e, "cleanup state not saved");
        }
    }
    Some(report)
}

/// Measures the breakdown of "other programs" and the suggestions and keeps them for the
/// Storage page (minutes on a full disk; a background job). With "remove finished worktrees by
/// themselves" switched on, those go here, with the same checks as a confirmed one. `pulls`: the
/// pull requests of the managed repositories (#1543). Once `cancel` fired (a removal the user
/// asked for waits) it ends soon and keeps nothing: `false`, try again later.
pub fn survey(
    state_dir: &Path,
    config_dir: &Path,
    repos: &Repos,
    pulls: &super::decide::Pulls,
    cancel: &Cancel,
) -> bool {
    let Some(home) = crate::agent::detect::home_dir().filter(|h| h.is_absolute()) else {
        return true;
    };
    let home = std::fs::canonicalize(&home).unwrap_or(home);
    let host = Host;
    let settings = Settings::default();
    let state = State::default();
    let Some(ctx) = context(&host, repos, &settings, &state, cancel.clone()) else {
        return true;
    };
    let trees = super::items::trees(&ctx);
    let worktrees: Vec<PathBuf> = trees
        .iter()
        .filter(|t| !repos.managed.iter().any(|m| canon(m) == **t))
        .cloned()
        .collect();
    let mut counted = ctx.elsewhere.clone();
    counted.push(state_dir.to_path_buf());
    let agent_bytes = crate::hygiene::storage::StorageStatus::load(state_dir)
        .held
        .iter()
        .map(|u| u.bytes)
        .sum();
    let mut temp = vec![std::env::temp_dir()];
    temp.extend(shared_temp());
    let parts = breakdown::measure(
        &breakdown::Places {
            home: home.clone(),
            trees: trees.clone(),
            temp,
            counted: counted.clone(),
            agent_bytes,
        },
        ctx.now,
        cancel,
    );
    if cancel.is_cancelled() {
        tracing::info!(
            event = "autoclean.survey_stopped",
            "the survey stopped for a removal the user asked for; it runs again soon"
        );
        return false;
    }
    let mut found = suggest::find(
        &suggest::Places {
            home: home.clone(),
            managed: trees,
            worktrees,
            counted,
        },
        &host,
        pulls,
        ctx.now,
        cancel,
    );
    if cancel.is_cancelled() {
        tracing::info!(
            event = "autoclean.survey_stopped",
            "the survey stopped for a removal the user asked for; it runs again soon"
        );
        return false;
    }
    let user = Settings::load(config_dir);
    let mut auto = (0_u32, 0_u64);
    if user.remove_safe_worktrees && !user.disabled {
        let rules = super::remove::Rules {
            home,
            exclude: user.exclude.clone(),
        };
        let mut guards = super::items::Guards::new(&host);
        found.retain(|s| {
            if s.act != suggest::Act::Worktree {
                return true;
            }
            match super::decide::remove_tree(&s.path, &rules, &mut guards, pulls, ctx.now) {
                Ok(bytes) => {
                    auto = (auto.0 + 1, auto.1 + bytes);
                    false
                }
                Err(reason) => {
                    tracing::info!(event = "autoclean.worktree_kept", target = %s.path.display(), reason = %reason, "finished worktree not removed");
                    true
                }
            }
        });
    }
    let repo_build = repo_build(&host, repos, &user, &State::load(state_dir));
    let saved = status::update(state_dir, |s| {
        s.breakdown = Some(parts);
        s.suggestions = found;
        s.repo_build = repo_build;
        if auto.0 > 0 {
            s.auto_worktrees.count += auto.0;
            s.auto_worktrees.freed = s.auto_worktrees.freed.saturating_add(auto.1);
            s.auto_worktrees.at = ctx.now;
            s.total_freed = s.total_freed.saturating_add(auto.1);
        }
    });
    if let Err(e) = saved {
        tracing::warn!(event = "autoclean.state_unwritable", error = %e, "cleanup survey not saved");
    }
    true
}

/// What "Remove build output of your repositories" would take now (#1418): the confirmed pass
/// planned with every check, nothing removed; largest first. Empty while the cleanup is off.
#[must_use]
pub fn repo_build(
    sys: &dyn System,
    repos: &Repos,
    settings: &Settings,
    state: &State,
) -> Vec<status::RepoBuild> {
    if settings.disabled {
        return Vec::new();
    }
    let Some(ctx) = context(sys, repos, settings, state, Cancel::new()) else {
        return Vec::new();
    };
    let report = super::run_automatic_cleanup(&ctx, Reason::Confirmed, Mode::Plan);
    let mut out: Vec<status::RepoBuild> = report
        .entries
        .iter()
        .filter_map(|e| match e.outcome {
            super::Outcome::WouldFree { bytes } => Some(status::RepoBuild {
                path: PathBuf::from(&e.target),
                item: e.item.code().to_owned(),
                bytes: bytes.unwrap_or(0),
            }),
            _ => None,
        })
        .collect();
    // A folder inside one listed already goes with it.
    let all = out.clone();
    out.retain(|r| {
        !all.iter()
            .any(|o| o.path != r.path && r.path.starts_with(&o.path))
    });
    out.sort_by(|a, b| b.bytes.cmp(&a.bytes).then_with(|| a.path.cmp(&b.path)));
    out
}

fn canon(p: &Path) -> PathBuf {
    std::fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf())
}

/// A suggestion the user confirmed on the Storage page.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Request {
    pub id: String,
    pub at: i64,
    /// For agent history: the age bands picked (lower bounds in days).
    #[serde(default)]
    pub days: Vec<i64>,
}

/// Queues a confirmed suggestion for the dispatcher (`days`: the picked history bands). A
/// request already queued, or a removal of the repositories' build output that runs now, is not
/// queued again: a second click adds nothing.
///
/// # Errors
/// The request file cannot be written.
pub fn request(state_dir: &Path, id: &str, days: &[i64]) -> std::io::Result<()> {
    if id == REPO_BUILD
        && State::load(state_dir)
            .repo_job
            .is_some_and(|j| j.running(crate::hygiene::now_secs()))
    {
        return Ok(());
    }
    let path = state_dir.join(REQUESTS);
    let mut list = queued(state_dir);
    if !list.iter().any(|r| r.id == id) {
        list.push(Request {
            id: id.to_owned(),
            at: crate::hygiene::now_secs(),
            days: days.to_vec(),
        });
    }
    let text = serde_json::to_vec(&list).map_err(std::io::Error::other)?;
    std::fs::write(path, text)
}

/// The requests that wait.
fn queued(state_dir: &Path) -> Vec<Request> {
    std::fs::read(state_dir.join(REQUESTS))
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_default()
}

/// When the request `id` was queued, while it waits.
#[must_use]
pub fn asked_at(state_dir: &Path, id: &str) -> Option<i64> {
    queued(state_dir)
        .into_iter()
        .find(|r| r.id == id)
        .map(|r| r.at)
}

/// Whether a confirmed suggestion waits.
#[must_use]
pub fn has_requests(state_dir: &Path) -> bool {
    state_dir.join(REQUESTS).is_file()
}

/// Takes the queued requests (the file is removed).
#[must_use]
pub fn take_requests(state_dir: &Path) -> Vec<Request> {
    let path = state_dir.join(REQUESTS);
    let Ok(bytes) = std::fs::read(&path) else {
        return Vec::new();
    };
    let _ = std::fs::remove_file(&path);
    serde_json::from_slice(&bytes).unwrap_or_default()
}

/// The removal of the build output of the user's repositories the user asked for, with its
/// progress in [`State::repo_job`] for the Storage page: it runs, what it freed so far, what it
/// freed in all.
fn remove_repo_build(state_dir: &Path, config_dir: &Path, repos: &Repos) -> Option<Report> {
    let started_at = crate::hygiene::now_secs();
    let _ = status::update(state_dir, |s| {
        s.repo_job = Some(status::RepoJob {
            started_at,
            finished_at: 0,
            freed: 0,
        });
    });
    let progress = |freed: u64| {
        let _ = status::update(state_dir, |s| {
            if let Some(job) = s.repo_job.as_mut() {
                job.freed = freed;
            }
        });
    };
    let report = run_reporting(
        state_dir,
        &Settings::load(config_dir),
        repos,
        Reason::Confirmed,
        Mode::Real,
        Cancel::new(),
        Some(&progress),
    );
    let freed = report.as_ref().map_or(0, |r| r.freed);
    let _ = status::update(state_dir, |s| {
        s.repo_job = Some(status::RepoJob {
            started_at,
            finished_at: crate::hygiene::now_secs().max(started_at + 1),
            freed,
        });
    });
    report
}

/// Whether the requests hold one that needs the pull requests of the repositories (every
/// suggestion but [`REPO_BUILD`]).
#[must_use]
pub fn need_pulls(requests: &[Request]) -> bool {
    requests.iter().any(|r| r.id != REPO_BUILD)
}

/// Carries out a confirmed suggestion, or the confirmed removal of the build output of the
/// user's repositories ([`REPO_BUILD`]) with `repos`; `pulls` as in [`survey`].
pub fn carry_out(
    state_dir: &Path,
    config_dir: &Path,
    repos: &Repos,
    pulls: &super::decide::Pulls,
    request: &Request,
) {
    if request.id == REPO_BUILD {
        let report = remove_repo_build(state_dir, config_dir, repos);
        // The page shows what is left at once, not after the next survey.
        let list = repo_build(
            &Host,
            repos,
            &Settings::load(config_dir),
            &State::load(state_dir),
        );
        let _ = status::update(state_dir, |s| s.repo_build = list);
        tracing::info!(
            event = "autoclean.repo_build_done",
            freed = report.as_ref().map_or(0, |r| r.freed),
            ran = report.is_some(),
            "confirmed removal of the build output of the user's repositories finished"
        );
        return;
    }
    let Some(home) = crate::agent::detect::home_dir() else {
        return;
    };
    let home = std::fs::canonicalize(&home).unwrap_or(home);
    let settings = Settings::load(config_dir);
    let rules = super::remove::Rules {
        home,
        exclude: settings.exclude,
    };
    let confirmed = suggest::Confirmed {
        id: &request.id,
        days: &request.days,
    };
    match suggest::act(
        state_dir,
        confirmed,
        &rules,
        &Host,
        pulls,
        crate::hygiene::now_secs(),
    ) {
        Ok(bytes) => tracing::info!(
            event = "autoclean.suggestion_done",
            bytes,
            "confirmed suggestion carried out"
        ),
        Err(reason) => {
            tracing::info!(event = "autoclean.suggestion_skipped", reason = %reason, "confirmed suggestion not carried out")
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_worker_machine_removes_a_confirmed_suggestion_after_checking_it() {
        let dir = tempfile::tempdir().unwrap();
        let home = std::fs::canonicalize(dir.path()).unwrap();
        let state_dir = home.join(".local/state/gitoodo");
        std::fs::create_dir_all(&state_dir).unwrap();
        let places = satellite_places_in(
            &home,
            &home.join("gitoodo-worktrees"),
            &home.join(".cache/gitoodo-clones"),
            &state_dir,
        );
        assert!(places.managed.is_empty() && places.worktrees.is_empty());
        for own in [".cache/gitoodo-build", super::super::scratch::DIR] {
            assert!(places.counted.contains(&home.join(own)), "{own}");
        }
        // Build output of an ad-hoc checkout; Git keeps its pack files read-only.
        let target = home.join("w1162/target");
        std::fs::create_dir_all(target.join("debug/.fingerprint")).unwrap();
        std::fs::write(
            target.join("CACHEDIR.TAG"),
            super::super::guard::CACHEDIR_SIGNATURE,
        )
        .unwrap();
        std::fs::write(target.join("debug/app"), vec![3_u8; 4096]).unwrap();
        std::fs::write(target.join("debug/.fingerprint/x"), "1").unwrap();
        std::fs::create_dir_all(home.join("w1162/src")).unwrap();
        std::fs::write(home.join("w1162/src/main.rs"), "fn main() {}").unwrap();
        super::super::scratch::tests::old(&target);
        super::super::scratch::tests::read_only(&target.join("debug/app"));
        let s = suggest::Suggestion {
            id: "build_elsewhere:1".into(),
            kind: "build_elsewhere".into(),
            path: target.clone(),
            bytes: 4096,
            complete: true,
            act: suggest::Act::Remove {
                scope: home.join("w1162"),
            },
            tree: None,
            history: None,
            advice: None,
            why: None,
            changed: Some(1),
        };
        status::update(&state_dir, |st| st.suggestions = vec![s]).unwrap();
        assert_eq!(satellite_suggestions(&state_dir).len(), 1);
        assert_eq!(
            satellite_check(&state_dir, &places, "nope", &Host).unwrap_err(),
            "unknown-suggestion"
        );
        // The person's exclusion wins over a confirmation.
        let refused = satellite_remove(
            &state_dir,
            &places,
            "build_elsewhere:1",
            std::slice::from_ref(&target),
            &Host,
        );
        assert!(refused.is_err());
        assert!(target.exists());
        let freed = satellite_remove(&state_dir, &places, "build_elsewhere:1", &[], &Host).unwrap();
        assert!(freed >= 4096, "{freed}");
        assert!(!target.exists());
        assert!(home.join("w1162/src/main.rs").exists(), "sources stay");
        assert!(satellite_suggestions(&state_dir).is_empty());
        // Gone now: a second confirmation finds nothing.
        assert!(satellite_remove(&state_dir, &places, "build_elsewhere:1", &[], &Host).is_err());
    }

    #[test]
    fn a_suggestion_that_changed_is_dropped_when_confirmed() {
        let dir = tempfile::tempdir().unwrap();
        let home = std::fs::canonicalize(dir.path()).unwrap();
        let state_dir = home.join("state");
        std::fs::create_dir_all(&state_dir).unwrap();
        let places = satellite_places_in(&home, &home.join("wt"), &home.join("cl"), &state_dir);
        let target = home.join("src/app/target");
        std::fs::create_dir_all(&target).unwrap();
        std::fs::write(
            target.join("CACHEDIR.TAG"),
            super::super::guard::CACHEDIR_SIGNATURE,
        )
        .unwrap();
        let s = suggest::Suggestion {
            id: "b".into(),
            kind: "build_elsewhere".into(),
            path: target.clone(),
            bytes: 1,
            complete: true,
            act: suggest::Act::Remove {
                scope: home.join("src/app"),
            },
            tree: None,
            history: None,
            advice: None,
            why: None,
            changed: Some(1),
        };
        status::update(&state_dir, |st| st.suggestions = vec![s]).unwrap();
        // A build wrote there a moment ago: not removed, and no longer offered.
        assert_eq!(
            satellite_remove(&state_dir, &places, "b", &[], &Host).unwrap_err(),
            "changed-recently"
        );
        assert!(target.exists());
        assert!(satellite_suggestions(&state_dir).is_empty());
    }

    #[test]
    fn requests_queue_once_and_are_taken() {
        let dir = tempfile::tempdir().unwrap();
        request(dir.path(), "a", &[]).unwrap();
        request(dir.path(), "a", &[]).unwrap();
        request(dir.path(), "b", &[90, 30]).unwrap();
        let taken = take_requests(dir.path());
        assert_eq!(
            taken.iter().map(|r| r.id.as_str()).collect::<Vec<_>>(),
            ["a", "b"]
        );
        assert_eq!(taken[1].days, [90, 30]);
        assert!(take_requests(dir.path()).is_empty());
    }

    /// A second click adds nothing: not while the request waits, not while the removal runs;
    /// once it ended a new request queues again.
    #[test]
    fn a_second_request_for_the_repositories_build_output_adds_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let now = crate::hygiene::now_secs();
        request(dir.path(), REPO_BUILD, &[]).unwrap();
        let first = asked_at(dir.path(), REPO_BUILD).unwrap();
        request(dir.path(), REPO_BUILD, &[]).unwrap();
        assert_eq!(take_requests(dir.path()).len(), 1);
        assert_eq!(asked_at(dir.path(), REPO_BUILD), None);
        assert!(first >= now);
        status::update(dir.path(), |s| {
            s.repo_job = Some(status::RepoJob {
                started_at: now,
                finished_at: 0,
                freed: 0,
            });
        })
        .unwrap();
        request(dir.path(), REPO_BUILD, &[]).unwrap();
        assert!(!has_requests(dir.path()), "it runs already");
        // Another suggestion still queues.
        request(dir.path(), "other", &[]).unwrap();
        assert_eq!(asked_at(dir.path(), REPO_BUILD), None);
        assert!(asked_at(dir.path(), "other").is_some());
        status::update(dir.path(), |s| {
            if let Some(j) = s.repo_job.as_mut() {
                j.finished_at = now + 1;
            }
        })
        .unwrap();
        request(dir.path(), REPO_BUILD, &[]).unwrap();
        assert!(asked_at(dir.path(), REPO_BUILD).is_some());
        let overview = status::overview(dir.path()).unwrap();
        assert!(
            matches!(overview.repo_job, status::RepoJobView::Queued { .. }),
            "{:?}",
            overview.repo_job
        );
    }

    /// The removal of the repositories' build output needs no forge reading; every other
    /// suggestion does.
    #[test]
    fn only_suggestions_other_than_the_repositories_build_output_need_the_forge() {
        let req = |id: &str| Request {
            id: id.to_owned(),
            at: 0,
            days: Vec::new(),
        };
        assert!(!need_pulls(&[req(REPO_BUILD)]));
        assert!(need_pulls(&[req(REPO_BUILD), req("worktree:1")]));
        assert!(!need_pulls(&[]));
    }
}
