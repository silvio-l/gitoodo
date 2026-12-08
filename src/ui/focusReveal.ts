// A control reached by keyboard shows whole (#1161). The web view scrolls a focused control into
// view only while none of it shows; a tall field whose first line peeks out above a scroller's
// edge stayed mostly hidden, e.g. under the buttons of the feedback dialog or the status bar at
// 400 x 320. Sticky bars inside a scroller keep their own `scroll-padding`.

/** Vertical extent in px. */
export interface Span {
  readonly top: number;
  readonly bottom: number;
}

/** Whether `control` runs past the visible part `box` of its scroller. */
export function needsReveal(control: Span, box: Span): boolean {
  return control.top < box.top - 1 || control.bottom > box.bottom + 1;
}

function scroller(el: Element): Element | null {
  for (let n = el.parentElement; n !== null; n = n.parentElement) {
    const style = getComputedStyle(n);
    if (/(auto|scroll)/.test(style.overflowY) && n.scrollHeight > n.clientHeight) return n;
  }
  return null;
}

/** Scrolls a control focused by keyboard fully into its scroller, as far as it fits. */
export function installFocusReveal(root: HTMLElement = document.documentElement): void {
  document.addEventListener("focusin", (event) => {
    if (root.dataset["modality"] !== "keyboard") return;
    const el = event.target;
    if (!(el instanceof HTMLElement)) return;
    const box = scroller(el);
    if (box === null) return;
    if (needsReveal(el.getBoundingClientRect(), box.getBoundingClientRect())) {
      el.scrollIntoView({ block: "nearest", inline: "nearest" });
    }
  });
}
