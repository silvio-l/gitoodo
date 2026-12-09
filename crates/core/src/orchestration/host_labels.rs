//! `host:` labels that name no host (#750). Issues adopted from an older setup often carry
//! `host:<name>` labels for machines Gitoodo does not know; such an issue waits. The scan
//! lists those labels with their issue counts for Settings › Hosts, which offers to set the host
//! up, to treat the name as this machine (an alias) or to remove the label from the issues.
//! [`remove`] is called only after the user confirmed the count; a label left alone goes by
//! itself after an hour of waiting ([`super::label_relief`], #2520).

use super::config::Config;
use super::dispatch::host::platform_of;
use super::read_model::ReadModel;
use crate::forge::{ForgeAdapter, ForgeError};
use crate::model::{IssueKind, Repo};
use serde::Serialize;
use std::collections::BTreeMap;

const PREFIX: &str = "host:";

/// One `host:` label (exact name as on the forge) that matches no host, with its open issues.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct UnknownHostLabel {
    /// The label as on the forge, e.g. `host:studio2`.
    pub label: String,
    /// The host name it asks for, e.g. `studio2`.
    pub host: String,
    /// Open issues carrying it in the enabled repositories.
    pub count: usize,
    /// Repositories (`owner/name`) with such issues.
    pub repos: Vec<String>,
}

/// One issue with an unknown `host:` label.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LabelledIssue {
    pub account_id: String,
    pub repo: String,
    pub number: u64,
}

/// Open issues of the enabled repositories (those Gitoodo writes to, paused or active) with a
/// `host:` label that names neither this machine nor a satellite nor a platform, by exact label
/// name.
fn unknown(model: &ReadModel, config: &Config) -> BTreeMap<String, Vec<LabelledIssue>> {
    let mut found: BTreeMap<String, Vec<LabelledIssue>> = BTreeMap::new();
    for repo in model.repos.iter().filter(|r| r.state.writes()) {
        for issue in &repo.issues {
            for label in &issue.labels {
                let Some(host) = label.strip_prefix(PREFIX) else {
                    continue;
                };
                // A platform alias (`host:mac`) is no unknown name: it waits for a machine with
                // that system, never for this one to be renamed.
                if host.trim().is_empty()
                    || config.knows_host(host)
                    || platform_of(host, &config.platform_aliases).is_some()
                {
                    continue;
                }
                found.entry(label.clone()).or_default().push(LabelledIssue {
                    account_id: repo.account_id.clone(),
                    repo: repo.full_name.clone(),
                    number: issue.number,
                });
            }
        }
    }
    found
}

/// The unknown `host:` labels, most used first.
#[must_use]
pub fn scan(model: &ReadModel, config: &Config) -> Vec<UnknownHostLabel> {
    let mut out: Vec<_> = unknown(model, config)
        .into_iter()
        .map(|(label, issues)| {
            let mut repos: Vec<_> = issues.iter().map(|i| i.repo.clone()).collect();
            repos.dedup();
            repos.sort();
            repos.dedup();
            UnknownHostLabel {
                host: label[PREFIX.len()..].to_owned(),
                count: issues.len(),
                repos,
                label,
            }
        })
        .collect();
    out.sort_by(|a, b| b.count.cmp(&a.count).then_with(|| a.label.cmp(&b.label)));
    out
}

/// The issues that carry `label`, if it is still an unknown `host:` label (a label that names a
/// host by now is never removed).
#[must_use]
pub fn issues_with(model: &ReadModel, config: &Config, label: &str) -> Vec<LabelledIssue> {
    unknown(model, config).remove(label).unwrap_or_default()
}

/// Outcome of removing a label from its issues.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct Removal {
    pub removed: usize,
    /// Issues whose removal failed, as `owner/name#n`, with the error category.
    pub failed: Vec<(String, String)>,
}

/// Removes `label` from each issue with the forge's own label call, one repository lookup per
/// repository. `forge_of` gives the adapter of an account (`None`: unknown account).
pub async fn remove<'a, F>(issues: &[LabelledIssue], label: &str, forge_of: F) -> Removal
where
    F: Fn(&str) -> Option<&'a dyn ForgeAdapter>,
{
    let mut out = Removal::default();
    let mut repos: BTreeMap<(String, String), Result<Repo, &'static str>> = BTreeMap::new();
    for issue in issues {
        let name = format!("{}#{}", issue.repo, issue.number);
        let Some(forge) = forge_of(&issue.account_id) else {
            out.failed.push((name, "unknown_account".into()));
            continue;
        };
        let key = (issue.account_id.clone(), issue.repo.clone());
        if !repos.contains_key(&key) {
            let found = match forge.list_repos().await {
                Ok(all) => all
                    .into_iter()
                    .find(|r| r.full_name == issue.repo)
                    .ok_or("not_found"),
                Err(err) => Err(err.category()),
            };
            repos.insert(key.clone(), found);
        }
        let repo = match &repos[&key] {
            Ok(repo) => repo.clone(),
            Err(category) => {
                out.failed.push((name, (*category).to_owned()));
                continue;
            }
        };
        match forge
            .remove_label(&repo, issue.number, IssueKind::Issue, label)
            .await
        {
            Ok(()) => out.removed += 1,
            Err(err) => out
                .failed
                .push((name, ForgeError::category(&err).to_owned())),
        }
    }
    out
}

/// A former name of a worker machine (#2549) that open issues still carry as `host:` label.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct AliasLabel {
    /// The label as on the forge, e.g. `host:alt`.
    pub label: String,
    /// The former name, e.g. `alt`.
    pub alias: String,
    /// The machine's name now.
    pub host: String,
    /// Open issues carrying it in the enabled repositories.
    pub count: usize,
    /// Repositories (`owner/name`) with such issues.
    pub repos: Vec<String>,
}

/// Open issues of the enabled repositories with a `host:` label that names a worker machine by a
/// former name: label → (former name, machine, issues).
fn aliased(
    model: &ReadModel,
    config: &Config,
) -> BTreeMap<String, (String, String, Vec<LabelledIssue>)> {
    let mut found: BTreeMap<String, (String, String, Vec<LabelledIssue>)> = BTreeMap::new();
    for repo in model.repos.iter().filter(|r| r.state.writes()) {
        for issue in &repo.issues {
            for label in &issue.labels {
                let Some(value) = label.strip_prefix(PREFIX) else {
                    continue;
                };
                let value = value.trim();
                let Some(host) = config.satellite_named(value) else {
                    continue;
                };
                if host.eq_ignore_ascii_case(value) {
                    continue;
                }
                found
                    .entry(label.clone())
                    .or_insert_with(|| (value.to_ascii_lowercase(), host.to_owned(), Vec::new()))
                    .2
                    .push(LabelledIssue {
                        account_id: repo.account_id.clone(),
                        repo: repo.full_name.clone(),
                        number: issue.number,
                    });
            }
        }
    }
    found
}

/// The former names open issues still use, most used first.
#[must_use]
pub fn alias_labels(model: &ReadModel, config: &Config) -> Vec<AliasLabel> {
    let mut out: Vec<_> = aliased(model, config)
        .into_iter()
        .map(|(label, (alias, host, issues))| {
            let mut repos: Vec<_> = issues.iter().map(|i| i.repo.clone()).collect();
            repos.sort();
            repos.dedup();
            AliasLabel {
                label,
                alias,
                host,
                count: issues.len(),
                repos,
            }
        })
        .collect();
    out.sort_by(|a, b| b.count.cmp(&a.count).then_with(|| a.label.cmp(&b.label)));
    out
}

/// The issues that carry `label` and the machine it names by a former name, if it still does.
#[must_use]
pub fn alias_issues(
    model: &ReadModel,
    config: &Config,
    label: &str,
) -> Option<(String, Vec<LabelledIssue>)> {
    aliased(model, config)
        .remove(label)
        .map(|(_, host, issues)| (host, issues))
}

/// Whether an open issue of the enabled repositories carries `host:<alias>` (case ignored), or a
/// worker still runs under that name (an active lease taken before the rename). Before the first
/// poll nothing is known, so every alias counts as used then.
#[must_use]
pub fn alias_in_use(model: &ReadModel, alias: &str) -> bool {
    model.polled_at.is_none()
        || model
            .repos
            .iter()
            .flat_map(|r| &r.issues)
            .filter_map(|i| i.lease.as_ref())
            .any(|l| l.active && l.host.trim().eq_ignore_ascii_case(alias))
        || model
            .repos
            .iter()
            .filter(|r| r.state.writes())
            .flat_map(|r| &r.issues)
            .flat_map(|i| &i.labels)
            .filter_map(|l| l.strip_prefix(PREFIX))
            .any(|v| v.trim().eq_ignore_ascii_case(alias))
}

/// Moves each issue from `from` to `to` (#2551): the new label is created in a repository that
/// lacks it (with the old one's colour and description), added, and then the old one removed.
/// An issue whose new label could not be set keeps the old one, so it never loses its machine.
pub async fn relabel<'a, F>(issues: &[LabelledIssue], from: &str, to: &str, forge_of: F) -> Removal
where
    F: Fn(&str) -> Option<&'a dyn ForgeAdapter>,
{
    let mut out = Removal::default();
    let mut repos: BTreeMap<(String, String), Result<Repo, &'static str>> = BTreeMap::new();
    for issue in issues {
        let name = format!("{}#{}", issue.repo, issue.number);
        let Some(forge) = forge_of(&issue.account_id) else {
            out.failed.push((name, "unknown_account".into()));
            continue;
        };
        let key = (issue.account_id.clone(), issue.repo.clone());
        if !repos.contains_key(&key) {
            let found = match forge.list_repos().await {
                Ok(all) => match all.into_iter().find(|r| r.full_name == issue.repo) {
                    Some(repo) => ensure_label(forge, &repo, from, to).await.map(|()| repo),
                    None => Err("not_found"),
                },
                Err(err) => Err(err.category()),
            };
            repos.insert(key.clone(), found);
        }
        let repo = match &repos[&key] {
            Ok(repo) => repo.clone(),
            Err(category) => {
                out.failed.push((name, (*category).to_owned()));
                continue;
            }
        };
        let moved = match forge
            .add_labels(&repo, issue.number, IssueKind::Issue, &[to.to_owned()])
            .await
        {
            Ok(()) => {
                forge
                    .remove_label(&repo, issue.number, IssueKind::Issue, from)
                    .await
            }
            Err(err) => Err(err),
        };
        match moved {
            Ok(()) => out.removed += 1,
            Err(err) => out
                .failed
                .push((name, ForgeError::category(&err).to_owned())),
        }
    }
    out
}

/// Creates `to` in `repo` when it lacks it, like `from` there.
async fn ensure_label(
    forge: &dyn ForgeAdapter,
    repo: &Repo,
    from: &str,
    to: &str,
) -> Result<(), &'static str> {
    let labels = forge.repo_labels(repo).await.map_err(|e| e.category())?;
    if labels.iter().any(|l| l.spec.name.eq_ignore_ascii_case(to)) {
        return Ok(());
    }
    let like = labels.iter().find(|l| l.spec.name == from);
    let spec = crate::forge::maintenance::LabelSpec {
        name: to.to_owned(),
        color: like.map_or_else(|| "ededed".to_owned(), |l| l.spec.color.clone()),
        description: like.map(|l| l.spec.description.clone()).unwrap_or_default(),
    };
    forge
        .put_repo_label(repo, None, &spec)
        .await
        .map_err(|e| e.category())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Comment, Issue, IssueQuery, User};
    use crate::orchestration::config::{HostConfig, RepoState};
    use crate::orchestration::read_model::{IssueModel, Readiness, RepoModel};
    use async_trait::async_trait;
    use std::sync::Mutex;

    fn issue(number: u64, labels: &[&str]) -> IssueModel {
        IssueModel {
            number,
            title: String::new(),
            html_url: String::new(),
            labels: labels.iter().map(|l| (*l).to_owned()).collect(),
            readiness: Readiness::Ready,
            dependencies: vec![],
            cycle: false,
            cycle_parts: Vec::new(),
            score: 0,
            milestone: None,
            boosted: false,
            reason: None,
            author: None,
            lease: None,
            host_wait: None,
            desktop_wait: None,
            overlap_wait: None,
            resource_wait: None,
            stall: None,
            resolver: None,
            passing: false,
            resolved_by: None,
            triage_waiting: None,
            desktop_moved: None,
            emergency_stop: None,
            pull: None,
            ready: None,
            release: None,
            next_release: false,
            release_title: None,
            created_at: None,
            outside_focus: false,
        }
    }

    fn repo(name: &str, state: RepoState, issues: Vec<IssueModel>) -> RepoModel {
        RepoModel {
            account_id: "acc".into(),
            full_name: name.into(),
            state,
            issues,
            release: Default::default(),
            findings: vec![],
            poll_error: None,
            poll_problem: None,
            polled_at: None,
        }
    }

    fn model() -> ReadModel {
        ReadModel {
            release_only: Vec::new(),
            polled_at: None,
            repos: vec![
                repo(
                    "o/a",
                    RepoState::Active,
                    vec![
                        issue(1, &["ready", "host:lab"]),
                        issue(2, &["host:lab", "os:linux"]),
                        issue(3, &["host:mac"]),
                        issue(4, &["host:Studio"]),
                        issue(5, &["host:local", "host:win"]),
                        issue(6, &["host:ubuntu", "host:Darwin"]),
                    ],
                ),
                repo("o/b", RepoState::Paused, vec![issue(7, &["host:lab"])]),
                repo("o/c", RepoState::Observed, vec![issue(8, &["host:nas"])]),
            ],
        }
    }

    fn config() -> Config {
        let mut config = Config::default();
        config.local_host.name = Some("mac".into());
        config.add_local_alias("studio").unwrap();
        config.hosts.push(HostConfig {
            name: "win".into(),
            ssh: "me@win".into(),
            ..HostConfig::default()
        });
        config
    }

    #[test]
    fn the_scan_counts_labels_that_name_no_host_in_enabled_repos() {
        let found = scan(&model(), &config());
        assert_eq!(
            found,
            [UnknownHostLabel {
                label: "host:lab".into(),
                host: "lab".into(),
                count: 3,
                repos: vec!["o/a".into(), "o/b".into()],
            }],
            "mac, Studio (alias), local and win are known, ubuntu and Darwin are platforms; \
             observed repos are not scanned"
        );
        let mut alone = config();
        alone.hosts.clear();
        alone.local_host.aliases.clear();
        let labels: Vec<_> = scan(&model(), &alone)
            .into_iter()
            .map(|l| (l.label, l.count))
            .collect();
        assert_eq!(
            labels,
            [("host:lab".to_owned(), 3), ("host:Studio".to_owned(), 1)],
            "mac and win are platform aliases without a machine of that name"
        );
        assert_eq!(
            issues_with(&model(), &config(), "host:mac"),
            [],
            "known: never removed"
        );
        assert_eq!(issues_with(&model(), &config(), "host:lab").len(), 3);
        assert_eq!(
            issues_with(&model(), &alone, "host:win"),
            [],
            "platform: never removed"
        );
    }

    #[test]
    fn former_names_in_use_are_listed_with_their_machine() {
        let mut config = config();
        config.hosts.push(HostConfig {
            name: "air".into(),
            ssh: "me@air".into(),
            aliases: vec!["lab".into()],
            ..HostConfig::default()
        });
        assert_eq!(
            alias_labels(&model(), &config),
            [AliasLabel {
                label: "host:lab".into(),
                alias: "lab".into(),
                host: "air".into(),
                count: 3,
                repos: vec!["o/a".into(), "o/b".into()],
            }]
        );
        assert!(scan(&model(), &config).is_empty(), "a former name is known");
        let (host, issues) = alias_issues(&model(), &config, "host:lab").unwrap();
        assert_eq!((host.as_str(), issues.len()), ("air", 3));
        assert!(alias_issues(&model(), &config, "host:win").is_none());
        let mut polled = model();
        assert!(alias_in_use(&polled, "nothing"), "unknown before a poll");
        polled.polled_at = Some(time::OffsetDateTime::UNIX_EPOCH);
        assert!(alias_in_use(&polled, "LAB"));
        assert!(!alias_in_use(&polled, "nas"), "observed repos do not count");
        assert!(!alias_in_use(&polled, "gone"));
        // A worker still running under the former name keeps it until it ends.
        polled.repos[0].issues[0].lease = Some(crate::orchestration::read_model::LeaseHolder {
            worker: "w-1".into(),
            host: "Gone".into(),
            expires_at: time::OffsetDateTime::UNIX_EPOCH,
            active: true,
            origin: None,
            ours: false,
            id: String::new(),
        });
        assert!(alias_in_use(&polled, "gone"), "a running worker uses it");
        polled.repos[0].issues[0].lease.as_mut().unwrap().active = false;
        assert!(
            !alias_in_use(&polled, "gone"),
            "a lease left behind does not"
        );
    }

    #[tokio::test]
    async fn relabelling_creates_the_new_label_and_keeps_the_old_one_when_adding_fails() {
        let fake = Fake {
            fail_add: Some(2),
            ..Fake::default()
        };
        let mut config = config();
        config.hosts.push(HostConfig {
            name: "air".into(),
            ssh: "me@air".into(),
            aliases: vec!["lab".into()],
            ..HostConfig::default()
        });
        let (_, issues) = alias_issues(&model(), &config, "host:lab").unwrap();
        let out = relabel(&issues, "host:lab", "host:air", |account| {
            (account == "acc").then_some(&fake as &dyn ForgeAdapter)
        })
        .await;
        assert_eq!(out.removed, 2);
        assert_eq!(out.failed, [("o/a#2".to_owned(), "not_found".to_owned())]);
        assert_eq!(
            *fake.created.lock().unwrap(),
            [
                ("o/a".to_owned(), "host:air".to_owned(), "123456".to_owned()),
                ("o/b".to_owned(), "host:air".to_owned(), "123456".to_owned())
            ]
        );
        assert_eq!(
            *fake.added.lock().unwrap(),
            [("o/a".to_owned(), 1), ("o/b".to_owned(), 7)]
        );
        assert_eq!(
            *fake.removed.lock().unwrap(),
            [
                ("o/a".to_owned(), 1, "host:lab".to_owned()),
                ("o/b".to_owned(), 7, "host:lab".to_owned())
            ],
            "issue 2 keeps its old label"
        );
    }

    #[derive(Default)]
    struct Fake {
        removed: Mutex<Vec<(String, u64, String)>>,
        added: Mutex<Vec<(String, u64)>>,
        created: Mutex<Vec<(String, String, String)>>,
        fail: Option<u64>,
        fail_add: Option<u64>,
    }

    #[async_trait]
    impl ForgeAdapter for Fake {
        async fn current_user(&self) -> Result<User, ForgeError> {
            Err(ForgeError::NotFound)
        }
        async fn missing_scopes(&self) -> Result<Vec<String>, ForgeError> {
            Ok(vec![])
        }
        async fn list_repos(&self) -> Result<Vec<Repo>, ForgeError> {
            Ok(["o/a", "o/b"]
                .map(|n| Repo {
                    full_name: n.into(),
                    owner: "o".into(),
                    forge_id: 1,
                    html_url: String::new(),
                    size_kb: None,
                })
                .to_vec())
        }
        async fn list_issues(&self, _: &Repo, _: &IssueQuery) -> Result<Vec<Issue>, ForgeError> {
            Ok(vec![])
        }
        async fn get_issue(&self, _: &Repo, _: u64, _: IssueKind) -> Result<Issue, ForgeError> {
            Err(ForgeError::NotFound)
        }
        async fn list_comments(
            &self,
            _: &Repo,
            _: u64,
            _: IssueKind,
        ) -> Result<Vec<Comment>, ForgeError> {
            Ok(vec![])
        }
        async fn post_comment(
            &self,
            _: &Repo,
            _: u64,
            _: IssueKind,
            _: &str,
        ) -> Result<Comment, ForgeError> {
            Err(ForgeError::NotFound)
        }
        async fn close_issue(&self, _: &Repo, _: u64, _: IssueKind) -> Result<(), ForgeError> {
            Err(ForgeError::NotFound)
        }
        async fn label_counts(
            &self,
            _: &Repo,
            _: &[String],
        ) -> Result<Vec<crate::model::LabelCount>, ForgeError> {
            Ok(vec![])
        }
        async fn repo_labels(
            &self,
            _: &Repo,
        ) -> Result<Vec<crate::forge::maintenance::RepoLabel>, ForgeError> {
            Ok(vec![crate::forge::maintenance::RepoLabel {
                id: 1,
                spec: crate::forge::maintenance::LabelSpec {
                    name: "host:lab".into(),
                    color: "123456".into(),
                    description: String::new(),
                },
            }])
        }
        async fn put_repo_label(
            &self,
            repo: &Repo,
            _: Option<&crate::forge::maintenance::RepoLabel>,
            label: &crate::forge::maintenance::LabelSpec,
        ) -> Result<(), ForgeError> {
            self.created.lock().unwrap().push((
                repo.full_name.clone(),
                label.name.clone(),
                label.color.clone(),
            ));
            Ok(())
        }
        async fn add_labels(
            &self,
            repo: &Repo,
            number: u64,
            _: IssueKind,
            _: &[String],
        ) -> Result<(), ForgeError> {
            if self.fail_add == Some(number) {
                return Err(ForgeError::NotFound);
            }
            self.added
                .lock()
                .unwrap()
                .push((repo.full_name.clone(), number));
            Ok(())
        }
        async fn remove_label(
            &self,
            repo: &Repo,
            number: u64,
            _: IssueKind,
            label: &str,
        ) -> Result<(), ForgeError> {
            if self.fail == Some(number) {
                return Err(ForgeError::NotFound);
            }
            self.removed
                .lock()
                .unwrap()
                .push((repo.full_name.clone(), number, label.to_owned()));
            Ok(())
        }
    }

    #[tokio::test]
    async fn removal_uses_the_forge_label_call_per_issue_and_reports_failures() {
        let fake = Fake {
            fail: Some(2),
            ..Fake::default()
        };
        let issues = issues_with(&model(), &config(), "host:lab");
        let out = remove(&issues, "host:lab", |account| {
            (account == "acc").then_some(&fake as &dyn ForgeAdapter)
        })
        .await;
        assert_eq!(out.removed, 2);
        assert_eq!(out.failed, [("o/a#2".to_owned(), "not_found".to_owned())]);
        assert_eq!(
            *fake.removed.lock().unwrap(),
            [
                ("o/a".to_owned(), 1, "host:lab".to_owned()),
                ("o/b".to_owned(), 7, "host:lab".to_owned())
            ]
        );
        let none = remove(&issues, "host:lab", |_| None).await;
        assert_eq!((none.removed, none.failed.len()), (0, 3));
    }
}
