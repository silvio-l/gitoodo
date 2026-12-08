// Where the focus goes when a question leaves the list by a snooze (#1065): to the next row, at
// the end to the one before, without rows to the list heading, never to the document.

/** The row that takes the focus once `row` leaves the rows of `list`; `null` without another. */
export function rowAfter(list: ParentNode, row: Element): HTMLElement | null {
  const rows = [...list.querySelectorAll<HTMLElement>("[data-row]")];
  const index = rows.indexOf(row as HTMLElement);
  if (index === -1) return null;
  return rows[index + 1] ?? rows[index - 1] ?? null;
}

/** How long a question brought back may take to show again before the focus stays where it is. */
const WAIT_MS = 5_000;

/** Nobody holds the focus: it fell to the page when the control that had it went away. */
function focusFree(): boolean {
  const active = document.activeElement;
  return active === null || active === document.body;
}

/**
 * Focuses the element `find` returns as soon as it is there: a question brought back by
 * "Rückgängig" or "Wieder anzeigen" shows again only with the next snapshot. Waits on DOM changes,
 * not on animation frames, which WebKit pauses while the window is not in front (#1065), and gives
 * up after `waitMs`. A later hit takes the focus only while nobody else holds it, so a person who
 * moved on in the meantime keeps their place.
 */
export function focusWhenShown(find: () => HTMLElement | null, waitMs = WAIT_MS): void {
  const shown = find();
  if (shown !== null) {
    shown.focus();
    return;
  }
  const observer = new MutationObserver(() => {
    const target = find();
    if (target === null) return;
    stop();
    if (focusFree()) target.focus();
  });
  const timer = setTimeout(() => {
    stop();
  }, waitMs);
  function stop() {
    observer.disconnect();
    clearTimeout(timer);
  }
  observer.observe(document.body, { childList: true, subtree: true });
}
