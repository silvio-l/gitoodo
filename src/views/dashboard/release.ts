// Release planning view (#310): turns the `release_status` report, or the error of fetching it,
// into what the view shows. Pure, so grouping, progress and ordering are tested without the UI.

import type {
  ClosedRelease,
  IssueModel,
  PlannedRelease,
  ReleaseFocus,
  ReleaseItem,
  ReleaseItemState,
  ReleaseReport,
} from "../../core/types";
import { orchestratorFailure, type OrchestratorFailure } from "./orchestrator";
import { isMember } from "./releaseMembers";

/** Display order of the item states; the backend sorts the same way. */
const RELEASE_STATE_ORDER: readonly ReleaseItemState[] = [
  "open",
  "in-progress",
  "merged",
  "closed",
];

/**
 * Progress of one repo's release: finished members (merged or closed) of all members. Issues the
 * release only pulls in (#1530) never count.
 */
export interface ReleaseProgress {
  readonly done: number;
  readonly total: number;
  /** Whole percent, 0 for an empty release. */
  readonly percent: number;
  /** Items per state, every state present (0 when none). */
  readonly counts: Readonly<Record<ReleaseItemState, number>>;
}

export interface ReleaseRepoView {
  readonly key: string;
  readonly accountId: string;
  readonly fullName: string;
  readonly items: readonly ReleaseItem[];
  readonly progress: ReleaseProgress;
  /** The open releases, next first (rule 6); absent or empty while none has a version. */
  readonly releases?: readonly PlannedRelease[];
  /** The autopilot's release focus (#1442); absent from cores before it. */
  readonly focus?: ReleaseFocus;
  /** The closed releases, highest version first (#1419), listed on demand. */
  readonly closed?: readonly ClosedRelease[];
  /**
   * The open issues in no release, from the board ("Ohne Release", `withLoose`); absent while the
   * board does not know them yet.
   */
  readonly loose?: readonly ReleaseItem[];
  /**
   * The repo has no autopilot (observed or paused nowhere): it is listed like every repo of the
   * sidebar, with its releases and issues, but without the autopilot's focus, "aktiv" mark and
   * notes (docs/orchestrator/release.md, "Which repositories").
   */
  readonly autopilotOff?: true;
  /** The repo's autopilot is turned on in settings, but currently paused (#2412). */
  readonly autopilotPaused?: true;
  /** The repo's open issues from the report, for a repo the board does not show (no autopilot). */
  readonly issues?: readonly IssueModel[];
}

export type ReleaseViewState =
  | { readonly kind: "loading" }
  /** The classifier's first poll still runs; the release status follows (#337). */
  | { readonly kind: "busy" }
  | { readonly kind: "error"; readonly reason: OrchestratorFailure }
  | { readonly kind: "empty"; readonly polledAt: string | null }
  | {
      readonly kind: "ready";
      readonly polledAt: string | null;
      readonly repos: readonly ReleaseRepoView[];
    };

/** `release_status` fails exactly like `orchestrator_read_model`, which it builds on. */
export function releaseFailure(err: unknown): OrchestratorFailure {
  return orchestratorFailure(err);
}

/**
 * The one status line the release section shows besides its content (#337): `loading` before the
 * first answer, `busy` while the classifier cannot answer yet (the refresh button is the retry),
 * `unavailable` when the board above already names the same failure, `error` for the error bar.
 * `retrying`: the failure is still retried during the start (#1692) and is not shown yet.
 */
export type ReleaseNotice = "loading" | "busy" | "unavailable" | "error" | null;

export function releaseNotice(
  view: ReleaseViewState,
  failure: OrchestratorFailure | null,
  viewFailure: OrchestratorFailure | null,
  retrying = false,
): ReleaseNotice {
  // Still retried during the start (#1692): loading, never "not reachable" meanwhile.
  if (retrying && failure !== null && failure !== "busy") {
    return view.kind === "loading" ? "loading" : null;
  }
  if (failure === "busy") return "busy";
  if (failure !== null) return failure === viewFailure ? "unavailable" : "error";
  if (view.kind === "loading") return "loading";
  if (view.kind === "busy") return "busy";
  return null;
}

/** What the release view shows: its fresh state, or the releases from earlier with their time. */
export interface ShownReleases {
  readonly view: ReleaseViewState;
  /** Epoch ms the shown releases were read, while they are the ones from earlier; else `null`. */
  readonly earlierAt: number | null;
}

/**
 * The releases from earlier (#1694) stand in until the first fresh report of this session shows
 * something: while it still loads or the classifier's first poll runs. An error keeps them too.
 */
export function shownReleases(
  fresh: ReleaseViewState,
  earlier: { readonly at: number; readonly report: ReleaseReport } | null,
): ShownReleases {
  const waiting = fresh.kind === "loading" || fresh.kind === "busy" || fresh.kind === "error";
  if (earlier === null || !waiting) return { view: fresh, earlierAt: null };
  const view = releaseViewState(earlier.report);
  return view.kind === "ready" ? { view, earlierAt: earlier.at } : { view: fresh, earlierAt: null };
}

/** Whether an item counts as finished for the progress. */
export function isDone(state: ReleaseItemState): boolean {
  return state === "merged" || state === "closed";
}

export function releaseProgress(items: readonly ReleaseItem[]): ReleaseProgress {
  const counts: Record<ReleaseItemState, number> = {
    open: 0,
    "in-progress": 0,
    merged: 0,
    closed: 0,
  };
  let total = 0;
  for (const item of items) {
    if (!isMember(item)) continue;
    counts[item.state] += 1;
    total += 1;
  }
  const done = counts.merged + counts.closed;
  return { done, total, percent: total === 0 ? 0 : Math.round((done / total) * 100), counts };
}

/**
 * The open items the list shows under their member but the progress leaves out (#1824): parts
 * and blockers of another release or none. The summary names them, so rows and counts add up.
 */
export function openOutside(items: readonly ReleaseItem[]): number {
  return items.filter((item) => !isMember(item) && !isDone(item.state)).length;
}

function byStateThenNumber(a: ReleaseItem, b: ReleaseItem): number {
  return (
    RELEASE_STATE_ORDER.indexOf(a.state) - RELEASE_STATE_ORDER.indexOf(b.state) ||
    a.number - b.number
  );
}

/**
 * Repos with release planning on, with or without autopilot, by name, each with its items ordered open, in progress, merged,
 * closed and then by number; `empty` when no repo plans a release; `busy` while the classifier's
 * first poll runs (no `polled_at` and no repo yet).
 */
export function releaseViewState(report: ReleaseReport): ReleaseViewState {
  const polledAt = report.polled_at ?? null;
  if (polledAt === null && report.repos.length === 0) return { kind: "busy" };
  const repos = report.repos
    .filter((repo) => repo.release.enabled)
    .map((repo): ReleaseRepoView => {
      const items = [...repo.release.items].sort(byStateThenNumber);
      return {
        key: `${repo.account_id}/${repo.full_name}`,
        accountId: repo.account_id,
        fullName: repo.full_name,
        items,
        progress: releaseProgress(items),
        ...(repo.release.releases === undefined || repo.release.releases.length === 0
          ? {}
          : { releases: repo.release.releases }),
        ...(repo.release.focus === undefined ? {} : { focus: repo.release.focus }),
        ...(repo.release.closed === undefined || repo.release.closed.length === 0
          ? {}
          : { closed: repo.release.closed }),
        ...(repo.state === "observed" || repo.state === "off" ? { autopilotOff: true } : {}),
        ...(repo.state === "paused" ? { autopilotPaused: true } : {}),
        ...(repo.issues === undefined ? {} : { issues: repo.issues }),
      };
    })
    .sort((a, b) => a.fullName.localeCompare(b.fullName) || a.key.localeCompare(b.key));
  return repos.length === 0 ? { kind: "empty", polledAt } : { kind: "ready", polledAt, repos };
}
