# Memory

Knowledge that comes up again across repositories: where a credential is kept, how a recurring
situation is handled, what the user prefers. Gitoodo keeps it in one durable store, short entries
with a token estimate each, so what goes into an agent's context stays small and visible.

Memory holds only harness-wide lessons: how workers operate in any repository (tools, workflows,
machines, forge, Gitoodo itself). What concerns one repository, its code, its tests or its
libraries, becomes a [repository note](#repository-notes) and reaches that repository's context
files (CLAUDE.md, AGENTS.md, …) through the context optimisation, by pull request (#2241) from
the forge host's worker account when one is set, like every other write of the orchestrator
(#764).

The store and its rules are in `crates/core/src/memory/`; the command line is `gitoodo memory`.

## Entries

| Field                | Meaning                                                                                         |
| -------------------- | ----------------------------------------------------------------------------------------------- |
| id                   | Number, never reused                                                                            |
| scope                | `global`, or one repository (`owner/name`) of one forge account (older entries, see below)      |
| kind                 | `fact`, `procedure`, `preference` or `location` (where something is found)                      |
| text                 | At most 2,000 characters, trimmed                                                               |
| origin               | Who wrote it: `human`, `worker` or `optimization`                                               |
| status               | `active` (in use), `proposed` (awaits confirmation) or `disputed` / `archived` (kept, not used) |
| pinned               | Listed first                                                                                    |
| use count, last used | Counted when an entry is used; no new version                                                   |
| created, changed     | RFC 3339 timestamps (UTC)                                                                       |
| version              | Number of the current version in the history                                                    |
| tokens               | Rough estimate: a quarter of the characters, at least one per word                              |

Every change (text, kind, scope, status, pin) writes a new version into the entry's history with
what changed (`created`, `edited`, `approved`, `archived`, `restored`, `reverted`), who changed it
and when. Reverting to an older version is itself a new version, so nothing is lost. Removing an
entry deletes it and its history for good; archiving is the way to put one aside.

## No secrets

Tokens live in the system store only. A text that looks like a secret is refused, naming the kind
found but never the value: known token prefixes, private key blocks, cloud access key ids, signed
web tokens, a password in a URL, a value right after a secret's name (`password=…`,
`API_TOKEN: x8!…`) and long random strings such as a bare 40-hex token. Where a secret is found is
welcome: "Dev forge token: login keychain, service `forge-dev`, account `ci`", a file path, an
environment variable's name.

## File

`memory.sqlite` in the config folder (`paths::config_dir`, `GITOODO_CONFIG_DIR` in tests), readable
by the user only. Unlike the volatile state database it is the only copy of what people taught
Gitoodo and is never rebuilt:

- The schema version is SQLite's `user_version`; each version is one step in `schema::MIGRATIONS`.
- Opening an older file first copies it beside itself (`memory.sqlite.v<N>.bak`), then runs the
  missing steps in one transaction; a failing step leaves the file at its version.
- A damaged file or one of a newer version than the build knows is refused and left untouched.

## Command line

```text
gitoodo memory list [--repo <owner/name> [--account <id>] | --global] [--kind <kind>] [--status active|proposed|disputed|archived|all] [--json]
gitoodo memory show|archive|remove <id> [--json]
gitoodo memory add --kind <kind> [--repo <owner/name> [--account <id>]] [--origin <origin>] [--status active|proposed] [--pin] (<text> | --text-stdin) [--json]
gitoodo memory edit <id> [--text <text> | --text-stdin] [--kind <kind>] [--repo … | --global] [--status <status>] [--pin|--unpin] [--json]
gitoodo memory review <id> (<note> | --text <note> | --text-stdin) [--json]
```

- `list` shows active and proposed entries by default; with `--repo` it shows what applies there
  (the global entries and that repository's), and ends with the count and the token total.
- `--repo` without `--account` takes the account that has the repository in the configuration
  (or the only account); several matches ask for `--account`.
- `add` from a person is active at once; from a worker or the optimisation it waits as proposed.
- `show` prints the entry and its history, newest first, and a waiting note.
- `review` leaves a note for the next optimisation run on an active or proposed entry (see
  "Notes for the next run"); an empty note withdraws it.

## In the app

Settings → AI agents → Memory (#2075, `src/views/memory/`) shows the same store; every request goes
through `gitoodo_core::memory::page` (Tauri command `memory`), with the same checks as the command
line and the person as origin.

- **List:** every entry with kind, scope, status, origin, use count, last use and token estimate.
  What waits for a person (proposed, disputed) comes first, then pinned entries. Filters: scope
  (all, global only, or one repository, which shows the global entries and its own, as a worker's
  brief takes them), kind and status (active and proposed by default, one status, or all with the
  archive). The line above the list sums the tokens of the shown entries; the toolbar the tokens of
  all active entries.
- **Entries:** add and edit (scope, kind, text with a live token estimate, pin), pin and unpin,
  confirm a proposed entry (active), keep a disputed one in use (its reason is shown), restore an
  archived one to the status it had before Remove (a removed proposal waits again).
- **Remove (#2236):** one action for every status. It archives the entry: kept with its history,
  no longer given to workers. A note confirms it with "Undo", which sets each entry back to the
  status it had before (an entry that was archived already stays so). Delete for good, entry and
  history, exists only in the "Archived" filter view, for one entry or the ticked ones, after a
  confirmation; the core refuses it for any entry that is not archived (`not_archived`).
- **Selection (#2236):** each entry has a tick box; "Select all" ticks every entry the filter
  shows. The bar acts on the ticked entries: Remember (active), Remove, Change scope (all
  repositories or one), and in the archive view Delete for good instead of Remove. A batch is one
  transaction (`gitoodo_core::memory::batch`): a refusal for one entry changes none.
- **History:** every version, newest first, with what changed and who; "Restore this version"
  writes it back as a new version.
- **Optimise with AI:** the button does what `gitoodo memory optimize request` does and is off while
  a run is requested or the automation is switched off; the page looks again every 15 seconds until
  the run is in. The newest ten runs show their changes as line diffs with the token saving, what
  waits for a person first: waiting changes are applied or discarded, applied ones undone (one or
  all), contradictions are only shown; Discard all, shown once two or more wait, also discards the
  run's proposed rule cuts. An undo that finds an entry changed since leaves that change and says
  so; the entry's history still restores any version.
- **Rule cuts:** a proposed (or undone) cut is applied or discarded, an applied one undone; an
  outdated one shows why ("Rule cuts" under Optimisation).
- **Delete entry** on a waiting change (also one set aside by a note, or a kept entry): asks inline,
  then archives the change's entries with their history in place of the proposal; the change shows
  "Deleted", and Undo (in the note and on the change) brings the entries and the waiting change
  back.
- **Comment** on a change or on an entry (active or proposed): a note for the next run, inline,
  at most 500 characters and checked for secrets like any text. A waiting change about the entry
  is set aside ("Set aside"); the entry shows "Your note: …" with Withdraw. Once saved, the note
  offers "Optimise now" unless a run is requested already or the automation is off. The run's
  answer shows the note it replies to.
- Refusals come back as codes the page words in the user's language; a refused text is never
  quoted back. A damaged memory file or one of a newer schema is named and left untouched.
- The browser demo (`src/platform/demo/memory.ts`) has a memory with every status and one run;
  `?memory=empty` starts without.

## In the inbox

What workers propose for every repository waits where a person decides anyway (#2236,
`gitoodo_core::memory::inbox`): as "Remember?" cards under "Asked of me", on the desktop
(`src/views/questions/MemoryCards.tsx`, Tauri command `memory_inbox`) and on the phone (the
`memory` capability, [mobile.md](mobile.md)).

- **Global proposals only:** the memory serves Gitoodo's workers across repositories. A lesson
  for one repository is a [repository note](#repository-notes) since #2241: no memory entry and no
  card.
- **One card per worker run:** the proposals of one run share a card, each with its own decision.
  The run is recorded with the entry (column `run`, schema version 4): the dispatcher's run id,
  else the lease; a satellite's run id, else `<issue>@<lease start>`. Entries from before share
  the card of the issue whose worker proposed them first.
- **A card shows** each entry's text, kind, scope ("All repositories") and token estimate, and the
  run's origin with a link to its issue (when the account is still configured).
- **Decisions:** Remember (active), Remove (archived; the note offers Undo, which puts it back on
  its card) or Edit, then remember (the edited text and the status in one version). Each takes
  effect at once and is a version by the person in the entry's history, as on the memory page. An
  entry decided elsewhere meanwhile is refused with `decided` and the cards are read again.
- **Several at once:** while more than one entry waits, each has a tick box, with "Select all"
  above the cards and the bar Remember, Remove, Change scope (the configured repositories come
  with the reply). The batch is all or nothing: one entry decided elsewhere refuses it. A proposal
  moved to one repository leaves the cards and waits on the memory page. The phone ticks too, with
  Remember and Remove; Change scope stays on the desktop.
- **No new card** for a near duplicate (it counts toward the existing entry) or for an entry the
  three-issue rule makes active.
- **Local and quiet:** no forge issue is made (memory is private). The cards count toward "needs
  you", the badge and the phone's badge, but never notify ([counters.md](counters.md)).
- The memory page stays the full view; its line "N entries wait for your decision" links to "Asked
  of me" while global proposals wait.

## In a worker's brief

Every worker gets a short `## Memory` section at the end of its brief (#2072,
`orchestration::brief::memory_section`): the active entries that apply to its repository (the
global ones and that repository's of that account; proposed and archived entries never).

- Order: pinned first, then the most used, then the most recently used or changed.
- Budget: the complete section (heading, separators and omission count included) stays within `dispatch.memory_tokens` tokens (default 500, at
  most 8,000; `0` gives workers no memory), by the same estimate as above. An entry whose line no
  longer fits is skipped, a later shorter one may still fit; a pinned entry is first in line but
  not exempt.
- Entries left out are only counted (`(3 more entries left out for the token budget.)`), never
  shown.
- Each entry shown counts a use (use count and last used) when the brief is handed out.
- Without a memory file, without applicable entries or when none fits there is no section, and
  the brief still gives the learning rule when memory is enabled. A memory file that cannot be read is logged
  (`dispatch.memory_unreadable`) and the worker starts without it.

## Reference documents

Besides entries the memory holds the person's reference documents: their own definitions and
standards with title, summary, aliases and full text (table `documents`, schema version 8). A
document can also be a folder with a small index of its files. Every AI step gets a glossary of
them and the full text of those its task names, and `gitoodo knowledge show|search` reads the
rest, on worker machines through the main host. The optimisation never receives, changes or
archives them. Details, the audit of every AI entry point and the memory page's editor and
one-time scan: [global-knowledge.md](global-knowledge.md); folders and "Find proposals":
[Folders and discovery](global-knowledge.md#folders-and-discovery).

## Learning from workers

Use `gitoodo worker remember --scope global|repo --kind <kind> --text "<text>"` for recurring
knowledge that a later worker cannot read from the code. Global scope is for how workers operate
in any repository; `--scope repo` writes a note for the worker's repository instead of a memory
entry (see [Repository notes](#repository-notes)); `--everywhere` confirms a global lesson the
rules cannot place (see [Global or one repository](#global-or-one-repository)). Add
`--from-answer` when a person's answer applies beyond the current issue. Proposals and dispute
reasons pass the memory's secret check.

The learning rule in the brief (`LEARNING_RULE`, #2236) asks for few, short proposals: memory
holds lessons about how Gitoodo's workers run that help in every repository; what holds for one
repository goes in with `--scope repo` as that repository's note, which the context optimisation
curates into its context files (#2241). At most one entry per run, only what would have saved a
later run time or a failed attempt, nothing that is in the repository or follows from a test
failure, nothing about single test cases. Gitoodo enforces the hard part and tells the worker why:

- at most 40 words and about 80 tokens per proposal (`learn::MAX_PROPOSAL_WORDS`,
  `MAX_PROPOSAL_TOKENS`);
- at most one new entry per run (`MAX_PROPOSALS_PER_RUN`); a proposal that matches an existing
  entry only counts toward it and is not limited.

A matching proposal counts once per issue, including on retries. Exact and near duplicates
share an entry. A proposed entry becomes active after proposals from three distinct issues or
when a person runs `gitoodo memory edit <id> --status active`.

Use `gitoodo worker dispute <id> --reason "<reason>"` for an incorrect or outdated entry.
Its history retains the reason. Workers stop receiving it until a person restores it.

## Repository notes

A note is one lesson about one repository of one account (`repo_notes` in `memory.sqlite`, schema
version 5, `crates/core/src/repo_context/notes.rs`): kind, text, token estimate, where it came from
(issues, or the memory entry it replaced), how often it was seen and the run that handled it. Notes
never go into a worker's brief and never become an "Asked of me" card; they wait for the next run
of the [context optimisation](orchestrator/automations.md#context-optimisation-2241), which takes
each one into the repository's context files or says why not. The same note from several issues
is one note seen more often. `gitoodo context notes <owner/name> [--all]` lists them; the repository
settings show how many wait.

### Global or one repository

Memory is for the Gitoodo harness as a whole: lessons that hold in every repository. What holds
only for some repositories (their code, stack, tools or tests) or names a person is no memory
entry, whatever scope the worker chose. Cheap word rules decide first
(`crates/core/src/repo_context/scope.rs`), in this order:

1. It names a person: a forge mention (`@login`), a name after "ask", "tell", "ping" and the like,
   or a capitalised name before a verb of what people do ("… does not create …"): a note.
   Roles ("the user", "the maintainer") and product names are no person.
2. It says it holds in every repository: global.
3. It names the repository it came from, "this repository" or "this project", one of Gitoodo's
   commands for working on Gitoodo itself (`gitoodo trace`, `doctor`, …), a source path or file
   (`src/…`, `*.rs`, `*.tsx`, …) or a code identifier in backticks (not an all-caps environment
   variable): a note for the repository it came from.
4. It names a part of a project's stack: a language, runtime, database, framework or its tools
   (PHP, Composer, MySQL, Bun, Gradle, Clippy, …; general tools every worker uses, such as git,
   ssh or npm, are not in the list): a note.
5. Otherwise words decide: only harness words (forge, branch, rebase, push, worktree, keychain,
   ssh, Gitoodo, …) give global, only code words (test, schema, fixture, library, function,
   module, …) give a note, both or neither leave it undecided.

The rules run in the core when the worker proposes (`crates/core/src/memory/learn.rs`, `apply`),
not only in the prompt. A global proposal the rules place in one repository becomes a note of the
worker's repository, also with `--everywhere`, and the worker reads why; it never becomes a memory
entry or a "Remember?" card. A proposal the rules leave undecided is refused with both ways out:
the worker, a model already in the loop, sends it again with `--everywhere` (it holds for workers
in any repository) or with `--scope repo`. In the migration an undecided entry stays global.

The tests hold anonymised lessons workers really proposed for every repository: a jitter-buffer
latency check of one app, a linter version's test-helper setting, a database trick of one project,
`gitoodo trace` usage and a satellite limitation that names a person all become notes and no card
(`memory/learn/tests.rs`, `repository_lessons_never_become_memory_cards`); "Rebase the branch on
origin/dev before pushing; the forge only takes fast-forward merges." stays global.

### Migration (schema version 5)

Opening an older `memory.sqlite` (after its backup, see [File](#file)) runs once:

- Every repository entry in use (active or proposed) becomes a note of that repository and is
  archived; a disputed one is archived without a note, a person had doubts.
- Every global entry in use that a worker or the optimisation wrote and that has a proposing issue
  is classified as above. One about a repository, its stack or tools, or one that names a person,
  becomes a note for each repository it was proposed from (sources: `memory #<id>` and the issues)
  and is archived, so it leaves the "Remember?" cards and waits as input of that repository's
  context optimisation. Entries a person wrote, disputed entries, entries without a proposing issue
  and undecided ones stay global.
- Each archived entry gets a new history version naming why and where it went, so "Restore this
  version" brings it back.
- The counts are logged once (`memory.global_rerouted`: global entries in use before and after,
  rerouted, notes written, undecided).

The design keeps three lifetimes separate. The issue and its latest human answer determine
the current task. Session continuation preserves unfinished work. Memory carries short lessons
that another worker can verify and reuse. Only the first two need the details of the current run.
The private, versioned store above owns durable lessons across sessions.

| Evidence                            | Observation                                                                                                        | Decision for Gitoodo                                                                                         |
| ----------------------------------- | ------------------------------------------------------------------------------------------------------------------ | ------------------------------------------------------------------------------------------------------------ |
| S1, provider engineering guidance   | Clear rules and selective retrieval reduce the amount of context a worker has to interpret.                        | Give each recurring situation one trigger, one action and an observable completion condition.                |
| S2, provider caching guide          | Prefix reuse depends on message order and the model's cache rules.                                                 | Keep stable rules in a consistent order where the adapter permits it. Measure cache reads on rendered input. |
| S3, provider compaction guide       | Continuation state can be opaque and tied to a conversation protocol.                                              | Keep inspectable, editable lessons separately from compacted sessions.                                       |
| S4, open-source graph orchestrator  | Per-thread checkpoints and namespaced long-term records have distinct lifetimes.                                   | Update one scoped lesson at a time and retain its history.                                                   |
| S5, open-source coding orchestrator | Repository instructions load broadly. Specialist guidance can load on a keyword or path match.                     | Keep mandatory workflow rules in the brief and load platform-specific examples when applicable.              |
| S6, open-source team orchestrator   | Scope, relevance, recency and explicit forgetting affect retrieval. Extraction can fall back to saving full input. | Apply scope before ranking. Discard failed extraction to keep raw transcripts out of memory.                 |
| S7, context adaptation study        | Repeated whole-document rewriting can lose specific lessons.                                                       | Review incremental edits against the previous version and preserve conditions when consolidating.            |
| S8, open-source coding environment  | Each bot keeps lessons across jobs. Scheduled upkeep follows activity and supports review and undo.                | Run consolidation when there is evidence to review. Let people inspect and reverse individual changes.       |

The sources establish no universal instruction length. An installed agent can add its own tools,
rules and project files. Use the budget in [the worker brief](#in-a-workers-brief) for the complete
rendered memory section. Calibrate its estimate against actual input across languages, long paths
and code fragments before using it for model capacity planning.

### Learning and forgetting

Store a reusable observation with its condition in the text. For example, “On Windows, use a
clean test profile when checking installer path handling.” Keep a credential lookup to its
location. Reject suspicious values before saving proposals, dispute reasons or optimisation
output. Keep raw issue bodies, environment dumps and transcripts out of the store. Global
scope is appropriate for a preference explicitly shared across repositories. A similar lesson
from another repository alone gives no basis to widen its scope.

Use the three-issue promotion rule above. Brief inclusion increments a use counter, so a
frequently shown entry can outrank an equally helpful new one. Inclusion measures exposure.
Evaluate usefulness separately through outcomes and disputes. When a tool changes, recheck
procedures that depended on its old behaviour. Archive obsolete knowledge with its history.
Removal erases live history; migration backups can still contain older versions.

### Periodic optimisation and human review

The design for #2074 runs periodic or requested reviews through the automation usage gate.
The agent proposes same-scope merges, shorter wording, archives and conflict reports.
Gitoodo validates each proposal and records the diff, estimated saving and affected versions.
Human-authored and pinned entries require approval before changes. Undo restores an earlier
version as a new revision. A later edit makes a pending change stale. A suggested cut of a brief
rule is applied per installation by a person and undone again; a change of Gitoodo's own rule text
drops it. The memory page in #2075 gives people access to the entries,
editing and optimisation on request. The CLI and app should use the same store and validation.

### Writing and evaluating the brief

Keep delivery, approval, isolation and secret-handling rules unconditional. Put the current
human correction near the task. Label retrieved entries as prior observations and keep their
text inside data boundaries. A lesson cannot grant permission. Avoid repeating an entire
playbook on resume. For a specialised check, give a discoverable pointer and the condition
under which to read it. For example, “When changing installer path handling, run the Windows
installer checks in a clean test profile.” A worker can act on this sentence without loading
every platform's installer procedure.

Compare the existing brief, a shorter brief and memory-enabled runs on comparable held-out
issues. Freeze the base commit and memory revision before each replay. Record agent/model,
rendered input, cache reads, output and curation tokens. Compare total tokens per accepted
result alongside repeated errors, review rounds and later fixes. Include stalled and failed
runs. Keep a wording change only when it preserves required actions and the quality of the
result. [Token efficiency](token-efficiency.md) records earlier measurements.

## Optimisation

An agent consolidates the memory for token efficiency and usefulness (#2074,
`crates/core/src/memory/optimize.rs`). It never writes the store itself: it reads the memory and
answers with proposals, and Gitoodo checks, records and applies them.

### When it runs

- **On a schedule:** the prompt automation `memory-optimization` (Mondays at 04:00 local time) is
  added to `automation-jobs.json` once per installation (marker
  `memory-optimization-job.json` in the state folder); a person can change its schedule, switch it
  off or remove it, and a removed job stays removed. Its precheck `memory_optimization` starts a
  session when something other than the optimisation changed the memory
  since the last run, when this build's worker rule texts differ from the last run's, when a
  week has passed (entries age even without edits), or when a person asked for a run.
  The first run also reviews the harness rules when the memory is empty. No hit, no session, no usage.
- **On request:** `gitoodo memory optimize request` (the app's button does the same) adds the job
  when it is missing, leaves the marker `memory-optimization-requested` in the state folder and a
  "run now" request; the dispatcher starts the session on its next pass, through the usage gate
  like any automation. A switched-off job refuses the request. The marker goes when an answer is
  handed in.

### The session

The global instructions get the same care as each repository's context files (#2241): the memory
stays free of contradictions and as small as it can. The session is told to merge duplicates and
near duplicates, shorten wording without losing a fact, archive outdated or long unused entries and
entries that hold only for some repositories or name a person, and to report every contradiction
as a `conflict` instead of picking one side; a person decides those on the memory page.

The session is told to run `gitoodo memory optimize input`, which prints as JSON:

- every active and proposed entry with its token estimate, use count and last use, `protected`
  (pinned, or created or edited by a person) and `unused` (active, not pinned, not used for 90 days,
  `--unused-days` changes it), and `review`: a person's note the run must answer;
- the worker rule texts every brief carries (`brief::rule_texts`), each with its token estimate,
  and `local`: the shorter text a person applied on this installation, if any;
- earlier proposals a person rejected or undid, so they are not proposed again;
- the answer format.

It hands its answer in on standard input with `gitoodo memory optimize submit` (`--check` shows the
result without changing anything):

```json
{
  "changes": [
    {
      "action": "merge",
      "ids": [1, 2],
      "text": "Dev forge token: login keychain, service forge-dev",
      "reason": "same location twice"
    },
    {
      "action": "shorten",
      "ids": [3],
      "text": "Signing fails: rebuild unsigned.",
      "reason": "wordy"
    },
    { "action": "archive", "ids": [5], "reason": "unused for 200 days" },
    { "action": "conflict", "ids": [6, 7], "reason": "two ports for the e2e forge" },
    {
      "action": "rewrite",
      "ids": [8],
      "text": "The build server's disks are local now.",
      "reason": "the note says the provider is gone"
    },
    { "action": "keep", "ids": [9], "reason": "a worker used it last week" }
  ],
  "cuts": [{ "rule": "release", "text": "shorter rule text", "reason": "same meaning" }]
}
```

The JSON object alone or the last fenced `json` block of a longer text is read.

### What Gitoodo does with the answer

Each change is checked; one that does not hold is skipped and named with the reason (unknown or
archived entry, an entry in two changes, a merge across scopes or of one entry, a text that saves no
tokens or looks like a secret, at most 40 changes and 5 cuts per run). Each kept change gets a line
diff (`- ` before, `+ ` after) and its token saving. Then:

| Change   | Entries nobody protects                                       | Pinned, or written by a person |
| -------- | ------------------------------------------------------------- | ------------------------------ |
| merge    | the first active entry gets the text, the others are archived | waits for approval             |
| shorten  | the entry gets the text                                       | waits for approval             |
| archive  | the entry is archived                                         | waits for approval             |
| conflict | reported only, nothing changes                                | reported only                  |
| rewrite  | waits for approval (answers a note)                           | waits for approval             |
| keep     | reported with its reason (answers a note)                     | reported with its reason       |

An answer to a note always waits for the person, even on an entry nobody protects.

Every write is a new version by `optimization` in the entry's history. The run is kept in
`memory.sqlite` (table `optimizations`, schema version 3) with every change, its state (`applied`,
`pending`, `rejected`, `undone`, `reported`, `stale`, `revisit`, `removed`) and the savings:
applied, waiting, and per worker brief through the proposed rule cuts.

### Rule cuts

A rule cut is a shorter text of one worker rule (`brief::rule_texts`). Its placeholders
(`<language>`, `<run>`, `<machine>`, `<system>`) must stay, or the cut is skipped. It waits as
`proposed` until a person applies or discards it. Applied, it is a local override of that rule on
this installation: kept in `memory.sqlite` (table `rule_overrides`, schema version 6) with a digest
of Gitoodo's own text it was made from, and every later worker brief, the dispatcher's and
`gitoodo worker context`'s, carries the shorter text (`brief::Rules`). On the computer Gitoodo runs
on, the machine rule uses the cut only when it keeps the words that say "a worker machine", which it
then swaps; otherwise that computer keeps Gitoodo's text. Undo (`undone`) brings Gitoodo's own text
back, and an undone cut can be applied again. Applying a later cut of the same rule replaces the
earlier one (marked `undone`, "replaced by …").

When a newer Gitoodo changes its own text of the rule, the digest no longer matches: the override is
dropped the next time the memory is read (brief, page, command line, optimisation input) and the cut
shows as `stale` with the reason. Applying a cut made from an older text makes it `stale` at once.
A rule override is never a reason to change Gitoodo's code; a person who wants the shorter text for
everyone proposes it by pull request.

### Notes for the next run

A person can answer a proposal, or any active or proposed entry, with a note ("this server no
longer uses that provider"): `gitoodo memory review <id>` or Comment on the memory page. The note
is kept with the entry (column `review`, schema version 6), not as a version; it is checked for
secrets and is at most 500 characters. Waiting changes about the entry become `revisit` (set aside,
with the note). The note makes the next run due and is part of its input; the run must answer every
noted entry with exactly one change about it: `rewrite` (a new text, may be longer), `archive`,
`keep` with a reason, or a merge or shorten. The answer waits for the person and shows the note. The
note is used up once a change answers it; an answer that leaves it out is noted under the run's
skipped proposals and the note waits for the next run. Archiving the entry drops its note.

Delete entry on a waiting, set-aside or kept change (`gitoodo memory optimize remove <run> --change
<n>`) archives its entries with their history in place of the proposal; the change becomes
`removed`, and undoing it (`undo <run> --change <n>`) restores the entries and the change's former
state.

### Approve, reject, undo

```text
gitoodo memory optimize list | show <run> [--json]
gitoodo memory optimize apply <run> [--change <n> | --cut <n>]   # approve waiting changes, or apply a rule cut
gitoodo memory optimize reject <run> [--change <n> | --cut <n>]  # neither: all waiting, cuts too
gitoodo memory optimize undo <run> [--change <n> | --cut <n>]    # a change, a removal or an applied cut
gitoodo memory optimize remove <run> --change <n>                # archive the change's entries instead
```

- Applying, approving and undoing a run saves its entry versions and run record in one transaction;
  a failed write leaves all of them unchanged.
- `apply` writes waiting changes (all, or one); an entry changed since the proposal makes the change
  `stale` instead.
- `undo` writes every touched entry's former version back as a new version (nothing is lost); an
  entry changed since keeps its change, and the run notes why.
