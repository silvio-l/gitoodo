// Gitoodo's care of a person's pull request in the browser demo (#2378): the demo account has
// write access, so every open demo pull request can be handed over; a pull request the
// orchestrator opened is a worker's and is looked after anyway. A change keeps its labels in
// memory, and the item view reads them back with the thread, as after the forge took them.

import type { CareState, MergeBy } from "../../core/api";
import type { PullStatus } from "../../core/types";
import type { CommandArgs } from "../platform";

const CARE = "gitoodo:care";
const CARE_MERGE = "gitoodo:care-merge";

/** Labels changed through the care controls, by `account/repo#number`. */
const changed = new Map<string, readonly string[]>();

const keyOf = (account: string, repo: string, number: number) =>
  `${account}/${repo}#${String(number)}`;

/** The labels of a demo pull request, with the care controls' changes. */
export function demoPullLabels(
  account: string,
  repo: string,
  number: number,
  base: readonly string[],
): readonly string[] {
  return changed.get(keyOf(account, repo, number)) ?? base;
}

function orderOf(labels: readonly string[]): MergeBy | null {
  if (labels.includes(CARE_MERGE)) return "gitoodo";
  return labels.includes(CARE) ? "person" : null;
}

function stateOf(pull: PullStatus, labels: readonly string[]): CareState {
  const worker = pull.by_orchestrator === true;
  return {
    open: true,
    order: orderOf(labels),
    refusal: worker ? "worker_pull" : null,
    may_change: true,
    labels: [...labels],
    care_label: CARE,
  };
}

const CLOSED: CareState = {
  open: false,
  order: null,
  refusal: null,
  may_change: false,
  labels: [],
  care_label: CARE,
};

/** The handlers, reading the demo's open pull requests through `find`. */
export function pullCareHandlers(
  find: (account: string, repo: string, number: number) => PullStatus | undefined,
): Readonly<Record<string, (args: CommandArgs) => unknown>> {
  const read = (args: CommandArgs) => {
    const account = String(args["account"]);
    const repo = String(args["repo"]);
    const number = Number(args["number"]);
    const pull = find(account, repo, number);
    const labels =
      pull === undefined ? [] : demoPullLabels(account, repo, number, pull.labels ?? []);
    return { account, repo, number, pull, labels };
  };
  return {
    pull_care: (args): CareState => {
      const { pull, labels } = read(args);
      return pull === undefined ? CLOSED : stateOf(pull, labels);
    },
    set_pull_care: (args): CareState => {
      const { account, repo, number, pull, labels } = read(args);
      if (pull === undefined) throw new Error("the pull request is no longer open");
      const want = args["want"] === "gitoodo" || args["want"] === "person" ? args["want"] : null;
      if (want !== null && pull.by_orchestrator === true)
        throw new Error("Gitoodo does not take this pull request: worker_pull");
      const next = labels.filter((l) => l !== CARE && l !== CARE_MERGE);
      if (want !== null) next.push(want === "gitoodo" ? CARE_MERGE : CARE);
      changed.set(keyOf(account, repo, number), next);
      return stateOf(pull, next);
    },
  };
}
