// What the status page's refresh button shows (#1360): it turns while the read it asked for runs,
// long enough to be seen, and the page says when it was read.

/** The shortest time the button turns, so a read that answers at once is still noticed. */
export const MIN_BUSY_MS = 600;

/**
 * `askedAt`: when the person pressed refresh, `null` before the first press. `readAt`: when the
 * newest finished read started, `null` before the first one. `now`: the current time.
 * - `idle`: never pressed.
 * - `busy`: the read started at or after the press has not finished yet, or it finished
 *   sooner than `MIN_BUSY_MS` after the press.
 * - `done`: the page shows a read from after the press.
 */
export function refreshState(
  askedAt: number | null,
  readAt: number | null,
  now: number,
): "idle" | "busy" | "done" {
  if (askedAt === null) return "idle";
  if (readAt === null || readAt < askedAt) return "busy";
  return now < askedAt + MIN_BUSY_MS ? "busy" : "done";
}
