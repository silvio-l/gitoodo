// Saved filter and sort choice of the list views (#60 model, #61 UI). Loaded once from the
// settings; a change applies at once and is written back in the background, one write at a time
// (each write reads the settings first, so overlapping writes could lose a view's choice).
// The fold state of the dashboard groups is kept the same way (#337).

import { createContext, use, useCallback, useEffect, useMemo, useRef, useState } from "react";
import type { ReactNode } from "react";
import { getSettings, loadListPrefs, saveListPrefs, saveSettings } from "../core/api";
import {
  defaultPrefs,
  dropStale,
  knownSources,
  type AllListPrefs,
  type KnownSources,
  type ListContext,
  type ListPrefs,
  type ListViewId,
} from "../core/listFilter";
import type { AccountConfig, RepoRef, SnapshotEvent } from "../core/types";
import {
  groupPrefsFromSettings,
  loadGroupPrefs,
  saveGroupPrefs,
  withGroupPrefs,
  type GroupPrefs,
} from "../views/dashboard/groups";

interface ListPrefsState {
  readonly prefs: AllListPrefs;
  readonly setPrefs: (view: ListViewId, prefs: ListPrefs) => void;
}

const ListPrefsContext = createContext<ListPrefsState | null>(null);

// One write at a time for every read-modify-write of the settings made here.
let writes: Promise<unknown> = Promise.resolve();

/** Queues one read-modify-write of the settings behind the others made by the list views. */
export function queueWrite(write: () => Promise<unknown>): void {
  // A failed write keeps the choice for this session; the core logs the error.
  writes = writes.then(
    () => write().catch(() => undefined),
    () => undefined,
  );
}

const DEFAULTS: AllListPrefs = {
  questions: defaultPrefs("questions"),
  dashboard: defaultPrefs("dashboard"),
};

export function ListPrefsProvider({ children }: { readonly children: ReactNode }) {
  const [all, setAll] = useState<AllListPrefs>(DEFAULTS);
  // Set once the user changed something, so a late load never overwrites a fresh choice.
  const touched = useRef(false);

  useEffect(() => {
    let alive = true;
    loadListPrefs().then(
      (saved) => {
        if (alive && !touched.current) setAll(saved);
      },
      () => undefined, // without the shell (or a broken file) the defaults stay
    );
    return () => {
      alive = false;
    };
  }, []);

  const setPrefs = useCallback((view: ListViewId, next: ListPrefs) => {
    touched.current = true;
    setAll((prev) => ({ ...prev, [view]: next }));
    queueWrite(() => saveListPrefs(view, next));
  }, []);

  const value = useMemo(() => ({ prefs: all, setPrefs }), [all, setPrefs]);
  return <ListPrefsContext value={value}>{children}</ListPrefsContext>;
}

interface ViewPrefs {
  /** The saved choice with repos and accounts that no longer exist dropped. */
  readonly prefs: ListPrefs;
  readonly setPrefs: (prefs: ListPrefs) => void;
  readonly ctx: ListContext;
  /** Accounts and enabled repos that exist right now (filter options). */
  readonly known: KnownSources;
}

/** Choice of one view, ready to filter the given data with. */
export function useViewPrefs(
  view: ListViewId,
  accounts: readonly AccountConfig[],
  snapshots: readonly SnapshotEvent[],
  now: number,
): ViewPrefs {
  const [saved, setPrefs] = useListPrefs(view);
  const disabled = useDisabledRepos();
  const known = useMemo(
    () => knownSources(accounts, snapshots, disabled),
    [accounts, snapshots, disabled],
  );
  const prefs = useMemo(
    () => ({ ...saved, filter: dropStale(saved.filter, known) }),
    [saved, known],
  );
  const ctx = useMemo(() => ({ now, accounts, known }), [now, accounts, known]);
  return { prefs, setPrefs, ctx, known };
}

const NONE: readonly RepoRef[] = [];

/**
 * Repos switched off in the settings; the filter does not offer them. Read when a list view
 * mounts, which it does again after leaving the settings.
 */
function useDisabledRepos(): readonly RepoRef[] {
  const [disabled, setDisabled] = useState(NONE);
  useEffect(() => {
    let alive = true;
    getSettings().then(
      (settings) => {
        if (alive && settings.disabled_repos.length > 0) setDisabled(settings.disabled_repos);
      },
      () => undefined, // without the shell nothing is switched off
    );
    return () => {
      alive = false;
    };
  }, []);
  return disabled;
}

/** Choice of one view and its setter. */
function useListPrefs(view: ListViewId): readonly [ListPrefs, (prefs: ListPrefs) => void] {
  const state = use(ListPrefsContext);
  if (state === null) throw new Error("useListPrefs outside ListPrefsProvider");
  const { prefs, setPrefs } = state;
  const set = useCallback(
    (next: ListPrefs) => {
      setPrefs(view, next);
    },
    [setPrefs, view],
  );
  return [prefs[view], set] as const;
}

/**
 * Grouping and fold state of the dashboard. The local copy shows the first frame; the settings
 * file is the record and wins once loaded, since the web storage may not survive a restart (#337).
 */
export function useGroupPrefs(): readonly [GroupPrefs, (prefs: GroupPrefs) => void] {
  const [prefs, setPrefs] = useState(loadGroupPrefs);
  const touched = useRef(false);
  useEffect(() => {
    let alive = true;
    getSettings().then(
      (settings) => {
        const saved = groupPrefsFromSettings(settings);
        if (alive && !touched.current && saved !== null) setPrefs(saved);
      },
      () => undefined, // without the shell the local copy stays
    );
    return () => {
      alive = false;
    };
  }, []);
  const update = useCallback((next: GroupPrefs) => {
    touched.current = true;
    setPrefs(next);
    saveGroupPrefs(next);
    queueWrite(async () => saveSettings(withGroupPrefs(await getSettings(), next)));
  }, []);
  return [prefs, update] as const;
}
