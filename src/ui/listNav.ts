// Keyboard movement inside list views: Up/Down or j/k step through the rows, Home/End jump to the
// ends. Rows are the focusable elements marked with `data-row`; Enter opens them natively (buttons).
// The keys come from the shortcut registry (./shortcuts.ts).

import type { KeyboardEvent } from "react";
import { matchShortcut } from "./shortcuts";

export type ListStep = "list.next" | "list.prev" | "list.first" | "list.last";

// Rows are buttons, never text fields; no list key differs by platform.
const CONTEXT = { mac: false, typing: false } as const;

/** Target index for a list of `count` rows, or `null` for an empty list. */
export function listStep(step: ListStep, index: number, count: number): number | null {
  if (count === 0) return null;
  switch (step) {
    case "list.next":
      return Math.min(index + 1, count - 1);
    case "list.prev":
      return Math.max(index - 1, 0);
    case "list.first":
      return 0;
    case "list.last":
      return count - 1;
  }
}

/** Moves the focus between the `[data-row]` elements of `list`. */
export function moveFocus(event: KeyboardEvent<HTMLElement>, list: HTMLElement | null): void {
  if (list === null) return;
  const step = matchShortcut(event, "list", CONTEXT);
  if (step === null) return;
  const rows = [...list.querySelectorAll<HTMLElement>("[data-row]")];
  const index = rows.indexOf(event.target as HTMLElement);
  if (index === -1) return;
  const next = listStep(step, index, rows.length);
  if (next === null) return;
  event.preventDefault();
  rows[next]?.focus();
}

/**
 * Grid variant for tables of buttons: rows are `[data-grid-row]` containers, cells their
 * `[data-cell]` buttons. Up/Down (j/k) keep the column, Left/Right (h/l) step inside the row.
 */
export function moveGridFocus(event: KeyboardEvent<HTMLElement>, grid: HTMLElement | null): void {
  if (grid === null) return;
  const step = matchShortcut(event, "grid", CONTEXT);
  if (step === null) return;
  const rows = [...grid.querySelectorAll<HTMLElement>("[data-grid-row]")].map((row) => [
    ...row.querySelectorAll<HTMLElement>("[data-cell]"),
  ]);
  const target = event.target as HTMLElement;
  const r = rows.findIndex((cells) => cells.includes(target));
  if (r === -1) return;
  const cells = rows[r] ?? [];
  const c = cells.indexOf(target);
  let next: HTMLElement | undefined;
  if (step === "grid.right" || step === "grid.left") {
    const delta = step === "grid.right" ? 1 : -1;
    next = cells[Math.min(Math.max(c + delta, 0), cells.length - 1)];
  } else {
    const nr = listStep(step, r, rows.length);
    if (nr === null) return;
    const row = rows[nr] ?? [];
    next = row[Math.min(c, row.length - 1)];
  }
  if (next === undefined) return;
  event.preventDefault();
  next.focus();
}
