import { createElement } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it } from "vitest";
import type { MemoryEntry } from "../../core/memoryApi";
import { inLanguage } from "../../i18n";
import { BatchBar } from "./BatchBar";
import {
  allState,
  batchActions,
  NONE,
  prune,
  removedNow,
  ticked,
  toggle,
  toggleAll,
} from "./selection";

describe("memory selection (#2236)", () => {
  it("ticks, unticks and selects all entries in view", () => {
    const shown = [3, 1, 2];
    let s = toggle(NONE, 1);
    expect(allState(s, shown)).toBe("some");
    s = toggleAll(s, shown);
    expect(allState(s, shown)).toBe("all");
    expect(ticked(s, shown)).toEqual([3, 1, 2]);
    expect(allState(toggleAll(s, shown), shown)).toBe("none");
    expect(allState(toggle(s, 2), shown)).toBe("some");
  });

  it("keeps only what is still in view", () => {
    const s = new Set([1, 2, 5]);
    expect([...prune(s, [1, 2])]).toEqual([1, 2]);
    const same = new Set([1]);
    expect(prune(same, [1, 4])).toBe(same);
  });

  it("offers Remember, Remove and Change scope; Delete for good only in the archive", () => {
    expect(batchActions(false)).toEqual(["remember", "remove", "scope"]);
    expect(batchActions(true)).toEqual(["remember", "scope", "delete"]);
  });

  it("undoes only what a removal archived now", () => {
    const e = (id: number, status: MemoryEntry["status"]) => ({ id, status }) as MemoryEntry;
    expect(removedNow([e(1, "active"), e(2, "archived"), e(3, "proposed")], [1, 2, 3, 9])).toEqual([
      1, 3,
    ]);
  });
});

describe("memory batch bar (#2236)", () => {
  const bar = (selected: number[], archive: boolean) =>
    inLanguage("en", () =>
      renderToStaticMarkup(
        createElement(BatchBar, {
          shown: [1, 2, 3],
          selected,
          actions: batchActions(archive),
          repos: [],
          busy: false,
          onToggleAll: () => undefined,
          onClear: () => undefined,
          onAct: () => undefined,
          testId: "b",
        }),
      ),
    );

  it("shows only Select all while nothing is ticked", () => {
    const html = bar([], false);
    expect(html).toContain("Select all");
    expect(html).not.toContain('data-testid="b-remember"');
  });

  it("names the ticked entries and the three actions", () => {
    const html = bar([1, 2], false);
    expect(html).toContain("2 entries selected");
    for (const label of ["Remember", "Remove", "Change scope"]) expect(html).toContain(label);
    expect(html).not.toContain("Delete for good");
  });

  it("offers Delete for good in the archive view instead of Remove", () => {
    const html = bar([1], true);
    expect(html).toContain("Delete for good");
    expect(html).not.toContain(">Remove<");
  });
});
