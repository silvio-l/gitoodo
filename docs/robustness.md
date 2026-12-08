# Robustness: one failing item never stops the others

Gitoodo works over many accounts, repositories and issues at once. A single broken item (a
repository that answers 500, a call the adapter does not support (501), a reply that does not
decode, a timeout, a renamed or deleted repository) must never stall the rest.

## The rule

Every loop over accounts, repositories or issues:

1. **Isolates each item.** No `?` on a per-item result inside the loop and no
   `collect::<Result<…>>` or `try_join_all` over items. Handle the error at the item.
2. **Logs the item with its reason** as `warn`, naming the repository (and issue). No tokens or
   other secrets go into the text.
3. **Counts it** in the round's summary (for example `classifier.cycle` `errors`).
4. **Retries it next round.** Nothing is cached as "broken". The loop's own interval and backoff
   handle the retry.
5. **Fails as a whole only when every item failed.** Then the account itself is unreachable. The
   caller reports that and backs off.

Persistent per-repo failures are shown at the repo, not swallowed, and never as a fault of the
whole classifier. The read model carries `poll_error` (the forge's reason, for logs and
"unknown" causes) and `poll_problem` (what it means for the user). The sidebar (row label, the
"!" mark's tooltip, the row menu) and the board name the cause and the way out:

| `poll_problem`  | Shown                                             | Way out                          |
| --------------- | ------------------------------------------------- | -------------------------------- |
| `worker_access` | "Aktiv · Worker-Konto {login} hat keinen Zugriff" | "Zugriff geben" (one click)      |
| `repo_access`   | "Aktiv · Repository nicht erreichbar (…)"         | retry; fix the repo on the forge |
| `forge_server`  | "Aktiv · Forge meldet einen Serverfehler, …"      | retried every poll               |
| `network`       | "Aktiv · Forge nicht erreichbar, …"               | retried every poll               |
| `other`         | "Aktiv · Abruf fehlgeschlagen: {reason}"          | retry                            |

`worker_access` means the separate worker account (#764) gets 404 or 403 for the repo while the
user's own account reads it, typically a repository created on the forge after the worker
account was set up. "Zugriff geben" calls `grant_worker_access` with that repo only.

So that it rarely gets that far, switching the autopilot on in a repository (the switch in the
sidebar and the repository view, Settings → Repos, the setup assistant) prepares the repository
on the forge (`prepare_repo`, `gitoodo_core::orchestration::prepare`, #380): when a separate worker
account cannot write there yet and the user's own account has admin rights in that repository, it
gives the worker write access to that repository only (the same grant as "Zugriff geben", plus the
merge allowlist on Forgejo/Gitea; on GitHub the worker's token accepts the invitation), and it
creates the catalog labels the repository lacks (labels under an older name count as present).
Without admin rights nothing is tried and a note names the way out ("ask someone with admin rights
to add {login} with write access"), as does "Zugriff geben"; without write access the missing
labels are named instead of tried. Branch protection, required checks and the merge style stay the
user's choice (#367). Nothing is shown when everything was there already. Repositories are only
read until the user switches them on, so a newly discovered repository is prepared once it is.

The classifier records an account error (activity, `StatusReply.errors`, the status page's
"Klassifizierer" banner) only when every repo it read failed for a reason outside the repos
(forge down, server errors), never for a single repo or for missing access to one.

Below the repo, one issue never fails the repo: a forge that refuses an asked login as
assignee (Forgejo answers 500 "user does not exist" for a deleted account) gets the asked people
one by one, the refused login is left out and not offered again for six hours
(`classifier.assignee_skipped`); the issue still waits with `needs-human`.

`gitoodo_core::isolation::RepoIsolation` implements steps 1, 2 and 5 for a loop. Use it for new
loops.

## Where it is enforced

| Loop                                                    | Place                                                                             | Test                                                                                                           |
| ------------------------------------------------------- | --------------------------------------------------------------------------------- | -------------------------------------------------------------------------------------------------------------- |
| Classifier poll per repo (write pass, read, read model) | `crates/cli/src/classifier.rs` `poll_repos`                                       | `a_failing_repo_never_stops_the_other_repos_of_its_account`                                                    |
| Classifier repos polled side by side (#1422)            | `crates/cli/src/classifier.rs` `poll_repos` (`PARALLEL_REPOS`)                    | `repos_go_at_once_and_each_is_published_when_read`, `at_most_the_bound_of_repos_go_at_once`                    |
| Classifier reconcile per issue (#872)                   | `crates/core/src/orchestration/hygiene.rs` `reconcile` (`classifier.issue_error`) | `orchestration::tests::one_refused_issue_never_stops_the_reconcile_of_the_others`                              |
| Classifier: an asked login the forge does not know      | `crates/core/src/orchestration/hygiene.rs` `reconcile_assignee`                   | `orchestration::tests::an_unknown_asked_login_is_left_out_instead_of_failing_the_issue`                        |
| Classifier: repo failures stay at the repo              | `crates/cli/src/classifier.rs` `poll_repos` (`poll_problem`, `all_failed`)        | `a_repo_the_worker_account_cannot_see_names_the_missing_access`, `only_every_repo_failing_reports_the_account` |
| Orchestrator `next` / `done` across repos               | `crates/core/src/orchestration/mod.rs`                                            | `orchestration::tests::a_failing_repo_never_stops_dispatch_or_completion_in_the_others`                        |
| Orchestrator targets (accounts, repos)                  | `crates/cli/src/work.rs` `targets`                                                | `isolation::tests` (shared rule)                                                                               |
| App sync: questions per repo                            | `crates/core/src/sync/questions.rs`                                               | `a_failing_repo_never_hides_the_questions_of_the_others`                                                       |
| App sync: dashboard counts per repo                     | `crates/core/src/sync/dashboard.rs`                                               | `tests/dashboard.rs` `a_failing_repo_never_hides_the_other_rows`                                               |
| Dispatcher per issue (host, lease, start, merge)        | `crates/cli/src/dispatcher.rs`: each issue is flagged on its own                  | existing dispatcher tests                                                                                      |
| Dispatcher hygiene (sweep, recovery) per repo           | `crates/cli/src/dispatcher_hygiene.rs`, `recover_pulls` loop                      | existing tests                                                                                                 |
| Orphan reset per account and issue (#337)               | `src-tauri/src/orphans.rs` `reset_orphans`: each issue gets its own outcome       | `orchestration::orphans::tests` (label change only)                                                            |
| Dispatcher requeue of dead local leases (#337)          | `crates/cli/src/dispatcher.rs` `requeue_released`: one flag per issue             | existing dispatcher tests                                                                                      |

## Self-healing services (#871)

Both background services report a heartbeat: the dispatcher after every push round (every 5 s,
`DispatcherStatus.last_round`), the classifier after every poll (`gitoodo_core::watchdog`). The
health page shows the heartbeat as "last active", so an idle service never reads as stale.

A watchdog thread outside the async runtime checks the heartbeat every 30 s. When the main loop
has not finished a round for 15 minutes (dispatcher) or 45 minutes (classifier), the service is
hung, not idle: it logs `service.watchdog_restart` with the silent time, the step the loop was in
(`step`: `push`, `event`, `gate`, `remote`, `chores`, `merging`, `start` …) and, before it exits
with code 75, a sample of every thread's stack (`stacks`: `hang-<service>-<unix time>.txt` in the
log folder; `sample` on macOS, `eu-stack` or `gdb` on Linux, at most 20 s), so the next hang names
the call it waits in.
Its service manager restarts it (launchd `KeepAlive`, the scheduled task's restart on failure). A
process started by hand or by the app only logs `service.watchdog_hung`; nothing would restart it.

## A forge on the local network on macOS

macOS lets an app reach devices on the local network only after the user allowed it (Local
Network privacy), and asks again after some updates. The service itself reaches the forge, but
the `git` children it starts were refused at once ("Failed to connect … after 1 ms") while the
question was open: no copy for a worker machine, no worktree, no start anywhere. Every
token-carrying git call (`gitoodo_core::token_git`) to a forge on the local network (private,
link-local or unique-local address) therefore goes through a relay of the calling process on
`127.0.0.1` (`gitoodo_core::lan_relay`): git uses it as its HTTP proxy and the relay opens the
connection from the process that may. The relay connects only to that forge and answers only a
random proxy login of its process, passed in the git child's environment; `https` stays
end-to-end through `CONNECT`. Not on Linux and Windows, not for forges on the internet and not
when the service has a proxy of its own (`HTTPS_PROXY` and the like).

The search for the agents' programs never looks below `/home` or `/net` on macOS, also when the
login shell's `PATH` names them (a shell profile shared with Linux adds Linux Homebrew): there
they are automounted folders, and each look waited on the automounter (about 50 ms, longer when
it hangs), which held up the dispatcher's rounds for seconds. A home folder that lies there
itself is still searched.

## Workers outlive an update (#965)

An update or restart of the app or the dispatcher never ends a running worker: each runs under its
own detached host, and the next dispatcher re-attaches to it, or resumes the agent's session in the
kept worktree when the host is gone. One run that cannot be taken over is dropped on its own and
never holds up the others. See `docs/orchestrator/dispatcher.md` ("Workers survive an update").

## Emergency stop

The emergency stop (`halted`, `docs/orchestrator/dispatcher.md`) is checked once per round, not
per item: the classifier's write pass (`Writer::reconcile`) and the dispatcher's `next`, merge,
cleanup and automation ticks return early while it is set. Reads continue, so one halt never
hides a repo's state.

## Forge wrappers

A wrapper around `ForgeAdapter` (such as `forge::audit::AuditedAdapter`) must forward **every**
trait method. A method it forgets falls back to the trait default, "not supported by this
adapter" (501). That is how one repository's milestone creation stopped a whole account's poll
(#337). `forge::audit::tests::every_adapter_method_is_forwarded` checks this for the audit wrapper.

## Recovery after a forge write loses its reply

| Write path                        | Identity available to the caller                 | How the caller finds an earlier effect                                                                                    |
| --------------------------------- | ------------------------------------------------ | ------------------------------------------------------------------------------------------------------------------------- |
| Split issues and parent summary   | Parent and part index, summary marker            | The split reads existing parts and the parent's comments before creating missing objects.                                 |
| Worker follow-up                  | Normalized title and origin footer               | The open-issue listing rejects a duplicate title. The back-reference is a separate comment.                               |
| Worker question                   | Question block ID within the issue               | `post_block` compares parsed IDs across the issue's comments before posting.                                              |
| Lease completion                  | Lease ID and ID of the claim comment             | `Writer::done` reads trusted leases. A lost edit reply returns an error. The next round sees the completed lease.         |
| Resolver closure note             | Run marker in the issue comment                  | `close_obsolete` reads the comments and edits the earlier note. A failed listing stops the operation.                     |
| New PR                            | Repository, source and target branch             | The adapter reconciles an uncertain create against branch pulls and reads the matching PR.                                |
| Generic comment or issue creation | Target and payload fingerprint in process memory | The adapter checks the account's comments or issues after an uncertain error and again before repeating the same payload. |
| Status label                      | Issue and desired label membership               | The writer compares the loaded label set with the requested status.                                                       |
| Release and tag                   | Tag name and target commit                       | `ensure_release` reads the tag and release before creation and reuses an existing release.                                |

`forge_once` exercises the three creating adapter methods against Forgejo/Gitea, GitHub and
GitLab HTTP fixtures. It counts writes and objects independently and checks request counts on
the successful path. `lost_completion_edit_reply_keeps_one_lease_comment` exercises the lease
completion caller across two rounds. A look before the repeat that fails uncertainly or is rate limited writes nothing; one the forge
refuses clearly (for example a forbidden listing) lets the write go ahead and answer for itself.
The adapter journal loses pending operations on restart.
A payload fingerprint also changes if a caller regenerates a deadline or timestamp between
rounds. The adapter tests use the same payload across rounds.

Disabling the pending-key lookup in `forge::once::once` makes
`a_lost_reply_and_the_next_round_leave_exactly_one_object` fail on the Gitea comment
case with two stored comments where it expects one.

## Leases checked in every order

That one issue never has two workers acting for it, and that a late delivery of an older
attempt never lands, is checked by a model check over every order of the lease and dispatch
steps, not only by single test paths: see [`verification.md`](verification.md).
