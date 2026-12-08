// Questions in "Leitstand" (#237): only a compact signal. Questions are listed and answered in
// "Fragen an mich"; the Leitstand shows how many wait (the tray number) and marks the repo rows
// that have one.

import type { Counts, QuestionEntry, SnapshotEvent } from "../../core/types";
import { waitKind } from "../questions/tasks";

export interface QuestionSignal {
  /** Open questions, the same number as the core's `Counts.questions` (docs/counters.md). */
  readonly count: number;
  /** Open approvals of foreign contributions, counted apart (#705). */
  readonly approvals: number;
  /** Open tasks for the human (no question block), counted apart. */
  readonly tasks: number;
  /** Row keys (account, repo) with at least one open question. */
  readonly repos: ReadonlySet<string>;
}

/**
 * The count is the core's `Counts.questions`, the one source of tray and tab badge, so the three
 * never disagree: no heuristic and no Leitstand filter narrows it. Only before the first
 * counts arrive it is counted here by the same rule (all accounts, minus answered in the app).
 * Repo markers follow that rule too.
 */
export function questionSignal(
  counts: Counts | null,
  snapshots: readonly SnapshotEvent[],
  isAnswered: (account: string, entry: QuestionEntry) => boolean,
): QuestionSignal {
  const repos = new Set<string>();
  let open = 0;
  let approvals = 0;
  let tasks = 0;
  for (const snapshot of snapshots) {
    for (const entry of snapshot.questions) {
      if (isAnswered(snapshot.account, entry)) continue;
      const kind = waitKind(entry);
      if (kind === "approval") {
        approvals += 1;
        continue;
      }
      if (kind === "task") tasks += 1;
      else open += 1;
      repos.add(`${snapshot.account}\u0000${entry.repo}`);
    }
  }
  if (counts === null) return { count: open, approvals, tasks, repos };
  return {
    count: counts.questions,
    approvals: counts.approvals ?? 0,
    tasks: counts.tasks ?? 0,
    repos,
  };
}
