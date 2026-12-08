// Pure model for the "Verteilung" subpage (#2364): available worker slots from the live
// dispatcher status (falling back to the configured `max_workers`) and each active repository's
// weighted share preview mirroring `dispatch::fair::weighted_share`.

import type { RepoWeight } from "../../core/api";
import type { RepoInfo } from "../../core/repoGroups";
import type { ControlState, DispatcherStatusReply } from "../../core/types";
import { maxWorkersOf } from "../../state/halt";
import { WEIGHT_UNITS, weightOf, weightedShare } from "../../state/repoWeight";

export interface DistributionCapacity {
  /** Available worker slots across online, unpaused machines, capped by `max_workers`. */
  readonly slots: number;
  /** True when the dispatcher is not running and the configured `max_workers` stands in. */
  readonly fromConfig: boolean;
}

export interface DistributionRow {
  readonly key: string;
  readonly account: string;
  readonly fullName: string;
  readonly weight: RepoWeight;
  /** Target slot share for ready or running work; zero while the repository has no such work. */
  readonly share: number;
  /** Exact weight share in `[0, 1]` for the quiet proportional bar. */
  readonly ratio: number;
}

/**
 * Total available worker slots for the live share preview. Uses the dispatcher's live machine
 * places capped by `max_workers` (same rule as `workerPlaces.ts` and `fair_slots`), falling back
 * to the configured `max_workers` while the dispatcher is offline or not yet read.
 */
export function availableSlots(
  reply: DispatcherStatusReply | null,
  control: ControlState | null,
): DistributionCapacity {
  if (reply?.state === "running" && reply.status !== null) {
    const max = Math.max(reply.status.max_workers, 0);
    const machines = reply.status.places ?? [];
    if (machines.length > 0) {
      const offered = machines
        .filter((m) => m.online && m.paused !== true)
        .reduce((sum, m) => sum + m.places, 0);
      return { slots: Math.min(offered, max), fromConfig: false };
    }
    return { slots: max, fromConfig: false };
  }
  return { slots: maxWorkersOf(control), fromConfig: true };
}

/**
 * Builds the distribution list for every repository with autopilot switched on (`state === "active"`).
 * Only repositories with ready or running work contribute to the total weight, as in fair::plan.
 * Preserves the caller's repository order (sidebar order).
 */
export function buildDistribution(
  repos: readonly Pick<RepoInfo, "key" | "account" | "fullName" | "state">[],
  weights: ReadonlyMap<string, RepoWeight>,
  slots: number,
  working: ReadonlySet<string>,
): readonly DistributionRow[] {
  const active = repos.filter((r) => r.state === "active");
  if (active.length === 0) return [];
  const totalUnits = active
    .filter((r) => working.has(r.key))
    .reduce((sum, r) => sum + WEIGHT_UNITS[weightOf(weights, r.key)], 0);
  return active.map((r) => {
    const weight = weightOf(weights, r.key);
    return {
      key: r.key,
      account: r.account,
      fullName: r.fullName,
      weight,
      share: working.has(r.key) ? weightedShare(slots, weight, totalUnits) : 0,
      ratio: working.has(r.key) && totalUnits > 0 ? WEIGHT_UNITS[weight] / totalUnits : 0,
    };
  });
}
