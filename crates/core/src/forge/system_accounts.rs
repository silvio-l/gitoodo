//! Forge accounts that are never a person (#943): the placeholder of a deleted user, the actions
//! bot and the accounts the forge marks as bots. People pickers and the forward dialog leave them
//! out; a question can only go to a person.
//!
//! - Forgejo and Gitea: the deleted-user placeholder `Ghost` (id -1) and the actions bot
//!   `forgejo-actions` / `gitea-actions` (id -2).
//! - GitHub: the deleted-user placeholder `ghost`, users of `type: "Bot"` and app logins ending
//!   in `[bot]`.
//! - GitLab: the deleted-user placeholder `ghost`, users with `bot: true` and the users behind
//!   project and group access tokens (`project_<id>_bot…`, `group_<id>_bot…`).

use serde_json::Value;

use crate::model::ForgeKind;

/// Whether `login` alone shows a system account, whatever the forge (any case).
#[must_use]
pub fn is_system_login(login: &str) -> bool {
    let login = login.trim().trim_start_matches('@').to_ascii_lowercase();
    matches!(
        login.as_str(),
        "ghost" | "forgejo-actions" | "gitea-actions"
    ) || login.ends_with("[bot]")
        || token_bot(&login, "project_")
        || token_bot(&login, "group_")
}

/// GitLab's access-token users: `<prefix><digits>_bot`, optionally followed by `_<suffix>`.
fn token_bot(login: &str, prefix: &str) -> bool {
    let Some(rest) = login.strip_prefix(prefix) else {
        return false;
    };
    let digits = rest.chars().take_while(char::is_ascii_digit).count();
    if digits == 0 {
        return false;
    }
    let tail = &rest[digits..];
    tail == "_bot" || tail.starts_with("_bot_")
}

/// Whether a user object of the forge `kind` is a system account: by its login and by what
/// the forge says about it (Gitea's negative ids, GitHub's type, GitLab's bot flag).
#[must_use]
pub fn is_system_user(kind: ForgeKind, user: &Value) -> bool {
    let login = match kind {
        ForgeKind::GitLab => user["username"].as_str(),
        _ => user["login"].as_str(),
    }
    .unwrap_or_default();
    if is_system_login(login) {
        return true;
    }
    match kind {
        ForgeKind::Gitea => user["id"].as_i64().is_some_and(|id| id < 0),
        ForgeKind::GitHub => user["type"]
            .as_str()
            .is_some_and(|t| t.eq_ignore_ascii_case("bot")),
        ForgeKind::GitLab => user["bot"].as_bool().unwrap_or(false),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn placeholders_and_bots_are_recognised_by_login() {
        for login in [
            "Ghost",
            "ghost",
            "@ghost",
            "forgejo-actions",
            "Gitea-Actions",
            "dependabot[bot]",
            "project_12_bot",
            "project_12_bot_3f2a",
            "group_7_bot_ab",
        ] {
            assert!(is_system_login(login), "{login}");
        }
        for login in [
            "ghostwriter",
            "maik",
            "gitoodo-worker",
            "project_bot",
            "project_x_bot",
            "group_1_bots",
            "robot",
        ] {
            assert!(!is_system_login(login), "{login}");
        }
    }

    #[test]
    fn each_forge_marks_its_own_system_users() {
        assert!(is_system_user(
            ForgeKind::Gitea,
            &json!({"id": -2, "login": "renamed-actions"})
        ));
        assert!(!is_system_user(
            ForgeKind::Gitea,
            &json!({"id": 4, "login": "maik"})
        ));
        assert!(is_system_user(
            ForgeKind::GitHub,
            &json!({"login": "helper-app", "type": "Bot"})
        ));
        assert!(!is_system_user(
            ForgeKind::GitHub,
            &json!({"login": "maik", "type": "User"})
        ));
        assert!(is_system_user(
            ForgeKind::GitLab,
            &json!({"username": "ci-helper", "bot": true})
        ));
        assert!(!is_system_user(
            ForgeKind::GitLab,
            &json!({"username": "maik", "bot": false})
        ));
    }
}
