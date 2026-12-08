// Routing rules of one repo (#704): issues with a label ask a given login instead of the repo's
// human. The core cleans and validates; this model only edits rows and maps a refusal back.

import type { Route, RouteProblem } from "../../core/api";

/** Most rules per repo, as `MAX_ROUTES` in crates/core/src/orchestration/config.rs. */
export const MAX_ROUTES = 50;

export interface RouteRow {
  /** Stable React key; never sent. */
  readonly key: number;
  readonly label: string;
  readonly to: string;
}

export function rowsOf(routes: readonly Route[]): readonly RouteRow[] {
  return routes.map((r, key) => ({ key, label: r.label, to: r.to }));
}

export function addRow(rows: readonly RouteRow[]): readonly RouteRow[] {
  if (rows.length >= MAX_ROUTES) return rows;
  const key = rows.reduce((max, r) => Math.max(max, r.key), -1) + 1;
  return [...rows, { key, label: "", to: "" }];
}

export function updateRow(
  rows: readonly RouteRow[],
  key: number,
  patch: Partial<Pick<RouteRow, "label" | "to">>,
): readonly RouteRow[] {
  return rows.map((r) => (r.key === key ? { ...r, ...patch } : r));
}

export function removeRow(rows: readonly RouteRow[], key: number): readonly RouteRow[] {
  return rows.filter((r) => r.key !== key);
}

/** The rows as sent; the core trims, drops `@` and blank rows, so indexes stay row positions. */
export function routesOf(rows: readonly RouteRow[]): readonly Route[] {
  return rows.map(({ label, to }) => ({ label, to }));
}

function cleaned(routes: readonly Route[]): readonly Route[] {
  return routes
    .map((r) => ({ label: r.label.trim(), to: r.to.trim().replace(/^@+/, "").trim() }))
    .filter((r) => r.label !== "" || r.to !== "");
}

/** Whether the rows would store what is saved already (same order, blanks ignored). */
export function sameRoutes(rows: readonly RouteRow[], saved: readonly Route[]): boolean {
  const a = cleaned(routesOf(rows));
  const b = cleaned(saved);
  return (
    a.length === b.length &&
    a.every((r, i) => {
      const other = b[i];
      return r.label === other?.label && r.to === other.to;
    })
  );
}

/**
 * The first row with only one of label and person set, or `null` (#935): such a rule is not
 * saved yet, so a row being filled in never shows as refused.
 */
export function incompleteRow(rows: readonly RouteRow[]): number | null {
  const row = rows.find((r) => (r.label.trim() === "") !== (r.to.trim() === ""));
  return row?.key ?? null;
}

/** The row and field a refusal of the core points at. */
export function problemAt(
  rows: readonly RouteRow[],
  problem: RouteProblem,
): { readonly key: number; readonly field: "label" | "to" } | null {
  const row = rows[problem.index];
  return row === undefined ? null : { key: row.key, field: problem.field };
}
