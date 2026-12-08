import { describe, expect, it } from "vitest";
import type { SortedBugReport } from "../../core/api";
import {
  EMPTY_BUG,
  applySorted,
  bugReport,
  foundFields,
  hasBugContent,
  isLink,
  linkProblem,
  severityPriority,
  storedBug,
} from "./bugReport";

const NOTHING: SortedBugReport = {
  happened: "",
  frequency: null,
  severity: null,
  reporter: "",
  url: "",
  logs: "",
};

describe("bug report (#1852)", () => {
  it("maps the severity to the priority, none to the bug default", () => {
    expect(severityPriority("crash")).toBe(0);
    expect(severityPriority("broken")).toBe(1);
    expect(severityPriority("annoying")).toBe(2);
    expect(severityPriority("cosmetic")).toBe(3);
    expect(severityPriority(null)).toBeNull();
  });

  it("sends trimmed fields and the source only when external", () => {
    const bug = { ...EMPTY_BUG, logs: "\n\n  [WARN] x\n\n" };
    expect(bugReport(" lost ", bug)).toEqual({
      happened: "lost",
      frequency: null,
      severity: null,
      external: null,
      logs: "  [WARN] x",
      original: "",
    });
    const external = {
      ...bug,
      source: "external" as const,
      url: " https://x.test/1 ",
      reporter: "ann",
    };
    expect(bugReport("lost", external).external).toEqual({
      url: "https://x.test/1",
      reporter: "ann",
    });
  });

  it("refuses a link that is none, only for an external report", () => {
    expect(isLink("https://github.com/o/r/issues/1")).toBe(true);
    expect(isLink("github.com/o/r")).toBe(false);
    expect(isLink("https://")).toBe(false);
    expect(linkProblem({ ...EMPTY_BUG, source: "external", url: "o/r#1" })).toBe(true);
    expect(linkProblem({ ...EMPTY_BUG, source: "external", url: "" })).toBe(false);
    expect(linkProblem({ ...EMPTY_BUG, source: "self", url: "o/r#1" })).toBe(false);
  });

  it("counts only filled fields as something to keep", () => {
    expect(hasBugContent(EMPTY_BUG)).toBe(false);
    expect(hasBugContent({ ...EMPTY_BUG, severity: "crash" })).toBe(true);
    expect(hasBugContent({ ...EMPTY_BUG, logs: "x" })).toBe(true);
  });

  it("has no fields for what was expected, steps, version or platform (#2045)", () => {
    for (const gone of ["expected", "steps", "version", "platform"]) {
      expect(EMPTY_BUG).not.toHaveProperty(gone);
      expect(bugReport("x", EMPTY_BUG)).not.toHaveProperty(gone);
    }
  });

  it("reads a stored draft as far as it is readable", () => {
    expect(storedBug(null)).toEqual(EMPTY_BUG);
    expect(
      storedBug({ steps: ["a"], severity: "fatal", frequency: "once", source: "external" }),
    ).toEqual({ ...EMPTY_BUG, frequency: "once", source: "external" });
  });

  it("takes over what the AI found and keeps the rest, the pasted text and the file links", () => {
    const body = "artepdoos created an issue …\nThe key is lost.\n![shot](attachment:f1)";
    const bug = { ...EMPTY_BUG, logs: "kept" };
    const sorted: SortedBugReport = {
      ...NOTHING,
      happened: "The key is lost after a restart.",
      severity: "crash",
      reporter: "artepdoos",
      url: "https://github.com/acme/app/issues/164",
    };
    const next = applySorted(body, bug, null, sorted);
    expect(next.body).toBe("The key is lost after a restart.\n\n![shot](attachment:f1)");
    expect(next.bug).toEqual({
      ...bug,
      severity: "crash",
      source: "external",
      reporter: "artepdoos",
      url: "https://github.com/acme/app/issues/164",
      original: body,
    });
    expect(next.priority).toBe(0);
    // Sorted again: the first pasted text stays the original.
    const again = applySorted(next.body, next.bug, 2, { ...NOTHING, happened: "Shorter." });
    expect(again.bug.original).toBe(body);
    expect(again.priority).toBe(2);
  });

  it("changes nothing when the AI found nothing", () => {
    const bug = { ...EMPTY_BUG, logs: "a" };
    expect(applySorted("text", bug, 1, NOTHING)).toEqual({ body: "text", bug, priority: 1 });
    expect(foundFields(NOTHING)).toEqual([]);
  });

  it("lists the found fields in the form's order", () => {
    const fields = foundFields({
      ...NOTHING,
      logs: "[ERROR] x",
      happened: "h",
      frequency: "always",
      url: "https://x.test/1",
    }).map((f) => f.field);
    expect(fields).toEqual(["happened", "frequency", "url", "logs"]);
  });
});
