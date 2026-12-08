// Where an issue stands with the autopilot, for the line under the sheet's title: its place in
// the queue, "just created" until the classifier has read it, or that the paused autopilot will
// not start it. Nothing where the user has nothing to wait for or decide.

import { t } from "../../i18n";
import type { RepoModel } from "../../core/types";
import { partitionQueue, repoQueue } from "../dashboard/workerGrid";
import { itemStub } from "./itemThread";
import type { RepoItem } from "./repoItems";

export type Standing =
  | { readonly kind: "queued"; readonly place: number; readonly count: number }
  | { readonly kind: "intake" }
  | { readonly kind: "paused" };

/** An issue created from the app (#882) that the sync may not have read yet. */
export interface NewTask {
  readonly account: string;
  readonly repo: string;
  readonly number: number;
  readonly title: string;
  readonly url: string;
  /** Epoch ms of the creation. */
  readonly at: number;
}

/**
 * The standing of issue `number` of `account`/`repo`. `created`: the user just made it here,
 * so it is new even before the read model knows it.
 */
export function itemStanding(
  readModel: readonly RepoModel[],
  scope: { readonly account: string; readonly repo: string },
  number: number,
  created: boolean,
): Standing | null {
  const model = readModel.find((m) => m.account_id === scope.account && m.full_name === scope.repo);
  if (model === undefined) return created ? { kind: "intake" } : null;
  // Without the orchestrator no autopilot takes it; the label is all there is.
  if (model.state === "off" || model.state === "observed") return null;
  const issue = model.issues.find((i) => i.number === number);
  const ready = issue?.readiness === "ready" && (issue.lease ?? null) === null;
  if (model.state === "paused") return ready || created ? { kind: "paused" } : null;
  if (ready) {
    const next = partitionQueue(repoQueue(readModel, scope)).next;
    const place = next.findIndex((e) => e.number === number);
    // Waiting for a machine: the queue says so in its own group.
    return place < 0 ? null : { kind: "queued", place: place + 1, count: next.length };
  }
  return created && issue === undefined ? { kind: "intake" } : null;
}

export function standingText(standing: Standing): string {
  switch (standing.kind) {
    case "queued":
      return t("repoItems.standingQueued", { place: standing.place, count: standing.count });
    case "intake":
      return t("repoItems.standingIntake");
    case "paused":
      return t("repoItems.standingPaused");
  }
}

/**
 * `items` with the issue the user just created on top until the sync lists it: the forge has it
 * (and counts it), so the list and its counts do too.
 */
export function withCreated(
  items: readonly RepoItem[],
  created: NewTask | null,
  scope: { readonly account: string; readonly repo: string },
): readonly RepoItem[] {
  if (
    created?.account !== scope.account ||
    created.repo !== scope.repo ||
    items.some((i) => i.id === `i:${String(created.number)}`)
  )
    return items;
  return [
    {
      ...itemStub(created.account, created.repo, created.number),
      title: created.title,
      url: created.url,
      status: "open",
      updated: created.at,
    },
    ...items,
  ];
}
