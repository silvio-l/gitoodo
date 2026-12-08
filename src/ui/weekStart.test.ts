import { describe, expect, it, vi } from "vitest";
import { formatWeekdayName, setLanguage, t } from "../i18n";
import {
  currentWeekStartDay,
  firstWeekday,
  setFirstWeekday,
  subscribeFirstWeekday,
  weekStartDay,
} from "./weekStart";

// Whether the engine knows the regions' week data; without it every region falls back to Monday.
const knowsRegions = firstWeekday("en-US") === 7;

describe("weekStartDay (#1679)", () => {
  it("takes a fixed choice whatever the region says", () => {
    for (const locale of ["de-DE", "en-US", "ar-EG"]) {
      expect(weekStartDay("monday", locale)).toBe(1);
      expect(weekStartDay("saturday", locale)).toBe(6);
      expect(weekStartDay("sunday", locale)).toBe(7);
    }
  });

  it("follows the system region for auto, absent and unknown values", () => {
    expect(weekStartDay("auto", "de-DE")).toBe(1);
    expect(weekStartDay("auto", "en-US")).toBe(knowsRegions ? 7 : 1);
    expect(weekStartDay(undefined, "en-US")).toBe(weekStartDay("auto", "en-US"));
    expect(weekStartDay("friday" as never, "de-DE")).toBe(1);
    expect(weekStartDay("auto", "not a locale !")).toBe(1);
  });

  it("names the days for the settings, the automatic one with the day it resolves to", () => {
    setLanguage("de");
    expect([1, 6, 7].map(formatWeekdayName)).toEqual(["Montag", "Samstag", "Sonntag"]);
    expect(t("settings.firstWeekdayAuto", { day: formatWeekdayName(1) })).toBe(
      "Automatisch (Montag)",
    );
    setLanguage("en");
    expect(formatWeekdayName(7)).toBe("Sunday");
  });

  it("applies the stored setting and tells the subscribers once per change", () => {
    const listener = vi.fn();
    const stop = subscribeFirstWeekday(listener);
    setFirstWeekday("sunday");
    expect(currentWeekStartDay()).toBe(7);
    setFirstWeekday("sunday");
    expect(listener).toHaveBeenCalledTimes(1);
    setFirstWeekday("saturday");
    expect(currentWeekStartDay()).toBe(6);
    setFirstWeekday(undefined);
    expect(currentWeekStartDay()).toBe(weekStartDay("auto"));
    expect(listener).toHaveBeenCalledTimes(3);
    stop();
    setFirstWeekday("monday");
    expect(listener).toHaveBeenCalledTimes(3);
    setFirstWeekday("auto");
  });
});
