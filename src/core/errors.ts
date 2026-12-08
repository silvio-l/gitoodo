// The cause of a failed sync as the core sends it beside its English text (`SyncCause` in
// crates/core/src/sync/state.rs, #1088): a stable code the UI translates. The English text is
// never read here; a missing or unknown cause falls back to "failed".

export type SyncCause =
  | { readonly code: "token_rejected" }
  | { readonly code: "missing_scope"; readonly scope: string }
  | { readonly code: "unreachable" }
  | { readonly code: "tls" }
  | { readonly code: "rate_limited" }
  | { readonly code: "keychain_access" }
  | { readonly code: "keychain_denied" }
  | { readonly code: "failed" };

/**
 * Causes the sync gets over by itself with its next try (the forge or the network is not there
 * yet, a rate limit): during the start they are held back for the retry grace (#1692).
 */
export function isRetriedCause(cause: SyncCause): boolean {
  return cause.code === "unreachable" || cause.code === "rate_limited" || cause.code === "failed";
}

export type KeychainCause = Extract<SyncCause["code"], `keychain_${string}`>;

/** Whether the cause is the keychain waiting for approval or refused, not a sync failure. */
export function isKeychainCause(cause: SyncCause): cause is { readonly code: KeychainCause } {
  return cause.code === "keychain_access" || cause.code === "keychain_denied";
}

const PLAIN = new Set<string>([
  "token_rejected",
  "unreachable",
  "tls",
  "rate_limited",
  "keychain_access",
  "keychain_denied",
]);

/** The cause as the core sent it, checked; anything unreadable is `failed`. */
export function syncCause(cause: unknown): SyncCause {
  if (typeof cause !== "object" || cause === null) return { code: "failed" };
  const { code, scope } = cause as { code?: unknown; scope?: unknown };
  if (code === "missing_scope" && typeof scope === "string") return { code, scope };
  if (typeof code === "string" && PLAIN.has(code)) return { code } as SyncCause;
  return { code: "failed" };
}

/** Per account, the cause of its current sync error: the snapshot wins over the status. */
export function accountCauses(
  statuses: readonly {
    readonly account: string;
    readonly lastError: string | null;
    readonly lastCause?: SyncCause | null;
  }[],
  snapshots: readonly {
    readonly account: string;
    readonly error: string | null;
    readonly cause?: SyncCause | null;
  }[],
): Map<string, SyncCause> {
  const causes = new Map<string, SyncCause>();
  for (const status of statuses) {
    if (status.lastError !== null) causes.set(status.account, syncCause(status.lastCause));
  }
  for (const snapshot of snapshots) {
    if (snapshot.error !== null) causes.set(snapshot.account, syncCause(snapshot.cause));
  }
  return causes;
}
