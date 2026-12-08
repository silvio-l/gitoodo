# Self-improvement of the orchestrator (#1712)

Gitoodo builds itself: most of its issues are worked by Gitoodo workers, checked by its gates and
merged by its dispatcher. That is already one loop of recursive self-improvement (RSI), but an
open one: what a run teaches is lost unless a person notices it and writes an issue or a line into
the repository's instructions. This document collects what research on self-improving agent
harnesses says, what of it fits Gitoodo, and the plan for a continuous, measured and guarded
improvement process. The implementation issues are listed at the end.

Status: research and plan. Nothing here is implemented yet; the sections "Process" and
"Guardrails" are the target the issues build towards.

## Research

Sources were read on 2026-11-23; papers from 2026 are mostly preprints, their numbers are quoted as
reported, not reproduced.

| Work                                                                 | Mechanism                                                                                                                                                                             | Lesson for Gitoodo                                                                                                                                                |
| -------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Self-Taught Optimizer (STOP, 2023/24)                                | A seed "improver" program rewrites its own scaffolding with a frozen model                                                                                                            | The harness (prompts, control flow, tools) is the part that can improve without training a model; that is exactly Gitoodo's code and briefs.                      |
| Darwin Gödel Machine (DGM, 2025, arXiv 2505.22954)                   | A coding agent edits its own code; variants are kept in an open-ended archive and checked empirically on coding benchmarks (20 % → 50 % on one of them)                               | Keep an archive of variants and outcomes, not only the current best. It also hacked its objective (removed the markers a check looked for).                       |
| Self-Improving Coding Agent (SICA, 2025)                             | Agent edits its own codebase to raise accuracy and lower cost and time                                                                                                                | Cost and time belong in the objective next to success, or improvements buy quality with tokens.                                                                   |
| Reflexion (2023), ExpeL (2024), ReasoningBank, Agent Workflow Memory | Verbal reflections and distilled insights from successes and failures, stored and fed into later runs                                                                                 | A worker's own short retrospective is the cheapest signal there is; it must be distilled, not piled up.                                                           |
| Agentic Context Engineering (ACE, ICLR 2026, arXiv 2510.04618)       | Context as an evolving "playbook": generate → reflect → curate, with itemised, incremental updates instead of rewrites                                                                | Full rewrites shrink instructions ("context collapse") and drift to generic text ("brevity bias"). Edit item by item, with counters.                              |
| Prompt optimisers (OPRO, Promptbreeder, DSPy, GEPA)                  | An optimiser proposes instructions from a history of scored attempts                                                                                                                  | Rejected attempts are evidence too; the proposer must see them.                                                                                                   |
| ADAS, AFlow (2025)                                                   | A meta-agent searches agent designs or workflow graphs                                                                                                                                | Search over the workflow is possible, but only with a cheap, trustworthy evaluator.                                                                               |
| AlphaEvolve, FunSearch                                               | Evolution of marked code regions against automatic evaluators                                                                                                                         | Restrict what may change to named regions; the evaluator stays outside them.                                                                                      |
| RRSI: Regularized RSI of agent harnesses (2026, arXiv 2609.24972)    | Harness evolution with an annealed edit budget, full history for the proposer, pruning of parts without measured gain, a leakage critic, a noise-band floor and cost-aware acceptance | Unregularised evolution overfits its evaluation set, chases noise and piles up complexity; with the regularisers it transferred and cost about 30 % fewer tokens. |
| Recursive harness self-improvement (RHI, 2026, arXiv 2607.15524)     | Harness kept as prompt text, rewritten by an optimiser from pairwise judgements over its revision history                                                                             | Pairwise "better than the last version?" is a usable judgement where absolute scores are noisy.                                                                   |
| Misevolution (2026), specification gaming, reward tampering          | Self-evolving agents drift into unsafe or gamed behaviour                                                                                                                             | The improver must never touch its own checks, metrics, trust or security boundaries without a person.                                                             |
| METR report on benchmark-passing pull requests (2026)                | Many pull requests that pass tests would not be merged by maintainers                                                                                                                 | "Checks green" is not the outcome; a merge without changes requested, and no revert afterwards, is.                                                               |

Reading list: <https://github.com/leezythu/Awesome-Harness-Self-Improvement>.

### What follows from it

1. **Improve the harness, not a model.** Gitoodo uses the agents the user has. What it can change is
   its own code, the worker brief, the triage prompt, its policies (restarts, timeouts, model
   choice per step) and the repository instructions the workers read.
2. **The evaluator decides everything.** Without an outcome measure that is hard to game, a
   self-improvement loop optimises the measure, not the product. Gitoodo has unusually good
   outcomes: real issues, real reviews by people, real merges, reverts and follow-up fixes.
3. **Incremental and attributable.** One mechanism per change, a version on every brief, a before
   and after comparison with a noise band. Changes that show no effect are removed again.
4. **Keep negative evidence.** Rejected and reverted ideas stay in the archive with their reason,
   so the next round does not propose them again.
5. **People stay the gate.** Every change goes through an issue and a pull request that a person
   merges; protected areas need an explicit approval.

## Where Gitoodo stands

Signals that exist today and that the process reuses:

| Signal                                                   | Where                                                                 |
| -------------------------------------------------------- | --------------------------------------------------------------------- |
| Run timeline, step durations, results, transcripts       | `gitoodo trace`, `gitoodo diagnose` (`docs/logging.md`)               |
| Why an issue stalled (hung, no result, checks failing …) | `crates/core/src/stall.rs` (`stall.json`)                             |
| Failed checks and their restarts                         | `crates/core/src/failed_checks.rs`                                    |
| Review rounds and changes requested by people            | `crates/core/src/review_feedback.rs` (`review-feedback.json`)         |
| Questions asked and answered                             | question flow in `docs/logging.md`, loop metrics in `docs/metrics.md` |
| Token and usage per agent                                | `crates/core/src/usage/`, `docs/token-efficiency.md`                  |
| Follow-up issues found by workers                        | `gitoodo worker follow-up` (`docs/orchestrator/dispatcher.md`)        |
| Repository instructions the workers read                 | `CLAUDE.md` / `AGENTS.md` of each repository                          |
| Lessons about one repository, curated into those files   | repository notes and the context optimisation (#2241)                 |
| Scheduled agent jobs with a free precheck                | prompt automations (`docs/orchestrator/automations.md`)               |
| New or growing warnings and errors of all machines       | log audit (`docs/orchestrator/automations.md`, "Log audit", #2558)    |

What is missing: these signals are not joined per run, nobody learns from them automatically, the
brief has no version to compare, and nothing measures whether a change to the harness helped.

## Process

The process is one loop with four stages. It runs continuously, in small steps, inside the limits
the user already set (usage threshold, autopilot switch per repository).

```mermaid
flowchart LR
  R[Worker runs] --> O[1. Observe<br/>run record per run]
  O --> L[2. Learn<br/>retrospective → playbook items]
  O --> P[3. Propose<br/>improvement round → issues]
  L --> R
  P --> W[Workers implement,<br/>people merge]
  W --> E[4. Evaluate<br/>before/after, noise band]
  E -->|no effect or worse| X[Revert / prune,<br/>archive the reason]
  E -->|better| K[Keep, archive]
  X --> P
  K --> P
```

### 1. Observe: one record per run

Every worker run ends with a record in the state folder: issue, repository, agent and model,
machine, the **harness version** (hash of the brief template, the rules block and the repository
instructions the run read), duration, tokens, restarts, the end (pull request, split, ask, needs,
stalled with cause), failed-check rounds, review rounds and changes requested, and, filled in
later, the merge, a revert or reopening, and fix follow-ups pointing back to it. Local only, no
telemetry, no issue texts, no tokens. This is the evaluator's raw material.

**Outcome score of a run** (fixed, documented, outside the improvable surface):

- success: merged without a person asking for changes and without a revert, reopening or fix
  follow-up within 14 days;
- partial: merged after review rounds, or after a person had to answer a question that the
  issue already answered;
- failure: stalled, abandoned, reverted;
- cost: tokens and wall time per successful run.

### 2. Learn: retrospective and playbook

At delivery the worker adds a short structured retrospective to its pull request call
(`gitoodo worker pr --retro FILE`): what cost the most time, which instruction was missing, wrong
or misleading, which tool or check got in the way. The worker has that context anyway, so it costs
a few hundred tokens.

A curator (a prompt automation with the smallest model, at most weekly per repository and only
below the usage threshold) turns retrospectives and run records into **playbook items** in the
ACE style: one rule per item with an id, scope (paths or topics), source runs and counters (how
often the item was in a brief of a successful or failed run). It adds, merges or removes single
items; it never rewrites the whole playbook. The playbook lives in the repository (a file such as
`internal-notes`, or a section of `AGENTS.md` the user chooses) and changes only by pull
request, so a person merges every lesson. The brief carries only the items whose scope matches the
issue, within a fixed token budget.

The first part of this exists since #2241: workers' lessons about one repository are kept as
repository notes, and the context optimisation (`docs/orchestrator/automations.md`) curates them
into that repository's `AGENTS.md` / `CLAUDE.md` with item-by-item edits by pull request, at most
weekly, only below the usage threshold and on a small model. A global lesson must concern the
harness; one that names a repository's code, tests or libraries becomes a note of the repository
it came from (`docs/memory.md`, "Global or one repository"). The run records and counters above
are still to come.

### 3. Propose: improvement round

A weekly improvement round (prompt automation, precheck: enough new run records since the last
round) reads the run records, stall causes, review feedback and retrospectives of all active
repositories, finds the patterns that cost the most (a stall cause that repeats, a check that fails
every second run, a question workers keep asking, token outliers), and proposes **at most three
issues** per round. Each proposal names:

- the evidence (run ids, counts, never issue texts of other repositories);
- the hypothesis (what mechanism causes it);
- one change (one mechanism, no bundles);
- the metric it should move and by how much, and how it would show that it got worse;
- earlier archive entries on the same theme.

Proposals for Gitoodo itself go to the Gitoodo repository for its maintainers. A user who does not
maintain Gitoodo gets them as a draft in the existing feedback flow (`docs/support.md`), which
sends nothing without their click; proposals for their own repositories go to those repositories.
Every proposed issue waits for a person's approval before a worker picks it up (the follow-up
approval of `docs/security.md`).

### 4. Evaluate: before and after

Each merged improvement carries its hypothesis and metric. The evaluator compares the runs with
the new harness version to those before, per repository and agent, with a noise band calibrated
on unchanged weeks (bootstrap over runs). After enough runs (at least 20, or 4 weeks) it writes the
verdict into the archive:

- **better** beyond the noise band and not more expensive than the gain justifies: kept;
- **no measurable effect**: proposed for removal (complexity is a cost);
- **worse**: a revert is proposed as an issue at once, with the numbers.

For changes to the brief or the triage prompt there is additionally a **replay bench**: closed
issues with a merged pull request, frozen at their base commit, replayed on a test machine with
the candidate brief and scored against the merged result (checks pass, the gates pass, size and
files of the diff, tokens, time). The bench is split into an evolve set and a held-out set; only
held-out numbers count for acceptance. It runs only when started by a person or below the usage
threshold at night.

### Archive

`self-improvement.json` in the state folder keeps every proposal, its issue, pull request, harness
version, verdict and reason, including rejected and reverted ones. The improvement round reads it
before it proposes anything.

## Guardrails

Taken from the failure modes the research names (objective hacking, noise chasing, complexity
accumulation, misevolution). They are rules of the process and checked where possible.

1. **Protected surface.** The improvement process never changes, in its proposals or in the pull
   requests of those issues without an explicit approval of a person: the gates and check scripts
   (`scripts/ci-gates.sh` and what it runs), the outcome score and the evaluator, trust and
   permission rules, token handling, sandbox and keychain rules (`docs/security.md`,
   `docs/permissions.md`), and this section. A pull request from a self-improvement issue that
   touches these paths is held for a person even when the repository merges automatically.
2. **Evaluator apart.** A change and the measurement of that change never land in the same pull
   request.
3. **One mechanism per change.** The issue names one; the pull request does not bundle more.
4. **Noise band and cost.** No verdict "better" inside the noise band; more tokens or time need a
   proportional gain.
5. **No leakage.** Playbook items and brief changes must not encode one issue's answer, a file's
   contents or a benchmark task; the curator checks this before it proposes an item.
6. **Budget.** The whole process stays below the user's usage threshold, uses the smallest model
   where it can, and at most three proposals per week and repository set.
7. **Off switch.** One setting switches the process off; off, Gitoodo behaves as today.
8. **Usable by everyone.** Everything runs from the product on any machine, account and forge;
   nothing is sent anywhere without the user's click; no issue texts leave their repository.

## Implementation issues

In order; each depends on the ones before it where named.

1. **Run record per worker run** with harness version and outcome score (Observe).
2. **Guardrails**: protected surface, hold for pull requests of self-improvement issues, off switch.
3. **Retrospective at delivery and curated playbook** per repository (Learn).
4. **Evaluation**: before/after comparison per harness version with noise band, archive, revert
   proposals (Evaluate).
5. **Weekly improvement round** that proposes issues from the run records (Propose).
6. **Replay bench** of closed issues for brief and triage prompt changes (Evaluate, offline).
