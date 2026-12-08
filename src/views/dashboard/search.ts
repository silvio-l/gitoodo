// Search and quick filters of the overview (#195): narrow the issue items before they are grouped.
// Groups combine with AND, values inside one group with OR. Stored locally (#1393), so a switch to
// another view or a new window keeps them, as the orchestrator board keeps its filters.

import type { AccountConfig, IssueState } from "../../core/types";
import type { IssueItem } from "./groups";

/** What makes an issue stand out besides its status. */
export type Signal = "question" | "failing" | "conflict" | "stale";

export const SIGNALS: readonly Signal[] = ["question", "failing", "conflict", "stale"];

export const STATUSES: readonly IssueState[] = [
  "needs_user",
  "blocked",
  "in_review",
  "in_progress",
  "open",
];

export interface QuickFilter {
  readonly query: string;
  /** Repo keys `account\0repo`. */
  readonly repos: readonly string[];
  readonly statuses: readonly IssueState[];
  readonly signals: readonly Signal[];
  /** Only issues assigned to the login of their account. */
  readonly mine: boolean;
}

export const EMPTY_QUICK_FILTER: QuickFilter = {
  query: "",
  repos: [],
  statuses: [],
  signals: [],
  mine: false,
};

/** Local storage key of the direct-mode search and quick filters (#1393). */
export const QUICK_FILTER_KEY = "gitoodo.directQuickFilter";

function stringList(value: unknown): string[] {
  return Array.isArray(value) ? value.filter((v): v is string => typeof v === "string") : [];
}

/** Reads a stored quick filter; unknown values drop out, broken text gives the empty filter. */
export function parseQuickFilter(raw: string | null): QuickFilter {
  if (raw === null) return EMPTY_QUICK_FILTER;
  try {
    const value: unknown = JSON.parse(raw);
    if (typeof value !== "object" || value === null || Array.isArray(value)) {
      return EMPTY_QUICK_FILTER;
    }
    const v = value as Record<string, unknown>;
    return {
      query: typeof v["query"] === "string" ? v["query"] : "",
      repos: stringList(v["repos"]),
      statuses: stringList(v["statuses"]).filter((s): s is IssueState =>
        (STATUSES as readonly string[]).includes(s),
      ),
      signals: stringList(v["signals"]).filter((s): s is Signal =>
        (SIGNALS as readonly string[]).includes(s),
      ),
      mine: v["mine"] === true,
    };
  } catch {
    return EMPTY_QUICK_FILTER;
  }
}

/** The stored quick filter, or the empty one without storage. */
export function loadQuickFilter(): QuickFilter {
  try {
    return parseQuickFilter(window.localStorage.getItem(QUICK_FILTER_KEY));
  } catch {
    return EMPTY_QUICK_FILTER;
  }
}

/** Keeps `filter` for the next visit of the view and the next window. */
export function saveQuickFilter(filter: QuickFilter): void {
  try {
    window.localStorage.setItem(QUICK_FILTER_KEY, JSON.stringify(filter));
  } catch {
    // Private mode or full storage: the list still works, it only forgets.
  }
}

function repoKey(item: Pick<IssueItem, "account" | "repo">): string {
  return `${item.account}\u0000${item.repo}`;
}

function signalOf(item: IssueItem, signal: Signal): boolean {
  switch (signal) {
    case "question":
      return item.question;
    case "stale":
      return item.stale;
    default:
      return item.pull?.verdict === signal;
  }
}

/**
 * Whether `item` matches the search text: every word must occur in the title, the repo full name,
 * a label, the description or the number (with or without `#`), ignoring case.
 */
export function matchesQuery(item: IssueItem, query: string): boolean {
  const words = query
    .toLocaleLowerCase()
    .split(/\s+/)
    .filter((w) => w !== "");
  if (words.length === 0) return true;
  const number = String(item.number);
  const text =
    `${item.title}\n${item.repo}\n${(item.labels ?? []).join("\n")}\n${item.body ?? ""}`.toLocaleLowerCase();
  return words.every((word) => {
    const digits = word.startsWith("#") ? word.slice(1) : word;
    if (/^\d+$/.test(digits) && digits === number) return true;
    return word.startsWith("#") ? false : text.includes(word);
  });
}

function assignedToMe(item: IssueItem, accounts: readonly AccountConfig[]): boolean {
  const login = accounts.find((a) => a.id === item.account)?.login.toLocaleLowerCase();
  if (login === undefined || login === "") return false;
  return item.assignees.some((a) => a.toLocaleLowerCase() === login);
}

/** The items that pass the search and every active quick filter, in their order. */
export function applyQuickFilter(
  items: readonly IssueItem[],
  filter: QuickFilter,
  accounts: readonly AccountConfig[],
): IssueItem[] {
  return items.filter(
    (item) =>
      matchesQuery(item, filter.query) &&
      (filter.repos.length === 0 || filter.repos.includes(repoKey(item))) &&
      (filter.statuses.length === 0 || filter.statuses.includes(item.status)) &&
      (filter.signals.length === 0 || filter.signals.some((s) => signalOf(item, s))) &&
      (!filter.mine || assignedToMe(item, accounts)),
  );
}

/** Whether anything narrows the list. */
export function isFiltering(filter: QuickFilter): boolean {
  return activeQuickFilters(filter).length > 0;
}

export type ActiveQuickFilter =
  | { readonly kind: "query"; readonly value: string }
  | { readonly kind: "repo"; readonly value: string }
  | { readonly kind: "status"; readonly value: IssueState }
  | { readonly kind: "signal"; readonly value: Signal }
  | { readonly kind: "mine"; readonly value: "mine" };

/** One removable chip per active value, in the order of the bar. */
export function activeQuickFilters(filter: QuickFilter): ActiveQuickFilter[] {
  const query = filter.query.trim();
  return [
    ...(query === "" ? [] : [{ kind: "query" as const, value: query }]),
    ...filter.repos.map((value) => ({ kind: "repo" as const, value })),
    ...filter.statuses.map((value) => ({ kind: "status" as const, value })),
    ...filter.signals.map((value) => ({ kind: "signal" as const, value })),
    ...(filter.mine ? [{ kind: "mine" as const, value: "mine" as const }] : []),
  ];
}

/** Drops one active value; the rest stays. */
export function removeQuickFilter(filter: QuickFilter, chip: ActiveQuickFilter): QuickFilter {
  switch (chip.kind) {
    case "query":
      return { ...filter, query: "" };
    case "repo":
      return { ...filter, repos: filter.repos.filter((v) => v !== chip.value) };
    case "status":
      return { ...filter, statuses: filter.statuses.filter((v) => v !== chip.value) };
    case "signal":
      return { ...filter, signals: filter.signals.filter((v) => v !== chip.value) };
    case "mine":
      return { ...filter, mine: false };
  }
}

/** Adds `value` to the list or takes it out again. */
export function toggleValue<T>(list: readonly T[], value: T): T[] {
  return list.includes(value) ? list.filter((v) => v !== value) : [...list, value];
}

/** Drops repo keys that no longer exist, e.g. after a repo was removed from the sync. */
export function pruneRepos(filter: QuickFilter, known: ReadonlySet<string>): QuickFilter {
  const repos = filter.repos.filter((key) => known.has(key));
  return repos.length === filter.repos.length ? filter : { ...filter, repos };
}
