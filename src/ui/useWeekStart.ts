// The first day of the week (#1679) for components: they re-render when the setting changes.
import { useSyncExternalStore } from "react";
import { currentWeekStartDay, subscribeFirstWeekday } from "./weekStart";

/** 1 = Monday … 7 = Sunday, after the setting (or the system region for "auto"). */
export function useWeekStartDay(): number {
  return useSyncExternalStore(subscribeFirstWeekday, currentWeekStartDay, currentWeekStartDay);
}
