import { describe, expect, it } from "vitest";
import type {
  MemoryEntry,
  MemoryRequest,
  MemoryScope,
  OptimizeChange,
  OptimizeRun,
} from "../../core/memoryApi";
import { memoryHandlers, resetDemoMemory } from "../../platform/demo/memory";
import { inLanguage } from "../../i18n";
import { saveRequest } from "./MemoryDialogs";
import {
  DEFAULT_FILTER,
  diffLines,
  estimateTokens,
  filterEntries,
  refusalText,
  removable,
  scopeKey,
  scopeLabel,
  scopeOf,
  tokenSums,
  undoable,
  waiting,
} from "./memoryModel";

const APP: MemoryScope = { type: "repo", account: "gh", repo: "acme/app" };
const API: MemoryScope = { type: "repo", account: "gh", repo: "acme/api" };

function entry(id: number, more: Partial<MemoryEntry> = {}): MemoryEntry {
  return {
    id,
    scope: { type: "global" },
    kind: "fact",
    text: `entry ${String(id)}`,
    origin: "worker",
    status: "active",
    pinned: false,
    use_count: 0,
    last_used: null,
    created: "2026-11-01T00:00:00Z",
    updated: "2026-11-01T00:00:00Z",
    version: 1,
    tokens: 2,
    note: null,
    seen_in: 1,
    ...more,
  };
}

const ENTRIES = [
  entry(1, { scope: APP, tokens: 10 }),
  entry(2, { status: "proposed", tokens: 5 }),
  entry(3, { scope: API, kind: "location", tokens: 7 }),
  entry(4, { status: "archived", tokens: 3 }),
  entry(5, { pinned: true, tokens: 4 }),
  entry(6, { status: "disputed", scope: APP, tokens: 6 }),
];

const ids = (list: readonly MemoryEntry[]) => list.map((e) => e.id);

describe("memory filter (#2075)", () => {
  it("shows active and proposed by default, what waits for a person first, then pinned", () => {
    expect(ids(filterEntries(ENTRIES, DEFAULT_FILTER))).toEqual([2, 5, 1, 3]);
  });

  it("a repository shows the global entries and its own, as a worker brief takes them", () => {
    expect(ids(filterEntries(ENTRIES, { ...DEFAULT_FILTER, scope: scopeKey(APP) }))).toEqual([
      2, 5, 1,
    ]);
    expect(ids(filterEntries(ENTRIES, { ...DEFAULT_FILTER, scope: "global" }))).toEqual([2, 5]);
  });

  it("filters by kind and by one status, or shows the archive too", () => {
    expect(ids(filterEntries(ENTRIES, { ...DEFAULT_FILTER, kind: "location" }))).toEqual([3]);
    expect(ids(filterEntries(ENTRIES, { ...DEFAULT_FILTER, status: "archived" }))).toEqual([4]);
    expect(ids(filterEntries(ENTRIES, { ...DEFAULT_FILTER, status: "all" }))).toEqual([
      2, 6, 5, 1, 3, 4,
    ]);
  });

  it("sums the tokens of the shown entries and of the active ones", () => {
    expect(tokenSums(ENTRIES)).toEqual({ shown: 35, active: 21 });
  });
});

describe("memory helpers (#2075)", () => {
  it("estimates tokens like the core: a quarter of the characters, at least one per word", () => {
    expect(estimateTokens("")).toBe(0);
    expect(estimateTokens("a b c d e")).toBe(5);
    expect(estimateTokens("x".repeat(40))).toBe(10);
  });

  it("keys scopes and finds them again; unknown keys are global", () => {
    expect(scopeKey(APP)).toBe("gh/acme/app");
    expect(scopeOf("gh/acme/app", [APP, API])).toEqual(APP);
    expect(scopeOf("nope", [APP])).toEqual({ type: "global" });
    const other: MemoryScope = { type: "repo", account: "lab", repo: "acme/app" };
    expect(inLanguage("en", () => scopeLabel(APP, [APP, API]))).toBe("acme/app");
    expect(inLanguage("en", () => scopeLabel(APP, [APP, other]))).toBe("acme/app (gh)");
    expect(inLanguage("en", () => scopeLabel({ type: "global" }))).toBe("All repositories");
  });

  it("reads the core's diff lines", () => {
    expect(diffLines("  same\n- old\n+ new")).toEqual([
      { at: 0, kind: "same", text: "same" },
      { at: 1, kind: "removed", text: "old" },
      { at: 2, kind: "added", text: "new" },
    ]);
    expect(diffLines("")).toEqual([]);
  });

  it("counts what waits in a run and what can be undone", () => {
    const run = {
      id: 1,
      at: "",
      skipped: [],
      savings: { applied: 0, pending: 0, cuts: 0 },
      changes: [{ state: "pending" }, { state: "applied" }, { state: "applied" }],
      cuts: [{ state: "proposed" }, { state: "rejected" }],
    } as unknown as OptimizeRun;
    expect(waiting(run)).toBe(2);
    expect(undoable(run)).toBe(2);
  });

  it("words refusals without the refused text", () => {
    const text = inLanguage("de", () => refusalText({ code: "secret", kind: "private_key" }));
    expect(text).toContain("privaten Schlüssel");
    expect(inLanguage("en", () => refusalText({ code: "too_long", chars: 2100, max: 2000 }))).toBe(
      "The text has 2100 characters; 2000 are allowed.",
    );
  });

  it("saves only what changed, nothing when nothing did", () => {
    const e = entry(9, { text: "same", kind: "fact" });
    const fields = { scope: e.scope, kind: e.kind, text: " same ", pinned: false };
    expect(saveRequest(e, fields)).toBeNull();
    expect(saveRequest(e, { ...fields, pinned: true, scope: APP })).toEqual({
      action: "edit",
      id: 9,
      scope: APP,
      pinned: true,
    });
    expect(saveRequest(null, fields)).toEqual({ action: "add", ...fields });
  });
});

describe("memory in the browser demo (#2075)", () => {
  const call = (request: unknown) =>
    memoryHandlers["memory"]?.({ request }) as {
      view: { entries: MemoryEntry[]; runs: OptimizeRun[]; requested: boolean };
      refused: { code: string } | null;
      history: { version: number; text: string }[] | null;
    };

  it("shows every status and a run with something waiting", () => {
    resetDemoMemory();
    const { view } = call({ action: "list" });
    expect(new Set(view.entries.map((e) => e.status))).toEqual(
      new Set(["active", "proposed", "disputed", "archived"]),
    );
    expect(view.runs[0] === undefined ? 0 : waiting(view.runs[0])).toBeGreaterThan(0);
  });

  it("edits, keeps the history and reverts as a new version", () => {
    resetDemoMemory();
    call({ action: "edit", id: 3, text: "shorter" });
    const reply = call({ action: "revert", id: 3, version: 1 });
    expect(reply.history?.map((v) => v.version)).toEqual([3, 2, 1]);
    expect(reply.view.entries.find((e) => e.id === 3)?.text).not.toBe("shorter");
    expect(
      call({ action: "add", scope: { type: "global" }, kind: "fact", text: " ", pinned: false })
        .refused?.code,
    ).toBe("empty");
  });

  it("applies a waiting change and undoes it", () => {
    resetDemoMemory();
    const before = call({ action: "list" }).view.entries.find((e) => e.id === 1)?.text;
    let reply = call({ action: "approve", run: 1, change: 2 });
    expect(reply.view.entries.find((e) => e.id === 1)?.text).not.toBe(before);
    reply = call({ action: "undo", run: 1, change: 2 });
    expect(reply.view.entries.find((e) => e.id === 1)?.text).toBe(before);
    expect(call({ action: "optimize" }).view.requested).toBe(true);
  });

  it("deletes a waiting change's entry with Undo, and sets it aside for a note", () => {
    resetDemoMemory();
    let reply = call({ action: "remove_entries", run: 1, change: 2 });
    expect(reply.refused).toBeNull();
    expect(reply.view.runs[0]?.changes[1]?.state).toBe("removed");
    expect(reply.view.entries.find((e) => e.id === 1)?.status).toBe("archived");
    reply = call({ action: "undo", run: 1, change: 2 });
    expect(reply.view.runs[0]?.changes[1]?.state).toBe("pending");
    expect(reply.view.entries.find((e) => e.id === 1)?.status).toBe("active");

    reply = call({ action: "review", ids: [1], text: "  The keychain moved.  " });
    expect(reply.view.entries.find((e) => e.id === 1)?.review).toBe("The keychain moved.");
    expect(reply.view.runs[0]?.changes[1]?.state).toBe("revisit");
    expect(reply.view.runs[0]?.changes[1]?.review).toBe("The keychain moved.");
    expect(call({ action: "review", ids: [1], text: "x".repeat(501) }).refused?.code).toBe(
      "note_too_long",
    );
    reply = call({ action: "review", ids: [1], text: "" });
    expect(reply.view.entries.find((e) => e.id === 1)?.review).toBeNull();
  });

  it("applies a rule cut and undoes it", () => {
    resetDemoMemory();
    const cut = (request: MemoryRequest) => call(request).view.runs[0]?.cuts[0]?.state;
    expect(cut({ action: "approve", run: 1, cut: 1 })).toBe("applied");
    expect(call({ action: "approve", run: 1, cut: 1 }).refused?.code).toBe("cut_state");
    expect(cut({ action: "undo", run: 1, cut: 1 })).toBe("undone");
    expect(cut({ action: "reject", run: 1, cut: 1 })).toBe("rejected");
  });
});

describe("answering the optimisation", () => {
  it("words the refusals of notes and rule cuts", () => {
    inLanguage("en", () => {
      expect(refusalText({ code: "note_too_long", chars: 612, max: 500 })).toBe(
        "The note has 612 characters; 500 are allowed.",
      );
      expect(refusalText({ code: "not_in_use", id: 4 })).toContain("Entry #4 is not in use");
      expect(refusalText({ code: "cut_stale", index: 1 })).toContain("changed this rule");
      expect(refusalText({ code: "cut_state", index: 1, state: "applied" })).toBe(
        refusalText({ code: "change_state", index: 1, state: "applied" }),
      );
    });
  });

  it("lets a person delete or comment only what still waits for an answer", () => {
    const change = (state: OptimizeChange["state"], action: OptimizeChange["action"] = "shorten") =>
      ({ state, action }) as OptimizeChange;
    expect(removable(change("pending"))).toBe(true);
    expect(removable(change("revisit"))).toBe(true);
    expect(removable(change("reported", "keep"))).toBe(true);
    expect(removable(change("reported", "conflict"))).toBe(false);
    for (const state of ["applied", "rejected", "undone", "stale", "removed"] as const) {
      expect(removable(change(state)), state).toBe(false);
    }
  });
});
