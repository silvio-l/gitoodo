// User-defined repository groups (#492): pure model, reconciliation with the live repo list,
// filters, optional automatic sort and tolerant persistence. No UI here; the sidebar builds on it.
// A repo is identified like everywhere else by `<account>/<owner>/<name>` (the account already
// pins the forge host), so the identity is stable across forges and accounts.

import type { AccountConfig, ForgeKind, RepoCounts, RepoModel } from "./types";

/** Orchestrator state of a repo (`RepoModel.state`). */
/** @public */
export type RepoState = RepoModel["state"];
/** @public */
export const REPO_STATES: readonly RepoState[] = ["off", "observed", "paused", "active"];

export type SortMode = "manual" | "alphabetical" | "activity";
/** @public */
export const SORT_MODES: readonly SortMode[] = ["manual", "alphabetical", "activity"];

/** One live repository as the sidebar sees it. */
export interface RepoInfo {
  /** `repoKey(account, fullName)`. */
  readonly key: string;
  readonly account: string;
  /** Host of the account's forge (`forgejo.example.org`). */
  readonly forge: string;
  readonly kind: ForgeKind;
  readonly owner: string;
  readonly name: string;
  readonly fullName: string;
  readonly state: RepoState;
  /** Newest movement in epoch ms; `null` when unknown. */
  readonly activity: number | null;
}

/** @public */
export interface RepoGroup {
  readonly id: string;
  readonly name: string;
  /** Repo keys in the stored manual order. */
  readonly repos: readonly string[];
  /**
   * The group it sits in (#337); missing at the top level, which is where groups saved before
   * nesting existed stay. Siblings keep the order they have in `groups`.
   */
  readonly parent?: string;
}

/**
 * Ungrouped repos are every live repo that is in no group. `order` holds their free arrangement
 * ("manual" sort); repos that are not listed yet follow in the live order, so settings saved
 * before the order existed (no `order` field) migrate without a visible change.
 */
export interface GroupsModel {
  readonly version: 1;
  readonly groups: readonly RepoGroup[];
  readonly sort: SortMode;
  /** Repo keys outside every group, in the user's order. */
  readonly order: readonly string[];
}

export const emptyModel = (): GroupsModel => ({
  version: 1,
  groups: [],
  sort: "manual",
  order: [],
});

export const repoKey = (account: string, fullName: string): string => `${account}/${fullName}`;

function hostOf(baseUrl: string): string {
  try {
    return new URL(baseUrl).host || baseUrl;
  } catch {
    return baseUrl;
  }
}

/** Newest issue movement of a repo in epoch ms, `null` without issues. */
export function activityOf(counts: Pick<RepoCounts, "issues">): number | null {
  let newest: number | null = null;
  for (const issue of counts.issues ?? []) {
    const at = Date.parse(issue.last_movement);
    if (!Number.isNaN(at) && (newest === null || at > newest)) newest = at;
  }
  return newest;
}

/** Joins the read model with the accounts; repos of unknown accounts are left out. */
export function repoInfos(
  accounts: readonly AccountConfig[],
  repos: readonly RepoModel[],
  activity: ReadonlyMap<string, number> = new Map(),
): RepoInfo[] {
  const byId = new Map(accounts.map((a) => [a.id, a]));
  const out: RepoInfo[] = [];
  for (const repo of repos) {
    const account = byId.get(repo.account_id);
    if (!account) continue;
    const slash = repo.full_name.indexOf("/");
    const key = repoKey(repo.account_id, repo.full_name);
    out.push({
      key,
      account: account.id,
      forge: hostOf(account.base_url),
      kind: account.kind,
      owner: slash < 0 ? "" : repo.full_name.slice(0, slash),
      name: slash < 0 ? repo.full_name : repo.full_name.slice(slash + 1),
      fullName: repo.full_name,
      state: repo.state,
      activity: activity.get(key) ?? null,
    });
  }
  return out;
}

// ---- Operations (all pure; invalid input returns the model unchanged) ----

const withGroups = (m: GroupsModel, groups: readonly RepoGroup[]): GroupsModel => ({
  ...m,
  groups,
});

/** Moves the item at `from` to `to` (clamped); same array when nothing changes. */
function moved<T>(list: readonly T[], from: number, to: number): readonly T[] {
  const target = Math.max(0, Math.min(list.length - 1, to));
  if (from < 0 || from >= list.length || from === target) return list;
  const next = list.slice();
  const [item] = next.splice(from, 1);
  next.splice(target, 0, item as T);
  return next;
}

export function createGroup(
  m: GroupsModel,
  name: string,
  parent: string | null = null,
): { model: GroupsModel; id: string | null } {
  const clean = name.trim();
  if (clean === "") return { model: m, id: null };
  if (parent !== null && !m.groups.some((g) => g.id === parent)) return { model: m, id: null };
  let max = 0;
  for (const g of m.groups) {
    const n = /^g(\d+)$/.exec(g.id);
    if (n) max = Math.max(max, Number(n[1]));
  }
  const id = `g${max + 1}`;
  const group: RepoGroup =
    parent === null ? { id, name: clean, repos: [] } : { id, name: clean, repos: [], parent };
  return { model: withGroups(m, [...m.groups, group]), id };
}

export function renameGroup(m: GroupsModel, id: string, name: string): GroupsModel {
  const clean = name.trim();
  if (clean === "" || !m.groups.some((g) => g.id === id && g.name !== clean)) return m;
  return withGroups(
    m,
    m.groups.map((g) => (g.id === id ? { ...g, name: clean } : g)),
  );
}

// ---- Nesting (#337) ----

/** The group `id` sits in, `null` at the top level (or for an unknown id). */
export function parentOf(m: GroupsModel, id: string): string | null {
  return m.groups.find((g) => g.id === id)?.parent ?? null;
}

/** The groups directly in `parent` (`null`: the top level), in their order. */
export function childGroups(m: GroupsModel, parent: string | null): readonly RepoGroup[] {
  return m.groups.filter((g) => (g.parent ?? null) === parent);
}

/** Whether `id` is `ancestor` itself or sits somewhere inside it. Stops on a broken chain. */
function isWithin(m: GroupsModel, id: string, ancestor: string): boolean {
  const parents = new Map(m.groups.map((g) => [g.id, g.parent ?? null]));
  const seen = new Set<string>();
  let at: string | null = id;
  while (at !== null && !seen.has(at)) {
    if (at === ancestor) return true;
    seen.add(at);
    at = parents.get(at) ?? null;
  }
  return false;
}

/** Ids of `id` and every group inside it, at any depth. */
export function groupAndDescendants(m: GroupsModel, id: string): string[] {
  return m.groups.filter((g) => isWithin(m, g.id, id)).map((g) => g.id);
}

/** Names from the top down to `id`, for menus and announcements ("Clients › Web"). */
export function groupPath(m: GroupsModel, id: string): string[] {
  const byId = new Map(m.groups.map((g) => [g.id, g]));
  const out: string[] = [];
  const seen = new Set<string>();
  let at = byId.get(id);
  while (at && !seen.has(at.id)) {
    seen.add(at.id);
    out.unshift(at.name);
    at = at.parent === undefined ? undefined : byId.get(at.parent);
  }
  return out;
}

/** Whether `id` may move into `parent`: not into itself or anything inside it (no cycles). */
export function canNest(m: GroupsModel, id: string, parent: string | null): boolean {
  if (!m.groups.some((g) => g.id === id)) return false;
  if (parent === null) return true;
  return m.groups.some((g) => g.id === parent) && !isWithin(m, parent, id);
}

const withParent = (g: RepoGroup, parent: string | null): RepoGroup => {
  if ((g.parent ?? null) === parent) return g;
  if (parent === null) return { id: g.id, name: g.name, repos: g.repos };
  return { ...g, parent };
};

/**
 * Moves group `id` into `parent` (`null`: the top level), as its last child group. Unchanged
 * where that would put a group inside itself, or where it already is the last one there.
 */
export function nestGroup(m: GroupsModel, id: string, parent: string | null): GroupsModel {
  if (!canNest(m, id, parent)) return m;
  const self = m.groups.find((g) => g.id === id);
  if (!self) return m;
  const siblings = childGroups(m, parent);
  if ((self.parent ?? null) === parent && siblings[siblings.length - 1]?.id === id) return m;
  return withGroups(m, [...m.groups.filter((g) => g.id !== id), withParent(self, parent)]);
}

/**
 * Puts group `id` right before (or after) group `target`, in the group the target sits in.
 * Unchanged where the target is the group itself or inside it, or where nothing would move.
 */
export function placeGroup(
  m: GroupsModel,
  id: string,
  target: string,
  after: boolean,
): GroupsModel {
  if (id === target) return m;
  const self = m.groups.find((g) => g.id === id);
  const anchor = m.groups.find((g) => g.id === target);
  if (!self || !anchor || isWithin(m, target, id)) return m;
  const parent = anchor.parent ?? null;
  const rest = m.groups.filter((g) => g.id !== id);
  const at = rest.findIndex((g) => g.id === target) + (after ? 1 : 0);
  const next = [...rest.slice(0, at), withParent(self, parent), ...rest.slice(at)];
  const same = next.every((g, i) => g === m.groups[i]);
  return same ? m : withGroups(m, next);
}

/**
 * Deletes a group. What it held moves up one level: its groups into its parent, its repos into
 * the parent group or, at the top level, the free order. The repos go to the front of that list,
 * in the group's order: groups show before the repos beside them, so the repos take the place
 * where the group stood instead of dropping to the end of the list (#1355).
 */
export function deleteGroup(m: GroupsModel, id: string): GroupsModel {
  const gone = m.groups.find((g) => g.id === id);
  if (!gone) return m;
  const parent = gone.parent ?? null;
  const groups = m.groups
    .filter((g) => g.id !== id)
    .map((g) => {
      if (g.parent === id) return withParent(g, parent);
      if (g.id === parent) {
        const moving = new Set(gone.repos);
        return { ...g, repos: [...gone.repos, ...g.repos.filter((k) => !moving.has(k))] };
      }
      return g;
    });
  if (parent !== null) return { ...m, groups };
  const moving = new Set(gone.repos);
  return { ...m, groups, order: [...gone.repos, ...m.order.filter((k) => !moving.has(k))] };
}

/**
 * Takes back `deleteGroup(before, id)` on the current model `m` (#1355): the group returns at its
 * place among its siblings, with its name, its parent, the groups it held and those of its repos
 * that still stand where the delete put them. What was changed since stays: a repo moved
 * elsewhere meanwhile keeps its new place, a group that left the parent's level stays put.
 * Unchanged when the group exists again or `before` does not hold it.
 */
export function restoreGroup(m: GroupsModel, before: GroupsModel, id: string): GroupsModel {
  if (m.groups.some((g) => g.id === id)) return m;
  const at = before.groups.findIndex((g) => g.id === id);
  const gone = before.groups[at];
  if (!gone) return m;
  const known = new Set(m.groups.map((g) => g.id));
  // A parent deleted meanwhile: the group comes back where its content went, the top level.
  const parent = gone.parent !== undefined && known.has(gone.parent) ? gone.parent : null;
  const held = new Set(before.groups.filter((g) => g.parent === id).map((g) => g.id));
  const home = parent === null ? null : (m.groups.find((g) => g.id === parent) ?? null);
  const where = home === null ? m.order : home.repos;
  const back = gone.repos.filter((k) => where.includes(k));
  const returning = new Set(back);
  const groups = m.groups.map((g) => {
    if (held.has(g.id) && (g.parent ?? null) === parent) return withParent(g, id);
    if (g === home) return { ...g, repos: g.repos.filter((k) => !returning.has(k)) };
    return g;
  });
  const restored = withParent({ id: gone.id, name: gone.name, repos: back }, parent);
  // After the nearest group that stood before it and still exists; else first.
  const prev = before.groups
    .slice(0, at)
    .reverse()
    .find((g) => known.has(g.id));
  const index = prev === undefined ? 0 : groups.findIndex((g) => g.id === prev.id) + 1;
  const next = withGroups(m, [...groups.slice(0, index), restored, ...groups.slice(index)]);
  if (home !== null) return next;
  return { ...next, order: m.order.filter((k) => !returning.has(k)) };
}

/** @public */
export function moveGroupTo(m: GroupsModel, id: string, index: number): GroupsModel {
  const next = moved(
    m.groups,
    m.groups.findIndex((g) => g.id === id),
    index,
  );
  return next === m.groups ? m : withGroups(m, next);
}

/** Keyboard step among the groups next to it (same parent): `-1` up, `+1` down. */
export function moveGroupBy(m: GroupsModel, id: string, delta: number): GroupsModel {
  const siblings = childGroups(m, parentOf(m, id));
  const at = siblings.findIndex((g) => g.id === id);
  if (at < 0) return m;
  const to = Math.max(0, Math.min(siblings.length - 1, at + delta));
  const target = siblings[to];
  return to === at || !target ? m : placeGroup(m, id, target.id, to > at);
}

/** Group id holding `key`, or `null` when it is ungrouped. */
/** @public */
export function groupOf(m: GroupsModel, key: string): string | null {
  return m.groups.find((g) => g.repos.includes(key))?.id ?? null;
}

const insertAt = (list: readonly string[], key: string, index?: number): string[] => {
  const rest = list.filter((k) => k !== key);
  const at = index === undefined ? rest.length : Math.max(0, Math.min(rest.length, index));
  return [...rest.slice(0, at), key, ...rest.slice(at)];
};

/**
 * Moves a repo into `groupId` or to ungrouped (`null`), at `index` of that list (default: the
 * end). For ungrouped the index counts in the free order (`order`).
 */
export function moveRepo(
  m: GroupsModel,
  key: string,
  groupId: string | null,
  index?: number,
): GroupsModel {
  if (groupId !== null && !m.groups.some((g) => g.id === groupId)) return m;
  const groups = m.groups.map((g) => {
    if (g.id === groupId) return { ...g, repos: insertAt(g.repos, key, index) };
    const rest = g.repos.filter((k) => k !== key);
    return rest.length === g.repos.length ? g : { ...g, repos: rest };
  });
  const order = groupId === null ? insertAt(m.order, key, index) : m.order.filter((k) => k !== key);
  return { ...m, groups, order };
}

/**
 * Drop and menu primitive: puts `key` right before (or after) `target`, in whatever list holds
 * the target (a group or the free order of the ungrouped repos), taking the repo out of its old
 * place. Unchanged when the target is the repo itself or listed nowhere.
 */
export function placeRepo(
  m: GroupsModel,
  key: string,
  target: string,
  after: boolean,
): GroupsModel {
  if (key === target) return m;
  const group = m.groups.find((g) => g.repos.includes(target)) ?? null;
  const list = group?.repos ?? m.order;
  if (!list.includes(target)) return m;
  const rest = list.filter((k) => k !== key);
  const at = rest.indexOf(target) + (after ? 1 : 0);
  // Already there: same list, same position.
  if (rest.length < list.length && list.indexOf(key) === at) return m;
  return moveRepo(m, key, group?.id ?? null, at);
}

/** Keyboard step inside the repo's group or the free order of the ungrouped repos. */
export function moveRepoBy(m: GroupsModel, key: string, delta: number): GroupsModel {
  const group = m.groups.find((g) => g.repos.includes(key));
  const list = group?.repos ?? m.order;
  const next = moved(list, list.indexOf(key), list.indexOf(key) + delta);
  if (next === list) return m;
  return group
    ? withGroups(
        m,
        m.groups.map((g) => (g === group ? { ...g, repos: next } : g)),
      )
    : { ...m, order: next };
}

export function setSort(m: GroupsModel, sort: SortMode): GroupsModel {
  return m.sort === sort ? m : { ...m, sort };
}

/**
 * Follows a rename on the forge (#2524): the repo keeps its place in its group or the free order
 * under the new key. Without the old key, or with the new one already placed, nothing changes.
 */
export function renameRepo(m: GroupsModel, from: string, to: string): GroupsModel {
  const placed = m.order.includes(to) || m.groups.some((g) => g.repos.includes(to));
  const has = m.order.includes(from) || m.groups.some((g) => g.repos.includes(from));
  if (!has || placed) return m;
  const swap = (keys: readonly string[]) => keys.map((k) => (k === from ? to : k));
  return {
    ...m,
    order: swap(m.order),
    groups: m.groups.map((g) => (g.repos.includes(from) ? { ...g, repos: swap(g.repos) } : g)),
  };
}

/** Account id of a repo key (`<account>/<owner>/<name>`). */
function accountOfKey(key: string): string {
  const name = key.lastIndexOf("/");
  const owner = name < 0 ? -1 : key.lastIndexOf("/", name - 1);
  return owner < 0 ? "" : key.slice(0, owner);
}

/**
 * Brings the stored model in line with the live list: repos that vanished drop out of the groups
 * and of the free order (groups stay), repos that appeared are appended to the free order in the
 * live order. Only accounts that already listed repos are judged, so an account that is still
 * loading keeps its places; an empty live list changes nothing at all, so a failed sync cannot
 * wipe anything. Keys of accounts no longer configured (`accounts`, when given) drop out too.
 */
export function reconcile(
  m: GroupsModel,
  live: readonly RepoInfo[],
  accounts?: ReadonlySet<string>,
): GroupsModel {
  if (live.length === 0) return m;
  const keys = new Set(live.map((r) => r.key));
  const loaded = new Set(live.map((r) => r.account));
  const keep = (k: string): boolean => {
    if (keys.has(k)) return true;
    const account = accountOfKey(k);
    if (accounts !== undefined && !accounts.has(account)) return false;
    return !loaded.has(account);
  };
  const groups = m.groups.map((g) => {
    const kept = g.repos.filter(keep);
    return kept.length === g.repos.length ? g : { ...g, repos: kept };
  });
  const grouped = new Set(groups.flatMap((g) => g.repos));
  const listed = new Set<string>();
  const order: string[] = [];
  const add = (k: string) => {
    if (listed.has(k) || grouped.has(k)) return;
    listed.add(k);
    order.push(k);
  };
  for (const k of m.order) if (keep(k)) add(k);
  for (const r of live) add(r.key);
  const groupsChanged = groups.some((g, i) => g !== m.groups[i]);
  const orderChanged = order.length !== m.order.length || order.some((k, i) => k !== m.order[i]);
  if (!groupsChanged && !orderChanged) return m;
  return {
    ...m,
    groups: groupsChanged ? groups : m.groups,
    order: orderChanged ? order : m.order,
  };
}

// ---- Filters and derived tree ----

export interface RepoFilters {
  /** Empty arrays mean "all". */
  readonly forges: readonly string[];
  readonly accounts: readonly string[];
  readonly owners: readonly string[];
  readonly states: readonly RepoState[];
  readonly search: string;
  /** Only favourites (#758). */
  readonly favorites: boolean;
  /** Only repos with open questions or work (#758). */
  readonly work: boolean;
  /** Also list the repos hidden from the sidebar (#758); widens, so it is no active filter. */
  readonly showHidden: boolean;
}

export const emptyFilters = (): RepoFilters => ({
  forges: [],
  accounts: [],
  owners: [],
  states: [],
  search: "",
  favorites: false,
  work: false,
  showHidden: false,
});

/** @public */
export function filtersActive(f: RepoFilters): boolean {
  return (
    f.forges.length > 0 ||
    f.accounts.length > 0 ||
    f.owners.length > 0 ||
    f.states.length > 0 ||
    f.favorites ||
    f.work ||
    f.search.trim() !== ""
  );
}

/** @public */
export interface TreeGroup {
  readonly id: string;
  readonly name: string;
  readonly repos: readonly RepoInfo[];
  /** The group it sits in, `null` at the top level (#337). */
  readonly parent: string | null;
  /** 0 at the top level. */
  readonly depth: number;
}

export interface RepoTree {
  readonly groups: readonly TreeGroup[];
  /** Always shown, never hidden by the group structure. */
  readonly ungrouped: readonly RepoInfo[];
  readonly filtersActive: boolean;
  /** Filters are active and nothing matches: offer "clear filters". */
  readonly empty: boolean;
  readonly shown: number;
  readonly total: number;
}

const byName = (a: RepoInfo, b: RepoInfo): number =>
  a.fullName.toLowerCase() < b.fullName.toLowerCase()
    ? -1
    : a.fullName.toLowerCase() > b.fullName.toLowerCase()
      ? 1
      : a.key < b.key
        ? -1
        : a.key > b.key
          ? 1
          : 0;

const byActivity = (a: RepoInfo, b: RepoInfo): number => {
  if (a.activity === b.activity) return byName(a, b);
  if (a.activity === null) return 1;
  if (b.activity === null) return -1;
  return b.activity - a.activity;
};

/** Sorts `list` in place by an automatic sort; "manual" keeps the order it has. */
export function sorted(list: RepoInfo[], mode: SortMode): RepoInfo[] {
  if (mode === "alphabetical") return list.sort(byName);
  if (mode === "activity") return list.sort(byActivity);
  return list;
}

/** Ungrouped repos in the free order; unlisted ones follow in their live order. */
function inOrder(list: RepoInfo[], order: readonly string[]): RepoInfo[] {
  if (order.length === 0) return list;
  const rank = new Map(order.map((k, i) => [k, i]));
  const end = order.length;
  return list
    .map((r, i) => ({ r, at: rank.get(r.key) ?? end + i }))
    .sort((a, b) => a.at - b.at)
    .map((x) => x.r);
}

const byGroupName = (a: RepoGroup, b: RepoGroup): number =>
  a.name.localeCompare(b.name, undefined, { sensitivity: "base", numeric: true }) ||
  (a.id < b.id ? -1 : a.id > b.id ? 1 : 0);

/** The groups under each parent (`null`: the top level), in the order the sort asks for. */
function groupsInSort(
  m: GroupsModel,
  members: ReadonlyMap<string, readonly RepoInfo[]>,
  parentOf: (g: RepoGroup) => string | null,
): Map<string | null, RepoGroup[]> {
  const kids = new Map<string | null, RepoGroup[]>();
  for (const g of m.groups) {
    const p = parentOf(g);
    const list = kids.get(p);
    if (list) list.push(g);
    else kids.set(p, [g]);
  }
  if (m.sort === "manual") return kids;
  if (m.sort === "alphabetical") {
    for (const list of kids.values()) list.sort(byGroupName);
    return kids;
  }
  // Newest movement of a group: its own repos and every group inside it.
  const newest = new Map<string, number | null>();
  const visiting = new Set<string>();
  const activityOf = (g: RepoGroup): number | null => {
    const known = newest.get(g.id);
    if (known !== undefined) return known;
    if (visiting.has(g.id)) return null;
    visiting.add(g.id);
    let best: number | null = null;
    const take = (v: number | null): void => {
      if (v !== null && (best === null || v > best)) best = v;
    };
    for (const r of members.get(g.id) ?? []) take(r.activity);
    for (const c of kids.get(g.id) ?? []) take(activityOf(c));
    newest.set(g.id, best);
    return best;
  };
  for (const list of kids.values())
    list.sort((a, b) => {
      const x = activityOf(a);
      const y = activityOf(b);
      if (x === y) return byGroupName(a, b);
      if (x === null) return 1;
      if (y === null) return -1;
      return y - x;
    });
  return kids;
}

/**
 * Derives groups → repos./**
 * Derives groups → repos. Linear in repos plus the sort; the stored manual order is never
 * touched, so switching back to "manual" restores it. Unknown keys in groups are ignored.
 */
export function deriveTree(
  m: GroupsModel,
  repos: readonly RepoInfo[],
  filters: RepoFilters = emptyFilters(),
  marks: {
    /** Favourite repo keys, for "only favourites". */
    readonly favorites?: ReadonlySet<string>;
    /** Repo keys with open questions or work, for "only with work". */
    readonly busy?: ReadonlySet<string>;
  } = {},
): RepoTree {
  const active = filtersActive(filters);
  const forges = new Set(filters.forges);
  const accounts = new Set(filters.accounts);
  const owners = new Set(filters.owners);
  const states = new Set<RepoState>(filters.states);
  // One chip for "paused" (#1810): it also takes the repos that never worked ("observed"),
  // which read as paused since the one switch (#877).
  if (states.has("paused") || states.has("observed")) {
    states.add("paused");
    states.add("observed");
  }
  const needle = filters.search.trim().toLowerCase();
  const favorites = marks.favorites ?? new Set<string>();
  const busy = marks.busy ?? new Set<string>();
  const matches = (r: RepoInfo): boolean =>
    (!filters.favorites || favorites.has(r.key)) &&
    (!filters.work || busy.has(r.key)) &&
    (forges.size === 0 || forges.has(r.forge)) &&
    (accounts.size === 0 || accounts.has(r.account)) &&
    (owners.size === 0 || owners.has(r.owner)) &&
    (states.size === 0 || states.has(r.state)) &&
    (needle === "" || r.fullName.toLowerCase().includes(needle));

  const live = new Map(repos.map((r) => [r.key, r]));
  const placed = new Set<string>();
  let shown = 0;
  const members = new Map<string, RepoInfo[]>();
  for (const g of m.groups) {
    const list: RepoInfo[] = [];
    for (const key of g.repos) {
      const repo = live.get(key);
      if (!repo || placed.has(key)) continue;
      placed.add(key);
      if (matches(repo)) list.push(repo);
    }
    members.set(g.id, sorted(list, m.sort));
  }
  // Depth first, each group before what it holds; a filter keeps a group while it or a group
  // inside it has a match. Parse already broke cycles; `seen` guards models built elsewhere.
  const groups: TreeGroup[] = [];
  const seen = new Set<string>();
  const known = new Set(m.groups.map((g) => g.id));
  const parentOf = (g: RepoGroup): string | null =>
    g.parent !== undefined && known.has(g.parent) ? g.parent : null;
  // An automatic sort orders the groups as well (#1810): by name, or by the newest movement of
  // anything inside them; "manual" keeps the stored order.
  const siblings = groupsInSort(m, members, parentOf);
  const walk = (parent: string | null, depth: number): number => {
    let found = 0;
    for (const g of siblings.get(parent) ?? []) {
      if (seen.has(g.id)) continue;
      seen.add(g.id);
      const own = members.get(g.id) ?? [];
      const at = groups.length;
      groups.push({ id: g.id, name: g.name, repos: own, parent, depth });
      const inner = walk(g.id, depth + 1);
      if (active && own.length + inner === 0) groups.length = at;
      found += own.length + inner;
    }
    return found;
  };
  shown += walk(null, 0);
  const loose = repos.filter((r) => !placed.has(r.key) && matches(r));
  const ungrouped = m.sort === "manual" ? inOrder(loose, m.order) : sorted(loose, m.sort);
  shown += ungrouped.length;
  return {
    groups,
    ungrouped,
    filtersActive: active,
    empty: active && shown === 0,
    shown,
    total: live.size,
  };
}

// ---- Persistence ----

/** Browser-local storage key; works in the tray window and in plain browser mode alike. */
export const STORAGE_KEY = "gitoodo.repoGroups";

export function serialize(m: GroupsModel): string {
  return JSON.stringify(m);
}

const isRecord = (v: unknown): v is Record<string, unknown> => typeof v === "object" && v !== null;

/** Tolerant parser: anything unusable yields an empty model, it never throws. */
export function parse(raw: unknown): GroupsModel {
  try {
    const data: unknown = typeof raw === "string" ? JSON.parse(raw) : raw;
    if (!isRecord(data) || data["version"] !== 1 || !Array.isArray(data["groups"])) {
      return emptyModel();
    }
    const ids = new Set<string>();
    const seen = new Set<string>();
    const groups: RepoGroup[] = [];
    for (const g of data["groups"] as unknown[]) {
      if (!isRecord(g) || typeof g["id"] !== "string" || typeof g["name"] !== "string") continue;
      if (g["id"] === "" || g["name"].trim() === "" || ids.has(g["id"])) continue;
      ids.add(g["id"]);
      const repos: string[] = [];
      if (Array.isArray(g["repos"])) {
        for (const k of g["repos"] as unknown[]) {
          if (typeof k === "string" && !seen.has(k)) {
            seen.add(k);
            repos.push(k);
          }
        }
      }
      const parent = typeof g["parent"] === "string" ? g["parent"] : null;
      groups.push(
        parent === null
          ? { id: g["id"], name: g["name"], repos }
          : { id: g["id"], name: g["name"], repos, parent },
      );
    }
    const sort = SORT_MODES.find((s) => s === data["sort"]) ?? "manual";
    // Saved before the free order existed: empty, and `reconcile` fills it in the live order.
    const order: string[] = [];
    if (Array.isArray(data["order"])) {
      for (const k of data["order"] as unknown[]) {
        if (typeof k === "string" && !seen.has(k)) {
          seen.add(k);
          order.push(k);
        }
      }
    }
    return { version: 1, groups: validParents(groups), sort, order };
  } catch {
    return emptyModel();
  }
}

/**
 * Groups saved before nesting have no parent and stay at the top level. A parent that is gone,
 * the group itself or part of a loop is dropped: that group moves to the top level.
 */
function validParents(groups: readonly RepoGroup[]): RepoGroup[] {
  const parents = new Map(groups.map((g) => [g.id, g.parent ?? null]));
  const loops = (id: string): boolean => {
    const seen = new Set<string>();
    let at: string | null = id;
    while (at !== null) {
      if (seen.has(at)) return true;
      seen.add(at);
      at = parents.get(at) ?? null;
    }
    return false;
  };
  const out: RepoGroup[] = [];
  for (const g of groups) {
    const bad = g.parent !== undefined && (!parents.has(g.parent) || loops(g.id));
    const next = bad ? withParent(g, null) : g;
    // Cut the loop here, so the groups after it see a clean chain.
    if (bad) parents.set(g.id, null);
    out.push(next);
  }
  return out;
}

export function loadGroups(storage: Pick<Storage, "getItem"> | null = safeStorage()): GroupsModel {
  try {
    return parse(storage?.getItem(STORAGE_KEY) ?? null);
  } catch {
    return emptyModel();
  }
}

export function saveGroups(
  m: GroupsModel,
  storage: Pick<Storage, "setItem"> | null = safeStorage(),
): void {
  try {
    storage?.setItem(STORAGE_KEY, serialize(m));
  } catch {
    // Storage blocked or full: the groups then hold only for this session.
  }
}

function safeStorage(): Storage | null {
  try {
    return window.localStorage;
  } catch {
    return null;
  }
}
