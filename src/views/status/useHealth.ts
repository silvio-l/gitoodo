import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import {
  controlGet,
  desktopAccessOverview,
  dispatcherStatus,
  dispatcherWorkers,
  hygieneStatus,
  serviceActivity,
  triageStatus,
  setupStatus,
  type MachineAccess,
  type ServiceActivity,
  type ServiceName,
  type SetupStatus,
} from "../../core/api";
import { accountCauses, isRetriedCause } from "../../core/errors";
import type {
  DispatcherStatus,
  DispatcherWorkers,
  HygieneStatus,
  StepStatus,
} from "../../core/types";
import { useSync, type Sync } from "../../state/sync";
import { useRetryGrace } from "../../state/useRetryGrace";
import { loadLog, recordHealth, saveLog } from "./history";
import { activityStamp, health, type AccountSyncError, type Health, type StepId } from "./model";

/** The setup checks start processes and read the keychain state, so they run once a minute. */
const POLL_MS = 60_000;
/**
 * The services' activity records are only read from disk, so they are checked often (#596);
 * a new record reads the setup checks again at once.
 */
const ACTIVITY_MS = 5_000;

const NO_ACTIVITY: ServiceActivity = { classifier: [], dispatcher: [] };

interface Sources {
  readonly setup: SetupStatus | null;
  /** Epoch ms when `setup` was read. */
  readonly setupAt: number | null;
  /** Epoch ms when this read started; an older read never replaces a newer one. */
  readonly readAt: number;
  readonly activity: ServiceActivity;
  readonly workers: DispatcherWorkers | null;
  /** Queue, usage limit and host waits of the dispatcher (#735). */
  readonly dispatcher: DispatcherStatus | null;
  /** The orchestrator switch is off. */
  readonly paused: boolean | null;
  /** The dispatcher's last cleanup round (#771). */
  readonly hygiene: HygieneStatus | null;
  /** Machines whose workers miss a desktop permission (#1451). */
  readonly desktopAccess: readonly MachineAccess[] | null;
  /** The background steps' lines (triage, …); a step that did not answer has none. */
  readonly steps: Partial<Record<StepId, StepStatus | null>>;
  /** Every source failed on the last read. */
  readonly failed: boolean;
  readonly loaded: boolean;
}

const EMPTY: Sources = {
  setup: null,
  setupAt: null,
  readAt: 0,
  activity: NO_ACTIVITY,
  workers: null,
  dispatcher: null,
  paused: null,
  hygiene: null,
  desktopAccess: null,
  steps: {},
  failed: false,
  loaded: false,
};

/** Reads the setup checks, the services' activity and the worker list once; never rejects. */
export async function readSources(): Promise<Sources> {
  const startedAt = Date.now();
  const [setup, activity, workers, status, control, hygiene, triage, access] =
    await Promise.allSettled([
      setupStatus(),
      serviceActivity(),
      dispatcherWorkers(),
      dispatcherStatus(),
      controlGet(),
      hygieneStatus(),
      triageStatus(),
      desktopAccessOverview(),
    ]);
  const value = <T>(result: PromiseSettledResult<T>): T | null =>
    result.status === "fulfilled" ? result.value : null;
  return {
    setup: value(setup),
    setupAt: setup.status === "fulfilled" ? startedAt : null,
    readAt: startedAt,
    activity: value(activity) ?? NO_ACTIVITY,
    workers: value(workers),
    dispatcher: value(status)?.status ?? null,
    paused: value(control)?.paused ?? null,
    hygiene: value(hygiene),
    desktopAccess: value(access),
    steps: { triage: value(triage), resolver: value(status)?.status?.resolver ?? null },
    failed: [setup, activity, workers].every((r) => r.status === "rejected"),
    loaded: true,
  };
}

type SyncSources = Pick<Sync, "accounts" | "snapshots" | "statuses">;

/**
 * Each account's current sync error, classified; same sources as the shell's error bars: the
 * snapshot wins over the persisted status. Also read by the chat's `/doctor`.
 */
export function syncErrors(
  accounts: SyncSources["accounts"],
  snapshots: SyncSources["snapshots"],
  statuses: SyncSources["statuses"],
): AccountSyncError[] {
  const causes = accountCauses(statuses, snapshots);
  const statusByAccount = new Map(statuses.map((s) => [s.account, s]));
  const list: AccountSyncError[] = [];
  for (const account of accounts) {
    const cause = causes.get(account.id);
    if (cause === undefined) continue;
    const status = statusByAccount.get(account.id);
    const streak =
      status?.failures !== undefined
        ? { failures: status.failures, since: status.failedSince ?? null }
        : undefined;
    list.push(
      streak === undefined
        ? { account: account.id, cause }
        : { account: account.id, cause, streak },
    );
  }
  return list;
}

/**
 * Health of the app's parts (#519), read in the shell so the header hint shows while the
 * overview is closed. `refresh` reads again at once, for example after a fix action.
 */
export function useHealth(): {
  readonly health: Health;
  /** The raw worker list the status window shows; `null` until it answered. */
  readonly workers: DispatcherWorkers | null;
  /** The dispatcher's counters, for the status page's figures; `null` while unknown. */
  readonly dispatcher: DispatcherStatus | null;
  readonly hygiene: HygieneStatus | null;
  readonly loaded: boolean;
  readonly failed: boolean;
  /** Epoch ms when the shown read started; `null` before the first one finished (#1360). */
  readonly readAt: number | null;
  readonly refresh: () => void;
} {
  const { accounts, snapshots, statuses, lastSuccessAt, running } = useSync();
  const [sources, setSources] = useState<Sources>(EMPTY);
  const [tick, setTick] = useState(0);
  const mounted = useRef(true);

  useEffect(() => {
    mounted.current = true;
    return () => {
      mounted.current = false;
    };
  }, []);

  useEffect(() => {
    // A read is not dropped when the next one starts: the setup checks can take longer than the
    // interval (a classifier busy with its first poll), and dropping every slow read kept an old
    // error on screen (#337). Only a newer finished read wins.
    void readSources().then((next) => {
      if (!mounted.current) return;
      setSources((current) => (current.readAt > next.readAt ? current : next));
    });
    const id = window.setInterval(() => {
      setTick((n) => n + 1);
    }, POLL_MS);
    return () => {
      window.clearInterval(id);
    };
  }, [tick]);

  // Between the full reads only the activity records: a new one shows a service state change
  // within seconds and triggers the full read (#596). Paused while the window is hidden.
  const stamp = activityStamp(sources.activity);
  useEffect(() => {
    if (!sources.loaded) return;
    let active = true;
    const id = window.setInterval(() => {
      if (document.visibilityState === "hidden") return;
      void serviceActivity().then(
        (activity) => {
          if (!active || activityStamp(activity) === stamp) return;
          setSources((current) => ({ ...current, activity }));
          setTick((n) => n + 1);
        },
        () => undefined,
      );
    }, ACTIVITY_MS);
    return () => {
      active = false;
      window.clearInterval(id);
    };
  }, [stamp, sources.loaded]);

  const refresh = useCallback(() => {
    setTick((n) => n + 1);
  }, []);

  const rawErrors = useMemo(
    () => syncErrors(accounts, snapshots, statuses),
    [accounts, snapshots, statuses],
  );
  // While the app is still starting, installed background services (LaunchAgents / services) and
  // the first sync may still be coming up: hold back transient startup errors for the retry grace
  // and re-check services every few seconds so they clear as soon as they answer (#1692).
  const retriedSyncKeys = useMemo(
    () => rawErrors.filter((e) => isRetriedCause(e.cause)).map((e) => e.account),
    [rawErrors],
  );
  const retryingSync = useRetryGrace(retriedSyncKeys);
  const errors = useMemo(
    () => rawErrors.filter((e) => !retryingSync.has(e.account)),
    [rawErrors, retryingSync],
  );

  const downServices = useMemo<readonly ServiceName[]>(() => {
    const setup = sources.setup;
    if (setup === null || setup.login_items_approval === true) return [];
    const down: ServiceName[] = [];
    if (setup.service === "installed" && setup.classifier === null && setup.service_off !== true) {
      down.push("classifier");
    }
    const dispatcherRunning =
      sources.workers?.state === "running" ||
      (sources.workers === null && setup.dispatcher_running);
    if (
      setup.dispatcher_service === "installed" &&
      !dispatcherRunning &&
      setup.dispatcher_service_off !== true &&
      sources.workers !== null
    ) {
      down.push("dispatcher");
    }
    return down;
  }, [sources.setup, sources.workers]);
  const retryingServices = useRetryGrace(downServices, refresh) as ReadonlySet<ServiceName>;

  const result = useMemo(
    () =>
      health({
        setup: sources.setup,
        setupAt: sources.setupAt,
        activity: sources.activity,
        workers: sources.workers,
        dispatcher: sources.dispatcher,
        paused: sources.paused,
        hygiene: sources.hygiene,
        desktopAccess: sources.desktopAccess,
        steps: sources.steps,
        retryingServices,
        sync: { lastSuccessAt, running, errors },
      }),
    [sources, retryingServices, lastSuccessAt, running, errors],
  );

  // Each read's states go into the day's history the status page shows (at most one sample a
  // minute, in this device's storage); only reads that answered count, and never while startup
  // retries are still settling.
  useEffect(() => {
    if (!sources.loaded || sources.failed || retryingServices.size > 0 || retryingSync.size > 0) {
      return;
    }
    const log = loadLog();
    const next = recordHealth(log, result, Date.now());
    if (next !== log) saveLog(next);
  }, [result, sources.loaded, sources.failed, retryingServices.size, retryingSync.size]);

  return {
    health: result,
    workers: sources.workers,
    dispatcher: sources.dispatcher,
    hygiene: sources.hygiene,
    loaded: sources.loaded,
    failed: sources.failed,
    readAt: sources.loaded ? sources.readAt : null,
    refresh,
  };
}
