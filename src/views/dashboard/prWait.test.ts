import { afterEach, describe, expect, it } from "vitest";
import type { PrWaitReason } from "../../core/types";
import { LANGS, setLanguage } from "../../i18n";
import { prWaitText } from "./prWait";

const REASONS: readonly PrWaitReason[] = [
  "review_slot",
  "review_running",
  "update_turn",
  "host",
  "approval",
  "checks",
  "conflicts",
];

afterEach(() => {
  setLanguage("en");
});

describe("why a pull request's merge waits", () => {
  it("names the reason and the pull request ahead in the update turn", () => {
    setLanguage("en");
    expect(prWaitText({ reason: "update_turn", behind: 12, since: 1 })).toBe(
      "Update turn after #12",
    );
    expect(prWaitText({ reason: "review_slot", since: 1 })).toBe("Waiting for a review slot");
    setLanguage("de");
    expect(prWaitText({ reason: "update_turn", behind: 12, since: 1 })).toBe(
      "Aktualisierung nach #12",
    );
  });

  it("shows nothing without a wait", () => {
    expect(prWaitText(undefined)).toBeNull();
  });

  it("has a text for every reason in every language", () => {
    for (const lang of LANGS) {
      setLanguage(lang);
      const texts = REASONS.map((reason) => prWaitText({ reason, since: 1 }));
      for (const text of texts) {
        expect(text, lang).toBeTruthy();
        expect(text, lang).not.toContain("control.");
      }
      expect(new Set(texts).size, lang).toBe(REASONS.length);
    }
  });
});
