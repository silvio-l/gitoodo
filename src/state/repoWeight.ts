// Repository worker-slot precedence (`repos[].weight`, #2359, #2364): reading, writing, live
// synchronisation between the sidebar and the distribution view, and the weighted share formula
// mirroring `crates/core/src/orchestration/dispatch/fair.rs`.

import { useEffect, useRef } from "react";
import { repoWeights, setRepoWeight, type RepoOptions, type RepoWeight } from "../core/api";
import { repoKey } from "../core/repoGroups";

/** The three precedence levels in display order. */
export const WEIGHT_LEVELS: readonly RepoWeight[] = ["high", "normal", "low"];

/** Integer units mirroring `dispatch::fair::units` (high = 2, normal = 1, low = 0.5). */
export const WEIGHT_UNITS: Readonly<Record<RepoWeight, number>> = {
  high: 4,
  normal: 2,
  low: 1,
};

/** Stored precedence of `key`; absent repositories default to `normal`. */
export function weightOf(weights: ReadonlyMap<string, RepoWeight>, key: string): RepoWeight {
  return weights.get(key) ?? "normal";
}

/**
 * Precedence state across a group's current member repositories: the common level when all
 * members agree, `"mixed"` when they differ, or `null` when the group has no repositories.
 */
export function groupWeightState(
  keys: readonly string[],
  weights: ReadonlyMap<string, RepoWeight>,
): RepoWeight | "mixed" | null {
  const first = keys[0];
  if (first === undefined) return null;
  const level = weightOf(weights, first);
  for (let i = 1; i < keys.length; i += 1) {
    const key = keys[i];
    if (key !== undefined && weightOf(weights, key) !== level) return "mixed";
  }
  return level;
}

/**
 * Target slot share for a repository of `weight` among active repositories whose weights add up
 * to `totalUnits`, mirroring `dispatch::fair::weighted_share`: `floor(slots * weight / total)`,
 * at least 1 whenever `slots > 0`.
 */
export function weightedShare(slots: number, weight: RepoWeight, totalUnits: number): number {
  if (slots <= 0) return 0;
  const part = Math.floor((slots * WEIGHT_UNITS[weight]) / Math.max(totalUnits, 1));
  return Math.max(part, 1);
}

/** Event sent whenever any repository's precedence changes, carrying immediate updates. */
const REPO_WEIGHT_EVENT = "gitoodo:repo-weight";

interface WeightChangeDetail {
  readonly updates?: ReadonlyMap<string, RepoWeight>;
}

/** Reads stored non-normal weights of every account, keyed by `repoKey`. */
export async function storedRepoWeights(
  accounts: Iterable<string>,
): Promise<ReadonlyMap<string, RepoWeight>> {
  const out = new Map<string, RepoWeight>();
  const replies = await Promise.all(
    [...new Set(accounts)].map((account) =>
      repoWeights(account).then(
        (weights) => ({ account, weights }),
        () => ({ account, weights: {} }),
      ),
    ),
  );
  for (const { account, weights } of replies) {
    for (const [repo, weight] of Object.entries(weights)) {
      if (weight === "high" || weight === "low") out.set(repoKey(account, repo), weight);
    }
  }
  return out;
}

/** Applies a delta map to an existing stored-weight map, dropping `normal` back to default. */
export function applyWeightUpdates(
  current: ReadonlyMap<string, RepoWeight>,
  updates: ReadonlyMap<string, RepoWeight>,
): ReadonlyMap<string, RepoWeight> {
  if (updates.size === 0) return current;
  const next = new Map(current);
  for (const [key, weight] of updates) {
    if (weight === "normal") next.delete(key);
    else next.set(key, weight);
  }
  return next;
}

/** Tells every view that one or more repositories' precedence changed. */
function announceRepoWeight(updates?: ReadonlyMap<string, RepoWeight>): void {
  const detail: WeightChangeDetail = updates === undefined ? {} : { updates };
  window.dispatchEvent(new CustomEvent<WeightChangeDetail>(REPO_WEIGHT_EVENT, { detail }));
}

/** Subscribes to precedence changes made anywhere in the app. */
export function useRepoWeightChanged(
  onChange: (updates?: ReadonlyMap<string, RepoWeight>) => void,
): void {
  const latest = useRef(onChange);
  useEffect(() => {
    latest.current = onChange;
  });
  useEffect(() => {
    const listener = (event: Event) => {
      const detail = (event as CustomEvent<WeightChangeDetail>).detail;
      latest.current(detail.updates);
    };
    window.addEventListener(REPO_WEIGHT_EVENT, listener);
    return () => {
      window.removeEventListener(REPO_WEIGHT_EVENT, listener);
    };
  }, []);
}

/** Writes one repository's precedence immediately and notifies all views. */
export async function changeRepoWeight(
  account: string,
  repo: string,
  weight: RepoWeight,
): Promise<RepoOptions> {
  const options = await setRepoWeight(account, repo, weight);
  announceRepoWeight(new Map([[repoKey(account, repo), options.weight]]));
  return options;
}

export interface WeightTarget {
  readonly account: string;
  readonly repo: string;
}

/**
 * Sets `weight` once for every target repository in sequence, notifying all views of the
 * repositories that succeeded. Resolves the full names that failed.
 */
export async function changeReposWeight(
  targets: readonly WeightTarget[],
  weight: RepoWeight,
): Promise<readonly string[]> {
  const failed: string[] = [];
  const updates = new Map<string, RepoWeight>();
  for (const target of targets) {
    try {
      const options = await setRepoWeight(target.account, target.repo, weight);
      updates.set(repoKey(target.account, target.repo), options.weight);
    } catch {
      failed.push(target.repo);
    }
  }
  if (updates.size > 0) announceRepoWeight(updates);
  return failed;
}
