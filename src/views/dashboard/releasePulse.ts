// What a collapsed repository row of the release tree says about its releases (#2670): which
// release its bar shows, which release is finished and only waits to be completed, and how the
// repository's other open issues split up, so no count next to the bar reads as the release's.

import { isDone, releaseProgress, type ReleaseProgress } from "./release";
import type { ReleaseBranch } from "./releaseTree";
import type { ReleaseItem } from "../../core/types";

/** One place of the repository's open work: a release or "Ohne Release" (`branch` `null`). */
interface PulsePlace {
  readonly branch: ReleaseBranch | null;
  /** Open, not in progress. */
  readonly open: number;
  readonly inProgress: number;
}

export interface RepoPulseModel {
  /** The release the row's bar shows; `null` when no release has anything in it. */
  readonly pulse: ReleaseBranch | null;
  /** Releases whose issues are all done, in planning order: they only wait to be completed. */
  readonly finished: readonly ReleaseBranch[];
  /** Open issues in no release (in progress included). */
  readonly restNone: number;
  /** Open issues of the other releases than the shown one (in progress included). */
  readonly restLater: number;
  /** Every place with open work or anything in it, in tree order, for the tooltip. */
  readonly places: readonly PulsePlace[];
}

/** The repository's own open items (no other repository), each number once. */
function ownOpen(items: readonly ReleaseItem[]): ReleaseItem[] {
  const seen = new Map<number, ReleaseItem>();
  for (const item of items) {
    if (item.repo === undefined && !isDone(item.state)) seen.set(item.number, item);
  }
  return [...seen.values()];
}

function remaining(progress: ReleaseProgress): number {
  return progress.total - progress.done;
}

/**
 * The model of a repository row over its open releases `releases` (the next one first) and its
 * open issues in no release `loose`.
 *
 * The bar shows the first release with open work; a release before it whose issues are all done
 * is "finished, waits to be completed" and no longer the one the bar follows (#2670: a release
 * at 100 % beside 87 open issues of the release after it read as a contradiction). Without open
 * work in any release the bar shows the first release with anything in it. The counts beside the
 * bar name their place: the rest of the repository is "in no release" or "in later releases",
 * never a bare "open".
 */
export function repoPulse(
  releases: readonly ReleaseBranch[],
  loose: readonly ReleaseItem[],
): RepoPulseModel {
  const progress = releases.map((branch) => ({ branch, progress: releaseProgress(branch.items) }));
  const withWork = progress.find((p) => remaining(p.progress) > 0);
  const pulse = (withWork ?? progress.find((p) => p.progress.total > 0))?.branch ?? null;
  const finished = progress
    .filter((p) => p.progress.total > 0 && remaining(p.progress) === 0)
    .map((p) => p.branch);
  const restLater = progress
    .filter((p) => p.branch !== pulse)
    .reduce((sum, p) => sum + remaining(p.progress), 0);
  const none = ownOpen(loose);
  const inProgress = (items: readonly ReleaseItem[]) =>
    items.filter((i) => i.state === "in-progress").length;
  const places: PulsePlace[] = [
    ...progress
      .filter((p) => p.progress.total > 0)
      .map((p) => ({
        branch: p.branch,
        open: p.progress.counts.open,
        inProgress: p.progress.counts["in-progress"],
      })),
    ...(none.length > 0
      ? [{ branch: null, open: none.length - inProgress(none), inProgress: inProgress(none) }]
      : []),
  ];
  return { pulse, finished, restNone: none.length, restLater, places };
}
