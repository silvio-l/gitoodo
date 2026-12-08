# Repository approval policy (#2135)

Without an approval policy file, Gitoodo merges every pull request of a trusted author once its
checks are green (and its own review passed, where required). A repository that wants finer rules —
for instance, documentation may merge automatically after review, while billing code needs two
human approvals from a team and never the author — can place `.gitoodo/approvals.yml` on its
default branch.

Core: `crates/core/src/approvals/`. Dispatcher step: `crates/cli/src/dispatcher_approvals.rs`.
UI: repository settings (section "Merging") and setup assistant (`src/views/settings/ApprovalPolicy.tsx`).

## Where the file lives

- Path: `.gitoodo/approvals.yml`, read **only from the repository's default branch**
  before every merge attempt.
- Changes to `.gitoodo/approvals.yml` inside an open pull request are validated and reported with
  exact line numbers and causes, and take effect only after that pull request is merged. A broken
  change in a pull request fails the `gitoodo/approvals` check and blocks the merge.
- Without the file on the default branch, everything works as before.
- The merge gate (#568, `held`/`vetoed`) still takes precedence over the approval policy.

## Format

```yaml
version: 1
mode: observe # observe (default for new files) | enforce

default: # optional; for files no rule names (default: seats: 0, gitoodo: merges)
  seats: 0
  gitoodo: merges

protected: # optional extra protected paths on top of the fixed ones
  - deploy/**

rules:
  - purpose: Documentation may merge automatically after review
    paths: ["docs/**", "*.md", "!docs/security.md"]
    seats: 0
    gitoodo: merges
    override:
      - if: review != pass
        seats: 1

  - purpose: Billing needs two people, never the author
    paths: ["src/billing/**"]
    seats: 2
    from: ["@alice", "@acme/finance"]
    exclude_authors: true
    gitoodo: waits
```

### Keys

| Field       | Values                                | Default                       |
| ----------- | ------------------------------------- | ----------------------------- |
| `version`   | `1` (or omitted)                      | `1`                           |
| `mode`      | `observe`, `enforce`                  | `observe`                     |
| `default`   | outcome block for files no rule names | `seats: 0`, `gitoodo: merges` |
| `protected` | list of path globs                    | empty                         |
| `rules`     | list of up to 100 rule blocks         | empty                         |

Each rule has:

- `purpose`: human-readable reason shown in the status check, PR note and approval question.
- `paths`: up to 100 globs (`*` inside one folder, `**` across folders, leading `/` anchored at
  the repository root, trailing `/` for everything in a folder, `!` prefix to exclude). At least
  one positive path is required.
- `seats`: whole number `0..=10` (defaults to `1` in a rule, `0` in `default`).
- `from`: optional list of `@login` or `@org/team` (or GitLab group path) eligible to fill a seat.
- `exclude_authors`: `true` or `false` (default `false`); excludes both the pull request author
  and commit authors on the pull request.
- `gitoodo`: `merges` (default — Gitoodo merges once seats are satisfied), `waits` (a person must
  merge manually even after seats are met), or `blocks` (status check fails, never merges).
- `override` (alias `overrides`): up to 20 conditional adjustments (`if:` plus any subset of
  `seats`, `from`, `exclude_authors`, `gitoodo`).

### Override conditions (`if:`)

One line over facts of the pull request, joined with `and` and `or` (`and` binds first):

- `review = pass`, `review != pass`, `review = fail` (result of Gitoodo's pull request review, #2134)
- `lines`, `files`, `added`, `removed` with `=`, `!=`, `<`, `<=`, `>`, `>=` (over the files matched
  by that rule)
- `author = @alice`, `author != @bob`, `author in [@a, @b]`, `author not in [@a]`
- `branch = main`, `branch != release/*` (target branch glob)
- `path = docs/**`, `path != *.md` (files matched by that rule)

The first override whose condition holds replaces the rule's outcome. If a condition cannot be
decided because a fact is unknown (for example, `review` has no result), both the override and the
remaining evaluation are taken and the stricter result wins.

### Strictest result wins

Every changed file (both current and previous path on a rename) is evaluated against every matching
rule (or `default`). Across all changed files:

- Actions follow `merges < waits < blocks` (strictest wins).
- Every distinct seat requirement applies at once; for the same `(from, exclude_authors)` group,
  the highest `seats` count wins.

### Protected files

Protected files always require at least one human approval, regardless of rules or `default`:

- `.gitoodo/approvals.yml` and `/.gitoodo/`
- `REVIEW.md`
- `AGENTS.md`, `AGENTS.override.md`, `CLAUDE.md`, `CLAUDE.local.md`, `GEMINI.md`, `.mcp.json`, and
  agent configuration directories (`.claude/`, `.codex/`, `.gemini/`, `.agents/` at any depth)
- `CODEOWNERS`
- CI configuration: `/.github/workflows/`, `/.forgejo/workflows/`, `/.gitea/workflows/`,
  `/.gitlab-ci.yml`, `/.woodpecker/`, `/.woodpecker.yml`
- Any additional globs listed under `protected:`

A rename away from a protected path is treated as protected as well. If a rule already requires at
least one seat for a protected file, no redundant extra requirement is added.

### Observation mode (`mode: observe`)

New policies default to `mode: observe`. In observation mode Gitoodo evaluates every pull request,
writes the PR note and sets `gitoodo/approvals` to success with an "Observe:" prefix explaining
what the policy would have decided, without holding or changing any merge. Even a broken default
branch file stays harmless while `mode: observe` is readable. The one exception is a pull request
that changes `.gitoodo/approvals.yml` itself: a broken version blocks the merge, and a valid one
pins the merge to the validated head commit, so a later push waits for its own validation.
Switch to `mode: enforce` once the rules match your workflow.

#### Observation report (#2388)

While `mode: observe` is active, the dispatcher keeps the policy's last decision for each pull
request (merge, wait, manual merge or block, with the missing approvals and who approved) in
`pr-approvals-observed.json` in the service's state folder. Once the pull request is merged or
closed, it records what actually happened: merged by Gitoodo, merged by hand, or closed. Entries
older than 30 days are dropped; in `mode: enforce` or without a policy nothing is collected, and
open entries are discarded.

The repository settings show this report beside the proposal to enforce: the number of observed
pull requests of the last 30 days, the agreement in percent, and every deviating pull request
with a link and its kind:

| Kind                           | Policy decided | What happened          |
| ------------------------------ | -------------- | ---------------------- |
| `blocked_but_merged`           | block          | merged                 |
| `waiting_but_merged`           | wait           | merged                 |
| `manual_but_merged_by_gitoodo` | manual merge   | merged by Gitoodo      |
| `merge_but_closed`             | merge          | closed without merging |

Everything else counts as agreement. Without observed pull requests the report says so instead of
showing 100 %. The report is a hint only: enforcing works without it.

### Gaps (#2372)

`crates/core/src/approvals/gaps.rs` lists the places where the policy lets a change through unseen
or asks for something nobody can give. The preview in the app names each gap with the block it
comes from:

- **Changes without approval**: a block with `seats: 0` and `gitoodo: merges`, that is the
  `default` block, a rule, or an override of a rule (named with its line and condition). A file
  without `default` counts too, since files no rule names then merge as without a policy, unless
  a rule names every file (`paths: ["**"]` without `!` exclusions). Protected files still need a
  person. `gitoodo: waits` and `gitoodo: blocks` are no gap: a person merges, or nobody does.
- **Never met**: a block whose `from` names only people the readable accounts cannot provide.
  Gitoodo reads its own login (the account the workers open their pull requests with) and the
  members of the teams the policy names. With `exclude_authors: true` its own login cannot fill a
  seat, so "the only person who may approve is the worker account, authors are excluded" never
  fills; a block asking for more seats than the named people (minus the worker account when
  authors are excluded) never fills either. A team whose members cannot be read is left out, so
  nothing is claimed about it; a block without `from` (anybody trusted) is never reported.

New starter policies ask one person in `default` (`seats: 1`), so files no rule names never go in
unseen; existing files keep what they say, and a `default` block without `seats` still means `0`.

Proposing a policy with `mode: enforce` and a gap left needs an explicit confirmation in the app
(a check box under the preview); `approvals::propose` refuses it otherwise with
`GAPS_UNCONFIRMED` (422) before writing anything. `mode: observe` needs no confirmation.

## Counting approvals and diff expiration

Approvals count from two sources and are deduplicated per trusted person (case-insensitively):

1. **Forge reviews**: active `APPROVED` reviews that identify the reviewed commit.
2. **"Asked of me" in Gitoodo**: when an enforced policy needs human approval (and is not merely
   waiting for a running AI review), the dispatcher posts a `kind="approval"` question block
   (`pr-approval-<pull>-<fingerprint>`) on the linked issue with the diff summary, AI review
   result, and missing requirements, and flags `needs-human`. A `yes` answer counts as an approval;
   a `no` answer rejects the pull request and blocks the merge.

Only trusted people (`docs/security.md`) may approve.

**Diff expiration:** Gitoodo computes a content-only fingerprint of the diff (file paths, renames,
added and removed lines, ignoring hunk line numbers and context).

- A push that changes the diff content expires earlier forge reviews and earlier question answers
  (the question block id includes the fingerprint, so a new question is asked).
- A rebase, merge-base update or squash whose diff content stays identical keeps existing
  approvals valid (Gitoodo remembers `commit_sha -> fingerprint` per pull request in
  `<state dir>/pr-approvals.json`).
- Gitoodo binds each forge review to the diff it saw when it first read that review. A review on
  the current head counts only if Gitoodo had already seen that head with the same diff; a review
  read for the first time after the target branch changed, or before Gitoodo's first evaluation of
  the pull request, may belong to another diff and fills no seat. A new review, or the approval
  question on the issue, counts as usual.
- When the forge supplies no reviewed commit SHA (as on GitLab), approve through the
  fingerprint-specific question on the issue. The forge login alone cannot establish which diff was reviewed.

## Status check, PR note and dispatcher step

In the merge round (`crates/cli/src/dispatcher_approvals.rs`), the approval step runs after review
feedback and Gitoodo's own PR review, and before each merge attempt. Decisions that hold the merge are rechecked after 30 seconds:

- **Status check** `gitoodo/approvals` on the head commit (`success`, `pending`, `failure` or
  `error`), capped at 140 characters, naming the missing seats, teams and rule purpose.
- **Single edited PR note** (`<!-- gitoodo:approvals-note -->`, with `<!-- gitoodo:auto -->`)
  listing the verdict, missing requirements, who already approved, any expired approvals, PR file
  validation, and the default branch the policy was read from.
- **Unseen files**: when a pull request asks nobody at all and files went in only through the
  `default` block with no approval (or through a file without `default`), the status adds
  "N file(s) without approval via the default block" and the note names them (up to three, with
  the rest counted).
- **Pinned head**: when `mode: enforce` approves a head commit, or the pull request changes the
  policy file and that version was validated, `Style::approved_head` pins the merge to that exact
  commit and skips the forge's auto-merge so a later push cannot merge unapproved or unvalidated.
  Without a policy file (and no policy change in the pull request) nothing is pinned and the merge
  path stays as before. `gitoodo/approvals` is listed in `Style::own_checks`.
- **Cleanup**: after a merge, the per-PR record in `pr-approvals.json` is dropped.

## In the app

Repository settings → **Merging** → **Approval policy** and the **Setup assistant** (once the
repository is active) show the policy from the default branch (or a starter example in
`mode: observe` tailored to the repository's top-level folders), a live parsed preview with exact
line errors, the gaps of the text (see "Gaps") and **Propose as pull request**
(`propose_approval_policy`) to open a pull request into the default branch; with `mode: enforce`
and a gap left, the button waits for the confirmation check box.

### Starter from the code owners file

When the default branch has no policy yet but a code owners file (`.github/CODEOWNERS`,
`CODEOWNERS`, `docs/CODEOWNERS`, `.gitlab/CODEOWNERS`, `.forgejo/CODEOWNERS` or
`.gitea/CODEOWNERS`, the first one found), the starter example holds one rule per assignment
instead (#2384, `approvals::codeowners`): its path under `paths`, every owner of the line under
`from`, and `seats: 1`; files no line names need one person in `default` (`seats: 1`, as in the folder-based starter), and
the starter stays in `mode: observe`.

- Blank lines and comments (`#`, also after the owners) are skipped.
- As in the code owners file, a later line wins: a rule leaves out (`!path`) the paths of later
  lines that may name the same files, a later line with the same path included. A line without
  owners only does that, so its files go back to `default`. A rule holds at most 100 paths; where later lines
  need more exclusions, a comment above the rule names the lines whose files it still covers.
- GitLab sections (`[Name]`, `^[Development Team][2] @owner`; names may hold spaces) are read
  side by side: their owners are the default for lines without owners in the section, and a
  later section takes nothing out of an earlier one. Approval counts of a section are not carried over (`seats: 1`).
- Lines Gitoodo cannot carry over keep their files with the earlier rules and are named with their
  line number in the preview and as comments in the starter: negation (`!`), character classes
  (`[…]`), escapes (`\`), quotes or braces in the path; an owner that is no `@login` or `@org/team`
  (an email address, a role such as `@@developer`), also in a section header, whose lines without
  owners of their own are then skipped as well; and lines beyond 100 rules.
- Without a code owners file, or when no line could be carried over, the folder-based starter
  appears. An existing `.gitoodo/approvals.yml` always takes precedence.

## Limits

- Strict YAML subset: block mappings/lists, single-line flow lists (`[a, "b"]`), quoted/plain
  scalars and `#` comments. Tabs, multi-line scalars (`|`/`>`), anchors/aliases/tags, flow
  mappings and multi-document files are rejected with their exact line number.
- Team resolution (`from: ["@org/team"]`) depends on the connected token being allowed to read
  organisation teams / GitLab groups; an unreadable team resolves to no members (fails closed).
- Facts of a pull request that cannot be read (commit list, diff, file modes, user lookup) hold
  the merge until the next round; Gitoodo never fills them in with guesses, so `exclude_authors`
  stays closed and a passing network error does not change the diff fingerprint.
- Commit authors come from the forge's account link of each commit (Forgejo, Gitea, GitHub). GitLab
  lists commits only with name and email, so Gitoodo resolves them through GitLab no-reply
  addresses, the user search by email (public email, or every email with an administrator token)
  and, failing that, accounts whose display name equals the commit's author name; every match is
  excluded. A commit whose email is private and whose name matches no account cannot be tied to
  an account.
- Works on Forgejo, Gitea, GitHub and GitLab without host-specific shortcuts.
