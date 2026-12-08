//! Keeps Gitoodo on remote machines at the app's version (#441): check which version a machine
//! has and install or update it there in one step.
//!
//! A machine with this build's system and processor gets a verified copy of this build's CLI
//! ([`crate::satellite_host::install`]). Any other supported machine gets the matching release
//! build, downloaded here (never in the frontend) and checked against its published SHA-256
//! before it is copied and checked again on the machine. Release assets follow one convention:
//! `{base}/v{version}/gitoodo-{target triple}` with `gitoodo-{target triple}.sha256` next to it.
//! macOS builds exist for Apple silicon only; an Intel Mac gets no build (and no download).

use std::path::{Path, PathBuf};
use std::time::Duration;

use serde::Serialize;

use crate::orchestration::dispatch::satellite::{
    Link, PS_SYSTEM, parse_checksum_output, platform_matches, sha256_hex, ssh_exec_args,
};
use crate::remote_machine::RemoteShell;
use crate::satellite_host::{
    HostError, HostErrorKind, HostState, Tools, install, step, upload_verified,
};

/// Where release builds are downloaded from; a fork sets `GITOODO_RELEASE_URL` at build time.
pub const RELEASE_DOWNLOAD: &str = match option_env!("GITOODO_RELEASE_URL") {
    Some(url) => url,
    None => "https://github.com/silvio-l/gitoodo/releases/download",
};

/// Largest release build accepted (a CLI is a few dozen MB).
const MAX_BUILD_BYTES: usize = 256 * 1024 * 1024;
const MAX_CHECKSUM_BYTES: usize = 4 * 1024;
const DOWNLOAD_TIMEOUT: Duration = Duration::from_secs(600);

/// One ssh call: the machine's system (see `satellite_host::remote_system`), the version of the
/// `gitoodo` the satellite would start (the installed copy, else a CLI on PATH) and its build
/// (SHA-256 of the file, see `build_id`).
pub const REMOTE_VERSION_CHECK: &str = concat!(
    crate::satellite_host::remote_system!(),
    "printf 'os=%s\\n' \"$s\"; ",
    crate::orchestration::dispatch::satellite::remote_executable!(),
    "if [ -x \"$g\" ]; then printf 'version=%s\\n' \"$(\"$g\" --version 2>/dev/null | head -n 1)\"; ",
    "printf 'build=%s\\n' \"$( (sha256sum \"$g\" || shasum -a 256 \"$g\") 2>/dev/null | head -n 1)\"; fi"
);

/// The Windows version check (#958): the same lines from PowerShell, for the copy the bridge
/// starts (`~\.local\bin\gitoodo.exe`).
pub const REMOTE_VERSION_CHECK_WINDOWS: &str = "\"os=$s\"; $g=Join-Path $HOME '.local\\bin\\gitoodo.exe'; \
if(Test-Path -LiteralPath $g){$v=& $g --version 2>$null | Select-Object -First 1; \"version=$v\"; \
$h=(Get-FileHash -Algorithm SHA256 -LiteralPath $g).Hash; \"build=$h\"}";

/// The version check command for `shell`.
#[must_use]
pub fn version_check_command(shell: RemoteShell) -> String {
    shell.command(
        REMOTE_VERSION_CHECK,
        &format!("{PS_SYSTEM}{REMOTE_VERSION_CHECK_WINDOWS}"),
    )
}

/// How the machine's Gitoodo compares with this app.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum VersionStatus {
    /// Same version: nothing to do.
    Same,
    /// No `gitoodo` there.
    Missing,
    /// Another version (older or newer), or another build of this version on this build's
    /// system and processor.
    Other,
}

/// Where an install or update would come from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Source {
    /// Same system and processor: a verified copy of this build.
    ThisBuild,
    /// Another supported system or processor: the matching release build.
    Release,
    /// An Intel Mac: Gitoodo for macOS runs on Apple silicon only, nothing is downloaded.
    IntelMac,
    /// No build exists for that system or processor.
    None,
}

/// The result of a version check.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct VersionReport {
    /// This app's version.
    pub local: String,
    /// The machine's version, `None` when Gitoodo is missing there.
    pub remote: Option<String>,
    pub status: VersionStatus,
    /// The same version, but another build of it on this build's system and processor (a
    /// development build that kept the version number): `status` is then `other`.
    pub other_build: bool,
    /// The machine's `uname -sm`, e.g. `Linux x86_64`.
    pub system: String,
    pub source: Source,
    /// The release build's target triple for that machine, when one exists.
    pub triple: Option<&'static str>,
}

/// The release target triple for a `uname -sm` output (pure); `None` when none is published.
#[must_use]
pub fn triple_for(uname: &str) -> Option<&'static str> {
    let mut words = uname.split_whitespace();
    match (words.next()?, words.next()?) {
        ("Darwin", "arm64" | "aarch64") => Some("aarch64-apple-darwin"),
        ("Linux", "x86_64" | "amd64") => Some("x86_64-unknown-linux-gnu"),
        ("Linux", "aarch64" | "arm64") => Some("aarch64-unknown-linux-gnu"),
        ("Windows", "x86_64" | "amd64") => Some("x86_64-pc-windows-msvc"),
        _ => None,
    }
}

/// Whether a `uname -sm` output names an Intel Mac (pure).
#[must_use]
pub fn is_intel_mac(uname: &str) -> bool {
    let mut words = uname.split_whitespace();
    matches!(
        (words.next(), words.next()),
        (Some("Darwin"), Some("x86_64" | "i386"))
    )
}

/// What [`REMOTE_VERSION_CHECK`] printed.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Checked {
    /// `uname -sm`.
    pub system: Option<String>,
    pub version: Option<String>,
    /// SHA-256 of the installed file; `None` when there is none or it could not be hashed.
    pub build: Option<String>,
}

/// Splits the output of [`REMOTE_VERSION_CHECK`] into system, version and build (pure).
#[must_use]
pub fn parse_check(output: &str) -> Checked {
    let mut found = Checked::default();
    for line in output.lines() {
        if let Some(os) = line.strip_prefix("os=") {
            let os = os.trim();
            if !os.is_empty() {
                found.system = Some(os.to_owned());
            }
        } else if let Some(v) = line.strip_prefix("version=") {
            found.version = crate::cli_install::parse_version_line(v);
        } else if let Some(b) = line.strip_prefix("build=") {
            found.build = parse_checksum_output(b);
        }
    }
    found
}

/// This build as a machine is compared with it: its version and, where known, the build it
/// installs on a machine with its system (`build_id::reference`).
#[derive(Debug, Clone, Copy)]
pub struct Local<'a> {
    pub version: &'a str,
    pub build: Option<&'a str>,
    /// `std::env::consts::OS` and `ARCH` of this build.
    pub os: &'a str,
    pub arch: &'a str,
}

/// Compares a machine with this app (pure). On this build's system and processor the build
/// counts too: the same version with another file (or one that could not be hashed) is `other`,
/// because this very binary is what an update copies there. Elsewhere the version decides.
#[must_use]
pub fn report(
    local: &Local<'_>,
    system: &str,
    remote: Option<String>,
    build: Option<&str>,
) -> VersionReport {
    let (os, arch) = (local.os, local.arch);
    let same_platform = platform_matches(os, arch, system);
    let other_build = same_platform
        && remote.as_deref() == Some(local.version)
        && local.build.is_some_and(|want| build != Some(want));
    let status = match remote.as_deref() {
        None => VersionStatus::Missing,
        Some(v) if v == local.version && !other_build => VersionStatus::Same,
        Some(_) => VersionStatus::Other,
    };
    let triple = triple_for(system);
    let source = if same_platform {
        Source::ThisBuild
    } else if is_intel_mac(system) {
        Source::IntelMac
    } else if triple.is_some() {
        Source::Release
    } else {
        Source::None
    };
    VersionReport {
        local: local.version.to_owned(),
        remote,
        status,
        other_build,
        system: system.to_owned(),
        source,
        triple,
    }
}

/// Asks the machine for its system and Gitoodo version.
///
/// # Errors
/// [`HostErrorKind::Unreachable`] when the machine does not answer,
/// [`HostErrorKind::CommandFailed`] when it answers but the check fails there,
/// [`HostErrorKind::ToolMissing`] without `ssh`.
pub async fn check(tools: &Tools, link: &Link) -> Result<VersionReport, HostError> {
    let link = &crate::last_address::reach(&tools.ssh, link).await;
    let out = step(
        &tools.ssh,
        &ssh_exec_args(link, &version_check_command(link.shell)),
        &link.env(),
        HostErrorKind::Unreachable,
    )
    .await?;
    let found = parse_check(&out);
    let system = found.system.ok_or_else(|| {
        HostError::new(
            HostErrorKind::CommandFailed,
            format!("{} did not report its system", link.target),
        )
    })?;
    Ok(report(
        &Local {
            version: crate::version(),
            build: crate::build_id::reference(),
            os: std::env::consts::OS,
            arch: std::env::consts::ARCH,
        },
        &system,
        found.version,
        found.build.as_deref(),
    ))
}

/// URL of the release build of `version` for `triple` below `base` (pure).
#[must_use]
pub fn asset_url(base: &str, version: &str, triple: &str) -> String {
    format!("{}/v{version}/gitoodo-{triple}", base.trim_end_matches('/'))
}

fn no_build(what: &str) -> HostError {
    HostError::new(
        HostErrorKind::NoBuild,
        format!(
            "{what}; build gitoodo {} for that system and copy it to .local/bin in the home folder \
             there (gitoodo.exe on Windows)",
            crate::version()
        ),
    )
}

fn download_failed(message: impl Into<String>) -> HostError {
    HostError::new(HostErrorKind::DownloadFailed, message)
}

/// Fetches `url` with a size cap; 404 is [`HostErrorKind::NoBuild`].
async fn fetch(client: &reqwest::Client, url: &str, cap: usize) -> Result<Vec<u8>, HostError> {
    let mut response = client
        .get(url)
        .send()
        .await
        .map_err(|e| download_failed(format!("cannot download {url}: {e}")))?;
    let status = response.status();
    if status == reqwest::StatusCode::NOT_FOUND {
        return Err(no_build(&format!("no release build at {url}")));
    }
    if !status.is_success() {
        return Err(download_failed(format!("{url} answered {status}")));
    }
    if response
        .content_length()
        .is_some_and(|n| usize::try_from(n).map_or(true, |n| n > cap))
    {
        return Err(download_failed(format!("{url} is larger than expected")));
    }
    let mut body = Vec::new();
    while let Some(chunk) = response
        .chunk()
        .await
        .map_err(|e| download_failed(format!("download of {url} broke off: {e}")))?
    {
        if body.len() + chunk.len() > cap {
            return Err(download_failed(format!("{url} is larger than expected")));
        }
        body.extend_from_slice(&chunk);
    }
    Ok(body)
}

/// Downloads the release build of `version` for `triple` and verifies it against the published
/// SHA-256. Returns the build and its hash.
///
/// # Errors
/// [`HostErrorKind::NoBuild`] when nothing is published there, [`HostErrorKind::DownloadFailed`]
/// for network trouble, [`HostErrorKind::ChecksumMismatch`] when the build does not match.
pub async fn download(
    base: &str,
    version: &str,
    triple: &str,
) -> Result<(Vec<u8>, String), HostError> {
    let client = reqwest::Client::builder()
        .timeout(DOWNLOAD_TIMEOUT)
        .user_agent(format!("Gitoodo/{}", crate::version()))
        .build()
        .map_err(|e| download_failed(e.to_string()))?;
    let url = asset_url(base, version, triple);
    let sums = fetch(&client, &format!("{url}.sha256"), MAX_CHECKSUM_BYTES).await?;
    let want = parse_checksum_output(&String::from_utf8_lossy(&sums))
        .ok_or_else(|| download_failed(format!("{url}.sha256 holds no SHA-256")))?;
    let build = fetch(&client, &url, MAX_BUILD_BYTES).await?;
    let got = sha256_hex(&build);
    if got != want {
        return Err(HostError::new(
            HostErrorKind::ChecksumMismatch,
            format!(
                "{url} does not match its published checksum (expected {want}, got {got}); nothing was installed"
            ),
        ));
    }
    Ok((build, want))
}

/// A downloaded build on disk below Gitoodo's temp root (#771), removed again when dropped (and by
/// the start-up sweep after a crash).
struct TempBuild(PathBuf);

impl TempBuild {
    fn write(triple: &str, bytes: &[u8]) -> Result<Self, HostError> {
        use std::io::Write as _;
        let path = crate::hygiene::temp::file_path(&format!("download-{triple}"), "download")
            .map_err(|e| download_failed(format!("cannot store the download: {e}")))?;
        let mut file = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&path)
            .map_err(|e| download_failed(format!("cannot store the download: {e}")))?;
        let temp = Self(path);
        file.write_all(bytes)
            .map_err(|e| download_failed(format!("cannot store the download: {e}")))?;
        Ok(temp)
    }
}

impl Drop for TempBuild {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

/// Installs or updates Gitoodo on the machine to this app's version: a verified copy of
/// `local_cli` for the same system and processor, else the matching release build below `base`.
/// Returns the machine's state after a handshake (see [`install`]).
///
/// # Errors
/// [`HostErrorKind::NoBuild`] when no build fits the machine, or the failed step.
pub async fn update(
    tools: &Tools,
    link: &Link,
    local_cli: Option<&Path>,
    base: &str,
) -> Result<HostState, HostError> {
    update_with(tools, link, local_cli, base, &|_| {}).await
}

/// [`update`], calling `on_build` when it builds this build's source on the machine (#1465) and as
/// that build goes on, which takes minutes: the settings say so meanwhile.
///
/// # Errors
/// As [`update`]; [`HostErrorKind::NoToolchain`], [`HostErrorKind::BuildFailed`] or
/// [`HostErrorKind::NoSource`] for a machine of another system that needs a build of the source.
pub async fn update_with(
    tools: &Tools,
    link: &Link,
    local_cli: Option<&Path>,
    base: &str,
    on_build: &(dyn Fn(crate::remote_build::BuildProgress) + Send + Sync),
) -> Result<HostState, HostError> {
    let link = &crate::last_address::reach(&tools.ssh, link).await;
    let found = check(tools, link).await?;
    if found.source == Source::ThisBuild
        && let Some(cli) = local_cli
    {
        return install(tools, link, cli).await;
    }
    // Already this version there (a build made on that machine, or an earlier install): nothing
    // to fetch, so a missing release asset never blocks setting it up (#995). A service still
    // running an earlier build takes up the installed one when it is idle. A machine of another
    // system that runs this version from another source state (#1465) gets this build's
    // source built there, or the release when this build has no source here.
    if found.status == VersionStatus::Same && found.source != Source::ThisBuild {
        let state = crate::satellite_host::take_over(tools, link).await;
        let behind = matches!(
            &state,
            HostState::VersionMismatch {
                updating: false,
                ..
            }
        );
        if !behind {
            return Ok(state);
        }
        if let Some(source) = crate::remote_build::Source::of_this_build().await {
            on_build(crate::remote_build::BuildProgress::Building { steps: 0 });
            return crate::remote_build::build_and_install(tools, link, &source, on_build).await;
        }
        let Some(triple) = found.triple else {
            return Err(HostError::new(
                HostErrorKind::NoSource,
                format!(
                    "{} runs another source state of this version, and neither a release nor this build's source is available for it",
                    link.target
                ),
            ));
        };
        let (bytes, hash) = download(base, crate::version(), triple)
            .await
            .map_err(|err| HostError::new(HostErrorKind::NoSource, err.message))?;
        let temp = TempBuild::write(triple, &bytes)?;
        return upload_verified(tools, link, &temp.0, &hash).await;
    }
    if found.source == Source::IntelMac {
        return Err(no_build(&format!(
            "{} is an Intel Mac (`{}`); Gitoodo for macOS runs on Apple silicon only",
            link.target, found.system
        )));
    }
    let Some(triple) = found.triple else {
        return Err(no_build(&format!(
            "{} runs `{}`; Gitoodo publishes builds for macOS on Apple silicon, Linux on x86_64 and arm64 and Windows on x86_64 only",
            link.target, found.system
        )));
    };
    // No release asset for this version and system (a version published without it, or a build
    // not released yet): this build's source is built on the machine instead, as an update of
    // another system is (#1435), so a new machine can be set up all the same.
    let (bytes, hash) = match download(base, crate::version(), triple).await {
        Ok(found) => found,
        Err(err) if err.kind == HostErrorKind::NoBuild => {
            let Some(source) = crate::remote_build::Source::of_this_build().await else {
                return Err(err);
            };
            on_build(crate::remote_build::BuildProgress::Building { steps: 0 });
            return crate::remote_build::build_and_install(tools, link, &source, on_build).await;
        }
        Err(err) => return Err(err),
    };
    let temp = TempBuild::write(triple, &bytes)?;
    upload_verified(tools, link, &temp.0, &hash).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn systems_map_to_release_triples() {
        assert_eq!(triple_for("Darwin arm64"), Some("aarch64-apple-darwin"));
        assert_eq!(triple_for("Darwin x86_64"), None);
        assert_eq!(
            triple_for("Linux x86_64\n"),
            Some("x86_64-unknown-linux-gnu")
        );
        assert_eq!(triple_for("Linux amd64"), Some("x86_64-unknown-linux-gnu"));
        assert_eq!(
            triple_for("Linux aarch64"),
            Some("aarch64-unknown-linux-gnu")
        );
        assert_eq!(triple_for("Linux armv7l"), None);
        // Windows worker machines (#958); no published build for Windows on arm64.
        assert_eq!(triple_for("Windows x86_64"), Some("x86_64-pc-windows-msvc"));
        assert_eq!(triple_for("Windows aarch64"), None);
        assert_eq!(triple_for("FreeBSD amd64"), None);
        assert_eq!(triple_for(""), None);
        assert_eq!(
            asset_url("https://h/dl/", "1.2.3", "aarch64-apple-darwin"),
            "https://h/dl/v1.2.3/gitoodo-aarch64-apple-darwin"
        );
    }

    /// #958: the version check speaks the machine's shell.
    #[test]
    fn version_check_follows_the_shell() {
        assert_eq!(
            version_check_command(RemoteShell::Posix),
            REMOTE_VERSION_CHECK
        );
        let windows = version_check_command(RemoteShell::PowerShell);
        assert!(windows.starts_with("powershell -NoProfile"));
        assert_eq!(windows, version_check_command(RemoteShell::Cmd));
    }

    #[test]
    fn check_output_is_parsed() {
        let hash = "Ab".repeat(32);
        let found = parse_check(&format!(
            "os=Linux x86_64\nversion=gitoodo 1.2.3\nbuild={hash}  /home/x/.local/bin/gitoodo\n"
        ));
        assert_eq!(found.system.as_deref(), Some("Linux x86_64"));
        assert_eq!(found.version.as_deref(), Some("1.2.3"));
        assert_eq!(found.build, Some(hash.to_ascii_lowercase()));
        assert_eq!(
            parse_check("os=Darwin arm64\n"),
            Checked {
                system: Some("Darwin arm64".into()),
                ..Checked::default()
            }
        );
        assert_eq!(
            parse_check("os=Linux x86_64\nversion=\nbuild=\n").version,
            None
        );
        assert_eq!(parse_check("os=Linux x86_64\nbuild=\n").build, None);
        assert_eq!(parse_check("motd\n"), Checked::default());
    }

    fn here(build: Option<&str>) -> Local<'_> {
        Local {
            version: "1.0.0",
            build,
            os: "macos",
            arch: "aarch64",
        }
    }

    #[test]
    fn reports_name_status_and_source() {
        let same = report(&here(None), "Darwin arm64", Some("1.0.0".into()), None);
        assert_eq!(same.status, VersionStatus::Same);
        assert_eq!(same.source, Source::ThisBuild);
        assert!(!same.other_build);

        let other = report(&here(None), "Linux x86_64", Some("0.9.0".into()), None);
        assert_eq!(other.status, VersionStatus::Other);
        assert_eq!(other.source, Source::Release);
        assert_eq!(other.triple, Some("x86_64-unknown-linux-gnu"));

        let intel = report(&here(None), "Darwin x86_64", None, None);
        assert_eq!(intel.source, Source::IntelMac);
        assert_eq!(intel.triple, None);
        assert_eq!(serde_json::to_value(&intel).unwrap()["source"], "intel_mac");

        let linux = Local {
            os: "linux",
            arch: "x86_64",
            ..here(None)
        };
        let missing = report(&linux, "Linux riscv64", None, None);
        assert_eq!(missing.status, VersionStatus::Missing);
        assert_eq!(missing.source, Source::None);

        let wire = serde_json::to_value(&missing).unwrap();
        assert_eq!(wire["status"], "missing");
        assert_eq!(wire["source"], "none");
        assert_eq!(wire["remote"], serde_json::Value::Null);
        assert_eq!(wire["other_build"], false);
    }

    /// The same version string with another file on this build's system is an update (a
    /// development build that kept `0.1.0`); a file that could not be hashed is one too.
    /// Elsewhere the release build of the version is installed, so the version decides.
    #[test]
    fn the_same_version_with_another_build_is_other() {
        let mine = "a".repeat(64);
        let theirs = "b".repeat(64);
        let current = report(
            &here(Some(&mine)),
            "Darwin arm64",
            Some("1.0.0".into()),
            Some(&mine),
        );
        assert_eq!(current.status, VersionStatus::Same);
        assert!(!current.other_build);
        for build in [Some(theirs.as_str()), None] {
            let stale = report(
                &here(Some(&mine)),
                "Darwin arm64",
                Some("1.0.0".into()),
                build,
            );
            assert_eq!(stale.status, VersionStatus::Other, "{build:?}");
            assert!(stale.other_build);
            assert_eq!(stale.source, Source::ThisBuild);
        }
        let elsewhere = report(
            &here(Some(&mine)),
            "Linux x86_64",
            Some("1.0.0".into()),
            Some(&theirs),
        );
        assert_eq!(elsewhere.status, VersionStatus::Same);
        assert!(!elsewhere.other_build);
    }

    #[cfg(unix)]
    mod flows {
        use super::super::*;
        use std::os::unix::fs::PermissionsExt;
        use wiremock::matchers::{method, path};
        use wiremock::{Mock, MockServer, ResponseTemplate};

        /// `uname -sm` of this process's own system and processor.
        fn local_uname() -> String {
            let os = if std::env::consts::OS == "macos" {
                "Darwin"
            } else {
                "Linux"
            };
            let arch = match std::env::consts::ARCH {
                "aarch64" => "arm64",
                other => other,
            };
            format!("{os} {arch}")
        }

        /// A supported system that differs from this process's.
        fn foreign_uname() -> &'static str {
            if std::env::consts::OS == "linux" && std::env::consts::ARCH == "x86_64" {
                "Darwin arm64"
            } else {
                "Linux x86_64"
            }
        }

        fn script(dir: &Path, name: &str, body: &str) -> String {
            let path = dir.join(name);
            std::fs::write(&path, format!("#!/bin/sh\n{body}\n")).unwrap();
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
            path.display().to_string()
        }

        /// Fake `ssh`/`scp`: the "machine" has `uname` and optionally `gitoodo <version>`;
        /// copies and activations leave marker files in `dir`.
        fn fake_tools(dir: &Path, uname: &str, version: Option<&str>, remote_hash: &str) -> Tools {
            fake_tools_built(dir, uname, version, None, remote_hash)
        }

        /// [`fake_tools`] whose installed `gitoodo` reports `build` (its file's hash).
        fn fake_tools_built(
            dir: &Path,
            uname: &str,
            version: Option<&str>,
            build: Option<&str>,
            remote_hash: &str,
        ) -> Tools {
            let d = dir.display();
            let mut version_line = version
                .map(|v| format!("echo 'version=gitoodo {v}'"))
                .unwrap_or_default();
            if let Some(build) = build {
                version_line.push_str(&format!("; echo 'build={build}  .local/bin/gitoodo'"));
            }
            let ssh = script(
                dir,
                "ssh",
                &format!(
                    r#"for last in "$@"; do :; done
case "$last" in
  *"printf 'os="*) echo "os={uname}"; {version_line} ;;
  *"--restart-idle"*) touch "{d}/restarted"; echo "restart=current" ;;
  s=*) echo "{uname}" ;;
  "mkdir -p "*) : ;;
  f=*) echo "{remote_hash}  .local/bin/gitoodo.upload" ;;
  "rm -f "*) touch "{d}/removed" ;;
  chmod*) touch "{d}/activated" ;;
  *) exit 1 ;;
esac"#
                ),
            );
            let scp = script(dir, "scp", &format!("touch \"{d}/copied\""));
            Tools { ssh, scp }
        }

        fn link() -> Link {
            Link::key("me@box")
        }

        /// A base no test may reach: proves a flow needs no network.
        const CLOSED: &str = "http://127.0.0.1:9";

        #[tokio::test]
        async fn check_reports_same_missing_and_other() {
            let dir = tempfile::tempdir().unwrap();
            let me = crate::version();
            let mine = crate::build_id::reference();
            let tools = fake_tools_built(dir.path(), &local_uname(), Some(me), mine, "");
            let found = check(&tools, &link()).await.unwrap();
            assert_eq!(found.status, VersionStatus::Same);
            assert_eq!(found.remote.as_deref(), Some(me));
            assert_eq!(found.source, Source::ThisBuild);

            let tools = fake_tools(dir.path(), foreign_uname(), None, "");
            let found = check(&tools, &link()).await.unwrap();
            assert_eq!(found.status, VersionStatus::Missing);
            assert_eq!(found.source, Source::Release);

            let tools = fake_tools(dir.path(), "Linux riscv64", Some("0.0.1"), "");
            let found = check(&tools, &link()).await.unwrap();
            assert_eq!(found.status, VersionStatus::Other);
            assert_eq!(found.source, Source::None);
        }

        /// The incident: the machine kept an older build that reported the same version. Its
        /// file differs from the build this one installs, so the check offers the update.
        #[tokio::test]
        async fn check_reports_another_build_of_the_same_version() {
            let dir = tempfile::tempdir().unwrap();
            let me = crate::version();
            let mine = crate::build_id::reference().unwrap();
            let tools = fake_tools_built(dir.path(), &local_uname(), Some(me), Some(mine), "");
            let found = check(&tools, &link()).await.unwrap();
            assert_eq!(found.status, VersionStatus::Same);
            assert!(!found.other_build);

            let older = "0".repeat(64);
            let tools = fake_tools_built(dir.path(), &local_uname(), Some(me), Some(&older), "");
            let found = check(&tools, &link()).await.unwrap();
            assert_eq!(found.status, VersionStatus::Other);
            assert!(found.other_build);
            assert_eq!(found.remote.as_deref(), Some(me));

            // On another system the release build of this version is installed: same version
            // is current, whatever its file hash.
            let tools = fake_tools_built(dir.path(), foreign_uname(), Some(me), Some(&older), "");
            let found = check(&tools, &link()).await.unwrap();
            assert_eq!(found.status, VersionStatus::Same);
        }

        #[tokio::test]
        async fn same_system_copies_this_build() {
            let dir = tempfile::tempdir().unwrap();
            let cli = dir.path().join("gitoodo-cli");
            std::fs::write(&cli, b"this build").unwrap();
            let tools = fake_tools(dir.path(), &local_uname(), None, &sha256_hex(b"this build"));
            update(&tools, &link(), Some(&cli), CLOSED).await.unwrap();
            assert!(dir.path().join("activated").exists());
            // The service there takes up the installed build when it is idle.
            assert!(dir.path().join("restarted").exists());
        }

        #[tokio::test]
        async fn unknown_system_explains_without_network() {
            let dir = tempfile::tempdir().unwrap();
            let tools = fake_tools(dir.path(), "Linux riscv64", None, "");
            let err = update(&tools, &link(), None, CLOSED).await.unwrap_err();
            assert_eq!(err.kind, HostErrorKind::NoBuild);
            assert!(err.message.contains("riscv64"));
            assert!(!dir.path().join("copied").exists());
        }

        #[tokio::test]
        async fn intel_mac_gets_no_download() {
            let dir = tempfile::tempdir().unwrap();
            let tools = fake_tools(dir.path(), "Darwin x86_64", None, "");
            let found = check(&tools, &link()).await.unwrap();
            assert_eq!(found.source, Source::IntelMac);
            let err = update(&tools, &link(), None, CLOSED).await.unwrap_err();
            assert_eq!(err.kind, HostErrorKind::NoBuild);
            assert!(err.message.contains("Apple silicon"));
            assert!(!dir.path().join("copied").exists());
        }

        async fn release(server: &MockServer, build: &[u8], published: &str) -> String {
            let uname = foreign_uname();
            let url = asset_url("", crate::version(), triple_for(uname).unwrap());
            Mock::given(method("GET"))
                .and(path(format!("{url}.sha256")))
                .respond_with(
                    ResponseTemplate::new(200).set_body_string(format!("{published}  gitoodo\n")),
                )
                .mount(server)
                .await;
            Mock::given(method("GET"))
                .and(path(url))
                .respond_with(ResponseTemplate::new(200).set_body_bytes(build.to_vec()))
                .mount(server)
                .await;
            uname.to_owned()
        }

        #[tokio::test]
        async fn other_system_gets_the_verified_release_build() {
            let server = MockServer::start().await;
            let build = b"release build";
            let hash = sha256_hex(build);
            let uname = release(&server, build, &hash).await;
            let dir = tempfile::tempdir().unwrap();
            let cli = dir.path().join("gitoodo-cli");
            std::fs::write(&cli, b"this build").unwrap();
            let tools = fake_tools(dir.path(), &uname, Some("0.0.1"), &hash);
            update(&tools, &link(), Some(&cli), &server.uri())
                .await
                .unwrap();
            assert!(dir.path().join("copied").exists());
            assert!(dir.path().join("activated").exists());
        }

        #[tokio::test]
        async fn a_tampered_release_build_is_never_copied() {
            let server = MockServer::start().await;
            let uname = release(&server, b"tampered", &"0".repeat(64)).await;
            let dir = tempfile::tempdir().unwrap();
            let tools = fake_tools(dir.path(), &uname, None, &"0".repeat(64));
            let err = update(&tools, &link(), None, &server.uri())
                .await
                .unwrap_err();
            assert_eq!(err.kind, HostErrorKind::ChecksumMismatch);
            assert!(!dir.path().join("copied").exists());
            assert!(!dir.path().join("activated").exists());
        }

        #[tokio::test]
        async fn a_missing_release_build_is_named() {
            let server = MockServer::start().await;
            Mock::given(method("GET"))
                .respond_with(ResponseTemplate::new(404))
                .mount(&server)
                .await;
            let dir = tempfile::tempdir().unwrap();
            let tools = fake_tools(dir.path(), foreign_uname(), None, "");
            let err = update(&tools, &link(), None, &server.uri())
                .await
                .unwrap_err();
            // Without a release asset this build's source is built on the machine where this
            // build has one (the fake machine has no cargo); without a source it stays no build.
            let expected = if crate::remote_build::Source::of_this_build().await.is_some() {
                HostErrorKind::NoToolchain
            } else {
                HostErrorKind::NoBuild
            };
            assert_eq!(err.kind, expected);
            assert!(!dir.path().join("copied").exists());

            let server = MockServer::start().await;
            Mock::given(method("GET"))
                .respond_with(ResponseTemplate::new(500))
                .mount(&server)
                .await;
            let err = update(&tools, &link(), None, &server.uri())
                .await
                .unwrap_err();
            assert_eq!(err.kind, HostErrorKind::DownloadFailed);
        }
    }
}
