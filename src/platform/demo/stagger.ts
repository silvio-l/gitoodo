// A slow start in the browser demo (#940): with `?stagger` (or `?stagger=<ms>`, the base step,
// default 400) the demo answers like a core whose forges take their time. Every account starts
// unsynced, lists its repos, reports them one by one at its own pace and ends with its full
// snapshot, as `fetch_account` does. Without the option the demo answers at once. With
// `&trouble` one repo answers slowly and another fails, for the start panel's notes.

import type { RepoCounts, SnapshotEvent, SyncStatus } from "../../core/types";

const DEFAULT_STEP_MS = 400;
/** Pace of the accounts relative to the base step: a fast forge and slower ones. */
const PACE = [1, 1.7, 2.6, 3.8] as const;

/** A repo that takes this much longer with `&trouble`: past the panel's "slow" mark. */
const SLOW_EXTRA_MS = 7_000;

/** `&trouble`: one repo is slow, another fails (#940). */
export function staggerTrouble(search: string): boolean {
  return new URLSearchParams(search).has("trouble");
}

/** The base step in ms, or `null` when the demo answers at once. */
export function staggerStep(search: string): number | null {
  const params = new URLSearchParams(search);
  if (!params.has("stagger")) return null;
  const asked = Number(params.get("stagger"));
  return Number.isFinite(asked) && asked > 0 ? asked : DEFAULT_STEP_MS;
}

export interface StaggerHooks {
  readonly emit: (event: string, payload: unknown) => void;
  /** The account's full snapshot, as the immediate demo shows it. */
  readonly snapshot: (account: string) => SnapshotEvent | undefined;
  readonly counts: () => unknown;
}

export interface Stagger {
  /** Starts the simulated first poll once; later calls do nothing. */
  readonly start: () => void;
  /** The account finished its first poll. */
  readonly done: (account: string) => boolean;
  /** The core's status of `account` ("all" for the overall one). */
  readonly status: (account: string) => SyncStatus;
  /** What `get_snapshots` answers for an account before its poll finished. */
  readonly pending: (account: string, autopilot: readonly string[] | null) => SnapshotEvent;
  /** Resolves after the step: the orchestrator answers a little later than the core. */
  readonly later: <T>(value: T) => Promise<T>;
}

export function createStagger(
  step: number,
  accounts: readonly string[],
  hooks: StaggerHooks,
  trouble = false,
): Stagger {
  const finished = new Map<string, number>();
  let started = false;
  const status = (account: string): SyncStatus => {
    const ids = account === "all" ? accounts : [account];
    const done = ids.filter((id) => finished.has(id));
    const all = done.length === ids.length;
    return {
      account,
      running: !all,
      neverSynced: done.length === 0,
      lastSuccessAt: all ? Math.max(...done.map((id) => finished.get(id) ?? 0)) : null,
      lastError: null,
    };
  };

  const poll = (account: string, pace: number, index: number) => {
    const snap = hooks.snapshot(account);
    const repos = [
      ...new Set([...(snap?.repos ?? []), ...(snap?.dashboard.map((d) => d.full_name) ?? [])]),
    ];
    const at = (ms: number, run: () => void) => window.setTimeout(run, Math.round(ms));
    const listedAt = step * pace;
    at(listedAt, () => {
      hooks.emit("repo-progress", { account, listed: repos, repo: null, row: null });
    });
    const each = (step * pace) / 3;
    // With trouble: the second account's second repo is slow, the third account's first fails.
    const slow = trouble && index === 1 ? 1 : -1;
    const fails = trouble && index === 2 ? 0 : -1;
    let t = listedAt;
    repos.forEach((repo, i) => {
      const row: RepoCounts | null = snap?.dashboard.find((d) => d.full_name === repo) ?? null;
      at(t, () => {
        hooks.emit("repo-progress", {
          account,
          listed: null,
          reading: repo,
          pass: "issues",
          repo: null,
          row: null,
        });
      });
      t += each + (i === slow ? SLOW_EXTRA_MS : 0);
      at(t, () => {
        hooks.emit("repo-progress", {
          account,
          listed: null,
          repo,
          row: i === fails ? null : row,
          failed: i === fails,
        });
      });
    });
    at(t + each, () => {
      finished.set(account, Date.now());
      if (snap !== undefined) hooks.emit("snapshot", snap);
      hooks.emit("counts", hooks.counts());
      hooks.emit("sync-finished", { account: status(account), overall: status("all") });
    });
  };

  return {
    start() {
      if (started) return;
      started = true;
      accounts.forEach((account, i) => {
        poll(account, PACE[i % PACE.length] ?? 1, i);
      });
    },
    done: (account) => finished.has(account),
    status,
    pending: (account, autopilot) => ({
      account,
      questions: [],
      dashboard: [],
      error: null,
      repos: null,
      synced: false,
      autopilot,
    }),
    later: (value) =>
      new Promise((resolve) => {
        window.setTimeout(() => {
          resolve(value);
        }, step * 2);
      }),
  };
}
