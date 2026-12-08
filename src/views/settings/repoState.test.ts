import { describe, expect, it } from "vitest";
import type { RepoState } from "../../core/api";
import { setLanguage, t, tp } from "../../i18n";
import {
  BULK_ACTIONS,
  bulkDoneKey,
  autopilotTarget,
  goneRepos,
  REPO_LEVELS,
  hasLegacyLabels,
  needsPreview,
  planBulk,
  planRepoState,
  repoLevel,
  repoOwners,
  resolveRepoState,
  switchedState,
} from "./repoState";

describe("hasLegacyLabels", () => {
  it("is true only while a label still has to be renamed to the catalog", () => {
    const mapped = (rename: boolean) => ({ mapped: [{ existing: "x", catalog: "ready", rename }] });
    expect(hasLegacyLabels(mapped(true))).toBe(true);
    expect(hasLegacyLabels(mapped(false))).toBe(false);
    expect(hasLegacyLabels({ mapped: [] })).toBe(false);
  });
});

const off = [{ account_id: "a1", full_name: "o/off" }];
const stored: Record<string, RepoState> = {
  "o/off": "active",
  "o/paused": "paused",
  "o/obs": "observed",
};

describe("repo state", () => {
  it("resolves like the core: off wins, unlisted is observed, listed keeps its state", () => {
    const cases: [string, string, RepoState][] = [
      ["a1", "o/off", "off"],
      ["a2", "o/off", "active"],
      ["a1", "o/new", "observed"],
      ["a1", "o/paused", "paused"],
      ["a1", "o/obs", "observed"],
    ];
    for (const [account, repo, want] of cases) {
      expect(resolveRepoState(off, stored, account, repo), `${account} ${repo}`).toBe(want);
    }
  });

  it("asks for the preview only when writing starts for the first time", () => {
    const cases: [string, RepoState, boolean][] = [
      ["o/new", "active", true],
      ["o/new", "paused", true],
      ["o/obs", "active", true],
      ["o/new", "observed", false],
      ["o/new", "off", false],
      ["o/paused", "active", false],
      ["o/off", "paused", false],
    ];
    for (const [repo, next, want] of cases) {
      expect(needsPreview(stored, repo, next), `${repo} -> ${next}`).toBe(want);
    }
  });

  it("plans the rule and the disabled list for each change", () => {
    expect(planRepoState(off, stored, "a1", "o/new", "off")).toEqual({
      rule: null,
      disabled: [...off, { account_id: "a1", full_name: "o/new" }],
    });
    expect(planRepoState(off, stored, "a1", "o/off", "off")).toEqual({
      rule: null,
      disabled: null,
    });
    // Switching on again with the stored state touches only the disabled list.
    expect(planRepoState(off, stored, "a1", "o/off", "active")).toEqual({
      rule: null,
      disabled: [],
    });
    expect(planRepoState(off, stored, "a1", "o/off", "observed")).toEqual({
      rule: "observed",
      disabled: [],
    });
    expect(planRepoState(off, stored, "a1", "o/new", "active")).toEqual({
      rule: "active",
      disabled: null,
    });
    expect(planRepoState(off, stored, "a1", "o/new", "observed")).toEqual({
      rule: null,
      disabled: null,
    });
  });
});

describe("fetch switch and level (#522)", () => {
  it("maps switch and level onto off / observed / paused / active", () => {
    expect(repoLevel("off")).toBeNull();
    for (const level of REPO_LEVELS) expect(repoLevel(level)).toBe(level);
    expect(switchedState(stored, "o/paused", false)).toBe("off");
    expect(switchedState(stored, "o/off", true)).toBe("active");
    expect(switchedState(stored, "o/paused", true)).toBe("paused");
    expect(switchedState(stored, "o/new", true)).toBe("observed");
    expect(switchedState({ "o/x": "off" }, "o/x", true)).toBe("observed");
  });

  it("switching on again never asks for the activation preview", () => {
    for (const repo of ["o/off", "o/paused", "o/obs", "o/new"]) {
      expect(needsPreview(stored, repo, switchedState(stored, repo, true))).toBe(false);
      expect(needsPreview(stored, repo, switchedState(stored, repo, false))).toBe(false);
    }
  });
});

describe("planBulk", () => {
  const repos = ["o/off", "o/paused", "o/obs", "o/new"];

  it("switches every repo on with the level it had, in one disabled_repos change", () => {
    const plan = planBulk(off, stored, "a1", repos, "on");
    expect(plan.rules).toEqual([]);
    expect(plan.disabled).toEqual([]);
    expect(plan.needsPreview).toEqual([]);
  });

  it("switches off without touching the stored rules", () => {
    const plan = planBulk(off, stored, "a1", ["o/off", "o/obs", "o/obs"], "off");
    expect(plan.rules).toEqual([]);
    expect(plan.disabled).toEqual([...off, { account_id: "a1", full_name: "o/obs" }]);
  });

  it("leaves repos that would start writing to the per-repo preview", () => {
    const plan = planBulk(off, stored, "a1", repos, "active");
    expect(plan.needsPreview).toEqual(["o/obs", "o/new"]);
    expect(plan.rules).toEqual([{ repo: "o/paused", rule: "active" }]);
    // o/off already writes, so it is switched on again and activated without a preview.
    expect(plan.disabled).toEqual([]);
  });

  it("pauses and observes without a preview, writing only changed rules", () => {
    expect(planBulk([], stored, "a1", repos, "paused").rules).toEqual([
      { repo: "o/off", rule: "paused" },
    ]);
    const observed = planBulk([], stored, "a1", repos, "observed");
    expect(observed.rules).toEqual([
      { repo: "o/off", rule: "observed" },
      { repo: "o/paused", rule: "observed" },
    ]);
    expect(observed.disabled).toBeNull();
  });
});

describe("bulk bar wording (#1347)", () => {
  it("buttons name the action, the note names the resulting state and count", () => {
    setLanguage("de");
    expect(BULK_ACTIONS.map((a) => t(a.label))).toEqual(["Autopilot einschalten", "Pausieren"]);
    expect(tp(bulkDoneKey("paused"), 1)).toBe("1 Repo pausiert");
    expect(tp(bulkDoneKey("paused"), 3)).toBe("3 Repos pausiert");
    expect(tp(bulkDoneKey("active"), 2)).toBe("Autopilot für 2 Repos eingeschaltet");
    setLanguage("en");
    expect(BULK_ACTIONS.map((a) => t(a.label))).toEqual(["Turn autopilot on", "Pause"]);
    expect(tp(bulkDoneKey("paused"), 1)).toBe("1 repo paused");
    expect(tp(bulkDoneKey("active"), 1)).toBe("Autopilot turned on for 1 repo");
    // A button never reads like the state label of a row.
    for (const { label } of BULK_ACTIONS) {
      expect(t(label)).not.toBe(t("settings.repoStatePaused"));
      expect(t(label)).not.toBe(t("settings.repoAutopilotOn"));
    }
  });
});

describe("repoOwners", () => {
  it("lists each owner once in first-seen order", () => {
    expect(repoOwners(["b/x", "a/y", "b/z"])).toEqual(["b", "a"]);
  });
});

describe("autopilotTarget (#877)", () => {
  it("maps every former state onto the one switch", () => {
    const states: readonly RepoState[] = ["active", "paused", "observed", "off"];
    expect(states.map((s) => autopilotTarget(s, true))).toEqual([
      "active",
      "active",
      "active",
      "active",
    ]);
    // Off pauses a repo that worked; one that never worked (observed) or a hidden one stays.
    expect(states.map((s) => autopilotTarget(s, false))).toEqual([
      "paused",
      "paused",
      "observed",
      "off",
    ]);
  });
});

describe("goneRepos", () => {
  const disabled = [
    { account_id: "a", full_name: "o/hidden-gone" },
    { account_id: "a", full_name: "o/hidden" },
    { account_id: "b", full_name: "o/other-account" },
  ];

  it("keeps repos with settings that the forge no longer lists", () => {
    const stored: Record<string, RepoState> = { "o/active": "active", "O/Deleted": "paused" };
    expect(goneRepos(["o/active", "o/hidden"], stored, disabled, "a")).toEqual([
      "O/Deleted",
      "o/hidden-gone",
    ]);
  });

  it("has none while the listing holds every stored repo, whatever the case", () => {
    expect(
      goneRepos(["O/ACTIVE", "o/hidden", "o/hidden-gone"], { "o/active": "active" }, disabled, "a"),
    ).toEqual([]);
  });
});
