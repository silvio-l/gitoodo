//! Label step of the setup assistant against a real Forgejo (#591). Ignored by default; see
//! `docs/e2e-forge.md`. Creates two private throwaway repos in the token's own account: one with
//! the legacy German label set (as an older repository had it, plus `ready-for-human`
//! next to `an:mensch`) and labelled issues, one empty. Both go through the same calls as the
//! assistant's "apply" (`migrate_labels` command, then `setup_create_labels`); afterwards every
//! catalog label exists once, no legacy name is left (but `ready-for-human`, which stays beside
//! the `needs-human` that `an:mensch` became), issues keep their (renamed) labels and a second run
//! changes nothing. The repos are deleted at the end, also after a failed check.

#![expect(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::print_stderr,
    reason = "ignored integration test against a real forge"
)]

use std::collections::BTreeMap;

use gitoodo_core::forge::ForgeAdapter;
use gitoodo_core::forge::gitea::GiteaAdapter;
use gitoodo_core::forge::maintenance::LabelSpec;
use gitoodo_core::forge::setup::NewRepo;
use gitoodo_core::model::{IssueKind, NewIssue, Repo};
use gitoodo_core::orchestration::activation::{self, activation_preview};
use gitoodo_core::orchestration::catalog;
use gitoodo_core::orchestration::config::Profile;

/// Legacy labels of the seeded repo: name, colour, description.
const LEGACY: [(&str, &str, &str); 27] = [
    (
        "an:mensch",
        "d93f0b",
        "braucht den Maintainer (früher ready-for-human)",
    ),
    ("ready-for-human", "d93f0b", ""),
    ("antwort:da", "0e8a16", ""),
    ("bereich:ui", "0052cc", ""),
    ("einordnung:fehlt", "f9a03f", "Gesetzt von label-sync"),
    (
        "extern",
        "e99695",
        "Waits for something outside the project",
    ),
    ("host:mac", "bfd4f2", ""),
    ("host:ubu", "bfd4f2", ""),
    ("host:win", "bfd4f2", ""),
    ("prd", "5319e7", "Epic: index over child issues"),
    ("prio:1", "d93f0b", ""),
    ("prio:2", "fbca04", ""),
    ("prio:3", "c2e0c6", ""),
    ("release:muss", "0e8a16", "Nötig für das Release-Ziel"),
    ("release:später", "c2e0c6", "Backlog"),
    ("schwere:S0", "b60205", "Bug: Datenverlust"),
    ("schwere:S1", "d93f0b", "Bug: gestört, ohne Umweg"),
    ("schwere:S2", "fbca04", "Bug: spürbar"),
    ("status:bereit", "0e8a16", ""),
    ("status:blockiert", "b60205", ""),
    ("status:in-arbeit", "1d76db", ""),
    ("status:neu", "c0c0c0", ""),
    ("status:review", "5319e7", ""),
    ("stufe:leicht", "c0c0c0", ""),
    ("typ:aufgabe", "5319e7", "Wartung, Doku"),
    ("typ:bug", "d73a4a", "Fehler im bestehenden Verhalten"),
    ("wontfix", "bbbbbb", "abgelehnt"),
];

/// Seeded issues with their legacy labels.
const ISSUES: [&[&str]; 4] = [
    &["status:bereit", "prio:1", "typ:bug"],
    &["an:mensch", "host:mac"],
    &["ready-for-human", "status:blockiert", "release:muss"],
    &["status:in-arbeit", "prio:3", "schwere:S1", "wontfix"],
];

fn env() -> Option<(String, String)> {
    let url = std::env::var("GITOODO_E2E_FORGEJO_URL").ok()?;
    let token = std::env::var("GITOODO_E2E_FORGEJO_TOKEN").ok()?;
    Some((url, token))
}

/// The canonical name of a legacy label, as the preview maps it.
fn renamed(name: &str, profile: &Profile) -> String {
    profile.name(catalog::alias(name)).to_owned()
}

/// Labels of `repo`: name -> (id, colour).
async fn labels(forge: &GiteaAdapter, repo: &Repo) -> BTreeMap<String, Vec<(u64, String)>> {
    let mut out: BTreeMap<String, Vec<(u64, String)>> = BTreeMap::new();
    for l in forge.repo_labels(repo).await.unwrap() {
        out.entry(l.spec.name)
            .or_default()
            .push((l.id, l.spec.color));
    }
    out
}

fn show(title: &str, labels: &BTreeMap<String, Vec<(u64, String)>>) {
    eprintln!("--- {title} ({} names)", labels.len());
    for (name, held) in labels {
        let ids: Vec<String> = held.iter().map(|(id, c)| format!("{id}#{c}")).collect();
        eprintln!("  {name}  [{}]", ids.join(", "));
    }
}

/// What the assistant's apply does: the `migrate_labels` command (rename, then create what is
/// missing), then `setup_create_labels` (create what is still missing). Returns the renames the
/// forge refused (`exists` is no failure: that legacy name stays beside its catalog label), the
/// legacy names left in place, and how many labels the two creation passes made.
async fn apply(
    forge: &GiteaAdapter,
    repo: &Repo,
    profile: &Profile,
) -> (Vec<String>, Vec<String>, u32) {
    let done = activation::migrate_labels(forge, repo, profile, true)
        .await
        .unwrap();
    for r in &done {
        eprintln!("  rename {} -> {}: {:?}", r.existing, r.catalog, r.error);
    }
    let errors = done
        .iter()
        .filter(|r| r.error.as_deref().is_some_and(|e| e != activation::EXISTS))
        .map(|r| format!("{}: {:?}", r.existing, r.error))
        .collect();
    let kept = done
        .iter()
        .filter(|r| r.error.is_some())
        .map(|r| r.existing.clone())
        .collect();
    let mut created = 0;
    for _pass in 0..2 {
        let held: Vec<String> = forge
            .repo_labels(repo)
            .await
            .unwrap()
            .into_iter()
            .map(|l| l.spec.name)
            .collect();
        let missing = activation_preview(&held, profile).to_create;
        for spec in profile
            .catalog()
            .into_iter()
            .filter(|s| missing.contains(&s.name))
        {
            forge.put_repo_label(repo, None, &spec).await.unwrap();
            created += 1;
        }
    }
    (errors, kept, created)
}

/// Every catalog label exactly once, every name once, no legacy name left but those in `kept`.
fn assert_catalog_once(
    after: &BTreeMap<String, Vec<(u64, String)>>,
    profile: &Profile,
    kept: &[String],
) {
    for spec in profile.catalog() {
        let held = after.get(&spec.name).map_or(0, Vec::len);
        assert_eq!(held, 1, "catalog label {} held {held} times", spec.name);
    }
    for (name, held) in after {
        assert_eq!(held.len(), 1, "label {name} exists {} times", held.len());
        assert!(
            renamed(name, profile) == *name || kept.contains(name),
            "legacy label {name} was not renamed"
        );
    }
}

async fn check_legacy(forge: &GiteaAdapter, repo: &Repo, profile: &Profile) {
    for (name, color, description) in LEGACY {
        let spec = LabelSpec {
            name: name.into(),
            color: color.into(),
            description: description.into(),
        };
        forge.put_repo_label(repo, None, &spec).await.unwrap();
    }
    let mut numbers = Vec::new();
    for (i, set) in ISSUES.iter().enumerate() {
        let issue = forge
            .create_issue(
                repo,
                &NewIssue {
                    title: format!("legacy issue {i}"),
                    body: String::new(),
                    labels: set.iter().map(|s| (*s).to_owned()).collect(),
                    assignees: Vec::new(),
                },
            )
            .await
            .unwrap();
        numbers.push(issue.number);
    }
    let before = labels(forge, repo).await;
    show("legacy repo before", &before);
    for &n in &numbers {
        let issue = forge.get_issue(repo, n, IssueKind::Issue).await.unwrap();
        eprintln!("  issue #{n} before: {:?}", issue.labels);
    }
    let held: Vec<String> = before.keys().cloned().collect();
    let preview = activation_preview(&held, profile);
    for m in &preview.mapped {
        eprintln!(
            "  preview {} -> {} (rename: {})",
            m.existing, m.catalog, m.rename
        );
    }
    eprintln!("  preview create: {:?}", preview.to_create);
    eprintln!("  preview untouched: {:?}", preview.untouched);

    let (errors, kept, created) = apply(forge, repo, profile).await;
    eprintln!("  first apply: rename errors {errors:?}, kept {kept:?}, created {created}");
    let after = labels(forge, repo).await;
    show("legacy repo after", &after);
    assert!(errors.is_empty(), "renames failed: {errors:?}");
    // `an:mensch` and `ready-for-human` both mean `needs-human`: one becomes it, one stays.
    assert_eq!(kept, ["ready-for-human"]);
    assert_catalog_once(&after, profile, &kept);
    let renamed = |name: &str, profile: &Profile| {
        if kept.iter().any(|k| k == name) {
            name.to_owned()
        } else {
            renamed(name, profile)
        }
    };
    // Untouched labels stay, renamed ones keep their id and colour.
    for (name, held) in &before {
        let target = renamed(name, profile);
        let now = after.get(&target).expect("label lost");
        if held[0].0 == now[0].0 {
            assert_eq!(held[0].1, now[0].1, "{name} changed colour");
        }
    }
    for (&n, set) in numbers.iter().zip(ISSUES) {
        let issue = forge.get_issue(repo, n, IssueKind::Issue).await.unwrap();
        eprintln!("  issue #{n} after: {:?}", issue.labels);
        let mut want: Vec<String> = set.iter().map(|s| renamed(s, profile)).collect();
        want.sort();
        want.dedup();
        let mut got = issue.labels.clone();
        got.sort();
        assert_eq!(got, want, "issue #{n} labels");
    }

    let (errors, kept_again, created) = apply(forge, repo, profile).await;
    let again = labels(forge, repo).await;
    eprintln!("  second apply: rename errors {errors:?}, kept {kept_again:?}, created {created}");
    assert!(errors.is_empty() && created == 0, "second apply wrote");
    assert_eq!(kept_again, kept);
    assert_eq!(again, after, "second apply changed labels");
}

async fn check_empty(forge: &GiteaAdapter, repo: &Repo, profile: &Profile) {
    let before = labels(forge, repo).await;
    show("empty repo before", &before);
    let held: Vec<String> = before.keys().cloned().collect();
    let preview = activation_preview(&held, profile);
    eprintln!(
        "  preview: mapped {}, create {}, untouched {}",
        preview.mapped.len(),
        preview.to_create.len(),
        preview.untouched.len()
    );
    assert_eq!(preview.to_create.len(), profile.catalog().len());
    let (errors, kept, created) = apply(forge, repo, profile).await;
    let after = labels(forge, repo).await;
    show("empty repo after", &after);
    eprintln!("  first apply: rename errors {errors:?}, created {created}");
    assert!(errors.is_empty() && kept.is_empty());
    assert_eq!(created as usize, profile.catalog().len());
    assert_catalog_once(&after, profile, &kept);
    assert_eq!(after.len(), profile.catalog().len());
    for spec in profile.catalog() {
        assert_eq!(after[&spec.name][0].1, spec.color, "{} colour", spec.name);
    }
    let (errors, kept, created) = apply(forge, repo, profile).await;
    eprintln!("  second apply: rename errors {errors:?}, created {created}");
    assert!(
        errors.is_empty() && kept.is_empty() && created == 0,
        "second apply wrote"
    );
    assert_eq!(
        labels(forge, repo).await,
        after,
        "second apply changed labels"
    );
}

async fn delete_repo(url: &str, token: &str, repo: &Repo) {
    let status = reqwest::Client::new()
        .delete(format!(
            "{}/api/v1/repos/{}",
            url.trim_end_matches('/'),
            repo.full_name
        ))
        .header("Authorization", format!("token {token}"))
        .send()
        .await
        .map(|r| r.status().as_u16());
    eprintln!("deleted {}: {status:?}", repo.full_name);
}

#[tokio::test]
#[ignore = "needs a real Forgejo: GITOODO_E2E_FORGEJO_URL / GITOODO_E2E_FORGEJO_TOKEN"]
async fn label_step_against_real_forgejo() {
    let Some((url, token)) = env() else {
        eprintln!(
            "e2e_labels skipped: GITOODO_E2E_FORGEJO_URL / GITOODO_E2E_FORGEJO_TOKEN not set"
        );
        return;
    };
    let forge = GiteaAdapter::new(&url, &token).unwrap();
    let profile = Profile::default();
    let run = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs();
    let mut repos = Vec::new();
    for kind in ["legacy", "empty"] {
        let repo = forge
            .create_repo(&NewRepo {
                owner: None,
                name: format!("gitoodo-labels-{kind}-{run}"),
                private: true,
                default_branch: "main".into(),
                init: true,
            })
            .await
            .expect("create throwaway repo");
        eprintln!("created {}", repo.full_name);
        repos.push(repo);
    }
    let outcome = tokio::spawn({
        let (forge, legacy, empty, profile) = (
            forge.clone(),
            repos[0].clone(),
            repos[1].clone(),
            profile.clone(),
        );
        async move {
            check_legacy(&forge, &legacy, &profile).await;
            check_empty(&forge, &empty, &profile).await;
        }
    })
    .await;
    for repo in &repos {
        delete_repo(&url, &token, repo).await;
    }
    if let Err(e) = outcome {
        std::panic::resume_unwind(e.into_panic());
    }
}
