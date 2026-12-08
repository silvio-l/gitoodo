import { useEffect, useRef } from "react";

/** Whether focus has fallen to the page, as it does when the focused control is removed. */
export function focusLost(active: Element | null, body: Element | null): boolean {
  return active === null || active === body;
}

/**
 * Keeps keyboard users in place when an action removes the control they pressed, e.g. a retry
 * button that leaves with its error (#337). Call the returned `arm()` from the action. Each time
 * `settled` changes afterwards, if focus has fallen to the page, it goes to `target()`; once a
 * target exists, or focus is somewhere else, the rescue is done. `target()` may return null while
 * the new state is still loading.
 */
export function useFocusRescue(settled: unknown, target: () => HTMLElement | null): () => void {
  const armed = useRef(false);
  const find = useRef(target);
  useEffect(() => {
    find.current = target;
  });
  useEffect(() => {
    if (!armed.current) return;
    if (!focusLost(document.activeElement, document.body)) {
      armed.current = false;
      return;
    }
    const next = find.current();
    if (next === null) return;
    armed.current = false;
    next.focus();
  }, [settled]);
  return () => {
    armed.current = true;
  };
}

const CONTROLS =
  'a[href], button:not([disabled]), input:not([disabled]), select:not([disabled]), textarea:not([disabled]), [tabindex]:not([tabindex="-1"])';

/** The first control in `container` a user can reach by Tab: enabled and laid out. */
function firstControl(container: Element | null): HTMLElement | null {
  if (container === null) return null;
  for (const el of container.querySelectorAll<HTMLElement>(CONTROLS)) {
    if (el.getClientRects().length > 0 && el.closest("[inert]") === null) return el;
  }
  return null;
}

/** Id of the shell's main area, the tab panel that shows the current page. */
export const MAIN_PANEL_ID = "shell-tabpanel";

/**
 * Where focus goes when a dialog opened without an opener (at start) closes and focus has fallen
 * to the page (#1163): the shown page's landing, so Tab and VoiceOver go on from the page instead
 * of from wherever WebKit resumes.
 */
export function landOnPage(): void {
  if (!focusLost(document.activeElement, document.body)) return;
  landingOf(document.getElementById(MAIN_PANEL_ID))?.focus();
}

/** Frames {@link landWhenReady} waits for a page that mounts late (a lazily loaded board). */
const LAND_FRAMES = 20;

/**
 * Focuses what `find` returns once it exists, looking again each frame up to `frames` times; gives
 * up when focus went somewhere other than the page meanwhile (#1163). The board page mounts a few
 * frames after a page shortcut, so a single look found nothing and the focus stayed on the page.
 */
export function landWhenReady(find: () => HTMLElement | null, frames: number = LAND_FRAMES): void {
  const start = document.activeElement;
  const step = (left: number): void => {
    const now = document.activeElement;
    if (now !== start && !focusLost(now, document.body)) return;
    const target = find();
    if (target !== null) {
      target.focus();
      return;
    }
    if (left > 0) {
      requestAnimationFrame(() => {
        step(left - 1);
      });
    }
  };
  requestAnimationFrame(() => {
    step(frames);
  });
}

/** Marks a page's own heading as the place focus lands when the page is opened (#1136). */
export const PAGE_HEADING = "data-page-heading";

/**
 * Where focus lands in `container` once the control that opened it has gone with the previous page
 * (#1136): the shown page's heading when it marks itself with {@link PAGE_HEADING} and is laid out,
 * so a screen reader announces the new page, else the first control a user can reach by Tab.
 */
export function landingOf(container: Element | null): HTMLElement | null {
  if (container === null) return null;
  for (const el of container.querySelectorAll<HTMLElement>(`[${PAGE_HEADING}]`)) {
    if (el.getClientRects().length > 0 && el.closest("[inert]") === null) return el;
  }
  return firstControl(container);
}
