//! Embeds the source state of this build (#1465): the full Git commit (`GITOODO_BUILD_COMMIT`)
//! and the Git folder it came from (`GITOODO_BUILD_GIT_DIR`, the common folder, so it outlives a
//! worktree). A worker machine on another system reports its commit in the handshake, and the
//! main host builds that machine from a source archive of its own commit when they differ
//! (`satellite_update::source`).
//!
//! `GITOODO_COMMIT` overrides the commit (a build from a source archive, which has no Git
//! metadata: the main host sets it for the build on a worker machine); a `-dirty` suffix is
//! dropped. Without either, both values are empty.

use std::path::Path;
use std::process::Command;

fn git(args: &[&str]) -> Option<String> {
    let out = Command::new("git").args(args).output().ok()?;
    out.status
        .success()
        .then(|| String::from_utf8_lossy(&out.stdout).trim().to_owned())
        .filter(|s| !s.is_empty())
}

/// A full commit hash, or nothing: only lower-case hex digits pass.
fn hash(value: &str) -> Option<String> {
    let value = value.trim();
    let value = value
        .strip_suffix("-dirty")
        .unwrap_or(value)
        .to_ascii_lowercase();
    (value.len() >= 7 && value.len() <= 64 && value.bytes().all(|b| b.is_ascii_hexdigit()))
        .then_some(value)
}

fn main() {
    println!("cargo:rerun-if-env-changed=GITOODO_COMMIT");
    let forced = std::env::var("GITOODO_COMMIT").ok().and_then(|v| hash(&v));
    let commit = forced
        .clone()
        .or_else(|| git(&["rev-parse", "HEAD"]).and_then(|h| hash(&h)));
    // Reruns when HEAD or a ref moves (a commit, a checkout), not on every source change.
    if forced.is_none() {
        for (flag, file) in [
            ("--git-dir", "HEAD"),
            ("--git-common-dir", "refs"),
            ("--git-common-dir", "packed-refs"),
        ] {
            if let Some(dir) = git(&["rev-parse", flag]) {
                println!(
                    "cargo:rerun-if-changed={}",
                    Path::new(&dir).join(file).display()
                );
            }
        }
    }
    let git_dir = forced
        .is_none()
        .then(|| git(&["rev-parse", "--path-format=absolute", "--git-common-dir"]))
        .flatten()
        .unwrap_or_default();
    println!(
        "cargo:rustc-env=GITOODO_BUILD_COMMIT={}",
        commit.unwrap_or_default()
    );
    println!("cargo:rustc-env=GITOODO_BUILD_GIT_DIR={git_dir}");
}
