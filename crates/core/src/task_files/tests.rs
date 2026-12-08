use super::*;
use crate::forge::ForgeError;
use crate::model::{Comment, Issue, IssueQuery, Repo, User};
use async_trait::async_trait;
use std::sync::Mutex;
use time::OffsetDateTime;

const PNG: &[u8] = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR";
const JPEG: &[u8] = &[0xff, 0xd8, 0xff, 0xe0, 0, 0x10];

fn file(id: &str, name: &str, bytes: &[u8]) -> NewFile {
    NewFile {
        id: id.into(),
        name: name.into(),
        bytes: bytes.to_vec(),
    }
}

#[test]
fn sniff_goes_by_signature_not_by_name() {
    assert_eq!(sniff("x.txt", PNG), Some(FileKind::Png));
    assert_eq!(sniff("shot", JPEG), Some(FileKind::Jpeg));
    assert_eq!(sniff("a.gif", b"GIF89a.."), Some(FileKind::Gif));
    assert_eq!(sniff("a", b"RIFF\0\0\0\0WEBPVP8 "), Some(FileKind::Webp));
    assert_eq!(sniff("doc", b"%PDF-1.7"), Some(FileKind::Pdf));
    assert_eq!(sniff("run.log", b"ok\nfailed at 3"), Some(FileKind::Text));
    // Office documents (#2196): a ZIP container named for one; any other ZIP is refused.
    let zip = b"PK\x03\x04\x14\0\0\0";
    assert_eq!(
        sniff("brief.DOCX", zip),
        Some(FileKind::Office(Office::Docx))
    );
    assert_eq!(sniff("plan.ods", zip), Some(FileKind::Office(Office::Ods)));
    assert_eq!(sniff("all.zip", zip), None);
    assert_eq!(sniff("brief.docx", b"not a zip"), None);
    assert_eq!(
        FileKind::Office(Office::Odt).media_type(),
        "application/vnd.oasis.opendocument.text"
    );
    assert!(!FileKind::Office(Office::Xlsx).is_image());
    // A renamed program, an SVG and binary "text" are refused.
    assert_eq!(sniff("shot.png", b"MZ\x90\0"), None);
    assert_eq!(sniff("logo.svg", b"<svg onload=alert(1)>"), None);
    assert_eq!(sniff("dump.txt", b"a\0b"), None);
    assert_eq!(sniff(".txt", b"hidden"), None);
}

#[test]
fn check_limits_count_size_and_sum() {
    let many: Vec<NewFile> = (0..=MAX_FILES)
        .map(|i| file(&i.to_string(), "a.png", PNG))
        .collect();
    assert!(matches!(check(&many), Err(TaskFileError::TooMany)));

    let mut big = PNG.to_vec();
    big.resize(MAX_FILE_BYTES + 1, 0);
    let err = check(&[file("1", "big.png", &big)]).unwrap_err();
    assert_eq!(err.reason(), "too_large");
    assert_eq!(err.file(), Some("big.png"));

    let mut nine = PNG.to_vec();
    nine.resize(9 * 1024 * 1024, 0);
    let three: Vec<NewFile> = (0..3)
        .map(|i| file(&i.to_string(), "n.png", &nine))
        .collect();
    assert_eq!(check(&three).unwrap_err().reason(), "total_too_large");

    let err = check(&[file("1", "tool.exe", b"MZ")]).unwrap_err();
    assert_eq!(err.reason(), "unsupported_type");
    assert_eq!(err.file(), Some("tool.exe"));
}

#[test]
fn forge_names_are_safe_unique_and_fit_the_kind() {
    let files = [
        file("1", "image.png", PNG),
        file("2", "image.png", PNG),
        file("3", "../../etc/Screen \"Shot\".PNG", PNG),
        file("4", "", PNG),
        file("5", "photo.png", JPEG),
        file("6", "notes", b"%PDF-1.4"),
        file("7", "Reference.docx", b"PK\x03\x04\x14\0"),
    ];
    let names: Vec<String> = check(&files).unwrap().into_iter().map(|c| c.name).collect();
    assert_eq!(
        names,
        [
            "image.png",
            "image-2.png",
            "Screen _Shot_.png",
            "image-3.png",
            "photo.png.jpg",
            "notes.pdf",
            "Reference.docx"
        ]
    );
}

#[test]
fn linked_body_points_links_to_the_forge_and_lists_the_rest() {
    let files = [
        file("1", "shot.png", PNG),
        file("2", "log [1].txt", b"boom"),
        file("3", "extra.png", PNG),
    ];
    let checked = check(&files).unwrap();
    let attached = [
        Attached {
            name: "shot.png".into(),
            link: "/attachments/a".into(),
        },
        Attached {
            name: "log [1].txt".into(),
            link: "/attachments/b".into(),
        },
        Attached {
            name: "extra.png".into(),
            link: "/attachments/c".into(),
        },
    ];
    let pairs: Vec<_> = checked.iter().zip(attached.iter()).collect();
    let body = linked_body(
        "Change this:\n\n![shot.png](attachment:1)\n\nUnknown ![x](attachment:9)\n",
        &pairs,
    );
    assert_eq!(
        body,
        "Change this:\n\n![shot.png](/attachments/a)\n\nUnknown ![x](attachment:9)\n\n\
         [log \\[1\\].txt](/attachments/b)\n![extra.png](/attachments/c)"
    );
}

/// What the fake forge does on the calls of a task.
#[derive(Default)]
struct Script {
    support: Option<AttachmentSupport>,
    /// The upload with this index (0-based, counted over all calls) fails.
    fail_upload: Option<(usize, fn() -> ForgeError)>,
    fail_create: Option<fn() -> ForgeError>,
    fail_labels: bool,
}

#[derive(Default)]
struct Fake {
    script: Mutex<Script>,
    log: Mutex<Vec<String>>,
    uploads: Mutex<usize>,
    /// Files on the issue (Gitea), by name.
    held: Mutex<Vec<Attached>>,
    body: Mutex<String>,
    /// Labels of the repository; `None`: the forge cannot list them.
    repo_labels: Mutex<Option<Vec<String>>>,
}

impl Fake {
    fn with(script: Script) -> Self {
        Self {
            script: Mutex::new(script),
            ..Self::default()
        }
    }
    fn log(&self) -> Vec<String> {
        self.log.lock().unwrap().clone()
    }
    fn push(&self, entry: String) {
        self.log.lock().unwrap().push(entry);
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

fn issue(number: u64, body: &str) -> Issue {
    Issue {
        repo: "o/r".into(),
        number,
        kind: IssueKind::Issue,
        title: "T".into(),
        body: body.into(),
        labels: Vec::new(),
        assignees: Vec::new(),
        author: "me".into(),
        last_commenter: None,
        comments: 0,
        open: true,
        updated_at: OffsetDateTime::UNIX_EPOCH,
        html_url: format!("http://x/o/r/issues/{number}"),
    }
}

#[async_trait]
impl ForgeAdapter for Fake {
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
        Ok(vec![repo()])
    }
    async fn list_issues(&self, _: &Repo, _: &IssueQuery) -> Result<Vec<Issue>, ForgeError> {
        Ok(Vec::new())
    }
    async fn get_issue(&self, _: &Repo, number: u64, _: IssueKind) -> Result<Issue, ForgeError> {
        Ok(issue(number, &self.body.lock().unwrap()))
    }
    async fn list_comments(
        &self,
        _: &Repo,
        _: u64,
        _: IssueKind,
    ) -> Result<Vec<Comment>, ForgeError> {
        Ok(Vec::new())
    }
    async fn post_comment(
        &self,
        _: &Repo,
        _: u64,
        _: IssueKind,
        _: &str,
    ) -> Result<Comment, ForgeError> {
        unreachable!()
    }
    async fn close_issue(&self, _: &Repo, _: u64, _: IssueKind) -> Result<(), ForgeError> {
        unreachable!()
    }
    async fn label_counts(
        &self,
        _: &Repo,
        _: &[String],
    ) -> Result<Vec<crate::model::LabelCount>, ForgeError> {
        unreachable!()
    }
    async fn create_issue(&self, _: &Repo, new: &NewIssue) -> Result<Issue, ForgeError> {
        if let Some(fail) = self.script.lock().unwrap().fail_create {
            return Err(fail());
        }
        self.push(format!("create labels={:?}", new.labels));
        new.body.clone_into(&mut self.body.lock().unwrap());
        Ok(issue(7, &new.body))
    }
    async fn update_issue(
        &self,
        _: &Repo,
        number: u64,
        _: IssueKind,
        edit: &IssueEdit,
    ) -> Result<Issue, ForgeError> {
        let body = edit.body.clone().unwrap_or_default();
        self.push(format!("edit #{number}"));
        body.clone_into(&mut self.body.lock().unwrap());
        Ok(issue(number, &body))
    }
    async fn repo_labels(
        &self,
        _: &Repo,
    ) -> Result<Vec<crate::forge::maintenance::RepoLabel>, ForgeError> {
        let held = self.repo_labels.lock().unwrap().clone();
        held.map_or(Err(ForgeError::Unreachable), |names| {
            Ok(names
                .into_iter()
                .enumerate()
                .map(|(id, name)| crate::forge::maintenance::RepoLabel {
                    id: id as u64,
                    spec: crate::forge::maintenance::LabelSpec {
                        name,
                        color: "ededed".into(),
                        description: String::new(),
                    },
                })
                .collect())
        })
    }
    async fn put_repo_label(
        &self,
        _: &Repo,
        _: Option<&crate::forge::maintenance::RepoLabel>,
        label: &crate::forge::maintenance::LabelSpec,
    ) -> Result<(), ForgeError> {
        if label.name.contains("fail") {
            return Err(ForgeError::Unreachable);
        }
        self.push(format!("create label {}", label.name));
        Ok(())
    }
    async fn add_labels(
        &self,
        _: &Repo,
        number: u64,
        _: IssueKind,
        labels: &[String],
    ) -> Result<(), ForgeError> {
        if self.script.lock().unwrap().fail_labels {
            return Err(ForgeError::Unreachable);
        }
        self.push(format!("labels #{number} {labels:?}"));
        Ok(())
    }
    fn attachment_support(&self) -> AttachmentSupport {
        self.script
            .lock()
            .unwrap()
            .support
            .unwrap_or(AttachmentSupport::OnIssue)
    }
    async fn upload_attachment(
        &self,
        _: &Repo,
        number: Option<u64>,
        file: &MultipartFile<'_>,
    ) -> Result<Attached, ForgeError> {
        let index = {
            let mut n = self.uploads.lock().unwrap();
            *n += 1;
            *n - 1
        };
        if let Some((at, fail)) = self.script.lock().unwrap().fail_upload
            && at == index
        {
            return Err(fail());
        }
        self.push(format!("upload {} to {number:?}", file.name));
        let done = Attached {
            name: file.name.to_owned(),
            link: format!("/attachments/{}", file.name),
        };
        self.held.lock().unwrap().push(done.clone());
        Ok(done)
    }
    async fn issue_attachments(
        &self,
        _: &Repo,
        _: u64,
        _: &str,
    ) -> Result<Vec<Attached>, ForgeError> {
        Ok(self.held.lock().unwrap().clone())
    }
    async fn download_attachment(
        &self,
        _: &Repo,
        file: &Attached,
        max: usize,
    ) -> Result<Vec<u8>, ForgeError> {
        let bytes = match file.name.as_str() {
            "gone.png" => return Err(ForgeError::NotFound),
            "tool.png" => b"MZ\x90\0".to_vec(),
            "big.png" => {
                let mut big = PNG.to_vec();
                big.resize(MAX_FILE_BYTES + 1, 0);
                big
            }
            _ => PNG.to_vec(),
        };
        if bytes.len() > max {
            return Err(ForgeError::Rejected {
                status: 413,
                message: String::new(),
            });
        }
        Ok(bytes)
    }
}

#[tokio::test]
async fn a_worker_gets_the_files_it_can_read_and_hears_why_not_the_rest() {
    let fake = Fake::default();
    for name in ["a.png", "gone.png", "tool.png", "big.png", "b.png"] {
        fake.held.lock().unwrap().push(Attached {
            name: name.into(),
            link: format!("/attachments/{name}"),
        });
    }
    let files = issue_files(&fake, &repo(), 7, "", MAX_TOTAL_BYTES, true).await;
    let seen: Vec<(&str, Option<&str>, bool)> = files
        .iter()
        .map(|f| (f.name.as_str(), f.skipped, f.bytes.is_some()))
        .collect();
    assert_eq!(
        seen,
        [
            ("a.png", None, true),
            ("gone.png", Some("unreadable"), false),
            ("tool.png", Some("unsupported_type"), false),
            ("big.png", Some("too_large"), false),
            ("b.png", None, true),
        ]
    );
    // A small budget (a satellite's) stops after the first file.
    let small = issue_files(&fake, &repo(), 7, "", PNG.len(), true).await;
    assert_eq!(small[0].skipped, None);
    assert_eq!(small[4].skipped, Some("limit"));
    // Names only, nothing read.
    let named = issue_files(&fake, &repo(), 7, "", MAX_TOTAL_BYTES, false).await;
    assert!(
        named
            .iter()
            .all(|f| f.bytes.is_none() && f.skipped.is_none())
    );
}

fn draft<'a>(files: &'a [NewFile], labels: &'a [String], resume: Option<u64>) -> TaskDraft<'a> {
    TaskDraft {
        title: "Fix the button",
        description: "Make it like ![a](attachment:1)",
        labels,
        files,
        resume,
    }
}

#[tokio::test]
async fn without_files_the_issue_is_ready_at_once() {
    let fake = Fake::default();
    let labels = vec!["ready".to_owned()];
    let done = create(&fake, "o/r", draft(&[], &labels, None))
        .await
        .unwrap();
    assert_eq!(done.number, 7);
    assert_eq!(fake.log(), ["create labels=[\"ready\"]"]);
}

#[tokio::test]
async fn on_the_issue_the_ready_label_comes_last() {
    let fake = Fake::default();
    let labels = vec!["ready".to_owned()];
    let files = [file("1", "a.png", PNG), file("2", "b.png", PNG)];
    create(&fake, "o/r", draft(&files, &labels, None))
        .await
        .unwrap();
    assert_eq!(
        fake.log(),
        [
            "create labels=[]",
            "upload a.png to Some(7)",
            "upload b.png to Some(7)",
            "edit #7",
            "labels #7 [\"ready\"]",
        ]
    );
    assert_eq!(
        *fake.body.lock().unwrap(),
        "Make it like ![a](/attachments/a.png)\n\n![b.png](/attachments/b.png)"
    );
}

#[tokio::test]
async fn a_failed_upload_leaves_the_issue_not_ready_and_the_retry_continues() {
    let fake = Fake::with(Script {
        fail_upload: Some((1, || ForgeError::Unreachable)),
        ..Script::default()
    });
    let labels = vec!["ready".to_owned()];
    let files = [file("1", "a.png", PNG), file("2", "b.png", PNG)];
    let err = create(&fake, "o/r", draft(&files, &labels, None))
        .await
        .unwrap_err();
    assert_eq!(err.reason(), "unreachable");
    assert_eq!(err.file(), Some("b.png"));
    assert_eq!(err.issue().map(|i| i.number), Some(7));
    // Not ready: no label was set.
    assert!(!fake.log().iter().any(|l| l.starts_with("labels")));

    // The retry skips the file the issue already holds and finishes.
    let done = create(&fake, "o/r", draft(&files, &labels, Some(7)))
        .await
        .unwrap();
    assert_eq!(done.number, 7);
    let log = fake.log();
    assert_eq!(log.iter().filter(|l| l.starts_with("create")).count(), 1);
    assert_eq!(
        log.iter()
            .filter(|l| *l == "upload a.png to Some(7)")
            .count(),
        1
    );
    assert_eq!(
        log.last().map(String::as_str),
        Some("labels #7 [\"ready\"]")
    );
}

#[tokio::test]
async fn the_forge_refusing_a_file_names_why() {
    for (fail, reason) in [
        (
            (|| ForgeError::server(413)) as fn() -> ForgeError,
            "too_large",
        ),
        (
            || ForgeError::Rejected {
                status: 422,
                message: "This file extension or type is not allowed".into(),
            },
            "unsupported_type",
        ),
        (
            || ForgeError::Forbidden {
                missing_scope: None,
            },
            "forbidden",
        ),
    ] {
        let fake = Fake::with(Script {
            fail_upload: Some((0, fail)),
            ..Script::default()
        });
        let err = create(&fake, "o/r", draft(&[file("1", "a.png", PNG)], &[], None))
            .await
            .unwrap_err();
        assert_eq!(err.reason(), reason);
    }
}

#[tokio::test]
async fn before_the_issue_a_failed_upload_creates_nothing() {
    let fake = Fake::with(Script {
        support: Some(AttachmentSupport::BeforeIssue),
        fail_upload: Some((1, || ForgeError::Unreachable)),
        ..Script::default()
    });
    let files = [file("1", "a.png", PNG), file("2", "b.png", PNG)];
    let err = create(&fake, "o/r", draft(&files, &[], None))
        .await
        .unwrap_err();
    assert!(err.issue().is_none());
    assert!(!fake.log().iter().any(|l| l.starts_with("create")));

    let fake = Fake::with(Script {
        support: Some(AttachmentSupport::BeforeIssue),
        ..Script::default()
    });
    let labels = vec!["ready".to_owned()];
    create(&fake, "o/r", draft(&files, &labels, None))
        .await
        .unwrap();
    assert_eq!(
        fake.log(),
        [
            "upload a.png to None",
            "upload b.png to None",
            "create labels=[\"ready\"]"
        ]
    );
}

#[tokio::test]
async fn offline_before_anything_creates_nothing() {
    let fake = Fake::with(Script {
        fail_create: Some(|| ForgeError::Unreachable),
        ..Script::default()
    });
    let err = create(&fake, "o/r", draft(&[file("1", "a.png", PNG)], &[], None))
        .await
        .unwrap_err();
    assert_eq!(err.reason(), "unreachable");
    assert!(err.issue().is_none());
    assert!(fake.log().is_empty());
}

#[tokio::test]
async fn a_failed_label_is_finished_by_the_retry() {
    let fake = Fake::with(Script {
        fail_labels: true,
        ..Script::default()
    });
    let labels = vec!["ready".to_owned()];
    let files = [file("1", "a.png", PNG)];
    let err = create(&fake, "o/r", draft(&files, &labels, None))
        .await
        .unwrap_err();
    assert!(matches!(err, TaskFileError::Finish { .. }));
    fake.script.lock().unwrap().fail_labels = false;
    create(&fake, "o/r", draft(&files, &labels, Some(7)))
        .await
        .unwrap();
    assert_eq!(
        fake.log()
            .iter()
            .filter(|l| l.starts_with("upload"))
            .count(),
        1
    );
}

#[tokio::test]
async fn a_forge_without_files_refuses_before_any_request() {
    let fake = Fake::with(Script {
        support: Some(AttachmentSupport::None),
        ..Script::default()
    });
    let err = create(&fake, "o/r", draft(&[file("1", "a.png", PNG)], &[], None))
        .await
        .unwrap_err();
    assert_eq!(err.reason(), "forge_unsupported");
    assert!(fake.log().is_empty());
    // Text alone still works there.
    create(&fake, "o/r", draft(&[], &[], None)).await.unwrap();
}

#[tokio::test]
async fn gitea_uploads_lists_and_downloads_issue_files() {
    use crate::forge::gitea::GiteaAdapter;
    use wiremock::matchers::{header, header_regex, method, path, query_param};
    use wiremock::{Mock, MockServer, ResponseTemplate};
    let server = MockServer::start().await;
    let asset = serde_json::json!({
        "id": 1, "name": "a.png", "size": 12, "uuid": "u1",
        "browser_download_url": "http://other-name.local:3000/attachments/u1"
    });
    Mock::given(method("POST"))
        .and(path("/api/v1/repos/o/r/issues/7/assets"))
        .and(query_param("name", "a.png"))
        .and(header("authorization", "token t"))
        .and(header_regex(
            "content-type",
            "^multipart/form-data; boundary=",
        ))
        .respond_with(ResponseTemplate::new(201).set_body_json(&asset))
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/api/v1/repos/o/r/issues/7/assets"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!([asset])))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/attachments/u1"))
        .and(header("authorization", "token t"))
        .respond_with(ResponseTemplate::new(200).set_body_bytes(PNG.to_vec()))
        .mount(&server)
        .await;
    let gitea = GiteaAdapter::new(&server.uri(), "t").unwrap();
    let upload = MultipartFile {
        name: "a.png",
        media_type: "image/png",
        bytes: PNG,
    };
    let done = gitea
        .upload_attachment(&repo(), Some(7), &upload)
        .await
        .unwrap();
    assert_eq!(done.link, "/attachments/u1");
    let sent = &server.received_requests().await.unwrap()[0].body;
    assert!(
        sent.windows(37)
            .any(|w| w == b"name=\"attachment\"; filename=\"a.png\"\r\n".as_slice())
    );
    assert!(sent.windows(PNG.len()).any(|w| w == PNG));
    let listed = gitea.issue_attachments(&repo(), 7, "").await.unwrap();
    assert_eq!(listed, std::slice::from_ref(&done));
    let bytes = gitea
        .download_attachment(&repo(), &done, 1024)
        .await
        .unwrap();
    assert_eq!(bytes, PNG);
    // A link that is no issue file is never fetched with the token.
    let foreign = Attached {
        name: "x".into(),
        link: "/api/v1/user".into(),
    };
    assert!(
        gitea
            .download_attachment(&repo(), &foreign, 1024)
            .await
            .is_err()
    );
}

#[tokio::test]
async fn gitlab_uploads_to_the_project_and_reads_links_from_the_text() {
    use crate::forge::gitlab::GitLabAdapter;
    use wiremock::matchers::{header, method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};
    let dir = "0123456789abcdef0123456789abcdef";
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/api/v4/projects/1/uploads"))
        .and(header("private-token", "t"))
        .respond_with(ResponseTemplate::new(201).set_body_json(serde_json::json!({
            "alt": "a", "url": format!("/uploads/{dir}/a.png"),
            "full_path": format!("/-/project/1/uploads/{dir}/a.png"),
            "markdown": format!("![a](/uploads/{dir}/a.png)")
        })))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path(format!("/api/v4/projects/1/uploads/{dir}/a.png")))
        .respond_with(ResponseTemplate::new(200).set_body_bytes(PNG.to_vec()))
        .mount(&server)
        .await;
    let gitlab = GitLabAdapter::new(&server.uri(), "t").unwrap();
    let upload = MultipartFile {
        name: "a.png",
        media_type: "image/png",
        bytes: PNG,
    };
    let done = gitlab
        .upload_attachment(&repo(), None, &upload)
        .await
        .unwrap();
    let sent = &server.received_requests().await.unwrap()[0].body;
    assert!(
        sent.windows(29)
            .any(|w| w == b"name=\"file\"; filename=\"a.png\"".as_slice())
    );
    assert_eq!(done.link, format!("/uploads/{dir}/a.png"));
    let listed = gitlab
        .issue_attachments(&repo(), 7, &format!("See ![a]({})", done.link))
        .await
        .unwrap();
    assert_eq!(listed[0].link, done.link);
    let bytes = gitlab
        .download_attachment(&repo(), &listed[0], 1024)
        .await
        .unwrap();
    assert_eq!(bytes, PNG);
}

#[tokio::test]
async fn an_upload_the_forge_finds_too_large_is_a_413() {
    use crate::forge::gitea::GiteaAdapter;
    use wiremock::matchers::method;
    use wiremock::{Mock, MockServer, ResponseTemplate};
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .respond_with(ResponseTemplate::new(413))
        .mount(&server)
        .await;
    let gitea = GiteaAdapter::new(&server.uri(), "t").unwrap();
    let upload = MultipartFile {
        name: "a.png",
        media_type: "image/png",
        bytes: PNG,
    };
    let err = gitea
        .upload_attachment(&repo(), Some(7), &upload)
        .await
        .unwrap_err();
    assert_eq!(err.http_status(), Some(413));
}

fn fake_with_labels(labels: Option<&[&str]>) -> Fake {
    let fake = Fake::default();
    *fake.repo_labels.lock().unwrap() = labels.map(|l| l.iter().map(|n| (*n).to_owned()).collect());
    fake
}

fn choose(kind: Option<crate::triage::output::Kind>, priority: Option<u32>) -> TaskChoice {
    TaskChoice { kind, priority }
}

/// No choice reads nothing and adds nothing (#1635).
#[tokio::test]
async fn no_choice_adds_no_label() {
    let fake = fake_with_labels(None);
    let profile = crate::orchestration::config::Profile::default();
    let labels = chosen_labels(&fake, "o/r", &profile, TaskChoice::default()).await;
    assert!(labels.is_empty());
    assert!(fake.log().is_empty());
}

/// The repository's own type label is used; missing labels are created first (#1635).
#[tokio::test]
async fn chosen_type_and_priority_use_the_labels_of_the_repo() {
    use crate::triage::output::Kind;
    let profile = crate::orchestration::config::Profile::default();
    let fake = fake_with_labels(Some(&["typ:bug", "priority:p1"]));
    let labels = chosen_labels(&fake, "o/r", &profile, choose(Some(Kind::Bug), Some(1))).await;
    assert_eq!(labels, ["typ:bug", "priority:p1"]);
    assert!(fake.log().is_empty(), "nothing to create");

    let fake = fake_with_labels(Some(&["bug"]));
    let labels = chosen_labels(&fake, "o/r", &profile, choose(Some(Kind::Feature), Some(0))).await;
    assert_eq!(labels, ["type:feature", "priority:p0"]);
    assert_eq!(
        fake.log(),
        ["create label type:feature", "create label priority:p0"]
    );
}

/// A label the forge cannot create is left out; one it cannot list is passed on as named.
#[tokio::test]
async fn a_label_that_cannot_be_made_is_left_out() {
    use crate::triage::output::Kind;
    let mut profile = crate::orchestration::config::Profile::default();
    profile.names.insert("priority:p3".into(), "fail-p3".into());
    let fake = fake_with_labels(Some(&[]));
    let labels = chosen_labels(&fake, "o/r", &profile, choose(Some(Kind::Chore), Some(3))).await;
    assert_eq!(labels, ["type:chore"]);

    let fake = fake_with_labels(None);
    let labels = chosen_labels(&fake, "o/r", &profile, choose(Some(Kind::Bug), None)).await;
    assert_eq!(labels, ["type:bug"]);
    assert!(fake.log().is_empty());
}
