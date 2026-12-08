//! Tasks for the human: issues that wait for a person (`needs-human`) without any question block.
//! They ask for something only a person can do (a manual step in a web console, a purchase, a
//! signature), not for a decision, so the app shows them apart from the questions as "Aufgaben"
//! (`docs/counters.md`). Their acceptance checklist is the issue body's task list
//! (`- [ ] …`); ticking an item rewrites only that item's box on the forge.
//!
//! Finishing a task removes `needs-human` and posts a short note (optionally closing the issue);
//! handing it back to the orchestrator also sets `ready`, as the answer detection does for an
//! answered question (`orchestration::hygiene`). Label names follow the repo's profile.

use crate::answer::{AnswerError, find_repo};
use crate::forge::ForgeAdapter;
use crate::model::{Comment, IssueEdit, IssueKind};
use crate::orchestration::catalog::{self, BLOCKED, IN_REVIEW, NEEDS_HUMAN, READY};
use crate::orchestration::config::Profile;
use crate::sync::QuestionEntry;
use crate::sync::SnapshotError;
use serde::{Deserialize, Serialize};

/// One item of the body's task list (GitHub-flavoured Markdown `- [ ] text`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChecklistItem {
    /// Position among the body's task-list items, from 0.
    pub index: usize,
    /// The item's text after the box, trimmed.
    pub text: String,
    pub checked: bool,
}

/// Whether `entry` is a task for the human: it waits for me but carries no open question block.
/// Approvals have a block, so they never are. Mirrors `isTask` in `src/views/questions/tasks.ts`.
#[must_use]
pub fn is_task(entry: &QuestionEntry) -> bool {
    entry.blocks.is_empty()
}

/// A task-list box found in a body: the byte offset of its mark (the character between the
/// brackets), the state and the item text.
struct Found<'a> {
    mark: usize,
    checked: bool,
    text: &'a str,
}

/// Every task-list item of `body` outside fenced code and HTML comments, in order.
fn find_items(body: &str) -> Vec<Found<'_>> {
    let mut found = Vec::new();
    let mut fence: Option<(u8, usize)> = None;
    let mut in_comment = false;
    let mut offset = 0;
    for raw in body.split_inclusive('\n') {
        let start = offset;
        offset += raw.len();
        let line = raw.trim_end_matches(['\n', '\r']);
        let trimmed = line.trim_start();
        if in_comment {
            if trimmed.contains("-->") {
                in_comment = false;
            }
            continue;
        }
        if let Some((ch, len)) = fence {
            let run = trimmed.bytes().take_while(|b| *b == ch).count();
            if run >= len && trimmed[run..].trim().is_empty() {
                fence = None;
            }
            continue;
        }
        for ch in *b"`~" {
            let run = trimmed.bytes().take_while(|b| *b == ch).count();
            if run >= 3 {
                fence = Some((ch, run));
            }
        }
        if fence.is_some() {
            continue;
        }
        if trimmed.starts_with("<!--") && !trimmed.contains("-->") {
            in_comment = true;
            continue;
        }
        let indent = line.len() - trimmed.len();
        if let Some((mark, checked, text)) = item_of(trimmed) {
            found.push(Found {
                mark: start + indent + mark,
                checked,
                text,
            });
        }
    }
    found
}

/// The box of a list line (`- [ ] text`, `* [x] text`, `1. [X] text`): offset of the mark in
/// `line`, whether it is ticked and the item text.
fn item_of(line: &str) -> Option<(usize, bool, &str)> {
    let bytes = line.as_bytes();
    let marker = match bytes.first()? {
        b'-' | b'*' | b'+' => 1,
        b'0'..=b'9' => {
            let digits = bytes.iter().take_while(|b| b.is_ascii_digit()).count();
            if digits > 9 || !matches!(bytes.get(digits), Some(b'.' | b')')) {
                return None;
            }
            digits + 1
        }
        _ => return None,
    };
    let spaces = bytes[marker..].iter().take_while(|b| **b == b' ').count();
    if spaces == 0 || spaces > 4 {
        return None;
    }
    let open = marker + spaces;
    if bytes.get(open) != Some(&b'[') || bytes.get(open + 2) != Some(&b']') {
        return None;
    }
    let checked = match bytes[open + 1] {
        b' ' => false,
        b'x' | b'X' => true,
        _ => return None,
    };
    let rest = &line[open + 3..];
    if !(rest.is_empty() || rest.starts_with(' ') || rest.starts_with('\t')) {
        return None;
    }
    Some((open + 1, checked, rest.trim()))
}

/// The task list of `body`; empty when it has none.
#[must_use]
pub fn checklist(body: &str) -> Vec<ChecklistItem> {
    find_items(body)
        .into_iter()
        .enumerate()
        .map(|(index, item)| ChecklistItem {
            index,
            text: item.text.to_owned(),
            checked: item.checked,
        })
        .collect()
}

/// Why an item could not be ticked.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ChecklistError {
    /// The body changed: no item `index` with the text the user saw.
    #[error("the checklist changed")]
    Changed,
}

/// `body` with item `index` set to `checked`. `text` is the item text the user saw: when the
/// body changed since, the item is looked up by that text instead (once, unambiguously).
/// `Ok(None)` when the item already has that state, so a repeated call changes nothing. Every
/// other byte of the body stays as it was.
///
/// # Errors
/// [`ChecklistError::Changed`] when no single item with `text` is left.
pub fn set_checked(
    body: &str,
    index: usize,
    text: &str,
    checked: bool,
) -> Result<Option<String>, ChecklistError> {
    let items = find_items(body);
    let wanted = text.trim();
    let item = match items.get(index) {
        Some(item) if item.text == wanted => item,
        _ => {
            let mut same = items.iter().filter(|i| i.text == wanted);
            match (same.next(), same.next()) {
                (Some(item), None) => item,
                _ => return Err(ChecklistError::Changed),
            }
        }
    };
    if item.checked == checked {
        return Ok(None);
    }
    let mut out = String::with_capacity(body.len());
    out.push_str(&body[..item.mark]);
    out.push(if checked { 'x' } else { ' ' });
    out.push_str(&body[item.mark + 1..]);
    Ok(Some(out))
}

async fn forge<T>(
    adapter: &dyn ForgeAdapter,
    result: Result<T, crate::forge::ForgeError>,
) -> Result<T, AnswerError> {
    match result {
        Ok(value) => Ok(value),
        Err(err) => Err(SnapshotError::from_forge(err, adapter).await.into()),
    }
}

/// Ticks (or unticks) item `index` of `repo#number` on the forge. Reads the body fresh, changes
/// only that box and writes the body back when it changed; returns the new body.
///
/// # Errors
/// [`AnswerError::Invalid`] when the item is gone, else the forge categories.
pub async fn set_item(
    adapter: &dyn ForgeAdapter,
    repo: &str,
    number: u64,
    kind: IssueKind,
    index: usize,
    text: &str,
    checked: bool,
) -> Result<String, AnswerError> {
    let repo = find_repo(adapter, repo).await?;
    let issue = forge(adapter, adapter.get_issue(&repo, number, kind).await).await?;
    let Some(body) = set_checked(&issue.body, index, text, checked)
        .map_err(|e| AnswerError::Invalid(e.to_string()))?
    else {
        return Ok(issue.body);
    };
    let edit = IssueEdit {
        title: None,
        body: Some(body.clone()),
    };
    forge(
        adapter,
        adapter.update_issue(&repo, number, kind, &edit).await,
    )
    .await?;
    Ok(body)
}

/// What to do with a finished task.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Finish {
    /// Done: `needs-human` goes; with `close` the issue is closed as well.
    Done { close: bool },
    /// Back to the orchestrator: `needs-human` and `blocked` go, the issue is `ready` again.
    HandBack,
}

/// Labels of an issue with the set `canonical` names removed and `add` (canonical) added, as the
/// forge names them under `profile`. Returns `(to add, to remove)`.
fn relabel(
    labels: &[String],
    profile: &Profile,
    remove: impl Fn(&str) -> bool,
    add: Option<&str>,
) -> (Vec<String>, Vec<String>) {
    let removed: Vec<String> = labels
        .iter()
        .filter(|l| remove(profile.canonical(l)))
        .cloned()
        .collect();
    let added = add
        .filter(|canonical| !labels.iter().any(|l| profile.canonical(l) == *canonical))
        .map(|canonical| vec![profile.name(canonical).to_owned()])
        .unwrap_or_default();
    (added, removed)
}

/// The comment that finishes a task: the person's words, no automation marker.
#[derive(Debug, Clone, Copy)]
pub struct TaskComment<'a> {
    /// The fixed line in the app language ("Erledigt.", "Zurück an den Orchestrator.").
    pub lead: &'a str,
    /// The person's optional note (`crate::note`).
    pub note: Option<&'a str>,
    /// Bold label in front of the note, e.g. "Anweisung von @silvio".
    pub label: &'a str,
}

impl TaskComment<'_> {
    /// The comment text for `finish`. On a hand-back the note is the person's instruction to the
    /// worker and sits between the instruction markers (`docs/question-format.md`,
    /// "Instructions"); on "done" it is a plain remark.
    ///
    /// # Errors
    /// [`AnswerError::Invalid`] when the lead is empty.
    pub fn text(&self, finish: Finish) -> Result<String, AnswerError> {
        if crate::note::clean(self.lead).is_none() {
            return Err(AnswerError::Invalid("the note is empty".into()));
        }
        let hand_back = finish == Finish::HandBack;
        let fallback = if hand_back { "Instruction" } else { "Note" };
        Ok(crate::note::compose(
            self.lead,
            &crate::note::label(self.label, fallback),
            self.note,
            hand_back,
        ))
    }
}

/// Finishes the task `repo#number`: posts `comment` (the person's own words, so no automation
/// marker), changes the labels as `finish` says and closes the issue on request. The comment
/// comes first so the issue tells why its labels changed even when a later step fails.
///
/// # Errors
/// [`AnswerError::Invalid`] for an empty lead, else the forge categories.
pub async fn finish(
    adapter: &dyn ForgeAdapter,
    profile: &Profile,
    repo: &str,
    number: u64,
    kind: IssueKind,
    comment: &TaskComment<'_>,
    finish: Finish,
) -> Result<Comment, AnswerError> {
    let note = comment.text(finish)?;
    let repo = find_repo(adapter, repo).await?;
    let issue = forge(adapter, adapter.get_issue(&repo, number, kind).await).await?;
    let comment = forge(
        adapter,
        adapter.post_comment(&repo, number, kind, &note).await,
    )
    .await?;
    let (added, removed) = match finish {
        Finish::Done { .. } => relabel(&issue.labels, profile, |c| c == NEEDS_HUMAN, None),
        // As the answer detection: an issue in review or still unclassified keeps its place.
        Finish::HandBack
            if issue
                .labels
                .iter()
                .any(|l| profile.canonical(l) == IN_REVIEW) =>
        {
            relabel(
                &issue.labels,
                profile,
                |c| c == NEEDS_HUMAN || c == BLOCKED,
                None,
            )
        }
        Finish::HandBack => relabel(
            &issue.labels,
            profile,
            |c| c == NEEDS_HUMAN || catalog::is_status(c) && c != READY,
            Some(READY),
        ),
    };
    if !added.is_empty() {
        forge(
            adapter,
            adapter.add_labels(&repo, number, kind, &added).await,
        )
        .await?;
    }
    for label in &removed {
        forge(
            adapter,
            adapter.remove_label(&repo, number, kind, label).await,
        )
        .await?;
    }
    if finish == (Finish::Done { close: true }) {
        forge(adapter, adapter.close_issue(&repo, number, kind).await).await?;
    }
    Ok(comment)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::forge::ForgeError;
    use crate::model::{Issue, IssueQuery, Repo, User};
    use async_trait::async_trait;
    use std::sync::Mutex;
    use time::OffsetDateTime;

    const BODY: &str = "Delete the old App IDs.\r\n\r\n## Acceptance\r\n\r\n- [ ] App ID removed\r\n- [x] Profiles removed\r\n  * [ ] nested step\r\n1. [ ] numbered\r\n\r\n```md\r\n- [ ] in a fence\r\n```\r\n<!--\r\n- [ ] in a comment\r\n-->\r\n- [ ]no space\r\n- [y] not a box\r\n- [ ]\r\n";

    #[test]
    fn checklist_reads_task_items_outside_code_and_comments() {
        let items = checklist(BODY);
        let seen: Vec<_> = items
            .iter()
            .map(|i| (i.index, i.text.as_str(), i.checked))
            .collect();
        assert_eq!(
            seen,
            [
                (0, "App ID removed", false),
                (1, "Profiles removed", true),
                (2, "nested step", false),
                (3, "numbered", false),
                (4, "", false),
            ]
        );
        assert!(checklist("No list here.\n- plain item\n").is_empty());
    }

    #[test]
    fn ticking_changes_one_box_and_keeps_the_rest_of_the_body() {
        let ticked = set_checked(BODY, 0, "App ID removed", true)
            .unwrap()
            .unwrap();
        assert_eq!(ticked, BODY.replacen("- [ ] App ID", "- [x] App ID", 1));
        assert_eq!(ticked.len(), BODY.len());
        let unticked = set_checked(&ticked, 1, "Profiles removed", false)
            .unwrap()
            .unwrap();
        assert_eq!(
            unticked,
            ticked.replacen("- [x] Profiles", "- [ ] Profiles", 1)
        );
        // Fenced and commented boxes stay untouched.
        assert!(unticked.contains("- [ ] in a fence") && unticked.contains("- [ ] in a comment"));
    }

    #[test]
    fn ticking_is_idempotent() {
        assert_eq!(set_checked(BODY, 1, "Profiles removed", true), Ok(None));
        let once = set_checked(BODY, 3, "numbered", true).unwrap().unwrap();
        assert_eq!(set_checked(&once, 3, "numbered", true), Ok(None));
    }

    #[test]
    fn a_moved_item_is_found_by_its_text_and_a_vanished_one_fails() {
        let moved = format!("- [ ] new first\n{BODY}");
        let ticked = set_checked(&moved, 0, "App ID removed", true)
            .unwrap()
            .unwrap();
        assert!(ticked.starts_with("- [ ] new first\n") && ticked.contains("- [x] App ID"));
        assert_eq!(
            set_checked(BODY, 0, "gone", true),
            Err(ChecklistError::Changed)
        );
        let twice = "- [ ] same\n- [ ] same\n";
        assert_eq!(
            set_checked(twice, 5, "same", true),
            Err(ChecklistError::Changed)
        );
        assert_eq!(
            set_checked(twice, 1, "same", true).unwrap().unwrap(),
            "- [ ] same\n- [x] same\n"
        );
    }

    #[test]
    fn multibyte_text_keeps_its_bytes() {
        let body = "* [ ] Ünïcödé ✓ 完成\n";
        let ticked = set_checked(body, 0, "Ünïcödé ✓ 完成", true)
            .unwrap()
            .unwrap();
        assert_eq!(ticked, "* [x] Ünïcödé ✓ 完成\n");
    }

    fn entry(blocks: usize) -> QuestionEntry {
        let block = crate::question::parse_questions(
            "<!-- gitoodo:questions v2 id=\"q1\" kind=\"worker\" -->\n1. Go? (yes/no)\n<!-- /gitoodo:questions -->",
        );
        QuestionEntry {
            repo: "o/r".into(),
            number: 1,
            title: "t".into(),
            author: String::new(),
            url: String::new(),
            last_commenter: String::new(),
            waiting_since: OffsetDateTime::UNIX_EPOCH,
            blocks: block.into_iter().take(blocks).collect(),
            kind: IssueKind::Issue,
            body: String::new(),
            comments: Vec::new(),
            checklist: Vec::new(),
            history: Default::default(),
        }
    }

    #[test]
    fn only_entries_without_a_question_block_are_tasks() {
        assert!(is_task(&entry(0)));
        assert!(!is_task(&entry(1)));
    }

    /// One issue in memory; records every write.
    struct Fake {
        issue: Mutex<Issue>,
        writes: Mutex<Vec<String>>,
    }

    impl Fake {
        fn new(labels: &[&str], body: &str) -> Self {
            Self {
                issue: Mutex::new(Issue {
                    repo: "o/r".into(),
                    number: 838,
                    kind: IssueKind::Issue,
                    title: "T".into(),
                    body: body.into(),
                    labels: labels.iter().map(|l| (*l).to_owned()).collect(),
                    assignees: vec!["me".into()],
                    author: "bot".into(),
                    last_commenter: None,
                    comments: 0,
                    open: true,
                    updated_at: OffsetDateTime::UNIX_EPOCH,
                    html_url: String::new(),
                }),
                writes: Mutex::default(),
            }
        }
        fn writes(&self) -> Vec<String> {
            self.writes.lock().unwrap().clone()
        }
        fn note(&self, write: String) {
            self.writes.lock().unwrap().push(write);
        }
    }

    #[async_trait]
    impl ForgeAdapter for Fake {
        async fn current_user(&self) -> Result<User, ForgeError> {
            unreachable!()
        }
        async fn missing_scopes(&self) -> Result<Vec<String>, ForgeError> {
            Ok(Vec::new())
        }
        async fn list_repos(&self) -> Result<Vec<Repo>, ForgeError> {
            Ok(vec![Repo {
                full_name: "o/r".into(),
                owner: "o".into(),
                size_kb: None,
                forge_id: 1,
                html_url: String::new(),
            }])
        }
        async fn list_issues(&self, _: &Repo, _: &IssueQuery) -> Result<Vec<Issue>, ForgeError> {
            unreachable!()
        }
        async fn get_issue(&self, _: &Repo, _: u64, _: IssueKind) -> Result<Issue, ForgeError> {
            Ok(self.issue.lock().unwrap().clone())
        }
        async fn list_comments(
            &self,
            _: &Repo,
            _: u64,
            _: IssueKind,
        ) -> Result<Vec<Comment>, ForgeError> {
            unreachable!()
        }
        async fn post_comment(
            &self,
            _: &Repo,
            _: u64,
            _: IssueKind,
            body: &str,
        ) -> Result<Comment, ForgeError> {
            self.note(format!("comment {body}"));
            Ok(Comment {
                id: 1,
                author: "me".into(),
                body: body.into(),
                created_at: OffsetDateTime::UNIX_EPOCH,
                html_url: String::new(),
            })
        }
        async fn close_issue(&self, _: &Repo, _: u64, _: IssueKind) -> Result<(), ForgeError> {
            self.note("close".into());
            Ok(())
        }
        async fn add_labels(
            &self,
            _: &Repo,
            _: u64,
            _: IssueKind,
            labels: &[String],
        ) -> Result<(), ForgeError> {
            self.note(format!("add {}", labels.join(",")));
            Ok(())
        }
        async fn remove_label(
            &self,
            _: &Repo,
            _: u64,
            _: IssueKind,
            label: &str,
        ) -> Result<(), ForgeError> {
            self.note(format!("remove {label}"));
            Ok(())
        }
        async fn update_issue(
            &self,
            _: &Repo,
            _: u64,
            _: IssueKind,
            edit: &IssueEdit,
        ) -> Result<Issue, ForgeError> {
            let mut issue = self.issue.lock().unwrap();
            if let Some(body) = &edit.body {
                issue.body.clone_from(body);
            }
            self.note("edit body".into());
            Ok(issue.clone())
        }
        async fn label_counts(
            &self,
            _: &Repo,
            _: &[String],
        ) -> Result<Vec<crate::model::LabelCount>, ForgeError> {
            unreachable!()
        }
    }

    #[tokio::test]
    async fn set_item_writes_the_body_once() {
        let fake = Fake::new(&["needs-human"], BODY);
        let body = set_item(
            &fake,
            "o/r",
            838,
            IssueKind::Issue,
            0,
            "App ID removed",
            true,
        )
        .await
        .unwrap();
        assert!(body.contains("- [x] App ID removed"));
        let again = set_item(
            &fake,
            "o/r",
            838,
            IssueKind::Issue,
            0,
            "App ID removed",
            true,
        )
        .await
        .unwrap();
        assert_eq!(again, body);
        assert_eq!(fake.writes(), ["edit body"]);
        let gone = set_item(&fake, "o/r", 838, IssueKind::Issue, 9, "nope", true).await;
        assert!(matches!(gone, Err(AnswerError::Invalid(_))));
    }

    fn plain(lead: &str) -> TaskComment<'_> {
        TaskComment {
            lead,
            note: None,
            label: "",
        }
    }

    #[test]
    fn task_comment_marks_the_hand_back_note_as_the_instruction() {
        let comment = TaskComment {
            lead: "Zurück an den Orchestrator.",
            note: Some(
                " Prüft das selbst, z. B. per Browserautomatisierung und den APIs\n<!-- gitoodo:auto --> ",
            ),
            label: "Anweisung von @silvio",
        };
        let text = comment.text(Finish::HandBack).unwrap();
        assert_eq!(
            text,
            "Zurück an den Orchestrator.\n\n**Anweisung von @silvio:**\n\n<!-- gitoodo:instruction v2 -->\n\
             Prüft das selbst, z. B. per Browserautomatisierung und den APIs\n&lt;!-- gitoodo:auto -->\n\
             <!-- /gitoodo:instruction -->"
        );
        assert!(!crate::authorship::is_automated(&text));
        assert!(
            crate::note::instruction(&text)
                .unwrap()
                .starts_with("Prüft das selbst")
        );
        // "Done" carries the note as a plain remark; an unusable label falls back.
        let done = TaskComment {
            label: "**",
            ..comment
        }
        .text(Finish::Done { close: false })
        .unwrap();
        assert!(done.contains("**Note:**\n\nPrüft das selbst"));
        assert_eq!(crate::note::instruction(&done), None);
        // No note: the lead alone, as before.
        assert_eq!(
            plain(" Erledigt. ").text(Finish::HandBack).unwrap(),
            "Erledigt."
        );
    }

    #[tokio::test]
    async fn hand_back_posts_the_instruction_before_the_labels() {
        let fake = Fake::new(&["needs-human"], BODY);
        let comment = TaskComment {
            lead: "Back.",
            note: Some("Do it yourself via the API."),
            label: "Instruction by @silvio",
        };
        finish(
            &fake,
            &Profile::default(),
            "o/r",
            838,
            IssueKind::Issue,
            &comment,
            Finish::HandBack,
        )
        .await
        .unwrap();
        let writes = fake.writes();
        assert_eq!(
            writes[0],
            "comment Back.\n\n**Instruction by @silvio:**\n\n<!-- gitoodo:instruction v2 -->\n\
             Do it yourself via the API.\n<!-- /gitoodo:instruction -->"
        );
        assert_eq!(&writes[1..], ["add ready", "remove needs-human"]);
    }

    #[tokio::test]
    async fn done_removes_needs_human_and_closes_only_on_request() {
        let fake = Fake::new(&["needs-human", "blocked", "priority:p1"], BODY);
        let profile = Profile::default();
        finish(
            &fake,
            &profile,
            "o/r",
            838,
            IssueKind::Issue,
            &plain(" Done. "),
            Finish::Done { close: false },
        )
        .await
        .unwrap();
        assert_eq!(fake.writes(), ["comment Done.", "remove needs-human"]);
        let fake = Fake::new(&["needs-human"], BODY);
        finish(
            &fake,
            &profile,
            "o/r",
            838,
            IssueKind::Issue,
            &plain("Done."),
            Finish::Done { close: true },
        )
        .await
        .unwrap();
        assert_eq!(
            fake.writes(),
            ["comment Done.", "remove needs-human", "close"]
        );
        let empty = finish(
            &fake,
            &profile,
            "o/r",
            838,
            IssueKind::Issue,
            &plain("  "),
            Finish::HandBack,
        )
        .await;
        assert!(matches!(empty, Err(AnswerError::Invalid(_))));
    }

    #[tokio::test]
    async fn hand_back_sets_ready_under_the_profiles_names() {
        let mut profile = Profile::default();
        profile.names.insert("ready".into(), "go".into());
        profile.names.insert("needs-human".into(), "human".into());
        let fake = Fake::new(&["human", "blocked", "priority:p1"], BODY);
        finish(
            &fake,
            &profile,
            "o/r",
            838,
            IssueKind::Issue,
            &plain("Back."),
            Finish::HandBack,
        )
        .await
        .unwrap();
        assert_eq!(
            fake.writes(),
            ["comment Back.", "add go", "remove human", "remove blocked"]
        );
        // An issue in review stays there.
        let fake = Fake::new(&["needs-human", "in-review"], BODY);
        finish(
            &fake,
            &Profile::default(),
            "o/r",
            838,
            IssueKind::Issue,
            &plain("Back."),
            Finish::HandBack,
        )
        .await
        .unwrap();
        assert_eq!(fake.writes(), ["comment Back.", "remove needs-human"]);
    }
}
