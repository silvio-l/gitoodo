use super::*;

fn release(tag: &str, assets: &[(&str, &str)]) -> Vec<u8> {
    let assets: Vec<_> = assets
        .iter()
        .map(|(name, url)| serde_json::json!({"name": name, "browser_download_url": url}))
        .collect();
    serde_json::to_vec(&serde_json::json!({
        "tag_name": tag,
        "html_url": "https://example.org/r",
        "assets": assets,
    }))
    .unwrap()
}

const ZIP: &str = "https://dl.example.org/Gitoodo-macos-arm64.zip";
const SUM: &str = "https://dl.example.org/Gitoodo-macos-arm64.zip.sha256";

#[test]
fn a_newer_release_with_the_archive_is_a_package() {
    let body = release(
        "v0.9.0",
        &[
            (
                "Gitoodo-0.9.0-macos-arm64.dmg",
                "https://dl.example.org/x.dmg",
            ),
            (ASSET, ZIP),
            ("Gitoodo-macos-arm64.zip.sha256", SUM),
        ],
    );
    assert_eq!(
        package("0.8.1", &body),
        Some(Package {
            version: "0.9.0".into(),
            archive: ZIP.into(),
            checksum: SUM.into(),
        })
    );
}

#[test]
fn no_package_without_something_newer_complete_and_https() {
    let full = [(ASSET, ZIP), ("Gitoodo-macos-arm64.zip.sha256", SUM)];
    assert_eq!(package("0.9.0", &release("v0.9.0", &full)), None);
    assert_eq!(package("1.0.0", &release("v0.9.0", &full)), None);
    assert_eq!(package("0.1.0", &release("v0.9.0", &full[..1])), None);
    let http = [
        (ASSET, "http://dl.example.org/a.zip"),
        ("Gitoodo-macos-arm64.zip.sha256", SUM),
    ];
    assert_eq!(package("0.1.0", &release("v0.9.0", &http)), None);
    assert_eq!(package("0.1.0", b"<html>"), None);
    // A document without assets (the update check's minimal answer) has no package.
    assert_eq!(
        package(
            "0.1.0",
            br#"{"tag_name":"v0.9.0","html_url":"https://e.org"}"#
        ),
        None
    );
}

#[test]
fn the_published_checksum_is_the_first_word() {
    let hash = "a".repeat(64);
    assert_eq!(
        published_checksum(&format!("{hash}  Gitoodo-macos-arm64.zip\n")),
        Some(hash)
    );
    assert_eq!(published_checksum("not a hash"), None);
    assert_eq!(published_checksum(""), None);
}

#[test]
fn the_release_trust_names_team_identifier_and_gatekeeper() {
    let trust = Trust::release();
    assert!(trust.gatekeeper);
    assert!(trust.requirement.contains("identifier \"de.gitoodo.app\""));
    assert!(
        trust
            .requirement
            .contains("leaf[subject.OU] = \"Q7V3X27S2U\"")
    );
    assert!(trust.requirement.starts_with("anchor apple generic"));
}

fn bundle_in(root: &Path, name: &str) -> PathBuf {
    let exe = root.join(name).join("Contents/MacOS/gitoodo-app");
    std::fs::create_dir_all(exe.parent().unwrap()).unwrap();
    std::fs::write(&exe, "").unwrap();
    exe
}

#[test]
fn only_a_writable_bundle_may_replace_itself() {
    let dir = tempfile::tempdir().unwrap();
    let exe = bundle_in(dir.path(), "Gitoodo.app");
    assert_eq!(target_of(&exe).unwrap(), dir.path().join("Gitoodo.app"));
    // A plain binary (development run, `cargo run`) is no bundle.
    let plain = dir.path().join("target/debug/gitoodo-app");
    assert_eq!(target_of(&plain).unwrap_err().kind, Refusal::Location);
    let other = dir.path().join("Gitoodo/Contents/MacOS/gitoodo-app");
    assert_eq!(target_of(&other).unwrap_err().kind, Refusal::Location);
    let moved = Path::new(
        "/private/var/folders/x/AppTranslocation/ABC/d/Gitoodo.app/Contents/MacOS/gitoodo-app",
    );
    assert_eq!(target_of(moved).unwrap_err().kind, Refusal::Location);
    let image = Path::new("/Volumes/Gitoodo/Gitoodo.app/Contents/MacOS/gitoodo-app");
    assert_eq!(target_of(image).unwrap_err().kind, Refusal::Location);
}

#[cfg(unix)]
#[test]
fn a_read_only_folder_is_refused() {
    use std::os::unix::fs::PermissionsExt as _;
    let dir = tempfile::tempdir().unwrap();
    let exe = bundle_in(dir.path(), "Gitoodo.app");
    std::fs::set_permissions(dir.path(), std::fs::Permissions::from_mode(0o555)).unwrap();
    let got = target_of(&exe);
    std::fs::set_permissions(dir.path(), std::fs::Permissions::from_mode(0o755)).unwrap();
    // Root writes anyway; the refusal is what an ordinary user gets.
    if !nix_root() {
        assert_eq!(got.unwrap_err().kind, Refusal::Location);
    }
}

#[cfg(unix)]
fn nix_root() -> bool {
    std::env::var("USER").is_ok_and(|u| u == "root")
}

#[test]
fn install_json_gets_the_new_version_and_keeps_the_rest() {
    let dir = tempfile::tempdir().unwrap();
    record_version(dir.path(), "0.9.0");
    assert!(!dir.path().join("install.json").exists(), "never made up");
    std::fs::write(
        dir.path().join("install.json"),
        r#"{"app":"/Applications/Gitoodo.app","link":"/u/.local/bin/gitoodo","version":"0.8.0"}"#,
    )
    .unwrap();
    record_version(dir.path(), "0.9.0");
    let back: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(dir.path().join("install.json")).unwrap())
            .unwrap();
    assert_eq!(back["version"], "0.9.0");
    assert_eq!(back["app"], "/Applications/Gitoodo.app");
    assert_eq!(back["link"], "/u/.local/bin/gitoodo");
}

/// The checks with the system's own tools, on app bundles made and signed ad hoc here.
#[cfg(target_os = "macos")]
mod mac {
    use super::*;

    fn info_plist(version: &str) -> String {
        format!(
            r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
<key>CFBundleIdentifier</key><string>de.gitoodo.app</string>
<key>CFBundleExecutable</key><string>gitoodo-app</string>
<key>CFBundleName</key><string>Gitoodo</string>
<key>CFBundlePackageType</key><string>APPL</string>
<key>CFBundleShortVersionString</key><string>{version}</string>
</dict></plist>
"#
        )
    }

    /// `<root>/Gitoodo.app` with a script as its program; `sign` signs it ad hoc.
    fn make_app(root: &Path, version: &str, sign: bool) -> PathBuf {
        use std::os::unix::fs::PermissionsExt as _;
        let app = root.join("Gitoodo.app");
        let macos = app.join("Contents/MacOS");
        std::fs::create_dir_all(&macos).unwrap();
        std::fs::create_dir_all(app.join("Contents/Resources")).unwrap();
        std::fs::write(app.join("Contents/Info.plist"), info_plist(version)).unwrap();
        std::fs::write(app.join("Contents/Resources/data.txt"), "resources").unwrap();
        let exe = macos.join("gitoodo-app");
        std::fs::write(&exe, "#!/bin/sh\nexit 0\n").unwrap();
        std::fs::set_permissions(&exe, std::fs::Permissions::from_mode(0o755)).unwrap();
        if sign {
            let out = Command::new("/usr/bin/codesign")
                .args(["-s", "-", "-f", "-i", "de.gitoodo.app"])
                .arg(&app)
                .output()
                .unwrap();
            assert!(
                out.status.success(),
                "{}",
                String::from_utf8_lossy(&out.stderr)
            );
        }
        app
    }

    /// Zips `<root>/Gitoodo.app` as the release does (`ditto -c -k --keepParent`).
    fn zip(app: &Path, to: &Path) -> String {
        let out = Command::new("/usr/bin/ditto")
            .args(["-c", "-k", "--keepParent"])
            .arg(app)
            .arg(to)
            .output()
            .unwrap();
        assert!(out.status.success());
        hex(&Sha256::digest(std::fs::read(to).unwrap()))
    }

    /// Trust that an ad-hoc signature satisfies: the identifier, without the team and Gatekeeper.
    fn ad_hoc() -> Trust {
        Trust {
            requirement: "identifier \"de.gitoodo.app\"".into(),
            gatekeeper: false,
        }
    }

    fn check(archive: &Path, want: &str, got: &str, trust: &Trust) -> Result<PathBuf, UpdateError> {
        let scratch = archive.parent().unwrap().join("scratch");
        let _ = std::fs::remove_dir_all(&scratch);
        std::fs::create_dir_all(&scratch).unwrap();
        check_archive(archive, want, got, &scratch, "0.9.0", "0.8.0", trust)
    }

    #[test]
    fn a_signed_app_of_the_published_version_passes() {
        let dir = tempfile::tempdir().unwrap();
        let app = make_app(&dir.path().join("src"), "0.9.0", true);
        let archive = dir.path().join(ASSET);
        let sum = zip(&app, &archive);
        let got = check(&archive, &sum, &sum, &ad_hoc()).unwrap();
        assert_eq!(bundle_version(&got).as_deref(), Some("0.9.0"));
    }

    #[test]
    fn an_archive_that_does_not_match_its_checksum_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let app = make_app(&dir.path().join("src"), "0.9.0", true);
        let archive = dir.path().join(ASSET);
        let sum = zip(&app, &archive);
        let err = check(&archive, &"0".repeat(64), &sum, &ad_hoc()).unwrap_err();
        assert_eq!(err.kind, Refusal::Checksum);
        assert!(
            !dir.path().join("scratch/unpacked").exists(),
            "nothing unpacked"
        );
    }

    #[test]
    fn an_unsigned_app_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let app = make_app(&dir.path().join("src"), "0.9.0", false);
        let archive = dir.path().join(ASSET);
        let sum = zip(&app, &archive);
        assert_eq!(
            check(&archive, &sum, &sum, &ad_hoc()).unwrap_err().kind,
            Refusal::Signature
        );
    }

    #[test]
    fn an_app_changed_after_signing_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let app = make_app(&dir.path().join("src"), "0.9.0", true);
        std::fs::write(app.join("Contents/Resources/data.txt"), "manipulated").unwrap();
        let archive = dir.path().join(ASSET);
        // The checksum is published for the manipulated archive: only the signature can tell.
        let sum = zip(&app, &archive);
        assert_eq!(
            check(&archive, &sum, &sum, &ad_hoc()).unwrap_err().kind,
            Refusal::Signature
        );
    }

    #[test]
    fn a_signature_that_is_not_the_gitoodo_teams_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let app = make_app(&dir.path().join("src"), "0.9.0", true);
        let archive = dir.path().join(ASSET);
        let sum = zip(&app, &archive);
        assert_eq!(
            check(&archive, &sum, &sum, &Trust::release())
                .unwrap_err()
                .kind,
            Refusal::Signature
        );
    }

    #[test]
    fn an_older_or_other_version_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let app = make_app(&dir.path().join("src"), "0.7.0", true);
        let archive = dir.path().join(ASSET);
        let sum = zip(&app, &archive);
        assert_eq!(
            check(&archive, &sum, &sum, &ad_hoc()).unwrap_err().kind,
            Refusal::Version
        );
    }

    #[test]
    fn an_archive_without_the_app_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let other = dir.path().join("src/Other.app");
        std::fs::create_dir_all(&other).unwrap();
        let archive = dir.path().join(ASSET);
        let sum = zip(&other, &archive);
        assert_eq!(
            check(&archive, &sum, &sum, &ad_hoc()).unwrap_err().kind,
            Refusal::Archive
        );
    }

    #[test]
    fn swap_replaces_the_bundle_and_restores_it_when_the_copy_fails() {
        let dir = tempfile::tempdir().unwrap();
        let installed = dir.path().join("Applications");
        std::fs::create_dir_all(&installed).unwrap();
        let old = make_app(&installed, "0.8.0", false);
        let new = make_app(&dir.path().join("new"), "0.9.0", true);
        swap(&new, &old).unwrap();
        assert_eq!(bundle_version(&old).as_deref(), Some("0.9.0"));
        let left: Vec<_> = std::fs::read_dir(&installed)
            .unwrap()
            .flatten()
            .map(|e| e.file_name())
            .collect();
        assert_eq!(
            left,
            vec![std::ffi::OsString::from("Gitoodo.app")],
            "nothing left aside"
        );
        // The copied app keeps its signature.
        run(
            Command::new("/usr/bin/codesign")
                .args(["--verify", "--deep", "--strict"])
                .arg(&old),
            Refusal::Signature,
        )
        .unwrap();

        let err = swap(&dir.path().join("missing/Gitoodo.app"), &old).unwrap_err();
        assert_eq!(err.kind, Refusal::Install);
        assert_eq!(
            bundle_version(&old).as_deref(),
            Some("0.9.0"),
            "the old app is back"
        );
    }

    /// The whole path over the network: a manipulated download never reaches the app folder.
    #[tokio::test]
    async fn stage_downloads_checks_and_refuses_a_manipulated_archive() {
        use wiremock::matchers::{method, path};
        use wiremock::{Mock, MockServer, ResponseTemplate};
        let dir = tempfile::tempdir().unwrap();
        let app = make_app(&dir.path().join("src"), "0.9.0", true);
        let archive = dir.path().join(ASSET);
        let sum = zip(&app, &archive);
        let bytes = std::fs::read(&archive).unwrap();
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/good.zip"))
            .respond_with(ResponseTemplate::new(200).set_body_bytes(bytes.clone()))
            .mount(&server)
            .await;
        let mut evil = bytes;
        let last = evil.len() - 1;
        evil[last] ^= 0xff;
        Mock::given(method("GET"))
            .and(path("/evil.zip"))
            .respond_with(ResponseTemplate::new(200).set_body_bytes(evil))
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/sum"))
            .respond_with(ResponseTemplate::new(200).set_body_string(format!("{sum}  {ASSET}\n")))
            .mount(&server)
            .await;
        let pkg = |zip: &str| Package {
            version: "0.9.0".into(),
            archive: format!("{}/{zip}", server.uri()),
            checksum: format!("{}/sum", server.uri()),
        };
        let staged = stage(&pkg("good.zip"), "0.8.0", &ad_hoc()).await.unwrap();
        assert_eq!(staged.version, "0.9.0");
        assert!(staged.app.join("Contents/Info.plist").is_file());
        let scratch = staged.app.parent().unwrap().parent().unwrap().to_path_buf();
        drop(staged);
        assert!(
            !scratch.exists(),
            "the scratch folder goes with the staged app"
        );

        let err = stage(&pkg("evil.zip"), "0.8.0", &ad_hoc())
            .await
            .unwrap_err();
        assert_eq!(err.kind, Refusal::Checksum);
        let err = stage(&pkg("missing.zip"), "0.8.0", &ad_hoc())
            .await
            .unwrap_err();
        assert_eq!(err.kind, Refusal::Download);
    }
}
