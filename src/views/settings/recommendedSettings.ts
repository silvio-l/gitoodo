// The one list of recommended forge settings (#430). The readiness checklist shows its items and
// adopting or creating a repo applies their steps, so a setting is named in exactly one place.

import type { ReadinessItemId, SetupStepKind } from "../../core/api";

export interface RecommendedSetting {
  /** The checklist item that judges the setting. */
  readonly item: ReadinessItemId;
  /** The setup steps that bring it about; empty when only the user can change it. */
  readonly steps: readonly SetupStepKind[];
}

export const RECOMMENDED_SETTINGS: readonly RecommendedSetting[] = [
  { item: "token-permissions", steps: [] },
  { item: "target-branch", steps: [] },
  { item: "merge-styles", steps: ["merge-style"] },
  { item: "delete-branch-after-merge", steps: ["delete-branch-after-merge"] },
  // The workflow comes first: the check is required only where a job reports it.
  { item: "required-checks", steps: ["ci-workflow", "require-gate-check"] },
  { item: "branch-protection", steps: ["protect-base", "protect-release"] },
  // Recommendations against unchecked merges (#2387); none of them holds the autopilot. Pushes
  // past pull requests: a rule Gitoodo creates lets nobody push, and the setup closes an
  // existing one (Forgejo/Gitea). The checks below only the checklist offers, one at a time.
  { item: "base-push", steps: ["lock-base"] },
  { item: "review-check", steps: [] },
  { item: "approvals-check", steps: [] },
  { item: "labels", steps: ["labels"] },
  // The base branch rule against the autopilot's needs (#942): only the user changes these,
  // except the merge account's write access and, where the rule limits who may merge, the
  // allowlist entry of every account Gitoodo merges with (#2528), which the setup gives.
  { item: "merge-account", steps: ["merge-access"] },
  { item: "worker-push", steps: ["worker-access"] },
  { item: "reporting-checks", steps: [] },
  { item: "approvals", steps: [] },
];

/**
 * The steps that follow on a fresh repo: every recommended step, the CI workflow and its required
 * check only when asked for (without a job that reports it, a required check holds every merge),
 * and no release protection (a fresh repo has no release branch). The base branch is locked by
 * its new rule, so no separate step closes it. The merge account's access and the merge allowlist
 * are left out: the plan names them only where a separate merge account exists or the rule
 * limits who may merge.
 */
export function recommendedSteps(ci: boolean): readonly SetupStepKind[] {
  return RECOMMENDED_SETTINGS.flatMap((s) => s.steps).filter(
    (kind) =>
      kind !== "protect-release" &&
      kind !== "lock-base" &&
      kind !== "worker-access" &&
      kind !== "merge-access" &&
      (ci || (kind !== "ci-workflow" && kind !== "require-gate-check")),
  );
}

/** Checklist items in the order of the shared list; ids it does not know keep their place last. */
export function inRecommendedOrder<T extends { readonly id: ReadinessItemId }>(
  items: readonly T[],
): T[] {
  const rank = (id: ReadinessItemId) => {
    const at = RECOMMENDED_SETTINGS.findIndex((s) => s.item === id);
    return at < 0 ? RECOMMENDED_SETTINGS.length : at;
  };
  return [...items].sort((a, b) => rank(a.id) - rank(b.id));
}
