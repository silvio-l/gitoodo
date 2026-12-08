// What the status page shows (#924): one sentence for the whole, then one line per part with its
// name, state, facts and the last day's history, always all of them in a fixed order; a line with
// a problem keeps the one sentence that explains it. Pure, so the rules are tested without the app.

import type { ServiceProcess } from "../../core/api";
import type { DispatcherStatus } from "../../core/types";
import type { DayTotals, LoggedPart } from "./history";
import { isActive, registered } from "../quit/model";
import {
  STEP_IDS,
  type ComponentHealth,
  type Health,
  type HealthState,
  type StepId,
} from "./model";

/** The lines of the page, in this order; the steps after the workers. */
export type RowId = "app_sync" | "dispatcher" | "workers" | StepId | "services" | "keychain";

export interface StatusRow {
  readonly id: RowId;
  readonly state: HealthState;
  /** The service manager restarts a service right now: shown as such, it needs no word. */
  readonly restarting: boolean;
  /**
   * The part behind the line, for its problem or note (the classifier for the services line, as
   * its own internals are no longer shown).
   */
  readonly part: ComponentHealth | null;
  /** Registered services are stopped: say what that means and how to start them. */
  readonly servicesStopped: boolean;
  /** Where a click on the line leads, for a step whose work shows elsewhere in the app. */
  readonly open?: RowTarget;
}

/** What a line can open: the stuck issues below the questions. */
export type RowTarget = "stalled";

/** The steps whose line leads to their work. */
const STEP_TARGETS: Partial<Record<StepId, RowTarget>> = { resolver: "stalled" };

/** The sentence at the top, in the header's words. */
export type Summary =
  | { readonly kind: "ok" }
  | { readonly kind: "halted" }
  | { readonly kind: "needs"; readonly count: number }
  | { readonly kind: "stopped"; readonly rows: readonly RowId[] };

function failing(state: HealthState): boolean {
  return state === "error" || state === "needs_you";
}

/**
 * The background services line: a classifier that fails says why (it has no line of its own);
 * otherwise the process state of the registered services. `null` on a device without services.
 */
function servicesRow(
  classifier: ComponentHealth | null,
  services: readonly ServiceProcess[] | null,
): StatusRow | null {
  const base = { id: "services" as const, part: classifier, restarting: false };
  if (classifier !== null && failing(classifier.state)) {
    return { ...base, state: classifier.state, servicesStopped: false };
  }
  const present = registered(services ?? []);
  if (present.length === 0) {
    // Not known yet, or none here (direct mode, store build): the classifier's own state.
    if (classifier === null || classifier.state === "stopped") return null;
    return { ...base, state: classifier.state, part: null, servicesStopped: false };
  }
  if (present.some((s) => !isActive(s.state))) {
    return { ...base, state: "stopped", part: null, servicesStopped: true };
  }
  return {
    ...base,
    state: "running",
    part: null,
    restarting: present.some((s) => s.state === "restarting"),
    servicesStopped: false,
  };
}

/**
 * The lines to show. `orchestrator === false` (direct mode) drops the orchestrator's lines unless
 * they fail; tokens nobody reads (no services) are no line either.
 */
export function statusRows(
  health: Health,
  services: readonly ServiceProcess[] | null,
  orchestrator: boolean | null,
): StatusRow[] {
  const part = (id: ComponentHealth["id"]) => health.components.find((c) => c.id === id) ?? null;
  const rows: StatusRow[] = [];
  const add = (id: RowId, component: ComponentHealth | null) => {
    if (component === null) return;
    rows.push({
      id,
      state: component.state,
      restarting: false,
      part: component,
      servicesStopped: false,
    });
  };
  const direct = orchestrator === false;
  add("app_sync", part("app_sync"));
  for (const id of ["dispatcher", "workers"] as const) {
    const component = part(id);
    if (component !== null && (!direct || failing(component.state))) add(id, component);
  }
  for (const id of STEP_IDS) {
    const component = part(id);
    if (component === null || (direct && !failing(component.state))) continue;
    add(id, component);
    const target = STEP_TARGETS[id];
    const row = rows.at(-1);
    if (target !== undefined && row !== undefined) rows[rows.length - 1] = { ...row, open: target };
  }
  const svc = servicesRow(part("classifier"), services);
  if (svc !== null && (!direct || failing(svc.state))) rows.push(svc);
  const keychain = part("keychain");
  if (keychain !== null && keychain.state !== "stopped") add("keychain", keychain);
  return rows;
}

/**
 * The sentence at the top: the emergency stop first, then the parts that need the user (the same
 * count as the header's, a disturbed step included), then what is stopped, else "All running".
 * A step switched off (`off`) is a choice, not a stop.
 */
export function statusSummary(health: Health, rows: readonly StatusRow[]): Summary {
  if (health.paused === true) return { kind: "halted" };
  if (health.failing.length > 0) return { kind: "needs", count: health.failing.length };
  const stopped = rows.filter((row) => row.state === "stopped").map((row) => row.id);
  return stopped.length > 0 ? { kind: "stopped", rows: stopped } : { kind: "ok" };
}

/** One fact a line states besides its state: what it did last and over the last day. */
export type RowFact =
  | { readonly kind: "last"; readonly at: number }
  | { readonly kind: "slots"; readonly used: number; readonly max: number }
  | { readonly kind: "starts"; readonly count: number }
  | { readonly kind: "polls"; readonly count: number }
  | { readonly kind: "errors"; readonly count: number };

/** What the facts are read from; the day's totals are `null` while no service wrote a record. */
export interface FactSources {
  readonly health: Health;
  readonly dispatcher: DispatcherStatus | null;
  readonly day: {
    readonly classifier: DayTotals;
    readonly dispatcher: DayTotals;
  } | null;
}

/**
 * A line's facts, in reading order (#924 follow-up): when it was last active (unless its note
 * already says what it did), the worker slots in use, and from the services' records what they
 * did over the last day; errors only when there were any.
 */
export function rowFacts(row: StatusRow, sources: FactSources): RowFact[] {
  const { health, dispatcher, day } = sources;
  const part = (id: ComponentHealth["id"]) => health.components.find((c) => c.id === id) ?? null;
  const facts: RowFact[] = [];
  const last = (component: ComponentHealth | null) => {
    const at = component?.lastActivity ?? null;
    if (component === null || at === null || component.note?.kind === "step_activity") return;
    facts.push({ kind: "last", at });
  };
  const errors = (count: number) => {
    if (count > 0) facts.push({ kind: "errors", count });
  };
  switch (row.id) {
    case "workers":
      if (dispatcher !== null && dispatcher.max_workers > 0) {
        facts.push({ kind: "slots", used: dispatcher.workers, max: dispatcher.max_workers });
      }
      if (day !== null) facts.push({ kind: "starts", count: day.dispatcher.starts });
      break;
    case "dispatcher":
      last(part("dispatcher"));
      if (day !== null) errors(day.dispatcher.errors);
      break;
    case "services":
      if (day !== null) {
        facts.push({ kind: "polls", count: day.classifier.polls });
        errors(day.classifier.errors);
      } else {
        last(part("classifier"));
      }
      break;
    default:
      last(part(row.id));
  }
  return facts;
}

/** The part whose kept states a line's history shows: the services' line is the classifier's. */
export function loggedPart(row: RowId): LoggedPart {
  return row === "services" ? "classifier" : row;
}
