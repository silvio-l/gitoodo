import { createContext, type ReactNode } from "react";

/**
 * Content a detail page shows at its end, such as "Restore defaults" (#337). Only the `Page` whose
 * id matches renders it, so sub-pages opened from that page stay without it.
 */
export const PageFooter = createContext<{ readonly page: string; readonly node: ReactNode } | null>(
  null,
);

/**
 * Name of the page a sub-page's back button returns to, such as its settings group (#493). Pages
 * that pass their own label keep it; without either the button names the settings.
 */
export const PageBackLabel = createContext<string | null>(null);

/**
 * Asked before settings switch away from the open page (#1321): it gets the switch to make and
 * makes it once its edits are stored, or after the user said so. A page whose edits could be lost
 * registers one; the returned function takes it off again.
 */
export type LeaveGuard = (go: () => void) => void;
export const PageLeave = createContext<((guard: LeaveGuard) => () => void) | null>(null);
