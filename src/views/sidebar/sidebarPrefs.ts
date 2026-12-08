// Personal layout of the repository sidebar (#758): favourites pinned on top, repos hidden from
// the sidebar, the fold state and how the sidebar opens. The record is the settings file
// (`list_prefs.sidebar`, kept opaque by crates/core), so it survives restarts and travels with
// the settings backup; a local copy shows the first frame. Repos are keyed by their stable id,
// `account/owner/name` (`repoKey`), the same on every forge and machine.

import type { Settings } from "../../core/types";
import { loadItem, saveItem } from "./sidebarModel";

/** How the sidebar opens: everything folded (default), or as it was left. */
type StartMode = "collapsed" | "remember";

const START_MODES: readonly StartMode[] = ["collapsed", "remember"];

export interface SidebarPrefs {
  /** Repo keys in the user's own order (used while the sort is "manual"). */
  readonly favorites: readonly string[];
  /** Repo keys hidden from the sidebar; they stay enabled everywhere else. */
  readonly hidden: readonly string[];
  readonly startup: StartMode;
  /** Open fold ids at the last change; only read back with `startup: "remember"`. */
  readonly expanded: readonly string[];
}

export const DEFAULT_SIDEBAR_PREFS: SidebarPrefs = {
  favorites: [],
  hidden: [],
  startup: "collapsed",
  expanded: [],
};

const LOCAL_KEY = "gitoodo.sidebarPrefs";

const uniqueStrings = (v: unknown): string[] =>
  Array.isArray(v)
    ? [...new Set(v.filter((x): x is string => typeof x === "string" && x !== ""))]
    : [];

/** Validates anything read back from disk; unknown or broken parts fall back to the defaults. */
export function sidebarPrefsOf(raw: unknown): SidebarPrefs {
  if (typeof raw !== "object" || raw === null || Array.isArray(raw)) return DEFAULT_SIDEBAR_PREFS;
  const v = raw as Partial<Record<keyof SidebarPrefs, unknown>>;
  return {
    favorites: uniqueStrings(v.favorites),
    hidden: uniqueStrings(v.hidden),
    startup: START_MODES.find((m) => m === v.startup) ?? "collapsed",
    expanded: uniqueStrings(v.expanded),
  };
}

/** The prefs in the settings file; `null` when none were saved yet. */
export function sidebarPrefsFromSettings(
  settings: Pick<Settings, "list_prefs">,
): SidebarPrefs | null {
  const raw = settings.list_prefs?.["sidebar"];
  return raw === undefined || raw === null ? null : sidebarPrefsOf(raw);
}

/** The settings with the sidebar prefs replaced; everything else is untouched. */
export function withSidebarPrefs(settings: Settings, prefs: SidebarPrefs): Settings {
  return { ...settings, list_prefs: { ...settings.list_prefs, sidebar: sidebarPrefsOf(prefs) } };
}

/** The fold state a start begins with: nothing open, unless the user wants the last state. */
export function startExpanded(prefs: SidebarPrefs): Set<string> {
  return prefs.startup === "remember" ? new Set(prefs.expanded) : new Set();
}

/** Adds the repo to the favourites (at the end) or removes it. */
export function toggleFavorite(prefs: SidebarPrefs, key: string): SidebarPrefs {
  const favorites = prefs.favorites.includes(key)
    ? prefs.favorites.filter((k) => k !== key)
    : [...prefs.favorites, key];
  return { ...prefs, favorites };
}

/** Hides the repo from the sidebar or shows it again. */
export function toggleHidden(prefs: SidebarPrefs, key: string): SidebarPrefs {
  const hidden = prefs.hidden.includes(key)
    ? prefs.hidden.filter((k) => k !== key)
    : [...prefs.hidden, key];
  return { ...prefs, hidden };
}

/** Shows `key` again; unchanged when it is not hidden (the undo of a hide, #1356). */
export function showAgain(prefs: SidebarPrefs, key: string): SidebarPrefs {
  return prefs.hidden.includes(key)
    ? { ...prefs, hidden: prefs.hidden.filter((k) => k !== key) }
    : prefs;
}

/**
 * Moves a favourite within the user's own order, next to `target`. Keys missing from the list
 * leave it unchanged.
 */
export function placeFavorite(
  prefs: SidebarPrefs,
  key: string,
  target: string,
  after: boolean,
): SidebarPrefs {
  if (key === target || !prefs.favorites.includes(key)) return prefs;
  const rest = prefs.favorites.filter((k) => k !== key);
  const at = rest.indexOf(target);
  if (at < 0) return prefs;
  rest.splice(after ? at + 1 : at, 0, key);
  return { ...prefs, favorites: rest };
}

/**
 * Makes the repo a favourite (if it is not yet) and puts it next to `target` in the user's own
 * order, or at the end when `target` is `null` or no favourite. Dragging into the favourites.
 */
export function putFavorite(
  prefs: SidebarPrefs,
  key: string,
  target: string | null,
  after: boolean,
): SidebarPrefs {
  if (key === target) return prefs;
  const rest = prefs.favorites.filter((k) => k !== key);
  const at = target === null ? -1 : rest.indexOf(target);
  if (at < 0) rest.push(key);
  else rest.splice(after ? at + 1 : at, 0, key);
  return { ...prefs, favorites: rest };
}

/** Local copy for the first frame; the settings file is the record. */
export function loadLocalSidebarPrefs(): SidebarPrefs {
  const raw = loadItem(LOCAL_KEY);
  if (raw === null) return DEFAULT_SIDEBAR_PREFS;
  try {
    return sidebarPrefsOf(JSON.parse(raw));
  } catch {
    return DEFAULT_SIDEBAR_PREFS;
  }
}

export function saveLocalSidebarPrefs(prefs: SidebarPrefs): void {
  saveItem(LOCAL_KEY, JSON.stringify(prefs));
}

type StartupListener = (startup: StartMode) => void;
const startupListeners = new Set<StartupListener>();

/** The settings page tells the sidebar the new start mode at once, not only at the next sync. */
export function announceSidebarStartup(startup: StartMode): void {
  startupListeners.forEach((l) => {
    l(startup);
  });
}

/** Subscribes to `announceSidebarStartup`; returns the unsubscribe function. */
export function onSidebarStartup(listener: StartupListener): () => void {
  startupListeners.add(listener);
  return () => {
    startupListeners.delete(listener);
  };
}

/** Follows a rename on the forge (#2524): favourite and hidden keep the new key. */
export function renameInSidebarPrefs(prefs: SidebarPrefs, from: string, to: string): SidebarPrefs {
  const swap = (keys: readonly string[]) => [...new Set(keys.map((k) => (k === from ? to : k)))];
  if (!prefs.favorites.includes(from) && !prefs.hidden.includes(from)) return prefs;
  return { ...prefs, favorites: swap(prefs.favorites), hidden: swap(prefs.hidden) };
}
