import { describe, expect, it } from "vitest";
import type { HourCounts, ServiceHistory } from "../../core/api";
import {
  dayTotals,
  EMPTY_LOG,
  hasRecords,
  HOURS,
  markShare,
  parseLog,
  partMarks,
  recordHealth,
  systemShare,
} from "./history";
import type { ComponentHealth, Health } from "./model";

const HOUR = 3_600_000;
/** On a full hour, so the hours below are easy to count. */
const NOW = 493_000 * HOUR + 30 * 60_000;

function health(states: Partial<Record<ComponentHealth["id"], ComponentHealth["state"]>>): Health {
  const components = Object.entries(states).map(([id, state]): ComponentHealth => ({
    id: id as ComponentHealth["id"],
    state,
    lastActivity: null,
    version: null,
    lastError: null,
  }));
  return {
    components,
    failing: components
      .filter((c) => c.state === "error" || c.state === "needs_you")
      .map((c) => c.id),
  };
}

const counts = (over: Partial<HourCounts> = {}): HourCounts => ({
  polls: 0,
  starts: 0,
  delivered: 0,
  refused: 0,
  errors: 0,
  restarts: 0,
  ...over,
});

function history(dispatcher: Record<number, Partial<HourCounts>>): ServiceHistory {
  const hours = (byAgo: Record<number, Partial<HourCounts>>) =>
    Array.from({ length: HOURS }, (_, index) => counts(byAgo[HOURS - 1 - index]));
  return {
    first_hour: Math.floor(NOW / 1000 / 3600) - (HOURS - 1),
    classifier: { since: null, hours: hours({}) },
    dispatcher: { since: NOW / 1000 - 20 * 3600, hours: hours(dispatcher) },
  };
}

describe("status history", () => {
  it("keeps one sample a minute per part and marks the worst state of each hour", () => {
    let log = recordHealth(EMPTY_LOG, health({ dispatcher: "running" }), NOW - 2 * HOUR);
    // A second read within the minute adds nothing.
    expect(recordHealth(log, health({ dispatcher: "error" }), NOW - 2 * HOUR + 10_000)).toBe(log);
    log = recordHealth(log, health({ dispatcher: "error" }), NOW - 2 * HOUR + 60_000);
    log = recordHealth(log, health({ dispatcher: "idle" }), NOW);
    const marks = partMarks(log, null, "dispatcher", NOW);
    expect(marks).toHaveLength(HOURS);
    expect(marks.at(-1)).toBe("ok");
    expect(marks.at(-3)).toBe("error");
    expect(marks.at(-2)).toBe("none");
    expect(markShare(marks)).toEqual({ seen: 2, ok: 1 });
    // The whole: an hour in which anything failed is not trouble-free.
    expect(partMarks(log, null, "all", NOW).at(-3)).toBe("error");
    // A part that only waits for you marks the whole as waiting, not as failed.
    const waiting = recordHealth(EMPTY_LOG, health({ workers: "needs_you" }), NOW);
    expect(partMarks(waiting, null, "all", NOW).at(-1)).toBe("needs");
  });

  it("forgets hours older than a day", () => {
    const old = recordHealth(EMPTY_LOG, health({ keychain: "running" }), NOW - 30 * HOUR);
    const log = recordHealth(old, health({ keychain: "running" }), NOW);
    expect(Object.keys(log.parts.keychain ?? {})).toEqual([String(Math.floor(NOW / HOUR))]);
  });

  it("fills unseen hours from the services' records and marks their errors", () => {
    const records = history({ 5: { starts: 3 }, 4: { errors: 1 }, 3: { polls: 0 } });
    const marks = partMarks(EMPTY_LOG, records, "dispatcher", NOW);
    expect(marks.at(-6)).toBe("ok");
    expect(marks.at(-5)).toBe("error");
    expect(marks.at(-4)).toBe("none");
    // The workers' line counts only starts; an error is the dispatcher's.
    const workers = partMarks(EMPTY_LOG, records, "workers", NOW);
    expect(workers.at(-6)).toBe("ok");
    expect(workers.at(-5)).toBe("none");
    // The app's own parts have no records.
    expect(markShare(partMarks(EMPTY_LOG, records, "app_sync", NOW)).seen).toBe(0);
  });

  it("sums the day and knows whether any service wrote a record", () => {
    const records = history({ 1: { starts: 2, refused: 1 }, 0: { starts: 1, errors: 2 } });
    expect(dayTotals(records).dispatcher).toMatchObject({ starts: 3, refused: 1, errors: 2 });
    expect(hasRecords(records)).toBe(true);
    expect(hasRecords(null)).toBe(false);
  });

  it("reads a stored log back and drops what it cannot read", () => {
    const log = recordHealth(EMPTY_LOG, health({ app_sync: "running" }), NOW);
    expect(parseLog(JSON.stringify(log))).toEqual(log);
    expect(parseLog("not json")).toEqual(EMPTY_LOG);
    expect(parseLog(null)).toEqual(EMPTY_LOG);
    expect(
      parseLog(JSON.stringify({ last: 1, parts: { app_sync: { "1": [1, "x", 0, 0] } } })),
    ).toEqual({ last: 1, parts: { app_sync: {} } });
  });

  it("counts the whole's trouble-free hours over every source, a wait for you as fine", () => {
    // 17 hours of dispatcher work in its records, the current hour seen by the app with the
    // workers waiting for you.
    const busy = Object.fromEntries(Array.from({ length: 17 }, (_, ago) => [ago, { starts: 1 }]));
    const records = history(busy);
    const waiting = recordHealth(
      EMPTY_LOG,
      health({ dispatcher: "running", workers: "needs_you" }),
      NOW,
    );
    expect(systemShare(waiting, records, ["dispatcher", "workers"], NOW)).toEqual({
      seen: 17,
      ok: 17,
    });
    // A logged error in another hour is a fault for that hour.
    const failed = history({ ...busy, 20: { errors: 1 } });
    expect(systemShare(waiting, failed, ["dispatcher", "workers"], NOW)).toEqual({
      seen: 18,
      ok: 17,
    });
    // And an error the app saw now spoils the current hour too.
    const broken = recordHealth(EMPTY_LOG, health({ dispatcher: "error" }), NOW);
    expect(systemShare(broken, records, ["dispatcher"], NOW)).toEqual({ seen: 17, ok: 16 });
  });
});
