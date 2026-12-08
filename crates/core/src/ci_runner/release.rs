//! The runner programs Gitoodo installs: one pinned version per forge, where its build for a
//! system is published, and where the forge publishes that build's SHA-256.
//!
//! Bumping a version: change the constant below to a newer release of the same program, check
//! that the asset and checksum addresses still follow the patterns of [`asset`] (open them in a
//! browser), run `cargo test -p gitoodo-core ci_runner` and note the bump in the changelog. A
//! machine that has another version installs the pinned one at its next "Set up" (the runner's
//! registration stays).
//!
//! | Runner                | Published for                     | Checksum source                                  |
//! |-----------------------|-----------------------------------|--------------------------------------------------|
//! | Forgejo Runner        | Linux and Windows x64, arm64      | Linux: `<asset>.sha256`; Windows: release digest              |
//! | Gitea Runner          | Linux, macOS, Windows; x64, arm64 | `<asset>.sha256` next to the binary              |
//! | GitHub Actions Runner | Linux, macOS, Windows; x64, arm64 | the release notes (`<!-- BEGIN SHA <platform> -->`) |
//! | GitLab Runner         | Linux, macOS, Windows; x64, arm64 | `release.sha256` of the version                  |
//!
//! The checksum is fetched here, in the core, and must be found: without one nothing is installed.
//! The machine downloads the program from the official address itself and compares the SHA-256
//! of what it got with the published one before it puts it in place.

use std::time::Duration;

use serde::Serialize;

use super::{CiRunnerError, ErrorKind, Platform, RunnerKind};

/// Forgejo Runner, <https://code.forgejo.org/forgejo/runner/releases>.
pub const FORGEJO_VERSION: &str = "13.3.0";
/// Gitea Runner (formerly act_runner), <https://gitea.com/gitea/runner/releases>.
pub const GITEA_VERSION: &str = "6.1.0";
/// GitHub Actions Runner, <https://github.com/actions/runner/releases>. The runner updates
/// itself later, as GitHub requires.
pub const GITHUB_VERSION: &str = "2.338.2";
/// GitLab Runner, <https://gitlab.com/gitlab-org/gitlab-runner/-/releases>.
pub const GITLAB_VERSION: &str = "19.6.2";

const MAX_CHECKSUM_BYTES: usize = 2 * 1024 * 1024;
const CHECKSUM_TIMEOUT: Duration = Duration::from_secs(30);

/// The pinned version of `kind`.
#[must_use]
pub const fn pinned(kind: RunnerKind) -> &'static str {
    match kind {
        RunnerKind::Forgejo => FORGEJO_VERSION,
        RunnerKind::Gitea => GITEA_VERSION,
        RunnerKind::Github => GITHUB_VERSION,
        RunnerKind::Gitlab => GITLAB_VERSION,
    }
}

/// How the download becomes the program.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Archive {
    /// The download is the program itself.
    Binary,
    /// A `.tar.gz` with the program's folder (GitHub on Linux and macOS).
    TarGz,
    /// A `.zip` with the program's folder (GitHub on Windows).
    Zip,
}

/// Where the published SHA-256 of an asset is read from.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ChecksumSource {
    /// A file with `<hex>  <name>`.
    File { url: String },
    /// The GitHub release's notes, between `<!-- BEGIN SHA <key> -->` and `<!-- END SHA <key> -->`
    /// (read through the release API at `url`).
    ReleaseNotes { url: String, key: String },
    /// The named asset's SHA-256 digest in the GitHub release API.
    AssetDigest { url: String, name: String },
    /// A list of `<hex>\t<path>` lines; the line of `path`.
    List { url: String, path: String },
}

impl ChecksumSource {
    /// The address the checksum is read from.
    #[must_use]
    pub fn url(&self) -> &str {
        match self {
            Self::AssetDigest { url, .. }
            | Self::File { url }
            | Self::ReleaseNotes { url, .. }
            | Self::List { url, .. } => url,
        }
    }
}

/// One program build for one system.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Asset {
    pub version: String,
    /// The official download address.
    pub url: String,
    /// The release page people can look at.
    pub release_page: String,
    pub archive: Archive,
    pub checksum: ChecksumSource,
}

/// The build of `kind` at `version` for `platform` (pure); `None` when the program is not
/// published for that system.
#[must_use]
pub fn asset(kind: RunnerKind, version: &str, platform: Platform) -> Option<Asset> {
    use super::{Arch, Os};
    let v = version;
    let go_arch = match platform.arch {
        Arch::X64 => "amd64",
        Arch::Arm64 => "arm64",
    };
    match kind {
        RunnerKind::Forgejo => {
            if platform.os == Os::Windows {
                // The Windows distributor linked by https://forgejo.org/faq/.
                let repo = "Crown0815/Forgejo-runner-windows-builder";
                let name = format!("forgejo-runner-windows-{go_arch}.exe");
                return Some(Asset {
                    version: v.to_owned(),
                    url: format!("https://github.com/{repo}/releases/download/v{v}/{name}"),
                    release_page: format!("https://github.com/{repo}/releases/tag/v{v}"),
                    archive: Archive::Binary,
                    checksum: ChecksumSource::AssetDigest {
                        url: format!("https://api.github.com/repos/{repo}/releases/tags/v{v}"),
                        name,
                    },
                });
            }
            if platform.os != Os::Linux {
                return None;
            }
            let base = format!("https://code.forgejo.org/forgejo/runner/releases/download/v{v}");
            let url = format!("{base}/forgejo-runner-{v}-linux-{go_arch}");
            Some(Asset {
                version: v.to_owned(),
                checksum: ChecksumSource::File {
                    url: format!("{url}.sha256"),
                },
                url,
                release_page: format!("https://code.forgejo.org/forgejo/runner/releases/tag/v{v}"),
                archive: Archive::Binary,
            })
        }
        RunnerKind::Gitea => {
            let os = platform.os.go_name();
            let exe = if platform.os == Os::Windows {
                ".exe"
            } else {
                ""
            };
            let url = format!(
                "https://dl.gitea.com/gitea-runner/{v}/gitea-runner-{v}-{os}-{go_arch}{exe}"
            );
            Some(Asset {
                version: v.to_owned(),
                checksum: ChecksumSource::File {
                    url: format!("{url}.sha256"),
                },
                url,
                release_page: format!("https://gitea.com/gitea/runner/releases/tag/v{v}"),
                archive: Archive::Binary,
            })
        }
        RunnerKind::Github => {
            let os = match platform.os {
                Os::Linux => "linux",
                Os::Macos => "osx",
                Os::Windows => "win",
            };
            let arch = match platform.arch {
                Arch::X64 => "x64",
                Arch::Arm64 => "arm64",
            };
            let key = format!("{os}-{arch}");
            let (ext, archive) = if platform.os == Os::Windows {
                ("zip", Archive::Zip)
            } else {
                ("tar.gz", Archive::TarGz)
            };
            Some(Asset {
                version: v.to_owned(),
                url: format!(
                    "https://github.com/actions/runner/releases/download/v{v}/actions-runner-{key}-{v}.{ext}"
                ),
                release_page: format!("https://github.com/actions/runner/releases/tag/v{v}"),
                archive,
                checksum: ChecksumSource::ReleaseNotes {
                    url: format!("https://api.github.com/repos/actions/runner/releases/tags/v{v}"),
                    key,
                },
            })
        }
        RunnerKind::Gitlab => {
            let os = platform.os.go_name();
            let exe = if platform.os == Os::Windows {
                ".exe"
            } else {
                ""
            };
            let base = format!("https://gitlab-runner-downloads.s3.amazonaws.com/v{v}");
            let path = format!("binaries/gitlab-runner-{os}-{go_arch}{exe}");
            Some(Asset {
                version: v.to_owned(),
                url: format!("{base}/{path}"),
                release_page: format!(
                    "https://gitlab.com/gitlab-org/gitlab-runner/-/releases/v{v}"
                ),
                archive: Archive::Binary,
                checksum: ChecksumSource::List {
                    url: format!("{base}/release.sha256"),
                    path,
                },
            })
        }
    }
}

fn hex64(word: &str) -> Option<String> {
    let word = word.trim().to_ascii_lowercase();
    (word.len() == 64 && word.bytes().all(|b| b.is_ascii_hexdigit())).then_some(word)
}

/// The SHA-256 the source's text publishes for the asset (pure); `None` when it holds none.
#[must_use]
pub fn parse_checksum(source: &ChecksumSource, text: &str) -> Option<String> {
    match source {
        ChecksumSource::File { .. } => hex64(text.split_whitespace().next()?),
        ChecksumSource::ReleaseNotes { key, .. } => {
            let body: serde_json::Value = serde_json::from_str(text).ok()?;
            let body = body["body"].as_str()?;
            let begin = format!("<!-- BEGIN SHA {key} -->");
            let start = body.find(&begin)? + begin.len();
            let end = body[start..].find("<!-- END SHA")?;
            hex64(&body[start..start + end])
        }
        ChecksumSource::AssetDigest { name, .. } => {
            let release: serde_json::Value = serde_json::from_str(text).ok()?;
            let asset = release["assets"]
                .as_array()?
                .iter()
                .find(|a| a["name"].as_str() == Some(name))?;
            hex64(asset["digest"].as_str()?.strip_prefix("sha256:")?)
        }
        ChecksumSource::List { path, .. } => text.lines().find_map(|line| {
            let mut words = line.split_whitespace();
            let hash = words.next()?;
            let name = words.next()?;
            (name.trim_start_matches("./") == path).then(|| hex64(hash))?
        }),
    }
}

/// Reads the published SHA-256 of `asset` from its official source. Fails closed: no checksum,
/// no install.
///
/// # Errors
/// [`ErrorKind::ChecksumMissing`] when the source cannot be read or names no checksum.
pub async fn published_checksum(asset: &Asset) -> Result<String, CiRunnerError> {
    let url = asset.checksum.url();
    let missing = |why: String| {
        CiRunnerError::new(
            ErrorKind::ChecksumMissing,
            format!(
                "no published checksum for {} ({why}); nothing is installed",
                asset.url
            ),
        )
    };
    let client = reqwest::Client::builder()
        .timeout(CHECKSUM_TIMEOUT)
        .user_agent(format!("Gitoodo/{}", crate::version()))
        .build()
        .map_err(|e| missing(e.to_string()))?;
    let mut request = client.get(url);
    if matches!(asset.checksum, ChecksumSource::ReleaseNotes { .. }) {
        request = request.header("Accept", "application/vnd.github+json");
    }
    let mut response = request
        .send()
        .await
        .map_err(|e| missing(format!("{url}: {e}")))?;
    if !response.status().is_success() {
        return Err(missing(format!("{url} answered {}", response.status())));
    }
    let mut body = Vec::new();
    while let Some(chunk) = response
        .chunk()
        .await
        .map_err(|e| missing(format!("{url}: {e}")))?
    {
        if body.len() + chunk.len() > MAX_CHECKSUM_BYTES {
            return Err(missing(format!("{url} is larger than expected")));
        }
        body.extend_from_slice(&chunk);
    }
    parse_checksum(&asset.checksum, &String::from_utf8_lossy(&body))
        .ok_or_else(|| missing(format!("{url} names none for this build")))
}

#[cfg(test)]
mod tests {
    use super::super::{Arch, Os};
    use super::*;

    fn p(os: Os, arch: Arch) -> Platform {
        Platform { os, arch }
    }

    #[test]
    fn every_runner_has_its_official_address() {
        let linux = p(Os::Linux, Arch::X64);
        let forgejo = asset(RunnerKind::Forgejo, "13.3.0", linux).unwrap();
        assert_eq!(
            forgejo.url,
            "https://code.forgejo.org/forgejo/runner/releases/download/v13.3.0/forgejo-runner-13.3.0-linux-amd64"
        );
        assert_eq!(
            forgejo.checksum,
            ChecksumSource::File {
                url: format!("{}.sha256", forgejo.url)
            }
        );
        // Forgejo publishes its runner for Linux only.
        assert!(asset(RunnerKind::Forgejo, "13.3.0", p(Os::Macos, Arch::Arm64)).is_none());
        for (arch, suffix) in [(Arch::X64, "amd64"), (Arch::Arm64, "arm64")] {
            let win = asset(RunnerKind::Forgejo, "13.3.0", p(Os::Windows, arch)).unwrap();
            let name = format!("forgejo-runner-windows-{suffix}.exe");
            assert!(win.url.ends_with(&format!("/v13.3.0/{name}")));
            let hash = "a".repeat(64);
            let digest = |name: &str, digest: &str| {
                serde_json::json!({"assets":[{"name": name, "digest":digest}]}).to_string()
            };
            assert_eq!(
                parse_checksum(&win.checksum, &digest(&name, &format!("sha256:{hash}"))),
                Some(hash.clone())
            );
            assert_eq!(
                parse_checksum(
                    &win.checksum,
                    &digest("other.exe", &format!("sha256:{hash}"))
                ),
                None
            );
            assert_eq!(
                parse_checksum(&win.checksum, &digest(&name, "sha256:bad")),
                None
            );
        }
        assert_eq!(
            asset(RunnerKind::Gitea, "6.1.0", p(Os::Windows, Arch::X64))
                .unwrap()
                .url,
            "https://dl.gitea.com/gitea-runner/6.1.0/gitea-runner-6.1.0-windows-amd64.exe"
        );
        let github = asset(RunnerKind::Github, "2.338.2", p(Os::Macos, Arch::Arm64)).unwrap();
        assert_eq!(
            github.url,
            "https://github.com/actions/runner/releases/download/v2.338.2/actions-runner-osx-arm64-2.338.2.tar.gz"
        );
        assert_eq!(github.archive, Archive::TarGz);
        assert_eq!(
            asset(RunnerKind::Github, "2.338.2", p(Os::Windows, Arch::X64))
                .unwrap()
                .archive,
            Archive::Zip
        );
        let gitlab = asset(RunnerKind::Gitlab, "19.6.2", p(Os::Linux, Arch::Arm64)).unwrap();
        assert_eq!(
            gitlab.url,
            "https://gitlab-runner-downloads.s3.amazonaws.com/v19.6.2/binaries/gitlab-runner-linux-arm64"
        );
        assert_eq!(
            gitlab.checksum,
            ChecksumSource::List {
                url: "https://gitlab-runner-downloads.s3.amazonaws.com/v19.6.2/release.sha256"
                    .into(),
                path: "binaries/gitlab-runner-linux-arm64".into()
            }
        );
    }

    #[test]
    fn checksums_are_read_from_each_format() {
        let a = "a".repeat(64);
        let b = "b".repeat(64);
        let file = ChecksumSource::File { url: String::new() };
        assert_eq!(
            parse_checksum(&file, &format!("{a}  forgejo-runner-13.3.0-linux-amd64")),
            Some(a.clone())
        );
        assert_eq!(parse_checksum(&file, "<html>not found</html>"), None);
        assert_eq!(parse_checksum(&file, ""), None);

        let notes = ChecksumSource::ReleaseNotes {
            url: String::new(),
            key: "linux-x64".into(),
        };
        let body = serde_json::json!({"body": format!(
            "- notes\n<!-- BEGIN SHA linux-arm64 -->{b}<!-- END SHA linux-arm64 -->\n<!-- BEGIN SHA linux-x64 -->{a}<!-- END SHA linux-x64 -->"
        )});
        assert_eq!(parse_checksum(&notes, &body.to_string()), Some(a.clone()));
        let none = serde_json::json!({"body": "no checksums here"});
        assert_eq!(parse_checksum(&notes, &none.to_string()), None);

        let list = ChecksumSource::List {
            url: String::new(),
            path: "binaries/gitlab-runner-linux-amd64".into(),
        };
        let text = format!(
            "{b}\tbinaries/gitlab-runner-linux-amd64-fips\n{a}\tbinaries/gitlab-runner-linux-amd64\n"
        );
        assert_eq!(parse_checksum(&list, &text), Some(a));
        assert_eq!(parse_checksum(&list, &format!("{b}\tdeb/x.deb")), None);
    }

    #[tokio::test]
    async fn without_a_published_checksum_nothing_is_installed() {
        use wiremock::matchers::method;
        use wiremock::{Mock, MockServer, ResponseTemplate};
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .respond_with(ResponseTemplate::new(404))
            .mount(&server)
            .await;
        let asset = Asset {
            version: "1".into(),
            url: format!("{}/runner", server.uri()),
            release_page: String::new(),
            archive: Archive::Binary,
            checksum: ChecksumSource::File {
                url: format!("{}/runner.sha256", server.uri()),
            },
        };
        let err = published_checksum(&asset).await.unwrap_err();
        assert_eq!(err.kind, ErrorKind::ChecksumMissing);

        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .respond_with(ResponseTemplate::new(200).set_body_string("garbage"))
            .mount(&server)
            .await;
        let asset = Asset {
            checksum: ChecksumSource::File {
                url: format!("{}/runner.sha256", server.uri()),
            },
            ..asset
        };
        let err = published_checksum(&asset).await.unwrap_err();
        assert_eq!(err.kind, ErrorKind::ChecksumMissing);
        assert!(err.message.contains("names none"), "{}", err.message);
    }
}
