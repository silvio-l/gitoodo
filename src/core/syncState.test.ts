import { beforeEach, describe, expect, it, vi } from "vitest";
import { getSyncState } from "./api";
import type { SyncState, SyncStatus } from "./types";

const invoke = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke }));

const never: SyncStatus = {
  account: "a",
  running: false,
  neverSynced: true,
  lastSuccessAt: null,
  lastError: null,
};

describe("getSyncState", () => {
  beforeEach(() => {
    invoke.mockReset();
  });

  it("calls the get_sync_state command and returns its payload", async () => {
    const state: SyncState = { accounts: [never], overall: { ...never, account: "" } };
    invoke.mockResolvedValue(state);
    await expect(getSyncState()).resolves.toEqual(state);
    expect(invoke).toHaveBeenCalledWith("get_sync_state");
  });
});
