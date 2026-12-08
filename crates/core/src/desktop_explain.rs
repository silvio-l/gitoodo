//! The explanation on a worker Mac before macOS asks for the workers' desktop grants (#1487).
//!
//! The computer Gitoodo runs on asks a worker Mac's system for a missing Accessibility or Screen
//! Recording grant (the "Request permissions" button, and by itself every few hours, #1657).
//! Without more, the person at that Mac sees only the system's dialog for "Gitoodo Service" and
//! cannot tell why. So `gitoodo desktop permissions --request` there first shows a window of its
//! own in the desktop session: what the grants are for, which entry to switch on and where in
//! System Settings, with "Open System Settings" and "Later". Only "Open System Settings" lets the
//! system ask and opens the pane; "Later" or no answer leaves it for the next request, and the
//! guide that follows from the other computer (`permissions --guide`) does not open System
//! Settings behind the person's back. See `docs/permissions.md` ("Agent Desktop").
use crate::desktop_explain_texts::words;
use crate::forge_language::Locale;
use serde::{Deserialize, Serialize};
use std::path::Path;
use std::time::Duration;

/// The file in the state folder that remembers the person's last answer.
pub const FILE: &str = "desktop-explained.json";
/// How long the window waits for an answer; within the other computer's request timeout.
pub const ANSWER_SECS: u64 = 120;
/// How long a "Later" keeps the guide from opening System Settings.
pub const LATER_HOLDS_SECS: i64 = 10 * 60;

/// What the person at the Mac chose.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Choice {
    /// "Open System Settings": the system asks and the pane opens.
    Open,
    /// "Later", Escape, or the window could not be shown.
    Later,
    /// Nobody answered in time.
    NoAnswer,
}

/// The newest answer, in [`FILE`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Answer {
    pub choice: Choice,
    /// Unix seconds.
    pub at: i64,
}

impl Answer {
    /// Whether the guide must leave System Settings closed at `now`: the person did not agree
    /// to open them a moment ago.
    #[must_use]
    pub fn holds_guide(&self, now: i64) -> bool {
        self.choice != Choice::Open && (0..LATER_HOLDS_SECS).contains(&(now - self.at))
    }
}

/// The answer in `state_dir`, if any.
#[must_use]
pub fn load(state_dir: &Path) -> Option<Answer> {
    serde_json::from_slice(&std::fs::read(state_dir.join(FILE)).ok()?).ok()
}

/// Notes `answer` in `state_dir`; a failure only loses the hold of the guide.
pub fn save(state_dir: &Path, answer: Answer) {
    let written = serde_json::to_vec(&answer)
        .map_err(std::io::Error::other)
        .and_then(|bytes| {
            std::fs::create_dir_all(state_dir)?;
            std::fs::write(state_dir.join(FILE), bytes)
        });
    if let Err(err) = written {
        tracing::warn!(
            event = "desktop_access.unwritable",
            "answer not recorded: {err}"
        );
    }
}

/// The texts of the window.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Texts {
    pub title: String,
    pub message: String,
    pub later: String,
    pub open: String,
}

/// The window's texts for the `missing` grants (`accessibility`, `screen_recording`) of the
/// entry `entry` in System Settings, in `locale` (pure).
#[must_use]
pub fn texts(locale: Locale, missing: &[String], entry: &str) -> Texts {
    let w = words(locale);
    let lines: Vec<String> = missing
        .iter()
        .filter_map(|name| match name.as_str() {
            "accessibility" => Some((w.accessibility, w.accessibility_for)),
            "screen_recording" => Some((w.screen, w.screen_for)),
            _ => None,
        })
        .map(|(pane, purpose)| format!("• {pane}: {purpose}"))
        .collect();
    let message = format!(
        "{}\n\n{}\n{}\n\n{}\n\n{}",
        w.intro,
        w.missing,
        lines.join("\n"),
        w.switch_on
            .replace("{path}", w.settings_path)
            .replace("{entry}", entry),
        w.without
    );
    // Arabic reads right to left: a mark at the start of every line sets each paragraph's base
    // direction, so the bullets and the Latin names (macOS, Gitoodo Service) sit where they belong.
    let message = if locale == Locale::Ar {
        message
            .lines()
            .map(|line| format!("\u{200F}{line}"))
            .collect::<Vec<_>>()
            .join("\n")
    } else {
        message
    };
    Texts {
        title: w.title.to_owned(),
        message,
        later: w.later.to_owned(),
        open: w.open.to_owned(),
    }
}

/// The name System Settings lists the grants of `client` under (pure): the starter and the
/// service helper show as "Gitoodo Service", a bare program by its file name.
#[must_use]
pub fn entry_name(client: &Path) -> String {
    if crate::desktop_access::bundle_identifier(client).is_some() {
        return crate::service_launcher::FILE_NAME.to_owned();
    }
    client.file_name().map_or_else(
        || crate::service_launcher::FILE_NAME.to_owned(),
        |n| n.to_string_lossy().into_owned(),
    )
}

/// The first language of `defaults read -g AppleLanguages` (pure); English when it is none of
/// Gitoodo's six.
#[must_use]
pub fn locale_of_languages(output: &str) -> Locale {
    output
        .lines()
        .map(|line| {
            line.trim()
                .trim_matches(|c| c == '"' || c == ',' || c == ' ')
        })
        .find(|item| !item.is_empty() && *item != "(" && *item != ")")
        .and_then(Locale::parse)
        .unwrap_or(Locale::En)
}

/// The language of the person at this Mac.
#[must_use]
pub fn locale_here() -> Locale {
    std::process::Command::new("/usr/bin/defaults")
        .args(["read", "-g", "AppleLanguages"])
        .stdin(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .output()
        .ok()
        .filter(|o| o.status.success())
        .map_or(Locale::En, |o| {
            locale_of_languages(&String::from_utf8_lossy(&o.stdout))
        })
}

/// Gitoodo's icon for the window, when the app is installed on this Mac (a worker Mac may have
/// only the CLI; the window then shows the system's caution icon instead of a folder).
#[must_use]
pub fn icon_here() -> Option<std::path::PathBuf> {
    let home = std::env::var_os("HOME").map(std::path::PathBuf::from);
    [
        Some(std::path::PathBuf::from("/Applications")),
        home.map(|h| h.join("Applications")),
    ]
    .into_iter()
    .flatten()
    .map(|dir| dir.join("Gitoodo.app/Contents/Resources/icon.icns"))
    .find(|p| p.is_file())
}

/// The `osascript` arguments of the window (pure). The texts go as arguments, never into the
/// script, so no text can change it. Only "Open" returns normally; "Later" and Escape cancel.
/// `icon` is an `.icns` file; without one the window shows the caution icon.
#[must_use]
pub fn dialog_args(texts: &Texts, answer_secs: u64, icon: Option<&Path>) -> Vec<String> {
    let script = [
        "on run argv",
        "set ic to item 6 of argv",
        "if ic is \"\" then",
        "set r to display dialog (item 1 of argv) with title (item 2 of argv) buttons {item 3 of argv, item 4 of argv} default button 2 cancel button 1 giving up after ((item 5 of argv) as integer) with icon caution",
        "else",
        "set r to display dialog (item 1 of argv) with title (item 2 of argv) buttons {item 3 of argv, item 4 of argv} default button 2 cancel button 1 giving up after ((item 5 of argv) as integer) with icon (POSIX file ic)",
        "end if",
        "if gave up of r then return \"none\"",
        "return \"open\"",
        "end run",
    ];
    let mut args = Vec::new();
    for line in script {
        args.push("-e".to_owned());
        args.push(line.to_owned());
    }
    args.extend([
        texts.message.clone(),
        texts.title.clone(),
        texts.later.clone(),
        texts.open.clone(),
        answer_secs.to_string(),
        icon.map(|p| p.to_string_lossy().into_owned())
            .unwrap_or_default(),
    ]);
    args
}

/// The choice from the window's exit code and output (pure).
#[must_use]
pub fn parse_choice(success: bool, stdout: &str) -> Choice {
    if !success {
        return Choice::Later;
    }
    match stdout.trim() {
        "open" => Choice::Open,
        "none" => Choice::NoAnswer,
        _ => Choice::Later,
    }
}

/// Shows the window in this desktop session and waits for the answer (blocking).
#[must_use]
pub fn ask_blocking(texts: &Texts) -> Choice {
    let icon = icon_here();
    let args = dialog_args(texts, ANSWER_SECS, icon.as_deref());
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let reply = crate::desktop_access::run_blocking(
        Path::new("/usr/bin/osascript"),
        &args,
        Duration::from_secs(ANSWER_SECS + 15),
    );
    match reply {
        Some(stdout) => parse_choice(true, &String::from_utf8_lossy(&stdout)),
        None => Choice::Later,
    }
}

/// Opens the pane of System Settings for `permission` here.
pub fn open_settings(permission: &str) {
    let Some(url) = crate::desktop_access::settings_url(permission) else {
        return;
    };
    let opened = std::process::Command::new("/usr/bin/open")
        .arg(url)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .is_ok_and(|s| s.success());
    if !opened {
        tracing::warn!(
            event = "integration_error",
            integration = "system_settings",
            "opening the system settings failed"
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(list: &[&str]) -> Vec<String> {
        list.iter().map(|s| (*s).to_owned()).collect()
    }

    #[test]
    fn the_window_names_purpose_place_and_entry_in_every_language() {
        for locale in Locale::ALL {
            let texts = texts(
                locale,
                &names(&["accessibility", "screen_recording", "automation"]),
                "Gitoodo Service",
            );
            let w = words(locale);
            assert!(texts.message.contains("Gitoodo Service"), "{locale:?}");
            assert!(texts.message.contains(w.accessibility_for), "{locale:?}");
            assert!(texts.message.contains(w.screen_for), "{locale:?}");
            assert!(texts.message.contains(w.settings_path), "{locale:?}");
            assert!(texts.message.contains(w.screen), "{locale:?}");
            assert!(!texts.message.contains("{entry}"), "{locale:?}");
            assert!(!texts.message.contains("{path}"), "{locale:?}");
            assert!(
                !texts.message.to_lowercase().contains("automation"),
                "{locale:?}"
            );
            assert!(!texts.open.is_empty() && !texts.later.is_empty());
        }
        let de = texts(Locale::De, &names(&["screen_recording"]), "Gitoodo Service");
        assert_eq!(de.open, "Systemeinstellungen öffnen");
        assert!(!de.message.contains("Bedienungshilfen"));
        assert!(!de.message.contains('\u{200F}'));
        let ar = texts(Locale::Ar, &names(&["accessibility"]), "Gitoodo Service");
        assert!(ar.message.lines().all(|l| l.starts_with('\u{200F}')));
        assert!(de.message.contains("Bildschirmaufnahme"));
    }

    #[test]
    fn the_language_is_the_first_of_the_system() {
        let out = "(\n    \"de-DE\",\n    \"en-DE\"\n)\n";
        assert_eq!(locale_of_languages(out), Locale::De);
        assert_eq!(
            locale_of_languages("(\n    \"zh-Hans-CN\"\n)"),
            Locale::ZhHans
        );
        assert_eq!(
            locale_of_languages("(\n    \"fr-FR\",\n    \"de-DE\"\n)"),
            Locale::En
        );
        assert_eq!(locale_of_languages(""), Locale::En);
    }

    #[test]
    fn texts_travel_as_arguments_and_only_open_counts() {
        let texts = Texts {
            title: "t\" & do shell script \"x".to_owned(),
            message: "m".to_owned(),
            later: "L".to_owned(),
            open: "O".to_owned(),
        };
        let args = dialog_args(&texts, 120, None);
        assert!(args.iter().filter(|a| *a == "-e").count() >= 3);
        assert_eq!(
            &args[args.len() - 6..],
            ["m", "t\" & do shell script \"x", "L", "O", "120", ""]
        );
        // The script lines never carry a text.
        assert!(
            args[..args.len() - 6]
                .iter()
                .all(|a| !a.contains("do shell"))
        );
        let icon = Path::new("/Applications/Gitoodo.app/Contents/Resources/icon.icns");
        let with_icon = dialog_args(&texts, 120, Some(icon));
        assert_eq!(
            with_icon.last().map(String::as_str),
            Some("/Applications/Gitoodo.app/Contents/Resources/icon.icns")
        );
        assert_eq!(parse_choice(true, "open\n"), Choice::Open);
        assert_eq!(parse_choice(true, "none\n"), Choice::NoAnswer);
        assert_eq!(parse_choice(false, ""), Choice::Later);
        assert_eq!(parse_choice(true, "something"), Choice::Later);
    }

    #[test]
    fn a_later_holds_the_guide_for_a_while_only() {
        let later = Answer {
            choice: Choice::Later,
            at: 1_000,
        };
        assert!(later.holds_guide(1_000));
        assert!(later.holds_guide(1_000 + LATER_HOLDS_SECS - 1));
        assert!(!later.holds_guide(1_000 + LATER_HOLDS_SECS));
        assert!(!later.holds_guide(900));
        let none = Answer {
            choice: Choice::NoAnswer,
            at: 1_000,
        };
        assert!(none.holds_guide(1_010));
        let open = Answer {
            choice: Choice::Open,
            at: 1_000,
        };
        assert!(!open.holds_guide(1_010));
    }

    #[test]
    fn answers_round_trip() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(load(dir.path()), None);
        let answer = Answer {
            choice: Choice::NoAnswer,
            at: 42,
        };
        save(dir.path(), answer);
        assert_eq!(load(dir.path()), Some(answer));
    }

    #[test]
    fn the_entry_is_named_as_system_settings_lists_it() {
        assert_eq!(
            entry_name(Path::new("/x/service/abc/Gitoodo Service")),
            "Gitoodo Service"
        );
        assert_eq!(
            entry_name(Path::new("/A/GitoodoService.app/Contents/MacOS/gitoodo")),
            "Gitoodo Service"
        );
        assert_eq!(entry_name(Path::new("/u/.local/bin/gitoodo")), "gitoodo");
    }
}
