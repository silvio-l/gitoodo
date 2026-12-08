// The disk warning (#970): which machine's disk runs low, what the user is told and when the
// warning is announced. The dispatcher decides the levels (with a margin, so they do not flap);
// this only picks what to show and words it. On this computer Gitoodo first removes the build
// output it may remove itself (`DiskCleanup`), and since #1675 a worker machine does the same with
// its own; the user hears of a low disk only after that, with what it freed, never with an errand
// Gitoodo does itself. Since #1680 a worker machine also offers the build output that goes only
// after the user's confirmation (`DiskReport.suggestions`); the warning points to it.
// How much a low disk needs the person comes from the dispatcher (`Attention` in disk.rs): while
// the automatic clean-up copes, the disk is a calm line on the Storage page, no status-bar chip,
// no notification and no warning; a warning only once it did all it may or failed.

import type {
  DiskAttention,
  DiskCleanup,
  DiskLevel,
  DiskReport,
  DispatcherStatus,
  HygieneStatus,
  UnlinkedFile,
} from "../../core/types";
import { formatAge, formatBytes, t, tp } from "../../i18n";
import { readableIssue } from "../status/hygiene";

/** A disk that runs low: a calm line while the clean-up copes, else a warning. */
export interface DiskAlert {
  readonly level: Exclude<DiskLevel, "ok">;
  /**
   * `info`: the automatic clean-up copes, nothing to do; `warn`: the person can or must act;
   * `critical`: work stopped for lack of space.
   */
  readonly attention: Exclude<DiskAttention, "none">;
  /** `null`: this computer; else the worker machine's name. */
  readonly host: string | null;
  /** Free bytes of the fullest volume; `null` when no reading says. */
  readonly freeBytes: number | null;
  /** Bytes to free so the warning ends. */
  readonly freeUpBytes: number;
  /** Workers paused for lack of space. */
  readonly paused: number;
  /**
   * Gitoodo's own clean-up for this level on the machine (this computer or, #1675, the worker
   * machine). `cleaning`: it runs (or is about to), so nothing is announced yet; `freedBytes`:
   * what the last pass freed. Both absent when the report says nothing about it (an older
   * dispatcher or worker machine).
   */
  readonly cleaning?: boolean;
  readonly freedBytes?: number | null;
  /** Unix seconds the last pass ended; absent or 0 while none ended. */
  readonly cleanedAt?: number;
  /** The last pass failed and freed nothing. */
  readonly failed?: boolean;
  /** A worker machine's suggestions, in bytes (#1680); absent without any. */
  readonly offerBytes?: number;
  /** The largest deleted file still held open on this machine after the pressure pass. */
  readonly unlinkedFile?: UnlinkedFile;
}

const RANK: Record<DiskLevel, number> = { ok: 0, low: 1, critical: 2 };
const NEED: Record<DiskAttention, number> = { none: 0, info: 1, warn: 2, critical: 3 };

/** Whether `alert` needs the person: a warning, not the calm line of a clean-up that copes. */
export function diskNeedsYou(alert: DiskAlert | null): alert is DiskAlert {
  return alert !== null && alert.attention !== "info";
}

/** Whether the clean-up for `level` is done (`Cleanup::settled` in disk.rs). */
function settled(cleanup: DiskCleanup, level: DiskLevel): boolean {
  return !cleanup.running && RANK[cleanup.done_for] >= RANK[level];
}

function alertOf(report: DiskReport, host: string | null): DiskAlert | null {
  if (report.level === "ok") return null;
  // The volume that sets the level: the fullest among those at it.
  const worst = report.volumes
    .filter((v) => v.level === report.level)
    .sort((a, b) => (a.free_bytes ?? Infinity) - (b.free_bytes ?? Infinity))[0];
  const offers = (report.suggestions ?? []).reduce((sum, o) => sum + o.bytes, 0);
  const cleaning = report.cleanup !== undefined && !settled(report.cleanup, report.level);
  // An older dispatcher does not say it: critical stays critical, a low disk warns once its
  // clean-up is done.
  const attention =
    report.attention !== undefined && report.attention !== "none"
      ? report.attention
      : report.level === "critical"
        ? "critical"
        : cleaning
          ? "info"
          : "warn";
  return {
    level: report.level,
    attention,
    host,
    freeBytes: worst?.free_bytes ?? null,
    freeUpBytes: worst?.free_up_bytes ?? 0,
    paused: report.paused,
    ...(report.cleanup !== undefined
      ? {
          cleaning,
          freedBytes: report.cleanup.freed_bytes,
          cleanedAt: report.cleanup.at,
          failed: report.cleanup.failed === true,
        }
      : {}),
    ...(host !== null && offers > 0 ? { offerBytes: offers } : {}),
  };
}

/**
 * The disk warning to show: the worst level, this computer before a worker machine at the same
 * level, machines by name. An older dispatcher that only says `disk_low` still warns.
 */
export function diskAlert(
  status: DispatcherStatus | null | undefined,
  hygiene?: Pick<HygieneStatus, "unlinked_files"> | null,
): DiskAlert | null {
  if (status == null) return null;
  const local =
    status.disk !== undefined
      ? alertOf(status.disk, null)
      : status.disk_low === true
        ? {
            level: "low" as const,
            attention: "warn" as const,
            host: null,
            freeBytes: null,
            freeUpBytes: 0,
            paused: 0,
          }
        : null;
  const hosts = Object.entries(status.disk_hosts ?? {})
    .sort(([a], [b]) => a.localeCompare(b))
    .map(([name, report]) => alertOf(report, name))
    .filter((a): a is DiskAlert => a !== null);
  let best: DiskAlert | null = local;
  for (const alert of hosts) {
    if (
      best === null ||
      NEED[alert.attention] > NEED[best.attention] ||
      (NEED[alert.attention] === NEED[best.attention] && RANK[alert.level] > RANK[best.level])
    ) {
      best = alert;
    }
  }
  if (!diskNeedsYou(best) || best.cleaning === true) return best;
  // The pressure pass reports the findings in descending order of bytes.
  const finding = hygiene?.unlinked_files?.[best.host ?? "local"]?.[0];
  return finding === undefined ? best : { ...best, unlinkedFile: finding };
}

/**
 * Whether to post a notification for `alert` (#970): once per warning, again only when it gets
 * worse (low → critical) or after the disk was fine in between. `announced` is the highest level
 * announced since then; the result carries the next one. While the automatic clean-up copes,
 * nothing is posted: if it frees enough, the warning never comes.
 */
export function diskNotice(
  alert: DiskAlert | null,
  announced: DiskLevel,
): { readonly notify: boolean; readonly announced: DiskLevel } {
  if (alert === null) return { notify: false, announced: "ok" };
  if (alert.attention === "info" || alert.cleaning === true) return { notify: false, announced };
  if (RANK[alert.level] > RANK[announced]) return { notify: true, announced: alert.level };
  return { notify: false, announced };
}

/** The short label: status bar, notification title. */
export function diskTitle(alert: DiskAlert): string {
  if (alert.attention === "info") {
    return alert.host === null
      ? t("storage.diskCopesTitle")
      : t("storage.diskHostCopesTitle", { host: alert.host });
  }
  if (alert.host !== null) {
    return t(
      alert.level === "critical" ? "storage.diskHostCriticalTitle" : "storage.diskHostLowTitle",
      {
        host: alert.host,
      },
    );
  }
  return t(alert.level === "critical" ? "storage.diskCriticalTitle" : "storage.diskLowTitle");
}

export function unlinkedFileText(file: UnlinkedFile): string {
  const values = { process: file.process, pid: file.pid, size: formatBytes(file.bytes) };
  const worker = file.issue ? readableIssue(file.issue) : file.run_id;
  return worker
    ? t("storage.diskUnlinkedWorker", { ...values, worker })
    : t("storage.diskUnlinkedProcess", values);
}

/**
 * What happens, in two or three sentences: what Gitoodo freed by itself, what is left and who
 * waits, and that only the user can free more. While it cleans up, only that. `here`: on Settings ›
 * Storage, whose figures and list show the rest, without the last sentence.
 */
export function diskBody(alert: DiskAlert, here = false, now: number = Date.now()): string {
  const free = alert.freeBytes === null ? "?" : formatBytes(alert.freeBytes);
  const size = formatBytes(alert.freeUpBytes);
  if (alert.attention === "info") return copesText(alert, free, size, now);
  const finding = alert.unlinkedFile;
  if (alert.host !== null) {
    const host = alert.host;
    // The worker machine cleans up by itself first (#1675); only what that leaves is an errand.
    if (alert.cleaning === true) return t("storage.diskHostCleaning", { host, free });
    const parts: string[] = [];
    if (alert.failed === true) {
      parts.push(t("storage.diskCleanupFailed"));
    } else if (alert.freedBytes != null) {
      parts.push(
        alert.freedBytes > 0
          ? t("storage.diskHostAutoFreed", { host, size: formatBytes(alert.freedBytes) })
          : t("storage.diskHostAutoNothing", { host }),
      );
    }
    parts.push(
      alert.level === "critical" && alert.paused > 0
        ? tp("storage.diskHostCriticalBody", alert.paused, { host, free, size })
        : t("storage.diskHostBody", { host, free, size }),
    );
    if (finding !== undefined) parts.push(unlinkedFileText(finding));
    // What the user can remove there with one confirmation (#1680).
    if (alert.offerBytes !== undefined && alert.offerBytes > 0) {
      const offered = formatBytes(alert.offerBytes);
      parts.push(
        here
          ? t("storage.diskHostOffersHere", { host, size: offered })
          : t("storage.diskHostOffers", { host, size: offered }),
      );
    }
    return parts.join(" ");
  }
  if (alert.cleaning === true) return t("storage.diskCleaning", { free });
  const state =
    alert.level === "low"
      ? t("storage.diskLowHere", { free, size })
      : alert.paused > 0
        ? tp("storage.diskCriticalHere", alert.paused, { free, size })
        : t("storage.diskCriticalIdleHere", { free, size });
  const parts: string[] = [];
  if (alert.failed === true) {
    parts.push(t("storage.diskCleanupFailed"));
  } else if (alert.freedBytes != null) {
    parts.push(
      alert.freedBytes > 0
        ? t("storage.diskAutoFreed", { size: formatBytes(alert.freedBytes) })
        : t("storage.diskAutoNothing"),
    );
  }
  parts.push(state);
  if (finding !== undefined) parts.push(unlinkedFileText(finding));
  if (!here) parts.push(t("storage.diskYours"));
  return parts.join(" ");
}

/**
 * The calm line while the automatic clean-up copes: how much is free, that Gitoodo cleans up by
 * itself and when new workers start again, and what its last pass freed; nothing to do.
 */
function copesText(alert: DiskAlert, free: string, size: string, now: number): string {
  const parts = [
    alert.host === null
      ? t("storage.diskCopes", { free, size })
      : t("storage.diskHostCopes", { host: alert.host, free, size }),
  ];
  const at = alert.cleanedAt ?? 0;
  if (alert.cleaning !== true && at > 0 && (alert.freedBytes ?? 0) > 0) {
    parts.push(
      t("storage.diskCopesLast", {
        age: formatAge(Math.max(0, now - at * 1000)),
        size: formatBytes(alert.freedBytes ?? 0),
      }),
    );
  }
  return parts.join(" ");
}
