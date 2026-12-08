// What holds a release up when nothing in it can start (`docs/orchestrator/release.md`,
// "Release focus"): not every edge of its dependency graph, only the root blockers — the open
// issues of the release the others wait on, directly or through others, that do not wait on
// another open issue of the release themselves. Freeing one of them is what lets work go on.

import type { ReleaseItem } from "../../core/types";

/** One root blocker of a release. */
export interface HeldRoot {
  readonly item: ReleaseItem;
  /** How many other open issues of the release wait on it, directly or through others. */
  readonly holds: number;
  /** Its open blockers outside the release (in no release or in another one). */
  readonly outside: readonly number[];
  /**
   * The other open issues of the release it waits on in a circle (they wait on it too); empty
   * unless the issues wait on each other.
   */
  readonly cycle: readonly number[];
}

/** The open issues of `items` (this repository's, as nodes of the graph). */
function openItems(items: readonly ReleaseItem[]): readonly ReleaseItem[] {
  return items.filter(
    (i) => (i.state === "open" || i.state === "in-progress") && i.repo === undefined,
  );
}

/** Every node `from` reaches over `edges`, `from` itself only through a circle. */
function reach(from: number, edges: ReadonlyMap<number, readonly number[]>): Set<number> {
  const seen = new Set<number>();
  const stack = [...(edges.get(from) ?? [])];
  while (stack.length > 0) {
    const next = stack.pop();
    if (next === undefined || seen.has(next)) continue;
    seen.add(next);
    stack.push(...(edges.get(next) ?? []));
  }
  return seen;
}

/**
 * The root blockers of a release's `items`, the ones holding up most first, then by number.
 * A root is an open issue in a sink of the release's wait graph (it waits on no open issue of
 * the release outside its own circle) that others wait on, or that itself waits on an issue
 * outside the release. Issues waiting on each other in a circle count as one root, named by
 * their lowest number.
 */
export function heldRoots(items: readonly ReleaseItem[]): readonly HeldRoot[] {
  const nodes = openItems(items);
  const numbers = new Set(nodes.map((i) => i.number));
  // Done issues of the release wait on nobody and hold nobody up any more.
  const done = new Set(
    items.filter((i) => i.repo === undefined && !numbers.has(i.number)).map((i) => i.number),
  );
  const edges = new Map<number, readonly number[]>(
    nodes.map((i) => [
      i.number,
      (i.blockers ?? []).filter((b) => numbers.has(b) && b !== i.number),
    ]),
  );
  const reached = new Map(nodes.map((i) => [i.number, reach(i.number, edges)]));
  const reaches = (from: number, to: number) => reached.get(from)?.has(to) === true;
  const roots: HeldRoot[] = [];
  const named = new Set<number>();
  for (const item of nodes) {
    const n = item.number;
    if (named.has(n)) continue;
    const ahead = reached.get(n) ?? new Set<number>();
    // A sink: everything it waits on waits on it again (its own circle) or nothing at all.
    if (![...ahead].every((m) => reaches(m, n))) continue;
    const cycle = [...ahead].filter((m) => m !== n).sort((a, b) => a - b);
    const members = [n, ...cycle];
    for (const m of members) named.add(m);
    const first = Math.min(...members);
    const root = nodes.find((i) => i.number === first) ?? item;
    const holds = nodes.filter((i) => i.number !== first && reaches(i.number, first)).length;
    const outside = [
      ...new Set(members.flatMap((m) => nodes.find((i) => i.number === m)?.blockers ?? [])),
    ]
      .filter((b) => !numbers.has(b) && !done.has(b))
      .sort((a, b) => a - b);
    if (holds === 0 && outside.length === 0) continue;
    roots.push({
      item: root,
      holds,
      outside,
      cycle: cycle.length === 0 ? [] : members.filter((m) => m !== first).sort((a, b) => a - b),
    });
  }
  return roots.sort((a, b) => b.holds - a.holds || a.item.number - b.item.number);
}
