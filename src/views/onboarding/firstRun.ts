// What a beginner needs right after the orchestrator setup (#337 first run): which repos Gitoodo
// works in (none until picked), how many workers run at once (small to start), and the live
// state of the first job: workers ready on this machine, issues released, a suggested issue to
// release. Pure parts, table-tested.

import type { DispatcherStatusReply, IssueModel, ReadModel } from "../../core/types";
import type { ReadinessItem } from "../../core/api";
import type { SetupTarget } from "./setupRun";
import { targetKey } from "./setupRun";

/** Workers at once a first run starts with: few, so a first mistake stays small. */
export const START_WORKERS = 2;

/**
 * The worker count the step proposes: the stored value, but at most {@link START_WORKERS}. A
 * value that is no whole number from 1 (unreadable settings) proposes the start value.
 */
export function proposedWorkers(stored: string | null | undefined): string {
  const value = Number((stored ?? "").trim());
  if (!Number.isInteger(value) || value < 1) return String(START_WORKERS);
  return String(Math.min(value, START_WORKERS));
}

/** Keys (`account/owner/repo`) of the targets whose stored state lets the dispatcher work. */
export function activeKeys(
  targets: readonly SetupTarget[],
  states: Readonly<Record<string, Readonly<Record<string, string>>>>,
): Set<string> {
  return new Set(
    targets.filter((t) => states[t.account]?.[t.repo] === "active").map((t) => targetKey(t)),
  );
}

/**
 * What the "work" step shows ticked: the ticks of an earlier visit in this session (going back
 * must not lose them, #362) as far as those repos are still listed, else the repos already
 * active.
 */
export function shownKeys(
  targets: readonly SetupTarget[],
  active: ReadonlySet<string>,
  earlier: ReadonlySet<string> | null,
): ReadonlySet<string> {
  if (earlier === null) return active;
  return new Set(targets.map((t) => targetKey(t)).filter((key) => earlier.has(key)));
}

/** Targets whose name or owner contains `needle` (case-insensitive); all for an empty needle. */
export function filterTargets(
  targets: readonly SetupTarget[],
  needle: string,
): readonly SetupTarget[] {
  const n = needle.trim().toLowerCase();
  return n === "" ? targets : targets.filter((t) => t.repo.toLowerCase().includes(n));
}

/** `chosen` with every target of `shown` switched on or off. */
export function setAll(
  chosen: ReadonlySet<string>,
  shown: readonly SetupTarget[],
  on: boolean,
): Set<string> {
  const next = new Set(chosen);
  for (const target of shown) {
    if (on) next.add(targetKey(target));
    else next.delete(targetKey(target));
  }
  return next;
}

/**
 * What the run does with a repo's state: switch it on (`adopt` for a repo that never wrote,
 * `active` for one that did), switch a previously writing repo back to read-only (`observe`), or
 * leave it. Repos left unpicked never start writing: no labels on issues, no questions, no work.
 */
export function stateAction(
  picked: boolean,
  stored: string | undefined,
): "adopt" | "active" | "observe" | "keep" {
  const writing = stored === "active" || stored === "paused";
  if (picked) return writing ? (stored === "active" ? "keep" : "active") : "adopt";
  return writing ? "observe" : "keep";
}

/** Counts of the label migration over all repos, for the summary after the run. */
export interface LabelTally {
  readonly renamed: number;
  readonly created: number;
  /** Legacy labels kept next to their new name: Gitoodo reads both, writes only the new one. */
  readonly kept: number;
}

export const NO_LABELS: LabelTally = { renamed: 0, created: 0, kept: 0 };

export function addLabels(sum: LabelTally, part: Partial<LabelTally>): LabelTally {
  return {
    renamed: sum.renamed + (part.renamed ?? 0),
    created: sum.created + (part.created ?? 0),
    kept: sum.kept + (part.kept ?? 0),
  };
}

/**
 * The merge style a repo needs instead of the configured one (#367, #383): the checklist's
 * fallback when the configured style is off, `null` when it fits or cannot be read.
 */
export function mergeFallback(items: readonly ReadinessItem[]): string | null {
  const item = items.find((i) => i.id === "merge-styles");
  if (item?.state !== "needs-change" || item.detail === null || item.detail === "") return null;
  return item.detail;
}

/**
 * The global style to preselect: the one style every checked repo needs instead of the
 * configured one, or `null` when the repos disagree or need nothing (each repo then gets its own
 * style, and the dispatcher still falls back per repo at merge time).
 */
export function commonFallback(
  fallbacks: readonly (string | null)[],
  checked: number,
): string | null {
  const needed = fallbacks.filter((f): f is string => f !== null);
  if (needed.length === 0 || needed.length !== checked) return null;
  return needed.every((f) => f === needed[0]) ? (needed[0] ?? null) : null;
}

/** A repo the read model knows, with its issues. */
interface RepoRef {
  readonly account_id: string;
  readonly full_name: string;
}

/** An issue the step offers to release: the best-scored one that waits for an approval. */
export interface Suggestion {
  readonly account: string;
  readonly repo: string;
  readonly issue: IssueModel;
}

const RELEASABLE = new Set(["needs-approval", "needs-clarification"]);

/** The issue to offer for "release": in an active repo, waiting only for a human's go. */
export function suggestIssue(model: ReadModel | null): Suggestion | null {
  let best: Suggestion | null = null;
  for (const repo of model?.repos ?? []) {
    if (repo.state !== "active") continue;
    for (const issue of repo.issues) {
      if (!RELEASABLE.has(issue.readiness)) continue;
      if (best === null || issue.score > best.issue.score) {
        best = { account: repo.account_id, repo: repo.full_name, issue };
      }
    }
  }
  return best;
}

/** Active repos of the read model, in its order. */
export function activeRepos(model: ReadModel | null): readonly RepoRef[] {
  return (model?.repos ?? []).filter((r) => r.state === "active");
}

/** Released issues (ready, not yet taken) in the active repos. */
export function readyCount(model: ReadModel | null): number {
  return (model?.repos ?? [])
    .filter((r) => r.state === "active")
    .reduce((n, r) => n + r.issues.filter((i) => i.readiness === "ready").length, 0);
}

/** The live state of the first job, in the order the step shows it. */
export type FirstState =
  /** No dispatcher answers: nothing can start yet. */
  | { readonly kind: "offline" }
  /** No repo is switched on: the dispatcher has nowhere to work. */
  | { readonly kind: "no_repo"; readonly free: number; readonly max: number }
  /** Workers wait for released issues. */
  | {
      readonly kind: "waiting";
      readonly free: number;
      readonly max: number;
      readonly ready: number;
      readonly repos: number;
    }
  /** Workers run (or released issues wait for a slot). */
  | {
      readonly kind: "working";
      readonly running: number;
      readonly max: number;
      readonly queued: number;
    };

export function firstState(
  reply: DispatcherStatusReply | null,
  model: ReadModel | null,
): FirstState {
  const status = reply?.state === "running" ? reply.status : null;
  if (status === null) return { kind: "offline" };
  const max = Math.max(status.max_workers, 1);
  const free = Math.max(max - status.workers, 0);
  const repos = activeRepos(model).length;
  if (status.workers > 0) {
    return { kind: "working", running: status.workers, max, queued: status.queued };
  }
  if (repos === 0) return { kind: "no_repo", free, max };
  return { kind: "waiting", free, max, ready: readyCount(model), repos };
}
