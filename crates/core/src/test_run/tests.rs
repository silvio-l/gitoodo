use super::*;
use crate::model::ForgeKind;

const COMMIT: &str = "4567cdef0123456789abcdef0123456789abcdef";

fn comment(id: u64, author: &str, body: &str) -> Comment {
    Comment {
        id,
        author: author.into(),
        body: body.into(),
        created_at: time::OffsetDateTime::UNIX_EPOCH,
        html_url: String::new(),
    }
}

fn yes_no(id: &str, machine: &str, commit: &str) -> String {
    crate::authorship::mark(&format!(
        "<!-- gitoodo:questions v2 id=\"{id}\" kind=\"worker\" -->\n@maintainer **maintainer** \
         (answer like `1 yes`)\nThe check needs the real test account.\n\
         1. May Gitoodo build commit {commit} freshly on {machine} and start it with the test \
         account? (yes/no)\n   Recommendation: yes\n<!-- /gitoodo:questions -->"
    ))
}

fn choice(id: &str) -> String {
    crate::authorship::mark(&format!(
        "<!-- gitoodo:questions v2 id=\"{id}\" kind=\"worker\" -->\n@maintainer **maintainer**\n\
         1. Start 4567cdef on macstudio?\n   a) Start it – the run begins\n   \
         b) Leave it – nothing starts\n   Recommendation: a\n<!-- /gitoodo:questions -->"
    ))
}

fn answer(id: &str, line: &str) -> String {
    format!("<!-- gitoodo:answer v2 id=\"{id}\" -->\n{line}")
}

fn everyone(_: &str) -> bool {
    true
}

fn machines() -> Vec<String> {
    vec!["macstudio".to_owned()]
}

#[test]
fn approval_ids_are_the_fixed_one_and_its_suffixes() {
    assert!(is_approval_id("test-run"));
    assert!(is_approval_id("test-run-2"));
    assert!(!is_approval_id("test-runs"));
    assert!(!is_approval_id("replace-branch"));
}

#[test]
fn a_yes_approves_only_the_named_commit_on_the_named_machine() {
    let asked = comment(
        1,
        "gitoodo-worker",
        &yes_no(APPROVAL_ID, "macstudio", COMMIT),
    );
    let yes = comment(2, "maintainer", &answer(APPROVAL_ID, "1 yes"));
    let both = [asked.clone(), yes];
    assert_eq!(
        approved(&both, &everyone, &machines(), COMMIT),
        Ok(("maintainer".to_owned(), 2))
    );
    // The machine's name in any case counts; another machine's does not.
    assert!(approved(&both, &everyone, &["MacStudio".to_owned()], COMMIT).is_ok());
    assert_eq!(
        approved(&both, &everyone, &["hpbox".to_owned()], COMMIT),
        Err(Refusal::OtherMachine)
    );
    // Another commit needs a new approval.
    assert_eq!(
        approved(&both, &everyone, &machines(), "89abcdef0123456789"),
        Err(Refusal::OtherCommit)
    );
    // Without an answer, or with a no, nothing is approved.
    assert_eq!(
        approved(std::slice::from_ref(&asked), &everyone, &machines(), COMMIT),
        Err(Refusal::NotApproved)
    );
    let no = comment(3, "maintainer", &answer(APPROVAL_ID, "1 no"));
    assert_eq!(
        approved(
            &[
                asked.clone(),
                comment(2, "maintainer", &answer(APPROVAL_ID, "1 yes")),
                no
            ],
            &everyone,
            &machines(),
            COMMIT
        ),
        Err(Refusal::NotApproved)
    );
}

#[test]
fn a_choice_a_stranger_or_another_question_never_approves() {
    let asked = comment(1, "gitoodo-worker", &choice(APPROVAL_ID));
    let a = comment(2, "maintainer", &answer(APPROVAL_ID, "1a"));
    assert_eq!(
        approved(&[asked, a], &everyone, &machines(), COMMIT),
        Err(Refusal::NotApproved)
    );
    let asked = comment(
        1,
        "gitoodo-worker",
        &yes_no(APPROVAL_ID, "macstudio", "4567cdef"),
    );
    let stranger = comment(2, "mallory", &answer(APPROVAL_ID, "1 yes"));
    assert_eq!(
        approved(&[asked, stranger], &|l| l != "mallory", &machines(), COMMIT),
        Err(Refusal::NotApproved)
    );
    let other = comment(
        1,
        "gitoodo-worker",
        &yes_no("replace-branch", "macstudio", "4567cdef"),
    );
    let yes = comment(2, "maintainer", &answer("replace-branch", "1 yes"));
    assert_eq!(
        approved(&[other, yes], &everyone, &machines(), COMMIT),
        Err(Refusal::NotApproved)
    );
}

#[test]
fn the_hint_names_id_commit_and_machine() {
    let hint = ask_hint(
        &Refusal::NotApproved,
        "macstudio",
        COMMIT,
        "maintainer on http://forge",
    );
    assert!(hint.contains("`test-run`"));
    assert!(hint.contains("4567cdef0123"));
    assert!(hint.contains("macstudio"));
    assert!(hint.contains("yes/no"));
}

#[test]
fn the_spec_needs_a_start_command_in_bounds() {
    let spec = Spec::parse(r#"{"build":["sh","b.sh"],"start":["sh","s.sh"]}"#).unwrap();
    assert_eq!(spec.start, vec!["sh", "s.sh"]);
    assert!(
        Spec::parse(r#"{"start":["s.sh"]}"#)
            .unwrap()
            .build
            .is_empty()
    );
    assert!(Spec::parse(r#"{"start":[]}"#).is_err());
    assert!(Spec::parse(r#"{"build":["x"]}"#).is_err());
    assert!(Spec::parse(r#"{"start":["x"],"env":{}}"#).is_err());
    assert!(Spec::parse(r#"{"start":[" "]}"#).is_err());
    let long = format!(r#"{{"start":["{}"]}}"#, "a".repeat(5000));
    assert!(Spec::parse(&long).is_err());
}

#[test]
fn a_program_with_a_path_stays_in_the_checkout() {
    let checkout = Path::new("/run/checkout");
    assert_eq!(program_in(checkout, "sh").unwrap(), PathBuf::from("sh"));
    assert_eq!(
        program_in(checkout, "scripts/start.sh").unwrap(),
        checkout.join("scripts/start.sh")
    );
    assert!(program_in(checkout, "../evil.sh").is_err());
}

fn grant() -> TestGrant {
    TestGrant {
        account: AccountConfig {
            id: "forgejo-dev".into(),
            kind: ForgeKind::Gitea,
            label: "Dev".into(),
            base_url: "http://forge.local:3300".into(),
            login: "tester".into(),
        },
        token: "s3cr3t-token-value".into(),
    }
}

#[test]
fn the_token_shows_nowhere_but_in_its_variable() {
    let grant = grant();
    assert!(!format!("{grant:?}").contains("s3cr3t"));
    let env = grant_env(&grant, Path::new("/run"));
    let value = |k: &str| env.iter().find(|(key, _)| key == k).map(|(_, v)| v.clone());
    assert_eq!(
        value(TOKEN_VAR_ENV).as_deref(),
        Some("GITOODO_TOKEN_FORGEJO_DEV")
    );
    assert_eq!(
        value("GITOODO_TOKEN_FORGEJO_DEV").as_deref(),
        Some("s3cr3t-token-value")
    );
    let account = value(ACCOUNT_ENV).unwrap();
    assert!(account.contains("http://forge.local:3300") && !account.contains("s3cr3t"));
    assert_eq!(value(RUN_DIR_ENV).as_deref(), Some("/run"));
    assert_eq!(
        redact("token s3cr3t-token-value end\n", Some("s3cr3t-token-value")),
        "token <redacted> end\n"
    );
}

#[test]
fn the_run_folder_is_named_after_the_issue() {
    assert_eq!(
        run_dir(Path::new("/s"), "acc/owner/repo#12"),
        PathBuf::from("/s/acc-owner-repo-12")
    );
}

#[cfg(unix)]
#[test]
fn a_run_builds_without_and_starts_with_the_token_then_stops() {
    let tmp = tempfile::tempdir().unwrap();
    let repo = tmp.path().join("repo");
    std::fs::create_dir_all(repo.join(".gitoodo")).unwrap();
    std::fs::write(
        repo.join(".gitoodo/test-run.json"),
        r#"{"build":["sh","build.sh"],"start":["sh","start.sh"]}"#,
    )
    .unwrap();
    std::fs::write(
        repo.join("build.sh"),
        "env | grep -q '^GITOODO_TOKEN_' && echo leaked > \"$GITOODO_TEST_RUN_DIR/build-env\" \
         || echo clean > \"$GITOODO_TEST_RUN_DIR/build-env\"\n",
    )
    .unwrap();
    std::fs::write(
        repo.join("start.sh"),
        "eval \"v=\\$$GITOODO_TEST_TOKEN_VAR\"\necho \"token $v\"\n\
         [ \"$v\" = s3cr3t-token-value ] && echo ok > \"$GITOODO_TEST_RUN_DIR/seen\"\n\
         sleep 60 &\n",
    )
    .unwrap();
    let git = |args: &[&str]| {
        assert!(
            Command::new("git")
                .arg("-C")
                .arg(&repo)
                .args([
                    "-c",
                    "user.name=t",
                    "-c",
                    "user.email=t@t",
                    "-c",
                    "commit.gpgsign=false"
                ])
                .args(args)
                .output()
                .unwrap()
                .status
                .success()
        );
    };
    git(&["init", "--quiet"]);
    git(&["add", "."]);
    git(&["commit", "--quiet", "-m", "spec"]);
    let commit = full_commit(&repo, "HEAD").unwrap();
    assert!(full_commit(&repo, "--help").is_err());

    let root = tmp.path().join("runs");
    let issue = "acc/o/r#1";
    let started = start(&root, issue, &repo, &commit, grant()).unwrap();
    assert!(started.message(&commit).contains("status.json"));
    let status = || std::fs::read_to_string(started.dir.join("status.json")).unwrap_or_default();
    let deadline = Instant::now() + Duration::from_secs(30);
    while !started.dir.join("seen").exists() && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(100));
    }
    assert_eq!(
        std::fs::read_to_string(started.dir.join("build-env"))
            .unwrap()
            .trim(),
        "clean"
    );
    assert!(started.dir.join("seen").exists(), "status: {}", status());
    let log = std::fs::read_to_string(started.dir.join("start.log")).unwrap();
    assert!(
        log.contains("token <redacted>") && !log.contains("s3cr3t"),
        "{log}"
    );
    assert!(status().contains("running"), "{}", status());
    assert!(stop(issue));
    let deadline = Instant::now() + Duration::from_secs(10);
    while !status().contains("stopped") && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(100));
    }
    assert!(status().contains("stopped"), "{}", status());
    assert!(!stop(issue));
}

#[test]
fn a_test_account_names_its_source() {
    use crate::orchestration::config::TestAccount;
    let connected: TestAccount =
        serde_json::from_str(r#"{"source":"connected","id":"acc-1"}"#).unwrap();
    assert_eq!(connected.id(), "acc-1");
    let store: TestAccount = serde_json::from_str(
        r#"{"source":"store","account":{"id":"dev","kind":"gitea","label":"Dev",
            "base_url":"http://forge.test","login":"tester"},"service":"svc","entry":"dev"}"#,
    )
    .unwrap();
    assert_eq!(store.id(), "dev");
    let text = serde_json::to_string(&store).unwrap();
    assert!(
        !text.contains("token"),
        "the config never holds a token: {text}"
    );
    assert_eq!(serde_json::from_str::<TestAccount>(&text).unwrap(), store);
    assert!(
        serde_json::from_str::<TestAccount>(r#"{"source":"connected","id":"a","token":"x"}"#)
            .is_err(),
        "a token field is refused"
    );
}
