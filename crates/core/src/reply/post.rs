//! Reading the origin issue and posting the reply there (#1853), with the account of the app that
//! reaches the origin's forge; then a note on the internal issue that links the posted reply, so
//! the history stays in one place. The note carries the automation marker, so nothing reads it as
//! the person's answer (`docs/question-format.md`, "Gitoodo comments"), and the reply marker
//! [`REPLY_MARKER`], so the reminder at the end (#2066, `reminder`) knows the reporter got an
//! answer. An e-mail reply (#2066) leaves the same note once the person says it is sent;
//! "No reply needed" leaves a short note with [`NO_REPLY_MARKER`].

use crate::answer::{AnswerError, find_repo};
use crate::authorship::AUTO_MARKER;
use crate::forge::ForgeAdapter;
use crate::forge_language::Locale;
use crate::model::{Comment, ForgeKind, Issue, IssueKind, Repo};
use crate::sync::SnapshotError;

/// The origin repository as the account's API addresses it. GitHub, Forgejo and Gitea address a
/// repository by its path, so one the account does not own works too; GitLab needs the project's
/// id and finds it among the account's projects.
///
/// # Errors
/// The snapshot's error categories; GitLab: not found when the account does not list it.
pub async fn origin_repo(
    adapter: &dyn ForgeAdapter,
    kind: ForgeKind,
    path: &str,
) -> Result<Repo, AnswerError> {
    if kind == ForgeKind::GitLab {
        return Ok(find_repo(adapter, path).await?);
    }
    let (owner, _) = path
        .split_once('/')
        .ok_or_else(|| AnswerError::Invalid("not a repository path".into()))?;
    Ok(Repo {
        full_name: path.to_owned(),
        owner: owner.to_owned(),
        forge_id: 0,
        html_url: String::new(),
        size_kb: None,
    })
}

/// The origin issue and its comments, oldest first.
///
/// # Errors
/// The snapshot's error categories.
pub async fn read_origin(
    adapter: &dyn ForgeAdapter,
    kind: ForgeKind,
    path: &str,
    number: u64,
) -> Result<(Issue, Vec<Comment>), AnswerError> {
    read_item(adapter, kind, path, number, IssueKind::Issue).await
}

/// The issue or pull request (`item`) and its comments, oldest first (#2368).
///
/// # Errors
/// The snapshot's error categories.
pub async fn read_item(
    adapter: &dyn ForgeAdapter,
    kind: ForgeKind,
    path: &str,
    number: u64,
    item: IssueKind,
) -> Result<(Issue, Vec<Comment>), AnswerError> {
    let repo = origin_repo(adapter, kind, path).await?;
    let issue = match adapter.get_issue(&repo, number, item).await {
        Ok(issue) => issue,
        Err(err) => return Err(SnapshotError::from_forge(err, adapter).await.into()),
    };
    match adapter.list_comments(&repo, number, item).await {
        Ok(comments) => Ok((issue, comments)),
        Err(err) => Err(SnapshotError::from_forge(err, adapter).await.into()),
    }
}

/// Posts `body` on the origin issue, exactly as the person wrote and confirmed it.
///
/// # Errors
/// [`AnswerError::Invalid`] for an empty reply, else the snapshot's error categories.
pub async fn post_reply(
    adapter: &dyn ForgeAdapter,
    kind: ForgeKind,
    path: &str,
    number: u64,
    body: &str,
) -> Result<Comment, AnswerError> {
    post_on_item(adapter, kind, path, number, IssueKind::Issue, body).await
}

/// Posts `body` on the issue or pull request (`item`), exactly as the person wrote and confirmed
/// it (#2368).
///
/// # Errors
/// [`AnswerError::Invalid`] for an empty reply, else the snapshot's error categories.
pub async fn post_on_item(
    adapter: &dyn ForgeAdapter,
    kind: ForgeKind,
    path: &str,
    number: u64,
    item: IssueKind,
    body: &str,
) -> Result<Comment, AnswerError> {
    if body.trim().is_empty() {
        return Err(AnswerError::Invalid("the reply is empty".into()));
    }
    let repo = origin_repo(adapter, kind, path).await?;
    match adapter.post_comment(&repo, number, item, body).await {
        Ok(comment) => Ok(comment),
        Err(err) => Err(SnapshotError::from_forge(err, adapter).await.into()),
    }
}

/// Marks a note that records a reply to the reporter (#2066).
pub const REPLY_MARKER: &str = "<!-- gitoodo:reply -->";
/// Marks a note that records that no reply is needed (#2066).
pub const NO_REPLY_MARKER: &str = "<!-- gitoodo:reply none -->";

/// Whether `body` is Gitoodo's note that the reporter got a reply or needs none: the reply
/// markers, or a note written before them (automated, the reply folded under its label).
#[must_use]
pub fn is_reply_note(body: &str) -> bool {
    if !crate::authorship::is_automated(body) {
        return false;
    }
    body.contains(REPLY_MARKER)
        || body.contains(NO_REPLY_MARKER)
        || Locale::ALL
            .iter()
            .any(|l| body.contains(&format!("<summary>{}</summary>", reply_label(*l))))
}

fn note_lead(locale: Locale, reporter: Option<&str>, url: &str) -> String {
    match (locale, reporter) {
        (Locale::De, Some(r)) => format!("Antwort an `@{r}` im Ursprungs-Issue gepostet: {url}"),
        (Locale::De, None) => format!("Antwort im Ursprungs-Issue gepostet: {url}"),
        (Locale::Es, Some(r)) => {
            format!("Respuesta a `@{r}` publicada en el issue original: {url}")
        }
        (Locale::Es, None) => format!("Respuesta publicada en el issue original: {url}"),
        (Locale::Ar, Some(r)) => format!("نُشر الرد على `@{r}` في المشكلة الأصلية: {url}"),
        (Locale::Ar, None) => format!("نُشر الرد في المشكلة الأصلية: {url}"),
        (Locale::Hi, Some(r)) => format!("मूल इश्यू पर `@{r}` को जवाब पोस्ट किया गया: {url}"),
        (Locale::Hi, None) => format!("मूल इश्यू पर जवाब पोस्ट किया गया: {url}"),
        (Locale::ZhHans, Some(r)) => format!("已在原始问题中回复 `@{r}`：{url}"),
        (Locale::ZhHans, None) => format!("已在原始问题中回复：{url}"),
        (Locale::En, Some(r)) => format!("Replied to `@{r}` on the original issue: {url}"),
        (Locale::En, None) => format!("Replied on the original issue: {url}"),
    }
}

fn reply_label(locale: Locale) -> &'static str {
    match locale {
        Locale::De => "Text der Antwort",
        Locale::Es => "Texto de la respuesta",
        Locale::Ar => "نص الرد",
        Locale::Hi => "जवाब का पाठ",
        Locale::ZhHans => "回复内容",
        Locale::En => "Text of the reply",
    }
}

/// The note on the internal issue: a line linking the posted reply, the reply itself folded away
/// in a code block (so its mentions ping nobody on the internal forge and no marker in it counts)
/// and the automation marker.
#[must_use]
pub fn note_body(locale: Locale, reporter: Option<&str>, posted_url: &str, reply: &str) -> String {
    let reporter = reporter.filter(|r| {
        !r.is_empty()
            && r.chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
    });
    folded_note(&note_lead(locale, reporter, posted_url), locale, reply)
}

fn folded_note(lead: &str, locale: Locale, reply: &str) -> String {
    // A reply the person wrote on the forge directly comes without its text: the link says where.
    if reply.trim().is_empty() {
        return format!("{lead}\n\n{REPLY_MARKER}\n{AUTO_MARKER}");
    }
    let reply = reply.trim().replace("<!--", "&lt;!--");
    let longest = reply.split(|c| c != '`').map(str::len).max().unwrap_or(0);
    let fence = "`".repeat(longest.max(2) + 1);
    format!(
        "{lead}\n\n<details>\n<summary>{}</summary>\n\n{fence}text\n{reply}\n{fence}\n\n</details>\n\n{REPLY_MARKER}\n{AUTO_MARKER}",
        reply_label(locale),
    )
}

fn mail_lead(locale: Locale, name: Option<&str>) -> String {
    match (locale, name) {
        (Locale::De, Some(n)) => format!("Antwort per E-Mail an {n} gesendet."),
        (Locale::De, None) => "Antwort per E-Mail an die meldende Person gesendet.".to_owned(),
        (Locale::Es, Some(n)) => format!("Respuesta enviada por correo a {n}."),
        (Locale::Es, None) => "Respuesta enviada por correo a quien lo notificó.".to_owned(),
        (Locale::Ar, Some(n)) => format!("أُرسل الرد بالبريد الإلكتروني إلى {n}."),
        (Locale::Ar, None) => "أُرسل الرد بالبريد الإلكتروني إلى المُبلِّغ.".to_owned(),
        (Locale::Hi, Some(n)) => format!("{n} को ईमेल से जवाब भेजा गया।"),
        (Locale::Hi, None) => "रिपोर्ट करने वाले को ईमेल से जवाब भेजा गया।".to_owned(),
        (Locale::ZhHans, Some(n)) => format!("已通过电子邮件回复 {n}。"),
        (Locale::ZhHans, None) => "已通过电子邮件回复报告者。".to_owned(),
        (Locale::En, Some(n)) => format!("Replied to {n} by e-mail."),
        (Locale::En, None) => "Replied to the reporter by e-mail.".to_owned(),
    }
}

/// The note on the internal issue after the person sent the reply by e-mail (#2066): who got it
/// (by the written name, never the address), the reply folded away, the markers.
#[must_use]
pub fn mail_note_body(locale: Locale, name: Option<&str>, reply: &str) -> String {
    let name = name
        .map(|n| n.split_whitespace().collect::<Vec<_>>().join(" "))
        .filter(|n| {
            !n.is_empty()
                && !n.contains('@')
                && n.chars().count() <= 80
                && n.chars().all(|c| c.is_alphanumeric() || " -.'".contains(c))
        });
    folded_note(&mail_lead(locale, name.as_deref()), locale, reply)
}

/// The note "No reply needed" (#2066): ends the reminder to reply.
#[must_use]
pub fn no_reply_body(locale: Locale) -> String {
    let text = match locale {
        Locale::De => "Keine Antwort an die meldende Person nötig.",
        Locale::Es => "No es necesario responder a quien lo notificó.",
        Locale::Ar => "لا حاجة إلى الرد على المُبلِّغ.",
        Locale::Hi => "रिपोर्ट करने वाले को जवाब देने की ज़रूरत नहीं।",
        Locale::ZhHans => "无需回复报告者。",
        Locale::En => "No reply to the reporter needed.",
    };
    format!("{text}\n\n{NO_REPLY_MARKER}\n{AUTO_MARKER}")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::authorship::is_automated;
    use crate::forge::ForgeError;
    use crate::model::User;
    use async_trait::async_trait;
    use std::sync::Mutex;

    /// Records posts; `fail` makes every write fail with that status.
    #[derive(Default)]
    struct Forge {
        posts: Mutex<Vec<(String, u64, String)>>,
        fail: Option<u16>,
    }

    #[async_trait]
    impl ForgeAdapter for Forge {
        async fn current_user(&self) -> Result<User, ForgeError> {
            Ok(User {
                login: "me".into(),
                display_name: None,
                avatar_url: None,
            })
        }
        async fn missing_scopes(&self) -> Result<Vec<String>, ForgeError> {
            Ok(Vec::new())
        }
        async fn list_repos(&self) -> Result<Vec<Repo>, ForgeError> {
            Ok(Vec::new())
        }
        async fn list_issues(
            &self,
            _: &Repo,
            _: &crate::model::IssueQuery,
        ) -> Result<Vec<Issue>, ForgeError> {
            Ok(Vec::new())
        }
        async fn get_issue(&self, _: &Repo, _: u64, _: IssueKind) -> Result<Issue, ForgeError> {
            Err(ForgeError::NotFound)
        }
        async fn list_comments(
            &self,
            _: &Repo,
            _: u64,
            _: IssueKind,
        ) -> Result<Vec<Comment>, ForgeError> {
            Ok(Vec::new())
        }
        async fn close_issue(&self, _: &Repo, _: u64, _: IssueKind) -> Result<(), ForgeError> {
            Ok(())
        }
        async fn label_counts(
            &self,
            _: &Repo,
            _: &[String],
        ) -> Result<Vec<crate::model::LabelCount>, ForgeError> {
            Ok(Vec::new())
        }
        async fn post_comment(
            &self,
            repo: &Repo,
            number: u64,
            _: IssueKind,
            body: &str,
        ) -> Result<Comment, ForgeError> {
            if let Some(status) = self.fail {
                return Err(ForgeError::Rejected {
                    status,
                    message: "blocked".into(),
                });
            }
            self.posts
                .lock()
                .unwrap()
                .push((repo.full_name.clone(), number, body.to_owned()));
            Ok(Comment {
                id: 9,
                author: "me".into(),
                body: body.to_owned(),
                created_at: time::OffsetDateTime::UNIX_EPOCH,
                html_url: format!(
                    "https://github.com/{}/issues/{number}#issuecomment-9",
                    repo.full_name
                ),
            })
        }
    }

    #[tokio::test]
    async fn the_reply_goes_to_the_origin_repository_by_its_path() {
        let forge = Forge::default();
        let posted = post_reply(&forge, ForgeKind::GitHub, "acme/widget", 164, "Thanks!")
            .await
            .unwrap();
        assert!(
            posted
                .html_url
                .ends_with("acme/widget/issues/164#issuecomment-9")
        );
        assert_eq!(
            forge.posts.lock().unwrap().as_slice(),
            [("acme/widget".to_owned(), 164, "Thanks!".to_owned())]
        );
        let empty = post_reply(&forge, ForgeKind::GitHub, "acme/widget", 164, "  ").await;
        assert!(matches!(empty, Err(AnswerError::Invalid(_))));
    }

    #[tokio::test]
    async fn a_refusal_of_the_forge_is_returned() {
        let forge = Forge {
            fail: Some(403),
            ..Forge::default()
        };
        let err = post_reply(&forge, ForgeKind::Gitea, "acme/widget", 1, "Hi")
            .await
            .unwrap_err();
        assert!(matches!(err, AnswerError::Forge(_)), "{err:?}");
        // GitLab needs the project among the account's: none listed, nothing posted.
        let gitlab = post_reply(&Forge::default(), ForgeKind::GitLab, "g/p", 1, "Hi").await;
        assert!(gitlab.is_err());
    }

    #[test]
    fn the_note_links_the_reply_and_is_marked_as_gitoodo_s() {
        let note = note_body(
            Locale::De,
            Some("octo-reporter"),
            "https://github.com/acme/widget/issues/164#issuecomment-9",
            "Hi @octo-reporter, fixed. ```code``` <!-- gitoodo:answer v2 -->",
        );
        assert!(note.starts_with("Antwort an `@octo-reporter` im Ursprungs-Issue gepostet: https://github.com/acme/widget/issues/164#issuecomment-9"));
        assert!(note.ends_with(AUTO_MARKER));
        assert!(is_automated(&note));
        assert!(!note.contains("<!-- gitoodo:answer"));
        assert!(note.contains("````text\n"));
        let plain = note_body(Locale::En, Some("x y"), "u", "Hi");
        assert!(plain.starts_with("Replied on the original issue: u"));
    }

    #[test]
    fn e_mail_and_no_reply_notes_end_the_reminder() {
        let mail = mail_note_body(Locale::De, Some("Ana Lima"), "Hallo Ana,\n\nbehoben.");
        assert!(mail.starts_with("Antwort per E-Mail an Ana Lima gesendet."));
        assert!(mail.contains("Hallo Ana,\n\nbehoben."));
        assert!(is_reply_note(&mail) && is_automated(&mail));
        let address = mail_note_body(Locale::En, Some("ana@example.org"), "Hi");
        assert!(address.starts_with("Replied to the reporter by e-mail."));
        assert!(!address.contains("example.org"));
        let none = no_reply_body(Locale::Es);
        assert!(is_reply_note(&none) && none.contains(NO_REPLY_MARKER));
        assert!(is_reply_note(&note_body(Locale::Hi, None, "u", "x")));
        // A reply written on the forge directly is noted without a text.
        let bare = note_body(
            Locale::De,
            Some("ana"),
            "https://example.org/o/r/issues/1",
            " ",
        );
        assert!(is_reply_note(&bare) && !bare.contains("<details>"));
        assert!(bare.starts_with("Antwort an `@ana` im Ursprungs-Issue gepostet:"));
        // A note of #1853 without the marker still counts; a person's text never does.
        let old = "Replied on the original issue: u\n\n<details>\n<summary>Text of the reply</summary>\n\n```text\nHi\n```\n\n</details>\n\n<!-- gitoodo:auto -->";
        assert!(is_reply_note(old));
        assert!(!is_reply_note(
            "I replied by mail <!-- gitoodo:reply -->\n<!-- gitoodo:answer v2 x -->"
        ));
        assert!(!is_reply_note("Thanks, replied."));
    }
}
