use super::*;
use crate::forge::maintenance::Milestone;
use crate::orchestration::release_run::session::MAX_TASK_CHARS;
use crate::orchestration::version::{
    self, Basis, Part, Planned, ReleaseIssue, Suggestion, after_open_releases, issue_raise,
    new_release_day, plan,
};
use crate::orchestration::{assignment, release_run};
use std::collections::BTreeSet;
use time::Date;
use time::macros::date;

const TODAY: Date = date!(2026 - 11 - 19);

fn milestone(id: u64, title: &str, open: bool) -> Milestone {
    Milestone {
        id,
        title: title.into(),
        open,
        ..Milestone::default()
    }
}

fn issue(number: u64, labels: &[&str], config: &VersionConfig) -> ReleaseIssue {
    let labels: Vec<String> = labels.iter().map(|l| (*l).to_owned()).collect();
    let found = issue_raise(config, &labels, None);
    ReleaseIssue {
        number,
        title: format!("Issue {number}"),
        labels,
        issue_type: None,
        open: false,
        raise: found.unwrap_or(config.default_part),
        matched: found.is_some(),
    }
}

fn ready(planned: Planned) -> Suggestion {
    match planned {
        Planned::Ready(s) => s,
        Planned::Script { .. } => panic!("no script here"),
    }
}

fn strings(list: &[&str]) -> Vec<String> {
    list.iter().map(|s| (*s).to_owned()).collect()
}

#[test]
fn every_setup_can_be_stored_as_it_is() {
    for setup in Setup::ALL {
        let template = setup.template();
        assert_eq!(template.id, setup);
        assert!(
            version::validate(&template.version).is_empty(),
            "{setup:?} version"
        );
        assert!(
            assignment::validate(&template.rules).is_empty(),
            "{setup:?} rules"
        );
        assert!(
            release_run::validate(&setup.steps()).is_empty(),
            "{setup:?} steps"
        );
        assert!(!template.steps.is_empty(), "{setup:?} has steps");
        if let Some(task) = &template.session_task {
            assert!(task.chars().count() <= MAX_TASK_CHARS, "{setup:?} task");
        }
    }
}

/// The browser demo cannot ask the core, so it reads a copy of the templates and the default
/// session task. `GITOODO_UPDATE_DEMO=1 cargo test -p gitoodo-core demo_copy` writes it anew
/// (then `npx prettier --write` the file).
#[test]
fn the_demo_copy_matches_the_templates() {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../src/platform/demo/releaseTemplates.json");
    let want = serde_json::json!({
        "templates": templates(),
        "default_task": release_run::session::DEFAULT_TASK,
    });
    if std::env::var_os("GITOODO_UPDATE_DEMO").is_some() {
        let text = serde_json::to_string_pretty(&want).unwrap() + "\n";
        std::fs::write(&path, text).unwrap();
    }
    let have: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
    assert_eq!(
        have, want,
        "the demo copy is stale: GITOODO_UPDATE_DEMO=1 cargo test -p gitoodo-core demo_copy"
    );
}

#[test]
fn command_steps_carry_their_id() {
    for setup in Setup::ALL {
        for step in setup.template_steps() {
            match (&step.step, step.template) {
                (ReleaseStep::Command { name, .. }, Some(id)) => assert_eq!(name, id.name()),
                (ReleaseStep::Command { name, .. }, None) => panic!("{name} has no id"),
                (other, Some(id)) => panic!("{other:?} carries {id:?}"),
                (_, None) => {}
            }
        }
    }
    let used: BTreeSet<_> = Setup::ALL
        .iter()
        .flat_map(|s| s.template_steps())
        .filter_map(|s| s.template)
        .collect();
    assert_eq!(used, BTreeSet::from(SetupCommand::ALL), "every id is used");
    // The id travels next to the step's own fields.
    let json = serde_json::to_value(SetupCommand::Build.step()).unwrap();
    assert_eq!(json["kind"], "command");
    assert_eq!(json["template"], "build");
}

#[test]
fn ids_are_unique_and_match_serde() {
    let ids: BTreeSet<_> = Setup::ALL.iter().map(|s| s.id()).collect();
    assert_eq!(ids.len(), Setup::ALL.len());
    for setup in Setup::ALL {
        let json = serde_json::to_value(setup).unwrap();
        assert_eq!(json, serde_json::json!(setup.id()));
    }
}

#[test]
fn templates_hold_no_paths_accounts_hosts_or_secrets() {
    let json = serde_json::to_string(&templates()).unwrap().to_lowercase();
    for word in [
        "/users/", "/home/", "~/", "c:\\", "http", "@", ".local", "token", "password", "secret",
        ".p8", "keychain",
    ] {
        assert!(!json.contains(word), "templates contain {word:?}");
    }
    // Commands point into the repository, never elsewhere.
    for setup in Setup::ALL {
        for step in setup.steps() {
            if let ReleaseStep::Command { command, .. } = step {
                assert!(command.starts_with("./scripts/release/"), "{command}");
                assert!(!command.contains(".."), "{command}");
            }
        }
    }
}

#[test]
fn the_setups_cover_the_building_blocks() {
    let kinds = |setup: Setup| -> Vec<&'static str> {
        setup.steps().iter().map(ReleaseStep::kind).collect()
    };
    assert_eq!(kinds(Setup::TagOnly), ["close_milestone", "create_tag"]);
    assert_eq!(Setup::TagOnly.version().scheme, Scheme::Semver);
    assert_eq!(
        kinds(Setup::TagAndRelease),
        ["close_milestone", "notes", "create_tag", "create_release"]
    );
    assert_eq!(
        kinds(Setup::WebService),
        ["close_milestone", "notes", "create_tag"]
    );
    assert!(matches!(
        Setup::WebService.version().scheme,
        Scheme::Calendar { .. }
    ));
    // The library publishes its release and keeps a CHANGELOG through a pull request.
    let library = Setup::Library.steps();
    assert!(library.contains(&ReleaseStep::Notes {
        changelog: Some("CHANGELOG.md".into())
    }));
    assert!(library.contains(&ReleaseStep::CreateRelease { draft: false }));
    // Bugs are only suggested: nothing lands in a release without a look.
    let bugs = Setup::Library
        .rules()
        .into_iter()
        .find(|r| r.template == Some(assignment::Template::Bugs))
        .unwrap();
    assert_eq!(bugs.effect, assignment::Effect::Suggest);
}

#[test]
fn the_desktop_setup_builds_first_and_confirms_everything_public() {
    let steps = Setup::DesktopApp.steps();
    // Building may fail without harm: it runs before anything is written.
    assert!(matches!(
        &steps[0],
        ReleaseStep::Command {
            irreversible: false,
            ..
        }
    ));
    let tag = steps.iter().position(|s| s.kind() == "create_tag").unwrap();
    let release = steps
        .iter()
        .position(|s| s.kind() == "create_release")
        .unwrap();
    assert!(tag < release);
    assert_eq!(steps[release], ReleaseStep::CreateRelease { draft: true });
    // Everything after the tag changes something public and waits for the confirmation.
    assert!(steps[tag..].iter().all(ReleaseStep::irreversible));
    assert!(Setup::DesktopApp.session_task().is_some());
}

#[test]
fn the_session_setup_leaves_the_preparation_to_the_agent() {
    // Completing closes, tags and drafts: the person reads the forge release before it is public.
    assert_eq!(
        Setup::ReleaseSession.steps(),
        release_run::default_steps(),
        "the default steps"
    );
    assert!(
        Setup::ReleaseSession
            .steps()
            .contains(&ReleaseStep::CreateRelease { draft: true })
    );
    let task = Setup::ReleaseSession.session_task().unwrap();
    assert_ne!(task, release_run::session::DEFAULT_TASK);
    assert_ne!(Some(task), Setup::DesktopApp.session_task());
    // Changes reach the base branch through a pull request; tag and release stay with Gitoodo.
    assert!(task.contains("pull request"), "{task}");
    assert!(task.contains("never commit on the base branch"), "{task}");
    assert!(
        task.contains("Do not tag, publish or upload anything."),
        "{task}"
    );
    // Only the setups that bring a task of their own have one.
    let with_task: Vec<_> = Setup::ALL
        .into_iter()
        .filter(|s| s.session_task().is_some())
        .collect();
    assert_eq!(with_task, [Setup::DesktopApp, Setup::ReleaseSession]);
}

#[test]
fn scheme_templates_are_valid_and_offer_every_kind() {
    let schemes = scheme_templates();
    let kinds: BTreeSet<_> = schemes.iter().map(Scheme::kind).collect();
    assert_eq!(
        kinds,
        BTreeSet::from(["build", "calendar", "pattern", "script", "semver"])
    );
    for scheme in schemes {
        let config = VersionConfig {
            scheme: scheme.clone(),
            ..VersionConfig::default()
        };
        assert!(version::validate(&config).is_empty(), "{scheme:?}");
    }
}

// The flow the desktop setup was taken from: tags `v1.5.0`…`v1.5.2`, closed milestones of the
// same names, label conventions like `type:feature`.

fn desktop_history() -> (Vec<Milestone>, Vec<String>) {
    (
        vec![
            milestone(1, "v1.5.0", false),
            milestone(2, "v1.5.1", false),
            milestone(3, "v1.5.2", false),
        ],
        strings(&["v1.5.0", "v1.5.1", "v1.5.2", "archive/2026-11-02/fix/old"]),
    )
}

#[test]
fn desktop_example_suggests_semver_from_the_issue_types() {
    let config = Setup::DesktopApp.version();
    let (milestones, tags) = desktop_history();
    let features = vec![
        issue(10, &["type:feature"], &config),
        issue(11, &["bug"], &config),
    ];
    let s = ready(plan(&config, features, &milestones, Some(&tags), TODAY).unwrap());
    assert_eq!(s.version, "v1.6.0");
    assert_eq!(s.because, [10]);
    let fixes = vec![issue(12, &["kind/bug"], &config)];
    let s = ready(plan(&config, fixes, &milestones, Some(&tags), TODAY).unwrap());
    assert_eq!(s.version, "v1.5.3");
    // A release created after the planned v1.6.0 follows it with the default part.
    let mut with_planned = milestones;
    with_planned.push(milestone(4, "v1.6.0", true));
    let after = after_open_releases(&with_planned).unwrap();
    assert_eq!(
        new_release_day(&config, &after, &tags, TODAY),
        TODAY,
        "SemVer keeps today"
    );
    let s = ready(plan(&config, Vec::new(), &after, Some(&tags), TODAY).unwrap());
    assert_eq!(s.version, "v1.6.1");
}

#[test]
fn web_service_example_counts_calendar_versions_after_a_planned_one() {
    let config = Setup::WebService.version();
    // First release of the month, then the next counter.
    let s = ready(plan(&config, Vec::new(), &[], Some(&[]), TODAY).unwrap());
    assert_eq!(s.version, "2026.11.0");
    let done = [milestone(1, "2026.11.0", false)];
    let s = ready(plan(&config, Vec::new(), &done, Some(&[]), TODAY).unwrap());
    assert_eq!(s.version, "2026.11.1");
    assert!(matches!(s.basis, Basis::Calendar { same_period: true }));
    // A release planned for December already: a new one after it follows in December.
    let planned = [
        milestone(1, "2026.11.0", false),
        milestone(2, "2026.12.0", true),
    ];
    let after = after_open_releases(&planned).unwrap();
    let day = new_release_day(&config, &after, &[], TODAY);
    assert_eq!(day, date!(2026 - 12 - 01));
    let s = ready(plan(&config, Vec::new(), &after, Some(&[]), day).unwrap());
    assert_eq!(s.version, "2026.12.1");
}

#[test]
fn a_script_scheme_gets_the_last_version_and_the_raise() {
    let config = VersionConfig {
        scheme: Scheme::Script {
            command: "./scripts/release/next-version.sh".into(),
        },
        ..Setup::DesktopApp.version()
    };
    let (milestones, tags) = desktop_history();
    let issues = vec![issue(10, &["feature"], &config)];
    let Planned::Script {
        command,
        last,
        raise,
        issues,
        ..
    } = plan(&config, issues, &milestones, Some(&tags), TODAY).unwrap()
    else {
        panic!("the script decides");
    };
    assert_eq!(command, "./scripts/release/next-version.sh");
    assert_eq!(last.unwrap().version, "v1.5.2");
    assert_eq!(raise, Part::Minor);
    assert_eq!(issues.len(), 1);
    // After a planned release the script sees that one as the last version and decides itself;
    // the day is not its input.
    let mut with_planned = milestones;
    with_planned.push(milestone(4, "v1.6.0", true));
    let after = after_open_releases(&with_planned).unwrap();
    assert_eq!(new_release_day(&config, &after, &tags, TODAY), TODAY);
    let Planned::Script { last, .. } =
        plan(&config, Vec::new(), &after, Some(&tags), TODAY).unwrap()
    else {
        panic!("the script decides");
    };
    assert_eq!(last.unwrap().version, "v1.6.0");
}

#[cfg(unix)]
#[tokio::test]
async fn a_script_reads_the_version_from_the_build_file() {
    use crate::automations::command::Limits;
    use crate::orchestration::version::{LastVersion, Origin, ScriptInput, run_script_with};
    use std::time::Duration;
    // The desktop flow keeps its version in a build file (`version: 1.6.0+55`, the part after
    // `+` is the build number); a script prints it as the tag.
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(
        dir.path().join("pubspec.yaml"),
        "name: app\nversion: 1.6.0+55\n",
    )
    .unwrap();
    let last = LastVersion {
        version: "v1.5.2".into(),
        origin: Origin::Tag,
    };
    let input = ScriptInput {
        repo: "owner/app",
        last: Some(&last),
        raise: Part::Minor,
        issues: &[],
    };
    let limits = Limits {
        timeout: Duration::from_secs(10),
        output_bytes: 4096,
    };
    let (version, _) = run_script_with(
        r#"test "$GITOODO_LAST_VERSION" = v1.5.2 && sed -n 's/^version: *\([0-9][0-9.]*\).*/v\1/p' pubspec.yaml"#,
        dir.path(),
        &input,
        limits,
        |name| std::env::var_os(name),
    )
    .await
    .unwrap();
    assert_eq!(version, "v1.6.0");
}
