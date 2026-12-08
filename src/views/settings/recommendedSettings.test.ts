import { describe, expect, it } from "vitest";
import type { ReadinessItemId, SetupStepKind } from "../../core/api";
import { inRecommendedOrder, RECOMMENDED_SETTINGS, recommendedSteps } from "./recommendedSettings";

const ITEMS: readonly ReadinessItemId[] = [
  "token-permissions",
  "target-branch",
  "merge-styles",
  "delete-branch-after-merge",
  "branch-protection",
  "required-checks",
  "labels",
  "merge-account",
  "worker-push",
  "reporting-checks",
  "approvals",
  "base-push",
  "review-check",
  "approvals-check",
];
const PROFILE_STEPS: readonly SetupStepKind[] = [
  "merge-style",
  "delete-branch-after-merge",
  "require-gate-check",
  "protect-base",
  "lock-base",
  "protect-release",
  "labels",
  "ci-workflow",
  "worker-access",
  "merge-access",
];

describe("recommended settings", () => {
  it("names every checklist item and every profile step exactly once", () => {
    expect([...RECOMMENDED_SETTINGS.map((s) => s.item)].sort()).toEqual([...ITEMS].sort());
    const steps = RECOMMENDED_SETTINGS.flatMap((s) => s.steps);
    expect([...steps].sort()).toEqual([...PROFILE_STEPS].sort());
  });

  it("follows a fresh repo with the profile, without release protection, CI only on request", () => {
    // Without the workflow nothing reports the gate check: it is not required either.
    expect(recommendedSteps(false)).toEqual([
      "merge-style",
      "delete-branch-after-merge",
      "protect-base",
      "labels",
    ]);
    // The workflow comes before the check it reports.
    expect(recommendedSteps(true)).toEqual([
      "merge-style",
      "delete-branch-after-merge",
      "ci-workflow",
      "require-gate-check",
      "protect-base",
      "labels",
    ]);
    // A new rule lets nobody push already: no separate lock.
    expect(recommendedSteps(true)).not.toContain("lock-base");
    expect(recommendedSteps(true)).not.toContain("protect-release");
    // Only the plan names the merge account's access, where there is a separate one.
    expect(recommendedSteps(true)).not.toContain("worker-access");
    expect(recommendedSteps(true)).not.toContain("merge-access");
  });

  it("orders checklist items like the shared list", () => {
    const sorted = inRecommendedOrder([...ITEMS].reverse().map((id) => ({ id })));
    expect(sorted.map((i) => i.id)).toEqual(RECOMMENDED_SETTINGS.map((s) => s.item));
  });
});
