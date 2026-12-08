// Overview settings (#196): label mapping per account and the stale threshold. Mirrors
// `StatusMapping` (crates/core/src/status.rs) and `StaleConfig` (crates/core/src/stale.rs);
// the core normalizes again on save.

import type { IssueState, Settings, StaleConfig, StatusMapping } from "../../core/types";

/** Statuses in display order, as `Status::ALL`. */
export const STATUSES: readonly IssueState[] = [
  "open",
  "in_progress",
  "in_review",
  "blocked",
  "needs_user",
];

/** Recommended labels, as `Status::standard_label`. */
export const STANDARD_LABELS: Readonly<Record<IssueState, string>> = {
  open: "status/open",
  in_progress: "status/in-progress",
  in_review: "status/in-review",
  blocked: "status/blocked",
  needs_user: "status/needs-you",
};

/** The orchestrator's workflow labels, as `Status::workflow_label`; also recognised. */
export const WORKFLOW_LABELS: Readonly<Record<IssueState, string>> = {
  open: "ready",
  in_progress: "in-progress",
  in_review: "in-review",
  blocked: "blocked",
  needs_user: "needs-human",
};

const DEFAULT_STALE_DAYS = 3;
export const MAX_STALE_DAYS = 365;

/** Own labels the account maps onto `status`, in stored order. */
export function labelsFor(mapping: StatusMapping | undefined, status: IssueState): string[] {
  return Object.entries(mapping ?? {})
    .filter(([, s]) => s === status)
    .map(([label]) => label);
}

/**
 * Mapping with the labels of `status` replaced by `labels`. A label that stood for another status
 * moves to `status` (names compare case-insensitively), so one label never means two statuses.
 */
export function setStatusLabels(
  mapping: StatusMapping | undefined,
  status: IssueState,
  labels: readonly string[],
): StatusMapping {
  const taken = new Set(labels.map((l) => l.trim().toLowerCase()));
  const next: Record<string, IssueState> = {};
  for (const [label, s] of Object.entries(mapping ?? {})) {
    if (s !== status && !taken.has(label.toLowerCase())) next[label] = s;
  }
  for (const label of labels) {
    const name = label.trim();
    if (name !== "") next[name] = status;
  }
  return next;
}

/** Settings with the mapping of one account replaced; an empty mapping is dropped. */
export function withMapping(
  settings: Settings,
  accountId: string,
  mapping: StatusMapping,
): Settings {
  const all = Object.fromEntries(
    Object.entries(settings.status_mapping ?? {}).filter(([id]) => id !== accountId),
  );
  if (Object.keys(mapping).length > 0) all[accountId] = mapping;
  return { ...settings, status_mapping: all };
}

/** Days typed into a field: a whole number in range, `null` for blank, `"invalid"` otherwise. */
export function parseDays(text: string): number | null | "invalid" {
  const trimmed = text.trim();
  if (trimmed === "") return null;
  if (!/^\d+$/.test(trimmed)) return "invalid";
  const days = Number(trimmed);
  return days >= 1 && days <= MAX_STALE_DAYS ? days : "invalid";
}

/** Stored stale settings, with the default for files from before they existed. */
export function staleOf(settings: Settings): StaleConfig {
  return settings.stale ?? { days: DEFAULT_STALE_DAYS, repos: {} };
}

/** The override of one repo, `null` when it follows the global value. */
export function repoOverride(stale: StaleConfig, accountId: string, repo: string): number | null {
  return stale.repos[accountId]?.[repo] ?? null;
}

/** Threshold that applies to one repo, as `StaleConfig::days_for`. */
export function daysFor(stale: StaleConfig, accountId: string, repo: string): number {
  return repoOverride(stale, accountId, repo) ?? stale.days;
}

/** Stale settings with the override of one repo set, or removed with `null` (back to global). */
export function setRepoDays(
  stale: StaleConfig,
  accountId: string,
  repo: string,
  days: number | null,
): StaleConfig {
  const own = Object.fromEntries(
    Object.entries(stale.repos[accountId] ?? {}).filter(([name]) => name !== repo),
  );
  if (days !== null) own[repo] = days;
  const repos = Object.fromEntries(Object.entries(stale.repos).filter(([id]) => id !== accountId));
  if (Object.keys(own).length > 0) repos[accountId] = own;
  return { ...stale, repos };
}

/** Number of repo overrides over all accounts. */
export function overrideCount(stale: StaleConfig): number {
  return Object.values(stale.repos).reduce((sum, repos) => sum + Object.keys(repos).length, 0);
}

/** Repos to list for an account: its listed repos plus overridden ones missing from the list. */
export function reposWithOverrides(
  listed: readonly string[],
  stale: StaleConfig,
  accountId: string,
): string[] {
  const extra = Object.keys(stale.repos[accountId] ?? {}).filter((r) => !listed.includes(r));
  return [...listed, ...extra.sort()];
}
