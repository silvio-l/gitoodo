import { describe, expect, it } from "vitest";

import {
  addableRuleTemplates,
  freeRuleId,
  moved,
  newCondition,
  newRule,
  patternExamples,
  problemsUnder,
  ruleFromTemplate,
  schemeOf,
  suggestionsOf,
  tagName,
  usesRaises,
  type AssignmentRule,
  type RepoSuggestions,
  type Scheme,
} from "./releaseSetup";

const SCHEMES: readonly Scheme[] = [
  { kind: "semver" },
  { kind: "calendar", pattern: "YYYY.MM.N" },
  { kind: "calendar", pattern: "YY.M.N" },
  { kind: "pattern", pattern: "v{major}.{minor}.{patch}" },
  { kind: "script", command: "./scripts/release/next-version.sh" },
];

const rule = (id: string, template?: AssignmentRule["template"]): AssignmentRule => ({
  id,
  target: { kind: "next" },
  effect: "assign",
  ...(template === undefined ? {} : { template }),
});

describe("editing the version scheme", () => {
  it("starts a scheme from its first example and keeps its own text", () => {
    expect(schemeOf("calendar", { kind: "semver" }, SCHEMES)).toEqual({
      kind: "calendar",
      pattern: "YYYY.MM.N",
    });
    expect(schemeOf("calendar", { kind: "calendar", pattern: "YYYY.N" }, SCHEMES)).toEqual({
      kind: "calendar",
      pattern: "YYYY.N",
    });
    expect(schemeOf("script", { kind: "build" }, SCHEMES)).toEqual({
      kind: "script",
      command: "./scripts/release/next-version.sh",
    });
    expect(schemeOf("build", { kind: "calendar", pattern: "YY.N" }, SCHEMES)).toEqual({
      kind: "build",
    });
    // A free pattern does not take the calendar's text.
    expect(schemeOf("pattern", { kind: "calendar", pattern: "YY.N" }, SCHEMES)).toEqual({
      kind: "pattern",
      pattern: "v{major}.{minor}.{patch}",
    });
  });

  it("lists the examples of a kind and knows which schemes count by the issues", () => {
    expect(patternExamples("calendar", SCHEMES)).toEqual(["YYYY.MM.N", "YY.M.N"]);
    expect(patternExamples("semver", SCHEMES)).toEqual([]);
    expect(usesRaises({ kind: "semver" })).toBe(true);
    expect(usesRaises({ kind: "script", command: "x" })).toBe(true);
    expect(usesRaises({ kind: "calendar", pattern: "YYYY.N" })).toBe(false);
    expect(usesRaises({ kind: "build" })).toBe(false);
  });
});

describe("editing assignment rules", () => {
  it("gives new rules and template copies free ids", () => {
    const rules = [rule("rule"), rule("bugs", "bugs")];
    expect(freeRuleId(rules, "rule")).toBe("rule-2");
    expect(freeRuleId(rules, "urgent")).toBe("urgent");
    expect(newRule(rules)).toMatchObject({
      id: "rule-2",
      effect: "suggest",
      conditions: [{ attribute: "label", value: "" }],
    });
    expect(ruleFromTemplate(rule("bugs", "bugs"), rules).id).toBe("bugs-2");
  });

  it("offers only the templates not in the list yet", () => {
    const templates = [rule("follow_ups", "follow_ups"), rule("bugs", "bugs")];
    expect(addableRuleTemplates(templates, [rule("x", "bugs")]).map((r) => r.id)).toEqual([
      "follow_ups",
    ]);
  });

  it("starts each condition with a value that holds for many issues", () => {
    expect(newCondition("state")).toEqual({ attribute: "state", value: "open" });
    expect(newCondition("age")).toEqual({ attribute: "age", at_least: 30 });
    expect(newCondition("priority")).toEqual({ attribute: "priority", at_most: 1 });
    expect(newCondition("author")).toEqual({ attribute: "author", value: "" });
  });

  it("moves a rule and stays put at the ends", () => {
    expect(moved(["a", "b", "c"], 0, 1)).toEqual(["b", "a", "c"]);
    expect(moved(["a", "b", "c"], 2, -1)).toEqual(["a", "c", "b"]);
    expect(moved(["a", "b"], 0, -1)).toEqual(["a", "b"]);
  });

  it("finds the problems of a place, nested or exact", () => {
    const problems = [
      { field: "rules[1].conditions[0].value" },
      { field: "rules[1].id" },
      { field: "rules[10].id" },
      { field: "rules" },
    ];
    expect(problemsUnder(problems, "rules[1]").map((p) => p.field)).toEqual([
      "rules[1].conditions[0].value",
      "rules[1].id",
    ]);
    expect(problemsUnder(problems, "rules", true)).toEqual([{ field: "rules" }]);
  });

  it("finds the suggestions of a repository", () => {
    const all: RepoSuggestions[] = [
      { account_id: "a", full_name: "Owner/App", suggestions: [] },
      {
        account_id: "b",
        full_name: "owner/app",
        suggestions: [
          {
            issue: 4,
            title: "Crash",
            html_url: "",
            place: { kind: "next" },
            release: "v1.0.0",
            rule: "bugs",
            since: "",
          },
        ],
      },
    ];
    expect(suggestionsOf(all, "b", "Owner/App").map((s) => s.issue)).toEqual([4]);
    expect(suggestionsOf(all, "c", "owner/app")).toEqual([]);
  });
});

describe("tagName", () => {
  it("puts the prefix before the version once, like the core", () => {
    expect(tagName(undefined, "1.5.6")).toBe("1.5.6");
    expect(tagName("", "v1.5.6")).toBe("v1.5.6");
    expect(tagName("v", "1.5.6")).toBe("v1.5.6");
    expect(tagName("v", "v1.5.6")).toBe("v1.5.6");
    expect(tagName("app-", "2026.11")).toBe("app-2026.11");
  });
});
