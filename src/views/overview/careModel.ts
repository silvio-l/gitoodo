// Gitoodo's care of a person's pull request in the item view (#2374, #2378): what the sheet says
// about the order its labels carry and which actions it offers. Pure; the state comes from the
// core (`care_order::state`), and every action writes the same labels a person sets on the forge.
// Without an explicit choice the person merges.

import type { CareRefusal, CareState, MergeBy } from "../../core/api";
import type { OrphanMark } from "../../core/types";
import type { MessageKey } from "../../i18n";

/** The chip and its explanation for an orphaned pull request (#2604), in the row and the sheet. */
export const ORPHAN_TEXT: Readonly<
  Record<OrphanMark, { readonly label: MessageKey; readonly hint: MessageKey }>
> = {
  adopted: { label: "repoItems.orphanAdopted", hint: "repoItems.orphanAdoptedHint" },
  asked: { label: "repoItems.orphanAsked", hint: "repoItems.orphanAskedHint" },
  left: { label: "repoItems.orphanLeft", hint: "repoItems.orphanLeftHint" },
};

/** One button of the care controls. */
export type CareAction = "handOver" | "mergeByGitoodo" | "mergeByPerson" | "withdraw";

export interface CareView {
  /** The main line: handed over (and who merges), not handed over, or not possible. */
  readonly status: MessageKey;
  /** Why Gitoodo does not take it; `null` when nothing refuses it. */
  readonly reason: MessageKey | null;
  /** What the person may do; empty without write access. */
  readonly actions: readonly CareAction[];
  /** Before a handover: the explicit choice that Gitoodo merges (off by default). */
  readonly mergeChoice: boolean;
  /** Says that only a person with write access hands over or withdraws. */
  readonly rightsHint: boolean;
  /** What the dispatcher did with it as an orphaned pull request; `null` for none. */
  readonly orphan: { readonly label: MessageKey; readonly hint: MessageKey } | null;
}

const REASON: Readonly<Record<CareRefusal, MessageKey>> = {
  draft: "pullCare.reasonDraft",
  fork: "pullCare.reasonFork",
  unknown_author: "pullCare.reasonUnknownAuthor",
  no_write_access: "pullCare.reasonNoWriteAccess",
  author_gone: "pullCare.reasonAuthorGone",
  worker_pull: "pullCare.reasonWorkerPull",
};

/** What the sheet shows for `state`; `null` for a pull request that is no longer open. */
export function careView(state: CareState): CareView | null {
  if (!state.open) return null;
  const { order, refusal } = state;
  // A worker's own pull request: looked after anyway, nothing to hand over or withdraw.
  if (refusal === "worker_pull" && order === null) {
    return {
      status: "pullCare.workerPull",
      reason: null,
      actions: [],
      mergeChoice: false,
      rightsHint: false,
      orphan: null,
    };
  }
  let status: MessageKey;
  let actions: CareAction[];
  if (refusal !== null) {
    status = order === null ? "pullCare.notPossible" : "pullCare.labelRefused";
    // A label Gitoodo does not act on can still be taken off.
    actions = order === null ? [] : ["withdraw"];
  } else if (order === null) {
    status = "pullCare.notHanded";
    actions = ["handOver"];
  } else {
    status = order === "person" ? "pullCare.byPerson" : "pullCare.byGitoodo";
    actions = [order === "person" ? "mergeByGitoodo" : "mergeByPerson", "withdraw"];
  }
  const may = state.may_change;
  return {
    status,
    reason: refusal === null ? null : REASON[refusal],
    actions: may ? actions : [],
    mergeChoice: may && actions.includes("handOver"),
    rightsHint: !may && actions.length > 0,
    orphan: state.orphan === undefined ? null : ORPHAN_TEXT[state.orphan],
  };
}

/** The order `action` asks for; `gitoodoMerges` is the explicit choice before a handover. */
export function wantOf(action: CareAction, gitoodoMerges: boolean): MergeBy | null {
  switch (action) {
    case "handOver":
      return gitoodoMerges ? "gitoodo" : "person";
    case "mergeByGitoodo":
      return "gitoodo";
    case "mergeByPerson":
      return "person";
    case "withdraw":
      return null;
  }
}

/** The quiet confirmation once the forge took the change. */
export function doneKey(action: CareAction, gitoodoMerges: boolean): MessageKey {
  switch (action) {
    case "handOver":
      return gitoodoMerges ? "pullCare.doneHandedMerge" : "pullCare.doneHanded";
    case "mergeByGitoodo":
      return "pullCare.doneMergeByGitoodo";
    case "mergeByPerson":
      return "pullCare.doneMergeByPerson";
    case "withdraw":
      return "pullCare.doneWithdrawn";
  }
}

/** Button text of `action`. */
export const ACTION_KEY: Readonly<Record<CareAction, MessageKey>> = {
  handOver: "pullCare.handOver",
  mergeByGitoodo: "pullCare.mergeByGitoodo",
  mergeByPerson: "pullCare.mergeByPerson",
  withdraw: "pullCare.withdraw",
};
