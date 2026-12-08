//! Gaps of an approval policy (#2372, `docs/orchestrator/approvals.md` → "Gaps"): blocks under
//! which files change without anybody approving them, and requirements that no readable account
//! can ever fill. The preview in the repository settings and the setup assistant names them, and
//! proposing `mode: enforce` with a gap left needs an explicit confirmation.

use super::policy::{Action, Outcome, Policy, Rule};
use crate::forge::ForgeAdapter;
use crate::model::Repo;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeSet, HashMap, HashSet};

/// Which block of the file a gap comes from.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Block {
    /// The file has no `default:` block: files no rule names merge as without a policy.
    NoDefault,
    /// The `default:` block for files no rule names.
    Default,
    /// A rule, or one of its overrides (`override_line`, with its condition `when`).
    Rule {
        purpose: String,
        line: usize,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        override_line: Option<usize>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        when: Option<String>,
    },
}

/// Why a requirement can never be filled.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Reason {
    /// The only person who may approve is the account the workers open their pull requests
    /// with, and authors are excluded.
    OnlyWorker { worker: String },
    /// Fewer people may approve than the block asks for (`eligible` of `seats`); the worker
    /// account is not counted when authors are excluded.
    TooFew { eligible: u32, seats: u32 },
}

/// One gap of a policy.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Gap {
    /// Files of this block change without an approval (`seats: 0` and `gitoodo: merges`).
    Unreviewed { block: Block },
    /// The block asks for people that the readable accounts can never provide.
    Unsatisfiable { block: Block, reason: Reason },
}

/// The accounts Gitoodo can read for a repository: its own (worker) login and the members of
/// the teams the policy names. A team whose members could not be read is missing here, so
/// nothing is claimed about it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Accounts {
    /// The login the workers' pull requests are opened with.
    pub worker: Option<String>,
    /// Lowercase `org/team` → lowercase member logins (only teams read with members).
    pub teams: HashMap<String, HashSet<String>>,
}

/// Every gap of `policy` with the readable `accounts`, in file order (default first).
#[must_use]
pub fn find(policy: &Policy, accounts: &Accounts) -> Vec<Gap> {
    let mut gaps = Vec::new();
    match &policy.default {
        None if !policy.rules.iter().any(covers_everything) => gaps.push(Gap::Unreviewed {
            block: Block::NoDefault,
        }),
        None => {}
        Some(default) => check(default, &Block::Default, accounts, &mut gaps),
    }
    for rule in &policy.rules {
        let base = Block::Rule {
            purpose: rule.purpose.clone(),
            line: rule.line,
            override_line: None,
            when: None,
        };
        check(&rule.outcome, &base, accounts, &mut gaps);
        for o in &rule.overrides {
            let block = Block::Rule {
                purpose: rule.purpose.clone(),
                line: rule.line,
                override_line: Some(o.line),
                when: Some(o.when.clone()),
            };
            check(&o.apply(&rule.outcome), &block, accounts, &mut gaps);
        }
    }
    gaps
}

/// Whether proposing `policy` needs the person to confirm its gaps: it enforces and has any.
#[must_use]
pub fn needs_confirmation(policy: &Policy, gaps: &[Gap]) -> bool {
    policy.mode == super::policy::Mode::Enforce && !gaps.is_empty()
}

/// A rule naming every file (`**` without exclusions) leaves nothing to the default.
fn covers_everything(rule: &Rule) -> bool {
    rule.paths.iter().any(|p| matches!(p.trim(), "**" | "/**"))
        && !rule.paths.iter().any(|p| p.starts_with('!'))
}

fn check(outcome: &Outcome, block: &Block, accounts: &Accounts, gaps: &mut Vec<Gap>) {
    if outcome.gitoodo == Action::Blocks {
        return;
    }
    if outcome.seats == 0 {
        if outcome.gitoodo == Action::Merges {
            gaps.push(Gap::Unreviewed {
                block: block.clone(),
            });
        }
        return;
    }
    if let Some(reason) = unsatisfiable(outcome, accounts) {
        gaps.push(Gap::Unsatisfiable {
            block: block.clone(),
            reason,
        });
    }
}

/// Why `outcome`'s seats can never be filled, when every account it names is known.
fn unsatisfiable(outcome: &Outcome, accounts: &Accounts) -> Option<Reason> {
    if outcome.from.is_empty() {
        // Anybody trusted may approve: Gitoodo cannot list them all, so it claims nothing.
        return None;
    }
    let mut people: BTreeSet<String> = BTreeSet::new();
    for entry in &outcome.from {
        let entry = entry.trim().trim_start_matches('@').to_ascii_lowercase();
        if entry.contains('/') {
            people.extend(accounts.teams.get(&entry)?.iter().cloned());
        } else {
            people.insert(entry);
        }
    }
    let worker = accounts.worker.as_deref().map(str::to_ascii_lowercase);
    if outcome.exclude_authors
        && let Some(worker) = &worker
        && people.len() == 1
        && people.contains(worker)
    {
        return Some(Reason::OnlyWorker {
            worker: accounts.worker.clone().unwrap_or_default(),
        });
    }
    if outcome.exclude_authors
        && let Some(worker) = &worker
    {
        people.remove(worker);
    }
    let eligible = u32::try_from(people.len()).unwrap_or(u32::MAX);
    (eligible < outcome.seats).then_some(Reason::TooFew {
        eligible,
        seats: outcome.seats,
    })
}

/// Reads the [`Accounts`] of `repo` that `policy` needs: Gitoodo's own login and the teams the
/// policy names. Unreadable parts stay unknown.
pub async fn accounts(adapter: &dyn ForgeAdapter, repo: &Repo, policy: &Policy) -> Accounts {
    let worker = match adapter.current_user().await {
        Ok(user) => Some(user.login).filter(|l| !l.is_empty()),
        Err(err) => {
            tracing::info!(error = %err, "approval policy gaps: own login could not be read");
            None
        }
    };
    let mut teams = HashMap::new();
    for team in named_teams(policy) {
        match adapter.team_members(repo, &team).await {
            // An empty list also stands for "not supported" or "not readable".
            Ok(members) if !members.is_empty() => {
                teams.insert(
                    team,
                    members
                        .into_iter()
                        .map(|m| m.to_ascii_lowercase())
                        .collect(),
                );
            }
            Ok(_) => {}
            Err(err) => tracing::info!(team = %team, error = %err, "approval team unread"),
        }
    }
    Accounts { worker, teams }
}

fn named_teams(policy: &Policy) -> BTreeSet<String> {
    let outcomes = policy
        .default
        .iter()
        .chain(policy.rules.iter().map(|r| &r.outcome));
    let overrides = policy
        .rules
        .iter()
        .flat_map(|r| r.overrides.iter().filter_map(|o| o.from.as_ref()));
    outcomes
        .map(|o| &o.from)
        .chain(overrides)
        .flatten()
        .map(|e| e.trim().trim_start_matches('@').to_ascii_lowercase())
        .filter(|e| e.contains('/'))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::super::policy::parse;
    use super::*;

    fn worker(login: &str) -> Accounts {
        Accounts {
            worker: Some(login.into()),
            teams: HashMap::new(),
        }
    }

    #[test]
    fn a_missing_default_lets_unnamed_files_through() {
        let policy =
            parse("mode: enforce\nrules:\n  - purpose: Code\n    paths: [src/]\n").unwrap();
        assert_eq!(
            find(&policy, &Accounts::default()),
            vec![Gap::Unreviewed {
                block: Block::NoDefault
            }]
        );
        // A rule for every file leaves nothing to the default.
        let all = parse("rules:\n  - purpose: All\n    paths: [\"**\"]\n").unwrap();
        assert!(find(&all, &Accounts::default()).is_empty());
    }

    #[test]
    fn every_block_with_no_seats_that_merges_is_named() {
        let policy = parse(
            "default:\n  seats: 0\nrules:\n  - purpose: Docs\n    paths: [docs/]\n    seats: 0\n    override:\n      - if: review != pass\n        seats: 1\n  - purpose: Code\n    paths: [src/]\n    seats: 1\n    override:\n      - if: lines < 5\n        seats: 0\n  - purpose: Manual\n    paths: [ops/]\n    seats: 0\n    gitoodo: waits\n  - purpose: Frozen\n    paths: [legacy/]\n    seats: 0\n    gitoodo: blocks\n",
        )
        .unwrap();
        let gaps = find(&policy, &Accounts::default());
        assert_eq!(
            gaps,
            vec![
                Gap::Unreviewed {
                    block: Block::Default
                },
                Gap::Unreviewed {
                    block: Block::Rule {
                        purpose: "Docs".into(),
                        line: 4,
                        override_line: None,
                        when: None
                    }
                },
                Gap::Unreviewed {
                    block: Block::Rule {
                        purpose: "Code".into(),
                        line: 10,
                        override_line: Some(14),
                        when: Some("lines < 5".into())
                    }
                },
            ]
        );
    }

    #[test]
    fn the_worker_as_only_approver_with_authors_excluded_never_fills() {
        let policy =
            parse("default:\n  seats: 1\n  from: [\"@gitoodo-bot\"]\n  exclude_authors: true\n")
                .unwrap();
        assert_eq!(
            find(&policy, &worker("Gitoodo-Bot")),
            vec![Gap::Unsatisfiable {
                block: Block::Default,
                reason: Reason::OnlyWorker {
                    worker: "Gitoodo-Bot".into()
                }
            }]
        );
        // Without the author exclusion the worker account may answer the approval question.
        let open = parse("default:\n  seats: 1\n  from: [\"@gitoodo-bot\"]\n").unwrap();
        assert!(find(&open, &worker("gitoodo-bot")).is_empty());
        // Another person besides the worker account can approve.
        let two = parse(
            "default:\n  seats: 1\n  from: [\"@gitoodo-bot\", \"@alice\"]\n  exclude_authors: true\n",
        )
        .unwrap();
        assert!(find(&two, &worker("gitoodo-bot")).is_empty());
    }

    #[test]
    fn fewer_people_than_seats_never_fill() {
        let policy = parse(
            "default:\n  seats: 1\nrules:\n  - purpose: Billing\n    paths: [billing/]\n    seats: 2\n    from: [\"@alice\", \"@acme/finance\"]\n    exclude_authors: true\n",
        )
        .unwrap();
        // An unreadable team: nothing is claimed.
        assert!(find(&policy, &worker("bot")).is_empty());
        let mut accounts = worker("bot");
        accounts
            .teams
            .insert("acme/finance".into(), ["alice".into(), "bot".into()].into());
        assert_eq!(
            find(&policy, &accounts),
            vec![Gap::Unsatisfiable {
                block: Block::Rule {
                    purpose: "Billing".into(),
                    line: 4,
                    override_line: None,
                    when: None
                },
                reason: Reason::TooFew {
                    eligible: 1,
                    seats: 2
                }
            }]
        );
        accounts
            .teams
            .insert("acme/finance".into(), ["carol".into(), "bot".into()].into());
        assert!(find(&policy, &accounts).is_empty());
    }

    #[test]
    fn an_override_can_ask_for_more_people_than_exist() {
        let policy = parse(
            "default:\n  seats: 1\nrules:\n  - purpose: Big\n    paths: [src/]\n    from: [\"@alice\"]\n    override:\n      - if: lines > 400\n        seats: 2\n",
        )
        .unwrap();
        let gaps = find(&policy, &Accounts::default());
        assert_eq!(gaps.len(), 1, "{gaps:?}");
        assert!(matches!(
            &gaps[0],
            Gap::Unsatisfiable {
                block: Block::Rule {
                    override_line: Some(8),
                    ..
                },
                reason: Reason::TooFew {
                    eligible: 1,
                    seats: 2
                }
            }
        ));
    }

    #[test]
    fn only_an_enforcing_policy_with_gaps_needs_confirmation() {
        let enforce = parse("mode: enforce\n").unwrap();
        let gaps = find(&enforce, &Accounts::default());
        assert!(needs_confirmation(&enforce, &gaps));
        let observe = parse("mode: observe\n").unwrap();
        assert!(!needs_confirmation(
            &observe,
            &find(&observe, &Accounts::default())
        ));
        let closed = parse("mode: enforce\ndefault:\n  seats: 1\n").unwrap();
        assert!(!needs_confirmation(
            &closed,
            &find(&closed, &Accounts::default())
        ));
    }
}
