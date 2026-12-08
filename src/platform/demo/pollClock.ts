// The demo classifier's poll clock (`classifier_poll_times`): a poll of 20 s every 60 s from the
// page load, and a request ("Sync now", a change of the user) starts one at once or right after
// the running one. `?pollMs=<ms>` changes the poll's length for screenshots.

import type { PollTimes } from "../../core/types";

const INTERVAL_MS = 60_000;

function pollLength(): number {
  // Tests run without a page.
  const page = (globalThis as { location?: Location }).location;
  const raw = new URLSearchParams(page?.search ?? "").get("pollMs");
  const ms = raw === null ? Number.NaN : Number(raw);
  return Number.isFinite(ms) && ms > 0 ? ms : 20_000;
}

let took: number | null = null;
const TOOK = () => (took ??= pollLength());
/** Start of the poll running now or of the last one. */
let start = Date.now();
/** End of the poll before it; `null` before the first ended. */
let lastEnd: number | null = null;
let requested = false;

/** Moves the clock to `now`: polls that ended start the next one when it is due. */
function advance(now: number) {
  for (;;) {
    const end = start + TOOK();
    if (now < end) return;
    const next = requested ? end : end + INTERVAL_MS;
    if (now < next) return;
    requested = false;
    lastEnd = end;
    start = next;
  }
}

const iso = (ms: number | null) => (ms === null ? null : new Date(ms).toISOString());

export function demoPollTimes(now: number = Date.now()): PollTimes {
  advance(now);
  const end = start + TOOK();
  const running = now < end;
  return {
    running_since: running ? iso(start) : null,
    polled_at: running ? iso(lastEnd) : iso(end),
    last_took_ms: running && lastEnd === null ? null : TOOK(),
    next_at: running ? null : iso(end + INTERVAL_MS),
    requested,
  };
}

/** A poll was asked for. */
export function demoPollNow(now: number = Date.now()): void {
  advance(now);
  if (now < start + TOOK()) {
    requested = true;
  } else {
    lastEnd = start + TOOK();
    start = now;
  }
}
