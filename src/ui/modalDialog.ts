/** The part of a `<dialog>` that the focus hand-over needs. */
export interface ModalNode {
  readonly open: boolean;
  showModal: () => void;
  close: () => void;
}

export interface Opener {
  readonly isConnected: boolean;
  focus: () => void;
}

/** How long a pressed control counts as the opener of a dialog that opens after it. */
export const PRESS_WINDOW_MS = 1000;

/** Controls a press can open a dialog from. */
const PRESSABLE = "button, a[href], summary, [role='button'], [role='menuitem'], [tabindex]";

let lastPress: { readonly element: HTMLElement; readonly at: number } | null = null;

if (typeof document !== "undefined") {
  // WebKit, and so the app's WKWebView, does not focus a button that is clicked or pressed
  // through accessibility (#337): focus stays on the page, and a dialog opened by it had no
  // opener to go back to. The last pressed control stands in for the focus.
  document.addEventListener(
    "click",
    (event) => {
      const target = event.target instanceof Element ? event.target.closest(PRESSABLE) : null;
      if (target instanceof HTMLElement) lastPress = { element: target, at: performance.now() };
    },
    true,
  );
}

/**
 * The control a dialog opened now should hand focus back to: the focused element, or, when focus
 * is on the page (WebKit after a click), the control pressed within the last second.
 */
export function pickOpener<T>(
  active: T | null,
  body: T | null,
  press: { readonly element: T; readonly at: number } | null,
  now: number,
): T | null {
  if (active !== null && active !== body) return active;
  if (press !== null && now - press.at <= PRESS_WINDOW_MS) return press.element;
  return null;
}

/** {@link pickOpener} for the live document. */
export function currentOpener(): HTMLElement | null {
  const active = document.activeElement instanceof HTMLElement ? document.activeElement : null;
  return pickOpener(active, document.body, lastPress, performance.now());
}

/**
 * Opens a modal dialog and returns the function that closes it again. Focus goes back to the
 * element that had it before opening (or the control just pressed, see {@link currentOpener}),
 * but only after `close()`: while the modal is open, the rest of the page is inert and `focus()`
 * on the opener has no effect. An opener that has left the document is skipped, focus then stays
 * where the browser puts it.
 */
export function showModalWithOpener(
  node: ModalNode,
  opener: Opener | null = currentOpener(),
): () => void {
  if (!node.open) node.showModal();
  // WebKit lets Tab leave a modal dialog for the page itself (#337): wrap it at both ends.
  const element = typeof HTMLElement !== "undefined" && node instanceof HTMLElement ? node : null;
  const onKey = (event: KeyboardEvent) => {
    if (event.key !== "Tab" || element === null || event.defaultPrevented) return;
    const target = wrapTarget(tabbable(element), document.activeElement, event.shiftKey);
    if (target === null) return;
    event.preventDefault();
    target.focus();
  };
  element?.addEventListener("keydown", onKey);
  return () => {
    element?.removeEventListener("keydown", onKey);
    node.close();
    if (opener?.isConnected === true) opener.focus();
  };
}

/**
 * Opens `node` as a layer over the modal dialog it sits in (#1857), not as a second modal:
 * WebKit drops the whole page from the accessibility tree while two modals are open. Everything
 * beside the layer up to that dialog turns inert, Tab stays in the layer, and the returned
 * function closes it, lifts the inert marks and hands focus back like
 * {@link showModalWithOpener}.
 */
export function showLayerWithOpener(
  node: HTMLDialogElement,
  opener: Opener | null = currentOpener(),
): () => void {
  if (!node.open) node.show();
  const marked: HTMLElement[] = [];
  let child: HTMLElement = node;
  for (
    let parent = child.parentElement;
    parent !== null && parent !== document.body;
    parent = child.parentElement
  ) {
    for (const sibling of Array.from(parent.children)) {
      if (sibling !== child && sibling instanceof HTMLElement && !sibling.inert) {
        sibling.inert = true;
        marked.push(sibling);
      }
    }
    if (parent instanceof HTMLDialogElement && parent.open) break;
    child = parent;
  }
  const onKey = (event: KeyboardEvent) => {
    if (event.key !== "Tab" || event.defaultPrevented) return;
    const target = wrapTarget(tabbable(node), document.activeElement, event.shiftKey);
    if (target === null) return;
    event.preventDefault();
    target.focus();
  };
  node.addEventListener("keydown", onKey);
  // A non-modal dialog does not move the focus by itself.
  tabbable(node)[0]?.focus();
  return () => {
    node.removeEventListener("keydown", onKey);
    node.close();
    for (const element of marked) element.inert = false;
    if (opener?.isConnected === true) opener.focus();
  };
}

/** Controls a click on a sheet's backdrop goes on to: the issue lines of the sidebar tree. */
export const BACKDROP_PASS = "[data-line-id]";

interface Pickable<T> {
  closest: (selector: string) => T | null;
}

/**
 * A click on a modal sheet's backdrop: closes the dialog at once and returns the control under
 * the pointer that the click goes on to (one of `selector`), so a sidebar line opens its target
 * in the same click instead of only closing the sheet. While the dialog is open the page is
 * inert and the backdrop covers it; `pick` looks under the pointer only after the close.
 */
export function passBackdropClick<T>(
  node: ModalNode,
  pick: () => Pickable<T> | null,
  selector: string = BACKDROP_PASS,
): T | null {
  if (node.open) node.close();
  return pick()?.closest(selector) ?? null;
}

/** {@link passBackdropClick} for a click event on a `<dialog>`; `null` unless it hit the backdrop. */
export function backdropClick(event: {
  readonly target: EventTarget;
  readonly currentTarget: HTMLDialogElement;
  readonly clientX: number;
  readonly clientY: number;
}): { readonly through: HTMLElement | null } | null {
  // A click on the backdrop lands on the dialog itself.
  if (event.target !== event.currentTarget) return null;
  const through = passBackdropClick<Element>(event.currentTarget, () =>
    document.elementFromPoint(event.clientX, event.clientY),
  );
  return { through: through instanceof HTMLElement ? through : null };
}

/**
 * Where Tab goes from `active` when it would leave `list`: the other end, or null to let the
 * browser move within the list.
 */
export function wrapTarget<T>(list: readonly T[], active: unknown, back: boolean): T | null {
  const first = list[0];
  const last = list.at(-1);
  if (first === undefined || last === undefined) return null;
  if (back && active === first) return last;
  if (!back && active === last) return first;
  return null;
}

/**
 * Whether Tab from `active` goes round the page in the desktop window (#1163): WebKit gives the
 * page's last control's Tab (and the first one's Shift+Tab) to the web view itself, a stop with no
 * focus ring that VoiceOver does not speak. The window has no other control to visit, so Tab
 * wraps to the other end instead. Not while a modal dialog or layer is open (they wrap on their
 * own) and not for a key that a control already handled (a terminal keeps its Tab).
 */
export function pageWrapTarget<T>(
  list: readonly T[],
  active: unknown,
  back: boolean,
  modalOpen: boolean,
): T | null {
  if (modalOpen) return null;
  return wrapTarget(list, active, back);
}

/**
 * Lets Tab go round the page in the desktop window, see {@link pageWrapTarget}. Only for the
 * Tauri shell: in a browser tab, Tab past the page reaches the browser's own controls.
 */
export function installPageTabWrap(): void {
  document.addEventListener("keydown", (event) => {
    if (event.key !== "Tab" || event.defaultPrevented || event.altKey || event.metaKey) return;
    if (event.ctrlKey) return;
    const modalOpen = document.querySelector("dialog[open]") !== null;
    const list = tabbable(document.body).filter((el) => el.closest("[inert]") === null);
    const target = pageWrapTarget(list, document.activeElement, event.shiftKey, modalOpen);
    if (target === null) return;
    event.preventDefault();
    target.focus();
  });
}

// A disclosure's summary is a Tab stop too (#1163): without it the wrap took the control before a
// trailing "Details" for the last one and skipped it.
const TABBABLE =
  "a[href], button:not(:disabled), input:not(:disabled), select:not(:disabled), textarea:not(:disabled), details > summary:first-of-type, [contenteditable]:not([contenteditable='false']), [tabindex]:not([tabindex='-1'])";

/**
 * The controls Tab visits inside `root`, in order. Hidden ones are skipped, and of a radio group
 * only the checked option (or the first, when none is checked) takes part, as in the browser.
 */
export function tabbable(root: HTMLElement): HTMLElement[] {
  const seen = new Set<string>();
  return [...root.querySelectorAll<HTMLElement>(TABBABLE)].filter((el) => {
    if (el.getClientRects().length === 0) return false;
    // Taken out of the order, e.g. the other items of a roving group.
    if (Number(el.getAttribute("tabindex")) < 0) return false;
    if (!(el instanceof HTMLInputElement) || el.type !== "radio" || el.name === "") return true;
    if (seen.has(el.name)) return false;
    const group = [...root.querySelectorAll<HTMLInputElement>("input[type='radio']")].filter(
      (r) => r.name === el.name,
    );
    const stop = group.find((r) => r.checked) ?? group[0];
    if (stop !== el) return false;
    seen.add(el.name);
    return true;
  });
}
