// Whether the UI is calm enough for the native rating request (#712): no onboarding, no setup
// assistant and no error bar on screen. The Rust side treats the UI as busy until this reports
// otherwise, and never asks while it is busy. Read from the DOM, so every error bar counts
// without each one having to register.

import { useEffect } from "react";
import { setUiCalm } from "../core/api";

/** What makes the UI busy: the onboarding, the setup assistant, any error bar. */
export const BUSY_SELECTOR = [
  '[data-testid="onboarding-view"]',
  '[data-testid="settings-setup-page"]',
  ".error-bar",
].join(", ");

/** Calm when nothing in `root` matches the busy selector. */
export function isUiCalm(root: ParentNode): boolean {
  return root.querySelector(BUSY_SELECTOR) === null;
}

/** Reports the calm flag to Rust at start and whenever it changes. */
export function useUiCalmReport(): void {
  useEffect(() => {
    let last: boolean | null = null;
    let timer = 0;
    const report = () => {
      timer = 0;
      const calm = isUiCalm(document);
      if (calm === last) return;
      last = calm;
      setUiCalm(calm).catch(() => {
        // Rust keeps its last value (busy at start); the next change reports again.
        last = null;
      });
    };
    report();
    const observer = new MutationObserver(() => {
      if (timer === 0) timer = window.setTimeout(report, 100);
    });
    observer.observe(document.body, { childList: true, subtree: true });
    return () => {
      observer.disconnect();
      if (timer !== 0) window.clearTimeout(timer);
    };
  }, []);
}
