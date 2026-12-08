//! A new task with files (#1459), and the files of an answer (#2196): checking the files, uploading
//! them and linking them in the issue text or the answer comment, so people on the forge and the
//! worker see them.
//!
//! The text links a file it shows as `attachment:<id>` (`![shot.png](attachment:1)`); on create
//! each link gets the file's address on the forge, and a file the text does not link is listed
//! at its end.
//!
//! Order, so no half-done task is taken by the autopilot:
//! - GitLab keeps uploads per project: all files first, then the issue, ready at once. A failed
//!   upload creates nothing.
//! - Gitea/Forgejo attach files to an existing issue: the issue is created not ready, the files
//!   go up, the text is linked, and only then the ready label is set. A failure leaves an issue
//!   that is not ready; the retry ([`TaskDraft::resume`]) continues on it and skips the files
//!   it already holds.

use crate::answer::{CreatedIssue, find_repo};
use crate::forge::attachments::{Attached, AttachmentSupport};
use crate::forge::http::MultipartFile;
use crate::forge::{ForgeAdapter, ForgeError};
use crate::model::{IssueEdit, IssueKind, NewIssue};
use crate::sync::SnapshotError;

/// Largest single file.
pub const MAX_FILE_BYTES: usize = 10 * 1024 * 1024;
/// Largest sum of a task's files.
pub const MAX_TOTAL_BYTES: usize = 25 * 1024 * 1024;
/// Most files per task.
pub const MAX_FILES: usize = 10;
/// The link target of a file before it is on the forge: `attachment:<id>`.
pub const LINK_SCHEME: &str = "attachment:";

/// The kinds of files a task or an answer takes: images, PDF, plain text and office documents
/// (OOXML and OpenDocument text, spreadsheets and slides). SVG is left out on purpose (it can
/// carry scripts), and so are archives and programs; the forge's own list is wider, but these are
/// what a worker can read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FileKind {
    Png,
    Jpeg,
    Gif,
    Webp,
    Pdf,
    Text,
    /// An office document: a ZIP container named by its extension.
    Office(Office),
}

/// The office documents a file may be (#2196): all are ZIP containers, told apart
/// by their extension.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Office {
    Docx,
    Xlsx,
    Pptx,
    Odt,
    Ods,
    Odp,
}

impl Office {
    const ALL: [Self; 6] = [
        Self::Docx,
        Self::Xlsx,
        Self::Pptx,
        Self::Odt,
        Self::Ods,
        Self::Odp,
    ];

    const fn extension(self) -> &'static str {
        match self {
            Self::Docx => "docx",
            Self::Xlsx => "xlsx",
            Self::Pptx => "pptx",
            Self::Odt => "odt",
            Self::Ods => "ods",
            Self::Odp => "odp",
        }
    }

    const fn media_type(self) -> &'static str {
        match self {
            Self::Docx => "application/vnd.openxmlformats-officedocument.wordprocessingml.document",
            Self::Xlsx => "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
            Self::Pptx => {
                "application/vnd.openxmlformats-officedocument.presentationml.presentation"
            }
            Self::Odt => "application/vnd.oasis.opendocument.text",
            Self::Ods => "application/vnd.oasis.opendocument.spreadsheet",
            Self::Odp => "application/vnd.oasis.opendocument.presentation",
        }
    }

    fn of_extension(ext: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|o| o.extension() == ext)
    }
}

impl FileKind {
    #[must_use]
    pub const fn media_type(self) -> &'static str {
        match self {
            Self::Png => "image/png",
            Self::Jpeg => "image/jpeg",
            Self::Gif => "image/gif",
            Self::Webp => "image/webp",
            Self::Pdf => "application/pdf",
            Self::Text => "text/plain",
            Self::Office(office) => office.media_type(),
        }
    }

    #[must_use]
    pub const fn is_image(self) -> bool {
        matches!(self, Self::Png | Self::Jpeg | Self::Gif | Self::Webp)
    }

    /// The extension the file name gets when it has none of [`FileKind::extensions`].
    const fn extension(self) -> &'static str {
        match self {
            Self::Png => "png",
            Self::Jpeg => "jpg",
            Self::Gif => "gif",
            Self::Webp => "webp",
            Self::Pdf => "pdf",
            Self::Text => "txt",
            Self::Office(office) => office.extension(),
        }
    }

    const fn extensions(self) -> &'static [&'static str] {
        match self {
            Self::Png => &["png"],
            Self::Jpeg => &["jpg", "jpeg"],
            Self::Gif => &["gif"],
            Self::Webp => &["webp"],
            Self::Pdf => &["pdf"],
            Self::Text => TEXT_EXTENSIONS,
            Self::Office(Office::Docx) => &["docx"],
            Self::Office(Office::Xlsx) => &["xlsx"],
            Self::Office(Office::Pptx) => &["pptx"],
            Self::Office(Office::Odt) => &["odt"],
            Self::Office(Office::Ods) => &["ods"],
            Self::Office(Office::Odp) => &["odp"],
        }
    }
}

/// Text files go by name (their content has no signature); Forgejo allows all of these.
const TEXT_EXTENSIONS: &[&str] = &["txt", "log", "md", "json", "csv", "patch"];

fn extension_of(name: &str) -> Option<String> {
    let (stem, ext) = name.rsplit_once('.')?;
    (!stem.is_empty()).then(|| ext.to_ascii_lowercase())
}

/// What `bytes` are, by their signature (the name only for text and to tell office documents,
/// all ZIP containers, apart); `None` for anything else.
#[must_use]
pub fn sniff(name: &str, bytes: &[u8]) -> Option<FileKind> {
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        return Some(FileKind::Png);
    }
    if bytes.starts_with(&[0xff, 0xd8, 0xff]) {
        return Some(FileKind::Jpeg);
    }
    if bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a") {
        return Some(FileKind::Gif);
    }
    if bytes.len() >= 12 && &bytes[..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        return Some(FileKind::Webp);
    }
    if bytes.starts_with(b"%PDF-") {
        return Some(FileKind::Pdf);
    }
    if bytes.starts_with(b"PK\x03\x04") {
        return extension_of(name)
            .and_then(|ext| Office::of_extension(&ext))
            .map(FileKind::Office);
    }
    let text_name = extension_of(name).is_some_and(|ext| TEXT_EXTENSIONS.contains(&ext.as_str()));
    (text_name && !bytes.contains(&0) && std::str::from_utf8(bytes).is_ok())
        .then_some(FileKind::Text)
}

/// One file of a new task as the app sends it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewFile {
    /// The id in `attachment:<id>` links: letters, digits, `-` and `_`.
    pub id: String,
    pub name: String,
    pub bytes: Vec<u8>,
}

/// A checked file: its kind and the name it gets on the forge.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Checked<'a> {
    pub file: &'a NewFile,
    pub kind: FileKind,
    pub name: String,
}

/// Why a task's files cannot go to the forge; `issue` is the issue already created, not ready,
/// that a retry continues.
#[derive(Debug, thiserror::Error)]
pub enum TaskFileError {
    #[error("a file is larger than allowed")]
    TooLarge { name: String },
    #[error("the files together are larger than allowed")]
    TotalTooLarge,
    #[error("too many files")]
    TooMany,
    #[error("a file has a type that cannot be attached")]
    Unsupported { name: String },
    #[error("this forge offers no files for issues")]
    ForgeUnsupported,
    #[error("the description is empty")]
    Empty,
    /// The issue could not be created; nothing is on the forge.
    #[error("the forge request failed")]
    Create(SnapshotError),
    /// A file did not reach the forge (`forge` says why).
    #[error("a file could not be uploaded")]
    Upload {
        name: String,
        issue: Option<CreatedIssue>,
        forge: SnapshotError,
        status: Option<u16>,
    },
    /// The files are up, but linking them or the ready label failed.
    #[error("the task could not be finished")]
    Finish {
        issue: CreatedIssue,
        forge: SnapshotError,
    },
}

impl TaskFileError {
    /// Stable reason for the app and the log.
    #[must_use]
    pub fn reason(&self) -> &'static str {
        match self {
            Self::TooLarge { .. }
            | Self::Upload {
                status: Some(413), ..
            } => "too_large",
            Self::TotalTooLarge => "total_too_large",
            Self::TooMany => "too_many",
            Self::Unsupported { .. }
            | Self::Upload {
                status: Some(400 | 415 | 422),
                ..
            } => "unsupported_type",
            Self::ForgeUnsupported => "forge_unsupported",
            Self::Empty => "empty",
            Self::Upload {
                status: Some(401 | 403),
                ..
            } => "forbidden",
            Self::Create(forge) | Self::Upload { forge, .. } | Self::Finish { forge, .. } => {
                match forge {
                    SnapshotError::Unreachable => "unreachable",
                    SnapshotError::InvalidToken | SnapshotError::MissingScope(_) => "forbidden",
                    SnapshotError::RateLimited(_) => "rate_limited",
                    _ => "failed",
                }
            }
        }
    }

    /// The name of the file it is about.
    #[must_use]
    pub fn file(&self) -> Option<&str> {
        match self {
            Self::TooLarge { name } | Self::Unsupported { name } | Self::Upload { name, .. } => {
                Some(name)
            }
            _ => None,
        }
    }

    /// The created issue that is not ready yet.
    #[must_use]
    pub fn issue(&self) -> Option<&CreatedIssue> {
        match self {
            Self::Upload { issue, .. } => issue.as_ref(),
            Self::Finish { issue, .. } => Some(issue),
            _ => None,
        }
    }
}

/// The name a file gets on the forge: the last path part, without control characters, at
/// most 80 characters, with an extension that fits its kind, unique among `taken`.
fn forge_name(raw: &str, kind: FileKind, taken: &[String]) -> String {
    let base = raw.rsplit(['/', '\\']).next().unwrap_or_default();
    let clean: String = base
        .chars()
        .filter(|c| !c.is_control())
        .map(|c| {
            if matches!(c, '"' | '<' | '>' | '|' | '*' | '?' | ':') {
                '_'
            } else {
                c
            }
        })
        .collect();
    let clean = clean.trim().trim_start_matches('.').to_owned();
    let (stem, ext) = match extension_of(&clean) {
        Some(ext) if kind.extensions().contains(&ext.as_str()) => {
            let stem = clean[..clean.len() - ext.len() - 1].to_owned();
            (stem, ext)
        }
        _ => (clean, kind.extension().to_owned()),
    };
    let stem: String = stem.chars().take(72).collect();
    let stem = if stem.trim().is_empty() {
        if kind.is_image() { "image" } else { "file" }.to_owned()
    } else {
        stem.trim().to_owned()
    };
    let mut name = format!("{stem}.{ext}");
    let mut n = 2;
    while taken.iter().any(|t| t.eq_ignore_ascii_case(&name)) {
        name = format!("{stem}-{n}.{ext}");
        n += 1;
    }
    name
}

/// Checks count, sizes and types of `files` and names them for the forge.
///
/// # Errors
/// The first problem: too many, a file too large or of a kind not taken, or too large in sum.
pub fn check(files: &[NewFile]) -> Result<Vec<Checked<'_>>, TaskFileError> {
    if files.len() > MAX_FILES {
        return Err(TaskFileError::TooMany);
    }
    let mut total = 0usize;
    let mut checked: Vec<Checked<'_>> = Vec::with_capacity(files.len());
    for file in files {
        if file.bytes.len() > MAX_FILE_BYTES {
            return Err(TaskFileError::TooLarge {
                name: file.name.clone(),
            });
        }
        let kind = sniff(&file.name, &file.bytes).ok_or_else(|| TaskFileError::Unsupported {
            name: file.name.clone(),
        })?;
        total += file.bytes.len();
        let taken: Vec<String> = checked.iter().map(|c| c.name.clone()).collect();
        checked.push(Checked {
            file,
            kind,
            name: forge_name(&file.name, kind, &taken),
        });
    }
    if total > MAX_TOTAL_BYTES {
        return Err(TaskFileError::TotalTooLarge);
    }
    Ok(checked)
}

/// `[` and `]` escaped, so a file name cannot end the link text.
fn link_text(name: &str) -> String {
    name.replace('\\', "\\\\")
        .replace('[', "\\[")
        .replace(']', "\\]")
}

/// `description` with every `](attachment:<id>)` pointing to its file on the forge; the files it
/// does not link are listed at the end, images shown, others as links. Links to unknown ids stay.
#[must_use]
pub fn linked_body(description: &str, files: &[(&Checked<'_>, &Attached)]) -> String {
    let mut body = description.trim().to_owned();
    let mut unlinked = Vec::new();
    for (checked, attached) in files {
        let placeholder = format!("]({LINK_SCHEME}{})", checked.file.id);
        if body.contains(&placeholder) {
            body = body.replace(&placeholder, &format!("]({})", attached.link));
        } else {
            let bang = if checked.kind.is_image() { "!" } else { "" };
            unlinked.push(format!(
                "{bang}[{}]({})",
                link_text(&checked.name),
                attached.link
            ));
        }
    }
    if !unlinked.is_empty() {
        if !body.is_empty() {
            body.push_str("\n\n");
        }
        body.push_str(&unlinked.join("\n"));
    }
    body
}

/// Puts `checked` on the forge for issue `number` (Gitea/Forgejo attach to the issue, GitLab to
/// the project), in order; the first failure stops and names its file. Nothing is uploaded for a
/// forge without issue files.
///
/// # Errors
/// [`TaskFileError::ForgeUnsupported`] when files are given to such a forge,
/// [`TaskFileError::Upload`] (without an issue) when one does not reach it.
pub async fn upload_all(
    adapter: &dyn ForgeAdapter,
    target: &crate::model::Repo,
    number: u64,
    checked: &[Checked<'_>],
) -> Result<Vec<Attached>, TaskFileError> {
    let issue = match adapter.attachment_support() {
        _ if checked.is_empty() => return Ok(Vec::new()),
        AttachmentSupport::None => return Err(TaskFileError::ForgeUnsupported),
        AttachmentSupport::BeforeIssue => None,
        AttachmentSupport::OnIssue => Some(number),
    };
    let mut attached = Vec::with_capacity(checked.len());
    for file in checked {
        let upload = MultipartFile {
            name: &file.name,
            media_type: file.kind.media_type(),
            bytes: &file.file.bytes,
        };
        match adapter.upload_attachment(target, issue, &upload).await {
            Ok(done) => attached.push(done),
            Err(err) => {
                let (forge, status) = forge_error(err, adapter).await;
                return Err(TaskFileError::Upload {
                    name: file.file.name.clone(),
                    issue: None,
                    forge,
                    status,
                });
            }
        }
    }
    Ok(attached)
}

/// What to create: the issue, its labels (ready and maybe the release) and its files.
#[derive(Debug, Clone, Copy)]
pub struct TaskDraft<'a> {
    pub title: &'a str,
    pub description: &'a str,
    pub labels: &'a [String],
    pub files: &'a [NewFile],
    /// The issue a failed earlier attempt created (not ready); continued instead of a new one.
    pub resume: Option<u64>,
}

async fn forge_error(err: ForgeError, adapter: &dyn ForgeAdapter) -> (SnapshotError, Option<u16>) {
    let status = err.http_status();
    (SnapshotError::from_forge(err, adapter).await, status)
}

/// Creates the task's issue with its files (see the module doc for the order).
///
/// # Errors
/// [`TaskFileError`]; where an issue was already created it is named, not ready, for a retry.
pub async fn create(
    adapter: &dyn ForgeAdapter,
    full_name: &str,
    draft: TaskDraft<'_>,
) -> Result<CreatedIssue, TaskFileError> {
    let title = draft.title.trim();
    if title.is_empty() || draft.description.trim().is_empty() {
        return Err(TaskFileError::Empty);
    }
    let checked = check(draft.files)?;
    let support = adapter.attachment_support();
    if !checked.is_empty() && support == AttachmentSupport::None {
        return Err(TaskFileError::ForgeUnsupported);
    }
    let target = find_repo(adapter, full_name)
        .await
        .map_err(TaskFileError::Create)?;
    let new_issue = |body: String, labels: Vec<String>| NewIssue {
        title: title.to_owned(),
        body,
        labels,
        assignees: Vec::new(),
    };
    let created = |issue: crate::model::Issue| CreatedIssue {
        number: issue.number,
        html_url: issue.html_url,
    };

    if checked.is_empty() && draft.resume.is_none() {
        let issue = adapter
            .create_issue(
                &target,
                &new_issue(draft.description.trim().to_owned(), draft.labels.to_vec()),
            )
            .await;
        return match issue {
            Ok(issue) => Ok(created(issue)),
            Err(err) => Err(TaskFileError::Create(forge_error(err, adapter).await.0)),
        };
    }

    if support == AttachmentSupport::BeforeIssue && draft.resume.is_none() {
        let mut attached = Vec::with_capacity(checked.len());
        for file in &checked {
            let upload = MultipartFile {
                name: &file.name,
                media_type: file.kind.media_type(),
                bytes: &file.file.bytes,
            };
            match adapter.upload_attachment(&target, None, &upload).await {
                Ok(done) => attached.push(done),
                Err(err) => {
                    let (forge, status) = forge_error(err, adapter).await;
                    return Err(TaskFileError::Upload {
                        name: file.file.name.clone(),
                        issue: None,
                        forge,
                        status,
                    });
                }
            }
        }
        let pairs: Vec<_> = checked.iter().zip(attached.iter()).collect();
        let body = linked_body(draft.description, &pairs);
        return match adapter
            .create_issue(&target, &new_issue(body, draft.labels.to_vec()))
            .await
        {
            Ok(issue) => Ok(created(issue)),
            Err(err) => Err(TaskFileError::Create(forge_error(err, adapter).await.0)),
        };
    }

    // On the issue: created not ready (or the one of the failed attempt), files, text, label.
    let (issue, held) = match draft.resume {
        Some(number) => {
            let issue = match adapter.get_issue(&target, number, IssueKind::Issue).await {
                Ok(issue) => issue,
                Err(err) => return Err(TaskFileError::Create(forge_error(err, adapter).await.0)),
            };
            let held = adapter
                .issue_attachments(&target, number, &issue.body)
                .await
                .unwrap_or_default();
            (created(issue), held)
        }
        None => match adapter
            .create_issue(
                &target,
                &new_issue(draft.description.trim().to_owned(), Vec::new()),
            )
            .await
        {
            Ok(issue) => (created(issue), Vec::new()),
            Err(err) => return Err(TaskFileError::Create(forge_error(err, adapter).await.0)),
        },
    };
    let mut attached = Vec::with_capacity(checked.len());
    for file in &checked {
        if let Some(found) = held
            .iter()
            .find(|h| h.name.eq_ignore_ascii_case(&file.name))
        {
            attached.push(found.clone());
            continue;
        }
        let upload = MultipartFile {
            name: &file.name,
            media_type: file.kind.media_type(),
            bytes: &file.file.bytes,
        };
        match adapter
            .upload_attachment(&target, Some(issue.number), &upload)
            .await
        {
            Ok(done) => attached.push(done),
            Err(err) => {
                let (forge, status) = forge_error(err, adapter).await;
                return Err(TaskFileError::Upload {
                    name: file.file.name.clone(),
                    issue: Some(issue),
                    forge,
                    status,
                });
            }
        }
    }
    let pairs: Vec<_> = checked.iter().zip(attached.iter()).collect();
    let edit = IssueEdit {
        title: draft.resume.map(|_| title.to_owned()),
        body: Some(linked_body(draft.description, &pairs)),
    };
    if let Err(err) = adapter
        .update_issue(&target, issue.number, IssueKind::Issue, &edit)
        .await
    {
        let forge = forge_error(err, adapter).await.0;
        return Err(TaskFileError::Finish { issue, forge });
    }
    if !draft.labels.is_empty()
        && let Err(err) = adapter
            .add_labels(&target, issue.number, IssueKind::Issue, draft.labels)
            .await
    {
        let forge = forge_error(err, adapter).await.0;
        return Err(TaskFileError::Finish { issue, forge });
    }
    Ok(issue)
}

/// The type and priority a person picked for a new task (#1635); both optional.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct TaskChoice {
    pub kind: Option<crate::triage::output::Kind>,
    /// `0` (`priority:p0`) to `3`; beyond counts as `3`.
    pub priority: Option<u32>,
}

/// The labels for `choice` in `full_name`: the repository's own type label where it has one
/// (`typ:bug`, `bug`, …), the profile's priority label, each created when the repository lacks it
/// (a forge refuses unknown labels). Never fails the task: a label the forge cannot list or create
/// is left out and logged, the task is then created without it. Without a choice nothing is read.
pub async fn chosen_labels(
    adapter: &dyn ForgeAdapter,
    full_name: &str,
    profile: &crate::orchestration::config::Profile,
    choice: TaskChoice,
) -> Vec<String> {
    use crate::triage::plan::{priority_label, type_label};
    if choice.kind.is_none() && choice.priority.is_none() {
        return Vec::new();
    }
    let Ok(target) = find_repo(adapter, full_name).await else {
        return Vec::new();
    };
    // A forge that cannot list labels gets the names as they are; it reports a missing one.
    let (held, listed) = match adapter.repo_labels(&target).await {
        Ok(labels) => (labels.into_iter().map(|l| l.spec.name).collect(), true),
        Err(_) => (Vec::new(), false),
    };
    let wanted = choice
        .kind
        .map(|kind| type_label(kind, &held))
        .into_iter()
        .chain(
            choice
                .priority
                .map(|p| priority_label(p.min(crate::labels::PRIORITY_LOWEST), &held, profile)),
        );
    let mut out = Vec::new();
    for (name, spec) in wanted {
        match spec {
            Some(spec) if listed => match adapter.put_repo_label(&target, None, &spec).await {
                Ok(()) => out.push(name),
                Err(err) => tracing::warn!(
                    event = "task_label_create_failed",
                    repo = %full_name,
                    label = %name,
                    status = err.http_status(),
                    "a label of a new task could not be created; the task goes without it"
                ),
            },
            _ => out.push(name),
        }
    }
    out
}

/// One file of an issue as a worker gets it (#1459): its bytes, or why they were left out.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IssueFile {
    pub name: String,
    /// Its address on the forge, as the issue text links it.
    pub link: String,
    pub kind: Option<FileKind>,
    pub bytes: Option<Vec<u8>>,
    /// `too_large`, `limit` (count or budget used up), `unsupported_type` or `unreadable`.
    pub skipped: Option<&'static str>,
}

/// The files of issue `number` (text `body`) with their bytes, at most [`MAX_FILES`], each at
/// most [`MAX_FILE_BYTES`] and together at most `budget`; without `download` only names and
/// links. A forge without issue files, or one that fails to list them, gives none.
pub async fn issue_files(
    adapter: &dyn ForgeAdapter,
    repo: &crate::model::Repo,
    number: u64,
    body: &str,
    budget: usize,
    download: bool,
) -> Vec<IssueFile> {
    let listed = match adapter.issue_attachments(repo, number, body).await {
        Ok(listed) => listed,
        Err(err) => {
            tracing::warn!(
                event = "worker.attachments_failed",
                repo = %repo.full_name,
                number,
                category = err.category(),
                "the issue's files could not be listed"
            );
            return Vec::new();
        }
    };
    let mut left = budget;
    let mut out = Vec::new();
    for (index, file) in listed.into_iter().enumerate() {
        let mut entry = IssueFile {
            name: file.name.clone(),
            link: file.link.clone(),
            kind: None,
            bytes: None,
            skipped: None,
        };
        if !download {
            out.push(entry);
            continue;
        }
        if index >= MAX_FILES || left == 0 {
            entry.skipped = Some("limit");
            out.push(entry);
            continue;
        }
        let max = MAX_FILE_BYTES.min(left);
        match adapter.download_attachment(repo, &file, max).await {
            Ok(bytes) => match sniff(&file.name, &bytes) {
                Some(kind) => {
                    left -= bytes.len();
                    entry.kind = Some(kind);
                    entry.bytes = Some(bytes);
                }
                None => entry.skipped = Some("unsupported_type"),
            },
            Err(err) if err.http_status() == Some(413) => {
                entry.skipped = Some(if max < MAX_FILE_BYTES {
                    "limit"
                } else {
                    "too_large"
                });
            }
            Err(err) => {
                tracing::warn!(
                    event = "worker.attachment_unreadable",
                    repo = %repo.full_name,
                    number,
                    category = err.category(),
                    "an issue file could not be read"
                );
                entry.skipped = Some("unreadable");
            }
        }
        out.push(entry);
    }
    out
}

#[cfg(test)]
mod tests;
