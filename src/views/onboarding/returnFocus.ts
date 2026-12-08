// Focus after a replayed onboarding (#1095, WCAG 2.4.3): the introduction replaces the whole app,
// so the control that started it is gone when the run ends. The gate remembers it by its test id
// and focuses the freshly mounted one, falling back to "Hilfe & Feedback", which every start
// path (the "?" menu, the native Help menu, the settings section) leads back to.

/** The control every replay falls back to: the "?" button "Hilfe & Feedback". */
export const HELP_BUTTON = "help-button";

/** The part of `document` the focus return needs, so tests can pass a stand-in. */
export interface FocusDocument {
  readonly activeElement: Element | null;
  readonly body: Element | null;
  querySelector(selector: string): Element | null;
}

/** The test ids to try after the run, most specific first, without duplicates. */
export function returnTargets(active: Element | null): readonly string[] {
  const id = active?.getAttribute("data-testid") ?? null;
  return id === null || id === "" || id === HELP_BUTTON ? [HELP_BUTTON] : [id, HELP_BUTTON];
}

/**
 * Focuses the first target the mounted app shows. Leaves focus alone once someone placed it
 * elsewhere (not on the page body), and reports whether nothing is left to do.
 */
export function restoreFocus(doc: FocusDocument, targets: readonly string[]): boolean {
  const active = doc.activeElement;
  if (active !== null && active !== doc.body) return true;
  for (const id of targets) {
    const found = doc.querySelector(`[data-testid=${JSON.stringify(id)}]`);
    if (found !== null && typeof (found as HTMLElement).focus === "function") {
      (found as HTMLElement).focus();
      return true;
    }
  }
  return false;
}
