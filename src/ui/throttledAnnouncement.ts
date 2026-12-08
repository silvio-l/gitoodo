// What a live region says, at most every few seconds (#1421, #1692): a value that changes often
// (a step, a percentage) is spoken once per interval with its latest text, never once per change.

import { useEffect, useState } from "react";

/** Screen readers hear a change at most this often. */
export const ANNOUNCE_EVERY_MS = 5_000;

/** The text a live region said last, and when (epoch ms; 0 before anything). */
export interface Spoken {
  readonly text: string;
  readonly at: number;
}

/**
 * How long to wait before `text` is spoken, or `null` when it is what was said last. The first
 * text is spoken at once; a later one waits until `every` passed since the last.
 */
export function announceDelay(
  spoken: Spoken,
  text: string,
  now: number,
  every: number = ANNOUNCE_EVERY_MS,
): number | null {
  if (text === spoken.text) return null;
  return Math.max(0, spoken.at + every - now);
}

/** `text` for a live region, spoken at most every `every` ms with the latest text. */
export function useThrottledAnnouncement(text: string, every: number = ANNOUNCE_EVERY_MS): string {
  const [spoken, setSpoken] = useState<Spoken>({ text: "", at: 0 });
  useEffect(() => {
    const wait = announceDelay(spoken, text, Date.now(), every);
    if (wait === null) return undefined;
    const id = window.setTimeout(() => {
      setSpoken({ text, at: Date.now() });
    }, wait);
    return () => {
      window.clearTimeout(id);
    };
  }, [text, spoken, every]);
  return spoken.text;
}
