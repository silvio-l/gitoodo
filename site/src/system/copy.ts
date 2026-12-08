// Copy of the system graphic (#748) in the six site languages. Kept beside the graphic, not in
// site/src/copy, so the section stays one self-contained module. Terms are the app's own
// (src/i18n: setup.svcClassifier, svcDispatcher, hosts.row) and the label names of the catalogue
// (crates/core/src/orchestration/labels.tsv); every step is checked against docs/orchestrator.

import type { Lang } from "../../../src/i18n/define";
import { ar, de, es, hi, zhHans } from "./copy.l10n";
import type { StateId, StationId } from "./model";

interface StationCopy {
  /** Chip text. */
  readonly label: string;
  /** Shorter chip text on narrow phones (below 480px); the full label stays the accessible name. */
  readonly short?: string;
  /** What the node's tiles are (the hosts: "Workers"), shown with the label. */
  readonly kind?: string;
  /** One-line explanation shown on hover or focus. */
  readonly explain: string;
}

export interface SystemCopy {
  readonly title: string;
  readonly intro: string;
  /** One sentence on the developer's new role, under the intro. */
  readonly role: string;
  /**
   * Who the avatar at the idea and the Gitoodo app stands for: the visitor as product owner, who
   * brings ideas and answers from outside the pipeline. Part of those chips' accessible names.
   */
  readonly you: string;
  /** Short proof points of the control claim; every one is a real product feature. */
  readonly proofs: readonly string[];
  /** Accessible name of the graphic. */
  readonly figure: string;
  readonly stations: Readonly<Record<StationId, StationCopy>>;
  /** The ordered text alternative, one step per stage. */
  readonly steps: readonly string[];
  /** Status line under the graphic, per state of the followed issue. */
  readonly states: Readonly<Record<StateId, string>>;
  readonly pause: string;
  readonly play: string;
  /** Heading of the visually hidden step list. */
  readonly stepsLabel: string;
}

const en: SystemCopy = {
  title: "From issue to merge. You step in only when you are needed.",
  intro:
    "Gitoodo reads your forge, hands ready issues to coding agents on this machine or others, and merges once the checks your repository requires pass. You set the goals and the architecture, decide when an agent asks, and can stop it at any time.",
  role: "You no longer write every line; you steer: direction, architecture, sign-off.",
  you: "You",
  proofs: [
    "Every change arrives as a pull request and merges only after the checks your repository requires, in your merge style. If reviews are required, Gitoodo waits for them; change requests from trusted reviewers go back to the worker.",
    "Agents ask on the issue instead of guessing; the question waits for you.",
    "Pause everything or one repository at any time, hold or veto any pull request.",
  ],
  figure: "How an issue flows through Gitoodo",
  stations: {
    idea: {
      label: "Idea",
      explain: "An idea becomes an issue: in the Gitoodo app or directly in your forge.",
    },
    forge: {
      label: "Forge",
      explain:
        "GitHub, Forgejo, Gitea or GitLab: issues, comments, pull requests and checks live here.",
    },
    triage: {
      label: "Triage",
      explain:
        "Reads each new issue once with your agent's smallest model: type, priority, size, duplicates and dependencies. Sets only the labels no person set, and asks on the issue only for a decision that is yours or a likely duplicate.",
    },
    classifier: {
      label: "Classifier",
      explain:
        "Checks author and content and sets `ready`; otherwise it first asks for approval or clarification and sets `needs-human`.",
    },
    dispatcher: {
      label: "Dispatcher",
      explain:
        "Queues ready issues, the next release's first, otherwise by priority and age, and starts a worker for each on the best-fitting machine with a free slot: one that has its worktree, else the least loaded. When every slot is taken, the issue waits. A size S issue's worker runs on the smaller model.",
    },
    local: {
      kind: "Workers",
      label: "This machine",
      explain:
        "Each worker is a coding agent in its own worktree and branch. It starts for one issue and ends when it hands over the pull request or asks a question.",
    },
    remote: {
      kind: "Workers",
      label: "Remote machine",
      explain:
        "More machines where the dispatcher starts workers over SSH. Your forge token stays on this machine: it pushes their work and opens the pull request.",
    },
    human: {
      label: "Gitoodo",
      explain:
        "The Gitoodo app: your ideas become issues in the forge, and an agent's question arrives here as a card. Your answer goes to the issue.",
    },
    pr: {
      label: "Pull request",
      explain:
        "The worker opens it with `Closes #N` and ends; its slot is free for the next issue.",
    },
    checks: {
      label: "Checks",
      explain:
        "Nothing merges before the required checks pass; a repository without CI merges after a short wait. Failing checks restart the worker on the same branch; after three restarts by default, or at once on a merge conflict, the issue is `stalled` and goes to the Resolver.",
    },
    resolver: {
      label: "Resolver",
      explain:
        "When an issue is `stalled`, the dispatcher hands it to the Resolver at once: an AI run that takes the next free slot ahead of the queue, preferably on the machine the issue got stuck on, finds out in its worktree why and fixes it, or asks you. One attempt per stall, never a loop.",
    },
    merge: {
      label: "Merge",
      explain:
        "In your merge style, pinned to the checked commit. Then the issue closes and the worktree is cleaned up.",
    },
  },
  steps: [
    "An idea becomes an issue: in the Gitoodo app or directly in your forge (GitHub, Forgejo, Gitea or GitLab).",
    "Triage reads each new issue once with the smallest model: it sets type, priority and size where no person did, notes dependencies, and asks on the issue only when a decision that is yours is missing or it is very likely a duplicate.",
    "The classifier checks author and content and sets `ready`; otherwise it first asks for approval or clarification and sets `needs-human`.",
    "The dispatcher queues ready issues, the next release's first, otherwise by priority and age, picks the best-fitting machine with a free slot (one that has the issue's worktree, else the least loaded) and marks the issue `in-progress`. When every slot is taken, the issue waits in the queue. A size S issue's worker runs on the smaller model.",
    "It starts a worker for the issue: a coding agent in its own worktree and branch, on this machine or on a remote machine over SSH.",
    "When the agent needs a decision, it asks on the issue and its worker ends, which frees the slot. The issue waits with `needs-human` and the question reaches you as a card in the Gitoodo app.",
    "Your answer goes to the issue. The classifier sees it and sets `ready` again; a new worker continues with your answer in its brief.",
    "The worker opens the pull request with `Closes #N` and ends; the next ready issue starts in its slot.",
    "The dispatcher waits for the checks. Failing checks restart the worker on the same branch; after three restarts by default (hangs and runs without a pull request count too), or at once on a merge conflict, the issue is `stalled` and goes to the Resolver.",
    "A `stalled` issue goes to the Resolver at once: an AI run that takes the next free slot ahead of the queue, preferably on the machine the issue got stuck on, works in the issue's worktree and branch and fixes the cause. Resolved, the issue is `ready` again and the next worker continues on its branch: pull request, checks, merge; otherwise the Resolver asks you. One attempt per stall, never a loop.",
    "Once the required checks pass it merges in your merge style, closes the issue and cleans up the worktree.",
  ],
  states: {
    idea: "New idea",
    filed: "Gitoodo opens the issue",
    opened: "Issue opened",
    triage: "Triage: the smallest model reads the issue",
    "triaged-s": "Triage: priority P1, size S",
    "triaged-m": "Triage: priority P2, size M",
    ready: "Classified: ready",
    queued: "Queued by priority",
    full: "All worker slots taken: waits for a free one",
    assigned: "Assigned: in-progress",
    spawned: "Worker started in its own worktree",
    small: "Size S: the worker starts on the smaller model",
    working: "Agent at work in its own worktree",
    asked: "Question asked: needs-human",
    parked: "Worker ends, slot free; question to you",
    waiting: "Waiting for your answer",
    answered: "Answered: back to the classifier",
    pr: "Pull request open, worker ends",
    checks: "Checks running",
    failed: "Checks failed: the worker restarts, up to 3 times",
    restart: "Worker restarts on the same branch",
    stalled: "Still failing after the restarts: stalled",
    resolver: "Handed to the Resolver: first in line for the next free slot",
    solving: "Resolver finds the cause and fixes it in the issue's worktree",
    resolved: "Resolver solved it: ready again",
    resumed: "Next worker continues on its branch and updates the pull request",
    merged: "Merged, issue closed, worktree removed",
  },
  pause: "Pause animation",
  play: "Play animation",
  stepsLabel: "The steps in detail",
};

export const SYSTEM_COPY: Readonly<Record<Lang, SystemCopy>> = {
  de,
  en,
  es,
  hi,
  ar,
  "zh-Hans": zhHans,
};
