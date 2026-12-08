import { readFileSync } from "node:fs";
import { describe, expect, it } from "vitest";
import { tIn } from "../../i18n";
import {
  nextStep,
  placeBubble,
  previousStep,
  shouldOffer,
  TOUR_STEPS,
  tourAfterOnboarding,
  tourSteps,
} from "./model";

describe("tour steps", () => {
  it("walks the main navigation, then the daily flow", () => {
    expect(tourSteps(true).map((step) => step.id)).toEqual([
      "welcome",
      "home",
      "board",
      "questions",
      "chat",
      "repos",
      "status",
      "settings",
      "daily",
    ]);
  });

  it("leaves the chat out in direct mode, where it has no tab", () => {
    expect(tourSteps(false).map((step) => step.id)).not.toContain("chat");
    expect(tourSteps(false)).toHaveLength(TOUR_STEPS.length - 1);
  });

  it("uses unique ids and existing texts", () => {
    const ids = TOUR_STEPS.map((step) => step.id);
    expect(new Set(ids).size).toBe(ids.length);
    for (const step of TOUR_STEPS) {
      expect(tIn("de", step.title)).not.toBe(step.title);
      expect(tIn("de", step.text)).not.toBe(step.text);
      if (step.directText !== undefined) {
        expect(tIn("de", step.directText)).not.toBe(step.directText);
      }
    }
  });

  it("never mentions the chat, the autopilot or the workers in direct mode (#1369)", () => {
    for (const lang of ["de", "en"] as const) {
      for (const step of tourSteps(false)) {
        const text = `${tIn(lang, step.title)} ${tIn(lang, step.text)}`;
        expect(text, `${lang} ${step.id}`).not.toMatch(/chat|autopilot|worker/i);
      }
    }
  });

  it("keeps the orchestrator's texts in orchestrator mode", () => {
    expect(tourSteps(true)).toBe(TOUR_STEPS);
  });

  it("points at elements that carry the test id in the app", () => {
    const sources = [
      "../shell/Shell.tsx",
      "../../ui/Header.tsx",
      "../help/HelpMenu.tsx",
      "../sidebar/RepoSidebar.tsx",
    ]
      .map((file) => readFileSync(new URL(file, import.meta.url), "utf8"))
      .join("\n");
    for (const step of TOUR_STEPS) {
      if (step.target === null) continue;
      // As an attribute or as the `testId` of a tab definition.
      const written = [`data-testid="${step.target}"`, `testId: "${step.target}"`];
      expect(
        written.some((form) => sources.includes(form)),
        step.target,
      ).toBe(true);
    }
  });

  it("goes forward to the end and back to the start", () => {
    expect(nextStep(0, 3)).toBe(1);
    expect(nextStep(1, 3)).toBe(2);
    expect(nextStep(2, 3)).toBeNull();
    expect(previousStep(2)).toBe(1);
    expect(previousStep(0)).toBe(0);
  });
});

describe("persisted tour state", () => {
  it("offers the tour after a full onboarding run", () => {
    expect(tourAfterOnboarding(undefined, true)).toBe("pending");
    expect(tourAfterOnboarding(null, true)).toBe("pending");
    expect(tourAfterOnboarding("pending", true)).toBe("pending");
  });

  it("never offers it again once seen", () => {
    expect(tourAfterOnboarding("seen", true)).toBe("seen");
    expect(tourAfterOnboarding("seen", false)).toBe("seen");
  });

  it("leaves the state alone after the account-only run", () => {
    expect(tourAfterOnboarding(undefined, false)).toBeNull();
    expect(tourAfterOnboarding("pending", false)).toBe("pending");
  });

  it("starts only when pending, over a main view and with no dialog open", () => {
    expect(shouldOffer("pending", false, false)).toBe(true);
    expect(shouldOffer("pending", true, false)).toBe(false);
    expect(shouldOffer("pending", false, true)).toBe(false);
    expect(shouldOffer("seen", false, false)).toBe(false);
    expect(shouldOffer(null, false, false)).toBe(false);
    expect(shouldOffer(undefined, false, false)).toBe(false);
  });
});

describe("placeBubble", () => {
  const view = { width: 1000, height: 700 };
  const bubble = { width: 300, height: 160 };

  it("centres the bubble without a target", () => {
    expect(placeBubble(null, bubble, view, false)).toEqual({ side: "center", top: 270, left: 350 });
  });

  it("puts it below a tab, centred on it", () => {
    const tab = { top: 40, left: 400, width: 100, height: 30 };
    expect(placeBubble(tab, bubble, view, false)).toEqual({ side: "below", top: 82, left: 300 });
  });

  it("keeps it off the window edge", () => {
    const corner = { top: 10, left: 960, width: 30, height: 30 };
    expect(placeBubble(corner, bubble, view, false).left).toBe(1000 - 300 - 8);
  });

  it("goes beside a tall element, on the reading side", () => {
    const sidebar = { top: 0, left: 0, width: 240, height: 700 };
    expect(placeBubble(sidebar, bubble, view, false)).toMatchObject({ side: "end", left: 252 });
    const rtlSidebar = { top: 0, left: 760, width: 240, height: 700 };
    expect(placeBubble(rtlSidebar, bubble, view, true)).toMatchObject({
      side: "end",
      left: 760 - 12 - 300,
    });
  });

  it("goes above an element at the bottom", () => {
    const footer = { top: 670, left: 900, width: 28, height: 28 };
    expect(placeBubble(footer, bubble, view, false)).toMatchObject({ side: "above", top: 498 });
  });

  it("falls back to the middle when no side fits", () => {
    const small = { width: 320, height: 200 };
    const whole = { top: 0, left: 0, width: 320, height: 200 };
    expect(placeBubble(whole, bubble, small, false).side).toBe("center");
  });
});
