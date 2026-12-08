//! Forwarding a question to another trusted person (#704): the candidates for the dialog and
//! the forward itself. The forge work and every check live in `gitoodo_core::forward`.

use crate::accounts::Accounts;
use crate::answer::adapter_of;
use crate::commands::AppState;
use crate::error::CmdError;
use crate::labels::orchestration;
use crate::sync::SyncHub;
use gitoodo_core::chat::ForwardNotice;
use gitoodo_core::forward::{self, Forwarded, MAX_OPEN_PER_PERSON};
use gitoodo_core::model::IssueKind;
use gitoodo_core::orchestration::acting;
use gitoodo_core::orchestration::config::Config;
use gitoodo_core::store::AccountConfig;
use serde::Serialize;
use tauri::{AppHandle, State};

/// What the forward dialog offers: trusted people and the per-person cap.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ForwardCandidates {
    pub candidates: Vec<String>,
    pub cap: usize,
    /// Logins the dialog leaves out of the forge's people too (#943): the user's own accounts
    /// and the worker accounts of this forge host, current and earlier.
    pub excluded: Vec<String>,
}

/// The user's own and the worker logins of the host of `account` (#943).
fn excluded(config: &Config, accounts: &[AccountConfig], account: &str) -> Vec<String> {
    accounts
        .iter()
        .find(|a| a.id == account)
        .map(|own| acting::own_and_worker_logins(config, accounts, own))
        .unwrap_or_default()
}

/// Logins trusted by configuration for `repo`: its human, its routing targets and the trusted
/// authors (spec 5.3).
fn configured(config: &Config, account: &str, repo: &str) -> Vec<String> {
    let mut out: Vec<String> = config.trusted_authors.clone();
    if let Some(rule) = config.repo(account, repo) {
        out.extend(rule.human.clone());
        out.extend(rule.routes.iter().map(|r| r.to.clone()));
    }
    out
}

/// Known teammates that are offered when the forge trusts them: the chat handle mapping.
fn suggested(state: &AppState) -> Vec<String> {
    state.snapshot().chat.handles.into_keys().collect()
}

/// Trusted people the question of `repo#number` can be forwarded to.
#[tauri::command]
pub async fn forward_candidates(
    accounts: State<'_, Accounts>,
    state: State<'_, AppState>,
    account: String,
    repo: String,
    number: u64,
    kind: IssueKind,
) -> Result<ForwardCandidates, CmdError> {
    let adapter = adapter_of(&accounts, &state, &account)?;
    let config = orchestration(&state)?;
    let configured = configured(&config, &account, &repo);
    let excluded = excluded(&config, &state.snapshot().accounts, &account);
    let candidates = forward::candidates(
        adapter.as_ref(),
        &repo,
        number,
        kind,
        &suggested(&state),
        &configured,
        &excluded,
    )
    .await?;
    Ok(ForwardCandidates {
        candidates,
        cap: MAX_OPEN_PER_PERSON,
        excluded,
    })
}

/// Forwards the cards of `repo#number` addressed to me to `to`, with the visible `note`
/// (`{from}` is replaced by my login), then refreshes the snapshot and tells the team chat.
#[tauri::command]
#[expect(
    clippy::too_many_arguments,
    reason = "flat arguments are the webview calling convention"
)]
pub async fn forward_question(
    app: AppHandle,
    accounts: State<'_, Accounts>,
    state: State<'_, AppState>,
    hub: State<'_, SyncHub>,
    account: String,
    repo: String,
    number: u64,
    kind: IssueKind,
    to: String,
    note: String,
) -> Result<Forwarded, CmdError> {
    let adapter = adapter_of(&accounts, &state, &account)?;
    let configured = configured(&orchestration(&state)?, &account, &repo);
    let note = if note.trim().is_empty() {
        forward::DEFAULT_NOTE.to_owned()
    } else {
        note
    };
    let done = forward::forward(
        adapter.as_ref(),
        &repo,
        number,
        kind,
        &to,
        &configured,
        &note,
    )
    .await?;
    if let Some((title, link)) = hub.title_and_url(&account, &repo, number) {
        crate::chat::after_forward(
            &app,
            &account,
            ForwardNotice {
                title,
                repo: repo.clone(),
                link,
                to: done.to.clone(),
            },
        );
    }
    let by = gitoodo_core::answer_lock::AnsweredBy::Computer;
    hub.mark_answered(&account, &repo, number, done.comment.created_at, by.clone());
    hub.publish_answer(
        &app,
        &hub.answer_event(
            &account,
            &repo,
            number,
            crate::sync::AnswerState::Answered,
            by,
        ),
    );
    hub.changed(&account).await;
    Ok(done)
}

#[cfg(test)]
mod tests {
    use super::*;
    use gitoodo_core::orchestration::config::Route;

    #[test]
    fn configured_logins_are_the_trusted_authors_human_and_routes_of_the_repo() {
        let mut config = Config {
            trusted_authors: vec!["ann".into()],
            ..Config::default()
        };
        config
            .set_repo_options("a", "o/r", Some("bob"), false, false)
            .unwrap();
        config
            .set_repo_routes(
                "a",
                "o/r",
                &[Route {
                    label: "design".into(),
                    to: "cleo".into(),
                }],
            )
            .unwrap();
        assert_eq!(configured(&config, "a", "o/r"), ["ann", "bob", "cleo"]);
        assert_eq!(configured(&config, "a", "o/other"), ["ann"]);
    }
}
