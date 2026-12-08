// "Report a bug" (#1852): the bug form's draft beside the new task's, what creating it sends, the
// severity's priority and taking over what "Sort with AI" found. Pure, so every rule is tested
// without the dialog. The description of the new task is the bug's "What happened?", so switching
// between task and bug keeps the text; the other bug fields wait in the draft meanwhile. What was
// expected and the steps belong in "What happened?"; the form has no fields for them, nor for
// version and platform (#2045).

import type { BugFrequency, BugReport, BugSeverity, SortedBugReport } from "../../core/api";
import { LINK_SCHEME } from "./taskFiles";

/** The dialog's two forms. */
export type TaskMode = "task" | "bug";

/** Who found the bug: the user, or someone who reported it elsewhere. */
export type BugSource = "self" | "external";

export interface BugDraft {
  readonly frequency: BugFrequency | null;
  readonly severity: BugSeverity | null;
  readonly source: BugSource;
  readonly url: string;
  readonly reporter: string;
  readonly logs: string;
  /** The pasted text "Sort with AI" sorted, kept as it was. */
  readonly original: string;
}

export const EMPTY_BUG: BugDraft = {
  frequency: null,
  severity: null,
  source: "self",
  url: "",
  reporter: "",
  logs: "",
  original: "",
};

export const FREQUENCIES: readonly BugFrequency[] = ["always", "sometimes", "once"];
export const SEVERITIES: readonly BugSeverity[] = ["crash", "broken", "annoying", "cosmetic"];

/**
 * The priority a severity sets: a crash or lost data is P0; something that does not work without
 * a way around it is P1, the catalog's priority of a bug without one (`catalog::BUG_PRIORITY`);
 * with a workaround P2, a cosmetic flaw P3. No severity sets none, so the bug counts as P1.
 */
export function severityPriority(severity: BugSeverity | null): number | null {
  switch (severity) {
    case "crash":
      return 0;
    case "broken":
      return 1;
    case "annoying":
      return 2;
    case "cosmetic":
      return 3;
    case null:
      return null;
  }
}

/** Whether `url` is a plain http(s) address. */
export function isLink(url: string): boolean {
  return /^https?:\/\/\S+$/.test(url.trim()) && url.trim().length > "https://".length;
}

/** An external report's link that is no address; the dialog says so and does not create. */
export function linkProblem(bug: BugDraft): boolean {
  return bug.source === "external" && bug.url.trim() !== "" && !isLink(bug.url);
}

/** Whether the bug fields hold anything worth keeping in a draft. */
export function hasBugContent(bug: BugDraft): boolean {
  return (
    bug.frequency !== null ||
    bug.severity !== null ||
    bug.source !== "self" ||
    bug.url.trim() !== "" ||
    bug.reporter.trim() !== "" ||
    bug.logs.trim() !== "" ||
    bug.original.trim() !== ""
  );
}

/** What the core gets for `happened` and `bug`, trimmed. */
export function bugReport(happened: string, bug: BugDraft): BugReport {
  return {
    happened: happened.trim(),
    frequency: bug.frequency,
    severity: bug.severity,
    external:
      bug.source === "external" ? { url: bug.url.trim(), reporter: bug.reporter.trim() } : null,
    logs: bug.logs.replace(/^\n+|\s+$/g, ""),
    original: bug.original.trim(),
  };
}

function pick<T>(values: readonly T[], value: unknown, fallback: T): T {
  return values.find((v) => v === value) ?? fallback;
}

function text(value: unknown): string {
  return typeof value === "string" ? value : "";
}

/** A stored bug draft as far as it is readable; the rest as new. */
export function storedBug(value: unknown): BugDraft {
  if (typeof value !== "object" || value === null) return EMPTY_BUG;
  const v = value as Partial<Record<keyof BugDraft, unknown>>;
  return {
    frequency: pick<BugFrequency | null>(FREQUENCIES, v.frequency, null),
    severity: pick<BugSeverity | null>(SEVERITIES, v.severity, null),
    source: v.source === "external" ? "external" : "self",
    url: text(v.url),
    reporter: text(v.reporter),
    logs: text(v.logs),
    original: text(v.original),
  };
}

/** The lines of `body` that link attached files (`attachment:<id>`). */
function fileLines(body: string): string[] {
  return body.split("\n").filter((line) => line.includes(`](${LINK_SCHEME}`));
}

/** What "Sort with AI" found, as the review shows it: field and value, the empty ones left out. */
export type FoundField =
  | { readonly field: "happened" | "reporter" | "url" | "logs"; readonly value: string }
  | { readonly field: "frequency"; readonly value: BugFrequency }
  | { readonly field: "severity"; readonly value: BugSeverity };

export function foundFields(sorted: SortedBugReport): FoundField[] {
  const out: FoundField[] = [];
  if (sorted.happened.trim() !== "") out.push({ field: "happened", value: sorted.happened.trim() });
  if (sorted.frequency !== null) out.push({ field: "frequency", value: sorted.frequency });
  if (sorted.severity !== null) out.push({ field: "severity", value: sorted.severity });
  for (const field of ["reporter", "url", "logs"] as const) {
    if (sorted[field].trim() !== "") out.push({ field, value: sorted[field].trim() });
  }
  return out;
}

/**
 * The form after taking over `sorted` for the text `body`: every field the AI found replaces
 * the form's, the others stay as they were. The text as pasted is kept (the first one, when
 * sorted again), the description keeps its links to attached files, a reporter or link makes it
 * an external report, and a severity sets the priority.
 */
export function applySorted(
  body: string,
  bug: BugDraft,
  priority: number | null,
  sorted: SortedBugReport,
): { body: string; bug: BugDraft; priority: number | null } {
  const happened = sorted.happened.trim();
  const kept = fileLines(body).filter((line) => !happened.includes(line.trim()));
  const nextBody = happened === "" ? body : [happened, ...kept].join("\n\n");
  const external = sorted.reporter.trim() !== "" || sorted.url.trim() !== "";
  const original =
    bug.original.trim() !== "" || happened === "" || happened === body.trim()
      ? bug.original
      : body.trim();
  const or = (found: string, held: string) => (found.trim() === "" ? held : found.trim());
  return {
    body: nextBody,
    bug: {
      ...bug,
      frequency: sorted.frequency ?? bug.frequency,
      severity: sorted.severity ?? bug.severity,
      source: external ? "external" : bug.source,
      url: or(sorted.url, bug.url),
      reporter: or(sorted.reporter, bug.reporter),
      logs: or(sorted.logs, bug.logs),
      original,
    },
    priority: sorted.severity === null ? priority : severityPriority(sorted.severity),
  };
}
