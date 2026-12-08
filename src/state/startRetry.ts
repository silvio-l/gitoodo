// Honest loading during the start (#1692, docs/startup.md): while the start runs, a failure that
// is retried anyway (the forge did not answer, a background service is not up yet) is not shown
// as an error at once. The view keeps saying "loading …" for the retry grace the start dialog
// uses too; only a failure that lasts, or one after the start, shows. Pure.

import { RETRY_GRACE_MS } from "./startDialog";

export { RETRY_GRACE_MS };

/**
 * Whether a failure first seen at `since` (epoch ms) still counts as being retried at `now`:
 * only while the start runs, and only for the grace period.
 */
export function stillRetrying(since: number | null, now: number, starting: boolean): boolean {
  return starting && since !== null && now - since < RETRY_GRACE_MS;
}
