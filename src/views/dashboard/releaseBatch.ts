// Search, filter and batch edits in the release view (#1707): which issues the search and the
// priority and type filters leave, the selection across repos (click, Shift range, all shown), the
// tri-state labels of a selection and the change they make, the release choices several repos
// share, and the note a batch leaves. Pure, so every rule is tested without the UI.

import type { BatchOutcome, LabelChange } from "../../core/api";
import { priorityOf, priorityOfLabel, type PriorityNames } from "../../core/priority";
import type { PlannedRelease, ReleaseItem } from "../../core/types";
import type { ReleaseRepoView } from "./release";
import { isOwnLabel, typeOfLabel, type IssueType } from "./releasePick";

/**
 * Which issues by state: open ones (open and in progress, the default), only those in progress,
 * only done ones (merged or closed), or all.
 */
export type StateFilter = "open" | "in-progress" | "done" | "all";

export const STATE_FILTERS: readonly StateFilter[] = ["open", "in-progress", "done", "all"];

/** The release an issue is in: the next one, any later one, one by its title, or none. */
export type ReleasePlaceFilter =
  | { readonly kind: "next" }
  | { readonly kind: "later" }
  | { readonly kind: "none" }
  | { readonly kind: "title"; readonly title: string };

/** What the search field and the filters above the tree ask for. */
export interface ReleaseFilter {
  readonly query: string;
  /** A view setting rather than a narrowing: it never opens the tree or drops a repo. */
  readonly state: StateFilter;
  readonly release: ReleasePlaceFilter | null;
  /** The issue's priority as the dispatcher reads it (without a label: P2, a bug P1). */
  readonly priority: number | null;
  /** `"none"`: without a type label. */
  readonly type: IssueType | "none" | null;
  /** The keys of the repos the view is limited to (#1844); empty: every repo. */
  readonly repos: readonly string[];
}

export const DEFAULT_STATE_FILTER: StateFilter = "open";

export const NO_RELEASE_FILTER: ReleaseFilter = {
  query: "",
  state: DEFAULT_STATE_FILTER,
  release: null,
  priority: null,
  type: null,
  repos: [],
};

/** Whether the search or a filter narrows the tree (the state filter only hides items). */
export function narrows(filter: ReleaseFilter): boolean {
  return (
    filter.query.trim() !== "" ||
    filter.release !== null ||
    filter.priority !== null ||
    filter.type !== null
  );
}

/** Whether any filter differs from the default, so "reset" has something to do. */
export function filtered(filter: ReleaseFilter): boolean {
  return narrows(filter) || filter.state !== DEFAULT_STATE_FILTER || scoped(filter);
}

/**
 * Whether the view is limited to some repos (#1844). Unlike the search it drops whole repos, not
 * issues: a chosen repo stays even while nothing of it is planned.
 */
export function scoped(filter: Pick<ReleaseFilter, "repos">): boolean {
  return filter.repos.length > 0;
}

/** The repos the repo filter leaves, in their order; all of them while none is chosen. */
export function inRepos(
  repos: readonly ReleaseRepoView[],
  chosen: readonly string[],
): readonly ReleaseRepoView[] {
  if (chosen.length === 0) return repos;
  const keys = new Set(chosen);
  return repos.filter((r) => keys.has(r.key));
}

/** A repo the repo filter offers: its key, and its name with the account where names repeat. */
export interface RepoChoice {
  readonly key: string;
  readonly label: string;
}

/**
 * The repos to choose from, by name. A name that more than one account has (the same
 * `owner/name` on two forges) carries the account's label, as the sidebar names such an owner.
 */
export function repoChoices(
  repos: readonly Pick<ReleaseRepoView, "key" | "accountId" | "fullName">[],
  accountName: (account: string) => string,
): readonly RepoChoice[] {
  const accounts = new Map<string, Set<string>>();
  for (const r of repos) {
    const name = r.fullName.toLowerCase();
    accounts.set(name, (accounts.get(name) ?? new Set()).add(r.accountId));
  }
  const seen = new Set<string>();
  const out: RepoChoice[] = [];
  for (const r of repos) {
    if (seen.has(r.key)) continue;
    seen.add(r.key);
    const twin = (accounts.get(r.fullName.toLowerCase())?.size ?? 0) > 1;
    out.push({
      key: r.key,
      label: twin ? `${r.fullName} (${accountName(r.accountId)})` : r.fullName,
    });
  }
  return out.sort((a, b) => a.label.localeCompare(b.label));
}

/** Where the repo filter stays across visits, like the state filter and the sort (#1844). */
const REPO_FILTER_KEY = "gitoodo.release.repoFilter";

/** The repo filter kept from the last visit; none when storage fails or holds anything else. */
export function readRepoFilter(storage: Pick<Storage, "getItem">): readonly string[] {
  try {
    return parseRepoFilter(storage.getItem(REPO_FILTER_KEY));
  } catch {
    return [];
  }
}

/** Keeps the repo filter; "all repos" leaves nothing behind. */
export function writeRepoFilter(
  storage: Pick<Storage, "setItem" | "removeItem">,
  repos: readonly string[],
): void {
  try {
    if (repos.length === 0) storage.removeItem(REPO_FILTER_KEY);
    else storage.setItem(REPO_FILTER_KEY, JSON.stringify(repos));
  } catch {
    // Private mode or full storage: the filter only forgets.
  }
}

/** The stored repo filter (a JSON list of repo keys); none for anything else. */
function parseRepoFilter(raw: string | null): readonly string[] {
  if (raw === null) return [];
  try {
    const value: unknown = JSON.parse(raw);
    if (!Array.isArray(value)) return [];
    return [...new Set(value.filter((v): v is string => typeof v === "string" && v !== ""))];
  } catch {
    return [];
  }
}

/** Whether an item's state is one `state` keeps. */
function stateMatches(item: ReleaseItem, state: StateFilter): boolean {
  switch (state) {
    case "open":
      return item.state === "open" || item.state === "in-progress";
    case "in-progress":
      return item.state === "in-progress";
    case "done":
      return item.state === "merged" || item.state === "closed";
    case "all":
      return true;
  }
}

/**
 * Where an item of a repo is planned: the next release (its title, if it has one), a later one, or
 * none ("Ohne Release").
 */
export interface ItemPlace {
  readonly next: boolean;
  readonly title: string | null;
  readonly none?: boolean;
}

/** The place of issue `number` in `repo`: the next release's items first, then each later one. */
export function placeOf(repo: ReleaseRepoView, number: number): ItemPlace {
  const releases = repo.releases ?? [];
  const nextTitle = releases.find((r) => r.next === true)?.title ?? null;
  if (repo.items.some((i) => i.number === number)) return { next: true, title: nextTitle };
  if (repo.loose?.some((i) => i.number === number) === true) {
    return { next: false, title: null, none: true };
  }
  const later = releases.find((r) => r.next !== true && r.items.some((i) => i.number === number));
  return later === undefined
    ? { next: true, title: nextTitle }
    : { next: false, title: later.title };
}

/** Whether `place` is one the release filter keeps. */
function placeMatches(place: ItemPlace, release: ReleasePlaceFilter | null): boolean {
  if (release === null) return true;
  if (release.kind === "next") return place.next;
  if (release.kind === "none") return place.none === true;
  if (release.kind === "later") return !place.next && place.none !== true;
  return place.title === release.title;
}

/** Every release title the repos plan, in version order (`v1.10` after `v1.9`), each once. */
export function releaseTitles(repos: readonly ReleaseRepoView[]): readonly string[] {
  const titles = new Set<string>();
  for (const repo of repos) for (const r of repo.releases ?? []) titles.add(r.title);
  return [...titles].sort((a, b) => a.localeCompare(b, undefined, { numeric: true }));
}

/** The select value of a release filter: `""`, `next`, `later`, `none` or `title:<title>`. */
export function releaseFilterValue(release: ReleasePlaceFilter | null): string {
  if (release === null) return "";
  return release.kind === "title" ? `title:${release.title}` : release.kind;
}

export function releaseFilterOf(value: string): ReleasePlaceFilter | null {
  if (value === "next" || value === "later" || value === "none") return { kind: value };
  if (value.startsWith("title:")) return { kind: "title", title: value.slice("title:".length) };
  return null;
}

/** The stored state filter, the default for anything else. */
export function parseStateFilter(raw: string | null): StateFilter {
  return STATE_FILTERS.find((s) => s === raw) ?? DEFAULT_STATE_FILTER;
}

/** `account/owner/name#n`: one issue across all repos; the selection's key. */
/**
 * How a release's issues are ordered (#1716): the dispatcher's order (the default: the order the
 * autopilot works them in), priority first, by number, or newest first. Done issues keep their
 * own group at the end either way.
 */
export type ReleaseSort = "queue" | "priority" | "number" | "newest";

export const RELEASE_SORTS: readonly ReleaseSort[] = ["queue", "priority", "number", "newest"];

export const DEFAULT_RELEASE_SORT: ReleaseSort = "queue";

/** A stored sort, the default for anything else. */
export function parseReleaseSort(raw: string | null): ReleaseSort {
  return RELEASE_SORTS.find((s) => s === raw) ?? DEFAULT_RELEASE_SORT;
}

/**
 * `items` in the order `sort` asks for. An issue without a place in the queue (closed, or from an
 * older core) goes after those with one; ties fall to the lower number.
 */
export function sortItems(
  items: readonly ReleaseItem[],
  sort: ReleaseSort,
  labelsOf: (item: ReleaseItem) => readonly string[],
  names: PriorityNames,
): readonly ReleaseItem[] {
  const queue = (i: ReleaseItem) => i.queue ?? Number.POSITIVE_INFINITY;
  const byQueue = (a: ReleaseItem, b: ReleaseItem) =>
    queue(a) === queue(b) ? a.number - b.number : queue(a) < queue(b) ? -1 : 1;
  switch (sort) {
    case "queue":
      return [...items].sort(byQueue);
    case "priority":
      return [...items].sort(
        (a, b) => priorityOf(labelsOf(a), names) - priorityOf(labelsOf(b), names) || byQueue(a, b),
      );
    case "number":
      return [...items].sort((a, b) => a.number - b.number);
    case "newest":
      return [...items].sort((a, b) => b.number - a.number);
  }
}

export const batchKey = (repo: string, number: number): string => `${repo}#${String(number)}`;

/** The labels an item carries (empty from older cores). */
export const labelsOfItem = (item: ReleaseItem): readonly string[] => item.labels ?? [];

/** The item's type from its labels, `null` without a type label. */
function itemType(labels: readonly string[]): IssueType | null {
  for (const label of labels) {
    const type = typeOfLabel(label);
    if (type !== null) return type;
  }
  return null;
}

/**
 * Whether `item` (carrying `labels`, planned at `place`) is left by `filter`: its state and
 * release, every word of the search in its title, its number (`12` or `#12`) or one of its
 * labels, and the priority and type filters.
 */
export function matchesItem(
  item: ReleaseItem,
  labels: readonly string[],
  filter: ReleaseFilter,
  names: PriorityNames,
  place: ItemPlace = { next: true, title: null },
): boolean {
  if (!stateMatches(item, filter.state)) return false;
  if (!placeMatches(place, filter.release)) return false;
  if (filter.priority !== null && priorityOf(labels, names) !== filter.priority) return false;
  if (filter.type !== null) {
    const type = itemType(labels);
    if ((filter.type === "none" ? null : filter.type) !== type) return false;
  }
  const words = filter.query.trim().toLowerCase().split(/\s+/).filter(Boolean);
  if (words.length === 0) return true;
  const title = item.title.toLowerCase();
  const number = String(item.number);
  const lower = labels.map((l) => l.toLowerCase());
  return words.every((word) => {
    const bare = word.replace(/^#/, "");
    return (
      title.includes(word) ||
      (bare !== "" && number === bare) ||
      lower.some((l) => l.includes(word))
    );
  });
}

/** Only open work is edited in batches: a merged or closed issue is done. */
export function isEditable(item: ReleaseItem): boolean {
  return item.state === "open" || item.state === "in-progress";
}

/** One issue of the view with its repo and where it shows. */
export interface ShownItem {
  readonly repo: ReleaseRepoView;
  readonly item: ReleaseItem;
  readonly key: string;
}

/** Every item of `repo`: the next release's, then each later release's, then those in none. */
export function allItems(repo: ReleaseRepoView): readonly ReleaseItem[] {
  const seen = new Set<number>();
  const out: ReleaseItem[] = [];
  const later = (repo.releases ?? []).filter((r) => r.next !== true);
  for (const item of [...repo.items, ...later.flatMap((r) => r.items), ...(repo.loose ?? [])]) {
    if (seen.has(item.number)) continue;
    seen.add(item.number);
    out.push(item);
  }
  return out;
}

/** The editable items the filter leaves, in the order of `repos`; the selection's order. */
export function shownItems(
  repos: readonly ReleaseRepoView[],
  shows: (repo: ReleaseRepoView, item: ReleaseItem) => boolean,
): readonly ShownItem[] {
  return repos.flatMap((repo) =>
    allItems(repo)
      .filter((item) => isEditable(item) && shows(repo, item))
      .map((item) => ({ repo, item, key: batchKey(repo.key, item.number) })),
  );
}

/** Whether `repo` still shows anything under the filter. */
export function repoShows(
  repo: ReleaseRepoView,
  shows: (repo: ReleaseRepoView, item: ReleaseItem) => boolean,
): boolean {
  return allItems(repo).some((item) => shows(repo, item));
}

/** A click on an item's box (or Space, or Cmd/Ctrl-click): that issue in or out. */
export function toggleOne(selection: ReadonlySet<string>, key: string): ReadonlySet<string> {
  const next = new Set(selection);
  if (next.has(key)) next.delete(key);
  else next.add(key);
  return next;
}

/**
 * Shift-click: every issue from the last clicked one (`anchor`) to `key` in the shown `order`
 * takes `key`'s new state. Without the anchor in view only `key` changes.
 */
export function selectRange(
  selection: ReadonlySet<string>,
  order: readonly string[],
  anchor: string | null,
  key: string,
): ReadonlySet<string> {
  const on = !selection.has(key);
  const to = order.indexOf(key);
  const from = anchor === null ? -1 : order.indexOf(anchor);
  const range =
    from === -1 || to === -1 ? [key] : order.slice(Math.min(from, to), Math.max(from, to) + 1);
  const next = new Set(selection);
  for (const k of range) {
    if (on) next.add(k);
    else next.delete(k);
  }
  return next;
}

/** Cmd/Ctrl+A: every shown issue; once all of them are in, none of them. Hidden ones stay. */
export function selectShown(
  selection: ReadonlySet<string>,
  order: readonly string[],
): ReadonlySet<string> {
  const next = new Set(selection);
  if (order.length > 0 && order.every((k) => next.has(k))) for (const k of order) next.delete(k);
  else for (const k of order) next.add(k);
  return next;
}

/** The selected issues still in the view (a merged or vanished one drops out), in view order. */
export function selectedItems(
  repos: readonly ReleaseRepoView[],
  selection: ReadonlySet<string>,
): readonly ShownItem[] {
  if (selection.size === 0) return [];
  return shownItems(repos, () => true).filter((s) => selection.has(s.key));
}

/** The selection per repo, for one forge call each. */
export interface RepoBatch {
  readonly repo: ReleaseRepoView;
  readonly items: readonly ReleaseItem[];
}

export function byRepo(items: readonly ShownItem[]): readonly RepoBatch[] {
  const out = new Map<string, { repo: ReleaseRepoView; items: ReleaseItem[] }>();
  for (const { repo, item } of items) {
    const group = out.get(repo.key) ?? { repo, items: [] };
    group.items.push(item);
    out.set(repo.key, group);
  }
  return [...out.values()];
}

/** Whether a label is the batch label dialog's: not a priority (its own menu) nor a status. */
export function editableLabel(label: string, names: PriorityNames): boolean {
  return priorityOfLabel(label, names) === null && !isOwnLabel(label);
}

/** A label across the selection: on every issue, on some, on none. */
export type LabelState = "all" | "some" | "none";

/** Each label of `names` (the dialog's list) across `selection` (each issue's labels). */
export function labelStates(
  names: readonly string[],
  selection: readonly (readonly string[])[],
): ReadonlyMap<string, LabelState> {
  const out = new Map<string, LabelState>();
  for (const name of names) {
    const lower = name.toLowerCase();
    const count = selection.filter((labels) =>
      labels.some((l) => l.toLowerCase() === lower),
    ).length;
    out.set(name, count === 0 ? "none" : count === selection.length ? "all" : "some");
  }
  return out;
}

/** The next state of a box: a mixed one becomes all, all none, none all, or back to mixed. */
export function nextLabelState(now: LabelState, was: LabelState): LabelState {
  if (now === "all") return "none";
  if (now === "none") return was === "some" ? "some" : "all";
  return "all";
}

/** The labels to add and remove: every box changed to all or none; mixed ones stay as they are. */
export function batchLabelChange(
  was: ReadonlyMap<string, LabelState>,
  now: ReadonlyMap<string, LabelState>,
): LabelChange {
  const add: string[] = [];
  const remove: string[] = [];
  for (const [name, state] of now) {
    if (state === (was.get(name) ?? "none")) continue;
    if (state === "all") add.push(name);
    else if (state === "none") remove.push(name);
  }
  return { add, remove };
}

/** The labels an issue carries after `change`, the forge's order kept. */
export function appliedLabels(labels: readonly string[], change: LabelChange): readonly string[] {
  const removed = new Set(change.remove.map((l) => l.toLowerCase()));
  return [
    ...labels.filter((l) => !removed.has(l.toLowerCase())),
    ...change.add.filter((a) => !labels.some((l) => l.toLowerCase() === a.toLowerCase())),
  ];
}

/** The labels after setting the priority to `level`: exactly that priority label. */
export function withPriority(
  labels: readonly string[],
  level: number,
  names: PriorityNames,
): readonly string[] {
  const label = names[level] ?? `priority:p${String(level)}`;
  return [...labels.filter((l) => priorityOfLabel(l, names) === null), label];
}

/** One option of the batch release choice: the same release (by title) in every repo, or none. */
export interface BatchReleaseOption {
  /** `next`, `none` or `title:<title>`. */
  readonly key: string;
  /** `null` for the next release (without a version) and for no release. */
  readonly title: string | null;
}

/**
 * The places every selected repo has: each open release title they all plan (the next one
 * first), "next release" and "no release".
 */
export function batchReleaseChoices(
  releases: readonly (readonly PlannedRelease[])[],
): readonly BatchReleaseOption[] {
  const [first, ...rest] = releases;
  const shared = (first ?? []).filter((r) =>
    rest.every((rs) => rs.some((o) => o.title === r.title)),
  );
  return [
    { key: "next", title: null },
    ...shared.map((r) => ({ key: `title:${r.title}`, title: r.title })),
    { key: "none", title: null },
  ];
}

/** What a batch did: the issues it changed, the ones already so, and the ones the forge refused. */
export interface BatchResult {
  readonly changed: number;
  readonly unchanged: number;
  readonly failed: readonly { readonly key: string; readonly number: number }[];
}

/** Sums the outcomes of each repo's call (`repo` keys the failures). */
export function batchResult(
  outcomes: readonly { readonly repo: string; readonly outcomes: readonly BatchOutcome[] }[],
): BatchResult {
  let changed = 0;
  let unchanged = 0;
  const failed: { key: string; number: number }[] = [];
  for (const { repo, outcomes: list } of outcomes) {
    for (const o of list) {
      if (o.change === undefined) {
        failed.push({ key: batchKey(repo, o.number), number: o.number });
      } else if (o.change.add.length === 0 && o.change.remove.length === 0) {
        unchanged += 1;
      } else {
        changed += 1;
      }
    }
  }
  return { changed, unchanged, failed };
}

/**
 * The selection once a batch has run (#2054): its issues leave it, except those the forge refused,
 * so they can be tried again. Issues selected while it ran stay selected.
 */
export function selectionAfterBatch(
  selection: ReadonlySet<string>,
  batch: readonly RepoBatch[],
  result: Pick<BatchResult, "failed">,
): ReadonlySet<string> {
  const failed = new Set(result.failed.map((f) => f.key));
  const done = new Set<string>();
  for (const { repo, items } of batch) {
    for (const item of items) {
      const key = batchKey(repo.key, item.number);
      if (!failed.has(key)) done.add(key);
    }
  }
  if (![...done].some((key) => selection.has(key))) return selection;
  return new Set([...selection].filter((key) => !done.has(key)));
}

/** A batch above this many issues asks first (#1707). */
export const CONFIRM_ABOVE = 10;
