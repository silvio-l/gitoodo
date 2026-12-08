// Selection state of the responsive shell: which section is open, which item is selected and
// whether the detail sheet is open (#478). The detail always opens as a sheet from the inline-end
// edge: narrow layouts cover the list with it, wide ones leave part of the list uncovered. A
// resize never loses the selection nor opens or closes the sheet.

import { layoutOf, type SizeClass } from "./sizeClass";

/** @public */
export interface ShellSelection {
  readonly section: string;
  readonly selectedId: string | null;
  /** The detail sheet is open over the list, in every size class. */
  readonly detailOpen: boolean;
}

/** @public */
export type ShellAction =
  | { readonly type: "select"; readonly id: string; readonly sizeClass: SizeClass }
  | { readonly type: "back" }
  | { readonly type: "section"; readonly section: string }
  | { readonly type: "resize"; readonly from: SizeClass; readonly to: SizeClass };

/** @public */
export function initialSelection(section: string): ShellSelection {
  return { section, selectedId: null, detailOpen: false };
}

/** @public */
export function shellReducer(state: ShellSelection, action: ShellAction): ShellSelection {
  switch (action.type) {
    case "select":
      // Selecting opens the sheet in every size class, or switches the open sheet's content.
      return { ...state, selectedId: action.id, detailOpen: true };
    case "back":
      // Back closes the sheet but keeps the selection, so the list still marks it.
      return { ...state, detailOpen: false };
    case "section":
      return state.section === action.section
        ? state
        : { section: action.section, selectedId: null, detailOpen: false };
    case "resize":
      // The sheet only changes its width; what is open stays open.
      return state;
  }
}

/**
 * What is visible: the list alone, the detail covering the list (compact, medium) or the detail
 * sheet beside an uncovered part of the list (expanded, wide).
 * @public
 */
export function visiblePane(
  state: ShellSelection,
  sizeClass: SizeClass,
): "list" | "detail" | "both" {
  if (!state.detailOpen || state.selectedId === null) return "list";
  return layoutOf(sizeClass).sheet === "partial" ? "both" : "detail";
}

/**
 * The list row that takes the focus after an answer closed the sheet (#494): the next row after
 * the answered one in the order before the answer, else the nearest one before it, else any row
 * still shown. The answered row itself is skipped, whether it is still listed or already gone.
 * `null` when no other row is left; the list's heading then takes the focus.
 * @public
 */
export function focusAfterAnswer(
  before: readonly string[],
  answered: string | null,
  now: readonly string[],
): string | null {
  const shown = new Set(now.filter((id) => id !== answered));
  const at = answered === null ? -1 : before.indexOf(answered);
  if (at >= 0) {
    const after = before.slice(at + 1).find((id) => shown.has(id));
    if (after !== undefined) return after;
    const earlier = before
      .slice(0, at)
      .reverse()
      .find((id) => shown.has(id));
    if (earlier !== undefined) return earlier;
  }
  return now.find((id) => shown.has(id)) ?? null;
}
