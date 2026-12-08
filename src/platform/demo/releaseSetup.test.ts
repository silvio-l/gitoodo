import { describe, expect, it } from "vitest";

import type {
  ReleaseRules,
  ReleaseTemplates,
  RepoSuggestions,
  VersionConfig,
} from "../../core/releaseSetup";
import type { ReleaseReport } from "../../core/types";
import { releaseHandlers } from "./release";
import { releaseSetupHandlers } from "./releaseSetup";

const call = (name: string, args: Record<string, unknown> = {}): unknown => {
  const handler = releaseSetupHandlers[name] ?? releaseHandlers[name];
  if (handler === undefined) throw new Error(name);
  return handler(args);
};

describe("the release settings in the browser demo", { timeout: 20_000 }, () => {
  const first = () => {
    const repo = (call("release_status") as ReleaseReport).repos[0];
    if (repo === undefined) throw new Error("no repo");
    return repo;
  };
  const args = () => ({ account: first().account_id, repo: first().full_name });

  it("offers six setups whose commands stay in the repository", () => {
    const templates = call("release_templates") as ReleaseTemplates;
    expect(templates.setups.map((s) => s.id)).toEqual([
      "tag_only",
      "tag_and_release",
      "library",
      "web_service",
      "desktop_app",
      "release_session",
    ]);
    const commands = templates.setups.flatMap((s) =>
      s.steps.flatMap((step) => (step.kind === "command" ? [step.command] : [])),
    );
    expect(commands.length).toBeGreaterThan(0);
    for (const command of commands) expect(command).toMatch(/^\.\/scripts\/release\/[a-z-]+\.sh$/);
    expect(new Set(templates.schemes.map((s) => s.kind))).toEqual(
      new Set(["semver", "calendar", "build", "pattern", "script"]),
    );
  });

  it("stores a version scheme and refuses a calendar pattern without a year", () => {
    const calendar: VersionConfig = {
      scheme: { kind: "calendar", pattern: "MM.N" },
      presets: [],
      default_part: "patch",
    };
    expect(call("set_version_config", { ...args(), config: calendar })).toMatchObject({
      outcome: "invalid",
      problems: [{ field: "scheme.pattern", code: "no_year" }],
    });
    const fixed = { ...calendar, scheme: { kind: "calendar", pattern: "YYYY.MM.N" } };
    expect(call("set_version_config", { ...args(), config: fixed })).toMatchObject({
      outcome: "saved",
    });
    expect(call("version_config", args())).toEqual(fixed);
  });

  it("offers the tag prefix of the demo's tags and refuses one with a space", () => {
    expect(call("version_tag_prefix_suggestion", args())).toBe("v");
    const base = call("version_config", args()) as VersionConfig;
    expect(
      call("set_version_config", { ...args(), config: { ...base, tag_prefix: "v " } }),
    ).toMatchObject({ outcome: "invalid", problems: [{ field: "tag_prefix" }] });
    expect(
      call("set_version_config", { ...args(), config: { ...base, tag_prefix: "v" } }),
    ).toMatchObject({ outcome: "saved" });
    call("set_version_config", { ...args(), config: null });
  });

  it("keeps the default rules until a list is stored, and goes back with null", () => {
    expect(call("release_rules", args())).toMatchObject({ defaults: true });
    const templates = call("release_templates") as ReleaseTemplates;
    const rules = templates.rules;
    expect(call("set_release_rules", { ...args(), rules })).toMatchObject({ outcome: "saved" });
    const stored = call("release_rules", args()) as ReleaseRules;
    expect(stored).toMatchObject({ defaults: false });
    expect(stored.rules.map((r) => r.template)).toEqual(["follow_ups", "urgent", "bugs"]);
    call("set_release_rules", { ...args(), rules: null });
    expect(call("release_rules", args())).toMatchObject({ defaults: true });
  });

  it("refuses a duplicate rule id and an empty condition value", () => {
    const rule = {
      id: "mine",
      conditions: [{ attribute: "label", value: " " }],
      target: { kind: "next" },
      effect: "suggest",
    };
    const problems = call("release_rules_validate", { rules: [rule, rule] });
    expect(problems).toEqual(
      expect.arrayContaining([
        expect.objectContaining({ field: "rules[1].id", code: "duplicate" }),
        expect.objectContaining({ field: "rules[0].conditions[0].value", code: "missing_value" }),
      ]),
    );
  });

  it("takes a suggestion over into the next release and drops a declined one", () => {
    const waiting = () =>
      (call("release_suggestions") as RepoSuggestions[]).flatMap((r) => r.suggestions);
    const [take, decline] = waiting();
    if (take === undefined || decline === undefined) throw new Error("two suggestions");
    expect(call("release_suggestion_approve", { ...args(), issue: take.issue })).toEqual({
      release: "v1.4.0",
    });
    expect(first().release.items.map((i) => i.number)).toContain(take.issue);
    call("release_suggestion_dismiss", { ...args(), issue: decline.issue });
    const left = waiting().map((s) => s.issue);
    expect(left).not.toContain(take.issue);
    expect(left).not.toContain(decline.issue);
  });
});
