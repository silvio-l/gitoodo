# Triage

Triage assesses every new, reopened or substantially changed issue once, with one short call to
the smallest model of a coding agent the user already has. It sets type, priority and size where
nobody set them, records dependencies, asks when information or a decision is missing or the issue
looks like a duplicate, marks UI tasks with `area:ui`, and leaves one collapsed note. The dispatcher uses what triage set when it
is there and never depends on it: an issue without triage labels is dispatched as before.

Code: `crates/core/src/triage/` (`output` the schema, `prompt`, `fingerprint` the hash cache,
`store` the records and budget, `plan` skip rules, labels and model tiers, `agent` the call, `pass`
the effects on the forge). The classifier runs a pass per active repository before its
reconcile pass (`Writer::triage`), so a new issue is triaged before the intake marks it `ready`.

## When an issue is triaged

- **New, reopened or substantially changed.** Each issue's text (title and body, without Gitoodo's
  markers and `Depends on` lines) has a SHA-256 hash and a small word sketch, stored in
  `triage.json` in the state folder. An unchanged hash is never read again. A changed text is
  triaged again only when less than 80 % of its word triples are the same (a rewritten
  description, not a typo fix). A closed issue's record is dropped, so a reopened issue is new.
- **Older issues afterwards (#1471).** The first pass on a repository reads every open issue as
  the baseline without a call; issues that come or change afterwards are triaged first. The
  baseline is then worked through bit by bit: newest first, at most 2 per pass, only after every
  new issue of the pass is done, only while the agent's usage stays below the user's threshold
  (`dispatch.usage_threshold_percent`, 90 % by default) and, under a daily cap the user chose,
  with at most three quarters of it, so the rest stays for new issues. Issues a person labelled fully or Gitoodo wrote
  count as checked without a call. Per repository switch "Triage older issues", on by default
  (`repos[].triage_backlog`). The progress (`backlog` in `triage.json`: checked, left, why it
  waited, and since when it runs without a pause with how many done then, for the time left)
  shows as "assessing older issues · 53 of 141 · ~15 min left". Issues the intake keeps as backlog
  (`backlog_for`) are left alone.
- **Skipped:** pull requests; issues written by workers or Gitoodo (follow-up and part markers,
  the automation marker); issues a person already labelled fully (a type label or forge issue type
  and a priority); issues someone works on or that wait (`in-progress`, `in-review`, `stalled`,
  `needs-human`, `needs-clarification`, `extern`). Busy issues are looked at again once
  they are free.
- **Size and priority even where skipped (#2534).** The worker model table chooses by size, so
  an issue without one would run on the largest model; without a priority the queue goes by age
  alone, and the oldest issues are mostly large. Workers give the size when they create a
  follow-up or a part (`--size`, `"size"`), which costs no call. An issue written by Gitoodo or a
  worker, or labelled with type and priority by a person, that still has no `size:`/`size/` label
  or no priority label (`priority:pN`, or a form the label profile reads as one, such as the
  legacy `prio:N`) is read once for what it lacks (`plan::labels_only`): triage sets only the
  missing size and priority labels, never over one a person set and not again one a person
  removed, no type, note, question or dependency, and logs `triage.done` with `scope=labels`. An
  issue that has both stays skipped. Issues skipped or only sized before come back once for it
  and wait in line until then; the daily budget and the per-issue limit apply as for any call.
  A busy status wins over this (#2580, `plan::busy`, checked before the skip rules): an issue
  Gitoodo wrote that is stuck or waits for a person is not read until it is free. The legacy
  `prd` keeps nobody away any more (#1816): a `prd` issue without dependencies is triaged like
  any other, and a large one is split there by its worker.
- **One-time backfill.** The update that brought the priority above (schema 1 of `triage.json`,
  `Store::migrate`) marks every repository triage ran on (`backfill` in `triage.json`). There the
  open issues are worked through without the daily cap, for new and older issues alike, until
  each has its size and priority: those read before for what they lack, and the older issues
  where "Triage older issues" is on. The per-issue limit, the runaway guard, the per-poll limit and
  the usage threshold still hold; the calls count in the day's calls as any. The issues read
  before count in the older issues' progress ("assessing older issues · X of Y"), and the pass
  that finds none left clears the mark (`triage.backlog` with `backfill=done`). A repository
  triage starts on later reads its older issues as before.
- **Per repository switch.** Repository settings → Workers → "Triage new issues", on by default
  (`orchestration.json` → `repos[].triage`). Triage runs only while the repository's autopilot is on
  and nothing is paused.
- **No daily cap by default.** Triage stops where the workers stop: at the user's usage
  threshold (`dispatch.usage_threshold_percent`), for new and older issues alike. A cap is not
  needed to keep it cheap: each call is a one-shot with the smallest model and a few thousand
  tokens, and the fingerprint cache never triages an unchanged issue twice, so the calls follow
  the issues that come or change, not the polls. Three guards stay invisible while nothing goes
  wrong:
  - **Per issue:** at most 6 calls per issue and day (`ISSUE_CALLS_PER_DAY`); an issue that
    keeps coming back is passed over until tomorrow, the others go on (`triage.repeat`, once); it
    does not count as waiting, so it holds no line up and the status page shows no stuck triage
    for it (#2580).
  - **Runaway:** more than 500 calls within an hour (`RUNAWAY_CALLS_PER_HOUR`) means something
    loops; triage pauses until the next hour (`triage.runaway`, once). Only when it trips again
    for two hours does the status page show it as a fault.
  - **Per poll:** at most 4 new issues per repository and poll, so a burst spreads over a few
    polls.
- **Optional cap.** AI settings → Advanced → "Triage calls per repository and day": Unlimited
  (the default), 50, 200, 500 or 1,000 (`settings.json` → `ai.triage.daily_limit`, 0 for
  unlimited, up to 2,000 in the file; `daily_limit_set` marks the user's choice). Per account
  three times that. The former defaults of 25 and 200 were never chosen and read as unlimited
  unless `daily_limit_set` says otherwise. A retry counts as a call. When a chosen cap is used
  up the rest waits for the next day (UTC, `triage.budget_exhausted`, once per repository and
  day); the system row and the status page say so with the time it goes on and "Change limit".
- **Agent with capacity.** The workers' agent first, then the others, each only when installed and
  not at its usage limit (the dispatcher's usage cache: a lock in force or a window at 100 %).
  Without one the pass waits (`triage.no_agent`).
- **Agent that cannot answer (#1407).** A call whose agent says it cannot answer any issue now
  passes that agent over and asks the next one for the same issue in the same pass
  (`triage.passed_over`, kept in `triage.json` → `passed_over`): not signed in (`login`, tried
  again after 15 minutes), at its usage limit (`limit`, until the reset its message names, else
  30 minutes; Gemini CLI reports no usage ahead, so this is how triage learns of its limit), the
  triage model unknown or not allowed for the login (`model`, an hour, at once with another model
  chosen) or a CLI without an option of the call (`unsupported`, an hour). The cause is read from
  the agent's own error (its JSON output or stderr), never logged or kept as text. When every
  installed agent is passed over, the pass waits: at their limits like any agent at its limit,
  otherwise the status page names the cause and the agent ("Codex is not signed in …"). Any other
  failure (timeout, an unknown error, an output that is no answer) passes no agent over: the
  pass stops and the issue comes again on the next poll.
- **Never starved (#1426, #1471).** Triage takes no worker slot: a call is a short model call of
  the classifier without a working copy, so it never waits behind the workers, and the resolver's
  system slots stay the resolver's. Passes of all repositories and accounts run one after the
  other in one process (one call at a time), before each repository's reconcile pass, new issues
  oldest first. The usage threshold and a cap the user chose are the only things that hold it,
  and both show.
- **State that does not save.** Before each call the pass saves `triage.json`; when that fails
  (a full disk) it makes no call (`triage.write_failed`, `step=store`): a call whose result is
  not remembered would be made again, with a second note. What did not save is kept in the
  process and written with the next save.
- **Rewritten during the call.** When a person changes the issue's text substantially while its
  call runs, nothing is written from the answer (`triage.edited`); the new text is triaged on the
  next pass. A label a person set in the meantime wins: triage only sets what is still unset.

## The call

One non-interactive call with no tools, no MCP servers, no session saved and no repository access
(a temporary empty folder as working directory), under the agent's own sign-in:

| Agent       | Default model | How                                                                                |
| ----------- | ------------- | ---------------------------------------------------------------------------------- |
| Claude Code | `haiku`       | `claude -p --output-format json --tools ""` with its own short system prompt       |
| Codex       | newest luna   | `codex exec --ephemeral --ignore-user-config -s read-only --json`, prompt on stdin |
| Gemini CLI  | `flash-lite`  | `gemini --output-format json`, prompt on stdin                                     |

The model per agent is a setting (Settings → AI assist → Advanced → "Triage of new issues"); an
empty or unknown value runs the smallest. The call times out after 90 seconds. Calls run one at a
time on the dispatcher's computer and take no worker slot (#1426): a call is a short model call
without a working copy, so it never waits behind running workers and starts as soon as the
classifier gets to the issue, also right after the start (`resolver.md`, "System slots").

**Input**, fenced as data the model must never follow: the title and body (cut at 6,000
characters, about 1,500 tokens), up to 60 other open issues as number and title (newest first),
up to 80 label names of the repository, the language to write the free-text fields in (the
repository's language on the forge), and the machines workers run on (up to 8): name, system,
whether it answers, the agent CLIs ready there and whether workers may use its desktop. The
dispatcher, which polls the machines, writes them to `worker-machines.json` in the state folder
when they change; before it has, triage takes this computer and the machines whose system was
seen at setup from the configuration (`triage::machines`).

**Output** is one JSON object, checked against a strict schema (unknown fields are refused):

| Field            | Values                                                                                     |
| ---------------- | ------------------------------------------------------------------------------------------ |
| `type`           | `bug`, `feature`, `chore`, `docs`, `question`, `report`                                    |
| `priority`       | `p0` … `p3`, with `priority_reason` (one sentence)                                         |
| `size`           | `S`, `M`, `L`                                                                              |
| `ui`             | `true` when the work is mainly on what users see and operate; missing reads as `false`     |
| `depends_on`     | open issue numbers from the list, only when sure (at most 5)                               |
| `duplicate`      | `of`, `confidence`, one-line summaries of both, what overlaps and what differs; or `null`  |
| `readiness`      | `ready` or `needs_decision` (with 1–3 `questions`; each may name the `device` it is about) |
| `worker_decides` | technical choices the worker makes itself, 0–4 lines                                       |

An invalid answer gets one retry with the reason (never the answer itself). A second invalid
answer ends triage for this text silently: nothing is written to the forge, the record says
`failed` and `triage.failed` is logged. The same text is not tried again; an edit is.

Measured with Claude Haiku on the dev Forgejo: about 1,900 input tokens (part of it cached) and
420 output tokens per issue, about US$0.0004 per issue and 5 seconds per call.

## Rules

**Built-in rules.** The system prompt (`prompt::system`, English, the only text the model reads)
says what each value means: `p0` broken for everyone or data loss/security, `p1` important and
soon, `p2` normal, `p3` nice to have; `S` a few lines in one place, `M` one small verifiable
change in one run, `L` several independent parts, unrelated subsystems or a design (a split
candidate); `ui` mainly what users see and operate; dependencies and duplicates only when clear;
`ready` when a competent developer can start, `needs_decision` only for what a person alone can
decide. Settings → AI assist → Advanced → "Triage of new issues" → "Built-in rules" shows them
translated, code by code (`BUILT_IN_RULES` in `src/core/triage.ts`, texts `triage.rule*`); a
change to the prompt's rules changes those texts too.

**Own rules.** Free text, in any language, that goes into every triage call
(`triage::rules`):

- **For all repositories:** the field "Own rules for all repositories" below the triage models
  (`settings.json` → `ai.triage.rules`).
- **Per repository:** Repository settings → Workers → "Own triage rules for this repository",
  below "Triage new issues" and shown while it is on (`orchestration.json` →
  `repos[].triage_rules`, app command `set_repo_triage_rules`). Its button opens the general
  field, the built-in rules and the model choice.

Precedence: a repository's rules **add** to the general ones; where they conflict, the
repository's win, and both win over the built-in rules. The system prompt appends them after the
built-in rules as a marked section ("Own rules of the maintainer … where they conflict with the
rules above, these win; the JSON shape stays the same. The repository's rules win over the
general ones"), each place quoted on its own. They stand in the system prompt because they are
the user's own settings; the issue text stays fenced data in the user message, and the section
says that only it can change the rules, never the issue text, titles or labels. Without own
rules the prompt is the built-in one, byte for byte.

Limits: each place holds at most 1,500 characters (about 400 tokens, `MAX_RULES_CHARS`), so the
prompt stays small. The text is cleaned (line breaks, no control characters, at most one empty
line in a row, code fences and triple quotes broken up); a longer text is refused in the field
(the counter and a message say so, it stays as typed) and by `set_repo_triage_rules`; a file
edited by hand is cut to the limit when it is read (`Settings::normalize`) and before each call.

What a change does: the next call uses the new rules. Issues triaged before keep their labels
and are not assessed again (the fingerprint cache only looks at the issue's text), and a label a
person set stays as always ("Labels only where no person set one"). To have one issue assessed
with the new rules, remove triage's labels and edit its description substantially, or set the
labels by hand. The note of an issue triaged with own rules ends with "Own triage rules were
applied." (in the forge's language).

**Model.** Own rules are followed more reliably by a larger model. The triage model per agent
stands right above the rules field (one setting, see "The call"); the hint below the field says
so, and the repository's button leads there.

## What it writes

- **Labels only where no person set one.** Per dimension (type, priority, size, UI): a label a person
  set wins and triage leaves that dimension alone; a label triage set earlier is replaced when the
  new assessment differs; a triage label a person removed is not set again. Triage remembers the
  labels it set (`triage.json`), so a later change by a person always wins. It reuses the
  repository's own names (`bug`, `Kind/Bug`, `priority:p1`) and creates missing `type:…`,
  `priority:p…` and `size:…` labels.
- **`report` for result work.** An issue that asks for a result rather than a code change (a
  benchmark, audit, measurement or manual test result) gets the type `report`: the repository's
  own report label (`type/report`, `kind/report`, `typ:bericht`, any case) or a new `type:report`.
  The dispatcher reads it as result work (`dispatcher.md`, "Result work").
- **`area:ui` on UI tasks (#2320).** When the answer says `ui: true`, triage sets `area:ui` and
  creates it where the repository lacks it (Forgejo/Gitea, GitHub and GitLab alike, the same
  call as for the other labels). A UI label a person set (`area:ui`, `area/ui` or `ui`, any
  case) stays as it is: triage does not assess it again and adds no second one, whatever the
  answer says. A `ui: false` sets nothing; triage's own `area:ui` from an earlier assessment is
  removed then, one a person removed is not set again. An issue a person labelled fully (type and
  priority) is skipped as before and gets no UI assessment either. There is no other `area:…`
  label.
- **Dependencies** through `blocked::record_dependency(…, Source::Triage)`: a `Depends on #N` line
  in the description, a note "Gitoodo's triage found that this issue cannot start before then",
  and `blocked`. The classifier makes it `ready` once the named issues are closed
  (`dispatcher.md`, "Dependencies").
- **Questions** in the question format (`docs/question-format.md`), kind `clarification`, ids
  `triage-info-…`, `triage-decision-…` and `triage-dup-…`, addressed to the repository's human
  (else the author), and `needs-human`, which holds the issue back from the dispatcher until it
  is answered. Questions go only to issues of trusted authors (the repository's human or a
  collaborator with write access); a stranger's issue first goes through the intake's approval.
  - `needs_decision`: only what a person alone can decide (product, priority or scope, access
    they control, a trade-off users notice). Each question is checked before it is asked
    (#1566): it ends in `?`, says why it matters (a context line), and has 2–4 options each with
    its consequence plus a recommendation, or names exactly the one value it needs (a URL, an
    account), asked as text. An open "what is missing" or "more information" question is never
    asked, in any language; any other question that fails the check, and every detail the model
    called missing (the earlier `needs_info`), goes to the worker. When no question is left, the
    issue is ready.
  - Technical details (tool versions to test, formats, test steps) are never a reason to wait:
    the note lists them as "The worker decides: …", so the worker and every reader see them.
  - A check on a real machine (a test on Windows, macOS or Linux, also in a native app) is a
    worker's job wherever a worker machine runs that system, also one offline right now: the
    prompt lists the machines, and a question whose `device` names such a system goes to the
    worker and leads its decisions. Only a check no machine can do is asked.
  - Duplicate, only at high confidence and with both summaries, the overlap and the difference, so
    the question stands on its own: "Duplicate – close #new, refer to #old", "Not a duplicate –
    both stay open, #new goes to a worker", "Merge – #old gets the content of #new, #new is
    closed". Without these parts the finding is dropped. The answer is applied by triage itself
    on the next poll (`triage.duplicate_answered`): close with a comment, or quote the content on
    the older issue and close.
- **One note** per triage, a collapsed `<details>` with type, priority, size, the reason, the
  readiness, dependencies and the labels set, marked as written by Gitoodo (its marker carries
  `ui=true|false`); its footer adds "Own triage rules were applied." when own rules went into
  the call ("Rules").

Forge writes hold the daemon writer's lock; the model call does not, so workers never wait for a
model. Before writing, the issue is read again: one that was closed or taken meanwhile is left.

## What the dispatcher does with it

- **Priority** orders the queue as it always did (`priority:p0` first, `read_model` score); an
  issue without one counts as normal.
- **Size and type choose the worker model** through the global table
  `ai.worker_model_rules` (`agent::issue_model`, #2319). Each of Claude Code, Codex, Gemini CLI
  and Antigravity has rows `size_s`, `size_m`, `size_l`, `ui` and `docs`. The UI row matches
  any UI label recognised by triage, including `area:ui`, `area/ui` and `ui`. The Docs row
  matches the existing Docs label recognised by triage, including `type:docs`.
  Nonempty matching rows compete; the strongest model wins. Empty rows do not compete, and no
  nonempty match means the configured worker model. Claude uses Opus > Sonnet > Haiku, Gemini
  Pro > Flash > Flash Lite, Codex Astra > Sol > Terra > Luna (then the newest version).
  Antigravity follows its catalogue's family order and then effort within the family.
  A `model:<alias-or-id>` label overrides the table. If several such labels exist, the first
  in lexical order wins, independent of the forge's label order.
  Unknown or unavailable entries use the worker model and carry a fallback reason. For Claude
  and Gemini, which expose aliases rather than a complete versioned catalogue, exact IDs are
  checked by the CLI; a refusal restarts once with the worker model. The existing machine
  fallback remains the last resort if that worker model is also unavailable.
  Without a saved table, the defaults follow the makers' own advice (`plan::sized_worker_model`,
  #2534, as of 2026-11) while `ai.triage.small_task_model` is on: sizes S and M run on the
  maker's everyday coding model where the worker model is its strongest (Claude Opus → Sonnet,
  Codex Astra → Sol of the same version where offered), Gemini Pro → Flash and Antigravity's
  strongest → Hydrogen only for S; L keeps the worker model. The smallest tiers (Haiku, Terra,
  Luna, Flash Lite) are never a default for coding. Saving a table replaces that inheritance.
  The settings API `get_worker_model_rules` returns the effective table;
  `set_worker_model_rules` saves just that table. `get_settings`/`save_settings` also carry it.
  Every choice is logged as `dispatch.issue_model` and exposed as `WorkerInfo.model_choice`
  and JSON in `GITOODO_MODEL_CHOICE`. SSH launches, account switches and dispatcher takeovers
  retain it; a runtime refusal updates the choice and logs `dispatch.model_fallback`.
  A satellite also reports model refusals on exit (`ExitInfo.model_refused`), so a CLI that
  exits immediately takes the same fallback as one displaying an error at its prompt.
- **Questions hold the issue**: `needs-human` keeps it out of the queue until the answer.
- **Type** can select a model through the Docs row; it does not select the worker's agent or host.

## In the queue

The issues triage still has in its line show first in the queue beside the sessions, in its order,
tinted in triage's blue (`--color-kind-triage`; the resolver has violet, workers stay neutral) with
the "Triage" marker, icon and name. Each pass keeps
the line per repository in `triage.json` (`pending`, oldest first, with the time of the pass); the
read model carries the place as `triage_waiting` while the issue is free (no lease, not stuck). A
line older than 15 minutes (`PENDING_FRESH_SECS`, triage switched off or paused) shows nothing.

## System row and status bar

Triage runs no session, so it shows as one calm line of its own above the sessions of a repository
or of all of them, tinted like its queue entries, with one sentence for its state:

- **Older issues:** "Triage · assessing older issues · 53 of 141 · ~15 min left", with a thin
  progress bar along the line. The time left comes from the run's pace since it last paused for
  a reason of its own (usage, a cap, a fault) and shows once at least 3 issues and 2 minutes
  give an honest estimate.
- **New issues:** "Triage · assessing new issues: #1512" while a call runs on one.
- **Waiting:** one plain sentence with the reason and when it goes on: "waits until your usage
  is below your threshold again", or for a chosen cap "paused, your daily limit is reached:
  continues tomorrow from 01:00" with "Change limit", which opens the AI settings at the limit.
  Only a cap gets the action; the threshold is the workers' own.
- **Idle,** or held by something the user cannot act on there (no agent, the runaway guard):
  no line. A fault shows on the status page once it lasts.

The day's calls stand only in the tooltip. The status bar says the same in short ("Triage: older
issues 53 of 141", "Triage: web #1512", "Triage: daily limit reached") and nothing otherwise.
Both read `triage_status` (its `current` from the call mark `triage-call`, its `triage` detail
per repository: calls today, a chosen cap, used up, waiting, why they wait, since when the
line's first issue is first, the older issues), polled once for both every 10 seconds.

## Status page

Triage has its own line on the status page, after the workers, read from `triage.json` (its
`pulse`, `crates/core/src/step_status.rs`) by the app command `triage_status`:

| State     | When                                                                                                                                                                                                                                                                                                                                                                                   |
| --------- | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Running   | A call runs, or one ended in the last 10 minutes: "Working on web #812 · 2 waiting"                                                                                                                                                                                                                                                                                                    |
| Ready     | Switched on, nothing runs; issues that merely wait say so ("2 waiting") but are not "running"                                                                                                                                                                                                                                                                                          |
| Off       | Switched off in every repository whose autopilot is on; not a problem, "All running" holds                                                                                                                                                                                                                                                                                             |
| Needs you | A cap the user chose is used up in every repository where issues wait: "issues are assessed again from 01:00", with "Change limit"                                                                                                                                                                                                                                                     |
| Disturbed | No coding agent installed (no small model), calls failed twice in a row (every installed agent passed over for a cause the person must fix names it and the agent), or the line's first issue has not moved for more than 10 minutes with nothing else to explain it (then "Restart" restarts the background service). Counts like every other problem in "All running" and the header |

An agent at its usage limit or above the threshold is no fault: triage waits for it and the line
says so. The runaway guard shows as a fault only after it tripped for two hours in a row. The
next triaged issue clears a fault. The shape (`StepStatus`: on, last issue, waiting, fault) is
the same for every background step; another step adds an entry to `STEP_IDS` in
`src/views/status/model.ts` and its reader. The resolver's line says when its waiting attempts
wait for a free worker slot.

## Logs

`triage.*` events, with the issue key, agent, model and token counts, never the issue text or the
model's answer: see `docs/logging.md`, "Triage".
