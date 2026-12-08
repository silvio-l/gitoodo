// The global emergency stop ("Alles anhalten"): one shared copy of the core's control switches for
// every view (header, banner, sidebar, board, settings). The core owns the state (`halted` in the
// orchestration config, shown as `paused`); the tray changes it too, so the copy follows
// `control-changed`.

import { useSyncExternalStore } from "react";
import { controlGet, controlSetPaused, subscribe } from "../core/api";
import type { RepoState } from "../core/api";
import type { ControlState } from "../core/types";

/** Workers over all hosts when the core does not say (`dispatch.max_workers` default). */
export const DEFAULT_MAX_WORKERS = 2;

/** More repos than this switched on in one step ask first (sidebar multi-select, onboarding). */
export const BULK_CONFIRM_ABOVE = 3;

/** Whether all orchestration is stopped. Unknown (`null`) reads as running: nothing to show yet. */
export function isHalted(state: ControlState | null): boolean {
  return state?.paused === true;
}

/** The parallel worker limit; a missing or invalid value is the default 2. */
export function maxWorkersOf(state: ControlState | null): number {
  const max = state?.max_workers;
  return typeof max === "number" && Number.isInteger(max) && max >= 1 ? max : DEFAULT_MAX_WORKERS;
}

/** Whether switching on `count` repos at once asks for a confirmation first. */
export function needsBulkConfirm(count: number): boolean {
  return count > BULK_CONFIRM_ABOVE;
}

/**
 * Whether a repo in `state` shows as "Angehalten" while everything is stopped: the repos the
 * orchestrator works in (active or paused). Observed and switched-off repos do nothing anyway.
 */
export function showsHalted(state: RepoState | null | undefined, halted: boolean): boolean {
  return halted && (state === "active" || state === "paused");
}

let current: ControlState | null = null;
let started = false;
let subscribed = false;
const listeners = new Set<() => void>();

/** Shares a new answer of the core with every view. */
export function publish(next: ControlState): void {
  current = next;
  for (const listener of listeners) listener();
}

function start(): void {
  if (started) return;
  started = true;
  controlGet().then(publish, () => {
    // Unknown stays `null`: the views show no stop state they cannot back up.
    started = false;
  });
  if (subscribed) return;
  subscribed = true;
  subscribe("control-changed", publish);
}

function listen(listener: () => void): () => void {
  start();
  listeners.add(listener);
  return () => {
    listeners.delete(listener);
  };
}

function snapshot(): ControlState | null {
  return current;
}

/** The core's control switches, live; `null` until the first answer. */
export function useControlState(): ControlState | null {
  return useSyncExternalStore(listen, snapshot, snapshot);
}

/** Stops (`true`) or resumes all orchestration; the answer is published to every view. */
export async function setHalted(halted: boolean): Promise<ControlState> {
  const next = await controlSetPaused(halted);
  publish(next);
  return next;
}
