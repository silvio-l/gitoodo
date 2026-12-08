// Token rights per mode (#567), as the token wizard and the repo check show them. The core names
// the rights, their scopes and the lowest repository role (`token_rights_required`,
// `repo_rights_check`); this module only turns them into what the user ticks and changes.

import type { AppMode, ForgeKind, RightName, RightNeed, RightsMode } from "../../core/types";

/** The wizard's choice: plain answering needs only the base scopes, the others add rights. */
export type WizardMode = "questions" | RightsMode;

export const WIZARD_MODES: readonly WizardMode[] = ["questions", "direct", "orchestrator"];

/** Explanation key of each right (the core sends the same `rights.<right>` key). */
export const RIGHT_KEYS = {
  push: "rights.push",
  merge: "rights.merge",
  repo_settings: "rights.repo_settings",
  labels: "rights.labels",
  issues: "rights.issues",
  statuses: "rights.statuses",
  manage_repos: "rights.manage_repos",
} as const satisfies Record<RightName, string>;

/**
 * A scope in the words of the forge's token page. Forgejo and Gitea show categories with an
 * access level instead of scope names; GitHub and GitLab show the scope names themselves.
 */
export function scopeTerm(kind: ForgeKind, scope: string): string {
  if (kind !== "gitea") return scope;
  const match = /^(read|write):(.+)$/.exec(scope);
  if (match === null) return scope;
  const [, level, category] = match;
  return `${category ?? scope}: ${level === "write" ? "Read and write" : "Read"}`;
}

/** What to change for the missing rights: the scopes to tick (first of each, no duplicates) and the role. */
export interface RightsFix {
  readonly scopes: readonly string[];
  readonly role: "write" | "admin" | null;
}

export function rightsFix(missing: readonly RightNeed[]): RightsFix {
  const scopes: string[] = [];
  for (const need of missing) {
    const first = need.scopes[0];
    // Any one scope of a right suffices; one already listed for another right covers it too.
    if (first !== undefined && !need.scopes.some((s) => scopes.includes(s))) scopes.push(first);
  }
  const role =
    missing.length === 0 ? null : missing.some((m) => m.role === "admin") ? "admin" : "write";
  return { scopes, role };
}

/** The core's mode for a wizard choice; plain answering asks the core for nothing. */
export function rightsModeOf(mode: WizardMode): RightsMode | null {
  return mode === "questions" ? null : mode;
}

const MODE_RANK: Readonly<Record<WizardMode, number>> = {
  questions: 0,
  direct: 1,
  orchestrator: 2,
};

/**
 * Whether a confirmation of the token permissions given for `confirmedFor` still covers `mode`
 * (#732): each mode needs everything the one before it needs, and more.
 */
export function confirmCovers(confirmedFor: WizardMode | null, mode: WizardMode): boolean {
  return confirmedFor !== null && MODE_RANK[mode] <= MODE_RANK[confirmedFor];
}

/**
 * The wizard's preselected mode for the app's operating mode (#732): the orchestrator asks for its
 * rights, the direct mode for working directly. Without a stored mode the app runs direct.
 */
export function wizardModeFor(mode: AppMode | undefined): WizardMode {
  return mode === "orchestrator" ? "orchestrator" : "direct";
}
