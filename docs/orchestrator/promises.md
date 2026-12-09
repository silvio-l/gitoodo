# Promises of a repository (#2349)

A promise is a critical rule of a repository that every change has to keep, written as one
sentence, with a check that proves it and the paths it covers. Workers learn the promises their
change touches from the brief, run their checks before they deliver, and Gitoodo can hold a merge
whose touched promise was not checked or failed.

Core: `crates/core/src/promises.rs` (format, brief section, report, merge hold, standing) and
`crates/core/src/promises/store.rs` (last green commit per promise). Worker side:
`crates/cli/src/promise_checks.rs`. Dispatcher: `crates/cli/src/dispatcher_promises.rs`.
UI: repository settings, section "Merging" (`src/views/settings/Promises.tsx`), and the card of a
held merge in "Asked of me" (`src/views/questions/MergeBlocks.tsx`).

## Where the file lives

- Path: `.gitoodo/promises.md`, read **only from the base branch**: the branch pull requests are
  opened against and worker branches start from (`dispatch.base_branch`; the default branch when
  the repository has no such branch). The worker, the brief, the merge step and the repository
  settings all read this one file, so the sentences a delivery reports are the ones the merge
  step looks for. A pull request that changes the file changes nothing until it is merged; the
  worker checks against the file on the base branch, never the one on its own branch.
- Without the file (or without a single promise in it), the worker has no promise checks to run.
- At most 30 promises count; the repository settings name what Gitoodo could not read.

## Format

Language-neutral Markdown: one `##` heading per promise holds its sentence, followed by two list
items. A `- merge:` line before the first promise says whether a promise holds the merge.

```markdown
# Promises

- merge: hold

## Tokens never reach logs, error texts or the frontend.

- check: cargo test -p gitoodo-core secrets
- paths: crates/core/src/secrets/**, crates/core/src/logging.rs

## Every visible text exists in all six languages.

- check: npm test -- src/i18n
- paths: src/i18n/**
```

| Item      | Meaning                                                                                                    |
| --------- | ---------------------------------------------------------------------------------------------------------- |
| `## …`    | The promise, one sentence; it is also its name in reports and cards                                        |
| `- check` | One shell command run from the repository root (`sh -c`, on Windows `cmd /C`); exit code 0 means kept      |
| `- paths` | Comma-separated globs as in the approval policy (`**`, `*`, `!` excludes); a change in them touches it     |
| `- merge` | `hold` (default): a touched promise that was not checked or failed holds the merge; `allow`: only reported |

Other headings and text are notes for people and are ignored; code blocks are skipped.

## In the brief

When a run starts, Gitoodo picks the promises the issue touches: those whose paths the issue text
or a trusted comment names, and, for a branch that is already on the forge, those whose paths its
commits change. Only these go into the brief, one line each, under "Promises of this repository",
with the rule: never change, weaken or remove a promise, its check or its paths, and never make a
check pass by changing what it tests. A task that would break a promise is not built; the worker
asks with `gitoodo ask`, names the promise and offers a way that keeps it.

## When the worker delivers

`gitoodo worker pr` diffs the branch against its base (the merge base with `@{upstream}`, else
`origin/HEAD`) and runs the check of every promise the diff touches, in the worker's own shell:

- All passed (or none touched): the delivery goes on. The pull request description gets a section
  "Promises" with a table of promise, command, result and the commit the checks ran on.
- A check failed: the delivery is refused with the end of its output, so the worker fixes the
  change, not the check.
- A check could not start (command not found, exit code 126/127, on Windows 9009): reported as
  "not run"; the delivery goes on and the merge step decides.

Results are kept per commit in the worktree's git directory, so a second `pr` on the same commit
does not run them again. Only the results `worker pr` adds count: a report line written into
`--body` by hand is dropped, also when no promise is touched. `gitoodo worker promises` runs the same checks without delivering.

## In the merge step

Before it merges, the dispatcher compares the pull request's net change (the forge's file list of
the pull request, so files a merge of the base brought in do not count; renames with both paths)
with the promises in force. A list read while the head moved does not count, and a list the forge
cut counts as touching every promise. The brief reads a restarted run's open pull request the same
way; without one it asks the forge to compare the branches, which on internal forge/Gitea may also name
files from merges of the base.

1. **Changed promises or checks (#2350).** A pull request that changes `.gitoodo/promises.md`
   (adding, removing or modifying a promise, its check, its paths or `merge:`) or edits a promise's
   check/spec file or an embedded test in a covered Rust source file is **never merged
   automatically**, even with `merge: allow`. Gitoodo posts a short `kind="approval"` yes/no question on the linked issue showing the old and new rule and
   what it does not cover, and waits for a trusted person's decision for that exact head commit.
   An approving answer pins that head (skipping the forge's auto-merge); a later push asks again,
   and a "no" settles the issue to `needs-human`. Gitoodo also pins heads whose changes need no
   question, even when neither commit has a promises file. A later push introducing the first
   promise goes through the same check.
2. **Touched promises (#2349).** With `merge: hold`, a touched promise that its delivery did not
   report as passed on the pull request's current head commit holds the merge. A result for an
   older commit does not count: commits pushed after the delivery (`gitoodo worker push`, a push by
   hand, a conflict resolution) were never checked, so the promise counts as not run until
   `gitoodo worker pr` checks the new head. Gitoodo's own update of a branch that is behind its base
   (merge or rebase of the base, also with "always bring the base in") is the exception: it changes
   no line of the worker, so the checks reported for the head before the update carry over to the
   head it makes. A check that only **did not run** does not stop at a card (#3002): Gitoodo sends
   the issue back to a worker with the order to run it and report it (`gitoodo worker pr`, also
   with nothing to commit), once per head commit, remembered in `promises.json` over restarts of
   the service. The card appears when that run brought nothing (the check could not run or was
   again not reported), at once when a check failed, a promise names no check, the forge cut the
   file list or the issue has no restart left. The card "A merge does not go through" in "Asked of me" names
   each such promise with "not run" or "failed", opens the pull request and this guide. The hold uses
   no merge attempts; it ends when a new delivery reports the checks passed or the file says
   `merge: allow`, and its card goes away. A forge that cannot list the files of a pull request holds nothing.
   The card has two buttons (#3003): **Run the check** (`merge_block_promise_rerun`) sends a worker
   back once more for the card's head commit, also for a failed check; **Merge anyway**
   (`merge_block_promise_waive`) lets the pull request merge on that head commit alone, and a new commit is
   judged afresh. The forge's branch protection and the separate approval of a changed promise or
   check file stay in force. Both are kept in `promises.json` and taken at the dispatcher's next round.

## Stale promises

For every passed check Gitoodo keeps the commit and pull request it was last green on
(`promises.json` in the state folder). The repository settings show each promise as

- **current**: its paths did not change on the base branch since that commit,
- **stale**: they changed since; the changed paths are listed,
- **never checked**: no delivery reported the promise passed yet.
