import { describe, expect, it } from "vitest";
import { dropFailed, eachLimited, summarize, toRead, totals, unchanged } from "./labelSummary";

describe("label preview per repo (#591)", () => {
  it("splits a repo with legacy labels into used, renamed and created", () => {
    const s = summarize({
      mapped: [
        { existing: "prio:1", catalog: "priority:p1", rename: true },
        { existing: "status:bereit", catalog: "ready", rename: true },
        { existing: "blocked", catalog: "blocked", rename: false },
      ],
      to_create: ["priority:p0", "stalled"],
    });
    expect(s.keep).toEqual(["blocked"]);
    expect(s.rename).toEqual([
      { existing: "prio:1", catalog: "priority:p1" },
      { existing: "status:bereit", catalog: "ready" },
    ]);
    expect(s.both).toEqual([]);
    expect(s.create).toEqual(["priority:p0", "stalled"]);
    expect(unchanged(s)).toBe(false);
  });

  it("names a legacy label whose catalog name exists too instead of renaming it", () => {
    const s = summarize({
      mapped: [
        { existing: "prio:2", catalog: "priority:p2", rename: true },
        { existing: "priority:p2", catalog: "priority:p2", rename: false },
      ],
      to_create: [],
    });
    expect(s.rename).toEqual([]);
    expect(s.both).toEqual([{ existing: "prio:2", catalog: "priority:p2" }]);
    expect(s.keep).toEqual(["priority:p2"]);
    expect(unchanged(s)).toBe(true);
  });

  it("renames only the first of two legacy names of one catalog label", () => {
    const s = summarize({
      mapped: [
        { existing: "an:mensch", catalog: "needs-human", rename: true },
        { existing: "ready-for-human", catalog: "needs-human", rename: true },
      ],
      to_create: [],
    });
    expect(s.rename).toEqual([{ existing: "an:mensch", catalog: "needs-human" }]);
    expect(s.both).toEqual([{ existing: "ready-for-human", catalog: "needs-human" }]);
  });

  it("creates the whole catalog in an empty repo", () => {
    const s = summarize({ mapped: [], to_create: ["ready", "blocked"] });
    expect(s).toEqual({ keep: [], rename: [], both: [], create: ["ready", "blocked"] });
  });

  it("adds the groups up over several repos", () => {
    const a = summarize({
      mapped: [{ existing: "prio:1", catalog: "priority:p1", rename: true }],
      to_create: ["ready"],
    });
    const b = summarize({
      mapped: [{ existing: "ready", catalog: "ready", rename: false }],
      to_create: ["blocked", "stalled"],
    });
    expect(totals([a, b])).toEqual({ keep: 1, rename: 1, both: 0, create: 3 });
    expect(totals([])).toEqual({ keep: 0, rename: 0, both: 0, create: 0 });
  });

  it("reads each repo once and again only after a failure is dropped", () => {
    const done = summarize({ mapped: [], to_create: [] });
    const cache = { "a/x": done, "a/y": "failed" as const };
    expect(toRead(["a/x", "a/y", "a/z", "a/z", "a/w"], cache, new Set(["a/w"]))).toEqual(["a/z"]);
    expect(toRead(["a/x", "a/y"], dropFailed(cache), new Set())).toEqual(["a/y"]);
  });

  it("runs at most `limit` tasks at once and every item once", async () => {
    let running = 0;
    let peak = 0;
    const seen: number[] = [];
    await eachLimited([1, 2, 3, 4, 5, 6, 7], 3, async (n) => {
      running++;
      peak = Math.max(peak, running);
      await new Promise((r) => setTimeout(r, 1));
      seen.push(n);
      running--;
    });
    expect(peak).toBe(3);
    expect([...seen].sort()).toEqual([1, 2, 3, 4, 5, 6, 7]);
    await eachLimited([], 3, () => Promise.resolve());
  });
});
