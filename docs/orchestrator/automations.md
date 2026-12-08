# Automations: scheduler core

Core logic in `crates/core/src/automations/schedule.rs` (#348, parent #346). It decides _when_ a job
is due; running jobs and any UI are separate.

## Schedules

- Interval: every N minutes, optionally inside a daily window `from`-`to` (end exclusive). A
  window may cross midnight: `22:00`-`06:00` every 60 minutes runs at 22, 23, 00 ... 05.
- Daily: once a day at a local `HH:MM`.
- Cron: standard 5-field expression (lists, ranges, steps; no names, no `@` shortcuts), expert
  input only. Day-of-month and day-of-week combine with OR when both are restricted.

`next_run(&schedule, after, offset)` is pure and returns the next time strictly after `after` in
the given UTC offset. The caller passes the current local offset on each call, so DST changes apply
from the next evaluation on.

## State and restart

`SchedulerState` keeps `last_run`, `next_run`, the pending retry and the failure streak per job in
`<state_dir>/automations.json` (`STATE_FILE`, `SchedulerState::load/save`, atomic write). A missing
or unreadable file starts empty.

- `due(jobs, now, offset)` returns the due job ids. A job seen for the first time is scheduled from
  now and not run; the dispatcher persists every state change immediately (including the initial
  `next_run`), so a machine shut down before the first scheduled slot still catches it up on boot.
- Missed runs are not replayed in bulk: a daily, cron, or plain-interval job that is overdue after
  downtime or sleep is due once on startup/wake; `record_result` then computes the next slot from
  the finish time. A windowed interval (`from`–`to`) catches up once if the machine returns inside
  its window and advances to the next window when it returns outside it.
- Changing a job's schedule recomputes `next_run` and clears any pending retry immediately; state
  files from earlier versions without a saved schedule keep their pending `next_run` across the
  update so overdue catch-ups are not lost.

## Failures

`record_result(job, now, offset, ok, policy)` returns an `Outcome`:

- `Retry { at }`: failed, retried with backoff (`RetryPolicy`: 60 s, doubling, cap 1 h, 3 retries).
- `GaveUp { report }`: retries exhausted, waits for the next regular slot. `report` is true once
  per failure streak (reset by a success), so a failure is reported once, not per retry.

The `Clock` trait (`SystemClock`) is the injectable source of "now" for the service loop; tests pass
fixed times.

# Prompt automations (#349)

A job is schedule + precheck + prompt. The dispatcher starts a coding agent session on its own
PTY host only when the precheck hits; no hit means no session and no usage consumed.

## Configuration

`automation-jobs.json` in the config directory (missing file: no jobs; invalid file: error shown,
no job runs):

```json
{
  "jobs": [
    {
      "id": "digest",
      "schedule": { "...": "see Schedules" },
      "precheck": { "kind": "wake_digest" },
      "prompt": "Work through the waiting issues.",
      "directory": "/path/to/repo"
    },
    {
      "id": "inbox",
      "enabled": true,
      "schedule": { "...": "see Schedules" },
      "precheck": { "kind": "shell", "command": "test -n \"$(ls ~/inbox)\"" },
      "prompt": "Process the inbox.",
      "directory": "/path/to/repo"
    }
  ]
}
```

Shell commands exist only in this local file, never in forge content.

## Prechecks

- `wake_digest`: the classifier's wake digest. A hit when something waking changed since the
  job's own acknowledgement (kept in `automation-runs.json`, separate from the coordinator's); it
  advances only after a successful session.
- `memory_optimization`: the built-in memory optimisation job (`docs/memory.md`, "Optimisation"):
  a hit when the memory changed since the last run, the worker rule texts are new, or a person
  asked for a run.
- `context_optimization`: the built-in context optimisation (below): a hit when one repository is
  due; the check measures the context files on the forge and picks the repository. Transient forge
  or network errors (for example right after wake before the network is up) fail the check and go
  through retry instead of settling as `no_hit`.
- `log_audit`: the built-in log audit (below): a hit when a warning or error signature of the
  last 24 hours is new or grew clearly since its last verdict; reads the log folder only.
- `shell`: `sh -c` (`cmd /C` on Windows) in the job directory with a cleared environment plus
  an allowlist, stdin closed, 60 s timeout. Exit 0 = hit, 1 = no hit, anything else or a timeout
  = failed check (goes through retry).

## Run order

Precheck first (free), then the usage gate and host limits (max workers, cores, memory, login
lock) only on a hit. A blocked hit is postponed for 60 s instead of re-running the precheck every
tick. A job already running is never started twice.

## Session end

Interactive sessions (Claude Code, Codex) do not exit by themselves, so for automation sessions
(`automation:<id>`) the `Stop` hook means done: the worker is killed and the exit counts as success.
Gemini CLI runs headless and ends by itself; its exit ends the session.

## History, retry, notify

`automation-runs.json` keeps the last 200 records (outcome `no_hit`, `succeeded`, `failed`,
`gave_up`, ANSI-stripped log excerpt of up to 2000 characters). A failing session or check retries
with the #348 backoff; after the last retry the record carries `notify = true`, once per failure
streak, and the dispatcher logs it. Open: there is no OS notification channel yet, the UI has to
read the flag.

## Local time

The local time offset comes from the OS time zone database (`chrono::Local`, no external tool)
on Windows, macOS and Linux. It is looked up for the evaluated instant on every evaluation, so a
daylight-saving change applies at once; UTC only if the system does not tell.

# Event triggers (#350)

A prompt automation can start on forge events instead of (or besides) a time: `precheck` kind
`event` polls one repository through the account's forge adapter on each schedule tick.

```json
{
  "kind": "event",
  "account": "forgejo-nas",
  "repo": "acme/app",
  "events": ["issue_opened", "comment_created", "status_changed"],
  "max_per_hour": 6
}
```

- **Events:** a new open issue, a new comment on an open issue, a close or reopen. They come from
  the delta of two polls; the first poll is a silent baseline (no flood for existing items).
- **Dedupe:** every event has a key (`opened:repo#n`, `comment:repo#n:id`, `status:repo#n:state:n`);
  seen keys and per-issue watermarks persist in `automation-events.json`, so an event fires at most
  once, also across dispatcher restarts.
- **Trust:** the author (issue) or commenter must pass the same trust rule as for orchestration
  (own worker account or `trusted_authors`); events of anyone else never start a session and are marked seen.
- **Rate limit:** at most `max_per_hour` (default 6) session starts per hour and automation. Events
  over the limit stay uncommitted and come again on a later tick.
- **Prompt:** the session prompt gets one line per event (kind, issue, author, link), never the
  issue or comment text, so untrusted content cannot reach the prompt through this path.
- **Failures:** a failed poll (forge down, repo not visible, token missing) is a failed check and
  follows the normal retry/backoff; the error text never contains the token.

# In the app (#351)

Settings → Automations lists every job of `automation-jobs.json` with its state, schedule,
precheck, last run with outcome, next run and, when present, the #349 failure report (`notify`)
and the log excerpt of the failure or the newest run.

- **Switch, run now, edit, delete:** each change goes through the Tauri command `automations`;
  the core validates the job and writes the file, the dispatcher picks it up on its next tick.
  Run now drops a request file in `automation-run-now/` in the state directory; the dispatcher
  takes it on its next tick and starts the job through the precheck and the usage gate like a due
  run (no hit, no session). Run now needs the job switched on.
- **Prechecks are read-only:** a shell command or an event trigger is shown with a lock and stays
  as stored; new jobs from the app use the wake digest. Shell commands only come from the local file.
- **Preset:** "Daily view" prefills the form (daily at 08:00, wake digest, directory `~`,
  editable before saving). Automations report; they do not work the queue.
- **No second worker (#953):** working the queue is the autopilot's job, so the former presets
  "Tick" and "Night run" are gone. A job whose prompt works the queue (one of their prompts in any
  app language, or a prompt that calls `gitoodo next` or `gitoodo done`) is switched off once after
  the update (`queue_jobs::retire_queue_jobs`, run by the dispatcher's automation pass and the
  app's `automations` command; marker `automation-queue-jobs-retired.json` in the state directory
  names the jobs). The page shows such a job as "Replaced by the autopilot" with what to do (delete
  it or change the prompt to one that reports); the app does not switch it on or save it switched
  on. Inside an automation session `gitoodo next` and `gitoodo done` are refused anyway
  ([`../daemon.md`](../daemon.md)).
- **Broken file:** the page shows the parse error and refuses changes until the file is fixed.

# Context optimisation (#2241)

A built-in prompt automation curates each repository's agent context files (`AGENTS.md`,
`CLAUDE.md`, `GEMINI.md` in the repository root) by pull request, with their token count before
and after. Code: `crates/core/src/repo_context/`, dispatcher side in `crates/cli/src/dispatcher.rs`.

## When a repository is due

The job `context-optimization` (daily at 04:30 local time, precheck `context_optimization`) is
added to `automation-jobs.json` once per installation (marker `context-optimization-job.json` in
the state folder); a person can change, switch off or remove it like any job. The precheck looks
at every repository whose state writes (`paused`, `active`) and whose switch is on, and a
repository is due when (`runs::due`, in this order):

1. its switch "Curate context files" (repository settings → Workers, `context_optimization` in
   its entry, on by default) is on, and
2. no context pull request of it is open (the check asks the forge for the open run's pull
   request first and settles it as merged or closed), and then
3. a person asked for a run (`gitoodo context optimize request <owner/name>` or "Curate now" in
   the repository settings; this skips the weekly limit), or
4. its last run is at least 7 days old (a failed run does not count), and
5. repository notes are waiting, or its context files grew by 20 % and at least 300 tokens over
   the size after the last settled run.

A request goes first, then the repository whose last run is the oldest. One repository per
session. The hit then goes through the usage gate like every automation, so a run starts only
below the usage threshold. The session runs on the model small tasks use (one tier below the
worker model, see `docs/orchestrator/triage.md`): the smallest that writes reliable edits.

## The session

The prompt tells the agent to run `gitoodo context optimize input`: the repository's context
files from the default branch as numbered items (protected items marked), the waiting notes, the
rules and the answer format, as JSON. The only thing it may propose is a change to these files,
aimed at fewer tokens: shorter items, no duplicates, nothing outdated. It answers with
item-by-item changes (`add`, `replace`, `merge`, `remove`), the notes it does not take with a
reason and the items that contradict each other or are inconsistent (`conflicts`, each naming two
items or more as `file#item` with what contradicts), checks the answer with
`gitoodo context optimize submit --check` and hands it in with `gitoodo context optimize submit`.
It writes no file and runs no git.

Gitoodo checks the answer (`plan::plan`) and refuses a change that:

- touches a protected item: a security, trust, permission, approval, review or check rule, or any
  item under such a heading;
- writes a secret (the memory's secret check; a location is fine);
- replaces or merges into more tokens without taking a note, names an unknown item, or uses an
  item twice;
- rewrites a file (more than half of its items, at least three) or goes over 30 changes;
- touches an item of a reported contradiction: those stay as they are, a person decides which
  holds, so the session never picks one side silently.

Refused changes are listed in the pull request, the rest goes ahead.

## The pull request

On its next pass the dispatcher commits the changed files in one commit onto a new branch
`gitoodo/context-<time>` from the base commit the session read, and opens a pull request in the
repository's forge language: a table of tokens per file before and after with the total, each
change with its reason and the text before and after, the notes taken and those not taken with
their reasons, and the contradictions for a person with each item quoted. A run that changes no
file but found contradictions opens an issue with them instead ("Agent context: contradictions to
decide"); its link is kept with the run. Gitoodo never merges the pull request: the repository's own protection and approval rules apply,
and without them a person merges. While it is open the repository gets no new run; once it is
merged or closed the next run may come, and the size after it is the new measure of growth.

- `AGENTS.md` is created only when the repository has no context file; a linked file (symlink) is
  never written, only its target.
- A note the session saw is handled by the run, taken or not, so it does not trigger run after
  run; a closed pull request does not bring it back. Publishing that fails is tried again on the
  next passes; after three failures the run is recorded as failed and its notes wait for the next.
- The repository settings show the token count of the context files (measured once when the page
  opens for a repository never measured, then on "Measure now" or by each check), the waiting
  notes and the last run with its pull request. `gitoodo context runs <owner/name>` lists the runs.

## Local context files (#2545)

A repository may keep its agent context only in the working copy on this computer: a context file
at its top that git ignores (`inputs::ignored_context_files`, the same files every worker gets,
see `docs/orchestrator/inputs.md`). The precheck reads these from the repository's working copy
(`Config::local_copy`) and curates them with the files the forge has (a file the forge has wins;
no `AGENTS.md` is offered for creation next to them; a symlink is left out, its target is
curated). Their changes never reach the forge (`repo_context::proposals`):

- Each changed local file gets a proposal in the state folder (`context-proposals/<id>.json`):
  account, repository, file, its path, the content before and after, the time and its changes. A
  newer proposal for the same file replaces the waiting one. Nothing is written yet.
- The pull request carries only the files the repository has; the changes, notes and
  contradictions of local files stay out of it and out of the contradictions issue. A run that
  changed only local files opens no branch and no pull request and is recorded as `proposed`.
- Accepting a proposal (`proposals::accept`) first keeps the file's current content as a backup
  in the state folder (`context-backups/<account>/<repo>/<UTC time>-<file>`), returns its path,
  then writes the new content and removes the proposal. It writes only while the file still has
  the content the proposal started from; otherwise (or when the file is gone or became a link) the
  proposal is outdated: nothing is written, no backup is made and the proposal stays for a person
  to discard. Discarding (`proposals::discard`) removes the proposal and writes nothing.
- The repository settings show the waiting proposals under the context files (#2546, the view's
  `proposals`): file and tokens before and after, the before/after of each checked change on
  request, and "Accept" and "Discard" (Tauri `accept_context_proposal`,
  `discard_context_proposal`, only for a proposal of that repository). Accepting names the backup's
  path; an outdated proposal says that nothing was written. While proposals wait, the last run's
  line "proposed" stays hidden, they say it themselves
  ([screenshot](../screenshots/2546-proposal-before-after.jpg)).

### Duplicate local context files (#2547)

Two local context files with mostly the same content (`AGENTS.md`, `CLAUDE.md`, `GEMINI.md`;
`CLAUDE.local.md` adds to `CLAUDE.md` and is never merged) drift apart. Every precheck of a
repository with its switch on and a working copy here looks for them (`repo_context::merges`),
without a forge and without a run:

- Two files are duplicates when at least 60 % of the lines with words of the smaller one are in
  the other too (and it has at least three such lines). A link or a reference file is left out.
- The file changed last is the proposed source; the proposal (`context-merges/<id>.json`) keeps
  every file's content and the share. It stays while the files are unchanged, follows a change
  and goes when they are no duplicates any more.
- The repository settings show it above the proposals: the files, the source as a choice a
  person may change, what becomes a reference, the contents side by side on request, "Merge" and
  "Keep apart" (Tauri `accept_context_merge` with the chosen source, `discard_context_merge`).
- Merging (`merges::accept`) first backs up every file (`context-backups/<account>/<repo>/`, the
  source first), leaves the source as it is and replaces every other file with a reference to it:
  a symlink on macOS and Linux, the reference file `@<source>` on Windows. It writes only while
  every file still has the content the proposal saw; otherwise nothing is written and the
  proposal is outdated. Keeping apart writes nothing and the same files are not proposed again
  (`context-merges/declined/`).
- Workers find the source's content under every name, on this computer and on worker machines
  (`docs/orchestrator/inputs.md`); the curation edits only the source.

# Log audit (#2558)

An agent reads what went wrong in the logs of this machine and of its satellites (their warnings
and errors are mirrored here, `docs/logging.md`, "Satellite logs") and names what is worth a
change: the input of the self-improvement process (`docs/self-improvement.md`). Token-efficient
by design (`crates/core/src/log_audit.rs`):

- The job `log-audit` (daily at 05:15 local time, precheck `log_audit`) is added once per
  installation (marker `log-audit-job.json`); switched off or removed it stays so.
- The precheck is free: it groups the warn and error lines of the last 24 hours by signature
  (`proc level event`) and hits only when a signature is new (at least 3 lines, or one error) or
  reached at least 20 lines and its factor times the count of its last verdict (3, or 10 for
  `noise`). A day with only the known noise starts no session.
- The session (one model tier smaller, like the context optimisation) reads one digest of at most
  8 KiB with `gitoodo logs audit input`: at most 20 due signatures with count, machines and one
  short sample, and a one-line overview of the rest. No raw log and no transcripts.
- It answers a verdict per signature (`issue`: a change to Gitoodo would fix it; `user`: the
  user's own setup; `noise`; `watch`), with title, evidence, cause and one change for at most three
  findings, checked by `gitoodo logs audit submit [--check]`. A signature left out counts as
  `watch`.
- The verdicts are kept in `log-audit.json`, the findings (at most 30) in
  `log-audit-findings.json`, both in the state folder. `gitoodo logs audit findings [--json]`
  lists them and `gitoodo logs audit dismiss <signature>` drops one a person handled. Nothing is
  sent or filed by itself: a person (or their own agent session) turns a finding into an issue.

# Built-in rule switches (#347)

The orchestrator's built-in rules can be switched off one by one per repo, on top of the repo
state (#304). A rule writes to the forge only when the repo state writes (`paused`, `active`)
**and** the rule is on; `off` and `observed` never write, whatever the switches say. The default
is on, so existing configs keep their behaviour.

| Rule (`rules_off` value) | What it writes                                                       |
| ------------------------ | -------------------------------------------------------------------- |
| `queue_care`             | assigns open questions, moves unblocked issues from blocked to ready |
| `label_hygiene`          | creates the label catalog, maps synonyms, keeps one status label     |
| `answer_detection`       | removes `needs-human` once a human replied                           |
| `sweep`                  | removes finished worktrees, flags unmerged work as `needs-human`     |
| `merge_gate`             | merges reviewed pull requests; off leaves the merge to a human       |
| `milestones`             | assigns issues to their milestone                                    |
| `foreign_intake`         | asks the approval question on issues of authors without write access |
| `resolver`               | hands a `stalled` issue to the resolver for one attempt (#1531)      |
| `overlap_wait`           | nothing; holds back an issue on a running branch's files (#1576)     |

Switched-off rules are stored per repo in `orchestration.json`:

```json
{ "repos": { "owner/name": { "state": "active", "rules_off": ["merge_gate", "sweep"] } } }
```

The check sits in the Rust core (`RepoConfig::rule_writes`, `Config::rule_on`), so the classifier
and the dispatcher skip the write even when the file was edited by hand. Both reload the config on
every loop, so a switch applies from the next run without a restart. In the app the switches are
under Settings → Repos, behind "Rules n/7" on every repo that may write.

`foreign_intake` (#705) only stops new approval questions: with it off, an issue of an author
without write access gets no question, no label and no `ready`, so it simply waits. A yes or no
given to an earlier question still counts.

Approval of worker follow-ups (#950) is no generic rule any more but a repository option under
Workers, "Approve each follow-up before it is worked on", right under "Workers may propose follow-up
issues" (`follow_up_approval` in the repo's entry; absent means the default
`dispatch.follow_up_approval`, off, set in Settings → Dispatcher). Off, a follow-up issue a worker of
the repo proposed becomes ready like the worker account's own issues (`docs/security.md`, "Worker
follow-up issues"). On, it waits for approval; the app shows these approvals in their own card,
"Follow-ups proposed by workers", naming the issue the worker was on, with a link per repository
that opens this option. Switching it off releases the waiting follow-ups on the next run, as if
approved. A marker in an issue by anyone else always counts as an outside contribution. An older
config with `follow_up_approval` in `rules_off` keeps approval off for that repo; the API still
accepts it as a rule (`set_repo_rule`), which sets the option.

The intake also asks only in active repos: a paused
repo writes, but nothing works on its issues, so new approval questions wait until it is active.
