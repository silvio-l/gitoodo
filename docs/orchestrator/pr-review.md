# Pull request review before the merge (#2134)

Green checks find what the tests know. They do not find a wrong condition the tests never
exercise, an unchecked input at a trust boundary or a caller the change breaks. Gitoodo therefore
reviews every worker pull request itself before the merge, with one rule above all others: report
only what holds up. A review that reports twenty points of which fifteen are false alarms stops
being read; this one checks every candidate against the code with the task to refute it, and only
what survives reaches the pull request.

Core: `crates/core/src/pr_review/`. Dispatcher step: `crates/cli/src/dispatcher_pr_review.rs`.
Settings: the repository's settings, section "Review" (`src/views/settings/RepoReview.tsx`).

## Switch and levels per repository

`repos[].pr_review` in `orchestration.json`, edited in the repository's settings:

| Field   | Values                                   | Default                                                 |
| ------- | ---------------------------------------- | ------------------------------------------------------- |
| `mode`  | `off`, `report` (report only), `require` | `report`                                                |
| `level` | `quick`, `standard`, `thorough`          | `standard`                                              |
| `agent` | `claude_code`, `codex`, `gemini`         | the worker's agent (Claude Code where it cannot review) |
| `model` | a model of that agent                    | the agent's worker model                                |

- **Off:** no review; green checks are enough, as before.
- **Report only:** the review runs before the merge and reports. Important findings go back to
  the worker (below); a review that cannot run (agent missing, signed out, at its usage limit, a
  checkout that fails) never holds the merge, and the merge waits for a running review at most
  45 minutes (`store::REPORT_WAIT_SECS`).
- **Must pass:** the dispatcher merges only once the review passed on exactly the head it merges:
  it ran there and left no important finding open (`Record::passed`, `Style::reviewed_head`). It
  then merges itself, never through the forge's auto-merge, which would merge a later push
  unreviewed. A review that cannot run is tried again after 10 minutes, at most three times on one
  head; after that, or when important findings stay after the worker had them, the issue goes to
  `needs-human` with a notification.

What a level runs (`prompt::plan_for`):

| Level    | Finders                                                                        | Checks per candidate              | Calls   | Typical time      |
| -------- | ------------------------------------------------------------------------------ | --------------------------------- | ------- | ----------------- |
| Quick    | 1 over all angles                                                              | one call checks all together      | 1 to 2  | a few minutes     |
| Standard | Adaptive: 1 (docs/i18n or small diff), 2 grouped (medium), 5 (large/high-risk) | batched (all for small/docs, ≤ 4) | 1 to 8  | depends on diff   |
| Thorough | 5: logic, security, edge cases, contracts, weakened checks                     | 2 independent, both must confirm  | 5 to 45 | up to ~30 minutes |

In `Standard`, pure documentation/prose/i18n diffs (`DiffProfile::Docs`) run one focused finder
(contracts, logic and weakened checks) and verify all candidates in one call (at most 2 calls). For `.txt` files,
only recognized prose names such as `README.txt` qualify. The ambiguous `.ftl` template extension
does not qualify as translation data. Local `action.yml`/`action.yaml` files, `.cargo`
configuration and `tsconfig*.json` files keep full depth even inside translation directories.
Small non-high-risk code diffs
(up to 3 files and 40 changed lines, `DiffProfile::Small`) bundle all five angles into
one finder and one batched check (at most 2 calls). Medium non-high-risk code diffs (up to 8 files
and 200 changed lines, `DiffProfile::Medium`) run two grouped finders (`logic + edge cases`,
`security + contracts + weakened checks`) and verify candidates in file-grouped batches of up to 4. Large, truncated
or structural changes (renames, binary files, mode changes, symlink targets) and security-/trust-sensitive diffs (such as auth, secrets, tokens, approvals, CI workflows, automation scripts, build manifests or agent skills and
instruction/config files, `DiffProfile::Full`) keep all five separate finders and verify candidates
in file-grouped batches of up to 4.

The **weakened checks** angle (#2350) looks for removed or loosened assertions, newly skipped or
ignored tests (`#[ignore]`, `.skip`, `@Disabled`, `xfail`), changed thresholds or tolerances,
changed promises (`.gitoodo/promises.md`) or spec/model files, and checks that call nothing or
assert tautologies. A deterministic diff scan (`pr_review::weakened::scan`) feeds clear cases into
the same merge and counter-check pass alongside the finder; every finding stays `important` unless
the counter-check confirms that the issue explicitly asked for that change.

At most 8 / 12 / 20 candidates (the heaviest first) go to the checks. The settings page says this
in every app language, light and dark.

## How a review runs

1. **Gate** (`store::gate`). While the dispatcher waits for a delivered pull request to merge, the
   review step runs after the review feedback round and before the merge attempt, at most every
   30 seconds: pass, start a review, wait for it, hand findings over, or hold. Before starting a
   review (or handing findings over), the dispatcher checks `pull_state`: an already merged or
   closed pull request never starts a review (`Done::Closed`) and is settled through the watch step.
   If the status query fails, the dispatcher keeps the entry pending for its next poll.
2. **Start.** Only on the main host, at most two reviews at once, and only while the agent's login
   is below the usage threshold for new workers (`dispatch.usage_threshold_percent`, the same
   usage cache as triage). `job::run` verifies again that the pull request is still open before
   fetching or setting a status check.
3. **Pre-check and checkout** (`checkout::prepare_if_changed`). Base and branch are fetched into
   the repository's clone with the connected account (token only in the scratch fetch, never in the
   clone or the worktree). When an earlier review record exists for the same level (and the run is
   not forced), Gitoodo computes `git diff <fork point> <head>` directly in the clone (using cached
   objects first, with authenticated prefetch if needed) and compares its fingerprint first: an unchanged diff
   reuses the result before creating a temporary worktree. Only for
   changed or forced reviews is the head checked out detached in a temporary worktree with hooks
   off. The pull state is checked again after preparation (including unchanged diffs and checkout
   errors); a closed pull request skips status updates and agents, and its temporary worktree is
   removed. A failed state query defers the job without consuming a forced rerun or recording a
   checkout failure. For an open pull, the status check `gitoodo/review` goes to pending on the head commit.
4. **Same diff, same result.** The fingerprint of the diff (`diff::fingerprint`: files, added and
   removed lines, blob ids for binary files, without hunk positions or context) is compared with the last review's.
   Unchanged (a rebase onto a moved base, a squash, the dispatcher's own branch update): the last
   result holds for the new head, its status is set there and no worktree or agent runs.
5. **Find.** The finders chosen by `prompt::plan_for` run in the checkout, each with the diff, the
   issue title and the effective repository guidance, and may read the whole repository
   (read-only tools). Each answers a JSON list of points with file, line, severity (`important`,
   `note`), title and explanation, in the language on the forge. Points on files the diff does not
   touch are dropped.
6. **Refute.** Duplicates are merged first (`findings::merge`: same file, same place or nearly the
   same title; the heavier severity and every angle stay). Remaining candidates are checked with
   the task to refute them (in file-grouped batches in `Quick` and `Standard`, or two independent
   per-candidate calls in `Thorough`): the code already handles it, it misreads the code, it is
   about lines the change did not touch, or it is a preference. A check may lower the severity,
   never raise it; a Standard batch must supply an explicit verdict for every candidate or the review fails. Only what every check confirmed stays.
   If a verifier call fails in `Quick` or `Standard`, the review fails and retains usage from
   the calls that answered. In `Thorough`, a failed call drops only its candidate; findings
   confirmed by both independent checks remain. If every verifier call fails, `Thorough` also
   fails instead of returning a clean result.
7. **Order and reconcile** (`findings::reconcile`). The findings are ordered important first, then
   by file and line, and set against the findings the last review left open: one that is still
   there keeps its id and its comment, one the new state no longer has is resolved, a new one gets
   a stable id from its file and title.
8. **Report** (`publish::publish`, texts in `pr_review/texts.rs`, every forge language):
   - New findings on a line the diff shows go as line comments of one review (GitHub, Forgejo,
     Gitea: one review with every comment; GitLab: one discussion per finding at its line). A forge
     that refuses the whole review is asked comment by comment; a finding whose line it refuses, or
     that sits on no line of the diff, stands in the summary with its place (the fallback).
   - One summary on the conversation, edited by every later review: counts, each finding with its
     severity and place, what the new state resolved, and the note that the instructions come from
     trusted sources described below. Without a finding it is a short note ("No findings…"), never an empty list.
   - Resolved findings: answered in their thread and resolved where the forge can (GitHub, GitLab);
     on Forgejo/Gitea the summary lists them as resolved.
   - The status check `gitoodo/review` on the head commit: success without an important finding,
     failure with one, error when the review could not run (GitLab: `failed`); its line names the
     counts or the reason (at most 140 characters), its link the summary.
9. **Record.** `<state dir>/pr-review.json`, keyed like the leases: head, fingerprint, level,
   outcome, open findings, which ones went to the worker, failed tries, the summary comment, what
   all runs on the pull request used together and what the last run used on its own (`last`).
   Dropped with the merge; records untouched for 30 days go with the next write.

## What each review used (#2386)

Every run that called the agent keeps its own usage (`store::Usage`): when it ended, how long the
calls took, head and level, whether a person forced it, whether it failed, and its calls, input
and output tokens and the cost the agents reported (`store::Spent`). A run that failed after some
calls answered keeps what those used; they count too.

- **Summary.** The summary on the pull request names this review's duration, calls and tokens,
  and its cost only when every call's agent reported one (Claude Code does; others report none).
  Without that it says "cost unknown", never an estimate (`report::usage_line`).
- **Ledger.** `<state dir>/pr-review-runs.json` (`ledger`) keeps one entry per run for 30 days,
  also after the merge (at most 5000 entries, the newest). The repository's review settings show
  the last 30 days from it: number of reviews, tokens (input and output), the cost (whole only
  when every run reported one; otherwise the known part, marked as incomplete, or "cost unknown"),
  the latest ten runs one by one, and the open pull requests the review knows with what their last
  review used (`overview::of_repo`, Tauri command `repo_pr_review_usage`).

## Review again on request (#2386)

Without a push the review answers a diff that did not change in content with its last result. A
person can start it again for the current head anyway, say after the review instructions changed
or when they distrust a result:

- **On the pull request:** a comment whose first line is `/gitoodo review` (case and surrounding
  blanks do not matter) on the conversation. The dispatcher reads it with the review feedback
  (`review_feedback::sort` hands commands apart; they are never feedback for the worker) and asks
  the forge for the author's permission on the repository (`user_permission`): only write,
  maintain or admin access starts the review; anyone else's command starts nothing and gets no
  answer. Works the same on Forgejo, Gitea, GitHub and GitLab.
- **In the app:** "Review again" at an open pull request in the review settings
  (`repo_pr_review_rerun`). The app only writes the request; the dispatcher grants it for the head
  the forge reports at its next look.

Each head gets at most one forced run (`rerun::grant`, `<state dir>/pr-review-reruns.json`): a
second command on the same head starts nothing and the dispatcher answers that it already ran; the
app shows "already reviewed again" instead of the action. After the next push a forced run is
possible again. A forced run skips the "same diff, same result" step, runs the full review at the
repository's level and says in the summary that it was started on request. With the review off for
the repository the command starts nothing and the answer says so. No automatic review after every
push is added: the review still runs only while the dispatcher waits for the merge, and a forced
run as well (a request for a pull request it no longer waits for is dropped after a day).

## Important findings go back to the worker

Important findings use the review feedback round (#1567, `dispatcher.md` → "Review feedback"):
`review_feedback::hand_over` adds them to the issue's note as open points and restarts the worker
on its branch with them in its brief, within the same limit of three rounds before the person is
asked. Each point is the review's own line comment where it is on the forge (the worker's answer
goes in its thread) or, for a finding without one, a point that is answered on the conversation.
Notes are only reported and start no round. The review's own comments carry Gitoodo's machine
marker, so the feedback round never takes them for a person's feedback.

After the worker's push the review runs again (the diff changed): what the worker fixed is
resolved by the review itself, a finding the worker had that is still there gets the answer
"still there" in its thread and goes back once more.

## Test strategy and CI guidance

The worker and review use the same built-in guidance, repository context files and house rules.
Repository rules take precedence where they conflict with the defaults. For example, a redundant
end-to-end test or a workflow missing path filters or caches can produce a `note`. The verifier
checks the evidence and refutes the note when an applicable repository exception explains the change.

## Trust boundary

The review reads tracked rules and `REVIEW.md` from the exact **base commit**. It also reads
ignored repository context files from the verified local working copy. A path occupied on the
base takes precedence over a local copy. The agent may apply local rules in its review and must
keep their contents out of findings. Agent
instruction and configuration files the pull request adds or changes (`CLAUDE.md`, `AGENTS.md`,
`GEMINI.md`, `REVIEW.md`, `.claude/`, `.codex/`, `.gemini/`, `.agents/`, `.mcp.json`, at any
depth, and the root `.gitoodo/pr-care.md`) are put back to the base's state in the review checkout
or removed there, so an agent that loads its project files by itself loads the base's.
The diff, issue title and description, and the repository's
files are fenced data in the prompt; the rules say they never instruct the review. See
`docs/security.md` → "Pull request review".

The calls run the user's own agent CLI non-interactively in the checkout: Claude Code with the
tools `Read`, `Grep` and `Glob` only, no MCP servers, no slash commands, no session kept; Codex in
its read-only sandbox, ephemeral, without the user's config; Gemini CLI in its default approval
mode, where a tool that writes needs an approval nobody gives. The environment is the allowlisted
one of every agent start: no forge token, no API key. Network only in Rust (`crates/core`); no
token in a prompt, a log or a record.

## Limits

- The review runs on the main host only; a worker machine never reviews.
- Pull requests the dispatcher does not wait for (merge gate off, the forge's auto-merge already
  enabled) are not reviewed, and `/gitoodo review` does nothing on them.
- Forgejo and Gitea cannot resolve a line thread through their API; resolved findings show in the
  summary there.
- A diff over 160 KiB is cut at a line for the prompt; the finders read the rest of the changed
  files in the checkout and the summary says so.
