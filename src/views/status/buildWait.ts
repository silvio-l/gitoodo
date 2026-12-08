// The figures behind issues that wait because their build does not fit on this computer (#1804,
// #1809): what the build needs, what is left for it after the space the user keeps free, what is
// missing and what Gitoodo can free, from the Storage page's read model (`storage.json`). Only
// this computer keeps a build budget, so the machine the wait names is always this one.

import type { BuildBudget, DiskReport, StorageOverview } from "../../core/types";
import type { MessageKey } from "../../i18n";
import { freeSplit, gbFigure, needSplit } from "../settings/cleanupLimits";
import { liveUsage, repoBuild } from "../settings/storage";

export interface BuildWaitFacts {
  /** The waiting repository whose build misses the least (`owner/name`). */
  readonly repo: string;
  /** Repositories that wait besides it. */
  readonly more: number;
  /** The build its next worker is expected to make. */
  readonly need: number;
  /** What the dispatcher found missing for it. */
  readonly short: number;
  /** Free space now, the same reading as the Storage page's "Free" total. */
  readonly free: number;
  /** The dispatcher's judgement: space kept free, cap from the file, room. */
  readonly budget: BuildBudget;
  /** Build output of Gitoodo's working copies nobody uses: removed at once on request. */
  readonly own: number;
  /** Build output in the user's own repositories: goes when space is short, or now on request. */
  readonly repos: number;
}

/**
 * The figures of the build wait, or `null` while the read model names no waiting repository (an
 * older core, before the dispatcher judged the room, or the wait just ended). `live` is the
 * dispatcher's reading of the volumes, which the Storage page's header and "Free" row use too.
 */
export function buildWaitFacts(
  overview: Pick<StorageOverview, "budget" | "disk" | "auto"> | null | undefined,
  live?: DiskReport | null,
): BuildWaitFacts | null {
  const budget = overview?.budget;
  const [first, ...others] = budget?.held ?? [];
  if (budget == null || first === undefined) return null;
  const usage = liveUsage(overview?.disk ?? null, live);
  // Without a reading: what the dispatcher judged with (room + space kept free).
  const free = usage?.free_bytes ?? (budget.room ?? 0) + (budget.keep_free ?? 0);
  return {
    repo: first.repo,
    more: others.length,
    need: first.need,
    short: first.short,
    free,
    budget,
    own: overview?.disk?.build_bytes ?? 0,
    repos: repoBuild(overview?.auto).bytes,
  };
}

/**
 * The sentence with the figures, all in the GB of the Storage page's "Free" total and rounded
 * before they are subtracted (`freeSplit`): free − kept free = left, build − left = missing (or
 * the room under the cap from the file).
 */
export function buildWaitFigures(facts: BuildWaitFacts): {
  readonly key: MessageKey;
  readonly params: Readonly<Record<"repo" | "need" | "free" | "room" | "keep" | "short", string>>;
} {
  const split = freeSplit(facts.free, facts.budget);
  const shown = needSplit(split, facts.need, facts.short);
  const params = {
    repo: facts.repo,
    need: gbFigure(shown.need),
    free: gbFigure(split.free),
    room: gbFigure(split.room),
    keep: gbFigure(split.keep),
    short: gbFigure(shown.short),
  };
  if (split.cap) return { key: "health.hostWaitBuildCap", params };
  if (split.keep === 0) return { key: "health.hostWaitBuildNoKeep", params };
  return { key: "health.hostWaitBuildFigures", params };
}

/** What the card offers to free: Gitoodo's own build output first (no confirmation needed). */
export type BuildWaitFree =
  | { readonly kind: "own"; readonly bytes: number }
  | { readonly kind: "repos"; readonly bytes: number }
  | null;

export function buildWaitFree(facts: BuildWaitFacts): BuildWaitFree {
  if (facts.own > 0) return { kind: "own", bytes: facts.own };
  if (facts.repos > 0) return { kind: "repos", bytes: facts.repos };
  return null;
}
