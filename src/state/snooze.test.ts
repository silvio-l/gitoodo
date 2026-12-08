import { describe, expect, it } from "vitest";
import { snoozeUntil } from "./snooze";

describe("snoozeUntil", () => {
  const now = new Date(2026, 10, 13, 22, 30, 15);

  it("adds one hour", () => {
    expect(snoozeUntil("hour", now)).toBe(Math.floor(now.getTime() / 1000) + 3600);
  });

  it("wakes at 09:00 local the next day, also late in the evening", () => {
    const until = new Date(snoozeUntil("tomorrow", now) * 1000);
    expect([until.getFullYear(), until.getMonth(), until.getDate()]).toEqual([2026, 10, 14]);
    expect([until.getHours(), until.getMinutes(), until.getSeconds()]).toEqual([9, 0, 0]);
  });

  it("wakes at 09:00 the next day also after midnight", () => {
    const until = new Date(snoozeUntil("tomorrow", new Date(2026, 10, 13, 0, 5)) * 1000);
    expect([until.getDate(), until.getHours()]).toEqual([14, 9]);
  });

  it("adds one week", () => {
    expect(snoozeUntil("week", now)).toBe(Math.floor(now.getTime() / 1000) + 7 * 86_400);
  });
});
