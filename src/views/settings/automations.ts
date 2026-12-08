// Pure logic of the automations page (#351): presets, the form <-> job mapping, its checks and
// the state a row shows. The core validates again before it writes the job file.

import type {
  AutomationError,
  JobConfig,
  JobView,
  Precheck,
  RunOutcome,
  Schedule,
  ScheduleError,
} from "../../core/automationsApi";
import { DAILY_PROMPT } from "../../core/builtinPrompts";
import { t, type MessageKey } from "../../i18n";

// Only presets that report: working the queue is the autopilot's job, so an automation never
// takes issues (#953).
export const PRESETS = ["daily"] as const;
export type Preset = (typeof PRESETS)[number];

/** Schedule of each preset; it uses the built-in wake precheck, so no hit costs nothing. */
const PRESET_SCHEDULES: Readonly<Record<Preset, Schedule>> = {
  // Daily view: once in the morning.
  daily: { kind: "daily", at: "08:00" },
};

/** `base`, or `base-2`, `base-3` … when the id is taken. */
export function freeId(base: string, taken: readonly string[]): string {
  const used = new Set(taken.map((id) => id.trim()));
  if (!used.has(base)) return base;
  let n = 2;
  while (used.has(`${base}-${String(n)}`)) n += 1;
  return `${base}-${String(n)}`;
}

/** A new job from a preset with English AI instructions. */
export function presetJob(preset: Preset, taken: readonly string[]): JobConfig {
  return {
    id: freeId(preset, taken),
    enabled: true,
    schedule: PRESET_SCHEDULES[preset],
    precheck: { kind: "wake_digest" },
    prompt: DAILY_PROMPT,
    directory: "~",
  };
}

export type ScheduleKind = Schedule["kind"];

/** The editable fields as typed; numbers and times stay text until they are checked. */
export interface AutomationForm {
  readonly id: string;
  readonly kind: ScheduleKind;
  readonly every: string;
  readonly windowed: boolean;
  readonly from: string;
  readonly to: string;
  readonly at: string;
  readonly expr: string;
  readonly prompt: string;
  readonly directory: string;
}

export function formFromJob(job: JobConfig): AutomationForm {
  const s = job.schedule;
  return {
    id: job.id,
    kind: s.kind,
    every: s.kind === "interval" ? String(s.every_minutes) : "30",
    windowed: s.kind === "interval" && s.window !== null,
    from: s.kind === "interval" && s.window !== null ? s.window.from : "22:00",
    to: s.kind === "interval" && s.window !== null ? s.window.to : "06:00",
    at: s.kind === "daily" ? s.at : "08:00",
    expr: s.kind === "cron" ? s.expr : "",
    prompt: job.prompt,
    directory: job.directory,
  };
}

export type FormField = "id" | "every" | "from" | "to" | "at" | "expr" | "prompt" | "directory";
export type FormErrors = Partial<Record<FormField, MessageKey>>;

const TIME = /^([01]\d|2[0-3]):[0-5]\d$/;
const MINUTES = /^\d{1,5}$/;

/** Field problems before the core is asked; `taken` are the ids of the other jobs. */
/** Whether a form differs from the one it opened as (#1386): only then is there anything to lose. */
export function formChanged(form: AutomationForm, opened: AutomationForm): boolean {
  return (Object.keys(form) as (keyof AutomationForm)[]).some(
    (field) => form[field] !== opened[field],
  );
}

export function checkForm(form: AutomationForm, taken: readonly string[]): FormErrors {
  const errors: Partial<Record<FormField, MessageKey>> = {};
  const id = form.id.trim();
  if (id === "") errors.id = "automations.errRequired";
  else if (taken.some((other) => other.trim() === id)) errors.id = "automations.errIdTaken";
  if (form.kind === "interval") {
    if (!MINUTES.test(form.every.trim()) || Number(form.every.trim()) < 1) {
      errors.every = "automations.errMinutes";
    }
    if (form.windowed) {
      if (!TIME.test(form.from.trim())) errors.from = "automations.errTime";
      if (!TIME.test(form.to.trim())) errors.to = "automations.errTime";
      if (errors.from === undefined && form.from.trim() === form.to.trim()) {
        errors.to = "automations.errWindow";
      }
    }
  }
  if (form.kind === "daily" && !TIME.test(form.at.trim())) errors.at = "automations.errTime";
  if (form.kind === "cron" && form.expr.trim().split(/\s+/).length !== 5) {
    errors.expr = "automations.errCron";
  }
  if (form.prompt.trim() === "") errors.prompt = "automations.errRequired";
  if (form.directory.trim() === "") errors.directory = "automations.errRequired";
  return errors;
}

function scheduleFrom(form: AutomationForm): Schedule {
  switch (form.kind) {
    case "interval":
      return {
        kind: "interval",
        every_minutes: Number(form.every.trim()),
        window: form.windowed ? { from: form.from.trim(), to: form.to.trim() } : null,
      };
    case "daily":
      return { kind: "daily", at: form.at.trim() };
    case "cron":
      return { kind: "cron", expr: form.expr.trim().split(/\s+/).join(" ") };
  }
}

/**
 * The job to save. `enabled` and the precheck are kept from `base`: the precheck is read-only in
 * the app (a shell command only comes from the local file), and the core keeps the stored one.
 */
export function jobFromForm(
  form: AutomationForm,
  base: { readonly enabled: boolean; readonly precheck: Precheck },
): JobConfig {
  return {
    id: form.id.trim(),
    enabled: base.enabled,
    schedule: scheduleFrom(form),
    precheck: base.precheck,
    prompt: form.prompt.trim(),
    directory: form.directory.trim(),
  };
}

export interface Text {
  readonly key: MessageKey;
  readonly params: Readonly<Record<string, string | number>>;
}

/** "every 30 min", "every 2 h, 22:00–06:00", "daily at 08:00", "cron 0 7 * * 1-5". */
export function scheduleText(schedule: Schedule): Text {
  switch (schedule.kind) {
    case "interval": {
      const minutes = schedule.every_minutes;
      const hourly = minutes % 60 === 0;
      const window = schedule.window;
      const base = hourly ? "automations.everyHours" : "automations.everyMinutes";
      const params = hourly ? { hours: minutes / 60 } : { minutes };
      if (window === null) return { key: base, params };
      return {
        key: hourly ? "automations.everyHoursWindow" : "automations.everyMinutesWindow",
        params: { ...params, from: window.from, to: window.to },
      };
    }
    case "daily":
      return { key: "automations.dailyAt", params: { time: schedule.at } };
    case "cron":
      return { key: "automations.cronExpr", params: { expr: schedule.expr } };
  }
}

/** Why a schedule is invalid, worded from its code; an unknown code reads as a generic refusal. */
function scheduleErrorText(error: ScheduleError): Text {
  switch (error.code) {
    case "time_out_of_range":
      return {
        key: "automations.schedTimeRange",
        params: { time: `${String(error.hour)}:${String(error.minute).padStart(2, "0")}` },
      };
    case "time_format":
      return { key: "automations.schedTimeFormat", params: { value: error.got } };
    case "interval_zero":
      return { key: "automations.schedIntervalZero", params: {} };
    case "cron_number":
      return {
        key: "automations.schedCronNumber",
        params: { value: error.value, min: error.min, max: error.max },
      };
    case "cron_reversed":
      return { key: "automations.schedCronReversed", params: { value: error.item } };
    case "cron_fields":
      return { key: "automations.schedCronFields", params: { count: error.count } };
    default:
      return { key: "automations.coreFailed", params: {} };
  }
}

/**
 * Why the core refused a change or could not read the job file, in the user's language. The core
 * sends a code with its values, never a text to show (#1088).
 */
export function automationErrorText(error: AutomationError): Text {
  switch (error.code) {
    case "config_invalid":
      return { key: "automations.coreConfigInvalid", params: {} };
    case "config_unreadable":
      return { key: "automations.coreConfigUnreadable", params: {} };
    case "config_unwritable":
      return { key: "automations.coreConfigUnwritable", params: {} };
    case "state_unwritable":
      return { key: "automations.coreStateUnwritable", params: {} };
    case "ids_not_unique":
      return { key: "automations.coreIdsNotUnique", params: {} };
    case "schedule":
      return {
        key: "automations.coreSchedule",
        params: { id: error.id, reason: textOf(scheduleErrorText(error.schedule)) },
      };
    case "required":
      return { key: "automations.coreRequired", params: { id: error.id } };
    case "shell_empty":
      return { key: "automations.coreShellEmpty", params: { id: error.id } };
    case "event_incomplete":
      return { key: "automations.coreEventIncomplete", params: { id: error.id } };
    case "unknown":
      return { key: "automations.coreUnknown", params: { id: error.id } };
    case "works_queue":
      return { key: "automations.coreWorksQueue", params: { id: error.id } };
    case "id_changed":
      return { key: "automations.coreIdChanged", params: {} };
    case "precheck_fixed":
      return { key: "automations.corePrecheckFixed", params: {} };
    case "job_invalid":
      return error.schedule === null
        ? { key: "automations.coreJobInvalid", params: {} }
        : scheduleErrorText(error.schedule);
    case "not_enabled":
      return { key: "automations.coreNotEnabled", params: { id: error.id } };
    default:
      return { key: "automations.coreFailed", params: {} };
  }
}

/** The translated sentence of `text`. */
export function textOf(text: Text): string {
  return t(text.key, text.params);
}

export const OUTCOME_LABELS: Readonly<Record<RunOutcome, MessageKey>> = {
  no_hit: "automations.outcomeNoHit",
  succeeded: "automations.outcomeSucceeded",
  failed: "automations.outcomeFailed",
  gave_up: "automations.outcomeGaveUp",
};

/**
 * What a row leads with, in this order: replaced by the autopilot (its prompt works the queue,
 * #953); switched off; a run waits for the dispatcher; failed for good (the #349 report, until a
 * run succeeds); retrying; never ran; fine.
 */
export type RowState = "replaced" | "off" | "requested" | "failed" | "retrying" | "new" | "ok";

export function rowState(view: JobView): RowState {
  if (view.replaced) return "replaced";
  if (!view.job.enabled) return "off";
  if (view.run_requested) return "requested";
  if (view.failure !== null) return "failed";
  if (view.retrying) return "retrying";
  if (view.last === null) return "new";
  return "ok";
}

export const STATE_LABELS: Readonly<Record<RowState, MessageKey>> = {
  replaced: "automations.stateReplaced",
  off: "automations.stateOff",
  requested: "automations.stateRequested",
  failed: "automations.stateFailed",
  retrying: "automations.stateRetrying",
  new: "automations.stateNew",
  ok: "automations.stateOk",
};

/** The log excerpt a row offers: the failure report's while it is open, else the newest run's. */
export function excerptOf(view: JobView): string | null {
  const record = view.failure ?? view.last;
  const text = record?.excerpt.trim() ?? "";
  return text === "" ? null : text;
}

/**
 * Only an enabled job is scheduled, so only that one can run now; one request at a time. A job
 * replaced by the autopilot never runs.
 */
export function canRunNow(view: JobView): boolean {
  return view.job.enabled && !view.run_requested && !view.replaced;
}

/** A job replaced by the autopilot is not switched on; switching it off stays possible. */
export function canSwitch(view: JobView): boolean {
  return !view.replaced || view.job.enabled;
}

/** Whether an enabled job's planned run (or retry) is already due and waiting to catch up. */
export function isOverdue(view: JobView, nowMs: number): boolean {
  return (
    view.job.enabled && !view.replaced && view.next_run !== null && view.next_run * 1000 <= nowMs
  );
}
