# E2E test against a real forge (#570)

`crates/cli/tests/e2e_forge.rs` runs the real `gitoodo classifier` and `gitoodo dispatcher`
processes against a real Forgejo repo. The worker is a scripted fake (no AI): it commits a file,
asks one question through `gitoodo ask`, and after the answer opens its pull request with
`gitoodo worker pr`.

## What it covers

Per merge style the repo allows (read from the repo settings: merge, squash, rebase,
fast-forward-only), one issue goes through: new issue, classification (`ready`), dispatch, worker,
question block with `needs-human`, answer comment, resume, pull request, merge in the configured
style (checked by the parent count of the base head), cleanup. The run merges into a per-run base branch; the forge would close issues only for merges into the default branch, but the dispatcher closes the issue itself after the merge, so "issue closed" is asserted in every round. Existing open issues are held with the `prd` label during the run so the dispatcher only picks the run issue; the guard restores them. The forge's scheduled auto-merge needs a green status on a repo without CI, so the test reports one (`e2e/gate`) every round until the pull request merges. Status (2026-11-16): all four styles (merge, squash, rebase, fast-forward-only) and the satellite round pass, about 9.5 minutes in total, with a temporary `HOME` and an allow-listed environment as in CI.

By default, each run creates its own base branch `e2e-base-<start>-<run>` (start in Unix seconds) from the
default branch and points the dispatcher at it. A drop guard (also after a failed assertion)
stops the daemons and deletes the issues, pull requests, branches and labels the run created, and
restores the labels of issues that existed before. The guard uses only calls that accept a missing
object (an issue deleted by someone else meanwhile is skipped), and a failure in it is caught, so
the base branch and the run's heartbeat label are always deleted afterwards. A panic inside a drop
guard during a failed run aborts the process and skips every later guard: on 2026-11-19 (lab run 15597) the guard read the labels of an issue someone else had deleted, got 404, and the base
branch stayed behind.

Two runs on the same repo at once destroy each other: each one's sweep and guard delete the
other's base branch, worker branch and issues. So runs queue. Each run first creates a heartbeat
label `e2e-run-<start>-<run>` whose description `alive <unix seconds>` it renews every 30 seconds,
then waits until no earlier run (lower start) has a heartbeat younger than 150 seconds. A run that
was killed stops beating and is passed over within about two and a half minutes; a live run is
waited for. The wait has its own limit (`GITOODO_E2E_QUEUE_LIMIT_SECS`, default 1800) and does not
count against the run's time limit, which starts when the wait ends. Before, a run waited for a
fixed window after a dead run's start and then had too little time left (lab run 15612 waited 22
minutes for the base branch run 15597 had left and ran out of time in the satellite round). The
guard leaves other runs' base branches and heartbeats alone.

A run that is killed before its guard runs (a CI job timeout, a cancelled job) cannot clean up.
So every run first sweeps such leftovers: issues whose body carries the run's mark, pull requests
titled `e2e: change for #…` or `e2e: person pr …`, `e2e-base-*` branches and `e2e-run-*` labels without a fresh
heartbeat, the worker branches of those issues, `e2e-person-*` branches, the `host:sat` label, and the `extern` hold on issues
the run had marked with `e2e-held`. To make a kill unlikely in the first place, the whole run has
a time limit (`GITOODO_E2E_TIME_LIMIT_SECS`, default 1800): every wait ends there with a failed
assertion so the guard still runs, and a background watchdog thread enforces the limit even when a
single call blocks past it, aborting the process with a clear message and the last lines of the
dispatcher, classifier and worker logs while terminating the daemon and helper process groups. Each
HTTP call (`GITOODO_E2E_HTTP_TIMEOUT_SECS`, default 60) and `git` call
(`GITOODO_E2E_GIT_TIMEOUT_SECS`, default 120) also enforces its own transport and child-process
timeout. `GITOODO_E2E_KEEP_DIR=1` keeps the run's temporary folder (daemon logs, worktrees) for
debugging.

A worker that asks a question parks, and its lease is released only on its own machine; the lease
comment on the issue stays active. When the answer came within the claim race window (10 seconds
plus the read), the re-claim lost against that parked lease of its own process and the issue stayed
in progress with nobody working on it (lab run 15597, issue 364). The race now ignores leases the
same process posted.

A satellite worker parks the same way, but the main host used to learn it only from the worker's
exit in its next satellite poll (every 20 seconds, plus the round trip). An answer that came
first was dispatched against the lease the parked worker still held: the run was refused, the
issue marked stalled, and when the lease then went, nothing resumed it (local run on 2026-11-19,
satellite round). The main host now releases the lease as soon as it has posted the forwarded
question, and a late exit of the parked worker no longer ends the next run of the issue.

The fake worker's question must pass the checks of `gitoodo ask` (#949: at least a sentence of
context, a real question). A refused question writes a marker, and the test fails at once with
the reason in the worker log instead of waiting out the question timeout: from #949 (lab run 1084,
2026-11-17) to run 1330 every run that got to the test failed that way, as `timed out waiting
for: worker question block`.

Satellite round (after the style rounds, first allowed style): the issue carries a `host:sat` label, so the dispatcher places the worker on a satellite. The satellite is a second `gitoodo satellite` process with its own state and config folder, its own home inside the run folder (its clones and worktrees under `~/gitoodo` used to land in the home of the person running the test) and an environment without any forge token (the main host reaches it through a fake `ssh` via `GITOODO_SSH`); its clone's `origin` is a local mirror. The fake worker's `gitoodo worker pr` there sends a bundle to the main host, which authorizes it against the lease, pushes and opens the pull request with its account. Asserted: the pull request's author is the main host's account, its body links the issue, it merges, the issue closes, and the satellite config folder stays empty.

Person-PR care and withdrawal rounds (#2374, #2379, after the satellite round):

- **Care and repair without automatic merge:** pushes a person-authored branch `e2e-person-care-<run>` from the run's base branch, opens a pull request, reports a failing `e2e/gate` check, and hands it over with `gitoodo:care` (person merges). Asserted: the dispatcher binds the pull request, the scripted worker commits a repair onto the same branch and delivers via `gitoodo worker pr`, the repair commit's author and committer match Gitoodo's write-account identity (never the person's identity), and after `e2e/gate` turns green the pull request stays open and unmerged.
- **Withdrawal during active work:** pushes a second person-authored branch `e2e-person-withdraw-<run>`, opens a pull request with a failing `e2e/gate` check and `gitoodo:care-merge`, waits until the scripted worker is actively running, and removes `gitoodo:care-merge`. Asserted: the dispatcher logs `care.ended` with `stopped_worker: true`, the worker process exits without committing or pushing, and even after `e2e/gate` turns green the pull request head stays unchanged and unmerged. Both pull requests, branches, and newly created care labels are removed by the existing cleanup guard and leftover sweep.

The scripted worker is also the configured Claude Code program, so the dispatcher starts it outside any work too (`auth status` from its usage poll). On 2026-11-30 such a start ran the issue branch of the script in the dispatcher's inherited working folder, the checkout the test ran from, and committed `crates/cli/e2e-.txt` there; the commit then went out with the next push. Since then the script answers `auth` and `--version` like a signed-in Claude Code, refuses (exit 64, marker `m/worker-without-context` or `m/worker-outside-run`) without `GITOODO_ISSUE`/`GITOODO_WORK` or outside the run folder, every daemon of the run starts in the run folder, the dispatcher runs Claude Code's `auth status` in the temporary folder, and the test fails when the HEAD of the checkout it was started from changed or an `e2e-*` file appeared there. Run it locally only from a scratch clone without the real `origin`.

## Local run

The credentials come only from the environment; without them the test passes and prints
`skipped`. The token is never written to a file, an argument or a log.

```sh
export GITOODO_E2E_FORGEJO_URL=https://forge.example
export GITOODO_E2E_FORGEJO_TOKEN=...          # admin token of the test repo
export GITOODO_E2E_REPO=silvio/gitoodo-e2e   # default
npm run test:e2e-forge
# same as: cargo test -p gitoodo-cli --test e2e_forge -- --nocapture
```

Needs `git` and `curl`, no agent CLI: the test puts a stub `claude` first on the daemons' `PATH`
(it answers `--version` only). Without it a machine lacking the CLI made the satellite report
the agent as not ready, and the dispatcher never restarted the parked worker there after the
answer. The daemons' settings carry a dashboard view limited to the test repo, so an account
that sees many repos does not stretch the classifier's polls. The repo must allow the styles to
be checked and have an initialized default branch. Do not run it while another orchestrator is
working on the same repo: the daemons see
every issue of it, and the other orchestrator sees the run's issues. The same goes for any other
test or script that creates or deletes issues there. A second e2e run is no such orchestrator; it
waits (see above). A run takes a few minutes per merge style.

### Single-branch run (#2716)

Set `GITOODO_E2E_SINGLE_MAIN=1` to run one local worker round using the forge's default branch
with no integration-branch override. The test requires credentials and an explicit
`GITOODO_E2E_REPO` pointing to a dedicated repository whose only branch is `main` and whose default is `main`. On the NAS forge, the test repository
is now `silvio/gitoodo-e2e` (#2867).

```sh
GITOODO_E2E_REPO=silvio/gitoodo-e2e GITOODO_E2E_SINGLE_MAIN=1 \
  cargo test -p gitoodo-cli --test e2e_forge --locked -- --nocapture orchestrator_against_a_real_forge
```

The worker's commit remains on `main` after the merge. The run verifies that the PR targeted
`main`, the issue closed and the dispatcher removed the worker's worktree before harness cleanup.
After cleanup it checks that only `main` remains and that the test issue and PR are gone. The
initial branch check happens before any branch cleanup.

The repo list has its own short check with the same two variables: it lists the token's repos,
creates a private throwaway repo in the token's own account, expects it as new in the next
listing, deletes it and expects it as removed (about 10 seconds; the repo is deleted also after a
failed check). Last run 2026-11-19 against the NAS Forgejo: 36 repos, added and removed found.

```sh
cargo test -p gitoodo-core --test e2e_repo_list -- --ignored --nocapture
```

Switching the autopilot on has one too (`e2e_prepare`, #380). It needs a third variable,
`GITOODO_E2E_WORKER_LOGIN`, an existing user of that forge who is not the token's: it creates a
private throwaway repo in the token's own account where that user cannot write, prepares it as the
app does after the switch, and expects the worker's write access and every catalog label, then a
second run that changes nothing; the repo is deleted at the end, also after a failed check. Last
run 2026-11-19 against the NAS Forgejo with `gitoodo-worker`: read → write, 22 labels created,
second run unchanged, repo deleted (about 20 seconds).

```sh
GITOODO_E2E_WORKER_LOGIN=... cargo test -p gitoodo-core --test e2e_prepare -- --ignored --nocapture
```

A test machine as CI runner has one too (`e2e_ci_runner`). It needs `GITOODO_E2E_RUNNER_SSH`, an
SSH target of a Linux machine with a systemd user session that reaches the forge: it previews,
installs and registers Forgejo Runner for the test repo there, expects the service running, the
forge listing the runner online with the `gitoodo-gate` label and a second install keeping the
registration, then removes it and expects it gone at the forge and on the machine (the removal
runs after a failed check too).

```sh
GITOODO_E2E_RUNNER_SSH=user@machine cargo test -p gitoodo-core --test e2e_ci_runner -- --ignored --nocapture
```

## CI

A CI job runs it against a dedicated test repo like this:

```sh
GITOODO_E2E_FORGEJO_URL=... GITOODO_E2E_FORGEJO_TOKEN=... GITOODO_E2E_REQUIRED=1 \
  cargo test -p gitoodo-cli --test e2e_forge --locked -- --nocapture
```

with the token from the CI's secret store. `GITOODO_E2E_REQUIRED=1` turns a missing credential
into a failure instead of a skip, so a job that lost its secret on the way cannot pass silently.
Further rules for the job:

- Run it only on pushes to the main development branch, never on pull requests: the token can
  write to the test repo, and pull-request code must not see it.
- Run one job at a time and do not cancel a running one (concurrency group, no
  cancel-in-progress); the next run sweeps what a killed run left behind.
- Give the job a temporary `HOME` and pass only an allow-list of variables (toolchain paths,
  `PATH`, `TMPDIR`, the `GITOODO_E2E_*` variables), so the runner's own tokens never reach the
  daemons or the fake worker.
- Fetch the crates and build the test in a step of its own before the test, without the token and
  with its own timeout (`cargo fetch --locked`, then `cargo test ... --no-run`), and run the test
  itself with `--frozen`. On a runner with a cold cargo registry the download alone can take longer
  than the whole run: in one shared step it eats the test's time and the job dies before the test
  starts. If crates.io resets HTTP/2 streams, `CARGO_HTTP_MULTIPLEXING=false` helps.
- Set an explicit `timeout-minutes` matching the run's limit instead of leaving a multi-hour
  runner default (for example `timeout-minutes: 45` for a 30-minute run without queue wait, or
  `timeout-minutes: 75` when `GITOODO_E2E_QUEUE_LIMIT_SECS` is 1800 so a queued run plus its own
  30-minute limit and cleanup fit, with the job's `timeout-minutes` tight around its steps). The
  run's own watchdog fires first and prints the daemon and worker log tails, while the job limit
  guarantees a wedged runner step never blocks a shared machine for hours.
- When the secret is missing, skip the job with a message instead of failing it.

The token needs an account that owns (or administers) the test repo, with the scopes
`write:repository`, `write:issue` and `read:user`: the run creates and deletes branches, labels,
issues and pull requests, merges, reports a commit status and reads its own login.

## Label step against a real forge (#591)

`crates/core/tests/e2e_labels.rs` checks the setup assistant's label step (`activation_preview`,
`migrate_labels`, then the creation of missing catalog labels, as the `migrate_labels` and
`setup_create_labels` commands run them) against a real Forgejo. It is `#[ignore]`d and reads the
same two variables:

```sh
GITOODO_E2E_FORGEJO_URL=... GITOODO_E2E_FORGEJO_TOKEN=... \
  cargo test -p gitoodo-core --test e2e_labels -- --ignored --nocapture
```

It creates two private repos in the token's own account (`gitoodo-labels-legacy-<run>`,
`gitoodo-labels-empty-<run>`; the token must be allowed to create and delete repos there) and
deletes them at the end, also after a failed check. The legacy repo gets the old German label set (`prio:*`,
`status:*`, `release:muss`, `an:mensch` and `ready-for-human`, plus labels the catalog does not
know) and four labelled issues. Asserted: every catalog label exists exactly once, the legacy names
are renamed (ids and colours kept) except `ready-for-human`, which stays beside the `needs-human`
that `an:mensch` became, the issues carry the renamed labels, unknown labels stay, and a second
run writes nothing. The empty repo gets the whole catalog once, in catalog colours, and a second
run writes nothing. The printed label lists before and after are the evidence. A run takes a few
seconds.

## Gate check and base branch rule against a real forge

`crates/core/tests/e2e_gate_setup.rs` seeds a minimal Node.js project in a fresh private repo
(`gitoodo-gate-<run>` in the token's own account), runs the setup and deletes the repo at the end,
also after a failed check. It is `#[ignore]`d and reads the same two variables:

```sh
GITOODO_E2E_FORGEJO_URL=... GITOODO_E2E_FORGEJO_TOKEN=... \
  cargo test -p gitoodo-core --test e2e_gate_setup -- --ignored --nocapture
```

Asserted:

- the gate workflow is written before the check is required and before the rule;
- the rule lets nobody push or force-push, and refuses a direct file write;
- the rule requires exactly `gate / gate (pull_request)`;
- a pull request gets that check green from a runner the forge listed;
- the pull request merges through the API under the locked rule;
- the readiness items `branch-protection` and `base-push` fit afterwards.

It needs an online runner the token can see and waits up to five minutes for the gate job; a
run takes about ten seconds on the dev instance.

## Changed files of a branch against a real forge (#1576)

`crates/core/tests/e2e_changed_files.rs` reads only, nothing is written. It is `#[ignore]`d and
reads the same two variables:

```sh
GITOODO_E2E_FORGEJO_URL=... GITOODO_E2E_FORGEJO_TOKEN=... \
  cargo test -p gitoodo-core --test e2e_changed_files -- --ignored --nocapture
```

`changed_files` must name a known file of a known commit range (`GITOODO_E2E_COMPARE`:
`owner/repo base-sha head-sha path`; by default the commit of #1593 in Gitoodo's own repository)
and answer an unknown commit with nothing instead of an error. Then the branches under
`gitoodo/` in the test repo (`GITOODO_E2E_REPO`, base `GITOODO_E2E_BASE`, default `dev`) are
found by their number and read with `overlap::read_forge`; each must come back with its files.

## Leased replace and obsolete close against a real forge (#1565, #1574)

`crates/core/tests/e2e_obsolete_lease.rs` runs the product's leased push and the resolver's
obsolete close (`resolver_close::close_obsolete`) against a real Forgejo. It is `#[ignore]`d,
reads the same two variables and works in the test repo (`GITOODO_E2E_REPO`):

```sh
GITOODO_E2E_FORGEJO_URL=... GITOODO_E2E_FORGEJO_TOKEN=... \
  cargo test -p gitoodo-core --test e2e_obsolete_lease -- --ignored --nocapture
```

It pushes a branch `e2e-lease-<run>`, rewrites it locally and replaces the forge's under the
lease of the head it saw, then lets another clone push on top: the next leased replace is
refused and that commit stays. For the close it opens an issue and two pull requests that close
it, one from Gitoodo's branch (`e2e-obsolete/<issue>-e2e`) and one from the lease branch (a
person's). A commit that is not on `dev` writes nothing and leaves the issue open; `dev`'s head
closes it with exactly one note and closes only the pull request from Gitoodo's branch. Nothing
is pushed to `dev`; the branches are deleted and the issue and pull requests closed at the end,
also after a failed check.

## Review feedback against a real forge (#1567)

`crates/core/tests/e2e_review_feedback.rs` runs the review round of the dispatcher with the
product's own code (`ForgeAdapter::review_feedback`, `review_feedback::sort`/`advance`/`post`). It
is `#[ignore]`d and reads the same two variables, plus an optional `GITOODO_E2E_REVIEWER_TOKEN` of
a second account with write access on the test repo:

```sh
GITOODO_E2E_FORGEJO_URL=... GITOODO_E2E_FORGEJO_TOKEN=... [GITOODO_E2E_REVIEWER_TOKEN=...] \
  cargo test -p gitoodo-core --test e2e_review_feedback -- --ignored --nocapture
```

It makes a base branch `e2e-review-base-<run>` from `dev` and a branch `e2e-review-<run>` with one
file, opens a pull request between them, and reviews it with two line comments (lines 1 and 3):
with the reviewer token as "changes requested", without it (the author cannot ask for changes on
their own pull request) as comments only. Asserted: both line comments come back with file and
line and start round 1, a new push follows, one answer per point lands on the pull request (Forgejo
answers on the conversation, linked to the thread), Gitoodo's own answers start no further round,
and after the reviewer's approval the pull request merges fast-forward into the base branch. Both
branches are deleted at the end, also after a failed check.

## Pull request review against a real forge (#2134)

`crates/core/tests/e2e_pr_review.rs` runs Gitoodo's own pull request review end to end with the
product's code (`pr_review::job::run`: status check, checkout of the head in a temporary worktree
of the clone, review, line comment, summary, record), with a scripted reviewer in place of the agent
that reads the review checkout like an agent would. It is `#[ignore]`d and reads the same two
variables:

```sh
GITOODO_E2E_FORGEJO_URL=... GITOODO_E2E_FORGEJO_TOKEN=... \
  cargo test -p gitoodo-core --test e2e_pr_review -- --ignored --nocapture
```

It makes a base branch `e2e-pr-review-base-<run>` from `dev` and a branch `e2e-pr-review-<run>`
whose file has a built-in defect on line 3, and opens a pull request between them. Asserted: one
"Wichtig" finding at that line as a line comment, a red `gitoodo/review` on the head and one
summary on the conversation; the gate hands it over and it becomes a review feedback round through
the line comment's thread; after the fix is pushed the review resolves the finding itself, the
check turns green on the new head, "must pass" lets the merge go on and the one summary is edited
("Keine Befunde", "Im neuen Stand behoben"); a reworded commit with the same diff runs no review and
gets the green check too. The branches are deleted and the pull request closed at the end, also
after a failed check.

## Context optimisation against a real forge (#2241)

`crates/core/tests/e2e_repo_context.rs` runs one context optimisation of the test repo
(`GITOODO_E2E_REPO`) with a scripted session instead of an agent. It is `#[ignore]`d and reads the
same two variables:

```sh
GITOODO_E2E_FORGEJO_URL=... GITOODO_E2E_FORGEJO_TOKEN=... \
  cargo test -p gitoodo-core --test e2e_repo_context -- --ignored --nocapture
```

The precheck measures the repo's context files on its default branch; two waiting notes make it
due. The session takes one note and skips the other; the publication commits onto
`gitoodo/context-<time>` and opens the pull request, whose body must carry the token total before
and after and the skipped note's reason. A new note and a request while it is open must start no
second run. The test then closes the pull request and deletes its branch, and the next check must
settle the run as closed. `GITOODO_E2E_KEEP_PULL=1` leaves the pull request open instead (close it
and delete its branch by hand). Status (2026-11-25): passes against the dev Forgejo in about two
seconds; the test repo has no context file, so the run creates `AGENTS.md` (0 → 24 tokens,
pull request 2205).

## Repository approval policy against a real forge (#2135)

`crates/core/tests/e2e_approvals.rs` runs the repository approval policy end to end with the
product's own code (`approvals::check::evaluate`, `merge_with_style`, `parse_questions`). It is
`#[ignore]`d and reads the same two variables:

```sh
GITOODO_E2E_FORGEJO_URL=... GITOODO_E2E_FORGEJO_TOKEN=... \
  cargo test -p gitoodo-core --test e2e_approvals -- --ignored --nocapture
```

It creates a temporary base branch `e2e-approvals-base-<run>` from `dev` with an enforced
`.gitoodo/approvals.yml` (`docs/**` with `seats: 0`, override `review != pass -> seats: 1`).
Asserted:

1. A documentation pull request with a passing review gets `Proceed`, a green `gitoodo/approvals`
   status check, an explanation note on the pull request, and merges automatically into the
   temporary base branch.
2. A pull request touching a protected file (`AGENTS.md`) gets `Wait`, a pending
   `gitoodo/approvals` check, and posts an open `kind="approval"` question block on a linked issue
   (visible in "Asked of me"); once a human answers `1 yes`, the check turns green and the pull
   request merges.

All temporary branches, pull requests and the test issue are cleaned up at the end, also after a
failed check.
