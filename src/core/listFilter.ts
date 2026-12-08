// Filter and sort model of the list views ("Fragen an mich", Leitstand): pure functions
// plus the (de)serialisation of the saved choice. No UI here; the toolbar builds on these exports.
// The choice is stored in `Settings.list_prefs` (crates/core/src/store/settings.rs), which keeps
// it opaque, so `parseListPrefs` validates everything that comes back from disk.

import type { AccountConfig, QuestionEntry, RepoRef, Settings, SnapshotEvent } from "./types";

export type ListViewId = "questions" | "dashboard";
/** @public */
export const LIST_VIEWS: readonly ListViewId[] = ["questions", "dashboard"];

/** @public */
/** "Longest wait" used to be its own key; it ordered exactly like "oldest" and now maps to it (#1066). */
export type SortKey = "newest" | "oldest" | "project" | "urgency";
/** @public */
export type StatusFilter = "open" | "answered";
/** @public */
export type QuestionKindFilter = "format" | "free";
/** @public */
/** `none` = no `Frist:` at all; deadlines more than 7 days away match none of the three. */
export type DeadlineFilter = "overdue" | "week" | "none";
/** @public */
export type SubjectFilter = "issue" | "pull";

/** @public */
export type Period =
  | { readonly kind: "any" }
  | { readonly kind: "today" }
  | { readonly kind: "days"; readonly days: 7 | 30 }
  /** Local calendar days (YYYY-MM-DD), both ends inclusive; an open end is `null`. */
  | { readonly kind: "custom"; readonly from: string | null; readonly to: string | null };

export interface ListFilter {
  /** Empty = all repos. */
  readonly repos: readonly RepoRef[];
  /** Account ids; empty = all accounts. */
  readonly accounts: readonly string[];
  readonly period: Period;
  /** Empty = any. `open`/`answered`. */
  readonly status: readonly StatusFilter[];
  readonly questionKind: readonly QuestionKindFilter[];
  readonly deadline: readonly DeadlineFilter[];
  readonly subject: readonly SubjectFilter[];
}

export interface ListPrefs {
  readonly filter: ListFilter;
  readonly sort: SortKey;
}

/** @public */
/** Which filters and sorts a view offers (the toolbar of #61 shows exactly these). */
export interface ViewCaps {
  readonly filters: readonly (keyof ListFilter)[];
  readonly sorts: readonly SortKey[];
  readonly status: readonly StatusFilter[];
  readonly defaultSort: SortKey;
}

/** @public */
export const VIEW_CAPS: Readonly<Record<ListViewId, ViewCaps>> = {
  questions: {
    filters: ["repos", "accounts", "period", "status", "questionKind", "deadline", "subject"],
    sorts: ["newest", "oldest", "project", "urgency"],
    status: ["open", "answered"],
    defaultSort: "newest",
  },
  dashboard: {
    filters: ["repos", "accounts"],
    sorts: ["project"],
    status: [],
    defaultSort: "project",
  },
};

export function emptyFilter(): ListFilter {
  return {
    repos: [],
    accounts: [],
    period: { kind: "any" },
    status: [],
    questionKind: [],
    deadline: [],
    subject: [],
  };
}

export function defaultPrefs(view: ListViewId): ListPrefs {
  return { filter: emptyFilter(), sort: VIEW_CAPS[view].defaultSort };
}

/**
 * Whether a period narrows the list: a custom period with both ends open filters nothing, so it
 * counts as inactive (no chip, not in "Filter (n)", #1370).
 */
export function periodActive(period: Period): boolean {
  if (period.kind === "custom") return period.from !== null || period.to !== null;
  return period.kind !== "any";
}

/** Number of active filter groups (for the "reset" chip); the sort is not a filter. */
export function activeFilterCount(filter: ListFilter): number {
  return (
    Number(filter.repos.length > 0) +
    Number(filter.accounts.length > 0) +
    Number(periodActive(filter.period)) +
    Number(filter.status.length > 0) +
    Number(filter.questionKind.length > 0) +
    Number(filter.deadline.length > 0) +
    Number(filter.subject.length > 0)
  );
}

function sameRepo(r: RepoRef, account: string, name: string): boolean {
  return r.account_id === account && r.full_name === name;
}

// ---------------------------------------------------------------------------------------------
// Saved state: parse leniently, never throw.

/** Every key read from untrusted saved data; all values are validated before use. */
type RawKey =
  | "kind"
  | "days"
  | "from"
  | "to"
  | "filter"
  | "sort"
  | "repos"
  | "accounts"
  | "period"
  | "status"
  | "questionKind"
  | "deadline"
  | "subject"
  | "account_id"
  | "full_name"
  | "questions"
  | "dashboard";
type RawRecord = Partial<Record<RawKey, unknown>>;

function isRecord(value: unknown): value is RawRecord {
  return typeof value === "object" && value !== null && !Array.isArray(value);
}

function pick<T extends string>(raw: unknown, allowed: readonly T[]): T[] {
  if (!Array.isArray(raw)) return [];
  const out: T[] = [];
  for (const item of raw) {
    const hit = allowed.find((a) => a === item);
    if (hit !== undefined && !out.includes(hit)) out.push(hit);
  }
  return out;
}

function strings(raw: unknown): string[] {
  if (!Array.isArray(raw)) return [];
  return [...new Set(raw.filter((s): s is string => typeof s === "string" && s !== ""))];
}

function repoRefs(raw: unknown): RepoRef[] {
  if (!Array.isArray(raw)) return [];
  const out: RepoRef[] = [];
  for (const item of raw) {
    if (!isRecord(item)) continue;
    const { account_id: account, full_name: name } = item;
    if (typeof account !== "string" || typeof name !== "string" || name === "") continue;
    if (!out.some((r) => sameRepo(r, account, name))) {
      out.push({ account_id: account, full_name: name });
    }
  }
  return out;
}

const DAY_RE = /^\d{4}-\d{2}-\d{2}$/;

function dayOrNull(raw: unknown): string | null {
  return typeof raw === "string" && DAY_RE.test(raw) && !Number.isNaN(Date.parse(raw)) ? raw : null;
}

function parsePeriod(raw: unknown): Period {
  if (!isRecord(raw)) return { kind: "any" };
  switch (raw.kind) {
    case "today":
      return { kind: "today" };
    case "days":
      return raw.days === 7 || raw.days === 30 ? { kind: "days", days: raw.days } : { kind: "any" };
    case "custom": {
      const from = dayOrNull(raw.from);
      const to = dayOrNull(raw.to);
      if (from === null && to === null) return { kind: "any" };
      // A reversed range would match nothing; swap it.
      return from !== null && to !== null && from > to
        ? { kind: "custom", from: to, to: from }
        : { kind: "custom", from, to };
    }
    default:
      return { kind: "any" };
  }
}

/**
 * Validates one saved view choice. Unknown values, wrong types and options the view does not
 * offer fall back to the defaults.
 */
export function parseListPrefs(view: ListViewId, raw: unknown): ListPrefs {
  const caps = VIEW_CAPS[view];
  const fallback = defaultPrefs(view);
  if (!isRecord(raw)) return fallback;
  const rawFilter = isRecord(raw.filter) ? raw.filter : {};
  const offers = (key: keyof ListFilter): boolean => caps.filters.includes(key);
  const base = emptyFilter();
  const filter: ListFilter = {
    repos: offers("repos") ? repoRefs(rawFilter.repos) : base.repos,
    accounts: offers("accounts") ? strings(rawFilter.accounts) : base.accounts,
    period: offers("period") ? parsePeriod(rawFilter.period) : base.period,
    status: offers("status") ? pick(rawFilter.status, caps.status) : base.status,
    questionKind: offers("questionKind")
      ? pick(rawFilter.questionKind, ["format", "free"] as const)
      : base.questionKind,
    deadline: offers("deadline")
      ? pick(rawFilter.deadline, ["overdue", "week", "none"] as const)
      : base.deadline,
    subject: offers("subject") ? pick(rawFilter.subject, ["issue", "pull"] as const) : base.subject,
  };
  // A saved "waiting" (longest wait, #1066) sorted exactly like "oldest".
  const savedSort = raw.sort === "waiting" ? "oldest" : raw.sort;
  const sort = pick([savedSort], caps.sorts)[0] ?? fallback.sort;
  return { filter, sort };
}

export type AllListPrefs = Readonly<Record<ListViewId, ListPrefs>>;

/** Reads the saved choice of all views from the settings; missing (old file) = defaults. */
export function listPrefsFromSettings(settings: Pick<Settings, "list_prefs">): AllListPrefs {
  const saved = isRecord(settings.list_prefs) ? settings.list_prefs : {};
  return {
    questions: parseListPrefs("questions", saved.questions),
    dashboard: parseListPrefs("dashboard", saved.dashboard),
  };
}

/** The settings with the choice of one view replaced; everything else is untouched. */
export function withListPrefs(settings: Settings, view: ListViewId, prefs: ListPrefs): Settings {
  const current = isRecord(settings.list_prefs) ? settings.list_prefs : {};
  return { ...settings, list_prefs: { ...current, [view]: parseListPrefs(view, prefs) } };
}

// ---------------------------------------------------------------------------------------------
// Stale ids

/** What exists right now; the caller builds it from the accounts and the latest snapshots. */
export interface KnownSources {
  readonly accounts: ReadonlySet<string>;
  /** Enabled repos of all accounts: the core's repo lists plus every repo that has items. */
  readonly repos: readonly RepoRef[];
  /** Accounts with neither a repo list nor a finished poll yet; their saved repos stay. */
  readonly pending: ReadonlySet<string>;
}

/**
 * Collects the accounts and their repos: the full repo list the core sends with each snapshot
 * (#134, so quiet repos are offered too) and the repos of any item (questions, dashboard).
 * Repos the user switched off in the settings (`disabled`) are left out.
 */
export function knownSources(
  accounts: readonly AccountConfig[],
  snapshots: readonly SnapshotEvent[],
  disabled: readonly RepoRef[] = [],
): KnownSources {
  const repos: RepoRef[] = [];
  const add = (account: string, name: string): void => {
    if (disabled.some((r) => sameRepo(r, account, name))) return;
    if (!repos.some((r) => sameRepo(r, account, name))) {
      repos.push({ account_id: account, full_name: name });
    }
  };
  const pending = new Set(accounts.map((a) => a.id));
  for (const s of snapshots) {
    for (const name of s.repos ?? []) add(s.account, name);
    for (const q of s.questions) add(s.account, q.repo);
    for (const d of s.dashboard) add(s.account, d.full_name);
    if (s.repos !== null || s.synced) pending.delete(s.account);
  }
  return { accounts: new Set(accounts.map((a) => a.id)), repos, pending };
}

/**
 * Removes repos and accounts that no longer exist (or were switched off), so a saved choice never
 * hides everything because of a deleted account or repo. Repos of accounts still waiting for their
 * first poll stay, so the choice survives a restart.
 */
export function dropStale(filter: ListFilter, known: KnownSources): ListFilter {
  return {
    ...filter,
    accounts: filter.accounts.filter((a) => known.accounts.has(a)),
    repos: filter.repos.filter(
      (r) =>
        known.accounts.has(r.account_id) &&
        (known.pending.has(r.account_id) ||
          known.repos.some((k) => sameRepo(k, r.account_id, r.full_name))),
    ),
  };
}

// ---------------------------------------------------------------------------------------------
// Context, time helpers

export interface ListContext {
  /** Epoch ms of "now"; injected for deterministic tests. */
  readonly now: number;
  /** Used to tell whether the last commenter is the user (`answered`). */
  readonly accounts: readonly AccountConfig[];
  /** When given, stale repos/accounts in the filter are ignored. */
  readonly known?: KnownSources;
}

const DAY_MS = 24 * 3_600_000;

function parseTime(value: string | null): number | null {
  if (value === null) return null;
  const ms = Date.parse(value);
  return Number.isNaN(ms) ? null : ms;
}

function pad(n: number): string {
  return String(n).padStart(2, "0");
}

/** Local calendar day of an epoch time as YYYY-MM-DD. */
function localDay(ms: number): string {
  const d = new Date(ms);
  return `${String(d.getFullYear())}-${pad(d.getMonth() + 1)}-${pad(d.getDate())}`;
}

function addDays(ms: number, days: number): number {
  const d = new Date(ms);
  d.setDate(d.getDate() + days);
  return d.getTime();
}

function inPeriod(period: Period, time: number | null, now: number): boolean {
  if (period.kind === "any") return true;
  if (time === null) return false;
  switch (period.kind) {
    case "today":
      return localDay(time) === localDay(now);
    case "days":
      return time >= now - period.days * DAY_MS && time <= now;
    case "custom": {
      const day = localDay(time);
      return (
        (period.from === null || day >= period.from) && (period.to === null || day <= period.to)
      );
    }
  }
}

function repoAccountMatch(filter: ListFilter, account: string, repo: string): boolean {
  if (filter.accounts.length > 0 && !filter.accounts.includes(account)) return false;
  if (filter.repos.length > 0 && !filter.repos.some((r) => sameRepo(r, account, repo))) {
    return false;
  }
  return true;
}

function effective(filter: ListFilter, ctx: ListContext): ListFilter {
  return ctx.known === undefined ? filter : dropStale(filter, ctx.known);
}

function stableSort<T>(items: readonly T[], compare: (a: T, b: T) => number): T[] {
  return items
    .map((item, index) => ({ item, index }))
    .sort((a, b) => compare(a.item, b.item) || a.index - b.index)
    .map((x) => x.item);
}

function compareText(a: string, b: string): number {
  const x = a.toLowerCase();
  const y = b.toLowerCase();
  return x < y ? -1 : x > y ? 1 : 0;
}

// ---------------------------------------------------------------------------------------------
// Fragen an mich

export interface QuestionLike {
  readonly account: string;
  readonly entry: QuestionEntry;
}

/** Earliest `Frist:` date (YYYY-MM-DD) over the blocks of a question, if any block has one. */
export function questionDeadline(entry: QuestionEntry): string | undefined {
  let best: string | undefined;
  for (const block of entry.blocks) {
    if (block.deadline !== undefined && (best === undefined || block.deadline < best)) {
      best = block.deadline;
    }
  }
  return best;
}

/** Whether the earliest `Frist:` day of a question lies before today (local time). */
export function isOverdue(entry: QuestionEntry, now: number): boolean {
  const deadline = questionDeadline(entry);
  return deadline !== undefined && deadline < localDay(now);
}

/** Bucket of the deadline; `null` for a deadline more than a week away. */
function deadlineBucket(entry: QuestionEntry, now: number): DeadlineFilter | null {
  const deadline = questionDeadline(entry);
  if (deadline === undefined) return "none";
  if (deadline < localDay(now)) return "overdue";
  return deadline <= localDay(addDays(now, 7)) ? "week" : null;
}

/** A question counts as answered when the user wrote the last comment (the ball is elsewhere). */
function isAnswered(item: QuestionLike, ctx: ListContext): boolean {
  const login = ctx.accounts.find((a) => a.id === item.account)?.login;
  return item.entry.last_commenter.toLowerCase() === login?.toLowerCase();
}

export function filterQuestions<T extends QuestionLike>(
  items: readonly T[],
  filter: ListFilter,
  ctx: ListContext,
): T[] {
  const f = effective(filter, ctx);
  return items.filter((item) => {
    const { entry } = item;
    if (!repoAccountMatch(f, item.account, entry.repo)) return false;
    if (!inPeriod(f.period, parseTime(entry.waiting_since), ctx.now)) return false;
    if (f.status.length > 0 && !f.status.includes(isAnswered(item, ctx) ? "answered" : "open")) {
      return false;
    }
    if (
      f.questionKind.length > 0 &&
      !f.questionKind.includes(entry.blocks.length > 0 ? "format" : "free")
    ) {
      return false;
    }
    if (f.deadline.length > 0) {
      const bucket = deadlineBucket(entry, ctx.now);
      if (bucket === null || !f.deadline.includes(bucket)) return false;
    }
    if (f.subject.length > 0 && !f.subject.includes(entry.kind)) return false;
    return true;
  });
}

function waitedSince(entry: QuestionEntry): number {
  return parseTime(entry.waiting_since) ?? 0;
}

function sortQuestions<T extends QuestionLike>(items: readonly T[], sort: SortKey): T[] {
  const newest = (a: T, b: T): number => waitedSince(b.entry) - waitedSince(a.entry);
  switch (sort) {
    case "oldest": // also the longest wait: the wait starts with the question
      return stableSort(items, (a, b) => waitedSince(a.entry) - waitedSince(b.entry));
    case "project":
      return stableSort(
        items,
        (a, b) =>
          compareText(a.entry.repo, b.entry.repo) ||
          compareText(a.account, b.account) ||
          newest(a, b),
      );
    case "urgency":
      return stableSort(items, (a, b) => {
        const x = questionDeadline(a.entry);
        const y = questionDeadline(b.entry);
        if (x === undefined || y === undefined)
          return Number(x === undefined) - Number(y === undefined);
        return x < y ? -1 : x > y ? 1 : 0;
      });
    case "newest":
      return stableSort(items, newest);
  }
}

// ---------------------------------------------------------------------------------------------
// Leitstand

export interface DashboardLike {
  readonly account: string;
  readonly repo: string;
}

function filterDashboard<T extends DashboardLike>(
  rows: readonly T[],
  filter: ListFilter,
  ctx: ListContext,
): T[] {
  const f = effective(filter, ctx);
  return rows.filter((row) => repoAccountMatch(f, row.account, row.repo));
}

function sortDashboard<T extends DashboardLike>(rows: readonly T[]): T[] {
  return stableSort(
    rows,
    (a, b) => compareText(a.repo, b.repo) || compareText(a.account, b.account),
  );
}

/** Filter then sort in one go, per view. */
export function applyQuestions<T extends QuestionLike>(
  items: readonly T[],
  prefs: ListPrefs,
  ctx: ListContext,
): T[] {
  return sortQuestions(filterQuestions(items, prefs.filter, ctx), prefs.sort);
}

export function applyDashboard<T extends DashboardLike>(
  rows: readonly T[],
  prefs: ListPrefs,
  ctx: ListContext,
): T[] {
  return sortDashboard(filterDashboard(rows, prefs.filter, ctx));
}
