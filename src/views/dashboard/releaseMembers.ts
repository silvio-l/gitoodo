// Release membership (#1530): an issue is in a release when its forge milestone is that release.
// The milestone is the one source: no label makes a chip. Sub-tasks and blockers join the release
// with the issue that needs them (#1824), are members like it and are listed below it. Only a
// dependency in another repository or one a person took out stays outside: listed below the
// member, marked as not in the release, left out of the counts. Pure, so the grouping and the
// counts are tested without the UI.

import { assignRelease } from "../../core/api";
import { t } from "../../i18n";
import type { IssueModel, PlannedRelease, ReleaseItem, RepoModel } from "../../core/types";

/** A member of the release, not a dependency it only shows (another repository, taken out). */
export function isMember(item: ReleaseItem): boolean {
  return item.reason !== "dependency";
}

/**
 * The open release an issue is a member of: its milestone, when that is one of the repo's open
 * releases. `undefined` outside every release, for a pulled-in issue and while planning is off.
 */
export function memberRelease(repo: RepoModel, issue: IssueModel): PlannedRelease | undefined {
  if (repo.release?.enabled === false || issue.milestone === undefined) return undefined;
  return repo.release?.releases?.find((r) => r.title === issue.milestone);
}

/** One row of a release's list and the issues listed below it. */
interface MemberRow {
  readonly item: ReleaseItem;
  /** Its dependencies in the list (#1824): sub-tasks and blockers, indented below it. */
  readonly children: readonly ReleaseItem[];
}

/**
 * The rows of `items`: every item whose `via` names another item of the list goes below that one,
 * the rest are rows of their own (an item whose `via` is not listed too); the order of `items` is
 * kept on both levels.
 */
export function memberRows(items: readonly ReleaseItem[]): readonly MemberRow[] {
  const numbers = new Set(items.map((i) => i.number));
  const below = (item: ReleaseItem) =>
    item.via !== undefined && item.via !== item.number && numbers.has(item.via);
  const children = new Map<number, ReleaseItem[]>();
  for (const item of items) {
    if (!below(item) || item.via === undefined) continue;
    const list = children.get(item.via) ?? [];
    list.push(item);
    children.set(item.via, list);
  }
  return items
    .filter((item) => !below(item))
    .map((item) => ({ item, children: children.get(item.number) ?? [] }));
}

/**
 * The open issues a release needs that are not in it (#1824): a dependency in another repository
 * or one a person took out. They hold the release's close, though they do not count.
 */
export function openPulled(items: readonly ReleaseItem[]): number {
  return items.filter((i) => !isMember(i) && (i.state === "open" || i.state === "in-progress"))
    .length;
}

/**
 * Where each member of a repository's open releases is planned (#2046): 0 for the next release
 * (`next`, its items), then the later releases of `releases` in their order. Dependencies a
 * release only shows (not members) have no place.
 */
export function plannedRanks(
  next: readonly ReleaseItem[],
  releases: readonly PlannedRelease[],
): ReadonlyMap<number, number> {
  const ranks = new Map<number, number>();
  const put = (items: readonly ReleaseItem[], rank: number) => {
    for (const item of items) {
      if (isMember(item) && item.repo === undefined && !ranks.has(item.number)) {
        ranks.set(item.number, rank);
      }
    }
  };
  put(next, 0);
  releases
    .filter((r) => r.next !== true)
    .forEach((r, index) => {
      put(r.items, index + 1);
    });
  return ranks;
}

/**
 * The open blockers of `item`, planned at `rank`, that do not come first (#2046): in a later
 * release or in none. The item cannot be done before them, so its release cannot either.
 */
export function lateBlockers(
  item: ReleaseItem,
  rank: number,
  ranks: ReadonlyMap<number, number>,
): readonly number[] {
  return (item.blockers ?? []).filter((b) => {
    const at = ranks.get(b);
    return at === undefined || at > rank;
  });
}

export function blockerHint(number: number, release: string | null): string {
  return release === null
    ? t("releaseMembers.lateNone", { number })
    : t("releaseMembers.lateFor", { number, release });
}

export function bringBlocker(
  account: string,
  repo: string,
  number: number,
  release: PlannedRelease | null,
) {
  return assignRelease(
    account,
    repo,
    [number],
    release === null || release.next === true
      ? { kind: "next" }
      : { kind: "release", id: release.id },
  );
}

/**
 * The members of releases before rank `target` that wait for `number`, directly or over another
 * of them (#2046): Gitoodo moves them along when `number` goes into that later release, as the
 * core does (`release_deps::following`). `next` and `releases` as for [`plannedRanks`]. In number
 * order.
 */
export function followers(
  number: number,
  target: number,
  next: readonly ReleaseItem[],
  releases: readonly PlannedRelease[],
): readonly number[] {
  const ranks = plannedRanks(next, releases);
  const items = [...next, ...releases.filter((r) => r.next !== true).flatMap((r) => r.items)];
  const going = new Set([number]);
  const out: number[] = [];
  for (let found = true; found;) {
    found = false;
    for (const item of items) {
      const at = ranks.get(item.number);
      if (going.has(item.number) || at === undefined || at >= target) continue;
      if ((item.blockers ?? []).some((b) => going.has(b))) {
        going.add(item.number);
        out.push(item.number);
        found = true;
      }
    }
  }
  return out.sort((a, b) => a - b);
}
