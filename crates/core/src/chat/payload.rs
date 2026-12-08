//! Pure payload formatting per chat service.

use super::ChatKind;
use serde_json::{Value, json};

/// Longest question text sent along, in characters.
pub const MAX_TEXT_CHARS: usize = 500;

/// What a notification says: repo, title, due date and a link to the issue. `text` is filled
/// only when the user opted in to sending the question text. `mention` is the chat handle of
/// the person asked (#706), written in the service's mention syntax; `items` are the lines of a
/// digest.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Message {
    pub title: String,
    pub repo: Option<String>,
    pub deadline: Option<String>,
    pub link: Option<String>,
    pub text: Option<String>,
    pub mention: Option<String>,
    pub items: Vec<DigestItem>,
}

/// One question in a digest: title, repo, link and the handle of the person asked. Never the
/// question text.
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct DigestItem {
    pub title: String,
    pub repo: String,
    pub link: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mention: Option<String>,
}

/// Most items a digest lists; the rest is counted.
pub const MAX_DIGEST_ITEMS: usize = 20;

/// Longest chat handle accepted.
pub const MAX_HANDLE_CHARS: usize = 128;

/// A chat handle as configured, or `None` when it cannot be used safely: blank, too long, or
/// with whitespace, control characters or markup (`<`, `>`, `&`, `"`, `|`).
#[must_use]
pub fn clean_handle(handle: &str) -> Option<String> {
    let handle = handle.trim();
    let ok = !handle.is_empty()
        && handle.chars().count() <= MAX_HANDLE_CHARS
        && !handle.chars().any(|c| {
            c.is_whitespace() || c.is_control() || matches!(c, '<' | '>' | '&' | '"' | '|')
        });
    ok.then(|| handle.to_owned())
}

/// Slack: a member id (`U…`, `W…`) or a user group id (`S…`) becomes a real mention; anything
/// else stays readable text with a leading `@`.
fn slack_mention(handle: &str) -> String {
    let id_like = |rest: &str| {
        !rest.is_empty()
            && rest
                .chars()
                .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit())
    };
    if let Some(rest) = handle.strip_prefix('S').filter(|r| id_like(r)) {
        format!("<!subteam^S{rest}>")
    } else if handle.starts_with(['U', 'W']) && id_like(&handle[1..]) {
        format!("<@{handle}>")
    } else {
        format!("@{}", handle.trim_start_matches('@'))
    }
}

/// Matrix: a user id `@user:server` links to the user (a "pill"); anything else is text.
fn matrix_mention(handle: &str) -> (String, String) {
    if handle.starts_with('@') && handle.contains(':') {
        (
            handle.to_owned(),
            format!(
                "<a href=\"https://matrix.to/#/{}\">{}</a>",
                escape_html(handle),
                escape_html(handle)
            ),
        )
    } else {
        let text = format!("@{}", handle.trim_start_matches('@'));
        let html = escape_html(&text);
        (text, html)
    }
}

/// Teams: `<at>handle</at>` with a mention entity; the handle is the user's sign-in address
/// (UPN) or Entra object id.
fn teams_entity(handle: &str) -> Value {
    json!({
        "type": "mention",
        "text": format!("<at>{handle}</at>"),
        "mentioned": { "id": handle, "name": handle }
    })
}

/// Labels in the user's language, pushed by the UI; English until then.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChatTexts {
    /// Label of the repository line.
    pub repo: String,
    /// Label of the due-date line.
    pub due: String,
    /// Title of the open-link action.
    pub open: String,
    /// Summary title for questions beyond the per-poll limit; `{count}` is replaced.
    pub more: String,
    /// Title of the test message.
    pub test_title: String,
    /// Title of the daily digest; `{count}` is replaced.
    pub digest: String,
    /// Title of the message about a forwarded question; `{title}` is replaced.
    pub forwarded: String,
    /// Digits 0 to 9 of the UI language, for counts.
    pub digits: String,
}

impl ChatTexts {
    /// Digest title for `count` questions.
    #[must_use]
    pub fn digest_title(&self, count: usize) -> String {
        let number = crate::digits::localize_digits(&count.to_string(), &self.digits);
        self.digest.replace("{count}", &number)
    }

    /// Summary title for `count` further questions.
    #[must_use]
    pub fn more_title(&self, count: usize) -> String {
        let number = crate::digits::localize_digits(&count.to_string(), &self.digits);
        self.more.replace("{count}", &number)
    }
}

impl Default for ChatTexts {
    fn default() -> Self {
        Self {
            repo: "Repo".into(),
            due: "Due".into(),
            open: "Open".into(),
            more: "More questions waiting: {count}".into(),
            test_title: "Gitoodo test message".into(),
            digest: "Questions waiting today: {count}".into(),
            forwarded: "Question forwarded: {title}".into(),
            digits: "0123456789".into(),
        }
    }
}

/// Cuts `text` to [`MAX_TEXT_CHARS`] characters, marking the cut.
#[must_use]
pub fn truncate(text: &str) -> String {
    if text.chars().count() <= MAX_TEXT_CHARS {
        return text.to_owned();
    }
    let mut cut: String = text.chars().take(MAX_TEXT_CHARS).collect();
    cut.push('\u{2026}');
    cut
}

fn escape_slack(value: &str) -> String {
    value
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

fn escape_html(value: &str) -> String {
    escape_slack(value).replace('"', "&quot;")
}

fn slack(msg: &Message, texts: &ChatTexts) -> Value {
    let title = escape_slack(&msg.title);
    let mut lines: Vec<String> = msg
        .mention
        .as_deref()
        .map(slack_mention)
        .into_iter()
        .collect();
    lines.push(match &msg.link {
        Some(link) => format!(
            "*<{}|{title}>*",
            link.replace('|', "%7C").replace('>', "%3E")
        ),
        None => format!("*{title}*"),
    });
    if let Some(repo) = &msg.repo {
        lines.push(format!(
            "{}: {}",
            escape_slack(&texts.repo),
            escape_slack(repo)
        ));
    }
    for item in msg.items.iter().take(MAX_DIGEST_ITEMS) {
        let mut line = format!(
            "\u{2022} <{}|{}> ({})",
            item.link.replace('|', "%7C").replace('>', "%3E"),
            escape_slack(&item.title),
            escape_slack(&item.repo)
        );
        if let Some(handle) = &item.mention {
            line.push(' ');
            line.push_str(&slack_mention(handle));
        }
        lines.push(line);
    }
    if msg.items.len() > MAX_DIGEST_ITEMS {
        lines.push(format!("+{}", msg.items.len() - MAX_DIGEST_ITEMS));
    }
    if let Some(deadline) = &msg.deadline {
        lines.push(format!(
            "{}: {}",
            escape_slack(&texts.due),
            escape_slack(deadline)
        ));
    }
    if let Some(text) = &msg.text {
        lines.push(format!("> {}", escape_slack(text).replace('\n', "\n> ")));
    }
    json!({ "text": lines.join("\n") })
}

fn teams(msg: &Message, texts: &ChatTexts) -> Value {
    let mut body = Vec::new();
    let mut entities: Vec<Value> = Vec::new();
    let mut mention = |handle: &str| {
        let entity = teams_entity(handle);
        if !entities.contains(&entity) {
            entities.push(entity);
        }
        format!("<at>{handle}</at>")
    };
    if let Some(handle) = &msg.mention {
        body.push(json!({ "type": "TextBlock", "text": mention(handle), "wrap": true }));
    }
    body.push(json!({
        "type": "TextBlock", "text": msg.title, "weight": "Bolder", "wrap": true
    }));
    for item in msg.items.iter().take(MAX_DIGEST_ITEMS) {
        let mut line = format!(
            "- [{}]({}) ({})",
            item.title.replace(['[', ']'], ""),
            item.link.replace(['(', ')', ' '], ""),
            item.repo
        );
        if let Some(handle) = &item.mention {
            line.push(' ');
            line.push_str(&mention(handle));
        }
        body.push(json!({ "type": "TextBlock", "text": line, "wrap": true }));
    }
    if msg.items.len() > MAX_DIGEST_ITEMS {
        body.push(json!({
            "type": "TextBlock", "text": format!("+{}", msg.items.len() - MAX_DIGEST_ITEMS)
        }));
    }
    let facts: Vec<Value> = [(&texts.repo, &msg.repo), (&texts.due, &msg.deadline)]
        .into_iter()
        .filter_map(|(name, value)| value.as_ref().map(|v| json!({ "title": name, "value": v })))
        .collect();
    if !facts.is_empty() {
        body.push(json!({ "type": "FactSet", "facts": facts }));
    }
    if let Some(text) = &msg.text {
        body.push(json!({ "type": "TextBlock", "text": text, "wrap": true }));
    }
    let actions: Vec<Value> = msg
        .link
        .iter()
        .map(|link| json!({ "type": "Action.OpenUrl", "title": texts.open, "url": link }))
        .collect();
    let mut content = json!({
        "$schema": "http://adaptivecards.io/schemas/adaptive-card.json",
        "type": "AdaptiveCard",
        "version": "1.4",
        "body": body,
        "actions": actions,
    });
    if !entities.is_empty() {
        content["msteams"] = json!({ "entities": entities });
    }
    json!({
        "type": "message",
        "attachments": [{
            "contentType": "application/vnd.microsoft.card.adaptive",
            "contentUrl": null,
            "content": content,
        }]
    })
}

fn matrix(msg: &Message, texts: &ChatTexts) -> Value {
    let mut plain = Vec::new();
    let mut html = Vec::new();
    if let Some(handle) = &msg.mention {
        let (text, rich) = matrix_mention(handle);
        plain.push(text);
        html.push(rich);
    }
    plain.push(msg.title.clone());
    html.push(match &msg.link {
        Some(link) => format!(
            "<b><a href=\"{}\">{}</a></b>",
            escape_html(link),
            escape_html(&msg.title)
        ),
        None => format!("<b>{}</b>", escape_html(&msg.title)),
    });
    for item in msg.items.iter().take(MAX_DIGEST_ITEMS) {
        let mut text = format!("\u{2022} {} ({}) {}", item.title, item.repo, item.link);
        let mut rich = format!(
            "\u{2022} <a href=\"{}\">{}</a> ({})",
            escape_html(&item.link),
            escape_html(&item.title),
            escape_html(&item.repo)
        );
        if let Some(handle) = &item.mention {
            let (t, r) = matrix_mention(handle);
            text.push(' ');
            text.push_str(&t);
            rich.push(' ');
            rich.push_str(&r);
        }
        plain.push(text);
        html.push(rich);
    }
    if msg.items.len() > MAX_DIGEST_ITEMS {
        let more = format!("+{}", msg.items.len() - MAX_DIGEST_ITEMS);
        plain.push(more.clone());
        html.push(more);
    }
    if let Some(repo) = &msg.repo {
        plain.push(format!("{}: {repo}", texts.repo));
        html.push(format!(
            "{}: {}",
            escape_html(&texts.repo),
            escape_html(repo)
        ));
    }
    if let Some(deadline) = &msg.deadline {
        plain.push(format!("{}: {deadline}", texts.due));
        html.push(format!(
            "{}: {}",
            escape_html(&texts.due),
            escape_html(deadline)
        ));
    }
    if let Some(text) = &msg.text {
        plain.push(text.clone());
        html.push(escape_html(text).replace('\n', "<br>"));
    }
    if let Some(link) = &msg.link {
        plain.push(link.clone());
    }
    json!({ "text": plain.join("\n"), "html": html.join("<br>") })
}

/// The JSON body to post for `kind`.
#[must_use]
pub fn format_payload(kind: ChatKind, msg: &Message, texts: &ChatTexts) -> Value {
    match kind {
        ChatKind::Slack => slack(msg, texts),
        ChatKind::Teams => teams(msg, texts),
        ChatKind::Matrix => matrix(msg, texts),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn full() -> Message {
        Message {
            title: "Deploy <now> & go".into(),
            repo: Some("org/repo".into()),
            deadline: Some("2026-12-01".into()),
            link: Some("https://forge.test/org/repo/issues/7".into()),
            text: Some("Which\nregion?".into()),
            ..Message::default()
        }
    }

    #[test]
    fn slack_uses_mrkdwn_with_escaping_and_link() {
        let v = format_payload(ChatKind::Slack, &full(), &ChatTexts::default());
        let text = v["text"].as_str().unwrap();
        assert!(
            text.starts_with(
                "*<https://forge.test/org/repo/issues/7|Deploy &lt;now&gt; &amp; go>*"
            )
        );
        assert!(text.contains("Repo: org/repo"));
        assert!(text.contains("Due: 2026-12-01"));
        assert!(text.contains("> Which\n> region?"));
    }

    #[test]
    fn teams_builds_an_adaptive_card_with_open_action() {
        let v = format_payload(ChatKind::Teams, &full(), &ChatTexts::default());
        let card = &v["attachments"][0];
        assert_eq!(
            card["contentType"],
            "application/vnd.microsoft.card.adaptive"
        );
        let content = &card["content"];
        assert_eq!(content["type"], "AdaptiveCard");
        assert_eq!(content["body"][0]["text"], "Deploy <now> & go");
        assert_eq!(content["body"][1]["facts"][0]["value"], "org/repo");
        assert_eq!(content["body"][2]["text"], "Which\nregion?");
        assert_eq!(
            content["actions"][0]["url"],
            "https://forge.test/org/repo/issues/7"
        );
    }

    #[test]
    fn labels_follow_the_pushed_language() {
        let texts = ChatTexts {
            repo: "Repositorio".into(),
            due: "Plazo".into(),
            open: "Abrir".into(),
            ..ChatTexts::default()
        };
        let slack = format_payload(ChatKind::Slack, &full(), &texts);
        assert!(
            slack["text"]
                .as_str()
                .unwrap()
                .contains("Plazo: 2026-12-01")
        );
        let teams = format_payload(ChatKind::Teams, &full(), &texts);
        let content = &teams["attachments"][0]["content"];
        assert_eq!(content["body"][1]["facts"][0]["title"], "Repositorio");
        assert_eq!(content["actions"][0]["title"], "Abrir");
        let matrix = format_payload(ChatKind::Matrix, &full(), &texts);
        assert!(
            matrix["html"]
                .as_str()
                .unwrap()
                .contains("Repositorio: org/repo")
        );
    }

    #[test]
    fn mentions_use_each_services_syntax() {
        let with = |handle: &str| Message {
            mention: Some(handle.into()),
            ..full()
        };
        let slack = |handle: &str| {
            format_payload(ChatKind::Slack, &with(handle), &ChatTexts::default())["text"]
                .as_str()
                .unwrap()
                .lines()
                .next()
                .unwrap()
                .to_owned()
        };
        assert_eq!(slack("U012AB3CD"), "<@U012AB3CD>");
        assert_eq!(slack("W0ABC"), "<@W0ABC>");
        assert_eq!(slack("S0TEAM"), "<!subteam^S0TEAM>");
        assert_eq!(slack("@maik"), "@maik");

        let teams = format_payload(
            ChatKind::Teams,
            &with("maik@example.com"),
            &ChatTexts::default(),
        );
        let content = &teams["attachments"][0]["content"];
        assert_eq!(content["body"][0]["text"], "<at>maik@example.com</at>");
        let entity = &content["msteams"]["entities"][0];
        assert_eq!(entity["type"], "mention");
        assert_eq!(entity["text"], "<at>maik@example.com</at>");
        assert_eq!(entity["mentioned"]["id"], "maik@example.com");

        let matrix = format_payload(
            ChatKind::Matrix,
            &with("@maik:matrix.org"),
            &ChatTexts::default(),
        );
        assert!(
            matrix["text"]
                .as_str()
                .unwrap()
                .starts_with("@maik:matrix.org\n")
        );
        assert!(matrix["html"].as_str().unwrap().starts_with(
            "<a href=\"https://matrix.to/#/@maik:matrix.org\">@maik:matrix.org</a><br>"
        ));
        // Without a mention nothing is added.
        let plain = format_payload(ChatKind::Teams, &full(), &ChatTexts::default());
        assert!(plain["attachments"][0]["content"].get("msteams").is_none());
    }

    #[test]
    fn handles_with_markup_or_spaces_are_refused() {
        assert_eq!(clean_handle(" U012 "), Some("U012".into()));
        for bad in ["", "two words", "<@U1>", "a&b", "a|b", "a\u{7}b"] {
            assert_eq!(clean_handle(bad), None, "{bad:?}");
        }
        assert_eq!(clean_handle(&"x".repeat(MAX_HANDLE_CHARS + 1)), None);
    }

    #[test]
    fn a_digest_lists_titles_links_and_mentions_but_no_text() {
        let items: Vec<DigestItem> = (1..=MAX_DIGEST_ITEMS + 2)
            .map(|n| DigestItem {
                title: format!("Q{n}"),
                repo: "org/repo".into(),
                link: format!("https://forge.test/org/repo/issues/{n}"),
                mention: (n == 1).then(|| "U1".into()),
            })
            .collect();
        let msg = Message {
            title: ChatTexts::default().digest_title(items.len()),
            items,
            ..Message::default()
        };
        let slack = format_payload(ChatKind::Slack, &msg, &ChatTexts::default());
        let text = slack["text"].as_str().unwrap();
        assert!(text.starts_with("*Questions waiting today: 22*"));
        assert!(text.contains("<https://forge.test/org/repo/issues/1|Q1> (org/repo) <@U1>"));
        assert!(!text.contains("|Q21>"));
        assert!(text.ends_with("+2"));
        let teams = format_payload(ChatKind::Teams, &msg, &ChatTexts::default());
        let content = &teams["attachments"][0]["content"];
        assert_eq!(content["msteams"]["entities"].as_array().unwrap().len(), 1);
        let matrix = format_payload(ChatKind::Matrix, &msg, &ChatTexts::default());
        assert!(
            matrix["text"]
                .as_str()
                .unwrap()
                .contains("Q2 (org/repo) https://forge.test/org/repo/issues/2")
        );
    }

    #[test]
    fn matrix_sends_text_and_escaped_html() {
        let v = format_payload(ChatKind::Matrix, &full(), &ChatTexts::default());
        assert!(v["text"].as_str().unwrap().contains("Deploy <now> & go"));
        assert!(v["text"].as_str().unwrap().ends_with("issues/7"));
        let html = v["html"].as_str().unwrap();
        assert!(html.contains("<a href=\"https://forge.test/org/repo/issues/7\">"));
        assert!(html.contains("Deploy &lt;now&gt; &amp; go"));
        assert!(html.contains("Which<br>region?"));
    }

    #[test]
    fn optional_parts_are_left_out_and_text_is_cut() {
        let msg = Message {
            title: "t".into(),
            ..Message::default()
        };
        for kind in [ChatKind::Slack, ChatKind::Teams, ChatKind::Matrix] {
            let s = format_payload(kind, &msg, &ChatTexts::default()).to_string();
            assert!(!s.contains("Repo") && !s.contains("Due"), "{s}");
        }
        let long = "x".repeat(MAX_TEXT_CHARS + 50);
        assert_eq!(truncate(&long).chars().count(), MAX_TEXT_CHARS + 1);
        assert_eq!(truncate("short"), "short");
    }
}
