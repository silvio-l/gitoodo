// Live sync state from the core: last snapshot per account, counts, accounts, sync status, startup
// errors. Fed by `get_snapshots`/`get_counts`/`get_sync_state` once and the `snapshot`, `counts`,
// `sync-started`, `sync-finished` and `repo-progress` events afterwards. Until the core answers,
// the window's last view from earlier stands in (#940, docs/startup.md).

import {
  createContext,
  use,
  useCallback,
  useEffect,
  useMemo,
  useRef,
  useState,
  type ReactNode,
} from "react";
import {
  getCounts,
  getPermissions,
  getRepoProgress,
  getSnapshots,
  getStartupErrors,
  getSyncState,
  listAccounts,
  loadStartView,
  refreshRepoLists,
  subscribe,
  syncNow,
} from "../core/api";
import type {
  AccountConfig,
  AccountPermissions,
  CmdError,
  Counts,
  RepoProgressEvent,
  SnapshotEvent,
  SyncState as CoreSyncState,
  SyncStatus,
} from "../core/types";
import { applyInitialStatus, applyStatusEvent, type StatusView } from "./syncStatus";
import {
  applyProgress,
  emptyLoad,
  expectAccounts,
  loadProgress,
  takeSnapshot,
  withEarlier,
  withRow,
  type LoadProgress,
  type LoadState,
} from "./loading";
import { parseStartView, type EarlierReleases, type StartView } from "./startView";
import { withStartupErrors, withoutShortcutErrors } from "./startupErrors";
import { REPO_NEWS_MS, type RepoNews, withListing } from "./repoNews";

/** A manual sync shows "Synchronisiere" at most this long if no snapshot arrives. */
const SYNC_TIMEOUT_MS = 30_000;

interface SyncState extends StatusView {
  /** `get_snapshots` answered (or failed), or the view from earlier is shown; before that nothing is known. */
  readonly loaded: boolean;
  /** The core itself answered `get_snapshots`. */
  readonly live: boolean;
  /** The window's last view, shown until the core answers (#940); `null` without one. */
  readonly earlier: StartView | null;
  /** What still loads since the start (#940). */
  readonly load: LoadState;
  readonly snapshots: readonly SnapshotEvent[];
  /** Counts of the core, the same the tray shows; `null` until known. */
  readonly counts: Counts | null;
  readonly accounts: readonly AccountConfig[];
  /** A manual or tray-triggered sync is running. */
  readonly syncing: boolean;
  /** Epoch ms of the last received snapshot. */
  readonly lastSynced: number | null;
  readonly startupErrors: readonly CmdError[];
  /** Accounts whose stored token lacks scopes (#178); accounts with every scope are absent. */
  readonly permissions: readonly AccountPermissions[];
  /** Repos the last listings found or lost on the forge; `null` once the note faded. */
  readonly repoNews: RepoNews | null;
}

export interface Sync extends SyncState {
  /** Where loading stands since the start (#940): what the status bar says. */
  readonly progress: LoadProgress;
  /** Any sync is running: requested here or reported by the core. Raw, not debounced. */
  readonly running: boolean;
  /** Epoch ms of the last successful sync; falls back to the last snapshot without a status. */
  readonly lastSuccessAt: number | null;
  /** No sync attempt ended yet; `null` while the core status is unknown. */
  readonly neverSynced: boolean | null;
  /** Status of one account, if the core reported one. */
  statusOf: (account: string) => SyncStatus | undefined;
  requestSync: () => void;
  /** Reload the account list (after adding or removing one); drops snapshots of removed accounts. */
  refreshAccounts: () => void;
  /** A new shortcut (or none) is in place: its start-up error no longer applies (#1380). */
  forgetShortcutErrors: () => void;
}

const SyncContext = createContext<Sync | null>(null);

export function SyncProvider({ children }: { readonly children: ReactNode }) {
  const [state, setState] = useState<SyncState>({
    loaded: false,
    live: false,
    earlier: null,
    load: emptyLoad,
    snapshots: [],
    counts: null,
    accounts: [],
    syncing: false,
    lastSynced: null,
    startupErrors: [],
    permissions: [],
    statuses: [],
    overall: null,
    repoNews: null,
  });
  const timer = useRef<number | undefined>(undefined);
  const newsTimer = useRef<number | undefined>(undefined);
  const knownAccounts = useRef<ReadonlySet<string>>(new Set());

  const refreshAccounts = useCallback(() => {
    listAccounts().then(
      (accounts) => {
        const ids = new Set(accounts.map((a) => a.id));
        knownAccounts.current = ids;
        setState((s) => ({
          ...s,
          accounts,
          snapshots: s.snapshots.filter((x) => ids.has(x.account)),
          statuses: s.statuses.filter((x) => ids.has(x.account)),
        }));
      },
      () => {
        // Keep the known accounts; the error bar shows sync failures separately.
      },
    );
  }, []);

  const markSyncing = useCallback(() => {
    window.clearTimeout(timer.current);
    setState((s) => ({ ...s, syncing: true }));
    timer.current = window.setTimeout(() => {
      setState((s) => ({ ...s, syncing: false }));
    }, SYNC_TIMEOUT_MS);
  }, []);

  useEffect(() => {
    let active = true;
    // The view from earlier paints at once (#940), also when the core's first (still empty)
    // answer came first; the core's snapshots then replace it account by account.
    loadStartView().then(
      (raw) => {
        const earlier = parseStartView(raw);
        if (!active || earlier === null) return;
        setState((s) => withEarlier(s, earlier));
      },
      () => {
        // Without a view from earlier the window waits for the core, with placeholders.
      },
    );
    // Both answers are needed before the list may decide between "no account", "empty" and data.
    void Promise.all([
      getSnapshots().catch((): SnapshotEvent[] => []),
      listAccounts().catch((): null => null),
      getSyncState().catch((): CoreSyncState | null => null),
      getCounts().catch((): Counts | null => null),
      // The steps of polls that ran before this window listened (#1421): without them an
      // account that already listed its repositories would look not signed in.
      getRepoProgress().catch((): RepoProgressEvent[] => []),
    ]).then(([snapshots, accounts, status, counts, steps]) => {
      if (!active) return;
      if (accounts !== null) knownAccounts.current = new Set(accounts.map((a) => a.id));
      setState((s) => {
        const ids = accounts === null ? null : new Set(accounts.map((a) => a.id));
        // Data from earlier of an account removed meanwhile goes.
        let shown = ids === null ? s.snapshots : s.snapshots.filter((x) => ids.has(x.account));
        let load = expectAccounts(s.load, [...snapshots.map((x) => x.account), ...s.load.answered]);
        for (const step of steps) load = applyProgress(load, step);
        // Events that arrived meanwhile are newer than the initial answer and win.
        const newer = new Set(
          shown.filter((x) => s.load.answered.has(x.account)).map((x) => x.account),
        );
        for (const snap of snapshots) {
          if (newer.has(snap.account)) continue;
          ({ snapshots: shown, load } = takeSnapshot(shown, load, snap));
        }
        return {
          ...s,
          loaded: true,
          live: true,
          load,
          // A `counts` event that arrived meanwhile is newer.
          counts: s.counts ?? counts,
          accounts: accounts ?? s.accounts,
          snapshots: shown,
          lastSynced: snapshots.some((x) => x.synced) ? (s.lastSynced ?? Date.now()) : s.lastSynced,
          ...(status === null ? {} : applyInitialStatus(s, status)),
        };
      });
    });
    // Errors of the start reported before this window listened (#1218).
    getStartupErrors().then(
      (errors) => {
        if (!active) return;
        setState((s) => ({ ...s, startupErrors: withStartupErrors(s.startupErrors, errors) }));
      },
      () => {
        // An older core without the command: the event alone.
      },
    );
    // The start-up check may finish before or after this answer; both carry the full list.
    getPermissions().then(
      (permissions) => {
        if (active) setState((s) => ({ ...s, permissions }));
      },
      () => {
        // Without the list no row shows a gap; the next check event fills it in.
      },
    );
    const unsubscribe = [
      subscribe("permissions-changed", (permissions) => {
        setState((s) => ({ ...s, permissions }));
      }),
      subscribe("snapshot", (event) => {
        window.clearTimeout(timer.current);
        if (!knownAccounts.current.has(event.account)) refreshAccounts();
        setState((s) => {
          // Before the core's first answer nothing is expected yet: one account must not look
          // like all of them.
          const load = s.load.expected === null ? s.load : expectAccounts(s.load, [event.account]);
          const taken = takeSnapshot(s.snapshots, load, event);
          return {
            ...s,
            snapshots: taken.snapshots,
            load: taken.load,
            syncing: false,
            lastSynced: Date.now(),
          };
        });
      }),
      subscribe("repo-progress", (event) => {
        setState((s) => ({
          ...s,
          load: applyProgress(s.load, event),
          snapshots:
            event.row === null ? s.snapshots : withRow(s.snapshots, event.account, event.row),
        }));
      }),
      subscribe("counts", (counts) => {
        setState((s) => ({ ...s, counts }));
      }),
      // Repos created on the forge or gone from it: the header names them for a while.
      subscribe("repo-list", (event) => {
        if (event.added.length === 0 && event.removed.length === 0) return;
        window.clearTimeout(newsTimer.current);
        setState((s) => ({ ...s, repoNews: withListing(s.repoNews, event) }));
        newsTimer.current = window.setTimeout(() => {
          setState((s) => ({ ...s, repoNews: null }));
        }, REPO_NEWS_MS);
      }),
      subscribe("sync-requested", markSyncing),
      subscribe("sync-started", (event) => {
        setState((s) => ({ ...s, ...applyStatusEvent(s, event) }));
      }),
      subscribe("sync-finished", (event) => {
        if (!event.overall.running) window.clearTimeout(timer.current);
        setState((s) => ({
          ...s,
          ...applyStatusEvent(s, event),
          syncing: event.overall.running && s.syncing,
        }));
      }),
      subscribe("startup-error", (err) => {
        setState((s) => ({ ...s, startupErrors: withStartupErrors(s.startupErrors, [err]) }));
      }),
    ];
    return () => {
      active = false;
      window.clearTimeout(timer.current);
      window.clearTimeout(newsTimer.current);
      for (const off of unsubscribe) off();
    };
  }, [markSyncing, refreshAccounts]);

  // The repo lists follow the forge when the window opens, reloads or gains focus; the
  // core asks only for accounts not listed within the last minute, and every poll lists anyway.
  useEffect(() => {
    const refresh = () => {
      if (document.visibilityState === "hidden") return;
      refreshRepoLists(false).catch(() => {
        // The next poll lists the repos again; an account that failed keeps its list.
      });
    };
    refresh();
    window.addEventListener("focus", refresh);
    document.addEventListener("visibilitychange", refresh);
    return () => {
      window.removeEventListener("focus", refresh);
      document.removeEventListener("visibilitychange", refresh);
    };
  }, []);

  const requestSync = useCallback(() => {
    markSyncing();
    syncNow().catch(() => {
      setState((s) => ({ ...s, syncing: false }));
    });
  }, [markSyncing]);

  const forgetShortcutErrors = useCallback(() => {
    setState((s) => {
      const startupErrors = withoutShortcutErrors(s.startupErrors);
      return startupErrors === s.startupErrors ? s : { ...s, startupErrors };
    });
  }, []);

  const value = useMemo<Sync>(() => {
    const { overall, statuses } = state;
    const progress = loadProgress(state.load, state.earlier, state.snapshots);
    return {
      ...state,
      progress,
      // Until every account answered, the sum of those that did would be too low (#940): the
      // counts from earlier stand in, or none ("unknown", never 0).
      counts: progress.complete ? state.counts : (state.earlier?.counts ?? null),
      running: state.syncing || (overall?.running ?? false),
      lastSuccessAt: overall === null ? state.lastSynced : overall.lastSuccessAt,
      neverSynced: overall === null ? null : overall.neverSynced,
      statusOf: (account) => statuses.find((x) => x.account === account),
      requestSync,
      refreshAccounts,
      forgetShortcutErrors,
    };
  }, [state, requestSync, refreshAccounts, forgetShortcutErrors]);
  return <SyncContext value={value}>{children}</SyncContext>;
}

export function useSync(): Sync {
  const sync = use(SyncContext);
  if (sync === null) throw new Error("useSync outside SyncProvider");
  return sync;
}

/** The releases of the view from earlier (#1694); `null` without them or outside the provider. */
export function useEarlierReleases(): EarlierReleases | null {
  return use(SyncContext)?.earlier?.releases ?? null;
}

/** The start's load progress (#1421); `null` outside the provider (tests, onboarding). */
export function useLoadProgress(): Sync["progress"] | null {
  return use(SyncContext)?.progress ?? null;
}

/** Kinds of the start-up errors (#1218); empty outside the provider (tests, onboarding). */
export function useStartupErrorKinds(): readonly string[] {
  return use(SyncContext)?.startupErrors.map((e) => e.kind) ?? NO_KINDS;
}
const NO_KINDS: readonly string[] = [];

/** Drops the shortcut's start-up errors (#1380); does nothing outside the provider. */
export function useForgetShortcutErrors(): () => void {
  return use(SyncContext)?.forgetShortcutErrors ?? noop;
}
function noop() {
  // Outside the provider there is no error bar to update.
}

/** Current time, refreshed every `intervalMs` so relative ages stay correct. */
export function useNow(intervalMs = 30_000): number {
  const [now, setNow] = useState(() => Date.now());
  useEffect(() => {
    const id = window.setInterval(() => {
      setNow(Date.now());
    }, intervalMs);
    return () => {
      window.clearInterval(id);
    };
  }, [intervalMs]);
  return now;
}
