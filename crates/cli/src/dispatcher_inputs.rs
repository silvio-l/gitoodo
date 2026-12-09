//! Local inputs on the dispatcher's side (`docs/orchestrator/inputs.md`): the files an issue
//! names that git does not carry are looked up in this computer's working copy, copied into a
//! local worker's worktree or sent to the worker machine before its worker starts. When that is
//! not possible the issue runs on this computer, which has them, instead of a worker asking a
//! person to copy files.

use super::{Dispatcher, LOCAL, Meta, Target, home};
use gitoodo_core::forge_language::Locale;
use gitoodo_core::inputs::{self, Resolved};
use gitoodo_core::logging::run::{RunRef, Step};
use gitoodo_core::orchestration::config::Config;
use gitoodo_core::repository_instructions::{self, Instructions};

impl Dispatcher {
    pub(super) async fn repository_guidance(
        &self,
        config: &Config,
        meta: &Meta,
        target: &Target,
        pull: Option<u64>,
        locale: Locale,
    ) -> String {
        let instructions = async {
            let branch = match pull {
                Some(pull) => Some(self.pull_base(target, pull).await?),
                None => target.target_branch_of(meta.work()).await,
            };
            let copy = self.local_copy(config, &meta.account_id, &meta.repo).await;
            let adapter = target.adapter.as_ref();
            let repo = &target.repo;
            let copy = repository_instructions::verified_working_copy(adapter, repo, copy)
                .await
                .map_err(|error| error.to_string())?;
            repository_instructions::for_branch(adapter, repo, branch.as_deref(), copy.as_ref())
                .await
                .map_err(|error| error.to_string())
        }
        .await;
        match instructions {
            Ok(instructions) => instructions.prompt(locale),
            Err(error) => {
                tracing::warn!(issue = %meta.key, %error, "could not read repository guidance");
                format!(
                    "{}\nRepository-specific guidance could not be loaded. Check the repository's rules before changing tests or CI.",
                    Instructions::default().prompt(locale)
                )
            }
        }
    }

    /// The local inputs `body` names and the repository's list of files for every worktree
    /// (#1583), found in this computer's working copy of `meta`'s repository and the agents'
    /// session folders. A worker here gets every file; a worker machine at most
    /// [`inputs::MAX_TOTAL_BYTES`] (more is `too_large`).
    pub(super) async fn local_inputs(
        &self,
        config: &Config,
        meta: &Meta,
        body: &str,
        local: bool,
    ) -> Resolved {
        let named = inputs::named(body);
        let mut listed = config.worktree_files(&meta.account_id, &meta.repo);
        let listed_count = listed.len();
        let copy = self.local_copy(config, &meta.account_id, &meta.repo).await;
        // Rules the repository keeps only locally reach every worker too (#2509).
        let at = copy.clone();
        let context = tokio::task::spawn_blocking(move || inputs::ignored_context_files(&at))
            .await
            .unwrap_or_default();
        for name in context {
            if !listed.contains(&name) {
                listed.push(name);
            }
        }
        let provision = self.checkout_provision(config, meta).await;
        if named.is_empty() && listed.is_empty() {
            let mut resolved = Resolved::default();
            resolved.add_checkout(provision);
            return resolved;
        }
        let limit = if local {
            u64::MAX
        } else {
            inputs::MAX_TOTAL_BYTES
        };
        let mut resolved = tokio::task::spawn_blocking(move || {
            inputs::resolve_listed(&copy, &home(), &named, &listed, limit, &|key| {
                std::env::var(key).ok()
            })
        })
        .await
        .unwrap_or_default();
        if local {
            // Only the file count can cut a local set; a worker here may read the rest itself.
            resolved.too_large = false;
        }
        resolved.add_checkout(provision);
        if resolved.has_inputs() {
            tracing::info!(event = "dispatch.inputs_found", issue = %meta.key, listed = listed_count, files = resolved.entries.len(), bytes = resolved.total, left_out = resolved.secret.len(), too_large = resolved.too_large, "the issue names local inputs");
        }
        resolved
    }

    /// The repository's checkout files (`gitoodo_core::checkout_files`) resolved on this
    /// computer. A source that is missing here is logged (paths only) and notified once per
    /// dispatcher run and path; the worker starts without it and its brief says so.
    pub(super) async fn checkout_provision(
        &self,
        config: &Config,
        meta: &Meta,
    ) -> gitoodo_core::checkout_files::Provision {
        let entries = config.checkout_files(&meta.account_id, &meta.repo);
        if entries.is_empty() {
            return gitoodo_core::checkout_files::Provision::default();
        }
        let provision = tokio::task::spawn_blocking(move || {
            gitoodo_core::checkout_files::resolve(&entries, &home())
        })
        .await
        .unwrap_or_default();
        if !provision.missing.is_empty() {
            self.checkout_missing(meta, &provision.missing);
        }
        provision
    }

    /// Places the repository's checkout files in the worktree of `meta` on this computer
    /// (`gitoodo_core::checkout_files::install`). A failure is logged with paths only; the
    /// worker starts and its brief names what is in place.
    pub(super) async fn provide_checkout(&self, config: &Config, meta: &Meta) {
        let provision = self.checkout_provision(config, meta).await;
        if provision.files.is_empty() {
            return;
        }
        let worktree = meta.worktree.clone();
        let files: Vec<(std::path::PathBuf, String)> = provision
            .files
            .iter()
            .map(|f| (f.source.clone(), f.dest.clone()))
            .collect();
        let placed = tokio::task::spawn_blocking(move || {
            gitoodo_core::checkout_files::install(&worktree, &files)
        })
        .await
        .map_err(|e| e.to_string())
        .and_then(|r| r.map_err(|e| e.to_string()));
        match placed {
            Ok(written) => {
                tracing::info!(event = "dispatch.checkout_files_placed", issue = %meta.key, files = provision.files.len(), written, "checkout files placed in the worktree");
            }
            Err(error) => {
                tracing::warn!(event = "dispatch.checkout_files_failed", issue = %meta.key, error = %error, "checkout files not placed in the worktree");
            }
        }
    }

    /// The targets of `meta`'s repository's checkout files when they cover a hand-back for
    /// `tools` with `reason` (`gitoodo_core::checkout_files::covers`); `None` otherwise.
    pub(super) async fn checkout_covers(
        &self,
        config: &Config,
        meta: &Meta,
        tools: &[String],
        reason: &str,
    ) -> Option<Vec<String>> {
        let provision = self.checkout_provision(config, meta).await;
        let dests = provision.dests();
        gitoodo_core::checkout_files::covers(tools, reason, &dests).then_some(dests)
    }

    /// `true` the first time `key` is seen in this dispatcher run.
    pub(super) fn checkout_once(&self, key: &str) -> bool {
        self.checkout_told
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .insert(key.to_owned())
    }

    /// Logs and notifies (once per dispatcher run, repository and path) that sources of the
    /// repository's checkout files are missing on this computer.
    pub(super) fn checkout_missing(&self, meta: &Meta, missing: &[String]) {
        let fresh: Vec<String> = {
            let mut told = self
                .checkout_told
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            missing
                .iter()
                .filter(|m| told.insert(format!("{}\u{1f}{}\u{1f}{m}", meta.account_id, meta.repo)))
                .cloned()
                .collect()
        };
        let files = missing.join(", ");
        tracing::warn!(event = "dispatch.checkout_file_missing", issue = %meta.key, files = %files, "the source of a checkout file is missing on the main machine; the worker starts without it");
        if fresh.is_empty() {
            return;
        }
        gitoodo_core::alerts::emit_checkout_missing(
            &self.state_dir,
            super::alert_place(meta),
            &fresh,
        );
    }

    /// Copies `resolved` into the worktree of `meta` on this computer, made first when missing
    /// (from the forge's branch with `from_forge`, as the run's start would). A failure is logged;
    /// the worker starts and its brief says what to do without them.
    pub(super) async fn place_inputs(
        &self,
        config: &Config,
        meta: &Meta,
        run: &RunRef,
        resolved: Resolved,
        from_forge: bool,
    ) {
        if self
            .ensure_worktree(config, meta, run, from_forge)
            .await
            .is_err()
        {
            // The start reports the worktree's error itself.
            return;
        }
        let step = Step::start("inputs.place", run.clone());
        let worktree = meta.worktree.clone();
        let placed = tokio::task::spawn_blocking(move || inputs::place(&resolved, &worktree))
            .await
            .map_err(|e| e.to_string())
            .and_then(|r| r.map_err(|e| e.to_string()));
        step.result("inputs_failed", &placed);
        match placed {
            Ok(files) => {
                tracing::info!(event = "dispatch.inputs_placed", issue = %meta.key, files, "local inputs copied into the worktree");
            }
            Err(error) => {
                tracing::warn!(event = "dispatch.inputs_failed", issue = %meta.key, error = %error, "local inputs not copied into the worktree");
            }
        }
    }

    /// Sends `resolved` to the worker machine `host` for the worktree `cwd` (its own `~/…` path)
    /// before the spawn, on the start's connection `session` when it has one (#1424). A machine
    /// that cannot take them is [`super::RemoteStart::Inputs`]; one that takes up its update
    /// first is `Held`.
    pub(super) async fn send_inputs(
        &self,
        meta: &Meta,
        host: &str,
        target: &gitoodo_core::orchestration::dispatch::satellite::Link,
        session: Option<&mut gitoodo_core::satellite_client::Session>,
        cwd: &str,
        resolved: &Resolved,
    ) -> Result<(), super::RemoteStart> {
        use gitoodo_core::satellite_copy::CopyError;
        let step = Step::start("inputs.send", meta.run().on(host));
        let owned = resolved.clone();
        let packed = match tokio::task::spawn_blocking(move || inputs::archive::pack(&owned)).await
        {
            Ok(Ok(packed)) => packed,
            Ok(Err(e)) => {
                let why = format!("cannot pack the local inputs: {e}");
                step.fail("inputs_failed", &why);
                return Err(super::RemoteStart::Inputs(why));
            }
            Err(e) => {
                step.fail("inputs_failed", &e.to_string());
                return Err(super::RemoteStart::Inputs(e.to_string()));
            }
        };
        let sent = match session {
            Some(session) => {
                let (reader, writer) = session.io();
                inputs::archive::send(reader, writer, cwd, &packed).await
            }
            None => match gitoodo_core::satellite_client::hello(target).await {
                Ok((mut session, _)) => {
                    let (reader, writer) = session.io();
                    inputs::archive::send(reader, writer, cwd, &packed).await
                }
                Err(e) => Err(CopyError::Failed(e)),
            },
        };
        step.result(
            "inputs_failed",
            &sent.as_ref().map(drop).map_err(ToString::to_string),
        );
        match sent {
            Ok(()) => {
                tracing::info!(event = "dispatch.inputs_sent", issue = %meta.key, host = %host, files = resolved.entries.len(), bytes = packed.size, "local inputs sent to the worker machine");
                Ok(())
            }
            Err(CopyError::Outdated) => Err(super::RemoteStart::Held),
            Err(e) => Err(super::RemoteStart::Inputs(format!(
                "the local inputs did not reach {host}: {e}"
            ))),
        }
    }

    /// The local inputs of an issue body for a run that is not a first start (a resolver run, a
    /// move to another machine, #1585): the brief section to put first, and what to send along to
    /// a worker machine. A set too large for a worker machine is not sent; the section then says
    /// how to hand the issue back.
    pub(super) async fn inputs_for_run(
        &self,
        config: &Config,
        meta: &Meta,
        body: &str,
        local: bool,
    ) -> (String, Option<Resolved>) {
        let resolved = self.local_inputs(config, meta, body, local).await;
        if resolved.is_empty() {
            return (String::new(), None);
        }
        if resolved.too_large {
            tracing::info!(event = "dispatch.inputs_too_large", issue = %meta.key, bytes = resolved.total, "the local inputs are too large for the worker machine; the run starts without them");
            return (
                "## Local inputs\nThe issue names local files on the main machine that are too \
                 large to send here. If the work cannot be done without them, run `gitoodo worker \
                 needs --data PATH --reason \"why\"` and stop."
                    .to_owned(),
                None,
            );
        }
        let section = inputs::prompt_section(&resolved, &self.machine_name(LOCAL));
        (section, Some(resolved))
    }

    /// The issue of `meta` needs local inputs that cannot go to `host`: it goes to this computer,
    /// which has them (`host:` label with this computer's name, as a person would set it), and
    /// its start here ends without a fault.
    pub(super) async fn inputs_to_main_host(
        &self,
        config: &Config,
        meta: &Meta,
        host: &str,
        why: &str,
    ) {
        let machine = self.machine_name(LOCAL);
        tracing::warn!(event = "dispatch.inputs_local", issue = %meta.key, host = %host, to = %machine, reason = %why, "the issue's local inputs cannot go to the worker machine; it runs on this computer");
        self.end_run(meta, "inputs_local");
        self.release_lease(&meta.key);
        let Some(number) = meta.work().issue_number() else {
            return;
        };
        let labelled = match self.target_for(config, &meta.account_id, &meta.repo).await {
            Ok(target) => gitoodo_core::orchestration::needs::apply(
                target.adapter.as_ref(),
                &config.profile,
                &meta.repo,
                number,
                &gitoodo_core::orchestration::needs::Action::UseHost { name: machine },
            )
            .await
            .map(drop)
            .map_err(|e| e.to_string()),
            Err(e) => Err(e),
        };
        if let Err(error) = labelled {
            tracing::warn!(event = "dispatch.inputs_label_failed", issue = %meta.key, error = %error, "the issue's host label was not set");
        }
    }
}
