// The setup check (#942): after a repo is added or its autopilot switched on, the base branch rule
// is read against what the autopilot needs. Pure; SetupCheckNotice.tsx renders it.

import type { ReadinessItem, ReadinessItemId } from "../../core/api";
import type { ForgeKind } from "../../core/types";
import { readinessRows, type ReadinessRow } from "./readinessModel";

/** The checklist items about the base branch rule; the core leaves them out when unknown. */
const SETUP_ITEMS: ReadonlySet<ReadinessItemId> = new Set<ReadinessItemId>([
  "merge-account",
  "worker-push",
  "reporting-checks",
  "approvals",
]);

/** The rule items of `items` that need a change, in checklist order; empty when all fit. */
export function setupProblems(
  items: readonly ReadinessItem[],
  kind: ForgeKind,
  baseUrl: string,
  repo: string,
): ReadinessRow[] {
  return readinessRows(items, kind, baseUrl, repo).filter(
    (row) => SETUP_ITEMS.has(row.id) && row.tone === "needs-change",
  );
}
