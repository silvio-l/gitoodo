# Logging

Gitoodo writes a structured log to help explain what happened on a user's machine (for example a
token check that failed, a worker that did not start, or a sync that keeps failing). The app and
every background service (classifier, dispatcher with its worker supervision, satellite) use the
same module (`crates/core/src/logging`) and schema. The log never contains tokens, Authorization
headers, response bodies, or URL paths and queries; servers are logged as `host[:port]` only.

## Location

One folder per user, shared by the app and the services:

| System  | Folder                                                 |
| ------- | ------------------------------------------------------ |
| macOS   | `~/Library/Logs/de.gitoodo.app/`                       |
| Windows | `%LOCALAPPDATA%\de.gitoodo.app\logs\`                  |
| Linux   | `$XDG_STATE_HOME/gitoodo/logs/` (`~/.local/state/...`) |

`GITOODO_LOG_DIR` overrides the folder; with `GITOODO_STATE_DIR` set (tests, isolated runs) it is
`<state>/logs`. The test-access build keeps its own folder under its identifier.

| File                   | Writer                                                                                   |
| ---------------------- | ---------------------------------------------------------------------------------------- |
| `gitoodo.log`          | the app                                                                                  |
| `classifier.jsonl`     | `gitoodo classifier` (also when the app starts it)                                       |
| `dispatcher.jsonl`     | `gitoodo dispatcher`, including the workers it supervises                                |
| `satellite.jsonl`      | `gitoodo satellite` (not the `--stdio` bridge)                                           |
| `worker-host.jsonl`    | Linux: a worker host that ended processes its worker left running (`worker.scope_ended`) |
| `<service>.stderr.log` | stderr of a service (bootstrap errors, a crash before logging started)                   |
| `runs/<run_id>/…`      | terminal transcript of one worker run (see [Worker transcripts](#worker-transcripts))    |

On Linux, `worker.scope_cleanup_failed` names the scope when SIGKILL could not be delivered.

Each process owns its file through a sidecar lock (`<file>.lock`). A second process of the same
kind (for example a classifier service waiting for the app's classifier) writes
`<name>-<pid>.<ext>` instead, so two processes never rotate one file.

Each line is one JSON object (schema `v` 2):

```json
{
  "v": 2,
  "ts": "2026-11-16T11:00:11.175Z",
  "seq": 12,
  "level": "warn",
  "proc": "dispatcher",
  "pid": 4711,
  "component": "dispatch",
  "event": "dispatch.host_wait",
  "cid": null,
  "run_id": null,
  "issue": "owner/repo#42",
  "span": null,
  "audit": false,
  "msg": "waiting for a host; no matching host can take it",
  "ctx": { "host": "mac-mini", "reason": "offline" }
}
```

- `ts`: UTC, RFC 3339 with milliseconds. `seq`: line number within the process, so gaps show
  dropped lines.
- `proc`: `app`, `classifier`, `dispatcher` or `satellite`; `pid` the process ID.
- `event`: stable name; service events are dotted (`<area>.<what>`), app events keep their
  earlier names. `msg` is human text, never parsed.
- `cid` is a correlation ID: every line of one sync run (or one command) shares it. A `cid`
  field on an event (a classifier decision the dispatcher refers to) is lifted out of `ctx`.
- `run_id`, `issue` and `span` are top-level for every line (`null` when unknown): a field of that
  name on an event is lifted out of `ctx`. `run_id` and `span` are reserved for timed worker runs
  (see [Runs and steps](#runs-and-steps)).
- `ctx` holds the remaining typed fields (at most 32), each redacted.

## Levels

| Level   | Meaning                                                                                  |
| ------- | ---------------------------------------------------------------------------------------- |
| `error` | Unrecoverable failure the user relies on (token check failed, keychain write failed)     |
| `warn`  | Failed, but retried or carried on (sync failed, integration error, keychain read failed) |
| `info`  | State changes (sync finished, settings changed, audit events)                            |
| `debug` | Detail (sync started, every keychain access)                                             |

Dependencies log only `warn` and `error`.

## Rotation, budget and retention

- **Per file:** 5 MiB, then the file becomes `<file>.1` (older generations shift, beyond `.3` they
  are deleted): at most 4 files and 20 MiB per process. A line that would not fit after a failed
  rotation is dropped rather than written past the cap (on Windows a file held open by a viewer
  cannot be renamed; Gitoodo then copies and empties it, and if that fails too it drops lines and
  retries after 30 s). The next written line reports the count as `dropped_line`.
- **Whole folder:** a disk budget, default 75 MiB (setting `log_budget_mb`, 20–500), covering
  every log and stderr file in the folder and one level of subfolders. Files older than 14 days
  (setting `log_max_age_days`, 1–90) are deleted. When the folder is over budget, the oldest files
  that no running process writes are deleted first. `*.stderr.log` files are emptied above 1 MiB.
- **When:** at the start of every process and every 6 h after (`log.cleanup` names what was
  removed). Files of a running process are never deleted; their size is bounded by the per-file
  cap.

`gitoodo diagnose` shows the folder's size against the budget.

## Service events

| Area                              | Events                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                          |
| --------------------------------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| every service                     | `service.started` (`version`), `service.stopped`, `service.fatal` (`error`), `panic` (`location`), `log.cleanup`, `service.binary_replaced` (`component`, `installed`, `running`; macOS: its program was replaced on disk, the service ends so launchd starts the new one, #2068), `service.watchdog_restart` (error; `silent_secs`, `step`: the main-loop step under way, `stacks`: the `hang-<service>-<unix>.txt` thread sample in the log folder, #2105)                                                                                                                                                                                                                                                                                                                                    |
| classifier (polls)                | `classifier.cycle` (`duration_ms`, `accounts`, `repos`, `errors`, `forge_requests`, `forge_cached`, `forge_not_modified`, `forge_failures`, `forge_not_found`, `forge_rate_limited`, `forge_retry_wait_ms`, `forge_p50_ms`, `forge_p95_ms`, `forge_max_ms`; #1422: `first_publish_ms` until the first repository reached the dispatcher, `triage_ms`, `reconcile_ms`, `fetch_ms`, `collect_ms` summed over the repositories, `model_ms`, `slowest_repo`, `slowest_ms`) after every poll; `classifier.repo_slow` (`repo`, `duration_ms` and the same steps; #1456: `requests` it sent and `cached` reads answered without one) for a repository that took 10 s or more; `classifier.slow_down` (`repo`) when the forge asked to slow down and the rest of the poll goes one repository at a time |
| dispatcher (forge)                | `dispatch.forge_summary` (the same `forge_*` fields) every 5 min when it made requests                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                          |
| forge requests (every process)    | `forge.request_failed` (warn; a 404 at debug) and `forge.request_recovered` (info), see [Forge requests](#forge-requests)                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                       |
| dispatcher (control)              | `control.received` (`cmd`, `action`, `issue`), `control.applied` (`result`, `duration_ms`, `error`): park, stop, restart, attach and worker requests at info, queries at debug; never texts or capabilities                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                     |
| workers                           | `worker.transcript` (`path`), `worker.transcript_failed`, `worker.transcripts_recovered` (`count`)                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                              |
| workers (issue files, #1459)      | `worker.attachments` (`repo`, `number`, `files`, `saved`, `mode`: `Save`, `Inline` for a satellite, `Links` for an older one) when `gitoodo worker context` hands an issue's files over; `worker.attachments_failed` and `worker.attachment_unreadable` (warn; `category`); never names                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                         |
| classifier                        | `classifier.started`, `.lock_wait`, `.lock_taken`, `.handover`, `.parent_gone`, `.poll_error`, `.account_error`, `.reconciled`                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                  |
| classifier (runs)                 | `classifier.ready` (`cid`, `issue`, `previous`): an issue became ready; `classifier.ready_seen` (`count`, `repos`): issues already ready when the classifier first saw them (start, repo switched on), whose single `classifier.ready` lines (`previous: unseen`) are debug                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                     |
| release focus (#1442)             | `classifier.focus` (`repo`, `release`: the version, `next` or `all`; `issues`, `outside`, `fallback`, `unknown`, `held`, `overflow`: the person allowed the issues in no release and one is ready) when a repository's focus changes; `release_focus_set` (`repo`, `focus`, `release`) in the app log when one is chosen; `release_focus_overflow_set` (`repo`, `allowed`) when the option to go on with the issues in no release changes; `release_focus_admitted` (`repo`, `issues`) when a person lets urgent issues start without a release                                                                                                                                                                                                                                                 |
| dispatcher                        | `dispatch.started`, `.worker_started`, `.worker_exit`, `.start_failed`, `.host_wait` (`issue`, `reason`, `since`, `detail`), `.wait` (`reason`, `since`), `.hung`, `.merged`, `.merge_failed`, `.reviews_adopted` (`repo`, `count`: pull requests in review under this machine's lease that nothing watched, taken up), `.lease_*`, `.cleanup`, `.shutdown`. At 10 s, `.loop_slow` names the main-loop `arm` and `.lane_slow` the background `lane`. Both include `ms`, `forge_ms`, `forge_wait_ms`, `rpc_ms`, `git_ms`, `fs_ms` and `rest_ms`. Lanes also report request counts, named `steps` where available, and `issue` for a worker exit. A synchronous step of 1 s or more logs `.loop_blocked` or `.lane_blocked` with `what` and `ms` (#2317).                                         |
| dispatcher (merge blocks)         | `dispatch.merge_refused` (`issue`, `pull`, `cause`); for a required check that did not run for the head (#942): `dispatch.check_update` (info; `issue`, `pull`, `checks`) when the head is behind its base and is updated instead (#2972); `dispatch.check_rerun` (info; `issue`, `pull`, `head` short, `checks`, `way`: `reopened` or `new_pipeline`, `attempt`, `max`, `asked`: from the card), `dispatch.check_rerun_wait` (debug; `wait_s`), `dispatch.check_rerun_failed` (warn; `attempt`, `category`, `error`), `dispatch.check_not_run` (warn; `reruns`, `rerun_failed`) when the card asks the person; `forge.reopen_retry` (warn; `category`) when the reopen after the close failed once; `dispatch.merge_unblocked`                                                                 |
| dispatcher (system slots)         | `dispatch.system_reserve_start` (`slots`, `repos_unread`, `resolver_running`, `resolver_waiting`): at the start the system slots are kept free of new issues until the resolver's need is known; `dispatch.system_reserve_end` (`held_s` and the same counts)                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                   |
| dispatcher (machine faults)       | see [Machine faults](#machine-faults)                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                           |
| worker hosts (macOS)              | `worker_host.program_copied` (`build`): the service helper was copied for the hosts of this build; `worker_host.program_copy_failed` (warn; `error`): the host runs from the app bundle; `worker_host.program_removed` (`build`): a copy of an earlier build no process runs was removed (see [Host program per build](orchestrator/dispatcher.md#workers-survive-an-update-965))                                                                                                                                                                                                                                                                                                                                                                                                               |
| dispatcher (cut off by an update) | `dispatch.worker_cut_off` (warn; `issue`, `host_id`): a worker taken over runs under a host whose program an update replaced, so it has no local network; `dispatch.worker_network_restart` (warn; `issue`, `run_id`, `session`: resumed or started with its brief): it starts again under a new host at a safe point                                                                                                                                                                                                                                                                                                                                                                                                                                                                           |
| own sessions (app)                | `own_session.reconnected` (`agent`, `resumed`): a session cut off from the local network by an update was reconnected; `own_session.reconnect_failed` (warn; `error`)                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                           |
| runs                              | `run.start`, `run.end`, `span.start`, `span.end`, `satellite.clock` (see below)                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                 |
| automations (in dispatcher)       | `automation.started`, `.postponed`, `.rate_limited`, `.gave_up`, `.config_error`, `.retired` (`jobs`: switched off once because they worked the queue, #953), `.memory_job_added`                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                               |
| satellite                         | `satellite.listening`, `.worker_started`, `.worker_exit` (`run_id`, `code`, `duration_ms`), `.spawn_failed`, `.kill`, `.delivered`, `.delivery_retry` (`attempt`, `wait_secs`, `phase`: the forge did not answer, tried again after 5 and 15 s within the limit) and `.delivery_failed` (main host: `host`, `issue`, `bundle_bytes`, `reused_copy`, `phases` as `name=ms`, on failure also `phase`; #1491), `.subscription_lost` (`host`, `error`, `retry_in_secs`; initial loss at warn, further failed reconnects of the same outage at debug with `attempt` and `offline`), `.subscription_restored` (`host`, `attempts`; once at info on recovery), `.shutdown`; worker hooks (`issue`): `.worker_nudged`, `.worker_idle`, `.worker_finished` (`run_id`), `.worker_continued`               |

Fields used across events: `issue` (issue key), `host`, `repo`, `error` (redacted text), `reason`.

### Forge requests

Every failed attempt of a forge request is one `forge.request_failed` line at warn: `host`
(host[:port]), `method`, `endpoint` (the API route with every name, number and query replaced by
`*`, for example `/api/v1/repos/*/*/issues/*/comments`; never the path or the query), `repo`
(`owner/name`, when the route names one), `status` (HTTP, if any), `kind` (the token check
categories below), `attempt` (1-based), `outcome` (`retrying`, `gave_up` or `not_retried`),
`retry_in_ms` and `repeats`. Lines with the same host, method, endpoint and kind are throttled
like other errors (see [Throttling](#throttling)). A request that succeeds after failed attempts
logs `forge.request_recovered` (`attempts`). A 404 is an answer the callers handle (a deleted
issue, an optional route), so it is logged at debug and counted in `forge_not_found`, not in
`forge_failures`.

The `forge_*` fields count, since the last summary: `forge_requests` sent, `forge_cached` reads
answered without a request, `forge_not_modified` conditional reads the forge answered with 304,
`forge_failures` failed attempts (rate limits included), `forge_not_found` 404 answers, and the
retry wait and latency percentiles.

A classifier poll reads each forge route once per account: inside the poll, repeated GETs (the
reconcile pass, the queue snapshot and the read model read the same listings) are answered from
memory, and a write to a repo makes the poll read that repo again. Replies with an `ETag` (GitHub,
GitLab) are kept across polls and asked with `If-None-Match`. Forgejo and Gitea send no `ETag`;
there the comments of an issue whose `updated_at` and comment count did not change are reused for
up to 10 minutes, and the complete issue listing of a repository is kept: a later poll reads only
the forge's count of all issues and the issues updated since a minute before the last read
(`since`, by the forge's `Date`), and reads the whole listing again when the count no longer fits
(#1456). A dependency on a closed issue of that listing needs no lookup of its own. The cache lives in process memory only, keyed by a fingerprint of the
credential, never by the token itself. Logs name the API family neutrally: `gitea-compatible`
covers Forgejo and Gitea, which share the API and are not told apart without a signed-in request.

The app's sync polls each account the same way, as one read scope (#1695): a listing several views
read costs one request, replies with an `ETag` are asked with `If-None-Match`, and the open issues
and pull requests of a repository are read whole only on the first poll; later polls read what
changed since a minute before the last read by the forge's `Date` (`since`, on GitLab
`updated_after`, every state), so closed and merged items drop out. While nothing changes the
request stays the same, so GitHub and GitLab answer it with 304. Every 30 to 60 minutes a
repository's listing is read whole again, for items deleted or moved elsewhere
(`crates/core/src/forge/open_items.rs`).

## Runs and steps

One attempt of the dispatcher at an issue is a run with its own ID, `r-` and 10 lowercase
Crockford base32 characters (`r-7k2m9q4xzt`). Every line of the attempt carries it in `run_id`,
whichever process writes it:

- The classifier logs `classifier.ready` with a fresh `cid` when an issue becomes ready and keeps
  that decision (`cid`, since when) in the read model while the issue stays ready. Issues that are
  ready when first seen get their decision too, but their lines are debug and one
  `classifier.ready_seen` line counts them.
- The dispatcher creates the run ID when it picks the issue up and logs `run.start` with that
  `cid`, `host`, `worker` and `agent`, so the run is linked to the decision.
- The ID is stored in the worktree lease, sent to a satellite in the `spawn` request and given to
  the worker as `GITOODO_RUN_ID`. Satellite lines of the worker (its worktree, spawn and
  `satellite.worker_exit`) carry it, and so does the main host's delivery (`pr.open`) of a
  satellite branch. The pull request itself does not carry it.
- `run.end` closes the run with `duration_ms` and `result`: `merged`, `stalled`, `needs_human`,
  `parked`, `paused`, `user_stop`, `start_failed`, `lease_refused`, `lease_wait`, `host_gone`,
  `skipped` or `update_pending` (the chosen worker machine was taking up its update; the issue
  starts again where there is room). `lease_wait` is a claim that a run of this dispatcher still
  held the working copy for (a resolver run that reported before it ended): logged as
  `dispatch.lease_wait`, the issue goes back into the queue, without a stall or a fault (#1493).

Each step is a span. A step that runs within one call is logged as `span.start` and `span.end`;
a step that already happened (`queue.wait`, `host.select`, `merge`) as one `span.end`. `span.end`
always has `duration_ms` and `result` (`ok`, `error`, `cancelled`, `timeout`); otherwise also
`error_kind` and, where useful, `error` (redacted). A run that ends with steps still open ends them
with the run's outcome.

| Step              | From → to                                                                                                                | Error kinds                                          |
| ----------------- | ------------------------------------------------------------------------------------------------------------------------ | ---------------------------------------------------- |
| `queue.wait`      | the classifier's ready decision → the dispatcher's pickup (`since`)                                                      | –                                                    |
| `host.select`     | choosing the host among the ready issues of the repo                                                                     | –                                                    |
| `clone.ensure`    | finding the working copy, cloning it when missing, fetching the base (local hosts); sending the copy to a worker machine | `clone_failed`                                       |
| `worktree.create` | cutting the worktree (on the dispatcher or the satellite)                                                                | `worktree_failed`                                    |
| `worker.spawn`    | starting the worker (for a satellite: the whole `spawn` request)                                                         | `spawn_failed`, `satellite_refused`, `…_unreachable` |
| `worker.run`      | worker start → its exit (restarts reopen it)                                                                             | `exit_code`, `hung`, the run's result                |
| `pr.open`         | `gitoodo worker pr`: push and pull request                                                                               | `delivery_failed`                                    |
| `checks.wait`     | pull request found → checks decided                                                                                      | `checks_failed`, `checks_missing`, the run's result  |
| `merge`           | the merge call (or enabling auto-merge)                                                                                  | `merge_failed`                                       |
| `merge.wait`      | auto-merge or a human merge → merged                                                                                     | –                                                    |
| `cleanup`         | removing the worktree and the branch after the merge (local hosts)                                                       | `cleanup_failed`                                     |

Waits are logged once per change, not on every pass: `dispatch.wait` (the dispatcher starts no
worker: `paused`, `no_dispatching_repo`, `classifier_unreachable`, `config_invalid`, `disk_low`,
`machine_fault`) and `dispatch.host_wait` (an
issue's `os:`/`host:` labels match no free host, with the concrete reason of #750:
`unknown_host`, `no_platform`, `os_mismatch`, `test_machine` (the named machine is a test machine and runs no AI workers), `offline`, `sleeping` (asleep or waking), `machine_paused` (answers, but paused
after a failed start, #982), `disk_low` (answers, but its disk is nearly full; neither is
`offline`, #1643), `build_budget` (the build of the issue's repository does not fit on the
machine above what stays free for the user, #1804, #1809; `detail` names the machines of these four), `agent_missing`, `usage_gate`,
`login_expired` (the agent says its login there no longer works, #994), `low_memory`,
`at_capacity`, `host_limit` (the machine's own maximum, #967; `detail` names machine and number),
`global_limit`, `tool_missing` (no fitting machine has a command of the issue's `tool:` labels;
`tools` names them), and `repo_share` when the repository is at its fair share of the
slots, #959; `detail` names the wanted `host=`/`os=` and the sentence with this
machine's names and the satellites) carry `reason` and `since`; a new reason logs again with `previous` and
`previous_ms`. `host_limit`, `global_limit`, `repo_share` and `at_capacity` all mean the slots are
full: a change between them continues the wait under its first reason and logs nothing. The end of a wait is `dispatch.wait_end` / `dispatch.host_wait_end` with
`waited_for` and `waited_ms`. When an `unknown_host`, `no_platform` or `os_mismatch` wait has held for an
hour, the dispatcher removes the issue's `host:`/`os:` labels (#2520): `dispatch.label_relieved`
(`issue`, `labels`), on failure `dispatch.label_relief_failed` or
`dispatch.label_relief_comment_failed`. A wait that became a lasting blockade (#2532) logs
`dispatch.wait_escalated` (`repo`, `reason`, `issues`, `first`, `held_by`) once per reason and
repository in a run. Before that, a lasting `disk_low` or `build_budget` of this machine gets
its remedy once per cause (#2533): `dispatch.wait_remedied` (`reason`, `remedy` =
`free_space`, `machine`, `issues`, `first`, `grace_secs`), then the pass it starts logs
`dispatch.auto_cleanup_due` with `why` = `wait_remedy`. Expected builds older than a week that
no new measurement replaced go with `dispatch.expected_build_released` (`repos`).

A machine with free slots that takes no worker while ready work waits logs
`dispatch.host_rejected` once per change, with `host`, `reason` (the furthest one over the agents
that may start there, as in `dispatch.host_wait`), `detail` (per agent what holds it back, e.g.
`claude_code usage_gate: usage unknown: no current report from this machine`), `previous` and
`since`; a full machine is not listed. `dispatch.host_rejected_end` (`waited_for`, `waited_ms`)
ends it when the machine takes work again or nothing is ready.

The disk guard (#970) logs each change of a machine's level once: `dispatch.disk_low`,
`dispatch.disk_critical` (with `free_bytes` and `path`, the critical one also with the number of
`paused` workers) and `dispatch.disk_ok`, and per worker `dispatch.worker_disk_paused` /
`dispatch.worker_disk_resumed` (with `issue`). Satellites log the same for their own disk as
`satellite.disk_*` and `satellite.worker_disk_*`.

Before the app warns of a low disk, the dispatcher's own clean-up runs (`dispatch.build_output_started`
and `dispatch.build_output_done` with `why` `disk_low`; with nothing to remove only the latter,
`bytes` 0); one that would follow another within 5 minutes logs `dispatch.auto_cleanup_rate_limited`
(`level`, `since_secs`, `why`: `disk_low` or `build_waits`) and counts the earlier one. Each pass
for a low disk, or for builds that wait for room (#1804), logs `dispatch.auto_cleanup_due`
(`free_bytes`, `goal_bytes`, `need_bytes`, `level`, `why`: `disk_low` or `build_waits`,
`build_bytes`: the smallest build that waits, 0 when none) when it starts; when builds wait but
freeing the disk cannot help them (only the cap from the file holds them, or the guard is off),
`dispatch.auto_cleanup_skipped` (`why` `build_waits`, `free_bytes`) instead, and the wait is
announced at once. Unless "Remove your repositories' build output automatically when space is
short" is off, a pass that did not reach its goal logs `autoclean.repos_short` (`need_bytes`,
`goal_bytes`) before it takes the user's build output (all but what was built in the last 15
minutes, `built-recently`); while it is off, `autoclean.skipped` (`item` `repos`, `reason`
`repo-build-auto-off`). Each removal logs `autoclean.freed` (`item`, `target`, `bytes`, `why`:
the pass, `scheduled`, `disk_low`, `confirmed` or `repos_short`). Each pass logs
`dispatch.auto_cleanup_next` (`freed`, `reached`, `busy`, `misses`, `next_in_secs`) when
it ends (#1445); its cleanup part logs `autoclean.stage` per stage, `autoclean.disk_recovered`
(`free_bytes`, `goal_bytes`) when enough is free before it ends, `autoclean.low_waits` while it
waits for another pass and `autoclean.skipped` with item `B1`–`B6` and the reason
`users-repo-only-when-short`: the build output of the user's repositories goes in the
`repos_short` pass above or once the user asked for it on the Storage page (#1418), which logs
`autoclean.skipped` per tree whose Rust build output stays (`built-recently`, `target-is-link`,
`target-elsewhere`, `build-running:<program>` …) and `autoclean.repo_build_done` (`freed`). A
request that finds a scheduled pass or a survey running stops it (`autoclean.request_preempts`
once; the survey logs `autoclean.survey_stopped` and runs again later). Gitoodo's own build
output by phase (#1418): `autoclean.own_freed` per removal (`issue`, `phase`: `ended`, `paused`,
`waiting_for_person`, `usage_limit`, `idle`, `running`; `what`: `build_output` or `incremental`;
`bytes`), `autoclean.own_skipped` for each build output that stays (`issue`, `phase`, `bytes`,
`reason`: `held`, `build-running`, `too-small`, `worker-running`, `enough-free`,
`phase-changed`, `removal-running`) and `autoclean.own_failed` (`error`). A new local worker held
back because its build does not fit above what stays free for the user (#1809) logs
`dispatch.build_budget_hold` (`reason`: `build_space`, or `build_budget` for a cap from the file,
`over_bytes`, `own_bytes`, `expected_bytes`, `budget_bytes` (only with such a cap),
`keep_free_bytes`)
once when not even the repository with the smallest build fits, `dispatch.build_budget_ok` when
it fits again; `dispatch.build_budget_repos` (`held`, `room_bytes`) whenever the set of
repositories whose own build does not fit changes (#1804). Build output of running workers (#970):
`dispatch.worker_build_reminder` when a reminder is queued (`issue`, `bytes`, `folders`, `why`:
`large`, `share_of_free` or `disk_low`, `free_bytes`), `dispatch.worker_build_reminded` when it is
typed at a turn end (`issue`).

A ready issue the dispatcher passes over for open dependencies logs `dispatch.skip` with `issue`,
`reason` (`dependencies_open`) and `refs` (the blocking references), once per issue and change of
the reason or the references for the life of the process.

Satellite clocks: every satellite report carries the satellite's time. When the difference to the
main host changes by more than 0.5 s, the dispatcher logs `satellite.clock` with `host`,
`skew_ms` (satellite minus main host), `satellite_ts` and `received_ts` (the receive time
includes the round trip). `gitoodo trace` moves the satellite's lines by that skew.

### Machine faults

A start that fails before the agent runs pauses its machine instead of stalling the issue (#982,
[dispatcher](orchestrator/dispatcher.md#machine-faults-982)). `host` is the host id (`local` for
this machine), `kind` one of `agent_missing`, `agent_login`, `start_failed`.

| Event                                 | Level | Fields (in `ctx`)                                                                                                                                      |
| ------------------------------------- | ----- | ------------------------------------------------------------------------------------------------------------------------------------------------------ |
| `dispatch.agent_found`                | info  | `agent`, `path`, `source` (`configured`, `path`, `login_shell`, `known_folder`), `login_dirs`                                                          |
| `dispatch.agent_missing`              | warn  | `agent`, `reason`, `login_dirs`                                                                                                                        |
| `dispatch.machine_fault`              | warn  | `issue`, `host`, `kind`, `error`; the issue goes back into the queue                                                                                   |
| `dispatch.copy_local_network`         | warn  | `issue`, `host`: the copy for that machine failed as git here cannot reach the forge; the fault names this computer (cause `local_git_network`, #2068) |
| `dispatch.issue_fault`                | info  | `issue`, `host`, `error`: a start fault of the issue only (its worktree); no pause, #1491                                                              |
| `dispatch.worktree_recreate_failed`   | warn  | `issue`, `error`: a restart could not make the missing worktree anew                                                                                   |
| `dispatch.machine_paused`             | warn  | `host`, `kind`, `retry_in_secs`, `reason`; once per pause; the alert only once it lasts                                                                |
| `dispatch.machine_retry_failed`       | warn  | `host`, `kind`, `failures`, `retry_in_secs`                                                                                                            |
| `dispatch.machine_resumed`            | info  | `host`, `kind`, `failures`, `paused_secs`                                                                                                              |
| `dispatch.repo_held`                  | warn  | `host`, `repo`, `failures`, `retry_in_secs`: a worker of the repository sat at a start confirmation there; only that repository waits on the machine   |
| `dispatch.fault_ledger_seeded`        | info  | `issues`: issues read from the run log, once                                                                                                           |
| `dispatch.stalled_recovered`          | info  | `issue`: stalled by machine faults only, back to `ready`                                                                                               |
| `dispatch.stalled_recovery_refused`   | warn  | `issue`, `reply`; without `reply` the classifier did not answer                                                                                        |
| `dispatch.stall_resolved`             | info  | `issue`: the stall's cause no longer holds (a fixed start dialog, a released lease), `ready`                                                           |
| `dispatch.stall_resolve_refused`      | warn  | `issue`, `reply`; without `reply` the classifier did not answer                                                                                        |
| `dispatch.worker_background`          | info  | `issue`: turn ended while the agent's own background work runs; nothing is done                                                                        |
| `dispatch.submit_retry`               | info  | `issue`, `attempt`: a typed line is still in the agent's input box; Enter again                                                                        |
| `dispatch.submit_failed`              | warn  | `issue`, `retries` or `error`: a typed line stayed unsent after every retry                                                                            |
| `dispatch.stale_line_submitted`       | info  | `issue`: a Gitoodo line left unsent in the input box gets its Enter                                                                                    |
| `dispatch.failed_checks_unread`       | info  | `issue`, `error`: the failed checks for the restarted worker could not be read                                                                         |
| `dispatch.failed_checks_unwritable`   | warn  | `issue`, `error`                                                                                                                                       |
| `dispatch.check_logs_unread`          | info  | `issue`, `category`: the failed jobs' logs could not be listed; never any log text                                                                     |
| `dispatch.merged_waiting`             | info  | `issue`, `pull`, `waits_for`: merged, the forge keeps the issue open for its dependencies                                                              |
| `dispatch.superseded_closed`          | info  | `issue`, `pull`, `closed`: older pull requests for the merged issue closed (#1702)                                                                     |
| `dispatch.superseded_failed`          | warn  | `issue`, `error`: the open pull requests could not be listed                                                                                           |
| `dispatch.merged_waiting_note_failed` | warn  | `issue`, `error`: the "Merged, waits for" note was not posted                                                                                          |
| `dispatch.blocked_recorded`           | info  | `issue`, `waits_for`, `written`, `noted`, `source` (`worker_text` when the dispatcher read it)                                                         |
| `dispatch.blocked_failed`             | warn  | `issue`, `error`: the dependency a worker named could not be recorded                                                                                  |
| `dispatch.needs_tools`                | info  | `issue`, `run_id`, `tools`, `reason`: a worker on this computer handed its issue back                                                                  |
| `dispatch.tools_needed`               | info  | `issue`, `host`, `tools`, `reason`: `tool:` labels set, the machine is marked as lacking them                                                          |
| `dispatch.tools_label_failed`         | warn  | `issue`, `host`, `tools`, `error`: the labels were not set; the mark holds                                                                             |
| `dispatch.tools_unwritable`           | warn  | `error`: `machine-tools.json` could not be written                                                                                                     |
| `orchestrator.answer_deferred`        | info  | `repo`, `issue`, `waits_for`, `written`: an answer deferred the issue; dependency recorded                                                             |
| `orchestrator.merged_closed`          | info  | `repo`, `issue`: dependencies of a merged issue closed; the issue is closed                                                                            |
| `dispatch.fault_ledger_unwritable`    | error | `error`                                                                                                                                                |
| `dispatch.focus_held`                 | info  | `repo`, `account`, `release`, `held`: `ready` issues the release focus holds back (per round and repo, only if any)                                    |
| `dispatch.restart_held`               | info  | `issue`, `reason` (`outside_focus`): a worker outside the release focus ended; it does not start again, the issue waits (once per hold)                |
| `dispatch.restart_admitted`           | info  | `issue`: the release focus lets a held issue in again; its worker starts again                                                                         |

A worker machine's update is not a fault (#1463–#1466): starts and restarts wait for it, and the
fleet watcher carries it through.

| Event                            | Level      | Fields (in `ctx`)                                                                                                           |
| -------------------------------- | ---------- | --------------------------------------------------------------------------------------------------------------------------- |
| `dispatch.update_pending`        | info       | `issue`, `host`: a new start met a machine taking up its update; the run ends `update_pending`                              |
| `dispatch.update_hold`           | info       | `issue`, `host`: a restart or resume waits until the machine runs this build; once per hold                                 |
| `dispatch.update_hold_requeued`  | info       | `issue`: the hold lasted 30 minutes without the update going on (at most 2 h 15 min); the issue starts again elsewhere      |
| `dispatch.update_waits_unsaved`  | warn       | `error`: the update waits could not be kept in the state folder; a restart counts them anew                                 |
| `satellite.auto_update_building` | info       | `host`: the machine runs another system; this build's source is built there                                                 |
| `satellite.source_build`         | info       | `host`, `commit` (short): the source archive is on the machine, `cargo build` runs                                          |
| `satellite.build_lock_wait`      | info       | `host`: another build uses the machine's build folder; this one waits for it                                                |
| `satellite.build_lock_stale`     | info       | `host`: a build folder lock without a beat for 5 minutes was taken over                                                     |
| `satellite.build_relinked`       | info       | `host`: the build no longer linked (objects of a build cut off midway); the profile was cleaned and built again             |
| `satellite.build_foreign_ended`  | info       | `host`, `count`: builds still working in the folder without its lock (Windows keeps them after a cut connection) were ended |
| `satellite.switch_asked`         | info/debug | `host`, `result` (`switched`, `busy`, `pending`, `failed` with `kind`): the waiting service was asked to take up its build  |

### Desktop permissions

The macOS grants of the workers' desktop control belong to Gitoodo Service (#1449–#1452,
[permissions](permissions.md#agent-desktop-desktop-control)). `missing`, `stale` and `permissions`
are comma-separated names (`accessibility`, `screen_recording`); `desktop-access.json` in the state
folder holds the last state.

| Event                                  | Level | Fields (in `ctx`)                                                                                                            |
| -------------------------------------- | ----- | ---------------------------------------------------------------------------------------------------------------------------- |
| `desktop_access.changed`               | info  | `missing`, `stale`: a check found other missing permissions than the last one                                                |
| `desktop_access.denied`                | warn  | `missing`, on another computer also `host`: Agent Desktop refused a worker's command                                         |
| `desktop_access.stale`                 | info  | `permissions`: granted to an earlier build with another code requirement, missing now                                        |
| `desktop_access.unwritable`            | warn  | the error: `desktop-access.json` could not be written                                                                        |
| `desktop_access.unchecked`             | warn  | `code` or the error: the service's program gave no permission state                                                          |
| `desktop_access.request`               | info  | `permission`, `stale`: the person pressed "Request permission" in the app                                                    |
| `desktop_access.reset`                 | info  | `permission`, `done`: the outdated entry of Gitoodo Service was removed before asking                                        |
| `desktop_access.requested`             | info  | `asked`: the system was asked for the missing permissions                                                                    |
| `desktop_access.host_asked`            | info  | `host`, `asked`, `missing`: a worker Mac waiting for a permission was read again, with `asked` its system was asked (#1657)  |
| `desktop_access.host_unchecked`        | info  | `host`: the permissions of a worker Mac waiting for one could not be read now                                                |
| `service_launcher.created`             | info  | `path`: the satellite's fixed starter was made; its grants survive updates (#1657)                                           |
| `service_launcher.unavailable`         | warn  | the satellite starts without its starter (the folder cannot be written)                                                      |
| `dispatch.desktop_permission_hold`     | info  | `issue`, `platform`: desktop work waits, every desktop it could use lacks a permission                                       |
| `dispatch.desktop_permission_released` | info  | `issue`: a desktop has its permissions again; the issue may start                                                            |
| `dispatch.desktop_need_noted`          | info  | `issue`, `platform`, `desktops`: a worker handed its issue back for a test desktop; it waits while none of that system works |
| `dispatch.needs_desktop_down`          | info  | `issue`, `desktops`: a worker on the main machine handed its issue back for a test desktop that does not work now            |

#### Windows desktop session

A Windows worker computer reaches its desktop only through the signed-in session (the bridge's
scheduled task). Before `gitoodo desktop status` there and whenever a command finds no session, the
computer runs a trivial task in that session; when none answers it ends Gitoodo's own stuck helpers
and leftover `gitoodo-desktop-*` tasks and checks again (`desktop-session.json` in its state folder
holds the result). A fault that stays is `interactive_session` (nobody signed in, or locked) or
`session_stuck` (signed in, but no program starts) in the main machine's record of that computer: the
dispatcher holds desktop work for it and checks it again every two minutes, the app shows the steps
for the person there.

| Event                            | Level | Fields (in `ctx`)                                                                                           |
| -------------------------------- | ----- | ----------------------------------------------------------------------------------------------------------- |
| `desktop_session.probe_failed`   | warn  | a trivial task in the interactive session did not answer                                                    |
| `desktop_session.repair`         | info  | `tasks`, `processes`: Gitoodo's leftover tasks removed and its stuck helpers ended                          |
| `desktop_session.repaired`       | info  | the session runs tasks again after the repair                                                               |
| `desktop_session.unrepaired`     | warn  | `health`: still no task runs (`SignedOut`, `Locked`, `Stuck`); the app guides the person                    |
| `desktop_session.restored`       | info  | `down_secs`: desktop control works again after a fault                                                      |
| `desktop_session.unwritable`     | warn  | the error: `desktop-session.json` could not be written                                                      |
| `desktop_session.host_down`      | warn  | `host`, `missing`: a worker's desktop command on the main machine found that computer's session not working |
| `desktop_session.host_checked`   | info  | `host`, `missing`: the main machine checked that computer again and its state changed                       |
| `desktop_session.host_unchecked` | info  | `host`: that computer could not be checked now                                                              |

### Reading runs

Both commands only read the log folder, never write, and redact every printed text once more.

- `gitoodo trace <owner/repo#n | run-id> [--local] [--output]` prints the timeline of one issue (all its runs
  and waits) or one run: time, offset from the first line, process (`satellite@<host>` for remote
  lines), step, result, duration and details, then a summary per run with the duration of each
  step, open steps, the total and the longest step. It also asks every configured satellite for
  its lines of the run (`trace_lines` request, at most 2000 lines and 4 MiB, newest kept); a
  satellite that does not answer is named and skipped. `--local` reads this machine only. It
  lists the run's worker transcripts; `--output` prints them.
- `gitoodo diagnose [--hours <n>]` summarises the last 24 hours (or `n`): runs started and their
  results, per step the count, results and p50/p95/max duration, the most frequent wait reasons,
  errors by step or event and kind, and the log folder against its budget. "Machines with free
  slots that took no worker" lists per machine its latest `dispatch.host_rejected` in the period:
  reason, per-agent detail, since when, and whether it still holds. A "cleanup" section
  shows the dispatcher's last repo-hygiene round (#771, `<state dir>/hygiene.json`): "clean" or
  the leftovers (host, repo#number or path, branch, reason, unsaved commits and files), the disk
  guard's reading and the round's errors. Further sections: classifier polls (count,
  p50/p95/max) with the forge requests of classifier and dispatcher (failures, rate limits, time
  waited before repeats, worst p95); per service whether it runs now, its last start (version),
  last end, panics and last warning or error; the size of the worker transcripts. A "questions"
  section counts the steps of the question flow (see [Questions](#questions)) and lists the
  issues whose last step is not `answer_applied`, newest first, with that step and its detail.

### Satellite logs

Each satellite keeps its whole log in its own log folder. The main host's dispatcher asks every
satellite every 5 minutes for its warn and error lines since the last pull (`log_lines` request,
at most 1000 lines and 1 MiB, oldest first; a satellite with more catches up in up to five pulls
in a row) and appends them to `satellites/<host>.jsonl` in this log folder (rotated at 2 MiB, one
older generation `.1`, counted against the budget; the cursor is `satellites/<host>.cursor`).
The first pull reaches 24 hours back. A satellite that is off or too old is skipped
(`satellite_logs.unreachable`, `satellite_logs.unsupported` at debug). `gitoodo diagnose` ends with
a "Satellites" block: per satellite its warnings and errors of the period, the most frequent
first, and how old its newest mirrored line is. The log audit reads the mirrors as well
(`docs/orchestrator/automations.md`, "Log audit"). `gitoodo trace` still asks the satellites
directly for all lines of one run.

### Questions

Every step of a question is logged with the issue (`account/owner/repo#n`) and IDs only, never
question or answer texts, so "my answer did not land" can be followed step by step:

| Event                     | Process                           | Fields (in `ctx`)                                                                                                     |
| ------------------------- | --------------------------------- | --------------------------------------------------------------------------------------------------------------------- |
| `question.posted`         | classifier, dispatcher, satellite | `question_id`, `kind`, `via` (`classifier` intake or `worker`)                                                        |
| `question.post_failed`    | same                              | `question_id`, `kind`, `via`, `error` (redacted)                                                                      |
| `question.answer_posted`  | app                               | `question_id`, `comment_id`, `answers` (count), `has_note`, `note_chars`, `files` (count, #2196)                      |
| `question.answer_failed`  | app                               | `question_id`, `category`, `files` (count)                                                                            |
| `question.answer_refused` | app                               | `question_id`, `answered_via` (`computer`, `phone`, `forge`): a second answer, not posted (#1873)                     |
| `question.comment_posted` | app                               | `comment_id`; for a task also `task` (`done`, `done_closed`, `hand_back`), `has_note`, `note_chars`                   |
| `question.answer_seen`    | classifier                        | `question_id` (intake) or `comment_id` (detection), `via`, `verdict`                                                  |
| `question.answer_applied` | classifier                        | `question_id` or `comment_id`, `via`, `outcome` (`ready`, `review`, `closed`, …)                                      |
| `question.answer_pending` | classifier                        | `comment_id`, `reason`: why the newest human reply does not count (once per reason)                                   |
| `question.flag_failed`    | dispatcher, satellite, classifier | `question_id`, `attempts`, `error`: posted, but `needs-human` not queued, or its delivery refused or failing for 24 h |

`answer_pending` reasons: `detection_off` (answer detection is off in the rules),
`question_open` (a question of the block is still unanswered), `not_asked` (no open question is
known), `declined` (the asked person said no to an approval the intake no longer reads, so the
issue keeps waiting), `answer_used` (the reply is older than the current `needs-human`, or it
already ended an earlier wait; each reply ends one wait only, see `docs/orchestrator/spec.md`,
"Answer detection"). Without a human or a routing rule the login in a card's header is the person
asked, so such a reply counts.
Comments written by Gitoodo itself are not considered; `comment_id` of `answer_seen` and
`answer_applied` is always the person's reply, never a Gitoodo comment after it (a lease).
`question.mark_failed` (warn, classifier): the memory of used replies could not be read or written
for `issue`; an old reply may end that wait once more.

### Triage

Triage (`docs/orchestrator/triage.md`) logs on the classifier with `component=triage`, the issue
key and IDs, the agent, the model and token counts, never the issue text, the prompt or the
model's answer:

| Event                       | Level | Fields (in `ctx`)                                                                                                                                                                                  |
| --------------------------- | ----- | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `triage.baseline`           | info  | `repo`, `issues`: the first pass read the open issues without a call                                                                                                                               |
| `triage.call`               | info  | `issue`, `agent`, `model`, `attempt`, `input_tokens`, `cached_tokens`, `output_tokens`, `cost_usd` (0 when unknown), `ms`                                                                          |
| `triage.done`               | info  | `issue`, `type`, `priority`, `size`, `ui`, `readiness`, `labels`, `dependencies`, `duplicate`, `question_id`; with `scope` = `labels` only the size and priority an otherwise skipped issue lacked |
| `triage.invalid`            | info  | `issue`, `attempt`, `reason`: the answer broke the schema; one retry follows                                                                                                                       |
| `triage.failed`             | info  | `issue`, `reason`: two invalid answers; nothing is written, the same text is not tried again                                                                                                       |
| `triage.call_failed`        | warn  | `issue`, `agent`, `reason` (`missing`, `start`, `timeout`, `failed`, `output`): the pass stops, the issue comes again later                                                                        |
| `triage.passed_over`        | warn  | `repo`, `agent`, `model`, `reason` (`login`, `limit`, `model`, `unsupported`), `until`: the next agent takes the call                                                                              |
| `triage.skipped`            | debug | `issue`, `reason` (`closed`, `pull`, `ours`, `labelled`, `busy`, `backlog`)                                                                                                                        |
| `triage.budget_exhausted`   | info  | `repo`, `limit`: today's calls under the cap the user chose are used up; once per repository and day                                                                                               |
| `triage.repeat`             | warn  | `issue`, `calls`: the issue had its calls for today (repeat guard); passed over until tomorrow, once                                                                                               |
| `triage.runaway`            | warn  | `repo`, `calls`: more calls within the hour than ever needed; triage pauses until the next hour, once per hour                                                                                     |
| `triage.day`                | info  | `repo`, `repo_limit`, `account_limit`, `backlog_limit`: the first call of a new day (UTC) and the caps (`None`: unlimited)                                                                         |
| `triage.backlog`            | info  | `repo`, `checked`, `triaged`, `left`, `held`: a pass over the older issues; debug when it only waited; `repo`, `backfill` = `done` when the one-time backfill ends                                 |
| `triage.edited`             | info  | `issue`: a person rewrote the issue during its call; nothing is written, the new text comes next                                                                                                   |
| `triage.no_agent`           | info  | `repo`: no agent installed or every one at its usage limit                                                                                                                                         |
| `triage.duplicate_answered` | info  | `issue`, `verdict` (`duplicate`, `not_duplicate`, `merge`), `of`                                                                                                                                   |
| `triage.write_failed`       | warn  | `issue`, `step`, `error` (redacted): one forge write failed, the rest goes on; `step=store`: no call until the state saves                                                                         |

The dispatcher logs `dispatch.issue_model` at each issue-worker start (info: `issue`, `host`,
`agent`, `model`, `rule`, `fallback`). The rule names the matching table properties, explicit
`model:` label or default; a fallback includes the requested model and its reason.
`dispatch.small_task_model` (info: `agent`, `chosen`, `model`) remains for context-optimisation
automations that use the old one-tier reduction.

The worker model per machine (`docs/orchestrator/dispatcher.md`, "Worker model per machine") logs
model ids, machine names and versions only:

| Event                            | Level | Fields and meaning                                                                                                                                                                                 |
| -------------------------------- | ----- | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `dispatch.model_adjusted`        | info  | `host`, `agent`, `chosen`, `model` (`default`: no `--model`), `reason` (`offered`, `not_offered`, `older_version`, `unknown`, `refused`), `version`: once per change per machine and agent         |
| `dispatch.model_refused`         | warn  | `issue`, `host`, `agent`, `model`: the worker's screen shows its agent refusing the model; the worker ends                                                                                         |
| `dispatch.model_fallback`        | info  | `issue`, `host`, `agent`, `refused`, `model`: the worker starts once more on the same machine with the fallback; nobody is asked                                                                   |
| `dispatch.model_fallback_failed` | warn  | `issue`, `host`, `agent`: refused again, or the refused run already had the agent's default; the machine gets a visible `start_failed` fault instead of a third start                              |
| `satellite.agent_models`         | info  | `agent`, `version`, `models` (count), `listed`, `recommended`: a worker machine read what its agent offers (logged when it changed)                                                                |
| `satellite.usage_slow`           | warn  | `secs`, `agent`, `agent_secs`: a usage round of a worker machine took over 60 s (`agent`: the slowest query); until its first round ends, its report names the installed agents with usage unknown |

### Worker transcripts

Every worker run on the main host or a satellite writes its terminal output to
`runs/<run_id>/run.log` (a restarted run: `run.2.log`, …). The text is stripped of terminal
control sequences, cut at 8 KiB per line and redacted line by line like every log field. Per run
at most 2 MiB: the first 256 KiB are kept, then only the two newest tail chunks
(`run.tail-N.log`), with a gap marker in between. When the worker ends the head is compressed to
`run.log.gz` (`worker.transcript`); a service that starts finishes transcripts a crashed
predecessor left (`worker.transcripts_recovered`). Transcripts count against the log folder
budget and age limit like every other file.

A service panic writes one redacted line (and a backtrace only with `RUST_BACKTRACE`) to its
stderr file, never the raw panic text.

On macOS launchd sends a service's stderr to `<service>.stderr.log`. On Windows the Task
Scheduler redirects nothing, so the per-user scheduled task starts `gitoodo classifier
--service`: the CLI removes the flag, treats itself as run by a service manager and points its
standard error at the same file before anything else runs (`SetStdHandle`, no admin rights). A
failed redirect is logged as `service.stderr_failed`.

```text
time                +  process           run           event / step            result        took  detail
10:00:00.000    +0 ms  classifier        -             classifier.ready                            cid=ready-1
10:00:05.000   +5.0 s  dispatcher        r-7k2m9q4xzt  run.start                                   cid=ready-1  host=mini
10:00:05.000   +5.0 s  dispatcher        r-7k2m9q4xzt  queue.wait              ok           5.0 s
10:00:06.210   +6.2 s  dispatcher        r-7k2m9q4xzt  worker.spawn            ok           1.2 s  host=mini
…
10:06:45.000   +6m45s  dispatcher        r-7k2m9q4xzt  run.end                 merged       6m40s
```

## Event types

| Event                          | Level                | Fields (in `ctx`)                                                                                                                                                                                                                                                                                                                              |
| ------------------------------ | -------------------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `token_check`                  | info / error         | `host`, `forge` (`gitea-compatible`, `github`, `gitlab`), `category`, `status` (HTTP, if any), `missing_scopes` / `missing_scope`                                                                                                                                                                                                              |
| `account_add_failed`           | error                | `error`                                                                                                                                                                                                                                                                                                                                        |
| `sync_started`                 | debug                | `account`, `host`                                                                                                                                                                                                                                                                                                                              |
| `sync_finished`                | info                 | `account`, `host`, `duration_ms`, `questions`                                                                                                                                                                                                                                                                                                  |
| `sync_phases`                  | debug                | `account`, `repos`, `list_ms`, `questions_ms`, `dashboard_ms` (empty when the dashboard was not due), `total_ms`: the parts of one account fetch (`docs/startup.md`, "Start cost")                                                                                                                                                             |
| `sync_failed`                  | warn                 | `account`, `host`, `category`, `error`, `duration_ms`, `consecutive_failures`, `retry_in_ms`, `repeats`                                                                                                                                                                                                                                        |
| `sync_recovered`               | info                 | `account`, `host`, `suppressed_failures`                                                                                                                                                                                                                                                                                                       |
| `keychain_access`              | debug / warn / error | `op` (get/set/delete), `account`, `result`, `error` (never the content)                                                                                                                                                                                                                                                                        |
| `settings_changed`             | info                 | `keys` (names of changed settings, never values)                                                                                                                                                                                                                                                                                               |
| `integration_error`            | warn                 | `integration` (`autostart`, `shortcut`, `skill`, `open_url`), `error`, `host` for `open_url`                                                                                                                                                                                                                                                   |
| `chat_notify`                  | info / warn          | `host`, `kind`, `sent`, `skipped_old`, `dropped`; on failure `result`, `reason` (category), `repeats` (never the URL)                                                                                                                                                                                                                          |
| `chat_webhook_set`             | info (audit)         | none; `chat_webhook_cleared` likewise. The URL is never logged                                                                                                                                                                                                                                                                                 |
| `link_shared`                  | info                 | `via` (`copy`/`share`), `source` (`question`, `board`, `release`), `host` (public forge name, else `private`; never the URL)                                                                                                                                                                                                                   |
| `app_restart`                  | info                 | none; "Restart app" in the help menu                                                                                                                                                                                                                                                                                                           |
| `start_timings`                | info                 | `first_content_ms`, `sidebar_ms`, `all_loaded_ms` (since the window started loading; empty while not reached), `accounts`, `repos`, `from_earlier` (#940, `docs/startup.md`)                                                                                                                                                                   |
| `done.read`                    | debug                | `repo`, `pages`, `items`, `more`, `duration_ms`: the done issues of the board's "Done" group read (#1458, never titles)                                                                                                                                                                                                                        |
| `done.read_failed`             | warn                 | `repo`, `pages`, `category`, `error`, `duration_ms`; with `stale=true` when an older copy was answered instead                                                                                                                                                                                                                                 |
| `task_created`                 | info                 | `repo`, `issue`, `files`, `bytes`, `resumed`, `own_title`, `kind`, `priority` (chosen type and priority, #1635), `bug_report` (from the bug form, #1852): a new task from the repository view (#1459, #1461); never texts or file names                                                                                                        |
| `bug_report_sorted`            | info                 | `answered`, `usable`: "Sort with AI" of the bug form ran (#1852); never the text or the fields                                                                                                                                                                                                                                                 |
| `idea_interview_round`         | info                 | `feature`, `asked`, `added`, `deeper`, `finish`, `texts`, `images`, `file_bytes`, `images_unseen`, `profile_chars`, `reads_files`, `web`, `answered`, `usable`, `questions`, `done`: one round of the idea interview (#2062); counts, sizes and kinds only, never the idea, the questions, the answers, the draft, file names or file contents |
| `idea_interview_images_failed` | warn                 | `images`: the interview's images could not be kept in the temporary folder for the agent; the round gives no answer (#2062)                                                                                                                                                                                                                    |
| `task_label_create_failed`     | warn                 | `repo`, `label`, `status`: a chosen type or priority label could not be created; the task goes without it (#1635)                                                                                                                                                                                                                              |
| `task_create_failed`           | warn                 | `repo`, `reason` (`too_large`, `unsupported_type`, `unreachable`, `forbidden`, `failed` …), `files`, `issue` when one was created and waits for the retry                                                                                                                                                                                      |

Token check categories: `unauthorized`, `forbidden`, `not_found`, `rate_limited`, `unreachable`,
`tls`, `server_error`, `decode`, `invalid_url`. Together with `status` and `host` they explain
why a token was rejected.

## Audit events

Marked with `"audit": true`, written on the `gitoodo::audit` target. They bypass the level filter,
so they cannot be switched off in production: `account_added`, `account_removed`,
`account_renewed`, `token_deleted` (with `reason`), and for releases (#1476, #1499):

| Event                       | Fields                                                                                                                                                                                                                                     |
| --------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ |
| `release.milestone_created` | `repo`, `title`, `trigger`: `next_dialog`, `new_dialog`, `cut_dialog` (a confirmed dialog of the app) or `forge_answer` (the user's yes on the forge)                                                                                      |
| `release.milestone_removed` | `repo`, `title`, `mode` (`delete`/`close`), `moved` (open issues moved), `unlinked`, `closed_issues`, `tag` (deleted tag, else empty)                                                                                                      |
| `release.milestone_edited`  | `repo`, `title` (after), `from` (title before), `changes` (e.g. `title=v1.5.1, due=2026-12-01`, `due=none`, `description`, `reopen`), `trigger`: `edit_dialog`, `move_date`, `reopen`, `reopen_closed` (#1419)                             |
| `release.autopilot_paused`  | `account`, `repo`, `release` (the completed version), `run`: "Danach: Autopilot anhalten" paused the repository's autopilot before the release's steps ran; a pause that could not be stored is a warning `release.autopilot_pause_failed` |

A milestone that appears without a `release.milestone_created` line was not made by Gitoodo. The
app's release writes also land in the forge write log `<state>/activity/forge-writes.jsonl` with
the reason `app: release create`, `app: release cut`, `app: release assign`,
`app: release membership`, `app: release remove` or `app: release edit`.

## Throttling

Identical repeated errors (same key, e.g. the same sync error text) are written once per 10
minutes. The next line that gets through carries `repeats`, the number of suppressed occurrences;
`sync_recovered` reports `suppressed_failures`. Failed keychain reads are throttled the same way.

## Debugging

- Set `GITOODO_LOG=debug` (overrides the `log_level` setting) or change the log level in settings.
- Follow one run: `jq 'select(.cid=="sync-1a2b3c")' gitoodo.log`
- One issue across the services: `gitoodo trace owner/repo#42`, or
  `jq 'select(.issue=="owner/repo#42")' *.jsonl`
- What is slow or failing lately: `gitoodo diagnose`
- All problems: `jq 'select(.level=="warn" or .level=="error")' gitoodo.log`
- Audit trail: `jq 'select(.audit)' gitoodo.log`
