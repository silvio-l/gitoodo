// Frontend errors go into the app log through Rust (`log_frontend_error`); the webview stores
// nothing. Wire format: `FrontendReport` in crates/core/src/logging/frontend.rs, pinned by
// tests/frontend-report.contract.json. Arguments of failed commands are never sent: some carry
// tokens.

import { invoke } from "../platform/platform";
import type { CmdError } from "./types";
import { errorCategory, track } from "./usage";

interface FrontendReport {
  readonly kind: "error" | "rejection" | "invoke";
  readonly message: string;
  readonly source?: string;
  readonly line?: number;
  readonly column?: number;
  readonly stack?: string;
  readonly command?: string;
  readonly error_kind?: string;
}

/** Caps applied before sending; the core caps again and redacts. */
const MAX_MESSAGE = 512;
const MAX_SOURCE = 256;
const MAX_STACK = 2048;
const MAX_IDENT = 64;

/** The parts of an `ErrorEvent` the report uses. */
interface ErrorLike {
  readonly message: string;
  readonly filename?: string;
  readonly lineno?: number;
  readonly colno?: number;
  readonly error?: unknown;
}

function cap(value: string, max: number): string {
  return value.length > max ? value.slice(0, max) : value;
}

/** Text of any thrown value; never throws itself (hostile `toString`, cycles). */
function describe(value: unknown): string {
  try {
    if (value instanceof Error) return `${value.name}: ${value.message}`;
    if (typeof value === "string") return value;
    // `undefined`, functions and symbols have no JSON text.
    const json = JSON.stringify(value) as string | undefined;
    return json ?? String(value);
  } catch {
    return "unprintable value";
  }
}

function stackOf(value: unknown): string | undefined {
  try {
    return value instanceof Error && typeof value.stack === "string" && value.stack !== ""
      ? cap(value.stack, MAX_STACK)
      : undefined;
  } catch {
    return undefined;
  }
}

function isCmdError(value: unknown): value is CmdError {
  return (
    typeof value === "object" &&
    value !== null &&
    typeof (value as Partial<CmdError>).kind === "string" &&
    typeof (value as Partial<CmdError>).message === "string"
  );
}

function positive(value: number | undefined): number | undefined {
  return value !== undefined && Number.isInteger(value) && value > 0 ? value : undefined;
}

/** Drops `undefined` fields, which the wire format omits. */
function compact(report: { [K in keyof FrontendReport]: FrontendReport[K] | undefined }) {
  return Object.fromEntries(
    Object.entries(report).filter(([, v]) => v !== undefined),
  ) as unknown as FrontendReport;
}

/** Report for an uncaught exception (`window` `error` event). */
export function errorReport(event: ErrorLike): FrontendReport {
  const message = event.error instanceof Error ? describe(event.error) : event.message;
  return compact({
    kind: "error",
    message: cap(message === "" ? "unknown error" : message, MAX_MESSAGE),
    source: event.filename ? cap(event.filename.split(/[?#]/, 1)[0] ?? "", MAX_SOURCE) : undefined,
    line: positive(event.lineno),
    column: positive(event.colno),
    stack: stackOf(event.error),
  });
}

/** Report for an unhandled promise rejection. */
export function rejectionReport(reason: unknown): FrontendReport {
  return compact({
    kind: "rejection",
    message: cap(describe(reason), MAX_MESSAGE),
    stack: stackOf(reason),
  });
}

/** Report for a failed command call: name and error only, never the arguments. */
export function invokeReport(command: string, error: unknown): FrontendReport {
  return compact({
    kind: "invoke",
    message: cap(isCmdError(error) ? error.message : describe(error), MAX_MESSAGE),
    command: cap(command, MAX_IDENT),
    error_kind: isCmdError(error) ? cap(error.kind, MAX_IDENT) : undefined,
  });
}

let sending = false;

/** Sends a report to the log. Never throws and never reports its own failure. */
function sendReport(report: FrontendReport): void {
  if (sending) return;
  sending = true;
  try {
    invoke("log_frontend_error", { report }).catch(() => {
      // Outside the Tauri webview or with a rejected payload there is nowhere to report to.
    });
  } catch {
    // Same as above, thrown synchronously.
  } finally {
    sending = false;
  }
}

/** Reports a failed command call. */
export function reportInvokeError(command: string, error: unknown): void {
  sendReport(invokeReport(command, error));
  // The statistics get the error kind only, never the command's message or arguments.
  const category = errorCategory(error);
  if (category !== null) track({ type: "command_error", category });
}

/**
 * Reports something the app works around but should not happen (a renderer detail it relies on
 * is missing). `message` is fixed text of the app, never user data.
 */
export function reportProblem(message: string): void {
  sendReport(errorReport({ message }));
}

/** The window events used here, typed without the DOM lib (tests compile against Node). */
interface ErrorEvents {
  addEventListener(type: "error", listener: (event: ErrorLike) => void): void;
  addEventListener(
    type: "unhandledrejection",
    listener: (event: { readonly reason: unknown }) => void,
  ): void;
}

/** Installs the global `error` and `unhandledrejection` handlers; call once at startup. */
export function installErrorHandlers(): void {
  const target = globalThis as unknown as ErrorEvents;
  target.addEventListener("error", (event) => {
    sendReport(errorReport(event));
  });
  target.addEventListener("unhandledrejection", (event) => {
    sendReport(rejectionReport(event.reason));
  });
}
