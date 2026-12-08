//! Files attached to an issue (#1459): what a forge offers, the replies of its upload calls and
//! the links in an issue text that point to such files.
//!
//! - Gitea/Forgejo attach a file to an existing issue (`POST …/issues/{n}/assets`) and list the
//!   issue's files (`GET …/issues/{n}/assets`); the text links `/attachments/{uuid}`.
//! - GitLab keeps uploads per project (`POST /projects/:id/uploads`), before the issue exists;
//!   the text links `/uploads/{secret}/{name}`, read back with
//!   `GET /projects/:id/uploads/{secret}/{name}`.
//! - GitHub has no upload API for issue files; the app says so instead of offering them.

use serde::{Deserialize, Serialize};

/// When a forge can take an issue's files.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AttachmentSupport {
    /// No API for issue files (GitHub).
    None,
    /// Files go to the project before the issue exists (GitLab).
    BeforeIssue,
    /// Files go to an issue that already exists (Gitea, Forgejo).
    OnIssue,
}

/// A file on the forge that an issue text can link.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Attached {
    pub name: String,
    /// The address the issue text uses: a path on the forge (`/attachments/…`, `/uploads/…`).
    pub link: String,
}

/// One Gitea/Forgejo asset (`Attachment` in its API).
#[derive(Debug, Deserialize)]
pub(crate) struct GiteaAssetDto {
    pub name: String,
    pub browser_download_url: String,
}

impl GiteaAssetDto {
    /// The path of the download address, so the link is right whatever host name the forge
    /// reports for itself (its `ROOT_URL` can differ from the address the account uses).
    pub(crate) fn attached(self) -> Attached {
        let link = url::Url::parse(&self.browser_download_url)
            .map_or(self.browser_download_url, |u| u.path().to_owned());
        Attached {
            name: self.name,
            link,
        }
    }
}

/// GitLab's reply to an upload.
#[derive(Debug, Deserialize)]
pub(crate) struct GitLabUploadDto {
    pub alt: Option<String>,
    pub url: String,
}

/// The GitLab upload links (`/uploads/{secret}/{name}`) in `text`, each once, in order. The
/// secret is 32 hex digits; the name ends at `)`, a space or a quote.
#[must_use]
pub fn gitlab_upload_links(text: &str) -> Vec<(String, String)> {
    let mut found: Vec<(String, String)> = Vec::new();
    let mut rest = text;
    while let Some(at) = rest.find("/uploads/") {
        let after = &rest[at + "/uploads/".len()..];
        rest = after;
        let Some(slash) = after.find('/') else {
            continue;
        };
        let secret = &after[..slash];
        if secret.len() != 32 || !secret.bytes().all(|b| b.is_ascii_hexdigit()) {
            continue;
        }
        let name: String = after[slash + 1..]
            .chars()
            .take_while(|c| !matches!(c, ')' | ' ' | '"' | '\'' | '\n' | '\r' | '\t' | ']' | '>'))
            .collect();
        if name.is_empty() || name.contains('/') {
            continue;
        }
        let pair = (secret.to_owned(), name);
        if !found.contains(&pair) {
            found.push(pair);
        }
    }
    found
}

/// The file name in a GitLab upload link, decoded (`my%20shot.png` → `my shot.png`).
#[must_use]
pub fn decoded_name(name: &str) -> String {
    url::form_urlencoded::parse(format!("n={}", name.replace('+', "%2B")).as_bytes())
        .next()
        .map_or_else(|| name.to_owned(), |(_, v)| v.into_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gitea_asset_links_the_path_not_the_reported_host() {
        let dto: GiteaAssetDto = serde_json::from_str(
            r#"{"id":1,"name":"shot.png","browser_download_url":"http://NAS.local:3300/attachments/f43b"}"#,
        )
        .unwrap();
        assert_eq!(
            dto.attached(),
            Attached {
                name: "shot.png".into(),
                link: "/attachments/f43b".into()
            }
        );
        let sub: GiteaAssetDto = serde_json::from_str(
            r#"{"name":"a.pdf","browser_download_url":"https://h.example/git/attachments/9"}"#,
        )
        .unwrap();
        assert_eq!(sub.attached().link, "/git/attachments/9");
    }

    #[test]
    fn gitlab_links_are_found_once_and_need_a_secret() {
        let dir = "0123456789abcdef0123456789abcdef";
        let text = format!(
            "See ![shot](/uploads/{dir}/shot.png) and [log](/uploads/{dir}/run%20log.txt).\n\
             Again ![shot](/uploads/{dir}/shot.png); not /uploads/short/x.png nor /uploads/{dir}/"
        );
        assert_eq!(
            gitlab_upload_links(&text),
            vec![
                (dir.to_owned(), "shot.png".to_owned()),
                (dir.to_owned(), "run%20log.txt".to_owned()),
            ]
        );
        assert_eq!(decoded_name("run%20log.txt"), "run log.txt");
        assert_eq!(decoded_name("a+b.png"), "a+b.png");
    }
}
