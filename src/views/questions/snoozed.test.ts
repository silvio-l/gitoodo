import { describe, expect, it, vi } from "vitest";
import type { SnapshotEvent, SnoozedQuestion } from "../../core/types";
import { snoozedItems } from "./snoozed";
import { focusWhenShown, rowAfter } from "./snoozeFocus";

function snoozed(repo: string, number: number, until: number): SnoozedQuestion {
  return { repo, number, title: `q${number}`, until } as unknown as SnoozedQuestion;
}

function snapshot(account: string, list?: SnoozedQuestion[]): SnapshotEvent {
  const base = { account, questions: [], dashboard: [], error: null, repos: null, synced: true };
  return list === undefined ? base : { ...base, snoozed: list };
}

describe("snoozed questions (#1065)", () => {
  it("lists every account's snoozed questions, earliest wake-up first", () => {
    const items = snoozedItems(
      [
        snapshot("a", [snoozed("o/r", 1, 300), snoozed("o/r", 2, 100)]),
        snapshot("b", [snoozed("o/s", 7, 200)]),
        snapshot("c"),
      ],
      0,
    );
    expect(items.map((i) => [i.account, i.entry.number])).toEqual([
      ["a", 2],
      ["b", 7],
      ["a", 1],
    ]);
  });

  it("leaves out what woke up in the meantime: it is back in the list", () => {
    const items = snoozedItems(
      [snapshot("a", [snoozed("o/r", 1, 100), snoozed("o/r", 2, 300)])],
      100_000,
    );
    expect(items.map((i) => i.entry.number)).toEqual([2]);
  });
});

function fakeList(count: number) {
  const rows = Array.from({ length: count }, (_, i) => ({ id: i }) as unknown as HTMLElement);
  const list = { querySelectorAll: () => rows } as unknown as ParentNode;
  return { list, rows };
}

describe("focus after a snooze (#1065)", () => {
  it("moves on to the next row", () => {
    const { list, rows } = fakeList(3);
    expect(rowAfter(list, rows[1] as Element)).toBe(rows[2]);
  });

  it("takes the row before at the end of the list", () => {
    const { list, rows } = fakeList(3);
    expect(rowAfter(list, rows[2] as Element)).toBe(rows[1]);
  });

  it("has no row to go to when the last one leaves or the row is unknown", () => {
    const { list, rows } = fakeList(1);
    expect(rowAfter(list, rows[0] as Element)).toBeNull();
    expect(rowAfter(list, {} as Element)).toBeNull();
  });

  /** A stand-in DOM: one MutationObserver whose callback the test fires, and the active element. */
  function fakeDom(active: "body" | "other") {
    const observers: { fire: () => void; disconnected: boolean }[] = [];
    const body = {};
    vi.stubGlobal("document", { body, activeElement: active === "body" ? body : {} });
    vi.stubGlobal(
      "MutationObserver",
      class {
        private readonly entry: { fire: () => void; disconnected: boolean };
        constructor(cb: () => void) {
          this.entry = { fire: cb, disconnected: false };
          observers.push(this.entry);
        }
        observe() {
          return undefined;
        }
        disconnect() {
          this.entry.disconnected = true;
        }
      },
    );
    return observers;
  }

  it("focuses an element that is already there at once", () => {
    const observers = fakeDom("body");
    const focus = vi.fn();
    focusWhenShown(() => ({ focus }) as unknown as HTMLElement);
    expect(focus).toHaveBeenCalledTimes(1);
    expect(observers).toHaveLength(0);
    vi.unstubAllGlobals();
  });

  it("focuses the brought-back row once the DOM shows it, without animation frames", () => {
    const observers = fakeDom("body");
    const focus = vi.fn();
    let shown = false;
    focusWhenShown(() => (shown ? ({ focus } as unknown as HTMLElement) : null));
    observers[0]?.fire();
    expect(focus).not.toHaveBeenCalled();
    shown = true;
    observers[0]?.fire();
    expect(focus).toHaveBeenCalledTimes(1);
    expect(observers[0]?.disconnected).toBe(true);
    vi.unstubAllGlobals();
  });

  it("leaves the focus where the person moved it in the meantime", () => {
    const observers = fakeDom("other");
    const focus = vi.fn();
    let shown = false;
    focusWhenShown(() => (shown ? ({ focus } as unknown as HTMLElement) : null));
    shown = true;
    observers[0]?.fire();
    expect(focus).not.toHaveBeenCalled();
    expect(observers[0]?.disconnected).toBe(true);
    vi.unstubAllGlobals();
  });

  it("gives up after its time", () => {
    vi.useFakeTimers();
    const observers = fakeDom("body");
    focusWhenShown(() => null, 100);
    vi.advanceTimersByTime(100);
    expect(observers[0]?.disconnected).toBe(true);
    vi.useRealTimers();
    vi.unstubAllGlobals();
  });
});
