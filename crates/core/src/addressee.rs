//! Who the agents' questions are for (#1511).
//!
//! One setting decides it: per account the login in [`Settings::ask_to`], by default the
//! account's own login (the user the token belongs to); a repository's `human` or a routing rule
//! overrides it there (#704). The worker's question names that person, "Fragen an mich" lists
//! what names them, the answer detection takes their reply. A worker never picks the addressee:
//! a login it guessed (a placeholder such as `human`, the issue's author, an agent account)
//! would hide the question from everyone.
//!
//! Questions asked before this rule may still name such a login. [`Deciders::readdress`] reads
//! them as addressed to the person who decides, so they show and their answer counts, without
//! rewriting anything on the forge. A card someone forwarded on purpose keeps its addressee.

use crate::orchestration::config::{RepoConfig, route_for};
use crate::question::{BlockKind, QuestionBlock};
use crate::store::settings::{AccountConfig, Settings};

/// The login the agents' questions of `account` go to: the configured one, else the account's
/// own login.
#[must_use]
pub fn asked_login(settings: &Settings, account: &AccountConfig) -> String {
    settings
        .ask_to
        .get(&account.id)
        .map(|login| clean(login))
        .filter(|login| !login.is_empty())
        .unwrap_or_else(|| account.login.clone())
}

/// A login as typed: without blanks and a leading `@`.
#[must_use]
pub fn clean(login: &str) -> String {
    login.trim().trim_start_matches('@').trim().to_owned()
}

/// Words a worker writes when it does not know the login: never a person to ask.
const PLACEHOLDERS: [&str; 11] = [
    "human",
    "user",
    "you",
    "me",
    "x",
    "owner",
    "maintainer",
    "someone",
    "nobody",
    "todo",
    "-to-",
];

/// Whether `login` is a stand-in for a person rather than a login (`@human`, `@x`). A login
/// configured as a repo's `human`, a routing target or the asked login is a person anyway
/// ([`Deciders::keeps`]).
#[must_use]
pub fn is_placeholder(login: &str) -> bool {
    let login = clean(login).to_ascii_lowercase();
    login.is_empty() || PLACEHOLDERS.contains(&login.as_str())
}

/// The people a worker question in one repository may name, and the one it goes to.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Deciders {
    /// The repo's `human`, its routing targets and the account's asked login.
    people: Vec<String>,
    /// Who a question goes to: the routing rule for the issue's labels, else the repo's `human`,
    /// else the account's asked login.
    decider: Option<String>,
    /// The repository has a rule (the autopilot asks there): its worker cards go to the
    /// deciders. Elsewhere a card an agent posted through the skill keeps the person it names,
    /// and only a placeholder is read as the decider's.
    managed: bool,
}

impl Deciders {
    /// The deciders of an issue with `labels` in `repo` (`None`: a repository without rule),
    /// with `asked` the account's asked login ([`asked_login`]).
    #[must_use]
    pub fn of(repo: Option<&RepoConfig>, labels: &[String], asked: Option<&str>) -> Self {
        let asked = asked.map(clean).filter(|l| !l.is_empty());
        let mut people: Vec<String> = Vec::new();
        if let Some(repo) = repo {
            people.extend(repo.human.iter().cloned());
            people.extend(repo.routes.iter().map(|r| r.to.clone()));
        }
        people.extend(asked.iter().cloned());
        people.retain(|l| !clean(l).is_empty());
        let decider = route_for(repo, labels).or(asked);
        Self {
            people,
            decider,
            managed: repo.is_some(),
        }
    }

    /// The person a question goes to; `None` when nobody is known.
    #[must_use]
    pub fn decider(&self) -> Option<&str> {
        self.decider.as_deref()
    }

    /// Whether a worker question may keep `login` as its addressee.
    #[must_use]
    pub fn keeps(&self, login: &str) -> bool {
        let login = clean(login);
        self.people.iter().any(|p| p.eq_ignore_ascii_case(&login))
    }

    /// `block` as the person who decides reads it: a worker card that names nobody of
    /// [`Self::keeps`] (and was not forwarded on purpose, `forwarded`) or any card that names a
    /// placeholder goes to [`Self::decider`]. Unchanged without a decider.
    #[must_use]
    pub fn readdress(&self, mut block: QuestionBlock, forwarded: bool) -> QuestionBlock {
        let Some(decider) = self.decider.as_deref() else {
            return block;
        };
        let Some(mention) = block.mention.as_deref() else {
            return block;
        };
        if self.keeps(mention) {
            return block;
        }
        let stray = is_placeholder(mention)
            || (self.managed && block.kind == BlockKind::Worker && !forwarded);
        if stray && !mention.eq_ignore_ascii_case(decider) {
            block.mention = Some(decider.to_owned());
            block.addressee = Some(decider.to_owned());
        }
        block
    }
}

/// What the question views of one account need to read cards as their deciders do (#1511).
#[derive(Debug, Clone, Default)]
pub struct Asking {
    /// The account's asked login ([`asked_login`]): "Fragen an mich" lists what names it.
    pub asked: String,
    /// The account's repository rules (`human`, routing).
    pub repos: Vec<RepoConfig>,
}

impl Asking {
    /// The deciders of an issue with `labels` in `repo` (`owner/name`).
    #[must_use]
    pub fn deciders(&self, repo: &str, labels: &[String]) -> Deciders {
        let rule = self.repos.iter().find(|r| r.full_name == repo);
        Deciders::of(rule, labels, Some(&self.asked))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::orchestration::config::Route;
    use crate::question::parse_questions;

    fn card(kind: &str, to: &str) -> QuestionBlock {
        let text = format!(
            "<!-- gitoodo:questions v2 id=\"q\" kind=\"{kind}\" -->\n@{to} **{to}**\n\
             The import drops rows without a date; this is a product decision.\n\
             1. Skip them? (yes/no)\n<!-- /gitoodo:questions -->\n"
        );
        parse_questions(&text).remove(0)
    }

    fn repo(human: Option<&str>, routes: &[(&str, &str)]) -> RepoConfig {
        let routes: Vec<Route> = routes
            .iter()
            .map(|(label, to)| Route {
                label: (*label).into(),
                to: (*to).into(),
            })
            .collect();
        serde_json::from_value(serde_json::json!({
            "account_id": "a", "full_name": "o/r", "human": human, "routes": routes,
        }))
        .unwrap()
    }

    #[test]
    fn the_asked_login_is_the_setting_or_the_account() {
        let account = AccountConfig {
            id: "acc".into(),
            kind: crate::model::ForgeKind::Gitea,
            label: "F".into(),
            base_url: "http://f".into(),
            login: "silvio".into(),
        };
        let mut settings = Settings::default();
        assert_eq!(asked_login(&settings, &account), "silvio");
        settings.ask_to.insert("acc".into(), " @maik ".into());
        assert_eq!(asked_login(&settings, &account), "maik");
        settings.ask_to.insert("acc".into(), " ".into());
        assert_eq!(asked_login(&settings, &account), "silvio");
    }

    #[test]
    fn the_decider_is_the_route_then_the_human_then_the_asked_login() {
        let repo = repo(Some("ann"), &[("area:design", "maik")]);
        let of = |labels: &[&str]| {
            let labels: Vec<String> = labels.iter().map(|l| (*l).to_owned()).collect();
            Deciders::of(Some(&repo), &labels, Some("silvio"))
        };
        assert_eq!(of(&["area:design"]).decider(), Some("maik"));
        assert_eq!(of(&["bug"]).decider(), Some("ann"));
        assert_eq!(
            Deciders::of(None, &[], Some("@silvio")).decider(),
            Some("silvio")
        );
        assert_eq!(Deciders::of(None, &[], None).decider(), None);
        let deciders = of(&[]);
        for login in ["ann", "MAIK", "silvio"] {
            assert!(deciders.keeps(login), "{login}");
        }
        for login in ["claude-code-agent", "human", "x", "-to-"] {
            assert!(!deciders.keeps(login), "{login}");
        }
    }

    /// marketcrow: worker cards named the agent account that opened the issues, `@human` and
    /// `@x`; each reads as the user's question. A forwarded card and an approval to the author
    /// keep their person.
    #[test]
    fn stray_worker_cards_go_to_the_decider() {
        let deciders = Deciders::of(Some(&repo(None, &[])), &[], Some("silvio"));
        for stray in ["claude-code-agent", "human", "x"] {
            let read = deciders.readdress(card("worker", stray), false);
            assert_eq!(read.mention.as_deref(), Some("silvio"), "{stray}");
        }
        let forwarded = deciders.readdress(card("worker", "maik"), true);
        assert_eq!(forwarded.mention.as_deref(), Some("maik"));
        let approval = deciders.readdress(card("approval", "ann"), false);
        assert_eq!(approval.mention.as_deref(), Some("ann"));
        let placeholder = deciders.readdress(card("approval", "human"), false);
        assert_eq!(placeholder.mention.as_deref(), Some("silvio"));
        let nobody = Deciders::default().readdress(card("worker", "human"), false);
        assert_eq!(nobody.mention.as_deref(), Some("human"));
        // Without a rule (no autopilot) a skill card keeps its person; a placeholder does not.
        let direct = Deciders::of(None, &[], Some("silvio"));
        let skill = direct.readdress(card("worker", "maik"), false);
        assert_eq!(skill.mention.as_deref(), Some("maik"));
        let guessed = direct.readdress(card("worker", "human"), false);
        assert_eq!(guessed.mention.as_deref(), Some("silvio"));
    }
}
