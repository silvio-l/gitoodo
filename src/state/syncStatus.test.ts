import { describe, expect, it } from "vitest";
import type { SyncStatus } from "../core/types";
import { applyInitialStatus, applyStatusEvent, showFirstSyncSkeleton } from "./syncStatus";

const status = (account: string, patch: Partial<SyncStatus> = {}): SyncStatus => ({
  account,
  running: false,
  neverSynced: false,
  lastSuccessAt: null,
  lastError: null,
  ...patch,
});

describe("sync status merge", () => {
  it("takes the initial answer when no event came first", () => {
    const view = applyInitialStatus(
      { statuses: [], overall: null },
      { accounts: [status("a")], overall: status("", { neverSynced: true }) },
    );
    expect(view.statuses.map((s) => s.account)).toEqual(["a"]);
    expect(view.overall?.neverSynced).toBe(true);
  });

  it("keeps newer event data over a late initial answer", () => {
    const afterEvent = applyStatusEvent(
      { statuses: [], overall: null },
      { account: status("a", { running: true }), overall: status("", { running: true }) },
    );
    const view = applyInitialStatus(afterEvent, {
      accounts: [status("a"), status("b")],
      overall: status(""),
    });
    expect(view.statuses.find((s) => s.account === "a")?.running).toBe(true);
    expect(view.statuses.map((s) => s.account)).toEqual(["a", "b"]);
    expect(view.overall?.running).toBe(true);
  });

  it("replaces the account and the aggregate on an event", () => {
    const view = applyStatusEvent(
      { statuses: [status("a", { running: true })], overall: status("", { running: true }) },
      { account: status("a", { lastError: "x" }), overall: status("", { lastError: "x" }) },
    );
    expect(view.statuses).toHaveLength(1);
    expect(view.statuses[0]?.lastError).toBe("x");
    expect(view.overall?.running).toBe(false);
  });
});

describe("showFirstSyncSkeleton", () => {
  const base = {
    loaded: true,
    hasAccounts: true,
    hasData: false,
    neverSynced: null,
    anySnapshotSynced: false,
  } as const;

  it("shows while nothing is loaded", () => {
    expect(showFirstSyncSkeleton({ ...base, loaded: false, hasAccounts: false })).toBe(true);
  });

  it("never shows without accounts or with data", () => {
    expect(showFirstSyncSkeleton({ ...base, hasAccounts: false, neverSynced: true })).toBe(false);
    expect(showFirstSyncSkeleton({ ...base, hasData: true, neverSynced: true })).toBe(false);
  });

  it("follows neverSynced from the core when known", () => {
    expect(showFirstSyncSkeleton({ ...base, neverSynced: true, anySnapshotSynced: true })).toBe(
      true,
    );
    // A failed first sync ends the skeleton: the error bar and the empty state take over.
    expect(showFirstSyncSkeleton({ ...base, neverSynced: false })).toBe(false);
  });

  it("falls back to synced snapshots without a status answer", () => {
    expect(showFirstSyncSkeleton(base)).toBe(true);
    expect(showFirstSyncSkeleton({ ...base, anySnapshotSynced: true })).toBe(false);
  });

  it("stays while an account has not answered since the start, never 'empty' (#940)", () => {
    const one = { ...base, neverSynced: false, anySnapshotSynced: true } as const;
    expect(showFirstSyncSkeleton({ ...one, complete: false })).toBe(true);
    expect(showFirstSyncSkeleton({ ...one, complete: true })).toBe(false);
    // Data that arrived shows at once, complete or not.
    expect(showFirstSyncSkeleton({ ...one, complete: false, hasData: true })).toBe(false);
  });
});
