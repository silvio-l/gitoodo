//! Where an issue was reported first (#1853): the origin issue a reply to the reporter goes to,
//! and the Gitoodo account that can write there.
//!
//! Three forms are recognised, in this order:
//! 1. a mirror line `Extern: <url>` (also `External:` or `Origin:`, with Markdown around it) that
//!    names an issue on GitHub, GitLab, Forgejo or Gitea;
//! 2. a pasted GitHub notice `<login> created an issue (owner/repo#N)` (or `opened`), which names
//!    the reporter, too;
//! 3. an e-mail address (#2066): a line `Extern: mailto:<address>` (the bug report form writes it
//!    next to its localized "Reported externally by …" line), or, in issues written before that
//!    line existed, the localized line itself in any of the six forge languages when it names an
//!    address. The reply then goes out as an e-mail the person sends themselves;
//! 4. none of these: the issue itself, when someone outside the team wrote it (not one of the
//!    app's accounts, not a trusted author, not a bot).
//!
//! A plain address elsewhere in the text is no origin: only the two lines above say who reported.

use crate::bug_report_texts::texts;
use crate::forge_language::Locale;
use crate::model::ForgeKind;
use crate::store::AccountConfig;
use serde::{Deserialize, Serialize};
use url::Url;

/// How the origin was found.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Found {
    /// An `Extern: <url>` line.
    ExternLine,
    /// A pasted `<login> created an issue (owner/repo#N)` notice.
    PastedNotice,
    /// The issue itself, written by someone outside the team.
    OwnIssue,
    /// An e-mail address of the reporter (#2066): the reply is an e-mail, not a comment.
    Email,
}

/// The issue a reply goes to.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Origin {
    /// Web address of the issue, without query or fragment.
    pub url: String,
    /// `scheme://host[:port]` of its forge.
    pub web: String,
    /// The path before the issue part: `owner/name`, GitLab `group/sub/project`, after a sub-path
    /// install's prefix where the forge runs below one.
    pub path: String,
    pub number: u64,
    /// GitLab's `/-/issues/N` form.
    pub gitlab: bool,
    /// The reporter's login, where known; for an e-mail origin the name written next to the
    /// address, else the address.
    pub reporter: Option<String>,
    pub found: Found,
    /// The reporter's e-mail address of an e-mail origin (then `url` is `mailto:<address>` and
    /// `web` and `path` are empty).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub email: Option<String>,
    /// A pull or merge request rather than an issue (#2368: a reply to any inquiry may answer
    /// on one).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub pull: bool,
}

impl Origin {
    /// The repository for display: `owner/name` (the last two path parts; GitLab: the whole path).
    #[must_use]
    pub fn repo(&self) -> String {
        if self.gitlab {
            return self.path.clone();
        }
        let parts: Vec<&str> = self.path.split('/').collect();
        parts[parts.len().saturating_sub(2)..].join("/")
    }

    /// The reporter's name for a greeting: the written name of an e-mail origin, the login else;
    /// `None` when only an address is known.
    #[must_use]
    pub fn greeting_name(&self) -> Option<&str> {
        self.reporter.as_deref().filter(|r| !r.contains('@'))
    }

    /// Host of the forge (lower case, without port).
    #[must_use]
    pub fn host(&self) -> String {
        Url::parse(&self.web)
            .ok()
            .and_then(|u| u.host_str().map(str::to_owned))
            .unwrap_or_default()
    }
}

/// The issue `text` addresses (`https://host/owner/name/issues/7`, GitLab
/// `https://host/group/project/-/issues/7`); `None` for anything else. Trailing punctuation is
/// ignored.
#[must_use]
pub fn parse_issue_url(text: &str) -> Option<Origin> {
    parse_item_url(text).filter(|o| !o.pull)
}

/// The issue or pull request `text` addresses (#2368): issues as [`parse_issue_url`], pull
/// requests as `…/pull/7` (GitHub), `…/pulls/7` (Forgejo, Gitea) or `…/-/merge_requests/7`
/// (GitLab). A path below the item (`/files`, `#comment`) is ignored.
#[must_use]
pub fn parse_item_url(text: &str) -> Option<Origin> {
    let text = text
        .trim()
        .trim_end_matches(['.', ',', ';', ')', '>', ']', '"', '\'']);
    let url = Url::parse(text).ok()?;
    if !matches!(url.scheme(), "http" | "https") || url.host_str().is_none() {
        return None;
    }
    let segments: Vec<&str> = url.path_segments()?.filter(|s| !s.is_empty()).collect();
    let at = segments
        .iter()
        .rposition(|s| matches!(*s, "issues" | "pull" | "pulls" | "merge_requests"))?;
    let kind = segments[at];
    let pull = kind != "issues";
    // An issue's address ends with its number; a pull request's may go on (`/files`).
    if at + 2 > segments.len() || (!pull && at + 2 != segments.len()) {
        return None;
    }
    let number: u64 = segments[at + 1].parse().ok().filter(|n| *n > 0)?;
    let gitlab = at >= 1 && segments[at - 1] == "-";
    if kind == "merge_requests" && !gitlab {
        return None;
    }
    let path_parts = &segments[..if gitlab { at - 1 } else { at }];
    if path_parts.len() < 2 || path_parts.iter().any(|p| !is_path_part(p)) {
        return None;
    }
    let web = url.origin().ascii_serialization();
    let path = path_parts.join("/");
    let marker = if gitlab {
        format!("-/{kind}")
    } else {
        kind.to_owned()
    };
    Some(Origin {
        url: format!("{web}/{path}/{marker}/{number}"),
        web,
        path,
        number,
        gitlab,
        reporter: None,
        found: Found::ExternLine,
        email: None,
        pull,
    })
}

/// The e-mail origin of `address` with the reporter's written `name`; `None` when `address` is
/// none. A `mailto:` prefix and a query are ignored.
#[must_use]
pub fn mail_origin(address: &str, name: Option<&str>) -> Option<Origin> {
    let address = address.trim();
    let address = address
        .get(..7)
        .filter(|p| p.eq_ignore_ascii_case("mailto:"))
        .map_or(address, |_| &address[7..]);
    let address = address.split('?').next().unwrap_or(address);
    if !is_email(address) {
        return None;
    }
    let name = name
        .map(|n| n.split_whitespace().collect::<Vec<_>>().join(" "))
        .filter(|n| !n.is_empty() && !n.contains('@') && n.chars().count() <= 80);
    Some(Origin {
        url: format!("mailto:{address}"),
        web: String::new(),
        path: String::new(),
        number: 0,
        gitlab: false,
        reporter: Some(name.unwrap_or_else(|| address.to_owned())),
        found: Found::Email,
        email: Some(address.to_owned()),
        pull: false,
    })
}

/// Whether `text` is one plain e-mail address (`local@domain.tld`, no spaces, no display name).
#[must_use]
pub fn is_email(text: &str) -> bool {
    let Some((local, domain)) = text.split_once('@') else {
        return false;
    };
    let local_ok = !local.is_empty()
        && local.len() <= 64
        && !local.starts_with('.')
        && !local.ends_with('.')
        && local
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "!#$%&'*+-/=^_`{|}~.".contains(c));
    let labels: Vec<&str> = domain.split('.').collect();
    let domain_ok = domain.len() <= 253
        && labels.len() >= 2
        && labels.iter().all(|l| {
            !l.is_empty()
                && !l.starts_with('-')
                && !l.ends_with('-')
                && l.chars().all(|c| c.is_alphanumeric() || c == '-')
        })
        && labels
            .last()
            .is_some_and(|tld| tld.chars().count() >= 2 && tld.chars().all(char::is_alphabetic));
    local_ok && domain_ok
}

/// The one e-mail address in `text` (a word like `max@example.com`, `<max@example.com>` or
/// `mailto:max@example.com`), and the rest of `text` as the written name; `None` when `text`
/// holds no address or more than one.
#[must_use]
pub fn address_in(text: &str) -> Option<(String, Option<String>)> {
    let mut found = None;
    let mut rest = Vec::new();
    for word in text.split_whitespace() {
        let bare = word.trim_matches(|c: char| {
            matches!(
                c,
                '<' | '>' | '(' | ')' | '[' | ']' | '"' | '\'' | ',' | ';' | ':' | '.'
            )
        });
        let bare = bare
            .get(..7)
            .filter(|p| p.eq_ignore_ascii_case("mailto:"))
            .map_or(bare, |_| &bare[7..]);
        if is_email(bare) {
            if found.is_some() {
                return None;
            }
            found = Some(bare.to_owned());
        } else {
            rest.push(word);
        }
    }
    let name = rest
        .join(" ")
        .trim_matches(|c: char| {
            c.is_whitespace() || matches!(c, ',' | '-' | '–' | '(' | ')' | '<' | '>' | '"')
        })
        .to_owned();
    found.map(|address| (address, Some(name).filter(|n| !n.is_empty())))
}

/// The address of a mirror line `Extern: mailto:<address>` (also `External:`, `Origin:`).
#[must_use]
pub fn mirror_line_mail(line: &str) -> Option<String> {
    let line = line.trim_start_matches(|c: char| !c.is_alphanumeric());
    let (label, rest) = line.split_once(':')?;
    let label = label.trim().trim_end_matches(['*', '_']).trim();
    if !MIRROR_LABELS.contains(&label.to_lowercase().as_str()) {
        return None;
    }
    let lower = rest.to_ascii_lowercase();
    let from = lower.find("mailto:")? + "mailto:".len();
    let tail = &rest[from..];
    let end = tail
        .find(|c: char| c.is_whitespace() || matches!(c, ')' | '>' | ']' | '"' | '<' | '?'))
        .unwrap_or(tail.len());
    let address = tail[..end].trim_end_matches(['.', ',', ';']);
    is_email(address).then(|| address.to_owned())
}

/// What a bug report's localized "Reported externally by {reporter}." line (any forge language,
/// `bug_report_texts`) names as the reporter, if `line` is one.
#[must_use]
pub fn reported_by_line(line: &str) -> Option<&str> {
    let line = line.trim();
    Locale::ALL.iter().find_map(|locale| {
        let (before, after) = texts(*locale).reported_by.split_once("{reporter}")?;
        let middle = line.strip_prefix(before)?.strip_suffix(after)?.trim();
        (!middle.is_empty()).then_some(middle)
    })
}

/// The e-mail origin `body` names: an `Extern: mailto:` line, else a "Reported externally by"
/// line holding one address. The name comes from the "Reported externally by" line.
fn mail_in(body: &str) -> Option<Origin> {
    let reported = body.lines().find_map(reported_by_line).and_then(address_in);
    if let Some(address) = body.lines().find_map(mirror_line_mail) {
        let name = reported
            .as_ref()
            .filter(|(a, _)| a.eq_ignore_ascii_case(&address))
            .and_then(|(_, n)| n.as_deref());
        return mail_origin(&address, name);
    }
    let (address, name) = reported?;
    mail_origin(&address, name.as_deref())
}

fn is_path_part(part: &str) -> bool {
    !part.is_empty()
        && part
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
}

fn is_login(login: &str) -> bool {
    !login.is_empty()
        && login.len() <= 64
        && login
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
}

/// The labels a mirror line starts with (compared in lower case).
const MIRROR_LABELS: [&str; 3] = ["extern", "external", "origin"];

/// The URL of a mirror line (`Extern: <url>`, `**Extern:** [#5](url)`), if `line` is one.
#[must_use]
pub fn mirror_line_url(line: &str) -> Option<&str> {
    let line = line.trim_start_matches(|c: char| !c.is_alphanumeric());
    let (label, rest) = line.split_once(':')?;
    let label = label.trim().trim_end_matches(['*', '_']).trim();
    if !MIRROR_LABELS.contains(&label.to_lowercase().as_str()) {
        return None;
    }
    let from = rest.find("http")?;
    let tail = &rest[from..];
    let end = tail
        .find(|c: char| c.is_whitespace() || matches!(c, ')' | '>' | ']' | '"' | '<'))
        .unwrap_or(tail.len());
    Some(&tail[..end])
}

/// The words of a pasted GitHub notice (`login created an issue (owner/repo#N)`).
const NOTICE_VERBS: [&str; 2] = [" created an issue (", " opened an issue ("];

/// The reporter and the GitHub issue of a pasted notice line, if `line` is one.
#[must_use]
pub fn notice_origin(line: &str) -> Option<Origin> {
    let (before, after) = NOTICE_VERBS.iter().find_map(|verb| line.split_once(verb))?;
    let login = before
        .split_whitespace()
        .next_back()?
        .trim_matches(|c: char| matches!(c, '*' | '_' | '`' | '@'));
    let inner = after.split_once(')')?.0.trim();
    let (repo, number) = inner.split_once('#')?;
    let (owner, name) = repo.split_once('/')?;
    if !is_path_part(owner) || !is_path_part(name) || name.contains('/') {
        return None;
    }
    let number: u64 = number.trim().parse().ok().filter(|n| *n > 0)?;
    let mut origin = parse_issue_url(&format!(
        "https://github.com/{owner}/{name}/issues/{number}"
    ))?;
    origin.found = Found::PastedNotice;
    origin.reporter = is_login(login).then(|| login.to_owned());
    Some(origin)
}

/// What [`detect`] reads of the issue.
#[derive(Debug, Clone, Copy)]
pub struct IssueFacts<'a> {
    pub body: &'a str,
    /// Login of the issue's author.
    pub author: &'a str,
    /// The issue's own web address (used when it is its own origin).
    pub url: &'a str,
}

/// The origin of the issue, or `None` when it has none a reply could go to. `team` holds the
/// logins that are not external reporters (the app's accounts, trusted authors, the repo's
/// human), compared without case.
#[must_use]
pub fn detect(issue: IssueFacts<'_>, team: &[String]) -> Option<Origin> {
    let notice = issue.body.lines().find_map(notice_origin);
    if let Some(mut origin) = issue
        .body
        .lines()
        .find_map(|line| mirror_line_url(line).and_then(parse_issue_url))
    {
        // A pasted notice about the same issue names the reporter.
        origin.reporter = notice
            .filter(|n| n.url.eq_ignore_ascii_case(&origin.url))
            .and_then(|n| n.reporter);
        return Some(origin);
    }
    if notice.is_some() {
        return notice;
    }
    if let Some(mail) = mail_in(issue.body) {
        return Some(mail);
    }
    let author = issue.author.trim();
    let outside = is_login(author.trim_end_matches("[bot]"))
        && !author.ends_with("[bot]")
        && !team.iter().any(|t| t.eq_ignore_ascii_case(author));
    if !outside {
        return None;
    }
    let mut origin = parse_issue_url(issue.url)?;
    origin.found = Found::OwnIssue;
    origin.reporter = Some(author.to_owned());
    Some(origin)
}

/// The web host an account's issues live on: `github.com` for GitHub's API host.
fn account_web(account: &AccountConfig) -> Option<(String, Option<u16>, Vec<String>)> {
    let url = Url::parse(account.base_url.trim()).ok()?;
    let mut host = url.host_str()?.to_lowercase();
    if account.kind == ForgeKind::GitHub
        && matches!(host.as_str(), "api.github.com" | "www.github.com")
    {
        host = "github.com".to_owned();
    }
    let prefix = url
        .path_segments()
        .map(|s| s.filter(|p| !p.is_empty()).map(str::to_owned).collect())
        .unwrap_or_default();
    Some((host, url.port_or_known_default(), prefix))
}

/// The account of `accounts` that reaches `origin` (same host and port, the account's sub-path a
/// prefix of the issue's path) and the repository path as that account's API names it.
#[must_use]
pub fn account_for<'a>(
    origin: &Origin,
    accounts: &'a [AccountConfig],
) -> Option<(&'a AccountConfig, String)> {
    let url = Url::parse(&origin.web).ok()?;
    let mut host = url.host_str()?.to_lowercase();
    if host == "www.github.com" {
        host = "github.com".to_owned();
    }
    let port = url.port_or_known_default();
    let parts: Vec<&str> = origin.path.split('/').collect();
    accounts.iter().find_map(|account| {
        let (account_host, account_port, prefix) = account_web(account)?;
        // GitHub's API host is https only; a typed http:// GitHub base still means github.com.
        let same_port = account_port == port || account.kind == ForgeKind::GitHub;
        if account_host != host
            || !same_port
            || origin.gitlab != (account.kind == ForgeKind::GitLab)
        {
            return None;
        }
        if parts.len() < prefix.len() + 2
            || parts
                .iter()
                .zip(&prefix)
                .any(|(a, b)| !a.eq_ignore_ascii_case(b))
        {
            return None;
        }
        Some((account, parts[prefix.len()..].join("/")))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn account(id: &str, kind: ForgeKind, base: &str, login: &str) -> AccountConfig {
        AccountConfig {
            id: id.into(),
            kind,
            label: id.into(),
            base_url: base.into(),
            login: login.into(),
        }
    }

    const PASTED: &str = "octo-reporter created an issue (acme/widget#164)\n\n\
        Since 1.5.2 the API key is gone after a restart.\n\n—\nReply to this email directly, \
        view it on GitHub.";

    #[test]
    fn a_pasted_notice_names_the_github_issue_and_the_reporter() {
        let origin = detect(
            IssueFacts {
                body: PASTED,
                author: "alex",
                url: "http://forge.lan:3000/team/widget/issues/2121",
            },
            &["alex".into()],
        )
        .unwrap();
        assert_eq!(origin.url, "https://github.com/acme/widget/issues/164");
        assert_eq!(origin.repo(), "acme/widget");
        assert_eq!(origin.number, 164);
        assert_eq!(origin.reporter.as_deref(), Some("octo-reporter"));
        assert_eq!(origin.found, Found::PastedNotice);
        assert_eq!(origin.host(), "github.com");
    }

    #[test]
    fn an_extern_line_wins_and_takes_the_reporter_of_a_matching_notice() {
        for line in [
            "Extern: https://github.com/acme/widget/issues/161",
            "**Extern:** <https://github.com/acme/widget/issues/161>.",
            "- external: [#161](https://github.com/acme/widget/issues/161)",
            "Origin: https://github.com/acme/widget/issues/161?x=1#issuecomment-5",
        ] {
            let body = format!("[extern GitHub #161] text\n\n{line}\n");
            let origin = detect(
                IssueFacts {
                    body: &body,
                    author: "alex",
                    url: "",
                },
                &["alex".into()],
            )
            .unwrap_or_else(|| panic!("{line}"));
            assert_eq!(
                origin.url, "https://github.com/acme/widget/issues/161",
                "{line}"
            );
            assert_eq!(origin.found, Found::ExternLine);
            assert_eq!(origin.reporter, None);
        }
        let both = "Extern: https://github.com/acme/widget/issues/164\nbob opened an issue \
            (acme/widget#164)";
        let origin = detect(
            IssueFacts {
                body: both,
                author: "alex",
                url: "",
            },
            &[],
        )
        .unwrap();
        assert_eq!(origin.reporter.as_deref(), Some("bob"));
    }

    #[test]
    fn gitlab_and_sub_path_forges_are_read() {
        let gitlab =
            parse_issue_url("https://gitlab.example.com/group/sub/app/-/issues/9").unwrap();
        assert!(gitlab.gitlab);
        assert_eq!(gitlab.path, "group/sub/app");
        assert_eq!(gitlab.repo(), "group/sub/app");
        let forgejo = parse_issue_url("https://code.example.org/git/team/app/issues/3").unwrap();
        assert_eq!(forgejo.repo(), "team/app");
        assert_eq!(forgejo.path, "git/team/app");
        for bad in [
            "https://github.com/acme/widget/pull/3",
            "https://github.com/acme/issues/x",
            "https://github.com/issues/3",
            "ftp://github.com/a/b/issues/3",
            "https://github.com/acme/widget/issues/0",
        ] {
            assert_eq!(parse_issue_url(bad), None, "{bad}");
        }
    }

    #[test]
    fn an_issue_written_outside_the_team_is_its_own_origin() {
        let url = "https://github.com/acme/widget/issues/12";
        let facts = |author| IssueFacts {
            body: "It crashes.",
            author,
            url,
        };
        let team = ["Alex".to_owned(), "sam".to_owned()];
        let origin = detect(facts("stranger"), &team).unwrap();
        assert_eq!(origin.found, Found::OwnIssue);
        assert_eq!(origin.reporter.as_deref(), Some("stranger"));
        assert_eq!(origin.url, url);
        assert_eq!(detect(facts("alex"), &team), None);
        assert_eq!(detect(facts("sam"), &team), None);
        assert_eq!(detect(facts("renovate[bot]"), &team), None);
        assert_eq!(detect(facts(""), &team), None);
    }

    #[test]
    fn the_account_on_the_origin_forge_is_found() {
        let accounts = [
            account("nas", ForgeKind::Gitea, "http://forge.lan:3000", "alex"),
            account("gh", ForgeKind::GitHub, "https://api.github.com", "alex-gh"),
            account("sub", ForgeKind::Gitea, "https://code.example.org/git", "s"),
            account("gl", ForgeKind::GitLab, "https://gitlab.example.com", "s"),
        ];
        let github = parse_issue_url("https://www.github.com/acme/widget/issues/164").unwrap();
        let (found, repo) = account_for(&github, &accounts).unwrap();
        assert_eq!((found.id.as_str(), repo.as_str()), ("gh", "acme/widget"));
        let sub = parse_issue_url("https://code.example.org/git/team/app/issues/3").unwrap();
        let (found, repo) = account_for(&sub, &accounts).unwrap();
        assert_eq!((found.id.as_str(), repo.as_str()), ("sub", "team/app"));
        let gitlab =
            parse_issue_url("https://gitlab.example.com/group/sub/app/-/issues/9").unwrap();
        assert_eq!(account_for(&gitlab, &accounts).unwrap().1, "group/sub/app");
        let other_port = parse_issue_url("http://forge.lan:3001/team/app/issues/3").unwrap();
        assert_eq!(account_for(&other_port, &accounts), None);
        let elsewhere = parse_issue_url("https://codeberg.org/team/app/issues/3").unwrap();
        assert_eq!(account_for(&elsewhere, &accounts[..1]), None);
    }

    fn mail(body: &str) -> Option<Origin> {
        detect(
            IssueFacts {
                body,
                author: "alex",
                url: "http://forge.lan:3000/team/widget/issues/7",
            },
            &["alex".into(), "sam".into()],
        )
    }

    #[test]
    fn an_e_mail_line_of_the_bug_form_is_an_e_mail_origin() {
        let body = "## Quelle\n\nExtern gemeldet von Max Müller <max.mueller@example.de>.\n\
            Extern: mailto:max.mueller@example.de\n";
        let origin = mail(body).unwrap();
        assert_eq!(origin.found, Found::Email);
        assert_eq!(origin.url, "mailto:max.mueller@example.de");
        assert_eq!(origin.email.as_deref(), Some("max.mueller@example.de"));
        assert_eq!(origin.reporter.as_deref(), Some("Max Müller"));
        assert_eq!(origin.greeting_name(), Some("Max Müller"));
        assert_eq!(origin.host(), "");
        // Only the machine line: the address is the reporter, no name to greet.
        let bare = mail("Extern: mailto:ana@example.org?subject=x").unwrap();
        assert_eq!(bare.reporter.as_deref(), Some("ana@example.org"));
        assert_eq!(bare.greeting_name(), None);
    }

    #[test]
    fn old_localized_lines_with_an_address_are_read_in_every_language() {
        for line in [
            "Reported externally by ana@example.org.",
            "Extern gemeldet von ana@example.org.",
            "Notificado externamente por ana@example.org.",
            "أبلغ عنه ana@example.org من الخارج.",
            "बाहर से ana@example.org ने रिपोर्ट किया।",
            "由 ana@example.org 在外部报告。",
            "Extern gemeldet von Ana Lima (ana@example.org).",
        ] {
            let origin = mail(&format!("## X\n\n{line}\n")).unwrap_or_else(|| panic!("{line}"));
            assert_eq!(origin.email.as_deref(), Some("ana@example.org"), "{line}");
        }
        let named = mail("Extern gemeldet von Ana Lima (ana@example.org).").unwrap();
        assert_eq!(named.reporter.as_deref(), Some("Ana Lima"));
    }

    #[test]
    fn logins_plain_addresses_and_forge_links_are_no_e_mail_origin() {
        // A login (a team member or anyone) is no address.
        assert_eq!(mail("Extern gemeldet von sam."), None);
        assert_eq!(mail("Extern gemeldet von @octo."), None);
        // An address elsewhere in the text says nothing about who reported.
        assert_eq!(mail("Contact me at ana@example.org if needed."), None);
        assert_eq!(mail("Extern gemeldet.\nMail: ana@example.org"), None);
        // Two addresses in the line: unclear, no origin.
        assert_eq!(
            mail("Extern gemeldet von a@example.org, b@example.org."),
            None
        );
        assert_eq!(mail("Extern: mailto:not-an-address"), None);
        // A forge link wins over the address.
        let both = mail(
            "Extern gemeldet von ana@example.org.\nExtern: https://github.com/acme/widget/issues/3\n\
             Extern: mailto:ana@example.org",
        )
        .unwrap();
        assert_eq!(both.found, Found::ExternLine);
    }

    #[test]
    fn addresses_are_checked() {
        for good in [
            "a@b.de",
            "max.mueller+bug@example.co.uk",
            "x@mail.example.org",
        ] {
            assert!(is_email(good), "{good}");
        }
        for bad in [
            "a@b", "@b.de", "a@.de", "a b@c.de", "a@b.c", "a@@b.de", "a@b..de", ".a@b.de",
        ] {
            assert!(!is_email(bad), "{bad}");
        }
        assert_eq!(
            address_in("Max <max@example.com>"),
            Some(("max@example.com".into(), Some("Max".into())))
        );
        assert_eq!(address_in("max"), None);
    }
}
