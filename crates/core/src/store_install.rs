//! Store builds at run time (#712): whether the running install really came from the store, and
//! the link to the app's review page in the store. Pure; the platform facts (bundle path, package
//! full name) are passed in by the shell, so every rule is tested without a packaged build.

use std::path::{Path, PathBuf};

/// Identity name of the local test package (`src-tauri/windows/package.ps1`), never a store one.
pub const LOCAL_TEST_IDENTITY: &str = "Gitoodo.LocalTest";

/// Where the Mac App Store puts its receipt, relative to the bundle's `Contents` directory.
pub const MAS_RECEIPT: &str = "_MASReceipt/receipt";

/// The bundle's `Contents` directory for an executable at `Contents/MacOS/<name>`.
#[must_use]
pub fn macos_contents_dir(exe: &Path) -> Option<PathBuf> {
    let macos = exe.parent()?;
    if macos.file_name()? != "MacOS" {
        return None;
    }
    let contents = macos.parent()?;
    (contents.file_name()? == "Contents").then(|| contents.to_path_buf())
}

/// macOS: installed by the Mac App Store (or TestFlight) when the bundle carries a receipt.
/// `exists` is injected so tests need no bundle.
#[must_use]
pub fn macos_store_install(exe: &Path, exists: impl Fn(&Path) -> bool) -> bool {
    macos_contents_dir(exe).is_some_and(|contents| exists(&contents.join(MAS_RECEIPT)))
}

/// Windows: the package full name (`Name_Version_Arch_ResourceId_PublisherId`) of the running
/// process, `None` when it has no package identity. A store install has one whose name is not
/// the local test identity.
#[must_use]
pub fn windows_store_install(package_full_name: Option<&str>) -> bool {
    let Some(full) = package_full_name else {
        return false;
    };
    let name = full.split('_').next().unwrap_or_default().trim();
    let parts = full.split('_').count();
    !name.is_empty() && parts >= 5 && !name.eq_ignore_ascii_case(LOCAL_TEST_IDENTITY)
}

/// The store a review link points at.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "lowercase")]
pub enum ReviewStore {
    Apple,
    Microsoft,
}

/// The review page of the app in its store, from the build-time store ID; `None` without a
/// usable ID (fail closed, no made-up link). App Store IDs are digits; Microsoft Store product
/// IDs are 12 letters and digits.
#[must_use]
pub fn review_url(store: ReviewStore, id: Option<&str>) -> Option<String> {
    let id = id?.trim();
    match store {
        ReviewStore::Apple => {
            (!id.is_empty() && id.len() <= 20 && id.bytes().all(|b| b.is_ascii_digit()))
                .then(|| format!("macappstore://apps.apple.com/app/id{id}?action=write-review"))
        }
        ReviewStore::Microsoft => (id.len() == 12 && id.bytes().all(|b| b.is_ascii_alphanumeric()))
            .then(|| {
                format!(
                    "ms-windows-store://review/?ProductId={}",
                    id.to_ascii_uppercase()
                )
            }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mac_receipt_marks_a_store_install() {
        let exe = Path::new("/Applications/Gitoodo.app/Contents/MacOS/gitoodo-app");
        let receipt = Path::new("/Applications/Gitoodo.app/Contents/_MASReceipt/receipt");
        assert!(macos_store_install(exe, |p| p == receipt));
        assert!(!macos_store_install(exe, |_| false));
    }

    #[test]
    fn mac_outside_a_bundle_is_no_store_install() {
        let exe = Path::new("/Users/x/target/release/gitoodo-app");
        assert!(!macos_store_install(exe, |_| true));
        assert_eq!(macos_contents_dir(Path::new("gitoodo-app")), None);
    }

    #[test]
    fn windows_needs_a_real_package_identity() {
        assert!(!windows_store_install(None));
        assert!(!windows_store_install(Some("")));
        assert!(!windows_store_install(Some(
            "Gitoodo.LocalTest_0.1.0.0_x64__hba7k3ssyf7zg"
        )));
        assert!(!windows_store_install(Some(
            "gitoodo.localtest_0.1.0.0_x64__hba7k3ssyf7zg"
        )));
        assert!(!windows_store_install(Some("not-a-package-name")));
        assert!(windows_store_install(Some(
            "12345Publisher.Gitoodo_0.1.0.0_x64__8wekyb3d8bbwe"
        )));
    }

    #[test]
    fn review_links_need_a_valid_id() {
        assert_eq!(
            review_url(ReviewStore::Apple, Some("1234567890")).as_deref(),
            Some("macappstore://apps.apple.com/app/id1234567890?action=write-review")
        );
        assert_eq!(
            review_url(ReviewStore::Microsoft, Some("9nblggh4r315")).as_deref(),
            Some("ms-windows-store://review/?ProductId=9NBLGGH4R315")
        );
        for bad in [None, Some(""), Some("  "), Some("12a"), Some("1?x=y")] {
            assert_eq!(review_url(ReviewStore::Apple, bad), None, "{bad:?}");
        }
        for bad in [
            None,
            Some(""),
            Some("9NBLGGH4R31"),
            Some("9NBLGGH4R31/"),
            Some("9NBLGGH4R3155"),
        ] {
            assert_eq!(review_url(ReviewStore::Microsoft, bad), None, "{bad:?}");
        }
    }
}
