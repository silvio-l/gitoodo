// The start dialog's overall progress and time left (docs/startup.md, "Overall progress"). Each
// step weighs what it took at the last start (kept in local storage, no names or contents, only
// milliseconds per step), else a typical share. A step counts with its own share of done work
// only where it has a count (repositories read, slots filled); a step without one counts once it
// is done, so the percentage never pretends. The time left comes from this start's own rate where
// a count exists, from the last start's durations otherwise, and is not shown when neither is
// known. Pure; the dialog keeps the shown value from going backwards.

import { BAR_AFTER_MS, type StartStep, type StartStepId } from "./startDialog";

/** Milliseconds each step took, per step id. */
export type StepDurations = Partial<Record<StartStepId, number>>;

/** Weights for a first start without durations of an earlier one. */
export const TYPICAL_MS: Readonly<Record<StartStepId, number>> = {
  accounts: 3_000,
  repos: 10_000,
  services: 4_000,
  review: 45_000,
  machines: 6_000,
  plan: 6_000,
};

/** No step weighs less than this, so every step moves the bar a little. */
const MIN_WEIGHT_MS = 500;

/** Steps that run beside the others: their time left does not add to the rest. */
const BESIDE: ReadonlySet<StartStepId> = new Set(["machines"]);

const STORE_KEY = "gitoodo.startDurations";

export interface Overall {
  /** 0 to 1. */
  readonly fraction: number;
  /** About how long the start still takes; `null` when no rate or earlier duration says. */
  readonly etaMs: number | null;
}

const finished = (step: StartStep, skipped: ReadonlySet<StartStepId>) =>
  skipped.has(step.id) || step.state === "done" || step.state === "warn";

function counted(step: StartStep): { done: number; total: number } | null {
  if (step.detail?.kind !== "count" || step.detail.total <= 0) return null;
  return { done: Math.min(step.detail.done, step.detail.total), total: step.detail.total };
}

/** How much of `step` is done, honestly: a share only where a count says so. */
export function stepFraction(step: StartStep, skipped: ReadonlySet<StartStepId>): number {
  if (finished(step, skipped)) return 1;
  if (step.state !== "running") return 0;
  const count = counted(step);
  return count === null ? 0 : count.done / count.total;
}

/** About how long `step` still runs; `null` when nothing says. */
function stepLeft(
  step: StartStep,
  skipped: ReadonlySet<StartStepId>,
  elapsed: number | null,
  last: StepDurations | null,
): number | null {
  if (finished(step, skipped)) return 0;
  const before = last?.[step.id];
  const count = counted(step);
  // This start's own rate, once it has run long enough to tell.
  if (step.state === "running" && count !== null && count.done > 0 && elapsed !== null) {
    if (elapsed >= BAR_AFTER_MS) return (elapsed / count.done) * (count.total - count.done);
  }
  if (before === undefined) return null;
  if (step.state !== "running" || elapsed === null) return before;
  // Past its last duration: about a tenth of it more, rather than a count that sits at zero.
  return Math.max(before - elapsed, before / 10);
}

export function overall(
  steps: readonly StartStep[],
  skipped: ReadonlySet<StartStepId>,
  elapsed: ReadonlyMap<StartStepId, number | null>,
  last: StepDurations | null,
): Overall {
  let weight = 0;
  let done = 0;
  let serial = 0;
  let beside = 0;
  let known = true;
  for (const step of steps) {
    const w = Math.max(MIN_WEIGHT_MS, last?.[step.id] ?? TYPICAL_MS[step.id]);
    weight += w;
    done += w * stepFraction(step, skipped);
    const left = stepLeft(step, skipped, elapsed.get(step.id) ?? null, last);
    if (left === null) known = false;
    else if (BESIDE.has(step.id)) beside = Math.max(beside, left);
    else serial += left;
  }
  return {
    fraction: weight === 0 ? 0 : done / weight,
    etaMs: known ? Math.max(serial, beside) : null,
  };
}

/**
 * Durations of the steps that ended between two renders: a step in `since` (running before) that
 * is done now took from its start until `now`. Earlier entries stay.
 */
export function noteDurations(
  measured: StepDurations,
  since: ReadonlyMap<StartStepId, number>,
  steps: readonly StartStep[],
  now: number,
): StepDurations {
  let next: StepDurations | null = null;
  for (const step of steps) {
    const from = since.get(step.id);
    if (from === undefined || step.state !== "done" || measured[step.id] !== undefined) continue;
    next ??= { ...measured };
    next[step.id] = Math.max(0, now - from);
  }
  return next ?? measured;
}

/** The durations of the last start, if one was kept. */
export function lastDurations(storage: Pick<Storage, "getItem"> | null): StepDurations | null {
  try {
    const raw = storage?.getItem(STORE_KEY);
    if (raw === null || raw === undefined) return null;
    const parsed: unknown = JSON.parse(raw);
    if (typeof parsed !== "object" || parsed === null) return null;
    const out: StepDurations = {};
    for (const id of Object.keys(TYPICAL_MS) as StartStepId[]) {
      const value = (parsed as Record<string, unknown>)[id];
      if (typeof value === "number" && Number.isFinite(value) && value >= 0) out[id] = value;
    }
    return Object.keys(out).length > 0 ? out : null;
  } catch {
    return null;
  }
}

/** Keeps this start's durations for the next one; steps it did not see keep their old value. */
export function keepDurations(
  storage: Pick<Storage, "getItem" | "setItem"> | null,
  measured: StepDurations,
): void {
  if (storage === null || Object.keys(measured).length === 0) return;
  try {
    storage.setItem(STORE_KEY, JSON.stringify({ ...lastDurations(storage), ...measured }));
  } catch {
    // A full or blocked storage only costs the next start its estimate.
  }
}
