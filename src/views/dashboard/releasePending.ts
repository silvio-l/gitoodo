// Release planning changes made in the app that the classifier's report does not show yet
// (#1817): issues added to a release, moved between releases or taken out of every release. Each
// change shows at once, in the release it went to (the next one or a later one), with the
// progress counted again; it stays while the forge saves it and until the report shows it, so a
// reload in between does not drop it. A save that fails takes it back. Pure, so every rule is
// tested without the UI.

import type { ReleaseDestination } from "../../core/api";
import type { PlannedRelease, ReleaseItem } from "../../core/types";
import { releaseProgress, type ReleaseRepoView } from "./release";
import { isMember } from "./releaseMembers";

/**
 * Where a change put an issue: the next release (the release scope, with or without a version),
 * a later release by its milestone id, or out of every release (`null`).
 */
export type PendingTarget = "next" | number | null;

interface PendingMove {
  /** The issue as it shows in its new release. */
  readonly item: ReleaseItem;
  readonly to: PendingTarget;
  /** When it was made (ms); identifies the change, so an older answer leaves a newer one alone. */
  readonly at: number;
  /** When the forge confirmed it (ms); absent while it is saved. */
  readonly saved?: number;
}

/** The changes by issue (`account/owner/name#number`); an issue's latest change wins. */
export type ReleasePending = ReadonlyMap<string, PendingMove>;

export const NO_PENDING: ReleasePending = new Map();

/**
 * A saved change the report still does not show counts no more once a poll that ended this long
 * after the save has come in: the forge says otherwise (someone changed it again).
 */
export const SETTLE_MS = 3 * 60_000;
/** The longest a change waits for the report, saved or not. */
export const PENDING_MAX_MS = 10 * 60_000;

function pendingKey(repoKey: string, number: number): string {
  return `${repoKey}#${String(number)}`;
}

function repoOf(key: string): string {
  return key.slice(0, key.lastIndexOf("#"));
}

/** The target of a release destination; `next` is the release scope, also with a version. */
export function pendingTarget(
  destination: ReleaseDestination,
  releases: readonly PlannedRelease[] = [],
): PendingTarget {
  if (destination.kind === "next") return "next";
  if (destination.kind === "none") return null;
  return releases.some((r) => r.id === destination.id && r.next === true) ? "next" : destination.id;
}

/** `items` of the repo `repoKey` go to `to` now; still to be saved unless `saved` is given. */
export function movePending(
  pending: ReleasePending,
  repoKey: string,
  items: readonly ReleaseItem[],
  to: PendingTarget,
  at: number,
  saved?: number,
): ReleasePending {
  const next = new Map(pending);
  for (const item of items) {
    next.set(pendingKey(repoKey, item.number), {
      item,
      to,
      at,
      ...(saved === undefined ? {} : { saved }),
    });
  }
  return next;
}

/** The forge saved the change made at `at` for `numbers`. */
export function savedPending(
  pending: ReleasePending,
  repoKey: string,
  numbers: readonly number[],
  at: number,
  now: number,
): ReleasePending {
  const next = new Map(pending);
  for (const number of numbers) {
    const key = pendingKey(repoKey, number);
    const move = next.get(key);
    if (move?.at === at) next.set(key, { ...move, saved: now });
  }
  return next;
}

/** Takes back the change made at `at` for `numbers`, e.g. when saving it failed. */
export function dropPending(
  pending: ReleasePending,
  repoKey: string,
  numbers: readonly number[],
  at: number,
): ReleasePending {
  const next = new Map(pending);
  for (const number of numbers) {
    const key = pendingKey(repoKey, number);
    if (next.get(key)?.at === at) next.delete(key);
  }
  return next;
}

/** Forgets a repo's changes, e.g. after its release was closed. */
export function clearPending(pending: ReleasePending, repoKey: string): ReleasePending {
  const next = new Map(pending);
  for (const key of pending.keys()) if (repoOf(key) === repoKey) next.delete(key);
  return next;
}

/** The next release's id, when it has a version. */
function nextId(repo: ReleaseRepoView): number | undefined {
  return repo.releases?.find((r) => r.next === true)?.id;
}

/** Where the report has the issue as a member: `next`, a later release's id, or `null`. */
function placeIn(repo: ReleaseRepoView, number: number): PendingTarget {
  const own = (items: readonly ReleaseItem[]) =>
    items.some((i) => i.number === number && isMember(i));
  if (own(repo.items)) return "next";
  const later = repo.releases?.find((r) => r.next !== true && own(r.items));
  return later?.id ?? null;
}

/** The change's target in `repo` now: a later release that became the next one is `next`. */
function targetIn(repo: ReleaseRepoView, to: PendingTarget): PendingTarget {
  return to !== null && to !== "next" && to === nextId(repo) ? "next" : to;
}

/** Whether the report shows the change already. */
function applied(repo: ReleaseRepoView, move: PendingMove): boolean {
  return placeIn(repo, move.item.number) === targetIn(repo, move.to);
}

function live(move: PendingMove, now: number): boolean {
  return now - (move.saved ?? move.at) <= PENDING_MAX_MS;
}

/**
 * The changes still to show after a report came in (`repos` as the report has them, `polledAt`
 * the end of its poll in ms): those it shows already go, and so do saved ones a poll well after
 * the save does not show, and every one older than `PENDING_MAX_MS`. Changes of repos the report
 * does not list stay.
 */
export function settlePending(
  pending: ReleasePending,
  repos: readonly ReleaseRepoView[],
  polledAt: number | null,
  now: number,
): ReleasePending {
  if (pending.size === 0) return pending;
  const byKey = new Map(repos.map((r) => [r.key, r]));
  const next = new Map(pending);
  for (const [key, move] of pending) {
    const repo = byKey.get(repoOf(key));
    const trusted =
      move.saved !== undefined && polledAt !== null && polledAt - move.saved >= SETTLE_MS;
    if (!live(move, now) || (repo !== undefined && (applied(repo, move) || trusted))) {
      next.delete(key);
    }
  }
  return next.size === pending.size ? pending : next;
}

/**
 * One release's list with the changes applied: issues that went elsewhere leave it, issues that
 * came are listed first. One that was there as a pulled-in issue stays in its place, now as a
 * member (#1530); one there as a member already keeps the report's state.
 */
function listWith(
  items: readonly ReleaseItem[],
  moves: readonly PendingMove[],
  isHere: (move: PendingMove) => boolean,
): readonly ReleaseItem[] {
  const came = new Map(moves.filter(isHere).map((m) => [m.item.number, m.item]));
  const went = new Set(moves.filter((m) => !isHere(m)).map((m) => m.item.number));
  const members = new Set(items.filter(isMember).map((i) => i.number));
  const changes =
    [...came.keys()].some((n) => !members.has(n)) || [...went].some((n) => members.has(n));
  // What the report shows already stays as it is, so the view keeps its objects.
  if (!changes) return items;
  const present = new Set(items.map((i) => i.number));
  return [
    ...[...came.values()].filter((i) => !present.has(i.number)),
    ...items
      // A pulled-in issue stays: another member still needs it.
      .filter((i) => !(went.has(i.number) && isMember(i)))
      .map((i) => (isMember(i) ? i : (came.get(i.number) ?? i))),
  ];
}

/**
 * The repos as the user expects them right after a change: every issue in the release it was
 * put into, out of the one it left, the progress counted again.
 */
export function withPending(
  repos: readonly ReleaseRepoView[],
  pending: ReleasePending,
  now: number,
): readonly ReleaseRepoView[] {
  if (pending.size === 0) return repos;
  const byRepo = new Map<string, PendingMove[]>();
  for (const [key, move] of pending) {
    if (!live(move, now)) continue;
    const list = byRepo.get(repoOf(key)) ?? [];
    list.push(move);
    byRepo.set(repoOf(key), list);
  }
  return repos.map((repo) => {
    const moves = byRepo.get(repo.key);
    if (moves === undefined) return repo;
    const toNext = (m: PendingMove) => targetIn(repo, m.to) === "next";
    const items = listWith(repo.items, moves, toNext);
    const next = nextId(repo);
    const releases = repo.releases?.map((r): PlannedRelease => {
      const here = r.id === next ? toNext : (m: PendingMove) => targetIn(repo, m.to) === r.id;
      const list = listWith(r.items, moves, here);
      return list === r.items ? r : { ...r, items: list };
    });
    const changed = releases?.some((r, i) => r !== repo.releases?.[i]) === true;
    if (items === repo.items && !changed) return repo;
    return {
      ...repo,
      items,
      progress: items === repo.items ? repo.progress : releaseProgress(items),
      ...(releases === undefined ? {} : { releases }),
    };
  });
}
