// What "Fragen an mich" shows first (#897): only what waits in repos with the autopilot on. The
// core names those repos per account in the snapshot (`autopilot`, `null` when every repo counts:
// direct mode or the setting "all repos"); the rest stays one click away at the end of the list.
// The counters follow the same rule in the core; the webview never counts.

import type { SnapshotEvent } from "../../core/types";
import { isTask } from "./tasks";
import { regroup, type QuestionItem, type RepoGroup } from "./model";

/** Repos with the autopilot on per account; `null` (or a missing account) means every repo. */
export type AutopilotScope = ReadonlyMap<string, ReadonlySet<string> | null>;

export function autopilotScope(snapshots: readonly SnapshotEvent[]): AutopilotScope {
  return new Map(
    snapshots.map((s) => [s.account, s.autopilot == null ? null : new Set(s.autopilot)] as const),
  );
}

/** Whether `item` lies in a repo whose waiting items count. */
export function inScope(
  item: Pick<QuestionItem, "account" | "entry">,
  scope: AutopilotScope,
): boolean {
  const repos = scope.get(item.account);
  return repos == null || repos.has(item.entry.repo);
}

/** `items` split into the ones in scope and the rest, each in its order. */
export function splitByScope<T extends Pick<QuestionItem, "account" | "entry">>(
  items: readonly T[],
  scope: AutopilotScope,
): { readonly inside: T[]; readonly outside: T[] } {
  const inside: T[] = [];
  const outside: T[] = [];
  for (const item of items) (inScope(item, scope) ? inside : outside).push(item);
  return { inside, outside };
}

/**
 * One group per repo, in the order the repos first appear; inside a group the questions come
 * first, then the tasks (blocked or waiting items without a question block), each in its order.
 */
export function repoGroups(items: readonly QuestionItem[]): RepoGroup[] {
  return regroup(items).map((group) => ({
    ...group,
    items: [
      ...group.items.filter((i) => !isTask(i.entry)),
      ...group.items.filter((i) => isTask(i.entry)),
    ],
  }));
}
