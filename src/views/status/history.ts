// How each part of the status page ran over the last day: one mark per clock hour. Two real
// sources, nothing estimated: the states the app itself saw at its status reads (kept here, in
// this device's local storage, for a day), and the background services' activity records, which
// also cover the hours the app was closed. Pure apart from the guarded storage access.

import type { ComponentHistory, HourCounts, ServiceHistory } from "../../core/api";
import type { ComponentId, Health, HealthState } from "./model";

/** Hours a line's history covers, the current one last. */
export const HOURS = 24;
const HOUR_MS = 3_600_000;
/** The status is read once a minute; a faster re-read (a fix, a refresh) adds no sample. */
const SAMPLE_MS = 55_000;
const STORAGE_KEY = "gitoodo.statusHistory";

/** What an hour looked like: ran, waited for you, failed, stood still, or not seen. */
export type Mark = "ok" | "needs" | "error" | "stopped" | "none";

/** A part whose states are kept: the app's parts and the whole ("all", nothing needs you). */
export type LoggedPart = ComponentId | "all";

/** Samples of one hour by kind: ran, needed you, failed, stopped. */
type Tally = readonly [ok: number, needs: number, error: number, stopped: number];

export interface StateLog {
  /** Epoch ms of the last sample. */
  readonly last: number;
  /** Per part, per epoch hour (ms / 3 600 000) its samples. */
  readonly parts: Readonly<Partial<Record<LoggedPart, Readonly<Record<string, Tally>>>>>;
}

export const EMPTY_LOG: StateLog = { last: 0, parts: {} };

function hourOf(ms: number): number {
  return Math.floor(ms / HOUR_MS);
}

function slot(state: HealthState): 0 | 1 | 2 | 3 {
  switch (state) {
    case "needs_you":
      return 1;
    case "error":
      return 2;
    case "stopped":
      return 3;
    // Waiting for work and a step switched off are a choice, not a fault.
    case "running":
    case "idle":
    case "off":
      return 0;
  }
}

/**
 * The log with one more sample of every part at `now`; hours older than a day go. A sample
 * within a minute of the last one is dropped, so a burst of reads counts once.
 */
export function recordHealth(log: StateLog, health: Health, now: number): StateLog {
  if (now - log.last < SAMPLE_MS && now >= log.last) return log;
  const current = hourOf(now);
  const states: [LoggedPart, HealthState][] = health.components.map((c) => [c.id, c.state]);
  // The whole: failed when a part failed, waiting for you when one only waits for you.
  const failing = health.components.filter((c) => health.failing.includes(c.id));
  states.push([
    "all",
    failing.some((c) => c.state === "error")
      ? "error"
      : failing.length > 0
        ? "needs_you"
        : "running",
  ]);
  const parts: Partial<Record<LoggedPart, Record<string, Tally>>> = {};
  for (const [id, hours] of Object.entries(log.parts) as [LoggedPart, Record<string, Tally>][]) {
    const kept = Object.entries(hours).filter(([hour]) => Number(hour) > current - HOURS);
    if (kept.length > 0) parts[id] = Object.fromEntries(kept);
  }
  for (const [id, state] of states) {
    const hours = { ...parts[id] };
    const tally: number[] = [...(hours[String(current)] ?? [0, 0, 0, 0])];
    tally[slot(state)] = (tally[slot(state)] ?? 0) + 1;
    hours[String(current)] = tally as unknown as Tally;
    parts[id] = hours;
  }
  return { last: now, parts };
}

function isTally(value: unknown): value is Tally {
  return (
    Array.isArray(value) &&
    value.length === 4 &&
    value.every((n) => typeof n === "number" && Number.isFinite(n) && n >= 0)
  );
}

/** A stored log, or the empty one when absent or not readable. */
export function parseLog(raw: string | null): StateLog {
  if (raw === null) return EMPTY_LOG;
  try {
    const value: unknown = JSON.parse(raw);
    if (typeof value !== "object" || value === null) return EMPTY_LOG;
    const { last, parts } = value as { last?: unknown; parts?: unknown };
    if (typeof last !== "number" || typeof parts !== "object" || parts === null) return EMPTY_LOG;
    const clean: Record<string, Record<string, Tally>> = {};
    for (const [id, hours] of Object.entries(parts as Record<string, unknown>)) {
      if (typeof hours !== "object" || hours === null) continue;
      clean[id] = Object.fromEntries(
        Object.entries(hours as Record<string, unknown>).filter((entry): entry is [string, Tally] =>
          isTally(entry[1]),
        ),
      );
    }
    return { last, parts: clean };
  } catch {
    return EMPTY_LOG;
  }
}

export function loadLog(): StateLog {
  try {
    return parseLog(window.localStorage.getItem(STORAGE_KEY));
  } catch {
    return EMPTY_LOG;
  }
}

export function saveLog(log: StateLog): void {
  try {
    window.localStorage.setItem(STORAGE_KEY, JSON.stringify(log));
  } catch {
    // Storage blocked: the history then holds only what the services recorded.
  }
}

/** The worst of an hour's samples: a failure outweighs a wait for you, that a stop. */
function markOf(tally: Tally | undefined): Mark {
  if (tally === undefined) return "none";
  const [ok, needs, error, stopped] = tally;
  if (error > 0) return "error";
  if (needs > 0) return "needs";
  if (stopped > 0) return "stopped";
  return ok > 0 ? "ok" : "none";
}

/** Which service records speak for a line, and what in them counts as working or failing. */
interface ServiceView {
  readonly from: "classifier" | "dispatcher";
  readonly ran: (h: HourCounts) => boolean;
  readonly failed: (h: HourCounts) => boolean;
}

const SERVICE_VIEW: Partial<Record<LoggedPart, ServiceView>> = {
  // The services' line is the classifier's: its polls are its work, its errors its faults.
  classifier: {
    from: "classifier",
    ran: (h) => h.polls + h.restarts > 0,
    failed: (h) => h.errors > 0,
  },
  dispatcher: {
    from: "dispatcher",
    ran: (h) => h.starts + h.delivered + h.refused + h.restarts > 0,
    failed: (h) => h.errors > 0,
  },
  workers: { from: "dispatcher", ran: (h) => h.starts > 0, failed: () => false },
};

/** The service hour at `hour` (epoch hour), if the history holds it. */
function serviceHour(
  history: ServiceHistory | null,
  from: "classifier" | "dispatcher",
  hour: number,
): HourCounts | undefined {
  if (history === null) return undefined;
  return history[from].hours[hour - history.first_hour];
}

/**
 * One mark per hour of the last day, oldest first: what the app saw, and for the services'
 * parts what their records say; a recorded failure marks the hour, recorded work fills an hour
 * the app did not see.
 */
export function partMarks(
  log: StateLog,
  history: ServiceHistory | null,
  part: LoggedPart,
  now: number,
): Mark[] {
  const current = hourOf(now);
  const view = SERVICE_VIEW[part];
  const marks: Mark[] = [];
  for (let hour = current - HOURS + 1; hour <= current; hour++) {
    let mark = markOf(log.parts[part]?.[String(hour)]);
    const counts = view === undefined ? undefined : serviceHour(history, view.from, hour);
    if (view !== undefined && counts !== undefined) {
      if (view.failed(counts) && mark !== "needs") mark = "error";
      else if (mark === "none" && view.ran(counts)) mark = "ok";
    }
    marks.push(mark);
  }
  return marks;
}

/** Hours seen and hours without a fault among them. */
export function markShare(marks: readonly Mark[]): { readonly seen: number; readonly ok: number } {
  const seen = marks.filter((m) => m !== "none").length;
  return { seen, ok: marks.filter((m) => m === "ok").length };
}

/**
 * The trouble-free share of the last day for the whole: every hour any source saw (the services'
 * records or a state this device recorded) for the shown parts and the whole, and among them the
 * hours in which nothing failed or stood still. Waiting for you is not a fault and counts as fine.
 */
export function systemShare(
  log: StateLog,
  history: ServiceHistory | null,
  parts: readonly LoggedPart[],
  now: number,
): { readonly seen: number; readonly ok: number } {
  const byPart = [...new Set<LoggedPart>([...parts, "all"])].map((part) =>
    partMarks(log, history, part, now),
  );
  let seen = 0;
  let ok = 0;
  for (let hour = 0; hour < HOURS; hour++) {
    const marks = byPart.map((m) => m[hour]);
    if (marks.every((m) => m === "none")) continue;
    seen++;
    if (!marks.some((m) => m === "error" || m === "stopped")) ok++;
  }
  return { seen, ok };
}

/** What the services did over the last day, for the line facts and the figures at the top. */
export interface DayTotals {
  readonly polls: number;
  readonly starts: number;
  readonly delivered: number;
  readonly refused: number;
  readonly errors: number;
  readonly restarts: number;
}

function sum(component: ComponentHistory): DayTotals {
  const total = { polls: 0, starts: 0, delivered: 0, refused: 0, errors: 0, restarts: 0 };
  for (const h of component.hours) {
    total.polls += h.polls;
    total.starts += h.starts;
    total.delivered += h.delivered;
    total.refused += h.refused;
    total.errors += h.errors;
    total.restarts += h.restarts;
  }
  return total;
}

export function dayTotals(history: ServiceHistory): {
  readonly classifier: DayTotals;
  readonly dispatcher: DayTotals;
} {
  return { classifier: sum(history.classifier), dispatcher: sum(history.dispatcher) };
}

/** Whether a service wrote anything at all: without records it has no history to show. */
export function hasRecords(history: ServiceHistory | null): boolean {
  return (
    history !== null && (history.classifier.since !== null || history.dispatcher.since !== null)
  );
}
