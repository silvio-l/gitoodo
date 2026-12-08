// What the window still waits for after a start (#940). Pure: the core's answers (snapshots,
// sync status, per-repo progress) go in, the per-repo state and the status bar's numbers come
// out. "Unknown" is never "0" or "empty": a repo without data is pending, an account whose repos
// are not listed yet makes the total unknown, and "Synced" waits until every account answered.

import type { AccountConfig, RepoCounts, RepoProgressEvent, SnapshotEvent } from "../core/types";
import { earlierRepos, type StartView } from "./startView";

export interface LoadState {
  /** Accounts the core polls, from its first answer; `null` before (nothing known yet). */
  readonly expected: ReadonlySet<string> | null;
  /** Accounts that answered at least once since the start (success or error). */
  readonly answered: ReadonlySet<string>;
  /** Repos of an account as its running poll listed them. */
  readonly listed: ReadonlyMap<string, readonly string[]>;
  /** Repos through per account, before the account as a whole answered. */
  readonly done: ReadonlyMap<string, ReadonlySet<string>>;
  /** Accounts whose shown snapshot is still the one from earlier. */
  readonly fromEarlier: ReadonlySet<string>;
  /** The repo each account's running poll reads right now, and since when (epoch ms). */
  readonly reading: ReadonlyMap<string, Reading>;
  /** Repos a poll could not read since the start, as `{ account, repo }`, oldest first. */
  readonly failed: readonly { readonly account: string; readonly repo: string }[];
}

/** One repo a poll is reading (#940): the start panel names it and notices when it is slow. */
interface Reading {
  readonly repo: string;
  readonly pass: "questions" | "issues";
  /** Epoch ms the read started. */
  readonly since: number;
}

export const emptyLoad: LoadState = {
  expected: null,
  answered: new Set(),
  listed: new Map(),
  done: new Map(),
  fromEarlier: new Set(),
  reading: new Map(),
  failed: [],
};

/** `map` without `account`'s entry; the same map when it has none. */
function without<V>(map: ReadonlyMap<string, V>, account: string): ReadonlyMap<string, V> {
  if (!map.has(account)) return map;
  const next = new Map(map);
  next.delete(account);
  return next;
}

/** The core named the accounts it polls (`get_snapshots`, or a snapshot of a new account). */
export function expectAccounts(load: LoadState, accounts: Iterable<string>): LoadState {
  return { ...load, expected: new Set([...(load.expected ?? []), ...accounts]) };
}

/**
 * An account answered (successfully or not). Its snapshot is fresh from now on, unless `keep`:
 * a failed first poll leaves the data from earlier in place, still marked as such.
 */
function markAnswered(load: LoadState, account: string, keep = false): LoadState {
  const fromEarlier = new Set(load.fromEarlier);
  if (!keep) fromEarlier.delete(account);
  const reading = without(load.reading, account);
  if (
    load.answered.has(account) &&
    fromEarlier.size === load.fromEarlier.size &&
    reading === load.reading
  ) {
    return load;
  }
  return { ...load, answered: new Set([...load.answered, account]), fromEarlier, reading };
}

/** One step of a running poll; `now` (epoch ms) dates a read that starts. */
export function applyProgress(
  load: LoadState,
  event: RepoProgressEvent,
  now: number = Date.now(),
): LoadState {
  if (event.listed !== null) {
    const listed = new Map(load.listed);
    listed.set(event.account, event.listed);
    return { ...load, listed };
  }
  if (event.reading != null) {
    const reading = new Map(load.reading);
    const before = load.reading.get(event.account);
    const pass = event.pass === "questions" ? "questions" : "issues";
    // A second pass over the same repo keeps its start: slow is slow, whichever pass it is.
    const since = before?.repo === event.reading ? before.since : now;
    reading.set(event.account, { repo: event.reading, pass, since });
    return { ...load, reading };
  }
  if (event.repo === null) return load;
  const done = new Map(load.done);
  done.set(event.account, new Set([...(load.done.get(event.account) ?? []), event.repo]));
  const reading =
    load.reading.get(event.account)?.repo === event.repo
      ? without(load.reading, event.account)
      : load.reading;
  const failed =
    event.failed === true
      ? [...load.failed, { account: event.account, repo: event.repo }]
      : load.failed;
  return { ...load, done, reading, failed };
}

/**
 * Takes a snapshot of the core into the shown list. One that has not finished its first poll
 * never replaces data from earlier (it would show the account empty); it only says the account
 * exists. A finished one replaces whatever was shown.
 */
export function takeSnapshot(
  list: readonly SnapshotEvent[],
  load: LoadState,
  event: SnapshotEvent,
): { readonly snapshots: SnapshotEvent[]; readonly load: LoadState } {
  const rest = list.filter((s) => s.account !== event.account);
  const shown = list.find((s) => s.account === event.account);
  if (load.fromEarlier.has(event.account) && shown !== undefined) {
    if (!event.synced) return { snapshots: [...list], load };
    // A failed first poll has nothing to show: the data from earlier stays, with the error.
    const empty = event.questions.length === 0 && event.dashboard.length === 0;
    if (event.error !== null && empty && event.repos === null) {
      return {
        snapshots: [
          ...rest,
          {
            ...shown,
            error: event.error,
            ...(event.cause === undefined ? {} : { cause: event.cause }),
          },
        ],
        load: markAnswered(load, event.account, true),
      };
    }
  }
  // Rows that arrived repo by repo, or from earlier, stay until the account's own snapshot
  // carries rows (its first poll leaves them out: `rows_pending`).
  const next =
    (!event.synced || event.rows_pending === true) &&
    event.dashboard.length === 0 &&
    shown !== undefined
      ? { ...event, dashboard: shown.dashboard }
      : event;
  return {
    snapshots: [...rest, next],
    load: event.synced ? markAnswered(load, event.account) : load,
  };
}

/** A repo's dashboard row that arrived on its own goes into its account's shown snapshot. */
export function withRow(
  list: readonly SnapshotEvent[],
  account: string,
  row: RepoCounts,
): SnapshotEvent[] {
  return list.map((s) =>
    s.account !== account
      ? s
      : {
          ...s,
          dashboard: [...s.dashboard.filter((d) => d.full_name !== row.full_name), row],
        },
  );
}

/** Fresh this session, shown from earlier, or not known yet (placeholder). */
export type Freshness = "fresh" | "earlier" | "pending";

export function repoFreshness(
  load: LoadState,
  earlier: StartView | null,
  account: string,
  repo: string,
): Freshness {
  if (load.answered.has(account)) return load.fromEarlier.has(account) ? "earlier" : "fresh";
  // An account the core does not poll (a pure worker account) has nothing to wait for.
  if (load.expected !== null && !load.expected.has(account)) return "fresh";
  if (load.done.get(account)?.has(repo) === true) return "fresh";
  if (earlierRepos(earlier, account)?.includes(repo) === true) return "earlier";
  return "pending";
}

/** Freshness of every repo key in `keys` (`repoKey(account, fullName)` with its parts). */
export function freshnessByKey(
  load: LoadState,
  earlier: StartView | null,
  repos: readonly { readonly key: string; readonly account: string; readonly fullName: string }[],
): ReadonlyMap<string, Freshness> {
  return new Map(repos.map((r) => [r.key, repoFreshness(load, earlier, r.account, r.fullName)]));
}

export interface LoadProgress {
  /** Every account the core polls answered at least once (an error is an answer too). */
  readonly complete: boolean;
  /** Repos to load; `null` while an account's repos are not known at all. */
  readonly total: number | null;
  /** Of those: answered. */
  readonly loaded: number;
  /** Accounts whose repos are not known yet: the sidebar shows anonymous placeholders. */
  readonly unknownAccounts: number;
  /** Some of what shows is from earlier. */
  readonly fromEarlier: boolean;
}

/** Where loading stands; `snapshots` are the shown ones (fresh repo lists of answered accounts). */
export function loadProgress(
  load: LoadState,
  earlier: StartView | null,
  snapshots: readonly SnapshotEvent[],
): LoadProgress {
  const fromEarlier = load.fromEarlier.size > 0;
  if (load.expected === null) {
    const known = earlier?.accounts.map((a) => earlierRepos(earlier, a.id)) ?? [];
    const total = known.every((r) => r !== null) && known.length > 0 ? known.flat().length : null;
    return {
      complete: false,
      total,
      loaded: 0,
      unknownAccounts: total === null ? 1 : 0,
      fromEarlier,
    };
  }
  let total = 0;
  let loaded = 0;
  let unknownAccounts = 0;
  for (const account of load.expected) {
    const answered = load.answered.has(account);
    const snap = snapshots.find((s) => s.account === account);
    const names = answered
      ? (snap?.repos ?? load.listed.get(account) ?? earlierRepos(earlier, account) ?? [])
      : (load.listed.get(account) ?? earlierRepos(earlier, account));
    if (names === null) {
      unknownAccounts += 1;
      continue;
    }
    total += names.length;
    if (answered) {
      loaded += names.length;
    } else {
      const done = load.done.get(account) ?? new Set<string>();
      loaded += names.filter((n) => done.has(n)).length;
    }
  }
  const complete = [...load.expected].every((a) => load.answered.has(a));
  return {
    complete,
    total: unknownAccounts > 0 ? null : total,
    loaded,
    unknownAccounts,
    fromEarlier,
  };
}

/** Keys of `repos` whose data is not known yet, for "only with work" (#940). */
export function pendingKeys(freshness: ReadonlyMap<string, Freshness>): ReadonlySet<string> {
  return new Set([...freshness].filter(([, f]) => f === "pending").map(([key]) => key));
}

/** The parts of the window's sync state the view from earlier fills in. */
interface ShownState {
  readonly loaded: boolean;
  readonly earlier: StartView | null;
  readonly accounts: readonly AccountConfig[];
  readonly snapshots: readonly SnapshotEvent[];
  readonly load: LoadState;
}

/**
 * Lays the view from earlier (#940) under what the core already told. The core's first answer
 * usually comes before the stored view is read, but before its first poll of an account it
 * holds nothing for it: every account that has not answered yet shows its data from earlier
 * until its own snapshot replaces it. An account that answered keeps its newer data.
 */
export function withEarlier<S extends ShownState>(state: S, earlier: StartView): S {
  // The core answers at once with an unsynced, empty event per account: that one is no data.
  const own = new Set([
    ...state.snapshots.filter((x) => x.synced).map((x) => x.account),
    ...state.load.answered,
  ]);
  // Once the accounts are known, one removed meanwhile does not come back from earlier.
  const known = state.accounts.length > 0 ? new Set(state.accounts.map((a) => a.id)) : null;
  const added = earlier.snapshots.filter(
    (x) => !own.has(x.account) && (known === null || known.has(x.account)),
  );
  const replaced = new Set(added.map((x) => x.account));
  const kept = state.snapshots.filter((x) => !replaced.has(x.account));
  const filled = added.map((x) => {
    const live = state.snapshots.find((y) => y.account === x.account);
    // A repo list the core already has is newer than the one from earlier.
    return live?.repos != null ? { ...x, repos: live.repos, hidden: live.hidden } : { ...x };
  });
  return {
    ...state,
    loaded: true,
    earlier,
    accounts: state.accounts.length > 0 ? state.accounts : earlier.accounts,
    snapshots: [...kept, ...filled],
    load: {
      ...state.load,
      fromEarlier: new Set([...state.load.fromEarlier, ...replaced]),
    },
  };
}

/**
 * The account's issue and pull rows are not read yet in this run (its first poll leaves them
 * out, the next follows at once, `docs/startup.md`): no rows then means "still loading".
 */
export function rowsLoadingFor(snapshot: SnapshotEvent | undefined): boolean {
  return snapshot?.rows_pending === true && snapshot.dashboard.length === 0;
}

/** Some account's rows are still loading ({@link rowsLoadingFor}). */
export function rowsLoading(snapshots: readonly SnapshotEvent[]): boolean {
  return snapshots.some(rowsLoadingFor);
}
