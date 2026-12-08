import { afterEach, describe, expect, it } from "vitest";
import { setLanguage } from "../../i18n";
import type {
  AutoClean,
  BuildRun,
  CleanupSuggestion,
  CopyUsage,
  DiskReport,
  DiskUsage,
  StorageOverview,
  WorktreeFacts,
} from "../../core/types";
import {
  autoLine,
  partNotes,
  buildNames,
  buildPhase,
  cleaningNow,
  copyState,
  diskLayout,
  diskMarks,
  diskParts,
  hostOffers,
  keptCounts,
  liveUsage,
  offerBytes,
  otherParts,
  pickedBytes,
  preselected,
  pullFact,
  refusalKey,
  repoBuild,
  safeTrees,
  shortPath,
  shownAgents,
  treeFacts,
} from "./storage";

function present<T>(value: T | null): T {
  if (value === null) throw new Error("expected a value");
  return value;
}

const overview: StorageOverview = {
  measured_at: 100,
  agents: [
    { agent: "claude_code", runs: 2, bytes: 4_000, last: null },
    { agent: "codex", runs: 0, bytes: 0, last: { at: 90, items: 3, bytes: 500 } },
    { agent: "gemini", runs: 0, bytes: 0, last: null },
  ],
  build_output: null,
};

const usage: DiskUsage = {
  at: 100,
  total_bytes: 1_000,
  free_bytes: 100,
  worktrees: 3,
  worktree_bytes: 200,
  kept: 1,
  kept_bytes: 50,
  build_folders: 2,
  build_bytes: 300,
  agent_bytes: 0,
  own_bytes: 20,
  other_bytes: 380,
};

describe("storage page", () => {
  it("lists only agents that hold data or were cleaned", () => {
    expect(shownAgents(overview).map((a) => a.agent)).toEqual(["claude_code", "codex"]);
    expect(shownAgents({ ...overview, agents: overview.agents.slice(2) })).toEqual([]);
  });

  it("breaks the disk into parts that add up to its size, empty parts left out (#970)", () => {
    const parts = diskParts(usage);
    expect(parts.map((p) => p.id)).toEqual(["worktrees", "build", "own", "other", "free"]);
    expect(parts.reduce((sum, p) => sum + p.bytes, 0)).toBe(usage.total_bytes);
    expect(parts.find((p) => p.id === "build")?.share).toBeCloseTo(0.3);
  });

  it("survives a disk whose size is unknown", () => {
    const parts = diskParts({ ...usage, total_bytes: 0 });
    expect(parts.every((p) => p.share <= 1)).toBe(true);
  });

  const report = (free: number | null, total = 1_000): DiskReport => ({
    level: "low",
    paused: 0,
    volumes: [
      {
        roles: ["worktrees", "app_data"],
        path: "/w",
        free_bytes: free,
        total_bytes: total,
        low_bytes: 150,
        critical_bytes: 20,
        level: "low",
        free_up_bytes: 80,
      },
    ],
  });

  const run = (over: Partial<BuildRun>): BuildRun => ({
    started_at: 1_000,
    finished_at: 0,
    auto: false,
    folders: 0,
    bytes: 0,
    failed: 0,
    ...over,
  });

  it("shows the free space of the live reading the warning uses, never the older walk", () => {
    const live = liveUsage(usage, report(60));
    expect(live?.free_bytes).toBe(60);
    // The parts still add up to the disk: the difference lands in "other".
    expect(diskParts(present(live)).reduce((sum, p) => sum + p.bytes, 0)).toBe(1_000);
    expect(live?.other_bytes).toBe(420);
  });

  it("takes what a removal freed off the build output before the next walk", () => {
    // 300 bytes of build output went after the walk; the walk still counts them.
    const removed = run({ started_at: 200, finished_at: 210, bytes: 300 });
    const live = liveUsage(usage, report(400), removed);
    expect(live?.build_bytes).toBe(0);
    expect(live?.other_bytes).toBe(380);
    // A removal before the walk is in the walk already.
    expect(liveUsage(usage, report(100), { ...removed, started_at: 50 })?.build_bytes).toBe(300);
    // Known parts never exceed what the reading says is used.
    expect(liveUsage(usage, report(700))?.build_bytes).toBe(80);
    expect(diskParts(present(live)).reduce((sum, p) => sum + p.bytes, 0)).toBe(1_000);
  });

  it("keeps the walk without a reading and shows the reading before the first walk", () => {
    expect(liveUsage(usage, report(null))).toBe(usage);
    expect(liveUsage(usage, undefined)).toBe(usage);
    expect(liveUsage(null, report(100))).toMatchObject({ free_bytes: 100, other_bytes: 900 });
  });

  const runs = { running: true, cleaning: false } as const;

  it("follows a removal from the click to its result", () => {
    // Asked, the dispatcher runs and has not started yet: queued, however long it takes.
    expect(buildPhase(null, 1_000, runs)).toEqual({ kind: "waiting", why: "queued" });
    // An older result does not count as the answer to this click.
    expect(buildPhase(run({ started_at: 500, finished_at: 510 }), 1_000, runs).kind).toBe(
      "waiting",
    );
    expect(buildPhase(run({ bytes: 5 }), 1_000, runs)).toMatchObject({ kind: "running" });
    expect(buildPhase(run({ finished_at: 1_010, bytes: 9 }), 1_000, runs)).toMatchObject({
      kind: "done",
      run: { bytes: 9 },
    });
  });

  it("shows an automatic removal while it runs, but no result the user did not ask for", () => {
    expect(buildPhase(run({ auto: true }), null, runs).kind).toBe("running");
    expect(buildPhase(run({ auto: true, finished_at: 1_010 }), null, runs).kind).toBe("idle");
    // The user's click while it ran waits for the user's own run.
    expect(buildPhase(run({ auto: true, finished_at: 1_010 }), 1_005, runs).kind).toBe("waiting");
  });

  it("says why a request waits from the dispatcher's real state (#1418)", () => {
    // The low-disk pass removed the build output and now runs the rest of its cleanup: the
    // request waits behind it, the dispatcher has certainly begun.
    const ended = run({ auto: true, started_at: 990, finished_at: 1_050 });
    expect(buildPhase(ended, 1_000, { running: true, cleaning: true })).toEqual({
      kind: "waiting",
      why: "behind",
    });
    // Only a dispatcher that does not run has not begun.
    expect(buildPhase(ended, 1_000, { running: false, cleaning: false })).toEqual({
      kind: "waiting",
      why: "offline",
    });
    // Not known yet: no claim either way.
    expect(buildPhase(null, 1_000, { running: null, cleaning: false })).toEqual({
      kind: "waiting",
      why: "queued",
    });
    // A cleanup pass shows from the disk report or from the automatic cleanup.
    const report = { cleanup: { running: true } } as unknown as DiskReport;
    expect(cleaningNow(report, null)).toBe(true);
    expect(cleaningNow(undefined, { running_since: 5 })).toBe(true);
    expect(cleaningNow(undefined, { running_since: null })).toBe(false);
  });

  it("tells per working copy whether a worker uses it and what it was told", () => {
    const copy = (extra: Partial<CopyUsage>): CopyUsage => ({
      repo: "acme/shop",
      number: 7,
      build_bytes: 1,
      build_folders: 1,
      folders: ["target"],
      use: "worker",
      reminded_at: 0,
      reminder_pending: false,
      cleared_bytes: 0,
      cleared_at: 0,
      ...extra,
    });
    expect(copyState(copy({ use: "free" }))).toEqual({ kind: "free" });
    expect(copyState(copy({ use: "held", reminded_at: 5 }))).toEqual({ kind: "held" });
    expect(copyState(copy({}))).toEqual({ kind: "worker" });
    expect(copyState(copy({ reminder_pending: true }))).toEqual({ kind: "pending" });
    expect(copyState(copy({ reminded_at: 50 }))).toEqual({ kind: "reminded", at: 50 });
    // Gitoodo's own removal while the agent sat idle wins until a later reminder.
    expect(
      copyState(
        copy({ reminded_at: 50, cleared_at: 60, cleared_bytes: 9, reminder_pending: true }),
      ),
    ).toEqual({ kind: "cleared", at: 60, bytes: 9 });
    expect(copyState(copy({ reminded_at: 70, cleared_at: 60, cleared_bytes: 9 }))).toEqual({
      kind: "reminded",
      at: 70,
    });
  });

  it("names the parts of other programs, largest first, and the rest", () => {
    const breakdown = {
      at: 1,
      parts: [
        { key: "temp", bytes: 10, complete: true },
        { key: "caches", bytes: 40, complete: false },
        { key: "apps", bytes: 0, complete: true },
      ],
    } as const;
    expect(otherParts(100, breakdown)).toEqual([
      { key: "caches", bytes: 40, complete: false },
      { key: "temp", bytes: 10, complete: true },
      { key: "rest", bytes: 50, complete: true },
    ]);
    // An older survey never shows more than the reading holds.
    expect(otherParts(45, breakdown)).toEqual([
      { key: "caches", bytes: 40, complete: false },
      { key: "temp", bytes: 5, complete: true },
    ]);
    expect(otherParts(100, null)).toEqual([]);
    expect(otherParts(0, breakdown)).toEqual([]);
  });

  it("shortens home folders to a tilde", () => {
    expect(shortPath("/Users/ana/Library/Caches")).toBe("~/Library/Caches");
    expect(shortPath("/home/ana/.cache")).toBe("~/.cache");
    expect(shortPath("C:\\Users\\ana\\AppData")).toBe("~\\AppData");
    expect(shortPath(String.raw`\\?\C:\Users\ana\worktree`)).toBe(String.raw`~\worktree`);
    expect(shortPath("/opt/x")).toBe("/opt/x");
    expect(shortPath("/Users/ana")).toBe("~");
  });
});

describe("what the cleanup did per part", () => {
  it("names what stayed in a fixed order and leaves out reasons without candidates", () => {
    expect(keptCounts(undefined)).toEqual([]);
    expect(
      keptCounts({ key: "build", freed: 5, kept: { unknown: 1, recent: 3, in_use: 0 } }),
    ).toEqual([
      ["recent", 3],
      ["unknown", 1],
    ]);
  });

  it("lists the repositories' build output the confirmed removal takes (#1418)", () => {
    expect(repoBuild(null)).toEqual({ items: [], bytes: 0 });
    expect(repoBuild({})).toEqual({ items: [], bytes: 0 });
    const items = [
      { path: "/Users/a/dev/x/target", item: "B1", bytes: 100 },
      { path: "/Users/a/dev/y/node_modules", item: "B2", bytes: 50 },
    ];
    expect(repoBuild({ repo_build: items })).toEqual({ items, bytes: 150 });
  });
});

describe("decidable suggestions", () => {
  const tree = (id: string, kind: CleanupSuggestion["act"]["kind"]): CleanupSuggestion =>
    ({
      id,
      kind: "worktree",
      path: `/w/${id}`,
      bytes: 22,
      complete: true,
      act: { kind },
      tree: {
        branch: id,
        base: "origin/dev",
        state: "merged",
        dirty: false,
        unpushed: 0,
        changed: 0,
        in_use: null,
        registered: true,
        build: [`/w/${id}/target`, `/w/${id}/app/node_modules`, `C:\\w\\${id}\\target`],
        build_bytes: 19,
      },
    }) as CleanupSuggestion;

  it("offers the whole worktree or only its build output", () => {
    expect(offerBytes(tree("a", "worktree"))).toBe(22);
    expect(offerBytes(tree("b", "build_output"))).toBe(19);
    expect(buildNames(tree("b", "build_output"))).toBe("target/, node_modules/");
  });

  it("takes over only the safe worktrees", () => {
    const all = [tree("a", "worktree"), tree("b", "build_output"), tree("c", "worktree")];
    const safe = safeTrees([...all, tree("d", "reveal")]);
    expect(safe.items.map((i) => i.id)).toEqual(["a", "c"]);
    expect(safe.bytes).toBe(44);
  });

  it("picks the likely bands first and never counts the ones to keep", () => {
    const item = {
      ...tree("h", "reveal"),
      kind: "transcripts",
      history: {
        source: "claude",
        project: "/w/p",
        changed: 0,
        active: null,
        in_use: 0,
        bands: [
          { days: 90, count: 4, bytes: 400, advice: "likely" },
          { days: 30, count: 3, bytes: 30, advice: "likely" },
          { days: 7, count: 2, bytes: 7, advice: "check" },
          { days: 0, count: 1, bytes: 1, advice: "keep" },
        ],
      },
    } as CleanupSuggestion;
    const first = preselected(item);
    expect([...first]).toEqual([90, 30]);
    expect(pickedBytes(item, first)).toBe(430);
    expect(pickedBytes(item, new Set([7, 0]))).toBe(7);
  });
});

describe("a worker machine's suggestions (#1680)", () => {
  const offer = (id: string) => ({
    id,
    kind: "build_elsewhere",
    path: `C:\\Users\\me\\${id}\\target`,
    bytes: 10,
    complete: true,
  });
  const base: DiskReport = { level: "ok", volumes: [], paused: 0 };

  it("lists the machines with suggestions or removals, by name", () => {
    const listed = hostOffers({
      zeta: { ...base, suggestions: [offer("a")] },
      quiet: base,
      alpha: {
        ...base,
        suggestions: [offer("b")],
        removals: [
          { id: "b", path: "", state: "failed", bytes: 0, at: 5, reason: "in-use" },
          { id: "c", path: "C:\\Users\\me\\c\\target", state: "running", bytes: 0, at: 6 },
          { id: "d", path: "", state: "failed", bytes: 0, at: 7, reason: "gone" },
        ],
      },
    });
    expect(listed.map((h) => h.host)).toEqual(["alpha", "zeta"]);
    const alpha = listed[0];
    expect(alpha?.removals["b"]?.reason).toBe("in-use");
    // A removal of a folder no longer offered keeps its row; one without a path has none.
    expect(alpha?.ended.map((r) => r.id)).toEqual(["c"]);
    expect(hostOffers(undefined)).toEqual([]);
    expect(shortPath("C:\\Users\\me\\w1162\\target")).toBe("~\\w1162\\target");
  });

  it("names why a machine kept a folder", () => {
    expect(refusalKey("in-use")).toBe("storage.hostReasonInUse");
    expect(refusalKey("changed-recently")).toBe("storage.hostReasonChanged");
    expect(refusalKey("unknown-suggestion")).toBe("storage.hostReasonGone");
    expect(refusalKey("busy")).toBe("storage.hostReasonBusy");
    expect(refusalKey("no-build-output")).toBe("storage.hostReasonOther");
    expect(refusalKey(undefined)).toBe("storage.hostReasonOther");
  });
});

describe("a worktree's facts line (#1543)", () => {
  afterEach(() => {
    setLanguage("en");
  });

  const tree = (over: Partial<WorktreeFacts>): WorktreeFacts => ({
    branch: "gitoodo/7-x",
    base: "origin/dev",
    state: "pushed",
    dirty: false,
    unpushed: 0,
    changed: null,
    in_use: null,
    registered: true,
    build: [],
    build_bytes: 0,
    ...over,
  });

  it("names an open pull request with its number and link, not just the server", () => {
    const open = tree({
      pull: { state: "open", number: 7, url: "https://forge.test/a/b/pulls/7" },
    });
    expect(pullFact(open)).toEqual({
      text: "PR open (#7)",
      url: "https://forge.test/a/b/pulls/7",
    });
    expect(treeFacts(open, 0)).toEqual(["on the server, not merged", "no uncommitted changes"]);
    // Every language names it with its number.
    for (const lang of ["de", "zh-Hans", "hi", "es", "ar"] as const) {
      setLanguage(lang);
      expect(pullFact(open)?.text).toContain("#7");
      expect(pullFact(open)?.text).not.toBe("PR open (#7)");
    }
  });

  it("names a merged, a missing and an unknown pull request; none when not asked", () => {
    const merged = tree({
      state: "merged",
      pull: { state: "merged", number: 3, url: "https://forge.test/a/b/pulls/3", base: "dev" },
    });
    expect(pullFact(merged)).toEqual({
      text: "PR #3 merged",
      url: "https://forge.test/a/b/pulls/3",
    });
    expect(treeFacts(merged, 0)[0]).toBe("merged into dev");
    expect(pullFact(tree({ pull: { state: "none" } }))).toEqual({ text: "no PR", url: null });
    expect(pullFact(tree({ pull: { state: "unknown" } }))).toEqual({
      text: "PR state unknown",
      url: null,
    });
    expect(pullFact(tree({}))).toBeNull();
  });
});

describe("what the cleanup freed, labelled without contradiction", () => {
  const GB = 1_000_000_000;
  const auto = (extra: Partial<AutoClean>): AutoClean => ({
    running_since: null,
    total_freed: 307 * GB,
    last_run: { at: 1_000, reason: { kind: "scheduled" }, freed: 2 * GB },
    breakdown: null,
    suggestions: [],
    ...extra,
  });

  it("the line says the last 24 hours by itself, never the total since the first pass", () => {
    const now = 2_000_000;
    expect(
      autoLine(auto({ day: { auto: 9 * GB, auto_at: 1_900, confirmed: 40 * GB } }), now),
    ).toEqual({ kind: "freed", bytes: 9 * GB, at: 1_900 });
    expect(autoLine(auto({ day: { auto: 0, auto_at: 0, confirmed: 40 * GB } }), now)).toEqual({
      kind: "nothing",
    });
    expect(autoLine(auto({ running_since: 5 }), now)).toEqual({ kind: "running" });
    expect(autoLine(auto({ running_since: 5 }), now, true).kind).not.toBe("running");
    // An older service: its last pass by itself within the day, else nothing.
    expect(autoLine(auto({}), 1_000 * 1000 + 3_600_000)).toEqual({
      kind: "freed",
      bytes: 2 * GB,
      at: 1_000,
    });
    expect(autoLine(auto({}), 1_000 * 1000 + 2 * 86_400_000)).toEqual({ kind: "nothing" });
    expect(
      autoLine(
        auto({ last_run: { at: 1_000, reason: { kind: "confirmed" }, freed: 5 * GB } }),
        1_000 * 1000,
      ),
    ).toEqual({ kind: "nothing" });
    expect(autoLine(null, now)).toEqual({ kind: "nothing" });
  });

  it("the repositories' build output says what went after a confirmation and what could go", () => {
    // 213 GB freed since the first pass (versions before #1418) are not shown.
    const build = {
      key: "build" as const,
      freed: 213 * GB,
      kept: {},
      auto_day: 0,
      confirmed_day: 4 * GB,
    };
    expect(partNotes(build, 37 * GB)).toEqual([
      { kind: "confirmed", bytes: 4 * GB },
      { kind: "offer", bytes: 37 * GB },
    ]);
    const caches = {
      key: "caches" as const,
      freed: 41 * GB,
      kept: { recent: 3 },
      auto_day: 2 * GB,
    };
    expect(partNotes(caches)).toEqual([
      { kind: "auto", bytes: 2 * GB },
      { kind: "kept", reasons: [["recent", 3]] },
    ]);
    // An older service without the day's figures: only why things stay.
    expect(partNotes({ key: "temp", freed: 12 * GB, kept: {} })).toEqual([]);
    expect(partNotes(undefined)).toEqual([]);
  });
});

describe("the user's repositories and the free space on the bar (#1809)", () => {
  const survey = {
    at: 90,
    parts: [
      { key: "build", bytes: 120, complete: true },
      { key: "projects", bytes: 60, complete: true },
      { key: "caches", bytes: 100, complete: false },
      { key: "temp", bytes: 0, complete: true },
    ],
  } as const;

  it("takes the user's repositories out of the other programs", () => {
    const layout = diskLayout(usage, survey);
    expect(layout.parts.map((p) => p.id)).toEqual([
      "worktrees",
      "build",
      "own",
      "repos",
      "other",
      "free",
    ]);
    expect(layout.parts.find((p) => p.id === "repos")?.bytes).toBe(180);
    expect(layout.parts.find((p) => p.id === "other")?.bytes).toBe(200);
    // Still the whole disk, nothing counted twice.
    expect(layout.parts.reduce((sum, p) => sum + p.bytes, 0)).toBe(usage.total_bytes);
    expect(layout.repos).toEqual([
      { key: "build", bytes: 120, complete: true },
      { key: "projects", bytes: 60, complete: true },
    ]);
    expect(layout.other).toEqual([
      { key: "caches", bytes: 100, complete: false },
      { key: "rest", bytes: 100, complete: true },
    ]);
  });

  it("never lets an older survey's repositories exceed what the reading calls other", () => {
    const layout = diskLayout({ ...usage, other_bytes: 150, free_bytes: 330 }, survey);
    expect(layout.repos).toEqual([
      { key: "build", bytes: 120, complete: true },
      { key: "projects", bytes: 30, complete: true },
    ]);
    expect(layout.parts.some((p) => p.id === "other")).toBe(false);
    expect(layout.other).toEqual([]);
  });

  it("keeps everything in the other programs without a survey", () => {
    const layout = diskLayout(usage, null);
    expect(layout.parts.some((p) => p.id === "repos")).toBe(false);
    expect(layout.parts.find((p) => p.id === "other")?.bytes).toBe(380);
    expect(layout.repos).toEqual([]);
  });

  it("marks the space kept free from the end and lays a waiting build from the used end", () => {
    const marks = diskMarks(usage, {
      bytes: 0,
      used: 300,
      keep_free: 40,
      room: 60,
      held: [
        { repo: "o/big", need: 90, short: 30 },
        { repo: "o/huge", need: 200, short: 140 },
      ],
    });
    expect(marks.reserve).toBe(40);
    expect(marks.reserveAt).toBeCloseTo(0.96);
    expect(marks.need).toEqual({
      repo: "o/big",
      bytes: 90,
      short: 30,
      more: 1,
      from: 0.9,
      to: 0.99,
    });
    // The frame reaches past the line by what is missing.
    expect(((marks.need?.to ?? 0) - (marks.reserveAt ?? 0)) * usage.total_bytes).toBeCloseTo(30);
  });

  it("marks nothing without a reserve or a waiting build, and stays on the bar", () => {
    expect(diskMarks(usage, null)).toEqual({ reserve: 0, reserveAt: null, need: null });
    expect(diskMarks(usage, { bytes: 0, used: 0, keep_free: 0 })).toEqual({
      reserve: 0,
      reserveAt: null,
      need: null,
    });
    // A build larger than the disk ends at its end; a reserve larger than the disk at its start.
    const big = diskMarks(usage, {
      bytes: 0,
      used: 0,
      keep_free: 2_000,
      held: [{ repo: "o/x", need: 5_000, short: 4_900 }],
    });
    expect(big.reserveAt).toBe(0);
    expect(big.need?.to).toBe(1);
  });
});
