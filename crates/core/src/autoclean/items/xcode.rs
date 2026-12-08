//! Xcode (macOS only): B4 build output in `DerivedData`, B5 unavailable simulators. `xcrun` and
//! `xcodebuild` are only called once `xcode-select -p` succeeded (G1: they could otherwise open
//! an install dialog).

use super::{estimate, mac_only, rested, subdirs};
use crate::autoclean::system::{Cmd, Owner};
use crate::autoclean::{Context, Item, Reason, Step};
use std::path::{Path, PathBuf};
use std::time::Duration;

const XCODE_OWNERS: [Owner; 8] = [
    Owner::exe("Xcode"),
    Owner::exe("xcodebuild"),
    Owner::exe("XCBBuildService"),
    Owner::exe("SourceKitService"),
    Owner::exe("sourcekit-lsp"),
    Owner::exe("xctest"),
    Owner::exe("Simulator"),
    Owner::exe("swift-frontend"),
];

/// The folders of a `DerivedData` entry that rebuild by themselves; `SourcePackages` and
/// symbols stay.
const REBUILT: [&str; 4] = ["Build", "Index.noindex", "Logs", "XCBuildData"];

/// Whether the developer tools are set up (`xcode-select -p`).
fn developer_dir(ctx: &Context<'_>) -> Result<(), String> {
    let cmd = Cmd::new(
        Path::new("/usr/bin/xcode-select"),
        &["-p"],
        &ctx.home,
        Duration::from_secs(5),
    );
    if ctx.sys.run(&cmd).ok().is_some_and(|p| !p.trim().is_empty()) {
        Ok(())
    } else {
        Err("tool-not-installed".into())
    }
}

/// The `DerivedData` folder: Xcode's setting, else the default.
fn derived_root(ctx: &Context<'_>) -> PathBuf {
    let read = Cmd::new(
        Path::new("/usr/bin/defaults"),
        &["read", "com.apple.dt.Xcode", "IDECustomDerivedDataLocation"],
        &ctx.home,
        Duration::from_secs(5),
    );
    ctx.sys
        .run(&read)
        .ok()
        .map(|p| PathBuf::from(p.trim()))
        .filter(|p| p.is_absolute())
        .unwrap_or_else(|| ctx.home.join("Library/Developer/Xcode/DerivedData"))
}

/// B4: `Build`, `Index.noindex`, `Logs`, `XCBuildData` of entries untouched for 7 days (1 while
/// the disk runs low), while no Xcode tool runs.
pub fn derived(ctx: &Context<'_>, reason: Reason) -> Result<Vec<Step>, String> {
    let days = reason.rest_days(7);
    mac_only()?;
    let root = derived_root(ctx);
    if !root.is_dir() {
        return Ok(Vec::new());
    }
    crate::autoclean::guard::valid_root(&root, &ctx.home)?;
    let mut steps = Vec::new();
    for entry in subdirs(&root) {
        if !entry.join("info.plist").is_file() {
            continue;
        }
        if !rested(&entry, days, ctx) {
            steps.push(Step::keep(Item::XcodeDerived, entry, "used-recently"));
            continue;
        }
        for name in REBUILT {
            let dir = entry.join(name);
            if std::fs::symlink_metadata(&dir).is_ok_and(|m| m.is_dir()) {
                let bytes = estimate(&dir, ctx);
                steps.push(
                    Step::remove(Item::XcodeDerived, dir, root.clone(), bytes)
                        .owned_by(&XCODE_OWNERS),
                );
            }
        }
    }
    Ok(steps)
}

/// B5: `xcrun simctl delete unavailable`, once Xcode finished its first launch, no simulator
/// tool runs and every unavailable device is shut down.
pub fn simulators(ctx: &Context<'_>) -> Result<Vec<Step>, String> {
    mac_only()?;
    developer_dir(ctx)?;
    let first = Cmd::new(
        Path::new("/usr/bin/xcodebuild"),
        &["-checkFirstLaunchStatus"],
        &ctx.home,
        Duration::from_secs(20),
    );
    if ctx.sys.run(&first).ok().is_none() {
        return Err("xcode-first-launch-pending".into());
    }
    let xcrun = Path::new("/usr/bin/xcrun");
    let list = Cmd::new(
        xcrun,
        &["simctl", "list", "devices", "unavailable", "-j"],
        &ctx.home,
        Duration::from_secs(30),
    );
    let out = ctx.sys.run(&list);
    let text = out.ok().ok_or("simulator-list-failed")?;
    let devices = unavailable(text).ok_or("simulator-list-unreadable")?;
    if devices.is_empty() {
        return Ok(Vec::new());
    }
    if devices.iter().any(|(_, booted)| *booted) {
        return Err("simulator-booted".into());
    }
    let base = ctx.home.join("Library/Developer/CoreSimulator/Devices");
    let folders: Vec<PathBuf> = devices
        .iter()
        .map(|(udid, _)| base.join(udid))
        .filter(|p| p.is_dir())
        .collect();
    let bytes = folders.iter().map(|f| estimate(f, ctx)).sum();
    let cmd = Cmd::new(
        xcrun,
        &["simctl", "delete", "unavailable"],
        &ctx.home,
        Duration::from_secs(10 * 60),
    );
    let mut step = Step::tool(Item::Simulators, base, cmd, folders.clone()).owned_by(&[
        Owner::exe("Xcode"),
        Owner::exe("Simulator"),
        Owner::exe("xcodebuild"),
    ]);
    step.quiet = folders;
    step.estimate = Some(bytes);
    Ok(vec![step])
}

/// `(udid, booted)` of every unavailable device in `simctl list devices unavailable -j`.
fn unavailable(json: &str) -> Option<Vec<(String, bool)>> {
    let value: serde_json::Value = serde_json::from_str(json).ok()?;
    let runtimes = value.get("devices")?.as_object()?;
    let mut out = Vec::new();
    for devices in runtimes.values() {
        for d in devices.as_array()? {
            let udid = d.get("udid")?.as_str()?;
            if !udid.chars().all(|c| c.is_ascii_hexdigit() || c == '-') || udid.is_empty() {
                return None;
            }
            let booted = d.get("state").and_then(|s| s.as_str()) != Some("Shutdown");
            out.push((udid.to_owned(), booted));
        }
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unavailable_devices_are_read() {
        let json = r#"{"devices":{"com.apple.CoreSimulator.SimRuntime.iOS-16-0":[{"udid":"AB-12","state":"Shutdown"},{"udid":"CD-34","state":"Booted"}]}}"#;
        assert_eq!(
            unavailable(json).unwrap(),
            vec![("AB-12".into(), false), ("CD-34".into(), true)]
        );
        assert_eq!(
            unavailable(r#"{"devices":{"x":[{"udid":"../x","state":"Shutdown"}]}}"#),
            None
        );
    }
}
