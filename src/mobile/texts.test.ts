import { describe, expect, it } from "vitest";

import { mobile, mobileAr, mobileEs, mobileHi, mobileZhHans } from "../i18n/mobile";
import { formatSpan } from "./texts";

const now = new Date("2026-11-24T10:00:00Z");
const ago = (ms: number) => new Date(now.getTime() - ms);

describe("formatSpan", () => {
  it("says minutes, hours and days, at least one minute", () => {
    expect(formatSpan(ago(10_000), now)).toMatch(/1/);
    expect(formatSpan(ago(3 * 60_000), now)).toMatch(/3/);
    expect(formatSpan(ago(5 * 3_600_000), now)).toMatch(/5/);
    expect(formatSpan(ago(3 * 86_400_000), now)).toMatch(/3/);
  });

  it("leaves old waits and future dates to the date", () => {
    expect(formatSpan(ago(14 * 86_400_000), now)).toBeNull();
    expect(formatSpan(ago(-5 * 60_000), now)).toBeNull();
    expect(formatSpan(new Date("not a date"), now)).toBeNull();
  });
});

describe("olderFailed", () => {
  it("is a whole sentence without placeholders in every language (#2223)", () => {
    for (const table of [mobile.de, mobile.en, mobileZhHans, mobileHi, mobileEs, mobileAr]) {
      expect(table.olderFailed).not.toMatch(/[{}]/);
      expect(table.olderFailed.length).toBeGreaterThan(10);
    }
  });
});
