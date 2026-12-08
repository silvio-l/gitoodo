// The phone app's help (#2116): every topic the issue names, filled-in labels, the variant for
// the app and for the page.
import { describe, expect, it } from "vitest";

import { helpSections, type HelpEnv } from "./help";
import { m } from "./texts";

const APP: HelpEnv = { app: true, apple: false, feedback: true };
const PAGE: HelpEnv = { app: false, apple: false, feedback: false };

const all = (env: HelpEnv) =>
  helpSections(env).flatMap((section) => [
    section.title,
    ...section.lines.flatMap((line) =>
      line.kind === "term" ? [line.term, line.text] : [line.text],
    ),
  ]);

describe("the phone app's help", () => {
  it("covers what the app does, the terms, gestures, pairing and notifications", () => {
    expect(helpSections(APP).map((s) => s.id)).toEqual([
      "what",
      "terms",
      "gestures",
      "pair",
      "notify",
      "feedback",
    ]);
    const terms = helpSections(APP).find((s) => s.id === "terms")?.lines ?? [];
    expect(terms.map((line) => (line.kind === "term" ? line.term : ""))).toContain(m("later"));
  });

  it("fills every label in and leaves no placeholder", () => {
    for (const env of [APP, PAGE, { ...APP, apple: true }]) {
      for (const text of all(env)) expect(text).not.toMatch(/\{\w+\}/);
    }
    const texts = all(APP).join("\n");
    expect(texts).toContain(m("unpair"));
    expect(texts).toContain(m("notifyOn"));
    expect(texts).toContain(m("feedback"));
  });

  it("explains notifications for the app and their absence in the browser", () => {
    expect(all(APP).join("\n")).toContain(m("notifyHint"));
    expect(all({ ...APP, apple: true }).join("\n")).toContain(m("notifyHintApple"));
    expect(all(PAGE).join("\n")).not.toContain(m("notifyOn"));
    expect(all(APP).join("\n")).toContain(m("scanSteps"));
    expect(all(PAGE).join("\n")).toContain(m("unpairedSteps"));
  });

  it("offers feedback only where the desktop takes it", () => {
    expect(helpSections(PAGE).map((s) => s.id)).not.toContain("feedback");
  });
});
