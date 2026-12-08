// Deleting leftover labels from the activation preview (#386): which labels a confirmation covers,
// what is left after a delete run, and the text of each per-label error.

import type { LabelDeletion } from "../../core/api";
import type { MessageKey } from "../../i18n";

/** What the user asked to delete: one leftover label, or all of them. */
export type CleanupTarget =
  { readonly kind: "one"; readonly name: string } | { readonly kind: "all" };

/** Labels a confirmation covers; `all` takes the leftovers still shown. */
export function targetNames(target: CleanupTarget, leftovers: readonly string[]): string[] {
  if (target.kind === "all") return [...leftovers];
  return leftovers.includes(target.name) ? [target.name] : [];
}

const ERROR_KEYS: Readonly<Record<string, MessageKey>> = {
  catalog: "settings.cleanupErrCatalog",
  forbidden: "settings.errTokenForbidden",
  unauthorized: "settings.errTokenRejected",
  unreachable: "settings.errUnreachable",
  tls: "settings.errTls",
  rate_limited: "settings.errRateLimited",
  server_error: "settings.errServer",
};

/** Translated text for a per-label error code; raw core messages are never shown. */
export function cleanupErrorKey(code: string): MessageKey {
  return ERROR_KEYS[code] ?? "settings.cleanupErrFailed";
}

export interface CleanupOutcome {
  /** Leftovers still in the repo, in their order. */
  readonly remaining: string[];
  /** Failed labels with the key of their error text. */
  readonly errors: { readonly name: string; readonly key: MessageKey }[];
}

/** Removes the deleted labels from the leftovers and collects the failures per label. */
export function applyDeletions(
  leftovers: readonly string[],
  results: readonly LabelDeletion[],
): CleanupOutcome {
  const deleted = new Set(results.filter((r) => r.error === null).map((r) => r.name));
  return {
    remaining: leftovers.filter((name) => !deleted.has(name)),
    errors: results.flatMap((r) =>
      r.error === null ? [] : [{ name: r.name, key: cleanupErrorKey(r.error) }],
    ),
  };
}
