//! `gitoodo clean [--dry-run]` (#971): removes what coding agents keep of Gitoodo's runs whose
//! worktree is gone, as the dispatcher does every round; `--dry-run` only lists it. Leases keep
//! their worktree's data (the run may resume); the user's own sessions are never listed.

use gitoodo_core::agent::AgentKind;
use gitoodo_core::agent::cleanup::{self, Entry, Homes};
use gitoodo_core::orchestration::config::Config;
use gitoodo_core::orchestration::dispatch::lease::{LeaseStore, file_path};
use gitoodo_core::orchestration::dispatch::worktree::expand_home;
use std::path::PathBuf;
use std::process::ExitCode;

/// `clean` arguments.
pub fn parse(args: &[&str]) -> Result<bool, String> {
    match args {
        [] => Ok(false),
        ["--dry-run"] => Ok(true),
        _ => Err(format!("unknown clean arguments: {}", args.join(" "))),
    }
}

const fn agent_name(agent: AgentKind) -> &'static str {
    gitoodo_core::agent::acp::profile::display_name(agent)
}

/// `1234567` → `1.2 MB`.
fn size(bytes: u64) -> String {
    const UNITS: [&str; 5] = ["B", "KB", "MB", "GB", "TB"];
    #[expect(clippy::cast_precision_loss, reason = "a rounded size for people")]
    let mut value = bytes as f64;
    let mut unit = 0;
    while value >= 1000.0 && unit < UNITS.len() - 1 {
        value /= 1000.0;
        unit += 1;
    }
    if unit == 0 {
        format!("{bytes} B")
    } else {
        format!("{value:.1} {}", UNITS[unit])
    }
}

/// The listing: one line per entry, then the total.
fn listing(entries: &[Entry], dry_run: bool) -> Vec<String> {
    let mut lines: Vec<String> = entries
        .iter()
        .map(|e| {
            format!(
                "{:<12} {:>9}  {}  (worktree {})",
                agent_name(e.agent),
                size(e.bytes),
                e.path.display(),
                e.worktree.display()
            )
        })
        .collect();
    let total: u64 = entries.iter().map(|e| e.bytes).sum();
    lines.push(match (entries.is_empty(), dry_run) {
        (true, _) => "nothing to clean up: no agent data of removed Gitoodo worktrees".to_owned(),
        (false, true) => format!(
            "would remove {} items, {} (dry run, nothing removed)",
            entries.len(),
            size(total)
        ),
        (false, false) => format!("removed {} items, {}", entries.len(), size(total)),
    });
    lines
}

pub fn run(dry_run: bool) -> ExitCode {
    match clean(dry_run) {
        Ok(lines) => {
            for line in lines {
                crate::out(&line);
            }
            ExitCode::SUCCESS
        }
        Err(message) => {
            crate::err(&format!("gitoodo clean: {message}"));
            ExitCode::FAILURE
        }
    }
}

fn clean(dry_run: bool) -> Result<Vec<String>, String> {
    let config_dir = gitoodo_core::paths::config_dir().map_err(|e| e.to_string())?;
    let state_dir = gitoodo_core::paths::state_dir().map_err(|e| e.to_string())?;
    let config = Config::load(&config_dir)?;
    let home = gitoodo_core::agent::detect::home_dir().ok_or("no home folder")?;
    let d = &config.dispatch;
    let root = expand_home(&d.worktree_root, &home);
    let leases = LeaseStore::load(&file_path(&state_dir))
        .map_err(|e| format!("leases not readable, nothing removed: {e}"))?;
    let keep: Vec<PathBuf> = leases
        .iter()
        .map(|l| expand_home(&l.worktree, &home))
        .collect();
    let out = cleanup::sweep(
        &state_dir,
        &root,
        &d.branch_prefix,
        keep,
        &Homes::from_env(),
        dry_run,
    );
    if !dry_run {
        gitoodo_core::hygiene::storage::record_pass(
            &state_dir,
            &out.removed,
            &out.kept,
            gitoodo_core::hygiene::now_secs(),
        );
    }
    let mut lines = listing(&out.removed, dry_run);
    lines.extend(out.errors.iter().map(|e| format!("not removed: {e}")));
    Ok(lines)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn arguments_and_listing() {
        assert_eq!(parse(&[]), Ok(false));
        assert_eq!(parse(&["--dry-run"]), Ok(true));
        assert!(parse(&["--force"]).is_err());
        assert_eq!(size(999), "999 B");
        assert_eq!(size(97_100_000), "97.1 MB");
        let entry = Entry {
            agent: AgentKind::Codex,
            path: PathBuf::from("/h/.codex/sessions/x.jsonl"),
            worktree: PathBuf::from("/w/app/7"),
            bytes: 2_000,
        };
        let lines = listing(&[entry], true);
        assert!(lines[0].starts_with("Codex"));
        assert!(lines[0].contains("2.0 KB"));
        assert!(lines[1].contains("dry run"));
        assert!(listing(&[], false)[0].starts_with("nothing to clean up"));
    }
}
