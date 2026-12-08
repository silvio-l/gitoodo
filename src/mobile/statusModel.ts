// The status page on the phone (#2115): what `status` replies (`StatusView` in
// crates/core/src/mobile/status.rs) and the rules the page follows. The desktop words its lines
// and figures in the phone's language; the phone only arranges them.

import type { SyncedList } from "./client";
import { VERSION, capabilitiesOf } from "./protocol";

/** A part's state, the desktop's `HealthState`. */
type PartState = "running" | "needs_you" | "idle" | "stopped" | "off" | "error";

export interface StatusLine {
  readonly id: string;
  readonly state: PartState;
  readonly restarting: boolean;
  readonly name: string;
  readonly state_text: string;
  /** Why it does not run, as the desktop's status page says it. */
  readonly reason?: string;
  /** With a problem: what to do at the computer. */
  readonly todo?: string;
}

interface StatusFigure {
  readonly id: string;
  readonly label: string;
  readonly value: string;
  readonly hint: string;
}

/** The desktop's status page in the phone's language. */
export interface DesktopPage {
  /** Epoch ms of the desktop's read. */
  readonly read_at?: number;
  readonly summary: "ok" | "halted" | "needs" | "stopped";
  readonly count: number;
  readonly text: string;
  readonly rows: readonly StatusLine[];
  readonly figures: readonly StatusFigure[];
}

/** A running worker: where it works and since when (a session of `sessions`). */
export interface StatusWorker {
  readonly account: string;
  readonly repo: string;
  readonly number: number;
  readonly title: string;
  readonly state:
    | "working"
    | "needs_you"
    | "at_prompt"
    | "held"
    | "limited"
    | "disk_paused"
    | "in_review"
    | "needs_human"
    | "stalled";
  /** Unix seconds of its start. */
  readonly since?: number;
  readonly host?: string;
}

export interface StatusReply {
  /** `null` while the desktop has not reported its page yet. */
  readonly desktop: DesktopPage | null;
  readonly orchestrator: boolean;
  readonly dispatcher: boolean;
  readonly workers: readonly StatusWorker[];
}

/** The status page's version from a sync reply; `null` on a desktop that offers no status page. */
export function statusVersion(sync: SyncedList): string | null {
  return capabilitiesOf(sync, VERSION).includes("status") ? (sync.status ?? null) : null;
}

/**
 * How a state looks, in the desktop's colours (#735): teal while it runs, magenta while it waits
 * for the person, ink for an error (never red), muted for the rest.
 */
export function stateTone(
  line: Pick<StatusLine, "state" | "restarting">,
): "ok" | "you" | "error" | "quiet" {
  if (line.restarting) return "quiet";
  switch (line.state) {
    case "running":
      return "ok";
    case "needs_you":
      return "you";
    case "error":
      return "error";
    case "idle":
    case "stopped":
    case "off":
      return "quiet";
  }
}

/** The sentence at the top looks like the lines: magenta while parts need the person. */
export function summaryTone(page: Pick<DesktopPage, "summary">): "ok" | "you" | "quiet" {
  switch (page.summary) {
    case "ok":
      return "ok";
    case "needs":
      return "you";
    case "halted":
    case "stopped":
      return "quiet";
  }
}

/** The repository by its name without the owner, as the desktop's worker list names it. */
export function repoName(repo: string): string {
  const slash = repo.lastIndexOf("/");
  return slash < 0 ? repo : repo.slice(slash + 1);
}
