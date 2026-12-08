import { describe, expect, it } from "vitest";
import type { RepoWeight } from "../core/api";
import { repoOptions, repoStates, repoWeights, setRepoOptions, setRepoWeight } from "../core/api";
import { repoKey } from "../core/repoGroups";
import { browserPlatform } from "../platform/browser";
import { setPlatform } from "../platform/platform";
import { tauriPlatform } from "../platform/tauri";
import { buildDistribution } from "../views/dashboard/distribution";
import {
  applyWeightUpdates,
  groupWeightState,
  storedRepoWeights,
  weightOf,
  weightedShare,
} from "./repoWeight";

describe("repository precedence helpers (#2364)", () => {
  it("defaults absent repositories to normal", () => {
    const weights = new Map<string, RepoWeight>([
      ["a/o/high", "high"],
      ["a/o/low", "low"],
    ]);
    expect(weightOf(weights, "a/o/high")).toBe("high");
    expect(weightOf(weights, "a/o/low")).toBe("low");
    expect(weightOf(weights, "a/o/other")).toBe("normal");
  });

  it("reports empty, uniform and mixed group precedence states", () => {
    const weights = new Map<string, RepoWeight>([
      ["a/o/one", "high"],
      ["a/o/two", "high"],
      ["a/o/three", "low"],
    ]);
    expect(groupWeightState([], weights)).toBeNull();
    expect(groupWeightState(["a/o/one", "a/o/two"], weights)).toBe("high");
    expect(groupWeightState(["a/o/other1", "a/o/other2"], weights)).toBe("normal");
    expect(groupWeightState(["a/o/three"], weights)).toBe("low");
    expect(groupWeightState(["a/o/one", "a/o/three"], weights)).toBe("mixed");
    // A later-added repository defaults to normal and turns a uniform high group mixed.
    expect(groupWeightState(["a/o/one", "a/o/two", "a/o/new"], weights)).toBe("mixed");
  });

  it("computes weighted slot shares matching dispatch::fair::weighted_share", () => {
    // High (4) + Normal (2) + Low (1) = 7 units over 8 slots -> 4, 2, 1.
    expect(weightedShare(8, "high", 7)).toBe(4);
    expect(weightedShare(8, "normal", 7)).toBe(2);
    expect(weightedShare(8, "low", 7)).toBe(1);
    // Low keeps at least 1 slot when slots > 0.
    expect(weightedShare(4, "low", 20)).toBe(1);
    // Zero available slots yields 0.
    expect(weightedShare(0, "high", 4)).toBe(0);
  });

  it("applies weight deltas and drops normal back to default", () => {
    const start = new Map<string, RepoWeight>([["a/o/one", "high"]]);
    const updated = applyWeightUpdates(
      start,
      new Map<string, RepoWeight>([
        ["a/o/one", "normal"],
        ["a/o/two", "low"],
      ]),
    );
    expect([...updated.entries()]).toEqual([["a/o/two", "low"]]);
  });

  it("exposes demo sidebar arrows and distribution shares, and round-trips setRepoWeight", async () => {
    setPlatform(browserPlatform);
    try {
      const demo = await repoWeights("demo-forgejo");
      expect(Object.values(demo)).toContain("high");
      expect(Object.values(demo)).toContain("low");

      // Saving other repo options on a demo repo keeps its default demo weight intact.
      const highRepo = Object.entries(demo).find(([, w]) => w === "high")?.[0];
      expect(highRepo).toBeDefined();
      if (highRepo !== undefined) {
        const before = await repoOptions("demo-forgejo", highRepo);
        expect(before.weight).toBe("high");
        const saved = await setRepoOptions(
          "demo-forgejo",
          highRepo,
          "silvio",
          before.releases,
          before.label_spec_link,
        );
        expect(saved.outcome).toBe("saved");
        if (saved.outcome === "saved") expect(saved.options.weight).toBe("high");
      }

      const states = await repoStates("demo-forgejo");
      const demoRepos = Object.entries(states).map(([fullName, state]) => ({
        key: repoKey("demo-forgejo", fullName),
        account: "demo-forgejo",
        fullName,
        state,
      }));
      const demoMap = await storedRepoWeights(["demo-forgejo"]);
      const rows = buildDistribution(demoRepos, demoMap, 8, new Set(demoRepos.map((r) => r.key)));
      expect(rows.some((r) => r.weight === "high")).toBe(true);
      expect(rows.some((r) => r.weight === "normal")).toBe(true);
      expect(rows.some((r) => r.weight === "low")).toBe(true);
      expect(rows.every((r) => r.share >= 1)).toBe(true);

      await setRepoWeight("acc-test", "owner/one", "high");
      await setRepoWeight("acc-test", "owner/two", "low");
      const stored = await storedRepoWeights(["acc-test"]);
      expect(stored.get("acc-test/owner/one")).toBe("high");
      expect(stored.get("acc-test/owner/two")).toBe("low");

      await setRepoWeight("acc-test", "owner/one", "normal");
      const after = await storedRepoWeights(["acc-test"]);
      expect(after.has("acc-test/owner/one")).toBe(false);
      expect(after.get("acc-test/owner/two")).toBe("low");
    } finally {
      setPlatform(tauriPlatform);
    }
  });
});
