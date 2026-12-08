// Orchestrator setup inside the onboarding: one choice, one button, the same treatment for every
// repo picked in the step before (labels, switching on, local copy). Pure parts, table-tested.

import type { ServiceName, SetupStatus } from "../../core/api";
import type { RepoRef } from "../../core/types";
import { errorMessage } from "../quit/model";
import { repoEnabled } from "../settings/model";

/** One repo the setup treats. */
export interface SetupTarget {
  readonly account: string;
  readonly repo: string;
}

/** What failed for a repo, so the row can name the part. */
export type RepoPart = "labels" | "activate" | "clone";

export type RowState =
  | { readonly state: "waiting" }
  | { readonly state: "working" }
  | { readonly state: "done" }
  | { readonly state: "skipped" }
  /** This build cannot run the part (the store builds run no background services, #355). */
  | { readonly state: "unsupported" }
  | {
      readonly state: "failed";
      readonly part?: RepoPart;
      /** Why a background service row failed, in words the UI translates. */
      readonly cause?: ServiceCause;
      /** The service manager's own message (launchctl, systemctl, schtasks), behind "Details". */
      readonly detail?: string;
    };

/**
 * Why a background service is not running after the setup: the service manager refused to load
 * it, it is registered but does not answer, it is not registered, or it does not run.
 */
export type ServiceCause = "not_loaded" | "not_answering" | "not_installed" | "not_running";

/**
 * What the run does with a background service (#714): install it, leave one that is there, or
 * report that this build cannot run it, which is not "already there". A classifier that is
 * registered but does not answer (its agent was never loaded) is installed again, so "Try again"
 * repairs it instead of calling it "already there".
 */
export function serviceAction(status: {
  readonly services_supported: boolean;
  readonly service: "installed" | "missing" | "unsupported";
  readonly classifier?: object | null;
  readonly service_off?: boolean;
}): "install" | "present" | "unsupported" {
  if (!status.services_supported || status.service === "unsupported") return "unsupported";
  if (status.service === "missing") return "install";
  return status.classifier === null && status.service_off !== true ? "install" : "present";
}

/** A failed service call: which service it names and the service manager's words. */
export interface ServiceFailure {
  readonly service: ServiceName;
  readonly detail: string;
}

/**
 * The service a failed setup call names (`classifier: launchctl bootstrap …`, see
 * `setup_service_action`) and the rest of its message; installing the dispatcher also reloads
 * the classifier, so a failure there may belong to the classifier. Unnamed failures belong to
 * `fallback`, the service the call was for.
 */
export function serviceFailure(error: unknown, fallback: ServiceName): ServiceFailure {
  const message = errorMessage(error);
  const named = /^(classifier|dispatcher): ([\s\S]*)$/.exec(message);
  if (named?.[1] === "classifier" || named?.[1] === "dispatcher") {
    return { service: named[1], detail: named[2] ?? "" };
  }
  return { service: fallback, detail: message };
}

/** Plain-words cause of a service manager message. */
function causeOf(detail: string): ServiceCause {
  if (detail.includes("did not answer in time")) return "not_answering";
  if (/not installed|not registered/.test(detail)) return "not_installed";
  if (/launchctl|systemctl|schtasks|Bootstrap failed/.test(detail)) return "not_loaded";
  return "not_running";
}

/** The fields of the setup checks a service row is read from. */
type ServiceStatus = Pick<
  SetupStatus,
  "services_supported" | "service" | "classifier" | "dispatcher_service" | "dispatcher_running"
>;

/**
 * The row of a background service once the run is over, read from the service's real state
 * rather than from which call failed: the classifier row is "done" while the classifier answers,
 * the dispatcher row while the dispatcher runs. A failure names its cause and keeps the service
 * manager's message (`failure`) for the details. `ran` is the row the run itself set; it stays
 * when the checks could not be read, the build has no such service, or the part was skipped and
 * the service runs.
 */
export function serviceRow(
  service: ServiceName,
  status: ServiceStatus | null,
  failure: ServiceFailure | undefined,
  ran: RowState | undefined,
): RowState {
  const detail = failure?.service === service ? failure.detail : undefined;
  const failed = (cause: ServiceCause): RowState => ({
    state: "failed",
    cause: detail === undefined ? cause : causeOf(detail),
    ...(detail === undefined || detail === "" ? {} : { detail }),
  });
  if (ran?.state === "unsupported") return ran;
  if (status === null) {
    return detail === undefined ? (ran ?? { state: "waiting" }) : failed("not_running");
  }
  const registration = service === "classifier" ? status.service : status.dispatcher_service;
  if (!status.services_supported || registration === "unsupported") {
    return ran ?? { state: "unsupported" };
  }
  const up = service === "classifier" ? status.classifier !== null : status.dispatcher_running;
  if (up) return ran?.state === "skipped" ? ran : { state: "done" };
  if (registration === "missing") return failed("not_installed");
  return failed(service === "classifier" ? "not_answering" : "not_running");
}

/** Repos of one account, or why they could not be read (the error as the core sent it). */
export type AccountRepos =
  | { readonly account: string; readonly repos: readonly string[] }
  | { readonly account: string; readonly error: unknown };

/**
 * The targets once every account's repos were read, or the accounts that failed with their
 * error (#714), so the step names the cause per account instead of one generic sentence.
 */
export function loadTargets(
  results: readonly AccountRepos[],
  disabled: readonly RepoRef[],
):
  | { readonly kind: "targets"; readonly targets: SetupTarget[] }
  | {
      readonly kind: "failed";
      readonly failures: readonly { readonly account: string; readonly error: unknown }[];
    } {
  const failures = results.flatMap((r) =>
    "error" in r ? [{ account: r.account, error: r.error }] : [],
  );
  if (failures.length > 0) return { kind: "failed", failures };
  const lists = results.flatMap((r) => ("repos" in r ? [r] : []));
  return { kind: "targets", targets: setupTargets(lists, disabled) };
}

/** The machine-wide parts, in the order they run. */
export const SYSTEM_PARTS = ["service", "keychain", "skill", "dispatcher"] as const;
export type SystemPart = (typeof SYSTEM_PARTS)[number];

/** Every repo of the listed accounts the user left switched on in the repo step. */
export function setupTargets(
  lists: readonly { readonly account: string; readonly repos: readonly string[] }[],
  disabled: readonly RepoRef[],
): SetupTarget[] {
  return lists.flatMap(({ account, repos }) =>
    repos.filter((repo) => repoEnabled(disabled, account, repo)).map((repo) => ({ account, repo })),
  );
}

export function targetKey(target: SetupTarget): string {
  return `${target.account}/${target.repo}`;
}

/** Counts for the summary line. */
export function tally(rows: Readonly<Record<string, RowState>>): {
  readonly done: number;
  readonly failed: number;
} {
  let done = 0;
  let failed = 0;
  for (const row of Object.values(rows)) {
    if (row.state === "done" || row.state === "skipped") done++;
    else if (row.state === "failed") failed++;
  }
  return { done, failed };
}

/** Share of the repos already handled (set up, skipped or failed), 0-100, for the progress bar. */
export function setupPercent(rows: Readonly<Record<string, RowState>>, total: number): number {
  if (total <= 0) return 100;
  const { done, failed } = tally(rows);
  return Math.min(100, Math.round(((done + failed) * 100) / total));
}

/** Targets a retry runs again: the failed ones, or all when none ran yet. */
export function retryTargets(
  targets: readonly SetupTarget[],
  rows: Readonly<Record<string, RowState>>,
): SetupTarget[] {
  const failed = targets.filter((t) => rows[targetKey(t)]?.state === "failed");
  return failed.length > 0 ? failed : [...targets];
}
