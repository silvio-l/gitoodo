//! Feedback from a paired phone (#2116): the phone sends what the person wrote and three plain
//! facts (its app version, its system, app or browser); the desktop adds its own version and
//! sends the message through the same relay and outbox as its feedback dialog
//! ([`crate::feedback`]). The desktop writes the technical lines itself from allowlisted values,
//! so nothing else the phone holds (its key, the device id, the desktop's name, a question)
//! can reach the mailbox: unknown arguments are dropped and a value that is no plain version
//! becomes `unknown`.

use crate::feedback::Message;
use serde::Deserialize;

/// The phone's system as the phone names it; anything else is [`PhoneSystem::Other`].
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PhoneSystem {
    Ios,
    Android,
    #[default]
    #[serde(other)]
    Other,
}

/// Where the phone runs Gitoodo: the installed app or the page in a browser.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PhoneClient {
    App,
    #[default]
    #[serde(other)]
    Browser,
}

/// `feedback`: one message from the phone. Unknown fields are ignored and never sent on.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct FeedbackArgs {
    /// The phone's idempotency id for this message; a retry of the same message reuses it.
    pub id: String,
    /// `problem`, `idea` or `other`; the relay check refuses anything else.
    #[serde(default)]
    pub category: Option<String>,
    /// What the person wrote.
    pub text: String,
    /// A reply address, only when the person gave one.
    #[serde(default)]
    pub email: Option<String>,
    /// The phone app's version; none in a browser.
    #[serde(default)]
    pub app_version: Option<String>,
    #[serde(default)]
    pub system: PhoneSystem,
    #[serde(default)]
    pub client: PhoneClient,
}

/// A plain release version (`1.2.3`, `0.9.0-beta.2`), at most 32 characters; anything else
/// (a token, a path, an address) is `unknown`.
fn plain_version(value: Option<&str>) -> &str {
    let Some(value) = value.map(str::trim) else {
        return "unknown";
    };
    let (core, suffix) = value
        .split_once(['-', '+'])
        .map_or((value, None), |(core, rest)| (core, Some(rest)));
    let core_ok = !core.is_empty()
        && core.split('.').count() <= 4
        && core.split('.').all(|part| {
            !part.is_empty() && part.len() <= 6 && part.bytes().all(|b| b.is_ascii_digit())
        });
    let suffix_ok = suffix.is_none_or(|rest| {
        !rest.is_empty()
            && rest.len() <= 16
            && rest.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'.')
    });
    if value.len() <= 32 && core_ok && suffix_ok {
        value
    } else {
        "unknown"
    }
}

/// The technical lines the desktop adds, with fixed English labels like the dialog's block.
fn details(args: &FeedbackArgs, desktop_version: &str) -> String {
    let system = match args.system {
        PhoneSystem::Ios => "iOS",
        PhoneSystem::Android => "Android",
        PhoneSystem::Other => "other",
    };
    let mut lines = Vec::with_capacity(4);
    match args.client {
        PhoneClient::App => {
            lines.push("Sent from: phone app".to_owned());
            lines.push(format!(
                "Phone app version: {}",
                plain_version(args.app_version.as_deref())
            ));
        }
        PhoneClient::Browser => lines.push("Sent from: phone page in a browser".to_owned()),
    }
    lines.push(format!("Phone system: {system}"));
    lines.push(format!(
        "Desktop app version: {}",
        plain_version(Some(desktop_version))
    ));
    lines.join("\n")
}

/// The message the desktop sends for the phone: the person's text, then the technical lines.
/// `app_version` is the phone app's version (the desktop's for the page, which the desktop
/// serves). The relay's own checks ([`crate::feedback::check`]) still run when it is sent.
#[must_use]
pub fn phone_message(args: &FeedbackArgs, desktop_version: &str) -> Message {
    let email = args
        .email
        .as_deref()
        .map(str::trim)
        .filter(|email| !email.is_empty())
        .map(str::to_owned);
    let app_version = match args.client {
        PhoneClient::App => plain_version(args.app_version.as_deref()),
        PhoneClient::Browser => plain_version(Some(desktop_version)),
    };
    Message {
        id: args.id.clone(),
        category: args.category.clone(),
        message: format!(
            "{}\n\nTechnical details:\n{}",
            args.text.trim(),
            details(args, desktop_version)
        ),
        anonymous: email.is_none(),
        email,
        app_version: app_version.to_owned(),
        attachments: Vec::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SECRET: &str = "fake-forge-token-never-sent";

    fn args(value: serde_json::Value) -> FeedbackArgs {
        serde_json::from_value(value).unwrap()
    }

    #[test]
    fn a_report_carries_the_text_and_the_allowlisted_facts_only() {
        // Everything else the phone might hold rides along in the call and must not reach the
        // mailbox: a token, the device key and id, the desktop's name, a question's content.
        let report = args(serde_json::json!({
            "id": "0f8e6c2a-1b3d-4e5f-8a9b-0c1d2e3f4a5b",
            "category": "problem",
            "text": "  The list does not refresh.  ",
            "app_version": "1.4.2",
            "system": "android",
            "client": "app",
            "token": SECRET,
            "key": "fake-device-key",
            "device": "dev-123",
            "host": "office-mac",
            "question": "Which database?",
            "items": [{ "title": "Pick a database", "body": SECRET }],
        }));
        let message = phone_message(&report, "0.9.0");
        assert_eq!(
            message.message,
            "The list does not refresh.\n\nTechnical details:\nSent from: phone app\n\
             Phone app version: 1.4.2\nPhone system: Android\nDesktop app version: 0.9.0"
        );
        assert_eq!(message.app_version, "1.4.2");
        assert_eq!(message.category.as_deref(), Some("problem"));
        assert!(message.anonymous);
        assert_eq!(message.email, None);
        assert!(message.attachments.is_empty());
        let sent = serde_json::to_string(&message).unwrap();
        for leak in [
            SECRET,
            "c2VjcmV0LWtleQ",
            "dev-123",
            "office-mac",
            "Which database",
            "Pick a database",
        ] {
            assert!(!sent.contains(leak), "{leak} leaked into {sent}");
        }
    }

    #[test]
    fn a_value_that_is_no_plain_version_is_unknown() {
        for bad in [
            SECRET,
            "https://forge.example/x",
            "/Users/someone/.config",
            "1.2.3 token=abc",
            "",
            "1..2",
            "1.2.3-",
            "12345678901234567890123456789012345",
        ] {
            let report = args(serde_json::json!({
                "id": "0f8e6c2a-1b3d", "text": "Hi", "client": "app", "app_version": bad,
            }));
            let message = phone_message(&report, bad);
            assert_eq!(message.app_version, "unknown", "{bad}");
            assert!(
                message.message.contains("Phone app version: unknown"),
                "{bad}"
            );
            assert!(
                message.message.ends_with("Desktop app version: unknown"),
                "{bad}"
            );
        }
        for good in ["1.0.0", "0.9.0-beta.2", "2026.11.25", "1.2.3+42"] {
            assert_eq!(plain_version(Some(good)), good);
        }
    }

    #[test]
    fn the_page_in_a_browser_names_no_app_version_and_unknown_values_fall_back() {
        let report = args(serde_json::json!({
            "id": "0f8e6c2a-1b3d", "text": "Idea", "system": "palmos", "client": "fridge",
            "email": " me@example.org ",
        }));
        let message = phone_message(&report, "0.9.0");
        assert_eq!(
            message.message,
            "Idea\n\nTechnical details:\nSent from: phone page in a browser\n\
             Phone system: other\nDesktop app version: 0.9.0"
        );
        assert_eq!(message.app_version, "0.9.0");
        assert_eq!(message.email.as_deref(), Some("me@example.org"));
        assert!(!message.anonymous);
    }

    #[test]
    fn the_message_passes_the_relay_checks() {
        let report = args(serde_json::json!({
            "id": "0f8e6c2a-1b3d-4e5f-8a9b-0c1d2e3f4a5b", "category": "idea", "text": "More, please",
            "app_version": "1.0.0", "system": "ios", "client": "app",
        }));
        let config =
            crate::feedback::RelayConfig::parse("https://relay.example", "gitoodo").unwrap();
        assert_eq!(
            crate::feedback::check(&config, &phone_message(&report, "0.9.0")),
            Ok(())
        );
    }
}
