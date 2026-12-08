import { describe, expect, it } from "vitest";
import {
  changeState,
  clock,
  lastSyncAt,
  nextSyncIn,
  PENDING_AT_MOST_MS,
  PUSH_ROUND_MS,
  roughSeconds,
} from "./nextSync";

const T0 = Date.parse("2026-11-20T10:00:00Z");
const iso = (ms: number) => new Date(ms).toISOString();

describe("next sync", () => {
  it("counts down to the next poll between polls and says nothing while one runs", () => {
    const between = { polled_at: iso(T0), next_at: iso(T0 + 60_000), last_took_ms: 20_000 };
    expect(nextSyncIn(between, T0 + 18_000)).toBe(42_000);
    expect(nextSyncIn({ ...between, next_at: null, running_since: iso(T0) }, T0)).toBeNull();
    expect(nextSyncIn(null, T0)).toBeNull();
    expect(nextSyncIn(between, T0 + 90_000)).toBe(0);
  });

  it("formats the countdown as minutes and seconds", () => {
    expect(clock(42_000)).toBe("0:42");
    expect(clock(41_200)).toBe("0:42");
    expect(clock(725_000)).toBe("12:05");
  });

  it("rounds the time to effect calmly", () => {
    expect(roughSeconds(3_000)).toBe(5);
    expect(roughSeconds(33_000)).toBe(40);
    expect(roughSeconds(150_000)).toBe(180);
  });
});

describe("a change of the user", () => {
  const change = T0 + 1_000;

  it("is not pending without a change or without a classifier", () => {
    expect(changeState({ polled_at: iso(T0) }, null, T0)).toEqual({ kind: "none" });
    expect(changeState(null, change, T0)).toEqual({ kind: "none" });
  });

  it("between polls takes effect after one poll and one push round", () => {
    // The core asked for a poll; the clock still shows the wait before it.
    const times = { polled_at: iso(T0 - 5_000), next_at: iso(T0 + 50_000), last_took_ms: 30_000 };
    expect(changeState(times, change, change)).toEqual({
      kind: "pending",
      inMs: 30_000 + 50_000 - 1_000 + PUSH_ROUND_MS,
    });
    const asked = { ...times, next_at: iso(change) };
    expect(changeState(asked, change, change)).toEqual({
      kind: "pending",
      inMs: 30_000 + PUSH_ROUND_MS,
    });
  });

  it("waits for a poll that started after it", () => {
    const after = {
      running_since: iso(change + 200),
      polled_at: iso(T0 - 5_000),
      last_took_ms: 30_000,
    };
    expect(changeState(after, change, change + 10_000)).toEqual({
      kind: "pending",
      inMs: 20_200 + PUSH_ROUND_MS,
    });
    // A poll that started before the change does not carry it: the next one does.
    const before = { ...after, running_since: iso(T0 - 10_000) };
    expect(changeState(before, change, change)).toEqual({
      kind: "pending",
      inMs: 49_000 + PUSH_ROUND_MS,
    });
  });

  it("is through one push round after the poll that carries it", () => {
    const done = { polled_at: iso(change + 31_000), last_took_ms: 30_000 };
    expect(changeState(done, change, change + 32_000)).toEqual({ kind: "pending", inMs: 4_000 });
    expect(changeState(done, change, change + 31_000 + PUSH_ROUND_MS)).toEqual({ kind: "none" });
    // A poll that ended after the change but started before it does not count.
    const early = { polled_at: iso(change + 10_000), last_took_ms: 30_000 };
    expect(changeState(early, change, change + 60_000).kind).toBe("pending");
  });

  it("never counts below one push round while the poll runs longer than the last", () => {
    const slow = {
      running_since: iso(change + 100),
      polled_at: iso(T0 - 5_000),
      last_took_ms: 10_000,
    };
    expect(changeState(slow, change, change + 60_000)).toEqual({
      kind: "pending",
      inMs: PUSH_ROUND_MS,
    });
  });

  it("without a known poll length takes effect soon, and gives up after a while", () => {
    const first = { running_since: iso(change + 100) };
    expect(changeState(first, change, change)).toEqual({ kind: "pending", inMs: null });
    expect(changeState(first, change, change + PENDING_AT_MOST_MS + 1)).toEqual({ kind: "none" });
  });
});

describe("lastSyncAt", () => {
  it("takes the newer of the app's sync and the classifier's last poll", () => {
    const app = Date.parse("2026-11-20T10:00:00Z");
    expect(lastSyncAt(app, null)).toBe(app);
    expect(lastSyncAt(app, { polled_at: "2026-11-20T10:05:00Z" })).toBe(
      Date.parse("2026-11-20T10:05:00Z"),
    );
    expect(lastSyncAt(app, { polled_at: "2026-11-20T09:55:00Z" })).toBe(app);
  });
});
