// Reads the board's done lists (#1458) from the Rust core: only what `wants` asks for (an open
// "Done" group, the quick filter, a done search), at most four repositories at a time, and a
// failed one again only on "Try again", so an unreachable forge is not asked in a loop. A list
// the board wants and does not have yet shows as loading until its answer comes.

import { useCallback, useEffect, useRef, useState } from "react";
import { doneIssues } from "../../core/api";
import {
  doneFailed,
  doneLoaded,
  doneLoading,
  doneRetried,
  doneSatisfied,
  NO_DONE,
  type DoneLists,
  type DoneState,
  type DoneWant,
} from "./doneModel";

/** Requests at once; a board with many repos reads the rest as these come back. */
const PARALLEL = 4;

export interface DoneReader {
  readonly lists: DoneLists;
  /** Some list the board needs is being read. */
  readonly loading: boolean;
  /** Asks the failed list of `key` again. */
  readonly retry: (key: string) => void;
}

export function useDoneLists(wants: readonly DoneWant[], now: number): DoneReader {
  const [lists, setLists] = useState<DoneLists>(NO_DONE);
  // Keys being read; a ref, so the effect does not start a second request for one.
  const reading = useRef(new Set<string>());
  const live = useRef(true);

  useEffect(() => {
    live.current = true;
    return () => {
      live.current = false;
    };
  }, []);

  useEffect(() => {
    for (const want of wants) {
      if (reading.current.size >= PARALLEL) break;
      if (reading.current.has(want.key) || doneSatisfied(lists.get(want.key), want, now)) continue;
      reading.current.add(want.key);
      const since = want.since === null ? null : new Date(want.since).toISOString();
      doneIssues(want.account, want.repo, want.pages, since).then(
        (list) => {
          reading.current.delete(want.key);
          if (!live.current) return;
          const at = Date.now();
          setLists((current) =>
            new Map(current).set(want.key, doneLoaded(current.get(want.key), list, want.since, at)),
          );
        },
        (error: unknown) => {
          reading.current.delete(want.key);
          if (!live.current) return;
          setLists((current) =>
            new Map(current).set(want.key, doneFailed(current.get(want.key), error)),
          );
        },
      );
    }
  }, [wants, lists, now]);

  const retry = useCallback((key: string) => {
    setLists((current) => {
      const next = doneRetried(current.get(key));
      return next === undefined ? current : new Map(current).set(key, next);
    });
  }, []);

  // What is wanted and not there yet is on its way (or queued behind the first four).
  const pending = wants.filter((want) => !doneSatisfied(lists.get(want.key), want, now));
  if (pending.length === 0) return { lists, loading: false, retry };
  const shown = new Map<string, DoneState>(lists);
  for (const want of pending) shown.set(want.key, doneLoading(lists.get(want.key)));
  return { lists: shown, loading: true, retry };
}
