// The first day of the week (#1679): one place decides where every weekly figure begins (the
// overview's throughput, activity and queue waits, the usage per week, the weekly review). The
// setting `first_weekday` picks a day; "auto" follows the system region (Germany: Monday, US:
// Sunday), not the app language.

import type { FirstWeekday } from "../core/types";

interface WeekInfo {
  readonly firstDay?: number;
}

/**
 * First weekday of `locale` in the Intl numbering (1 = Monday … 7 = Sunday). Uses
 * `Intl.Locale#getWeekInfo` (or the older `weekInfo` getter) and falls back to Monday, the ISO
 * week start, where the engine knows neither.
 */
export function firstWeekday(locale: string): number {
  try {
    const intl = new Intl.Locale(locale) as Intl.Locale & {
      getWeekInfo?: () => WeekInfo;
      weekInfo?: WeekInfo;
    };
    const day = (intl.getWeekInfo?.() ?? intl.weekInfo)?.firstDay;
    return day !== undefined && day >= 1 && day <= 7 ? day : 1;
  } catch {
    return 1;
  }
}

/** The system region's locale: the first preferred language carries the region (en-US, de-DE). */
function regionLocale(): string {
  if (typeof navigator === "undefined") return "en";
  return navigator.languages[0] ?? navigator.language;
}

const FIXED: Readonly<Record<Exclude<FirstWeekday, "auto">, number>> = {
  monday: 1,
  saturday: 6,
  sunday: 7,
};

/**
 * The day weeks start on, 1 = Monday … 7 = Sunday: the chosen one, or for "auto" (and an absent
 * or unknown value) the first weekday of `locale`, by default the system region.
 */
export function weekStartDay(setting: FirstWeekday | undefined, locale = regionLocale()): number {
  if (setting === "monday" || setting === "saturday" || setting === "sunday") return FIXED[setting];
  return firstWeekday(locale);
}

// The stored choice; "auto" until the settings arrive.
let choice: FirstWeekday = "auto";
const listeners = new Set<() => void>();

/** Applies the stored setting; `undefined` (older settings file) means "auto". */
export function setFirstWeekday(setting: FirstWeekday | undefined): void {
  const next = setting ?? "auto";
  if (next === choice) return;
  choice = next;
  for (const listener of listeners) listener();
}

/** The day weeks start on under the stored setting. */
export function currentWeekStartDay(): number {
  return weekStartDay(choice);
}

/** Calls `listener` whenever the setting changes; returns the unsubscribe. */
export function subscribeFirstWeekday(listener: () => void): () => void {
  listeners.add(listener);
  return () => {
    listeners.delete(listener);
  };
}
