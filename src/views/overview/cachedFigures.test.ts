import { describe, expect, it } from "vitest";
import type { ActivityReport, QueueWaitReport } from "../../core/api";
import {
  activityKey,
  isKeptActivity,
  isKeptQueueWaits,
  keptActivity,
  queueWaitKey,
} from "./cachedFigures";

const day = { closedIssues: 1, mergedPulls: 2, answered: 0, leftWaiting: 1 };
const report: ActivityReport = {
  days: [day, day],
  answered: 3,
  medianAnswerSecs: null,
  progress: { repos: 2, ready: 1, pending: 1, failed: ["acme/secret-repo"] },
};

describe("start page figures in the page cache (#1659)", () => {
  it("keeps the counts, not the read's progress", () => {
    const kept = keptActivity(report);
    expect(kept).toEqual({
      days: [day, day],
      answered: 3,
      medianAnswerSecs: null,
      medianLeadWeekSecs: null,
    });
    expect(JSON.stringify(kept)).not.toContain("secret-repo");
    expect(isKeptActivity(2)(kept)).toBe(true);
  });

  it("keeps the lead times and still reads figures kept without them (#1811)", () => {
    const lead = { ...day, medianLeadSecs: 3_600 };
    const kept = keptActivity({ ...report, days: [lead, day], medianLeadWeekSecs: 7_200 });
    expect(kept.days[0]).toEqual(lead);
    expect(kept.days[1]).not.toHaveProperty("medianLeadSecs");
    expect(kept.medianLeadWeekSecs).toBe(7_200);
    expect(isKeptActivity(2)(kept)).toBe(true);
    expect(isKeptActivity(2)({ days: [day, day], answered: 3, medianAnswerSecs: null })).toBe(true);
    expect(isKeptActivity(2)({ ...kept, medianLeadWeekSecs: "1" })).toBe(false);
  });

  it("keeps each day's answer spans for a week's answer time (#1388)", () => {
    const answers = { ...day, answered: 2, answerSecs: [600, 3_600] };
    const kept = keptActivity({ ...report, days: [answers, day] });
    expect(kept.days[0]).toEqual(answers);
    expect(kept.days[1]).not.toHaveProperty("answerSecs");
    expect(isKeptActivity(2)(kept)).toBe(true);
    expect(isKeptActivity(2)({ ...kept, days: [{ ...answers, answerSecs: ["1"] }, day] })).toBe(
      false,
    );
  });

  it("accepts only figures of the days asked", () => {
    const kept = keptActivity(report);
    expect(isKeptActivity(3)(kept)).toBe(false);
    expect(isKeptActivity(2)({ ...kept, days: [day, { ...day, answered: "1" }] })).toBe(false);
    expect(isKeptActivity(2)(null)).toBe(false);
  });

  it("keys activity by scope and days, queue waits by week starts", () => {
    const a = [new Date(2026, 10, 1), new Date(2026, 10, 2)];
    const b = [new Date(2026, 10, 2), new Date(2026, 10, 3)];
    expect(activityKey("x", a)).not.toBe(activityKey("x", b));
    expect(activityKey("x", a)).not.toBe(activityKey("y", a));
    expect(queueWaitKey(a)).not.toBe(queueWaitKey(b));
  });

  it("keeps only a running dispatcher's queue waits", () => {
    const week = {
      start: "2026-11-16T00:00:00Z",
      covered: true,
      runs: 2,
      medianSecs: 30,
      longestSecs: null,
    };
    const running: QueueWaitReport = { state: "running", waits: { weeks: [week, week] } };
    expect(isKeptQueueWaits(2)(running)).toBe(true);
    expect(isKeptQueueWaits(2)({ state: "offline", waits: null })).toBe(false);
    expect(isKeptQueueWaits(2)({ state: "running", waits: { weeks: [week] } })).toBe(false);
  });
});
