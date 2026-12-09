//! Idle service memory budgets in an empty home (spec 14, #769).
//!
//! On macOS, `ps -o rss` measures the resident set, including clean pages touched in the
//! binary and system libraries. Linux debug builds have a different resident code footprint,
//! so the test logs RSS there and checks private memory. The private limit on both platforms
//! catches growth in buffers, caches and threads: physical footprint on macOS (Activity
//! Monitor's "Memory"), `RssAnon` on Linux.
//!
//! The services run in an empty home with a minimal `PATH`, so an installed Claude Code or Codex,
//! a Claude login in the keychain or the network never change the result (#769: an installed
//! Claude login made the idle satellite load its TLS stack and grow by 8 MB).

#![cfg(unix)]
#![expect(clippy::unwrap_used, reason = "test helper, a panic is the failure")]
#![expect(
    clippy::print_stderr,
    reason = "the measured values belong in the CI log"
)]

use std::process::{Command, Stdio};
use std::time::Duration;

const MIB: u64 = 1024;
/// Spec 14's release RSS limits are 30 MiB for classifier and dispatcher, 15 MiB for satellite.
const RSS_BUDGET_KB: u64 = 30 * MIB;
/// The debug classifier sat at its release limit: 29.8 MiB on 2026-11-27, 29.9 MiB (30 592 KB of
/// 30 720) on 2026-11-30, all of the rise clean debug code pages while its footprint stayed at
/// 5.5 MiB. Under a loaded parallel test run it crossed the line now and then. Debug builds get
/// the same code-page headroom as the dispatcher; private memory keeps catching real growth.
const CLASSIFIER_RSS_BUDGET_KB: u64 = if cfg!(debug_assertions) {
    36 * MIB
} else {
    RSS_BUDGET_KB
};
/// macOS arm64, dev 57e348435, 2026-11-27: three idle runs per service and build.
/// The 146.8 MiB workspace debug binary had 24.6 MiB of clean resident `__TEXT` in the
/// dispatcher and 15.5 MiB in the satellite (`vmmap -resident`). The release CLI touched
/// only 5.2 and 2.9 MiB of its own `__TEXT`, respectively. Allow headroom for debug code pages.
///
/// Service    | Debug RSS / footprint (MiB) | Release RSS / footprint (MiB)
/// -----------|-----------------------------|------------------------------
/// Classifier | 29.8 / 5.4–5.5              | 14.8 / 4.5
/// Dispatcher | 37.7–37.8 / 6.9–7.0         | 16.2–16.3 / 4.9–5.0
/// Satellite  | 26.4 / 4.8                  | 13.0 / 4.0
///
/// Measured at [`SETTLE`] since 0.1.1 (macOS arm64, 2026-12-09): the idle debug dispatcher has
/// finished its start by then at 42–43 MiB resident and 8 MiB footprint, without any process
/// watch as with it; at two seconds it had been at 23 / 5 MiB, before that work.
const DISPATCHER_RSS_BUDGET_KB: u64 = if cfg!(debug_assertions) {
    48 * MIB
} else {
    RSS_BUDGET_KB
};
/// The debug satellite reached 28 736 KB of 28 672 on 2026-11-30 (#2621) with its footprint
/// unchanged: debug code pages again; private memory keeps catching real growth.
/// At [`SETTLE`] (2026-12-09) the debug satellite sat at 31.2 MiB with a footprint of 5.7 MiB.
const SATELLITE_RSS_BUDGET_KB: u64 = if cfg!(debug_assertions) {
    36 * MIB
} else {
    15 * MIB
};
/// Private memory limits apply to both build profiles.
const PRIVATE_BUDGET_KB: u64 = 12 * MIB;
const SATELLITE_PRIVATE_BUDGET_KB: u64 = 8 * MIB;

/// When an idle service is measured.
const SETTLE: Duration = Duration::from_secs(6);

#[test]
fn idle_classifier_stays_under_the_memory_budget() {
    assert_idle_under_budget("classifier", CLASSIFIER_RSS_BUDGET_KB, PRIVATE_BUDGET_KB);
}

#[test]
fn idle_dispatcher_stays_under_the_memory_budget() {
    assert_idle_under_budget("dispatcher", DISPATCHER_RSS_BUDGET_KB, PRIVATE_BUDGET_KB);
}

#[test]
fn idle_satellite_stays_under_the_memory_budget() {
    assert_idle_under_budget(
        "satellite",
        SATELLITE_RSS_BUDGET_KB,
        SATELLITE_PRIVATE_BUDGET_KB,
    );
}

fn assert_idle_under_budget(command: &str, rss_budget_kb: u64, private_budget_kb: u64) {
    let config = tempfile::tempdir().unwrap();
    let state = tempfile::tempdir().unwrap();
    let home = tempfile::tempdir().unwrap();
    let mut child = Command::new(env!("CARGO_BIN_EXE_gitoodo"))
        .arg(command)
        .env_clear()
        .env("HOME", home.path())
        .env("GITOODO_TEST_FAKE_KEYCHAIN", "1")
        .env("PATH", "/usr/bin:/bin")
        .env("GITOODO_CONFIG_DIR", config.path())
        .env("GITOODO_STATE_DIR", state.path())
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    // Idle means after the first minute's work began: the services start their first process
    // watch at once (#2996, #2997), and reading every process of the machine in the service
    // itself once left an idle dispatcher at 18 MB instead of 5 (0.1.1); measuring at two
    // seconds caught it only when the look happened to be quick.
    std::thread::sleep(SETTLE);
    let pid = child.id();
    let alive = child.try_wait().unwrap().is_none();
    let rss = alive.then(|| rss_kb(pid));
    let private = alive.then(|| private_kb(pid));
    let _ = child.kill();
    child.wait().unwrap();
    assert!(alive, "{command} exited early");
    let (rss, private) = (rss.unwrap(), private.unwrap());
    eprintln!("{command}: resident {rss} KB, private {private} KB");
    assert!(
        !cfg!(target_os = "macos") || rss < rss_budget_kb,
        "{command}: resident {rss} KB exceeds {rss_budget_kb} KB"
    );
    assert!(
        private < private_budget_kb,
        "{command}: private memory {private} KB exceeds {private_budget_kb} KB"
    );
}

fn rss_kb(pid: u32) -> u64 {
    let out = Command::new("ps")
        .args(["-o", "rss=", "-p", &pid.to_string()])
        .output()
        .unwrap();
    String::from_utf8_lossy(&out.stdout).trim().parse().unwrap()
}

/// `RssAnon` from `/proc/<pid>/status`.
#[cfg(target_os = "linux")]
fn private_kb(pid: u32) -> u64 {
    let status = std::fs::read_to_string(format!("/proc/{pid}/status")).unwrap();
    status
        .lines()
        .find_map(|line| line.strip_prefix("RssAnon:"))
        .and_then(|rest| rest.trim().trim_end_matches("kB").trim().parse().ok())
        .unwrap()
}

/// Physical footprint from `footprint -p <pid>` ("Footprint: 4337 KB").
#[cfg(target_os = "macos")]
fn private_kb(pid: u32) -> u64 {
    let out = Command::new("/usr/bin/footprint")
        .args(["-p", &pid.to_string()])
        .output()
        .unwrap();
    parse_footprint(&String::from_utf8_lossy(&out.stdout)).unwrap()
}

#[cfg(not(any(target_os = "linux", target_os = "macos")))]
fn private_kb(_pid: u32) -> u64 {
    0
}

fn parse_footprint(text: &str) -> Option<u64> {
    let rest = text.split("Footprint:").nth(1)?;
    let mut words = rest.split_whitespace();
    let value: f64 = words.next()?.parse().ok()?;
    let factor = match words.next()? {
        "B" => 1.0 / 1024.0,
        "KB" => 1.0,
        "MB" => 1024.0,
        "GB" => 1024.0 * 1024.0,
        _ => return None,
    };
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "a positive size in KB"
    )]
    Some((value * factor).round() as u64)
}

#[test]
fn footprint_output_is_read_in_kilobytes() {
    let header = "gitoodo [70498]: 64-bit    Footprint: 4337 KB (16384 bytes per page)";
    assert_eq!(parse_footprint(header), Some(4337));
    assert_eq!(
        parse_footprint("x: 64-bit    Footprint: 12.5 MB (16384"),
        Some(12_800)
    );
    assert_eq!(parse_footprint("no numbers"), None);
}
