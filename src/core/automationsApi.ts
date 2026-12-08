// Prompt automations (#351): the settings page lists and edits the local job file through one
// Tauri command; the dispatcher runs the jobs. Kept apart from api.ts so the module stays small.

import { invoke } from "../platform/platform";
import { reportInvokeError } from "./log";

/** `crates/core/src/automations/schedule.rs` `Schedule`; times are local `HH:MM`. */
export type Schedule =
  | {
      readonly kind: "interval";
      readonly every_minutes: number;
      readonly window: { readonly from: string; readonly to: string } | null;
    }
  | { readonly kind: "daily"; readonly at: string }
  | { readonly kind: "cron"; readonly expr: string };

export type EventKind = "issue_opened" | "comment_created" | "status_changed";

/**
 * `Precheck`: only the wake digest can be chosen in the app; the others come from the file, and
 * `memory_optimization` from the built-in memory optimisation job (#2074),
 * `context_optimization` from the per-repository context optimisation (#2241), `log_audit` from
 * the log audit (#2558).
 */
export type Precheck =
  | { readonly kind: "wake_digest" }
  | { readonly kind: "memory_optimization" }
  | { readonly kind: "context_optimization" }
  | { readonly kind: "log_audit" }
  | { readonly kind: "shell"; readonly command: string }
  | {
      readonly kind: "event";
      readonly account: string;
      readonly repo: string;
      readonly events: readonly EventKind[];
      readonly max_per_hour: number;
    };

export interface JobConfig {
  readonly id: string;
  readonly enabled: boolean;
  readonly schedule: Schedule;
  readonly precheck: Precheck;
  readonly prompt: string;
  readonly directory: string;
}

export type RunOutcome = "no_hit" | "succeeded" | "failed" | "gave_up";

export interface RunRecord {
  readonly job: string;
  /** Unix seconds. */
  readonly at: number;
  readonly outcome: RunOutcome;
  readonly excerpt: string;
  /** The one report of a failure streak (#349). */
  readonly notify: boolean;
}

/** `overview::JobView`; times in Unix seconds. */
export interface JobView {
  readonly job: JobConfig;
  readonly last_run: number | null;
  readonly next_run: number | null;
  readonly retrying: boolean;
  readonly attempts: number;
  readonly last: RunRecord | null;
  readonly failure: RunRecord | null;
  readonly run_requested: boolean;
  /** The prompt works the queue: the autopilot does that, the job stays off (#953). */
  readonly replaced: boolean;
}

export type AutomationsRequest =
  | { readonly action: "list" }
  | { readonly action: "set_enabled"; readonly id: string; readonly enabled: boolean }
  | { readonly action: "save"; readonly original: string | null; readonly job: JobConfig }
  | { readonly action: "delete"; readonly id: string }
  | { readonly action: "run_now"; readonly id: string };

/**
 * `ScheduleError` (crates/core/src/automations/schedule.rs): why a schedule is invalid, as a code
 * with its values; the UI words it (#1088).
 */
export type ScheduleError =
  | { readonly code: "time_out_of_range"; readonly hour: number; readonly minute: number }
  | { readonly code: "time_format"; readonly got: string }
  | { readonly code: "interval_zero" }
  | {
      readonly code: "cron_number";
      readonly value: string;
      readonly min: number;
      readonly max: number;
    }
  | { readonly code: "cron_reversed"; readonly item: string }
  | { readonly code: "cron_fields"; readonly count: number };

/**
 * `AutomationError` (crates/core/src/automations/error.rs): why the job file could not be read or
 * a change was refused, as a code with its values; the UI words it (#1088).
 */
export type AutomationError =
  | { readonly code: "config_invalid" }
  | { readonly code: "config_unreadable" }
  | { readonly code: "config_unwritable" }
  | { readonly code: "state_unwritable"; readonly file: string }
  | { readonly code: "ids_not_unique" }
  | { readonly code: "schedule"; readonly id: string; readonly schedule: ScheduleError }
  | { readonly code: "required"; readonly id: string }
  | { readonly code: "shell_empty"; readonly id: string }
  | { readonly code: "event_incomplete"; readonly id: string }
  | { readonly code: "unknown"; readonly id: string }
  | { readonly code: "works_queue"; readonly id: string }
  | { readonly code: "id_changed" }
  | { readonly code: "precheck_fixed" }
  | { readonly code: "job_invalid"; readonly schedule: ScheduleError | null }
  | { readonly code: "not_enabled"; readonly id: string };

/** `config_error`: the job file is broken; nothing is listed and changes are refused. */
export type AutomationsReply =
  | {
      readonly outcome: "ok";
      readonly config_error: AutomationError | null;
      readonly jobs: readonly JobView[];
    }
  | { readonly outcome: "invalid"; readonly error: AutomationError };

/** Applies `request` and returns the jobs afterwards, or the core's refusal. */
export async function automations(request: AutomationsRequest): Promise<AutomationsReply> {
  // The job travels as JSON text, so a malformed schedule is a refusal and not a failed call.
  const wire =
    request.action === "save" ? { ...request, job: JSON.stringify(request.job) } : request;
  const command = "automations";
  try {
    return await invoke<AutomationsReply>(command, {
      request: wire,
      offsetMinutes: -new Date().getTimezoneOffset(),
    });
  } catch (err) {
    reportInvokeError(command, err);
    throw err;
  }
}
