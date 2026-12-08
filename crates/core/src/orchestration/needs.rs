//! The ways out of what only a person can end, offered on "Asked of me": an issue the autopilot
//! gave up on (`stalled`), and a ready issue that waits for a machine Gitoodo does not have (an
//! unknown `host:` name, a system no machine runs, a machine whose agent login expired). Each way
//! out is a label change on the issue, read fresh from the forge first, so a change someone made
//! meanwhile is not undone; the classifier sees it at its next poll and the item is gone.

use super::catalog::{self, STALLED};
use super::config::Profile;
use super::recovery::restore_change;
use crate::answer::{AnswerError, find_repo};
use crate::forge::ForgeAdapter;
use crate::forge::maintenance::LabelSpec;
use crate::labels::LabelChange;
use crate::model::{IssueKind, Repo};
use crate::sync::SnapshotError;
use serde::{Deserialize, Serialize};

const HOST: &str = "host:";
const OS: &str = "os:";
/// Held on purpose: the queue leaves the issue alone until someone takes the label off.
const HELD: &str = "extern";
/// The colour of `host:` labels in the catalog.
const HOST_COLOR: &str = "bfd4f2";

/// One way out, as the app offers it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Action {
    /// A stalled issue goes back into the queue: `stalled` goes, `ready` comes.
    Retry,
    /// The issue leaves the queue for now: its status goes and `extern` (held) comes.
    PutBack,
    /// The issue may run on every machine that fits: its `host:` labels go.
    AnyHost,
    /// The issue runs on the machine `name`: `host:<name>` replaces its `host:` labels.
    UseHost { name: String },
    /// The issue may run on any machine: its `host:` and `os:` labels go.
    AnyMachine,
    /// The issue may run without the commands it was said to need: its `tool:` labels go
    /// (`machine_tools`).
    AnyTool,
    /// The issue runs on the machine `name` although a command it names counts as missing there:
    /// `host:<name>` replaces its `host:` labels and its `tool:` labels go.
    RunOn { name: String },
    /// One machine label goes: a `host:`, `os:` or `tool:` label the issue carries. Any other
    /// label is refused (nothing to do), so this never touches the issue's status.
    RemoveLabel { label: String },
    /// The issue needs the commands `tools` (a worker's `gitoodo worker needs`): a `tool:<name>`
    /// label for each it does not have yet. Set by the dispatcher, never offered in the app.
    NeedTools { tools: Vec<String> },
}

fn is_prefixed(label: &str, prefix: &str) -> bool {
    label
        .get(..prefix.len())
        .is_some_and(|p| p.eq_ignore_ascii_case(prefix))
}

fn with_prefix(labels: &[String], prefix: &str) -> Vec<String> {
    labels
        .iter()
        .filter(|l| is_prefixed(l, prefix))
        .cloned()
        .collect()
}

/// The label change of `action` on an issue with `labels`, or `None` when there is nothing to do
/// (someone already moved the issue on).
#[must_use]
pub fn change(labels: &[String], profile: &Profile, action: &Action) -> Option<LabelChange> {
    let change = match action {
        Action::Retry => return restore_change(labels, profile),
        Action::PutBack => {
            let mut remove: Vec<String> = labels
                .iter()
                .filter(|l| {
                    let canonical = profile.canonical(l);
                    canonical == STALLED || catalog::is_status(canonical)
                })
                .cloned()
                .collect();
            let held = labels.iter().any(|l| profile.canonical(l) == HELD);
            let add = if held {
                Vec::new()
            } else {
                vec![profile.name(HELD).to_owned()]
            };
            remove.retain(|l| profile.canonical(l) != HELD);
            LabelChange { add, remove }
        }
        Action::AnyHost => LabelChange {
            add: Vec::new(),
            remove: with_prefix(labels, HOST),
        },
        Action::UseHost { name } => {
            let name = name.trim();
            if name.is_empty() {
                return None;
            }
            let wanted = format!("{HOST}{name}");
            let has = labels.iter().any(|l| l.eq_ignore_ascii_case(&wanted));
            LabelChange {
                add: if has {
                    Vec::new()
                } else {
                    vec![wanted.clone()]
                },
                remove: with_prefix(labels, HOST)
                    .into_iter()
                    .filter(|l| !l.eq_ignore_ascii_case(&wanted))
                    .collect(),
            }
        }
        Action::AnyMachine => {
            let mut remove = with_prefix(labels, HOST);
            remove.extend(with_prefix(labels, OS));
            LabelChange {
                add: Vec::new(),
                remove,
            }
        }
        Action::AnyTool => LabelChange {
            add: Vec::new(),
            remove: with_prefix(labels, crate::machine_tools::LABEL_PREFIX),
        },
        Action::RunOn { name } => {
            let mut done = change(labels, profile, &Action::UseHost { name: name.clone() })
                .unwrap_or_default();
            if name.trim().is_empty() {
                return None;
            }
            done.remove
                .extend(with_prefix(labels, crate::machine_tools::LABEL_PREFIX));
            done
        }
        Action::RemoveLabel { label } => {
            let machine = [HOST, OS, crate::machine_tools::LABEL_PREFIX]
                .iter()
                .any(|prefix| is_prefixed(label, prefix));
            LabelChange {
                add: Vec::new(),
                remove: labels
                    .iter()
                    .filter(|l| machine && l.eq_ignore_ascii_case(label))
                    .cloned()
                    .collect(),
            }
        }
        Action::NeedTools { tools } => {
            let has = crate::machine_tools::from_labels(labels);
            let mut add: Vec<String> = Vec::new();
            for tool in tools {
                let tool = tool.trim().to_ascii_lowercase();
                let label = crate::machine_tools::label(&tool);
                if crate::machine_tools::valid_name(&tool)
                    && !has.contains(&tool)
                    && !add.contains(&label)
                {
                    add.push(label);
                }
            }
            LabelChange {
                add,
                remove: Vec::new(),
            }
        }
    };
    (!change.is_empty()).then_some(change)
}

/// The spec of a label `change` adds, so a repository that never had it gets it first.
fn spec_of(name: &str, profile: &Profile) -> LabelSpec {
    profile
        .catalog()
        .into_iter()
        .find(|l| l.name.eq_ignore_ascii_case(name))
        .unwrap_or_else(|| LabelSpec {
            name: name.to_owned(),
            color: HOST_COLOR.to_owned(),
            description: String::new(),
        })
}

/// Creates the labels of `add` the repository does not have yet. A forge that cannot list labels
/// gets the plain add; it reports a missing label itself.
async fn ensure_labels(
    adapter: &dyn ForgeAdapter,
    repo: &Repo,
    add: &[String],
    profile: &Profile,
) -> Result<(), crate::forge::ForgeError> {
    if add.is_empty() {
        return Ok(());
    }
    let Ok(held) = adapter.repo_labels(repo).await else {
        return Ok(());
    };
    for name in add {
        if held.iter().any(|l| l.spec.name.eq_ignore_ascii_case(name)) {
            continue;
        }
        adapter
            .put_repo_label(repo, None, &spec_of(name, profile))
            .await?;
    }
    Ok(())
}

/// Reads `full_name#number` fresh and applies `action` to it. `None` when the issue is closed or
/// there was nothing to change.
///
/// # Errors
/// [`AnswerError`] with the snapshot's categories when the forge refuses a read or a write.
pub async fn apply(
    adapter: &dyn ForgeAdapter,
    profile: &Profile,
    full_name: &str,
    number: u64,
    action: &Action,
) -> Result<Option<LabelChange>, AnswerError> {
    let repo = find_repo(adapter, full_name).await?;
    let result = async {
        let issue = adapter.get_issue(&repo, number, IssueKind::Issue).await?;
        if !issue.open {
            return Ok(None);
        }
        let Some(change) = change(&issue.labels, profile, action) else {
            return Ok(None);
        };
        ensure_labels(adapter, &repo, &change.add, profile).await?;
        // Add first: a failure afterwards leaves the issue with both, never with neither.
        if !change.add.is_empty() {
            adapter
                .add_labels(&repo, number, IssueKind::Issue, &change.add)
                .await?;
        }
        for label in &change.remove {
            adapter
                .remove_label(&repo, number, IssueKind::Issue, label)
                .await?;
        }
        Ok(Some(change))
    }
    .await;
    match result {
        Ok(done) => Ok(done),
        Err(err) => Err(SnapshotError::from_forge(err, adapter).await.into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn labels(names: &[&str]) -> Vec<String> {
        names.iter().map(|s| (*s).to_owned()).collect()
    }

    fn of(names: &[&str], action: &Action) -> Option<LabelChange> {
        change(&labels(names), &Profile::default(), action)
    }

    #[test]
    fn try_again_puts_a_stalled_issue_back_into_the_queue() {
        let done = of(&["stalled", "kind/bug"], &Action::Retry).unwrap();
        assert_eq!(done.add, ["ready"]);
        assert_eq!(done.remove, ["stalled"]);
        assert_eq!(of(&["ready"], &Action::Retry), None);
    }

    #[test]
    fn putting_back_holds_the_issue_without_a_status() {
        let done = of(&["stalled", "kind/bug"], &Action::PutBack).unwrap();
        assert_eq!(done.add, ["extern"]);
        assert_eq!(done.remove, ["stalled"]);
        let done = of(&["ready", "host:gone"], &Action::PutBack).unwrap();
        assert_eq!(done.add, ["extern"]);
        assert_eq!(done.remove, ["ready"]);
        assert_eq!(of(&["extern"], &Action::PutBack), None);
    }

    #[test]
    fn host_changes_touch_only_the_machine_labels() {
        let done = of(&["ready", "host:gone", "os:linux"], &Action::AnyHost).unwrap();
        assert!(done.add.is_empty());
        assert_eq!(done.remove, ["host:gone"]);
        assert_eq!(of(&["ready", "os:linux"], &Action::AnyHost), None);

        let use_studio = Action::UseHost {
            name: "studio".into(),
        };
        let done = of(&["ready", "host:gone"], &use_studio).unwrap();
        assert_eq!(done.add, ["host:studio"]);
        assert_eq!(done.remove, ["host:gone"]);
        assert_eq!(of(&["host:Studio"], &use_studio), None);
        let blank = Action::UseHost { name: " ".into() };
        assert_eq!(of(&["host:gone"], &blank), None);

        let done = of(&["ready", "host:win", "os:windows"], &Action::AnyMachine).unwrap();
        assert_eq!(done.remove, ["host:win", "os:windows"]);
    }

    #[test]
    fn tool_changes_touch_only_the_command_labels() {
        let done = of(
            &["ready", "tool:labctl", "host:mac"],
            &Action::NeedTools {
                tools: labels(&["labctl", "GH", "a/b", "gh"]),
            },
        )
        .unwrap();
        assert_eq!(done.add, ["tool:gh"]);
        assert!(done.remove.is_empty());
        let none = Action::NeedTools {
            tools: labels(&["labctl"]),
        };
        assert_eq!(of(&["tool:labctl"], &none), None);
        let done = of(&["ready", "Tool:labctl", "host:mac"], &Action::AnyTool).unwrap();
        assert_eq!(done.remove, ["Tool:labctl"]);
        assert_eq!(of(&["ready"], &Action::AnyTool), None);
        let action: Action = serde_json::from_str(r#"{"kind":"any_tool"}"#).unwrap();
        assert_eq!(action, Action::AnyTool);
    }

    /// "Run on studio" for a command wait: the machine is named and the command labels go, so
    /// the issue really goes there; one label goes by itself, and only a machine label.
    #[test]
    fn running_on_a_machine_and_removing_one_label() {
        let run_on = Action::RunOn {
            name: "studio".into(),
        };
        let done = of(&["ready", "host:gone", "tool:pod", "tool:flutter"], &run_on).unwrap();
        assert_eq!(done.add, ["host:studio"]);
        assert_eq!(done.remove, ["host:gone", "tool:pod", "tool:flutter"]);
        let done = of(&["ready", "host:studio", "tool:pod"], &run_on).unwrap();
        assert!(done.add.is_empty());
        assert_eq!(done.remove, ["tool:pod"]);
        assert_eq!(of(&["host:studio"], &run_on), None);
        assert_eq!(of(&["tool:pod"], &Action::RunOn { name: " ".into() }), None);

        let pod = Action::RemoveLabel {
            label: "tool:pod".into(),
        };
        let done = of(&["ready", "Tool:Pod", "tool:flutter"], &pod).unwrap();
        assert_eq!(done.remove, ["Tool:Pod"]);
        assert_eq!(of(&["ready", "tool:flutter"], &pod), None);
        let status = Action::RemoveLabel {
            label: "ready".into(),
        };
        assert_eq!(of(&["ready"], &status), None);
        let action: Action =
            serde_json::from_str(r#"{"kind":"remove_label","label":"os:linux"}"#).unwrap();
        assert_eq!(
            of(&["ready", "os:linux", "host:a"], &action)
                .unwrap()
                .remove,
            ["os:linux"]
        );
    }

    #[test]
    fn the_actions_read_as_the_app_sends_them() {
        let action: Action =
            serde_json::from_str(r#"{"kind":"use_host","name":"studio"}"#).unwrap();
        assert_eq!(
            action,
            Action::UseHost {
                name: "studio".into()
            }
        );
        let action: Action = serde_json::from_str(r#"{"kind":"put_back"}"#).unwrap();
        assert_eq!(action, Action::PutBack);
    }

    #[test]
    fn a_new_host_label_gets_the_host_colour() {
        let spec = spec_of("host:studio", &Profile::default());
        assert_eq!(spec.color, HOST_COLOR);
        let spec = spec_of("extern", &Profile::default());
        assert_eq!(spec.name, "extern");
        assert_ne!(spec.description, "");
    }
}
