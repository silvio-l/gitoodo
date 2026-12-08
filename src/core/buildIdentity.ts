// Build identity texts (#177) for the status bar and the About page. Pure, so the shown and the
// copied texts are tested without the UI. Older builds lack the fields after `variant`; every
// reader here falls back instead of failing.

import type { BuildIdentity } from "./types";

/** Status bar: only the plain version, e.g. `0.1.0`; commit and build time are on the About page. */
export function footerVersion(info: BuildIdentity): string {
  return info.version;
}

const DIRTY = "-dirty";

/** Built from a work tree with uncommitted changes: a development build. */
export function isDevBuild(info: BuildIdentity): boolean {
  return info.dirty ?? info.commit.endsWith(DIRTY);
}

function known(value: string | undefined): string | null {
  const trimmed = value?.trim() ?? "";
  return trimmed === "" || trimmed === "unknown" ? null : trimmed;
}

/** Full commit hash without the dirty mark; `null` when the build has none. */
export function fullCommit(info: BuildIdentity): string | null {
  const short = info.commit.endsWith(DIRTY) ? info.commit.slice(0, -DIRTY.length) : info.commit;
  return known(info.commit_full) ?? known(short);
}

/** Short commit for display, e.g. `1a2b3c4d5`; `null` when the build has none. */
export function shortCommit(info: BuildIdentity): string | null {
  const full = fullCommit(info);
  if (full === null) return null;
  return /^[0-9a-f]{10,}$/i.test(full) ? full.slice(0, 9) : full;
}

/** Distribution channel: direct download, Mac App Store, Microsoft Store (MSIX) or another store. */
export type Channel = "direct" | "mas" | "msix" | "store";

export function channelOf(info: BuildIdentity): Channel {
  if (info.variant !== "store") return "direct";
  if (info.os === "macos") return "mas";
  return info.os === "windows" ? "msix" : "store";
}

/** Store names are brands and read the same in every language. */
export const STORE_NAMES = { mas: "Mac App Store", msix: "Microsoft Store (MSIX)" } as const;

/** Operating system names are brands too; `other` has none and shows as unknown. */
export function osName(info: BuildIdentity): string | null {
  if (info.os === "macos") return "macOS";
  return info.os === "windows" ? "Windows" : null;
}

const ISO_UTC = /^\d{4}-\d{2}-\d{2}T\d{2}:\d{2}:\d{2}(?:\.\d+)?Z$/;

/** Build time; `null` for a build without one (older builds) or an unreadable value. */
export function builtAt(info: BuildIdentity): Date | null {
  const value = info.built_at;
  if (typeof value !== "string" || !ISO_UTC.test(value)) return null;
  const date = new Date(value);
  return Number.isNaN(date.getTime()) ? null : date;
}

/**
 * Build time in the UI language and the user's time zone, with the zone named, e.g.
 * `16. November 2026 um 10:41 MEZ`. `timeZone` is for tests; the app passes none (system zone).
 */
export function formatBuildTime(date: Date, locale: string, timeZone?: string): string {
  return new Intl.DateTimeFormat(locale, {
    year: "numeric",
    month: "long",
    day: "numeric",
    hour: "2-digit",
    minute: "2-digit",
    timeZoneName: "short",
    ...(timeZone === undefined ? {} : { timeZone }),
  }).format(date);
}

/** `macos aarch64`, or what is known of it. */
function system(info: BuildIdentity): string {
  return [info.os, info.arch].filter((part) => part !== undefined && part !== "").join(" ");
}

/**
 * Plain text for a bug report, the same in every language so it reads alike in any issue:
 * version, commit, build time (UTC ISO), variant and system. Built from these fields only, so
 * nothing else the identity may carry (and never a token, account or path) gets in.
 */
export function detailsText(info: BuildIdentity): string {
  const commit = fullCommit(info) ?? "unknown";
  const variant = [channelOf(info), ...(info.test_access === true ? ["test-access"] : [])];
  return [
    `Gitoodo ${info.version}`,
    `Commit: ${commit}${isDevBuild(info) ? " (dirty)" : ""}`,
    `Built: ${builtAt(info)?.toISOString().replace(".000Z", "Z") ?? "unknown"}`,
    `Variant: ${variant.join(", ")}`,
    `OS: ${system(info) || "unknown"}`,
  ].join("\n");
}
