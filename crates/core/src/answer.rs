//! Answering a question card.
//! The comment format is defined in `docs/question-format.md` ("Answer comment").

use crate::forge::ForgeAdapter;
use crate::model::{Comment, IssueKind, Repo};
use crate::question::{
    Question, QuestionBlock, QuestionKind, explain_word, identifier, other_word, strip_fences,
    yes_no_word,
};
use crate::sync::SnapshotError;

/// The answer to one question of a block.
#[derive(Debug, Clone, PartialEq, Eq, serde::Deserialize, serde::Serialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum Answer {
    /// Single or multiple choice: the chosen option keys.
    Choice {
        number: usize,
        keys: Vec<String>,
    },
    Yesno {
        number: usize,
        yes: bool,
    },
    Text {
        number: usize,
        text: String,
    },
    /// "please explain better": the question is sent back for a better explanation, with an
    /// optional note on what is unclear. Valid for every question kind.
    Explain {
        number: usize,
        #[serde(default)]
        note: Option<String>,
    },
    /// "none of these fits": the human's own answer to a single or multiple choice instead of the
    /// options. Binding like any other answer, not an explanation request.
    Other {
        number: usize,
        text: String,
    },
}

/// Keyword the app writes for an explanation request (`docs/question-format.md`, "Explanation
/// requests"); every language's word is read.
const EXPLAIN: &str = "explain";

/// Keyword the app writes for an own answer to a choice (`docs/question-format.md`, "Own
/// answers"); every language's word is read.
const OTHER: &str = "other";

impl Answer {
    const fn number(&self) -> usize {
        match self {
            Self::Choice { number, .. }
            | Self::Yesno { number, .. }
            | Self::Text { number, .. }
            | Self::Explain { number, .. }
            | Self::Other { number, .. } => *number,
        }
    }
}

/// Why an answer could not be built or sent.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum AnswerError {
    /// The answer does not fit the question card.
    #[error("invalid answer: {0}")]
    Invalid(String),
    /// The forge refuses closing until its prerequisites are met.
    #[error("the forge prerequisites for closing are not met")]
    CloseBlocked,
    /// The forge request failed.
    #[error("the forge request failed")]
    Forge(SnapshotError),
    /// The answer's files (#2196): `reason` as [`crate::task_files::TaskFileError::reason`],
    /// `file` the one at fault. Nothing was posted.
    #[error("a file of the answer could not be attached")]
    Files {
        reason: &'static str,
        file: Option<String>,
    },
}

impl From<crate::task_files::TaskFileError> for AnswerError {
    fn from(err: crate::task_files::TaskFileError) -> Self {
        Self::Files {
            reason: err.reason(),
            file: err.file().map(str::to_owned),
        }
    }
}

impl From<SnapshotError> for AnswerError {
    fn from(err: SnapshotError) -> Self {
        Self::Forge(err)
    }
}

/// Builds the answer comment for `block`.
///
/// # Errors
/// [`AnswerError::Invalid`] when there is nothing to send, a number is unknown or repeated,
/// or the answer kind or option keys do not match the question.
pub fn format_answer(
    block: &QuestionBlock,
    answers: &[Answer],
    free_text: Option<&str>,
) -> Result<String, AnswerError> {
    if answers.is_empty() {
        return Err(AnswerError::Invalid("no answers given".into()));
    }
    let mut sorted: Vec<&Answer> = answers.iter().collect();
    sorted.sort_by_key(|a| a.number());
    if sorted.windows(2).any(|w| w[0].number() == w[1].number()) {
        return Err(AnswerError::Invalid("a question is answered twice".into()));
    }
    let tokens = sorted
        .into_iter()
        .map(|a| token(block, a))
        .collect::<Result<Vec<_>, _>>()?;
    let mut out = format!(
        "<!-- gitoodo:answer v2 id=\"{}\" -->\n{}",
        block.id,
        tokens.join(" ")
    );
    // The person's note: trimmed, escaped and capped (`crate::note`), never interpreted.
    if let Some(text) = free_text.and_then(crate::note::clean) {
        out.push_str("\n\n");
        out.push_str(&text);
    }
    Ok(out)
}

fn token(block: &QuestionBlock, answer: &Answer) -> Result<String, AnswerError> {
    let number = answer.number();
    let question: &Question = block
        .questions
        .iter()
        .find(|q| q.number == number)
        .ok_or_else(|| AnswerError::Invalid(format!("unknown question {number}")))?;
    let mismatch = || AnswerError::Invalid(format!("wrong answer kind for question {number}"));
    match (answer, question.kind) {
        (Answer::Explain { note, .. }, _) => {
            match note.as_deref().map(str::trim).filter(|n| !n.is_empty()) {
                None => Ok(format!("{number} {EXPLAIN}")),
                Some(note) => {
                    let json = serde_json::to_string(note)
                        .map_err(|err| AnswerError::Invalid(err.to_string()))?;
                    Ok(format!("{number} {EXPLAIN} {json}"))
                }
            }
        }
        // A single choice may carry several keys when the human combines options.
        (Answer::Choice { keys, .. }, QuestionKind::Single | QuestionKind::Multiple) => {
            let mut keys: Vec<String> = keys.iter().map(|k| k.to_lowercase()).collect();
            keys.sort();
            keys.dedup();
            let known = question.options.as_deref().unwrap_or_default();
            if keys.is_empty() || keys.iter().any(|k| !known.iter().any(|o| &o.key == k)) {
                return Err(AnswerError::Invalid(format!(
                    "invalid choice for question {number}"
                )));
            }
            Ok(format!("{number}{}", keys.concat()))
        }
        (Answer::Yesno { yes, .. }, QuestionKind::Yesno) => {
            Ok(format!("{number} {}", if *yes { "yes" } else { "no" }))
        }
        (Answer::Text { text, .. }, QuestionKind::Text) => {
            if text.trim().is_empty() {
                return Err(AnswerError::Invalid(format!(
                    "empty text for question {number}"
                )));
            }
            let json = serde_json::to_string(text.trim())
                .map_err(|err| AnswerError::Invalid(err.to_string()))?;
            Ok(format!("{number} {json}"))
        }
        (Answer::Other { text, .. }, QuestionKind::Single | QuestionKind::Multiple) => {
            if text.trim().is_empty() {
                return Err(AnswerError::Invalid(format!(
                    "empty own answer for question {number}"
                )));
            }
            let json = serde_json::to_string(text.trim())
                .map_err(|err| AnswerError::Invalid(err.to_string()))?;
            Ok(format!("{number} {OTHER} {json}"))
        }
        _ => Err(mismatch()),
    }
}

/// Attributes of `gitoodo:answer v2 id="..."` (the text between `<!--` and `-->`).
fn answer_attrs(inner: &str) -> Option<(u32, &str)> {
    let rest = inner.trim().strip_prefix("gitoodo:answer")?;
    if !rest.starts_with(char::is_whitespace) {
        return None;
    }
    let (version, id) = rest
        .trim()
        .strip_prefix('v')?
        .split_once(char::is_whitespace)?;
    if version.is_empty() || !version.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let id = id.trim_start().strip_prefix("id=\"")?.strip_suffix('"')?;
    (id.len() <= 64 && identifier(id)).then_some((version.parse().ok()?, id))
}

/// The first answer marker and the answer line below it; other versions are not answers.
fn answer_marker(text: &str) -> Option<(&str, &str)> {
    let mut from = 0;
    while let Some(found) = text[from..].find("<!--") {
        let inner = from + found + 4;
        let end = inner + text[inner..].find("-->")?;
        if let Some((version, id)) = answer_attrs(&text[inner..end]) {
            if version != 2 {
                return None;
            }
            let rest = text[end + 3..].trim_start_matches([' ', '\t']);
            let rest = rest.strip_prefix('\n').unwrap_or(rest);
            return Some((id, rest.split('\n').next().unwrap_or_default()));
        }
        from += found + 1;
    }
    None
}

/// End of an entry: whitespace or the end; tolerant reading also accepts `,`, `;` and `.`.
fn entry_ends(tail: &str, strict: bool) -> bool {
    tail.chars()
        .next()
        .is_none_or(|c| c.is_whitespace() || (!strict && matches!(c, ',' | ';' | '.')))
}

/// Length of a quoted JSON string at the start of `text`, including both quotes.
fn quoted_len(text: &str) -> Option<usize> {
    let mut chars = text.char_indices();
    if chars.next()?.1 != '"' {
        return None;
    }
    while let Some((index, c)) = chars.next() {
        match c {
            '\\' => {
                chars.next()?;
            }
            '"' => return Some(index + 1),
            _ => {}
        }
    }
    None
}

/// The value after the number: keys (`bc`), a yes/no word, an explain word with an optional
/// quoted note, an other word with its quoted text, or a quoted text, plus the unread rest. Words
/// are read in every app language (`yes`, `ja`, `sí`, `نعم`, …), case-insensitively.
fn entry_value(number: usize, text: &str) -> Option<(Answer, &str)> {
    let word_len = text
        .find(|c: char| c.is_whitespace() || matches!(c, ',' | ';' | '.' | '"'))
        .unwrap_or(text.len());
    let word = text[..word_len].to_lowercase();
    if explain_word(&word) {
        let rest = &text[word_len..];
        let spaced = rest.trim_start_matches([' ', '\t']);
        if spaced.len() < rest.len()
            && let Some(len) = quoted_len(spaced)
        {
            let note = serde_json::from_str::<String>(&spaced[..len]).ok()?;
            let note = Some(note.trim().to_owned()).filter(|n| !n.is_empty());
            return Some((Answer::Explain { number, note }, &spaced[len..]));
        }
        return Some((Answer::Explain { number, note: None }, rest));
    }
    if other_word(&word) {
        // The own answer needs its text: `1 other "…"`.
        let rest = &text[word_len..];
        let spaced = rest.trim_start_matches([' ', '\t']);
        if spaced.len() == rest.len() {
            return None;
        }
        let len = quoted_len(spaced)?;
        let own = serde_json::from_str::<String>(&spaced[..len]).ok()?;
        return Some((Answer::Other { number, text: own }, &spaced[len..]));
    }
    if let Some(yes) = yes_no_word(&word) {
        return Some((Answer::Yesno { number, yes }, &text[word_len..]));
    }
    if let Some(len) = quoted_len(text) {
        let text_value = serde_json::from_str::<String>(&text[..len]).ok()?;
        return Some((
            Answer::Text {
                number,
                text: text_value,
            },
            &text[len..],
        ));
    }
    let len = text
        .bytes()
        .take_while(|b| matches!(b.to_ascii_lowercase(), b'a'..=b'd'))
        .count();
    let keys: Vec<String> = text[..len]
        .chars()
        .map(|c| c.to_ascii_lowercase().to_string())
        .collect();
    let unique = keys.iter().enumerate().all(|(i, k)| !keys[..i].contains(k));
    (len > 0 && unique).then(|| (Answer::Choice { number, keys }, &text[len..]))
}

/// One entry at the start of `text`. Strict: `1b`, `2 yes`, `3 "text"`. Tolerant: also `1 b`,
/// `1: b`, and the entry may end at `,`, `;` or `.`.
fn entry(text: &str, strict: bool) -> Option<(Answer, &str)> {
    let digits = text.bytes().take_while(u8::is_ascii_digit).count();
    if digits == 0 || (!strict && digits > 3) {
        return None;
    }
    let number: usize = text[..digits].parse().ok()?;
    let after = &text[digits..];
    let (value_text, blank) = if strict {
        let trimmed = after.trim_start_matches([' ', '\t']);
        (trimmed, trimmed.len() != after.len())
    } else {
        (after.strip_prefix(':').unwrap_or(after).trim_start(), true)
    };
    let (answer, tail) = entry_value(number, value_text)?;
    // Strict: keys follow the number directly; words and quoted text need a blank in between.
    if strict && matches!(answer, Answer::Choice { .. }) == blank {
        return None;
    }
    entry_ends(tail, strict).then_some((answer, tail))
}

fn entries(line: &str, strict: bool) -> Option<Vec<Answer>> {
    let separator = |c: char| c.is_whitespace() || (!strict && matches!(c, ',' | ';'));
    let mut rest = line.trim_start_matches(separator);
    let mut answers: Vec<Answer> = Vec::new();
    while !rest.is_empty() {
        let (answer, tail) = entry(rest, strict)?;
        if answers.iter().any(|a| a.number() == answer.number()) {
            return None;
        }
        answers.push(answer);
        let tail = if strict {
            tail
        } else {
            tail.strip_prefix('.').unwrap_or(tail)
        };
        rest = tail.trim_start_matches(separator);
    }
    (!answers.is_empty()).then_some(answers)
}

/// The block id of an answer comment written in the marker format (`format_answer`); `None` if the
/// comment is not a valid one. Quoted markers inside code fences do not count.
#[must_use]
pub fn marker_answer_id(comment: &str) -> Option<String> {
    let text = strip_fences(comment);
    let (id, line) = answer_marker(&text)?;
    entries(line, true)?;
    Some(id.into())
}

/// The forward marker that closes block `id` (`docs/question-format.md`, "Forwarding").
#[must_use]
pub fn forward_marker(id: &str) -> String {
    format!("<!-- gitoodo:forwarded v2 id=\"{id}\" -->")
}

/// Ids of the blocks a comment forwards: every line that is exactly a forward marker with a
/// valid id. Markers inside code fences do not count.
#[must_use]
pub fn forwarded_ids(comment: &str) -> Vec<String> {
    strip_fences(comment)
        .lines()
        .filter_map(|line| {
            let id = line
                .trim()
                .strip_prefix("<!-- gitoodo:forwarded v2 id=\"")?
                .strip_suffix("\" -->")?;
            (id.len() <= 64 && identifier(id)).then(|| id.to_owned())
        })
        .collect()
}

/// Reads an answer comment in the marker format as `(block id, answers)`; `None` if it is not a
/// valid one. The answers are not checked against a block.
#[must_use]
pub fn parse_marker_answer(comment: &str) -> Option<(String, Vec<Answer>)> {
    let text = strip_fences(comment);
    let (id, line) = answer_marker(&text)?;
    Some((id.into(), entries(line, true)?))
}

/// The free text of an answer comment in the marker format: everything after the answer line,
/// trimmed (`docs/question-format.md`, "Answer comment"). `None` when the comment is not a valid
/// answer or carries no free text.
#[must_use]
pub fn marker_answer_note(comment: &str) -> Option<String> {
    let text = comment.replace("\r\n", "\n");
    let stripped = strip_fences(&text);
    let (_, line) = answer_marker(&stripped)?;
    entries(line, true)?;
    // Found again in the text itself: the note may hold fences of its own.
    let (_, raw) = answer_marker(&text)?;
    let start = raw.as_ptr() as usize - text.as_ptr() as usize + raw.len();
    let note = text[start..].trim();
    (!note.is_empty()).then(|| note.to_owned())
}

/// Reads a plain human reply (`1c`, `1 ja, 2: b`, `3 "text"`) as answers to `block`.
/// Only the first line that is not quoted counts, every entry must fit its question, and
/// comments carrying an answer marker are never plain answers. The rules are in
/// `docs/question-format.md` ("Tolerant reading").
#[must_use]
pub fn parse_plain_answer(comment: &str, block: &QuestionBlock) -> Option<Vec<Answer>> {
    if comment.contains("gitoodo:answer") {
        return None;
    }
    let text = strip_fences(comment);
    let line = text
        .lines()
        .map(str::trim)
        .find(|l| !l.is_empty() && !l.starts_with('>'))?;
    let answers = entries(line, false)?;
    answers
        .iter()
        .all(|answer| token(block, answer).is_ok())
        .then_some(answers)
}

/// Finds the repo (`owner/name`) among the ones the token can see.
///
/// # Errors
/// [`SnapshotError`] when the forge cannot list the repos or the token does not see this one.
pub async fn find_repo(adapter: &dyn ForgeAdapter, full_name: &str) -> Result<Repo, SnapshotError> {
    let repos = match adapter.list_repos().await {
        Ok(repos) => repos,
        Err(err) => return Err(SnapshotError::from_forge(err, adapter).await),
    };
    repos
        .into_iter()
        .find(|r| r.full_name == full_name)
        .ok_or_else(|| SnapshotError::Other("not found (404)".into()))
}

/// An issue just created from the app (#569).
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct CreatedIssue {
    pub number: u64,
    pub html_url: String,
}

/// Opens a new issue in `full_name` with `labels` (for example the ready label). The title must
/// not be blank; the body may be empty.
///
/// # Errors
/// [`AnswerError::Invalid`] for a blank title, else the snapshot's categories.
pub async fn create_issue(
    adapter: &dyn ForgeAdapter,
    full_name: &str,
    title: &str,
    body: &str,
    labels: Vec<String>,
) -> Result<CreatedIssue, AnswerError> {
    let title = title.trim();
    if title.is_empty() {
        return Err(AnswerError::Invalid("the title is empty".into()));
    }
    let target = find_repo(adapter, full_name).await?;
    let new = crate::model::NewIssue {
        title: title.to_owned(),
        body: body.trim().to_owned(),
        labels,
        assignees: Vec::new(),
    };
    match adapter.create_issue(&target, &new).await {
        Ok(issue) => Ok(CreatedIssue {
            number: issue.number,
            html_url: issue.html_url,
        }),
        Err(err) => Err(SnapshotError::from_forge(err, adapter).await.into()),
    }
}

/// The milestone release planning works on in one repository (#569), for the app.
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize)]
pub struct PlannedMilestone {
    /// Title of the milestone planning picks; `None` when no milestone is open or the pick is a tie.
    pub title: Option<String>,
    /// Its due date as `YYYY-MM-DD`, when set.
    pub due: Option<String>,
    /// Number of open release milestones (title is a version); more than one open milestone is
    /// also reported as a finding.
    pub open: usize,
    /// The best open milestones cannot be told apart, so planning skips the allocation.
    pub ambiguous: bool,
}

impl PlannedMilestone {
    /// The same pick as the orchestrator's release planning and queue
    /// (`release::next_release_milestone`).
    #[must_use]
    pub fn of(milestones: &[crate::forge::maintenance::Milestone]) -> Self {
        use crate::orchestration::release;
        let open = release::open_releases(milestones).count();
        match release::next_release_milestone(milestones) {
            Ok(Some(m)) => Self {
                title: Some(m.title.clone()),
                due: m.due.clone(),
                open,
                ambiguous: false,
            },
            Ok(None) => Self {
                open,
                ..Self::default()
            },
            Err(_) => Self {
                open,
                ambiguous: true,
                ..Self::default()
            },
        }
    }
}

/// Reads the milestones of `full_name` and returns the one release planning works on.
///
/// # Errors
/// [`AnswerError`] with the same categories as the snapshot.
pub async fn planned_milestone(
    adapter: &dyn ForgeAdapter,
    full_name: &str,
    tag_prefix: &str,
) -> Result<PlannedMilestone, AnswerError> {
    let target = find_repo(adapter, full_name).await?;
    match adapter.milestones(&target).await {
        Ok(milestones) => {
            use crate::orchestration::{published, release};
            let upcoming = published::upcoming_of(adapter, &target, tag_prefix, &milestones).await;
            Ok(PlannedMilestone {
                // Every open release counts, also a published one.
                open: release::open_releases(&milestones).count(),
                ..PlannedMilestone::of(&upcoming)
            })
        }
        Err(err) => Err(SnapshotError::from_forge(err, adapter).await.into()),
    }
}

/// Posts `body` as a comment (answer comment or free comment).
///
/// # Errors
/// [`AnswerError`] with the same categories as the snapshot.
pub async fn post_comment(
    adapter: &dyn ForgeAdapter,
    repo: &str,
    number: u64,
    kind: IssueKind,
    body: &str,
) -> Result<Comment, AnswerError> {
    if body.trim().is_empty() {
        return Err(AnswerError::Invalid("the comment is empty".into()));
    }
    let repo = find_repo(adapter, repo).await?;
    match adapter.post_comment(&repo, number, kind, body).await {
        Ok(comment) => Ok(comment),
        Err(err) => Err(SnapshotError::from_forge(err, adapter).await.into()),
    }
}

/// Closes an issue or pull. A non-empty `reason` is posted as a comment first, so the issue
/// tells why it was closed; if that comment fails, the issue stays open.
///
/// # Errors
/// [`AnswerError`] with the same categories as the snapshot.
pub async fn close_issue(
    adapter: &dyn ForgeAdapter,
    repo: &str,
    number: u64,
    kind: IssueKind,
    reason: Option<&str>,
) -> Result<Option<Comment>, AnswerError> {
    let repo = find_repo(adapter, repo).await?;
    let mut comment = None;
    if let Some(reason) = reason.map(str::trim).filter(|r| !r.is_empty()) {
        match adapter.post_comment(&repo, number, kind, reason).await {
            Ok(posted) => comment = Some(posted),
            Err(err) => return Err(SnapshotError::from_forge(err, adapter).await.into()),
        }
    }
    match adapter.close_issue(&repo, number, kind).await {
        Ok(()) => Ok(comment),
        Err(crate::forge::ForgeError::Rejected { status: 412, .. }) => {
            Err(AnswerError::CloseBlocked)
        }
        Err(err) => Err(SnapshotError::from_forge(err, adapter).await.into()),
    }
}

/// Reopens an issue or pull, e.g. to undo [`close_issue`]. A reason comment posted by the close
/// stays.
///
/// # Errors
/// [`AnswerError`] with the same categories as the snapshot.
pub async fn reopen_issue(
    adapter: &dyn ForgeAdapter,
    repo: &str,
    number: u64,
    kind: IssueKind,
) -> Result<(), AnswerError> {
    let repo = find_repo(adapter, repo).await?;
    match adapter.reopen_issue(&repo, number, kind).await {
        Ok(()) => Ok(()),
        Err(err) => Err(SnapshotError::from_forge(err, adapter).await.into()),
    }
}

/// All comments of an issue or pull, oldest first, e.g. as context for a prompt.
///
/// # Errors
/// [`AnswerError`] with the same categories as the snapshot.
pub async fn issue_comments(
    adapter: &dyn ForgeAdapter,
    repo: &str,
    number: u64,
    kind: IssueKind,
) -> Result<Vec<Comment>, AnswerError> {
    let repo = find_repo(adapter, repo).await?;
    match adapter.list_comments(&repo, number, kind).await {
        Ok(comments) => Ok(comments),
        Err(err) => Err(SnapshotError::from_forge(err, adapter).await.into()),
    }
}

/// An issue or pull with its whole comment thread, for the repo page's item view (#492).
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct IssueThread {
    pub issue: crate::model::Issue,
    /// Oldest first.
    pub comments: Vec<Comment>,
}

/// Reads `repo#number` and all its comments.
///
/// # Errors
/// The snapshot's error categories ([`SnapshotError`]).
pub async fn issue_thread(
    adapter: &dyn ForgeAdapter,
    repo: &str,
    number: u64,
    kind: IssueKind,
) -> Result<IssueThread, AnswerError> {
    let repo = find_repo(adapter, repo).await?;
    let issue = match adapter.get_issue(&repo, number, kind).await {
        Ok(issue) => issue,
        Err(err) => return Err(SnapshotError::from_forge(err, adapter).await.into()),
    };
    match adapter.list_comments(&repo, number, kind).await {
        Ok(comments) => Ok(IssueThread { issue, comments }),
        Err(err) => Err(SnapshotError::from_forge(err, adapter).await.into()),
    }
}

/// Page `page` (from 1) of the closed issues and pulls of `repo`.
///
/// # Errors
/// The snapshot's error categories ([`SnapshotError`]).
pub async fn closed_items(
    adapter: &dyn ForgeAdapter,
    repo: &str,
    page: u32,
) -> Result<crate::model::IssuePage, AnswerError> {
    let repo = find_repo(adapter, repo).await?;
    match adapter.closed_page(&repo, page).await {
        Ok(items) => Ok(items),
        Err(err) => Err(SnapshotError::from_forge(err, adapter).await.into()),
    }
}

/// Posts the answer to one block of an issue.
///
/// # Errors
/// [`AnswerError`] for an invalid answer or a failing request.
pub async fn answer_block(
    adapter: &dyn ForgeAdapter,
    repo: &str,
    number: u64,
    kind: IssueKind,
    block: &QuestionBlock,
    answers: &[Answer],
    free_text: Option<&str>,
) -> Result<Comment, AnswerError> {
    crate::forge::host_gate::interactive(async {
        let body = format_answer(block, answers, free_text)?;
        post_comment(adapter, repo, number, kind, &body).await
    })
    .await
}

/// What [`answer_block_once`] did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Answered {
    /// The answer comment was posted.
    Posted(Comment),
    /// The issue already carries an answer to this block by `login`: nothing was posted.
    Already(Comment),
}

/// The comment of `login` (case-insensitive) that answers block `block_id` in the marker format
/// (`docs/question-format.md`, "Answer comment"), the newest first.
#[must_use]
pub fn marker_answer_by<'a>(
    comments: &'a [Comment],
    block_id: &str,
    login: &str,
) -> Option<&'a Comment> {
    comments.iter().rev().find(|c| {
        c.author.eq_ignore_ascii_case(login)
            && marker_answer_id(&c.body).is_some_and(|id| id == block_id)
    })
}

/// `answer` (an answer comment of [`format_answer`]) with its uploaded `files` linked in its note
/// part, after the person's note (#2196): images shown, other files as links, one per line. The
/// marker and the answer line stay as they are, so the answer reads the same.
#[must_use]
pub fn with_files(
    answer: &str,
    files: &[(
        &crate::task_files::Checked<'_>,
        &crate::forge::attachments::Attached,
    )],
) -> String {
    if files.is_empty() {
        return answer.to_owned();
    }
    crate::task_files::linked_body(answer, files)
}

/// Posts the answer to one block unless the issue already carries one (#1873): reads the
/// issue's comments right before posting and refuses when `login` (the account the answer goes
/// out under) answered this block in the marker format, from another computer, a browser or a
/// second client of this app. Only the answering account's own comments count, so nobody else
/// can block an answer with a copied marker. A failing read posts nothing.
///
/// `files` (#2196) are checked before anything goes out, uploaded once the answer may be posted
/// and linked in its note part ([`with_files`]); a file that fails posts no answer.
///
/// # Errors
/// [`AnswerError`] for an invalid answer, a file that cannot be attached or a failing request.
#[expect(
    clippy::too_many_arguments,
    reason = "the same flat arguments as answer_block plus the login and the files"
)]
pub async fn answer_block_once(
    adapter: &dyn ForgeAdapter,
    repo: &str,
    number: u64,
    kind: IssueKind,
    block: &QuestionBlock,
    answers: &[Answer],
    free_text: Option<&str>,
    login: &str,
    files: &[crate::task_files::NewFile],
) -> Result<Answered, AnswerError> {
    crate::forge::host_gate::interactive(async {
        let body = format_answer(block, answers, free_text)?;
        let checked = crate::task_files::check(files)?;
        if !checked.is_empty()
            && adapter.attachment_support() == crate::forge::attachments::AttachmentSupport::None
        {
            return Err(crate::task_files::TaskFileError::ForgeUnsupported.into());
        }
        let found = find_repo(adapter, repo).await?;
        let comments = match adapter.list_comments(&found, number, kind).await {
            Ok(comments) => comments,
            Err(err) => return Err(SnapshotError::from_forge(err, adapter).await.into()),
        };
        if let Some(answer) = marker_answer_by(&comments, &block.id, login) {
            return Ok(Answered::Already(answer.clone()));
        }
        let attached = crate::task_files::upload_all(adapter, &found, number, &checked).await?;
        let pairs: Vec<_> = checked.iter().zip(attached.iter()).collect();
        let body = with_files(&body, &pairs);
        match adapter.post_comment(&found, number, kind, &body).await {
            Ok(comment) => Ok(Answered::Posted(comment)),
            Err(err) => Err(SnapshotError::from_forge(err, adapter).await.into()),
        }
    })
    .await
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::forge::ForgeError;
    use crate::model::{Issue, IssueQuery, LabelCount, User};
    use crate::question::parse_questions;
    use crate::store::views::IssueFilterConfig;
    use crate::sync::question_snapshot;
    use async_trait::async_trait;
    use std::sync::Mutex;
    use time::OffsetDateTime;

    const BODY: &str = "<!-- gitoodo:questions v2 id=\"rel\" kind=\"worker\" -->\n\
        @me **Me**\n\
        1. Which? (multiple)\n   a) One\n   b) Two\n   c) Three\n   Recommendation: a\n\
        2. Sure? (yes/no)\n\
        3. Why? (text)\n\
        <!-- /gitoodo:questions -->\n";

    /// Fake forge with one repo, one issue and a mutable comment list.
    struct Fake {
        comments: Mutex<Vec<Comment>>,
        fail: Option<fn() -> ForgeError>,
        /// Fails only the close call, after a reason comment went through.
        fail_close: Option<fn() -> ForgeError>,
        closed: Mutex<Vec<u64>>,
        /// Fails reading the comments.
        fail_list: bool,
        /// Where files go (#2196); `None` like GitHub.
        support: crate::forge::attachments::AttachmentSupport,
        /// `upload <name> to <issue>` per uploaded file.
        uploads: Mutex<Vec<String>>,
        /// Fails the upload of this file name.
        fail_upload: Option<&'static str>,
    }

    impl Fake {
        fn new() -> Self {
            Self {
                comments: Mutex::default(),
                fail: None,
                fail_close: None,
                closed: Mutex::default(),
                fail_list: false,
                support: crate::forge::attachments::AttachmentSupport::None,
                uploads: Mutex::default(),
                fail_upload: None,
            }
        }
        fn repo() -> Repo {
            Repo {
                full_name: "o/r".into(),
                owner: "o".into(),
                size_kb: None,
                forge_id: 1,
                html_url: "http://x/o/r".into(),
            }
        }
    }

    #[async_trait]
    impl ForgeAdapter for Fake {
        fn attachment_support(&self) -> crate::forge::attachments::AttachmentSupport {
            self.support
        }
        async fn upload_attachment(
            &self,
            _: &Repo,
            number: Option<u64>,
            file: &crate::forge::http::MultipartFile<'_>,
        ) -> Result<crate::forge::attachments::Attached, ForgeError> {
            if self.fail_upload == Some(file.name) {
                return Err(ForgeError::Rejected {
                    status: 422,
                    message: "This file extension or type is not allowed".into(),
                });
            }
            self.uploads
                .lock()
                .unwrap()
                .push(format!("upload {} to {number:?}", file.name));
            Ok(crate::forge::attachments::Attached {
                name: file.name.to_owned(),
                link: format!("/attachments/{}", file.name),
            })
        }
        async fn current_user(&self) -> Result<User, ForgeError> {
            Ok(User {
                login: "me".into(),
                display_name: None,
                avatar_url: None,
            })
        }
        async fn missing_scopes(&self) -> Result<Vec<String>, ForgeError> {
            Ok(vec!["write:issue".into()])
        }
        async fn list_repos(&self) -> Result<Vec<Repo>, ForgeError> {
            Ok(vec![Self::repo()])
        }
        async fn list_issues(&self, _: &Repo, _: &IssueQuery) -> Result<Vec<Issue>, ForgeError> {
            Ok(vec![Issue {
                repo: "o/r".into(),
                number: 1,
                kind: IssueKind::Issue,
                title: "T".into(),
                body: BODY.into(),
                labels: Vec::new(),
                assignees: vec!["me".into()],
                author: "bot".into(),
                last_commenter: None,
                comments: 0,
                open: true,
                updated_at: OffsetDateTime::UNIX_EPOCH,
                html_url: "http://x/o/r/issues/1".into(),
            }])
        }
        async fn get_issue(&self, _: &Repo, _: u64, _: IssueKind) -> Result<Issue, ForgeError> {
            unreachable!()
        }
        async fn list_comments(
            &self,
            _: &Repo,
            _: u64,
            _: IssueKind,
        ) -> Result<Vec<Comment>, ForgeError> {
            if self.fail_list {
                return Err(ForgeError::Unreachable);
            }
            Ok(self.comments.lock().unwrap().clone())
        }
        async fn post_comment(
            &self,
            _: &Repo,
            _: u64,
            _: IssueKind,
            body: &str,
        ) -> Result<Comment, ForgeError> {
            if let Some(fail) = self.fail {
                return Err(fail());
            }
            let comment = Comment {
                id: 1,
                author: "me".into(),
                body: body.into(),
                created_at: OffsetDateTime::UNIX_EPOCH,
                html_url: String::new(),
            };
            self.comments.lock().unwrap().push(comment.clone());
            Ok(comment)
        }
        async fn close_issue(&self, _: &Repo, number: u64, _: IssueKind) -> Result<(), ForgeError> {
            if let Some(fail) = self.fail.or(self.fail_close) {
                return Err(fail());
            }
            self.closed.lock().unwrap().push(number);
            Ok(())
        }
        async fn reopen_issue(
            &self,
            _: &Repo,
            number: u64,
            _: IssueKind,
        ) -> Result<(), ForgeError> {
            if let Some(fail) = self.fail {
                return Err(fail());
            }
            self.closed.lock().unwrap().retain(|n| *n != number);
            Ok(())
        }
        async fn label_counts(
            &self,
            _: &Repo,
            _: &[String],
        ) -> Result<Vec<LabelCount>, ForgeError> {
            unreachable!()
        }
        async fn create_issue(
            &self,
            _: &Repo,
            new: &crate::model::NewIssue,
        ) -> Result<Issue, ForgeError> {
            if let Some(fail) = self.fail {
                return Err(fail());
            }
            let mut issue = self
                .list_issues(&Self::repo(), &IssueQuery::default())
                .await?[0]
                .clone();
            issue.number = 7;
            issue.title.clone_from(&new.title);
            issue.labels.clone_from(&new.labels);
            issue.html_url = "http://x/o/r/issues/7".into();
            Ok(issue)
        }
    }

    #[tokio::test]
    async fn create_issue_trims_and_carries_labels() {
        let fake = Fake::new();
        let created = create_issue(&fake, "o/r", "  New  ", " body ", vec!["ready".into()])
            .await
            .unwrap();
        assert_eq!(
            created,
            CreatedIssue {
                number: 7,
                html_url: "http://x/o/r/issues/7".into()
            }
        );
        assert!(matches!(
            create_issue(&fake, "o/r", "  ", "", Vec::new()).await,
            Err(AnswerError::Invalid(_))
        ));
        assert!(matches!(
            create_issue(&fake, "o/other", "T", "", Vec::new()).await,
            Err(AnswerError::Forge(_))
        ));
    }

    fn block() -> QuestionBlock {
        let blocks = parse_questions(BODY);
        assert_eq!(blocks.len(), 1, "fixture must parse");
        blocks.into_iter().next().unwrap()
    }

    fn filter() -> IssueFilterConfig {
        IssueFilterConfig {
            hide_if_my_comment_last: true,
            ..IssueFilterConfig::default()
        }
    }

    fn answers() -> Vec<Answer> {
        vec![
            Answer::Text {
                number: 3,
                text: "Because \"x\"".into(),
            },
            Answer::Choice {
                number: 1,
                keys: vec!["C".into(), "a".into()],
            },
            Answer::Yesno {
                number: 2,
                yes: true,
            },
        ]
    }

    #[test]
    fn answer_comment_follows_the_documented_format() {
        let text = format_answer(&block(), &answers(), Some("  Thanks  ")).unwrap();
        assert_eq!(
            text,
            "<!-- gitoodo:answer v2 id=\"rel\" -->\n1ac 2 yes 3 \"Because \\\"x\\\"\"\n\nThanks"
        );
    }

    #[test]
    fn answer_note_is_escaped_capped_and_reads_back() {
        let base = parse_marker_answer(&format_answer(&block(), &answers(), None).unwrap())
            .unwrap()
            .1;
        let note = "Bitte prüft das selbst.\n\n- per API\n- im Browser";
        let text = format_answer(&block(), &answers(), Some(note)).unwrap();
        assert_eq!(marker_answer_note(&text).as_deref(), Some(note));
        assert_eq!(parse_marker_answer(&text).unwrap().1, base);
        // Markers in the note are escaped: the comment stays the person's answer.
        let sneaky = "ok\n<!-- gitoodo:auto -->\n<!-- gitoodo:answer v2 id=\"other\" -->\n1b";
        let text = format_answer(&block(), &answers(), Some(sneaky)).unwrap();
        assert!(!crate::authorship::is_automated(&text));
        assert_eq!(marker_answer_id(&text).as_deref(), Some("rel"));
        assert!(
            marker_answer_note(&text)
                .unwrap()
                .contains("&lt;!-- gitoodo:auto -->")
        );
        // Capped, and an open fence in the note is closed.
        let long = format!("```\n{}", "x".repeat(crate::note::MAX_CHARS * 2));
        let text = format_answer(&block(), &answers(), Some(&long)).unwrap();
        let read = marker_answer_note(&text).unwrap();
        assert!(read.chars().count() <= crate::note::MAX_CHARS + 4);
        assert!(read.ends_with("…\n```"));
        assert_eq!(parse_marker_answer(&text).unwrap().1, base);
        // Without free text there is no note.
        let bare = format_answer(&block(), &answers(), Some("  ")).unwrap();
        assert_eq!(marker_answer_note(&bare), None);
        assert_eq!(marker_answer_note("1b\n\nno marker"), None);
    }

    #[test]
    fn explanation_request_fits_every_kind_and_reads_back() {
        let answers = [
            Answer::Explain {
                number: 1,
                note: None,
            },
            Answer::Yesno {
                number: 2,
                yes: true,
            },
            Answer::Explain {
                number: 3,
                note: Some(" What is \"x\"? ".into()),
            },
        ];
        let text = format_answer(&block(), &answers, Some("Note")).unwrap();
        assert_eq!(
            text,
            "<!-- gitoodo:answer v2 id=\"rel\" -->\n1 explain 2 yes 3 explain \"What is \\\"x\\\"?\"\n\nNote"
        );
        assert_eq!(marker_answer_id(&text).as_deref(), Some("rel"));
        let empty = [Answer::Explain {
            number: 2,
            note: Some("  ".into()),
        }];
        assert_eq!(
            format_answer(&block(), &empty, None).unwrap(),
            "<!-- gitoodo:answer v2 id=\"rel\" -->\n2 explain"
        );
        let parsed = entries("1 Erklären 3 EXPLAIN \"Why?\"", true).unwrap();
        assert_eq!(
            parsed,
            [
                Answer::Explain {
                    number: 1,
                    note: None
                },
                Answer::Explain {
                    number: 3,
                    note: Some("Why?".into())
                }
            ]
        );
        for line in ["1explain", "1 explainx", "1 explain \"open"] {
            assert!(entries(line, true).is_none(), "{line}");
        }
    }

    #[test]
    fn own_answer_fits_only_choices_and_reads_back() {
        let own = [Answer::Other {
            number: 1,
            text: " Only \"Linux\" ".into(),
        }];
        let text = format_answer(&block(), &own, None).unwrap();
        assert_eq!(
            text,
            "<!-- gitoodo:answer v2 id=\"rel\" -->\n1 other \"Only \\\"Linux\\\"\""
        );
        assert_eq!(
            parse_marker_answer(&text),
            Some((
                "rel".into(),
                vec![Answer::Other {
                    number: 1,
                    text: "Only \"Linux\"".into()
                }]
            ))
        );
        for number in [2, 3] {
            let wrong = [Answer::Other {
                number,
                text: "x".into(),
            }];
            assert!(format_answer(&block(), &wrong, None).is_err(), "{number}");
        }
        let empty = [Answer::Other {
            number: 1,
            text: "  ".into(),
        }];
        assert!(format_answer(&block(), &empty, None).is_err());
        for word in ["other", "Anders", "otro", "أخرى", "अन्य", "其他"] {
            let line = format!("1 {word} \"x\" 2 yes");
            assert_eq!(entries(&line, true).map(|a| a.len()), Some(2), "{word}");
        }
        for line in ["1 other", "1other \"x\"", "1 other\"x\"", "1 other \"open"] {
            assert!(entries(line, true).is_none(), "{line}");
        }
    }

    #[test]
    fn yes_no_and_explain_words_are_read_in_every_app_language() {
        let yes = ["yes", "YES", "ja", "Sí", "نعم", "हाँ", "是"];
        let no = ["no", "Nein", "لا", "नहीं", "否"];
        for (words, want) in [(&yes[..], true), (&no[..], false)] {
            for word in words {
                let line = format!("2 {word}");
                assert_eq!(
                    entries(&line, true),
                    Some(vec![Answer::Yesno {
                        number: 2,
                        yes: want
                    }]),
                    "{word}"
                );
            }
        }
        for word in ["erklären", "explicar", "اشرح", "解释"] {
            let line = format!("1 {word} \"?\"");
            assert_eq!(
                entries(&line, true),
                Some(vec![Answer::Explain {
                    number: 1,
                    note: Some("?".into())
                }]),
                "{word}"
            );
        }
    }

    #[test]
    fn single_choice_accepts_combined_options() {
        let blocks = parse_questions(
            "<!-- gitoodo:questions v2 id=\"one\" kind=\"worker\" -->\n\
             1. Which?\n   a) One\n   b) Two\n   c) Three\n   Recommendation: a\n\
             <!-- /gitoodo:questions -->\n",
        );
        let single = blocks.first().expect("fixture must parse");
        let combined = [Answer::Choice {
            number: 1,
            keys: vec!["c".into(), "B".into()],
        }];
        assert_eq!(
            format_answer(single, &combined, None).unwrap(),
            "<!-- gitoodo:answer v2 id=\"one\" -->\n1bc"
        );
    }

    #[test]
    fn partial_answer_is_allowed() {
        let a = [Answer::Yesno {
            number: 2,
            yes: false,
        }];
        let text = format_answer(&block(), &a, None).unwrap();
        assert_eq!(text, "<!-- gitoodo:answer v2 id=\"rel\" -->\n2 no");
    }

    #[test]
    fn invalid_answers_are_rejected() {
        let b = block();
        let bad: [Vec<Answer>; 5] = [
            vec![],
            vec![Answer::Choice {
                number: 1,
                keys: vec!["z".into()],
            }],
            vec![Answer::Choice {
                number: 1,
                keys: vec![],
            }],
            vec![Answer::Yesno {
                number: 1,
                yes: true,
            }],
            vec![
                Answer::Yesno {
                    number: 2,
                    yes: true,
                },
                Answer::Yesno {
                    number: 2,
                    yes: false,
                },
            ],
        ];
        for answers in bad {
            assert!(matches!(
                format_answer(&b, &answers, None),
                Err(AnswerError::Invalid(_))
            ));
        }
        let unknown = [Answer::Yesno {
            number: 9,
            yes: true,
        }];
        assert!(format_answer(&b, &unknown, None).is_err());
    }

    #[tokio::test]
    async fn answered_item_leaves_the_next_snapshot() {
        let fake = Fake::new();
        let repos = [Fake::repo()];
        let before = question_snapshot(&fake, "http://x", "acc", &filter(), &repos)
            .await
            .unwrap();
        assert_eq!(before.len(), 1);

        answer_block(
            &fake,
            "o/r",
            1,
            IssueKind::Issue,
            &before[0].blocks[0],
            &answers(),
            None,
        )
        .await
        .unwrap();
        assert!(
            fake.comments.lock().unwrap()[0]
                .body
                .starts_with("<!-- gitoodo:answer v2 id=\"rel\" -->")
        );

        let after = question_snapshot(&fake, "http://x", "acc", &filter(), &repos)
            .await
            .unwrap();
        assert!(after.is_empty());
    }

    async fn open_block(fake: &Fake) -> QuestionBlock {
        let snapshot = question_snapshot(fake, "http://x", "acc", &filter(), &[Fake::repo()])
            .await
            .unwrap();
        snapshot[0].blocks[0].clone()
    }

    #[tokio::test]
    async fn answer_once_posts_when_the_issue_has_no_answer_yet() {
        let fake = Fake::new();
        let block = open_block(&fake).await;
        let done = answer_block_once(
            &fake,
            "o/r",
            1,
            IssueKind::Issue,
            &block,
            &answers(),
            None,
            "me",
            &[],
        )
        .await
        .unwrap();
        assert!(matches!(done, Answered::Posted(_)));
        assert_eq!(fake.comments.lock().unwrap().len(), 1);
    }

    #[tokio::test]
    async fn answer_once_refuses_a_block_its_login_already_answered() {
        let fake = Fake::new();
        let block = open_block(&fake).await;
        answer_block(&fake, "o/r", 1, IssueKind::Issue, &block, &answers(), None)
            .await
            .unwrap();
        // The second client: the fresh read finds the first answer, nothing is posted.
        let again = answer_block_once(
            &fake,
            "o/r",
            1,
            IssueKind::Issue,
            &block,
            &answers(),
            None,
            "ME",
            &[],
        )
        .await
        .unwrap();
        let Answered::Already(first) = again else {
            panic!("a second answer was posted");
        };
        assert!(first.body.contains("id=\"rel\""));
        assert_eq!(fake.comments.lock().unwrap().len(), 1);
    }

    #[tokio::test]
    async fn answer_once_ignores_markers_of_others_and_of_other_blocks() {
        let fake = Fake::new();
        let block = open_block(&fake).await;
        let comment = |author: &str, body: &str| Comment {
            id: 9,
            author: author.into(),
            body: body.into(),
            created_at: OffsetDateTime::UNIX_EPOCH,
            html_url: String::new(),
        };
        fake.comments.lock().unwrap().extend([
            // Someone else copied the marker: no reason to refuse the asked person.
            comment("someone", "<!-- gitoodo:answer v2 id=\"rel\" -->\n2 yes"),
            // An answer to another card of the issue.
            comment("me", "<!-- gitoodo:answer v2 id=\"other\" -->\n2 yes"),
        ]);
        let done = answer_block_once(
            &fake,
            "o/r",
            1,
            IssueKind::Issue,
            &block,
            &answers(),
            None,
            "me",
            &[],
        )
        .await
        .unwrap();
        assert!(matches!(done, Answered::Posted(_)));
    }

    #[tokio::test]
    async fn answer_once_posts_nothing_when_the_read_fails() {
        let mut fake = Fake::new();
        let block = open_block(&fake).await;
        fake.fail_list = true;
        let failed = answer_block_once(
            &fake,
            "o/r",
            1,
            IssueKind::Issue,
            &block,
            &answers(),
            None,
            "me",
            &[],
        )
        .await;
        assert_eq!(failed, Err(AnswerError::Forge(SnapshotError::Unreachable)));
        assert!(fake.comments.lock().unwrap().is_empty());
    }

    const PNG: &[u8] = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR";

    fn files() -> Vec<crate::task_files::NewFile> {
        vec![
            crate::task_files::NewFile {
                id: "f1".into(),
                name: "reference.png".into(),
                bytes: PNG.to_vec(),
            },
            crate::task_files::NewFile {
                id: "f2".into(),
                name: "notes.md".into(),
                bytes: b"# Notes\nkeep the margin".to_vec(),
            },
        ]
    }

    /// #2196: the files go up first and are linked after the note, so the comment is still an
    /// answer with the same answer line and note, and the files are part of the note.
    #[tokio::test]
    async fn answer_files_are_uploaded_and_linked_after_the_note() {
        let mut fake = Fake::new();
        fake.support = crate::forge::attachments::AttachmentSupport::OnIssue;
        let block = open_block(&fake).await;
        let done = answer_block_once(
            &fake,
            "o/r",
            1,
            IssueKind::Issue,
            &block,
            &answers(),
            Some("Like this one."),
            "me",
            &files(),
        )
        .await
        .unwrap();
        let Answered::Posted(comment) = done else {
            panic!("not posted");
        };
        assert_eq!(
            *fake.uploads.lock().unwrap(),
            vec![
                "upload reference.png to Some(1)",
                "upload notes.md to Some(1)"
            ]
        );
        assert!(
            comment.body.ends_with(
                "Like this one.\n\n![reference.png](/attachments/reference.png)\n\
                 [notes.md](/attachments/notes.md)"
            ),
            "{}",
            comment.body
        );
        let (id, parsed) = parse_marker_answer(&comment.body).unwrap();
        assert_eq!(id, "rel");
        assert_eq!(parsed.len(), answers().len());
        let note = marker_answer_note(&comment.body).unwrap();
        assert!(note.starts_with("Like this one."), "{note}");
        assert!(note.contains("](/attachments/notes.md)"), "{note}");
    }

    /// Without a note the files alone are the note part; GitLab uploads to the project.
    #[tokio::test]
    async fn answer_files_without_a_note_and_to_the_project() {
        let mut fake = Fake::new();
        fake.support = crate::forge::attachments::AttachmentSupport::BeforeIssue;
        let block = open_block(&fake).await;
        let done = answer_block_once(
            &fake,
            "o/r",
            1,
            IssueKind::Issue,
            &block,
            &answers(),
            None,
            "me",
            &files()[..1],
        )
        .await
        .unwrap();
        let Answered::Posted(comment) = done else {
            panic!("not posted");
        };
        assert_eq!(
            *fake.uploads.lock().unwrap(),
            vec!["upload reference.png to None"]
        );
        assert_eq!(
            marker_answer_note(&comment.body).as_deref(),
            Some("![reference.png](/attachments/reference.png)")
        );
    }

    /// A forge without issue files, a file of a kind no answer takes and a failed upload post
    /// nothing, and name why.
    #[tokio::test]
    async fn answer_files_that_cannot_go_post_no_answer() {
        let fake = Fake::new();
        let block = open_block(&fake).await;
        let unsupported = answer_block_once(
            &fake,
            "o/r",
            1,
            IssueKind::Issue,
            &block,
            &answers(),
            None,
            "me",
            &files(),
        )
        .await;
        assert_eq!(
            unsupported,
            Err(AnswerError::Files {
                reason: "forge_unsupported",
                file: None
            })
        );

        let mut fake = Fake::new();
        fake.support = crate::forge::attachments::AttachmentSupport::OnIssue;
        let program = vec![crate::task_files::NewFile {
            id: "x".into(),
            name: "tool.png".into(),
            bytes: b"MZ\x90\0".to_vec(),
        }];
        let refused = answer_block_once(
            &fake,
            "o/r",
            1,
            IssueKind::Issue,
            &block,
            &answers(),
            None,
            "me",
            &program,
        )
        .await;
        assert_eq!(
            refused,
            Err(AnswerError::Files {
                reason: "unsupported_type",
                file: Some("tool.png".into())
            })
        );

        fake.fail_upload = Some("notes.md");
        let failed = answer_block_once(
            &fake,
            "o/r",
            1,
            IssueKind::Issue,
            &block,
            &answers(),
            None,
            "me",
            &files(),
        )
        .await;
        assert_eq!(
            failed,
            Err(AnswerError::Files {
                reason: "unsupported_type",
                file: Some("notes.md".into())
            })
        );
        assert!(fake.comments.lock().unwrap().is_empty());
    }

    #[tokio::test]
    async fn simultaneous_answers_under_the_item_lock_post_once() {
        let fake = std::sync::Arc::new(Fake::new());
        let block = open_block(&fake).await;
        let locks = std::sync::Arc::new(crate::answer_lock::ItemLocks::default());
        let mut tasks = Vec::new();
        for _ in 0..2 {
            let (fake, block, locks) = (
                std::sync::Arc::clone(&fake),
                block.clone(),
                std::sync::Arc::clone(&locks),
            );
            tasks.push(tokio::spawn(async move {
                let _turn = locks.take("acc\u{0}o/r#1").await;
                answer_block_once(
                    fake.as_ref(),
                    "o/r",
                    1,
                    IssueKind::Issue,
                    &block,
                    &answers(),
                    None,
                    "me",
                    &[],
                )
                .await
                .unwrap()
            }));
        }
        let mut posted = 0;
        let mut refused = 0;
        for task in tasks {
            match task.await.unwrap() {
                Answered::Posted(_) => posted += 1,
                Answered::Already(_) => refused += 1,
            }
        }
        assert_eq!((posted, refused), (1, 1));
        assert_eq!(fake.comments.lock().unwrap().len(), 1);
    }

    #[tokio::test]
    async fn free_comment_is_posted_and_empty_one_rejected() {
        let fake = Fake::new();
        post_comment(&fake, "o/r", 1, IssueKind::Issue, "Hello")
            .await
            .unwrap();
        assert_eq!(fake.comments.lock().unwrap()[0].body, "Hello");
        assert!(matches!(
            post_comment(&fake, "o/r", 1, IssueKind::Issue, "  ").await,
            Err(AnswerError::Invalid(_))
        ));
    }

    #[tokio::test]
    async fn issue_comments_returns_every_comment_and_unknown_repo_fails() {
        let fake = Fake::new();
        for body in ["one", "two", "three", "four"] {
            post_comment(&fake, "o/r", 1, IssueKind::Issue, body)
                .await
                .unwrap();
        }
        let comments = issue_comments(&fake, "o/r", 1, IssueKind::Issue)
            .await
            .unwrap();
        let bodies: Vec<&str> = comments.iter().map(|c| c.body.as_str()).collect();
        assert_eq!(bodies, ["one", "two", "three", "four"]);
        assert!(
            issue_comments(&fake, "o/missing", 1, IssueKind::Issue)
                .await
                .is_err()
        );
    }

    #[tokio::test]
    async fn errors_use_the_snapshot_categories() {
        let mut fake = Fake::new();
        fake.fail = Some(|| ForgeError::Unauthorized);
        assert_eq!(
            post_comment(&fake, "o/r", 1, IssueKind::Issue, "x").await,
            Err(AnswerError::Forge(SnapshotError::InvalidToken))
        );
        // A 403 without a scope name asks the adapter for the missing scope.
        fake.fail = Some(|| ForgeError::Forbidden {
            missing_scope: None,
        });
        assert_eq!(
            post_comment(&fake, "o/r", 1, IssueKind::Issue, "x").await,
            Err(AnswerError::Forge(SnapshotError::MissingScope(
                "write:issue".into()
            )))
        );
        fake.fail = Some(|| ForgeError::Unreachable);
        assert_eq!(
            post_comment(&fake, "o/r", 1, IssueKind::Issue, "x").await,
            Err(AnswerError::Forge(SnapshotError::Unreachable))
        );
        fake.fail = Some(|| ForgeError::Tls);
        assert_eq!(
            post_comment(&fake, "o/r", 1, IssueKind::Issue, "x").await,
            Err(AnswerError::Forge(SnapshotError::Tls))
        );
    }

    #[tokio::test]
    async fn close_posts_the_reason_first_and_skips_an_empty_one() {
        let fake = Fake::new();
        let comment = close_issue(&fake, "o/r", 1, IssueKind::Issue, Some(" Done elsewhere "))
            .await
            .unwrap();
        assert_eq!(comment.unwrap().body, "Done elsewhere");
        assert_eq!(*fake.closed.lock().unwrap(), [1]);

        let quiet = Fake::new();
        assert!(
            close_issue(&quiet, "o/r", 2, IssueKind::Issue, Some("  "))
                .await
                .unwrap()
                .is_none()
        );
        assert!(quiet.comments.lock().unwrap().is_empty());
        assert_eq!(*quiet.closed.lock().unwrap(), [2]);
    }

    #[tokio::test]
    async fn close_errors_keep_the_issue_open_and_name_the_scope() {
        let mut fake = Fake::new();
        // The reason comment fails: nothing is closed.
        fake.fail = Some(|| ForgeError::Unauthorized);
        assert_eq!(
            close_issue(&fake, "o/r", 1, IssueKind::Issue, Some("why")).await,
            Err(AnswerError::Forge(SnapshotError::InvalidToken))
        );
        assert!(fake.closed.lock().unwrap().is_empty());
        // Comment allowed, close refused: the error names the missing permission.
        fake.fail = None;
        fake.fail_close = Some(|| ForgeError::Forbidden {
            missing_scope: None,
        });
        assert_eq!(
            close_issue(&fake, "o/r", 1, IssueKind::Issue, None).await,
            Err(AnswerError::Forge(SnapshotError::MissingScope(
                "write:issue".into()
            )))
        );
        assert!(
            close_issue(&fake, "o/missing", 1, IssueKind::Issue, None)
                .await
                .is_err()
        );
    }

    #[tokio::test]
    async fn close_precondition_keeps_the_issue_open() {
        let mut fake = Fake::new();
        fake.fail_close = Some(|| ForgeError::Rejected {
            status: 412,
            message: "open dependencies".into(),
        });
        assert_eq!(
            close_issue(&fake, "o/r", 1, IssueKind::Issue, None).await,
            Err(AnswerError::CloseBlocked)
        );
        assert!(fake.closed.lock().unwrap().is_empty());
        assert!(fake.comments.lock().unwrap().is_empty());
    }

    #[tokio::test]
    async fn reopen_undoes_a_close_and_names_the_scope_when_refused() {
        let mut fake = Fake::new();
        close_issue(&fake, "o/r", 1, IssueKind::Issue, None)
            .await
            .unwrap();
        reopen_issue(&fake, "o/r", 1, IssueKind::Issue)
            .await
            .unwrap();
        assert!(fake.closed.lock().unwrap().is_empty());

        fake.fail = Some(|| ForgeError::Forbidden {
            missing_scope: None,
        });
        assert_eq!(
            reopen_issue(&fake, "o/r", 1, IssueKind::Issue).await,
            Err(AnswerError::Forge(SnapshotError::MissingScope(
                "write:issue".into()
            )))
        );
    }

    #[test]
    fn planned_milestone_follows_the_planning_pick() {
        use crate::forge::maintenance::Milestone;
        let ms = |id, title: &str, open, due: Option<&str>| Milestone {
            id,
            title: title.into(),
            open,
            due: due.map(Into::into),
            ..Milestone::default()
        };
        assert_eq!(PlannedMilestone::of(&[]), PlannedMilestone::default());
        let picked = PlannedMilestone::of(&[
            ms(1, "v1.2.0", true, Some("2026-12-01")),
            ms(2, "v1.1.0", true, Some("2026-11-20")),
            ms(3, "v1.0.0", false, None),
        ]);
        assert_eq!(picked.title.as_deref(), Some("v1.1.0"));
        assert_eq!(picked.due.as_deref(), Some("2026-11-20"));
        assert_eq!(picked.open, 2);
        assert!(!picked.ambiguous);
        let tie = PlannedMilestone::of(&[
            ms(1, "v1.2", true, Some("2026-12-01")),
            ms(2, "1.2", true, Some("2026-12-01")),
        ]);
        assert!(tie.ambiguous && tie.title.is_none() && tie.open == 2);
        // Only release milestones count: a sprint is neither picked nor counted.
        let sprint = PlannedMilestone::of(&[ms(1, "Sprint 12", true, Some("2026-11-01"))]);
        assert!(sprint.title.is_none() && !sprint.ambiguous && sprint.open == 0);
    }
}
