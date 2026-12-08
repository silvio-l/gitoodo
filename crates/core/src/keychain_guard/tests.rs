use super::*;

const HOME: &str = "/Users/me";
const LOGIN: &str = "/Users/me/Library/Keychains/login.keychain-db";
const SIGNING: &str = "/Users/me/.config/signing/team.keychain-db";
const SYSTEM: &str = "/Library/Keychains/System.keychain";

fn args(line: &str) -> Vec<String> {
    line.split_whitespace().map(str::to_owned).collect()
}

/// A search list with a locked signing keychain first, as on the computer of #1607.
fn keychains() -> Keychains {
    Keychains {
        search: vec![SIGNING.into(), LOGIN.into(), SYSTEM.into()],
        default: Some(LOGIN.into()),
        home: Some(HOME.into()),
        cwd: "/work/tree".into(),
    }
}

fn signing_locked(path: &Path) -> bool {
    path == Path::new(SIGNING)
}

fn none_locked(_: &Path) -> bool {
    false
}

fn security(line: &str) -> Plan {
    plan_security(&args(line), &keychains(), &signing_locked)
}

fn refused(plan: &Plan) -> &str {
    match plan {
        Plan::Refuse(reason) => reason,
        other => panic!("not refused: {other:?}"),
    }
}

#[test]
fn the_call_of_1607_is_refused_with_a_reason_instead_of_a_password_dialog() {
    let plan = security(&format!("show-keychain-info {SIGNING}"));
    let reason = refused(&plan);
    assert!(reason.contains("\"team.keychain-db\""), "{reason}");
    assert!(reason.contains("locked"), "{reason}");
    assert!(reason.contains("codesign -s -"), "{reason}");
    assert!(
        !reason.contains(HOME),
        "no home path in the reason: {reason}"
    );
}

#[test]
fn searches_that_cannot_open_a_keychain_run_unchanged() {
    for line in [
        format!("find-certificate -a {SIGNING}"),
        "find-identity -v -p codesigning".to_owned(),
        "list-keychains".to_owned(),
        format!("lock-keychain {SIGNING}"),
        "-q find-key".to_owned(),
    ] {
        assert_eq!(security(&line), Plan::Run(args(&line)), "{line}");
    }
}

#[test]
fn a_secret_read_skips_locked_keychains_of_the_search_list() {
    // The agent's own login read must keep working while a locked keychain is in the list.
    let line = "find-generic-password -a me -w -s Agent-credentials";
    let Plan::Run(run) = security(line) else {
        panic!("refused")
    };
    assert_eq!(&run[..6], args(line).as_slice());
    assert_eq!(&run[6..], [LOGIN.to_owned(), SYSTEM.to_owned()]);
    // Nothing locked: unchanged.
    let plain = plan_security(&args(line), &keychains(), &none_locked);
    assert_eq!(plain, Plan::Run(args(line)));
}

#[test]
fn a_named_locked_keychain_refuses_any_use() {
    for line in [
        format!("find-generic-password -s notary -w {SIGNING}"),
        format!("import cert.p12 -k {SIGNING}"),
        format!("set-key-partition-list -S apple: -s {SIGNING}"),
        "dump-keychain team.keychain-db".to_owned(),
    ] {
        let plan = plan_security(&args(&line), &keychains(), &|p: &Path| {
            p == Path::new(SIGNING) || p.ends_with("Library/Keychains/team.keychain-db")
        });
        refused(&plan);
    }
}

#[test]
fn a_bare_keychain_name_is_one_in_the_users_keychain_folder() {
    let kc = keychains();
    assert_eq!(
        kc.resolve("login.keychain-db"),
        PathBuf::from(LOGIN),
        "bare name"
    );
    assert_eq!(
        kc.resolve("build/ci.keychain"),
        PathBuf::from("/work/tree/build/ci.keychain")
    );
    assert_eq!(kc.resolve(SIGNING), PathBuf::from(SIGNING));
}

#[test]
fn writes_to_the_default_keychain_run_while_it_is_unlocked() {
    // The agent refreshing its login: the locked signing keychain is not its target.
    let line = "add-generic-password -U -a me -s Agent-credentials -X 00";
    assert_eq!(security(line), Plan::Run(args(line)));
    let closed = plan_security(&args(line), &keychains(), &|p: &Path| p == Path::new(LOGIN));
    refused(&closed);
}

#[test]
fn other_calls_without_a_keychain_are_refused_while_one_is_locked() {
    let plan = security("export -t identities -f pkcs12 -o out.p12");
    let reason = refused(&plan);
    assert!(reason.contains("team.keychain-db"), "{reason}");
    let free = plan_security(
        &args("export -t certs -o out.pem"),
        &keychains(),
        &none_locked,
    );
    assert_eq!(free, Plan::Run(args("export -t certs -o out.pem")));
}

#[test]
fn calls_that_ask_a_person_are_always_refused() {
    for line in [
        format!("unlock-keychain {SIGNING}"),
        "create-keychain build.keychain".to_owned(),
        "create-keychain -P build.keychain".to_owned(),
        "add-trusted-cert -d -r trustRoot ca.pem".to_owned(),
        "authorizationdb write system.privilege.admin allow".to_owned(),
        "import cert.p12 -P".to_owned(),
        "-i".to_owned(),
    ] {
        let plan = plan_security(&args(&line), &keychains(), &none_locked);
        let reason = refused(&plan);
        assert!(reason.contains("dialog"), "{line}: {reason}");
    }
}

#[test]
fn non_interactive_unlock_and_create_run() {
    for line in [
        "unlock-keychain -p hunter2 build.keychain",
        "create-keychain -p hunter2 build.keychain",
        "authorizationdb read system.privilege.admin",
    ] {
        let plan = plan_security(&args(line), &keychains(), &signing_locked);
        assert_eq!(plan, Plan::Run(args(line)), "{line}");
    }
}

#[test]
fn ad_hoc_and_verifying_codesign_calls_run_unchanged() {
    for line in [
        "-s - --force App.app",
        "-fs - App.app",
        "--verify --deep --strict App.app",
        "-d -r- App.app",
    ] {
        let plan = plan_codesign(&args(line), &keychains(), &signing_locked);
        assert_eq!(plan, Plan::Run(args(line)), "{line}");
    }
}

#[test]
fn codesign_with_an_identity_looks_only_in_unlocked_keychains() {
    let line = "--force --options runtime -s ABCDEF App.app";
    assert_eq!(
        plan_codesign(&args(line), &keychains(), &signing_locked),
        Plan::FindIdentity {
            identity: "ABCDEF".into(),
            unlocked: vec![LOGIN.into(), SYSTEM.into()],
            args: args(line),
        }
    );
    // Short flags together: `-fs ID`.
    let Plan::FindIdentity { identity, .. } =
        plan_codesign(&args("-fs ABCDEF App.app"), &keychains(), &signing_locked)
    else {
        panic!("not looked up")
    };
    assert_eq!(identity, "ABCDEF");
    // Nothing locked: the system tool searches as usual.
    let free = plan_codesign(&args(line), &keychains(), &none_locked);
    assert_eq!(free, Plan::Run(args(line)));
}

#[test]
fn codesign_with_a_named_keychain_runs_only_while_it_is_unlocked() {
    let line = format!("-s ABCDEF --keychain {SIGNING} App.app");
    refused(&plan_codesign(&args(&line), &keychains(), &signing_locked));
    let open = format!("-s ABCDEF --keychain {LOGIN} App.app");
    assert_eq!(
        plan_codesign(&args(&open), &keychains(), &signing_locked),
        Plan::Run(args(&open))
    );
}

#[test]
fn keychain_lists_are_read_from_the_tool_output() {
    let text = "    \"/Users/me/Library/Keychains/login.keychain-db\"\n    \"/Library/Keychains/System.keychain\"\n";
    assert_eq!(
        parse_keychain_list(text),
        vec![PathBuf::from(LOGIN), PathBuf::from(SYSTEM)]
    );
    assert!(parse_keychain_list("").is_empty());
}

#[test]
fn identities_match_by_hash_or_name() {
    let text = "Policy: Code Signing\n  Matching identities\n  1) 0123456789ABCDEF0123456789ABCDEF01234567 \"Developer ID Application: Someone (TEAM123456)\"\n     1 identities found\n";
    assert!(lists_identity(text, "Developer ID Application"));
    assert!(lists_identity(
        text,
        "0123456789abcdef0123456789abcdef01234567"
    ));
    assert!(!lists_identity(text, "Apple Development"));
    assert!(!lists_identity(
        text,
        "1111111111111111111111111111111111111111"
    ));
    assert_eq!(
        with_keychain(Path::new(LOGIN), &args("-s X App.app")),
        args(&format!("--keychain {LOGIN} -s X App.app"))
    );
}

#[test]
fn the_guard_folder_comes_first_on_path_once() {
    let dir = Path::new("/state/worker-guard");
    assert_eq!(
        path_with(dir, "/usr/bin:/state/worker-guard:/bin"),
        "/state/worker-guard:/usr/bin:/bin"
    );
    assert_eq!(path_with(dir, ""), "/state/worker-guard");
}

#[test]
fn the_script_calls_the_guard_with_the_quoted_program() {
    let text = script(Path::new("/Apps/It's here/gitoodo"), "codesign");
    assert!(text.starts_with("#!/bin/sh\n"));
    assert!(
        text.contains("exec '/Apps/It'\\''s here/gitoodo' keychain-guard codesign \"$@\""),
        "{text}"
    );
}

#[test]
fn every_worker_gets_the_quiet_environment_and_on_macos_the_guard() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = dir_in(tmp.path());
    let exe = Path::new("/opt/gitoodo/bin/gitoodo");
    let mut env = vec![
        ("PATH".to_owned(), "/usr/bin:/bin".to_owned()),
        ("GIT_TERMINAL_PROMPT".to_owned(), "1".to_owned()),
    ];
    protect(&mut env, Some((exe, &dir)), None);
    fn get(env: &[(String, String)], key: &str) -> Option<String> {
        let found: Vec<_> = env.iter().filter(|(k, _)| k == key).collect();
        assert!(found.len() <= 1, "{key} once");
        found.first().map(|(_, v)| v.clone())
    }
    assert_eq!(get(&env, "GIT_TERMINAL_PROMPT").as_deref(), Some("0"));
    assert_eq!(get(&env, "GCM_INTERACTIVE").as_deref(), Some("never"));
    assert_eq!(get(&env, "APPLE_SIGNING_IDENTITY").as_deref(), Some("-"));
    if cfg!(target_os = "macos") {
        let path = get(&env, "PATH").unwrap();
        assert_eq!(path, format!("{}:/usr/bin:/bin", dir.display()));
        let xcconfig = PathBuf::from(get(&env, XCCONFIG_ENV).unwrap());
        let text = std::fs::read_to_string(&xcconfig).unwrap();
        assert!(text.contains("CODE_SIGN_IDENTITY = -"), "{text}");
        assert!(text.contains("DEVELOPMENT_TEAM =\n"), "{text}");
        for tool in TOOLS {
            let script = std::fs::read_to_string(dir.join(tool)).unwrap();
            assert!(script.contains("keychain-guard"), "{script}");
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                let mode = std::fs::metadata(dir.join(tool))
                    .unwrap()
                    .permissions()
                    .mode();
                assert_eq!(mode & 0o111, 0o111, "{tool} is executable");
            }
        }
        // Again: same files, PATH still once.
        protect(&mut env, Some((exe, &dir)), None);
        assert_eq!(get(&env, "PATH").unwrap(), path);
    } else {
        assert_eq!(get(&env, "PATH").as_deref(), Some("/usr/bin:/bin"));
        assert!(get(&env, XCCONFIG_ENV).is_none());
    }
}

#[test]
fn without_a_path_in_the_environment_the_workers_own_comes_after_the_guard() {
    if !cfg!(target_os = "macos") {
        return;
    }
    let tmp = tempfile::tempdir().unwrap();
    let dir = dir_in(tmp.path());
    let mut env = Vec::new();
    protect(
        &mut env,
        Some((Path::new("/x/gitoodo"), &dir)),
        Some(std::ffi::OsStr::new("/opt/homebrew/bin:/usr/bin")),
    );
    let path = env.iter().find(|(k, _)| k == "PATH").unwrap();
    assert_eq!(
        path.1,
        format!("{}:/opt/homebrew/bin:/usr/bin", dir.display())
    );
}
