// "Files for worker machines": the list as the settings change it, and what the status says per
// machine. Mirrors `satellite_files::normalize` so a typed path is refused before it is saved;
// the app's command checks it again.

import type {
  FilesFileReport,
  FilesHostStatus,
  FilesReason,
  FilesState,
  FilesSuggestion,
} from "../../core/hostsApi";
import type { MessageKey } from "../../i18n";

/** Most chosen paths (`satellite_files::MAX_ENTRIES`). */
export const MAX_FILES_ENTRIES = 64;

export type TypedProblem =
  | { readonly kind: "home" }
  | { readonly kind: "unusable" }
  | { readonly kind: "ssh" }
  | { readonly kind: "twice" }
  | { readonly kind: "many" };

/** A typed path as stored (`~/…`, `/`, no trailing slash), or why it cannot be. */
export function normalizePath(raw: string): string | TypedProblem {
  const text = raw.trim().replace(/\\/g, "/");
  let rel: string;
  if (text.startsWith("~/")) rel = text.slice(2);
  else if (text.startsWith("$HOME/")) rel = text.slice(6);
  else return { kind: "home" };
  rel = rel.replace(/\/+$/, "");
  const parts = rel.split("/");
  if (rel === "" || parts.some((p) => p === "" || p === "." || p === "..") || rel.length > 1024)
    return { kind: "unusable" };
  if (parts.some((p) => p.toLowerCase() === ".ssh")) return { kind: "ssh" };
  return `~/${rel}`;
}

/** The list with `raw` added, or why it cannot be. */
export function addTyped(
  list: readonly string[],
  raw: string,
): { readonly list: readonly string[] } | { readonly problem: TypedProblem } {
  const path = normalizePath(raw);
  if (typeof path !== "string") return { problem: path };
  if (list.includes(path)) return { problem: { kind: "twice" } };
  if (list.length >= MAX_FILES_ENTRIES) return { problem: { kind: "many" } };
  return { list: [...list, path] };
}

/** The list without `path`. */
export function removePath(list: readonly string[], path: string): readonly string[] {
  return list.filter((p) => p !== path);
}

/** Whether `path` lies inside `entry` or is it. */
function covers(entry: string, path: string): boolean {
  return path === entry || path.startsWith(`${entry}/`);
}

/** The suggestions the list does not cover yet. */
export function openSuggestions(
  list: readonly string[],
  suggestions: readonly FilesSuggestion[],
): readonly FilesSuggestion[] {
  return suggestions.filter((s) => !list.some((entry) => covers(entry, s.path)));
}

/** The text key of a reason. */
export function reasonKey(reason: FilesReason | null | undefined): MessageKey {
  switch (reason) {
    case "guarded":
      return "satelliteFiles.reasonGuarded";
    case "own_file":
      return "satelliteFiles.reasonOwnFile";
    case "changed_there":
      return "satelliteFiles.reasonChangedThere";
    case "not_a_file":
      return "satelliteFiles.reasonNotAFile";
    case "outside_home":
      return "satelliteFiles.reasonOutsideHome";
    case "write_failed":
      return "satelliteFiles.reasonWriteFailed";
    case "damaged":
      return "satelliteFiles.reasonDamaged";
    case "too_large":
      return "satelliteFiles.reasonTooLarge";
    case "over_limit":
      return "satelliteFiles.reasonOverLimit";
    case "not_regular":
      return "satelliteFiles.reasonNotRegular";
    case "link_loop":
      return "satelliteFiles.reasonLinkLoop";
    case "unreadable":
      return "satelliteFiles.reasonUnreadable";
    case "transfer":
      return "satelliteFiles.reasonTransfer";
    default:
      return "satelliteFiles.reasonOther";
  }
}

/** The text key of a state. */
export function stateKey(state: FilesState): MessageKey {
  switch (state) {
    case "synced":
      return "satelliteFiles.stateSynced";
    case "pending":
      return "satelliteFiles.statePending";
    case "failed":
      return "satelliteFiles.stateFailed";
    case "conflict":
      return "satelliteFiles.stateConflict";
  }
}

/** One machine's line: off, waiting for its first check, or its counts per state. */
export type MachineSummary =
  | { readonly kind: "off" }
  | { readonly kind: "waiting" }
  | { readonly kind: "error"; readonly at: number | null }
  | {
      readonly kind: "checked";
      readonly at: number;
      readonly counts: Readonly<Record<FilesState, number>>;
    };

export function machineSummary(status: FilesHostStatus): MachineSummary {
  if (!status.on) return { kind: "off" };
  if (status.error !== undefined && status.error !== null)
    return { kind: "error", at: status.at ?? null };
  if (status.at === undefined || status.at === null) return { kind: "waiting" };
  const counts: Record<FilesState, number> = { synced: 0, pending: 0, failed: 0, conflict: 0 };
  for (const file of status.files ?? []) counts[file.state] += 1;
  return { kind: "checked", at: status.at, counts };
}

/** The files that need a look (all but the synced ones), conflicts and failures first. */
export function attention(status: FilesHostStatus): readonly FilesFileReport[] {
  const order: Record<FilesState, number> = { conflict: 0, failed: 1, pending: 2, synced: 3 };
  return (status.files ?? [])
    .filter((f) => f.state !== "synced")
    .slice()
    .sort((a, b) => order[a.state] - order[b.state] || a.rel.localeCompare(b.rel));
}

/** The machines with a status, sorted by name. */
export function machines(
  files: Readonly<Record<string, FilesHostStatus>> | undefined,
): readonly (readonly [string, FilesHostStatus])[] {
  return Object.entries(files ?? {}).sort(([a], [b]) => a.localeCompare(b));
}

/**
 * The machines' statuses without the copies left in place whose note the person dismissed here
 * (until the dispatcher's status no longer names them).
 */
export function withoutDismissed(
  statuses: Readonly<Record<string, FilesHostStatus>> | undefined,
  dismissed: Readonly<Record<string, readonly string[]>>,
): Readonly<Record<string, FilesHostStatus>> | undefined {
  if (statuses === undefined) return undefined;
  return Object.fromEntries(
    Object.entries(statuses).map(([host, status]) => {
      const gone = dismissed[host] ?? [];
      if (gone.length === 0 || status.kept === undefined) return [host, status];
      return [host, { ...status, kept: status.kept.filter((rel) => !gone.includes(rel)) }];
    }),
  );
}
