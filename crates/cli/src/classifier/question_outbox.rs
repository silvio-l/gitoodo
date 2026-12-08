//! Durable, issue-keyed needs-human requests. Only the classifier drains this database.
use super::{Inner, Shared, lock, mark_asked};
use crate::state::{FileId, file_lost};
use gitoodo_core::service_rpc::{Flag, Reply, Request};
use rusqlite::{Connection, params};
use std::path::{Path, PathBuf};
use std::time::Duration;

pub(super) const MAX_PENDING_PER_REPO: u32 = 1024;
/// How long a queued label may keep failing before it is reported and dropped. Some
/// `configuration_error`s are permanent although the configuration still allows the write (a
/// repository renamed, deleted or no longer accessible), so retries need an end.
pub(super) const MAX_DEFERRAL_SECS: i64 = 24 * 60 * 60;

type Pending = (String, String, u64, i64, i64);

fn now_secs() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_secs()).unwrap_or(i64::MAX))
}

const FILE_NAME: &str = "question-outbox.sqlite";

pub(super) struct Outbox(Connection, PathBuf, Option<FileId>);

impl Outbox {
    pub(super) fn open(dir: &Path) -> rusqlite::Result<Self> {
        let path = dir.join(FILE_NAME);
        let db = Connection::open(&path)?;
        db.execute_batch(
            "CREATE TABLE IF NOT EXISTS pending (
            account TEXT NOT NULL, repo TEXT NOT NULL, issue BLOB NOT NULL,
            queued_at INTEGER NOT NULL,
            PRIMARY KEY(account, repo, issue))",
        )?;
        let id = FileId::of(&path);
        Ok(Self(db, path, id))
    }

    /// Opens the database again when its file was deleted or replaced while the connection was
    /// open (writes would go to the unlinked inode). Queued labels of the lost file are gone.
    pub(super) fn reopen_if_lost(&mut self) {
        if !file_lost(&self.1, self.2) {
            return;
        }
        tracing::warn!(
            event = "classifier.question_outbox_reopen",
            "question outbox file was removed or replaced; opening it again"
        );
        let dir = self.1.parent().unwrap_or(Path::new("."));
        match Self::open(dir) {
            Ok(fresh) => *self = fresh,
            Err(e) => tracing::error!(event = "classifier.question_outbox_error", error = %e),
        }
    }

    pub(super) fn pending(&self) -> rusqlite::Result<Vec<Pending>> {
        self.0
            .prepare("SELECT account, repo, issue, rowid, queued_at FROM pending")?
            .query_map([], |r| {
                Ok((
                    r.get(0)?,
                    r.get(1)?,
                    u64::from_be_bytes(r.get(2)?),
                    r.get(3)?,
                    r.get(4)?,
                ))
            })?
            .collect()
    }

    pub(super) fn overlay(&self, model: &mut super::ReadModel) -> rusqlite::Result<()> {
        for (account, repo, issue, _, _) in self.pending()? {
            mark_asked(model, &account, &repo, issue);
        }
        Ok(())
    }
}

fn mark(inner: &mut Inner, account: &str, repo: &str, issue: u64) {
    mark_asked(&mut inner.model, account, repo, issue);
    if let Some(model) = &mut inner.kept {
        mark_asked(model, account, repo, issue);
    }
}

fn check_writable(dir: &Path, account: &str, repo: &str) -> Result<(), String> {
    let config = gitoodo_core::orchestration::config::Config::load(dir)?;
    if !config.repo(account, repo).is_some_and(|r| r.state.writes()) {
        return Err(format!("repository {repo} is not configured for writes"));
    }
    let settings = super::load_settings(dir)
        .map_err(|e| e.to_string())?
        .settings;
    if !settings.accounts.iter().any(|a| a.id == account) {
        return Err(format!("account {account} is not configured"));
    }
    if settings
        .disabled_repos
        .iter()
        .any(|r| r.account_id == account && r.full_name == repo)
    {
        return Err(format!("repository {repo} is disabled"));
    }
    Ok(())
}

pub(super) fn accept(shared: &Shared, account: &str, repo: &str, issue: u64) -> Reply {
    if let Err(message) = check_writable(&shared.config_dir, account, repo) {
        return Reply::Rejected {
            code: "configuration_error".into(),
            message,
        };
    }
    let mut inner = lock(&shared.inner);
    inner.outbox.reopen_if_lost();
    // Replacing a pending row allocates a new rowid even for the same issue.
    match inner.outbox.0.execute(
        "INSERT OR REPLACE INTO pending (account, repo, issue, queued_at) SELECT ?1, ?2, ?3, ?5
         WHERE (SELECT count(*) FROM pending WHERE account=?1 AND repo=?2) < ?4
            OR EXISTS (SELECT 1 FROM pending WHERE account=?1 AND repo=?2 AND issue=?3)",
        params![
            account,
            repo,
            issue.to_be_bytes(),
            MAX_PENDING_PER_REPO,
            now_secs()
        ],
    ) {
        Ok(0) => Reply::Rejected {
            code: "outbox_full".into(),
            message: format!("question outbox for {repo} is full"),
        },
        Ok(_) => {
            shared.question_ready.notify_one();
            Reply::Flagged
        }
        Err(e) => Reply::Rejected {
            code: "outbox_error".into(),
            message: e.to_string(),
        },
    }
}

pub(super) async fn drain<F: Future<Output = Reply>>(
    shared: &Shared,
    deliver: impl Fn(Request) -> F,
) -> rusqlite::Result<()> {
    drain_at(shared, now_secs(), deliver).await
}

pub(super) async fn drain_at<F: Future<Output = Reply>>(
    shared: &Shared,
    now: i64,
    deliver: impl Fn(Request) -> F,
) -> rusqlite::Result<()> {
    let pending = {
        let mut inner = lock(&shared.inner);
        inner.outbox.reopen_if_lost();
        inner.outbox.pending()?
    };
    for (account, repo, issue, rowid, queued_at) in pending {
        let reply = deliver(Request::Flag {
            account_id: account.clone(),
            repo: repo.clone(),
            issue,
            flag: Flag::NeedsHuman,
        })
        .await;
        let expired = now.saturating_sub(queued_at) >= MAX_DEFERRAL_SECS;
        if reply != Reply::Flagged
            && (expired || refused(&shared.config_dir, &account, &repo, &reply))
        {
            // The asker got `Flagged` already: this is the only report that the label is missing.
            tracing::warn!(
                event = gitoodo_core::logging::question::FLAG_FAILED,
                component = "question",
                issue = %format!("{account}/{repo}#{issue}"),
                question_id = "",
                attempts = 1,
                error = ?reply,
                expired,
                "queued needs-human was refused or kept failing; add the label by hand"
            );
        } else if reply != Reply::Flagged {
            tracing::warn!(event = "classifier.question_delivery_deferred", %account, %repo, issue, ?reply, "queued label will be retried");
            continue;
        }
        let mut inner = lock(&shared.inner);
        if reply == Reply::Flagged {
            mark(&mut inner, &account, &repo, issue);
        }
        inner.outbox.0.execute(
            "DELETE FROM pending WHERE account=?1 AND repo=?2 AND issue=?3 AND rowid=?4",
            params![account, repo, issue.to_be_bytes(), rowid],
        )?;
    }
    Ok(())
}

/// Whether `reply` refuses the queued label for good. `configuration_error` also stands for a
/// forge or keychain that could not be read (`work::answer` turns every error into it), so it
/// is final only while the configuration really no longer allows the write.
fn refused(dir: &Path, account: &str, repo: &str, reply: &Reply) -> bool {
    match reply {
        Reply::Rejected { code, .. } if code == "configuration_error" => {
            check_writable(dir, account, repo).is_err()
        }
        reply => gitoodo_core::service_rpc::final_rejection(reply),
    }
}

pub(super) async fn run(shared: Shared) {
    loop {
        if let Err(e) = drain(&shared, |request| {
            crate::work::answer(request, &shared.config_dir, &shared.writer)
        })
        .await
        {
            tracing::error!(event = "classifier.question_outbox_error", error = %e);
        }
        tokio::select! {
            () = shared.question_ready.notified() => {},
            () = tokio::time::sleep(Duration::from_secs(30)) => {},
        }
    }
}
