// The filter row of the release view on one line: the search takes the room the filters leave, and
// when they do not fit beside its minimum, the least important ones move into "Filter (n)" instead
// of wrapping to a second row. The row measures; this file decides.

/** The filters of the row, in the order they move into "Filter (n)": least important first. */
export const COLLAPSE_ORDER = ["type", "priority", "release", "state", "repo", "sort"] as const;

export type ToolbarFilter = (typeof COLLAPSE_ORDER)[number];

/** Where the filters are shown, left to right (right to left in RTL). */
export const SHOWN_ORDER: readonly ToolbarFilter[] = [
  "repo",
  "state",
  "release",
  "priority",
  "type",
  "sort",
];

export interface ToolbarSpace {
  /** Width the filters' group may take: the row less the search's minimum, the count and gaps. */
  readonly space: number;
  /** Width of each filter as shown in the row (last measured). */
  readonly widths: Readonly<Record<ToolbarFilter, number>>;
  /** Width of the "Filter (n)" button. */
  readonly more: number;
  /** Width of "Reset filters", 0 while nothing is filtered. */
  readonly reset: number;
  /** Gap between two controls of the group. */
  readonly gap: number;
}

/** Width the group takes with the first `collapsed` filters of `COLLAPSE_ORDER` in the overflow. */
export function groupWidth(s: ToolbarSpace, collapsed: number): number {
  const parts = COLLAPSE_ORDER.slice(collapsed).map((f) => s.widths[f]);
  // With an overflow, "Reset filters" goes into it; otherwise it stays in the row.
  if (collapsed > 0) parts.push(s.more);
  else if (s.reset > 0) parts.push(s.reset);
  const sum = parts.reduce((a, b) => a + b, 0);
  return sum + s.gap * Math.max(0, parts.length - 1);
}

/** How many filters go into "Filter (n)": the fewest that let the row fit, else all of them. */
export function collapsedCount(s: ToolbarSpace): number {
  for (let n = 0; n < COLLAPSE_ORDER.length; n++) {
    if (groupWidth(s, n) <= s.space) return n;
  }
  return COLLAPSE_ORDER.length;
}

/**
 * The order in "Filter (n)": the selects first, the repo filter last, so its list (open as soon as
 * its field has the focus) does not cover the others.
 */
const PANEL_ORDER: readonly ToolbarFilter[] = [
  "state",
  "release",
  "priority",
  "type",
  "sort",
  "repo",
];

/** The filters in the overflow for `collapsed`, in the order "Filter (n)" lists them. */
export function collapsedFilters(collapsed: number): readonly ToolbarFilter[] {
  const out = new Set<ToolbarFilter>(COLLAPSE_ORDER.slice(0, collapsed));
  return PANEL_ORDER.filter((f) => out.has(f));
}

/** What the repo filter's button says: every repo, the one chosen, or how many. */
export function repoButtonText(
  chosen: readonly string[],
  labelOf: (key: string) => string | undefined,
  texts: { readonly all: string; readonly count: (n: number) => string },
): string {
  if (chosen.length === 0) return texts.all;
  const [only] = chosen;
  if (chosen.length === 1 && only !== undefined) return labelOf(only) ?? only;
  return texts.count(chosen.length);
}

/** Where the focus may go once "Reset filters" left the row; `null` where there is none. */
export interface ResetFocus<T> {
  /** The first control of "Filter (n)", while its popover is still open. */
  readonly panel: T | null;
  /** The "Filter (n)" button, while filters are still in it. */
  readonly more: T | null;
  /** The first filter in the row. */
  readonly filter: T | null;
  readonly search: T | null;
}

/**
 * Where the focus goes after "Reset filters" in "Filter (n)": the link is gone then, so the focus
 * stays in the popover if it is still open, else on its button, else on the row's first filter
 * (every filter fits again and the button is gone), else on the search.
 */
export function resetFocusTarget<T>(c: ResetFocus<T>): T | null {
  return c.panel ?? c.more ?? c.filter ?? c.search;
}
