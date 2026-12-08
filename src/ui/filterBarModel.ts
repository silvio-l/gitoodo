// Pure logic of the filter and sort bar (#61): which groups a view shows, which are active (chips),
// how a group resets, how options toggle, and the "n of m" counter. Filtering itself lives in
// src/core/listFilter.ts (#60).

import {
  emptyFilter,
  periodActive,
  VIEW_CAPS,
  type KnownSources,
  type ListFilter,
  type ListViewId,
} from "../core/listFilter";
import type { RepoRef } from "../core/types";

export type FilterGroup = keyof ListFilter;

/** How many choices the data offers for the groups whose options come from the data. */
export interface OptionCounts {
  readonly repos: number;
  readonly accounts: number;
}

function isActive(filter: ListFilter, group: FilterGroup): boolean {
  const value = filter[group];
  return Array.isArray(value) ? value.length > 0 : periodActive(filter.period);
}

/**
 * Groups the filter menu shows for a view: only what the view offers, and data-driven groups only
 * when there is a real choice (two or more options) or a value is already set.
 */
export function visibleGroups(
  view: ListViewId,
  counts: OptionCounts,
  filter: ListFilter,
): FilterGroup[] {
  return VIEW_CAPS[view].filters.filter((group) => {
    if (group === "repos" || group === "accounts") {
      return counts[group] > 1 || isActive(filter, group);
    }
    return true;
  });
}

/** Active groups of a view in menu order: one chip each. */
export function activeGroups(view: ListViewId, filter: ListFilter): FilterGroup[] {
  return VIEW_CAPS[view].filters.filter((group) => isActive(filter, group));
}

/** What a native date field holds: its day, or none, and whether the typed date is refused. */
export interface DateEntry {
  readonly value: string | null;
  readonly invalid: boolean;
}

/**
 * Reads a native `type="date"` field (#1370): an incomplete or impossible date leaves the value
 * empty but sets `validity.badInput`, so the end stays open and the field names the problem
 * instead of dropping the entry silently.
 */
export function readDateInput(input: {
  readonly value: string;
  readonly validity: { readonly badInput: boolean };
}): DateEntry {
  if (input.value !== "") return { value: input.value, invalid: false };
  return { value: null, invalid: input.validity.badInput };
}

/**
 * The first date field whose typed date is refused (#1370): "Done" moves the focus there instead of
 * closing the panel over an entry it would drop.
 */
export function firstBadDate<T extends { readonly validity: { readonly badInput: boolean } }>(
  inputs: readonly T[],
): T | undefined {
  return inputs.find((input) => input.validity.badInput);
}

/** The filter with one group back at "all". */
export function clearGroup(filter: ListFilter, group: FilterGroup): ListFilter {
  return { ...filter, [group]: emptyFilter()[group] };
}

/** The filter with every group back at "all" (the sort stays). */
export function clearAll(): ListFilter {
  return emptyFilter();
}

/** Adds the value when missing, removes it when present; keeps the order of the rest. */
export function toggle<T extends string>(list: readonly T[], value: T): T[] {
  return list.includes(value) ? list.filter((v) => v !== value) : [...list, value];
}

export function sameRepoRef(a: RepoRef, b: RepoRef): boolean {
  return a.account_id === b.account_id && a.full_name === b.full_name;
}

export function toggleRepo(list: readonly RepoRef[], repo: RepoRef): RepoRef[] {
  return list.some((r) => sameRepoRef(r, repo))
    ? list.filter((r) => !sameRepoRef(r, repo))
    : [...list, repo];
}

/** Repos in first-seen order without duplicates. */
export function uniqueRepos(repos: Iterable<RepoRef>): RepoRef[] {
  const out: RepoRef[] = [];
  for (const repo of repos) {
    if (!out.some((r) => sameRepoRef(r, repo))) {
      out.push({ account_id: repo.account_id, full_name: repo.full_name });
    }
  }
  return out;
}

/** One repo of the filter menu and how many items of the view it has right now. */
export interface RepoOption {
  readonly repo: RepoRef;
  readonly count: number;
}

/** Items per repo, in first-seen order; `weight` counts one item as more (dashboard rows). */
export function tallyRepos<T>(
  items: readonly T[],
  repoOf: (item: T) => RepoRef,
  weight: (item: T) => number = () => 1,
): RepoOption[] {
  const out: { repo: RepoRef; count: number }[] = [];
  for (const item of items) {
    const repo = repoOf(item);
    const hit = out.find((o) => sameRepoRef(o.repo, repo));
    if (hit === undefined) {
      const ref = { account_id: repo.account_id, full_name: repo.full_name };
      out.push({ repo: ref, count: weight(item) });
    } else {
      hit.count += weight(item);
    }
  }
  return out;
}

function byName(a: RepoRef, b: RepoRef): number {
  const name = a.full_name.toLowerCase().localeCompare(b.full_name.toLowerCase());
  if (name !== 0) return name;
  return a.account_id < b.account_id ? -1 : a.account_id > b.account_id ? 1 : 0;
}

/**
 * Repo options of the filter menu (#134): every known repo of all accounts, not only those with
 * items. Repos with items come first, the quiet ones after; both parts sorted by name. Repos that
 * are chosen but unknown (account still waiting for its first poll) stay so they can be cleared.
 */
export function repoOptions(
  known: KnownSources,
  tallies: readonly RepoOption[],
  chosen: readonly RepoRef[] = [],
): RepoOption[] {
  const all = uniqueRepos([...known.repos, ...chosen]).filter((r) =>
    known.accounts.has(r.account_id),
  );
  const options = all.map((repo) => ({
    repo,
    count: tallies.find((t) => sameRepoRef(t.repo, repo))?.count ?? 0,
  }));
  const busy = options.filter((o) => o.count > 0).sort((a, b) => byName(a.repo, b.repo));
  const quiet = options.filter((o) => o.count <= 0).sort((a, b) => byName(a.repo, b.repo));
  return [...busy, ...quiet];
}

/** Options whose label contains the query, ignoring case and surrounding blanks. */
export function searchRepos(
  options: readonly RepoOption[],
  query: string,
  label: (repo: RepoRef) => string,
): RepoOption[] {
  const needle = query.trim().toLocaleLowerCase();
  if (needle === "") return [...options];
  return options.filter((o) => label(o.repo).toLocaleLowerCase().includes(needle));
}

/** From this many repo options on, the repo group gets a search field. */
export const REPO_SEARCH_FROM = 7;

/**
 * Counter of the bar (decision 1b, #109): while a filter is active the bar shows "n of m"
 * (shown of total); without a filter it shows nothing. Change the rule here only.
 */
export function filterCount(
  shown: number,
  total: number,
  activeGroupCount: number,
): { readonly shown: number; readonly total: number } | null {
  return activeGroupCount > 0 ? { shown, total } : null;
}

/** Counter in the head of a list view: the plain total, or "shown of total" under a filter. */
export type HeadCount =
  | { readonly kind: "total"; readonly total: number }
  | { readonly kind: "filtered"; readonly shown: number; readonly total: number };

/**
 * Head counter of a list view (decision 1b, #109). Both lists hold the items the head counts
 * (open questions, unread entries): `all` before, `shown` after the filter. Without an active
 * filter it is the plain total; tray badge and tab badges never see a filter (docs/counters.md).
 */
export function headCount<T>(
  view: ListViewId,
  filter: ListFilter,
  all: readonly T[],
  shown: readonly T[],
  counts: (item: T) => boolean = () => true,
): HeadCount {
  const total = all.filter(counts).length;
  const pair = filterCount(shown.filter(counts).length, total, activeGroups(view, filter).length);
  return pair === null ? { kind: "total", total } : { kind: "filtered", ...pair };
}

/** Where the focus went when it left a control of the open menu (#1068). */
export type FocusTarget = "panel" | "toggle" | "elsewhere" | "unknown";

/**
 * Whether the open menu closes when the focus moves to `next`. The menu is non-modal and floats
 * over the chips and the list, so it closes as soon as the focus leaves it for anything but its own
 * toggle (which opens and closes it itself); otherwise Tab past "Done" would land on a chip hidden
 * under the menu. An unknown target (the window lost focus, a focused option vanished) keeps it.
 */
export function closesOnFocusMove(next: FocusTarget): boolean {
  return next === "elsewhere";
}
