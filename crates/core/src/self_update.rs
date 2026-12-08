//! In-app update of the direct macOS build (#1569): the same steps as `scripts/install.sh`, run by
//! the app itself, so nobody needs a terminal to update.
//!
//! 1. [`fetch_package`] reads the latest release document ([`crate::update::LATEST_RELEASE_API`])
//!    and takes the archive [`ASSET`] and its `.sha256` from that very release (https only).
//! 2. [`stage`] downloads both into a scratch folder, checks the archive against the published
//!    SHA-256 while it is written, unpacks it with `ditto` and checks the app in it:
//!    Developer ID signature of the Gitoodo team with the identifier `de.gitoodo.app` (the
//!    requirement is ours, never read from the app), Gatekeeper's assessment (notarized), and
//!    that its version is the published one and newer than the running one.
//! 3. [`swap`] puts the checked app in place of the running bundle: the old one is renamed aside
//!    in the same folder, the new one copied in, the old one restored when the copy fails.
//!
//! The app then restarts itself; its usual start (`refresh_outdated_services`) restarts the
//! background services on the new bundle exactly as after `install.sh`, and the dispatcher brings
//! the worker machines to the new build by itself (`crate::satellite_update`).
//!
//! Store builds never call into this (`internal-notes`); there is a single update channel, the
//! latest release.

use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use sha2::{Digest as _, Sha256};
use url::Url;

use crate::update::{LATEST_RELEASE_API, is_newer, parse_version};

/// The release asset with the app for macOS (Apple silicon), as `install.sh` loads it.
pub const ASSET: &str = "Gitoodo-macos-arm64.zip";

/// The archive is far smaller; a larger answer is refused before it fills the disk.
const MAX_ARCHIVE_BYTES: u64 = 600 * 1024 * 1024;
/// A `.sha256` file is one line.
const MAX_CHECKSUM_BYTES: usize = 4096;
/// The longest a whole download may take on a slow line.
const DOWNLOAD_TIMEOUT: Duration = Duration::from_secs(30 * 60);
/// The release document and the checksum are small.
const SMALL_TIMEOUT: Duration = Duration::from_secs(30);

/// Why an update did not happen; the window words each kind, the detail goes to the log only.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Refusal {
    /// This copy cannot replace itself (not an app bundle, translocated, folder not writable).
    Location,
    /// No newer release, or the release has no archive for this Mac.
    NoPackage,
    /// No connection or the server broke off.
    Offline,
    /// The download or the release document was unusable.
    Download,
    /// The archive does not match its published SHA-256.
    Checksum,
    /// The archive holds no Gitoodo app.
    Archive,
    /// The app is unsigned, its signature is broken or not the Gitoodo team's.
    Signature,
    /// Gatekeeper refuses the app (not notarized).
    Gatekeeper,
    /// The app's version is not the published one or not newer than the running one.
    Version,
    /// Copying the new app in place failed; the old one stays.
    Install,
}

/// A refused or failed update: the kind for the window, a detail for the log.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UpdateError {
    pub kind: Refusal,
    pub detail: String,
}

impl UpdateError {
    fn new(kind: Refusal, detail: impl Into<String>) -> Self {
        Self {
            kind,
            detail: detail.into(),
        }
    }
}

impl std::fmt::Display for UpdateError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{:?}: {}", self.kind, self.detail)
    }
}

impl std::error::Error for UpdateError {}

/// The archive of one release and where its checksum lies.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Package {
    /// `major.minor.patch` of the release.
    pub version: String,
    pub archive: String,
    pub checksum: String,
}

#[derive(Deserialize)]
struct Release {
    tag_name: String,
    #[serde(default)]
    assets: Vec<Asset>,
}

#[derive(Deserialize)]
struct Asset {
    name: String,
    browser_download_url: String,
}

fn https(url: &str) -> bool {
    Url::parse(url).is_ok_and(|url| url.scheme() == "https")
}

/// The package of a release document when it is newer than `current` and carries [`ASSET`] and
/// its `.sha256`, both over https. `None` otherwise.
#[must_use]
pub fn package(current: &str, body: &[u8]) -> Option<Package> {
    let release = serde_json::from_slice::<Release>(body).ok()?;
    let version = parse_version(&release.tag_name)?;
    if !is_newer(current, &release.tag_name) {
        return None;
    }
    let url_of = |name: &str| {
        release
            .assets
            .iter()
            .find(|asset| asset.name == name)
            .map(|asset| asset.browser_download_url.clone())
            .filter(|url| https(url))
    };
    Some(Package {
        version: format!("{}.{}.{}", version[0], version[1], version[2]),
        archive: url_of(ASSET)?,
        checksum: url_of(&format!("{ASSET}.sha256"))?,
    })
}

/// The redirect policy of the downloads: https only, also after a redirect (GitHub hands the asset
/// over to its download host), as `curl --proto-redir =https` in `install.sh`.
fn https_redirects() -> reqwest::redirect::Policy {
    reqwest::redirect::Policy::custom(|attempt| {
        // A plain-http hop or too many hops end the request; its 3xx answer then counts as failed.
        if attempt.url().scheme() != "https" || attempt.previous().len() > 10 {
            attempt.stop()
        } else {
            attempt.follow()
        }
    })
}

fn client(timeout: Duration) -> Result<reqwest::Client, UpdateError> {
    reqwest::Client::builder()
        .timeout(timeout)
        .connect_timeout(SMALL_TIMEOUT)
        .redirect(https_redirects())
        .user_agent(format!("Gitoodo/{}", crate::version()))
        .build()
        .map_err(|e| UpdateError::new(Refusal::Download, e.to_string()))
}

fn transport(err: &reqwest::Error) -> UpdateError {
    if err.is_connect() || err.is_timeout() {
        UpdateError::new(Refusal::Offline, err.to_string())
    } else {
        UpdateError::new(Refusal::Download, err.to_string())
    }
}

/// Reads the latest release and returns its package for this Mac.
///
/// # Errors
/// [`Refusal::Offline`] without a connection, [`Refusal::Download`] for an unusable answer,
/// [`Refusal::NoPackage`] when nothing newer with an archive is published.
pub async fn fetch_package(current: &str) -> Result<Package, UpdateError> {
    fetch_package_from(LATEST_RELEASE_API, current).await
}

async fn fetch_package_from(api: &str, current: &str) -> Result<Package, UpdateError> {
    let response = client(SMALL_TIMEOUT)?
        .get(api)
        .header("Accept", "application/json")
        .send()
        .await
        .map_err(|e| transport(&e))?;
    if !response.status().is_success() {
        return Err(UpdateError::new(
            Refusal::Download,
            format!("release document answered {}", response.status()),
        ));
    }
    let body = response.bytes().await.map_err(|e| transport(&e))?;
    package(current, &body).ok_or_else(|| {
        UpdateError::new(Refusal::NoPackage, "no newer release with a macOS archive")
    })
}

/// Downloads `url` into `to`, at most `cap` bytes, and returns its SHA-256 (hex).
async fn download_to(
    client: &reqwest::Client,
    url: &str,
    to: &Path,
    cap: u64,
) -> Result<String, UpdateError> {
    let mut response = client.get(url).send().await.map_err(|e| transport(&e))?;
    if !response.status().is_success() {
        return Err(UpdateError::new(
            Refusal::Download,
            format!("archive answered {}", response.status()),
        ));
    }
    if response.content_length().is_some_and(|n| n > cap) {
        return Err(UpdateError::new(
            Refusal::Download,
            "archive larger than expected",
        ));
    }
    let write_err = |e: std::io::Error| UpdateError::new(Refusal::Install, e.to_string());
    let mut file = std::fs::File::create(to).map_err(write_err)?;
    let mut hasher = Sha256::new();
    let mut written: u64 = 0;
    while let Some(chunk) = response.chunk().await.map_err(|e| transport(&e))? {
        written += chunk.len() as u64;
        if written > cap {
            return Err(UpdateError::new(
                Refusal::Download,
                "archive larger than expected",
            ));
        }
        hasher.update(&chunk);
        file.write_all(&chunk).map_err(write_err)?;
    }
    file.sync_all().map_err(write_err)?;
    Ok(hex(&hasher.finalize()))
}

fn hex(bytes: &[u8]) -> String {
    use std::fmt::Write as _;
    bytes.iter().fold(String::new(), |mut out, b| {
        let _ = write!(out, "{b:02x}");
        out
    })
}

async fn fetch_small(client: &reqwest::Client, url: &str) -> Result<String, UpdateError> {
    let mut response = client.get(url).send().await.map_err(|e| transport(&e))?;
    if !response.status().is_success() {
        return Err(UpdateError::new(
            Refusal::Download,
            format!("checksum answered {}", response.status()),
        ));
    }
    let mut body = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(|e| transport(&e))? {
        if body.len() + chunk.len() > MAX_CHECKSUM_BYTES {
            return Err(UpdateError::new(
                Refusal::Download,
                "checksum larger than expected",
            ));
        }
        body.extend_from_slice(&chunk);
    }
    Ok(String::from_utf8_lossy(&body).into_owned())
}

/// The SHA-256 a `.sha256` file names (`shasum -a 256` output: hash, blanks, file name).
#[must_use]
pub fn published_checksum(text: &str) -> Option<String> {
    crate::orchestration::dispatch::satellite::parse_checksum_output(text)
}

/// What an update must find in the app before it is installed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Trust {
    /// A code requirement `codesign` checks the app's signature against.
    pub requirement: String,
    /// Gatekeeper must accept the app (notarized).
    pub gatekeeper: bool,
}

impl Trust {
    /// Releases: Developer ID of the Gitoodo team, identifier `de.gitoodo.app`, notarized.
    #[must_use]
    pub fn release() -> Self {
        Self {
            requirement: format!(
                "anchor apple generic and identifier \"{}\" and certificate leaf[subject.OU] = \"{}\"",
                crate::paths::IDENTIFIER,
                crate::paths::APPLE_TEAM_ID
            ),
            gatekeeper: true,
        }
    }
}

/// A checked app in a scratch folder, removed with it when dropped.
pub struct Staged {
    _scratch: crate::hygiene::temp::Scratch,
    pub app: PathBuf,
    pub version: String,
}

impl std::fmt::Debug for Staged {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Staged")
            .field("app", &self.app)
            .field("version", &self.version)
            .finish()
    }
}

/// Downloads the package, checks it like `install.sh` does and keeps the unpacked app ready for
/// [`swap`]. Nothing outside the scratch folder changes.
///
/// # Errors
/// Any [`Refusal`] but [`Refusal::Location`]; a refused package is removed again.
pub async fn stage(package: &Package, current: &str, trust: &Trust) -> Result<Staged, UpdateError> {
    let scratch = crate::hygiene::temp::scratch("self-update")
        .map_err(|e| UpdateError::new(Refusal::Install, e.to_string()))?;
    let small = client(SMALL_TIMEOUT)?;
    let want = published_checksum(&fetch_small(&small, &package.checksum).await?)
        .ok_or_else(|| UpdateError::new(Refusal::Download, "the .sha256 holds no SHA-256"))?;
    let archive = scratch.path().join(ASSET);
    let got = download_to(
        &client(DOWNLOAD_TIMEOUT)?,
        &package.archive,
        &archive,
        MAX_ARCHIVE_BYTES,
    )
    .await?;
    let app = check_archive(
        &archive,
        &want,
        &got,
        scratch.path(),
        &package.version,
        current,
        trust,
    )?;
    Ok(Staged {
        _scratch: scratch,
        app,
        version: package.version.clone(),
    })
}

/// The checks of a downloaded archive: checksum, unpacking, signature, Gatekeeper, version.
/// Returns the unpacked app.
///
/// # Errors
/// The first check that fails.
pub fn check_archive(
    archive: &Path,
    want: &str,
    got: &str,
    scratch: &Path,
    version: &str,
    current: &str,
    trust: &Trust,
) -> Result<PathBuf, UpdateError> {
    if want.is_empty() || !want.eq_ignore_ascii_case(got) {
        return Err(UpdateError::new(
            Refusal::Checksum,
            format!("expected {want}, got {got}"),
        ));
    }
    let unpacked = scratch.join("unpacked");
    std::fs::create_dir_all(&unpacked)
        .map_err(|e| UpdateError::new(Refusal::Install, e.to_string()))?;
    run(
        Command::new("/usr/bin/ditto")
            .arg("-x")
            .arg("-k")
            .arg(archive)
            .arg(&unpacked),
        Refusal::Archive,
    )?;
    let app = unpacked.join("Gitoodo.app");
    if !app.join("Contents/Info.plist").is_file() {
        return Err(UpdateError::new(
            Refusal::Archive,
            "no Gitoodo.app in the archive",
        ));
    }
    check_app(&app, version, current, trust)?;
    Ok(app)
}

/// Signature, Gatekeeper and version of an unpacked app.
///
/// # Errors
/// [`Refusal::Signature`], [`Refusal::Gatekeeper`] or [`Refusal::Version`].
pub fn check_app(
    app: &Path,
    version: &str,
    current: &str,
    trust: &Trust,
) -> Result<(), UpdateError> {
    run(
        Command::new("/usr/bin/codesign")
            .args(["--verify", "--deep", "--strict"])
            .arg(app),
        Refusal::Signature,
    )?;
    // The requirement is checked against the signature, not read from the app's own designated
    // requirement, which the app's signer chooses.
    run(
        Command::new("/usr/bin/codesign")
            .args(["--verify", "--deep", "--strict"])
            .arg(format!("-R={}", trust.requirement))
            .arg(app),
        Refusal::Signature,
    )?;
    if trust.gatekeeper {
        run(
            Command::new("/usr/sbin/spctl")
                .args(["--assess", "--type", "execute"])
                .arg(app),
            Refusal::Gatekeeper,
        )?;
    }
    let found = bundle_version(app)
        .ok_or_else(|| UpdateError::new(Refusal::Version, "the app names no version"))?;
    if parse_version(&found) != parse_version(version) || !is_newer(current, &found) {
        return Err(UpdateError::new(
            Refusal::Version,
            format!("the app is {found}, expected {version} newer than {current}"),
        ));
    }
    Ok(())
}

/// `CFBundleShortVersionString` of an app bundle.
#[must_use]
pub fn bundle_version(app: &Path) -> Option<String> {
    let out = Command::new("/usr/bin/plutil")
        .args(["-extract", "CFBundleShortVersionString", "raw", "-o", "-"])
        .arg(app.join("Contents/Info.plist"))
        .output()
        .ok()?;
    let text = String::from_utf8(out.stdout).ok()?;
    let text = text.trim();
    (out.status.success() && !text.is_empty()).then(|| text.to_owned())
}

fn run(command: &mut Command, kind: Refusal) -> Result<(), UpdateError> {
    let out = command
        .output()
        .map_err(|e| UpdateError::new(kind, e.to_string()))?;
    if out.status.success() {
        Ok(())
    } else {
        let err = String::from_utf8_lossy(&out.stderr);
        Err(UpdateError::new(
            kind,
            err.trim().chars().take(400).collect::<String>(),
        ))
    }
}

/// The app bundle the running program belongs to, when it may replace itself there: a bundle
/// named `*.app` (`…/Gitoodo.app/Contents/MacOS/gitoodo-app`), not run from a translocated or
/// read-only place (a disk image, an unmoved download), in a folder this user can write.
///
/// # Errors
/// [`Refusal::Location`] with the reason.
pub fn target_of(exe: &Path) -> Result<PathBuf, UpdateError> {
    let refuse = |why: &str| Err(UpdateError::new(Refusal::Location, why.to_owned()));
    let Some(bundle) = exe.ancestors().nth(3) else {
        return refuse("not inside an app bundle");
    };
    let named_app = bundle.extension().is_some_and(|e| e == "app");
    let in_macos = exe.parent().is_some_and(|p| p.ends_with("Contents/MacOS"));
    if !named_app || !in_macos {
        return refuse("not inside an app bundle");
    }
    let text = bundle.to_string_lossy();
    if text.contains("/AppTranslocation/") || text.starts_with("/Volumes/") {
        return refuse("runs from a translocated or mounted copy");
    }
    let Some(folder) = bundle.parent() else {
        return refuse("no folder around the app");
    };
    if !writable(folder) {
        return refuse("the app folder is not writable");
    }
    Ok(bundle.to_path_buf())
}

fn writable(folder: &Path) -> bool {
    tempfile::Builder::new()
        .prefix(".gitoodo-write-check-")
        .tempfile_in(folder)
        .is_ok()
}

/// Puts `new` in place of `target`: the old bundle goes aside in the same folder (a rename), the
/// new one is copied in with `ditto`; when the copy fails, the old one comes back. The running
/// program keeps its open files, so it can restart afterwards.
///
/// # Errors
/// [`Refusal::Install`]; the old app is then in place again.
pub fn swap(new: &Path, target: &Path) -> Result<(), UpdateError> {
    let fail = |e: String| UpdateError::new(Refusal::Install, e);
    let folder = target
        .parent()
        .ok_or_else(|| fail("no folder around the app".into()))?;
    let name = target
        .file_name()
        .ok_or_else(|| fail("no app name".into()))?
        .to_string_lossy()
        .into_owned();
    let aside = folder.join(format!(".{name}.previous-{}", std::process::id()));
    if aside.exists() {
        std::fs::remove_dir_all(&aside).map_err(|e| fail(e.to_string()))?;
    }
    let had_old = target.exists();
    if had_old {
        std::fs::rename(target, &aside)
            .map_err(|e| fail(format!("cannot move the app aside: {e}")))?;
    }
    let copied = run(
        Command::new("/usr/bin/ditto").arg(new).arg(target),
        Refusal::Install,
    );
    if let Err(err) = copied {
        let _ = std::fs::remove_dir_all(target);
        if had_old {
            let _ = std::fs::rename(&aside, target);
        }
        return Err(err);
    }
    // A copied archive could carry the quarantine flag; the download itself sets none.
    let _ = Command::new("/usr/bin/xattr")
        .args(["-dr", "com.apple.quarantine"])
        .arg(target)
        .output();
    if had_old {
        let _ = std::fs::remove_dir_all(&aside);
    }
    Ok(())
}

/// Brings `install.json` (written by `install.sh` for `uninstall.sh`) to the new version, when
/// there is one; nothing else in it changes.
pub fn record_version(state_dir: &Path, version: &str) {
    let path = state_dir.join("install.json");
    let Ok(text) = std::fs::read_to_string(&path) else {
        return;
    };
    let Ok(serde_json::Value::Object(mut map)) = serde_json::from_str(&text) else {
        return;
    };
    map.insert(
        "version".into(),
        serde_json::Value::String(version.to_owned()),
    );
    if let Ok(out) = serde_json::to_string(&map) {
        let _ = std::fs::write(&path, format!("{out}\n"));
    }
}

#[cfg(test)]
mod tests;
