// Cleanup limits on Settings › Storage (#771, #1809): what stays free for you on the disk, when
// unsaved leftovers go and when orphaned work branches go. Stored in the `dispatch` block of
// `DispatcherForm`. Since #1809 one setting, "Für dich frei halten", replaces the free MiB, the
// share of the drive and the build budget; the core maps a file's former values
// (`DispatchConfig::keep_free`, `disk_guard`).

import type { BuildBudget, DiskUsage } from "../../core/types";
import { formatCount, type MessageKey } from "../../i18n";

/** On the disk of each machine, shown first. */
const DISK_LIMITS = ["keep_free_gb", "leftover_expiry_days"] as const;
/** On the forge. */
const FORGE_LIMITS = ["remote_branch_grace_hours"] as const;

export type LimitField = (typeof DISK_LIMITS)[number] | (typeof FORGE_LIMITS)[number];

/** Every limit the storage page saves. */
export const LIMIT_FIELDS: readonly LimitField[] = [...DISK_LIMITS, ...FORGE_LIMITS];

/** The core counts "GB" of these settings in GiB (`disk::Guard::fixed_gib`). */
const GIB = 1024 ** 3;
const WHOLE = /^\d+$/u;

/**
 * Bytes as the GB the field speaks of: whole from 10 on, one decimal below, in the language's
 * digits and decimal sign (as every other figure on the page).
 */
export function gbOf(bytes: number, unit: number = GIB): string {
  const gb = Math.max(0, bytes) / unit;
  return formatCount(gb >= 10 ? Math.round(gb) : Math.round(gb * 10) / 10);
}

/**
 * The typed value to store: blank or the word for "automatic" (any case) is automatic (blank),
 * anything else goes to the core as typed, so the core names the problem at the field.
 */
export function keepFreeStored(typed: string, autoWord: string): string {
  const text = typed.trim();
  return text.toLocaleLowerCase() === autoWord.trim().toLocaleLowerCase() ? "" : text;
}

/**
 * Where the automatic cleanup for a low disk starts and how far it frees, in GB, for a fixed
 * value (`disk::cleanup_bounds`: twice and three times it). `null` while automatic (blank), off
 * or no number.
 */
export function cleanupGb(gb: string): { readonly start: string; readonly goal: string } | null {
  const text = gb.trim();
  if (!WHOLE.test(text)) return null;
  const value = Number(text);
  if (value <= 0) return null;
  return { start: String(value * 2), goal: String(value * 3) };
}

export interface Line {
  readonly key: MessageKey;
  readonly params: Readonly<Record<string, string>>;
  /** Whether it says that new workers wait. */
  readonly held?: boolean;
}

/**
 * The free space split as the page and the status card write it (#1809): every figure in the GB
 * of the "Free" total (10^9 bytes, whole from 10 GB on, one decimal below, as `formatBytes`
 * writes the free space), rounded first and then subtracted, so what a person reads adds up:
 * free − kept free = left for builds, and build − left = missing. The setting counts its GB in
 * GiB; its value is shown here in these GB.
 */
export interface FreeSplit {
  /** Decimals of every figure: those of the free space. */
  readonly digits: number;
  readonly free: number;
  readonly keep: number;
  /** What new builds may still use: free − kept free, or under a cap from the file. */
  readonly room: number;
  /** The cap from the file (`dispatch.build_budget_gb`) sets the room, not the space kept free. */
  readonly cap: boolean;
}

/** Bytes as GB rounded to `digits` decimals. */
function shownGb(bytes: number, digits: number): number {
  const scale = 10 ** digits;
  return Math.round((Math.max(0, bytes) / 1e9) * scale) / scale;
}

/** A difference of shown figures without the float's noise. */
function exact(value: number, digits: number): number {
  const scale = 10 ** digits;
  return Math.round(value * scale) / scale;
}

/** Whether the cap from the file, not the space kept free, sets the room (`priority::room`). */
function capSetsRoom(budget: BuildBudget | null | undefined): boolean {
  if (budget == null || budget.bytes <= 0 || budget.room === undefined) return false;
  return budget.room === Math.max(0, budget.bytes - budget.used);
}

export function freeSplit(free: number, budget: BuildBudget | null | undefined): FreeSplit {
  const digits = Math.max(0, free) / 1e9 < 10 ? 1 : 0;
  const shownFree = shownGb(free, digits);
  const keep = shownGb(budget?.keep_free ?? 0, digits);
  const cap = capSetsRoom(budget);
  const room = cap
    ? Math.max(
        0,
        exact(shownGb(budget?.bytes ?? 0, digits) - shownGb(budget?.used ?? 0, digits), digits),
      )
    : Math.max(0, exact(shownFree - keep, digits));
  return { digits, free: shownFree, keep, room, cap };
}

/**
 * A waiting build's size and what is missing for it, from the split: missing = build − left.
 * When the reading moved on since the dispatcher judged (or the shortfall is below what the
 * figures show), the build is written as what is left plus the dispatcher's shortfall, at least
 * one step, so the sum still holds.
 */
export function needSplit(
  split: FreeSplit,
  need: number,
  short: number,
): { readonly need: number; readonly short: number } {
  const step = 10 ** -split.digits;
  const shownNeed = shownGb(need, split.digits);
  const missing = exact(shownNeed - split.room, split.digits);
  if (missing >= step) return { need: shownNeed, short: missing };
  const least = Math.max(step, shownGb(short, split.digits));
  return { need: exact(split.room + least, split.digits), short: least };
}

/** A figure of the split in the language's digits, for "{x} GB" in the texts. */
export function gbFigure(value: number): string {
  return formatCount(value);
}

/** At most this many waiting repositories are named, the smallest shortfall first. */
const HELD_SHOWN = 3;

/**
 * The status line under "Für dich frei halten" (#1809), from the dispatcher's last measurement:
 * what is free now and what Gitoodo's working copies take, then whether new workers start (with
 * the room for builds and what stays free) or which repositories wait for how much. Empty before
 * the first measurement.
 */
export function keepFreeStatus(
  disk: DiskUsage | null | undefined,
  budget: BuildBudget | null | undefined,
): Line[] {
  if (disk == null) return [];
  const copies = disk.worktree_bytes + disk.build_bytes;
  // Every figure in the GB of the header's free space, so free − kept free − build adds up.
  const split = freeSplit(disk.free_bytes, budget);
  const gb = (bytes: number) => gbFigure(shownGb(bytes, split.digits));
  const lines: Line[] = [
    {
      key: "storage.keepFreeNow",
      params: { free: gbFigure(split.free), copies: gbOf(copies, 1e9) },
    },
  ];
  // An older core, or before the dispatcher judged the room: only the measurement.
  if (budget?.keep_free === undefined) return lines;
  const keep = budget.keep_free;
  const held = budget.held ?? [];
  if (budget.hold === "build_budget" && budget.bytes > 0) {
    lines.push({
      key: "storage.keepFreeCap",
      params: { used: gb(budget.used), cap: gb(budget.bytes) },
      held: true,
    });
  }
  if (held.length > 0) {
    for (const repo of held.slice(0, HELD_SHOWN)) {
      const shown = needSplit(split, repo.need, repo.short);
      lines.push({
        key: "storage.keepFreeHeld",
        params: { repo: repo.repo, need: gbFigure(shown.need), short: gbFigure(shown.short) },
        held: true,
      });
    }
    if (held.length > HELD_SHOWN) {
      lines.push({
        key: "storage.keepFreeHeldMore",
        params: { count: String(held.length - HELD_SHOWN) },
        held: true,
      });
    }
    lines.push({ key: "storage.keepFreeStays", params: { keep: gbFigure(split.keep) } });
    return lines;
  }
  if (budget.hold != null) return lines;
  if (keep === 0) {
    lines.push({ key: "storage.keepFreeOffLine", params: {} });
    return lines;
  }
  lines.push({
    key: "storage.keepFreeStart",
    params: { room: gbFigure(split.room), keep: gbFigure(split.keep) },
  });
  return lines;
}
