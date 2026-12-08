import { describe, expect, it } from "vitest";
import { ANNOUNCE_EVERY_MS, announceDelay } from "./throttledAnnouncement";

describe("live region throttle (#1692)", () => {
  it("speaks at most every 5 seconds", () => {
    expect(ANNOUNCE_EVERY_MS).toBe(5_000);
  });

  it("speaks the first text at once and nothing again for the same text", () => {
    expect(announceDelay({ text: "", at: 0 }, "Lädt noch · 12 %", 10_000)).toBe(0);
    expect(
      announceDelay({ text: "Lädt noch · 12 %", at: 10_000 }, "Lädt noch · 12 %", 20_000),
    ).toBe(null);
  });

  it("holds a change back until 5 seconds after the last one", () => {
    const spoken = { text: "Lädt noch · 12 %", at: 10_000 };
    expect(announceDelay(spoken, "Lädt noch · 13 %", 10_500)).toBe(4_500);
    expect(announceDelay(spoken, "Lädt noch · 14 %", 14_999)).toBe(1);
    expect(announceDelay(spoken, "Lädt noch · 15 %", 15_000)).toBe(0);
    expect(announceDelay(spoken, "Lädt noch · 15 %", 30_000)).toBe(0);
  });
});
