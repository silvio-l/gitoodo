//! The app language for what macOS draws itself (#1121): the open panel's own buttons (Cancel,
//! New Folder, the sidebar, the columns) and the menu items macOS inserts. AppKit takes them from
//! the languages the process starts with, `AppleLanguages` of the app's defaults, and the
//! out-of-process panel only reads that value as it was at launch; a change while the app runs
//! reaches it only at the next start (`docs/localisation.md`).
//!
//! So at every start, before AppKit or the webview read a language, [`apply_at_start`] writes the
//! chosen language there (with the system region, so week starts and formats keep the region),
//! or removes it again for "System". A per-app language from System Settings is replaced only
//! for a chosen language; "System" removes only the value Gitoodo wrote itself. Because the webview
//! then reports that language in `navigator.languages`, the window asks [`system_languages`] for
//! the real system languages when the setting goes back to "System".

use gitoodo_core::store::Language;

/// The defaults key AppKit, Foundation and WebKit read the preferred languages from.
#[cfg(target_os = "macos")]
const LANGUAGES_KEY: &str = "AppleLanguages";
/// What Gitoodo itself last wrote to [`LANGUAGES_KEY`]; tells its own value from the user's.
#[cfg(target_os = "macos")]
const OWN_KEY: &str = "GitoodoAppleLanguages";

/// The tag macOS knows for a chosen language, with the system region when there is one
/// (`de` on a US Mac: `de-US`); `None` for "System".
#[cfg_attr(
    all(not(target_os = "macos"), not(test)),
    expect(dead_code, reason = "only the macOS code and the tests use it")
)]
#[must_use]
pub fn process_tag(language: Language, region: Option<&str>) -> Option<String> {
    let base = match language {
        Language::De => "de",
        Language::En => "en",
        Language::ZhHans => "zh-Hans",
        Language::Hi => "hi",
        Language::Es => "es",
        Language::Ar => "ar",
        Language::System => return None,
    };
    let region = region.filter(|r| {
        (r.len() == 2 && r.bytes().all(|b| b.is_ascii_alphabetic()))
            || (r.len() == 3 && r.bytes().all(|b| b.is_ascii_digit()))
    });
    Some(match region {
        Some(region) => format!("{base}-{}", region.to_ascii_uppercase()),
        None => base.to_owned(),
    })
}

/// The region of a macOS locale identifier: `de_DE` → `DE`, `en_US@rg=gbzzzz` → `GB` (the
/// region chosen apart from the language), `zh-Hans_CN` → `CN`; `None` without one.
#[cfg_attr(
    all(not(target_os = "macos"), not(test)),
    expect(dead_code, reason = "only the macOS code and the tests use it")
)]
#[must_use]
pub fn locale_region(locale: &str) -> Option<String> {
    let (main, keywords) = locale.split_once('@').unwrap_or((locale, ""));
    let chosen = keywords
        .split(';')
        .find_map(|kw| kw.strip_prefix("rg="))
        .filter(|rg| rg.len() == 6 && rg.ends_with("zzzz"))
        .map(|rg| rg[..2].to_ascii_uppercase());
    chosen.or_else(|| {
        main.rsplit_once('_')
            .map(|(_, region)| region.to_owned())
            .filter(|r| !r.is_empty())
    })
}

/// What to do with the app's `AppleLanguages`.
#[cfg_attr(
    all(not(target_os = "macos"), not(test)),
    expect(dead_code, reason = "only the macOS code and the tests use it")
)]
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Change {
    /// It already says what it should.
    Keep,
    /// Write this list (and remember it as Gitoodo's own).
    Write(Vec<String>),
    /// Remove Gitoodo's value; `restore`: the app's value is still Gitoodo's and goes as well,
    /// otherwise someone changed it since and only the note of Gitoodo's own value goes.
    Remove { restore: bool },
}

/// The change from the current value `current` (the app's own, `None` when unset) and Gitoodo's
/// last written one `own` to the language `wanted` (`None`: follow the system).
#[cfg_attr(
    all(not(target_os = "macos"), not(test)),
    expect(dead_code, reason = "only the macOS code and the tests use it")
)]
#[must_use]
pub fn change(current: Option<&[String]>, own: Option<&[String]>, wanted: Option<&str>) -> Change {
    match wanted {
        Some(tag) => {
            let list = vec![tag.to_owned()];
            if current == Some(list.as_slice()) && own == Some(list.as_slice()) {
                Change::Keep
            } else {
                Change::Write(list)
            }
        }
        None => match own {
            None => Change::Keep,
            Some(own) => Change::Remove {
                restore: current == Some(own),
            },
        },
    }
}

/// Brings `AppleLanguages` in line with the stored language setting. Runs before Tauri starts:
/// AppKit and the webview read the languages once, early in the launch.
pub fn apply_at_start() {
    #[cfg(target_os = "macos")]
    macos::apply(stored_language());
}

/// The language setting as `settings.json` has it; "System" when it cannot be read.
#[cfg(target_os = "macos")]
fn stored_language() -> Language {
    let Some(home) = std::env::var_os("HOME").filter(|h| !h.is_empty()) else {
        return Language::System;
    };
    let support = std::path::PathBuf::from(home).join("Library/Application Support");
    #[cfg(feature = "test-access")]
    let dir = gitoodo_core::paths::test_access_config_dir(
        support.join(gitoodo_core::paths::TEST_ACCESS_IDENTIFIER),
    );
    #[cfg(not(feature = "test-access"))]
    let dir = support.join(gitoodo_core::paths::IDENTIFIER);
    gitoodo_core::store::load_settings(&dir)
        .map(|outcome| outcome.settings.language)
        .unwrap_or_default()
}

/// The languages the system prefers (System Settings → Language & Region), apart from the
/// app's own choice; empty where the platform has no such list or it cannot be read (the
/// window then uses `navigator.languages`).
#[tauri::command]
#[must_use]
pub fn system_languages() -> Vec<String> {
    #[cfg(target_os = "macos")]
    return macos::global_strings(LANGUAGES_KEY);
    #[cfg(not(target_os = "macos"))]
    Vec::new()
}

#[cfg(target_os = "macos")]
mod macos {
    use super::{Change, LANGUAGES_KEY, Language, OWN_KEY, change, locale_region, process_tag};
    use objc2::rc::Retained;
    use objc2::runtime::AnyObject;
    use objc2_foundation::{NSArray, NSDictionary, NSString, NSUserDefaults};

    fn strings(value: Option<Retained<AnyObject>>) -> Option<Vec<String>> {
        let array = value?.downcast::<NSArray>().ok()?;
        array
            .iter()
            .map(|item| item.downcast::<NSString>().ok().map(|s| s.to_string()))
            .collect()
    }

    fn global() -> Option<Retained<NSDictionary<NSString, AnyObject>>> {
        NSUserDefaults::standardUserDefaults()
            .persistentDomainForName(&NSString::from_str("NSGlobalDomain"))
    }

    /// A list of strings from the global domain; empty when unset.
    pub(super) fn global_strings(key: &str) -> Vec<String> {
        global()
            .and_then(|domain| strings(domain.objectForKey(&NSString::from_str(key))))
            .unwrap_or_default()
    }

    fn global_string(key: &str) -> Option<String> {
        let value = global()?.objectForKey(&NSString::from_str(key))?;
        value.downcast::<NSString>().ok().map(|s| s.to_string())
    }

    /// The app's own value of `key` in `domain` (not the global one the search list would fall
    /// back to).
    fn app_strings(defaults: &NSUserDefaults, domain: &NSString, key: &str) -> Option<Vec<String>> {
        let own = defaults.persistentDomainForName(domain)?;
        strings(own.objectForKey(&NSString::from_str(key)))
    }

    /// Writes a list of strings with the system's `defaults` tool: the Foundation setters for
    /// lists need `unsafe`, which the workspace forbids. The tool goes through the same
    /// preferences daemon (also inside the store build's sandbox container, which it inherits).
    fn write(domain: &str, key: &str, list: &[String]) -> bool {
        std::process::Command::new("/usr/bin/defaults")
            .args(["write", domain, key, "-array"])
            .args(list)
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status()
            .is_ok_and(|status| status.success())
    }

    pub(super) fn apply(language: Language) {
        // Without a bundle (a plain `cargo run`) there is no app domain to write to.
        let Some(domain) = objc2_foundation::NSBundle::mainBundle().bundleIdentifier() else {
            return;
        };
        let defaults = NSUserDefaults::standardUserDefaults();
        let region = global_string("AppleLocale").and_then(|l| locale_region(&l));
        let wanted = process_tag(language, region.as_deref());
        let current = app_strings(&defaults, &domain, LANGUAGES_KEY);
        let own = app_strings(&defaults, &domain, OWN_KEY);
        match change(current.as_deref(), own.as_deref(), wanted.as_deref()) {
            Change::Keep => return,
            Change::Write(list) => {
                let domain = domain.to_string();
                // The note first: a value without it would count as the user's own.
                if write(&domain, OWN_KEY, &list) {
                    write(&domain, LANGUAGES_KEY, &list);
                }
            }
            Change::Remove { restore } => {
                if restore {
                    defaults.removeObjectForKey(&NSString::from_str(LANGUAGES_KEY));
                }
                defaults.removeObjectForKey(&NSString::from_str(OWN_KEY));
            }
        }
        // Reads the written values back before AppKit asks for the languages.
        defaults.synchronize();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn list(items: &[&str]) -> Vec<String> {
        items.iter().map(|s| (*s).to_owned()).collect()
    }

    #[test]
    fn a_chosen_language_keeps_the_system_region() {
        assert_eq!(
            process_tag(Language::De, Some("US")).as_deref(),
            Some("de-US")
        );
        assert_eq!(
            process_tag(Language::ZhHans, Some("cn")).as_deref(),
            Some("zh-Hans-CN")
        );
        assert_eq!(
            process_tag(Language::Es, Some("419")).as_deref(),
            Some("es-419")
        );
        assert_eq!(process_tag(Language::Ar, None).as_deref(), Some("ar"));
        assert_eq!(process_tag(Language::Hi, Some("x")).as_deref(), Some("hi"));
        assert_eq!(process_tag(Language::En, Some("D1")).as_deref(), Some("en"));
        assert_eq!(process_tag(Language::System, Some("DE")), None);
    }

    #[test]
    fn the_region_comes_from_the_locale() {
        assert_eq!(locale_region("de_DE").as_deref(), Some("DE"));
        assert_eq!(locale_region("en_US@rg=gbzzzz").as_deref(), Some("GB"));
        assert_eq!(locale_region("zh-Hans_CN").as_deref(), Some("CN"));
        assert_eq!(
            locale_region("en_US@calendar=gregorian").as_deref(),
            Some("US")
        );
        assert_eq!(locale_region("de"), None);
    }

    #[test]
    fn german_on_an_english_mac_is_written() {
        // The bug (#1121): the panel's own buttons stayed English beside the German "Wählen".
        assert_eq!(
            change(None, None, Some("de-US")),
            Change::Write(list(&["de-US"]))
        );
        let ours = list(&["de-US"]);
        assert_eq!(
            change(Some(&ours), Some(&ours), Some("de-US")),
            Change::Keep
        );
        assert_eq!(
            change(Some(&ours), Some(&ours), Some("es-US")),
            Change::Write(list(&["es-US"]))
        );
    }

    #[test]
    fn a_language_from_system_settings_is_replaced_only_for_a_chosen_language() {
        let theirs = list(&["fr-FR"]);
        assert_eq!(
            change(Some(&theirs), None, Some("de-FR")),
            Change::Write(list(&["de-FR"]))
        );
        // "System" leaves a value Gitoodo did not write.
        assert_eq!(change(Some(&theirs), None, None), Change::Keep);
        assert_eq!(change(None, None, None), Change::Keep);
    }

    #[test]
    fn back_to_system_removes_only_the_own_value() {
        let ours = list(&["de-US"]);
        assert_eq!(
            change(Some(&ours), Some(&ours), None),
            Change::Remove { restore: true }
        );
        // Changed per app in System Settings since: that choice stays.
        let theirs = list(&["fr-FR"]);
        assert_eq!(
            change(Some(&theirs), Some(&ours), None),
            Change::Remove { restore: false }
        );
    }
}
