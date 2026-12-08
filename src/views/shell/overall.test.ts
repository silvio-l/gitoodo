import { afterEach, describe, expect, it } from "vitest";
import { LANGS, setLanguage, t } from "../../i18n";
import { needsYouHint, needsYouTotal, overallState } from "./overall";

describe("overallState", () => {
  it("says nothing before the questions are counted", () => {
    expect(overallState({ halted: false, questions: null, failing: 0 })).toBeNull();
  });

  it("reads all running when nothing waits", () => {
    expect(overallState({ halted: false, questions: 0, failing: 0 })).toMatchObject({
      kind: "ok",
      target: "home",
    });
  });

  it("counts questions and failing parts and goes to the questions first", () => {
    const state = overallState({ halted: false, questions: 2, failing: 1 });
    expect(state).toMatchObject({ kind: "needs", target: "questions" });
    expect(state?.label).toContain("3");
  });

  it("goes to Asked of me, which lists the parts too, when only parts need the user (#919)", () => {
    expect(overallState({ halted: false, questions: 0, failing: 1 })).toMatchObject({
      kind: "needs",
      target: "questions",
    });
  });

  it("does not read all running while a full disk pauses the workers (#970)", () => {
    const state = overallState({ halted: false, questions: 0, failing: 0, diskFull: true });
    expect(state).toMatchObject({ kind: "paused", target: "storage" });
    expect(state?.label).not.toMatch(/\d/);
    // Questions still lead, with their own count and nothing added for the disk.
    const asked = overallState({ halted: false, questions: 2, failing: 0, diskFull: true });
    expect(asked).toMatchObject({ kind: "needs", target: "questions" });
    expect(asked?.label).toContain("2");
  });

  it("counts the Remember? cards toward needs you and lands on Asked of me (#2236)", () => {
    const state = overallState({ halted: false, questions: 0, failing: 0, memory: 2 });
    expect(state).toMatchObject({ kind: "needs", target: "questions" });
    expect(state?.label).toContain("2");
    expect(needsYouTotal(3, 1, 1, 2)).toBe(7);
    expect(needsYouTotal(null, 1, 1, 2)).toBeNull();
    expect(needsYouTotal(3, 1, 1)).toBe(5);
  });

  it("shows the emergency stop above everything else", () => {
    expect(overallState({ halted: true, questions: 5, failing: 2 })).toMatchObject({
      kind: "halted",
    });
  });
});

describe("needsYouHint (#1043)", () => {
  afterEach(() => {
    setLanguage("de");
  });

  it("names the parts the number is made of, so it matches the repos' marks", () => {
    setLanguage("de");
    expect(needsYouHint(14, 0, 1)).toBe(
      t("shell.overallNeedsHint", { parts: "In den Repos: 14 · Statusprobleme: 1" }),
    );
    setLanguage("en");
    expect(needsYouHint(3, 2, 0)).toBe(
      "In the repos: 3 · Refused merges: 2. A click opens “Asked of me”, which lists each one.",
    );
  });

  it("names the memory proposals as their own part (#2236)", () => {
    setLanguage("en");
    expect(needsYouHint(3, 0, 1, 2)).toBe(
      "In the repos: 3 · Memory proposals: 2 · Status problems: 1. A click opens “Asked of me”, which lists each one.",
    );
  });

  it("names the tab under its own name in every language", () => {
    for (const lang of LANGS) {
      setLanguage(lang);
      expect(needsYouHint(1, 1, 1)).toContain(t("shell.tabQuestions"));
      expect(needsYouHint(0, 0, 0)).toBe(t("shell.overallHint"));
    }
  });
});
