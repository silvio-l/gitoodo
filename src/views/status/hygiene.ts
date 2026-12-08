// Repo hygiene (#771) as the board and the workers part show it: whether the last cleanup round
// left anything behind, what each leftover holds and whether the disk guard holds workers back.
// Pure, so the rules are tested without the app.

import type { DispatcherStatus, HygieneStatus, Leftover, LeftoverBlocked } from "../../core/types";

/** An issue key of the services (`<account>/<owner>/<repo>#<n>`) as `owner/repo #n`. */
export function readableIssue(key: string): string {
  const match = /^[^/]+\/([^/#]+\/[^/#]+)#(\d+)$/.exec(key);
  return match === null ? key : `${match[1] ?? ""} #${match[2] ?? ""}`;
}

/** `AUTO_BACKUP_SECS` in crates/core/src/hygiene/status.rs: a leftover is saved after an hour. */
const AUTO_BACKUP_MS = 60 * 60 * 1000;

/**
 * What becomes of a leftover: saved as a backup branch by itself at `at` (epoch ms), or kept
 * for the user with the reason it cannot be saved. `reported`: an older dispatcher said neither.
 */
export type LeftoverFate =
  | { readonly kind: "backup"; readonly at: number }
  | { readonly kind: "blocked"; readonly why: LeftoverBlocked }
  | { readonly kind: "reported" };

export function leftoverFate(leftover: Leftover): LeftoverFate {
  const why = leftover.blocked ?? null;
  if (why !== null) return { kind: "blocked", why };
  if (leftover.can_backup) return { kind: "backup", at: leftover.since * 1000 + AUTO_BACKUP_MS };
  return { kind: "reported" };
}

/**
 * The leftovers split by whether they need the user (#1812): `decide` cannot be saved by
 * Gitoodo (blocked, or an older dispatcher that saves nothing by itself) and gets a card with
 * its decisions; `auto` is saved as a backup branch by itself and needs nothing, so the page
 * sums it up in one line. `autoBy`: when the last of `auto` is saved (epoch ms), `null` without.
 */
export interface LeftoverGroups {
  readonly decide: readonly Leftover[];
  readonly auto: readonly Leftover[];
  readonly autoBy: number | null;
}

export function groupLeftovers(leftovers: readonly Leftover[]): LeftoverGroups {
  const decide: Leftover[] = [];
  const auto: Leftover[] = [];
  let autoBy: number | null = null;
  for (const leftover of leftovers) {
    const fate = leftoverFate(leftover);
    if (fate.kind === "backup") {
      auto.push(leftover);
      autoBy = autoBy === null ? fate.at : Math.max(autoBy, fate.at);
    } else {
      decide.push(leftover);
    }
  }
  return { decide, auto, autoBy };
}

/** What a leftover holds that would be lost; the UI words it. */
export type LeftoverHolds =
  /**
   * A folder below the worktree root without a working git link; `files`: how many of its files
   * are saved nowhere, `null` while unknown.
   */
  | { readonly kind: "orphan"; readonly files: number | null }
  | { readonly kind: "work"; readonly commits: number; readonly dirty: boolean };

export function leftoverHolds(leftover: Leftover): LeftoverHolds {
  if (leftover.reason === "orphan") {
    const files = leftover.unsaved_files ?? null;
    return { kind: "orphan", files: files !== null && files > 0 ? files : null };
  }
  return { kind: "work", commits: leftover.commits, dirty: leftover.dirty };
}

/** The last part of a path, for a folder without repo or issue. */
function baseName(path: string): string {
  const parts = path.split(/[\\/]+/).filter((p) => p !== "");
  return parts.at(-1) ?? path;
}

/** Name of a leftover: `owner/repo #n`, else the repo, else the branch or folder name. */
export function leftoverTitle(leftover: Leftover): string {
  const repo = leftover.repo ?? null;
  const number = leftover.number ?? null;
  if (repo !== null && repo !== "" && number !== null) return `${repo} #${String(number)}`;
  if (number !== null && leftover.issue) {
    const match = /^[^/]+\/([^/#]+\/[^/#]+)#\d+$/.exec(leftover.issue);
    if (match?.[1] !== undefined) return `${match[1]} #${String(number)}`;
  }
  if (repo !== null && repo !== "") return repo;
  if (leftover.branch) return leftover.branch;
  // An issue folder `<root>/<repo>/<n>` (an orphan of an older round): its repo and number.
  const parts = (leftover.path ?? leftover.checkout).split(/[\\/]+/).filter((p) => p !== "");
  const [folder, n] = parts.slice(-2);
  if (parts.length >= 2 && folder !== undefined && n !== undefined && /^\d+$/.test(n)) {
    return `${folder} #${n}`;
  }
  return baseName(leftover.path ?? leftover.checkout);
}

/** The host for display: `null` for this device. */
export function leftoverHost(leftover: Leftover): string | null {
  return leftover.host === "" || leftover.host === "local" ? null : leftover.host;
}

/** Key of a leftover for lists and pending actions. */
export function leftoverKey(leftover: Pick<Leftover, "host" | "id">): string {
  return `${leftover.host}\u0000${leftover.id}`;
}

/** This machine's disk is critically full: its running workers are paused (#970). */
export function diskCritical(dispatcher: DispatcherStatus | null): boolean {
  return dispatcher?.disk?.level === "critical";
}

/**
 * This machine's disk runs low but its automatic clean-up copes (`Attention::Info` in disk.rs):
 * new workers wait a moment, nothing for the person to do, so no "needs you".
 */
export function diskCopes(dispatcher: DispatcherStatus | null): boolean {
  return dispatcher?.disk?.attention === "info";
}

/**
 * The worktree folder's disk is below the guard, so no new local worker starts: the dispatcher's
 * live answer wins, the last cleanup round's reading stands in while it is unknown.
 */
export function diskLow(
  hygiene: HygieneStatus | null,
  dispatcher: DispatcherStatus | null,
): boolean {
  if (dispatcher?.disk_low !== undefined) return dispatcher.disk_low;
  return hygiene?.disk?.low === true;
}
