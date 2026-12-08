//! The credentials a carried setup references, and only those (this computer's side):
//!
//! - variables named like a credential ([`super::safety::secret_var`]) that a carried text reads
//!   and that this computer's environment sets, or the person's login shell when the
//!   dispatcher runs as a service ([`super::login_env`]); one set nowhere is reported;
//! - the variables of an env file a carried script sources (the file itself is never carried;
//!   the worker machine writes it per worker from these values);
//! - a CLI login a carried text calls, where the CLI takes its token from a variable of its own
//!   ([`CLI_LOGINS`]); a CLI that cannot is reported as "sign in there".
//!
//! Private ssh keys are never read: a reference to `~/.ssh/…` is reported ([`SkipReason::SshKey`]).

use super::{CredentialKind, CredentialRef, SkipReason, Skipped};
use crate::agent::login_transfer::Secret;

/// CLIs whose login a worker machine gets through the CLI's own token variable: the program,
/// the arguments that print this computer's token, and the variable. Only CLIs that document
/// such a variable are listed; others referenced by a carried text are in [`SIGN_IN_THERE`].
pub const CLI_LOGINS: [(&str, &[&str], &str); 1] = [("gh", &["auth", "token"], "GH_TOKEN")];

/// CLIs with a sign-in of their own that cannot be handed on by a variable: when a carried
/// text calls one, the list says to sign in there once.
pub const SIGN_IN_THERE: [&str; 6] = ["tea", "fj", "glab", "az", "gcloud", "aws"];

/// What the references of the carried texts lead to.
#[derive(Debug, Default)]
pub struct Found {
    pub refs: Vec<CredentialRef>,
    pub values: Vec<(String, Secret)>,
    pub skipped: Vec<Skipped>,
}

impl Found {
    fn add(&mut self, cred: CredentialRef, value: Option<String>) {
        if self.refs.iter().any(|c| c.id == cred.id) {
            return;
        }
        if let Some(v) = value {
            if v.is_empty() || v.len() > super::MAX_SECRET {
                return;
            }
            self.values.push((cred.id.clone(), Secret::new(v)));
        }
        self.refs.push(cred);
    }
}

/// Unquotes an env file value (`'x'`, `"x"`, bare); `None` for a reference or substitution,
/// which is no literal value.
fn env_value(raw: &str) -> Option<String> {
    let raw = raw.trim();
    let value = if let Some(inner) = raw.strip_prefix('\'').and_then(|r| r.strip_suffix('\'')) {
        inner.to_owned()
    } else if let Some(inner) = raw.strip_prefix('"').and_then(|r| r.strip_suffix('"')) {
        if inner.contains('$') || inner.contains('`') {
            return None;
        }
        inner.replace("\\\"", "\"")
    } else {
        let bare = raw.split(" #").next().unwrap_or(raw).trim();
        if bare.contains('$') || bare.contains('`') {
            return None;
        }
        bare.to_owned()
    };
    Some(value)
}

/// The variables of an env file (`NAME=value`, `export NAME=value`) a carried script sources,
/// each as a credential of the file `rel`. Values are kept only with `read`.
pub fn env_file(found: &mut Found, rel: &str, content: &str, read: bool) {
    for line in content.lines() {
        let line = line.trim();
        if line.starts_with('#') || !line.contains('=') {
            continue;
        }
        let Some((name, raw)) = super::safety::assignment(line) else {
            continue;
        };
        if !line
            .trim_start_matches("export ")
            .trim_start()
            .starts_with(&format!("{name}="))
        {
            continue;
        }
        let Some(value) = env_value(raw) else {
            continue;
        };
        found.add(
            CredentialRef {
                id: format!("{rel}#{name}"),
                kind: CredentialKind::EnvFile,
                env: name.to_owned(),
                file: Some(rel.to_owned()),
                program: None,
            },
            read.then_some(value),
        );
    }
}

/// The variables the carried texts read that are named like a credential and set here: in this
/// process's environment (`env`), else where a fresh sign-in sets them (`login`, asked once for
/// all names `env` lacks, [`super::login_env`]): a dispatcher running as a service lacks what
/// only the shell profile exports. A name neither has is reported ([`SkipReason::NotSet`]).
pub fn env_vars(
    found: &mut Found,
    names: &[String],
    env: &dyn Fn(&str) -> Option<String>,
    login: &dyn Fn(&[String]) -> std::collections::BTreeMap<String, String>,
    read: bool,
) {
    let wanted: Vec<&String> = names
        .iter()
        // A variable a sourced env file sets comes from that file.
        .filter(|name| {
            super::safety::secret_var(name)
                && !name.starts_with("GITOODO_")
                && !found.refs.iter().any(|c| c.env == **name)
        })
        .collect();
    let set = |v: Option<String>| v.filter(|v| !v.trim().is_empty());
    let lacking: Vec<String> = wanted
        .iter()
        .filter(|name| set(env(name)).is_none())
        .map(|name| (*name).clone())
        .collect();
    let from_login = if lacking.is_empty() {
        std::collections::BTreeMap::new()
    } else {
        login(&lacking)
    };
    for name in wanted {
        let Some(value) = set(env(name)).or_else(|| set(from_login.get(name).cloned())) else {
            found.skipped.push(Skipped {
                item: name.clone(),
                reason: SkipReason::NotSet,
                missing: None,
            });
            continue;
        };
        found.add(
            CredentialRef {
                id: name.clone(),
                kind: CredentialKind::Env,
                env: name.clone(),
                file: None,
                program: None,
            },
            read.then_some(value),
        );
    }
}

/// The CLI logins of [`CLI_LOGINS`] the carried texts call: this computer's token through the
/// CLI's own command (`run`, which gives its trimmed standard output on success). A CLI that is
/// signed out here gives nothing. CLIs of [`SIGN_IN_THERE`] are reported.
pub fn cli_logins(
    found: &mut Found,
    commands: &[String],
    run: &dyn Fn(&str, &[&str]) -> Option<String>,
    read: bool,
) {
    for (program, args, var) in CLI_LOGINS {
        if !commands.iter().any(|c| c == program) {
            continue;
        }
        let token =
            run(program, args).filter(|t| !t.is_empty() && !t.contains(char::is_whitespace));
        let Some(token) = token else {
            found.skipped.push(Skipped {
                item: format!("{program} login"),
                reason: SkipReason::SignInThere,
                missing: None,
            });
            continue;
        };
        found.add(
            CredentialRef {
                id: format!("{program}-login"),
                kind: CredentialKind::CliLogin,
                env: var.to_owned(),
                file: None,
                program: Some(program.to_owned()),
            },
            read.then_some(token),
        );
    }
    for program in SIGN_IN_THERE {
        if commands.iter().any(|c| c == program) {
            found.skipped.push(Skipped {
                item: format!("{program} login"),
                reason: SkipReason::SignInThere,
                missing: None,
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_referenced_credentials_and_values_only_when_asked() {
        let mut found = Found::default();
        env_file(
            &mut found,
            ".config/f/claude.env",
            // Split so secret scanners see no literal credential in the fixture.
            concat!(
                "# comment\nexport FORGEJO_CLAUDE_TOKEN=",
                "'abc123def456'\nFORGEJO_URL=http://x:3000\nDERIVED=\"$HOME/x\"\n"
            ),
            true,
        );
        let env = |n: &str| match n {
            "OTHER_TOKEN" => Some("t0k3n-value".to_owned()),
            "UNREFERENCED_TOKEN" => Some("never".to_owned()),
            _ => None,
        };
        env_vars(
            &mut found,
            &[
                "OTHER_TOKEN".to_owned(),
                "PLAIN".to_owned(),
                "UNSET_TOKEN".to_owned(),
            ],
            &env,
            &|_| std::collections::BTreeMap::new(),
            true,
        );
        let ids: Vec<&str> = found.refs.iter().map(|c| c.id.as_str()).collect();
        assert_eq!(
            ids,
            vec![
                ".config/f/claude.env#FORGEJO_CLAUDE_TOKEN",
                ".config/f/claude.env#FORGEJO_URL",
                "OTHER_TOKEN"
            ]
        );
        assert!(!ids.iter().any(|i| i.contains("UNREFERENCED")));
        assert_eq!(found.values[0].1.expose(), "abc123def456");
        let mut names_only = Found::default();
        env_vars(
            &mut names_only,
            &["OTHER_TOKEN".to_owned()],
            &env,
            &|_| std::collections::BTreeMap::new(),
            false,
        );
        assert_eq!(names_only.refs.len(), 1);
        assert!(names_only.values.is_empty());
        let debug = format!("{:?}", found.values);
        assert!(!debug.contains("abc123def456"));
    }

    #[test]
    fn a_service_without_the_variable_takes_it_from_the_login_shell_once() {
        // The service's environment has one of three names.
        let env = |n: &str| (n == "HERE_TOKEN").then(|| "from-service".to_owned());
        let asked = std::cell::RefCell::new(Vec::new());
        let login = |names: &[String]| {
            asked.borrow_mut().push(names.to_vec());
            names
                .iter()
                .filter(|n| *n == "SHELL_TOKEN")
                .map(|n| (n.clone(), "from-profile".to_owned()))
                .collect()
        };
        let mut found = Found::default();
        env_vars(
            &mut found,
            &[
                "HERE_TOKEN".to_owned(),
                "SHELL_TOKEN".to_owned(),
                "NOWHERE_TOKEN".to_owned(),
                "PLAIN".to_owned(),
            ],
            &env,
            &login,
            true,
        );
        // Asked once, only for the referenced names the service lacks.
        assert_eq!(
            *asked.borrow(),
            vec![vec!["SHELL_TOKEN".to_owned(), "NOWHERE_TOKEN".to_owned()]]
        );
        let ids: Vec<&str> = found.refs.iter().map(|c| c.id.as_str()).collect();
        assert_eq!(ids, vec!["HERE_TOKEN", "SHELL_TOKEN"]);
        let values: Vec<&str> = found.values.iter().map(|(_, v)| v.expose()).collect();
        assert_eq!(values, vec!["from-service", "from-profile"]);
        // What is set nowhere is reported by name, not left out silently.
        assert_eq!(
            found.skipped,
            vec![Skipped {
                item: "NOWHERE_TOKEN".to_owned(),
                reason: SkipReason::NotSet,
                missing: None,
            }]
        );
        // Nothing lacking: the shell is not asked.
        asked.borrow_mut().clear();
        env_vars(
            &mut Found::default(),
            &["HERE_TOKEN".to_owned()],
            &env,
            &login,
            true,
        );
        assert!(asked.borrow().is_empty());
    }

    #[test]
    fn a_cli_login_goes_as_its_token_variable() {
        let mut found = Found::default();
        let run = |p: &str, a: &[&str]| {
            (p == "gh" && a == ["auth", "token"]).then(|| "gho_abc".to_owned())
        };
        cli_logins(&mut found, &["gh".to_owned(), "tea".to_owned()], &run, true);
        assert_eq!(found.refs[0].env, "GH_TOKEN");
        assert_eq!(found.skipped[0].item, "tea login");
        let mut out = Found::default();
        cli_logins(&mut out, &["ls".to_owned()], &run, true);
        assert!(out.refs.is_empty() && out.skipped.is_empty());
    }
}
