// Ids and keys of the issue lines under a repo in the sidebar tree. Pure: the lines are tree
// items of their own, walked by the arrows together with the rows; their ids name the row they
// stand under, so focus and the marked line find their way back to it.

import { listStep, type ListStep } from "../../ui/listNav";
import type { WorkLine } from "./repoActivity";

/** Issue lines shown under one repo before "+n more". */
const WORK_LINES = 3;

/** Id of an issue line under row `rowId`; `number` `null` is "+n more". */
export const lineId = (rowId: string, number: number | null): string =>
  `l:${rowId}#${number === null ? "more" : String(number)}`;

/** The row a line id stands under; `null` for an id that is no line's. */
export function lineRow(id: string): string | null {
  if (!id.startsWith("l:")) return null;
  const hash = id.lastIndexOf("#");
  return hash <= 2 ? null : id.slice(2, hash);
}

/**
 * Where the focus goes back to for `id` (a row's or a line's, as the narrow layout's Back hands
 * it over): to it while it shows, else, for a line that went meanwhile (its issue moved on or the
 * repo folded), to the row it stood under; `null` when neither shows.
 */
export function focusBack(id: string, shows: (id: string) => boolean): string | null {
  if (shows(id)) return id;
  const row = lineRow(id);
  return row !== null && shows(row) ? row : null;
}

/**
 * The lines that show under a repo: the first few. A single one left over shows itself: "+1 more"
 * would take the same room and say less.
 */
export const shownLines = <T>(lines: readonly T[]): readonly T[] =>
  lines.length <= WORK_LINES + 1 ? lines : lines.slice(0, WORK_LINES);

/** The line ids under row `rowId` showing `lines`, in their order: the shown ones, then "more". */
export function lineIdsOf(rowId: string, lines: readonly WorkLine[]): string[] {
  const shown = shownLines(lines).map((l) => lineId(rowId, l.number));
  return shown.length < lines.length ? [...shown, lineId(rowId, null)] : shown;
}

const STEPS: Readonly<Record<string, ListStep>> = {
  ArrowDown: "list.next",
  ArrowUp: "list.prev",
  Home: "list.first",
  End: "list.last",
};

/** The row or line `step` leads to from `id` in `navIds`; `null` when `id` is not there. */
export function stepFrom(navIds: readonly string[], id: string, step: ListStep): string | null {
  const from = navIds.indexOf(id);
  if (from === -1) return null;
  return navIds[listStep(step, from, navIds.length) ?? from] ?? null;
}

/** What a key does on a line: move the focus to `id`, open the line, or swallow the key. */
export type LineKey =
  | { readonly kind: "focus"; readonly id: string }
  | { readonly kind: "open" }
  | { readonly kind: "stay" };

interface Mods {
  readonly altKey: boolean;
  readonly metaKey: boolean;
  readonly ctrlKey: boolean;
  readonly shiftKey: boolean;
}

/**
 * The key's effect on the line `id` under `rowId`, with rows and lines in `navIds` order; `null`
 * for a key the line leaves alone (with Alt, ⌘, Ctrl or Shift, or any other key). Up/Down/Home/End
 * walk rows and lines together, "out" (Left, Right in RTL) goes to the repo, "into" has nothing to
 * enter, Enter and Space open.
 */
export function lineKey(
  key: string,
  mods: Mods,
  rtl: boolean,
  at: { readonly id: string; readonly rowId: string; readonly navIds: readonly string[] },
): LineKey | null {
  if (mods.altKey || mods.metaKey || mods.ctrlKey || mods.shiftKey) return null;
  const step = STEPS[key];
  if (step !== undefined) {
    return { kind: "focus", id: stepFrom(at.navIds, at.id, step) ?? at.id };
  }
  if (key === (rtl ? "ArrowRight" : "ArrowLeft")) return { kind: "focus", id: at.rowId };
  if (key === (rtl ? "ArrowLeft" : "ArrowRight")) return { kind: "stay" };
  if (key === "Enter" || key === " ") return { kind: "open" };
  return null;
}
