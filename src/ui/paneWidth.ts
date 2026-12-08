// Width model of a draggable pane divider (#491): bounds, clamping, keyboard steps and the stored
// width per divider. Pure apart from the guarded localStorage access; no markup here.

/** Arrow-key step and the larger step with Shift, in CSS px. */
export const PANE_STEP = 16;
export const PANE_STEP_LARGE = 64;

/**
 * Least widths of the panes in px: sidebar, question or settings list, detail, any other view, and
 * the part of the list the detail sheet leaves uncovered (#478).
 */
export const PANE_MIN = {
  sidebar: 200,
  list: 260,
  detail: 320,
  content: 360,
  uncovered: 240,
} as const;

/** Share of the content column the detail sheet takes until it is dragged: about two thirds of the window (#478). */
export const SHEET_SHARE = 0.8;

export interface PaneBounds {
  readonly min: number;
  readonly max: number;
}

/**
 * Bounds of the pane in front of the divider inside a container of `container` px: at least its
 * own minimum, at most what leaves `restMin` px (plus the divider) to the panes behind it. A
 * container too small for both keeps the pane at its minimum.
 */
export function paneBounds(
  container: number,
  min: number,
  restMin: number,
  divider = 1,
): PaneBounds {
  return { min, max: Math.max(min, Math.floor(container - restMin - divider)) };
}

export function clampWidth(width: number, bounds: PaneBounds): number {
  return Math.round(Math.min(bounds.max, Math.max(bounds.min, width)));
}

/** Width after a pointer moved `dx` px from where the drag began; mirrored right to left. */
export function dragWidth(start: number, dx: number, rtl: boolean, bounds: PaneBounds): number {
  return clampWidth(start + (rtl ? -dx : dx), bounds);
}

/** What a key does to the width; `"reset"` returns to the default, `null` leaves the key alone. */
export function keyWidth(
  key: string,
  current: number,
  bounds: PaneBounds,
  options: { readonly shift: boolean; readonly rtl: boolean },
): number | "reset" | null {
  const step = options.shift ? PANE_STEP_LARGE : PANE_STEP;
  // The pane sits at the inline start: the arrow pointing away from it grows it. A pane at the
  // inline end passes the opposite direction (`PaneSplitter` with `edge="end"`).
  const grow = options.rtl ? "ArrowLeft" : "ArrowRight";
  const shrink = options.rtl ? "ArrowRight" : "ArrowLeft";
  switch (key) {
    case grow:
      return clampWidth(current + step, bounds);
    case shrink:
      return clampWidth(current - step, bounds);
    case "Home":
      return bounds.min;
    case "End":
      return bounds.max;
    case "Enter":
      return "reset";
    default:
      return null;
  }
}

/** Pointer travel in px below which a press on the divider counts as a click, not a drag. */
export const PANE_CLICK_SLOP = 3;

/**
 * Where a single click on the divider takes the width (#1050, WCAG 2.5.7): the next of minimum,
 * default and maximum above the current width, after the maximum back to the minimum. Three clicks
 * reach each of them without dragging. `"reset"` means the default, which the caller restores by
 * forgetting the stored width.
 */
export function clickWidth(
  current: number,
  defaultWidth: number,
  bounds: PaneBounds,
): number | "reset" {
  const standard = clampWidth(defaultWidth, bounds);
  if (current < bounds.min || current >= bounds.max) return bounds.min;
  if (current < standard) return "reset";
  return bounds.max;
}

/** localStorage key of one divider's width. */
export function paneWidthKey(id: string): string {
  return `gitoodo.paneWidth.${id}`;
}

/** A stored width, or `null` when absent or not a sensible positive number. */
export function parsePaneWidth(raw: string | null): number | null {
  if (raw === null || raw.trim() === "") return null;
  const value = Number(raw);
  return Number.isFinite(value) && value > 0 ? Math.round(value) : null;
}

export function loadPaneWidth(id: string): number | null {
  try {
    return parsePaneWidth(window.localStorage.getItem(paneWidthKey(id)));
  } catch {
    return null;
  }
}

/** Stores the width; `null` forgets it so the divider follows the default again. */
export function savePaneWidth(id: string, width: number | null): void {
  try {
    if (width === null) window.localStorage.removeItem(paneWidthKey(id));
    else window.localStorage.setItem(paneWidthKey(id), String(Math.round(width)));
  } catch {
    // Storage blocked: the width then holds only for this session.
  }
}
