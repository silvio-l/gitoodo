import { describe, expect, it } from "vitest";
import type { DispatcherStatus, HygieneStatus, Leftover } from "../../core/types";
import {
  diskLow,
  groupLeftovers,
  leftoverFate,
  leftoverHolds,
  leftoverHost,
  leftoverKey,
  leftoverTitle,
} from "./hygiene";

const leftover = (over: Partial<Leftover> = {}): Leftover => ({
  id: "/w/app/7",
  host: "local",
  checkout: "/c/app",
  reason: "unsaved",
  commits: 2,
  dirty: true,
  since: 1_800_000_000,
  can_backup: true,
  ...over,
});

const status = (over: Partial<HygieneStatus> = {}): HygieneStatus => ({
  checked_at: 1_800_000_000,
  removed: 0,
  remote_deleted: 0,
  leftovers: [],
  disk: null,
  errors: [],
  ...over,
});

describe("hygiene (#771)", () => {
  it("says what a leftover holds", () => {
    expect(leftoverHolds(leftover())).toEqual({ kind: "work", commits: 2, dirty: true });
    expect(leftoverHolds(leftover({ reason: "orphan", commits: 0, dirty: false }))).toEqual({
      kind: "orphan",
      files: null,
    });
    // An orphan says how many of its files are saved nowhere.
    expect(leftoverHolds(leftover({ reason: "orphan", unsaved_files: 3 }))).toEqual({
      kind: "orphan",
      files: 3,
    });
  });

  it("names an orphan folder by its repository and issue, not by its number alone", () => {
    const orphan = { reason: "orphan" as const, checkout: "/w/whispaste/1788" };
    expect(leftoverTitle(leftover({ ...orphan, path: "/w/whispaste/1788" }))).toBe(
      "whispaste #1788",
    );
    expect(leftoverTitle(leftover({ ...orphan, repo: "whispaste", number: 1788 }))).toBe(
      "whispaste #1788",
    );
  });

  it("names a leftover by issue, repo, branch or folder", () => {
    expect(leftoverTitle(leftover({ repo: "o/app", number: 7 }))).toBe("o/app #7");
    expect(leftoverTitle(leftover({ issue: "acc-1/o/app#7", number: 7 }))).toBe("o/app #7");
    expect(leftoverTitle(leftover({ repo: "o/app" }))).toBe("o/app");
    expect(leftoverTitle(leftover({ branch: "gitoodo/7-fix" }))).toBe("gitoodo/7-fix");
    expect(leftoverTitle(leftover({ path: "/w/app/7/" }))).toBe("app #7");
    expect(leftoverTitle(leftover())).toBe("app");
  });

  it("a leftover is saved by itself an hour after it showed up, or says why it cannot be", () => {
    expect(leftoverFate(leftover())).toEqual({
      kind: "backup",
      at: (1_800_000_000 + 3600) * 1000,
    });
    // An orphan in a git folder is saved like an ended worker's worktree.
    expect(leftoverFate(leftover({ reason: "orphan", unsaved_files: 3 })).kind).toBe("backup");
    expect(
      leftoverFate(leftover({ reason: "orphan", can_backup: false, blocked: "not_git" })),
    ).toEqual({ kind: "blocked", why: "not_git" });
    // A failed try stays saveable by hand, but says that it failed.
    expect(leftoverFate(leftover({ blocked: "failed" }))).toEqual({
      kind: "blocked",
      why: "failed",
    });
    // An older dispatcher gave no reason.
    expect(leftoverFate(leftover({ can_backup: false }))).toEqual({ kind: "reported" });
  });

  it("shows the host only for satellites and keys by host and id", () => {
    expect(leftoverHost(leftover())).toBeNull();
    expect(leftoverHost(leftover({ host: "win" }))).toBe("win");
    expect(leftoverKey(leftover({ host: "win" }))).not.toBe(leftoverKey(leftover()));
  });

  it("the dispatcher's live answer on the disk wins over the last round's reading", () => {
    const low = status({
      disk: { free_bytes: 1, total_bytes: 100, min_free_bytes: 10, low: true },
    });
    const live = (disk_low?: boolean) =>
      ({ queued: 0, ...(disk_low === undefined ? {} : { disk_low }) }) as DispatcherStatus;
    expect(diskLow(low, null)).toBe(true);
    expect(diskLow(low, live())).toBe(true);
    expect(diskLow(low, live(false))).toBe(false);
    expect(diskLow(status(), live(true))).toBe(true);
    expect(diskLow(null, null)).toBe(false);
  });
});

describe("leftovers on the status page (#1812)", () => {
  it("gives a card only to what needs a decision and sums up what is saved by itself", () => {
    const soon = leftover({ id: "/w/app/1", since: 1_800_000_000 });
    const later = leftover({ id: "/w/app/2", since: 1_800_000_600 });
    const blocked = leftover({ id: "/w/app/3", can_backup: false, blocked: "not_git" });
    const failed = leftover({ id: "/w/app/4", blocked: "failed" });
    // An older dispatcher saves nothing by itself: the user decides.
    const reported = leftover({ id: "/w/app/5", can_backup: false });
    const groups = groupLeftovers([soon, blocked, later, failed, reported]);
    expect(groups.decide.map((l) => l.id)).toEqual(["/w/app/3", "/w/app/4", "/w/app/5"]);
    expect(groups.auto.map((l) => l.id)).toEqual(["/w/app/1", "/w/app/2"]);
    // The line names when the last of them is saved.
    expect(groups.autoBy).toBe((1_800_000_600 + 3600) * 1000);
  });

  it("has no time when nothing is saved by itself", () => {
    const groups = groupLeftovers([leftover({ can_backup: false, blocked: "no_branch" })]);
    expect(groups.auto).toEqual([]);
    expect(groups.autoBy).toBeNull();
    expect(groupLeftovers([])).toEqual({ decide: [], auto: [], autoBy: null });
  });
});
