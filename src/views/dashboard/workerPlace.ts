// How a worker's place reads in a row: "runs here", "runs on pc840", or that the issue is
// labelled "in progress" but nobody works on it (#337).

import { LOCAL_HOST, leaseElsewhere } from "../../core/lease";
import type { IssueModel } from "../../core/types";
import { t } from "../../i18n";
import { orphanCause, type WorkerPlace } from "./boardPages";
import { ORPHAN_CAUSE_KEY } from "./orphans";

/** The place alone, for a fact under "In Arbeit bei" (no "runs on" in front, #1103). */
function workerPlaceValue(place: WorkerPlace): string {
  return place.kind === "here" ? t("board.sheetWorkerHere") : place.host;
}

function workerPlaceText(place: WorkerPlace): string {
  switch (place.kind) {
    case "here":
      return t("board.workerHere");
    case "machine":
      return t("board.workerOn", { host: place.host });
  }
}

/** Where a worker of this dispatcher runs: `local` is this machine. */
function runningPlace(host: string): WorkerPlace {
  return host === LOCAL_HOST ? { kind: "here" } : { kind: "machine", host };
}

/**
 * The worker line of an issue: where this dispatcher's worker runs (`runsOn`, its host), which
 * known machine a lease in force names, that the issue is orphaned (labelled "in progress",
 * nobody works on it), or `null` for none of these.
 */
export function workerNote(
  issue: IssueModel,
  runsOn: string | undefined,
  now: number,
): { readonly text: string; readonly value: string; readonly stale: boolean } | null {
  if (runsOn !== undefined) {
    const place = runningPlace(runsOn);
    return { text: workerPlaceText(place), value: workerPlaceValue(place), stale: false };
  }
  const machine = leaseElsewhere(issue.lease, now);
  if (machine !== null)
    return {
      text: workerPlaceText({ kind: "machine", host: machine }),
      value: machine,
      stale: false,
    };
  if (issue.readiness === "in-progress") {
    const cause = t(ORPHAN_CAUSE_KEY[orphanCause(issue, now)]);
    return {
      text: t("board.orphanNote"),
      value: `${t("board.orphanNote")} (${cause})`,
      stale: true,
    };
  }
  return null;
}
