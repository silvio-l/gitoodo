//! What was done on an issue, for the reply to its reporter: the notes on the internal issue
//! (what a worker found, why nothing had to change), the merged pull requests that fixed it and
//! their change as a diff from the local working copy. A reply built from this can say briefly
//! what the cause was and what changed, instead of only "fixed".
//!
//! An issue labelled as a security matter is [`WorkFacts::sensitive`]: its notes, pull requests
//! and diff never reach the prompt, so the reply cannot give away how the weakness worked.

use std::path::Path;

use crate::forge::branches::FixPull;
use crate::model::Comment;

/// Notes taken from the internal issue, newest last.
pub const MAX_NOTES: usize = 6;
/// Characters of one note.
pub const MAX_NOTE_CHARS: usize = 1200;
/// Characters of one pull request's description.
pub const MAX_PULL_CHARS: usize = 2000;
/// Characters of the whole diff (summary lines included).
pub const MAX_CHANGE_CHARS: usize = 16_000;
/// A note shorter than this ("Working on it") says nothing about the work.
const MIN_NOTE_CHARS: usize = 40;

/// Label words that make an issue a security matter.
const SENSITIVE_LABELS: [&str; 5] = ["security", "sicherheit", "vulnerab", "schwachstelle", "cve"];

/// Files whose changes say nothing a reporter needs (lock files, snapshots).
const NOISE: [&str; 5] = [
    ":(exclude,glob)**/*.lock",
    ":(exclude,glob)**/package-lock.json",
    ":(exclude,glob)**/*.snap",
    ":(exclude,glob)**/*.min.js",
    ":(exclude,glob)**/*.svg",
];

/// A fixing pull request as the prompt shows it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PullText {
    pub title: String,
    pub body: String,
}

/// What was done on the issue.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct WorkFacts {
    /// A security matter: the reply stays general, nothing below reaches the prompt.
    pub sensitive: bool,
    pub notes: Vec<String>,
    pub pulls: Vec<PullText>,
    /// `git diff --stat` and the diff of the pull requests, cut to [`MAX_CHANGE_CHARS`].
    pub changes: String,
}

impl WorkFacts {
    /// Nothing to tell about the work.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        !self.sensitive && self.notes.is_empty() && self.pulls.is_empty() && self.changes.is_empty()
    }
}

/// Whether `labels` mark a security matter.
#[must_use]
pub fn is_sensitive(labels: &[String]) -> bool {
    labels.iter().any(|label| {
        let label = label.to_lowercase();
        SENSITIVE_LABELS.iter().any(|word| label.contains(word))
    })
}

/// Removes `<!-- … -->` blocks.
fn without_html_comments(text: &str) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some(start) = rest.find("<!--") {
        out.push_str(&rest[..start]);
        match rest[start..].find("-->") {
            Some(end) => rest = &rest[start + end + 3..],
            None => {
                rest = "";
                break;
            }
        }
    }
    out.push_str(rest);
    out
}

fn cut(text: &str, max: usize) -> String {
    let text = text.trim();
    if text.chars().count() <= max {
        return text.to_owned();
    }
    let mut out: String = text.chars().take(max).collect();
    out.push_str(" …");
    out
}

/// The notes of the internal issue that say something about the work: no machine comments of
/// Gitoodo (leases, questions, answers, reply notes), no one-liners; the newest [`MAX_NOTES`],
/// each cut. A status note that carries only the automation marker stays: a worker's summary
/// ("already covered by #2121/#2122, the regression test passes") is the best account of the work.
#[must_use]
pub fn notes(comments: &[Comment]) -> Vec<String> {
    let mut notes: Vec<String> = comments
        .iter()
        .filter(|c| !is_machine(&c.body))
        .map(|c| without_html_comments(&c.body))
        .map(|body| body.trim().to_owned())
        .filter(|body| body.chars().count() >= MIN_NOTE_CHARS)
        .map(|body| cut(&body, MAX_NOTE_CHARS))
        .collect();
    let skip = notes.len().saturating_sub(MAX_NOTES);
    notes.drain(..skip);
    notes
}

/// Whether `body` carries a Gitoodo marker other than the automation marker of a status note.
fn is_machine(body: &str) -> bool {
    body.match_indices("<!-- gitoodo:")
        .any(|(at, _)| !body[at..].starts_with("<!-- gitoodo:auto -->"))
}

/// Numbers `#<n>` named in `texts` other than `issue`: pull requests a note points at
/// ("already covered by #2121").
#[must_use]
pub fn mentioned(texts: &[String], issue: u64) -> Vec<u64> {
    let mut out = Vec::new();
    for text in texts {
        let mut rest = text.as_str();
        while let Some(at) = rest.find('#') {
            rest = &rest[at + 1..];
            let digits: String = rest.chars().take_while(char::is_ascii_digit).collect();
            if let Ok(n) = digits.parse::<u64>()
                && n != issue
                && !out.contains(&n)
            {
                out.push(n);
            }
        }
    }
    out
}

/// A pull request's title and description for the prompt: without HTML comments and the
/// closing line, cut.
#[must_use]
pub fn pull_text(pull: &FixPull, issue: u64) -> PullText {
    let body = without_html_comments(&pull.body);
    let closing = format!("#{issue}");
    let body: Vec<&str> = body
        .lines()
        .filter(|line| {
            let l = line.trim().to_lowercase();
            !((l.starts_with("closes ") || l.starts_with("fixes ") || l.starts_with("resolves "))
                && l.contains(&closing))
        })
        .collect();
    PullText {
        title: cut(&pull.title, 200),
        body: cut(&body.join("\n"), MAX_PULL_CHARS),
    }
}

/// The change of `pulls` in the working copy at `checkout`: per pull request its summary lines
/// and diff (lock files and the like left out), all together cut to [`MAX_CHANGE_CHARS`].
/// A head commit missing locally is fetched from the forge's pull request ref; a pull request
/// whose start cannot be told is left out. Empty when git can tell nothing.
pub async fn changes(checkout: &Path, pulls: &[FixPull]) -> String {
    use crate::repo_snapshot::{FETCH_WAIT, fetch, fetch_default, run};
    let default = fetch_default(checkout).await.map(|(_, commit)| commit);
    let mut out = String::new();
    for pull in pulls {
        let Some(head) = pull.head.as_deref() else {
            continue;
        };
        let has = |sha: String| async move {
            run(
                checkout,
                &["cat-file", "-e", &format!("{sha}^{{commit}}")],
                &[],
                FETCH_WAIT,
            )
            .await
            .is_some()
        };
        if !has(head.to_owned()).await {
            for refspec in [
                format!("refs/pull/{}/head", pull.number),
                format!("refs/merge-requests/{}/head", pull.number),
            ] {
                if fetch(checkout, &refspec).await.is_some() {
                    break;
                }
            }
            if !has(head.to_owned()).await {
                continue;
            }
        }
        let base = match pull.base.as_deref() {
            Some(base) if has(base.to_owned()).await => Some(base.to_owned()),
            _ => match default.as_deref() {
                Some(tip) => run(checkout, &["merge-base", head, tip], &[], FETCH_WAIT).await,
                None => None,
            },
        };
        let Some(base) = base.filter(|b| b != head) else {
            continue;
        };
        let range = format!("{base}..{head}");
        let mut args = vec![
            "diff",
            "--no-color",
            "--no-ext-diff",
            "-M",
            "-U2",
            &range,
            "--",
            ".",
        ];
        args.extend(NOISE);
        let mut stat_args = vec!["diff", "--no-color", "--stat=100", &range, "--", "."];
        stat_args.extend(NOISE);
        let stat = run(checkout, &stat_args, &[], FETCH_WAIT)
            .await
            .unwrap_or_default();
        let diff = run(checkout, &args, &[], FETCH_WAIT)
            .await
            .unwrap_or_default();
        if stat.is_empty() && diff.is_empty() {
            continue;
        }
        out.push_str(&format!(
            "Pull request #{}:\n{stat}\n\n{diff}\n\n",
            pull.number
        ));
        if out.chars().count() >= MAX_CHANGE_CHARS {
            break;
        }
    }
    let total = out.chars().count();
    let mut out = cut(&out, MAX_CHANGE_CHARS);
    if total > MAX_CHANGE_CHARS {
        out.push_str(&format!(
            "\n(cut: the first {MAX_CHANGE_CHARS} of {total} characters)"
        ));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::process::Stdio;

    fn comment(body: &str) -> Comment {
        Comment {
            id: 1,
            author: "w".into(),
            body: body.into(),
            created_at: time::OffsetDateTime::UNIX_EPOCH,
            html_url: String::new(),
        }
    }

    #[test]
    fn security_labels_make_an_issue_sensitive() {
        assert!(is_sensitive(&["typ:security".into()]));
        assert!(is_sensitive(&["Sicherheit".into()]));
        assert!(is_sensitive(&["CVE-2026-1".into()]));
        assert!(!is_sensitive(&["typ:bug".into(), "priority:p1".into()]));
    }

    #[test]
    fn notes_skip_machine_comments_and_one_liners() {
        let comments = [
            comment("<!-- gitoodo:lease v1 {} --> Gitoodo arbeitet daran (Versuch 4)"),
            comment("ok"),
            comment(
                "The key was read before the store was open; it now loads at start. <!-- x -->",
            ),
        ];
        assert_eq!(
            notes(&comments),
            vec!["The key was read before the store was open; it now loads at start.".to_owned()]
        );
    }

    #[test]
    fn a_workers_status_note_is_a_note() {
        let comments = [
            comment(
                "Worker gitoodo-796025 found nothing to change.\n\nAlready covered by #2121/#2122; \
                 the regression test passes.\n\n<!-- gitoodo:auto -->",
            ),
            comment(
                "Reply posted on the origin, long enough text.\n<!-- gitoodo:reply -->\n<!-- gitoodo:auto -->",
            ),
        ];
        let notes = notes(&comments);
        assert_eq!(notes.len(), 1);
        assert!(notes[0].contains("Already covered by #2121/#2122"));
        assert!(!notes[0].contains("gitoodo:auto"));
    }

    #[test]
    fn notes_point_at_pull_requests() {
        let texts = ["Already covered by #2121/#2122, see #7.".to_owned()];
        assert_eq!(mentioned(&texts, 7), vec![2121, 2122]);
    }

    #[test]
    fn a_pull_text_drops_the_closing_line() {
        let pull = FixPull {
            number: 3,
            title: "Load the key at start".into(),
            body: "Loads the key.\n\nCloses #7\n<!-- marker -->".into(),
            head: None,
            base: None,
        };
        assert_eq!(pull_text(&pull, 7).body, "Loads the key.");
    }

    fn git(dir: &Path, args: &[&str]) -> String {
        let out = std::process::Command::new("git")
            .arg("-C")
            .arg(dir)
            .args(args)
            .env("GIT_AUTHOR_NAME", "t")
            .env("GIT_AUTHOR_EMAIL", "t@example.invalid")
            .env("GIT_COMMITTER_NAME", "t")
            .env("GIT_COMMITTER_EMAIL", "t@example.invalid")
            .stderr(Stdio::null())
            .output()
            .unwrap();
        assert!(out.status.success(), "git {args:?}");
        String::from_utf8_lossy(&out.stdout).trim().to_owned()
    }

    #[tokio::test]
    async fn the_change_of_a_merged_pull_request_is_its_diff() {
        let tmp = tempfile::tempdir().unwrap();
        let origin = tmp.path().join("origin");
        std::fs::create_dir_all(&origin).unwrap();
        git(&origin, &["init", "-q", "-b", "dev"]);
        std::fs::write(origin.join("key.rs"), "fn load() {}\n").unwrap();
        git(&origin, &["add", "."]);
        git(&origin, &["commit", "-q", "-m", "base"]);
        let base = git(&origin, &["rev-parse", "HEAD"]);
        std::fs::write(origin.join("key.rs"), "fn load() { open_store(); }\n").unwrap();
        std::fs::write(origin.join("Cargo.lock"), "noise\n").unwrap();
        git(&origin, &["add", "."]);
        git(&origin, &["commit", "-q", "-m", "fix"]);
        let head = git(&origin, &["rev-parse", "HEAD"]);
        let clone = tmp.path().join("clone");
        git(
            tmp.path(),
            &[
                "clone",
                "-q",
                origin.to_str().unwrap(),
                clone.to_str().unwrap(),
            ],
        );
        let pull = FixPull {
            number: 3,
            title: "fix".into(),
            body: String::new(),
            head: Some(head),
            base: Some(base),
        };
        let change = changes(&clone, &[pull]).await;
        assert!(change.starts_with("Pull request #3:"));
        assert!(change.contains("+fn load() { open_store(); }"));
        assert!(!change.contains("+noise"));
        // Without a head commit there is nothing to show.
        let unknown = FixPull {
            number: 4,
            title: "x".into(),
            body: String::new(),
            head: None,
            base: None,
        };
        assert!(changes(&clone, &[unknown]).await.is_empty());
    }
}
