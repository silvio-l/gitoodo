// What the shell decided about the layout, for the views inside it (#491): the size class of the
// app's own width.

import { createContext, use } from "react";
import type { SizeClass } from "../../shell/sizeClass";

export interface ShellLayout {
  readonly sizeClass: SizeClass;
  /**
   * List and detail side by side (`ListDetail`): the size class allows it and the content area
   * itself has room for both panes. A sidebar dragged wide left the board's detail about 80 px
   * beside its list (#1161); then the views push the detail as in the smaller classes.
   */
  readonly split: boolean;
}

export const ShellLayoutContext = createContext<ShellLayout>({
  sizeClass: "compact",
  split: false,
});

export function useShellLayout(): ShellLayout {
  return use(ShellLayoutContext);
}

/**
 * Tells the shell that the open sheet is about to close after a sent answer (#494), so focus moves
 * on to the next list row instead of back to the answered one.
 */
export const SheetAnsweredContext = createContext<() => void>(() => undefined);

export function useSheetAnswered(): () => void {
  return use(SheetAnsweredContext);
}
