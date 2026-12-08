import { describe, expect, it } from "vitest";

import type {
  PlannedRelease,
  ReleaseItem,
  ReleaseItemState,
  ReleaseReason,
} from "../../core/types";
import { releaseProgress, type ReleaseRepoView } from "./release";
import {
  clearPending,
  dropPending,
  movePending,
  NO_PENDING,
  PENDING_MAX_MS,
  pendingTarget,
  savedPending,
  SETTLE_MS,
  settlePending,
  withPending,
} from "./releasePending";

const KEY = "acc/o/r";
const NOW = 1_000_000;

function item(
  number: number,
  state: ReleaseItemState = "open",
  reason: ReleaseReason = "milestone",
  via?: number,
): ReleaseItem {
  return {
    number,
    title: `Issue ${String(number)}`,
    html_url: `u/${String(number)}`,
    state,
    reason,
    ...(via === undefined ? {} : { via }),
  };
}

function repo(
  items: readonly ReleaseItem[],
  releases?: readonly PlannedRelease[],
  key = KEY,
): ReleaseRepoView {
  return {
    key,
    accountId: "acc",
    fullName: "o/r",
    items,
    progress: releaseProgress(items),
    ...(releases === undefined ? {} : { releases }),
  };
}

const numbers = (items: readonly ReleaseItem[] | undefined) => items?.map((i) => i.number);

// The next release without a version: its issues carry `release:next`.
const LABELLED = repo([item(1, "open", "label"), item(2, "merged", "label")]);

// v1.0 is the next release, v2.0 a later one.
const NEXT_ITEMS = [item(1), item(2, "merged"), item(9, "open", "dependency", 1)];
const VERSIONED = repo(NEXT_ITEMS, [
  { id: 10, title: "v1.0", next: true, items: NEXT_ITEMS },
  { id: 20, title: "v2.0", items: [item(5)] },
]);

describe("added issues show at once (#1817)", () => {
  it("in the next release without a version, counted in the progress", () => {
    const pending = movePending(NO_PENDING, KEY, [item(7, "open", "label")], "next", NOW);
    const [shown] = withPending([LABELLED], pending, NOW);
    expect(numbers(shown?.items)).toEqual([7, 1, 2]);
    expect(shown?.progress).toMatchObject({ done: 1, total: 3 });
  });

  it("in the next release with a version, in its list and its release", () => {
    const pending = movePending(NO_PENDING, KEY, [item(7)], "next", NOW);
    const [shown] = withPending([VERSIONED], pending, NOW);
    expect(numbers(shown?.items)).toEqual([7, 1, 2, 9]);
    expect(shown?.progress).toMatchObject({ done: 1, total: 3 });
    expect(numbers(shown?.releases?.[0]?.items)).toEqual([7, 1, 2, 9]);
    expect(shown?.releases?.[1]).toBe(VERSIONED.releases?.[1]);
  });

  it("in a later release, and only there", () => {
    const pending = movePending(NO_PENDING, KEY, [item(7), item(8)], 20, NOW);
    const [shown] = withPending([VERSIONED], pending, NOW);
    expect(shown?.items).toBe(VERSIONED.items);
    expect(shown?.progress).toBe(VERSIONED.progress);
    expect(numbers(shown?.releases?.[1]?.items)).toEqual([7, 8, 5]);
  });

  it("in a later release that became the next one", () => {
    const cut = repo([item(5)], [{ id: 20, title: "v2.0", next: true, items: [item(5)] }]);
    const pending = movePending(NO_PENDING, KEY, [item(7)], 20, NOW);
    const [shown] = withPending([cut], pending, NOW);
    expect(numbers(shown?.items)).toEqual([7, 5]);
  });

  it("does not list an issue twice and keeps the report's state of it", () => {
    const pending = movePending(NO_PENDING, KEY, [item(2, "open")], "next", NOW);
    const [shown] = withPending([VERSIONED], pending, NOW);
    expect(shown?.items).toBe(VERSIONED.items);
  });

  it("a pulled-in issue taken in stays in its place, now as a member", () => {
    const pending = movePending(NO_PENDING, KEY, [item(9)], "next", NOW);
    const [shown] = withPending([VERSIONED], pending, NOW);
    expect(numbers(shown?.items)).toEqual([1, 2, 9]);
    expect(shown?.items[2]?.reason).toBe("milestone");
    expect(shown?.progress.total).toBe(3);
  });

  it("leaves other repos as they are", () => {
    const other = repo([item(3)], undefined, "acc/o/other");
    const pending = movePending(NO_PENDING, KEY, [item(7)], "next", NOW);
    expect(withPending([VERSIONED, other], pending, NOW)[1]).toBe(other);
    expect(withPending([VERSIONED], NO_PENDING, NOW)[0]).toBe(VERSIONED);
  });
});

describe("moved and removed issues show at once (#1817)", () => {
  it("from the next release into a later one", () => {
    const pending = movePending(NO_PENDING, KEY, [item(1)], 20, NOW, NOW);
    const [shown] = withPending([VERSIONED], pending, NOW);
    expect(numbers(shown?.items)).toEqual([2, 9]);
    expect(shown?.progress).toMatchObject({ done: 1, total: 1 });
    expect(numbers(shown?.releases?.[0]?.items)).toEqual([2, 9]);
    expect(numbers(shown?.releases?.[1]?.items)).toEqual([1, 5]);
  });

  it("from a later release into the next one", () => {
    const pending = movePending(NO_PENDING, KEY, [item(5)], "next", NOW, NOW);
    const [shown] = withPending([VERSIONED], pending, NOW);
    expect(numbers(shown?.items)).toEqual([5, 1, 2, 9]);
    expect(shown?.releases?.[1]?.items).toEqual([]);
  });

  it("out of every release; what a member pulls in stays", () => {
    let pending = movePending(NO_PENDING, KEY, [item(1)], null, NOW, NOW);
    pending = movePending(pending, KEY, [item(9)], null, NOW, NOW);
    const [shown] = withPending([VERSIONED], pending, NOW);
    expect(numbers(shown?.items)).toEqual([2, 9]);
    expect(shown?.items[1]?.reason).toBe("dependency");
  });

  it("the latest change of an issue wins", () => {
    let pending = movePending(NO_PENDING, KEY, [item(1)], 20, NOW, NOW);
    pending = movePending(pending, KEY, [item(1)], null, NOW + 1, NOW + 1);
    const [shown] = withPending([VERSIONED], pending, NOW + 1);
    expect(numbers(shown?.items)).toEqual([2, 9]);
    expect(numbers(shown?.releases?.[1]?.items)).toEqual([5]);
  });
});

describe("pending changes and the report (#1817)", () => {
  const added = movePending(NO_PENDING, KEY, [item(7)], 20, NOW);
  const saved = savedPending(added, KEY, [7], NOW, NOW + 500);
  const polled = (ms: number) => NOW + ms;

  it("a report without them yet keeps them, saved or still saving", () => {
    expect(settlePending(added, [VERSIONED], polled(SETTLE_MS * 2), NOW + 1000)).toBe(added);
    expect(settlePending(saved, [VERSIONED], polled(1000), NOW + 1000)).toBe(saved);
    const [shown] = withPending([VERSIONED], saved, NOW + 60_000);
    expect(numbers(shown?.releases?.[1]?.items)).toEqual([7, 5]);
  });

  it("go once the report shows them", () => {
    const fresh = repo(NEXT_ITEMS, [
      { id: 10, title: "v1.0", next: true, items: NEXT_ITEMS },
      { id: 20, title: "v2.0", items: [item(5), item(7)] },
    ]);
    expect(settlePending(saved, [fresh], polled(1000), NOW + 1000).size).toBe(0);
  });

  it("a removal goes once the report no longer has it as a member", () => {
    const removed = movePending(NO_PENDING, KEY, [item(1)], null, NOW, NOW);
    expect(settlePending(removed, [VERSIONED], polled(1), NOW).size).toBe(1);
    const gone = repo([item(2, "merged"), item(1, "open", "dependency", 2)], []);
    expect(settlePending(removed, [gone], polled(1), NOW).size).toBe(0);
  });

  it("go when a poll well after the save does not show them, or after the longest wait", () => {
    expect(settlePending(saved, [VERSIONED], NOW + 500 + SETTLE_MS, NOW + SETTLE_MS).size).toBe(0);
    expect(settlePending(added, [VERSIONED], null, NOW + PENDING_MAX_MS + 1).size).toBe(0);
    expect(withPending([VERSIONED], added, NOW + PENDING_MAX_MS + 1)[0]).toBe(VERSIONED);
  });

  it("stay while the report does not list the repo", () => {
    expect(settlePending(saved, [], polled(SETTLE_MS * 2), NOW + 1000)).toBe(saved);
  });
});

describe("a failed save takes them back (#1817)", () => {
  it("drops the change it made", () => {
    const pending = movePending(NO_PENDING, KEY, [item(7), item(8)], 20, NOW);
    const back = dropPending(pending, KEY, [7, 8], NOW);
    expect(back.size).toBe(0);
    expect(withPending([VERSIONED], back, NOW)[0]).toBe(VERSIONED);
  });

  it("leaves a newer change of the same issue alone", () => {
    let pending = movePending(NO_PENDING, KEY, [item(7)], 20, NOW);
    pending = movePending(pending, KEY, [item(7)], "next", NOW + 1);
    expect(dropPending(pending, KEY, [7], NOW).size).toBe(1);
    expect(savedPending(pending, KEY, [7], NOW, NOW + 2)).toEqual(pending);
  });

  it("closing a release forgets the repo's changes", () => {
    let pending = movePending(NO_PENDING, KEY, [item(7)], 20, NOW);
    pending = movePending(pending, "acc/o/other", [item(7)], "next", NOW);
    const left = clearPending(pending, KEY);
    expect([...left.keys()]).toEqual(["acc/o/other#7"]);
  });
});

describe("pendingTarget", () => {
  const releases = VERSIONED.releases ?? [];
  it.each([
    [{ kind: "next" } as const, "next"],
    [{ kind: "none" } as const, null],
    [{ kind: "release", id: 10 } as const, "next"],
    [{ kind: "release", id: 20 } as const, 20],
  ])("%j", (destination, target) => {
    expect(pendingTarget(destination, releases)).toBe(target);
  });
});
