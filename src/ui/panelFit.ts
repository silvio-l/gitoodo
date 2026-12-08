// A menu panel that hangs below its toggle inside a scrolling view must end where that view's
// visible area ends (#1162): at the smallest window (400 x 320) the 70vh cap let the filter panel
// reach under the status bar, so its last options and the done button needed two nested scrolls.

/** Smallest height a panel keeps, so a few rows stay usable even in a very short view. */
export const PANEL_MIN_HEIGHT = 120;
const GAP = 8;

/** Height cap for a panel whose top edge sits at `panelTop`, inside a view whose visible area
 *  ends at `viewBottom`; `null` when the stylesheet's own cap (`cssMax`) already fits. */
export function panelMaxHeight(
  panelTop: number,
  viewBottom: number,
  cssMax: number,
): number | null {
  const room = Math.floor(viewBottom - panelTop - GAP);
  if (room >= cssMax) return null;
  return Math.max(room, PANEL_MIN_HEIGHT);
}

/** Smallest height a context menu keeps: one row, the rest scrolls inside the menu. */
export const MENU_MIN_HEIGHT = 48;

/** Room for a context menu inside a visible area from `top` to `bottom`, `gap` kept to its end.
 *  The menu scrolls inside, so it takes only the room there is (one row at least) rather than
 *  reach under the status bar of a very short window (#1162, 400 x 320). */
export function menuRoom(top: number, bottom: number, gap: number): number {
  return Math.max(Math.floor(bottom - top - gap), MENU_MIN_HEIGHT);
}

/** Upper edge a context menu may reach: the top of its list (`listTop`) while the menu fits
 *  between there and `bottom`, otherwise the top of the whole scrolling view (`viewTop`). At
 *  400 x 320 a row near the end of a short list left the menu 24 px, so even its one-row minimum
 *  reached under the status bar (#1162). */
export function menuTopLimit(
  listTop: number,
  viewTop: number,
  bottom: number,
  natural: number,
  gap: number,
): number {
  return natural + gap <= bottom - listTop ? listTop : Math.min(listTop, viewTop);
}

/** The nearest ancestor that scrolls vertically; the window when there is none. */
function scroller(el: HTMLElement): HTMLElement | null {
  for (let p = el.parentElement; p; p = p.parentElement) {
    const y = getComputedStyle(p).overflowY;
    if (y === "auto" || y === "scroll") return p;
  }
  return null;
}

/** The part of the window in which `el` can be seen: its scrolling view, clipped to the window.
 *  A status bar below the view is outside of it. */
export function visibleArea(el: HTMLElement): { top: number; bottom: number } {
  const view = scroller(el)?.getBoundingClientRect();
  return {
    top: Math.max(view?.top ?? 0, 0),
    bottom: Math.min(view?.bottom ?? window.innerHeight, window.innerHeight),
  };
}

/** Caps the panel to the room below it and, when it still cannot fit, scrolls its view so the
 *  panel's end comes into sight. */
export function fitPanel(panel: HTMLElement) {
  panel.style.maxHeight = "";
  const cssMax = parseFloat(getComputedStyle(panel).maxHeight);
  const { bottom } = visibleArea(panel);
  const cap = panelMaxHeight(
    panel.getBoundingClientRect().top,
    bottom,
    Number.isFinite(cssMax) ? cssMax : Number.POSITIVE_INFINITY,
  );
  if (cap === null) return;
  panel.style.maxHeight = `${cap}px`;
  const overflow = panel.getBoundingClientRect().bottom + GAP - bottom;
  const view = scroller(panel);
  if (overflow > 0 && view) view.scrollTop += overflow;
}
