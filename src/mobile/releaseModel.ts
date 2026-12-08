// Releases and the overview on the phone (#2060): what `releases` and `overview` reply
// (`ReleasesView`, `OverviewView` in crates/core/src/mobile/releases.rs) and the rules the pages
// follow. Pure, so the order, the counts and the words are tested without the app.

import type { MobileItem, SyncedList } from "./client";
import type { Sections } from "./model";
import { VERSION, capabilitiesOf } from "./protocol";
import type { StatusWorker } from "./statusModel";
import type { TextKey } from "./texts";

/** Where an issue of a release stands. */
export type RowState = "waiting" | "working" | "open" | "merged" | "closed";

/** A release's progress over its members. */
export interface Progress {
  readonly done: number;
  readonly open: number;
  readonly working: number;
  readonly waiting: number;
  readonly total: number;
}

/** A blocker outside the release: in a later release (`release`) or in none. */
interface Blocker {
  readonly number: number;
  readonly release?: string;
}

export interface ReleaseRow {
  readonly number: number;
  readonly title: string;
  readonly state: RowState;
  /** Not a member: a dependency it only shows (another repository, taken out). */
  readonly outside?: boolean;
  /** Open issues of the same repository it waits for. */
  readonly waits_for?: readonly number[];
  /** Of those, the ones in a later release or in none. */
  readonly elsewhere?: readonly Blocker[];
  /** The member it is a dependency of. */
  readonly via?: number;
  /** A dependency in another repository. */
  readonly repo?: string;
}

export interface RepoRelease {
  readonly account: string;
  readonly repo: string;
  /** The version; missing while the release is the `release:next` issues alone. */
  readonly title?: string;
  /** `YYYY-MM-DD`. */
  readonly due?: string;
  readonly progress: Progress;
  readonly items: readonly ReleaseRow[];
  /** Issues left out of a very long release. */
  readonly more?: number;
}

export interface ReleasesReply {
  readonly orchestrator: boolean;
  /** The classifier answered; without it nothing is known yet. */
  readonly classifier: boolean;
  readonly repos: readonly RepoRelease[];
}

interface DoneIssue {
  readonly account: string;
  readonly repo: string;
  readonly number: number;
  readonly title: string;
  readonly state: RowState;
}

export interface OverviewReply {
  readonly orchestrator: boolean;
  readonly dispatcher: boolean;
  /** The status page's sentence; `null` until the desktop published its status. */
  readonly desktop: {
    readonly summary: "ok" | "halted" | "needs" | "stopped";
    readonly count: number;
    readonly text: string;
  } | null;
  readonly workers: readonly StatusWorker[];
  readonly releases: readonly {
    readonly account: string;
    readonly repo: string;
    readonly title?: string;
    readonly progress: Progress;
  }[];
  readonly done: readonly DoneIssue[];
}

/** The releases' version from a sync reply; `null` on a desktop that offers no release page. */
export function releasesVersion(sync: SyncedList): string | null {
  return capabilitiesOf(sync, VERSION).includes("releases") ? (sync.releases ?? null) : null;
}

/** The overview's version from a sync reply; `null` on a desktop that offers no overview. */
export function overviewVersion(sync: SyncedList): string | null {
  return capabilitiesOf(sync, VERSION).includes("releases") ? (sync.overview ?? null) : null;
}

/** Whole percent done, 0 for an empty release. */
export function percent(progress: Progress): number {
  return progress.total === 0 ? 0 : Math.round((progress.done / progress.total) * 100);
}

/**
 * The bar's parts in the order they fill it, each as a share of the members: done, in progress,
 * waiting for you, open. Empty parts stay out.
 */
export function bar(
  progress: Progress,
): readonly { readonly part: "done" | "working" | "waiting" | "open"; readonly share: number }[] {
  if (progress.total === 0) return [];
  return (["done", "working", "waiting", "open"] as const)
    .map((part) => ({ part, share: progress[part] / progress.total }))
    .filter((entry) => entry.share > 0);
}

/** The words of a row's state. */
export const ROW_STATE: Readonly<Record<RowState, TextKey>> = {
  waiting: "releaseWaiting",
  working: "releaseWorking",
  open: "releaseOpen",
  merged: "releaseMerged",
  closed: "releaseClosed",
};

/** Whether a row's state asks for you: its label is set bold then. */
export function rowTone(state: RowState): "you" | "quiet" {
  return state === "waiting" ? "you" : "quiet";
}

/**
 * The part of the bar a row's state counts towards. The row shows the legend's swatch for it, so
 * a row in progress looks like the hatched part and a finished one like the solid part.
 */
export function rowPart(state: RowState): "done" | "working" | "waiting" | "open" {
  if (state === "merged" || state === "closed") return "done";
  return state;
}

export function finished(state: RowState): boolean {
  return state === "merged" || state === "closed";
}

/**
 * The notes below a row: the issues it waits for ("waits for #4, #6"), the blockers that sit in
 * another release or none, and for an issue the release only shows where it belongs. Each is a
 * text key with its variables; a finished issue waits for nothing.
 */
export function rowNotes(
  row: ReleaseRow,
): readonly { readonly key: TextKey; readonly vars: Readonly<Record<string, string>> }[] {
  const notes: { key: TextKey; vars: Record<string, string> }[] = [];
  if (row.outside === true) {
    const via = row.via === undefined ? null : `#${String(row.via)}`;
    if (row.repo !== undefined && via !== null) {
      notes.push({ key: "releaseOtherRepo", vars: { repo: row.repo, number: via } });
    } else if (via !== null) {
      notes.push({ key: "releaseOutside", vars: { number: via } });
    } else {
      notes.push({ key: "releaseOutsideAlone", vars: {} });
    }
  }
  if (finished(row.state)) return notes;
  const waits = row.waits_for ?? [];
  if (waits.length > 0) {
    notes.push({ key: "releaseWaitsFor", vars: { numbers: numbers(waits) } });
  }
  const later = (row.elsewhere ?? []).filter((b) => b.release !== undefined);
  for (const blocker of later) {
    notes.push({
      key: "releaseBlockedLater",
      vars: { number: `#${String(blocker.number)}`, release: blocker.release ?? "" },
    });
  }
  const none = (row.elsewhere ?? []).filter((b) => b.release === undefined).map((b) => b.number);
  if (none.length > 0) {
    notes.push({ key: "releaseBlockedNone", vars: { numbers: numbers(none) } });
  }
  return notes;
}

function numbers(list: readonly number[]): string {
  return list.map((n) => `#${String(n)}`).join(", ");
}

/** The name a release goes by: its version, else the issues marked for the next release. */
export function releaseName(release: { readonly title?: string }): {
  readonly key: TextKey;
  readonly vars: Readonly<Record<string, string>>;
} {
  return release.title === undefined
    ? { key: "releaseNext", vars: {} }
    : { key: "releaseVersion", vars: { version: release.title } };
}

/**
 * The overview's questions in short: how many wait for an answer (questions and approvals, as
 * the list's counter) and the newest few to open from there.
 */
export function questionsInShort(
  list: Sections | null,
  shown = 3,
): { readonly count: number; readonly newest: readonly MobileItem[] } | null {
  if (list === null) return null;
  const waiting = [...list.questions, ...list.approvals].sort(
    (a, b) => Date.parse(b.waiting_since) - Date.parse(a.waiting_since),
  );
  return { count: waiting.length, newest: waiting.slice(0, shown) };
}
