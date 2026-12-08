// Self-healing first (#1491): a fault Gitoodo retries by itself is no notice while its retries
// are still under way, and none once one of them worked. It shows only when it lasts: several
// failures in a row, or a while without a success. Faults only the person can fix show at once.
// This is the one place for that rule; every notice of the health model (repository page,
// overview, status page, tray) passes it. The dispatcher's own notifications of a paused machine
// follow the same numbers (`lasting` in `crates/core/src/orchestration/dispatch/fault.rs`).

import type { Problem } from "./model";

/** A run of failures without a success in between. */
export interface Streak {
  /** Epoch ms of the first failure of the run; `null` when unknown. */
  readonly since: number | null;
  /** Failures in the run, the newest included. */
  readonly failures: number;
}

/** When a self-healing fault becomes worth a notice: at this many failures or this age. */
interface Threshold {
  readonly failures: number;
  readonly ageMs: number;
}

const MINUTE = 60_000;

/** Retried by Gitoodo itself: three failures in a row, or ten minutes. */
const RETRIED: Threshold = { failures: 3, ageMs: 10 * MINUTE };
/**
 * A missing or signed-out agent: only the person helps, unless it is being replaced right now
 * (an update). One retry, or two minutes.
 */
const AGENT: Threshold = { failures: 2, ageMs: 2 * MINUTE };

/**
 * The faults Gitoodo heals by itself, with the point from which they show. A problem without an
 * entry needs the person (a sign-in, an approval, a full disk) and shows at once.
 */
const SELF_HEALING: Readonly<Partial<Record<Problem, Threshold>>> = {
  network: RETRIED,
  forge_server: RETRIED,
  rate_limited: RETRIED,
  delivery: RETRIED,
  start_failed: RETRIED,
  no_checkout: RETRIED,
  other: RETRIED,
  agent_missing: AGENT,
  agent_login: AGENT,
};

/** Whether `problem`, failing as `streak` says, is worth a notice at `now` (epoch ms). */
export function lasts(problem: Problem, streak: Streak, now: number): boolean {
  const rule = SELF_HEALING[problem];
  if (rule === undefined) return true;
  if (streak.failures >= rule.failures) return true;
  return streak.since !== null && now - streak.since >= rule.ageMs;
}
