//! What the orchestrator chat looks at (#339): every repository, one repository or one item. The
//! app passes the scope to `gitoodo mcp --scope <arg>`, which narrows the read tools to it, and
//! names it in the system prompt.

use serde::{Deserialize, Serialize};

/// The chat's scope; the `kind` tag matches the frontend's `ChatScope`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ChatScope {
    /// Every configured repository.
    #[default]
    All,
    /// One repository (`repo` is `owner/name`).
    Repo { account: String, repo: String },
    /// One issue of one repository.
    Item {
        account: String,
        repo: String,
        number: u64,
    },
}

impl ChatScope {
    /// The command-line form: `all`, `account/owner/name` or `account/owner/name#number`.
    #[must_use]
    pub fn arg(&self) -> String {
        match self {
            Self::All => "all".to_owned(),
            Self::Repo { account, repo } => format!("{account}/{repo}"),
            Self::Item {
                account,
                repo,
                number,
            } => format!("{account}/{repo}#{number}"),
        }
    }

    /// Parses [`Self::arg`]; `None` for anything else (empty parts, a bad number).
    #[must_use]
    pub fn parse(text: &str) -> Option<Self> {
        if text == "all" {
            return Some(Self::All);
        }
        let (rest, number) = match text.rsplit_once('#') {
            Some((rest, number)) => (rest, Some(number.parse::<u64>().ok()?)),
            None => (text, None),
        };
        let (account, repo) = rest.split_once('/')?;
        let valid = !account.is_empty()
            && repo.contains('/')
            && repo.split('/').all(|part| !part.is_empty())
            && !rest.chars().any(char::is_whitespace);
        if !valid {
            return None;
        }
        let (account, repo) = (account.to_owned(), repo.to_owned());
        Some(match number {
            Some(number) => Self::Item {
                account,
                repo,
                number,
            },
            None => Self::Repo { account, repo },
        })
    }

    /// Account and `owner/name` of a narrowed scope; `None` for [`Self::All`].
    #[must_use]
    pub fn repo(&self) -> Option<(&str, &str)> {
        match self {
            Self::All => None,
            Self::Repo { account, repo } | Self::Item { account, repo, .. } => {
                Some((account, repo))
            }
        }
    }

    /// One sentence for the system prompt.
    #[must_use]
    pub fn prompt(&self) -> String {
        match self {
            Self::All => "The human looks at all configured repositories.".to_owned(),
            Self::Repo { repo, .. } => format!(
                "The human looks at the repository {repo} only; the read tools are limited to it."
            ),
            Self::Item { repo, number, .. } => format!(
                "The human looks at issue #{number} of {repo}; start with context_item, the read \
                 tools are limited to that repository."
            ),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn arg_round_trips_and_garbage_is_refused() {
        let scopes = [
            ChatScope::All,
            ChatScope::Repo {
                account: "acc".into(),
                repo: "o/r".into(),
            },
            ChatScope::Item {
                account: "acc".into(),
                repo: "group/sub/r".into(),
                number: 7,
            },
        ];
        for scope in scopes {
            assert_eq!(ChatScope::parse(&scope.arg()), Some(scope.clone()));
        }
        for bad in [
            "",
            "acc",
            "acc/r",
            "/o/r",
            "acc/o/",
            "acc//r",
            "acc/o/r#",
            "acc/o/r#x",
            "acc/o r",
        ] {
            assert_eq!(ChatScope::parse(bad), None, "{bad}");
        }
    }
}
