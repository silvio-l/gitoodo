import { describe, expect, it } from "vitest";
import type { ReadinessItem } from "../../core/api";
import { forgeLinks } from "../workerAccount/model";
import { forgeWebBase, readinessRows, readinessSummary, settingsUrl } from "./readinessModel";

const item = (over: Partial<ReadinessItem> & Pick<ReadinessItem, "id">): ReadinessItem => ({
  state: "fits",
  reason: null,
  detail: null,
  fixable: false,
  ...over,
});

describe("readiness view model", () => {
  it("maps state, reason and fixability to tone and action", () => {
    const rows = readinessRows(
      [
        item({ id: "target-branch" }),
        item({
          id: "merge-styles",
          state: "needs-change",
          reason: "method-not-allowed",
          detail: "merge",
          fixable: true,
        }),
        item({ id: "required-checks", state: "needs-change", reason: "no-required-checks" }),
        item({ id: "branch-protection", state: "unreadable", reason: "denied" }),
        item({ id: "delete-branch-after-merge", state: "unreadable", reason: "unsupported" }),
      ],
      "gitea",
      "https://forge.example/",
      "o/r",
    );
    expect(rows.map((r) => [r.id, r.tone, r.action.kind, r.detail])).toEqual([
      ["target-branch", "fits", "none", null],
      ["merge-styles", "needs-change", "fix", "merge"],
      ["delete-branch-after-merge", "unsupported", "look", null],
      ["required-checks", "needs-change", "manual", null],
      ["branch-protection", "denied", "look", null],
    ]);
    expect(rows[3]?.action).toEqual({
      kind: "manual",
      url: "https://forge.example/o/r/settings/branches",
    });
    expect(readinessSummary(rows)).toEqual({ fits: 1, judged: 3 });
  });

  it("derives the web origin and the settings page per forge", () => {
    expect(forgeWebBase("github", "https://api.github.com")).toBe("https://github.com");
    expect(forgeWebBase("github", "https://ghe.example/api/v3/")).toBe("https://ghe.example");
    expect(forgeWebBase("gitlab", "https://gitlab.example/")).toBe("https://gitlab.example");
    const cases: [Parameters<typeof settingsUrl>, string][] = [
      [["github", "https://github.com", "o/r", "merge-styles"], "https://github.com/o/r/settings"],
      [
        ["github", "https://github.com", "o/r", "required-checks"],
        "https://github.com/o/r/settings/branches",
      ],
      [
        ["gitlab", "https://gitlab.com", "g/r", "required-checks"],
        "https://gitlab.com/g/r/-/settings/merge_requests",
      ],
      [["gitlab", "https://gitlab.com", "g/r", "labels"], "https://gitlab.com/g/r/-/labels"],
      [
        ["gitea", "http://nas:3000", "o/r", "token-permissions"],
        "http://nas:3000/user/settings/applications",
      ],
    ];
    for (const [args, url] of cases) expect(settingsUrl(...args)).toBe(url);
  });

  it("opens the worker account guide's access page for push rights", () => {
    for (const kind of ["gitea", "github", "gitlab"] as const) {
      expect(settingsUrl(kind, "https://forge.example", "o/r", "worker-push")).toBe(
        forgeLinks(kind, "https://forge.example").access("o/r"),
      );
    }
  });

  it("offers the recommendations against unchecked merges as a fix or a forge link (#2387)", () => {
    const rows = readinessRows(
      [
        item({ id: "review-check", state: "unreadable", reason: "unsupported" }),
        item({ id: "base-push", state: "needs-change", reason: "direct-push-allowed" }),
      ],
      "gitlab",
      "https://gitlab.example",
      "g/r",
    );
    expect(rows.map((r) => [r.id, r.action])).toEqual([
      ["base-push", { kind: "manual", url: "https://gitlab.example/g/r/-/settings/repository" }],
      [
        "review-check",
        { kind: "look", url: "https://gitlab.example/g/r/-/settings/merge_requests" },
      ],
    ]);
    for (const kind of ["gitea", "github"] as const) {
      expect(settingsUrl(kind, "https://forge.example", "o/r", "approvals-check")).toBe(
        "https://forge.example/o/r/settings/branches",
      );
    }
  });
});
