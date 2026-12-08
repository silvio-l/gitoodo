// Snooze presets of a question. The core stores and expires the snooze
// (crates/core/src/store/viewed.rs); only the wake-up time of a preset is computed here, because
// "tomorrow morning" is local wall-clock time.

export type SnoozePreset = "hour" | "tomorrow" | "week";

/** Local hour of "until tomorrow morning". */
const TOMORROW_MORNING_HOUR = 9;

/** Wake-up time of `preset` as unix seconds, counted from `now`. */
export function snoozeUntil(preset: SnoozePreset, now: Date): number {
  const until = new Date(now);
  switch (preset) {
    case "hour":
      until.setTime(now.getTime() + 3_600_000);
      break;
    case "tomorrow":
      until.setDate(now.getDate() + 1);
      until.setHours(TOMORROW_MORNING_HOUR, 0, 0, 0);
      break;
    case "week":
      until.setTime(now.getTime() + 7 * 86_400_000);
      break;
  }
  return Math.floor(until.getTime() / 1000);
}
