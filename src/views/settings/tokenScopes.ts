// Token permissions of the accounts (#178): which scopes a stored token lacks, split into the ones
// sync needs and the optional ones a single feature needs, plus the one-time hint about them.
// Pure helpers; the core checks the tokens and sends `permissions-changed`.

import type { AccountPermissions, ScopeFeature } from "../../core/types";

/** Missing scopes of one account, split by need, in the order the core reported them. */
export interface ScopeGaps {
  readonly required: readonly string[];
  readonly optional: readonly string[];
  /** Optional scopes only creating or deleting repositories needs (#978). */
  readonly manage: readonly string[];
  /** A required scope is missing: the account cannot sync until the token is renewed. */
  readonly blocksSync: boolean;
}

export function permissionsOf(
  list: readonly AccountPermissions[],
  account: string,
): AccountPermissions | undefined {
  return list.find((p) => p.account === account);
}

/** `null` when the token has every scope the forge offers features for. */
export function scopeGaps(permissions: AccountPermissions | undefined): ScopeGaps | null {
  if (permissions === undefined || permissions.missing.length === 0) return null;
  const required: string[] = [];
  const optional: string[] = [];
  const manage: string[] = [];
  for (const m of permissions.missing) {
    const target =
      m.need === "required" ? required : m.feature === "manage_repos" ? manage : optional;
    if (!target.includes(m.scope)) target.push(m.scope);
  }
  return { required, optional, manage, blocksSync: required.length > 0 };
}

/** All missing scopes of the account, required ones first. */
export function missingScopeNames(permissions: AccountPermissions | undefined): string[] {
  const gaps = scopeGaps(permissions);
  return gaps === null ? [] : [...gaps.required, ...gaps.optional, ...gaps.manage];
}

/** Whether a feature works with the account's token; unknown accounts count as fine. */
export function featureAllowed(
  permissions: AccountPermissions | undefined,
  feature: ScopeFeature,
): boolean {
  if (permissions === undefined) return true;
  if (permissions.blocks_sync) return false;
  return !permissions.missing.some((m) => m.feature === feature);
}

/** Identifies one hint: the same gap is shown once, a new gap shows again. */
function hintKey(permissions: AccountPermissions): string {
  const scopes = permissions.missing.map((m) => m.scope).sort();
  return `${permissions.account}:${scopes.join(",")}`;
}

/**
 * Accounts whose gap the user has not dismissed yet. A gap of only the scopes for creating or
 * deleting repositories raises no hint: the account and the removal dialog name it where it
 * matters (#978).
 */
export function pendingHints(
  list: readonly AccountPermissions[],
  dismissed: readonly string[],
): AccountPermissions[] {
  return list.filter(
    (p) => p.missing.some((m) => m.feature !== "manage_repos") && !dismissed.includes(hintKey(p)),
  );
}

/** Keeps the dismissed keys of current gaps only, so a gap that returns later shows again. */
export function dismissHint(
  dismissed: readonly string[],
  permissions: AccountPermissions,
  list: readonly AccountPermissions[],
): string[] {
  const current = new Set(list.map(hintKey));
  return [...dismissed.filter((k) => current.has(k)), hintKey(permissions)];
}

const HINT_STORAGE_KEY = "gitoodo.scopeHintsDismissed";

/** Dismissed hint keys of this device; an empty list when storage is unavailable. */
export function loadDismissedHints(): string[] {
  try {
    const raw = window.localStorage.getItem(HINT_STORAGE_KEY);
    const parsed: unknown = raw === null ? [] : JSON.parse(raw);
    return Array.isArray(parsed) ? parsed.filter((k): k is string => typeof k === "string") : [];
  } catch {
    return [];
  }
}

export function saveDismissedHints(keys: readonly string[]): void {
  try {
    window.localStorage.setItem(HINT_STORAGE_KEY, JSON.stringify(keys));
  } catch {
    // Without storage the hint shows again after a restart; nothing else depends on it.
  }
}
