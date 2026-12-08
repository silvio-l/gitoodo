// What follows a completed release in the release view: the runs that just ended (the view reads
// the report and the milestones again then), and a repository whose autopilot the completion
// paused ("Danach: Autopilot anhalten"), which offers to start the next release.

import type { RepoState } from "../../core/api";
import { closedMilestone, type ReleaseRun, type RunStatus } from "../../core/releaseRun";
import type { PlannedRelease } from "../../core/types";

/** The status of every run by id, to tell which ones ended since the last read. */
export type RunStatuses = ReadonlyMap<string, RunStatus>;

/** The statuses of `runs`. */
export function runStatuses(runs: readonly ReleaseRun[]): RunStatuses {
  return new Map(runs.map((r) => [r.id, r.status]));
}

/** Whether a run that was pending or running at the last read (`before`) is done now. */
export function runEnded(before: RunStatuses, runs: readonly ReleaseRun[]): boolean {
  return runs.some((run) => {
    const was = before.get(run.id);
    return run.status === "done" && (was === "pending" || was === "running");
  });
}

/** A repository whose autopilot the completion of `version` paused. */
export interface PausedAfter {
  /** The version the completion closed, "1.5.5". */
  readonly version: string;
  /** The run of that completion. */
  readonly run: string;
}

/**
 * The repositories (`account/owner/name`) whose autopilot is paused because their newest
 * completed release paused it, with that release. Only while the milestone is closed and the
 * autopilot is still paused (`states`, the stored states); switched on again, the entry goes.
 * `runs` is every run, newest first.
 */
export function pausedAfter(
  runs: readonly ReleaseRun[],
  states: ReadonlyMap<string, RepoState>,
): ReadonlyMap<string, PausedAfter> {
  const out = new Map<string, PausedAfter>();
  const seen = new Set<string>();
  for (const run of runs) {
    const key = `${run.event.account}/${run.event.repo}`;
    if (seen.has(key)) continue;
    seen.add(key);
    if (run.event.paused_autopilot !== true || !closedMilestone(run)) continue;
    if (states.get(key) !== "paused") continue;
    out.set(key, { version: run.event.version, run: run.id });
  }
  return out;
}

/**
 * The release that becomes the next one once release `id` of `releases` (next first) is
 * completed: the first other open release, `null` when none is left (the autopilot then takes
 * every issue).
 */
export function nextAfter(releases: readonly PlannedRelease[], id: number): PlannedRelease | null {
  return releases.find((r) => r.id !== id) ?? null;
}
