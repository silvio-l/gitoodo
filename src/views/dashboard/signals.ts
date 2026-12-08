// "Braucht dich" (#194): which issues of the Überblick need the user. Four signal kinds, counted
// for the counter area at the top, shown as markers on the rows and used as a filter and as the
// "Braucht dich" grouping.

import type { IssueGroup, IssueItem } from "./groups";

/** In order of urgency: a question waits for an answer, blocked work, red CI, then stale. */
export type SignalKind = "question" | "blocked" | "ci" | "stale";

export const SIGNAL_KINDS: readonly SignalKind[] = ["question", "blocked", "ci", "stale"];

/**
 * The signals of one item, in `SIGNAL_KINDS` order.
 * - question: an open question to the user that is not answered in the app yet; without a
 *   question the status "waiting for you" (label or mapping) counts.
 * - blocked: status blocked.
 * - ci: the checks of a linked open pull request failed.
 * - stale: nothing moved for longer than the repo's stale threshold.
 */
export function itemSignals(item: IssueItem): SignalKind[] {
  const has: Record<SignalKind, boolean> = {
    question: item.question ? !item.answered : item.status === "needs_user",
    blocked: item.status === "blocked",
    ci: item.pull?.verdict === "failing",
    stale: item.stale,
  };
  return SIGNAL_KINDS.filter((kind) => has[kind]);
}

export type SignalCounts = Readonly<Record<SignalKind, number>>;

/** Items per signal kind; an item with several signals counts once in each. */
export function countSignals(items: readonly IssueItem[]): SignalCounts {
  const counts: Record<SignalKind, number> = { question: 0, blocked: 0, ci: 0, stale: 0 };
  for (const item of items) {
    for (const kind of itemSignals(item)) counts[kind] += 1;
  }
  return counts;
}

/** Items carrying `kind`; `null` keeps every item. Order is kept. */
export function withSignal(items: readonly IssueItem[], kind: SignalKind | null): IssueItem[] {
  if (kind === null) return [...items];
  return items.filter((item) => itemSignals(item).includes(kind));
}

/**
 * The "Braucht dich" grouping: every item with at least one signal, once, in the group of its most
 * urgent signal. Groups follow `SIGNAL_KINDS`, items keep their order; empty groups are left out.
 */
export function groupBySignal(items: readonly IssueItem[]): IssueGroup[] {
  const groups = new Map<SignalKind, IssueItem[]>();
  for (const item of items) {
    const first = itemSignals(item)[0];
    if (first === undefined) continue;
    const list = groups.get(first) ?? [];
    list.push(item);
    groups.set(first, list);
  }
  return SIGNAL_KINDS.flatMap((kind) => {
    const list = groups.get(kind);
    return list === undefined
      ? []
      : [{ key: kind, kind: "signal" as const, value: kind, account: null, items: list }];
  });
}
