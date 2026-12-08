// An issue's dispatch priority (`priority:p0` … `priority:p3`) as the dispatcher reads it
// (`catalog::issue_priority`, `read_model::score`): the best priority label wins; an issue without
// one counts as `priority:p1` when it is a bug (#1635), else as `priority:p2`. Pure; the forge write is `set_issue_priority`, which mirrors
// `priority_change` in crates/core/src/labels.rs.

import type { PriorityStep } from "./api";

/** Priority of an issue without a priority label. */
const PRIORITY_DEFAULT = 2;
/** Priority of a bug without a priority label (`catalog::BUG_PRIORITY`). */
const BUG_PRIORITY = 1;
/** The highest (`priority:p0`) and lowest (`priority:p3`) priority. */
const PRIORITY_HIGHEST = 0;
const PRIORITY_LOWEST = 3;

/** The label names of p0 to p3 in the label profile (`priority_labels`). */
export type PriorityNames = readonly string[];

export const DEFAULT_PRIORITY_NAMES: PriorityNames = [
  "priority:p0",
  "priority:p1",
  "priority:p2",
  "priority:p3",
];

/** The score weights of p0 to p3 the dispatcher uses unless a repo sets its own. */
export const DEFAULT_PRIORITY_WEIGHTS: readonly number[] = [1000, 300, 100, 30];

/** The priority `label` stands for: a profile name, the catalog name or a legacy `prio:N`. */
export function priorityOfLabel(label: string, names: PriorityNames): number | null {
  const lower = label.toLowerCase();
  const named = names.findIndex((n) => n.toLowerCase() === lower);
  if (named !== -1) return named;
  const match = /^(?:priority:p|prio:)(\d)$/.exec(lower);
  if (match === null) return null;
  const p = Number(match[1]);
  return p <= PRIORITY_LOWEST ? p : null;
}

/** Whether `label` names the bug type (`bug`, `typ:bug`, `type/bug`, …; `triage::plan::type_of`). */
function isBugLabel(label: string): boolean {
  const lower = label.trim().toLowerCase();
  const name = /^(?:type|kind|typ)[:/](.*)$/.exec(lower)?.[1] ?? lower;
  return ["bug", "defect", "fehler"].includes(name.trim());
}

/** The issue's priority: the best priority label; without one a bug's, else the default. */
export function priorityOf(labels: readonly string[], names: PriorityNames): number {
  let best: number | null = null;
  for (const label of labels) {
    const p = priorityOfLabel(label, names);
    if (p !== null && (best === null || p < best)) best = p;
  }
  return best ?? (labels.some(isBugLabel) ? BUG_PRIORITY : PRIORITY_DEFAULT);
}

/** Whether a step in `step`'s direction can still move the priority. */
export function canStep(priority: number, step: PriorityStep): boolean {
  return step === "up" ? priority > PRIORITY_HIGHEST : priority < PRIORITY_LOWEST;
}

/** One priority step on `labels`: the new labels with exactly one priority label. */
export interface PrioritySwap {
  readonly from: number;
  readonly to: number;
  readonly labels: readonly string[];
}

/** The labels after one priority step; `null` when the priority is at that end already. */
export function swapPriority(
  labels: readonly string[],
  step: PriorityStep,
  names: PriorityNames,
): PrioritySwap | null {
  const from = priorityOf(labels, names);
  if (!canStep(from, step)) return null;
  const to = step === "up" ? from - 1 : from + 1;
  const label = names[to] ?? DEFAULT_PRIORITY_NAMES[to] ?? `priority:p${String(to)}`;
  return {
    from,
    to,
    labels: [...labels.filter((l) => priorityOfLabel(l, names) === null), label],
  };
}

/** The dispatch score of an issue scored `score` at priority `from`, once it is at `to`. */
export function rescored(
  score: number,
  from: number,
  to: number,
  weights: readonly number[],
): number {
  return score - (weights[from] ?? 0) + (weights[to] ?? 0);
}
