import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { createCalmFlag } from "./calm";

describe("createCalmFlag", () => {
  let changes: boolean[];
  const make = () => createCalmFlag((v) => changes.push(v), 300, 600);

  beforeEach(() => {
    vi.useFakeTimers();
    changes = [];
  });

  afterEach(() => {
    vi.useRealTimers();
  });

  it("never shows a busy phase shorter than the delay", () => {
    const flag = make();
    flag.set(true);
    vi.advanceTimersByTime(299);
    flag.set(false);
    vi.advanceTimersByTime(2000);
    expect(changes).toEqual([]);
  });

  it("shows after the delay and keeps the minimum time", () => {
    const flag = make();
    flag.set(true);
    vi.advanceTimersByTime(300);
    expect(changes).toEqual([true]);
    vi.advanceTimersByTime(100);
    flag.set(false);
    vi.advanceTimersByTime(499);
    expect(changes).toEqual([true]);
    vi.advanceTimersByTime(1);
    expect(changes).toEqual([true, false]);
  });

  it("hides at once when busy outlasted the minimum time", () => {
    const flag = make();
    flag.set(true);
    vi.advanceTimersByTime(1300);
    flag.set(false);
    expect(changes).toEqual([true, false]);
  });

  it("stays visible when busy resumes during the minimum time", () => {
    const flag = make();
    flag.set(true);
    vi.advanceTimersByTime(300);
    flag.set(false);
    vi.advanceTimersByTime(200);
    flag.set(true);
    vi.advanceTimersByTime(2000);
    expect(changes).toEqual([true]);
  });

  it("does not restart the delay on repeated busy reports", () => {
    const flag = make();
    flag.set(true);
    vi.advanceTimersByTime(200);
    flag.set(true);
    vi.advanceTimersByTime(100);
    expect(changes).toEqual([true]);
  });

  it("fires nothing after dispose", () => {
    const flag = make();
    flag.set(true);
    flag.dispose();
    vi.advanceTimersByTime(2000);
    expect(changes).toEqual([]);
  });
});
