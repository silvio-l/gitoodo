//! `gitoodo autoclean [--plan] [--disk-low]`: one pass of the automatic disk cleanup
//! (`docs/orchestrator/storage-cleanup.md`), as the dispatcher runs it on its schedule.
//! `--plan` checks everything and removes nothing; `--disk-low` runs the low-disk rules (all
//! tier B items, largest first) instead of the due items.

use gitoodo_core::autoclean::{Cancel, Mode, Outcome, Reason, service};
use gitoodo_core::orchestration::config::Config;
use std::process::ExitCode;

/// `autoclean` arguments: (plan, disk low).
pub fn parse(args: &[&str]) -> Result<(bool, bool), String> {
    let mut plan = false;
    let mut low = false;
    for a in args {
        match *a {
            "--plan" | "--dry-run" => plan = true,
            "--disk-low" => low = true,
            other => return Err(format!("unknown autoclean argument: {other}")),
        }
    }
    Ok((plan, low))
}

fn size(bytes: u64) -> String {
    #[expect(clippy::cast_precision_loss, reason = "a rounded size for people")]
    let gb = bytes as f64 / 1e9;
    if gb >= 1.0 {
        format!("{gb:.1} GB")
    } else {
        format!("{:.0} MB", gb * 1000.0)
    }
}

pub fn run(plan: bool, low: bool) -> ExitCode {
    match pass(plan, low) {
        Ok(lines) => {
            for l in lines {
                crate::out(&l);
            }
            ExitCode::SUCCESS
        }
        Err(e) => {
            crate::err(&format!("gitoodo autoclean: {e}"));
            ExitCode::FAILURE
        }
    }
}

fn pass(plan: bool, low: bool) -> Result<Vec<String>, String> {
    let config_dir = gitoodo_core::paths::config_dir().map_err(|e| e.to_string())?;
    let state_dir = gitoodo_core::paths::state_dir().map_err(|e| e.to_string())?;
    let config = Config::load(&config_dir)?;
    let repos = service::repos(&config, &config_dir, &state_dir);
    let reason = if low {
        // As much as the release bound asks for, at least everything the rules allow.
        Reason::DiskLow {
            need_bytes: u64::MAX,
            goal_free: 0,
        }
    } else {
        Reason::Scheduled
    };
    let mode = if plan { Mode::Plan } else { Mode::Real };
    let report = service::run(&state_dir, &config_dir, &repos, reason, mode, Cancel::new())
        .ok_or("switched off in autoclean-settings.json")?;
    let mut lines = Vec::new();
    for e in &report.entries {
        let what = match &e.outcome {
            Outcome::Freed { bytes } => format!("freed {}", size(*bytes)),
            Outcome::WouldFree { bytes: Some(b) } => format!("would free {}", size(*b)),
            Outcome::WouldFree { bytes: None } => "would run (size known after)".to_owned(),
            Outcome::Skipped { reason } => format!("skipped: {reason}"),
            Outcome::Failed { error } => format!("failed: {error}"),
        };
        let target = if e.target.is_empty() {
            "-"
        } else {
            e.target.as_str()
        };
        lines.push(format!("{:<4} {what:<40} {target}", e.item.code()));
    }
    lines.push(String::new());
    for (item, bytes) in report.per_item() {
        if bytes > 0 {
            lines.push(format!("{:<4} {:>9}  {item:?}", item.code(), size(bytes)));
        }
    }
    lines.push(if plan {
        format!(
            "would free {} in total (plan, nothing removed)",
            size(report.would_free)
        )
    } else {
        format!("freed {} in total", size(report.freed))
    });
    Ok(lines)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn arguments_and_sizes() {
        assert_eq!(parse(&[]), Ok((false, false)));
        assert_eq!(parse(&["--plan", "--disk-low"]), Ok((true, true)));
        assert!(parse(&["--all"]).is_err());
        assert_eq!(size(1_500_000_000), "1.5 GB");
        assert_eq!(size(20_000_000), "20 MB");
    }
}
