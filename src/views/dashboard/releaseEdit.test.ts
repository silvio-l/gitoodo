import { describe, expect, it } from "vitest";

import type {
  IssueModel,
  PlannedRelease,
  ReleaseItem,
  ReleaseItemState,
  ReleaseReason,
} from "../../core/types";
import { releaseProgress, type ReleaseRepoView } from "./release";
import {
  canCut,
  choiceRank,
  currentChoice,
  fixedReason,
  isVersionTitle,
  progressSegments,
  releaseCandidates,
  releaseChoices,
  addChoice,
  addChoices,
  taskChoice,
} from "./releaseEdit";

function item(
  number: number,
  state: ReleaseItemState,
  reason: ReleaseReason = "label",
): ReleaseItem {
  return {
    number,
    title: `Issue ${String(number)}`,
    html_url: `u/${String(number)}`,
    state,
    reason,
  };
}

function repo(items: readonly ReleaseItem[], key = "acc/o/r"): ReleaseRepoView {
  return { key, accountId: "acc", fullName: "o/r", items, progress: releaseProgress(items) };
}

function issue(number: number, title: string, score: number, release?: ReleaseReason): IssueModel {
  return {
    number,
    title,
    html_url: `u/${String(number)}`,
    labels: [],
    readiness: "ready",
    dependencies: [],
    cycle: false,
    score,
    ...(release === undefined ? {} : { release }),
  };
}

describe("progressSegments", () => {
  it.each<[string, readonly ReleaseItemState[], number, number, number]>([
    ["empty", [], 0, 0, 0],
    ["all open", ["open", "open"], 0, 0, 100],
    ["mixed", ["merged", "in-progress", "open", "closed"], 50, 25, 25],
    ["thirds add up", ["merged", "in-progress", "open"], 33, 33, 34],
    ["all done", ["merged", "closed"], 100, 0, 0],
  ])("%s", (_, states, done, inProgress, open) => {
    const segments = progressSegments(releaseProgress(states.map((s, i) => item(i, s))));
    expect(segments).toEqual({ done, inProgress, open });
    if (states.length > 0) expect(done + inProgress + open).toBe(100);
  });
});

describe("canCut", () => {
  it.each<[string, readonly ReleaseItemState[], boolean]>([
    ["empty release", [], false],
    ["one open", ["merged", "open"], false],
    ["one in progress", ["closed", "in-progress"], false],
    ["everything done", ["merged", "closed"], true],
  ])("%s -> %s", (_, states, expected) => {
    expect(canCut(repo(states.map((s, i) => item(i, s))))).toBe(expected);
  });
});

describe("fixedReason", () => {
  it.each<[ReleaseReason | undefined, boolean]>([
    [undefined, false],
    ["label", false],
    ["milestone", false],
    ["dependency", false],
    ["priority", true],
  ])("%s -> %s", (reason, expected) => {
    expect(fixedReason(reason)).toBe(expected);
  });
});

describe("isVersionTitle", () => {
  it.each<[string, boolean]>([
    ["v1.4.0", true],
    ["1.4", true],
    ["2026.11", true],
    ["V2", true],
    ["Version 2", true],
    ["release-1.4", true],
    ["v2.0.0-rc.1", true],
    ["1.0.0+build.5", true],
    ["  v1.5.0  ", true],
    ["1-rc", false],
    ["Sprint 5", false],
    ["next", false],
    ["", false],
    ["v", false],
    ["1..2", false],
    ["1.2.3.4.5", false],
    ["1234567890", false],
    ["v1.0-", false],
    ["v1.0 beta", false],
  ])("%s -> %s", (title, expected) => {
    expect(isVersionTitle(title)).toBe(expected);
  });
});

describe("release choice", () => {
  const planned = (id: number, title: string, next = false): PlannedRelease => ({
    id,
    title,
    ...(next ? { next } : {}),
    items: [],
  });

  it("lists the open releases, then no release; the next one is marked", () => {
    const choices = releaseChoices([planned(1, "v1.4.0", true), planned(2, "v1.5.0")]);
    expect(choices.map((c) => [c.key, c.title, c.next])).toEqual([
      ["release:1", "v1.4.0", true],
      ["release:2", "v1.5.0", false],
      ["none", null, false],
    ]);
    expect(choices[1]?.destination).toEqual({ kind: "release", id: 2 });
  });

  it("offers the next release without a version while no release is the next", () => {
    expect(releaseChoices([]).map((c) => c.key)).toEqual(["next", "none"]);
    expect(releaseChoices([planned(2, "v1.5.0")]).map((c) => c.key)).toEqual([
      "next",
      "release:2",
      "none",
    ]);
  });

  it("ranks each choice in the release order: next first, no release none (#2046)", () => {
    const releases = [planned(1, "v1.4.0", true), planned(2, "v1.5.0"), planned(3, "v1.6.0")];
    expect(releaseChoices(releases).map((c) => choiceRank(releases, c))).toEqual([0, 1, 2, null]);
    const unnamed = [planned(2, "v1.5.0")];
    expect(releaseChoices(unnamed).map((c) => choiceRank(unnamed, c))).toEqual([0, 1, null]);
  });

  it("preselects the issue's release, the next one when it is in its scope, else none", () => {
    const releases = [planned(1, "v1.4.0", true), planned(2, "v1.5.0")];
    expect(currentChoice(releases, "v1.5.0", false)).toBe("release:2");
    expect(currentChoice(releases, undefined, true)).toBe("release:1");
    expect(currentChoice(releases, undefined, false)).toBe("none");
    expect(currentChoice([], undefined, true)).toBe("next");
  });
});

describe("releaseCandidates", () => {
  const issues = [
    issue(3, "Fix login crash", 10),
    issue(7, "Login page copy", 40),
    issue(12, "Export as CSV", 30, "label"),
    issue(15, "Dark mode", 20),
  ];

  it("leaves out members and issues already in, most important first", () => {
    const { shown, more } = releaseCandidates(issues, new Set([15]), "");
    expect(shown.map((i) => i.number)).toEqual([7, 3]);
    expect(more).toBe(0);
  });

  it.each<[string, readonly number[]]>([
    ["login", [7, 3]],
    ["LOGIN crash", [3]],
    ["#3", [3]],
    ["7", [7]],
    ["#", []],
    ["nothing", []],
  ])("query %j -> %j", (query, numbers) => {
    expect(releaseCandidates(issues, new Set(), query).shown.map((i) => i.number)).toEqual(numbers);
  });

  it("counts what the limit cuts off", () => {
    const { shown, more } = releaseCandidates(issues, new Set(), "", 2);
    expect(shown).toHaveLength(2);
    expect(more).toBe(1);
  });
});

describe("addChoices", () => {
  const planned = (id: number, title: string, next = false): PlannedRelease => ({
    id,
    title,
    items: [],
    ...(next ? { next } : {}),
  });

  it("offers every open release, never no release (#1683)", () => {
    const releases = [planned(1, "v1.5.5", true), planned(2, "v1.6.0")];
    const options = addChoices(releases);
    expect(options.map((o) => o.key)).toEqual(["release:1", "release:2"]);
    expect(addChoices([planned(2, "v1.6.0")]).map((o) => o.key)).toEqual(["next", "release:2"]);
    expect(addChoices([]).map((o) => o.key)).toEqual(["next"]);
  });

  it("starts at the release asked for while it is open, else at the next", () => {
    const options = addChoices([planned(1, "v1.5.5", true), planned(2, "v1.6.0")]);
    expect(addChoice(options, 2)).toBe("release:2");
    expect(addChoice(options, null)).toBe("release:1");
    expect(addChoice(options, 99)).toBe("release:1");
    expect(addChoice(addChoices([planned(2, "v1.6.0")]), null)).toBe("next");
  });
});

describe("taskChoice", () => {
  const planned = (id: number, title: string, next = false): PlannedRelease => ({
    id,
    title,
    items: [],
    ...(next ? { next } : {}),
  });

  it("starts a new task at the next release (#1825)", () => {
    const options = releaseChoices([planned(1, "v1.5.5", true), planned(2, "v1.6.0")]);
    expect(taskChoice(options, "next")).toBe("release:1");
    expect(taskChoice(releaseChoices([planned(2, "v1.6.0")]), "next")).toBe("next");
    expect(taskChoice(releaseChoices([]), "next")).toBe("next");
  });

  it("keeps a chosen release or none, and falls back to the next for one that went", () => {
    const options = releaseChoices([planned(1, "v1.5.5", true), planned(2, "v1.6.0")]);
    expect(taskChoice(options, "release:2")).toBe("release:2");
    expect(taskChoice(options, "none")).toBe("none");
    expect(taskChoice(options, "release:9")).toBe("release:1");
    expect(taskChoice([], "next")).toBe("none");
  });
});
