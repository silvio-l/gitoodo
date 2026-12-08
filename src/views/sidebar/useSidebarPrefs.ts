// Favourites, hidden repos and the fold state of the sidebar (#758), kept like the dashboard's
// fold state: a local copy for the first frame, the settings file as the record. Every start
// begins folded unless the user chose "remember the last state" in the settings.

import { useCallback, useEffect, useRef, useState } from "react";
import { getSettings, saveSettings } from "../../core/api";
import { queueWrite } from "../../state/listPrefs";
import {
  loadLocalSidebarPrefs,
  onSidebarStartup,
  saveLocalSidebarPrefs,
  sidebarPrefsFromSettings,
  sidebarPrefsOf,
  startExpanded,
  withSidebarPrefs,
  type SidebarPrefs,
} from "./sidebarPrefs";
import { foldedAll, setFolds, withOverlay, type FoldState } from "./sidebarModel";

/** Fold clicks come in bursts; the settings file is written once they settle. */
const WRITE_DELAY_MS = 600;

export interface SidebarPrefsState {
  readonly prefs: SidebarPrefs;
  readonly update: (change: (p: SidebarPrefs) => SidebarPrefs) => void;
  readonly fold: FoldState;
  readonly setFold: (ids: readonly string[], open: boolean) => void;
}

/**
 * `filtering` starts the fold overlay of a search or filter and drops it afterwards (see
 * `FoldState`). `lastSynced` re-reads the start mode the settings page may have changed.
 */
export function useSidebarPrefs(filtering: boolean, lastSynced: unknown): SidebarPrefsState {
  const [prefs, setPrefs] = useState(loadLocalSidebarPrefs);
  const [baseFold, setBaseFold] = useState<FoldState>(() => ({
    ...foldedAll(),
    expanded: startExpanded(loadLocalSidebarPrefs()),
  }));
  const latest = useRef(prefs);
  const touched = useRef(false);
  const ready = useRef(false);
  const timer = useRef<ReturnType<typeof setTimeout> | undefined>(undefined);

  // The sidebar owns favourites, hidden repos and the fold state; the start mode belongs to the
  // settings page, so a write keeps the one on disk.
  const flush = useCallback(() => {
    clearTimeout(timer.current);
    timer.current = setTimeout(() => {
      queueWrite(async () => {
        const settings = await getSettings();
        const disk = sidebarPrefsFromSettings(settings);
        const next = { ...latest.current, startup: disk?.startup ?? latest.current.startup };
        return saveSettings(withSidebarPrefs(settings, next));
      });
    }, WRITE_DELAY_MS);
  }, []);

  const commit = useCallback(
    (next: SidebarPrefs) => {
      latest.current = next;
      setPrefs(next);
      saveLocalSidebarPrefs(next);
      if (ready.current) flush();
    },
    [flush],
  );

  // First load: the settings file wins over the local copy unless the user acted already.
  useEffect(() => {
    let alive = true;
    getSettings().then(
      (settings) => {
        if (!alive) return;
        ready.current = true;
        const saved = sidebarPrefsFromSettings(settings);
        if (touched.current) {
          flush();
          return;
        }
        if (saved === null) return;
        latest.current = saved;
        setPrefs(saved);
        saveLocalSidebarPrefs(saved);
        setBaseFold((f) => ({ ...f, expanded: startExpanded(saved) }));
      },
      () => {
        // Without the shell (browser demo) the local copy is the record.
        ready.current = true;
      },
    );
    return () => {
      alive = false;
    };
  }, [flush]);

  // Later syncs follow a settings change: take the start mode the settings page set.
  useEffect(() => {
    if (!ready.current) return undefined;
    let alive = true;
    getSettings().then(
      (settings) => {
        const startup = sidebarPrefsFromSettings(settings)?.startup;
        if (!alive || startup === undefined || startup === latest.current.startup) return;
        latest.current = { ...latest.current, startup };
        setPrefs(latest.current);
        saveLocalSidebarPrefs(latest.current);
      },
      () => undefined,
    );
    return () => {
      alive = false;
    };
  }, [lastSynced]);

  // The settings page announces a new start mode when it is saved: take it at once and, when
  // turned on, record the folds as they are now, so a restart right after shows them.
  const baseExpanded = useRef<ReadonlySet<string>>(baseFold.expanded);
  useEffect(() => {
    baseExpanded.current = baseFold.expanded;
  }, [baseFold.expanded]);
  useEffect(
    () =>
      onSidebarStartup((startup) => {
        if (startup === latest.current.startup) return;
        touched.current = true;
        commit({
          ...latest.current,
          startup,
          expanded: startup === "remember" ? [...baseExpanded.current] : latest.current.expanded,
        });
      }),
    [commit],
  );

  const update = useCallback(
    (change: (p: SidebarPrefs) => SidebarPrefs) => {
      touched.current = true;
      commit(sidebarPrefsOf(change(latest.current)));
    },
    [commit],
  );

  // The overlay lives only as long as the filters: once they are cleared it is dropped. Adjusted
  // while rendering (not in an effect), so no frame shows the old overlay.
  const [wasFiltering, setWasFiltering] = useState(filtering);
  if (wasFiltering !== filtering) {
    setWasFiltering(filtering);
    setBaseFold((f) => withOverlay(f, filtering));
  }
  const fold = withOverlay(baseFold, filtering);

  const setFold = useCallback(
    (ids: readonly string[], open: boolean) => {
      setBaseFold((f) => {
        const next = setFolds(withOverlay(f, filtering), ids, open);
        // Only the base state is remembered; what a search opened is not.
        if (next.overlay === null && latest.current.startup === "remember") {
          touched.current = true;
          const expanded = [...next.expanded];
          queueMicrotask(() => {
            commit({ ...latest.current, expanded });
          });
        }
        return next;
      });
    },
    [filtering, commit],
  );

  useEffect(
    () => () => {
      clearTimeout(timer.current);
    },
    [],
  );

  return { prefs, update, fold, setFold };
}
