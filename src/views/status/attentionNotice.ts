// A notification for what only the user can fix (#885): once per problem while it lasts, so an
// expired sign-in is noticed without the app in front, and never twice for the same cause.

import type { Health } from "./model";

/** One key per problem that needs the user: part, cause and whom it concerns. */
function attentionKeys(health: Health): ReadonlyMap<string, Health["components"][number]> {
  const keys = new Map<string, Health["components"][number]>();
  for (const part of health.components) {
    if (part.state !== "needs_you" || part.lastError === null) continue;
    const { problem, subject } = part.lastError;
    keys.set(`${part.id}:${problem}:${subject ?? ""}`, part);
  }
  return keys;
}

/**
 * The problems to announce now: those not announced before. `seen` keeps the keys still open, so
 * a problem that cleared and comes back is announced again.
 */
export function newAttention(
  health: Health,
  seen: ReadonlySet<string>,
): { readonly fresh: readonly Health["components"][number][]; readonly open: ReadonlySet<string> } {
  const keys = attentionKeys(health);
  const fresh = [...keys].filter(([key]) => !seen.has(key)).map(([, part]) => part);
  return { fresh, open: new Set(keys.keys()) };
}
