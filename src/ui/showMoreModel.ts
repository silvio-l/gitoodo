// "Show the first few, then more" (#337): one rule for long lists, so the board, the activity log
// and the repo page stay calm and behave alike. Pure; the toggle lives in ./ShowMore.tsx (component).

export interface FirstFew<T> {
  readonly shown: readonly T[];
  /** How many stay hidden; 0 when the list is short or expanded. */
  readonly hidden: number;
  /** Whether the list is long enough to offer the toggle at all. */
  readonly long: boolean;
}

/**
 * The first `limit` entries unless `expanded`. A list only one entry longer than the limit shows
 * whole: a toggle that reveals a single row costs more than the row.
 */
export function firstFew<T>(list: readonly T[], limit: number, expanded: boolean): FirstFew<T> {
  const long = list.length > limit + 1;
  if (!long || expanded) return { shown: list, hidden: 0, long };
  return { shown: list.slice(0, limit), hidden: list.length - limit, long };
}
