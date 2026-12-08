// Scroll positions of the views that share the shell's one scroll area, the panel (#1108).

import { isPageView, type PageView, type View } from "../../state/router";

/** Which page the panel shows, for its scroll position: a repository page per repository. */
export function scrollKey(view: View, repo: string | null): string {
  return view === "repo" || view === "repoSettings" ? `${view}:${repo ?? ""}` : view;
}

/**
 * Where the panel scrolls to when it shows `next` after `before` (#1108), all pushed views share
 * the one scroll area: a page opened on top starts at its top, Back (also to the tab under the
 * pages) returns to where the page was left, `saved` if it is known. A switch between tabs leaves
 * the scroll position alone; `null` means no change.
 */
export function scrollTarget(
  before: { readonly view: View; readonly trail: readonly PageView[] },
  next: { readonly view: View; readonly trail: readonly PageView[] },
  saved: number | undefined,
): number | null {
  const back =
    before.trail.length === next.trail.length + 1 &&
    next.trail.every((page, at) => before.trail[at] === page) &&
    before.trail.at(-1) === next.view;
  const backToTab = isPageView(before.view) && !isPageView(next.view) && before.trail.length === 0;
  if (back || backToTab) return saved ?? 0;
  return isPageView(next.view) ? 0 : null;
}
