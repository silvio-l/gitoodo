// Several repos at once in the sidebar (#337): Shift-click picks a range from the anchor,
// Cmd-click (macOS) or Ctrl-click (Windows, Linux) adds or drops one repo, Shift+arrow extends
// from the keyboard, Cmd/Ctrl+A picks every shown repo, Escape lets go. A plain click keeps its
// old meaning: it picks that one repo and opens it. The pick is a set of repo keys (a favourite's
// copy and its own row are the same repo) and user groups (`g:<id>`, nested groups included);
// owner nodes and the favourites header are automatic and cannot be picked. Pure, table-tested.

import type { SidebarRow } from "./sidebarModel";

export interface Pick {
  /** Repo keys and `g:<id>` group keys in list order; empty or one means "no multi-selection". */
  readonly keys: readonly string[];
  /** Row id a range starts from: the last plainly or Cmd/Ctrl-clicked row. */
  readonly anchor: string | null;
  /**
   * Keys picked when the anchor was set: a range adds to them, like Finder and Explorer
   * (⌘-click a, ⌘-click c, Shift-click e keeps a and picks c to e).
   */
  readonly base?: readonly string[];
}

export const NO_PICK: Pick = { keys: [], anchor: null };

/** `base` and `range` together, in list order. */
function withBase(rows: readonly SidebarRow[], base: readonly string[], range: string[]): string[] {
  return base.length === 0 ? range : ordered(rows, new Set([...base, ...range]));
}

export type ClickMode = "plain" | "toggle" | "range";

/** How a click counts: Shift picks a range; ⌘ on macOS or Ctrl elsewhere adds or drops one. */
export function clickMode(
  event: { readonly shiftKey: boolean; readonly metaKey: boolean; readonly ctrlKey: boolean },
  mac: boolean,
): ClickMode {
  if (event.shiftKey) return "range";
  // Ctrl-click on macOS is the context menu, so only ⌘ toggles there.
  if (mac ? event.metaKey : event.ctrlKey) return "toggle";
  return "plain";
}

/** A multi-selection is in effect: more than one repo is picked. */
export function isMulti(pick: Pick): boolean {
  return pick.keys.length > 1;
}

/** What a row adds to the pick: its repo key, `g:<id>` for a user group, else nothing. */
const repoKey = (row: SidebarRow | undefined): string | null =>
  row?.kind === "repo" ? row.repo.key : row?.kind === "group" ? row.id : null;

/** The group id of a picked group key, `null` for a repo key. */
export function pickedGroup(key: string): string | null {
  return key.startsWith("g:") ? key.slice(2) : null;
}

/** Pick keys of the rows from `fromId` to `toId` (either order), each once, in list order. */
export function rangeKeys(rows: readonly SidebarRow[], fromId: string, toId: string): string[] {
  const a = rows.findIndex((r) => r.id === fromId);
  const b = rows.findIndex((r) => r.id === toId);
  if (b < 0) return [];
  const [lo, hi] = a < 0 ? [b, b] : a <= b ? [a, b] : [b, a];
  const out: string[] = [];
  for (const row of rows.slice(lo, hi + 1)) {
    const key = repoKey(row);
    if (key !== null && !out.includes(key)) out.push(key);
  }
  return out;
}

/** Keys in the order of `rows`, so the pick reads like the list. */
function ordered(rows: readonly SidebarRow[], keys: ReadonlySet<string>): string[] {
  const out: string[] = [];
  for (const row of rows) {
    const key = repoKey(row);
    if (key !== null && keys.has(key) && !out.includes(key)) out.push(key);
  }
  // Picked repos a filter hides now stay picked, after the shown ones.
  for (const key of keys) if (!out.includes(key)) out.push(key);
  return out;
}

/**
 * The pick after a click on `rowId`. `current` is the repo shown in the main area: with nothing
 * picked yet it counts as the first pick, so Shift- or Cmd-click on a second repo starts from it.
 */
export function clickPick(
  pick: Pick,
  rows: readonly SidebarRow[],
  rowId: string,
  mode: ClickMode,
  current: string | null = null,
): Pick {
  const key = repoKey(rows.find((r) => r.id === rowId));
  if (key === null) return pick;
  const start = startOf(pick, rows, current);
  if (mode === "plain") return { keys: [key], anchor: rowId };
  if (mode === "toggle") {
    const next = new Set(start.keys);
    const adding = !next.has(key);
    if (adding) next.add(key);
    else next.delete(key);
    const keys = ordered(rows, next);
    // A range from here adds to what is picked; the anchor itself is part of the range.
    return { keys, anchor: rowId, base: keys.filter((k) => k !== key) };
  }
  const anchor = start.anchor ?? rowId;
  const base = start.base ?? [];
  return { keys: withBase(rows, base, rangeKeys(rows, anchor, rowId)), anchor, base };
}

/** The pick to build on: the stored one, else the repo shown in the main area. */
function startOf(pick: Pick, rows: readonly SidebarRow[], current: string | null): Pick {
  if (pick.keys.length > 0 || current === null) return pick;
  const row = rows.find((r) => repoKey(r) === current);
  return row === undefined ? pick : { keys: [current], anchor: pick.anchor ?? row.id };
}

/** Shift+arrow: the range from the anchor (or the row left) to the row the focus moves to. */
export function extendPick(
  pick: Pick,
  rows: readonly SidebarRow[],
  fromId: string,
  toId: string,
): Pick {
  const anchor = pick.anchor ?? fromId;
  const base = pick.base ?? [];
  return { keys: withBase(rows, base, rangeKeys(rows, anchor, toId)), anchor, base };
}

/** Cmd/Ctrl+A: every repo and group the list shows. */
export function pickAll(rows: readonly SidebarRow[]): Pick {
  const first = rows.find((r) => repoKey(r) !== null);
  const last = rows.findLast((r) => repoKey(r) !== null);
  if (first === undefined || last === undefined) return NO_PICK;
  return { keys: rangeKeys(rows, first.id, last.id), anchor: first.id };
}

/** The pick without repos that are gone (closed account, removed repo). */
export function prunePick(pick: Pick, known: ReadonlySet<string>): Pick {
  const keys = pick.keys.filter((k) => known.has(k));
  return keys.length === pick.keys.length ? pick : { ...pick, keys };
}

/** Whether a repo row shows as selected: in a multi-selection, else the repo shown. */
export function rowSelected(pick: Pick, key: string, current: string | null): boolean {
  return isMulti(pick) ? pick.keys.includes(key) : key === current;
}

/** What the bulk actions do with the picked repos: counts for the labels, keys to act on. */
export interface BulkPlan {
  /** Working repos the "pause" action stops. */
  readonly pause: readonly string[];
  /** Paused or only read repos the "activate" action switches on. */
  readonly activate: readonly string[];
  /** Repos to star; empty when all are starred already (then `unstar` lists them). */
  readonly star: readonly string[];
  readonly unstar: readonly string[];
  /** Every repo of the selection, also those inside picked groups, for "remove from Gitoodo". */
  readonly remove: readonly string[];
}

/**
 * `keys` are the repos the work switch acts on (picked groups count with every repo inside);
 * `starKeys` the repos picked themselves, which the star acts on (a group is no favourite).
 */
export function bulkPlan(
  keys: readonly string[],
  stateOf: (key: string) => string | undefined,
  starred: ReadonlySet<string>,
  starKeys: readonly string[] = keys,
): BulkPlan {
  const pause = keys.filter((k) => stateOf(k) === "active");
  const activate = keys.filter((k) => {
    const s = stateOf(k);
    return s === "paused" || s === "observed";
  });
  const star = starKeys.filter((k) => !starred.has(k));
  return {
    pause,
    activate,
    star,
    unstar: star.length === 0 ? [...starKeys] : [],
    remove: [...keys],
  };
}

/**
 * What a bulk "move to group" moves: picked groups and repos that do not already travel inside
 * another picked group. `parentOf` names a group's parent, `groupOf` a repo's group.
 */
export function movePlan(
  keys: readonly string[],
  parentOf: (group: string) => string | null,
  groupOf: (repo: string) => string | null,
): { readonly groups: readonly string[]; readonly repos: readonly string[] } {
  const picked = new Set(keys.map(pickedGroup).filter((g): g is string => g !== null));
  const inside = (start: string | null): boolean => {
    const seen = new Set<string>();
    for (let at = start; at !== null && !seen.has(at); at = parentOf(at)) {
      if (picked.has(at)) return true;
      seen.add(at);
    }
    return false;
  };
  const groups: string[] = [];
  const repos: string[] = [];
  for (const key of keys) {
    const group = pickedGroup(key);
    if (group !== null) {
      if (!inside(parentOf(group))) groups.push(group);
    } else if (!inside(groupOf(key))) repos.push(key);
  }
  return { groups, repos };
}
