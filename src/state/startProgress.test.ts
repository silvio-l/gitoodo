import { describe, expect, it } from "vitest";
import type { StartStep, StartStepId, StartStepState } from "./startDialog";
import {
  keepDurations,
  lastDurations,
  noteDurations,
  overall,
  stepFraction,
  TYPICAL_MS,
} from "./startProgress";

const step = (
  id: StartStepId,
  state: StartStepState,
  count?: { done: number; total: number },
): StartStep => ({
  id,
  state,
  detail: count === undefined ? null : { kind: "count", ...count },
  slow: false,
});

const none = new Set<StartStepId>();
const noTime = new Map<StartStepId, number | null>();

function memory(): Storage {
  const data = new Map<string, string>();
  return {
    get length() {
      return data.size;
    },
    clear: () => {
      data.clear();
    },
    getItem: (key) => data.get(key) ?? null,
    key: () => null,
    removeItem: (key) => {
      data.delete(key);
    },
    setItem: (key, value) => {
      data.set(key, value);
    },
  };
}

describe("overall start progress", () => {
  it("counts a step's share only where a count says so", () => {
    expect(stepFraction(step("review", "running", { done: 12, total: 48 }), none)).toBe(0.25);
    expect(stepFraction(step("services", "running"), none)).toBe(0);
    expect(stepFraction(step("services", "waiting"), none)).toBe(0);
    expect(stepFraction(step("machines", "warn"), none)).toBe(1);
    expect(stepFraction(step("plan", "error"), new Set<StartStepId>(["plan"]))).toBe(1);
  });

  it("weighs the steps by what they took at the last start", () => {
    const steps = [step("accounts", "done"), step("review", "running")];
    const last = { accounts: 1_000, review: 3_000 };
    expect(overall(steps, none, noTime, last).fraction).toBe(0.25);
    // Without an earlier start the typical shares weigh.
    const typical = TYPICAL_MS.accounts / (TYPICAL_MS.accounts + TYPICAL_MS.review);
    expect(overall(steps, none, noTime, null).fraction).toBeCloseTo(typical);
  });

  it("takes the time left from this start's rate once a count runs long enough", () => {
    const steps = [step("accounts", "done"), step("review", "running", { done: 10, total: 40 })];
    const elapsed = new Map<StartStepId, number | null>([["review", 5_000]]);
    expect(overall(steps, none, elapsed, null).etaMs).toBe(15_000);
    // Too early to tell a rate, no earlier start: no time is shown.
    const early = new Map<StartStepId, number | null>([["review", 1_000]]);
    expect(overall(steps, none, early, null).etaMs).toBeNull();
  });

  it("falls back to the last start's durations before the first counts", () => {
    const steps = [step("services", "running"), step("review", "waiting")];
    const elapsed = new Map<StartStepId, number | null>([["services", 1_000]]);
    const last = { services: 4_000, review: 20_000 };
    expect(overall(steps, none, elapsed, last).etaMs).toBe(23_000);
    // A step past its last duration keeps a little time instead of sitting at zero.
    const late = new Map<StartStepId, number | null>([["services", 9_000]]);
    expect(overall(steps, none, late, last).etaMs).toBe(20_400);
  });

  it("lets the worker machines run beside the rest", () => {
    const steps = [step("review", "waiting"), step("machines", "waiting")];
    expect(overall(steps, none, noTime, { review: 10_000, machines: 6_000 }).etaMs).toBe(10_000);
    expect(overall(steps, none, noTime, { review: 2_000, machines: 6_000 }).etaMs).toBe(6_000);
  });
});

describe("step durations", () => {
  it("notes a step that ended since the last render", () => {
    const since = new Map<StartStepId, number>([
      ["repos", 1_000],
      ["review", 2_000],
    ]);
    const steps = [step("repos", "done"), step("review", "running")];
    const noted = noteDurations({}, since, steps, 9_000);
    expect(noted).toEqual({ repos: 8_000 });
    expect(noteDurations(noted, since, steps, 12_000)).toBe(noted);
  });

  it("keeps them for the next start, merged with the earlier ones", () => {
    const store = memory();
    expect(lastDurations(store)).toBeNull();
    keepDurations(store, { repos: 8_000, review: 30_000 });
    keepDurations(store, { review: 20_000 });
    expect(lastDurations(store)).toEqual({ repos: 8_000, review: 20_000 });
    store.setItem("gitoodo.startDurations", "{not json");
    expect(lastDurations(store)).toBeNull();
    expect(lastDurations(null)).toBeNull();
  });
});
