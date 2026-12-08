// Pure helpers of the repository sidebar: flat visible rows of the repo tree, the fold state,
// filter options, and the browser-local persistence of filters (#492, #478, #758).

import {
  REPO_STATES,
  emptyFilters,
  sorted,
  type RepoFilters,
  type RepoInfo,
  type RepoState,
  type RepoTree,
  type SortMode,
} from "../../core/repoGroups";

interface RowBase {
  /**
   * Stable row id: `f:`, `g:<group>`, `o:<account>/<owner>`, `r:<repo key>`; a favourite's copy
   * in the favourites section is `fav:<repo key>`.
   */
  readonly id: string;
  /** ARIA tree level, 1 at the top. */
  readonly level: number;
  /** Position among the siblings on the same level under the same parent. */
  readonly index: number;
  readonly siblings: number;
}

/** The pinned "Favourites" section on top (#758). */
interface FavoritesRow extends RowBase {
  readonly kind: "favorites";
  readonly count: number;
  readonly expanded: boolean;
  readonly collapseId: string;
}

/** A user-defined group. */
interface GroupRow extends RowBase {
  readonly kind: "group";
  readonly groupId: string;
  /** The group it sits in, `null` at the top level (#337). */
  readonly parentId: string | null;
  readonly name: string;
  /** Repos in it and in every group inside it. */
  readonly count: number;
  readonly expanded: boolean;
  /** Id in the fold state. */
  readonly collapseId: string;
}

/** Automatic node of the repos outside every group that share one owner on one account. */
interface OwnerRow extends RowBase {
  readonly kind: "owner";
  readonly owner: string;
  readonly account: string;
  /** The same owner name exists on another account too: show the account to tell them apart. */
  readonly showAccount: boolean;
  readonly count: number;
  readonly expanded: boolean;
  readonly collapseId: string;
}

interface RepoRow extends RowBase {
  readonly kind: "repo";
  /** User group the repo belongs to, `null` outside every group. */
  readonly groupId: string | null;
  readonly repo: RepoInfo;
  /** Show "owner/name": inside a user group or the favourites when their owners differ. */
  readonly showOwner: boolean;
  /** This row is the copy in the favourites section (the repo also stands in its own list). */
  readonly favorite: boolean;
  /** The repo is a favourite, wherever this row stands. */
  readonly starred: boolean;
  /** Hidden from the sidebar, listed because "show hidden" is on. */
  readonly hidden: boolean;
  /** Issues stand under it, so it folds (#758). */
  readonly foldable: boolean;
  /** Its issues are shown; always false when it does not fold. */
  readonly expanded: boolean;
  readonly collapseId: string;
}

export type SidebarRow = FavoritesRow | GroupRow | OwnerRow | RepoRow;

/** Rows that hold other rows: the favourites, user groups and owner nodes. */
type NodeRow = FavoritesRow | GroupRow | OwnerRow;

/** Rows that fold: every node, and repos with issues under them. */
export type BranchRow = NodeRow | RepoRow;

export const isBranch = (row: SidebarRow): row is BranchRow => row.kind !== "repo" || row.foldable;

const ownerKey = (r: RepoInfo): string => `${r.account}/${r.owner}`;

/** Collapse id of the owner node a repo outside every group sits under. */
export const ownerCollapseId = (r: RepoInfo): string => `owner:${ownerKey(r)}`;

/** Fold id of the favourites section. */
export const FAVORITES_FOLD = "section:favorites";

/** Fold id of a repo's issue lines. */
const repoFoldId = (key: string): string => `repo:${key}`;

const byOwner = (a: readonly RepoInfo[], b: readonly RepoInfo[]): number => {
  const x = a[0];
  const y = b[0];
  if (!x || !y) return 0;
  const name = x.owner.toLowerCase().localeCompare(y.owner.toLowerCase());
  return name !== 0 ? name : x.account.localeCompare(y.account);
};

// ---- Fold state (#758) ----

/**
 * What is open. `expanded` holds the open fold ids; nothing is open by default, so a start
 * without a stored state shows everything folded. While a search or filter is active, `overlay`
 * records the folds changed during it: nodes with a match open by themselves, repos keep their
 * state. Clearing the filters drops the overlay, which restores the fold state from before.
 */
export interface FoldState {
  readonly expanded: ReadonlySet<string>;
  readonly overlay: ReadonlyMap<string, boolean> | null;
}

export const foldedAll = (): FoldState => ({ expanded: new Set(), overlay: null });

/** Whether the fold `id` is open; `node` marks sections, groups and owners (not repos). */
export function isOpen(state: FoldState, id: string, node: boolean): boolean {
  const set = state.overlay?.get(id);
  if (set !== undefined) return set;
  if (state.overlay !== null && node) return true;
  return state.expanded.has(id);
}

/** Opens or folds every fold in `ids`, in the overlay while one is active. */
export function setFolds(state: FoldState, ids: readonly string[], open: boolean): FoldState {
  if (state.overlay !== null) {
    const overlay = new Map(state.overlay);
    for (const id of ids) overlay.set(id, open);
    return { ...state, overlay };
  }
  const expanded = new Set(state.expanded);
  for (const id of ids) {
    if (open) expanded.add(id);
    else expanded.delete(id);
  }
  return { ...state, expanded };
}

/** Starts (`active`) or ends the filter overlay; the base state is never touched by it. */
export function withOverlay(state: FoldState, active: boolean): FoldState {
  if (active === (state.overlay !== null)) return state;
  return { ...state, overlay: active ? new Map() : null };
}

/** What the rows need to know besides the tree. */
export interface RowMarks {
  /** Favourite repo keys in the user's own order. */
  readonly favorites: readonly string[];
  /** Repo keys hidden from the sidebar. */
  readonly hidden: ReadonlySet<string>;
  /** List hidden repos anyway (marked). */
  readonly showHidden: boolean;
  /** Repo keys with issue lines under them: those repos fold. */
  readonly work: ReadonlySet<string>;
  /** The favourites follow the sort; "manual" is the user's own favourites order. */
  readonly sort: SortMode;
}

const NO_MARKS: RowMarks = {
  favorites: [],
  hidden: new Set(),
  showHidden: false,
  work: new Set(),
  sort: "manual",
};

/** Opens everything: for the full list of folds and for tests. */
export const ALL_OPEN = (): boolean => true;

/**
 * Flattens the tree into the rows the sidebar renders, in order: the favourites first (pinned, a
 * shortcut list: each favourite also stands in its group or among the loose repos), then the user
 * groups, then the repos outside every group as an
 * automatic tree by owner (owner node, then its repos). When all shown repos share one owner,
 * that level adds nothing and the repos stand flat. Hidden repos are left out unless
 * `showHidden`. Folded nodes show only their header; `open(id, node)` decides (see `isOpen`).
 */
export function visibleRows(
  tree: RepoTree,
  open: (id: string, node: boolean) => boolean,
  marks: Partial<RowMarks> = {},
): SidebarRow[] {
  const m: RowMarks = { ...NO_MARKS, ...marks };
  const rows: SidebarRow[] = [];
  const favSet = new Set(m.favorites);
  const shownRepo = (r: RepoInfo): boolean => m.showHidden || !m.hidden.has(r.key);
  const rest = (list: readonly RepoInfo[]): RepoInfo[] => list.filter(shownRepo);

  // Favourites: from wherever they sit in the filtered tree, in the current sort.
  const pool = [...tree.groups.flatMap((g) => g.repos), ...tree.ungrouped].filter(
    (r) => favSet.has(r.key) && shownRepo(r),
  );
  const rank = new Map(m.favorites.map((k, i) => [k, i]));
  const favorites =
    m.sort === "manual"
      ? pool.sort((a, b) => (rank.get(a.key) ?? 0) - (rank.get(b.key) ?? 0))
      : sorted(pool, m.sort);
  const groupOf = new Map<string, string>();
  for (const g of tree.groups) for (const r of g.repos) groupOf.set(r.key, g.id);

  const loose = rest(tree.ungrouped);
  const groups = tree.groups.map((g) => ({ ...g, repos: rest(g.repos) }));
  const owners = new Map<string, RepoInfo[]>();
  for (const repo of loose) {
    const list = owners.get(ownerKey(repo));
    if (list) list.push(repo);
    else owners.set(ownerKey(repo), [repo]);
  }
  const shownOwners = new Set(owners.keys());
  for (const g of groups) for (const r of g.repos) shownOwners.add(ownerKey(r));
  const flat = shownOwners.size <= 1;
  const nodes = flat ? [] : [...owners.values()].sort(byOwner);
  const names = new Map<string, number>();
  for (const list of nodes) {
    const name = list[0]?.owner ?? "";
    names.set(name, (names.get(name) ?? 0) + 1);
  }
  const fav = favorites.length > 0 ? 1 : 0;
  // Nested groups (#337): the tree lists them depth first, so each group's children follow it.
  const kids = new Map<string | null, typeof groups>();
  for (const g of groups) {
    const list = kids.get(g.parent);
    if (list) list.push(g);
    else kids.set(g.parent, [g]);
  }
  const total = new Map<string, number>();
  for (let i = groups.length - 1; i >= 0; i -= 1) {
    const g = groups[i];
    if (!g) continue;
    const inner = (kids.get(g.id) ?? []).reduce((n, c) => n + (total.get(c.id) ?? 0), 0);
    total.set(g.id, g.repos.length + inner);
  }
  const topGroups = kids.get(null) ?? [];
  const top = fav + topGroups.length + (flat ? loose.length : nodes.length);

  const leaves = (
    repos: readonly RepoInfo[],
    where: { readonly groupId: string | null; readonly favorite: boolean },
    level: number,
    showOwner: boolean,
    /** Groups before the repos under the same parent. */
    offset = 0,
  ) => {
    repos.forEach((repo, i) => {
      const foldable = m.work.has(repo.key);
      const collapseId = repoFoldId(repo.key);
      rows.push({
        kind: "repo",
        id: where.favorite ? `fav:${repo.key}` : `r:${repo.key}`,
        level,
        index: level === 1 ? fav + topGroups.length + i : offset + i,
        siblings: level === 1 ? top : offset + repos.length,
        groupId: where.favorite ? (groupOf.get(repo.key) ?? null) : where.groupId,
        repo,
        showOwner,
        favorite: where.favorite,
        starred: favSet.has(repo.key),
        hidden: m.hidden.has(repo.key),
        foldable,
        expanded: foldable && open(collapseId, false),
        collapseId,
      });
    });
  };
  const mixedOwners = (list: readonly RepoInfo[]): boolean =>
    new Set(list.map((r) => ownerKey(r))).size > 1;

  if (fav === 1) {
    const expanded = open(FAVORITES_FOLD, true);
    rows.push({
      kind: "favorites",
      id: "f:",
      level: 1,
      index: 0,
      siblings: top,
      count: favorites.length,
      expanded,
      collapseId: FAVORITES_FOLD,
    });
    if (expanded) leaves(favorites, { groupId: null, favorite: true }, 2, mixedOwners(favorites));
  }

  const group = (g: (typeof groups)[number], level: number, index: number, siblings: number) => {
    const expanded = open(g.id, true);
    rows.push({
      kind: "group",
      id: `g:${g.id}`,
      level,
      index,
      siblings,
      groupId: g.id,
      parentId: g.parent,
      name: g.name,
      count: total.get(g.id) ?? g.repos.length,
      expanded,
      collapseId: g.id,
    });
    if (!expanded) return;
    // Groups first, then its own repos, like folders before files.
    const inner = kids.get(g.id) ?? [];
    const size = inner.length + g.repos.length;
    inner.forEach((c, ci) => {
      group(c, level + 1, ci, size);
    });
    leaves(
      g.repos,
      { groupId: g.id, favorite: false },
      level + 1,
      new Set(g.repos.map((r) => r.owner)).size > 1,
      inner.length,
    );
  };
  topGroups.forEach((g, gi) => {
    group(g, 1, fav + gi, top);
  });

  if (flat) {
    leaves(loose, { groupId: null, favorite: false }, 1, false);
    return rows;
  }
  nodes.forEach((list, oi) => {
    const first = list[0];
    if (!first) return;
    const key = ownerKey(first);
    const collapseId = ownerCollapseId(first);
    const expanded = open(collapseId, true);
    rows.push({
      kind: "owner",
      id: `o:${key}`,
      level: 1,
      index: fav + topGroups.length + oi,
      siblings: top,
      owner: first.owner,
      account: first.account,
      showAccount: (names.get(first.owner) ?? 0) > 1,
      count: list.length,
      expanded,
      collapseId,
    });
    if (expanded) leaves(list, { groupId: null, favorite: false }, 2, false);
  });
  return rows;
}

/** Every fold of the shown (filtered) tree, open or not: what "collapse all" acts on. */
export function allFolds(tree: RepoTree, marks: Partial<RowMarks> = {}): string[] {
  return visibleRows(tree, ALL_OPEN, marks)
    .filter(isBranch)
    .map((r) => r.collapseId);
}

/** The folds next to the branch at `at` (same parent, same level), itself included: Alt-click. */
export function siblingFolds(rows: readonly SidebarRow[], at: number): string[] {
  const row = rows[at];
  if (!row || !isBranch(row)) return [];
  const parent = parentIndex(rows, at);
  const out: string[] = [];
  for (let i = 0; i < rows.length; i += 1) {
    const r = rows[i];
    if (r?.level !== row.level || !isBranch(r)) continue;
    if (parentIndex(rows, i) === parent) out.push(r.collapseId);
  }
  return out;
}

/** Index of the node a row belongs to (ArrowLeft on a child), `null` on the top level. */
export function parentIndex(rows: readonly SidebarRow[], from: number): number | null {
  const row = rows[from];
  if (!row || row.level <= 1) return null;
  for (let i = from - 1; i >= 0; i -= 1) if ((rows[i]?.level ?? 0) < row.level) return i;
  return null;
}

/**
 * The repo rows that share a parent with the repo row at `at`, in order: the contiguous run of
 * repo rows on the same level in the same group (a group's repos, one owner node's repos, the
 * loose repos at the top level, or the favourites). Empty when `at` is not a repo row.
 */
export function repoSiblings(rows: readonly SidebarRow[], at: number): RepoRow[] {
  const row = rows[at];
  if (row?.kind !== "repo") return [];
  const same = (r: SidebarRow | undefined): r is RepoRow =>
    r?.kind === "repo" &&
    r.level === row.level &&
    r.favorite === row.favorite &&
    (row.favorite || r.groupId === row.groupId);
  let start = at;
  while (same(rows[start - 1])) start -= 1;
  let end = at;
  while (same(rows[end + 1])) end += 1;
  return rows.slice(start, end + 1) as RepoRow[];
}

/** A keyboard or menu move: one step, or to the first or last place among the siblings. */
export type MoveStep = -1 | 1 | "first" | "last";

/**
 * Where a repo goes for `step` (#724): the sibling to place it next to, before or after it, and
 * the new 1-based position among `count` siblings. `null` when it already sits there.
 */
export function repoStep(
  rows: readonly SidebarRow[],
  at: number,
  step: MoveStep,
): {
  readonly target: string;
  readonly after: boolean;
  readonly pos: number;
  readonly count: number;
} | null {
  const siblings = repoSiblings(rows, at);
  const self = rows[at];
  const from = siblings.findIndex((r) => r === self);
  if (from < 0) return null;
  const to =
    step === "first"
      ? 0
      : step === "last"
        ? siblings.length - 1
        : Math.max(0, Math.min(siblings.length - 1, from + step));
  const target = siblings[to];
  if (to === from || !target) return null;
  return { target: target.repo.key, after: to > from, pos: to + 1, count: siblings.length };
}

// ---- Drag and drop (#724) ----

/**
 * What is being dragged, with `rowId` the row it was picked up from (a favourite stands twice).
 * `owner` is the owner node key (`account/owner`) of a repo, `groupId` its own group (also for
 * the copy in the favourites).
 */
export type DragSubject =
  | { readonly kind: "group"; readonly rowId: string; readonly id: string; readonly name: string }
  | {
      readonly kind: "repo";
      readonly rowId: string;
      readonly key: string;
      readonly name: string;
      readonly groupId: string | null;
      readonly owner: string;
      /** The repo is a favourite. */
      readonly starred: boolean;
    };

type DropAction =
  /** A group next to another group, in the group that one sits in (#337). */
  | {
      readonly kind: "group-place";
      readonly id: string;
      readonly target: string;
      readonly after: boolean;
    }
  /** A group into another group, as its last group. */
  | { readonly kind: "group-into"; readonly id: string; readonly parent: string }
  | {
      readonly kind: "repo-place";
      readonly key: string;
      readonly target: string;
      readonly after: boolean;
    }
  | { readonly kind: "repo-into"; readonly key: string; readonly groupId: string | null }
  /** Into the favourites: added (or moved) next to `target`, or at the end when `null`. */
  | {
      readonly kind: "fav-place";
      readonly key: string;
      readonly target: string | null;
      readonly after: boolean;
    }
  /** A reorder while the list sorts itself: nothing moves, the hint explains why. */
  | { readonly kind: "auto-sorted" };

export interface DropPlan {
  readonly rowId: string;
  /** The indicator: a line before or after the row, a frame around it, or none. */
  readonly where: "before" | "after" | "into" | null;
  readonly action: DropAction;
}

/** What a press on `row` drags: groups and repos (also the favourites' copies), not the nodes. */
export const subjectOf = (row: SidebarRow): DragSubject | null =>
  row.kind === "group"
    ? { kind: "group", rowId: row.id, id: row.groupId, name: row.name }
    : row.kind === "repo"
      ? {
          kind: "repo",
          rowId: row.id,
          key: row.repo.key,
          name: row.repo.fullName,
          groupId: row.groupId,
          owner: ownerKey(row.repo),
          starred: row.starred,
        }
      : null;

/**
 * What dropping `subject` onto `row` does, with `fraction` the pointer's height within the row
 * (0 top, 1 bottom). A group dropped on the middle of another group goes into it (#337), on its
 * upper or lower edge next to it; never into itself or a group inside it. A repo dropped on a
 * group goes into it, on an
 * owner node out of its group; on a repo it takes the place before or after it in that repo's
 * list. The favourites are a shortcut list: a repo dropped on their header becomes a favourite,
 * on a favourite it takes that place in the favourites; its own list stays as it is. Owner nodes
 * are automatic, so a loose repo cannot change its owner node. While the list sorts itself,
 * moving between lists (and a group into another) still works, but a reorder within one, of
 * repos or of groups, is refused with a hint. `null`:
 * nothing to drop here.
 */
export function planDrop(
  subject: DragSubject,
  row: SidebarRow,
  fraction: number,
  ctx: {
    readonly manual: boolean;
    /** Every group in the stored order, with its parent. */
    readonly groups: readonly { readonly id: string; readonly parent?: string }[];
  },
): DropPlan | null {
  const after = fraction >= 0.5;
  if (subject.kind === "group") {
    if (row.kind !== "group" || row.groupId === subject.id) return null;
    const parents = new Map(ctx.groups.map((g) => [g.id, g.parent ?? null]));
    if (!parents.has(subject.id) || !parents.has(row.groupId)) return null;
    // Never into itself or anything inside it.
    let at: string | null = row.groupId;
    for (let n = 0; at !== null && n <= parents.size; n += 1) {
      if (at === subject.id) return null;
      at = parents.get(at) ?? null;
    }
    const own = parents.get(subject.id) ?? null;
    if (fraction > 0.25 && fraction < 0.75) {
      // Into the group it already sits in: nothing to do; its edges place it one level up.
      if (row.groupId === own) return null;
      return {
        rowId: row.id,
        where: "into",
        action: { kind: "group-into", id: subject.id, parent: row.groupId },
      };
    }
    // The groups follow the sort as well (#1810): no place among them while it sorts itself.
    if (!ctx.manual) return { rowId: row.id, where: null, action: { kind: "auto-sorted" } };
    if ((parents.get(row.groupId) ?? null) === own) {
      const siblings = ctx.groups.filter((g) => (g.parent ?? null) === own).map((g) => g.id);
      const from = siblings.indexOf(subject.id);
      const to = siblings.indexOf(row.groupId);
      // Next to the neighbour it already stands next to.
      if (after ? to === from - 1 : to === from + 1) return null;
    }
    return {
      rowId: row.id,
      where: after ? "after" : "before",
      action: { kind: "group-place", id: subject.id, target: row.groupId, after },
    };
  }
  const into = (groupId: string | null): DropPlan => ({
    rowId: row.id,
    where: "into",
    action: { kind: "repo-into", key: subject.key, groupId },
  });
  if (row.kind === "favorites") {
    return subject.starred
      ? null
      : {
          rowId: row.id,
          where: "into",
          action: { kind: "fav-place", key: subject.key, target: null, after: true },
        };
  }
  if (row.kind === "repo" && row.favorite) {
    if (row.repo.key === subject.key) return null;
    if (!ctx.manual) {
      // The favourites follow the sort: a new one joins them, an old one cannot move.
      return subject.starred
        ? { rowId: row.id, where: null, action: { kind: "auto-sorted" } }
        : {
            rowId: "f:",
            where: "into",
            action: { kind: "fav-place", key: subject.key, target: null, after: true },
          };
    }
    return {
      rowId: row.id,
      where: after ? "after" : "before",
      action: { kind: "fav-place", key: subject.key, target: row.repo.key, after },
    };
  }
  if (row.kind === "group") return row.groupId === subject.groupId ? null : into(row.groupId);
  if (row.kind === "owner") return subject.groupId === null ? null : into(null);
  if (row.repo.key === subject.key) return null;
  const sameList =
    row.groupId === subject.groupId &&
    (row.groupId !== null || row.level === 1 || ownerKey(row.repo) === subject.owner);
  if (!ctx.manual) {
    return sameList
      ? { rowId: row.id, where: null, action: { kind: "auto-sorted" } }
      : into(row.groupId);
  }
  if (row.groupId === null && subject.groupId === null && !sameList) return null;
  return {
    rowId: row.id,
    where: after ? "after" : "before",
    action: { kind: "repo-place", key: subject.key, target: row.repo.key, after },
  };
}

export interface FilterOptions {
  readonly forges: readonly string[];
  readonly accounts: readonly string[];
  readonly owners: readonly string[];
  readonly states: readonly RepoState[];
}

/**
 * Values worth offering: sorted, unique, states in their fixed order, only those present;
 * "observed" counts as "paused", the state it reads as.
 */
export function filterOptions(repos: readonly RepoInfo[]): FilterOptions {
  const uniq = (pick: (r: RepoInfo) => string): string[] =>
    [...new Set(repos.map(pick).filter((v) => v !== ""))].sort((a, b) => a.localeCompare(b));
  // "observed" reads as paused since the one switch (#877): one chip for both (#1810).
  const present = new Set<RepoState>(
    repos.map((r) => (r.state === "observed" ? "paused" : r.state)),
  );
  return {
    forges: uniq((r) => r.forge),
    accounts: uniq((r) => r.account),
    owners: uniq((r) => r.owner),
    states: REPO_STATES.filter((s) => present.has(s)),
  };
}

type ListField = "forges" | "accounts" | "owners" | "states";

/** Adds or removes one value of a list filter. */
export function toggleFilter(f: RepoFilters, field: ListField, value: string): RepoFilters {
  const list = f[field] as readonly string[];
  const next = list.includes(value) ? list.filter((v) => v !== value) : [...list, value];
  return { ...f, [field]: next };
}

/** Number of chosen filter values (search not counted), for the "Filters (n)" label. */
export const chosenCount = (f: RepoFilters): number =>
  f.forges.length +
  f.accounts.length +
  f.owners.length +
  f.states.length +
  Number(f.favorites) +
  Number(f.work) +
  Number(f.showHidden);

/** The on/off filters of the sidebar's own (#758). */
export type FlagFilter = "favorites" | "work" | "showHidden";

/**
 * The on/off filters worth offering: each only where it can change the list (or is on, so it can
 * be switched off again). "Only with work" always applies, so the panel is never empty (#758).
 */
export function flagOptions(
  f: RepoFilters,
  have: { readonly favorites: number; readonly hidden: number },
): FlagFilter[] {
  const out: FlagFilter[] = [];
  if (f.favorites || have.favorites > 0) out.push("favorites");
  out.push("work");
  if (f.showHidden || have.hidden > 0) out.push("showHidden");
  return out;
}

/** Whether a list filter shows its chips: two values to choose from, or one already chosen. */
export const listFilterShown = (values: readonly string[], chosen: readonly string[]): boolean =>
  values.length >= 2 || chosen.length > 0;

// ---- Persistence (browser-local, like the groups) ----

export const FILTERS_KEY = "gitoodo.repoFilters";

const strings = (v: unknown): string[] =>
  Array.isArray(v) ? v.filter((x): x is string => typeof x === "string") : [];

export function parseFilters(raw: string | null): RepoFilters {
  if (raw === null) return emptyFilters();
  try {
    const v = JSON.parse(raw) as Partial<Record<keyof RepoFilters, unknown>> | null;
    if (typeof v !== "object" || v === null) return emptyFilters();
    return {
      forges: strings(v.forges),
      accounts: strings(v.accounts),
      owners: strings(v.owners),
      // A stored "observed" is the "paused" chip now (#1810).
      states: [
        ...new Set(
          strings(v.states)
            .map((s) => (s === "observed" ? "paused" : s))
            .filter((s): s is RepoState => (REPO_STATES as readonly string[]).includes(s)),
        ),
      ],
      search: typeof v.search === "string" ? v.search : "",
      favorites: v.favorites === true,
      work: v.work === true,
      showHidden: v.showHidden === true,
    };
  } catch {
    return emptyFilters();
  }
}

function storage(): Storage | null {
  try {
    return window.localStorage;
  } catch {
    return null;
  }
}

export function loadItem(key: string): string | null {
  try {
    return storage()?.getItem(key) ?? null;
  } catch {
    return null;
  }
}

export function saveItem(key: string, value: string): void {
  try {
    storage()?.setItem(key, value);
  } catch {
    // Storage blocked or full: the choice then holds only for this session.
  }
}

/** Whether the filter panel stands open (#1810): closed unless the user opened it. */
export const FILTERS_OPEN_KEY = "gitoodo.repoFiltersOpen";

export const parseFiltersOpen = (raw: string | null): boolean => raw === "1";

/** Drops the repos the user switched off (`disabled_repos`), so the sidebar lists only active ones. */
export function withoutDisabled<
  T extends { readonly account_id: string; readonly full_name: string },
>(
  repos: readonly T[],
  disabled: readonly { readonly account_id: string; readonly full_name: string }[],
): T[] {
  if (disabled.length === 0) return [...repos];
  const off = new Set(disabled.map((r) => `${r.account_id}\u0000${r.full_name}`));
  return repos.filter((r) => !off.has(`${r.account_id}\u0000${r.full_name}`));
}
