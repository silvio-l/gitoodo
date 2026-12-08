// Pure rules around the core's sync status (#58): merging the initial answer with events, and
// when a list shows its first-sync skeleton.

import type { SyncState, SyncStateEvent, SyncStatus } from "../core/types";

export interface StatusView {
  readonly statuses: readonly SyncStatus[];
  /** Aggregate over all accounts; `null` until `get_sync_state` or an event answered. */
  readonly overall: SyncStatus | null;
}

function upsertStatus(list: readonly SyncStatus[], next: SyncStatus): SyncStatus[] {
  return [...list.filter((s) => s.account !== next.account), next];
}

/** A `sync-started`/`sync-finished` event is newer than anything known and wins. */
export function applyStatusEvent(view: StatusView, event: SyncStateEvent): StatusView {
  return { statuses: upsertStatus(view.statuses, event.account), overall: event.overall };
}

/**
 * The initial `get_sync_state` answer may arrive after events; then it only adds accounts no
 * event reported yet and the event's aggregate stays.
 */
export function applyInitialStatus(view: StatusView, initial: SyncState): StatusView {
  if (view.overall === null) return { statuses: initial.accounts, overall: initial.overall };
  const known = new Set(view.statuses.map((s) => s.account));
  return {
    statuses: [...view.statuses, ...initial.accounts.filter((s) => !known.has(s.account))],
    overall: view.overall,
  };
}

/**
 * The list shows the skeleton instead of "empty" while nothing is known yet, or while accounts
 * exist, no data arrived and the core reports that no sync attempt ended (`neverSynced`).
 * Without a status answer (`neverSynced === null`) a synced snapshot ends the first sync.
 * `complete: false` (an account has not answered since the start, #940) keeps it too: one
 * answered account with nothing open does not make the whole list "empty".
 */
export function showFirstSyncSkeleton(input: {
  readonly loaded: boolean;
  readonly complete?: boolean;
  readonly hasAccounts: boolean;
  readonly hasData: boolean;
  readonly neverSynced: boolean | null;
  readonly anySnapshotSynced: boolean;
}): boolean {
  if (!input.loaded) return true;
  if (!input.hasAccounts || input.hasData) return false;
  if (input.complete === false) return true;
  if (input.neverSynced !== null) return input.neverSynced;
  return !input.anySnapshotSynced;
}
