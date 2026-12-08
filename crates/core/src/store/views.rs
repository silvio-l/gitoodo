//! Configurable views: saved filters over the configured accounts.
//!
//! JSON shape of one view (flat, tagged by `type`):
//! `{"id":"..","name":"..","type":"waiting_for_me"|"agent_dashboard", ..type fields..}`.

use crate::model::{AccountId, IssueKind};
use serde::{Deserialize, Serialize};

/// A repo of an account that a view covers.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WatchedRepo {
    pub account_id: AccountId,
    pub full_name: String,
}

/// Which repos a view covers. JSON: `{"mode":"all"}` or `{"mode":"selection","repos":[..]}`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "mode", rename_all = "snake_case")]
pub enum RepoScope {
    #[default]
    All,
    Selection {
        repos: Vec<WatchedRepo>,
    },
}

impl RepoScope {
    /// Whether the repo of the given account is covered.
    #[must_use]
    pub fn covers(&self, account_id: &str, full_name: &str) -> bool {
        match self {
            Self::All => true,
            Self::Selection { repos } => repos
                .iter()
                .any(|r| r.account_id == account_id && r.full_name == full_name),
        }
    }

    /// Selected repos of one account, `None` for "all".
    #[must_use]
    pub fn selected_for(&self, account_id: &str) -> Option<Vec<&str>> {
        match self {
            Self::All => None,
            Self::Selection { repos } => Some(
                repos
                    .iter()
                    .filter(|r| r.account_id == account_id)
                    .map(|r| r.full_name.as_str())
                    .collect(),
            ),
        }
    }
}

const fn yes() -> bool {
    true
}

/// Issues/PRs matching labels, assignee and kind.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct IssueFilterConfig {
    /// Account ids; empty = all accounts.
    pub accounts: Vec<AccountId>,
    pub repos: RepoScope,
    /// Item must carry all of these labels.
    pub labels_include: Vec<String>,
    /// Item must carry none of these labels.
    pub labels_exclude: Vec<String>,
    pub assigned_to_me: bool,
    /// `None` = issues and pull requests.
    pub kind: Option<IssueKind>,
    /// Drop items whose last comment is mine.
    pub hide_if_my_comment_last: bool,
    /// Items of this view feed the tray counter and notifications.
    pub counts_in_tray: bool,
}

impl Default for IssueFilterConfig {
    fn default() -> Self {
        Self {
            accounts: Vec::new(),
            repos: RepoScope::All,
            labels_include: Vec::new(),
            labels_exclude: Vec::new(),
            assigned_to_me: false,
            kind: None,
            hide_if_my_comment_last: yes(),
            counts_in_tray: false,
        }
    }
}

/// Repo x label counts.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct DashboardConfig {
    pub accounts: Vec<AccountId>,
    pub repos: RepoScope,
    /// Status labels counted per repo.
    pub labels: Vec<String>,
}

impl Default for DashboardConfig {
    fn default() -> Self {
        Self {
            accounts: Vec::new(),
            repos: RepoScope::Selection { repos: Vec::new() },
            labels: [
                "ready",
                "in-progress",
                "in-review",
                "blocked",
                "needs-human",
            ]
            .map(String::from)
            .to_vec(),
        }
    }
}

/// Type-specific part of a view.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ViewType {
    WaitingForMe(IssueFilterConfig),
    AgentDashboard(DashboardConfig),
}

/// One configured view.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ViewConfig {
    pub id: String,
    pub name: String,
    #[serde(flatten)]
    pub config: ViewType,
}

/// Id of the default view.
pub const WAITING_FOR_ME_ID: &str = "waiting-for-me";

impl ViewConfig {
    /// The default "waiting for me" view.
    #[must_use]
    pub fn waiting_for_me() -> Self {
        Self {
            id: WAITING_FOR_ME_ID.into(),
            name: "Waiting for me".into(),
            config: ViewType::WaitingForMe(IssueFilterConfig {
                labels_include: vec!["needs-human".into()],
                assigned_to_me: true,
                kind: Some(IssueKind::Issue),
                counts_in_tray: true,
                ..IssueFilterConfig::default()
            }),
        }
    }

    /// A new agent dashboard view with defaults.
    #[must_use]
    pub fn agent_dashboard(id: impl Into<String>, name: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            name: name.into(),
            config: ViewType::AgentDashboard(DashboardConfig::default()),
        }
    }
}

/// Views of a fresh configuration: only "waiting for me".
#[must_use]
pub fn default_views() -> Vec<ViewConfig> {
    vec![ViewConfig::waiting_for_me()]
}

/// Why a view list change was refused.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ViewsError {
    #[error("a view with id {0} already exists")]
    DuplicateId(String),
    #[error("no view with id {0}")]
    NotFound(String),
    #[error("position {0} is out of range")]
    OutOfRange(usize),
}

/// Adds a view at the end.
///
/// # Errors
/// [`ViewsError::DuplicateId`] if the id is taken.
pub fn add_view(views: &mut Vec<ViewConfig>, view: ViewConfig) -> Result<(), ViewsError> {
    if views.iter().any(|v| v.id == view.id) {
        return Err(ViewsError::DuplicateId(view.id));
    }
    views.push(view);
    Ok(())
}

/// Removes a view and returns it.
///
/// # Errors
/// [`ViewsError::NotFound`] for an unknown id.
pub fn remove_view(views: &mut Vec<ViewConfig>, id: &str) -> Result<ViewConfig, ViewsError> {
    let index = views
        .iter()
        .position(|v| v.id == id)
        .ok_or_else(|| ViewsError::NotFound(id.into()))?;
    Ok(views.remove(index))
}

/// Moves a view to `new_index` (position after the move).
///
/// # Errors
/// Unknown id or `new_index` beyond the list.
pub fn move_view(
    views: &mut Vec<ViewConfig>,
    id: &str,
    new_index: usize,
) -> Result<(), ViewsError> {
    if new_index >= views.len() {
        return Err(ViewsError::OutOfRange(new_index));
    }
    let index = views
        .iter()
        .position(|v| v.id == id)
        .ok_or_else(|| ViewsError::NotFound(id.into()))?;
    let view = views.remove(index);
    views.insert(new_index, view);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ids(views: &[ViewConfig]) -> Vec<&str> {
        views.iter().map(|v| v.id.as_str()).collect()
    }

    #[test]
    fn default_is_only_waiting_for_me() {
        let views = default_views();
        assert_eq!(ids(&views), [WAITING_FOR_ME_ID]);
        assert!(matches!(views[0].config, ViewType::WaitingForMe(_)));
    }

    #[test]
    fn json_shape_is_flat_and_tagged() {
        let json = serde_json::to_value(&default_views()[0]).unwrap();
        assert_eq!(json["type"], "waiting_for_me");
        assert_eq!(json["repos"]["mode"], "all");
        assert_eq!(json["kind"], "issue");
        assert_eq!(json["hide_if_my_comment_last"], true);
        let dash = serde_json::to_value(ViewConfig::agent_dashboard("d", "D")).unwrap();
        assert_eq!(dash["type"], "agent_dashboard");
    }

    #[test]
    fn partial_view_json_gets_defaults() {
        let v: ViewConfig =
            serde_json::from_str(r#"{"id":"x","name":"X","type":"waiting_for_me"}"#).unwrap();
        let ViewType::WaitingForMe(f) = v.config else {
            panic!("wrong type");
        };
        assert!(f.hide_if_my_comment_last);
        assert_eq!(f.repos, RepoScope::All);
    }

    #[test]
    fn views_stored_before_the_new_criteria_restrict_nothing_new() {
        // A view saved by the #145 editor carries no accounts and no kind (#146).
        let v: ViewConfig = serde_json::from_str(
            r#"{"id":"view-1","name":"Mine","type":"waiting_for_me","repos":{"mode":"all"},
            "labels_include":["an:mensch"],"labels_exclude":[],"assigned_to_me":true,
            "hide_if_my_comment_last":true,"counts_in_tray":true}"#,
        )
        .unwrap();
        let ViewType::WaitingForMe(f) = v.config else {
            panic!("wrong type");
        };
        assert!(f.accounts.is_empty());
        assert_eq!(f.kind, None);
        assert_eq!(f.repos, RepoScope::All);
        assert_eq!(f.labels_include, ["an:mensch"]);
    }

    #[test]
    fn new_criteria_round_trip() {
        let json = r#"{"id":"v","name":"V","type":"waiting_for_me","accounts":["a"],
            "repos":{"mode":"selection","repos":[{"account_id":"a","full_name":"o/r"}]},
            "kind":"pull"}"#;
        let v: ViewConfig = serde_json::from_str(json).unwrap();
        let ViewType::WaitingForMe(f) = &v.config else {
            panic!("wrong type");
        };
        assert_eq!(f.accounts, ["a"]);
        assert_eq!(f.kind, Some(IssueKind::Pull));
        assert!(f.repos.covers("a", "o/r"));
        let back = serde_json::to_value(&v).unwrap();
        assert_eq!(back["kind"], "pull");
        assert_eq!(back["repos"]["repos"][0]["full_name"], "o/r");
    }

    #[test]
    fn add_remove_and_reorder() {
        let mut views = default_views();
        add_view(&mut views, ViewConfig::agent_dashboard("other", "Other")).unwrap();
        add_view(&mut views, ViewConfig::agent_dashboard("dash", "Dash")).unwrap();
        assert_eq!(ids(&views), [WAITING_FOR_ME_ID, "other", "dash"]);
        assert_eq!(
            add_view(&mut views, ViewConfig::agent_dashboard("other", "again")),
            Err(ViewsError::DuplicateId("other".into()))
        );

        move_view(&mut views, "dash", 0).unwrap();
        assert_eq!(ids(&views), ["dash", WAITING_FOR_ME_ID, "other"]);
        move_view(&mut views, "dash", 2).unwrap();
        assert_eq!(ids(&views), [WAITING_FOR_ME_ID, "other", "dash"]);
        assert_eq!(
            move_view(&mut views, "dash", 3),
            Err(ViewsError::OutOfRange(3))
        );
        assert_eq!(
            move_view(&mut views, "nope", 0),
            Err(ViewsError::NotFound("nope".into()))
        );

        assert_eq!(remove_view(&mut views, "other").unwrap().id, "other");
        assert_eq!(ids(&views), [WAITING_FOR_ME_ID, "dash"]);
        assert_eq!(
            remove_view(&mut views, "other"),
            Err(ViewsError::NotFound("other".into()))
        );
    }
}
