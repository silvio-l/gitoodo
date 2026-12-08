// The snoozed questions of every account for "Zurückgestellt" (#1065), earliest wake-up first.

import type { SnapshotEvent, SnoozedQuestion } from "../../core/types";

export interface SnoozedItem {
  readonly account: string;
  readonly entry: SnoozedQuestion;
}

/** Snoozed questions still asleep at `now` (ms), earliest wake-up first, ties by repo and number. */
export function snoozedItems(snapshots: readonly SnapshotEvent[], now: number): SnoozedItem[] {
  return snapshots
    .flatMap((snap) =>
      (snap.snoozed ?? [])
        .filter((entry) => entry.until * 1000 > now)
        .map((entry) => ({ account: snap.account, entry })),
    )
    .sort(
      (a, b) =>
        a.entry.until - b.entry.until ||
        a.entry.repo.localeCompare(b.entry.repo) ||
        a.entry.number - b.entry.number,
    );
}
