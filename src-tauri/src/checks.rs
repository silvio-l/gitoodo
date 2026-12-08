//! Pure input checks for commands.

use crate::error::CmdError;
use crate::texts::UiTexts;
use std::str::FromStr;
use tauri_plugin_global_shortcut::Shortcut;

/// Accepts only absolute `http`/`https` URLs; everything else (file:, javascript:, custom
/// schemes) is refused before it reaches the OS opener.
///
/// # Errors
/// [`CmdError::UnsupportedUrl`] for unparsable URLs and other schemes.
pub fn check_http_url(raw: &str) -> Result<url::Url, CmdError> {
    let parsed = url::Url::parse(raw.trim()).map_err(|_| CmdError::UnsupportedUrl)?;
    match parsed.scheme() {
        "http" | "https" if parsed.host_str().is_some() => Ok(parsed),
        _ => Err(CmdError::UnsupportedUrl),
    }
}

/// Parses an accelerator such as `CmdOrCtrl+Shift+G`. Blank input means "no shortcut".
///
/// # Errors
/// [`CmdError::InvalidShortcut`] when the string is not a valid accelerator.
pub fn parse_shortcut(raw: Option<&str>) -> Result<Option<Shortcut>, CmdError> {
    let Some(text) = raw.map(str::trim).filter(|s| !s.is_empty()) else {
        return Ok(None);
    };
    Shortcut::from_str(text)
        .map(Some)
        .map_err(|err| CmdError::InvalidShortcut(err.to_string()))
}

/// Tray texts for the counters in the UI language: macOS title next to the icon (none at 0)
/// and the tooltip, which also names the unseen items. Unseen items add [`UNSEEN_MARK`] to the
/// title, so "new" does not rest on the red check alone (#1383). While all automation is halted
/// the tooltip names that right after the app name, so a glance at the tray tells (#1333).
#[must_use]
pub fn tray_texts(
    total: u32,
    unseen: u32,
    paused: bool,
    texts: &UiTexts,
) -> (Option<String>, String) {
    let vars = [("total", u64::from(total)), ("unseen", u64::from(unseen))];
    let (title, tooltip) = if total == 0 {
        (None, "Gitoodo".to_owned())
    } else if unseen == 0 {
        (
            Some(texts.number(total)),
            texts.fill(&texts.tooltip_waiting, &vars),
        )
    } else {
        (
            Some(format!("{} {UNSEEN_MARK}", texts.number(total))),
            texts.fill(&texts.tooltip_unseen, &vars),
        )
    };
    if !paused {
        return (title, tooltip);
    }
    let word = &texts.control.tooltip_paused;
    let tooltip = match tooltip.strip_prefix("Gitoodo") {
        Some(rest) => format!("Gitoodo · {word}{rest}"),
        None => format!("{tooltip} · {word}"),
    };
    (title, tooltip)
}

/// Non-colour "new" cue after the count in the macOS tray title; language-neutral.
pub const UNSEEN_MARK: char = '\u{2022}';

/// Which tray icon to show.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrayIconState {
    /// Monochrome silhouette (macOS template: tinted by the menu bar).
    Normal,
    /// At least one unseen item: the check turns red.
    Attention,
    /// All automation halted: the silhouette dimmed (#1333).
    Paused,
    /// Halted with unseen items: the attention icon dimmed.
    PausedAttention,
}

impl TrayIconState {
    /// Whether the icon shows the red check.
    #[must_use]
    pub const fn attention(self) -> bool {
        matches!(self, Self::Attention | Self::PausedAttention)
    }

    /// Whether the icon is dimmed for halted automation.
    #[must_use]
    pub const fn paused(self) -> bool {
        matches!(self, Self::Paused | Self::PausedAttention)
    }
}

#[must_use]
pub const fn tray_icon_state(unseen: u32, paused: bool) -> TrayIconState {
    match (unseen == 0, paused) {
        (true, false) => TrayIconState::Normal,
        (false, false) => TrayIconState::Attention,
        (true, true) => TrayIconState::Paused,
        (false, true) => TrayIconState::PausedAttention,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_http_and_https_pass() {
        assert!(check_http_url("https://example.org/a#issuecomment-1").is_ok());
        assert!(check_http_url(" http://nas:3000/x ").is_ok());
        for bad in [
            "file:///etc/passwd",
            "javascript:alert(1)",
            "ftp://example.org",
            "myapp://x",
            "example.org",
            "",
            "https://",
        ] {
            assert!(
                matches!(check_http_url(bad), Err(CmdError::UnsupportedUrl)),
                "{bad}"
            );
        }
    }

    #[test]
    fn shortcut_parsing() {
        assert!(parse_shortcut(Some("CmdOrCtrl+Shift+G")).unwrap().is_some());
        assert!(parse_shortcut(Some("Alt+Space")).unwrap().is_some());
        assert!(parse_shortcut(None).unwrap().is_none());
        assert!(parse_shortcut(Some("  ")).unwrap().is_none());
        assert!(matches!(
            parse_shortcut(Some("Shift+Nonsense+")),
            Err(CmdError::InvalidShortcut(_))
        ));
    }

    #[test]
    fn tray_text_hides_zero() {
        let en = UiTexts::default();
        assert_eq!(tray_texts(0, 0, false, &en), (None, "Gitoodo".to_owned()));
        assert_eq!(
            tray_texts(3, 0, false, &en),
            (Some("3".into()), "Gitoodo · Waiting: 3".to_owned())
        );
        assert_eq!(
            tray_texts(3, 1, false, &en),
            (
                Some("3 •".into()),
                "Gitoodo · Waiting: 3 · New: 1".to_owned()
            )
        );
        let hi = UiTexts {
            tooltip_waiting: "Gitoodo · प्रतीक्षा में: {total}".into(),
            digits: "०१२३४५६७८९".into(),
            ..UiTexts::default()
        };
        assert_eq!(
            tray_texts(12, 0, false, &hi),
            (Some("१२".into()), "Gitoodo · प्रतीक्षा में: १२".to_owned())
        );
    }

    #[test]
    fn tray_icon_turns_red_with_one_unseen_item() {
        assert_eq!(tray_icon_state(0, false), TrayIconState::Normal);
        assert_eq!(tray_icon_state(1, false), TrayIconState::Attention);
        assert_eq!(tray_icon_state(u32::MAX, false), TrayIconState::Attention);
    }

    /// #1333: halted automation shows in the tooltip and in a different icon.
    #[test]
    fn halted_automation_shows_in_tooltip_and_icon() {
        let en = UiTexts::default();
        assert_eq!(
            tray_texts(0, 0, true, &en),
            (None, "Gitoodo · Stopped".to_owned())
        );
        assert_eq!(
            tray_texts(3, 3, true, &en),
            (
                Some("3 •".into()),
                "Gitoodo · Stopped · Waiting: 3 · New: 3".to_owned()
            )
        );
        let de = UiTexts {
            tooltip_waiting: "Gitoodo · Wartend: {total}".into(),
            control: crate::texts::ControlTexts {
                tooltip_paused: "Angehalten".into(),
                ..crate::texts::ControlTexts::default()
            },
            ..UiTexts::default()
        };
        assert_eq!(
            tray_texts(2, 0, true, &de).1,
            "Gitoodo · Angehalten · Wartend: 2"
        );
        for unseen in [0, 1] {
            let running = tray_icon_state(unseen, false);
            let halted = tray_icon_state(unseen, true);
            assert_ne!(running, halted);
            assert!(halted.paused() && !running.paused());
            assert_eq!(halted.attention(), running.attention());
        }
    }

    #[test]
    fn errors_serialize_without_internals() {
        let json = serde_json::to_string(&CmdError::UnsupportedUrl).unwrap();
        assert!(json.contains("unsupported_url"));
    }
}
