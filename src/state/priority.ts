// Priority steps the user just made (raise or lower an issue's priority): shown at once in the
// queue, the issue list and the issue's detail, before the forge and the orchestrator confirm
// them, and taken back when the forge refuses. The classifier is asked to read the repo again,
// so the dispatcher takes the issues in their new order.

import { useEffect, useState, useSyncExternalStore } from "react";
import {
  priorityLabels,
  setIssuePriority,
  type IssueTarget,
  type LabelChange,
  type PriorityStep,
} from "../core/api";
import {
  DEFAULT_PRIORITY_NAMES,
  DEFAULT_PRIORITY_WEIGHTS,
  priorityOf,
  rescored,
  swapPriority,
  type PriorityNames,
} from "../core/priority";
import type { RepoModel } from "../core/types";
import { announceRepoPoll } from "./repoWork";

/** How long a step shows before the read model has to show it itself. */
export const PENDING_MS = 3 * 60_000;
/** Reads of the read model after a step: once the core answered, then after the next poll. */
const REREAD_MS = [0, 4_000, 15_000] as const;

/** A step on its way to the forge or waiting for the read model. */
export interface PendingPriority {
  /** The labels the issue carries after the step. */
  readonly labels: readonly string[];
  /** The priority after the step. */
  readonly to: number;
  /** The repo's score weights of p0 to p3 (the defaults until the core answered). */
  readonly weights: readonly number[];
  /** Epoch ms of the step. */
  readonly at: number;
  /** The forge has not answered yet; another step waits. */
  readonly sending: boolean;
}

/** `account/owner/repo#n`. */
export const priorityKey = (account: string, repo: string, number: number): string =>
  `${account}/${repo}#${String(number)}`;

let pending: ReadonlyMap<string, PendingPriority> = new Map();
const listeners = new Set<() => void>();

function publish(next: ReadonlyMap<string, PendingPriority>): void {
  pending = next;
  for (const listener of listeners) listener();
}

function subscribe(listener: () => void): () => void {
  listeners.add(listener);
  return () => {
    listeners.delete(listener);
  };
}

/** The steps not yet shown by the read model. */
export function pendingPriorities(): ReadonlyMap<string, PendingPriority> {
  return pending;
}

/** `pendingPriorities`, following every change. */
export function usePendingPriorities(): ReadonlyMap<string, PendingPriority> {
  return useSyncExternalStore(subscribe, pendingPriorities, pendingPriorities);
}

let names: PriorityNames | null = null;
let loading: Promise<PriorityNames> | null = null;

/** The label names of p0 to p3 (loaded once; the catalog names until then). */
export function usePriorityNames(): PriorityNames {
  const [now, setNow] = useState<PriorityNames>(names ?? DEFAULT_PRIORITY_NAMES);
  useEffect(() => {
    let live = true;
    loading ??= priorityLabels().then(
      (loaded) => (names = loaded.length === 4 ? loaded : DEFAULT_PRIORITY_NAMES),
      () => DEFAULT_PRIORITY_NAMES,
    );
    void loading.then((loaded) => {
      if (live) setNow(loaded);
    });
    return () => {
      live = false;
    };
  }, []);
  return now;
}

const applied = (labels: readonly string[], change: LabelChange): string[] => {
  const removed = new Set(change.remove.map((l) => l.toLowerCase()));
  return [
    ...labels.filter((l) => !removed.has(l.toLowerCase())),
    ...change.add.filter((a) => !labels.some((l) => l.toLowerCase() === a.toLowerCase())),
  ];
};

/**
 * Raises or lowers the priority of `target`, which carries `labels` now: shows the step at once
 * and swaps the label on the forge. Rejects with the forge's error after taking the step back.
 * A step while the previous one of the same issue is still on its way is ignored. Resolves the
 * labels the forge confirmed, `null` when nothing was sent.
 */
export async function stepPriority(
  target: IssueTarget,
  labels: readonly string[],
  step: PriorityStep,
  profile: PriorityNames,
): Promise<readonly string[] | null> {
  const key = priorityKey(target.account, target.repo, target.number);
  const earlier = pending.get(key);
  if (earlier?.sending === true) return null;
  const swap = swapPriority(labels, step, profile);
  if (swap === null) return null;
  const before = pending;
  publish(
    new Map(before).set(key, {
      labels: swap.labels,
      to: swap.to,
      weights: earlier?.weights ?? DEFAULT_PRIORITY_WEIGHTS,
      at: Date.now(),
      sending: true,
    }),
  );
  try {
    const moved = await setIssuePriority(target, step);
    // The forge's answer is the truth: its labels and the repo's own weights.
    const now = applied(labels, moved.change);
    publish(
      new Map(pending).set(key, {
        labels: now,
        to: moved.to,
        weights: moved.weights.length === 4 ? moved.weights : DEFAULT_PRIORITY_WEIGHTS,
        at: Date.now(),
        sending: false,
      }),
    );
    for (const delay of REREAD_MS) window.setTimeout(announceRepoPoll, delay);
    return now;
  } catch (err) {
    const back = new Map(pending);
    if (earlier === undefined) back.delete(key);
    else back.set(key, earlier);
    publish(back);
    throw err;
  }
}

/**
 * The read model with the pending steps: an issue whose labels do not show its step yet carries
 * the step's labels and score. Once the read model shows the new priority, it stands as it is.
 */
export function withPendingPriorities(
  model: readonly RepoModel[],
  steps: ReadonlyMap<string, PendingPriority>,
  profile: PriorityNames,
  now: number,
): readonly RepoModel[] {
  if (steps.size === 0) return model;
  const shown = model.map((repo) => {
    const issues = repo.issues.map((issue) =>
      issueWithPending(
        priorityKey(repo.account_id, repo.full_name, issue.number),
        issue,
        steps,
        profile,
        now,
      ),
    );
    return issues.some((issue, n) => issue !== repo.issues[n]) ? { ...repo, issues } : repo;
  });
  // The same model where nothing differs: the views keep their memos.
  return shown.some((repo, n) => repo !== model[n]) ? shown : model;
}

/**
 * One issue (`key` from [`priorityKey`]) with its pending step: the step's labels and score until
 * the read model shows the new priority (#1818: also the release add dialog's candidates).
 */
export function issueWithPending<
  I extends { readonly labels: readonly string[]; readonly score: number },
>(
  key: string,
  issue: I,
  steps: ReadonlyMap<string, PendingPriority>,
  profile: PriorityNames,
  now: number,
): I {
  const step = steps.get(key);
  if (step === undefined || now - step.at > PENDING_MS) return issue;
  if (!step.sending && priorityOf(issue.labels, profile) === step.to) return issue;
  const score = rescored(issue.score, priorityOf(issue.labels, profile), step.to, step.weights);
  return { ...issue, labels: step.labels, score };
}

/** The labels to show for `key`: the pending step's, or `labels` once they show it. */
export function labelsWithPending(
  key: string,
  labels: readonly string[],
  steps: ReadonlyMap<string, PendingPriority>,
  profile: PriorityNames,
  now: number,
): readonly string[] {
  const step = steps.get(key);
  if (step === undefined || now - step.at > PENDING_MS) return labels;
  if (!step.sending && priorityOf(labels, profile) === step.to) return labels;
  return step.labels;
}

/** `labelsWithPending` of one issue, following the pending steps. */
export function usePendingLabels(
  key: string,
  labels: readonly string[],
  profile: PriorityNames,
  now: number,
): readonly string[] {
  return labelsWithPending(key, labels, usePendingPriorities(), profile, now);
}
