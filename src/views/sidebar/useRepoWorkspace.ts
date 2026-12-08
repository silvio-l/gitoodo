// State shared by the repository sidebar and the overview (#492): the live repo list, the
// user's groups, sort and filters (persisted locally), favourites, hidden repos and the fold
// state (#758, in the settings), the live work status and the filtered tree. The shell calls the
// hook once and hands the result to both components.

import { useCallback, useDeferredValue, useEffect, useMemo, useState } from "react";
import {
  dispatcherWorkers,
  getSettings,
  orchestratorReadModel,
  subscribe,
  type RepoState,
  type RepoWeight,
} from "../../core/api";
import {
  activityOf,
  deriveTree,
  emptyFilters,
  loadGroups,
  reconcile,
  renameRepo,
  repoInfos,
  repoKey,
  saveGroups,
  type GroupsModel,
  type RepoFilters,
  type RepoInfo,
  type RepoTree,
} from "../../core/repoGroups";
import { ownSessionLive, type OwnSessionLive } from "../../core/agentSession";
import type { RepoModel, RepoRef, SnapshotEvent } from "../../core/types";
import { useNow, useSync } from "../../state/sync";
import { useAnswered } from "../../state/answered";
import {
  FILTERS_KEY,
  isOpen,
  loadItem,
  parseFilters,
  saveItem,
  withoutDisabled,
  type FoldState,
} from "./sidebarModel";
import {
  deriveActivity,
  emptyTrack,
  hasOpenWork,
  ownWorking,
  trackWorkers,
  type RepoActivity,
  type WorkerTrack,
} from "./repoActivity";
import { renameInSidebarPrefs, type SidebarPrefs } from "./sidebarPrefs";
import { useSidebarPrefs } from "./useSidebarPrefs";
import {
  storedRepoStates,
  useRepoWorkChanged,
  withStoredRepos,
  withStoredStates,
} from "../../state/repoWork";
import {
  applyWeightUpdates,
  storedRepoWeights,
  useRepoWeightChanged,
} from "../../state/repoWeight";
import {
  usePendingPriorities,
  usePriorityNames,
  withPendingPriorities,
} from "../../state/priority";
import {
  freshnessByKey,
  pendingKeys,
  type Freshness,
  type LoadProgress,
} from "../../state/loading";

/**
 * How long a stuck issue the user picked a way out for stays out of "needs you" while the read
 * model has not caught up (#919). The classifier polls at once; should the issue still be stuck
 * after this, it is back.
 */
const RESOLVED_MS = 5 * 60_000;

/** Read model refreshes after a way out: at once, then once the classifier had time to poll. */
const RESOLVE_REFRESH_MS = [0, 5_000, 20_000] as const;

/** Worker poll while a dispatcher answers, and while none does (#723). */
const WORKERS_POLL_MS = 10_000;
const IDLE_POLL_MS = 60_000;

export interface RepoWorkspace {
  /** Transient return target for the pushed repository list, never persisted. */
  readonly repoReturnFocus: string | null;
  readonly setRepoReturnFocus: (key: string | null) => void;
  /** False until the first snapshots (or the view from earlier) arrived. */
  readonly loaded: boolean;
  /** Per repo key: fresh, from earlier or not known yet (#940). */
  readonly freshness: ReadonlyMap<string, Freshness>;
  /** Where loading stands since the start (#940). */
  readonly progress: LoadProgress;
  /** Epoch ms of the view from earlier that is shown, `null` without one (#940). */
  readonly savedAt: number | null;
  readonly repos: readonly RepoInfo[];
  /** Account id → the label the user gave it in the settings. */
  readonly accountLabels: ReadonlyMap<string, string>;
  readonly model: GroupsModel;
  readonly filters: RepoFilters;
  /** Filtered tree; search is applied deferred so typing never waits for the list. */
  readonly tree: RepoTree;
  /** Repos left by the filters, flat; the overview narrows itself to them. */
  readonly visible: readonly RepoInfo[];
  /** Repos of the forge accounts hidden in Settings → Repos (not in `repos`). */
  readonly hiddenRepos: number;
  /** What is open in the sidebar (#758); see `FoldState`. */
  readonly fold: FoldState;
  /** Favourites, hidden repos and the start mode (#758). */
  readonly prefs: SidebarPrefs;
  /** Live work status per repo key (#723, #740). */
  readonly activity: ReadonlyMap<string, RepoActivity>;
  /** Epoch ms of the last tick of the running times. */
  readonly now: number;
  /** The orchestrator's read model (leases, titles); empty without an orchestrator. */
  readonly readModel: readonly RepoModel[];
  /** Running and just finished workers, for the live status in the tree (#723); none in direct mode. */
  readonly workers: WorkerTrack;
  /**
   * The app runs in orchestrator mode; `null` until the settings are read (#1048). The same
   * `app_mode` the overview's tiles read: in direct mode the tree claims no autopilot and no worker.
   */
  readonly orchestrator: boolean | null;
  /**
   * The repos' switch states are still loading (#1692): the stored states (which win over the
   * read model) did not answer yet, so a switch would act on the state from earlier.
   */
  readonly statesLoading: boolean;
  /** Stored non-normal worker-slot weights by `repoKey` (#2364); absent repos are `normal`. */
  readonly weights: ReadonlyMap<string, RepoWeight>;
  /**
   * The user picked a way out for a stuck issue (`account/owner/name#n`, #919): it leaves the
   * lists and every count at once, and the read model is fetched again until it shows the change.
   */
  readonly markResolved: (key: string) => void;
  readonly update: (change: (m: GroupsModel) => GroupsModel) => void;
  readonly setFilters: (change: (f: RepoFilters) => RepoFilters) => void;
  readonly clearFilters: () => void;
  /** Opens (`true`), folds (`false`) or toggles (omitted) one fold. */
  readonly toggleCollapsed: (id: string, open?: boolean) => void;
  /** Opens or folds several folds at once: "collapse all", Alt-click. */
  readonly setFolds: (ids: readonly string[], open: boolean) => void;
  readonly updatePrefs: (change: (p: SidebarPrefs) => SidebarPrefs) => void;
}

/**
 * Repos known to the snapshots but missing from the orchestrator's read model (it is off, not
 * reachable yet, or the browser demo) still appear, as observed, so no repo is ever hidden.
 */
function withSnapshotRepos(
  model: readonly RepoModel[],
  snapshots: readonly SnapshotEvent[],
  listed: ReadonlyMap<string, readonly string[]>,
): RepoModel[] {
  const seen = new Set(model.map((r) => repoKey(r.account_id, r.full_name)));
  const out = [...model];
  const add = (account: string, names: Iterable<string>) => {
    for (const name of names) {
      const key = repoKey(account, name);
      if (seen.has(key)) continue;
      seen.add(key);
      out.push({ account_id: account, full_name: name, state: "observed", issues: [] });
    }
  };
  for (const snap of snapshots) {
    add(snap.account, new Set([...(snap.repos ?? []), ...snap.dashboard.map((d) => d.full_name)]));
  }
  // Repos a running first poll listed already show, as placeholders until their data comes (#940).
  for (const [account, names] of listed) add(account, names);
  return out;
}

/** Same own sessions in the same states: a quiet poll re-renders nothing. */
const sameOwnLive = (a: readonly OwnSessionLive[], b: readonly OwnSessionLive[]): boolean =>
  a.length === b.length &&
  a.every((x, i) => {
    const y = b[i];
    return x.account === y?.account && x.repo === y.repo && x.state === y.state;
  });

/** The worker track of direct mode: no worker runs (#1048). */
const NO_WORKERS: WorkerTrack = emptyTrack();

export function useRepoWorkspace(): RepoWorkspace {
  const [repoReturnFocus, setRepoReturnFocus] = useState<string | null>(null);
  const { loaded, snapshots, accounts, lastSynced, earlier, load, progress } = useSync();
  // `null` until the orchestrator answered; meanwhile its repos from earlier stand in (#940).
  const [liveModel, setReadModel] = useState<readonly RepoModel[] | null>(null);
  const readModel = useMemo(
    () => liveModel ?? earlier?.readModel ?? [],
    [liveModel, earlier?.readModel],
  );
  const [disabled, setDisabled] = useState<readonly RepoRef[]>([]);
  const [orchestrator, setOrchestrator] = useState<boolean | null>(null);

  // Repos switched off (onboarding or settings) stay out of the sidebar; a settings change is
  // followed by a sync, so reloading with each sync keeps the list current.
  useEffect(() => {
    let live = true;
    getSettings().then(
      (s) => {
        if (!live) return;
        setDisabled(s.disabled_repos);
        // The mode decides what the tree may claim (#1048); a switch in the settings is followed
        // by a sync, so it shows at once.
        setOrchestrator(s.app_mode === "orchestrator");
      },
      () => {
        // Without settings nothing is known to be switched off.
      },
    );
    return () => {
      live = false;
    };
  }, [lastSynced]);

  // Running workers for the live status in the tree (#723), polled quietly: often while a
  // dispatcher answers, rarely while none does, never again where it cannot run at all. The
  // track only changes when a worker starts or ends, so a quiet poll re-renders nothing.
  const [workers, setWorkers] = useState<WorkerTrack>(emptyTrack);
  useEffect(() => {
    let live = true;
    let timer: ReturnType<typeof setTimeout> | undefined;
    const poll = () => {
      dispatcherWorkers().then(
        (reply) => {
          if (!live) return;
          setWorkers((prev) => trackWorkers(prev, reply, Date.now()));
          if (reply.state === "unsupported") return;
          timer = setTimeout(poll, reply.state === "running" ? WORKERS_POLL_MS : IDLE_POLL_MS);
        },
        () => {
          if (live) timer = setTimeout(poll, IDLE_POLL_MS);
        },
      );
    };
    poll();
    return () => {
      live = false;
      clearTimeout(timer);
    };
  }, []);

  // What the user's own sessions do (their agents' terminals, read by their hosts in the core),
  // polled as quietly as the workers: the ring turns while one works on its turn. Where the app
  // hosts no own sessions the list stays empty; an error asks again rarely.
  const [ownLive, setOwnLive] = useState<readonly OwnSessionLive[]>([]);
  useEffect(() => {
    let live = true;
    let timer: ReturnType<typeof setTimeout> | undefined;
    const poll = () => {
      ownSessionLive().then(
        (list) => {
          if (!live) return;
          setOwnLive((prev) => (sameOwnLive(prev, list) ? prev : list));
          timer = setTimeout(poll, WORKERS_POLL_MS);
        },
        () => {
          if (live) timer = setTimeout(poll, IDLE_POLL_MS);
        },
      );
    };
    poll();
    return () => {
      live = false;
      clearTimeout(timer);
    };
  }, []);
  const own = useMemo(() => ownWorking(ownLive), [ownLive]);

  // A repo paused or switched on anywhere (sidebar, board, settings) shows its new state at once.
  const [switched, setSwitched] = useState(0);
  useRepoWorkChanged(() => {
    setSwitched((n) => n + 1);
  });
  // Stuck issues the user just resolved, with the time (#919).
  const [resolved, setResolved] = useState<ReadonlyMap<string, number>>(() => new Map());
  const markResolved = useCallback((key: string) => {
    const at = Date.now();
    setResolved((prev) => new Map([...prev, [key, at]]));
    for (const delay of RESOLVE_REFRESH_MS) {
      setTimeout(() => {
        setSwitched((n) => n + 1);
      }, delay);
    }
  }, []);
  useEffect(() => {
    let live = true;
    orchestratorReadModel().then(
      (m) => {
        if (live) setReadModel(m.repos);
      },
      () => {
        // Without the orchestrator the snapshot repos stand in (see withSnapshotRepos).
        if (live) setReadModel((m) => m ?? []);
      },
    );
    return () => {
      live = false;
    };
  }, [lastSynced, switched]);
  // The stored states win over the read model, which learns a switch only at its next poll:
  // a repo switched on shows as active at once and after a restart (#337).
  const accountList = accounts.map((a) => a.id).join("\n");
  const [storedStates, setStoredStates] = useState<ReadonlyMap<string, RepoState>>(() => new Map());
  // Whether the stored states answered once (or could not be read): until then the switch waits.
  const [statesRead, setStatesRead] = useState(false);
  useEffect(() => {
    let live = true;
    storedRepoStates(accountList === "" ? [] : accountList.split("\n")).then(
      (states) => {
        if (!live) return;
        setStoredStates(states);
        setStatesRead(true);
      },
      () => {
        // Without stored states the read model's stand.
        if (live) setStatesRead(true);
      },
    );
    return () => {
      live = false;
    };
  }, [accountList, lastSynced, switched]);
  // Stored non-normal repository weights (#2364): read once per account and kept in sync live.
  const [storedWeights, setStoredWeights] = useState<ReadonlyMap<string, RepoWeight>>(
    () => new Map(),
  );
  const [weightTick, setWeightTick] = useState(0);
  useRepoWeightChanged((updates) => {
    if (updates !== undefined) setStoredWeights((prev) => applyWeightUpdates(prev, updates));
    setWeightTick((n) => n + 1);
  });
  useEffect(() => {
    let live = true;
    storedRepoWeights(accountList === "" ? [] : accountList.split("\n")).then(
      (weights) => {
        if (live) setStoredWeights(weights);
      },
      () => undefined,
    );
    return () => {
      live = false;
    };
  }, [accountList, lastSynced, weightTick]);

  // Priority steps show at once, before the classifier read the repo again.
  const steps = usePendingPriorities();
  const priorityNames = usePriorityNames();
  const now = useNow(30_000);
  const switchedModel = useMemo(
    () =>
      withPendingPriorities(withStoredStates(readModel, storedStates), steps, priorityNames, now),
    [readModel, storedStates, steps, priorityNames, now],
  );

  const repos = useMemo(() => {
    const activity = new Map<string, number>();
    for (const snap of snapshots) {
      for (const row of snap.dashboard) {
        const at = activityOf(row);
        if (at !== null) activity.set(repoKey(snap.account, row.full_name), at);
      }
    }
    return repoInfos(
      accounts,
      withoutDisabled(
        withStoredStates(
          withStoredRepos(
            withSnapshotRepos(switchedModel, snapshots, load.listed),
            storedStates,
            accounts.map((a) => a.id),
          ),
          storedStates,
        ),
        disabled,
      ),
      activity,
    );
  }, [accounts, switchedModel, storedStates, snapshots, disabled, load.listed]);

  const accountLabels = useMemo(
    () => new Map(accounts.map((a) => [a.id, a.label || a.id])),
    [accounts],
  );

  // Stored groups as saved; `model` drops repos that vanished (an empty list means "not loaded"
  // and keeps them), so a change always starts from the reconciled state.
  const [stored, setModel] = useState<GroupsModel>(() => loadGroups());
  const accountIds = useMemo(() => new Set(accounts.map((a) => a.id)), [accounts]);
  const model = useMemo(() => reconcile(stored, repos, accountIds), [stored, repos, accountIds]);
  const [filters, setFiltersState] = useState<RepoFilters>(() =>
    parseFilters(loadItem(FILTERS_KEY)),
  );

  useEffect(() => {
    saveGroups(model);
  }, [model]);
  useEffect(() => {
    saveItem(FILTERS_KEY, JSON.stringify(filters));
  }, [filters]);

  // Typing stays responsive with many repos (#494): the tree depends only on the deferred
  // filters, so a keystroke does not rebuild and re-render the list before React has time.
  const deferredFilters = useDeferredValue(filters);
  // Answered through the app: no longer waiting, as on "Asked of me" (#919).
  const { isAnswered } = useAnswered();
  const isResolved = useCallback(
    (key: string) => {
      const at = resolved.get(key);
      return at !== undefined && now - at < RESOLVED_MS;
    },
    [resolved, now],
  );
  const activity = useMemo(
    () =>
      deriveActivity({
        snapshots,
        readModel,
        track: workers,
        now,
        isAnswered,
        isResolved,
        orchestrator: orchestrator !== false,
        own,
      }),
    [snapshots, readModel, workers, now, isAnswered, isResolved, orchestrator, own],
  );
  // Per repo: fresh, shown from earlier, or not known yet (#940). A repo not known yet may have
  // work: "only with work" keeps it, as a placeholder, instead of hiding it.
  const freshness = useMemo(() => freshnessByKey(load, earlier, repos), [load, earlier, repos]);
  const busy = useMemo(
    () =>
      new Set([
        ...[...activity].filter(([, a]) => hasOpenWork(a)).map(([key]) => key),
        ...pendingKeys(freshness),
      ]),
    [activity, freshness],
  );
  const filtering =
    deferredFilters.search.trim() !== "" ||
    deferredFilters.forges.length > 0 ||
    deferredFilters.accounts.length > 0 ||
    deferredFilters.owners.length > 0 ||
    deferredFilters.states.length > 0 ||
    deferredFilters.favorites ||
    deferredFilters.work;
  const sidebar = useSidebarPrefs(filtering, lastSynced);
  const updateSidebar = sidebar.update;
  // A repository renamed on the forge keeps its folder, place and favourite (#2524).
  useEffect(
    () =>
      subscribe("repo-renamed", ({ account, from, to }) => {
        const before = repoKey(account, from);
        const after = repoKey(account, to);
        setModel((m) => renameRepo(m, before, after));
        updateSidebar((p) => renameInSidebarPrefs(p, before, after));
      }),
    [updateSidebar],
  );
  const favoriteSet = useMemo(() => new Set(sidebar.prefs.favorites), [sidebar.prefs.favorites]);
  const tree = useMemo(
    () => deriveTree(model, repos, deferredFilters, { favorites: favoriteSet, busy }),
    [model, repos, deferredFilters, favoriteSet, busy],
  );
  const visible = useMemo(
    () => [...tree.groups.flatMap((g) => g.repos), ...tree.ungrouped],
    [tree],
  );

  const update = useCallback(
    (change: (m: GroupsModel) => GroupsModel) => {
      setModel((m) => change(reconcile(m, repos, accountIds)));
    },
    [repos, accountIds],
  );
  const setFilters = useCallback((change: (f: RepoFilters) => RepoFilters) => {
    setFiltersState(change);
  }, []);
  const clearFilters = useCallback(() => {
    setFiltersState(emptyFilters());
  }, []);
  const { fold, setFold } = sidebar;
  const toggleCollapsed = useCallback(
    (id: string, open?: boolean) => {
      // Ids of sections, groups and owners are not "repo:…"; those open by themselves in a search.
      const want = open ?? !isOpen(fold, id, !id.startsWith("repo:"));
      setFold([id], want);
    },
    [fold, setFold],
  );

  const hiddenRepos = useMemo(
    () => snapshots.reduce((sum, snap) => sum + (snap.hidden ?? 0), 0),
    [snapshots],
  );

  return {
    repoReturnFocus,
    setRepoReturnFocus,
    loaded,
    freshness,
    progress,
    savedAt: earlier?.savedAt ?? null,
    repos,
    accountLabels,
    model,
    filters,
    tree,
    visible,
    hiddenRepos,
    fold,
    prefs: sidebar.prefs,
    activity,
    now,
    readModel: switchedModel,
    workers: orchestrator === false ? NO_WORKERS : workers,
    orchestrator,
    statesLoading: !statesRead,
    weights: storedWeights,
    markResolved,
    update,
    setFilters,
    clearFilters,
    toggleCollapsed,
    setFolds: setFold,
    updatePrefs: sidebar.update,
  };
}
