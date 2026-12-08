// The orphan list on the workers page (#337): issues labelled "in progress" that nobody works on,
// grouped by repo, and what a reset did with them. Pure model: no markup, no i18n calls.

import type { OrphanRef, OrphanResult } from "../../core/api";
import type { Orphan, OrphanCause } from "./boardPages";

/**
 * The orphans the user has to act on: those the dispatcher does not put back into the queue by
 * itself within minutes (#868). That is every orphan while no dispatcher runs, those of repos it
 * does not write to, and those held by a lease of an unknown machine (resetting that is the
 * user's call). The rest goes away by itself, so listing it would only confuse.
 */
export function orphansNeedingYou(
  orphans: readonly Orphan[],
  dispatcherRuns: boolean,
): readonly Orphan[] {
  if (!dispatcherRuns) return orphans;
  return orphans.filter(
    (o) => o.cause === "unknown" || (o.repo.state !== "active" && o.repo.state !== "paused"),
  );
}

/** The orphans of one repo, in the order the board lists them. */
export interface OrphanGroup {
  /** `account/owner/name`, unique across accounts. */
  readonly key: string;
  readonly repo: string;
  readonly items: readonly Orphan[];
}

export function orphanGroups(orphans: readonly Orphan[]): OrphanGroup[] {
  const groups = new Map<string, { repo: string; items: Orphan[] }>();
  for (const orphan of orphans) {
    const key = `${orphan.repo.account_id}/${orphan.repo.full_name}`;
    const group = groups.get(key);
    if (group === undefined) groups.set(key, { repo: orphan.repo.full_name, items: [orphan] });
    else group.items.push(orphan);
  }
  return [...groups].map(([key, g]) => ({ key, repo: g.repo, items: g.items }));
}

/** The picked orphans as the core takes them; keys no longer listed are dropped. */
export function orphanRefs(orphans: readonly Orphan[], picked: ReadonlySet<string>): OrphanRef[] {
  return orphans
    .filter((o) => picked.has(o.key))
    .map((o) => ({ account: o.repo.account_id, repo: o.repo.full_name, number: o.issue.number }));
}

/** How many of the picked orphans carry a lease of no known machine (the dialog warns). */
export function unknownCount(orphans: readonly Orphan[], picked: ReadonlySet<string>): number {
  return orphans.filter((o) => picked.has(o.key) && o.cause === "unknown").length;
}

/** The message key for why an orphan is one. */
export const ORPHAN_CAUSE_KEY = {
  no_lease: "board.orphanNoLease",
  expired: "board.orphanExpired",
  ended: "board.orphanEnded",
  unknown: "board.orphanUnknown",
} as const satisfies Record<OrphanCause, string>;

/** Counts of a reset's outcomes, only those above zero, in a fixed order. */
export function resetTally(
  results: readonly OrphanResult[],
): { readonly outcome: OrphanResult["outcome"]; readonly count: number }[] {
  const order: readonly OrphanResult["outcome"][] = ["reset", "unchanged", "running", "failed"];
  return order
    .map((outcome) => ({ outcome, count: results.filter((r) => r.outcome === outcome).length }))
    .filter((t) => t.count > 0);
}

/**
 * The keys a reset took out of the list for good (`reset`, `unchanged`): they stay hidden until
 * the next poll no longer lists them as orphans.
 */
export function settledKeys(results: readonly OrphanResult[], keyOf: (r: OrphanRef) => string) {
  return results
    .filter((r) => r.outcome === "reset" || r.outcome === "unchanged")
    .map((r) => keyOf(r));
}
