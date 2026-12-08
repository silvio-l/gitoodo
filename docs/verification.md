# Verification: the lease protocol, checked in every order

Tests run the paths someone thought of. For the orchestrator's main promise that is not enough,
so a model check runs every order of the steps instead (#2345):

> One issue never has more than one worker that may act for it, and a delivery of an older
> attempt never replaces the one of a newer attempt.

The check is a Rust test: `crates/core/src/orchestration/dispatch/lease/model.rs`. A small
explorer walks the state space breadth first, checks every transition edge even when its target
state was seen before, and skips expanding already-seen states; each step calls
the real functions of `LeaseStore` (`acquire`, `renew`, `release`, `take_over`,
`may_take_over`, `held`, `state`, `dead_local`, `delivery_fits`), of `remote_runs`
(`dead_remote`, `may_adopt`) and the satellite lease policy (`satellite::lease_action`). The dispatcher supplies active pushes to each lease transaction
under the fleet lock. The explorer supplies them to the same store in memory. Both call the
same acquisition, release and takeover guards. It needs no tool besides `cargo test` and is part
of `cargo test --workspace` (and so of `scripts/ci-gates.sh`).

## The rules

Each rule is one sentence. The test's head lists them too, and a broken rule is named in the
failure:

| Rule             | Sentence                                                                                                                                                                                   |
| ---------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ |
| `one-worker`     | At most one running worker may deliver for the issue (a local worker its dispatcher supervises, a satellite worker whose delivery the lease takes).                                        |
| `one-supervised` | The dispatcher supervises at most one running worker of the issue.                                                                                                                         |
| `hand-over`      | A lease leaves its worker only when it was abandoned (expired longer than the grace period ago), when that worker has ended, or when it is a local lease whose dispatcher process is gone. |
| `owner`          | A lease gets a new owner only when its owner process is gone.                                                                                                                              |
| `delivery-run`   | A delivery lands on the forge only for the run that holds the lease.                                                                                                                       |
| `newest-wins`    | No delivery of an older attempt lands after one of a newer attempt.                                                                                                                        |
| `pre-checks`     | `may_take_over` and `held` say exactly what `take_over` and `acquire` then do.                                                                                                             |

The rules reckon abandonment by themselves (`now >= expires_at + grace`), not through
`WorktreeLease::state`, so a broken `state` cannot excuse itself. A rule only checks what it
says; whether the rules are the right ones is for people to judge when they change this file.

When a rule breaks, the test prints the shortest way there, one step and the state after it per
line, for example:

```text
rule broken: delivery-run: the forge took the delivery of r-0 while the lease is Some("r-1")
shortest way there:
  0. start
  1. dispatcher starts w0 on sat
  2. w0 hands its delivery to the satellite
  3. w0 ends
  4. dispatcher notices the end of w0
  5. dispatcher starts w1 on sat
  6. main host authorizes the delivery of w0
  7. main host finishes pushing the delivery of w0
```

Below each step the test prints the state after it (time, lease, workers, satellite,
deliveries on their way, what the forge took).

## The model

Actors and what each can do at any time:

- **Clock**: time passes, by one second per step.
- **Dispatcher** (one process at a time, as the dispatcher lock ensures): starts an attempt
  locally or on the satellite when `held` lets it and it supervises none; runs its lease round
  (`renew_leases`: local leases are renewed, satellite leases follow `lease_action`), or hangs
  and skips rounds, since slow is not dead; notices a worker's end and releases its lease;
  authorizes or refuses a satellite delivery (`delivery_fits`) and finishes pushing it in a
  separate step. Both a request with its run ID and one with the ID omitted are explored;
  adopts a satellite worker of an ended predecessor; crashes (local workers live on in their
  hosts, deliveries on their way and in-flight push tasks in the dispatcher process end). A new
  process takes over the local workers it has run files of (`may_take_over`, `take_over`), ends
  the others, then frees the leases of gone processes (`dead_local`); the old process id may
  belong to another process by then.
- **Workers**: end at any time (done, crashed, or ended by the satellite as an orphan); deliver
  once, a local one through its dispatcher, a satellite one through the satellite.
- **Satellite**: one worker slot for the issue (it refuses a second start); reachable or not;
  its deliveries reach the main host in any order.
- **Forge**: the deliveries it took, in order.

Bounds (in `LIMITS`): one issue, two attempts, two dispatcher processes (one restart), eight
seconds with a lease term and a grace period of two seconds each. That covers expiry, grace,
abandonment, a restart, an in-flight push and the next attempt within one run: 231,456 distinct
states in 4.85 seconds in a local unoptimised test build.

A second bounded search explores two dispatchers that read the same issue as ready. Each posts
a lease comment, reads the comments back, and posts a withdrawal if it lost. The `forge-claim`
rule requires the oldest claim to win and remain current after withdrawal. The search uses
`trusted_leases`, `decide_race` and `current_lease` on comments encoded by `audit_body`.
Both installs share a login. The forge makes posted comments visible immediately, and time
stays inside the claim window. This search runs separately from worker delivery.

## Seen failing

A check never seen failing proves nothing. Each guard below was removed or weakened on its own
(in `lease.rs`, or in `satellite.rs` for `lease_action`) and the test run again; it then failed
with the rule named:

| Guard weakened                                              | Broken rule               |
| ----------------------------------------------------------- | ------------------------- |
| grace in `may_take_over` (`== Abandoned` → `!= Live`)       | `pre-checks`              |
| grace in `take_over`                                        | `pre-checks`              |
| grace in `acquire`, alone and together with `held`          | `pre-checks`, `hand-over` |
| grace in `WorktreeLease::state` (no grace at all)           | `hand-over`               |
| `lease_action` releases inside the grace instead of waiting | `hand-over`               |
| `dead_local` frees the dispatcher's own leases              | `delivery-run`            |
| `dead_local` frees satellite leases                         | `hand-over`               |
| `delivery_fits` without the run                             | `delivery-run`            |
| `acquire` ignores an active push after grace                | `pre-checks`              |

Not caught, because no path of the model reaches them: the worker check in `release` and in
`renew`, the expiry check in `renew`, and the grace in `take_over` when `may_take_over` is
weakened the same way. They protect against callers the model does not have (a second machine,
a run file of a worker whose lease went to another one); see below.

## Not covered

- Stale forge reads, failed writes and rebuilding a damaged lease file from comments.
- Several issues: leases of different issues never touch each other (`BTreeMap` by issue key).
- More than one satellite, and workers restarted in their worktree after a restart (the model
  only re-attaches or ends them).
- A local run file of a worker whose lease another worker holds: in the model a new dispatcher
  takes over or ends every recorded worker before it starts anything, so `take_over` never
  meets another worker's lease there.
- Pauses, stops from the overview, repositories removed: their releases (`release_lease`) are
  not modelled.
- Steps inside one action are atomic in the model: a dispatcher start, for example, takes over,
  ends and releases in one step. A crash in the middle of such a step is not explored, nor is an
  orphaned `git push` child process that outlives a hard kill (`SIGKILL`) of the dispatcher
  (the remote forge itself does not check Gitoodo's local lease file; git pushes protect commits
  only via fast-forward or `--force-with-lease`).
- The local delivery path is modelled by what it checks (the worker capability of a supervised
  worker), not by calling `worker_broker`.
- Time beyond the bounds, and clocks that disagree between machines.
- Legacy lease files without a run ID still authorize by host, issue and branch alone. Every
  lease created by the model has a run ID.

## Found and fixed

- **A late delivery landed under the next attempt's lease** (#2345): the main host took a
  satellite delivery by host and branch alone, and the next attempt on the same satellite works
  on the same branch. A delivery of the previous attempt still on its way when that one started
  was pushed as if it were the new one's. Workers on satellites now send their own
  `GITOODO_RUN_ID` in `Request::Deliver` (so the satellite refuses a late request once a
  successor took the slot instead of stamping the successor's `run_id` onto it), satellites
  forward it in `DeliverForward.run_id`, and the main host takes it only for the run its lease
  names (`LeaseStore::delivery_fits`). Satellite protocol 8 marks this change as incompatible
  with version 7. An older worker CLI must be updated to deliver for a run with an ID.
- **A lease switch between authorization and push could let the old run push** (#2345):
  `deliver_forwarded` previously checked `authorize_delivery` once against a snapshot of
  `leases.json` before decoding the bundle, fetching and retrying. It now re-checks the current
  lease file right before `push_ref` under `Fleet::hold_delivery`, serialized with dispatcher
  lease updates, and holds the issue's lease across the push so a successor cannot take over
  while the push runs.
