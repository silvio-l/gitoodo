// What the repository load does right now (#940, #1421): the phase, the step, the count, a slow
// repo and the latest failure. Pure: the load state goes in, the model comes out; the start
// dialog names its "Repositories" step with it (`StartDialog.tsx`).

import type { AccountConfig, SnapshotEvent } from "../core/types";
import type { LoadProgress, LoadState } from "./loading";

/** A repo read that takes longer than this is named as slow. */
export const SLOW_AFTER_MS = 5_000;

/** The start's phases, in order: accounts, repo lists, each repo's items, the questions. */
type LoadPhase = "accounts" | "lists" | "repos" | "questions";

/** What the card names as the current step. */
export type LoadStep =
  | { readonly kind: "accounts" }
  /** An account's repos are being listed; `account` is its label. */
  | { readonly kind: "list"; readonly account: string }
  /** Repos are being read; `more` others run alongside on other accounts. */
  | {
      readonly kind: "read";
      readonly repo: string;
      readonly pass: "questions" | "issues";
      readonly more: number;
    }
  /** Repos are being read, without word which (an older core). */
  | { readonly kind: "repos" }
  | { readonly kind: "questions" };

/** Something that went wrong while the rest goes on. */
type LoadFailure =
  | { readonly kind: "repo"; readonly repo: string }
  | { readonly kind: "account"; readonly account: string };

export interface PanelModel {
  readonly phase: LoadPhase;
  /** Repos to load; `null` while a list is not known (the bar then runs without a value). */
  readonly total: number | null;
  readonly done: number;
  readonly step: LoadStep;
  /** Short name of a repo whose read takes longer than {@link SLOW_AFTER_MS}. */
  readonly slow: string | null;
  /** The latest failure, if any; the rest keeps loading. */
  readonly failure: LoadFailure | null;
}

/** `owner/name` → `name`: short enough for "… antwortet langsam". */
export const shortName = (repo: string): string => repo.slice(repo.lastIndexOf("/") + 1);

export function panelModel(input: {
  readonly load: LoadState;
  readonly progress: LoadProgress;
  readonly accounts: readonly AccountConfig[];
  readonly snapshots: readonly SnapshotEvent[];
  readonly now: number;
}): PanelModel {
  const { load, progress, accounts, snapshots, now } = input;
  const label = (id: string) => accounts.find((a) => a.id === id)?.label ?? id;
  const waiting = [...(load.expected ?? [])].filter((a) => !load.answered.has(a));
  // The reads of the accounts still running, oldest first: the longest wait leads.
  const reads = waiting
    .map((a) => load.reading.get(a))
    .filter((r) => r !== undefined)
    .sort((a, b) => a.since - b.since);

  let phase: LoadPhase;
  let step: LoadStep;
  const unlisted = waiting.find((a) => !load.listed.has(a));
  if (load.expected === null) {
    phase = "accounts";
    step = { kind: "accounts" };
  } else if (progress.total === null && unlisted !== undefined && reads.length === 0) {
    phase = "lists";
    step = { kind: "list", account: label(unlisted) };
  } else if (reads.length > 0) {
    // Until every list is known the total is open: the lists phase is not over yet.
    phase = progress.total === null ? "lists" : "repos";
    const [first] = reads;
    step =
      first === undefined
        ? { kind: "repos" }
        : { kind: "read", repo: first.repo, pass: first.pass, more: reads.length - 1 };
  } else if (progress.total === null || progress.loaded < progress.total) {
    phase = progress.total === null ? "lists" : "repos";
    step =
      progress.total === null && unlisted !== undefined
        ? { kind: "list", account: label(unlisted) }
        : { kind: "repos" };
  } else {
    phase = "questions";
    step = { kind: "questions" };
  }

  const slowRead = reads.find((r) => now - r.since >= SLOW_AFTER_MS);
  // An account that answered with an error and nothing to show; the others go on.
  const failedAccount = snapshots.find(
    (s) => s.error !== null && s.synced && load.answered.has(s.account),
  );
  const lastRepo = load.failed.at(-1);
  let failure: LoadFailure | null = null;
  if (failedAccount !== undefined)
    failure = { kind: "account", account: label(failedAccount.account) };
  else if (lastRepo !== undefined) failure = { kind: "repo", repo: lastRepo.repo };

  return {
    phase,
    total: progress.total,
    done: progress.total === null ? progress.loaded : Math.min(progress.loaded, progress.total),
    step,
    slow: slowRead === undefined ? null : shortName(slowRead.repo),
    failure,
  };
}
