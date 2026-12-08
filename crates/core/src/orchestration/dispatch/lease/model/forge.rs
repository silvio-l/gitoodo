//! Of two dispatchers claiming one ready issue, only the oldest claim may win, and after
//! withdrawal the forge comments must identify that winner as the current lease.

use super::explore_with;
use crate::forge_language::Locale;
use crate::model::Comment;
use crate::orchestration::{Lease, Race, audit_body, current_lease, decide_race, trusted_leases};
use crate::work_key::{WorkItem, WorkKey};
use time::{Duration, OffsetDateTime};

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
enum Claim {
    Ready,
    Posted,
    Won,
    Lost,
    Withdrawn,
}

#[derive(Clone, Debug, Eq, Hash, PartialEq)]
struct World {
    claims: [Claim; 2],
    // Append order assigns the forge's comment IDs. Both writers use the same login.
    posts: Vec<(usize, bool)>,
}

impl World {
    fn comments(&self) -> Vec<Comment> {
        self.posts
            .iter()
            .enumerate()
            .map(|(i, &(writer, withdrawn))| {
                let lease = Lease {
                    id: format!("1-0-{writer}-0"),
                    worker: format!("w{writer}"),
                    host: "local".into(),
                    work: WorkKey::issue("acc", "o/r", 1),
                    expires_at: OffsetDateTime::UNIX_EPOCH + Duration::HOUR,
                    completed: false,
                    withdrawn,
                    origin: Some(format!("host{writer}")),
                };
                Comment {
                    id: u64::try_from(i + 1).unwrap(),
                    author: "bot".into(),
                    body: audit_body(&lease, Locale::En, 1, "").unwrap(),
                    created_at: OffsetDateTime::UNIX_EPOCH,
                    html_url: String::new(),
                }
            })
            .collect()
    }

    fn steps(&self) -> Vec<(String, Self)> {
        let comments = self.comments();
        let leases = trusted_leases(&comments, "bot", &[], "o/r", WorkItem::Issue(1));
        let mut steps = Vec::new();
        for (i, claim) in self.claims.iter().enumerate() {
            let mut next = self.clone();
            let action = match claim {
                Claim::Ready => {
                    next.posts.push((i, false));
                    next.claims[i] = Claim::Posted;
                    "posts claim"
                }
                Claim::Posted => {
                    let index = self.posts.iter().position(|p| *p == (i, false)).unwrap();
                    let own = &comments[index];
                    let posted = crate::orchestration::parse_audit(&own.body).unwrap();
                    next.claims[i] = match decide_race(
                        &leases,
                        own,
                        &posted,
                        Duration::seconds(10),
                        OffsetDateTime::UNIX_EPOCH,
                    ) {
                        Race::Won => Claim::Won,
                        Race::Lost { .. } => Claim::Lost,
                    };
                    "reads back claims"
                }
                Claim::Lost => {
                    next.posts.push((i, true));
                    next.claims[i] = Claim::Withdrawn;
                    "posts withdrawal"
                }
                Claim::Won | Claim::Withdrawn => continue,
            };
            steps.push((format!("dispatcher {i} {action}"), next));
        }
        steps
    }

    fn check(&self) -> Result<(), String> {
        let Some(&(first, _)) = self.posts.first() else {
            return Ok(());
        };
        if matches!(self.claims[first], Claim::Lost | Claim::Withdrawn)
            || self.claims[1 - first] == Claim::Won
        {
            return Err("forge-claim: only the first posted claim may win".into());
        }
        if self.claims[1 - first] == Claim::Withdrawn {
            let comments = self.comments();
            let leases = trusted_leases(&comments, "bot", &[], "o/r", WorkItem::Issue(1));
            let current = current_lease(leases.iter().map(|(_, l)| l));
            if !current.is_some_and(|l| l.worker == format!("w{first}")) {
                return Err("forge-claim: after withdrawal the first claim must be current".into());
            }
        }
        Ok(())
    }
}

#[test]
fn concurrent_forge_claims_have_one_winner() {
    let start = World {
        claims: [Claim::Ready; 2],
        posts: Vec::new(),
    };
    explore_with(
        &start,
        World::steps,
        |_, _| Ok(()),
        World::check,
        |w| format!("{w:?}"),
    )
    .unwrap_or_else(|counterexample| panic!("{counterexample}"));
}
