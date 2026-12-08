// Subpages of "All repositories" (#729, #880, #933) and the work the sessions page lists. Each
// section lives on exactly one subpage. Orchestrator mode keeps only the pages a user acts on:
// Sessions (the default), Issues and Release; what was unique on "In progress", "Activity" and
// "Control" moved to the Issues quick filters, the pull request rows and the status page. The
// statistics are the app's start page, not a subpage. Pure model: no markup, no i18n calls.

import type { IssueModel, RepoModel } from "../../core/types";
import type { MessageKey } from "../../i18n";
import type { BoardPage } from "../../state/router";
import { LOCAL_HOST, leaseElsewhere, leaseHolds } from "../../core/lease";
import { workerKey } from "./terminal";

export type BoardMode = "direct" | "orchestrator";

/** The subpages each mode shows, in navigation order; the first is the default. */
export const BOARD_PAGES: Readonly<Record<BoardMode, readonly BoardPage[]>> = {
  direct: ["now", "work", "pulls"],
  // "All repositories" (#880, #933, #2364): sessions, issues, release and worker-slot distribution.
  orchestrator: ["sessions", "work", "release", "distribution"],
};

/** The subpage to show: the remembered one if this mode has it, else the default. */
export function shownBoardPage(page: BoardPage, mode: BoardMode): BoardPage {
  const pages = BOARD_PAGES[mode];
  return pages.includes(page) ? page : (pages[0] ?? "work");
}

export const BOARD_PAGE_LABEL: Readonly<Record<BoardPage, MessageKey>> = {
  sessions: "workers.repoSessions",
  now: "board.pageNow",
  work: "board.pageWork",
  pulls: "board.pagePulls",
  release: "board.pageRelease",
  distribution: "weight.pageTitle",
};

/** One short line under the subpage heading; the long explanations live in the help (?). */
export const BOARD_PAGE_HINT: Readonly<Record<BoardPage, MessageKey>> = {
  sessions: "workers.pageHint",
  // Direct mode only: what needs you and what moves.
  now: "board.pageNowDirectHint",
  work: "board.pageWorkHint",
  pulls: "board.pagePullsHint",
  release: "board.releaseHint",
  distribution: "weight.pageHint",
};

/**
 * Where a worker runs: `here` on this machine, `machine` on a named worker machine (one of this
 * dispatcher's, or the machine another dispatcher's lease names). A lease that names no known
 * machine is no worker anywhere (#337); see [`Orphan`].
 */
export type WorkerPlace =
  { readonly kind: "here" } | { readonly kind: "machine"; readonly host: string };

/**
 * An issue in work: this dispatcher runs a worker for it (`live`), or another known machine
 * holds it with a lease in force (`leaseElsewhere`).
 */
interface BoardWorker {
  readonly key: string;
  readonly repo: RepoModel;
  readonly issue: IssueModel;
  /** The dispatcher runs it here, so its terminal can be opened. */
  readonly live: boolean;
  readonly place: WorkerPlace;
}

/**
 * Why an issue labelled "in progress" is orphaned (#337): `no_lease` (the label without any
 * lease, e.g. left by an older workflow), `expired` (its lease ran out), `ended` (this machine's
 * dispatcher took it, but no longer runs its worker: stopped or crashed) or `unknown` (a lease of
 * an unnamed machine that could be another install's own; resetting it is the user's call).
 */
export type OrphanCause = "no_lease" | "expired" | "ended" | "unknown";

/** An issue labelled "in progress" that no worker works on. */
export interface Orphan extends BoardIssue {
  readonly cause: OrphanCause;
}

/** What the workers work on, and the issues labelled "in progress" that nobody works on. */
export interface BoardWorkers {
  /** In work right now; live workers first, then by repo and number. */
  readonly working: readonly BoardWorker[];
  /**
   * Issues labelled "in progress" without a running worker or a lease of a known other machine:
   * orphaned, never counted as work and never dispatched again by themselves. By repo and number.
   */
  readonly orphans: readonly Orphan[];
}

function placeOf(host: string): WorkerPlace {
  return host === LOCAL_HOST ? { kind: "here" } : { kind: "machine", host };
}

export function orphanCause(issue: IssueModel, now: number): OrphanCause {
  const lease = issue.lease ?? null;
  if (lease === null) return "no_lease";
  if (!leaseHolds(lease, now)) return "expired";
  return lease.ours === true ? "ended" : "unknown";
}

const byRepoAndNumber = (a: BoardIssue, b: BoardIssue) =>
  a.repo.full_name.localeCompare(b.repo.full_name) || a.issue.number - b.issue.number;

/**
 * Splits the issues with a worker, a lease or the "in progress" label. `running` maps the keys
 * of the dispatcher's workers to their host; `now` is epoch ms. Only a live worker or a lease in
 * force of a known other machine counts as work; the label alone never does.
 */
export function boardWorkers(
  repos: readonly RepoModel[],
  running: ReadonlyMap<string, string>,
  now: number,
): BoardWorkers {
  const working: BoardWorker[] = [];
  const orphans: Orphan[] = [];
  for (const repo of repos) {
    for (const issue of repo.issues) {
      const key = workerKey(repo.account_id, repo.full_name, issue.number);
      const host = running.get(key);
      const machine = leaseElsewhere(issue.lease, now);
      if (host !== undefined) {
        working.push({ key, repo, issue, live: true, place: placeOf(host) });
      } else if (machine !== null) {
        working.push({ key, repo, issue, live: false, place: { kind: "machine", host: machine } });
      } else if (issue.readiness === "in-progress") {
        orphans.push({ key, repo, issue, cause: orphanCause(issue, now) });
      }
    }
  }
  working.sort((a, b) => Number(b.live) - Number(a.live) || byRepoAndNumber(a, b));
  orphans.sort(byRepoAndNumber);
  return { working, orphans };
}

/** An issue with the key its row uses. */
export interface BoardIssue {
  readonly key: string;
  readonly repo: RepoModel;
  readonly issue: IssueModel;
}
