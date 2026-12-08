// Orchestration state of a repo (spec 13) and the decisions of the settings control. Pure logic.

import type { ActivationPreview, RepoRule, RepoState } from "../../core/api";
import type { RepoRef } from "../../core/types";
import type { MessageKey, PluralKey } from "../../i18n";
import { repoEnabled, setRepoEnabled } from "./model";

/** What a switched-on repo lets the orchestrator do (#522); "off" is the fetch switch. */
export type RepoLevel = Exclude<RepoState, "off">;

/** Order of the level control: least to most the orchestrator may do. */
export const REPO_LEVELS: readonly RepoLevel[] = ["observed", "paused", "active"];

/** The level a state shows in the settings, or null while the repo is switched off. */
export function repoLevel(state: RepoState): RepoLevel | null {
  return state === "off" ? null : state;
}

/**
 * The state the fetch switch leads to (#522): off, or back on with the level the repo had, so
 * switching a repo off and on again never changes what the orchestrator may do there.
 */
export function switchedState(
  stored: Readonly<Record<string, RepoState>>,
  repo: string,
  on: boolean,
): RepoState {
  if (!on) return "off";
  const kept = stored[repo];
  return kept === undefined || kept === "off" ? "observed" : kept;
}

/**
 * The one switch of a repo (#877): the autopilot is on (`active`) or paused. Switching it off
 * pauses a repo that worked; a repo that never worked stays as it is (it already starts nothing).
 * A hidden repo (`off`) stays hidden when switched off and is shown again when switched on.
 */
export function autopilotTarget(state: RepoState, on: boolean): RepoState {
  if (on) return "active";
  return state === "active" ? "paused" : state;
}

/**
 * The generic built-in rules (#347): every `RepoRule` but the former `follow_up_approval`, whose
 * place is the repository's Workers section now.
 */
export type GenericRule = Exclude<RepoRule, "follow_up_approval">;

/** Built-in rules (#347) in the order of the settings switches. */
export const REPO_RULES: readonly GenericRule[] = [
  "queue_care",
  "label_hygiene",
  "answer_detection",
  "sweep",
  "merge_gate",
  "milestones",
  "foreign_intake",
  "resolver",
  "overlap_wait",
];

export const writes = (state: RepoState | undefined): boolean =>
  state === "paused" || state === "active";

/** Mirrors `RepoState::resolve`: switched off wins, unlisted repos are observed. */
export function resolveRepoState(
  disabled: readonly RepoRef[],
  stored: Readonly<Record<string, RepoState>>,
  account: string,
  repo: string,
): RepoState {
  if (!repoEnabled(disabled, account, repo)) return "off";
  return stored[repo] ?? "observed";
}

/**
 * Whether switching to `next` needs the activation preview first: only when the orchestrator
 * starts writing to a repo whose stored rule never allowed writes. A repo switched off and on
 * again with a writing rule keeps its labels, so it goes without a preview.
 */
export function needsPreview(
  stored: Readonly<Record<string, RepoState>>,
  repo: string,
  next: RepoState,
): boolean {
  return writes(next) && !writes(stored[repo]);
}

/** What to store for a state change: the orchestration rule and the new `disabled_repos`. */
export interface RepoStatePlan {
  /** State for `orchestration.json`; `null` leaves the rule as it is (switching off). */
  readonly rule: Exclude<RepoState, "off"> | null;
  /** New `disabled_repos`, or `null` when they stay unchanged. */
  readonly disabled: RepoRef[] | null;
}

export function planRepoState(
  disabled: readonly RepoRef[],
  stored: Readonly<Record<string, RepoState>>,
  account: string,
  repo: string,
  next: RepoState,
): RepoStatePlan {
  const enabled = repoEnabled(disabled, account, repo);
  if (next === "off") {
    return {
      rule: null,
      disabled: enabled ? setRepoEnabled(disabled, account, repo, false) : null,
    };
  }
  const current = stored[repo] ?? "observed";
  return {
    rule: current === next ? null : next,
    disabled: enabled ? null : setRepoEnabled(disabled, account, repo, true),
  };
}

/** Whether the repo still holds legacy labels that the migration would rename (#467). */
export function hasLegacyLabels(preview: Pick<ActivationPreview, "mapped">): boolean {
  return preview.mapped.some((m) => m.rename);
}

/** A change applied to many repos at once (#569): switch on (keeping the level), off, or a level. */
export type BulkAction = "on" | RepoState;

/** What to store for a bulk change; repos that would first need the preview are left out. */
export interface BulkPlan {
  /** Orchestration rules to write, in the order of the selection. */
  readonly rules: readonly { readonly repo: string; readonly rule: RepoLevel }[];
  /** New `disabled_repos`, or `null` when they stay unchanged. */
  readonly disabled: RepoRef[] | null;
  /** Repos that would start writing: the activation preview has to run for each one alone. */
  readonly needsPreview: readonly string[];
}

/**
 * Plans one change for many repos of an account. A repo whose stored rule never allowed writes
 * is not switched to a writing level in bulk: the activation preview (spec 5.6) stays per repo.
 */
export function planBulk(
  disabled: readonly RepoRef[],
  stored: Readonly<Record<string, RepoState>>,
  account: string,
  repos: readonly string[],
  action: BulkAction,
): BulkPlan {
  const rules: { repo: string; rule: RepoLevel }[] = [];
  const preview: string[] = [];
  let next: readonly RepoRef[] = disabled;
  let changed = false;
  for (const repo of new Set(repos)) {
    const target = action === "on" ? switchedState(stored, repo, true) : action;
    if (needsPreview(stored, repo, target)) {
      preview.push(repo);
      continue;
    }
    const plan = planRepoState(next, stored, account, repo, target);
    if (plan.rule !== null) rules.push({ repo, rule: plan.rule });
    if (plan.disabled !== null) {
      next = plan.disabled;
      changed = true;
    }
  }
  return { rules, disabled: changed ? [...next] : null, needsPreview: preview };
}

/** An action of the bulk bar in the repo list: the autopilot on or paused (#877). */
export type BulkBarAction = "active" | "paused";

/**
 * The bulk bar's actions (#1347): each button names what it does (a verb, not the state it leads
 * to), and the note afterwards names the state the repos are in now.
 */
export const BULK_ACTIONS: readonly {
  readonly action: BulkBarAction;
  readonly label: MessageKey;
  readonly done: PluralKey;
}[] = [
  { action: "active", label: "settings.bulkActivate", done: "settings.bulkActivated" },
  { action: "paused", label: "settings.bulkPause", done: "settings.bulkPaused" },
];

/** The note text key for a finished bulk action. */
export function bulkDoneKey(action: BulkBarAction): PluralKey {
  return BULK_ACTIONS.find((a) => a.action === action)?.done ?? "settings.bulkPaused";
}

/** The owners (user or org) of the repos, in first-seen order; selecting one picks all its repos. */
export function repoOwners(repos: readonly string[]): string[] {
  return [...new Set(repos.map((r) => r.split("/")[0] ?? r))];
}

/**
 * Repos of `account` that the settings still hold (an orchestration state or switched off) but
 * the forge's last listing does not contain: deleted, renamed or no longer visible to the
 * token. They stay in the list, marked, so their settings are not lost to a temporary gap and the
 * user decides whether to remove them. Sorted case-insensitively.
 */
export function goneRepos(
  listed: readonly string[],
  stored: Readonly<Record<string, RepoState>>,
  disabled: readonly RepoRef[],
  account: string,
): string[] {
  const known = new Set(listed.map((r) => r.toLowerCase()));
  const held = [
    ...Object.keys(stored),
    ...disabled.filter((r) => r.account_id === account).map((r) => r.full_name),
  ];
  const gone = new Map<string, string>();
  for (const repo of held) {
    const key = repo.toLowerCase();
    if (!known.has(key) && !gone.has(key)) gone.set(key, repo);
  }
  return [...gone.values()].sort((a, b) => a.toLowerCase().localeCompare(b.toLowerCase()));
}
