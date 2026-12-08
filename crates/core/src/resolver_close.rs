//! The forge side of closing an issue the base already does (#1574): the resolver reported a
//! commit (`gitoodo-worker resolved --obsolete <sha>`), and only when the forge confirms that
//! commit on the base is the evidence posted and the issue closed. The dispatcher builds the note
//! and keeps its own state; everything that talks to the forge is here, so it runs the same
//! against a real forge in the end-to-end test (`tests/e2e_obsolete_lease.rs`).

use crate::forge::{ForgeAdapter, ForgeError};
use crate::model::{IssueKind, Repo};
use crate::orchestration::catalog;
use crate::orchestration::dispatch::merge::dispatcher_branch;

/// Why an obsolete issue was not closed. It then goes back into the queue.
#[derive(Debug)]
pub enum NotClosed {
    /// The forge did not confirm the commit on the base: not there, not comparable, or the forge
    /// could not be asked (the reason, without a token).
    Unconfirmed(String),
    /// The note with the evidence could not be posted; without it nothing is closed.
    Note(ForgeError),
    /// The issue could not be closed (the note is posted).
    Close(ForgeError),
}

/// Whether `commit` is on `base` as the forge has it now: the base's head contains it, so
/// `commit` is 0 commits ahead of it (the forge compares commit ids only).
///
/// # Errors
/// [`NotClosed::Unconfirmed`] with the reason when it is not.
pub async fn confirm_on_base(
    forge: &dyn ForgeAdapter,
    repo: &Repo,
    base: &str,
    commit: &str,
) -> Result<(), NotClosed> {
    let head = forge
        .branch_head(repo, base)
        .await
        .map_err(|e| NotClosed::Unconfirmed(e.to_string()))?
        .ok_or_else(|| NotClosed::Unconfirmed(format!("no branch {base}")))?;
    match forge.commits_ahead(repo, &head, commit).await {
        Ok(Some(0)) => Ok(()),
        Ok(Some(n)) => Err(NotClosed::Unconfirmed(format!(
            "{n} commit(s) not on {base}"
        ))),
        Ok(None) => Err(NotClosed::Unconfirmed("not comparable".to_owned())),
        Err(e) => Err(NotClosed::Unconfirmed(e.to_string())),
    }
}

/// What [`close_obsolete`] closes and with which evidence.
#[derive(Debug, Clone, Copy)]
pub struct Obsolete<'a> {
    /// The issue.
    pub number: u64,
    /// Gitoodo's branch prefix (`gitoodo`): its pull request for the issue comes from
    /// `<branch_prefix>/<number>-…`.
    pub branch_prefix: &'a str,
    pub base: &'a str,
    /// The commit the resolver named.
    pub commit: &'a str,
    /// The note with the evidence, posted before closing.
    pub note: &'a str,
    /// Marks an earlier note of the same run, which is edited instead.
    pub marker: &'a str,
}

/// Closes issue `number` of `repo` as done by `commit` on `base`: confirms the commit there,
/// posts `note` (or edits the earlier comment holding `marker`), closes the issue, then closes
/// Gitoodo's own open pull requests for it (from its branch `<branch_prefix>/<number>-…` and
/// closing the issue; a person's stay) and removes `stalled`. Returns the
/// pull requests it closed; one that would not close is skipped (the issue is closed anyway).
///
/// # Errors
/// [`NotClosed`] when the commit is not confirmed, the note cannot be posted, or the issue cannot
/// be closed; nothing after the failed step happens.
pub async fn close_obsolete(
    forge: &dyn ForgeAdapter,
    repo: &Repo,
    close: &Obsolete<'_>,
) -> Result<Vec<u64>, NotClosed> {
    let Obsolete {
        number,
        branch_prefix,
        base,
        commit,
        note,
        marker,
    } = *close;
    confirm_on_base(forge, repo, base, commit).await?;
    let kind = IssueKind::Issue;
    let earlier = forge
        .list_comments(repo, number, kind)
        .await
        .map_err(NotClosed::Note)?
        .into_iter()
        .find(|c| c.body.contains(marker));
    match earlier {
        Some(c) => forge.edit_comment(repo, number, kind, c.id, note).await,
        None => forge
            .post_comment(repo, number, kind, note)
            .await
            .map(|_| ()),
    }
    .map_err(NotClosed::Note)?;
    forge
        .close_issue(repo, number, kind)
        .await
        .map_err(NotClosed::Close)?;
    let own = forge.open_pulls(repo).await.unwrap_or_default();
    let mut closed = Vec::new();
    for pull in own.iter().filter(|p| {
        p.linked_issues.contains(&number)
            && dispatcher_branch(&p.head_branch, branch_prefix, number)
    }) {
        match forge.close_issue(repo, pull.number, IssueKind::Pull).await {
            Ok(()) => closed.push(pull.number),
            Err(err) => {
                tracing::warn!(event = "resolver.close_failed", pull = pull.number, error = %err, "the obsolete issue's pull request could not be closed");
            }
        }
    }
    if let Err(err) = forge
        .remove_label(repo, number, kind, catalog::STALLED)
        .await
    {
        tracing::debug!(event = "resolver.label_failed", error = %err, "stalled not removed from the closed issue");
    }
    Ok(closed)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{
        ChecksState, Comment, Issue, IssueQuery, LabelCount, Mergeable, PullStatus, User,
    };
    use async_trait::async_trait;
    use std::sync::Mutex;

    /// A forge whose base head contains `on_base` only; records what was written.
    struct Fake {
        on_base: &'static str,
        comments: Vec<Comment>,
        pulls: Vec<PullStatus>,
        log: Mutex<Vec<String>>,
    }

    fn repo() -> Repo {
        Repo {
            full_name: "o/r".into(),
            owner: "o".into(),
            size_kb: None,
            forge_id: 1,
            html_url: "http://x/o/r".into(),
        }
    }

    fn pull(number: u64, branch: &str) -> PullStatus {
        PullStatus {
            number,
            title: String::new(),
            html_url: String::new(),
            linked_issues: vec![7],
            checks: ChecksState::None,
            failed_checks: Vec::new(),
            mergeable: Mergeable::Unknown,
            updated_at: None,
            author: String::new(),
            by_orchestrator: false,
            author_gone: false,
            outside_care: false,
            orphan: None,
            body: String::new(),
            labels: Vec::new(),
            head_branch: branch.into(),
            draft: false,
            fork: false,
        }
    }

    fn fake(comments: Vec<Comment>) -> Fake {
        Fake {
            on_base: "aaaaaaa",
            comments,
            // Gitoodo's branch for #7, a person's branch closing #7, Gitoodo's for #70.
            pulls: vec![
                pull(11, "gitoodo/7-fix-it"),
                pull(12, "alice/fix-7"),
                pull(13, "gitoodo/70-other"),
            ],
            log: Mutex::new(Vec::new()),
        }
    }

    #[async_trait]
    impl ForgeAdapter for Fake {
        async fn branch_head(&self, _: &Repo, b: &str) -> Result<Option<String>, ForgeError> {
            Ok((b == "dev").then(|| "ffffffff".to_owned()))
        }
        async fn commits_ahead(
            &self,
            _: &Repo,
            _: &str,
            head: &str,
        ) -> Result<Option<u64>, ForgeError> {
            Ok(Some(u64::from(head != self.on_base)))
        }
        async fn current_user(&self) -> Result<User, ForgeError> {
            unreachable!()
        }
        async fn missing_scopes(&self) -> Result<Vec<String>, ForgeError> {
            unreachable!()
        }
        async fn list_repos(&self) -> Result<Vec<Repo>, ForgeError> {
            unreachable!()
        }
        async fn list_issues(&self, _: &Repo, _: &IssueQuery) -> Result<Vec<Issue>, ForgeError> {
            unreachable!()
        }
        async fn get_issue(&self, _: &Repo, _: u64, _: IssueKind) -> Result<Issue, ForgeError> {
            unreachable!()
        }
        async fn list_comments(
            &self,
            _: &Repo,
            _: u64,
            _: IssueKind,
        ) -> Result<Vec<Comment>, ForgeError> {
            Ok(self.comments.clone())
        }
        async fn post_comment(
            &self,
            _: &Repo,
            n: u64,
            _: IssueKind,
            body: &str,
        ) -> Result<Comment, ForgeError> {
            self.log.lock().unwrap().push(format!("post {n} {body}"));
            Ok(self.comments.first().cloned().unwrap_or(Comment {
                id: 1,
                author: String::new(),
                body: body.into(),
                created_at: time::OffsetDateTime::UNIX_EPOCH,
                html_url: String::new(),
            }))
        }
        async fn edit_comment(
            &self,
            _: &Repo,
            n: u64,
            _: IssueKind,
            id: u64,
            body: &str,
        ) -> Result<(), ForgeError> {
            self.log
                .lock()
                .unwrap()
                .push(format!("edit {n}/{id} {body}"));
            Ok(())
        }
        async fn close_issue(&self, _: &Repo, n: u64, kind: IssueKind) -> Result<(), ForgeError> {
            self.log.lock().unwrap().push(format!("close {kind:?} {n}"));
            Ok(())
        }
        async fn remove_label(
            &self,
            _: &Repo,
            n: u64,
            _: IssueKind,
            label: &str,
        ) -> Result<(), ForgeError> {
            self.log
                .lock()
                .unwrap()
                .push(format!("unlabel {n} {label}"));
            Ok(())
        }
        async fn open_pulls(&self, _: &Repo) -> Result<Vec<PullStatus>, ForgeError> {
            Ok(self.pulls.clone())
        }
        async fn label_counts(
            &self,
            _: &Repo,
            _: &[String],
        ) -> Result<Vec<LabelCount>, ForgeError> {
            unreachable!()
        }
    }

    #[tokio::test]
    async fn only_a_commit_on_the_base_closes_the_issue_and_gitoodos_own_pull() {
        let close = |f, commit| async move {
            let f: &Fake = f;
            let close = Obsolete {
                number: 7,
                branch_prefix: "gitoodo",
                base: "dev",
                commit,
                note: "note",
                marker: "<!-- m -->",
            };
            let got = close_obsolete(f, &repo(), &close).await;
            (got, f.log.lock().unwrap().clone())
        };
        // Not on the base: nothing is written.
        let f = fake(Vec::new());
        let (got, log) = close(&f, "bbbbbbb").await;
        assert!(matches!(got, Err(NotClosed::Unconfirmed(_))), "{got:?}");
        assert!(log.is_empty(), "{log:?}");
        // On the base: evidence first, then the issue, then only Gitoodo's pull for #7.
        let f = fake(Vec::new());
        let (got, log) = close(&f, "aaaaaaa").await;
        assert_eq!(got.unwrap(), vec![11]);
        assert_eq!(
            log,
            [
                "post 7 note",
                "close Issue 7",
                "close Pull 11",
                &format!("unlabel 7 {}", catalog::STALLED),
            ]
        );
        // An earlier note of this run is edited, not posted again.
        let earlier = Comment {
            id: 5,
            author: String::new(),
            body: "old <!-- m -->".into(),
            created_at: time::OffsetDateTime::UNIX_EPOCH,
            html_url: String::new(),
        };
        let f = fake(vec![earlier]);
        let (_, log) = close(&f, "aaaaaaa").await;
        assert_eq!(log[0], "edit 7/5 note");
    }
}
