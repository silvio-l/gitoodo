// The board's done issues (#1458): what each repository's "Done" group holds, which lists the
// view has to ask the Rust core for, and the week of the "Done" quick filter. Pure, so the rules
// are tested without UI. The core reads the forge only when asked (a group opened, the quick
// filter, or "include done" while searching) and keeps the pages per repository.

import type { DoneIssue, DoneList } from "../../core/types";
import { todayIndices } from "../overview/dashboardModel";

/** What the view knows of one repository's done issues. */
export interface DoneState {
  /** The last answer; kept while a further page loads or a retry fails. */
  readonly list: DoneList | null;
  readonly loading: boolean;
  /** The failed request's error (a `CmdError`) until the next attempt; else `null`. */
  readonly error: unknown;
  /** The earliest `since` (epoch ms) an answer covered; `null` when none asked for one. */
  readonly since: number | null;
  /** When the last answer came (epoch ms); after `DONE_TTL_MS` an open group reads again. */
  readonly readAt: number;
}

/** How long an answer stands before an open group asks again (the core keeps pages as long). */
export const DONE_TTL_MS = 5 * 60_000;

/** Done states by repository key (`account/owner/name`). */
export type DoneLists = ReadonlyMap<string, DoneState>;

/** One request the view should send. */
export interface DoneWant {
  /** The repository key (`account/owner/name`). */
  readonly key: string;
  readonly account: string;
  readonly repo: string;
  readonly pages: number;
  readonly since: number | null;
}

export const NO_DONE: DoneLists = new Map();

export const doneLoading = (state: DoneState | undefined): DoneState => ({
  list: state?.list ?? null,
  loading: true,
  error: null,
  since: state?.since ?? null,
  readAt: state?.readAt ?? 0,
});

/** `state` with the answer to a request for `since` taken in. */
export function doneLoaded(
  state: DoneState | undefined,
  list: DoneList,
  since: number | null,
  at: number,
): DoneState {
  // A fresh read from the first page covers only what it was asked for.
  const before = state === undefined || at - state.readAt >= DONE_TTL_MS ? null : state.since;
  return {
    list,
    loading: false,
    error: null,
    since: since === null ? before : before === null ? since : Math.min(before, since),
    readAt: at,
  };
}

export const doneFailed = (state: DoneState | undefined, error: unknown): DoneState => ({
  list: state?.list ?? null,
  loading: false,
  error,
  since: state?.since ?? null,
  readAt: state?.readAt ?? 0,
});

/** `state` ready to be asked again after a failure ("Try again"). */
export const doneRetried = (state: DoneState | undefined): DoneState | undefined =>
  state === undefined ? undefined : { ...state, error: null };

/**
 * Whether `state` answers `want` already, or is about to. A failed request waits for the user's
 * "Try again", so an unreachable forge is not asked in a loop.
 */
export function doneSatisfied(state: DoneState | undefined, want: DoneWant, now: number): boolean {
  if (state === undefined) return false;
  if (state.loading || state.error !== null) return true;
  const { list } = state;
  if (list === null || now - state.readAt >= DONE_TTL_MS) return false;
  if (!list.more) return true;
  if (list.pages < want.pages) return false;
  return want.since === null || (state.since !== null && state.since <= want.since);
}

const at = (item: DoneIssue): number | null =>
  item.closed_at === null ? null : Date.parse(item.closed_at);

/**
 * The done issues of `state` the group shows: newest close first as the core sorts them, without
 * those the read model lists as open again (reopened since the read), and with `since` only those
 * closed since then.
 */
export function doneItems(
  state: DoneState | undefined,
  open: ReadonlySet<number>,
  since: number | null = null,
): DoneIssue[] {
  const items = state?.list?.items ?? [];
  return items.filter((item) => {
    if (open.has(item.number)) return false;
    if (since === null) return true;
    const closed = at(item);
    return closed !== null && closed >= since;
  });
}

/** Local midnight of the running week's first day in the activity's `days`, or `null`. */
export function weekStartOf(days: readonly Date[]): number | null {
  if (days.length === 0) return null;
  return days[todayIndices(days.length).weekStart]?.getTime() ?? null;
}

/**
 * When `item` was closed, and whether that lies in the year of `now` (a row then leaves the year
 * out); `null` where the forge does not say.
 */
export function closedOn(
  item: DoneIssue,
  now: number,
): { readonly date: Date; readonly thisYear: boolean } | null {
  const closed = at(item);
  if (closed === null || Number.isNaN(closed)) return null;
  const date = new Date(closed);
  return { date, thisYear: date.getFullYear() === new Date(now).getFullYear() };
}
