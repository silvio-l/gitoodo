import { describe, expect, it } from "vitest";
import { setLanguage, t } from "../../i18n";
import {
  NO_STEPS,
  SHOWN_DONE,
  addStep,
  elapsedText,
  replyStepText,
  stepText,
} from "./interviewSteps";

// #2062: a round of the idea interview shows what the AI does while it runs.
describe("the interview's live status", () => {
  it("names the current step and keeps the last real steps done", () => {
    let steps = addStep(NO_STEPS, { kind: "profile" });
    steps = addStep(steps, { kind: "start" });
    steps = addStep(steps, { kind: "think" });
    steps = addStep(steps, { kind: "read", detail: "README.md" });
    expect(steps.current).toEqual({ kind: "read", detail: "README.md" });
    // "think" is a phase, not a step done.
    expect(steps.done.map((s) => s.kind)).toEqual(["start", "profile"]);
    // The same step twice in a row changes nothing.
    expect(addStep(steps, { kind: "read", detail: "README.md" })).toBe(steps);
    for (let n = 0; n < 10; n++) steps = addStep(steps, { kind: "read", detail: `f${String(n)}` });
    expect(steps.done).toHaveLength(SHOWN_DONE);
    expect(steps.done[0]).toEqual({ kind: "read", detail: "f8" });
  });

  it("a step read again moves up instead of showing twice", () => {
    let steps = addStep(NO_STEPS, { kind: "read", detail: "a" });
    steps = addStep(steps, { kind: "read", detail: "b" });
    steps = addStep(steps, { kind: "read", detail: "a" });
    steps = addStep(steps, { kind: "web", detail: "q" });
    expect(steps.done).toEqual([
      { kind: "read", detail: "a" },
      { kind: "read", detail: "b" },
    ]);
  });

  it("says each step in words, with and without its detail", () => {
    setLanguage("de");
    expect(stepText(null, false)).toBe(t("interview.thinking"));
    expect(stepText(null, true)).toBe("Die KI schreibt die Beschreibung …");
    expect(stepText({ kind: "read", detail: "src/main.rs" }, false)).toBe("Liest src/main.rs");
    expect(stepText({ kind: "read" }, false)).toBe("Liest eine Datei …");
    expect(stepText({ kind: "web", detail: "flutter" }, false)).toBe("Sucht im Web nach „flutter“");
    expect(stepText({ kind: "write" }, false)).toBe("Die KI formuliert die nächsten Fragen …");
    expect(stepText({ kind: "write" }, true)).toBe("Die KI schreibt die Beschreibung …");
    expect(stepText({ kind: "tool" }, false)).toBe("Nutzt ? …");
    setLanguage("en");
    expect(stepText({ kind: "search", detail: "fn login" }, false)).toBe(
      "Searching the code for “fn login”",
    );
  });

  it("names a reply draft's own steps and says it writes a draft", () => {
    setLanguage("en");
    expect(replyStepText({ kind: "issue" })).toBe("Reading the issue and its notes …");
    expect(replyStepText({ kind: "changes", detail: "#9" })).toBe("Reading what #9 changed …");
    expect(replyStepText({ kind: "write" })).toBe("The AI is writing the draft …");
    expect(replyStepText(null)).toBe("The AI is writing the draft …");
    expect(replyStepText({ kind: "read", detail: "a.ts" })).toBe(
      stepText({ kind: "read", detail: "a.ts" }, true),
    );
  });

  it("shows the time so far as m:ss", () => {
    expect(elapsedText(0)).toBe("0:00");
    expect(elapsedText(9_999)).toBe("0:09");
    expect(elapsedText(125_000)).toBe("2:05");
    expect(elapsedText(-5)).toBe("0:00");
  });
});
