//! `gitoodo trace <issue|run_id>` and `gitoodo diagnose` (#749): read-only views of the run
//! lines in the log folder (`gitoodo_core::logging::timeline`, `docs/logging.md`). `trace` also
//! asks the configured satellites for their own lines of the run; an unreachable one is named
//! and skipped. Every printed text is redacted.

use gitoodo_core::dispatcher_rpc::{Reply, Request};
use gitoodo_core::hygiene::plan::Why;
use gitoodo_core::hygiene::status::{HygieneStatus, Leftover};
use gitoodo_core::logging::{budget, redact, run, timeline, transcript};
use std::process::ExitCode;
use std::time::Duration;

/// How long one satellite may take to answer.
const SATELLITE_TIMEOUT: Duration = Duration::from_secs(15);
/// Default window of `diagnose`, and the largest one.
const DEFAULT_HOURS: u32 = 24;
const MAX_HOURS: u32 = 24 * 30;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TraceArgs {
    pub query: timeline::Query,
    /// Ask the satellites for their lines too.
    pub remote: bool,
    /// Print the worker transcripts of the run as well.
    pub output: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DiagnoseArgs {
    pub hours: u32,
}

/// `trace <issue|run_id> [--local] [--output]`.
pub fn parse_trace(args: &[&str]) -> Result<TraceArgs, String> {
    let mut query = None;
    let mut remote = true;
    let mut output = false;
    for arg in args {
        match *arg {
            "--local" => remote = false,
            "--output" => output = true,
            flag if flag.starts_with("--") => return Err(format!("unknown option {flag}")),
            text if query.is_none() => query = Some(timeline::Query::parse(text)?),
            extra => return Err(format!("unexpected argument {extra}")),
        }
    }
    let query = query.ok_or("trace needs an issue (owner/repo#n) or a run ID (r-...)")?;
    Ok(TraceArgs {
        query,
        remote,
        output,
    })
}

/// `diagnose [--hours <n>]`.
pub fn parse_diagnose(args: &[&str]) -> Result<DiagnoseArgs, String> {
    match args {
        [] => Ok(DiagnoseArgs {
            hours: DEFAULT_HOURS,
        }),
        ["--hours", n] => match n.parse::<u32>() {
            Ok(hours) if (1..=MAX_HOURS).contains(&hours) => Ok(DiagnoseArgs { hours }),
            _ => Err(format!("--hours takes 1 to {MAX_HOURS}")),
        },
        [other, ..] => Err(format!("unknown option {other}")),
    }
}

fn log_dir() -> Result<std::path::PathBuf, String> {
    gitoodo_core::paths::log_dir().map_err(|e| format!("log folder: {e}"))
}

/// Prints the timeline of one issue or run.
pub async fn trace(args: TraceArgs) -> ExitCode {
    let dir = match log_dir() {
        Ok(dir) => dir,
        Err(message) => {
            crate::err(&message);
            return ExitCode::FAILURE;
        }
    };
    let query = args.query.clone();
    let files = timeline::log_files(&dir);
    let mut lines = tokio::task::spawn_blocking(move || timeline::gather(&files, &query))
        .await
        .unwrap_or_default();
    let mut notes = Vec::new();
    if args.remote {
        let (remote, skipped) = satellite_lines(&args.query).await;
        lines.extend(remote);
        notes.extend(skipped);
    }
    let skews = timeline::clock_skews(&lines);
    timeline::correct_clocks(&mut lines, &skews);
    let picked = timeline::select(lines, &args.query);
    crate::out(timeline::render_trace(&args.query, &picked).trim_end());
    let transcripts = transcripts_of(&dir, &args.query, &picked);
    if !transcripts.is_empty() {
        crate::out("\ntranscripts (this machine; zcat or gitoodo trace --output)");
        for path in &transcripts {
            crate::out(&format!("  {}", path.display()));
        }
    }
    if args.output {
        for path in &transcripts {
            match transcript::read(path, transcript::MAX_BYTES * 2) {
                Ok(text) => {
                    crate::out(&format!("\n--- {} ---", path.display()));
                    crate::out(text.trim_end());
                }
                Err(e) => crate::err(&format!("{}: {e}", path.display())),
            }
        }
    }
    for note in notes {
        crate::out(&gitoodo_core::logging::redact::clean_field(&note));
    }
    ExitCode::SUCCESS
}

/// The transcripts on this machine of the run, or of every run of the issue in `lines`.
fn transcripts_of(
    dir: &std::path::Path,
    query: &timeline::Query,
    lines: &[timeline::Line],
) -> Vec<std::path::PathBuf> {
    let mut runs: Vec<&str> = match query {
        timeline::Query::Run(id) => vec![id.as_str()],
        timeline::Query::Issue(_) => lines.iter().filter_map(|l| l.run_id.as_deref()).collect(),
    };
    runs.sort_unstable();
    runs.dedup();
    runs.into_iter()
        .flat_map(|run| transcript::find(dir, run))
        .collect()
}

/// The satellites' lines of `query`, and a note per satellite that did not answer.
async fn satellite_lines(query: &timeline::Query) -> (Vec<timeline::Line>, Vec<String>) {
    let hosts = gitoodo_core::paths::config_dir()
        .ok()
        .and_then(|dir| gitoodo_core::orchestration::config::Config::load(&dir).ok())
        .map(|config| config.hosts)
        .unwrap_or_default();
    let request = match query {
        timeline::Query::Run(id) => Request::TraceLines {
            run_id: Some(id.clone()),
            issue: None,
        },
        timeline::Query::Issue(issue) => Request::TraceLines {
            run_id: None,
            issue: Some(issue.clone()),
        },
    };
    let mut lines = Vec::new();
    let mut notes = Vec::new();
    for host in hosts {
        let link = host.link();
        let call = gitoodo_core::satellite_client::call_once(&link, &request);
        match tokio::time::timeout(SATELLITE_TIMEOUT, call).await {
            Ok(Ok(Reply::TraceLines {
                lines: raw,
                truncated,
            })) => {
                if truncated {
                    notes.push(format!("({}: only the newest lines)", host.name));
                }
                lines.extend(
                    raw.iter()
                        .filter_map(|l| timeline::Line::parse(l, Some(&host.name))),
                );
            }
            Ok(Ok(_)) => notes.push(format!(
                "({}: the satellite is too old for trace lines)",
                host.name
            )),
            Ok(Err(e)) => notes.push(format!("({}: not reachable: {e})", host.name)),
            Err(_) => notes.push(format!("({}: no answer in time)", host.name)),
        }
    }
    (lines, notes)
}

/// Prints the summary of the last `hours`.
pub fn diagnose(args: DiagnoseArgs) -> ExitCode {
    let dir = match log_dir() {
        Ok(dir) => dir,
        Err(message) => {
            crate::err(&message);
            return ExitCode::FAILURE;
        }
    };
    let until = crate::run_trace::now_ms();
    let since = until - i64::from(args.hours) * 3_600_000;
    let lines = timeline::read_files(&timeline::log_files(&dir), |l| l.at >= since);
    let report = timeline::diagnose(&lines, since, until);
    let usage = budget::usage(&dir, &budget::Budget::configured());
    crate::out(timeline::render_diagnosis(&report, Some(usage)).trim_end());
    let running = |proc: &str| budget::live_writer(&dir.join(format!("{proc}.jsonl")));
    crate::out(timeline::render_services(&report, &running).trim_end());
    let satellites = gitoodo_core::logging::mirror::summary(&dir, since);
    let block = gitoodo_core::logging::mirror::render_summary(&satellites, until, 8);
    if !block.is_empty() {
        crate::out(block.trim_end());
    }
    // How the services are registered: login item (macOS 13+), launchd agent, unit, task (#594).
    let mut registered = String::from("\nservice registration");
    for service in gitoodo_core::service_install::Service::ALL
        .into_iter()
        .filter(|s| s.supported_here())
    {
        registered.push_str(&format!(
            "\n  {}: {}",
            service.arg(),
            gitoodo_core::service_install::describe(service)
        ));
    }
    crate::out(&registered);
    let (files, bytes) = transcript::usage(&dir);
    crate::out(&format!(
        "\nworker transcripts\n  {files} files, {:.1} MiB in {} (part of the log folder budget)",
        bytes as f64 / (1024.0 * 1024.0),
        transcript::dir(&dir).display()
    ));
    match gitoodo_core::paths::state_dir() {
        Ok(state) => crate::out(
            format!(
                "{}{}",
                render_cleanup(&HygieneStatus::load(&state)),
                render_room(&gitoodo_core::hygiene::storage::StorageStatus::load(&state))
            )
            .trim_end(),
        ),
        Err(e) => crate::out(&format!("\ncleanup\n  state folder: {e}")),
    }
    ExitCode::SUCCESS
}

fn reason_text(why: Why) -> &'static str {
    match why {
        Why::InUse => "in use",
        Why::Merged => "merged",
        Why::IssueClosed => "issue closed",
        Why::Abandoned => "abandoned",
        Why::Missing => "folder missing",
        Why::Orphan => "folder without git link",
        Why::Unsaved => "unsaved work",
    }
}

fn leftover_line(item: &Leftover) -> String {
    let place = match (&item.repo, item.number) {
        (Some(repo), Some(n)) => format!("{repo}#{n}"),
        _ => item.path.clone().unwrap_or_else(|| item.checkout.clone()),
    };
    let mut line = format!("  {}  {place}", item.host);
    if let Some(branch) = &item.branch {
        line.push_str("  ");
        line.push_str(branch);
    }
    line.push_str("  ");
    line.push_str(reason_text(item.reason));
    let mut facts = Vec::new();
    if item.commits > 0 {
        facts.push(format!("{} commits not pushed or merged", item.commits));
    }
    if item.dirty {
        facts.push("uncommitted files".to_owned());
    }
    if !facts.is_empty() {
        line.push_str(": ");
        line.push_str(&facts.join(", "));
    }
    redact::clean_field(&line)
}

fn gib(bytes: u64) -> String {
    format!("{:.1} GiB", bytes as f64 / (1024.0 * 1024.0 * 1024.0))
}

/// The builds' room in `diagnose` (#1809), worded like the status line under "Für dich frei
/// halten": how much Gitoodo may still build here and which repositories wait for how much.
fn render_room(status: &gitoodo_core::hygiene::storage::StorageStatus) -> String {
    use std::fmt::Write as _;
    let Some(b) = &status.budget else {
        return String::new();
    };
    let mut out = String::new();
    if let Some(room) = b.room {
        let _ = writeln!(
            out,
            "  builds: Gitoodo may use up to {} more, {} stay free for you",
            gib(room),
            gib(b.keep_free)
        );
    }
    if b.bytes > 0 {
        let _ = writeln!(
            out,
            "  build cap from the file (dispatch.build_budget_gb): {} of {} used",
            gib(b.used),
            gib(b.bytes)
        );
    }
    for held in &b.held {
        let _ = writeln!(
            out,
            "  new workers of {} wait: their build needs about {}, {} are missing",
            redact::clean_field(&held.repo),
            gib(held.need),
            gib(held.short)
        );
    }
    out
}

/// The "cleanup" section of `diagnose` (#771): the dispatcher's last hygiene round.
fn render_cleanup(status: &HygieneStatus) -> String {
    use std::fmt::Write as _;
    let mut out = String::from("\ncleanup\n");
    let checked = || run::rfc3339_ms(status.checked_at.saturating_mul(1000));
    if status.checked_at == 0 {
        out.push_str("  not checked yet (the dispatcher has not run a cleanup round)\n");
    } else if status.leftovers.is_empty() {
        let _ = writeln!(out, "  clean (checked {})", checked());
    } else {
        let n = status.leftovers.len();
        let noun = if n == 1 { "leftover" } else { "leftovers" };
        let _ = writeln!(out, "  {n} {noun} (checked {})", checked());
        for item in &status.leftovers {
            let _ = writeln!(out, "{}", leftover_line(item));
        }
    }
    if status.removed > 0 || status.remote_deleted > 0 {
        let _ = writeln!(
            out,
            "  last round removed {} worktrees or branches, {} remote branches",
            status.removed, status.remote_deleted
        );
    }
    if let Some(disk) = status.disk {
        let _ = writeln!(
            out,
            "  disk: {} free of {}, {} stay free for you{}",
            gib(disk.free_bytes),
            gib(disk.total_bytes),
            gib(disk.min_free_bytes),
            if disk.low {
                ": new workers wait until there is more"
            } else {
                ""
            }
        );
    }
    for error in &status.errors {
        let _ = writeln!(out, "  error: {}", redact::clean_field(error));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn trace_and_diagnose_arguments() {
        let run = parse_trace(&["r-7k2m9q4xzt"]).unwrap();
        assert_eq!(run.query, timeline::Query::Run("r-7k2m9q4xzt".into()));
        assert!(run.remote);
        assert!(!run.output);
        assert!(parse_trace(&["r-7k2m9q4xzt", "--output"]).unwrap().output);
        let issue = parse_trace(&["o/r#42", "--local"]).unwrap();
        assert_eq!(issue.query, timeline::Query::Issue("o/r#42".into()));
        assert!(!issue.remote);
        assert!(parse_trace(&[]).is_err());
        assert!(parse_trace(&["o/r"]).is_err());
        assert!(parse_trace(&["o/r#1", "o/r#2"]).is_err());
        assert_eq!(parse_diagnose(&[]).unwrap().hours, 24);
        assert_eq!(parse_diagnose(&["--hours", "6"]).unwrap().hours, 6);
        assert!(parse_diagnose(&["--hours", "0"]).is_err());
        assert!(parse_diagnose(&["--json"]).is_err());
    }

    fn leftover(host: &str, number: Option<u64>, commits: u32, dirty: bool) -> Leftover {
        Leftover {
            id: "/w/app/12".into(),
            host: host.into(),
            issue: None,
            repo: number.map(|_| "acme/app".into()),
            number,
            branch: Some("gitoodo/12-login".into()),
            path: Some("/w/app/12".into()),
            checkout: "/r/acme/app".into(),
            reason: Why::Unsaved,
            commits,
            dirty,
            since: 0,
            can_backup: true,
            bytes: None,
            unsaved_files: None,
            blocked: None,
        }
    }

    #[test]
    fn cleanup_section_names_each_leftover() {
        assert!(render_cleanup(&HygieneStatus::default()).contains("not checked yet"));
        let mut storage = gitoodo_core::hygiene::storage::StorageStatus::default();
        assert_eq!(render_room(&storage), "");
        storage.budget = Some(gitoodo_core::hygiene::storage::BuildBudget {
            keep_free: 15 << 30,
            room: Some(3 << 30),
            held: vec![gitoodo_core::hygiene::storage::HeldRepo {
                repo: "acme/app".into(),
                need: 12 << 30,
                short: 9 << 30,
            }],
            ..Default::default()
        });
        assert_eq!(
            render_room(&storage),
            "  builds: Gitoodo may use up to 3.0 GiB more, 15.0 GiB stay free for you\n\
             \x20 new workers of acme/app wait: their build needs about 12.0 GiB, 9.0 GiB are missing\n"
        );
        let clean = HygieneStatus {
            checked_at: 1_700_000_000,
            ..HygieneStatus::default()
        };
        assert_eq!(
            render_cleanup(&clean),
            "\ncleanup\n  clean (checked 2023-11-14T22:13:20.000Z)\n"
        );
        let two = HygieneStatus {
            checked_at: 1_700_000_000,
            removed: 3,
            leftovers: vec![
                leftover("local", Some(12), 2, true),
                leftover("pc840", None, 0, true),
            ],
            disk: Some(gitoodo_core::hygiene::status::DiskState {
                free_bytes: 2 << 30,
                total_bytes: 100 << 30,
                min_free_bytes: 5 << 30,
                low: true,
            }),
            errors: vec!["git fetch failed: offline".into()],
            ..HygieneStatus::default()
        };
        assert_eq!(
            render_cleanup(&two),
            "\ncleanup\n  2 leftovers (checked 2023-11-14T22:13:20.000Z)\n\
             \x20 local  acme/app#12  gitoodo/12-login  unsaved work: 2 commits not pushed or merged, uncommitted files\n\
             \x20 pc840  /w/app/12  gitoodo/12-login  unsaved work: uncommitted files\n\
             \x20 last round removed 3 worktrees or branches, 0 remote branches\n\
             \x20 disk: 2.0 GiB free of 100.0 GiB, 5.0 GiB stay free for you: new workers wait until there is more\n\
             \x20 error: git fetch failed: offline\n"
        );
    }
}
